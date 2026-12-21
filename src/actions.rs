use crate::model::Action;
use crate::permissions;
use std::ffi::c_void;
use std::process::Command;
use std::thread;
use std::time::Duration;

type CGEventSourceRef = *mut c_void;
type CGEventRef = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct CGPoint { x: f64, y: f64 }

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventSourceCreate(state_id: i32) -> CGEventSourceRef;
    fn CGEventCreateKeyboardEvent(
        source: CGEventSourceRef,
        virtual_key: u16,
        key_down: bool,
    ) -> CGEventRef;
    fn CGEventCreate(source: CGEventSourceRef) -> CGEventRef;
    fn CGEventGetLocation(event: CGEventRef) -> CGPoint;
    fn CGEventCreateMouseEvent(source: CGEventSourceRef, mouse_type: u32, point: CGPoint, button: u32) -> CGEventRef;
    fn CGEventSetIntegerValueField(event: CGEventRef, field: u32, value: i64);
    fn CGEventCreateScrollWheelEvent2(
        source: CGEventSourceRef,
        units: u32,
        wheel_count: u32,
        wheel1: i32,
        wheel2: i32,
        wheel3: i32,
    ) -> CGEventRef;
    fn CGEventSetFlags(event: CGEventRef, flags: u64);
    fn CGEventPost(tap: u32, event: CGEventRef);
    fn CFRelease(cf: *const c_void);
}

const FLAG_SHIFT: u64 = 1 << 17;
const FLAG_CTRL: u64 = 1 << 18;
const FLAG_ALT: u64 = 1 << 19;
const FLAG_META: u64 = 1 << 20;
const FLAG_NUMERIC_PAD: u64 = 1 << 21;
const FLAG_SECONDARY_FN: u64 = 1 << 23;

const KEY_CMD: u16 = 0x37;
const KEY_SHIFT: u16 = 0x38;
const KEY_ALT: u16 = 0x3a;
const KEY_CTRL: u16 = 0x3b;
const LEFT_MOUSE_DOWN: u32 = 1;
const LEFT_MOUSE_UP: u32 = 2;
const LEFT_BUTTON: u32 = 0;
const MOUSE_EVENT_CLICK_STATE: u32 = 1; // kCGMouseEventClickState

/// Lines scrolled per press when a regular button is mapped to horizontal scroll.
/// Positive scrolls left and negative scrolls right.
const SCROLL_BUTTON_STEP: i32 = 6;

fn app_name(target: &str) -> Result<&str, String> {
    let name = target.trim();
    if name.is_empty()
        || name.len() > 128
        || name.starts_with('-')
        || name.chars().any(char::is_control)
    {
        return Err("请输入有效的应用名称，例如“Safari”或“终端”".to_string());
    }
    Ok(name)
}

fn normalized_url(target: &str) -> Result<String, String> {
    let url = target.trim();
    let invalid = || "请输入以 https://、http:// 或 mailto: 开头的网址".to_string();
    if url.len() > 1024 || url.chars().any(char::is_control) {
        return Err(invalid());
    }
    let (scheme, rest) = url.split_once(':').ok_or_else(invalid)?;
    let scheme = scheme.to_ascii_lowercase();
    match scheme.as_str() {
        "https" | "http" => {
            let authority = rest
                .strip_prefix("//")
                .ok_or_else(invalid)?
                .split(['/', '?', '#'])
                .next()
                .unwrap_or_default();
            if authority.is_empty() || authority.chars().any(char::is_whitespace) {
                return Err(invalid());
            }
        }
        "mailto" => {}
        _ => return Err(invalid()),
    }
    Ok(format!("{scheme}:{rest}"))
}

/// Wait only for Launch Services to accept the request. `open` has no -W flag here.
pub(crate) fn run_open(args: &[&str]) -> Result<(), String> {
    let status = Command::new("/usr/bin/open")
        .args(args)
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("open 返回 {status}"));
    }
    Ok(())
}

