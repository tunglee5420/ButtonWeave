use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ScrollDirection {
    Left,
    Right,
}

impl ScrollDirection {
    pub fn label(self) -> &'static str {
        match self {
            ScrollDirection::Left => "向左滚动",
            ScrollDirection::Right => "向右滚动",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Action {
    Keystroke {
        code: String,
        #[serde(default)]
        modifiers: Vec<String>,
        #[serde(default)]
        label: String,
    },
    OpenApp {
        target: String,
        #[serde(default)]
        label: String,
    },
    OpenUrl {
        target: String,
        #[serde(default)]
        label: String,
    },
    /// Toggle the main wheel between ratchet (damped) and free-spinning mode
    /// using the mouse's SMART_SHIFT feature.
    ToggleSmartShift,
    /// Scroll the page or list horizontally. On a thumb-wheel direction the
    /// scroll is continuous (one synthesized horizontal scroll per HID++ delta);
    /// on a regular button each press scrolls a fixed number of lines.
    ScrollHorizontal {
        direction: ScrollDirection,
        #[serde(default)]
        label: String,
    },
    DoubleClick,
    None,
}

impl Action {
    pub fn label(&self) -> String {
        match self {
            Action::Keystroke { label, .. } => {
                if label.is_empty() {
                    "快捷键".to_string()
                } else {
                    label.clone()
                }
            }
            Action::OpenApp { target, .. } => format!("打开 {target}"),
            Action::OpenUrl { target, .. } => format!("打开 {target}"),
            Action::ToggleSmartShift => "切换主滚轮阻尼".to_string(),
            Action::ScrollHorizontal { direction, .. } => direction.label().to_string(),
            Action::DoubleClick => "双击左键".to_string(),
            Action::None => "无操作".to_string(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MappingRecord {
    pub action: Action,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub double_action: Option<Action>,
    /// A double-only mapping stores a no-op placeholder in `action`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub double_only: bool,
    // Read legacy files, but never reuse a previous session's device settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_mapping_flags: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_mapped_to: Option<u16>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct PersistedConfig {
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub mappings: BTreeMap<String, MappingRecord>,
    #[serde(default)]
    pub launch_at_login: bool,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BatteryView {
    pub percent: Option<u8>,
    pub status: String,
    pub charging: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ControlView {
    pub index: u8,
    pub cid: u16,
    pub cid_hex: String,
    pub task_id: u16,
    pub name: String,
    pub role: String,
    pub slot: String,
    pub flags: u16,
    pub flags_list: Vec<String>,
    pub divertable: bool,
    pub virtual_key: bool,
    pub reserved: bool,
    pub manageable: bool,
    pub mapping_flags: u16,
    pub mapped_to: u16,
    pub diverted: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FirmwareView {
    pub name: String,
    pub connection: String,
    pub protocol: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceView {
    pub name: String,
    pub vendor_id: u16,
    pub product_id: u16,
    pub transport: String,
    pub device_index: u8,
    pub battery: BatteryView,
    pub firmware: Option<String>,
    pub protocol_version: String,
    pub controls: Vec<ControlView>,
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PermissionView {
    /// 0 = granted, 1 = denied, 2 = unknown (IOHIDAccessType)
    pub listen_access: u32,
    pub listen_granted: bool,
    pub accessibility: bool,
    pub post_events: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MappingView {
    pub cid: u16,
    pub cid_hex: String,
    pub name: String,
    pub role: String,
    pub slot: String,
    pub action: Action,
    pub double_action: Option<Action>,
    pub single_configured: bool,
    pub active: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub time_ms: u64,
    pub level: String,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeView {
    pub last_event: Option<String>,
    pub last_action: Option<String>,
    pub last_error: Option<String>,
    pub last_event_ms: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    pub launch_at_login: bool,
    pub config_path: String,
}

#[derive(Clone, Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ThumbWheelView {
    pub available: bool,
    pub diverted: bool,
    pub inverted: bool,
    pub applied: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStateView {
    pub app_version: String,
    pub connected: bool,
    pub connecting: bool,
    pub device: Option<DeviceView>,
    pub permissions: PermissionView,
    pub mappings: Vec<MappingView>,
    pub runtime: RuntimeView,
    pub settings: SettingsView,
    pub thumbwheel: ThumbWheelView,
    pub logs: Vec<LogEntry>,
    pub notice: Option<String>,
}
