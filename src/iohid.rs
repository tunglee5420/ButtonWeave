//! HID++ transport built directly on IOHIDManager.
//!
//! We intentionally do NOT open the mouse's registry entry with
//! IOHIDDeviceCreate + IOHIDDeviceOpen / hidapi: on this BLE mouse that made the
//! composite HID device stop delivering standard pointer reports to macOS, so the
//! cursor froze while our app was running. IOHIDManager with a VendorID/ProductID
//! match keeps the system's pointer pipeline alive (verified on the real device)
//! while still delivering HID++ input reports and accepting output reports.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::{c_char, c_void, CString};
use std::rc::Rc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use crate::hidpp::SUPPORTED_PRODUCT_IDS;

type CFAllocatorRef = *const c_void;
type CFDictionaryRef = *const c_void;
type CFArrayRef = *const c_void;
type CFNumberRef = *const c_void;
type CFStringRef = *const c_void;
type CFRunLoopRef = *mut c_void;
type CFRunLoopSourceRef = *mut c_void;
type IOHIDManagerRef = *mut c_void;
type IOHIDDeviceRef = *mut c_void;
type IOReturn = i32;
type IOOptionBits = u32;
type CFIndex = isize;
type CFTimeInterval = f64;
type IOHIDReportType = u32;

const K_IOHID_REPORT_TYPE_OUTPUT: IOHIDReportType = 1;
const K_CF_NUMBER_SINT32: i32 = 3;
const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_IOHID_OPTIONS_NONE: IOOptionBits = 0;

#[repr(C)]
#[derive(Default)]
struct CFRunLoopSourceContext {
    version: CFIndex,
    info: *mut c_void,
    retain: Option<extern "C" fn(*const c_void) -> *const c_void>,
    release: Option<extern "C" fn(*const c_void)>,
    copy_description: Option<extern "C" fn(*const c_void) -> CFStringRef>,
    equal: Option<extern "C" fn(*const c_void, *const c_void) -> u8>,
    hash: Option<extern "C" fn(*const c_void) -> usize>,
    schedule: Option<extern "C" fn(*mut c_void, CFRunLoopRef, CFStringRef)>,
    cancel: Option<extern "C" fn(*mut c_void, CFRunLoopRef, CFStringRef)>,
    perform: Option<extern "C" fn(*mut c_void)>,
}

type IOHIDReportCallback = extern "C" fn(
    context: *mut c_void,
    result: IOReturn,
    sender: *mut c_void,
    report_type: IOHIDReportType,
    report_id: u32,
    report: *const u8,
    report_length: CFIndex,
);
type IOHIDDeviceCallback =
    extern "C" fn(context: *mut c_void, result: IOReturn, sender: *mut c_void, device: IOHIDDeviceRef);

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOHIDManagerCreate(allocator: CFAllocatorRef, options: IOOptionBits) -> IOHIDManagerRef;
    fn IOHIDManagerSetDeviceMatchingMultiple(manager: IOHIDManagerRef, matching: CFArrayRef);
    fn IOHIDManagerRegisterDeviceMatchingCallback(
        manager: IOHIDManagerRef,
        callback: IOHIDDeviceCallback,
        context: *mut c_void,
    );
    fn IOHIDManagerRegisterDeviceRemovalCallback(
        manager: IOHIDManagerRef,
        callback: IOHIDDeviceCallback,
        context: *mut c_void,
    );
    fn IOHIDManagerRegisterInputReportCallback(
        manager: IOHIDManagerRef,
        callback: IOHIDReportCallback,
        context: *mut c_void,
    );
    fn IOHIDManagerScheduleWithRunLoop(
        manager: IOHIDManagerRef,
        run_loop: CFRunLoopRef,
        mode: CFStringRef,
    );
    fn IOHIDManagerUnscheduleFromRunLoop(
        manager: IOHIDManagerRef,
        run_loop: CFRunLoopRef,
        mode: CFStringRef,
    );
    fn IOHIDManagerOpen(manager: IOHIDManagerRef, options: IOOptionBits) -> IOReturn;
    fn IOHIDManagerClose(manager: IOHIDManagerRef, options: IOOptionBits) -> IOReturn;
    fn IOHIDDeviceSetReport(
        device: IOHIDDeviceRef,
        report_type: IOHIDReportType,
        report_id: CFIndex,
        report: *const u8,
        report_length: CFIndex,
    ) -> IOReturn;
    fn IOHIDDeviceGetProperty(device: IOHIDDeviceRef, key: CFStringRef) -> *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRetain(cf: *const c_void) -> *const c_void;
    fn CFRelease(cf: *const c_void);
    fn CFStringCreateWithCString(
        allocator: CFAllocatorRef,
        c_str: *const c_char,
        encoding: u32,
    ) -> CFStringRef;
    fn CFNumberCreate(
        allocator: CFAllocatorRef,
        number_type: i32,
        value_ptr: *const c_void,
    ) -> CFNumberRef;
    fn CFNumberGetValue(number: CFNumberRef, number_type: i32, value_ptr: *mut c_void) -> u8;
    fn CFDictionaryCreate(
        allocator: CFAllocatorRef,
        keys: *const *const c_void,
        values: *const *const c_void,
        num_values: CFIndex,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFDictionaryRef;
    fn CFArrayCreate(
        allocator: CFAllocatorRef,
        values: *const *const c_void,
        num_values: CFIndex,
        callbacks: *const c_void,
    ) -> CFArrayRef;
    fn CFRunLoopGetCurrent() -> CFRunLoopRef;
    fn CFRunLoopSourceCreate(
        allocator: CFAllocatorRef,
        order: CFIndex,
        context: *mut CFRunLoopSourceContext,
    ) -> CFRunLoopSourceRef;
    fn CFRunLoopAddSource(rl: CFRunLoopRef, source: CFRunLoopSourceRef, mode: CFStringRef);
    fn CFRunLoopSourceInvalidate(source: CFRunLoopSourceRef);
    fn CFRunLoopSourceSignal(source: CFRunLoopSourceRef);
    fn CFRunLoopWakeUp(rl: CFRunLoopRef);
    fn CFRunLoopRunInMode(
        mode: CFStringRef,
        seconds: CFTimeInterval,
        return_after_source_handled: u8,
    ) -> i32;
    static kCFRunLoopDefaultMode: CFStringRef;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
    static kCFTypeArrayCallBacks: u8;
}

