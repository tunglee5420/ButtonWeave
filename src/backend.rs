use crate::engine::{self, Engine};
use crate::model::{Action, AppStateView};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub enum UiCommand {
    Refresh,
    Connect,
    SetMapping { cid: u16, action: Action },
    ClearMapping { cid: u16 },
    RestoreDefaults,
    SetLaunchAtLogin(bool),
    TestAction(Action),
    Shutdown,
}

pub enum UiMessage {
    State(AppStateView),
    Toast { kind: &'static str, message: String },
    BusyDone,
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
    let _ = tx.send(UiMessage::State(engine.view()));
}

fn toast(tx: &Sender<UiMessage>, kind: &'static str, message: impl Into<String>) {
    let _ = tx.send(UiMessage::Toast {
        kind,
        message: message.into(),
    });
}

fn backend_main(cmd_rx: Receiver<UiCommand>, tx: Sender<UiMessage>, ctx: eframe::egui::Context) {
    let mut engine = Engine::new();
    send_state(&mut engine, &tx);
    let mut last_periodic = Instant::now();

    loop {
        match cmd_rx.recv_timeout(Duration::from_millis(320)) {
            Ok(UiCommand::Shutdown) => {
                engine.release_device();
                break;
            }
            Ok(cmd) => {
                match cmd {
                    UiCommand::Refresh => {
                        engine.periodic_refresh();
                        send_state(&mut engine, &tx);
                    }
                    UiCommand::Connect => {
                        engine.connect();
                        let view = engine.view();
                        let notice = view.notice.clone();
                        let connected = view.connected;
                        let _ = tx.send(UiMessage::State(view));
                        if let Some(n) = notice {
                            let kind = if connected && n.starts_with("已") { "success" } else { "error" };
                            toast(&tx, kind, n);
                        }
                    }
                    UiCommand::SetMapping { cid, action } => {
                        let label = action.label();
                        let name = engine::control_meta(cid).0;
                        let result = engine.set_mapping(cid, action);
                        send_state(&mut engine, &tx);
                        match result {
                            Ok(()) => toast(&tx, "success", format!("{name} 已映射为 {label}")),
                            Err(e) => toast(&tx, "error", e),
                        }
                        let _ = tx.send(UiMessage::BusyDone);
                    }
                    UiCommand::ClearMapping { cid } => {
                        let name = engine::control_meta(cid).0;
                        let result = engine.clear_mapping(cid);
                        send_state(&mut engine, &tx);
                        match result {
                            Ok(()) => toast(&tx, "success", format!("{name} 已恢复默认功能")),
                            Err(e) => toast(&tx, "error", e),
                        }
                        let _ = tx.send(UiMessage::BusyDone);
                    }
                    UiCommand::RestoreDefaults => {
                        let result = engine.restore_defaults();
                        let view = engine.view();
                        let notice = view.notice.clone();
                        let _ = tx.send(UiMessage::State(view));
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
                        let _ = tx.send(UiMessage::State(view));
                        match result {
                            Ok(()) => toast(
                                &tx,
                                "success",
                                notice.unwrap_or_else(|| if enabled { "已开启登录时启动" } else { "已关闭登录时启动" }.to_string()),
                            ),
                            Err(e) => toast(&tx, "error", e),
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
                if last_periodic.elapsed() >= Duration::from_millis(1900) {
                    engine.periodic_refresh();
                    send_state(&mut engine, &tx);
                    last_periodic = Instant::now();
                    ctx.request_repaint();
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                engine.release_device();
                break;
            }
        }
    }
}
