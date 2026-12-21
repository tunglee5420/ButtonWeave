mod inspector;
mod layout;
mod secondary;

use crate::actions;
use crate::backend::{Backend, UiCommand, UiMessage};
use crate::engine;
use crate::model::*;
use crate::permissions;
use crate::theme::{self, *};
use crate::tray::{self, Tray, TrayEvent};
use eframe::egui::{
    self, pos2, Align, Align2, Button, Color32, Context, CornerRadius, CursorIcon, Frame, Id, Key,
    Label, Layout, Margin, Rect, RichText, ScrollArea, Sense, Shadow, Stroke, StrokeKind, TextEdit,
    Ui, Vec2,
};
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Buttons,
    Device,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DraftKind {
    Keystroke,
    OpenApp,
    OpenUrl,
    DoubleClick,
    SmartShift,
    Scroll,
    None,
}

#[derive(Clone)]
struct Draft {
    kind: DraftKind,
    code: Option<String>,
    modifiers: Vec<String>,
    target: String,
    scroll_direction: ScrollDirection,
}

impl Draft {
    fn for_control(cid: u16, action: Option<&Action>) -> Self {
        let mut draft = Self::from_action(action);
        // The wheel's unassigned direction scrolls horizontally, including
        // immediately after clearing the mapping in the current editor.
        if action.is_none() && engine::is_thumb_cid(cid) {
            draft.kind = DraftKind::Scroll;
            draft.scroll_direction = if cid == engine::CID_THUMB_UP {
                ScrollDirection::Left
            } else {
                ScrollDirection::Right
            };
        }
        draft
    }

    fn from_action(action: Option<&Action>) -> Self {
        let mut d = Draft {
            kind: DraftKind::Keystroke,
            code: None,
            modifiers: Vec::new(),
            target: String::new(),
            scroll_direction: ScrollDirection::Right,
        };
        if let Some(action) = action {
            match action {
                Action::DoubleClick => d.kind = DraftKind::DoubleClick,
                Action::Keystroke {
                    code, modifiers, ..
                } => {
                    d.kind = DraftKind::Keystroke;
                    d.code = Some(code.clone());
                    d.modifiers = modifiers.clone();
                }
                Action::OpenApp { target, .. } => {
                    d.kind = DraftKind::OpenApp;
                    d.target = target.clone();
                }
                Action::OpenUrl { target, .. } => {
                    d.kind = DraftKind::OpenUrl;
                    d.target = target.clone();
                }
                Action::ToggleSmartShift => {
                    d.kind = DraftKind::SmartShift;
                }
                Action::ScrollHorizontal { direction, .. } => {
                    d.kind = DraftKind::Scroll;
                    d.scroll_direction = *direction;
                }
                Action::None => {
                    d.kind = DraftKind::None;
                }
            }
        }
        d
    }

    fn is_complete(&self) -> bool {
        match self.kind {
            DraftKind::Keystroke => self.code.is_some(),
            DraftKind::OpenApp | DraftKind::OpenUrl => !self.target.trim().is_empty(),
            _ => true,
        }
    }

    fn action(&self) -> Option<Action> {
        match self.kind {
            DraftKind::Keystroke => {
                let code = self.code.clone()?;
                let modifiers = self.modifiers.clone();
                let label = actions::keystroke_label(&code, &modifiers);
                Some(Action::Keystroke {
                    code,
                    modifiers,
                    label,
                })
            }
            DraftKind::OpenApp => {
                let target = self.target.trim().to_string();
                if target.is_empty() {
                    None
                } else {
                    Some(Action::OpenApp {
                        target,
                        label: String::new(),
                    })
                }
            }
            DraftKind::OpenUrl => {
                let target = self.target.trim().to_string();
                if target.is_empty() {
                    None
                } else {
                    Some(Action::OpenUrl {
                        target,
                        label: String::new(),
                    })
                }
            }
            DraftKind::DoubleClick => Some(Action::DoubleClick),
            DraftKind::SmartShift => Some(Action::ToggleSmartShift),
            DraftKind::Scroll => Some(Action::ScrollHorizontal {
                direction: self.scroll_direction,
                label: self.scroll_direction.label().to_string(),
            }),
            DraftKind::None => Some(Action::None),
        }
    }
}

