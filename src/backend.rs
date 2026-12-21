use crate::engine::{self, Engine};
use crate::model::{Action, AppStateView};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const ENGINE_REFRESH_INTERVAL: Duration = Duration::from_millis(1900);

pub enum UiCommand {
    Refresh,
    ManualRefresh,
    SetMapping { cid: u16, action: Action, double: bool },
    ClearMapping { cid: u16, double: bool },
    RestoreDefaults,
    SetLaunchAtLogin(bool),
    OpenPrivacy(String),
    TestAction(Action),
    Shutdown,
}

pub enum UiMessage {
    State(Box<AppStateView>),
    Toast { kind: &'static str, message: String },
    BusyDone,
    RefreshDone,
}

pub struct Backend {
    tx: Sender<UiCommand>,
    rx: Receiver<UiMessage>,
    join: Option<JoinHandle<()>>,
}

impl Backend {
    pub fn spawn(ctx: eframe::egui::Context) -> Self {
        let (tx, cmd_rx) = mpsc::channel::<UiCommand>();
        let (msg_tx, rx) = mpsc::channel::<UiMessage>();
        let join = thread::Builder::new()
            .name("logi-backend".to_string())
            .spawn(move || backend_main(cmd_rx, msg_tx, ctx))
            .expect("failed to spawn backend thread");
        Backend {
            tx,
            rx,
            join: Some(join),
        }
    }

    pub fn send(&self, cmd: UiCommand) {
        let _ = self.tx.send(cmd);
    }

    pub fn try_recv(&self) -> Option<UiMessage> {
        self.rx.try_recv().ok()
    }