// The source keeps a signal pending even if a command arrives between checking
// the channel and entering CFRunLoopRunInMode. A wakeup alone can be lost.
struct CommandWake {
    run_loop: CFRunLoopRef,
    source: CFRunLoopSourceRef,
}

// SAFETY: Both references are retained for the lifetime of this handle.
// Only the thread-safe signal/wakeup operations are shared across threads.
unsafe impl Send for CommandWake {}
unsafe impl Sync for CommandWake {}

impl CommandWake {
    fn install() -> Option<Arc<Self>> {
        // Returning from this callback makes the loop check the command queue.
        extern "C" fn perform(_: *mut c_void) {}
        let mut context = CFRunLoopSourceContext {
            perform: Some(perform),
            ..Default::default()
        };
        unsafe {
            let source = CFRunLoopSourceCreate(std::ptr::null(), 0, &mut context);
            if source.is_null() {
                return None;
            }
            let run_loop = CFRunLoopGetCurrent();
            CFRetain(run_loop);
            CFRunLoopAddSource(run_loop, source, kCFRunLoopDefaultMode);
            Some(Arc::new(Self { run_loop, source }))
        }
    }

    fn signal(&self) {
        unsafe {
            CFRunLoopSourceSignal(self.source);
            CFRunLoopWakeUp(self.run_loop);
        }
    }
}

impl Drop for CommandWake {
    fn drop(&mut self) {
        unsafe {
            CFRunLoopSourceInvalidate(self.source);
            CFRelease(self.source);
            CFRelease(self.run_loop);
        }
    }
}

type IoReady = Result<(u8, u16, Option<Arc<CommandWake>>), String>;

#[derive(Debug, Clone)]
pub enum HidEvent {
    Notification { frame: Vec<u8>, received_at: Instant },
    Disconnected { reason: String },
}

enum IoCommand {
    Request {
        frame: Vec<u8>,
        reply: SyncSender<Result<Vec<u8>, String>>,
        timeout: Duration,
    },
    Stop,
}

struct Pending {
    header: [u8; 3],
    reply: SyncSender<Result<Vec<u8>, String>>,
    deadline: Instant,
}

struct IoContext {
    device: Option<IOHIDDeviceRef>,
    device_index: Option<u8>,
    product_id: Option<u16>,
    pending: VecDeque<Pending>,
    event_tx: Sender<HidEvent>,
    removed: bool,
}

