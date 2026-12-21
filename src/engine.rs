use crate::actions::{execute_action, post_horizontal_scroll, validate_action};
use crate::hidpp::{
    toggle_smart_shift, DeviceMeta, DeviceSession, HidEvent, Hidpp, RawControl,
    FEAT_REPROG_CONTROLS_V4, FEAT_SMART_SHIFT, FEAT_THUMB_WHEEL,
};
use crate::model::*;
use crate::permissions;
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const CID_LEFT: u16 = 0x0050;
pub const CID_RIGHT: u16 = 0x0051;
pub const CID_BACK: u16 = 0x0053;
pub const CID_FORWARD: u16 = 0x0056;
pub const CID_GESTURE: u16 = 0x00c3;
pub const CID_SMART_SHIFT: u16 = 0x00c4;
/// Synthetic control IDs used only inside ButtonWeave for the two directions of
/// the side thumb wheel (a HIRES/THUMB_WHEEL axis, not a HID++ button CID).
pub const CID_THUMB_UP: u16 = 0xff01;
pub const CID_THUMB_DOWN: u16 = 0xff02;
const DOUBLE_CLICK_INTERVAL: Duration = Duration::from_millis(300);

pub fn is_thumb_cid(cid: u16) -> bool {
    cid == CID_THUMB_UP || cid == CID_THUMB_DOWN
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn config_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home)
        .join("Library")
        .join("Application Support")
        .join("LogiMouseRust")
}

pub fn control_meta(cid: u16) -> (String, String, String) {
    match cid {
        0x0050 => ("左键".into(), "主按键 · 保留系统功能".into(), "left".into()),
        0x0051 => ("右键".into(), "上下文菜单 · 保留系统功能".into(), "right".into()),
        0x0052 => ("中键".into(), "滚轮按压".into(), "middle".into()),
        0x0053 => ("后退侧键".into(), "拇指滚轮下方 · 靠近掌心".into(), "back".into()),
        0x0056 => ("前进侧键".into(), "拇指滚轮下方 · 靠近指尖".into(), "forward".into()),
        0x00c3 => ("手势按钮".into(), "拇指托 · 下方".into(), "gesture".into()),
        0x00c4 => ("主滚轮阻尼切换键".into(), "主滚轮后方 · 棘轮 / 自由滚动".into(), "modeshift".into()),
        CID_THUMB_UP => ("拇指滚轮 · 上滚".into(), "侧面拇指滚轮 · 向上滚动".into(), "thumb_up".into()),
        CID_THUMB_DOWN => ("拇指滚轮 · 下滚".into(), "侧面拇指滚轮 · 向下滚动".into(), "thumb_down".into()),
        0x0054 => ("后退".into(), "内置导航功能".into(), "other".into()),
        0x0057 => ("前进".into(), "内置导航功能".into(), "other".into()),
        0x00c5 => ("麦克风键".into(), "设备功能键".into(), "other".into()),
        0x0059 => ("按键 6".into(), "扩展按键".into(), "other".into()),
        _ => (format!("按键 0x{cid:04X}"), "HID++ 自定义控制".into(), "other".into()),
    }
}

fn is_reserved(cid: u16) -> bool {
    cid == CID_LEFT || cid == CID_RIGHT
}

fn flags_list(flags: u16) -> Vec<String> {
    let mut out = Vec::new();
    for (bit, name) in [
        (0x0001u16, "鼠标按键"),
        (0x0002, "Fn 切换"),
        (0x0004, "非标准任务"),
        (0x0008, "Fn 敏感"),
        (0x0010, "可重新映射"),
        (0x0020, "可拦截"),
        (0x0040, "可持久拦截"),
        (0x0080, "虚拟按键"),
        (0x0100, "原始 XY"),
        (0x0200, "强制原始 XY"),
        (0x0400, "分析事件"),
        (0x0800, "原始滚轮"),
    ] {
        if flags & bit != 0 {
            out.push(name.to_string());
        }
    }
    out
}

fn battery_from_meta(meta: &DeviceMeta) -> BatteryView {
    BatteryView {
        percent: meta.battery_percent,
        status: meta.battery_status.clone(),
        charging: meta.charging,
    }
}

fn build_control_view(raw: &RawControl) -> ControlView {
    let (name, role, slot) = control_meta(raw.cid);
    let reserved = is_reserved(raw.cid);
    let manageable = raw.is_divertable() && !raw.is_virtual() && !reserved;
    ControlView {
        index: raw.index,
        cid: raw.cid,
        cid_hex: format!("0x{:04X}", raw.cid),
        task_id: raw.task_id,
        name,
        role,
        slot,
        flags: raw.flags,
        flags_list: flags_list(raw.flags),
        divertable: raw.is_divertable(),
        virtual_key: raw.is_virtual(),
        reserved,
        manageable,
        mapping_flags: raw.mapping_flags,
        mapped_to: raw.mapped_to,
        diverted: raw.is_diverted(),
    }
}

fn build_device_view(
    meta: &DeviceMeta,
    controls: &[RawControl],
    device_index: u8,
    product_id: u16,
) -> DeviceView {
    DeviceView {
        name: meta.name.clone(),
        vendor_id: 0x046d,
        product_id,
        transport: "Bluetooth 低功耗".to_string(),
        device_index,
        battery: battery_from_meta(meta),
        firmware: meta.firmware.clone(),
        protocol_version: "HID++".to_string(),
        controls: controls.iter().map(build_control_view).collect(),
    }
}

