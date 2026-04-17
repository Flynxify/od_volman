use std::collections::HashMap;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};

use crate::model::{ClickBehavior, DeviceFlow, DeviceSnapshot, Settings, TextPosition, VisualizationStyle};

pub fn build_title(_: &str, _: Option<&DeviceSnapshot>, _: &Settings) -> String {
    String::new()
}

#[derive(Clone)]
struct TextItem {
    text: String,
    position: TextPosition,
    font_size: u8,
    fill: String,
    font_weight: u16,
}

enum Zone {
    Top,
    Middle,
    Bottom,
}

pub fn build_image(label: &str, snapshot: &DeviceSnapshot, settings: &Settings) -> String {
    let p = snapshot.percent.min(100);
    let bg = safe_color(&settings.background_color, "#0f172a");

    let visual = if settings.show_bars {
        match settings.visualization_style {
            VisualizationStyle::Bars => build_bars_visual(p, snapshot, settings),
            VisualizationStyle::FillLines => build_fill_lines_visual(p, snapshot, settings),
            VisualizationStyle::VerticalLines => build_vertical_lines_visual(p, snapshot, settings),
        }
    } else {
        String::new()
    };

    let status = if snapshot.is_default && snapshot.muted {
        "DEFAULT • MUTED"
    } else if snapshot.muted {
        "MUTED"
    } else if snapshot.is_default {
        "DEFAULT"
    } else {
        ""
    };

    let action = match settings.click_behavior {
        ClickBehavior::ToggleMute => "Mute",
        ClickBehavior::SetDefaultOutput => "Set Default",
    };

    let status_color = if snapshot.muted {
        "#fecaca"
    } else if snapshot.is_default {
        "#bfdbfe"
    } else {
        "#cbd5e1"
    };

    let mut items = Vec::<TextItem>::new();

    if settings.show_device_label {
        items.push(TextItem {
            text: esc(label),
            position: settings.device_label_position.clone(),
            font_size: settings.device_label_font_size.max(4),
            fill: "#e5e7eb".into(),
            font_weight: 600,
        });
    }

    if settings.show_percent {
        items.push(TextItem {
            text: format!("{}%", p),
            position: settings.percent_position.clone(),
            font_size: settings.percent_font_size.max(6),
            fill: "#ffffff".into(),
            font_weight: 800,
        });
    }

    if settings.show_status && !status.is_empty() {
        items.push(TextItem {
            text: esc(status),
            position: settings.status_position.clone(),
            font_size: settings.status_font_size.max(4),
            fill: status_color.into(),
            font_weight: 700,
        });
    }

    if settings.show_action_hint {
        items.push(TextItem {
            text: esc(action),
            position: settings.action_hint_position.clone(),
            font_size: settings.action_hint_font_size.max(4),
            fill: "#94a3b8".into(),
            font_weight: 600,
        });
    }

    let border = if snapshot.is_default && settings.show_default_border {
        build_border_overlay(safe_color(&settings.default_border_color, "#3b82f6"))
    } else {
        String::new()
    };

    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64">
<rect width="64" height="64" fill="{}"/>
{}{}{}
</svg>"##,
        esc(bg),
        visual,
        layout_text_items(&items),
        border
    );

    format!("data:image/svg+xml;base64,{}", BASE64.encode(svg))
}

pub fn build_encoder_image(label: &str, snapshot: &DeviceSnapshot, _settings: &Settings) -> String {
    let flow = match snapshot.flow {
        DeviceFlow::Render => "Playback",
        DeviceFlow::Capture => "Capture",
    };

    let status = if snapshot.muted {
        "Muted"
    } else if snapshot.is_default {
        "Default"
    } else {
        flow
    };

    let items = vec![
        TextItem {
            text: esc(label),
            position: TextPosition::Top,
            font_size: 8,
            fill: "#e5e7eb".into(),
            font_weight: 700,
        },
        TextItem {
            text: format!("{}%", snapshot.percent.min(100)),
            position: TextPosition::Middle,
            font_size: 18,
            fill: "#ffffff".into(),
            font_weight: 800,
        },
        TextItem {
            text: esc(status),
            position: TextPosition::Bottom,
            font_size: 6,
            fill: "#94a3b8".into(),
            font_weight: 600,
        },
    ];

    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64">
<rect width="64" height="64" fill="#0f172a"/>
{}
</svg>"##,
        layout_text_items(&items)
    );

    format!("data:image/svg+xml;base64,{}", BASE64.encode(svg))
}

pub fn build_unavailable_image(label: &str, settings: &Settings, reason: &str) -> String {
    let bg = safe_color(&settings.background_color, "#0f172a");

    let items = vec![
        TextItem {
            text: esc(label),
            position: TextPosition::Top,
            font_size: settings.device_label_font_size.max(5),
            fill: "#e5e7eb".into(),
            font_weight: 700,
        },
        TextItem {
            text: "N/A".to_string(),
            position: TextPosition::Middle,
            font_size: 18,
            fill: "#fca5a5".into(),
            font_weight: 800,
        },
        TextItem {
            text: esc(reason),
            position: TextPosition::Bottom,
            font_size: 5,
            fill: "#cbd5e1".into(),
            font_weight: 600,
        },
    ];

    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 64 64">
<rect width="64" height="64" fill="{}"/>
<rect x="6" y="6" width="52" height="52" rx="10" fill="none" stroke="#7f1d1d" stroke-width="2"/>
<path d="M20 20 L44 44 M44 20 L20 44" stroke="#ef4444" stroke-width="3" stroke-linecap="round"/>
{}
</svg>"##,
        esc(bg),
        layout_text_items(&items)
    );

    format!("data:image/svg+xml;base64,{}", BASE64.encode(svg))
}

