//! HID++ 2.0 protocol helpers for Logitech MX Master 3, 3S, and 4.
//! Transport (IOHIDManager) lives in `iohid.rs`.

pub use crate::iohid::{HidEvent, Hidpp};

pub const LOGI_VID: u16 = 0x046d;
pub const MX_MASTER_3_PID: u16 = 0xb023;
pub const MX_MASTER_3S_PID: u16 = 0xb034;
pub const MX_MASTER_4_PID: u16 = 0xb042;
pub const SUPPORTED_PRODUCT_IDS: [u16; 3] = [MX_MASTER_3_PID, MX_MASTER_3S_PID, MX_MASTER_4_PID];
pub const VENDOR_USAGE_PAGE: u16 = 0xff43;
pub const VENDOR_USAGE: u16 = 0x0202;

pub const FEAT_ROOT: u16 = 0x0000;
pub const FEAT_FEATURE_SET: u16 = 0x0001;
pub const FEAT_DEVICE_FW_VERSION: u16 = 0x0003;
pub const FEAT_DEVICE_NAME: u16 = 0x0005;
pub const FEAT_DEVICE_FRIENDLY_NAME: u16 = 0x0007;
pub const FEAT_BATTERY_STATUS: u16 = 0x1000;
pub const FEAT_BATTERY_VOLTAGE: u16 = 0x1001;
pub const FEAT_UNIFIED_BATTERY: u16 = 0x1004;
pub const FEAT_REPROG_CONTROLS_V4: u16 = 0x1b04;
pub const FEAT_SMART_SHIFT: u16 = 0x2110;
pub const FEAT_HIRES_WHEEL: u16 = 0x2121;
pub const FEAT_THUMB_WHEEL: u16 = 0x2150;
pub const FEAT_ADJUSTABLE_DPI: u16 = 0x2201;

#[derive(Clone, Debug)]
pub struct RawControl {
    pub index: u8,
    pub cid: u16,
    pub task_id: u16,
    pub flags: u16,
    pub pos: u8,
    pub group: u8,
    pub group_mask: u8,
    pub mapping_flags: u16,
    pub mapped_to: u16,
}

impl RawControl {
    pub fn is_divertable(&self) -> bool {
        self.flags & 0x0020 != 0
    }
    pub fn is_virtual(&self) -> bool {
        self.flags & 0x0080 != 0
    }
    pub fn is_persistently_divertable(&self) -> bool {
        self.flags & 0x0040 != 0
    }
    pub fn is_reprogrammable(&self) -> bool {
        self.flags & 0x0010 != 0
    }
    pub fn is_diverted(&self) -> bool {
        self.mapping_flags & 0x0001 != 0
    }
}

#[derive(Clone, Debug)]
pub struct DeviceMeta {
    pub name: String,
    pub firmware: Option<String>,
    pub battery_percent: Option<u8>,
    pub battery_status: String,
    pub charging: bool,
}

pub struct DeviceSession {
    pub features: std::collections::BTreeMap<u16, u8>,
}

impl DeviceSession {
    pub fn discover(transport: &Hidpp) -> Result<Self, String> {
        let mut features = std::collections::BTreeMap::new();
        features.insert(FEAT_ROOT, 0u8);
        let reply = transport.request(FEAT_ROOT as u8, 0x00, &FEAT_FEATURE_SET.to_be_bytes())?;
        let fs_index = *reply
            .first()
            .ok_or_else(|| "设备没有返回功能表索引".to_string())?;
        if fs_index == 0 {
            return Err("设备的 HID++ 2.0 功能表不可用".to_string());
        }
        let count_reply = transport.request(fs_index, 0x00, &[])?;
        let count = *count_reply
            .first()
            .ok_or_else(|| "设备没有返回功能数量".to_string())? as usize;
        for idx in 1..=count.min(64) {
            match transport.request(fs_index, 0x10, &[idx as u8]) {
                Ok(r) if r.len() >= 2 => {
                    let id = u16::from_be_bytes([r[0], r[1]]);
                    features.insert(id, idx as u8);
                }
                _ => continue,
            }
        }
        eprintln!(
            "[hidpp] discovered {} features: {}",
            features.len(),
            features
                .iter()
                .map(|(id, idx)| format!("{id:04x}@{idx}"))
                .collect::<Vec<_>>()
                .join(" ")
        );
        Ok(DeviceSession { features })
    }

