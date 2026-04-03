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
use crate::model::{AudioSignal, ClickBehavior, DeviceFlow, InstanceState, Settings, ACTION_UUID, DEFAULT_DEVICE_SENTINEL};
use crate::opendeck::{connect, Host};
use crate::render::{build_image, build_title};

struct App {
    host: Host,
    audio: AudioManager,
    instances: HashMap<String, InstanceState>,
}

impl App {
    fn new(host: Host, audio: AudioManager) -> Self {
        Self { host, audio, instances: HashMap::new() }
    }

    fn normalize_settings(&self, mut settings: Settings) -> Settings {
        if settings.device_id != DEFAULT_DEVICE_SENTINEL {
            settings.follow_default = false;
        }
        if settings.click_behavior == ClickBehavior::SetDefaultOutput && settings.device_flow == DeviceFlow::Capture {
            settings.click_behavior = ClickBehavior::ToggleMute;
        }
        settings
    }

    fn resolve_device_id(&self, settings: &Settings) -> Result<String> {
        if settings.follow_default || settings.device_id == DEFAULT_DEVICE_SENTINEL {
            self.audio.default_device_id(settings.device_flow.clone()).context("could not resolve default endpoint")
        } else {
            Ok(settings.device_id.clone())
        }
    }

    fn display_label(&self, settings: &Settings, fallback_name: &str) -> String {
        if !settings.label.trim().is_empty() { settings.label.trim().to_string() } else { fallback_name.to_string() }
    }

    fn render_instance(&mut self, context: &str) -> Result<()> {
        let instance = self.instances.get(context).cloned().ok_or_else(|| anyhow!("unknown instance context: {context}"))?;
        let resolved_id = self.resolve_device_id(&instance.settings)?;
        self.audio.ensure_endpoint_monitor(&resolved_id)?;
        let snapshot = self.audio.snapshot_for(&resolved_id)?;
        let label = self.display_label(&instance.settings, &snapshot.name);
        self.host.set_title(context, build_title(&label, &snapshot, &instance.settings));
        self.host.set_image(context, build_image(&label, &snapshot, &instance.settings));
        if instance.property_inspector_open {
            self.host.send_to_property_inspector(&instance.action, &instance.context, json!({
                "type": "currentState",
                "snapshot": {
                    "deviceId": snapshot.id,
                    "name": snapshot.name,
                    "percent": snapshot.percent,
                    "muted": snapshot.muted,
                    "isDefault": snapshot.is_default,
                    "flow": snapshot.flow
                }
            }));
        }
        Ok(())
    }

    fn sync_required_monitors(&self) -> Result<()> {
        let mut required = HashSet::new();
        for instance in self.instances.values() {
            required.insert(self.resolve_device_id(&instance.settings)?);
        }
        self.audio.retain_monitors(&required)?;
        Ok(())
    }

    fn broadcast_device_list(&self) -> Result<()> {
        let devices = self.audio.list_devices()?;
        for instance in self.instances.values() {
            if instance.property_inspector_open {
                self.host.send_to_property_inspector(&instance.action, &instance.context, json!({"type":"deviceList","devices":devices}));
            }
        }
        Ok(())
    }

    fn handle_audio_signal(&mut self, signal: AudioSignal) -> Result<()> {
        match signal {
            AudioSignal::EndpointChanged { device_id, percent, muted } => {
                self.audio.update_cached_state(&device_id, percent, muted);
                let contexts: Vec<String> = self.instances.iter().filter_map(|(ctx, state)| {
                    let resolved = self.resolve_device_id(&state.settings).ok()?;
                    if resolved == device_id { Some(ctx.clone()) } else { None }
                }).collect();
                for context in contexts { let _ = self.render_instance(&context); }
            }
            AudioSignal::DeviceTopologyChanged | AudioSignal::DefaultChanged => {
                self.audio.refresh_device_cache()?;
                self.broadcast_device_list()?;
                let contexts: Vec<String> = self.instances.keys().cloned().collect();
                for context in contexts { let _ = self.render_instance(&context); }
                self.sync_required_monitors()?;
            }
        }
        Ok(())
    }

