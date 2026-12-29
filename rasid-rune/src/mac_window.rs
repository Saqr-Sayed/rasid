#![cfg(target_os = "macos")]
//! Accessibility lookup of the frontmost window title.

use std::ffi::{c_char, c_void};

type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type AXUIElementRef = *const c_void;

const UTF8: u32 = 0x0800_0100;
const MAX_TITLE_BYTES: isize = 4 * 1024 * 1024;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
    fn AXUIElementCopyAttributeValue(
        element: AXUIElementRef,
        attribute: CFStringRef,
        value: *mut CFTypeRef,
    ) -> i32;
    static kAXFocusedWindowAttribute: CFStringRef;
    static kAXTitleAttribute: CFStringRef;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: CFTypeRef);
    fn CFGetTypeID(cf: CFTypeRef) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFStringGetLength(s: CFStringRef) -> isize;
    fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
    fn CFStringGetCString(
        s: CFStringRef,
        buffer: *mut c_char,
        buffer_size: isize,
        encoding: u32,
    ) -> u8;
}

/// Reads the focused window title for `pid`; returns empty without Accessibility access.
pub fn focused_window_title(pid: i32) -> String {
    unsafe {
        if AXIsProcessTrusted() == 0 {
            return String::new();
        }
        let element = AXUIElementCreateApplication(pid);
        if element.is_null() {
            return String::new();
        }
        let mut focused: CFTypeRef = std::ptr::null();
        let mut result = String::new();
        if AXUIElementCopyAttributeValue(element, kAXFocusedWindowAttribute, &mut focused) == 0
            && !focused.is_null()
        {
            let mut title: CFTypeRef = std::ptr::null();
            if AXUIElementCopyAttributeValue(focused, kAXTitleAttribute, &mut title) == 0
                && !title.is_null()
            {
                result = copy_cf_string(title);
                CFRelease(title);
            }
            CFRelease(focused);
        }
        CFRelease(element);
        result
    }
}

unsafe fn copy_cf_string(value: CFTypeRef) -> String {
    if value.is_null() || CFGetTypeID(value) != CFStringGetTypeID() {
        return String::new();
    }
    let length = CFStringGetLength(value);
    if length <= 0 {
        return String::new();
    }
    let max_size = CFStringGetMaximumSizeForEncoding(length, UTF8);
    if max_size <= 0 || max_size > MAX_TITLE_BYTES {
        return String::new();
    }
    let mut buf = vec![0u8; max_size as usize + 1];
    if CFStringGetCString(
        value,
        buf.as_mut_ptr().cast::<c_char>(),
        buf.len() as isize,
        UTF8,
    ) == 0
    {
        return String::new();
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).into_owned()
}