pub fn validate_action(mut action: Action) -> Result<Action, String> {
    match &mut action {
        Action::Keystroke {
            code,
            modifiers,
            label,
        } => {
            let keycode = keycode_for(code)
                .ok_or_else(|| format!("暂不支持这个按键：{code}。请换一个常用按键。"))?;
            let mut clean: Vec<String> = Vec::new();
            for m in modifiers.iter() {
                let canonical = match m.as_str() {
                    "meta" | "cmd" | "command" => "meta",
                    "shift" => "shift",
                    "alt" | "option" => "alt",
                    "ctrl" | "control" => "ctrl",
                    other => return Err(format!("未知的修饰键：{other}")),
                };
                if !clean.iter().any(|c| c == canonical) {
                    clean.push(canonical.to_string());
                }
            }
            *modifiers = ["ctrl", "alt", "shift", "meta"]
                .iter()
                .filter(|m| clean.iter().any(|c| c == **m))
                .map(|m| (*m).to_string())
                .collect();
            if (54..=63).contains(&keycode) {
                return Err("组合键必须以普通按键结尾，不能只绑定一个修饰键".to_string());
            }
            *label = keystroke_label(code, modifiers);
        }
        Action::OpenApp { target, .. } => *target = app_name(target)?.to_string(),
        Action::OpenUrl { target, .. } => *target = normalized_url(target)?,
        Action::ToggleSmartShift => {}
        Action::DoubleClick => {}
        Action::ScrollHorizontal { direction, label } => {
            *label = direction.label().to_string();
        }
        Action::None => {}
    }
    Ok(action)
}

pub fn execute_action(action: &Action) -> Result<String, String> {
    match action {
        Action::Keystroke {
            code, modifiers, ..
        } => {
            post_keystroke(code, modifiers)?;
            Ok(format!("已发送快捷键 {}", keystroke_label(code, modifiers)))
        }
        Action::OpenApp { target, .. } => {
            let target = app_name(target)?;
            run_open(&["-a", target]).map_err(|e| format!("无法启动“{target}”：{e}"))?;
            Ok(format!("已打开应用 {target}"))
        }
        Action::OpenUrl { target, .. } => {
            let target = normalized_url(target)?;
            run_open(&[&target]).map_err(|e| format!("无法打开网址：{e}"))?;
            Ok(format!("已打开 {target}"))
        }
        Action::ToggleSmartShift => {
            Err("“切换滚轮阻尼”需要通过已连接鼠标的 ButtonWeave 引擎执行".to_string())
        }
        Action::DoubleClick => {
            post_double_click()?;
            Ok("已双击当前指针位置".to_string())
        }
        Action::ScrollHorizontal { direction, .. } => {
            let lines = match direction {
                crate::model::ScrollDirection::Left => SCROLL_BUTTON_STEP,
                crate::model::ScrollDirection::Right => -SCROLL_BUTTON_STEP,
            };
            post_horizontal_scroll(lines)?;
            Ok(format!("已{}", direction.label()))
        }
        Action::None => Ok("已拦截此按键（无操作）".to_string()),
    }
}

const DOUBLE_CLICK_EVENTS: [(u32, i64); 4] = [
    (LEFT_MOUSE_DOWN, 1),
    (LEFT_MOUSE_UP, 1),
    (LEFT_MOUSE_DOWN, 2),
    (LEFT_MOUSE_UP, 2),
];

fn post_double_click() -> Result<(), String> {
    let access = permissions::snapshot();
    if !access.accessibility {
        return Err("需要“辅助功能”权限才能模拟鼠标点击。请回到首页开启该权限后重试。".into());
    }
    if !access.post_events {
        return Err("macOS 尚未允许当前版本发送鼠标事件。请在辅助功能中确认授权后重启 ButtonWeave。".into());
    }
    unsafe {
        let source = CGEventSourceCreate(1);
        if source.is_null() { return Err("无法创建鼠标事件源".into()); }
        let probe = CGEventCreate(source);
        if probe.is_null() { CFRelease(source); return Err("无法读取当前指针位置".into()); }
        let point = CGEventGetLocation(probe);
        CFRelease(probe);
        let mut events = Vec::with_capacity(DOUBLE_CLICK_EVENTS.len());
        for (kind, state) in DOUBLE_CLICK_EVENTS {
            let event = CGEventCreateMouseEvent(source, kind, point, LEFT_BUTTON);
            if event.is_null() { break; }
            CGEventSetIntegerValueField(event, MOUSE_EVENT_CLICK_STATE, state);
            events.push(event);
        }
        let complete = events.len() == DOUBLE_CLICK_EVENTS.len();
        if complete {
            for (i, event) in events.iter().enumerate() {
                CGEventPost(0, *event);
                if i + 1 < events.len() { thread::sleep(Duration::from_millis(20)); }
            }
        }
        for event in events { CFRelease(event); }
        CFRelease(source);
        if !complete { return Err("无法创建完整的双击事件，未发送点击".into()); }
    }
    Ok(())
}

