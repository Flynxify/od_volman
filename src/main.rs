mod audio;
mod model;
mod opendeck;
mod render;

use anyhow::{anyhow, Context, Result};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use tokio::sync::mpsc;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use crate::audio::AudioManager;
use crate::model::{
    AudioSignal, ClickBehavior, DeviceFlow, InstanceState, Settings, ACTION_UUID,
    ENCODER_ACTION_UUID, DEFAULT_DEVICE_SENTINEL,
};
use crate::opendeck::{connect, Host};
use crate::render::{build_encoder_image, build_image, build_title, build_unavailable_image};

struct App {
    host: Host,
    audio: AudioManager,
    instances: HashMap<String, InstanceState>,
    device_to_contexts: HashMap<String, HashSet<String>>,
}

impl App {
    fn new(host: Host, audio: AudioManager) -> Self {
        Self {
            host,
            audio,
            instances: HashMap::new(),
            device_to_contexts: HashMap::new(),
        }
    }

    fn is_encoder_action(action: &str) -> bool {
        action == ENCODER_ACTION_UUID
    }

    fn normalize_settings(&self, mut settings: Settings) -> Settings {
        if settings.device_id != DEFAULT_DEVICE_SENTINEL {
            settings.follow_default = false;
        }

        if settings.click_behavior == ClickBehavior::SetDefaultOutput
            && settings.device_flow == DeviceFlow::Capture
        {
            settings.click_behavior = ClickBehavior::ToggleMute;
        }

        settings
    }

    fn resolve_device_id(&self, settings: &Settings) -> Result<String> {
        if settings.follow_default || settings.device_id == DEFAULT_DEVICE_SENTINEL {
            self.audio
                .default_device_id(settings.device_flow.clone())
                .context("could not resolve default endpoint")
        } else {
            Ok(settings.device_id.clone())
        }
    }

    fn display_label(&self, settings: &Settings, fallback_name: &str) -> String {
        if !settings.label.trim().is_empty() {
            settings.label.trim().to_string()
        } else {
            fallback_name.to_string()
        }
    }

    fn render_unavailable_instance(
        &self,
        context: &str,
        action: &str,
        settings: &Settings,
        pi_open: bool,
        reason: &str,
    ) {
        let label = if settings.label.trim().is_empty() {
            match settings.device_flow {
                DeviceFlow::Render => "Playback".to_string(),
                DeviceFlow::Capture => "Capture".to_string(),
            }
        } else {
            settings.label.trim().to_string()
        };

        self.host.set_title(context, build_title(&label, None, settings));
        self.host
            .set_image(context, build_unavailable_image(&label, settings, reason));

        if pi_open {
            self.host.send_to_property_inspector(
                action,
                context,
                json!({
                    "type": "currentState",
                    "snapshot": null,
                    "error": reason
                }),
            );
        }
    }

    fn render_instance(&mut self, context: &str) -> Result<()> {
        let (resolved_id, settings, action, ctx, pi_open) = {
            let instance = self
                .instances
                .get(context)
                .ok_or_else(|| anyhow!("unknown instance context: {context}"))?;

            (
                instance.resolved_device_id.clone(),
                instance.settings.clone(),
                instance.action.clone(),
                instance.context.clone(),
                instance.property_inspector_open,
            )
        };

        let Some(resolved_id) = resolved_id else {
            self.render_unavailable_instance(
                context,
                &action,
                &settings,
                pi_open,
                "No device could be resolved.",
            );
            return Ok(());
        };

        if let Err(err) = self.audio.ensure_endpoint_monitor(&resolved_id) {
            eprintln!("ensure_endpoint_monitor failed for '{resolved_id}': {err:#}");
        }

        let snapshot = match self.audio.snapshot_for(&resolved_id) {
            Ok(snapshot) => snapshot,
            Err(err) => {
                eprintln!("snapshot_for failed for '{resolved_id}': {err:#}");
                self.render_unavailable_instance(
                    context,
                    &action,
                    &settings,
                    pi_open,
                    "Selected device is currently unavailable.",
                );
                return Ok(());
            }
        };

        let label = self.display_label(&settings, &snapshot.name);

        self.host
            .set_title(context, build_title(&label, Some(&snapshot), &settings));

        let image = if Self::is_encoder_action(&action) {
            build_encoder_image(&label, &snapshot, &settings)
        } else {
            build_image(&label, &snapshot, &settings)
        };

        self.host.set_image(context, image);

        if pi_open {
            self.host.send_to_property_inspector(
                &action,
                &ctx,
                json!({
                    "type": "currentState",
                    "snapshot": {
                        "deviceId": snapshot.id,
                        "name": snapshot.name,
                        "percent": snapshot.percent,
                        "muted": snapshot.muted,
                        "isDefault": snapshot.is_default,
                        "flow": snapshot.flow
                    }
                }),
            );
        }

        Ok(())
    }