enum WorkerReport {
    Log { level: &'static str, message: String },
    Disconnected { reason: String },
}

#[derive(PartialEq)]
struct ButtonActions {
    single: Option<Action>,
    double: Option<Action>,
}

type SharedActions = Arc<RwLock<BTreeMap<u16, Arc<ButtonActions>>>>;

pub struct Engine {
    transport: Option<Arc<Hidpp>>,
    session: Option<DeviceSession>,
    raw_controls: Vec<RawControl>,
    meta: Option<DeviceMeta>,
    device: Option<DeviceView>,
    mappings: BTreeMap<u16, MappingRecord>,
    applied: HashSet<u16>,
    tw_available: bool,
    tw_diverted: bool,
    tw_inverted: bool,
    tw_applied: bool,
    shared_actions: SharedActions,
    runtime: Arc<Mutex<RuntimeView>>,
    report_tx: Sender<WorkerReport>,
    report_rx: Receiver<WorkerReport>,
    worker: Option<JoinHandle<()>>,
    logs: VecDeque<LogEntry>,
    notice: Option<String>,
    last_error: Option<String>,
    config_path: PathBuf,
    launch_agent_path: PathBuf,
    last_connect_attempt_ms: u64,
    last_battery_refresh_ms: u64,
}

impl Engine {
    pub fn new() -> Self {
        let dir = config_dir();
        let config_path = dir.join("config.json");
        let launch_agent_path = {
            let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
            PathBuf::from(home)
                .join("Library")
                .join("LaunchAgents")
                .join("com.litao.logimouse.plist")
        };
        let mut mappings = BTreeMap::new();
        if let Ok(text) = fs::read_to_string(&config_path) {
            if let Ok(cfg) = serde_json::from_str::<PersistedConfig>(&text) {
                for (k, mut v) in cfg.mappings {
                    if let Ok(cid) = u16::from_str_radix(k.trim_start_matches("0x"), 16) {
                        if is_thumb_cid(cid) || is_reserved(cid) {
                            v.double_action = None;
                        }
                        if v.double_only && v.double_action.is_none() {
                            continue;
                        }
                        mappings.insert(cid, v);
                    }
                }
            }
        }
        let shared_actions = Arc::new(RwLock::new(BTreeMap::new()));
        let (report_tx, report_rx) = mpsc::channel();
        let mut engine = Engine {
            transport: None,
            session: None,
            raw_controls: Vec::new(),
            meta: None,
            device: None,
            mappings,
            applied: HashSet::new(),
            tw_available: false,
            tw_diverted: false,
            tw_inverted: false,
            tw_applied: false,
            shared_actions,
            runtime: Arc::new(Mutex::new(RuntimeView::default())),
            report_tx,
            report_rx,
            worker: None,
            logs: VecDeque::new(),
            notice: None,
            last_error: None,
            config_path,
            launch_agent_path,
            last_connect_attempt_ms: 0,
            last_battery_refresh_ms: 0,
        };
        let mapping_count = engine.mappings.len();
        engine.log(
            "info",
            format!(
                "ButtonWeave 已启动；配置中有 {mapping_count} 个按键映射，等待连接鼠标"
            ),
        );
        engine
    }

    fn log(&mut self, level: &str, message: impl Into<String>) {
        self.logs.push_back(LogEntry {
            time_ms: now_ms(),
            level: level.to_string(),
            message: message.into(),
        });
        while self.logs.len() > 80 {
            self.logs.pop_front();
        }
    }

    fn persist(&mut self) -> Result<(), String> {
        let dir = self.config_path.parent().unwrap_or_else(|| std::path::Path::new("."));
        fs::create_dir_all(dir).map_err(|e| format!("无法创建配置目录：{e}"))?;
        let cfg = PersistedConfig {
            version: 1,
            mappings: self
                .mappings
                .iter()
                .map(|(cid, rec)| (format!("{cid:04x}"), rec.clone()))
                .collect(),
            launch_at_login: self.launch_agent_path.exists(),
        };
        let text = serde_json::to_string_pretty(&cfg).map_err(|e| format!("序列化配置失败：{e}"))?;
        let tmp = self.config_path.with_extension("json.tmp");
        fs::write(&tmp, text).map_err(|e| format!("写入配置失败：{e}"))?;
        fs::rename(&tmp, &self.config_path).map_err(|e| format!("保存配置失败：{e}"))?;
        Ok(())
    }

    pub fn view(&mut self) -> AppStateView {
        self.drain_reports();
        let permissions = permissions::snapshot();
        let mapping_views: Vec<MappingView> = self
            .mappings
            .iter()
            .map(|(cid, rec)| {
                let (name, role, slot, active, error) = if is_thumb_cid(*cid) {
                    let (name, role, slot) = control_meta(*cid);
                    let active = self.transport.is_some()
                        && self.tw_available
                        && self.tw_applied
                        && self.tw_diverted;
                    let error = if self.transport.is_none() {
                        Some("鼠标未连接".to_string())
                    } else if !self.tw_available {
                        Some("当前设备未提供拇指滚轮".to_string())
                    } else if !active {
                        Some("尚未生效，请重新选择动作".to_string())
                    } else {
                        None
                    };
                    (name, role, slot, active, error)
                } else {
                    let raw = self.raw_controls.iter().find(|c| c.cid == *cid);
                    let (name, role, slot) = match raw {
                        Some(raw) => control_meta(raw.cid),
                        None => (format!("按键 0x{cid:04X}"), "当前设备未提供".to_string(), "other".into()),
                    };
                    let active = self.applied.contains(cid) && raw.is_some_and(|r| r.is_diverted());
                    let error = if self.transport.is_none() {
                        Some("鼠标未连接".to_string())
                    } else if raw.is_none() {
                        Some("当前设备未提供此按键".to_string())
                    } else if !active {
                        Some("尚未生效，请重新选择动作".to_string())
                    } else {
                        None
                    };
                    (name, role, slot, active, error)
                };
                MappingView {
                    cid: *cid,
                    cid_hex: format!("0x{cid:04X}"),
                    name,
                    role,
                    slot,
                    action: rec.action.clone(),
                    double_action: rec.double_action.clone(),
                    single_configured: !rec.double_only,
                    active,
                    error,
                }
            })
            .collect();
        AppStateView {
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            connected: self.transport.is_some() && self.device.is_some(),
            connecting: false,
            device: self.device.clone(),
            permissions,
            mappings: mapping_views,
            runtime: self.runtime.lock().map(|r| r.clone()).unwrap_or_default(),
            settings: SettingsView {
                launch_at_login: self.launch_agent_path.exists(),
                config_path: self.config_path.to_string_lossy().to_string(),
            },
            thumbwheel: ThumbWheelView {
                available: self.tw_available,
                diverted: self.tw_diverted,
                inverted: self.tw_inverted,
                applied: self.tw_applied,
            },
            logs: self.logs.iter().cloned().collect(),
            notice: self.notice.clone(),
        }
    }

    /// Manual refresh bypasses the connection and battery polling intervals.
    pub fn refresh(&mut self, force: bool) {
        self.drain_reports();
        let perms = permissions::snapshot();
        let now = now_ms();
        if self.transport.is_none() && perms.listen_granted
            && (force || now.saturating_sub(self.last_connect_attempt_ms) > 1800)
        {
            self.connect();
            return;
        }
        if self.transport.is_some()
            && (force || now.saturating_sub(self.last_battery_refresh_ms) > 20_000)
        {
            self.last_battery_refresh_ms = now;
            if let (Some(t), Some(s)) = (&self.transport, &self.session) {
                let meta = s.read_meta(t);
                if let Some(dev) = self.device.as_mut() {
                    dev.battery = battery_from_meta(&meta);
                    if meta.firmware.is_some() {
                        dev.firmware = meta.firmware.clone();
                    }
                }
                self.meta = Some(meta);
            }
        }
    }