struct Toast {
    kind: &'static str,
    message: String,
    until: Instant,
}

// Build the control lists once per backend update. A frame only needs to
// retain the snapshot while the editor mutates its draft and selection.
struct UiSnapshot {
    state: AppStateView,
    controls: Vec<ControlView>,
    active_cids: Vec<u16>,
}

impl UiSnapshot {
    fn new(mut state: AppStateView) -> Self {
        if let Some(device) = &mut state.device {
            device
                .controls
                .sort_by_key(|c| (slot_order(&c.slot), c.cid));
        }
        let controls = ordered_controls(&state);
        let active_cids = state
            .mappings
            .iter()
            .filter(|m| m.active)
            .map(|m| m.cid)
            .collect();
        Self {
            state,
            controls,
            active_cids,
        }
    }
}

pub struct LogiApp {
    backend: Backend,
    tray: Option<Tray>,
    hidden: bool,
    quitting: bool,
    snapshot: Option<Rc<UiSnapshot>>,
    page: Page,
    selected_cid: Option<u16>,
    editing: bool,
    hovered_row: Option<u16>,
    show_labels: bool,
    draft: Draft,
    other_draft: Draft,
    double: bool,
    capturing: bool,
    key_capture: Option<crate::keytap::KeyCapture>,
    busy: bool,
    refreshing: bool,
    onboarding_dismissed: bool,
    show_onboarding: bool,
    onboarding_key: String,
    confirm_restore: bool,
    toast: Option<Toast>,
    was_focused: bool,
    focus_seen: bool,
}

impl LogiApp {
    pub fn new(cc: &eframe::CreationContext<'_>, background: bool) -> Self {
        let backend = Backend::spawn(cc.egui_ctx.clone());
        backend.send(UiCommand::Refresh);
        let tray = Tray::new(cc.egui_ctx.clone());
        let error = tray.as_ref().err().cloned();
        let mut app = Self {
            backend,
            hidden: background && tray.is_ok(),
            tray: tray.ok(),
            quitting: false,
            snapshot: None,
            page: Page::Buttons,
            selected_cid: None,
            editing: false,
            hovered_row: None,
            show_labels: true,
            draft: Draft::from_action(None),
            other_draft: Draft::from_action(None),
            double: false,
            capturing: false,
            key_capture: None,
            busy: false,
            refreshing: false,
            onboarding_dismissed: false,
            show_onboarding: false,
            onboarding_key: String::new(),
            confirm_restore: false,
            toast: None,
            was_focused: false,
            focus_seen: false,
        };
        if let Some(error) = error {
            tray::set_background(false);
            app.set_toast("error", format!("{error}，关闭窗口将退出应用。"));
        }
        app
    }

