//! Visual style: dark by default, optional light, accent color, clean typography.

use crate::settings::{Settings, Theme};
use egui::{Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle};
use std::sync::Arc;

pub fn accent(s: &Settings) -> Color32 {
    Color32::from_rgb(s.accent[0], s.accent[1], s.accent[2])
}

pub fn background(s: &Settings) -> Color32 {
    Color32::from_rgb(s.background[0], s.background[1], s.background[2])
}

/// Translucent fill for floating bars (the image stays visible behind them).
pub fn bar_fill(s: &Settings) -> Color32 {
    match s.theme {
        Theme::Dark => Color32::from_rgba_unmultiplied(20, 20, 24, 205),
        Theme::Light => Color32::from_rgba_unmultiplied(246, 246, 248, 215),
    }
}

pub fn checker_colors(s: &Settings) -> ([f32; 3], [f32; 3]) {
    match s.theme {
        Theme::Dark => ([0.16, 0.16, 0.17], [0.22, 0.22, 0.23]),
        Theme::Light => ([0.80, 0.80, 0.82], [0.90, 0.90, 0.92]),
    }
}

pub fn install_fonts(ctx: &Context) {
    if let Some(bytes) = crate::platform::system_ui_font() {
        let mut fonts = FontDefinitions::default();
        fonts.font_data.insert("system-ui".into(), Arc::new(FontData::from_owned(bytes)));
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "system-ui".into());
        ctx.set_fonts(fonts);
    }
}

pub fn apply(ctx: &Context, s: &Settings) {
    let mut v = match s.theme {
        Theme::Dark => egui::Visuals::dark(),
        Theme::Light => egui::Visuals::light(),
    };
    let accent = accent(s);
    v.selection.bg_fill = accent.gamma_multiply(0.55);
    v.selection.stroke = Stroke::new(1.0, accent);
    v.hyperlink_color = accent;
    v.window_corner_radius = 12.0.into();
    v.menu_corner_radius = 10.0.into();
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = 8.0.into();
    }
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, accent.gamma_multiply(0.7));
    v.window_shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(90) };
    v.window_fill = match s.theme {
        Theme::Dark => Color32::from_rgb(28, 28, 32),
        Theme::Light => Color32::from_rgb(250, 250, 251),
    };
    ctx.set_visuals(v);

    ctx.global_style_mut(|st| {
        st.text_styles = [
            (TextStyle::Heading, FontId::proportional(18.0)),
            (TextStyle::Body, FontId::proportional(14.0)),
            (TextStyle::Button, FontId::proportional(14.0)),
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Monospace, FontId::monospace(13.0)),
        ]
        .into();
        st.spacing.item_spacing = egui::vec2(8.0, 8.0);
        st.spacing.button_padding = egui::vec2(10.0, 5.0);
        st.animation_time = 0.12;
    });
    if (ctx.zoom_factor() - s.ui_scale).abs() > 1e-3 {
        ctx.set_zoom_factor(s.ui_scale);
    }
}