    pub fn connect(&mut self) {
        if self.transport.is_some() {
            return;
        }
        self.last_connect_attempt_ms = now_ms();
        let perms = permissions::snapshot();
        if !perms.listen_granted {
            self.last_error = Some("尚未授予输入监控权限".to_string());
            return;
        }
        let (transport, event_rx) = match Hidpp::open() {
            Ok(v) => v,
            Err(e) => {
                if self.last_error.as_deref() != Some(e.as_str()) {
                    self.log("warn", format!("连接未完成：{e}"));
                }
                self.last_error = Some(e.clone());
                self.notice = Some(e);
                return;
            }
        };
        let transport = Arc::new(transport);
        let session = match DeviceSession::discover(&transport) {
            Ok(s) => s,
            Err(e) => {
                transport.shutdown();
                self.log("error", format!("读取功能表失败：{e}"));
                self.last_error = Some(e.clone());
                self.notice = Some(e);
                return;
            }
        };
        let meta = session.read_meta(&transport);
        let mut controls = match session.read_controls(&transport) {
            Ok(c) => c,
            Err(e) => {
                transport.shutdown();
                self.log("error", format!("读取按键失败：{e}"));
                self.last_error = Some(e.clone());
                self.notice = Some(e);
                return;
            }
        };
        // Buttons left temporarily diverted by a previous HID++ client (for example the
        // official Options+ agent, or an earlier crashed session) stop sending their
        // native function until some process consumes them. At startup, release such
        // orphaned temporary diversions for buttons that are not part of our own config.
        let mut cleaned = 0usize;
        for raw in &controls {
            if !self.mappings.is_empty()
                && raw.is_divertable()
                && !raw.is_virtual()
                && !is_reserved(raw.cid)
                && raw.is_diverted()
                && raw.mapping_flags & 0x0004 == 0
                && !self.mappings.contains_key(&raw.cid)
            {
                if session
                    .set_cid_reporting(&transport, raw.cid, false, Some(raw.mapped_to))
                    .is_ok()
                {
                    cleaned += 1;
                }
            }
        }
        if cleaned > 0 {
            if let Ok(updated) = session.read_controls(&transport) {
                controls = updated;
            }
        }
        // THUMB_WHEEL (0x2150): when the user has no thumb-wheel mapping we keep
        // the axis in native mode so it performs ordinary horizontal scrolling.
        // Only when at least one direction is assigned do we divert the wheel
        // into HID++ notifications for our action worker.
        let tw_mode = session.read_thumbwheel_mode(&transport);
        let tw_available = tw_mode.is_some();
        let (mut tw_diverted, tw_inverted) = tw_mode.unwrap_or((false, false));
        let has_tw_mapping =
            self.mappings.contains_key(&CID_THUMB_UP) || self.mappings.contains_key(&CID_THUMB_DOWN);
        let mut tw_applied = false;
        if tw_available {
            if has_tw_mapping {
                if tw_diverted {
                    tw_applied = true;
                } else {
                    match session.set_thumbwheel_mode(&transport, true, tw_inverted) {
                        Ok(()) => {
                            tw_diverted = true;
                            tw_applied = true;
                        }
                        Err(e) => {
                            self.log("error", format!("启用拇指滚轮拦截失败：{e}"));
                            self.notice = Some(e);
                        }
                    }
                }
            } else if tw_diverted {
                match session.set_thumbwheel_mode(&transport, false, tw_inverted) {
                    Ok(()) => {
                        tw_diverted = false;
                        self.log("info", "拇指滚轮未设置动作，已保持原生横向滚动");
                    }
                    Err(e) => self.log("warn", format!("恢复拇指滚轮原生滚动失败：{e}")),
                }
            }
        }
        let name = meta.name.clone();
        let battery_text = if meta.battery_percent.is_some() {
            format!("电量 {}%（{}）", meta.battery_percent.unwrap_or(0), meta.battery_status)
        } else {
            format!("电量未知（{}）", meta.battery_status)
        };
        self.transport = Some(transport.clone());
        self.session = Some(session);
        self.meta = Some(meta);
        self.device = Some(build_device_view(
            self.meta.as_ref().unwrap(),
            &controls,
            self.transport.as_ref().unwrap().device_index(),
            self.transport.as_ref().unwrap().product_id(),
        ));
        self.applied.clear();
        self.tw_available = tw_available;
        self.tw_diverted = tw_diverted;
        self.tw_inverted = tw_inverted;
        self.tw_applied = tw_applied;
        self.last_error = None;
        self.notice = None;
        let mut originals_changed = false;
        let mapping_cids: Vec<u16> = self.mappings.keys().copied().collect();
        for cid in mapping_cids {
            if is_thumb_cid(cid) {
                continue;
            }
            let Some(raw) = controls.iter().find(|c| c.cid == cid).cloned() else {
                self.log("warn", format!("配置中的按键 0x{cid:04X} 不在当前设备上，已暂时跳过"));
                continue;
            };
            if !(raw.is_divertable() && !raw.is_virtual() && !is_reserved(cid)) {
                self.log("warn", format!("按键 0x{cid:04X} 在当前设备上不支持拦截，已暂时跳过"));
                continue;
            }
            let rec = self.mappings.get_mut(&cid).unwrap();
            if rec.original_mapping_flags.is_none() {
                // The DIVERTED bit is our temporary takeover flag, not a user default.
                // Keep everything else (including a persistent diversion) for restore.
                rec.original_mapping_flags = Some(raw.mapping_flags & !0x0001);
                rec.original_mapped_to = Some(raw.mapped_to);
                originals_changed = true;
            }
            let result = {
                let s = self.session.as_ref().unwrap();
                let t = self.transport.as_ref().unwrap();
                s.set_cid_reporting(t, cid, true, None)
            };
            match result {
                Ok(()) => {
                    self.applied.insert(cid);
                }
                Err(e) => {
                    self.log("error", format!("重新应用 {} 失败：{e}", control_meta(cid).0));
                    self.notice = Some(e);
                }
            }
        }
        // Refresh mapping flags after changing them.
        if let (Some(s), Some(t)) = (&self.session, &self.transport) {
            if let Ok(updated) = s.read_controls(t) {
                controls = updated;
                self.raw_controls = controls.clone();
                if let Some(dev) = self.device.as_mut() {
                    dev.controls = controls.iter().map(build_control_view).collect();
                }
            } else {
                self.raw_controls = controls;
            }
            if let Some(dev) = self.device.as_mut() {
                for raw in &self.raw_controls {
                    if self.applied.contains(&raw.cid) {
                        if let Some(cv) = dev.controls.iter_mut().find(|c| c.cid == raw.cid) {
                            cv.mapping_flags = raw.mapping_flags;
                            cv.diverted = raw.is_diverted();
                            cv.mapped_to = raw.mapped_to;
                        }
                    }
                }
            }
        }
        self.sync_shared_actions();
        let tw_idx = self.session.as_ref().and_then(|s| s.index(FEAT_THUMB_WHEEL));
        let smartshift_idx = self.session.as_ref().and_then(|s| s.index(FEAT_SMART_SHIFT));
        if let Some(reprog_idx) = self.session.as_ref().and_then(|s| s.index(FEAT_REPROG_CONTROLS_V4)) {
            let shared = self.shared_actions.clone();
            let runtime = self.runtime.clone();
            let report_tx = self.report_tx.clone();
            let transport_worker = transport.clone();
            let controls_snapshot: Vec<(u16, String)> = self
                .raw_controls
                .iter()
                .map(|c| (c.cid, control_meta(c.cid).0))
                .collect();
            match thread::Builder::new()
                .name("hidpp-actions".to_string())
                .spawn(move || {
                    action_worker(
                        event_rx,
                        reprog_idx,
                        tw_idx,
                        smartshift_idx,
                        transport_worker,
                        shared,
                        runtime,
                        report_tx,
                        controls_snapshot,
                    )
                })
            {
                Ok(handle) => self.worker = Some(handle),
                Err(e) => self.log("error", format!("启动按键监听线程失败：{e}")),
            }
        }
        if originals_changed {
            if let Err(e) = self.persist() {
                self.log("warn", e);
            }
        }
        self.last_battery_refresh_ms = now_ms();
        self.log(
            "success",
            format!(
                "已连接 {name} · {battery_text} · {} 个按键",
                self.raw_controls.len()
            ),
        );
        if self.notice.is_none() && !self.mappings.is_empty() {
            let active_count = self
                .mappings
                .keys()
                .filter(|cid| {
                    let cid = **cid;
                    if is_thumb_cid(cid) {
                        self.tw_applied && self.tw_diverted
                    } else {
                        self.applied.contains(&cid)
                    }
                })
                .count();
            self.notice = Some(format!("已重新启用 {active_count} 个按键映射"));
        }
    }

