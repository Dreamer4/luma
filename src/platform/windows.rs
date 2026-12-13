//! Thin, dependency-free bindings to the few DWM calls we need.

use std::ffi::c_void;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(hwnd: *mut c_void, attribute: u32, value: *const c_void, size: u32) -> i32;
}

const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWA_BORDER_COLOR: u32 = 34;

const DWMWCP_DEFAULT: u32 = 0;
const DWMWCP_DONOTROUND: u32 = 1;
const DWMWA_COLOR_DEFAULT: u32 = 0xFFFF_FFFF;
const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;

fn hwnd(window: &Window) -> Option<*mut c_void> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get() as *mut c_void),
        _ => None,
    }
}

fn set_u32(window: &Window, attr: u32, value: u32) {
    if let Some(h) = hwnd(window) {
        // Failure is expected on older Windows builds that lack the attribute; ignore it.
        unsafe {
            let _ = DwmSetWindowAttribute(h, attr, &value as *const u32 as *const c_void, 4);
        }
    }
}

pub fn set_dark_title_bar(window: &Window, dark: bool) {
    set_u32(window, DWMWA_USE_IMMERSIVE_DARK_MODE, dark as u32);
}

pub fn set_borderless_chrome(window: &Window, pure: bool) {
    set_u32(window, DWMWA_WINDOW_CORNER_PREFERENCE, if pure { DWMWCP_DONOTROUND } else { DWMWCP_DEFAULT });
    set_u32(window, DWMWA_BORDER_COLOR, if pure { DWMWA_COLOR_NONE } else { DWMWA_COLOR_DEFAULT });
}

#[link(name = "shlwapi")]
extern "system" {
    fn StrCmpLogicalW(a: *const u16, b: *const u16) -> i32;
}

/// Exactly the comparison Explorer uses for its Name column.
pub fn compare_names(a: &str, b: &str) -> std::cmp::Ordering {
    let wa: Vec<u16> = a.encode_utf16().chain(std::iter::once(0)).collect();
    let wb: Vec<u16> = b.encode_utf16().chain(std::iter::once(0)).collect();
    let r = unsafe { StrCmpLogicalW(wa.as_ptr(), wb.as_ptr()) };
    r.cmp(&0).then_with(|| a.cmp(b))
}

pub fn system_ui_font() -> Option<Vec<u8>> {
    let windir = std::env::var_os("WINDIR").or_else(|| std::env::var_os("SystemRoot"))?;
    let dir = std::path::Path::new(&windir).join("Fonts");
    ["segoeui.ttf", "SegoeUI.ttf"].iter().find_map(|f| std::fs::read(dir.join(f)).ok())
}