    pub fn index(&self, feature: u16) -> Option<u8> {
        self.features.get(&feature).copied()
    }

    pub fn read_meta(&self, transport: &Hidpp) -> DeviceMeta {
        let name = read_device_name(transport, &self.features)
            .unwrap_or_else(|| product_name(transport.product_id()).to_string());
        let firmware = read_firmware(transport, &self.features);
        let (battery_percent, battery_status, charging) = read_battery(transport, &self.features);
        DeviceMeta {
            name,
            firmware,
            battery_percent,
            battery_status,
            charging,
        }
    }

    pub fn read_battery(&self, transport: &Hidpp) -> (Option<u8>, String, bool) {
        read_battery(transport, &self.features)
    }

    /// A missing or mismatched reply must never be taken as proof of a native mapping.
    pub fn read_cid_reporting(&self, transport: &Hidpp, cid: u16) -> Result<(u16, u16), String> {
        let idx = self.index(FEAT_REPROG_CONTROLS_V4)
            .ok_or_else(|| "鼠标不支持按键重编程".to_string())?;
        let m = transport.request(idx, 0x20, &cid.to_be_bytes())?;
        if m.len() < 5 || m[..2] != cid.to_be_bytes() {
            return Err(format!("按键 0x{cid:04X} 的映射回复无效"));
        }
        let flags = u16::from_le_bytes([m[2], m.get(5).copied().unwrap_or(0)]);
        let target = u16::from_be_bytes([m[3], m[4]]);
        Ok((flags, if target == 0 { cid } else { target }))
    }

    pub fn read_controls(&self, transport: &Hidpp) -> Result<Vec<RawControl>, String> {
        let idx = self
            .index(FEAT_REPROG_CONTROLS_V4)
            .ok_or_else(|| "鼠标不支持 REPROG_CONTROLS_V4，无法自定义按键".to_string())?;
        let count = *transport
            .request(idx, 0x00, &[])?
            .first()
            .ok_or_else(|| "无法读取按键数量".to_string())? as usize;
        let mut out = Vec::with_capacity(count.min(64));
        for i in 0..count.min(64) {
            let r = match transport.request(idx, 0x10, &[i as u8]) {
                Ok(r) if r.len() >= 9 => r,
                _ => continue,
            };
            let cid = u16::from_be_bytes([r[0], r[1]]);
            let task_id = u16::from_be_bytes([r[2], r[3]]);
            let flags = r[4] as u16 | ((r[8] as u16) << 8);
            let pos = r[5];
            let group = r[6];
            let group_mask = r[7];
            // Some read-only controls do not implement getCidReporting. The
            // inventory is best-effort; taking ownership requires a fresh, valid read.
            let (mapping_flags, mapped_to) = self.read_cid_reporting(transport, cid)
                .unwrap_or((0, cid));
            out.push(RawControl {
                index: i as u8,
                cid,
                task_id,
                flags,
                pos,
                group,
                group_mask,
                mapping_flags,
                mapped_to,
            });
        }
        if out.is_empty() {
            return Err("无法读取设备按键信息".into());
        }
        Ok(out)
    }

    pub fn set_cid_reporting(
        &self,
        transport: &Hidpp,
        cid: u16,
        diverted: bool,
        remap: Option<u16>,
    ) -> Result<(), String> {
        let idx = self
            .index(FEAT_REPROG_CONTROLS_V4)
            .ok_or_else(|| "鼠标不支持按键重编程".to_string())?;
        let bfield: u8 = if diverted { 0x03 } else { 0x02 };
        let cid_bytes = cid.to_be_bytes();
        let remap_bytes = remap.unwrap_or(0).to_be_bytes();
        let params = [
            cid_bytes[0],
            cid_bytes[1],
            bfield,
            remap_bytes[0],
            remap_bytes[1],
        ];
        let reply = transport.request(idx, 0x30, &params)?;
        if reply.get(..5) != Some(&params[..]) {
            return Err(format!("设备未按预期确认按键 0x{cid:04X} 的设置"));
        }
        Ok(())
    }

