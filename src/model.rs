use serde::{Deserialize, Serialize};

pub const ACTION_UUID: &str = "com.example.windowssoundmonitor.v2.endpointvolume";
pub const ENCODER_ACTION_UUID: &str = "com.example.windowssoundmonitor.v2.encodervolume";
pub const DEFAULT_DEVICE_SENTINEL: &str = "__DEFAULT_ENDPOINT__";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ClickBehavior {
    ToggleMute,
    SetDefaultOutput,
}
impl Default for ClickBehavior {
    fn default() -> Self {
        Self::ToggleMute
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DeviceFlow {
    Render,
    Capture,
}
impl Default for DeviceFlow {
    fn default() -> Self {
        Self::Render
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TextPosition {
    Top,
    Middle,
    Bottom,
}
impl Default for TextPosition {
    fn default() -> Self {
        Self::Middle
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VisualizationStyle {
    Bars,
    FillLines,
    VerticalLines,
}
impl Default for VisualizationStyle {
    fn default() -> Self {
        Self::Bars
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub device_id: String,
    pub device_flow: DeviceFlow,
    pub label: String,

    pub show_bars: bool,
    pub show_device_label: bool,
    pub show_percent: bool,
    pub show_status: bool,
    pub show_action_hint: bool,

    pub device_label_font_size: u8,
    pub percent_font_size: u8,
    pub status_font_size: u8,
    pub action_hint_font_size: u8,

    pub device_label_position: TextPosition,
    pub percent_position: TextPosition,
    pub status_position: TextPosition,
    pub action_hint_position: TextPosition,

    pub visualization_style: VisualizationStyle,

    pub background_color: String,
    pub visual_color_normal: String,
    pub visual_color_muted: String,
    pub default_border_color: String,
    pub show_default_border: bool,

    pub follow_default: bool,
    pub click_behavior: ClickBehavior,
	pub volume_step: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            device_id: DEFAULT_DEVICE_SENTINEL.to_string(),
            device_flow: DeviceFlow::Render,
            label: String::new(),

            show_bars: true,
            show_device_label: true,
            show_percent: true,
            show_status: true,
            show_action_hint: true,

            device_label_font_size: 7,
            percent_font_size: 18,
            status_font_size: 6,
            action_hint_font_size: 5,

            device_label_position: TextPosition::Top,
            percent_position: TextPosition::Middle,
            status_position: TextPosition::Bottom,
            action_hint_position: TextPosition::Bottom,

            visualization_style: VisualizationStyle::Bars,

            background_color: "#0f172a".to_string(),
            visual_color_normal: "#22c55e".to_string(),
            visual_color_muted: "#ef4444".to_string(),
            default_border_color: "#3b82f6".to_string(),
            show_default_border: false,

            follow_default: true,
            click_behavior: ClickBehavior::ToggleMute,
			volume_step: 2,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub flow: DeviceFlow,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceSnapshot {
    pub id: String,
    pub name: String,
    pub percent: u8,
    pub muted: bool,
    pub is_default: bool,
    pub flow: DeviceFlow,
}

#[derive(Debug, Clone)]
pub struct InstanceState {
    pub action: String,
    pub context: String,
    pub settings: Settings,
    pub property_inspector_open: bool,
    pub resolved_device_id: Option<String>,
}

#[derive(Debug, Clone)]
pub enum AudioSignal {
    EndpointChanged {
        device_id: String,
        percent: u8,
        muted: bool,
    },
    DeviceTopologyChanged,
    DefaultChanged,
}