impl IoContext {
    fn handle_report(&mut self, sender: IOHIDDeviceRef, report_id: u32, raw: &[u8]) {
        // The manager forwards reports from every matched device, even when
        // several mice share both the product ID and the BLE index (0xff).
        if self.device != Some(sender) {
            return;
        }
        let Some(frame) = normalize_frame(report_id, raw) else {
            return;
        };
        let received_at = Instant::now();
        let error = frame[2] == 0xff;
        if !error && frame[3] & 0x0f == 0 {
            if self.device_index == Some(frame[1]) {
                let _ = self.event_tx.send(HidEvent::Notification {
                    frame: frame.into_owned(),
                    received_at,
                });
            }
            return;
        }
        // A nonzero software ID denotes a reply, including late replies and
        // other clients' traffic. Neither can represent a button or wheel event.
        let header = if error {
            [frame[1], frame[3], frame[4]]
        } else {
            [frame[1], frame[2], frame[3]]
        };
        if let Some(pos) = self.pending.iter().position(|p| p.header == header) {
            if let Some(p) = self.pending.remove(pos) {
                let result = if received_at >= p.deadline {
                    Err("设备响应超时".to_string())
                } else if error {
                    Err(error_text(frame[5]))
                } else {
                    Ok(frame[4..].to_vec())
                };
                let _ = p.reply.send(result);
            }
        }
    }

    fn expire_pending(&mut self, now: Instant, mut next: Instant) -> Instant {
        self.pending.retain(|p| {
            if p.deadline <= now {
                let _ = p.reply.send(Err("设备响应超时".to_string()));
                return false;
            }
            next = next.min(p.deadline);
            true
        });
        next
    }

    fn fail_pending(&mut self, message: &str) {
        while let Some(p) = self.pending.pop_front() {
            let _ = p.reply.send(Err(message.to_string()));
        }
    }
}

fn build_frame(dev_idx: u8, feature: u8, function: u8, swid: u8, params: &[u8]) -> Vec<u8> {
    let mut frame = vec![0u8; 20];
    frame[0] = 0x11;
    frame[1] = dev_idx;
    frame[2] = feature;
    frame[3] = (function & 0xf0) | swid;
    let n = params.len().min(16);
    frame[4..4 + n].copy_from_slice(&params[..n]);
    frame
}

fn normalize_frame(report_id: u32, raw: &[u8]) -> Option<Cow<'_, [u8]>> {
    // HID++ short and long reports have fixed lengths. A BLE stack may
    // supply the ID separately, leaving the device index as the first byte.
    let (id, len) = match raw.len() {
        6 | 7 => (0x10, 7),
        19 | 20 => (0x11, 20),
        _ => return None,
    };
    if report_id != 0 && report_id != u32::from(id) {
        return None;
    }
    if raw.len() == len {
        return (raw[0] == id).then_some(Cow::Borrowed(raw));
    }
    if report_id == 0 && raw[0] != 0xff {
        return None;
    }
    let mut frame = Vec::with_capacity(len);
    frame.push(id);
    frame.extend_from_slice(raw);
    Some(Cow::Owned(frame))
}

extern "C" fn device_matched_cb(
    context: *mut c_void,
    result: IOReturn,
    _sender: *mut c_void,
    device: IOHIDDeviceRef,
) {
    if context.is_null() || device.is_null() || result != 0 {
        return;
    }
    let cell = unsafe { &*(context as *const RefCell<IoContext>) };
    if let Ok(mut ctx) = cell.try_borrow_mut() {
        if ctx.device.is_none() && !ctx.removed {
            ctx.product_id = device_product_id(device);
            ctx.device = Some(device);
        }
    }
}

extern "C" fn device_removed_cb(
    context: *mut c_void,
    _result: IOReturn,
    _sender: *mut c_void,
    device: IOHIDDeviceRef,
) {
    if context.is_null() {
        return;
    }
    let cell = unsafe { &*(context as *const RefCell<IoContext>) };
    if let Ok(mut ctx) = cell.try_borrow_mut() {
        if ctx.device == Some(device) {
            ctx.device = None;
            ctx.removed = true;
            ctx.fail_pending("鼠标连接已断开");
            let _ = ctx.event_tx.send(HidEvent::Disconnected {
                reason: "鼠标已断开连接".to_string(),
            });
        }
    }
}