    /// THUMB_WHEEL (0x2150) getMode (0x10): byte 0 bit 0 = diverted to HID++
    /// notifications, byte 1 bit 0 = inverted direction.
    pub fn read_thumbwheel_mode(&self, transport: &Hidpp) -> Option<(bool, bool)> {
        let idx = self.index(FEAT_THUMB_WHEEL)?;
        let reply = transport.request(idx, 0x10, &[]).ok()?;
        if reply.len() < 2 {
            return None;
        }
        Some((reply[0] & 0x01 != 0, reply[1] & 0x01 != 0))
    }

    /// THUMB_WHEEL setMode (0x20): [diverted, inverted]. We always read the mode
    /// back because a zero-length acknowledgement alone does not prove the change.
    pub fn set_thumbwheel_mode(
        &self,
        transport: &Hidpp,
        diverted: bool,
        inverted: bool,
    ) -> Result<(), String> {
        let idx = self
            .index(FEAT_THUMB_WHEEL)
            .ok_or_else(|| "当前设备不支持拇指滚轮设置".to_string())?;
        let _ = transport.request(idx, 0x20, &[diverted as u8, inverted as u8])?;
        let mode = transport.request(idx, 0x10, &[])?;
        if mode.len() < 2
            || ((mode[0] & 0x01 != 0) != diverted)
            || ((mode[1] & 0x01 != 0) != inverted)
        {
            return Err("设备没有确认拇指滚轮设置".to_string());
        }
        Ok(())
    }
}

pub fn product_name(product_id: u16) -> &'static str {
    match product_id {
        MX_MASTER_3_PID => "MX Master 3",
        MX_MASTER_3S_PID => "MX Master 3S",
        MX_MASTER_4_PID => "MX Master 4",
        _ => "MX Master",
    }
}

/// Toggle the main MagSpeed wheel between ratchet (damped) and free-spinning
/// with SMART_SHIFT (0x2110): get = 0x00, set = 0x10, payload [mode, threshold].
/// mode 1 = free spin, mode 2 = ratchet, mode 0 = speed-controlled SmartShift.
pub fn toggle_smart_shift(transport: &Hidpp, index: u8) -> Result<String, String> {
    let before = transport.request(index, 0x00, &[])?;
    if before.len() < 2 {
        return Err("鼠标返回的滚轮阻尼状态不完整".to_string());
    }
    let mode = before[0];
    let threshold = if before[1] == 0 { 12 } else { before[1].min(50) };
    let new_mode: u8 = if mode == 1 { 2 } else { 1 };
    let _ = transport.request(index, 0x10, &[new_mode, threshold])?;
    let after = transport.request(index, 0x00, &[])?;
    if after.first().copied() != Some(new_mode) {
        return Err("设备没有确认滚轮阻尼切换".to_string());
    }
    Ok(match new_mode {
        2 => "已切换主滚轮阻尼：棘轮模式（有阻尼）".to_string(),
        _ => "已切换主滚轮阻尼：自由滚动（无阻尼）".to_string(),
    })
}

