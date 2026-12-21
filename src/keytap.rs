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
const FLAGS_CHANGED: CGEventType = 12;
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
    fn CGEventTapEnable(tap: CFMachPortRef, enable: u8);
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
    fn CFRunLoopStop(rl: CFRunLoopRef);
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
}

extern "C" fn tap_callback(
    _proxy: CGEventTapProxy,
    event_type: CGEventType,
    event: CGEventRef,
    user_info: *mut c_void,
) -> CGEventRef {
    // Pass through tap-disabled notifications and anything that is not a
    // physical key down/up (we only subscribe to those two event types).
    if event_type != KEY_DOWN && event_type != KEY_UP {
        return event;
    }
    if event_type == KEY_DOWN && !event.is_null() && !user_info.is_null() {
        let ctx = unsafe { &*(user_info as *const TapContext) };
        let keycode = unsafe { CGEventGetIntegerValueField(event, K_CG_KEYBOARD_EVENT_KEYCODE) } as u16;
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
    run_loop: usize,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl KeyCapture {
    pub fn start() -> Result<Self, String> {
        let (tx, rx) = mpsc::channel::<CapturedKey>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<usize, String>>();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = stop.clone();
        let thread = thread::Builder::new()
            .name("logi-key-capture".to_string())
            .spawn(move || capture_thread(tx, ready_tx, stop_thread))
            .map_err(|e| format!("启动键盘捕获线程失败：{e}"))?;
        match ready_rx.recv_timeout(Duration::from_millis(1500)) {
            Ok(Ok(run_loop)) => Ok(KeyCapture {
                rx,
                run_loop,
                stop,
                thread: Some(thread),
            }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                stop.store(true, Ordering::Relaxed);
                unsafe {
                    // The thread may have just published its run loop; best-effort stop.
                    if let Ok(run_loop) = ready_rx.try_recv() {
                        if let Ok(rl) = run_loop {
                            CFRunLoopStop(rl as CFRunLoopRef);
                        }
                    }
                }
                let _ = thread.join();
                Err("键盘捕获初始化超时".to_string())
            }
        }
    }

    pub fn try_recv(&self) -> Option<CapturedKey> {
        self.rx.try_recv().ok()
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if self.run_loop != 0 {
            unsafe {
                CFRunLoopStop(self.run_loop as CFRunLoopRef);
            }
        }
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
    ready_tx: Sender<Result<usize, String>>,
    stop: Arc<AtomicBool>,
) {
    unsafe {
        let ctx_ptr = Box::into_raw(Box::new(TapContext { tx })) as *mut c_void;
        let mask: CGEventMask = (1u64 << KEY_DOWN)
            | (1u64 << KEY_UP)
            | (1u64 << FLAGS_CHANGED);
        // Subscribe to flagsChanged only to keep the keyboard stream exclusive?
        // The callback passes it through; listing it here makes diagnostics in
        // macOS's tap permission list explicit without swallowing modifiers.
        let port = CGEventTapCreate(
            K_CG_HID_EVENT_TAP,
            K_CG_HEAD_INSERT_EVENT_TAP,
            K_CG_EVENT_TAP_OPTION_DEFAULT,
            mask,
            tap_callback,
            ctx_ptr,
        );
        if port.is_null() {
            let _ = Box::from_raw(ctx_ptr as *mut TapContext);
            let _ = ready_tx.send(Err(
                "无法创建键盘捕获 Tap。请确认 ButtonWeave 已获得“辅助功能”权限。".to_string(),
            ));
            return;
        }
        let source = CFMachPortCreateRunLoopSource(std::ptr::null(), port, 0);
        if source.is_null() {
            CFRelease(port as *const c_void);
            let _ = Box::from_raw(ctx_ptr as *mut TapContext);
            let _ = ready_tx.send(Err("无法创建键盘捕获事件源".to_string()));
            return;
        }
        let run_loop = CFRunLoopGetCurrent();
        CFRunLoopAddSource(run_loop, source, kCFRunLoopCommonModes);
        CGEventTapEnable(port, 1);
        let _ = ready_tx.send(Ok(run_loop as usize));
        while !stop.load(Ordering::Relaxed) {
            CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.05, 0);
        }
        CFRunLoopRemoveSource(run_loop, source, kCFRunLoopCommonModes);
        CGEventTapEnable(port, 0);
        CFMachPortInvalidate(port);
        CFRelease(source as *const c_void);
        CFRelease(port as *const c_void);
        let _ = Box::from_raw(ctx_ptr as *mut TapContext);
    }
}