fn post_keystroke(code: &str, modifiers: &[String]) -> Result<(), String> {
    let access = permissions::snapshot();
    if !access.accessibility {
        return Err("需要“辅助功能”权限才能发送快捷键。请回到首页开启该权限后重试。".to_string());
    }
    if !access.post_events {
        return Err("macOS 尚未允许当前版本发送按键。请在辅助功能中确认授权后重启 ButtonWeave。".into());
    }
    let keycode = keycode_for(code).ok_or_else(|| format!("不支持的按键：{code}"))?;
    let sequence = keystroke_sequence(keycode, modifiers);
    unsafe {
        let source = CGEventSourceCreate(1); // kCGEventSourceStateHIDSystemState
        if source.is_null() {
            return Err("无法创建键盘事件源".into());
        }
        // Allocate every key-up before posting anything to avoid a partial chord.
        let mut events = Vec::with_capacity(sequence.len());
        for &(key, down, flags) in &sequence {
            let event = CGEventCreateKeyboardEvent(source, key, down);
            if event.is_null() {
                break;
            }
            CGEventSetFlags(event, flags);
            events.push(event);
        }
        let complete = events.len() == sequence.len();
        for (event, (key, down, _)) in events.into_iter().zip(sequence) {
            if complete {
                CGEventPost(0, event); // kCGHIDEventTap
                let delay = match (key == keycode, down) {
                    (true, true) => 14,
                    (false, false) => 7,
                    _ => 9,
                };
                thread::sleep(Duration::from_millis(delay));
            }
            CFRelease(event);
        }
        CFRelease(source);
        if !complete {
            return Err("无法创建完整的快捷键事件，未发送按键".into());
        }
    }
    Ok(())
}

// Each event carries the modifier state *after* that key transition.
fn keystroke_sequence(keycode: u16, modifiers: &[String]) -> Vec<(u16, bool, u64)> {
    let keys = [
        ("meta", KEY_CMD, FLAG_META),
        ("ctrl", KEY_CTRL, FLAG_CTRL),
        ("alt", KEY_ALT, FLAG_ALT),
        ("shift", KEY_SHIFT, FLAG_SHIFT),
    ];
    let mut flags = 0;
    let mut events = Vec::with_capacity(2 + 2 * keys.len());
    for (name, key, mask) in keys {
        if modifiers.iter().any(|m| m == name) {
            flags |= mask;
            events.push((key, true, flags));
        }
    }
    // Spaces expects both physical arrow-key flags on the arrow, not Control.
    let key_flags = match keycode {
        123..=126 => flags | FLAG_NUMERIC_PAD | FLAG_SECONDARY_FN,
        _ => flags,
    };
    events.push((keycode, true, key_flags));
    events.push((keycode, false, key_flags));
    for (_, key, mask) in keys.into_iter().rev() {
        if flags & mask != 0 {
            flags &= !mask;
            events.push((key, false, flags));
        }
    }
    events
}

// The fixed-argument API keeps the axis arguments unambiguous on Apple Silicon.
fn horizontal_scroll_event(lines: i32) -> CGEventRef {
    unsafe { CGEventCreateScrollWheelEvent2(std::ptr::null_mut(), 1, 2, 0, lines, 0) }
}

/// Post a horizontal line-scroll event. Positive `lines` scrolls left
/// (content moves right), negative scrolls right.
pub fn post_horizontal_scroll(lines: i32) -> Result<(), String> {
    if lines == 0 {
        return Ok(());
    }
    if !permissions::accessibility_granted() {
        return Err("需要“辅助功能”权限才能发送横向滚动".to_string());
    }
    if !permissions::post_events_granted() {
        return Err(
            "macOS 尚未允许发送横向滚动事件。请确认辅助功能授权后重启 ButtonWeave。".into(),
        );
    }
    let event = horizontal_scroll_event(lines);
    if event.is_null() {
        return Err("无法创建横向滚动事件".to_string());
    }
    unsafe {
        CGEventPost(0, event);
        CFRelease(event);
    }
    Ok(())
}

pub fn keystroke_label(code: &str, modifiers: &[String]) -> String {
    let mut out = String::new();
    for m in ["ctrl", "alt", "shift", "meta"] {
        if modifiers.iter().any(|x| x == m) {
            out.push_str(match m {
                "ctrl" => "⌃",
                "alt" => "⌥",
                "shift" => "⇧",
                "meta" => "⌘",
                _ => "",
            });
        }
    }
    out.push_str(&key_label(code));
    out
}