    pub fn set_mapping(&mut self, cid: u16, action: Action, double: bool) -> Result<(), String> {
        if double && (is_thumb_cid(cid) || is_reserved(cid)) {
            return Err("这个控制不支持双击映射".to_string());
        }
        let action = validate_action(action)?;
        if self.transport.is_none() {
            return Err("鼠标未连接，无法应用按键映射".to_string());
        }
        if is_thumb_cid(cid) {
            if !self.tw_available {
                return Err("当前设备未提供拇指滚轮，无法设置其动作".to_string());
            }
            if !self.tw_applied || !self.tw_diverted {
                let s = self.session.as_ref().ok_or_else(|| "鼠标未连接".to_string())?;
                let t = self.transport.as_ref().unwrap();
                s.set_thumbwheel_mode(t, true, self.tw_inverted)?;
                if let Some((diverted, inverted)) = s.read_thumbwheel_mode(t) {
                    self.tw_diverted = diverted;
                    self.tw_inverted = inverted;
                }
                if !self.tw_diverted {
                    return Err("设备没有确认拇指滚轮拦截状态，映射未保存".to_string());
                }
                self.tw_applied = true;
            }
            self.mappings.insert(
                cid,
                MappingRecord {
                    action: action.clone(),
                    double_action: None,
                    double_only: false,
                    original_mapping_flags: None,
                    original_mapped_to: None,
                },
            );
            self.sync_shared_actions();
            if let Err(e) = self.persist() {
                self.log("warn", format!("保存配置失败：{e}"));
                return Err(e);
            }
            let name = control_meta(cid).0;
            self.notice = Some(format!("{name} → {}", action.label()));
            self.log("success", format!("已将{name}映射为：{}", action.label()));
            return Ok(());
        }
        let raw = self
            .raw_controls
            .iter()
            .find(|c| c.cid == cid)
            .cloned()
            .ok_or_else(|| "当前设备未提供这个按键".to_string())?;
        if !raw.is_divertable() || raw.is_virtual() {
            return Err("固件不允许拦截这个按键".to_string());
        }
        if is_reserved(cid) {
            return Err("左键和右键保留给系统点击与上下文菜单，不能重新映射".to_string());
        }
        {
            let s = self.session.as_ref().unwrap();
            let t = self.transport.as_ref().unwrap();
            s.set_cid_reporting(t, cid, true, None)?;
        }
        let mut updated_controls = None;
        if let (Some(s), Some(t)) = (&self.session, &self.transport) {
            if let Ok(c) = s.read_controls(t) {
                updated_controls = Some(c);
            }
        }
        if let Some(controls) = updated_controls {
            self.raw_controls = controls.clone();
            if let Some(dev) = self.device.as_mut() {
                dev.controls = controls.iter().map(build_control_view).collect();
            }
        } else if let Some(rc) = self.raw_controls.iter_mut().find(|c| c.cid == cid) {
            rc.mapping_flags |= 0x0001;
        }
        let confirmed = self
            .raw_controls
            .iter()
            .find(|c| c.cid == cid)
            .is_some_and(|c| c.is_diverted());
        if !confirmed {
            return Err("设备没有确认拦截状态，映射未保存".to_string());
        }
        let rec = self.mappings.entry(cid).or_insert(MappingRecord {
            action: Action::None,
            double_action: None,
            double_only: true,
            original_mapping_flags: Some(raw.mapping_flags & !0x0001),
            original_mapped_to: Some(raw.mapped_to),
        });
        rec.original_mapping_flags.get_or_insert(raw.mapping_flags & !0x0001);
        rec.original_mapped_to.get_or_insert(raw.mapped_to);
        if double {
            rec.double_action = Some(action.clone());
        } else {
            rec.action = action.clone();
            rec.double_only = false;
        }
        self.applied.insert(cid);
        self.sync_shared_actions();
        if let Err(e) = self.persist() {
            self.log("warn", format!("保存配置失败：{e}"));
            return Err(e);
        }
        let name = control_meta(cid).0;
        let gesture = if double { "双击" } else { "单击" };
        self.notice = Some(format!("{name} · {gesture} → {}", action.label()));
        self.log("success", format!("已将{name}的{gesture}映射为：{}", action.label()));
        Ok(())
    }

    fn restore_control(&mut self, cid: u16) -> Result<(), String> {
        let rec = self.mappings.get(&cid).cloned();
        let raw = self.raw_controls.iter().find(|c| c.cid == cid).cloned();
        let Some(raw) = raw else {
            return Ok(());
        };
        let orig_flags = rec
            .as_ref()
            .and_then(|r| r.original_mapping_flags)
            .unwrap_or(raw.mapping_flags & !0x0001);
        let orig_mapped = rec
            .as_ref()
            .and_then(|r| r.original_mapped_to)
            .unwrap_or(raw.mapped_to);
        let s = self.session.as_ref().ok_or_else(|| "鼠标未连接".to_string())?;
        let t = self.transport.as_ref().ok_or_else(|| "鼠标未连接".to_string())?;
        // Restore the *persistent* diversion state if there was one. Temporary
        // diversion belongs to this app and is always released here, so the button
        // never gets left dead when ButtonWeave exits.
        let persistent = orig_flags & 0x0004 != 0;
        s.set_cid_reporting(t, cid, persistent, Some(orig_mapped))?;
        if let Ok(controls) = s.read_controls(t) {
            self.raw_controls = controls.clone();
            if let Some(dev) = self.device.as_mut() {
                dev.controls = controls.iter().map(build_control_view).collect();
            }
        }
        Ok(())
    }

