use crate::model::Action;
use crate::permissions;
use std::ffi::c_void;
use std::process::Command;
use std::thread;
use std::time::Duration;

type CGEventSourceRef = *mut c_void;
type CGEventRef = *mut c_void;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventSourceCreate(state_id: i32) -> CGEventSourceRef;
    fn CGEventCreateKeyboardEvent(
        source: CGEventSourceRef,
        virtual_key: u16,
        key_down: bool,
    ) -> CGEventRef;
    fn CGEventCreateScrollWheelEvent(
        source: CGEventSourceRef,
        units: u32,
        wheel_count: u32,
        ...
    ) -> CGEventRef;
    fn CGEventSetFlags(event: CGEventRef, flags: u64);
    fn CGEventPost(tap: u32, event: CGEventRef);
    fn CFRelease(cf: *const c_void);
}

const FLAG_SHIFT: u64 = 1 << 17;
const FLAG_CTRL: u64 = 1 << 18;
const FLAG_ALT: u64 = 1 << 19;
const FLAG_META: u64 = 1 << 20;

const KEY_CMD: u16 = 0x37;
const KEY_SHIFT: u16 = 0x38;
const KEY_ALT: u16 = 0x3a;
const KEY_CTRL: u16 = 0x3b;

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
            if keycode == 0x37 || keycode == 0x38 || keycode == 0x3a || keycode == 0x3b {
                return Err("组合键必须以普通按键结尾，不能只绑定一个修饰键".to_string());
            }
            *label = keystroke_label(code, modifiers);
        }
        Action::OpenApp { target, .. } => {
            let t = target.trim();
            if t.is_empty() || t.len() > 128 || t.contains('\0') || t.contains('\n') || t.starts_with('-') {
                return Err("请输入有效的应用名称，例如“Safari”或“终端”".to_string());
            }
            *target = t.to_string();
        }
        Action::OpenUrl { target, .. } => {
            let t = target.trim();
            let allowed = ["https://", "http://", "mailto:"];
            if t.len() > 1024
                || t.contains('\0')
                || t.contains('\n')
                || !allowed.iter().any(|p| t.to_ascii_lowercase().starts_with(p))
            {
                return Err("请输入以 https://、http:// 或 mailto: 开头的网址".to_string());
            }
            *target = t.to_string();
        }
        Action::ToggleSmartShift => {}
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
            Command::new("/usr/bin/open")
                .arg("-a")
                .arg(target)
                .spawn()
                .map_err(|e| format!("无法启动“{target}”：{e}"))?;
            Ok(format!("已打开应用 {target}"))
        }
        Action::OpenUrl { target, .. } => {
            if !(target.starts_with("https://") || target.starts_with("http://") || target.starts_with("mailto:")) {
                return Err("网址协议不被允许".to_string());
            }
            Command::new("/usr/bin/open")
                .arg(target)
                .spawn()
                .map_err(|e| format!("无法打开网址：{e}"))?;
            Ok(format!("已打开 {target}"))
        }
        Action::ToggleSmartShift => {
            Err("“切换滚轮阻尼”需要通过已连接鼠标的 Logi Mouse 引擎执行".to_string())
        }
        Action::None => Ok("已拦截此按键（无操作）".to_string()),
    }
}

fn post_keystroke(code: &str, modifiers: &[String]) -> Result<(), String> {
    if !permissions::accessibility_granted() {
        return Err("需要“辅助功能”权限才能发送快捷键。请回到首页开启该权限后重试。".to_string());
    }
    let keycode = keycode_for(code).ok_or_else(|| format!("不支持的按键：{code}"))?;
    let mut flags = 0u64;
    let mut mod_keys: Vec<(u16, u64)> = Vec::new();
    for m in ["meta", "ctrl", "alt", "shift"] {
        if modifiers.iter().any(|x| x == m) {
            let (key, flag) = match m {
                "meta" => (KEY_CMD, FLAG_META),
                "ctrl" => (KEY_CTRL, FLAG_CTRL),
                "alt" => (KEY_ALT, FLAG_ALT),
                "shift" => (KEY_SHIFT, FLAG_SHIFT),
                _ => unreachable!(),
            };
            flags |= flag;
            mod_keys.push((key, flags));
        }
    }
    unsafe {
        let source = CGEventSourceCreate(1); // kCGEventSourceStateHIDSystemState
        // Press modifiers first so apps that inspect physical modifier state see them.
        for (key, f) in &mod_keys {
            post_key(source, *key, true, *f);
            thread::sleep(Duration::from_millis(9));
        }
        post_key(source, keycode, true, flags);
        thread::sleep(Duration::from_millis(14));
        post_key(source, keycode, false, flags);
        thread::sleep(Duration::from_millis(9));
        for (key, f) in mod_keys.iter().rev() {
            post_key(source, *key, false, *f);
            thread::sleep(Duration::from_millis(7));
        }
        if !source.is_null() {
            CFRelease(source as *const c_void);
        }
    }
    Ok(())
}

unsafe fn post_key(source: CGEventSourceRef, keycode: u16, down: bool, flags: u64) {
    let event = CGEventCreateKeyboardEvent(source, keycode, down);
    if event.is_null() {
        return;
    }
    CGEventSetFlags(event, flags);
    CGEventPost(0, event); // kCGHIDEventTap
    CFRelease(event as *const c_void);
}

/// Post a horizontal line-scroll event. Used only for the direction of the
/// thumb wheel that the user has NOT remapped while the other direction is
/// diverted to a custom action, so the default sideways scrolling still works.
pub fn post_horizontal_scroll(lines: i32) -> Result<(), String> {
    if lines == 0 {
        return Ok(());
    }
    if !permissions::accessibility_granted() {
        return Err("需要“辅助功能”权限才能发送横向滚动".to_string());
    }
    unsafe {
        let source = CGEventSourceCreate(1);
        let event = CGEventCreateScrollWheelEvent(source, 1, 2, 0i32, lines);
        if event.is_null() {
            if !source.is_null() {
                CFRelease(source as *const c_void);
            }
            return Err("无法创建横向滚动事件".to_string());
        }
        CGEventPost(0, event);
        CFRelease(event as *const c_void);
        if !source.is_null() {
            CFRelease(source as *const c_void);
        }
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
    }
}