fn key_label(code: &str) -> String {
    match code {
        "Space" => "Space".to_string(),
        "Enter" => "↩".to_string(),
        "Tab" => "⇥".to_string(),
        "Escape" => "Esc".to_string(),
        "Backspace" => "⌫".to_string(),
        "Delete" => "⌦".to_string(),
        "ArrowLeft" => "←".to_string(),
        "ArrowRight" => "→".to_string(),
        "ArrowUp" => "↑".to_string(),
        "ArrowDown" => "↓".to_string(),
        "Home" => "Home".to_string(),
        "End" => "End".to_string(),
        "PageUp" => "Page Up".to_string(),
        "PageDown" => "Page Down".to_string(),
        "Minus" => "-".to_string(),
        "Equal" => "=".to_string(),
        "BracketLeft" => "[".to_string(),
        "BracketRight" => "]".to_string(),
        "Backslash" => "\\".to_string(),
        "Semicolon" => ";".to_string(),
        "Quote" => "'".to_string(),
        "Backquote" => "`".to_string(),
        "Comma" => ",".to_string(),
        "Period" => ".".to_string(),
        "Slash" => "/".to_string(),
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

pub fn keycode_for(code: &str) -> Option<u16> {
    Some(match code {
        "KeyA" => 0,
        "KeyS" => 1,
        "KeyD" => 2,
        "KeyF" => 3,
        "KeyH" => 4,
        "KeyG" => 5,
        "KeyZ" => 6,
        "KeyX" => 7,
        "KeyC" => 8,
        "KeyV" => 9,
        "IntlBackslash" => 10,
        "KeyB" => 11,
        "KeyQ" => 12,
        "KeyW" => 13,
        "KeyE" => 14,
        "KeyR" => 15,
        "KeyY" => 16,
        "KeyT" => 17,
        "Digit1" => 18,
        "Digit2" => 19,
        "Digit3" => 20,
        "Digit4" => 21,
        "Digit6" => 22,
        "Digit5" => 23,
        "Equal" => 24,
        "Digit9" => 25,
        "Digit7" => 26,
        "Minus" => 27,
        "Digit8" => 28,
        "Digit0" => 29,
        "BracketRight" => 30,
        "KeyO" => 31,
        "KeyU" => 32,
        "BracketLeft" => 33,
        "KeyI" => 34,
        "KeyP" => 35,
        "Enter" => 36,
        "KeyL" => 37,
        "KeyJ" => 38,
        "Quote" => 39,
        "KeyK" => 40,
        "Semicolon" => 41,
        "Backslash" => 42,
        "Comma" => 43,
        "Slash" => 44,
        "KeyN" => 45,
        "KeyM" => 46,
        "Period" => 47,
        "Tab" => 48,
        "Space" => 49,
        "Backquote" => 50,
        "Backspace" => 51,
        "Escape" => 53,
        "MetaRight" => 54,
        "MetaLeft" => 55,
        "ShiftRight" => 60,
        "AltRight" => 61,
        "ControlRight" => 62,
        "Fn" => 63,
        "F17" => 64,
        "NumpadDecimal" => 65,
        "NumpadMultiply" => 67,
        "NumpadAdd" => 69,
        "NumLock" => 71,
        "AudioVolumeUp" => 72,
        "AudioVolumeDown" => 73,
        "AudioVolumeMute" => 74,
        "NumpadDivide" => 75,
        "NumpadEnter" => 76,
        "NumpadSubtract" => 78,
        "F18" => 79,
        "F19" => 80,
        "NumpadEqual" => 81,
        "Numpad0" => 82,
        "Numpad1" => 83,
        "Numpad2" => 84,
        "Numpad3" => 85,
        "Numpad4" => 86,
        "Numpad5" => 87,
        "Numpad6" => 88,
        "Numpad7" => 89,
        "F20" => 90,
        "Numpad8" => 91,
        "Numpad9" => 92,
        "F5" => 96,
        "F6" => 97,
        "F7" => 98,
        "F3" => 99,
        "F8" => 100,
        "F9" => 101,
        "F11" => 103,
        "F13" => 105,
        "F16" => 106,
        "F14" => 107,
        "F10" => 109,
        "F12" => 111,
        "F15" => 113,
        "Insert" => 114,
        "Home" => 115,
        "PageUp" => 116,
        "Delete" => 117,
        "F4" => 118,
        "End" => 119,
        "F2" => 120,
        "PageDown" => 121,
        "F1" => 122,
        "ArrowLeft" => 123,
        "ArrowRight" => 124,
        "ArrowDown" => 125,
        "ArrowUp" => 126,
        _ => return None,
    })
}

/// Ordinary keys that may be used as the non-modifier end of a shortcut.
/// macOS virtual key codes are converted back to `KeyboardEvent.code` names
/// while the recording overlay is capturing raw HID keyboard events.
const RECORDABLE_KEYS: &[&str] = &[
    "KeyA", "KeyB", "KeyC", "KeyD", "KeyE", "KeyF", "KeyG", "KeyH", "KeyI", "KeyJ",
    "KeyK", "KeyL", "KeyM", "KeyN", "KeyO", "KeyP", "KeyQ", "KeyR", "KeyS", "KeyT",
    "KeyU", "KeyV", "KeyW", "KeyX", "KeyY", "KeyZ",
    "Digit0", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7",
    "Digit8", "Digit9",
    "Equal", "Minus", "BracketRight", "BracketLeft", "Backslash", "Comma", "Slash",
    "Period", "Quote", "Semicolon", "Backquote", "IntlBackslash",
    "Enter", "Tab", "Space", "Backspace", "Escape",
    "ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown",
    "Home", "End", "PageUp", "PageDown", "Delete", "Insert",
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10",
    "F11", "F12", "F13", "F14", "F15", "F16", "F17", "F18", "F19", "F20",
    "Numpad0", "Numpad1", "Numpad2", "Numpad3", "Numpad4", "Numpad5", "Numpad6",
    "Numpad7", "Numpad8", "Numpad9", "NumpadDecimal", "NumpadMultiply", "NumpadAdd",
    "NumpadDivide", "NumpadEnter", "NumpadSubtract", "NumpadEqual", "NumLock",
    "AudioVolumeUp", "AudioVolumeDown", "AudioVolumeMute",
];

pub fn code_for_keycode(keycode: u16) -> Option<&'static str> {
    if (54..=63).contains(&keycode) {
        // Pure modifier keys and Fn can never finish a shortcut.
        return None;
    }
    RECORDABLE_KEYS
        .iter()
        .copied()
        .find(|code| keycode_for(code) == Some(keycode))
}

/// Key names shown in the shortcut editor. Values are DOM `KeyboardEvent.code`
/// names so the frontend and backend share one vocabulary.
pub const COMMON_KEYS: &[(&str, &str)] = &[
    ("KeyC", "C"),
    ("KeyV", "V"),
    ("KeyX", "X"),
    ("KeyZ", "Z"),
    ("KeyS", "S"),
    ("KeyF", "F"),
    ("KeyA", "A"),
    ("Tab", "Tab"),
    ("Space", "空格"),
    ("Enter", "回车"),
    ("Escape", "Esc"),
    ("ArrowLeft", "←"),
    ("ArrowRight", "→"),
    ("ArrowUp", "↑"),
    ("ArrowDown", "↓"),
    ("Home", "Home"),
    ("End", "End"),
    ("PageUp", "Page Up"),
    ("PageDown", "Page Down"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_click_uses_two_down_up_pairs_and_click_states() {
        assert_eq!(DOUBLE_CLICK_EVENTS, [(1, 1), (2, 1), (1, 2), (2, 2)]);
    }

    #[test]
    fn desktop_shortcuts_match_macos_arrow_events() {
        for (code, key) in [("ArrowLeft", 123), ("ArrowRight", 124)] {
            assert_eq!(
                keystroke_sequence(keycode_for(code).unwrap(), &["ctrl".into()]),
                [
                    (59, true, 0x040000),
                    (key, true, 0xa40000),
                    (key, false, 0xa40000),
                    (59, false, 0),
                ]
            );
        }
    }

    #[test]
    fn regular_shortcuts_release_modifiers_in_reverse_order() {
        assert_eq!(
            keystroke_sequence(21, &["shift".into(), "meta".into()]),
            [
                (KEY_CMD, true, FLAG_META),
                (KEY_SHIFT, true, FLAG_META | FLAG_SHIFT),
                (21, true, FLAG_META | FLAG_SHIFT),
                (21, false, FLAG_META | FLAG_SHIFT),
                (KEY_SHIFT, false, FLAG_META),
                (KEY_CMD, false, 0),
            ]
        );
    }

    #[test]
    fn keycodes_match_macos_ansi_layout() {
        assert_eq!(keycode_for("KeyC"), Some(8));
        assert_eq!(keycode_for("KeyV"), Some(9));
        assert_eq!(keycode_for("Digit4"), Some(21));
        assert_eq!(keycode_for("Space"), Some(49));
        assert_eq!(keycode_for("ArrowLeft"), Some(123));
        assert_eq!(keycode_for("F13"), Some(105));
        assert_eq!(keycode_for("NotAKey"), None);
    }

    #[test]
    fn labels_use_compact_mac_symbols() {
        let mods = vec!["meta".to_string(), "shift".to_string()];
        assert_eq!(keystroke_label("Digit4", &mods), "⇧⌘4");
        assert_eq!(keystroke_label("KeyC", &["meta".to_string()]), "⌘C");
    }

    #[test]
    fn validation_normalizes_and_rejects_bad_actions() {
        let action = Action::Keystroke {
            code: "KeyC".into(),
            modifiers: vec!["command".into(), "shift".into(), "meta".into()],
            label: String::new(),
        };
        let ok = validate_action(action).unwrap();
        match ok {
            Action::Keystroke { modifiers, label, .. } => {
                assert_eq!(modifiers, vec!["shift", "meta"]);
                assert_eq!(label, "⇧⌘C");
            }
            _ => panic!("wrong variant"),
        }
        assert!(validate_action(Action::OpenUrl {
            target: "javascript:alert(1)".into(),
            label: String::new(),
        })
        .is_err());
        assert!(validate_action(Action::OpenApp {
            target: "-rf".into(),
            label: String::new(),
        })
        .is_err());
        for code in ["MetaRight", "ShiftRight", "AltRight", "ControlRight", "Fn"] {
            assert!(validate_action(Action::Keystroke {
                code: code.into(),
                modifiers: vec![],
                label: String::new(),
            })
            .is_err());
        }
    }

    #[test]
    fn url_validation_preserves_the_case_of_the_target() {
        for (raw, expected) in [
            (" HTTPS://Example.org/Case?A=B ", "https://Example.org/Case?A=B"),
            ("HtTp://example.org", "http://example.org"),
            ("MAILTO:Alice@example.org", "mailto:Alice@example.org"),
            ("mailto:", "mailto:"),
        ] {
            let action = |s: &str| Action::OpenUrl {
                target: s.into(),
                label: String::new(),
            };
            assert_eq!(validate_action(action(raw)).unwrap(), action(expected));
            assert_eq!(normalized_url(raw).unwrap(), expected);
        }
        for url in ["https://", "http:///path", "http://a\rb", "file:///tmp", "http://a b"] {
            assert!(normalized_url(url).is_err());
        }
    }

    #[test]
    fn horizontal_event_only_sets_the_second_axis() {
        extern "C" {
            fn CGEventGetIntegerValueField(event: CGEventRef, field: u32) -> i64;
        }
        const DELTA_AXIS_1: u32 = 11;
        const DELTA_AXIS_2: u32 = 12;
        for lines in [-SCROLL_BUTTON_STEP, SCROLL_BUTTON_STEP] {
            let event = horizontal_scroll_event(lines);
            assert!(!event.is_null());
            let (vertical, horizontal) = unsafe {
                let v = CGEventGetIntegerValueField(event, DELTA_AXIS_1);
                let h = CGEventGetIntegerValueField(event, DELTA_AXIS_2);
                CFRelease(event);
                (v, h)
            };
            assert_eq!((vertical, horizontal), (0, i64::from(lines)));
        }
    }

    #[test]
    fn horizontal_scroll_action_gets_direction_label_and_roundtrips_json() {
        let left = validate_action(Action::ScrollHorizontal {
            direction: crate::model::ScrollDirection::Left,
            label: String::new(),
        })
        .unwrap();
        assert_eq!(left.label(), "向左滚动");
        let json = serde_json::to_string(&left).unwrap();
        assert!(json.contains("\"type\":\"scrollHorizontal\""), "{json}");
        assert!(json.contains("\"direction\":\"left\""), "{json}");
        let back: Action = serde_json::from_str(&json).unwrap();
        assert_eq!(back, left);

        let right = validate_action(Action::ScrollHorizontal {
            direction: crate::model::ScrollDirection::Right,
            label: String::new(),
        })
        .unwrap();
        assert_eq!(right.label(), "向右滚动");
    }
}