    pub fn clear_mapping(&mut self, cid: u16, double: bool) -> Result<(), String> {
        if is_thumb_cid(cid) {
            if double {
                return Err("拇指滚轮不支持双击映射".to_string());
            }
            let other = if cid == CID_THUMB_UP { CID_THUMB_DOWN } else { CID_THUMB_UP };
            let still_used = self.mappings.contains_key(&other);
            if !still_used && self.tw_applied && self.transport.is_some() {
                let s = self.session.as_ref().ok_or_else(|| "鼠标未连接".to_string())?;
                let t = self.transport.as_ref().unwrap();
                s.set_thumbwheel_mode(t, false, self.tw_inverted)?;
                self.tw_diverted = false;
                self.tw_applied = false;
            }
            let removed = self.mappings.remove(&cid).is_some();
            self.sync_shared_actions();
            self.persist()?;
            if removed {
                let name = control_meta(cid).0;
                self.notice = Some(if still_used {
                    format!("{name} 已恢复默认")
                } else {
                    "拇指滚轮已恢复原生横向滚动".to_string()
                });
                self.log("info", format!("已恢复{name}的默认功能"));
            }
            return Ok(());
        }
        let Some(rec) = self.mappings.get_mut(&cid) else {
            return Ok(());
        };
        let (configured, keep_other_action) = if double {
            (rec.double_action.is_some(), !rec.double_only)
        } else {
            (!rec.double_only, rec.double_action.is_some())
        };
        if !configured {
            return Ok(());
        }
        let name = control_meta(cid).0;
        if keep_other_action {
            let gesture = if double {
                rec.double_action = None;
                "双击"
            } else {
                rec.action = Action::None;
                rec.double_only = true;
                "单击"
            };
            self.sync_shared_actions();
            self.persist()?;
            let message = format!("已清除{name}的{gesture}动作");
            self.notice = Some(message.clone());
            self.log("info", message);
            return Ok(());
        }
        if let Ok(mut shared) = self.shared_actions.write() {
            shared.remove(&cid);
        }
        if self.transport.is_some() && self.raw_controls.iter().any(|c| c.cid == cid) {
            if let Err(e) = self.restore_control(cid) {
                self.sync_shared_actions();
                return Err(e);
            }
        }
        self.mappings.remove(&cid);
        self.applied.remove(&cid);
        self.sync_shared_actions();
        self.persist()?;
        self.notice = Some(format!("{name} 已恢复默认功能"));
        self.log("info", format!("已恢复{name}的默认功能"));
        Ok(())
    }

    pub fn restore_defaults(&mut self) -> Result<(), String> {
        if let Ok(mut shared) = self.shared_actions.write() {
            shared.retain(|cid, _| is_thumb_cid(*cid));
        }
        let cids: Vec<u16> = self.mappings.keys().copied().collect();
        let mut errors = Vec::new();
        let mut restored = 0usize;
        let mut thumb_cids = Vec::new();
        for cid in cids {
            if is_thumb_cid(cid) {
                thumb_cids.push(cid);
                continue;
            }
            if self.transport.is_some() && self.raw_controls.iter().any(|c| c.cid == cid) {
                match self.restore_control(cid) {
                    Ok(()) => {
                        self.mappings.remove(&cid);
                        self.applied.remove(&cid);
                        restored += 1;
                    }
                    Err(e) => errors.push(format!("{}：{e}", control_meta(cid).0)),
                }
            } else {
                self.mappings.remove(&cid);
                self.applied.remove(&cid);
                restored += 1;
            }
        }
        if !thumb_cids.is_empty() {
            let mut can_clear = true;
            if self.tw_applied && self.transport.is_some() {
                if let (Some(s), Some(t)) = (&self.session, &self.transport) {
                    match s.set_thumbwheel_mode(t, false, self.tw_inverted) {
                        Ok(()) => {
                            self.tw_diverted = false;
                            self.tw_applied = false;
                        }
                        Err(e) => {
                            can_clear = false;
                            errors.push(format!("拇指滚轮：{e}"));
                        }
                    }
                } else {
                    can_clear = false;
                    errors.push("拇指滚轮：鼠标未连接".to_string());
                }
            }
            if can_clear {
                for cid in thumb_cids {
                    self.mappings.remove(&cid);
                    restored += 1;
                }
            }
        }
        self.sync_shared_actions();
        self.persist()?;
        if errors.is_empty() {
            self.notice = Some(format!("已恢复全部按键的默认功能（{restored} 个）"));
            self.log("success", format!("已恢复全部按键的默认功能（{restored} 个）"));
        } else {
            let msg = format!("部分按键恢复失败：{}", errors.join("；"));
            self.log("error", msg.clone());
            self.notice = Some(msg.clone());
            return Err(msg);
        }
        Ok(())
    }

    fn sync_shared_actions(&self) {
        if let Ok(mut shared) = self.shared_actions.write() {
            shared.retain(|cid, _| self.mappings.contains_key(cid));
            for (cid, rec) in &self.mappings {
                let active = if is_thumb_cid(*cid) {
                    self.tw_applied && self.tw_diverted
                } else {
                    self.applied.contains(cid)
                };
                if !active {
                    shared.remove(cid);
                    continue;
                }
                let actions = ButtonActions {
                    single: (!rec.double_only).then(|| rec.action.clone()),
                    double: rec.double_action.clone(),
                };
                // In-flight clicks keep their original binding, so a changed
                // or removed binding cannot trigger an action from an earlier press.
                if shared.get(cid).is_none_or(|current| **current != actions) {
                    shared.insert(*cid, Arc::new(actions));
                }
            }
        }
    }

    fn drain_reports(&mut self) {
        let mut reports = Vec::new();
        while let Ok(r) = self.report_rx.try_recv() {
            reports.push(r);
        }
        for r in reports {
            match r {
                WorkerReport::Log { level, message } => self.log(level, message),
                WorkerReport::Disconnected { reason } => {
                    if self.transport.is_some() {
                        if let Some(t) = self.transport.take() {
                            t.shutdown();
                        }
                        self.session = None;
                        self.raw_controls.clear();
                        self.device = None;
                        self.applied.clear();
                        self.tw_available = false;
                        self.tw_diverted = false;
                        self.tw_applied = false;
                        if let Ok(mut shared) = self.shared_actions.write() {
                            shared.clear();
                        }
                        if let Ok(mut rt) = self.runtime.lock() {
                            rt.last_error = Some("设备连接已断开，正在等待重新连接".to_string());
                        }
                        self.log("warn", format!("鼠标连接已断开：{reason}"));
                        self.notice = Some("鼠标连接已断开，正在等待重新连接…".to_string());
                        if let Some(w) = self.worker.take() {
                            let _ = w.join();
                        }
                    }
                }
            }
        }
    }

