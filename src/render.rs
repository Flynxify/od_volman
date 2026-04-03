use std::collections::HashMap;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use crate::model::{ClickBehavior, DeviceSnapshot, Settings, TextPosition, VisualizationStyle};

pub fn build_title(_: &str, _: &DeviceSnapshot, _: &Settings) -> String { String::new() }

#[derive(Clone)]
struct TextItem {
    text: String,
    position: TextPosition,
    font_size: u8,
    fill: String,
    font_weight: u16,
}

enum Zone { Top, Middle, Bottom }

pub fn build_image(label: &str, snapshot: &DeviceSnapshot, settings: &Settings) -> String {
    let p = snapshot.percent.min(100);
    let bg = match (snapshot.is_default, snapshot.muted) {
        (true, true) => &settings.bg_default_muted,
        (true, false) => &settings.bg_default_unmuted,
        (false, true) => &settings.bg_nondefault_muted,
        (false, false) => &settings.bg_nondefault_unmuted,
    };

    let visual = if settings.show_bars {
        match settings.visualization_style {
            VisualizationStyle::Bars => build_bars_visual(p),
            VisualizationStyle::FillLines => build_fill_lines_visual(p),
            VisualizationStyle::VerticalLines => build_vertical_lines_visual(p),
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

    let status_color = if snapshot.muted { "#fecaca" } else if snapshot.is_default { "#bfdbfe" } else { "#cbd5e1" };

    let mut items = Vec::<TextItem>::new();
    if settings.show_device_label {
        items.push(TextItem { text: esc(label), position: settings.device_label_position.clone(), font_size: settings.device_label_font_size.max(4), fill: "#e5e7eb".into(), font_weight: 600 });
    }
    if settings.show_percent {
        items.push(TextItem { text: format!("{}%", p), position: settings.percent_position.clone(), font_size: settings.percent_font_size.max(6), fill: "#ffffff".into(), font_weight: 800 });
    }
    if settings.show_status && !status.is_empty() {
        items.push(TextItem { text: esc(status), position: settings.status_position.clone(), font_size: settings.status_font_size.max(4), fill: status_color.into(), font_weight: 700 });
    }
    if settings.show_action_hint {
        items.push(TextItem { text: esc(action), position: settings.action_hint_position.clone(), font_size: settings.action_hint_font_size.max(4), fill: "#94a3b8".into(), font_weight: 600 });
    }

    let border = if snapshot.muted && settings.show_muted_border {
        build_border_overlay(&settings.muted_border_color)
    } else {
        String::new()
    };

    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="144" height="144" viewBox="0 0 72 72"><rect width="72" height="72" fill="{}"/>{}{}{}</svg>"##,
        esc(bg), visual, layout_text_items(&items), border
    );
    format!("data:image/svg+xml;base64,{}", BASE64.encode(svg))
}

fn build_border_overlay(color: &str) -> String {
    let c = esc(color);
    format!(
        r#"<rect x="1" y="1" width="70" height="2" fill="{}"/><rect x="1" y="69" width="70" height="2" fill="{}"/><rect x="1" y="1" width="2" height="70" fill="{}"/><rect x="69" y="1" width="2" height="70" fill="{}"/>"#,
        c, c, c, c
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
    let Some(items) = items else { return String::new() };
    if items.is_empty() { return String::new() }

    let heights: Vec<f32> = items.iter().map(|i| (i.font_size as f32 * 1.1).max(6.0)).collect();
    let total: f32 = heights.iter().sum();
    let mut out = String::new();
    let mut cursor = match zone {
        Zone::Top => 4.0,
        Zone::Middle => 36.0 - total / 2.0,
        Zone::Bottom => 68.0 - total,
    };

    for (idx, item) in items.iter().enumerate() {
        let h = heights[idx];
        let y = match zone {
            Zone::Top => cursor,
            Zone::Middle => if items.len() == 1 { 36.0 } else { cursor + h / 2.0 },
            Zone::Bottom => cursor + h / 2.0,
        };
        let baseline = match zone {
            Zone::Top => "hanging",
            Zone::Middle | Zone::Bottom => "central",
        };
        out.push_str(&format!(
            r#"<text x="36" y="{:.2}" text-anchor="middle" dominant-baseline="{}" fill="{}" font-family="Segoe UI, Arial, sans-serif" font-size="{}" font-weight="{}">{}</text>"#,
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

fn active_color() -> &'static str { "#22c55e" }
fn inactive_color() -> &'static str { "#334155" }

fn build_bars_visual(percent: u8) -> String {
    let total = 10usize;
    let active = ((percent as f32 / 100.0) * total as f32).round() as usize;
    let bar_w = 4.6f32;
    let gap = 1.8f32;
    let left = (72.0 - (total as f32 * bar_w + (total as f32 - 1.0) * gap)) / 2.0;
    let mut out = String::new();
    for i in 0..total {
        let x = left + i as f32 * (bar_w + gap);
        let h = 8.0 + i as f32 * 4.0;
        let y = 72.0 - h;
        let fill = if i < active { active_color() } else { inactive_color() };
        out.push_str(&format!(r#"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" rx="1.2" fill="{}" />"#, x, y, bar_w, h, fill));
    }
    out
}

fn build_fill_lines_visual(percent: u8) -> String {
    let rows = 24usize;
    let active = ((percent as f32 / 100.0) * rows as f32).round() as usize;
    let row_h = 72.0 / rows as f32;
    let mut out = String::new();
    for i in 0..rows {
        let y = 72.0 - (i + 1) as f32 * row_h;
        let fill = if i < active { active_color() } else { inactive_color() };
        out.push_str(&format!(r#"<rect x="0" y="{:.2}" width="72" height="{:.2}" fill="{}" />"#, y, row_h + 0.1, fill));
    }
    out
}

fn build_vertical_lines_visual(percent: u8) -> String {
    let cols = 24usize;
    let active = ((percent as f32 / 100.0) * cols as f32).round() as usize;
    let col_w = 72.0 / cols as f32;
    let mut out = String::new();
    for i in 0..cols {
        let x = i as f32 * col_w;
        let fill = if i < active { active_color() } else { inactive_color() };
        out.push_str(&format!(r#"<rect x="{:.2}" y="0" width="{:.2}" height="72" fill="{}" />"#, x, col_w + 0.1, fill));
    }
    out
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