extern "C" fn input_report_cb(
    context: *mut c_void,
    result: IOReturn,
    sender: *mut c_void,
    report_type: IOHIDReportType,
    report_id: u32,
    report: *const u8,
    report_length: CFIndex,
) {
    if result != 0
        || report_type != 0
        || context.is_null()
        || report.is_null()
        || report_length <= 0
    {
        return;
    }
    let raw = unsafe { std::slice::from_raw_parts(report, report_length as usize) };
    let cell = unsafe { &*(context as *const RefCell<IoContext>) };
    if let Ok(mut ctx) = cell.try_borrow_mut() {
        ctx.handle_report(sender, report_id, raw);
    }
}

pub struct Hidpp {
    cmd_tx: Sender<IoCommand>,
    wake: Option<Arc<CommandWake>>,
    device_index: u8,
    product_id: u16,
    next_swid: AtomicU8,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Hidpp {
    #[cfg(test)]
    pub(crate) fn mock(
        mut respond: impl FnMut(u8, u8, &[u8]) -> Result<Vec<u8>, String> + Send + 'static,
    ) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let join = thread::spawn(move || {
            while let Ok(IoCommand::Request { frame, reply, .. }) = cmd_rx.recv() {
                let _ = reply.send(respond(frame[2], frame[3] & 0xf0, &frame[4..]));
            }
        });
        Self {
            cmd_tx,
            wake: None,
            device_index: 0xff,
            product_id: SUPPORTED_PRODUCT_IDS[0],
            next_swid: AtomicU8::new(8),
            thread: Mutex::new(Some(join)),
        }
    }

    /// Create an IOHIDManager-based transport for a supported MX Master and return the
    /// notification channel. The manager is bound to VendorID/ProductID only, so
    /// macOS keeps routing standard mouse reports to the system cursor.
    pub fn open() -> Result<(Hidpp, Receiver<HidEvent>), String> {
        let (cmd_tx, cmd_rx) = mpsc::channel::<IoCommand>();
        let (event_tx, event_rx) = mpsc::channel::<HidEvent>();
        // Hand off the wake handle before the IO thread can go idle.
        let (ready_tx, ready_rx) = mpsc::sync_channel::<IoReady>(0);
        let join = thread::Builder::new()
            .name("hidpp-io".to_string())
            .spawn(move || io_thread(cmd_rx, event_tx, ready_tx))
            .map_err(|e| format!("启动 HID 线程失败：{e}"))?;

        match ready_rx.recv_timeout(Duration::from_millis(4000)) {
            Ok(Ok((device_index, product_id, wake))) => {
                eprintln!("[hidpp] connected on device index 0x{device_index:02x} (IOHIDManager)");
                Ok((
                    Hidpp {
                        cmd_tx,
                        wake,
                        device_index,
                        product_id,
                        next_swid: AtomicU8::new(8),
                        thread: Mutex::new(Some(join)),
                    },
                    event_rx,
                ))
            }
            Ok(Err(e)) => {
                let _ = join.join();
                Err(e)
            }
            Err(_) => {
                drop(ready_rx);
                let _ = join.join();
                Err("连接 HID++ 超时。请确认鼠标已唤醒并已授予“输入监控”权限。".to_string())
            }
        }
    }

    pub fn device_index(&self) -> u8 {
        self.device_index
    }

    pub fn product_id(&self) -> u16 {
        self.product_id
    }

    fn next_sw_id(&self) -> u8 {
        let n = self.next_swid.fetch_add(1, Ordering::Relaxed) & 0x07;
        0x08 | n
    }

    fn send_command(&self, command: IoCommand) -> Result<(), String> {
        self.cmd_tx
            .send(command)
            .map_err(|_| "HID 通信线程已停止".to_string())?;
        if let Some(wake) = &self.wake {
            wake.signal();
        }
        Ok(())
    }

    pub fn request(&self, feature_index: u8, function: u8, params: &[u8]) -> Result<Vec<u8>, String> {
        self.request_with_timeout(feature_index, function, params, Duration::from_millis(900))
    }

