//! Custom vector icons, drawn with the egui painter (no font or image assets needed).

use egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Image,
    Folder,
    Prev,
    Next,
    Rotate,
    FlipH,
    Fit,
    FitWindow,
    Pin,
    Menu,
    Actual,
    Grid,
    Fullscreen,
    Gear,
    Eye,
}

pub fn paint(p: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let s = rect.width() / 24.0;
    let pt = |x: f32, y: f32| rect.min + vec2(x, y) * s;
    let stroke = Stroke::new(1.7 * s.max(0.6), color);
    let line = |pts: &[(f32, f32)]| {
        p.add(Shape::line(pts.iter().map(|&(x, y)| pt(x, y)).collect(), stroke));
    };
    let closed = |pts: &[(f32, f32)]| {
        p.add(Shape::closed_line(pts.iter().map(|&(x, y)| pt(x, y)).collect(), stroke));
    };
    match icon {
        Icon::Image => {
            p.rect_stroke(Rect::from_two_pos(pt(3.0, 4.5), pt(21.0, 19.5)), 3.0 * s, stroke, StrokeKind::Middle);
            p.circle_stroke(pt(8.5, 9.5), 1.9 * s, stroke);
            line(&[(3.5, 17.5), (9.0, 12.5), (13.0, 16.0), (16.0, 13.5), (20.5, 17.5)]);
        }
        Icon::Folder => closed(&[(3.0, 6.5), (9.5, 6.5), (11.5, 9.0), (21.0, 9.0), (21.0, 19.0), (3.0, 19.0)]),
        Icon::Prev => line(&[(15.0, 5.0), (8.0, 12.0), (15.0, 19.0)]),
        Icon::Next => line(&[(9.0, 5.0), (16.0, 12.0), (9.0, 19.0)]),
        Icon::Rotate => {
            let c = pt(12.0, 12.5);
            let r = 7.0 * s;
            let (a0, a1) = (-1.0f32, 3.9f32);
            let pts: Vec<Pos2> = (0..=24)
                .map(|i| {
                    let a = a0 + (a1 - a0) * i as f32 / 24.0;
                    c + vec2(a.cos(), a.sin()) * r
                })
                .collect();
            p.add(Shape::line(pts.clone(), stroke));
            let end = *pts.last().unwrap();
            let tangent = vec2(-a1.sin(), a1.cos());
            let normal = vec2(a1.cos(), a1.sin());
            let head = 3.6 * s;
            p.add(Shape::line(vec![end + tangent * head * 0.2 - normal * head, end + tangent * head * 0.6, end + normal * head], stroke));
        }
        Icon::FlipH => {
            line(&[(12.0, 3.5), (12.0, 7.0)]);
            line(&[(12.0, 10.5), (12.0, 13.5)]);
            line(&[(12.0, 17.0), (12.0, 20.5)]);
            closed(&[(3.0, 18.5), (9.5, 18.5), (9.5, 7.0)]);
            closed(&[(21.0, 18.5), (14.5, 18.5), (14.5, 7.0)]);
        }
        Icon::Fit => {
            line(&[(4.0, 9.0), (4.0, 4.0), (9.0, 4.0)]);
            line(&[(15.0, 4.0), (20.0, 4.0), (20.0, 9.0)]);
            line(&[(20.0, 15.0), (20.0, 20.0), (15.0, 20.0)]);
            line(&[(9.0, 20.0), (4.0, 20.0), (4.0, 15.0)]);
            p.rect_stroke(Rect::from_two_pos(pt(8.5, 8.5), pt(15.5, 15.5)), 1.0 * s, stroke, StrokeKind::Middle);
        }
        Icon::Menu => {
            line(&[(4.0, 7.0), (20.0, 7.0)]);
            line(&[(4.0, 12.0), (20.0, 12.0)]);
            line(&[(4.0, 17.0), (20.0, 17.0)]);
        }
        Icon::Pin => {
            closed(&[(9.0, 3.5), (15.0, 3.5), (15.0, 9.0), (18.0, 13.0), (6.0, 13.0), (9.0, 9.0)]);
            line(&[(12.0, 13.0), (12.0, 21.0)]);
        }
        Icon::FitWindow => {
            p.rect_stroke(Rect::from_two_pos(pt(2.5, 4.0), pt(21.5, 20.0)), 2.5 * s, stroke, StrokeKind::Middle);
            p.rect_stroke(Rect::from_two_pos(pt(7.0, 8.0), pt(17.0, 16.0)), 1.0 * s, stroke, StrokeKind::Middle);
        }
        Icon::Actual => {
            p.text(rect.center(), egui::Align2::CENTER_CENTER, "1:1", egui::FontId::proportional(10.5 * s * 1.3), color);
        }
        Icon::Grid => {
            for (x0, x1) in [(2.5, 8.0), (9.5, 14.5), (16.0, 21.5)] {
                p.rect_stroke(Rect::from_two_pos(pt(x0, 8.0), pt(x1, 16.0)), 1.5 * s, stroke, StrokeKind::Middle);
            }
        }
        Icon::Fullscreen => {
            line(&[(4.0, 9.5), (4.0, 4.0), (9.5, 4.0)]);
            line(&[(14.5, 4.0), (20.0, 4.0), (20.0, 9.5)]);
            line(&[(20.0, 14.5), (20.0, 20.0), (14.5, 20.0)]);
            line(&[(9.5, 20.0), (4.0, 20.0), (4.0, 14.5)]);
        }
        Icon::Gear => {
            let c = pt(12.0, 12.0);
            p.circle_stroke(c, 3.0 * s, stroke);
            p.circle_stroke(c, 6.8 * s, stroke);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.0;
                let d = vec2(a.cos(), a.sin());
                p.line_segment([c + d * 6.8 * s, c + d * 9.3 * s], Stroke::new(2.6 * s.max(0.6), color));
            }
        }
        Icon::Eye => {
            line(&[(2.5, 12.0), (7.0, 7.5), (12.0, 6.0), (17.0, 7.5), (21.5, 12.0), (17.0, 16.5), (12.0, 18.0), (7.0, 16.5), (2.5, 12.0)]);
            p.circle_stroke(pt(12.0, 12.0), 3.0 * s, stroke);
        }
    }
}

/// A square icon button with hover/active feedback.
pub fn button(ui: &mut Ui, icon: Icon, tooltip: &str, active: bool, accent: Color32) -> Response {
    let size = 34.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let hovered = resp.hovered();
    if hovered || active {
        let fill = if active { accent.gamma_multiply(0.30) } else { Color32::from_white_alpha(22) };
        ui.painter().rect_filled(rect, 8.0, fill);
    }
    let base = ui.visuals().text_color();
    let color = if active { accent } else if hovered { base } else { base.gamma_multiply(0.78) };
    paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(20.0, 20.0)), icon, color);
    resp.on_hover_text(tooltip)
}

#[allow(dead_code)]
pub fn origin() -> Pos2 {
    pos2(0.0, 0.0)
}