    fn handle_window(&mut self, ctx: &Context) {
        use egui::ViewportCommand as Cmd;
        let Some(tray) = &self.tray else { return };
        while let Some(event) = tray.poll() {
            match event {
                TrayEvent::Show => {
                    if self.hidden {
                        tray::set_background(false);
                        self.hidden = false;
                    }
                    ctx.send_viewport_cmd(Cmd::Visible(true));
                    ctx.send_viewport_cmd(Cmd::Minimized(false));
                    ctx.send_viewport_cmd(Cmd::Focus);
                    self.backend.send(UiCommand::Refresh);
                }
                TrayEvent::ToggleLogin => {
                    self.backend
                        .send(UiCommand::SetLaunchAtLogin(tray.login_checked()));
                }
                TrayEvent::Quit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(Cmd::Close);
                    ctx.request_repaint();
                    return;
                }
            }
        }
        if !self.quitting && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(Cmd::CancelClose);
            self.capturing = false;
            self.key_capture.take();
            self.hidden = true;
            self.was_focused = false;
            tray::set_background(true);
            ctx.send_viewport_cmd(Cmd::Visible(false));
        } else if self.hidden && ctx.cumulative_frame_nr() == 0 {
            // eframe shows the window after its first paint. Sending this on
            // every hidden frame would continuously schedule another repaint.
            ctx.send_viewport_cmd(Cmd::Visible(false));
        }
    }

    fn set_toast(&mut self, kind: &'static str, message: impl Into<String>) {
        self.toast = Some(Toast {
            kind,
            message: message.into(),
            until: Instant::now() + Duration::from_millis(3600),
        });
    }

    fn poll_backend(&mut self) {
        while let Some(msg) = self.backend.try_recv() {
            match msg {
                UiMessage::State(state) => self.apply_state(*state),
                UiMessage::Toast { kind, message } => self.set_toast(kind, message),
                UiMessage::RefreshDone => self.refreshing = false,
                UiMessage::BusyDone => self.busy = false,
            }
        }
        if self
            .toast
            .as_ref()
            .is_some_and(|t| Instant::now() >= t.until)
        {
            self.toast = None;
        }
    }

    fn apply_state(&mut self, state: AppStateView) {
        let snapshot = UiSnapshot::new(state);
        let next = &snapshot.state;
        if let Some(tray) = &self.tray {
            tray.set_login(next.settings.launch_at_login);
        }
        let first = self.snapshot.is_none();
        let ready =
            next.connected && next.permissions.listen_granted && next.permissions.accessibility;
        let key = format!(
            "{}|{}|{}",
            next.permissions.listen_granted, next.permissions.accessibility, next.connected
        );
        if !ready {
            if first || key != self.onboarding_key {
                self.onboarding_key = key;
                if !self.onboarding_dismissed {
                    self.show_onboarding = true;
                }
            }
        } else {
            self.onboarding_key = key;
            self.onboarding_dismissed = false;
            self.show_onboarding = false;
        }

        // Keep edits through background refreshes. Drop the draft if the
        // device disconnects or stops reporting the selected control.
        if self
            .selected_cid
            .is_some_and(|cid| !next.connected || !snapshot.controls.iter().any(|c| c.cid == cid))
        {
            self.selected_cid = None;
            self.editing = false;
            self.capturing = false;
            self.hovered_row = None;
            self.draft = Draft::from_action(None);
            self.other_draft = Draft::from_action(None);
            self.double = false;
        }
        if let Some(cid) = self.selected_cid {
            let previous = self
                .snapshot
                .as_ref()
                .and_then(|s| s.state.mappings.iter().find(|m| m.cid == cid));
            let current = next.mappings.iter().find(|m| m.cid == cid);
            for (double, draft) in [
                (self.double, &mut self.draft),
                (!self.double, &mut self.other_draft),
            ] {
                if previous.and_then(|m| mapping_action(m, double)).is_some()
                    && current.and_then(|m| mapping_action(m, double)).is_none()
                {
                    *draft = Draft::for_control(cid, None);
                }
            }
        }
        self.snapshot = Some(Rc::new(snapshot));
    }

    fn select_control(&mut self, cid: u16) {
        let mapping = self
            .snapshot
            .as_ref()
            .and_then(|s| s.state.mappings.iter().find(|m| m.cid == cid));
        self.selected_cid = Some(cid);
        self.editing = true;
        self.double = false;
        self.draft = Draft::for_control(cid, mapping.and_then(|m| mapping_action(m, false)));
        self.other_draft = Draft::from_action(mapping.and_then(|m| mapping_action(m, true)));
        self.capturing = false;
    }

    fn handle_capture(&mut self, ctx: &Context) {
        if !self.capturing {
            self.key_capture.take();
            return;
        }
        let focused = ctx.input(|i| i.focused);
        if !focused {
            self.capturing = false;
            self.key_capture.take();
            return;
        }

        if let Some(capture) = self.key_capture.as_ref() {
            let key = match capture.try_recv() {
                Ok(Some(key)) => key,
                Ok(None) => return,
                Err(error) => {
                    self.capturing = false;
                    self.key_capture.take();
                    self.set_toast("warn", error);
                    return;
                }
            };
            if let Some(code) = actions::code_for_keycode(key.keycode) {
                self.draft.kind = DraftKind::Keystroke;
                self.draft.code = Some(code.to_string());
                self.draft.modifiers = modifiers_from_flags(key.flags);
                self.draft.target.clear();
                self.capturing = false;
                self.key_capture.take();
            }
            return;
        }

        // Keep ordinary key recording available if macOS denies creation of the
        // system event tap. System-reserved shortcuts need the tap above.
        let events = ctx.input(|i| i.events.clone());
        for event in events {
            if let egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = event
            {
                if let Some(code) = egui_key_to_code(key) {
                    self.draft.kind = DraftKind::Keystroke;
                    self.draft.code = Some(code.to_string());
                    self.draft.modifiers = modifiers_to_vec(modifiers);
                    self.draft.target.clear();
                    self.capturing = false;
                    break;
                }
            }
        }
    }

    fn start_capture(&mut self) {
        match crate::keytap::KeyCapture::start() {
            Ok(capture) => {
                self.key_capture = Some(capture);
                self.capturing = true;
            }
            Err(error) => {
                self.capturing = true;
                self.set_toast(
                    "warn",
                    format!("系统级录制不可用，普通按键仍可录入：{error}"),
                );
            }
        }
    }

    fn request_permission(&mut self, kind: &str) {
        match kind {
            "listen" | "input_monitoring" => {
                permissions::request_listen_access();
            }
            "accessibility" => {
                permissions::request_accessibility();
            }
            "all" => {
                permissions::request_listen_access();
                permissions::request_accessibility();
            }
            _ => {}
        }
        self.backend.send(UiCommand::Refresh);
        self.set_toast(
            "info",
            "已发出授权请求。请在系统设置里打开 ButtonWeave 对应开关，然后回到本应用。",
        );
    }

    fn open_privacy(&mut self, kind: &str) {
        self.backend.send(UiCommand::OpenPrivacy(kind.to_owned()));
    }

    fn refresh(&mut self) {
        if !self.refreshing {
            self.refreshing = true;
            self.backend.send(UiCommand::ManualRefresh);
        }
    }

    pub fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.handle_window(ctx);
        self.poll_backend();
        if self.hidden || self.quitting {
            return;
        }
        self.handle_capture(ctx);

        let focused = ctx.input(|i| i.focused);
        if focused && !self.was_focused && self.focus_seen {
            self.backend.send(UiCommand::Refresh);
        }
        self.was_focused = focused;
        self.focus_seen = true;

        let Some(snapshot) = self.snapshot.as_ref().map(Rc::clone) else {
            egui::CentralPanel::default()
                .frame(Frame::NONE.fill(BG))
                .show(ctx, |ui| {
                    ui.centered_and_justified(|ui| {
                        ui.label(
                            RichText::new("正在启动 ButtonWeave…")
                                .font(prop(14.0))
                                .color(MUTED),
                        );
                    });
                });
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        };

        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(BG))
            .show(ctx, |ui| self.workspace(ui, &snapshot));
        self.modals_ui(ctx, &snapshot.state);
        self.toast_ui(ctx);

        if !self.capturing {
            self.key_capture.take();
        }
        if self.capturing || self.refreshing {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }
}