    fn request_with_timeout(
        &self,
        feature_index: u8,
        function: u8,
        params: &[u8],
        timeout: Duration,
    ) -> Result<Vec<u8>, String> {
        let frame = build_frame(
            self.device_index,
            feature_index,
            function,
            self.next_sw_id(),
            params,
        );
        let (reply_tx, reply_rx) = mpsc::sync_channel(1);
        self.send_command(IoCommand::Request {
            frame,
            reply: reply_tx,
            timeout,
        })?;
        match reply_rx.recv_timeout(timeout + Duration::from_millis(600)) {
            Ok(Ok(data)) => Ok(data),
            Ok(Err(e)) => Err(e),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                Err(format!("设备未响应请求（特性 0x{feature_index:02X} 函数 0x{function:02X}）"))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err("HID 通信线程已停止".to_string()),
        }
    }

    pub fn shutdown(&self) {
        let _ = self.send_command(IoCommand::Stop);
        if let Ok(mut guard) = self.thread.lock() {
            if let Some(handle) = guard.take() {
                let _ = handle.join();
            }
        }
    }
}

impl Drop for Hidpp {
    fn drop(&mut self) {
        let _ = self.send_command(IoCommand::Stop);
    }
}

fn make_matching_dict(pid: u16) -> CFDictionaryRef {
    let vid = i32::from(crate::hidpp::LOGI_VID);
    let pid = pid as i32;
    let vid_key = CString::new("VendorID").unwrap();
    let pid_key = CString::new("ProductID").unwrap();
    unsafe {
        let k1 = CFStringCreateWithCString(
            std::ptr::null(),
            vid_key.as_ptr(),
            K_CF_STRING_ENCODING_UTF8,
        );
        let k2 = CFStringCreateWithCString(
            std::ptr::null(),
            pid_key.as_ptr(),
            K_CF_STRING_ENCODING_UTF8,
        );
        let n1 = CFNumberCreate(
            std::ptr::null(),
            K_CF_NUMBER_SINT32,
            &vid as *const i32 as *const c_void,
        );
        let n2 = CFNumberCreate(
            std::ptr::null(),
            K_CF_NUMBER_SINT32,
            &pid as *const i32 as *const c_void,
        );
        let keys = [k1, k2];
        let values = [n1, n2];
        let dict = CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            2,
            &kCFTypeDictionaryKeyCallBacks as *const u8 as *const c_void,
            &kCFTypeDictionaryValueCallBacks as *const u8 as *const c_void,
        );
        CFRelease(k1);
        CFRelease(k2);
        CFRelease(n1);
        CFRelease(n2);
        dict
    }
}

fn make_matching_array() -> CFArrayRef {
    let dicts = SUPPORTED_PRODUCT_IDS.map(make_matching_dict);
    if dicts.iter().any(|dict| dict.is_null()) {
        for dict in dicts.into_iter().filter(|dict| !dict.is_null()) {
            unsafe { CFRelease(dict) };
        }
        return std::ptr::null();
    }
    let array = unsafe {
        CFArrayCreate(
            std::ptr::null(),
            dicts.as_ptr(),
            dicts.len() as CFIndex,
            &kCFTypeArrayCallBacks as *const u8 as *const c_void,
        )
    };
    for dict in dicts {
        unsafe { CFRelease(dict) };
    }
    array
}

fn device_product_id(device: IOHIDDeviceRef) -> Option<u16> {
    let key = CString::new("ProductID").ok()?;
    unsafe {
        let key = CFStringCreateWithCString(std::ptr::null(), key.as_ptr(), K_CF_STRING_ENCODING_UTF8);
        if key.is_null() { return None; }
        let number = IOHIDDeviceGetProperty(device, key);
        CFRelease(key);
        if number.is_null() { return None; }
        let mut value = 0i32;
        (CFNumberGetValue(number, K_CF_NUMBER_SINT32, &mut value as *mut i32 as *mut c_void) != 0)
            .then_some(value as u16)
    }
}

fn send_frame(
    ctx: &Rc<RefCell<IoContext>>,
    frame: Vec<u8>,
    reply: SyncSender<Result<Vec<u8>, String>>,
    timeout: Duration,
) -> Result<(), String> {
    let mut c = ctx.borrow_mut();
    let Some(dev) = c.device else {
        let _ = reply.send(Err("HID 设备尚未就绪".to_string()));
        return Err("HID 设备尚未就绪".to_string());
    };
    let ret = unsafe {
        IOHIDDeviceSetReport(
            dev,
            K_IOHID_REPORT_TYPE_OUTPUT,
            0x11,
            frame.as_ptr(),
            frame.len() as CFIndex,
        )
    };
    if ret != 0 {
        let msg = format!("写入 HID++ 报告失败（0x{ret:08X}）");
        let _ = reply.send(Err(msg.clone()));
        return Err(msg);
    }
    c.pending.push_back(Pending {
        header: [frame[1], frame[2], frame[3]],
        reply,
        deadline: Instant::now() + timeout,
    });
    Ok(())
}