    fn handle_will_appear(&mut self, event: &Value) -> Result<()> {
        let context = event["context"].as_str().ok_or_else(|| anyhow!("missing context"))?.to_string();
        let action = event["action"].as_str().unwrap_or(ACTION_UUID).to_string();
        let settings: Settings = serde_json::from_value(event["payload"]["settings"].clone()).unwrap_or_default();
        self.instances.insert(context.clone(), InstanceState {
            action,
            context: context.clone(),
            settings: self.normalize_settings(settings),
            property_inspector_open: false,
        });
        self.sync_required_monitors()?;
        self.render_instance(&context)?;
        Ok(())
    }

    fn handle_will_disappear(&mut self, event: &Value) -> Result<()> {
        if let Some(context) = event["context"].as_str() {
            self.instances.remove(context);
            self.sync_required_monitors()?;
        }
        Ok(())
    }

    fn handle_key_up(&mut self, event: &Value) -> Result<()> {
        let context = event["context"].as_str().ok_or_else(|| anyhow!("missing context"))?;
        let instance = self.instances.get(context).cloned().ok_or_else(|| anyhow!("unknown instance"))?;
        match instance.settings.click_behavior {
            ClickBehavior::ToggleMute => {
                let device_id = self.resolve_device_id(&instance.settings)?;
                self.audio.toggle_mute(&device_id)?;
                self.host.show_ok(context);
            }
            ClickBehavior::SetDefaultOutput => {
                if instance.settings.device_flow == DeviceFlow::Capture || instance.settings.device_id == DEFAULT_DEVICE_SENTINEL {
                    self.host.show_alert(context);
                    return Ok(());
                }
                self.audio.set_default_render_device(&instance.settings.device_id)?;
                self.host.show_ok(context);
            }
        }
        Ok(())
    }

    fn handle_pi_appear(&mut self, event: &Value) -> Result<()> {
        let context = event["context"].as_str().ok_or_else(|| anyhow!("missing context"))?;
        if let Some(instance) = self.instances.get_mut(context) {
            instance.property_inspector_open = true;
            let devices = self.audio.list_devices()?;
            self.host.send_to_property_inspector(&instance.action, &instance.context, json!({"type":"init","settings":instance.settings,"devices":devices}));
            let _ = self.render_instance(context);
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
        let context = event["context"].as_str().ok_or_else(|| anyhow!("missing context"))?.to_string();
        let payload = &event["payload"];
        let kind = payload["type"].as_str().unwrap_or_default();
        match kind {
            "requestInit" => {
                if let Some(instance) = self.instances.get(&context) {
                    let devices = self.audio.list_devices()?;
                    self.host.send_to_property_inspector(&instance.action, &instance.context, json!({"type":"init","settings":instance.settings,"devices":devices}));
                    let _ = self.render_instance(&context);
                }
            }
            "refreshDevices" => {
                self.audio.refresh_device_cache()?;
                self.broadcast_device_list()?;
            }
            "saveSettings" => {
                let raw_settings: Settings = serde_json::from_value(payload["settings"].clone()).context("invalid settings payload")?;
                let new_settings = self.normalize_settings(raw_settings);
                if let Some(instance) = self.instances.get_mut(&context) {
                    instance.settings = new_settings.clone();
                    self.host.set_settings(&context, &new_settings);
                    self.sync_required_monitors()?;
                    self.render_instance(&context)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().context("CoInitializeEx failed")?; }
    let result = run().await;
    unsafe { CoUninitialize(); }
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
                let _ = app.handle_audio_signal(audio_event);
            }
            maybe_event = inbound_events.recv() => {
                let Some(event) = maybe_event else { break };
                let event_name = event["event"].as_str().unwrap_or_default();
                match event_name {
                    "willAppear" => { let _ = app.handle_will_appear(&event); }
                    "willDisappear" => { let _ = app.handle_will_disappear(&event); }
                    "keyUp" => { let _ = app.handle_key_up(&event); }
                    "propertyInspectorDidAppear" => { let _ = app.handle_pi_appear(&event); }
                    "propertyInspectorDidDisappear" => { let _ = app.handle_pi_disappear(&event); }
                    "sendToPlugin" => { let _ = app.handle_send_to_plugin(&event); }
                    "didReceiveSettings" => {}
                    _ => {}
                }
            }
        }
    }
    Ok(())
}