fn centered_button(ui: &mut Ui, size: Vec2, enabled: bool, button: Button<'_>) -> egui::Response {
    ui.allocate_ui_with_layout(
        size,
        Layout::centered_and_justified(egui::Direction::TopDown),
        |ui| {
            ui.spacing_mut().button_padding = Vec2::new(5.0, 3.0);
            ui.add_enabled(enabled, button.truncate())
        },
    )
    .inner
    .on_hover_cursor(CursorIcon::PointingHand)
}

fn primary_button(ui: &mut Ui, text: &str, width: f32, enabled: bool) -> egui::Response {
    centered_button(
        ui,
        Vec2::new(width, 34.0),
        enabled,
        Button::new(RichText::new(text).font(bold(12.5)).color(ACCENT_DARK))
            .fill(ACCENT)
            .stroke(Stroke::NONE)
            .corner_radius(9),
    )
}

fn ghost_button(ui: &mut Ui, text: &str, width: f32, enabled: bool) -> egui::Response {
    centered_button(
        ui,
        Vec2::new(width, 34.0),
        enabled,
        Button::new(RichText::new(text).font(prop(12.5)).color(TEXT_SOFT))
            .fill(CARD)
            .stroke(Stroke::new(1.0_f32, LINE_STRONG))
            .corner_radius(9),
    )
}