    fn render_all_instances(&mut self) {
        let contexts: Vec<String> = self.instances.keys().cloned().collect();
        for context in contexts {
            if let Err(err) = self.render_instance(&context) {
                eprintln!("render_instance failed for '{context}': {err:#}");
            }
        }
    }

    fn sync_required_monitors(&self) -> Result<()> {
        let mut required = HashSet::new();

        for instance in self.instances.values() {
            if let Some(device_id) = &instance.resolved_device_id {
                required.insert(device_id.clone());
            }
        }

        self.audio.retain_monitors(&required)?;
        Ok(())
    }

    fn rebuild_index(&mut self) -> Result<()> {
        self.device_to_contexts.clear();

        for (context, instance) in &self.instances {
            if let Some(device_id) = &instance.resolved_device_id {
                self.device_to_contexts
                    .entry(device_id.clone())
                    .or_insert_with(HashSet::new)
                    .insert(context.clone());
            }
        }

        Ok(())
    }

    fn broadcast_device_list(&self) -> Result<()> {
        let devices = self.audio.list_devices()?;
        for instance in self.instances.values() {
            if instance.property_inspector_open {
                self.host.send_to_property_inspector(
                    &instance.action,
                    &instance.context,
                    json!({
                        "type": "deviceList",
                        "devices": devices
                    }),
                );
            }
        }
        Ok(())
    }

    fn recalculate_resolved_devices(&mut self) {
        let updates: Vec<(String, Option<String>)> = self
            .instances
            .iter()
            .map(|(ctx, instance)| (ctx.clone(), self.resolve_device_id(&instance.settings).ok()))
            .collect();

        for (ctx, resolved) in updates {
            if let Some(instance) = self.instances.get_mut(&ctx) {
                instance.resolved_device_id = resolved;
            }
        }
    }

    fn refresh_everything(&mut self) -> Result<()> {
        self.audio.refresh_device_cache()?;
        self.recalculate_resolved_devices();
        self.rebuild_index()?;
        self.broadcast_device_list()?;
        self.render_all_instances();
        self.sync_required_monitors()?;
        Ok(())
    }

    fn handle_audio_signal(&mut self, signal: AudioSignal) -> Result<()> {
        match signal {
            AudioSignal::EndpointChanged {
                device_id,
                percent,
                muted,
            } => {
                self.audio.update_cached_state(&device_id, percent, muted);

                if let Some(contexts) = self.device_to_contexts.get(&device_id) {
                    let contexts: Vec<String> = contexts.iter().cloned().collect();
                    for context in contexts {
                        if let Err(err) = self.render_instance(&context) {
                            eprintln!(
                                "render_instance failed after EndpointChanged for '{context}': {err:#}"
                            );
                        }
                    }
                }
            }
            AudioSignal::DeviceTopologyChanged | AudioSignal::DefaultChanged => {
                self.refresh_everything()?;
            }
        }

        Ok(())
    }

    fn handle_will_appear(&mut self, event: &Value) -> Result<()> {
        let context = event["context"]
            .as_str()
            .ok_or_else(|| anyhow!("missing context"))?
            .to_string();

        let action = event["action"].as_str().unwrap_or(ACTION_UUID).to_string();

        let settings: Settings =
            serde_json::from_value(event["payload"]["settings"].clone()).unwrap_or_default();
        let settings = self.normalize_settings(settings);
        let resolved = self.resolve_device_id(&settings).ok();

        self.instances.insert(
            context.clone(),
            InstanceState {
                action,
                context: context.clone(),
                settings,
                property_inspector_open: false,
                resolved_device_id: resolved,
            },
        );

        self.rebuild_index()?;
        self.sync_required_monitors()?;
        self.render_instance(&context)?;

        Ok(())
    }

