//! Zoom / pan / orientation state and the math that maps image pixels to screen pixels.
//!
//! All screen quantities are in *physical* pixels. `zoom` is physical pixels per image
//! pixel, so `zoom == 1.0` is true 100%.

use egui::{vec2, Vec2};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fit {
    Window,
    Width,
    Height,
    Actual,
    Free,
}

pub const MIN_ZOOM: f32 = 0.02;
pub const MAX_ZOOM: f32 = 128.0;

#[derive(Clone, Debug)]
pub struct View {
    pub fit: Fit,
    pub zoom: f32,
    /// Point of the (oriented) image, in image pixels, shown at the viewport center.
    pub center: Vec2,
    target_zoom: f32,
    target_center: Vec2,
    /// While a zoom animation runs: (screen point, image point) that must stay aligned.
    anchor: Option<(Vec2, Vec2)>,
    pub rot: u8,
    pub flip_h: bool,
    pub flip_v: bool,
    /// Original image size in pixels (before rotation).
    pub size: (u32, u32),
}

impl Default for View {
    fn default() -> Self {
        Self {
            fit: Fit::Window,
            zoom: 1.0,
            center: Vec2::ZERO,
            target_zoom: 1.0,
            target_center: Vec2::ZERO,
            anchor: None,
            rot: 0,
            flip_h: false,
            flip_v: false,
            size: (1, 1),
        }
    }
}

impl View {
    pub fn oriented_size(&self) -> Vec2 {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        if self.rot % 2 == 1 {
            vec2(h, w)
        } else {
            vec2(w, h)
        }
    }

    /// Reset for a new image: fit to window, no rotation.
    pub fn reset_for_image(&mut self, size: (u32, u32), viewport: Vec2, enlarge: bool) {
        self.size = (size.0.max(1), size.1.max(1));
        self.rot = 0;
        self.flip_h = false;
        self.flip_v = false;
        self.apply_fit(Fit::Window, viewport, enlarge, true);
    }

    pub fn fit_zoom(&self, fit: Fit, viewport: Vec2, enlarge: bool) -> f32 {
        let s = self.oriented_size();
        let z = match fit {
            Fit::Window => (viewport.x / s.x).min(viewport.y / s.y),
            Fit::Width => viewport.x / s.x,
            Fit::Height => viewport.y / s.y,
            Fit::Actual => 1.0,
            Fit::Free => self.target_zoom,
        };
        let z = if matches!(fit, Fit::Window) && !enlarge { z.min(1.0) } else { z };
        z.clamp(MIN_ZOOM, MAX_ZOOM)
    }

    pub fn apply_fit(&mut self, fit: Fit, viewport: Vec2, enlarge: bool, immediate: bool) {
        self.fit = fit;
        self.target_zoom = self.fit_zoom(fit, viewport, enlarge);
        let s = self.oriented_size();
        self.target_center = match fit {
            // Fit to width/height starts at the top/left edge like most viewers.
            Fit::Width => vec2(s.x / 2.0, viewport.y / (2.0 * self.target_zoom)),
            Fit::Height => vec2(viewport.x / (2.0 * self.target_zoom), s.y / 2.0),
            _ => s / 2.0,
        };
        self.target_center = clamp_center(self.target_center, self.target_zoom, s, viewport);
        self.anchor = None;
        if immediate {
            self.zoom = self.target_zoom;
            self.center = self.target_center;
        }
    }

