mod config;
mod mappings;
#[cfg(test)]
mod regression;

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
        CID_LEFT => ("左键".into(), "主按键 · 保留系统功能".into(), "left".into()),
        CID_RIGHT => ("右键".into(), "上下文菜单 · 保留系统功能".into(), "right".into()),
        0x0052 => ("中键".into(), "滚轮按压".into(), "middle".into()),
        CID_BACK => ("后退侧键".into(), "拇指滚轮下方 · 靠近掌心".into(), "back".into()),
        CID_FORWARD => ("前进侧键".into(), "拇指滚轮下方 · 靠近指尖".into(), "forward".into()),
        CID_GESTURE => ("手势按钮".into(), "拇指托 · 下方".into(), "gesture".into()),
        CID_SMART_SHIFT => ("主滚轮阻尼切换键".into(), "主滚轮后方 · 棘轮 / 自由滚动".into(), "modeshift".into()),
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

type Mappings = BTreeMap<u16, MappingRecord>;

pub struct Engine {
    transport: Option<Arc<Hidpp>>,
    session: Option<DeviceSession>,
    device: Option<DeviceView>,
    mappings: Mappings,
    config_error: Option<String>,
    permissions: PermissionView,
    // Per-connection restoration data, including unconfirmed writes.
    originals: BTreeMap<u16, (u16, u16)>,
    tw_owned: bool,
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
    last_connect_attempt: Option<Instant>,
    last_battery_refresh: Option<Instant>,
    view_dirty: bool,
    last_login_state: bool,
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
        Self::with_paths(config_path, launch_agent_path, permissions::snapshot())
    }

    fn with_paths(config_path: PathBuf, launch_agent_path: PathBuf, permissions: PermissionView) -> Self {
        let (mappings, config_error) = match config::load(&config_path) {
            Ok(mappings) => (mappings, None),
            Err(e) => (Mappings::new(), Some(format!(
                "配置读取失败，已保护原文件，请修复后重启：{e}"
            ))),
        };
        let shared_actions = Arc::new(RwLock::new(BTreeMap::new()));
        let (report_tx, report_rx) = mpsc::channel();
        let mut engine = Engine {
            transport: None,
            session: None,
            originals: BTreeMap::new(),
            config_error,
            permissions,
            tw_owned: false,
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
            last_connect_attempt: None,
            last_battery_refresh: None,
            view_dirty: true,
            last_login_state: false,
        };
        let mapping_count = engine.mappings.len();
        engine.log(
            "info",
            format!(
                "ButtonWeave 已启动；配置中有 {mapping_count} 个按键映射，等待连接鼠标"
            ),
        );
        if let Some(error) = engine.config_error.clone() {
            engine.log("error", error);
        }
        engine
    }

    pub fn config_error(&self) -> Option<&str> {
        self.config_error.as_deref()
    }

    fn log(&mut self, level: &str, message: impl Into<String>) {
        self.view_dirty = true;
        self.logs.push_back(LogEntry {
            time_ms: now_ms(),
            level: level.to_string(),
            message: message.into(),
        });
        while self.logs.len() > 80 {
            self.logs.pop_front();
        }
    }

    pub fn needs_view_update(&self) -> bool {
        self.view_dirty || self.last_login_state != self.launch_agent_path.exists()
    }

    pub fn view(&mut self) -> AppStateView {
        self.drain_reports();
        self.view_dirty = false;
        self.last_login_state = self.launch_agent_path.exists();
        let permissions = self.permissions.clone();
        let mapping_views: Vec<MappingView> = self
            .mappings
            .iter()
            .map(|(cid, rec)| {
                let (name, role, slot) = control_meta(*cid);
                let (available, active) = if is_thumb_cid(*cid) {
                    (self.tw_available, self.tw_applied && self.tw_diverted)
                } else {
                    let control = self.device.as_ref().and_then(|d| d.controls.iter().find(|c| c.cid == *cid));
                    (control.is_some(), self.applied.contains(cid) && control.is_some_and(|c| c.diverted))
                };
                let error = if self.transport.is_none() {
                    Some("鼠标未连接".into())
                } else if !available {
                    Some("当前设备未提供此按键或滚轮".into())
                } else if !active {
                    Some(self.inactive_reason(*cid))
                } else {
                    None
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
                launch_at_login: self.last_login_state,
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

    fn can_post(&self) -> bool {
        self.permissions.accessibility && self.permissions.post_events
    }

    /// Manual refresh bypasses the connection and battery polling intervals.
    pub fn refresh(&mut self, force: bool) {
        self.drain_reports();
        let could_post = self.can_post();
        let permissions = permissions::snapshot();
        self.view_dirty |= self.permissions != permissions;
        self.permissions = permissions;
        let changed = could_post != self.can_post();
        if !self.permissions.listen_granted {
            if self.transport.is_some() {
                self.release_device();
                self.notice = Some("输入监控权限已撤销".into());
            }
            return;
        }
        if self.transport.is_none() {
            if force || self.last_connect_attempt.is_none_or(|t| t.elapsed() >= Duration::from_millis(1800)) {
                self.connect();
            }
            return;
        }
        self.retry_releases();
        if force {
            self.last_error = None;
            if let Err(error) = self.recheck_controls() {
                self.last_error = Some(error.clone());
                self.log("warn", error.clone());
                self.notice = Some(error);
            }
        }
        if force || changed {
            self.reconcile_mappings();
        }
        if force || self.last_battery_refresh.is_none_or(|t| t.elapsed() >= Duration::from_secs(20)) {
            self.refresh_battery(force);
        }
    }

    pub fn refresh_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    fn refresh_battery(&mut self, force: bool) {
        self.last_battery_refresh = Some(Instant::now());
        if let (Some(t), Some(s), Some(dev)) = (&self.transport, &self.session, &mut self.device) {
            if force {
                let meta = s.read_meta(t);
                self.view_dirty = true;
                dev.battery = battery_from_meta(&meta);
                dev.name = meta.name;
                if meta.firmware.is_some() {
                    dev.firmware = meta.firmware;
                }
            } else {
                let (percent, status, charging) = s.read_battery(t);
                let next = BatteryView { percent, status, charging };
                self.view_dirty |= dev.battery != next;
                dev.battery = next;
            }
        }
    }

    fn connect(&mut self) {
        self.last_connect_attempt = Some(Instant::now());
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
        let controls = match session.read_controls(&transport) {
            Ok(c) => c,
            Err(e) => {
                transport.shutdown();
                self.log("error", format!("读取按键失败：{e}"));
                self.last_error = Some(e.clone());
                self.notice = Some(e);
                return;
            }
        };
        let tw_mode = session.read_thumbwheel_mode(&transport);
        self.tw_available = tw_mode.is_some();
        (self.tw_diverted, self.tw_inverted) = tw_mode.unwrap_or_default();
        self.device = Some(build_device_view(
            &meta, &controls, transport.device_index(), transport.product_id(),
        ));
        self.transport = Some(transport.clone());
        self.session = Some(session);
        self.last_error = None;
        self.notice = None;
        let tw_idx = self.session.as_ref().and_then(|s| s.index(FEAT_THUMB_WHEEL));
        let smartshift_idx = self.session.as_ref().and_then(|s| s.index(FEAT_SMART_SHIFT));
        if let Some(reprog_idx) = self.session.as_ref().and_then(|s| s.index(FEAT_REPROG_CONTROLS_V4)) {
            let shared = self.shared_actions.clone();
            let runtime = self.runtime.clone();
            let report_tx = self.report_tx.clone();
            let transport_worker = transport.clone();
            let controls_snapshot: Vec<(u16, String)> = controls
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
                Err(e) => {
                    let error = format!("启动按键监听线程失败：{e}");
                    self.release_device();
                    self.log("error", error.clone());
                    self.notice = Some(error);
                    return;
                }
            }
        }
        // Never divert controls unless the action worker is running.
        self.reconcile_mappings();
        self.last_battery_refresh = Some(Instant::now());
        self.log("success", format!("已连接 {} · {} 个按键", meta.name, controls.len()));
        if self.notice.is_none() && !self.mappings.is_empty() {
            let active = self.shared_actions.read().map(|a| a.len()).unwrap_or(0);
            self.notice = Some(format!("已重新启用 {active} 个按键映射"));
        }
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
        while let Ok(r) = self.report_rx.try_recv() {
            match r {
                WorkerReport::Log { level, message } => self.log(level, message),
                WorkerReport::Disconnected { reason } => {
                    if self.transport.is_some() {
                        if let Some(t) = self.transport.take() {
                            t.shutdown();
                        }
                        self.reset_connection();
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
        // The launch agent is authoritative. Toggling it must never rewrite
        // mappings (especially if the configuration could not be loaded).
        Ok(())
    }

    /// Called on app exit: give the mouse's buttons back to firmware defaults while
    /// preserving the saved configuration for the next launch.
    pub fn release_device(&mut self) {
        if let Ok(mut shared) = self.shared_actions.write() {
            shared.clear();
        }
        for cid in self.owned_controls() {
            if let Err(e) = self.drive_control(cid, false) {
                self.log("warn", format!("恢复{}失败：{e}", control_meta(cid).0));
            }
        }
        if let Some(t) = self.transport.take() {
            t.shutdown();
        }
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        self.reset_connection();
    }

    fn reset_connection(&mut self) {
        self.view_dirty = true;
        self.session = None;
        self.device = None;
        self.applied.clear();
        self.originals.clear();
        self.tw_available = false;
        self.tw_diverted = false;
        self.tw_inverted = false;
        self.tw_applied = false;
        self.tw_owned = false;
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
    // HID++ reports at most four buttons. Reuse the parsed list directly.
    pressed: Vec<u16>,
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
        let mut ready = Vec::new();
        for &cid in &cids {
            if self.pressed.contains(&cid) {
                continue;
            }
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
        self.pressed = cids;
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
        let event = if clicks.pending.is_empty() {
            event_rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected)
        } else {
            event_rx.recv_timeout(clicks.receive_timeout(Instant::now()))
        };
        match event {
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
                            .is_none_or(|t| now.duration_since(t) >= Duration::from_millis(220));
                        let direction_changed = thumb_active != Some(sign);
                        last_thumb_event = Some(now);
                        thumb_active = Some(sign);
                        let binding = {
                            let Ok(actions) = shared.read() else { continue };
                            if !actions.contains_key(&CID_THUMB_UP) && !actions.contains_key(&CID_THUMB_DOWN) {
                                continue;
                            }
                            actions.get(&cid).cloned()
                        };
                        let first = paused || direction_changed;
                        let (lines, label) = match binding.as_ref().and_then(|a| a.single.as_ref()) {
                            Some(Action::ScrollHorizontal { direction, .. }) => {
                                let magnitude = i32::from(delta).abs();
                                let lines = match direction {
                                    ScrollDirection::Left => magnitude,
                                    ScrollDirection::Right => -magnitude,
                                };
                                (lines, Some(direction.label()))
                            }
                            Some(action) => {
                                if first {
                                    trigger_action(
                                        cid, action, false, &transport, smartshift_idx,
                                        &runtime, &report_tx, &controls,
                                    );
                                }
                                continue;
                            }
                            // The other direction owns the axis. Emulate the native side.
                            None => (-i32::from(delta), None),
                        };
                        let result = post_horizontal_scroll(lines);
                        if first || result.is_err() {
                            report_scroll(result, label, &runtime, &report_tx);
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

fn report_scroll(
    result: Result<(), String>,
    label: Option<&str>,
    runtime: &Mutex<RuntimeView>,
    report_tx: &Sender<WorkerReport>,
) {
    let Ok(mut rt) = runtime.lock() else { return };
    let (level, message) = match result {
        Ok(()) => {
            let Some(label) = label else { return };
            rt.last_action = Some(format!("已{label}"));
            rt.last_error = None;
            ("event", format!("拇指滚轮 → {label}"))
        }
        Err(e) => {
            if rt.last_error.as_ref() == Some(&e) {
                return;
            }
            rt.last_action = Some(format!("执行失败：{e}"));
            rt.last_error = Some(e.clone());
            ("error", format!("拇指滚轮滚动失败：{e}"))
        }
    };
    rt.last_event = Some(message.clone());
    rt.last_event_ms = now_ms();
    let _ = report_tx.send(WorkerReport::Log { level, message });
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
        || frame[3] != 0
    {
        return None;
    }
    Some(i16::from_be_bytes([frame[4], frame[5]]))
}

/// A REPROG_CONTROLS_V4 diverted-button notification carries up to four
/// big-endian control IDs starting at byte 4. A release notification has all
/// four IDs set to zero. Only feature notifications (function 0, software ID 0)
/// for our Reprog feature index are accepted.
fn parse_pressed_cids(frame: &[u8], reprog_idx: u8) -> Option<Vec<u16>> {
    if frame.len() < 12
        || frame[0] != 0x11
        || frame[2] != reprog_idx
        || frame[3] != 0
    {
        return None;
    }
    let mut cids = Vec::new();
    for i in 0..4 {
        let off = 4 + i * 2;
        let cid = u16::from_be_bytes([frame[off], frame[off + 1]]);
        if cid != 0 && !cids.contains(&cid) {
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