fn build_border_overlay(color: &str) -> String {
    format!(
        r##"<rect x="0.5" y="0.5" width="63" height="63"
            fill="none"
            stroke="{}"
            stroke-width="2"
            shape-rendering="crispEdges"/>"##,
        esc(color)
    )
}

fn layout_text_items(items: &[TextItem]) -> String {
    let mut grouped: HashMap<&'static str, Vec<&TextItem>> = HashMap::new();

    for item in items {
        grouped.entry(key(&item.position)).or_default().push(item);
    }

    let mut out = String::new();
    out.push_str(&layout_zone(grouped.get("top"), Zone::Top));
    out.push_str(&layout_zone(grouped.get("middle"), Zone::Middle));
    out.push_str(&layout_zone(grouped.get("bottom"), Zone::Bottom));
    out
}

fn layout_zone(items: Option<&Vec<&TextItem>>, zone: Zone) -> String {
    let Some(items) = items else {
        return String::new();
    };
    if items.is_empty() {
        return String::new();
    }

    let heights: Vec<f32> = items
        .iter()
        .map(|i| (i.font_size as f32 * 1.1).max(6.0))
        .collect();

    let total: f32 = heights.iter().sum();

    let mut out = String::new();

    let mut cursor = match zone {
        Zone::Top => 4.0,
        Zone::Middle => 32.0 - total / 2.0,
        Zone::Bottom => 60.0 - total,
    };

    for (idx, item) in items.iter().enumerate() {
        let h = heights[idx];

        let y = match zone {
            Zone::Top => cursor,
            Zone::Middle => {
                if items.len() == 1 {
                    32.0
                } else {
                    cursor + h / 2.0
                }
            }
            Zone::Bottom => cursor + h / 2.0,
        };

        let baseline = match zone {
            Zone::Top => "hanging",
            Zone::Middle | Zone::Bottom => "central",
        };

        out.push_str(&format!(
            r#"<text x="32" y="{:.2}" text-anchor="middle" dominant-baseline="{}"
fill="{}" font-family="Segoe UI, Arial, sans-serif"
font-size="{}" font-weight="{}">{}</text>"#,
            y, baseline, item.fill, item.font_size, item.font_weight, item.text
        ));

        cursor += h;
    }

    out
}

fn key(position: &TextPosition) -> &'static str {
    match position {
        TextPosition::Top => "top",
        TextPosition::Middle => "middle",
        TextPosition::Bottom => "bottom",
    }
}

fn active_color<'a>(snapshot: &DeviceSnapshot, settings: &'a Settings) -> &'a str {
    if snapshot.muted {
        safe_color(&settings.visual_color_muted, "#ef4444")
    } else {
        safe_color(&settings.visual_color_normal, "#22c55e")
    }
}

fn build_bars_visual(percent: u8, snapshot: &DeviceSnapshot, settings: &Settings) -> String {
    let total = 10usize;
    let active = ((percent as f32 / 100.0) * total as f32).round() as usize;

    let bar_w = 4.0f32;
    let gap = 2.0f32;
    let left = (64.0 - (total as f32 * bar_w + (total as f32 - 1.0) * gap)) / 2.0;

    let mut out = String::new();

    for i in 0..total {
        if i < active {
            let x = left + i as f32 * (bar_w + gap);
            let h = 6.0 + i as f32 * 3.5;
            let y = 64.0 - h;

            out.push_str(&format!(
                r#"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" rx="1.2" fill="{}"/>"#,
                x, y, bar_w, h, active_color(snapshot, settings)
            ));
        }
    }

    out
}

fn build_fill_lines_visual(percent: u8, snapshot: &DeviceSnapshot, settings: &Settings) -> String {
    let rows = 24usize;
    let active = ((percent as f32 / 100.0) * rows as f32).round() as usize;
    let row_h = 64.0 / rows as f32;

    let mut out = String::new();

    for i in 0..rows {
        if i < active {
            let y = 64.0 - (i + 1) as f32 * row_h;
            out.push_str(&format!(
                r#"<rect x="0" y="{:.2}" width="64" height="{:.2}" fill="{}" fill-opacity="0.85"/>"#,
                y, row_h + 0.1, active_color(snapshot, settings)
            ));
        }
    }

    out
}

fn build_vertical_lines_visual(
    percent: u8,
    snapshot: &DeviceSnapshot,
    settings: &Settings,
) -> String {
    let cols = 24usize;
    let active = ((percent as f32 / 100.0) * cols as f32).round() as usize;
    let col_w = 64.0 / cols as f32;

    let mut out = String::new();

    for i in 0..cols {
        if i < active {
            let x = i as f32 * col_w;
            out.push_str(&format!(
                r#"<rect x="{:.2}" y="0" width="{:.2}" height="64" fill="{}" fill-opacity="0.85"/>"#,
                x, col_w + 0.1, active_color(snapshot, settings)
            ));
        }
    }

    out
}

fn safe_color<'a>(value: &'a str, fallback: &'a str) -> &'a str {
    let bytes = value.as_bytes();
    if bytes.len() == 7
        && bytes[0] == b'#'
        && bytes[1..].iter().all(|b| b.is_ascii_hexdigit())
    {
        value
    } else {
        fallback
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}