    fn handle_will_disappear(&mut self, event: &Value) -> Result<()> {
        if let Some(context) = event["context"].as_str() {
            self.instances.remove(context);
            self.rebuild_index()?;
            self.sync_required_monitors()?;
        }
        Ok(())
    }

    fn handle_key_up(&mut self, event: &Value) -> Result<()> {
        let context = event["context"]
            .as_str()
            .ok_or_else(|| anyhow!("missing context"))?;

        let instance = self
            .instances
            .get(context)
            .ok_or_else(|| anyhow!("unknown instance"))?;

        if Self::is_encoder_action(&instance.action) {
            return Ok(());
        }

        match instance.settings.click_behavior {
            ClickBehavior::ToggleMute => {
                if let Some(device_id) = &instance.resolved_device_id {
                    self.audio.toggle_mute(device_id)?;
                    self.host.show_ok(context);
                } else {
                    self.host.show_alert(context);
                }
            }
            ClickBehavior::SetDefaultOutput => {
                if instance.settings.device_flow == DeviceFlow::Capture
                    || instance.settings.device_id == DEFAULT_DEVICE_SENTINEL
                {
                    self.host.show_alert(context);
                    return Ok(());
                }

                self.audio
                    .set_default_render_device(&instance.settings.device_id)?;
                self.host.show_ok(context);
            }
        }

        Ok(())
    }

    fn handle_dial_rotate(&mut self, event: &Value) -> Result<()> {
        let context = event["context"]
            .as_str()
            .ok_or_else(|| anyhow!("missing context"))?
            .to_string();

        let ticks = event["payload"]["ticks"].as_i64().unwrap_or(0) as i32;
        if ticks == 0 {
            return Ok(());
        }

        let instance = self
            .instances
            .get(&context)
            .ok_or_else(|| anyhow!("unknown instance"))?
            .clone();

        if !Self::is_encoder_action(&instance.action) {
            return Ok(());
        }


		let Some(device_id) = instance.resolved_device_id.as_deref() else {
			self.host.show_alert(&context);
			return Ok(());
		};

		let step = instance.settings.volume_step.max(1) as i32;
		let delta_percent = ticks * step;
		self.audio.adjust_volume_percent(device_id, delta_percent)?;


        if let Err(err) = self.render_instance(&context) {
            eprintln!("render_instance after dialRotate failed for '{context}': {err:#}");
        }

        Ok(())
    }

    fn handle_dial_up(&mut self, event: &Value) -> Result<()> {
        let context = event["context"]
            .as_str()
            .ok_or_else(|| anyhow!("missing context"))?;

        let instance = self
            .instances
            .get(context)
            .ok_or_else(|| anyhow!("unknown instance"))?;

        if !Self::is_encoder_action(&instance.action) {
            return Ok(());
        }

        match instance.settings.click_behavior {
            ClickBehavior::ToggleMute => {
                if let Some(device_id) = &instance.resolved_device_id {
                    self.audio.toggle_mute(device_id)?;
                    self.host.show_ok(context);
                } else {
                    self.host.show_alert(context);
                }
            }
            ClickBehavior::SetDefaultOutput => {
                if instance.settings.device_flow == DeviceFlow::Capture
                    || instance.settings.device_id == DEFAULT_DEVICE_SENTINEL
                {
                    self.host.show_alert(context);
                    return Ok(());
                }

                self.audio
                    .set_default_render_device(&instance.settings.device_id)?;
                self.host.show_ok(context);
            }
        }

        Ok(())
    }

    fn handle_pi_appear(&mut self, event: &Value) -> Result<()> {
        let context = event["context"]
            .as_str()
            .ok_or_else(|| anyhow!("missing context"))?;

        if let Some(instance) = self.instances.get_mut(context) {
            instance.property_inspector_open = true;
            let devices = self.audio.list_devices()?;

            self.host.send_to_property_inspector(
                &instance.action,
                &instance.context,
                json!({
                    "type": "init",
                    "settings": instance.settings,
                    "devices": devices
                }),
            );

            if let Err(err) = self.render_instance(context) {
                eprintln!("render_instance during PI appear failed for '{context}': {err:#}");
            }
        }

        Ok(())
    }

