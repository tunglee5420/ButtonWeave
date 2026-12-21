//! Temporary raw keyboard capture for shortcut recording.
//!
//! macOS system shortcuts such as Control+Left/Right (Switch Space), Cmd+Tab
//! and Cmd+Space are handled below/alongside application event loops. While
//! the user is recording a new shortcut we install a temporary
//! `CGEventTap` at the HID level, read hardware key presses directly and
//! swallow them so the system does not execute them. The tap is removed as
//! soon as recording finishes, is cancelled, or the app loses focus.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

type CGEventRef = *mut c_void;
type CGEventTapProxy = *mut c_void;
type CFMachPortRef = *mut c_void;
type CFRunLoopSourceRef = *mut c_void;
type CFRunLoopRef = *mut c_void;
type CFStringRef = *const c_void;
type CFAllocatorRef = *const c_void;
type CGEventType = u32;
type CGEventMask = u64;
type CFIndex = isize;
type CFTimeInterval = f64;

const KEY_DOWN: CGEventType = 10;
const KEY_UP: CGEventType = 11;
const TAP_DISABLED_BY_TIMEOUT: CGEventType = 0xffff_fffe;
const TAP_DISABLED_BY_USER_INPUT: CGEventType = 0xffff_ffff;
const RUN_LOOP_FINISHED: i32 = 1;
const RUN_LOOP_STOPPED: i32 = 2;
const K_CG_HID_EVENT_TAP: u32 = 0;
const K_CG_HEAD_INSERT_EVENT_TAP: u32 = 0;
const K_CG_EVENT_TAP_OPTION_DEFAULT: u32 = 0;
const K_CG_KEYBOARD_EVENT_KEYCODE: u32 = 9;

type CGEventTapCallBack = extern "C" fn(
    proxy: CGEventTapProxy,
    event_type: CGEventType,
    event: CGEventRef,
    user_info: *mut c_void,
) -> CGEventRef;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events_of_interest: CGEventMask,
        callback: CGEventTapCallBack,
        user_info: *mut c_void,
    ) -> CFMachPortRef;
    fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
    fn CGEventTapIsEnabled(tap: CFMachPortRef) -> bool;
    fn CGEventGetIntegerValueField(event: CGEventRef, field: u32) -> i64;
    fn CGEventGetFlags(event: CGEventRef) -> u64;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFMachPortCreateRunLoopSource(
        allocator: CFAllocatorRef,
        port: CFMachPortRef,
        order: CFIndex,
    ) -> CFRunLoopSourceRef;
    fn CFMachPortInvalidate(port: CFMachPortRef);
    fn CFRelease(cf: *const c_void);
    fn CFRunLoopGetCurrent() -> CFRunLoopRef;
    fn CFRunLoopAddSource(rl: CFRunLoopRef, source: CFRunLoopSourceRef, mode: CFStringRef);
    fn CFRunLoopRemoveSource(rl: CFRunLoopRef, source: CFRunLoopSourceRef, mode: CFStringRef);
    fn CFRunLoopRunInMode(
        mode: CFStringRef,
        seconds: CFTimeInterval,
        return_after_source_handled: u8,
    ) -> i32;
    static kCFRunLoopCommonModes: CFStringRef;
    static kCFRunLoopDefaultMode: CFStringRef;
}

#[derive(Clone, Copy, Debug)]
pub struct CapturedKey {
    pub keycode: u16,
    /// Raw CGEvent flags: shift 1<<17, ctrl 1<<18, alt 1<<19, meta 1<<20.
    pub flags: u64,
}

struct TapContext {
    tx: Sender<CapturedKey>,
    stop: Arc<AtomicBool>,
}

extern "C" fn tap_callback(
    _proxy: CGEventTapProxy,
    event_type: CGEventType,
    event: CGEventRef,
    user_info: *mut c_void,
) -> CGEventRef {
    if user_info.is_null() {
        return event;
    }
    let ctx = unsafe { &*(user_info as *const TapContext) };
    if matches!(
        event_type,
        TAP_DISABLED_BY_TIMEOUT | TAP_DISABLED_BY_USER_INPUT
    ) {
        ctx.stop.store(true, Ordering::Relaxed);
        return event;
    }
    if ctx.stop.load(Ordering::Relaxed) || !matches!(event_type, KEY_DOWN | KEY_UP) {
        return event;
    }
    if event_type == KEY_DOWN && !event.is_null() {
        let keycode =
            unsafe { CGEventGetIntegerValueField(event, K_CG_KEYBOARD_EVENT_KEYCODE) } as u16;
        let flags = unsafe { CGEventGetFlags(event) };
        let _ = ctx.tx.send(CapturedKey { keycode, flags });
    }
    // Swallow both key down and key up so system shortcuts do not execute while
    // we are recording. Modifier flagsChanged events are not subscribed, so
    // normal modifier key state still reaches and leaves applications cleanly.
    std::ptr::null_mut()
}

