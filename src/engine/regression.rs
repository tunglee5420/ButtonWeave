//! In-memory HID++ firmware and isolated files. No devices or user settings are touched.
use super::*;
use crate::hidpp::{FEAT_DEVICE_FW_VERSION, FEAT_DEVICE_NAME, FEAT_UNIFIED_BATTERY};
use std::sync::atomic::{AtomicU64, Ordering};

struct WorkDir(PathBuf);

impl WorkDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "buttonweave-test-{}-{}-{}",
            std::process::id(),
            now_ms(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn engine(&self) -> Engine {
        Engine::with_paths(
            self.0.join("config.json"),
            self.0.join("login.plist"),
            PermissionView {
                listen_access: 0,
                listen_granted: true,
                accessibility: true,
                post_events: true,
            },
        )
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct Mouse {
    calls: Vec<(u8, u8)>,
    diverted: HashSet<u16>,
    target: u16,
    wheel: bool,
    fail_readback: bool,
    fail_release_once: Option<u16>,
}

impl Mouse {
    fn request(&mut self, idx: u8, function: u8, p: &[u8]) -> Result<Vec<u8>, String> {
        self.calls.push((idx, function));
        let cid = u16::from_be_bytes([p[0], p[1]]);
        match (idx, function) {
            (2, 0) => Ok(vec![2]),
            (2, 0x10) => Ok(vec![
                0,
                [CID_BACK, CID_FORWARD][p[0] as usize] as u8,
                0,
                0,
                0x30,
                0,
                0,
                0,
                0,
            ]),
            (2, 0x20) => {
                let diverted = self.diverted.contains(&cid);
                if diverted && self.fail_readback {
                    return Err("simulated read timeout".into());
                }
                Ok(vec![
                    p[0],
                    p[1],
                    u8::from(diverted),
                    0,
                    self.target as u8,
                    0,
                ])
            }
            (2, 0x30) => {
                if p[2] & 1 != 0 {
                    self.diverted.insert(cid);
                } else {
                    if self.fail_release_once == Some(cid) {
                        self.fail_release_once = None;
                        return Err("simulated write timeout".into());
                    }
                    self.diverted.remove(&cid);
                }
                if p[4] != 0 {
                    self.target = p[4] as u16;
                }
                Ok(p.to_vec())
            }
            (3, 0x20) => {
                self.wheel = p[0] != 0;
                Ok(vec![])
            }
            (3, 0x10) if self.wheel && self.fail_readback => Err("simulated wheel timeout".into()),
            (3, 0x10) => Ok(vec![u8::from(self.wheel), 0]),
            (4, 0x10) => Ok(vec![67, 4, 0]),
            _ => Err("unexpected request".into()),
        }
    }
}

fn attach(engine: &mut Engine, target: u16) -> Arc<Mutex<Mouse>> {
    let mouse = Arc::new(Mutex::new(Mouse {
        target,
        ..Default::default()
    }));
    let io = mouse.clone();
    let transport = Hidpp::mock(move |idx, f, p| io.lock().unwrap().request(idx, f, p));
    let session = DeviceSession {
        features: BTreeMap::from([
            (FEAT_REPROG_CONTROLS_V4, 2),
            (FEAT_THUMB_WHEEL, 3),
            (FEAT_UNIFIED_BATTERY, 4),
            (FEAT_DEVICE_FW_VERSION, 5),
            (FEAT_DEVICE_NAME, 6),
        ]),
    };
    let controls = session.read_controls(&transport).unwrap();
    let meta = session.read_meta(&transport);
    mouse.lock().unwrap().calls.clear();
    engine.device = Some(build_device_view(
        &meta,
        &controls,
        0xff,
        transport.product_id(),
    ));
    engine.session = Some(session);
    engine.transport = Some(Arc::new(transport));
    engine.tw_available = true;
    engine.reconcile_mappings();
    mouse
}

#[test]
fn invalid_and_future_configs_survive_login_toggles_and_mapping_edits() {
    let dir = WorkDir::new();
    let path = dir.0.join("config.json");
    for data in [
        r#"{"mappings":{"0053":{"action":{"type":"none"}},"0056":{"action":{"type":"unknown"}}}}"#,
        r#"{"version":2,"mappings":{}}"#,
        r#"{"mappings":{"not-a-cid":{"action":{"type":"none"}}}}"#,
        "{",
    ] {
        fs::write(&path, data).unwrap();
        let mut engine = dir.engine();
        assert!(engine.config_error().is_some());
        let mouse = attach(&mut engine, CID_BACK);
        engine.set_launch_at_login(true).unwrap();
        engine.set_launch_at_login(false).unwrap();
        assert!(engine.set_mapping(CID_BACK, Action::None, false).is_err());
        assert!(engine.restore_defaults().is_err());
        assert!(mouse.lock().unwrap().calls.is_empty());
        assert_eq!(fs::read_to_string(&path).unwrap(), data);
    }
}

#[test]
fn failed_readback_releases_button_and_wheel_and_never_publishes_actions() {
    let dir = WorkDir::new();
    let mut engine = dir.engine();
    let mouse = attach(&mut engine, CID_BACK);
    mouse.lock().unwrap().fail_readback = true;
    for cid in [CID_BACK, CID_THUMB_UP] {
        assert!(engine.set_mapping(cid, Action::None, false).is_err());
        assert!(engine.owned_controls().is_empty());
        assert!(engine.shared_actions.read().unwrap().is_empty());
        assert!(engine.mappings.is_empty());
        assert!(!engine.config_path.exists());
    }
    let state = mouse.lock().unwrap();
    assert!(!state.wheel);
    assert!(state.diverted.is_empty());
}

#[test]
fn failed_rollback_is_retried_on_exit() {
    let dir = WorkDir::new();
    let mut engine = dir.engine();
    let mouse = attach(&mut engine, CID_BACK);
    mouse.lock().unwrap().fail_readback = true;
    mouse.lock().unwrap().fail_release_once = Some(CID_BACK);
    assert!(engine.set_mapping(CID_BACK, Action::None, false).is_err());
    assert_eq!(engine.owned_controls(), [CID_BACK]);
    assert!(engine.shared_actions.read().unwrap().is_empty());
    engine.release_device();
    assert!(mouse.lock().unwrap().diverted.is_empty());
}

#[test]
fn staging_and_rename_failures_leave_device_and_actions_unchanged() {
    let dir = WorkDir::new();
    let mut engine = dir.engine();
    let mouse = attach(&mut engine, CID_BACK);
    let file = dir.0.join("file");
    fs::write(&file, "not a directory").unwrap();
    engine.config_path = file.join("config.json");
    assert!(engine
        .set_mapping(CID_BACK, Action::DoubleClick, false)
        .is_err());
    assert!(mouse.lock().unwrap().calls.is_empty());
    engine.config_path = dir.0.join("config.json");
    fs::create_dir(&engine.config_path).unwrap();
    assert!(engine
        .set_mapping(CID_BACK, Action::DoubleClick, false)
        .is_err());
    assert!(!mouse.lock().unwrap().calls.is_empty());
    assert!(mouse.lock().unwrap().diverted.is_empty());
    assert!(engine.shared_actions.read().unwrap().is_empty());
    assert!(engine.mappings.is_empty());
}

#[test]
fn partial_reset_rolls_back_previously_released_controls() {
    let dir = WorkDir::new();
    let mut engine = dir.engine();
    let mouse = attach(&mut engine, CID_BACK);
    for cid in [CID_BACK, CID_FORWARD] {
        engine.set_mapping(cid, Action::None, false).unwrap();
    }
    let saved = fs::read(&engine.config_path).unwrap();
    mouse.lock().unwrap().fail_release_once = Some(CID_FORWARD);
    assert!(engine.restore_defaults().is_err());
    assert_eq!(fs::read(&engine.config_path).unwrap(), saved);
    assert_eq!(engine.shared_actions.read().unwrap().len(), 2);
    assert_eq!(mouse.lock().unwrap().diverted.len(), 2);
    engine.restore_defaults().unwrap();
    assert!(mouse.lock().unwrap().diverted.is_empty());
    assert!(dir.engine().mappings.is_empty());
}

#[test]
fn restore_uses_current_mouse_target_even_with_legacy_configuration() {
    let dir = WorkDir::new();
    fs::write(dir.0.join("config.json"), r#"{"version":1,"mappings":{"0053":{"action":{"type":"none"},"original_mapping_flags":4,"original_mapped_to":82}}}"#).unwrap();
    let mut engine = dir.engine();
    for target in [CID_BACK, CID_FORWARD] {
        let mouse = attach(&mut engine, target);
        assert!(mouse.lock().unwrap().diverted.contains(&CID_BACK));
        engine.release_device();
        let state = mouse.lock().unwrap();
        assert!(state.diverted.is_empty());
        assert_eq!(state.target, target);
    }
}

#[test]
fn ordinary_edits_do_not_rescan_or_rewrite_active_controls() {
    let dir = WorkDir::new();
    let mut engine = dir.engine();
    let mouse = attach(&mut engine, CID_BACK);
    engine.set_mapping(CID_BACK, Action::None, false).unwrap();
    assert_eq!(
        mouse.lock().unwrap().calls,
        [(2, 0x20), (2, 0x30), (2, 0x20)]
    );
    mouse.lock().unwrap().calls.clear();
    engine
        .set_mapping(CID_BACK, Action::DoubleClick, true)
        .unwrap();
    engine.clear_mapping(CID_BACK, false).unwrap();
    assert!(dir.engine().mappings[&CID_BACK].double_only);
    assert!(mouse.lock().unwrap().calls.is_empty());
    engine.refresh_battery(false);
    assert_eq!(engine.device.as_ref().unwrap().battery.percent, Some(67));
    assert_eq!(mouse.lock().unwrap().calls, [(4, 0x10)]);
    engine.clear_mapping(CID_BACK, true).unwrap();
    assert_eq!(mouse.lock().unwrap().calls, [(4, 0x10), (2, 0x30)]);
}

#[test]
fn permission_changes_preserve_native_wheel_until_both_directions_can_run() {
    let dir = WorkDir::new();
    let mut engine = dir.engine();
    let mouse = attach(&mut engine, CID_BACK);
    engine.permissions.accessibility = false;
    engine
        .set_mapping(CID_THUMB_UP, Action::None, false)
        .unwrap();
    assert!(!mouse.lock().unwrap().wheel);
    assert!(!engine.view().mappings[0].active);
    engine
        .set_mapping(CID_THUMB_DOWN, Action::None, false)
        .unwrap();
    assert!(mouse.lock().unwrap().wheel);
    assert_eq!(mouse.lock().unwrap().calls, [(3, 0x20), (3, 0x10)]);
    engine.clear_mapping(CID_THUMB_DOWN, false).unwrap();
    assert!(!mouse.lock().unwrap().wheel);
    engine.permissions.accessibility = true;
    engine.reconcile_mappings();
    assert!(mouse.lock().unwrap().wheel);
    engine.permissions.post_events = false;
    engine.reconcile_mappings();
    assert!(!mouse.lock().unwrap().wheel);
    assert!(engine.shared_actions.read().unwrap().is_empty());
}

#[test]
fn failed_scroll_reports_an_error_once_instead_of_success() {
    let runtime = Mutex::new(RuntimeView::default());
    let (tx, rx) = mpsc::channel();
    for _ in 0..2 {
        report_scroll(Err("no permission".into()), Some("向左滚动"), &runtime, &tx);
    }
    assert_eq!(rx.try_iter().count(), 1);
    assert!(runtime.lock().unwrap().last_error.is_some());
    report_scroll(Ok(()), Some("向左滚动"), &runtime, &tx);
    assert!(runtime.lock().unwrap().last_error.is_none());
}

#[test]
fn function_zero_replies_are_not_gestures() {
    let frame = [0x11, 0xff, 0x09, 0x08, 0x00, 0x53, 0, 0, 0, 0, 0, 0];
    assert_eq!(parse_pressed_cids(&frame, 9), None);
    assert_eq!(parse_thumbwheel_delta(&frame, 9), None);
}

#[test]
fn orphaned_rollback_is_retried_without_a_saved_mapping() {
    let dir = WorkDir::new();
    let mut engine = dir.engine();
    let mouse = attach(&mut engine, CID_BACK);
    mouse.lock().unwrap().fail_readback = true;
    mouse.lock().unwrap().fail_release_once = Some(CID_BACK);
    assert!(engine.set_mapping(CID_BACK, Action::None, false).is_err());
    assert!(engine.mappings.is_empty());
    engine.retry_releases();
    assert!(mouse.lock().unwrap().diverted.is_empty());
    assert!(engine.owned_controls().is_empty());
}

#[test]
fn explicit_refresh_restores_diversions_lost_on_wake() {
    let dir = WorkDir::new();
    let mut engine = dir.engine();
    let mouse = attach(&mut engine, CID_BACK);
    engine.set_mapping(CID_BACK, Action::None, false).unwrap();
    engine
        .set_mapping(CID_THUMB_DOWN, Action::None, false)
        .unwrap();
    mouse.lock().unwrap().diverted.clear();
    mouse.lock().unwrap().wheel = false;
    engine.recheck_controls().unwrap();
    engine.reconcile_mappings();
    assert!(mouse.lock().unwrap().diverted.contains(&CID_BACK));
    assert!(mouse.lock().unwrap().wheel);
    assert!(engine.view().mappings.iter().all(|m| m.active));
}

#[test]
fn unavailable_smartshift_does_not_swallow_button_or_wheel() {
    let dir = WorkDir::new();
    fs::write(
        dir.0.join("config.json"),
        r#"{"version":1,"mappings":{
        "0053":{"action":{"type":"none"},"double_action":{"type":"toggleSmartShift"}},
        "ff02":{"action":{"type":"toggleSmartShift"}}
    }}"#,
    )
    .unwrap();
    let mut engine = dir.engine();
    let mouse = attach(&mut engine, CID_BACK);
    let mappings = engine.view().mappings;
    assert_eq!(mappings.len(), 2);
    assert!(mappings
        .iter()
        .all(|m| !m.active && m.error.as_ref().unwrap().contains("阻尼")));
    assert!(mouse.lock().unwrap().calls.is_empty());
}

#[test]
fn unchanged_battery_does_not_schedule_an_idle_redraw() {
    let dir = WorkDir::new();
    let mut engine = dir.engine();
    let _mouse = attach(&mut engine, CID_BACK);
    let _ = engine.view();
    engine.refresh_battery(false);
    assert!(!engine.needs_view_update());
    engine.device.as_mut().unwrap().battery.percent = Some(10);
    engine.refresh_battery(false);
    assert!(engine.needs_view_update());
    let _ = engine.view();
    engine
        .report_tx
        .send(WorkerReport::Log {
            level: "event",
            message: "updated".into(),
        })
        .unwrap();
    engine.drain_reports();
    assert!(engine.needs_view_update());
}