    pub fn set_launch_at_login(&mut self, enabled: bool) -> Result<(), String> {
        if enabled {
            let exe = std::env::current_exe().map_err(|e| format!("无法确定应用路径：{e}"))?;
            let exe_str = xml_escape(&exe.to_string_lossy());
            let plist = format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>Label</key><string>com.litao.logimouse</string>\n  <key>ProgramArguments</key><array><string>{exe_str}</string><string>--background</string></array>\n  <key>RunAtLoad</key><true/>\n  <key>LimitLoadToSessionType</key><string>Aqua</string>\n  <key>ProcessType</key><string>Interactive</string>\n</dict>\n</plist>\n"
            );
            if let Some(dir) = self.launch_agent_path.parent() {
                fs::create_dir_all(dir).map_err(|e| format!("无法创建启动项目录：{e}"))?;
            }
            fs::write(&self.launch_agent_path, plist).map_err(|e| format!("写入启动项失败：{e}"))?;
            self.notice = Some("已开启登录时启动（下次登录生效）".to_string());
            self.log("info", "已开启登录时启动（下次登录生效）");
        } else {
            if self.launch_agent_path.exists() {
                fs::remove_file(&self.launch_agent_path).map_err(|e| format!("移除启动项失败：{e}"))?;
            }
            self.notice = Some("已关闭登录时启动".to_string());
            self.log("info", "已关闭登录时启动");
        }
        let _ = self.persist();
        Ok(())
    }

    /// Called on app exit: give the mouse's buttons back to firmware defaults while
    /// preserving the saved configuration for the next launch.
    pub fn release_device(&mut self) {
        if let Ok(mut shared) = self.shared_actions.write() {
            shared.clear();
        }
        if self.transport.is_some() {
            if self.tw_applied {
                if let (Some(s), Some(t)) = (&self.session, &self.transport) {
                    let _ = s.set_thumbwheel_mode(t, false, self.tw_inverted);
                }
            }
            let cids: Vec<u16> = self.applied.iter().copied().collect();
            for cid in cids {
                let _ = self.restore_control(cid);
            }
        }
        if let Some(t) = self.transport.take() {
            t.shutdown();
        }
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        self.session = None;
        self.raw_controls.clear();
        self.device = None;
        self.applied.clear();
        self.tw_available = false;
        self.tw_diverted = false;
        self.tw_applied = false;
    }

