//! Window management: borderless Pure Image Mode, fullscreen, edge resizing, cursor.

use crate::platform;
use crate::settings::ViewMode;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::window::{Fullscreen, ResizeDirection, Window};

/// Width of the invisible resize border in Pure Image Mode (physical pixels).
pub const RESIZE_BORDER: f64 = 6.0;

/// Apply decorations for `mode`. Pure Image Mode has no title bar and no borders.
pub fn apply_mode(window: &Window, mode: ViewMode, rounded: bool) {
    let pure = mode == ViewMode::Pure;
    window.set_decorations(!pure);
    platform::set_borderless_chrome(window, pure, rounded);
}

/// Windows may restore decorations on maximize/restore/DPI changes; enforce the mode.
pub fn guard_decorations(window: &Window, mode: ViewMode) {
    let want = mode != ViewMode::Pure;
    if window.is_decorated() != want {
        window.set_decorations(want);
    }
}

pub fn set_fullscreen(window: &Window, on: bool) {
    window.set_fullscreen(on.then_some(Fullscreen::Borderless(None)));
}

pub fn is_fullscreen(window: &Window) -> bool {
    window.fullscreen().is_some()
}

/// Which resize edge/corner (if any) the cursor is on.
pub fn resize_direction(pos: PhysicalPosition<f64>, size: PhysicalSize<u32>, border: f64) -> Option<ResizeDirection> {
    let (w, h) = (size.width as f64, size.height as f64);
    let left = pos.x < border;
    let right = pos.x >= w - border;
    let top = pos.y < border;
    let bottom = pos.y >= h - border;
    Some(match (left, right, top, bottom) {
        (true, _, true, _) => ResizeDirection::NorthWest,
        (_, true, true, _) => ResizeDirection::NorthEast,
        (true, _, _, true) => ResizeDirection::SouthWest,
        (_, true, _, true) => ResizeDirection::SouthEast,
        (true, ..) => ResizeDirection::West,
        (_, true, ..) => ResizeDirection::East,
        (_, _, true, _) => ResizeDirection::North,
        (_, _, _, true) => ResizeDirection::South,
        _ => return None,
    })
}

/// Cursor to request through egui (so egui's own cursor bookkeeping stays consistent and the
/// normal cursor is restored as soon as the pointer leaves the border).
pub fn cursor_for(dir: ResizeDirection) -> egui::CursorIcon {
    match dir {
        ResizeDirection::East | ResizeDirection::West => egui::CursorIcon::ResizeHorizontal,
        ResizeDirection::North | ResizeDirection::South => egui::CursorIcon::ResizeVertical,
        ResizeDirection::NorthWest | ResizeDirection::SouthEast => egui::CursorIcon::ResizeNwSe,
        ResizeDirection::NorthEast | ResizeDirection::SouthWest => egui::CursorIcon::ResizeNeSw,
    }
}

/// Resize/move the window so an image of `img` pixels, fitted inside the original
/// viewing box (centre + size, screen coordinates), exactly fills it. The window only sheds
/// the letterbox padding; the picture itself neither moves nor changes size.
pub fn fit_in_box(window: &Window, center: (f64, f64), bx: (u32, u32), img: (u32, u32), enlarge_small: bool) {
    if window.fullscreen().is_some() || window.is_maximized() || img.0 == 0 || img.1 == 0 || bx.0 == 0 || bx.1 == 0 {
        return;
    }
    let (iw, ih) = (img.0 as f64, img.1 as f64);
    let mut scale = (bx.0 as f64 / iw).min(bx.1 as f64 / ih);
    if !enlarge_small {
        scale = scale.min(1.0);
    }
    let w = (iw * scale).round().max(1.0);
    let h = (ih * scale).round().max(1.0);
    let _ = window.request_inner_size(PhysicalSize::new(w as u32, h as u32));
    window.set_outer_position(PhysicalPosition::new((center.0 - w / 2.0).round() as i32, (center.1 - h / 2.0).round() as i32));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_and_corners() {
        let size = PhysicalSize::new(800, 600);
        let p = |x, y| PhysicalPosition::new(x, y);
        assert!(matches!(resize_direction(p(2.0, 300.0), size, 6.0), Some(ResizeDirection::West)));
        assert!(matches!(resize_direction(p(799.0, 300.0), size, 6.0), Some(ResizeDirection::East)));
        assert!(matches!(resize_direction(p(400.0, 1.0), size, 6.0), Some(ResizeDirection::North)));
        assert!(matches!(resize_direction(p(1.0, 1.0), size, 6.0), Some(ResizeDirection::NorthWest)));
        assert!(matches!(resize_direction(p(799.0, 599.0), size, 6.0), Some(ResizeDirection::SouthEast)));
        assert!(resize_direction(p(400.0, 300.0), size, 6.0).is_none());
    }
}