pub struct KeyCapture {
    rx: Receiver<CapturedKey>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl KeyCapture {
    pub fn start() -> Result<Self, String> {
        let (tx, rx) = mpsc::channel::<CapturedKey>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();
        let thread = thread::Builder::new()
            .name("logi-key-capture".to_string())
            .spawn(move || capture_thread(tx, ready_tx, stop_thread))
            .map_err(|e| format!("启动键盘捕获线程失败：{e}"))?;
        match ready_rx.recv_timeout(Duration::from_millis(1500)) {
            Ok(Ok(())) => Ok(KeyCapture {
                rx,
                stop,
                thread: Some(thread),
            }),
            Ok(Err(e)) => Err(e),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err("键盘捕获线程已退出".into()),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // A blocked system call may outlive the timeout. Let its owner
                // dispose of the tap when it returns without blocking the UI.
                stop.store(true, Ordering::Relaxed);
                Err("键盘捕获初始化超时".to_string())
            }
        }
    }

    pub fn try_recv(&self) -> Result<Option<CapturedKey>, &'static str> {
        match self.rx.try_recv() {
            Ok(key) => Ok(Some(key)),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => Err("系统已停止键盘捕获，请重新录制。"),
        }
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for KeyCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

fn capture_thread(
    tx: Sender<CapturedKey>,
    ready_tx: Sender<Result<(), String>>,
    stop: Arc<AtomicBool>,
) {
    // The tap callback runs on this thread only, while the source is scheduled.
    // Keep its context and all borrowed Core Foundation references on this thread.
    let ctx = TapContext { tx, stop };
    unsafe {
        let mask: CGEventMask = (1u64 << KEY_DOWN) | (1u64 << KEY_UP);
        let port = CGEventTapCreate(
            K_CG_HID_EVENT_TAP,
            K_CG_HEAD_INSERT_EVENT_TAP,
            K_CG_EVENT_TAP_OPTION_DEFAULT,
            mask,
            tap_callback,
            std::ptr::from_ref(&ctx).cast_mut().cast(),
        );
        if port.is_null() {
            let _ = ready_tx.send(Err(
                "无法创建键盘捕获 Tap。请确认 ButtonWeave 已获得“辅助功能”权限。".to_string(),
            ));
            return;
        }
        let source = CFMachPortCreateRunLoopSource(std::ptr::null(), port, 0);
        if source.is_null() {
            CFMachPortInvalidate(port);
            CFRelease(port as *const c_void);
            let _ = ready_tx.send(Err("无法创建键盘捕获事件源".to_string()));
            return;
        }
        let run_loop = CFRunLoopGetCurrent();
        CFRunLoopAddSource(run_loop, source, kCFRunLoopCommonModes);
        if !ctx.stop.load(Ordering::Relaxed) {
            CGEventTapEnable(port, true);
            if !CGEventTapIsEnabled(port) {
                let _ = ready_tx.send(Err("系统未启用键盘捕获，请确认辅助功能授权。".into()));
            } else if ready_tx.send(Ok(())).is_ok() {
                while !ctx.stop.load(Ordering::Relaxed) {
                    let result = CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.01, 1);
                    if matches!(result, RUN_LOOP_FINISHED | RUN_LOOP_STOPPED) {
                        break;
                    }
                }
            }
        }
        CFRunLoopRemoveSource(run_loop, source, kCFRunLoopCommonModes);
        CGEventTapEnable(port, false);
        CFMachPortInvalidate(port);
        CFRelease(source as *const c_void);
        CFRelease(port as *const c_void);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_tap_ends_capture_and_does_not_swallow_more_keys() {
        for reason in [TAP_DISABLED_BY_TIMEOUT, TAP_DISABLED_BY_USER_INPUT] {
            let (tx, rx) = mpsc::channel();
            let stop = Arc::new(AtomicBool::new(false));
            let ctx = TapContext {
                tx,
                stop: stop.clone(),
            };
            let capture = KeyCapture {
                rx,
                stop,
                thread: None,
            };
            let user_info = std::ptr::from_ref(&ctx).cast_mut().cast();
            let event = std::ptr::dangling_mut::<c_void>();
            let proxy = std::ptr::null_mut();
            assert!(capture.try_recv().unwrap().is_none());
            assert!(tap_callback(proxy, KEY_UP, event, user_info).is_null());
            tap_callback(proxy, reason, std::ptr::null_mut(), user_info);
            assert!(ctx.stop.load(Ordering::Relaxed));
            assert_eq!(tap_callback(proxy, KEY_UP, event, user_info), event);
            drop(ctx);
            assert!(capture.try_recv().is_err());
        }
    }
}