    pub fn test_action(&mut self, action: Action) -> Result<String, String> {
        let action = validate_action(action)?;
        if matches!(action, Action::ToggleSmartShift) {
            if self.transport.is_none() {
                return Err("鼠标未连接，无法测试滚轮阻尼切换".to_string());
            }
            let idx = self
                .session
                .as_ref()
                .and_then(|s| s.index(FEAT_SMART_SHIFT))
                .ok_or_else(|| "当前设备不支持滚轮阻尼切换".to_string())?;
            let t = self.transport.as_ref().ok_or_else(|| "鼠标未连接".to_string())?;
            return toggle_smart_shift(t, idx);
        }
        execute_action(&action)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.release_device();
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

struct PendingClick {
    deadline: Instant,
    actions: Arc<ButtonActions>,
}

struct ButtonClick {
    cid: u16,
    double: bool,
    actions: Arc<ButtonActions>,
}

impl ButtonClick {
    fn action(&self) -> Option<&Action> {
        if self.double {
            self.actions.double.as_ref()
        } else {
            self.actions.single.as_ref()
        }
    }
}

#[derive(Default)]
struct ButtonClicks {
    pressed: HashSet<u16>,
    pending: BTreeMap<u16, PendingClick>,
}

impl ButtonClicks {
    fn receive_timeout(&self, now: Instant) -> Duration {
        self.pending
            .values()
            .map(|click| click.deadline.saturating_duration_since(now))
            .min()
            .unwrap_or(Duration::from_millis(500))
    }

    fn expire(&mut self, now: Instant) -> Vec<ButtonClick> {
        let mut ready = Vec::new();
        self.pending.retain(|&cid, pending| {
            if pending.deadline > now {
                return true;
            }
            ready.push(ButtonClick {
                cid,
                double: false,
                actions: pending.actions.clone(),
            });
            false
        });
        ready
    }

    fn update_pressed(
        &mut self,
        cids: Vec<u16>,
        now: Instant,
        actions: &BTreeMap<u16, Arc<ButtonActions>>,
    ) -> Vec<ButtonClick> {
        let current: HashSet<u16> = cids.into_iter().collect();
        let mut ready = Vec::new();
        for &cid in current.difference(&self.pressed) {
            let Some(actions) = actions.get(&cid) else {
                continue;
            };
            let pending = self.pending.remove(&cid);
            if actions.double.is_none() {
                ready.push(ButtonClick {
                    cid,
                    double: false,
                    actions: actions.clone(),
                });
            } else if pending.is_some_and(|p| Arc::ptr_eq(&p.actions, actions)) {
                ready.push(ButtonClick {
                    cid,
                    double: true,
                    actions: actions.clone(),
                });
            } else {
                self.pending.insert(
                    cid,
                    PendingClick {
                        deadline: now + DOUBLE_CLICK_INTERVAL,
                        actions: actions.clone(),
                    },
                );
            }
        }
        self.pressed = current;
        ready
    }
}

fn action_worker(
    event_rx: Receiver<HidEvent>,
    reprog_idx: u8,
    thumb_idx: Option<u8>,
    smartshift_idx: Option<u8>,
    transport: Arc<Hidpp>,
    shared: SharedActions,
    runtime: Arc<Mutex<RuntimeView>>,
    report_tx: Sender<WorkerReport>,
    controls: Vec<(u16, String)>,
) {
    let mut clicks = ButtonClicks::default();
    let mut thumb_active: Option<i8> = None;
    let mut last_thumb_event: Option<Instant> = None;
    let dispatch_click = |click: ButtonClick| {
        let Some(action) = click.action() else {
            return;
        };
        let still_mapped = shared.read().is_ok_and(|m| {
            m.get(&click.cid).is_some_and(|a| Arc::ptr_eq(a, &click.actions))
        });
        if still_mapped {
            trigger_action(
                click.cid,
                action,
                click.double,
                &transport,
                smartshift_idx,
                &runtime,
                &report_tx,
                &controls,
            );
        }
    };
    loop {
        match event_rx.recv_timeout(clicks.receive_timeout(Instant::now())) {
            Ok(HidEvent::Notification { frame, received_at: now }) => {
                // Classify queued input by arrival time, even when executing a
                // previous action held the worker past this click's deadline.
                let mut ready = clicks.expire(now);
                if let Some(cids) = parse_pressed_cids(&frame, reprog_idx) {
                    if let Ok(actions) = shared.read() {
                        ready.extend(clicks.update_pressed(cids, now, &actions));
                    }
                }
                ready.into_iter().for_each(&dispatch_click);
                if let Some(tw_idx) = thumb_idx {
                    if let Some(delta) = parse_thumbwheel_delta(&frame, tw_idx) {
                        if delta == 0 {
                            continue;
                        }
                        let sign: i8 = if delta < 0 { -1 } else { 1 };
                        let cid = if delta < 0 {
                            CID_THUMB_UP
                        } else {
                            CID_THUMB_DOWN
                        };
                        // A single flick emits a continuous burst of ±1–3 unit
                        // notifications. Trigger a mapped action once when a
                        // gesture starts (after a pause) or the direction flips;
                        // ignore the rest of the same burst.
                        let paused = last_thumb_event
                            .map_or(true, |t| now.duration_since(t) >= Duration::from_millis(220));
                        let direction_changed = thumb_active != Some(sign);
                        last_thumb_event = Some(now);
                        thumb_active = Some(sign);
                        let action = shared
                            .read()
                            .ok()
                            .and_then(|m| m.get(&cid).and_then(|a| a.single.clone()));
                        match action {
                            Some(Action::ScrollHorizontal { direction, .. }) => {
                                // A scroll action on a thumb-wheel direction behaves
                                // like a native axis: every HID++ delta becomes a
                                // horizontal scroll in the chosen direction, so the
                                // speed of the wheel controls the scroll distance.
                                let magnitude = (delta as i32).abs().max(1);
                                let lines = match direction {
                                    ScrollDirection::Left => magnitude,
                                    ScrollDirection::Right => -magnitude,
                                };
                                let _ = post_horizontal_scroll(lines);
                                if paused || direction_changed {
                                    let _ = report_tx.send(WorkerReport::Log {
                                        level: "event",
                                        message: format!("拇指滚轮 → {}", direction.label()),
                                    });
                                    if let Ok(mut rt) = runtime.lock() {
                                        rt.last_event = Some(format!(
                                            "拇指滚轮 → {}",
                                            direction.label()
                                        ));
                                        rt.last_event_ms = now_ms();
                                        rt.last_action = Some(format!("已{}", direction.label()));
                                        rt.last_error = None;
                                    }
                                }
                            }
                            Some(action) => {
                                if paused || direction_changed {
                                    trigger_action(
                                        cid,
                                        &action,
                                        false,
                                        &transport,
                                        smartshift_idx,
                                        &runtime,
                                        &report_tx,
                                        &controls,
                                    );
                                }
                            }
                            None => {
                                // Only the other direction was remapped. Keep native
                                // horizontal scrolling alive for this unmapped side.
                                let _ = post_horizontal_scroll(-(delta as i32));
                            }
                        }
                    }
                }
            }
            Ok(HidEvent::Disconnected { reason }) => {
                let _ = report_tx.send(WorkerReport::Disconnected { reason });
                return;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                clicks.expire(Instant::now()).into_iter().for_each(&dispatch_click);
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn trigger_action(
    cid: u16,
    action: &Action,
    double: bool,
    transport: &Hidpp,
    smartshift_idx: Option<u8>,
    runtime: &Arc<Mutex<RuntimeView>>,
    report_tx: &Sender<WorkerReport>,
    controls: &[(u16, String)],
) {
    let name = controls
        .iter()
        .find(|(c, _)| *c == cid)
        .map(|(_, n)| n.clone())
        .unwrap_or_else(|| control_meta(cid).0);
    let gesture = if double { " · 双击" } else { "" };
    let event_desc = format!("{name}{gesture} → {}", action.label());
    if let Ok(mut rt) = runtime.lock() {
        rt.last_event = Some(event_desc.clone());
        rt.last_event_ms = now_ms();
    }
    let _ = report_tx.send(WorkerReport::Log {
        level: "event",
        message: format!("检测到操作：{event_desc}"),
    });
    let result = match action {
        Action::ToggleSmartShift => match smartshift_idx {
            Some(idx) => toggle_smart_shift(transport, idx),
            None => Err("当前设备不支持滚轮阻尼切换".to_string()),
        },
        _ => execute_action(action),
    };
    match result {
        Ok(msg) => {
            if let Ok(mut rt) = runtime.lock() {
                rt.last_action = Some(msg.clone());
                rt.last_error = None;
            }
            let _ = report_tx.send(WorkerReport::Log {
                level: "success",
                message: msg,
            });
        }
        Err(e) => {
            if let Ok(mut rt) = runtime.lock() {
                rt.last_error = Some(e.clone());
                rt.last_action = Some(format!("执行失败：{e}"));
            }
            let _ = report_tx.send(WorkerReport::Log {
                level: "error",
                message: e,
            });
        }
    }
}

/// THUMB_WHEEL notification (feature 0x2150, function 0x00):
/// `[0x11, dev, feat_idx, 0x00, delta_hi, delta_lo, period, position, seq, ...]`.
/// delta is a signed big-endian 16-bit scroll amount: negative = up, positive = down.
fn parse_thumbwheel_delta(frame: &[u8], thumb_idx: u8) -> Option<i16> {
    if frame.len() < 6
        || frame[0] != 0x11
        || frame[2] != thumb_idx
        || (frame[3] & 0xf0) != 0
    {
        return None;
    }
    Some(i16::from_be_bytes([frame[4], frame[5]]))
}

/// A REPROG_CONTROLS_V4 diverted-button notification carries up to four
/// big-endian control IDs starting at byte 4. A release notification has all
/// four IDs set to zero. Only feature notifications (low function nibble 0)
/// for our Reprog feature index are accepted.
fn parse_pressed_cids(frame: &[u8], reprog_idx: u8) -> Option<Vec<u16>> {
    if frame.len() < 12
        || frame[0] != 0x11
        || frame[2] != reprog_idx
        || (frame[3] & 0xf0) != 0
    {
        return None;
    }
    let mut cids = Vec::new();
    for i in 0..4 {
        let off = 4 + i * 2;
        let cid = u16::from_be_bytes([frame[off], frame[off + 1]]);
        if cid != 0 {
            cids.push(cid);
        }
    }
    Some(cids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_click_requires_release_and_consumes_the_pending_single_click() {
        let mut clicks = ButtonClicks::default();
        let actions = BTreeMap::from([(
            CID_BACK,
            Arc::new(ButtonActions {
                single: Some(Action::None),
                double: Some(Action::DoubleClick),
            }),
        )]);
        let first = Instant::now();
        let before_deadline = first + DOUBLE_CLICK_INTERVAL / 2;

        assert!(clicks.update_pressed(vec![CID_BACK], first, &actions).is_empty());
        assert!(clicks.update_pressed(vec![CID_BACK], before_deadline, &actions).is_empty());
        assert!(clicks.update_pressed(vec![], before_deadline, &actions).is_empty());

        let ready = clicks.update_pressed(vec![CID_BACK], before_deadline, &actions);
        assert_eq!(ready.len(), 1);
        assert!(ready[0].double);
        assert_eq!(ready[0].action(), Some(&Action::DoubleClick));
        assert!(clicks.expire(first + DOUBLE_CLICK_INTERVAL).is_empty());
    }

    #[test]
    fn each_button_has_its_own_deadline_and_single_only_actions_are_immediate() {
        let mut clicks = ButtonClicks::default();
        let actions = BTreeMap::from([
            (CID_BACK, Arc::new(ButtonActions {
                single: Some(Action::None),
                double: Some(Action::DoubleClick),
            })),
            (CID_FORWARD, Arc::new(ButtonActions {
                single: None,
                double: Some(Action::DoubleClick),
            })),
            (CID_GESTURE, Arc::new(ButtonActions {
                single: Some(Action::None),
                double: None,
            })),
        ]);
        let first = Instant::now();
        let other = first + DOUBLE_CLICK_INTERVAL / 2;
        assert!(clicks.update_pressed(vec![CID_BACK], first, &actions).is_empty());

        let ready = clicks.update_pressed(vec![CID_FORWARD, CID_GESTURE], other, &actions);
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].cid, CID_GESTURE);
        assert!(!ready[0].double);
        assert_eq!(clicks.receive_timeout(other), DOUBLE_CLICK_INTERVAL / 2);

        let ready = clicks.expire(first + DOUBLE_CLICK_INTERVAL);
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].cid, CID_BACK);
        assert_eq!(ready[0].action(), Some(&Action::None));
        let ready = clicks.expire(other + DOUBLE_CLICK_INTERVAL);
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].cid, CID_FORWARD);
        assert_eq!(ready[0].action(), None);
    }

    #[test]
    fn changing_a_binding_breaks_the_click_pair() {
        let mut clicks = ButtonClicks::default();
        let binding = || Arc::new(ButtonActions { single: None, double: Some(Action::DoubleClick) });
        let mut actions = BTreeMap::from([(CID_BACK, binding())]);
        let first = Instant::now();
        let second = first + DOUBLE_CLICK_INTERVAL / 2;
        assert!(clicks.update_pressed(vec![CID_BACK], first, &actions).is_empty());
        assert!(clicks.update_pressed(vec![], second, &actions).is_empty());
        actions.insert(CID_BACK, binding());
        assert!(clicks.update_pressed(vec![CID_BACK], second, &actions).is_empty());
        assert_eq!(clicks.receive_timeout(second), DOUBLE_CLICK_INTERVAL);
    }

    #[test]
    fn queued_second_press_is_classified_by_its_arrival_time() {
        let mut clicks = ButtonClicks::default();
        let actions = BTreeMap::from([(
            CID_BACK,
            Arc::new(ButtonActions {
                single: Some(Action::None),
                double: Some(Action::DoubleClick),
            }),
        )]);
        let first = Instant::now();
        let second = first + DOUBLE_CLICK_INTERVAL / 2;
        let worker_resumed = first + DOUBLE_CLICK_INTERVAL * 2;
        clicks.update_pressed(vec![CID_BACK], first, &actions);
        clicks.update_pressed(vec![], second, &actions);

        let (tx, rx) = mpsc::channel();
        tx.send(second).unwrap();
        assert_eq!(clicks.receive_timeout(worker_resumed), Duration::ZERO);
        let received_at = rx.recv_timeout(clicks.receive_timeout(worker_resumed)).unwrap();
        assert!(clicks.expire(received_at).is_empty());
        let ready = clicks.update_pressed(vec![CID_BACK], received_at, &actions);
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].action(), Some(&Action::DoubleClick));
    }

    #[test]
    fn legacy_mappings_keep_explicit_no_op_and_double_only_mappings_round_trip() {
        let legacy = r#"{"action":{"type":"none"},"original_mapping_flags":4,"original_mapped_to":82}"#;
        let mut record: MappingRecord = serde_json::from_str(legacy).unwrap();
        assert_eq!(record.action, Action::None);
        assert!(!record.double_only);
        assert!(record.double_action.is_none());
        assert_eq!(record.original_mapping_flags, Some(4));
        assert_eq!(record.original_mapped_to, Some(82));

        record.double_only = true;
        record.double_action = Some(Action::DoubleClick);
        let json = serde_json::to_string(&record).unwrap();
        let loaded: MappingRecord = serde_json::from_str(&json).unwrap();
        assert!(loaded.double_only);
        assert_eq!(loaded.double_action, Some(Action::DoubleClick));
        assert_eq!(loaded.original_mapped_to, Some(82));
    }

    #[test]
    fn parses_press_and_release_notifications() {
        let mut press = vec![0x11, 0xff, 0x09, 0x00];
        press.extend_from_slice(&[0x00, 0x53, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
        assert_eq!(parse_pressed_cids(&press, 0x09), Some(vec![0x0053]));

        let release = [0x11, 0xff, 0x09, 0x00, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(parse_pressed_cids(&release, 0x09), Some(vec![]));
    }

    #[test]
    fn ignores_other_features_and_replies() {
        let mut frame = vec![0x11, 0xff, 0x08, 0x00];
        frame.extend_from_slice(&[0x00, 0x53, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
        assert_eq!(parse_pressed_cids(&frame, 0x09), None);

        let mut reply = vec![0x11, 0xff, 0x09, 0x80];
        reply.extend_from_slice(&[0x00, 0x53, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
        assert_eq!(parse_pressed_cids(&reply, 0x09), None);
    }

    #[test]
    fn parses_thumbwheel_direction_and_ignores_replies() {
        let up = [0x11, 0xff, 0x10, 0x00, 0xff, 0xfe, 0x00, 0x00, 0x01, 0x06];
        assert_eq!(parse_thumbwheel_delta(&up, 0x10), Some(-2));
        let down = [0x11, 0xff, 0x10, 0x00, 0x00, 0x03, 0x00, 0x0f, 0x02, 0x06];
        assert_eq!(parse_thumbwheel_delta(&down, 0x10), Some(3));
        assert_eq!(parse_thumbwheel_delta(&down, 0x09), None);
        let mut reply = down;
        reply[3] = 0x80;
        assert_eq!(parse_thumbwheel_delta(&reply, 0x10), None);
    }
}