fn wait_for_io(deadline: Instant) {
    let wait = deadline.saturating_duration_since(Instant::now());
    unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, wait.as_secs_f64(), 1) };
}

fn probe_request(
    ctx: &Rc<RefCell<IoContext>>,
    dev_idx: u8,
    swid: u8,
    feature: u8,
    function: u8,
    params: &[u8],
    timeout: Duration,
) -> Result<Vec<u8>, String> {
    let frame = build_frame(dev_idx, feature, function, swid, params);
    let (tx, rx) = mpsc::sync_channel(1);
    send_frame(ctx, frame, tx, timeout)?;
    let deadline = Instant::now() + timeout;
    loop {
        match rx.try_recv() {
            Ok(res) => return res,
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => return Err("设备响应通道已关闭".to_string()),
        }
        let now = Instant::now();
        if now >= deadline {
            ctx.borrow_mut().expire_pending(now, deadline);
            return Err("设备响应超时".to_string());
        }
        wait_for_io(deadline);
        if ctx.borrow().device.is_none() {
            return Err("鼠标连接已断开".to_string());
        }
    }
}

fn io_thread(
    cmd_rx: Receiver<IoCommand>,
    event_tx: Sender<HidEvent>,
    ready_tx: SyncSender<IoReady>,
) {
    let manager = unsafe { IOHIDManagerCreate(std::ptr::null(), K_IOHID_OPTIONS_NONE) };
    if manager.is_null() {
        let _ = ready_tx.send(Err("无法创建 IOHIDManager".to_string()));
        return;
    }
    let matches = make_matching_array();
    if matches.is_null() {
        unsafe {
            CFRelease(manager);
        }
        let _ = ready_tx.send(Err("无法创建 HID 匹配条件".to_string()));
        return;
    }
    unsafe {
        IOHIDManagerSetDeviceMatchingMultiple(manager, matches);
        CFRelease(matches);
    }

    let ctx = Rc::new(RefCell::new(IoContext {
        device: None,
        device_index: None,
        product_id: None,
        pending: VecDeque::new(),
        event_tx,
        removed: false,
    }));
    let ctx_ptr = Rc::into_raw(ctx.clone()) as *mut c_void;
    unsafe {
        IOHIDManagerRegisterDeviceMatchingCallback(manager, device_matched_cb, ctx_ptr);
        IOHIDManagerRegisterDeviceRemovalCallback(manager, device_removed_cb, ctx_ptr);
        IOHIDManagerRegisterInputReportCallback(manager, input_report_cb, ctx_ptr);
        IOHIDManagerScheduleWithRunLoop(manager, CFRunLoopGetCurrent(), kCFRunLoopDefaultMode);
    }

    let open_ret = unsafe { IOHIDManagerOpen(manager, K_IOHID_OPTIONS_NONE) };
    if open_ret != 0 {
        let msg = if open_ret == 0xe000_02e2u32 as i32 || open_ret == 0xe000_02e1u32 as i32 {
            "没有“输入监控”权限，无法打开鼠标的 HID++ 接口。请先在“设置与权限”中开启权限。".to_string()
        } else {
            format!("无法打开 HID 管理器（0x{open_ret:08X}）。请确认已授予“输入监控”权限。")
        };
        cleanup_manager(manager, ctx_ptr, true);
        let _ = ready_tx.send(Err(msg));
        return;
    }

    // Wait for the IOHIDManager to match the BLE mouse. Matching by VID/PID keeps
    // the standard pointer reports flowing to macOS.
    let match_deadline = Instant::now() + Duration::from_millis(1400);
    while Instant::now() < match_deadline {
        if ctx.borrow().device.is_some() || ctx.borrow().removed {
            break;
        }
        wait_for_io(match_deadline);
    }
    if ctx.borrow().device.is_none() || ctx.borrow().removed {
        cleanup_manager(manager, ctx_ptr, true);
        let _ = ready_tx.send(Err(
            "未发现受支持的 MX Master 3 / 3S / 4 HID++ 接口。请确认鼠标已通过蓝牙连接并被唤醒。".to_string(),
        ));
        return;
    }

    // Discover the device index (0xff for BLE-direct; small USB receiver slots as fallback).
    let mut found: Option<u8> = None;
    let mut swid = 8u8;
    let indices = [0xffu8, 0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06];
    'probe: for idx in indices {
        if let Ok(reply) = probe_request(
            &ctx,
            idx,
            swid,
            0x00,
            0x00,
            &[0x00, 0x01],
            Duration::from_millis(320),
        ) {
            if !reply.is_empty() {
                found = Some(idx);
                break 'probe;
            }
        }
        swid = 0x08 | ((swid + 1) & 0x07);
    }
    let Some(device_index) = found else {
        cleanup_manager(manager, ctx_ptr, true);
        let _ = ready_tx.send(Err(
            "HID 接口已打开，但鼠标没有响应。请移动或点击一下鼠标唤醒它，然后重试。".to_string(),
        ));
        return;
    };

    ctx.borrow_mut().device_index = Some(device_index);
    let product_id = ctx.borrow().product_id.unwrap_or(0);
    let wake = CommandWake::install();
    if ready_tx
        .send(Ok((device_index, product_id, wake.clone())))
        .is_err()
    {
        cleanup_manager(manager, ctx_ptr, true);
        return;
    }

    // HID input and commands both wake the loop immediately. Fall back to
    // polling only if CoreFoundation could not allocate the command source.
    let max_wait = if wake.is_some() {
        Duration::from_secs(60)
    } else {
        Duration::from_millis(8)
    };
    let mut stop = false;
    while !stop {
        loop {
            match cmd_rx.try_recv() {
                Ok(IoCommand::Request {
                    frame,
                    reply,
                    timeout,
                }) => {
                    let _ = send_frame(&ctx, frame, reply, timeout);
                }
                Ok(IoCommand::Stop) => {
                    stop = true;
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    stop = true;
                    break;
                }
            }
        }
        if stop {
            break;
        }
        let now = Instant::now();
        let next = ctx.borrow_mut().expire_pending(now, now + max_wait);
        wait_for_io(next);
        if ctx.borrow().removed {
            break;
        }
    }

    ctx.borrow_mut().fail_pending("HID 通信已停止");
    cleanup_manager(manager, ctx_ptr, true);
}