    /// Zoom around `screen_pt` (physical px, relative to the viewport's top-left).
    pub fn zoom_at(&mut self, screen_pt: Vec2, factor: f32, viewport: Vec2) {
        let vc = viewport / 2.0;
        let new_target = (self.target_zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        if (new_target - self.target_zoom).abs() < f32::EPSILON {
            return;
        }
        // Keep the image point currently under the cursor fixed.
        let (anchor_screen, anchor_img) = match self.anchor {
            Some(a) => a,
            None => (screen_pt, self.center + (screen_pt - vc) / self.zoom),
        };
        let anchor_screen = if self.anchor.is_some() && (anchor_screen - screen_pt).length() > 1.0 {
            // Pointer moved while animating: re-anchor under the new pointer position.
            let img = self.center + (screen_pt - vc) / self.zoom;
            self.anchor = Some((screen_pt, img));
            screen_pt
        } else {
            anchor_screen
        };
        let anchor_img = self.anchor.map(|a| a.1).unwrap_or(anchor_img);
        self.anchor = Some((anchor_screen, anchor_img));
        self.target_zoom = new_target;
        self.fit = Fit::Free;
    }

    pub fn zoom_to(&mut self, zoom: f32, screen_pt: Vec2, viewport: Vec2) {
        let factor = zoom / self.target_zoom;
        self.zoom_at(screen_pt, factor, viewport);
    }

    pub fn pan_by(&mut self, delta_screen: Vec2, viewport: Vec2) {
        let s = self.oriented_size();
        self.center = clamp_center(self.center - delta_screen / self.zoom, self.zoom, s, viewport);
        self.target_center = self.center;
        self.target_zoom = self.zoom;
        self.anchor = None;
        self.fit = Fit::Free;
    }

    /// True if the image is larger than the viewport on at least one axis.
    pub fn pannable(&self, viewport: Vec2) -> bool {
        let s = self.oriented_size() * self.zoom;
        s.x > viewport.x + 0.5 || s.y > viewport.y + 0.5
    }

    /// Advance animation. Returns true while still animating.
    pub fn update(&mut self, dt: f32, viewport: Vec2) -> bool {
        let s = self.oriented_size();
        let k = 1.0 - (-dt * 18.0).exp();
        let mut animating = false;
        if (self.zoom - self.target_zoom).abs() > self.target_zoom * 0.0005 {
            // Interpolate in log space so zooming feels uniform.
            let lz = self.zoom.ln() + (self.target_zoom.ln() - self.zoom.ln()) * k;
            self.zoom = lz.exp();
            animating = true;
        } else {
            self.zoom = self.target_zoom;
        }
        if let Some((screen, img)) = self.anchor {
            self.center = img - (screen - viewport / 2.0) / self.zoom;
            if !animating {
                self.anchor = None;
            }
            self.target_center = clamp_center(self.center, self.zoom, s, viewport);
            self.center = self.target_center;
        } else if (self.center - self.target_center).length() > 0.05 {
            self.center += (self.target_center - self.center) * k;
            animating = true;
        } else {
            self.center = self.target_center;
        }
        self.center = clamp_center(self.center, self.zoom, s, viewport);
        animating
    }

    pub fn is_animating(&self) -> bool {
        (self.zoom - self.target_zoom).abs() > self.target_zoom * 0.0005
            || (self.center - self.target_center).length() > 0.05
    }

    /// Called when the viewport size changed.
    pub fn on_resize(&mut self, viewport: Vec2, enlarge: bool) {
        if self.fit != Fit::Free {
            self.apply_fit(self.fit, viewport, enlarge, true);
        } else {
            let s = self.oriented_size();
            self.center = clamp_center(self.center, self.zoom, s, viewport);
            self.target_center = self.center;
        }
    }

    pub fn rotate(&mut self, cw: bool, viewport: Vec2, enlarge: bool) {
        // Flips are applied in display space after rotation, so mirror state is unaffected
        // visually, but the direction of the next rotation must follow what the user sees.
        let mirrored = self.flip_h ^ self.flip_v;
        let step_cw = cw ^ mirrored;
        self.rot = if step_cw { (self.rot + 1) % 4 } else { (self.rot + 3) % 4 };
        self.refit_after_orientation_change(viewport, enlarge);
    }

    pub fn flip(&mut self, horizontal: bool, viewport: Vec2, enlarge: bool) {
        if horizontal {
            self.flip_h = !self.flip_h;
        } else {
            self.flip_v = !self.flip_v;
        }
        self.refit_after_orientation_change(viewport, enlarge);
    }

    fn refit_after_orientation_change(&mut self, viewport: Vec2, enlarge: bool) {
        if self.fit == Fit::Free {
            let s = self.oriented_size();
            self.center = clamp_center(s / 2.0, self.zoom, s, viewport);
            self.target_center = self.center;
            self.anchor = None;
        } else {
            self.apply_fit(self.fit, viewport, enlarge, true);
        }
    }

    /// Top-left and size of the whole (oriented) image in viewport pixels at the current zoom.
    pub fn image_rect(&self, viewport: Vec2) -> (Vec2, Vec2) {
        let size = self.oriented_size() * self.zoom;
        (viewport / 2.0 - self.center * self.zoom, size)
    }

    /// Keep the current zoom but show the image with its top-left corner at `top_left`
    /// (viewport pixels) in a viewport of the given size.
    pub fn place_at(&mut self, top_left: Vec2, viewport: Vec2) {
        let c = (viewport / 2.0 - top_left) / self.zoom;
        self.fit = Fit::Free;
        self.target_zoom = self.zoom;
        self.anchor = None;
        self.center = c;
        self.target_center = c;
    }

    /// Source pixel -> screen pixel (physical, viewport-relative).
    pub fn src_to_screen(&self, p: Vec2, viewport: Vec2) -> Vec2 {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        // Rotate clockwise `rot` times.
        let (mut x, mut y, mut cw, mut ch) = (p.x, p.y, w, h);
        for _ in 0..self.rot {
            let nx = ch - y;
            let ny = x;
            x = nx;
            y = ny;
            std::mem::swap(&mut cw, &mut ch);
        }
        if self.flip_h {
            x = cw - x;
        }
        if self.flip_v {
            y = ch - y;
        }
        viewport / 2.0 + (vec2(x, y) - self.center) * self.zoom
    }

    /// Screen positions of the source rectangle's corners in the order TL, TR, BL, BR
    /// (of the *source* image), used by the shader to place the quad.
    pub fn quad(&self, viewport: Vec2) -> [Vec2; 4] {
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        [
            self.src_to_screen(vec2(0.0, 0.0), viewport),
            self.src_to_screen(vec2(w, 0.0), viewport),
            self.src_to_screen(vec2(0.0, h), viewport),
            self.src_to_screen(vec2(w, h), viewport),
        ]
    }
}

fn clamp_center(c: Vec2, zoom: f32, size: Vec2, viewport: Vec2) -> Vec2 {
    let half = viewport / (2.0 * zoom);
    let axis = |c: f32, half: f32, size: f32| {
        if size <= half * 2.0 {
            size / 2.0
        } else {
            c.clamp(half, size - half)
        }
    };
    vec2(axis(c.x, half.x, size.x), axis(c.y, half.y, size.y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn place_at_keeps_image_where_it_was() {
        let vp = vec2(800.0, 600.0);
        let mut v = view(900, 1600, vp);
        v.zoom_to(1.0, vp / 2.0, vp);
        v.update(5.0, vp);
        let (tl, size) = v.image_rect(vp);
        // New, smaller window whose top-left sits 100,50 inside the old one.
        let new_vp = vec2(500.0, 400.0);
        v.place_at(tl - vec2(100.0, 50.0), new_vp);
        let (tl2, size2) = v.image_rect(new_vp);
        assert!((size - size2).length() < 0.01);
        assert!((tl2 - (tl - vec2(100.0, 50.0))).length() < 0.01);
    }

    fn view(w: u32, h: u32, vp: Vec2) -> View {
        let mut v = View::default();
        v.reset_for_image((w, h), vp, true);
        v
    }

    #[test]
    fn fit_window_letterboxes() {
        let vp = vec2(1000.0, 500.0);
        let v = view(2000, 2000, vp);
        assert!((v.zoom - 0.25).abs() < 1e-5);
        let q = v.quad(vp);
        // 500x500 image centered in 1000x500.
        assert!((q[0] - vec2(250.0, 0.0)).length() < 1e-3);
        assert!((q[3] - vec2(750.0, 500.0)).length() < 1e-3);
    }

    #[test]
    fn small_images_not_enlarged_unless_asked() {
        let vp = vec2(1000.0, 1000.0);
        let mut v = View::default();
        v.reset_for_image((100, 100), vp, false);
        assert!((v.zoom - 1.0).abs() < 1e-6);
        v.reset_for_image((100, 100), vp, true);
        assert!((v.zoom - 10.0).abs() < 1e-5);
    }

    #[test]
    fn zoom_keeps_cursor_point_fixed() {
        let vp = vec2(800.0, 600.0);
        let mut v = view(4000, 3000, vp);
        v.apply_fit(Fit::Actual, vp, true, true);
        let cursor = vec2(600.0, 200.0);
        let before = v.center + (cursor - vp / 2.0) / v.zoom;
        v.zoom_at(cursor, 2.0, vp);
        for _ in 0..200 {
            v.update(0.016, vp);
        }
        assert!((v.zoom - 2.0).abs() < 0.01);
        let after = v.center + (cursor - vp / 2.0) / v.zoom;
        assert!((before - after).length() < 0.5, "{before:?} vs {after:?}");
    }

    #[test]
    fn pan_is_clamped() {
        let vp = vec2(800.0, 600.0);
        let mut v = view(4000, 3000, vp);
        v.apply_fit(Fit::Actual, vp, true, true);
        v.pan_by(vec2(1e6, 1e6), vp);
        assert!((v.center - vec2(400.0, 300.0)).length() < 1e-3);
        v.pan_by(vec2(-1e7, -1e7), vp);
        assert!((v.center - vec2(3600.0, 2700.0)).length() < 1e-3);
    }

    #[test]
    fn rotate_swaps_dimensions_and_refits() {
        let vp = vec2(1000.0, 1000.0);
        let mut v = view(2000, 1000, vp);
        assert!((v.zoom - 0.5).abs() < 1e-5);
        v.rotate(true, vp, true);
        assert_eq!(v.oriented_size(), vec2(1000.0, 2000.0));
        assert!((v.zoom - 0.5).abs() < 1e-5);
        // After rotating clockwise, the source top-left corner is at the top-right.
        let q = v.quad(vp);
        assert!(q[0].x > q[1].x - 1e-3 || (q[0].x - 750.0).abs() < 1e-2, "{q:?}");
        assert!((q[0] - vec2(750.0, 0.0)).length() < 1e-2, "{q:?}");
    }

    #[test]
    fn flip_h_mirrors() {
        let vp = vec2(1000.0, 1000.0);
        let mut v = view(1000, 1000, vp);
        v.flip(true, vp, true);
        let q = v.quad(vp);
        assert!((q[0] - vec2(1000.0, 0.0)).length() < 1e-3);
        assert!((q[1] - vec2(0.0, 0.0)).length() < 1e-3);
    }

    #[test]
    fn resize_keeps_fit() {
        let mut v = view(2000, 1000, vec2(1000.0, 1000.0));
        v.on_resize(vec2(500.0, 500.0), true);
        assert!((v.zoom - 0.25).abs() < 1e-5);
    }
}
