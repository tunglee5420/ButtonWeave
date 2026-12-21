use crate::model::PermissionView;
use std::ffi::{c_char, c_void};
use std::process::Command;

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOHIDCheckAccess(request_type: u32) -> u32;
    fn IOHIDRequestAccess(request_type: u32) -> bool;
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> u8;
    fn CGPreflightPostEventAccess() -> bool;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFStringCreateWithCString(
        alloc: *const c_void,
        c_str: *const c_char,
        encoding: u32,
    ) -> *const c_void;
    fn CFDictionaryCreate(
        alloc: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        num_values: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> *const c_void;
    fn CFRelease(cf: *const c_void);
    static kCFBooleanTrue: *const c_void;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
}

const K_IOHID_REQUEST_TYPE_LISTEN_EVENT: u32 = 1;
const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

/// 0 = granted, 1 = denied, 2 = unknown.
fn listen_access_raw() -> u32 {
    unsafe { IOHIDCheckAccess(K_IOHID_REQUEST_TYPE_LISTEN_EVENT) }
}

pub fn accessibility_granted() -> bool {
    unsafe { AXIsProcessTrusted() != 0 }
}

pub fn snapshot() -> PermissionView {
    let access = listen_access_raw();
    PermissionView {
        listen_access: access,
        listen_granted: access == 0,
        accessibility: accessibility_granted(),
        post_events: unsafe { CGPreflightPostEventAccess() },
    }
}

pub fn request_listen_access() -> PermissionView {
    if listen_access_raw() != 0 {
        unsafe {
            IOHIDRequestAccess(K_IOHID_REQUEST_TYPE_LISTEN_EVENT);
        }
    }
    snapshot()
}

pub fn request_accessibility() -> PermissionView {
    if !accessibility_granted() {
        unsafe {
            let key_bytes = b"AXTrustedCheckOptionPrompt\0";
            let key = CFStringCreateWithCString(
                std::ptr::null(),
                key_bytes.as_ptr() as *const c_char,
                K_CF_STRING_ENCODING_UTF8,
            );
            if !key.is_null() {
                let keys = [key];
                let values = [kCFBooleanTrue];
                let dict = CFDictionaryCreate(
                    std::ptr::null(),
                    keys.as_ptr(),
                    values.as_ptr(),
                    1,
                    &kCFTypeDictionaryKeyCallBacks as *const u8 as *const c_void,
                    &kCFTypeDictionaryValueCallBacks as *const u8 as *const c_void,
                );
                if !dict.is_null() {
                    AXIsProcessTrustedWithOptions(dict);
                    CFRelease(dict);
                }
                CFRelease(key);
            }
        }
    }
    snapshot()
}

pub fn open_privacy_settings(kind: &str) -> Result<(), String> {
    let url = match kind {
        "listen" | "input_monitoring" => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent"
        }
        "accessibility" => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
        }
        "bluetooth" => "x-apple.systempreferences:com.apple.BluetoothSettings",
        _ => return Err("未知的设置页面".to_string()),
    };
    Command::new("/usr/bin/open")
        .arg(url)
        .spawn()
        .map_err(|e| format!("无法打开系统设置：{e}"))?;
    Ok(())
}