fn cleanup_manager(manager: IOHIDManagerRef, ctx_ptr: *mut c_void, opened: bool) {
    unsafe {
        IOHIDManagerUnscheduleFromRunLoop(
            manager,
            CFRunLoopGetCurrent(),
            kCFRunLoopDefaultMode,
        );
        if opened {
            IOHIDManagerClose(manager, K_IOHID_OPTIONS_NONE);
        }
        CFRelease(manager);
        // Drop the strong reference created by Rc::into_raw for the callback context.
        let _ = Rc::from_raw(ctx_ptr as *const RefCell<IoContext>);
    }
}

fn error_text(code: u8) -> String {
    let text = match code {
        0x01 => "未知错误",
        0x02 => "无效参数",
        0x03 => "参数超出范围",
        0x04 => "功能未实现",
        0x05 => "设备忙",
        0x06 => "不支持该功能",
        0x07 => "请求被拒绝",
        0x08 => "设备资源不足",
        0x09 => "设备正在重新连接",
        0x0a => "资源不足",
        0x0b => "无效参数长度",
        _ => "设备返回错误",
    };
    format!("HID++ 错误 0x{code:02X}：{text}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(device: IOHIDDeviceRef) -> (IoContext, Receiver<HidEvent>) {
        let (event_tx, events) = mpsc::channel();
        let ctx = IoContext {
            device: Some(device),
            device_index: Some(0xff),
            product_id: None,
            pending: VecDeque::new(),
            event_tx,
            removed: false,
        };
        (ctx, events)
    }

    #[test]
    fn restores_missing_ids_without_mistaking_pointer_reports_for_hidpp() {
        let long = build_frame(0xff, 9, 0x10, 8, &[1, 2]);
        let short = vec![0x10, 0xff, 0xff, 9, 8, 2, 0];
        for frame in [long, short] {
            for id in [0, u32::from(frame[0])] {
                assert_eq!(&*normalize_frame(id, &frame).unwrap(), frame);
                assert_eq!(&*normalize_frame(id, &frame[1..]).unwrap(), frame);
            }
            assert!(normalize_frame(2, &frame).is_none());
            assert!(normalize_frame(2, &frame[1..]).is_none());
        }
        assert!(normalize_frame(0x11, &[0xff, 9, 0]).is_none());
        assert!(normalize_frame(0, &[0; 19]).is_none());
    }

    #[test]
    fn ignores_input_and_replies_from_another_mouse_or_index() {
        let mut devices = [0u8; 2];
        let selected = std::ptr::addr_of_mut!(devices[0]).cast();
        let other = std::ptr::addr_of_mut!(devices[1]).cast();
        let (mut ctx, events) = context(selected);
        let (reply, rx) = mpsc::sync_channel(1);
        ctx.pending.push_back(Pending {
            header: [0xff, 9, 8],
            reply,
            deadline: Instant::now() + Duration::from_secs(1),
        });
        for (device, index) in [(other, 0xff), (selected, 1)] {
            ctx.handle_report(device, 0x11, &build_frame(index, 9, 0, 0, &[0, 0x53]));
            ctx.handle_report(device, 0x11, &build_frame(index, 9, 0, 8, &[1]));
        }
        assert!(events.try_recv().is_err());
        assert!(rx.try_recv().is_err());
        ctx.handle_report(selected, 0x11, &build_frame(0xff, 9, 0, 8, &[2]));
        assert_eq!(rx.try_recv().unwrap().unwrap()[0], 2);
        let notification = build_frame(0xff, 9, 0, 0, &[0, 0x53]);
        ctx.handle_report(selected, 0x11, &notification[1..]);
        assert!(matches!(
            events.try_recv(),
            Ok(HidEvent::Notification { frame, .. }) if frame == notification
        ));
    }

    #[test]
    fn errors_and_late_or_unmatched_replies_never_become_notifications() {
        let mut token = 0u8;
        let device = std::ptr::addr_of_mut!(token).cast();
        let (mut ctx, events) = context(device);
        let (reply, rx) = mpsc::sync_channel(1);
        ctx.pending.push_back(Pending {
            header: [0xff, 9, 8],
            reply,
            deadline: Instant::now(),
        });
        let frame = build_frame(0xff, 9, 0, 8, &[0, 3]);
        ctx.handle_report(device, 0x11, &frame);
        assert!(rx.try_recv().unwrap().is_err());
        for swid in 1..=15 {
            ctx.handle_report(device, 0x11, &build_frame(0xff, 9, 0, swid, &[0, 3]));
        }
        let (reply, rx) = mpsc::sync_channel(1);
        ctx.pending.push_back(Pending {
            header: [0xff, 0, 8],
            reply,
            deadline: Instant::now() + Duration::from_secs(1),
        });
        let error = [0x10, 0xff, 0xff, 0, 8, 2, 0];
        ctx.handle_report(device, 0x10, &error);
        assert_eq!(rx.try_recv().unwrap(), Err(error_text(2)));
        ctx.handle_report(device, 0x10, &error);
        assert!(events.try_recv().is_err());
    }

    #[test]
    fn only_expired_requests_fail_and_next_request_sets_the_wait_limit() {
        let mut token = 0u8;
        let (mut ctx, _events) = context(std::ptr::addr_of_mut!(token).cast());
        let now = Instant::now();
        let limit = now + Duration::from_secs(60);
        let soon = now + Duration::from_millis(30);
        let (reply, active) = mpsc::sync_channel(1);
        ctx.pending.push_back(Pending {
            header: [0xff, 9, 8],
            reply,
            deadline: soon,
        });
        let (reply, expired) = mpsc::sync_channel(1);
        ctx.pending.push_back(Pending {
            header: [0xff, 9, 9],
            reply,
            deadline: now,
        });
        assert_eq!(ctx.expire_pending(now, limit), soon);
        assert!(expired.try_recv().unwrap().is_err());
        assert!(active.try_recv().is_err());
        assert_eq!(ctx.expire_pending(soon, limit), limit);
        assert!(active.try_recv().unwrap().is_err());
        assert!(ctx.pending.is_empty());
    }

    #[test]
    fn command_signal_survives_the_gap_before_run_loop_wait() {
        let wake = CommandWake::install().unwrap();
        let sender = wake.clone();
        thread::spawn(move || sender.signal()).join().unwrap();
        let result = unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 1.0, 1) };
        assert_eq!(result, 4); // kCFRunLoopRunHandledSource
    }
}