fn read_device_name(
    transport: &Hidpp,
    features: &std::collections::BTreeMap<u16, u8>,
) -> Option<String> {
    for &feature in &[FEAT_DEVICE_FRIENDLY_NAME, FEAT_DEVICE_NAME] {
        let Some(&idx) = features.get(&feature) else {
            continue;
        };
        let Ok(len_reply) = transport.request(idx, 0x00, &[]) else {
            continue;
        };
        let len = *len_reply.first()? as usize;
        if len == 0 || len > 64 {
            continue;
        }
        let mut raw = Vec::new();
        let mut guard = 0;
        while raw.len() < len && guard < 8 {
            guard += 1;
            let Ok(fragment) = transport.request(idx, 0x10, &[raw.len() as u8]) else {
                break;
            };
            if fragment.is_empty() {
                break;
            }
            let chunk = if feature == FEAT_DEVICE_FRIENDLY_NAME {
                fragment.get(1..).unwrap_or(&[])
            } else {
                &fragment[..]
            };
            let need = len - raw.len();
            raw.extend_from_slice(&chunk[..chunk.len().min(need)]);
        }
        if !raw.is_empty() {
            if let Ok(s) = String::from_utf8(raw) {
                let s = s.trim_matches('\0').trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
    }
    None
}

fn read_firmware(
    transport: &Hidpp,
    features: &std::collections::BTreeMap<u16, u8>,
) -> Option<String> {
    let &idx = features.get(&FEAT_DEVICE_FW_VERSION)?;
    let count = *transport.request(idx, 0x00, &[]).ok()?.first()? as usize;
    let mut parts = Vec::new();
    for i in 0..count.min(6) {
        let Ok(r) = transport.request(idx, 0x10, &[i as u8]) else {
            continue;
        };
        if r.len() < 8 {
            continue;
        }
        let level = r[0] & 0x0f;
        if level <= 1 {
            let name = String::from_utf8_lossy(&r[1..4]).trim_matches('\0').to_string();
            let major = r[4];
            let minor = r[5];
            let build = u16::from_be_bytes([r[6], r[7]]);
            if build > 0 {
                parts.push(format!("{name} {major:02}.{minor:02}.{build:04}"));
            } else {
                parts.push(format!("{name} {major:02}.{minor:02}"));
            }
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" / "))
    }
}

fn read_battery(
    transport: &Hidpp,
    features: &std::collections::BTreeMap<u16, u8>,
) -> (Option<u8>, String, bool) {
    if let Some(&idx) = features.get(&FEAT_UNIFIED_BATTERY) {
        if let Ok(r) = transport.request(idx, 0x10, &[]) {
            if r.len() >= 3 {
                let discharge = r[0];
                let level = r[1];
                let status = r[2];
                let percent = if discharge > 0 && discharge <= 100 {
                    Some(discharge)
                } else {
                    match level {
                        8 => Some(100),
                        4 => Some(50),
                        2 => Some(20),
                        1 => Some(5),
                        _ => None,
                    }
                };
                let (label, charging) = battery_status_label(status);
                return (percent, label.to_string(), charging);
            }
        }
    }
    if let Some(&idx) = features.get(&FEAT_BATTERY_STATUS) {
        if let Ok(r) = transport.request(idx, 0x00, &[]) {
            if r.len() >= 3 {
                let percent = if r[0] > 0 && r[0] <= 100 { Some(r[0]) } else { None };
                let (label, charging) = battery_status_label(r[2]);
                return (percent, label.to_string(), charging);
            }
        }
    }
    if let Some(&idx) = features.get(&FEAT_BATTERY_VOLTAGE) {
        if let Ok(r) = transport.request(idx, 0x00, &[]) {
            if r.len() >= 2 {
                let mv = u16::from_be_bytes([r[0], r[1]]) as f32;
                let pct = ((mv - 3400.0) / (4200.0 - 3400.0) * 100.0).clamp(0.0, 100.0) as u8;
                return (Some(pct), "电量估计".to_string(), false);
            }
        }
    }
    (None, "未知".to_string(), false)
}

fn battery_status_label(status: u8) -> (&'static str, bool) {
    match status {
        0x00 => ("放电中", false),
        0x01 => ("充电中", true),
        0x02 => ("即将充满", true),
        0x03 => ("已充满", true),
        0x04 => ("慢速充电", true),
        0x05 => ("电池异常", false),
        0x06 => ("温度异常", false),
        _ => ("状态未知", false),
    }
}

#[cfg(test)]
mod model_tests {
    use super::*;

    #[test]
    fn supported_mx_models_are_named_by_bluetooth_product_id() {
        assert_eq!(product_name(0xb023), "MX Master 3");
        assert_eq!(product_name(0xb034), "MX Master 3S");
        assert_eq!(product_name(0xb042), "MX Master 4");
    }
}