fn soft_button(ui: &mut Ui, text: &str, width: f32) -> egui::Response {
    ui.add(
        Button::new(RichText::new(text).font(prop(12.5)).color(ACCENT))
            .fill(accent_a(25))
            .stroke(Stroke::new(1.0_f32, accent_a(46)))
            .corner_radius(CornerRadius::same(9))
            .min_size(Vec2::new(width, 30.0)),
    )
}

fn danger_soft_button(ui: &mut Ui, text: &str, width: f32) -> egui::Response {
    ui.add(
        Button::new(RichText::new(text).font(prop(12.5)).color(DANGER))
            .fill(Color32::from_rgba_unmultiplied(255, 117, 107, 20))
            .stroke(Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(255, 117, 107, 44),
            ))
            .corner_radius(CornerRadius::same(9))
            .min_size(Vec2::new(width, 32.0)),
    )
}

fn choice_button(ui: &mut Ui, text: &str, active: bool) -> egui::Response {
    centered_button(
        ui,
        Vec2::new(ui.available_width(), 32.0),
        true,
        Button::new(RichText::new(text).font(prop(12.0)).color(if active {
            ACCENT
        } else {
            TEXT_SOFT
        }))
        .fill(if active { accent_a(22) } else { FIELD })
        .stroke(Stroke::new(
            1.0_f32,
            if active { accent_a(90) } else { LINE },
        ))
        .corner_radius(8),
    )
}

fn tiny_badge(ui: &mut Ui, text: &str, fill: Color32, fg: Color32) {
    Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(20))
        .inner_margin(Margin::symmetric(7, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).font(prop(11.0)).color(fg));
        });
}

fn modifiers_to_vec(mods: egui::Modifiers) -> Vec<String> {
    let mut out = Vec::new();
    if mods.ctrl {
        out.push("ctrl".to_string());
    }
    if mods.alt {
        out.push("alt".to_string());
    }
    if mods.shift {
        out.push("shift".to_string());
    }
    if mods.command || mods.mac_cmd {
        out.push("meta".to_string());
    }
    out
}

fn modifiers_from_flags(flags: u64) -> Vec<String> {
    [
        (1 << 18, "ctrl"),
        (1 << 19, "alt"),
        (1 << 17, "shift"),
        (1 << 20, "meta"),
    ]
    .into_iter()
    .filter(|(flag, _)| flags & flag != 0)
    .map(|(_, name)| name.to_string())
    .collect()
}

