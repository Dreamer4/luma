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
const DWMWCP_ROUND: u32 = 2;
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

pub fn set_borderless_chrome(window: &Window, pure: bool, rounded: bool) {
    let corner = if !pure { DWMWCP_DEFAULT } else if rounded { DWMWCP_ROUND } else { DWMWCP_DONOTROUND };
    set_u32(window, DWMWA_WINDOW_CORNER_PREFERENCE, corner);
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

#[repr(C)]
struct ShFileOpStructW {
    hwnd: *mut c_void,
    func: u32,
    from: *const u16,
    to: *const u16,
    flags: u16,
    any_aborted: i32,
    name_mappings: *mut c_void,
    progress_title: *const u16,
}

#[link(name = "shell32")]
extern "system" {
    fn SHFileOperationW(op: *mut ShFileOpStructW) -> i32;
}

const FO_DELETE: u32 = 0x0003;
const FOF_ALLOWUNDO: u16 = 0x0040;
const FOF_WANTNUKEWARNING: u16 = 0x4000;

/// Recycle Bin deletion through the Explorer shell, which shows the familiar
/// "Are you sure you want to move this file to the Recycle Bin?" dialog
/// (unless the user disabled it in the Recycle Bin properties).
pub fn delete_to_recycle_bin(window: &Window, path: &std::path::Path) -> Result<bool, String> {
    use std::os::windows::ffi::OsStrExt;
    // The path list must end with two NULs.
    let mut from: Vec<u16> = path.as_os_str().encode_wide().collect();
    from.push(0);
    from.push(0);
    let mut op = ShFileOpStructW {
        hwnd: hwnd(window).unwrap_or(std::ptr::null_mut()),
        func: FO_DELETE,
        from: from.as_ptr(),
        to: std::ptr::null(),
        flags: FOF_ALLOWUNDO | FOF_WANTNUKEWARNING,
        any_aborted: 0,
        name_mappings: std::ptr::null_mut(),
        progress_title: std::ptr::null(),
    };
    let rc = unsafe { SHFileOperationW(&mut op) };
    if op.any_aborted != 0 || rc == 0x75 {
        return Ok(false);
    }
    if rc != 0 {
        return Err(format!("Windows error code 0x{rc:X}"));
    }
    Ok(true)
}

#[repr(C)]
#[derive(Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[link(name = "user32")]
extern "system" {
    fn SystemParametersInfoW(action: u32, param: u32, pv: *mut c_void, win_ini: u32) -> i32;
}

const SPI_GETWORKAREA: u32 = 0x0030;

/// Primary monitor's work area (excludes the taskbar).
pub fn work_area() -> Option<(i32, i32, i32, i32)> {
    let mut r = Rect::default();
    let ok = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut r as *mut Rect as *mut c_void, 0) };
    (ok != 0 && r.right > r.left && r.bottom > r.top).then_some((r.left, r.top, r.right, r.bottom))
}