    fn shutdown(&mut self) {
        let _ = self.tx.send(UiCommand::Shutdown);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn send_state(engine: &mut Engine, tx: &Sender<UiMessage>) {
    let _ = tx.send(UiMessage::State(Box::new(engine.view())));
}

fn toast(tx: &Sender<UiMessage>, kind: &'static str, message: impl Into<String>) {
    let _ = tx.send(UiMessage::Toast {
        kind,
        message: message.into(),
    });
}

fn ui_interactive(ctx: &eframe::egui::Context) -> bool {
    ctx.input(|i| i.focused && !i.viewport().minimized.unwrap_or(false))
}

fn backend_main(cmd_rx: Receiver<UiCommand>, tx: Sender<UiMessage>, ctx: eframe::egui::Context) {
    let mut engine = Engine::new();
    send_state(&mut engine, &tx);
    if let Some(error) = engine.config_error() {
        toast(&tx, "error", error);
    }
    let mut last_periodic = Instant::now();

    loop {
        let until_refresh = ENGINE_REFRESH_INTERVAL.saturating_sub(last_periodic.elapsed());
        match cmd_rx.recv_timeout(until_refresh) {
            Ok(UiCommand::Shutdown) => {
                engine.release_device();
                break;
            }
            Ok(cmd) => {
                match cmd {
                    UiCommand::Refresh => {
                        engine.refresh(false);
                        send_state(&mut engine, &tx);
                    }
                    UiCommand::ManualRefresh => {
                        engine.refresh(true);
                        let view = engine.view();
                        let (kind, message) = if !view.permissions.listen_granted {
                            ("error", "当前应用还未获得输入监控权限。若开关已打开，请退出并重新打开应用。")
                        } else if !view.connected {
                            ("error", view.notice.as_deref().unwrap_or("未连接鼠标，请检查蓝牙连接"))
                        } else if let Some(error) = engine.refresh_error() {
                            ("warn", error)
                        } else if !view.permissions.accessibility || !view.permissions.post_events {
                            ("info", "鼠标已连接，发送快捷键还需辅助功能权限")
                        } else if let Some(mapping) = view.mappings.iter().find(|m| !m.active) {
                            ("warn", mapping.error.as_deref().unwrap_or("部分按键映射未生效"))
                        } else if view.device.as_ref().is_some_and(|d| d.battery.percent.is_none()) {
                            ("info", "鼠标已连接，暂时无法读取电量")
                        } else {
                            ("success", "已刷新设备和权限状态")
                        };
                        toast(&tx, kind, message);
                        let _ = tx.send(UiMessage::State(Box::new(view)));
                        let _ = tx.send(UiMessage::RefreshDone);
                    }
                    UiCommand::SetMapping { cid, action, double } => {
                        let label = action.label();
                        let name = engine::control_meta(cid).0;
                        let result = engine.set_mapping(cid, action, double);
                        let trigger = if double { "双击" } else if engine::is_thumb_cid(cid) { "" } else { "单击" };
                        let view = engine.view();
                        let inactive = view.mappings.iter().find(|m| m.cid == cid && !m.active)
                            .and_then(|m| m.error.clone());
                        let _ = tx.send(UiMessage::State(Box::new(view)));
                        match result {
                            Ok(()) => match inactive {
                                Some(reason) => toast(&tx, "warn", format!("映射已保存，{reason}")),
                                None => toast(&tx, "success", format!("{name}{trigger}已映射为 {label}")),
                            },
                            Err(e) => toast(&tx, "error", e),
                        }
                        let _ = tx.send(UiMessage::BusyDone);
                    }
                    UiCommand::ClearMapping { cid, double } => {
                        let result = engine.clear_mapping(cid, double);
                        let view = engine.view();
                        let notice = view.notice.clone();
                        let _ = tx.send(UiMessage::State(Box::new(view)));
                        match result {
                            Ok(()) => toast(&tx, "success", notice.unwrap_or_else(|| "已清除映射".into())),
                            Err(e) => toast(&tx, "error", e),
                        }
                        let _ = tx.send(UiMessage::BusyDone);
                    }
                    UiCommand::RestoreDefaults => {
                        let result = engine.restore_defaults();
                        let view = engine.view();
                        let notice = view.notice.clone();
                        let _ = tx.send(UiMessage::State(Box::new(view)));
                        match result {
                            Ok(()) => toast(&tx, "success", notice.unwrap_or_else(|| "已恢复默认".to_string())),
                            Err(e) => toast(&tx, "error", e),
                        }
                        let _ = tx.send(UiMessage::BusyDone);
                    }
                    UiCommand::SetLaunchAtLogin(enabled) => {
                        let result = engine.set_launch_at_login(enabled);
                        let view = engine.view();
                        let notice = view.notice.clone();
                        let _ = tx.send(UiMessage::State(Box::new(view)));
                        match result {
                            Ok(()) => toast(
                                &tx,
                                "success",
                                notice.unwrap_or_else(|| if enabled { "已开启登录时启动" } else { "已关闭登录时启动" }.to_string()),
                            ),
                            Err(e) => toast(&tx, "error", e),
                        }
                    }
                    UiCommand::OpenPrivacy(kind) => {
                        if let Err(e) = crate::permissions::open_privacy_settings(&kind) {
                            toast(&tx, "error", e);
                        }
                    }
                    UiCommand::TestAction(action) => match engine.test_action(action) {
                        Ok(msg) => toast(&tx, "success", msg),
                        Err(e) => toast(&tx, "error", e),
                    },
                    UiCommand::Shutdown => unreachable!(),
                }
                last_periodic = Instant::now();
                ctx.request_repaint();
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if last_periodic.elapsed() >= ENGINE_REFRESH_INTERVAL {
                    engine.refresh(false);
                    // Keep the HID connection and battery fresh, but only render
                    // while the window is actually in front. Forcing a repaint in
                    // the background made macOS reallocate ~49 MB of GPU buffers
                    // every 1.9 s just to draw a window nobody is looking at.
                    if ui_interactive(&ctx) && engine.needs_view_update() {
                        send_state(&mut engine, &tx);
                        ctx.request_repaint();
                    }
                    last_periodic = Instant::now();
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                engine.release_device();
                break;
            }
        }
    }
}