    fn handle_pi_disappear(&mut self, event: &Value) -> Result<()> {
        if let Some(context) = event["context"].as_str() {
            if let Some(instance) = self.instances.get_mut(context) {
                instance.property_inspector_open = false;
            }
        }
        Ok(())
    }

    fn handle_send_to_plugin(&mut self, event: &Value) -> Result<()> {
        let context = event["context"]
            .as_str()
            .ok_or_else(|| anyhow!("missing context"))?
            .to_string();

        let payload = &event["payload"];
        let kind = payload["type"].as_str().unwrap_or_default();

        match kind {
            "requestInit" => {
                if let Some(instance) = self.instances.get(&context) {
                    let devices = self.audio.list_devices()?;
                    self.host.send_to_property_inspector(
                        &instance.action,
                        &instance.context,
                        json!({
                            "type": "init",
                            "settings": instance.settings,
                            "devices": devices
                        }),
                    );

                    if let Err(err) = self.render_instance(&context) {
                        eprintln!("render_instance during requestInit failed: {err:#}");
                    }
                }
            }
            "refreshDevices" => {
                self.refresh_everything()?;
            }
            "saveSettings" => {
                let raw_settings: Settings = serde_json::from_value(payload["settings"].clone())
                    .context("invalid settings payload")?;

                let new_settings = self.normalize_settings(raw_settings);
                let resolved = self.resolve_device_id(&new_settings).ok();

                if let Some(instance) = self.instances.get_mut(&context) {
                    instance.settings = new_settings.clone();
                    instance.resolved_device_id = resolved;
                }

                self.rebuild_index()?;
                self.host.set_settings(&context, &new_settings);
                self.sync_required_monitors()?;
                self.render_instance(&context)?;
            }
            _ => {}
        }

        Ok(())
    }

    fn handle_did_receive_settings(&mut self, event: &Value) -> Result<()> {
        let context = event["context"]
            .as_str()
            .ok_or_else(|| anyhow!("missing context"))?
            .to_string();

        let raw_settings: Settings =
            serde_json::from_value(event["payload"]["settings"].clone()).unwrap_or_default();
        let new_settings = self.normalize_settings(raw_settings);
        let resolved = self.resolve_device_id(&new_settings).ok();

        if let Some(instance) = self.instances.get_mut(&context) {
            instance.settings = new_settings;
            instance.resolved_device_id = resolved;
        }

        self.rebuild_index()?;
        self.sync_required_monitors()?;

        if let Err(err) = self.render_instance(&context) {
            eprintln!("render_instance after didReceiveSettings failed: {err:#}");
        }

        Ok(())
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .context("CoInitializeEx failed")?;
    }

    let result = run().await;

    unsafe {
        CoUninitialize();
    }

    result
}

async fn run() -> Result<()> {
    let (host, mut inbound_events) = connect().await?;
    let (audio_tx, mut audio_rx) = mpsc::unbounded_channel::<AudioSignal>();
    let audio = AudioManager::new(audio_tx)?;
    let mut app = App::new(host, audio);

    loop {
        tokio::select! {
            maybe_audio = audio_rx.recv() => {
                let Some(audio_event) = maybe_audio else { break };
                if let Err(err) = app.handle_audio_signal(audio_event) {
                    eprintln!("handle_audio_signal failed: {err:#}");
                }
            }
            maybe_event = inbound_events.recv() => {
                let Some(event) = maybe_event else { break };

                let event_name = event["event"].as_str().unwrap_or_default();

                let result = match event_name {
                    "willAppear" => app.handle_will_appear(&event),
                    "willDisappear" => app.handle_will_disappear(&event),
                    "keyUp" => app.handle_key_up(&event),
                    "dialRotate" => app.handle_dial_rotate(&event),
                    "dialUp" => app.handle_dial_up(&event),
                    "dialDown" => Ok(()),
                    "propertyInspectorDidAppear" => app.handle_pi_appear(&event),
                    "propertyInspectorDidDisappear" => app.handle_pi_disappear(&event),
                    "sendToPlugin" => app.handle_send_to_plugin(&event),
                    "didReceiveSettings" => app.handle_did_receive_settings(&event),
                    _ => Ok(()),
                };

                if let Err(err) = result {
                    eprintln!("event handler failed for '{event_name}': {err:#}");
                }
            }
        }
    }

    Ok(())
}