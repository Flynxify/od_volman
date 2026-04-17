use anyhow::{anyhow, Context, Result};
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use tokio::sync::mpsc;
use tokio_tungstenite::{connect_async, tungstenite::Message};

pub fn parse_cli_args() -> HashMap<String, String> {
    let mut map = HashMap::new();
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let mut i = 0;

    while i + 1 < args.len() {
        if args[i].starts_with('-') {
            map.insert(
                args[i].trim_start_matches('-').to_string(),
                args[i + 1].clone(),
            );
            i += 2;
        } else {
            i += 1;
        }
    }

    map
}

#[derive(Clone)]
pub struct Host {
    tx: mpsc::UnboundedSender<Value>,
}

impl Host {
    pub fn new(tx: mpsc::UnboundedSender<Value>) -> Self {
        Self { tx }
    }

    pub fn send(&self, payload: Value) {
        if let Err(err) = self.tx.send(payload) {
            eprintln!("Host::send failed: {err}");
        }
    }

    pub fn set_title(&self, context: &str, title: String) {
        self.send(json!({
            "event": "setTitle",
            "context": context,
            "payload": {
                "title": title,
                "target": 0
            }
        }));
    }

    pub fn set_image(&self, context: &str, image_data_url: String) {
        self.send(json!({
            "event": "setImage",
            "context": context,
            "payload": {
                "image": image_data_url,
                "target": 0
            }
        }));
    }

    pub fn set_settings<T: Serialize>(&self, context: &str, settings: &T) {
        self.send(json!({
            "event": "setSettings",
            "context": context,
            "payload": settings
        }));
    }

    pub fn send_to_property_inspector(&self, action: &str, context: &str, payload: Value) {
        self.send(json!({
            "event": "sendToPropertyInspector",
            "action": action,
            "context": context,
            "payload": payload
        }));
    }

    pub fn show_alert(&self, context: &str) {
        self.send(json!({
            "event": "showAlert",
            "context": context
        }));
    }

    pub fn show_ok(&self, context: &str) {
        self.send(json!({
            "event": "showOk",
            "context": context
        }));
    }
}

pub async fn connect() -> Result<(Host, tokio::sync::mpsc::UnboundedReceiver<Value>)> {
    let args = parse_cli_args();

    let port = args
        .get("port")
        .ok_or_else(|| anyhow!("missing -port"))?
        .clone();

    let plugin_uuid = args
        .get("pluginUUID")
        .ok_or_else(|| anyhow!("missing -pluginUUID"))?
        .clone();

    let register_event = args
        .get("registerEvent")
        .cloned()
        .unwrap_or_else(|| "registerPlugin".to_string());

    let ws_url = format!("ws://127.0.0.1:{port}");
    let (ws_stream, _) = connect_async(&ws_url)
        .await
        .with_context(|| format!("failed to connect to websocket {ws_url}"))?;

    let (mut ws_write, mut ws_read) = ws_stream.split();

    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Value>();
    let (in_tx, in_rx) = mpsc::unbounded_channel::<Value>();

    let host = Host::new(out_tx.clone());

    host.send(json!({
        "event": register_event,
        "uuid": plugin_uuid
    }));

    tokio::spawn(async move {
        while let Some(payload) = out_rx.recv().await {
            if ws_write
                .send(Message::Text(payload.to_string().into()))
                .await
                .is_err()
            {
                eprintln!("websocket write failed; stopping outbound loop");
                break;
            }
        }
    });

    tokio::spawn(async move {
        while let Some(result_msg) = ws_read.next().await {
            let Ok(msg) = result_msg else {
                eprintln!("websocket read failed; stopping inbound loop");
                break;
            };

            if let Message::Text(text) = msg {
                match serde_json::from_str::<Value>(&text) {
                    Ok(value) => {
                        if let Err(err) = in_tx.send(value) {
                            eprintln!("failed to forward inbound websocket message: {err}");
                            break;
                        }
                    }
                    Err(err) => {
                        eprintln!("invalid inbound JSON from host: {err}");
                    }
                }
            }
        }
    });

    Ok((host, in_rx))
}