fn egui_key_to_code(key: Key) -> Option<&'static str> {
    Some(match key {
        Key::A => "KeyA",
        Key::B => "KeyB",
        Key::C => "KeyC",
        Key::D => "KeyD",
        Key::E => "KeyE",
        Key::F => "KeyF",
        Key::G => "KeyG",
        Key::H => "KeyH",
        Key::I => "KeyI",
        Key::J => "KeyJ",
        Key::K => "KeyK",
        Key::L => "KeyL",
        Key::M => "KeyM",
        Key::N => "KeyN",
        Key::O => "KeyO",
        Key::P => "KeyP",
        Key::Q => "KeyQ",
        Key::R => "KeyR",
        Key::S => "KeyS",
        Key::T => "KeyT",
        Key::U => "KeyU",
        Key::V => "KeyV",
        Key::W => "KeyW",
        Key::X => "KeyX",
        Key::Y => "KeyY",
        Key::Z => "KeyZ",
        Key::Num0 => "Digit0",
        Key::Num1 => "Digit1",
        Key::Num2 => "Digit2",
        Key::Num3 => "Digit3",
        Key::Num4 => "Digit4",
        Key::Num5 => "Digit5",
        Key::Num6 => "Digit6",
        Key::Num7 => "Digit7",
        Key::Num8 => "Digit8",
        Key::Num9 => "Digit9",
        Key::Space => "Space",
        Key::Enter => "Enter",
        Key::Tab => "Tab",
        Key::Escape => "Escape",
        Key::Backspace => "Backspace",
        Key::Delete => "Delete",
        Key::Insert => "Insert",
        Key::Home => "Home",
        Key::End => "End",
        Key::PageUp => "PageUp",
        Key::PageDown => "PageDown",
        Key::ArrowLeft => "ArrowLeft",
        Key::ArrowRight => "ArrowRight",
        Key::ArrowUp => "ArrowUp",
        Key::ArrowDown => "ArrowDown",
        Key::Minus => "Minus",
        Key::Equals => "Equal",
        Key::OpenBracket => "BracketLeft",
        Key::CloseBracket => "BracketRight",
        Key::Backslash => "Backslash",
        Key::Semicolon => "Semicolon",
        Key::Quote => "Quote",
        Key::Backtick => "Backquote",
        Key::Comma => "Comma",
        Key::Period => "Period",
        Key::Slash => "Slash",
        Key::F1 => "F1",
        Key::F2 => "F2",
        Key::F3 => "F3",
        Key::F4 => "F4",
        Key::F5 => "F5",
        Key::F6 => "F6",
        Key::F7 => "F7",
        Key::F8 => "F8",
        Key::F9 => "F9",
        Key::F10 => "F10",
        Key::F11 => "F11",
        Key::F12 => "F12",
        Key::F13 => "F13",
        Key::F14 => "F14",
        Key::F15 => "F15",
        Key::F16 => "F16",
        Key::F17 => "F17",
        Key::F18 => "F18",
        Key::F19 => "F19",
        Key::F20 => "F20",
        _ => return None,
    })
}

fn cap_label(code: &str) -> String {
    match code {
        "Space" => "Space".into(),
        "Enter" => "↩".into(),
        "Tab" => "⇥".into(),
        "Escape" => "Esc".into(),
        "Backspace" => "⌫".into(),
        "Delete" => "⌦".into(),
        "ArrowLeft" => "←".into(),
        "ArrowRight" => "→".into(),
        "ArrowUp" => "↑".into(),
        "ArrowDown" => "↓".into(),
        "PageUp" => "Page Up".into(),
        "PageDown" => "Page Down".into(),
        "Minus" => "-".into(),
        "Equal" => "=".into(),
        "BracketLeft" => "[".into(),
        "BracketRight" => "]".into(),
        "Backslash" => "\\".into(),
        "Semicolon" => ";".into(),
        "Quote" => "'".into(),
        "Backquote" => "`".into(),
        "Comma" => ",".into(),
        "Period" => ".".into(),
        "Slash" => "/".into(),
        other => {
            if let Some(rest) = other.strip_prefix("Key") {
                rest.to_string()
            } else if let Some(rest) = other.strip_prefix("Digit") {
                rest.to_string()
            } else {
                other.to_string()
            }
        }
    }
}

fn slot_order(slot: &str) -> u8 {
    match slot {
        "left" => 0,
        "right" => 1,
        "middle" => 2,
        "forward" => 3,
        "back" => 4,
        "gesture" => 5,
        "modeshift" => 6,
        "thumb_up" => 7,
        "thumb_down" => 8,
        _ => 9,
    }
}

