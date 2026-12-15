//! Windows-specific integration. Everything here is a no-op on other platforms so the
//! application also builds (and can be tested) on Linux/macOS.

#[cfg(windows)]
mod windows;

use winit::window::Window;

/// Make the native title bar follow the app theme (Windows 10 1809+/11).
pub fn set_dark_title_bar(window: &Window, dark: bool) {
    #[cfg(windows)]
    windows::set_dark_title_bar(window, dark);
    #[cfg(not(windows))]
    let _ = (window, dark);
}

/// Remove the 1px DWM accent border and rounded corners while in Pure Image Mode so the
/// photograph reaches the very edge of the window; restore them otherwise.
pub fn set_borderless_chrome(window: &Window, pure: bool, rounded: bool) {
    #[cfg(windows)]
    windows::set_borderless_chrome(window, pure, rounded);
    #[cfg(not(windows))]
    let _ = (window, pure, rounded);
}

/// File-name ordering identical to Windows Explorer's "Name" sort
/// (`StrCmpLogicalW`); a natural, case-insensitive sort elsewhere.
pub fn compare_names(a: &str, b: &str) -> std::cmp::Ordering {
    #[cfg(windows)]
    {
        return windows::compare_names(a, b);
    }
    #[cfg(not(windows))]
    crate::utils::natural_cmp(a, b)
}

/// Bytes of the platform UI font (Segoe UI on Windows) for a native look.
pub fn system_ui_font() -> Option<Vec<u8>> {
    #[cfg(windows)]
    {
        return windows::system_ui_font();
    }
    #[cfg(not(windows))]
    None
}

/// Usable desktop area (monitor minus taskbar) as (left, top, right, bottom) in physical
/// pixels, when the platform can tell. Only the primary monitor is covered.
pub fn work_area() -> Option<(i32, i32, i32, i32)> {
    #[cfg(windows)]
    {
        return windows::work_area();
    }
    #[cfg(not(windows))]
    None
}

/// Move a file to the Recycle Bin using the system's standard confirmation dialog.
/// `Ok(true)` = deleted, `Ok(false)` = the user cancelled.
pub fn delete_to_recycle_bin(window: &Window, path: &std::path::Path) -> Result<bool, String> {
    #[cfg(windows)]
    {
        return windows::delete_to_recycle_bin(window, path);
    }
    #[cfg(not(windows))]
    {
        let _ = window;
        trash::delete(path).map(|_| true).map_err(|e| e.to_string())
    }
}