fn ordered_controls(state: &AppStateView) -> Vec<ControlView> {
    // The firmware's read-only virtual control (0x00D7) is not a physical
    // button the user can press; keep it in the Device-status HID++ inventory
    // but out of the clean 1–9 customization list.
    let Some(device) = &state.device else {
        return Vec::new();
    };
    let mut controls: Vec<_> = device
        .controls
        .iter()
        .filter(|c| !c.virtual_key)
        .cloned()
        .collect();
    // The side thumb wheel is a high-resolution axis (HID++ THUMB_WHEEL
    // 0x2150), not a button in REPROG_CONTROLS_V4. Present its two directions
    // as first-class, configurable controls after the firmware buttons.
    if state.thumbwheel.available {
        for cid in [engine::CID_THUMB_UP, engine::CID_THUMB_DOWN] {
            let (name, role, slot) = engine::control_meta(cid);
            controls.push(ControlView {
                index: if cid == engine::CID_THUMB_UP {
                    254
                } else {
                    255
                },
                cid,
                cid_hex: format!("0x{cid:04X}"),
                task_id: 0,
                name,
                role,
                slot,
                flags: 0,
                flags_list: vec!["高分辨率拇指滚轮".to_string(), "按方向映射".to_string()],
                divertable: true,
                virtual_key: false,
                reserved: false,
                manageable: true,
                mapping_flags: if state.thumbwheel.diverted { 1 } else { 0 },
                mapped_to: cid,
                diverted: state.thumbwheel.diverted,
            });
        }
        controls.sort_by_key(|c| (slot_order(&c.slot), c.cid));
    }
    controls
}

fn slot_icon(slot: &str) -> Icon {
    match slot {
        "left" | "right" | "middle" => Icon::Mouse,
        "forward" => Icon::ChevronRight,
        "back" => Icon::ChevronRight,
        "gesture" => Icon::Finger,
        "modeshift" => Icon::Bolt,
        "thumb_up" => Icon::WheelUp,
        "thumb_down" => Icon::WheelDown,
        _ => Icon::Grid,
    }
}

fn mapping_action(mapping: &MappingView, double: bool) -> Option<&Action> {
    if double {
        mapping.double_action.as_ref()
    } else {
        mapping.single_configured.then_some(&mapping.action)
    }
}

fn mapping_label(mapping: &MappingView) -> String {
    let label = match &mapping.double_action {
        Some(action) if mapping.single_configured => {
            format!("单击 {} · 双击 {}", mapping.action.label(), action.label())
        }
        Some(action) => format!("双击 {}", action.label()),
        None => mapping.action.label(),
    };
    if mapping.active {
        label
    } else {
        format!("未生效 · {label}")
    }
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() > max {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    } else {
        s.to_string()
    }
}

impl eframe::App for LogiApp {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        LogiApp::update(self, ctx, frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inactive_mapping_is_visible_even_in_a_truncated_label() {
        let mut mapping = MappingView {
            cid: 0x0053,
            cid_hex: "0x0053".into(),
            name: "后退侧键".into(),
            role: String::new(),
            slot: "back".into(),
            action: Action::None,
            double_action: Some(Action::OpenApp {
                target: "Safari".into(),
                label: String::new(),
            }),
            single_configured: false,
            active: false,
            error: Some("设备未确认映射".into()),
        };
        let label = mapping_label(&mapping);
        assert!(truncate_chars(&label, 12).starts_with("未生效"));
        assert!(label.contains("Safari"));
        mapping.active = true;
        mapping.error = None;
        assert_eq!(mapping_label(&mapping), "双击 打开 Safari");
    }

    #[test]
    fn cleared_wheel_drafts_use_the_native_scroll_direction() {
        for (cid, expected) in [
            (engine::CID_THUMB_UP, ScrollDirection::Left),
            (engine::CID_THUMB_DOWN, ScrollDirection::Right),
        ] {
            let draft = Draft::for_control(cid, None);
            assert!(draft.is_complete());
            assert!(matches!(
                draft.action(),
                Some(Action::ScrollHorizontal { direction, .. }) if direction == expected
            ));
            let disabled = Draft::for_control(cid, Some(&Action::None));
            assert_eq!(disabled.action(), Some(Action::None));
        }
        assert!(!Draft::for_control(0x0053, None).is_complete());
    }
}
