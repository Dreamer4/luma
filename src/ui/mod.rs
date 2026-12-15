//! The minimalist interface: floating bars, thumbnail strip, canvas interaction.
//! The UI never reserves layout space: the image always fills the whole window, so
//! zoom and pan survive every mode switch untouched.

pub mod icons;
mod settings_window;
pub mod theme;

use crate::app::viewer::Viewer;
use crate::image::view::Fit;
use crate::input::{Action, Keymap};
use crate::renderer::ImageCallback;
use crate::settings::{DoubleClick, Interpolation, Settings, ViewMode};
use crate::thumbnails::Thumbnails;
use crate::utils::human_bytes;
use egui::{
    pos2, vec2, Align, Align2, Color32, Context, CursorIcon, Event, FontId, Id, Layout, MouseWheelUnit, Order, Rect,
    Sense, Stroke, StrokeKind, UiBuilder, Vec2,
};
use icons::Icon;
use std::path::PathBuf;
use std::time::Duration;

pub use settings_window::Tab;

#[derive(Clone)]
pub enum Command {
    Action(Action),
    Goto(usize),
    OpenPath(PathBuf),
    SettingsChanged,
    StartCapture(Action),
    ResetBinding(Action),
    ResetAllBindings,
    DragWindow,
    Minimize,
    ToggleMaximize,
    FitWindowToImage,
    CheckUpdate,
    TogglePin,
}

pub struct UiState {
    pub settings_open: bool,
    pub tab: Tab,
    pub capture_for: Option<Action>,
    drag_pans: bool,
    strip_last_index: Option<usize>,
    strip_offset: f32,
    strip_target: f32,
    /// Interface-scale value being dragged; applied only on release to avoid relayout feedback.
    pub scale_edit: Option<f32>,
    /// Overflow (burger) menu of the top bar is open.
    pub menu_open: bool,
    pub update: crate::update::Shared,
    pub gpu_info: String,
}

impl Default for UiState {
    fn default() -> Self {
        Self { settings_open: false, tab: Tab::Appearance, capture_for: None, drag_pans: false, strip_last_index: None, strip_offset: 0.0, strip_target: 0.0, scale_edit: None, menu_open: false, update: std::sync::Arc::new(std::sync::Mutex::new(crate::update::UpdateState::Idle)), gpu_info: String::new() }
    }
}

pub struct FrameCtx<'a> {
    pub settings: &'a mut Settings,
    pub viewer: &'a mut Viewer,
    pub thumbs: &'a mut Thumbnails,
    pub keymap: &'a Keymap,
    pub mode: ViewMode,
    pub fullscreen: bool,
    /// The window is pinned above all other windows.
    pub pinned: bool,
    /// Show the "Fit window to image" button.
    pub can_fit_window: bool,
    /// Seconds since the pointer last moved.
    pub pointer_idle: f32,
    /// Resize cursor to show when the pointer is on a Pure-mode window border.
    pub resize_cursor: Option<CursorIcon>,
    pub cmds: &'a mut Vec<Command>,
}

const BAR_H: f32 = 52.0;
const STRIP_H: f32 = 96.0;
const ITEM_W: f32 = 104.0;

pub fn draw(ctx: &Context, st: &mut UiState, f: &mut FrameCtx) {
    let screen = ctx.content_rect();
    let ppp = ctx.pixels_per_point();
    canvas(ctx, st, f, screen, ppp);

    let has_image = f.viewer.shown.is_some();
    if f.mode != ViewMode::Pure || f.viewer.error.is_some() {
        status_messages(ctx, f, screen, has_image);
    }

    // Visibility of the floating interface.
    let ptr = ctx.input(|i| i.pointer.hover_pos());
    let near_bars = ptr.map_or(false, |p| p.y < BAR_H + 8.0 || p.y > screen.bottom() - BAR_H - if f.settings.show_thumbnails { STRIP_H } else { 0.0 } - 8.0);
    // Hide at once when the pointer leaves the window, otherwise after a short idle time.
    let recent = ptr.is_some() && f.pointer_idle < f.settings.controls_hide_secs;
    let visible = match f.mode {
        ViewMode::Normal => !f.settings.auto_hide_controls || recent || near_bars || st.settings_open || st.menu_open || !has_image,
        ViewMode::Clean => false,
        ViewMode::Pure => f.settings.reveal_on_move_in_pure && has_image && (recent || near_bars || st.menu_open),
    };
    if f.mode == ViewMode::Normal && f.settings.auto_hide_controls && recent && !near_bars && !st.settings_open && !st.menu_open {
        ctx.request_repaint_after(Duration::from_secs_f32((f.settings.controls_hide_secs - f.pointer_idle).max(0.0) + 0.05));
    }
    let alpha = ctx.animate_bool_with_time(Id::new("overlay_visible"), visible, if visible { 0.18 } else { 0.10 });
    if alpha > 0.01 {
        top_bar(ctx, st, f, screen, alpha);
        side_arrows(ctx, f, screen, alpha);
        bottom_bar(ctx, st, f, screen, alpha);
    }
    if f.mode == ViewMode::Pure {
        pure_window_buttons(ctx, f, screen);
    }
    if f.mode == ViewMode::Normal || (st.settings_open && f.mode != ViewMode::Pure) {
        settings_window::show(ctx, st, f);
    }
    if let Some(c) = f.resize_cursor {
        ctx.set_cursor_icon(c);
    }
}

fn canvas(ctx: &Context, st: &mut UiState, f: &mut FrameCtx, screen: Rect, ppp: f32) {
    ctx.root_ui(|root| egui::CentralPanel::default().frame(egui::Frame::NONE).show(root, |ui| {
        let resp = ui.allocate_rect(screen, Sense::click_and_drag());
        let vp = screen.size() * ppp;

        if let Some(img) = f.viewer.shown.clone() {
            // Input -------------------------------------------------------------
            let cursor_px = ctx.input(|i| i.pointer.hover_pos()).map(|p| (p - screen.min) * ppp).unwrap_or(vp / 2.0);
            if resp.hovered() {
                let (notches, pinch) = ctx.input(|i| {
                    let mut n = 0.0f32;
                    for e in &i.events {
                        if let Event::MouseWheel { unit, delta, modifiers, .. } = e {
                            if modifiers.ctrl || modifiers.command {
                                continue; // handled through zoom_delta()
                            }
                            n += match unit {
                                MouseWheelUnit::Line => delta.y,
                                MouseWheelUnit::Page => delta.y * 3.0,
                                MouseWheelUnit::Point => delta.y / 40.0,
                            };
                        }
                    }
                    (n, i.zoom_delta())
                });
                let factor = 1.17f32.powf(notches * f.settings.wheel_zoom_speed) * pinch;
                if (factor - 1.0).abs() > 1e-4 {
                    f.viewer.view.zoom_at(cursor_px, factor, vp);
                }
            }
            if resp.drag_started_by(egui::PointerButton::Primary) {
                st.drag_pans = f.viewer.view.pannable(vp);
                if !st.drag_pans && !f.fullscreen {
                    f.cmds.push(Command::DragWindow);
                }
            }
            if resp.dragged_by(egui::PointerButton::Primary) && st.drag_pans {
                f.viewer.view.pan_by(resp.drag_delta() * ppp, vp);
                ctx.set_cursor_icon(CursorIcon::Grabbing);
            } else if resp.hovered() && f.viewer.view.pannable(vp) {
                ctx.set_cursor_icon(CursorIcon::Grab);
            }
            if resp.double_clicked_by(egui::PointerButton::Primary) {
                match f.settings.double_click {
                    DoubleClick::Fullscreen => f.cmds.push(Command::Action(Action::ToggleFullscreen)),
                    DoubleClick::Zoom => toggle_zoom(f, cursor_px, vp),
                }
            }
            if resp.clicked_by(egui::PointerButton::Middle) {
                toggle_zoom(f, cursor_px, vp);
            }

            // Animate zoom / pan and draw ------------------------------------------
            let dt = ctx.input(|i| i.stable_dt).min(0.05);
            if f.viewer.view.update(dt, vp) {
                ctx.request_repaint();
            }
            let corners = f.viewer.view.quad(vp);
            let scale = f.viewer.view.zoom * img.meta.width as f32 / img.tex_width as f32;
            let (ca, cbc) = theme::checker_colors(f.settings);
            let cb_cell = if f.settings.checkerboard && img.meta.has_alpha { 14.0 * ppp } else { 0.0 };
            let cb = ImageCallback {
                key: img.meta.path.clone(),
                corners: corners.map(|c| [c.x, c.y]),
                viewport: [vp.x, vp.y],
                scale,
                mode: match f.settings.interpolation {
                    Interpolation::Nearest => 0,
                    Interpolation::Linear => 1,
                    Interpolation::Smooth => 2,
                },
                checker: (cb_cell, ca, cbc),
            };
            ui.painter().add(egui_wgpu::Callback::new_paint_callback(screen, cb));
        } else if f.viewer.is_busy() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }));
}

fn toggle_zoom(f: &mut FrameCtx, cursor_px: Vec2, vp: Vec2) {
    let v = &mut f.viewer.view;
    let fit_zoom = v.fit_zoom(Fit::Window, vp, f.settings.enlarge_small_images);
    if (v.zoom - 1.0).abs() < 0.01 {
        v.apply_fit(Fit::Window, vp, f.settings.enlarge_small_images, false);
    } else if (v.zoom - fit_zoom).abs() < 0.01 || v.fit == Fit::Window {
        v.zoom_to(1.0, cursor_px, vp);
    } else {
        v.apply_fit(Fit::Window, vp, f.settings.enlarge_small_images, false);
    }
}

fn status_messages(ctx: &Context, f: &mut FrameCtx, screen: Rect, has_image: bool) {
    let painter = ctx.layer_painter(egui::LayerId::new(Order::Middle, Id::new("status")));
    let muted = ctx.global_style().visuals.weak_text_color();
    if let Some(err) = &f.viewer.error {
        let name = f.viewer.wanted.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        painter.text(screen.center() - vec2(0.0, 12.0), Align2::CENTER_CENTER, "Can't open this image", FontId::proportional(20.0), ctx.global_style().visuals.text_color());
        painter.text(screen.center() + vec2(0.0, 14.0), Align2::CENTER_CENTER, format!("{name} — {err}"), FontId::proportional(13.0), muted);
    } else if !has_image && f.viewer.wanted.is_none() {
        painter.text(screen.center() - vec2(0.0, 14.0), Align2::CENTER_CENTER, "Drop an image or folder here", FontId::proportional(22.0), ctx.global_style().visuals.text_color());
        let hint = format!("or press {} to open", f.keymap.hint(Action::Open));
        painter.text(screen.center() + vec2(0.0, 16.0), Align2::CENTER_CENTER, hint, FontId::proportional(14.0), muted);
    } else if f.viewer.loading_since.map_or(false, |t| t.elapsed() > Duration::from_millis(250)) {
        // Subtle busy indicator: only after a noticeable delay.
        let t = ctx.input(|i| i.time) as f32;
        let c = pos2(screen.center().x, screen.bottom() - 28.0);
        for k in 0..3 {
            let a = ((t * 3.0 - k as f32 * 0.5).sin() * 0.5 + 0.5).clamp(0.15, 1.0);
            painter.circle_filled(c + vec2((k as f32 - 1.0) * 14.0, 0.0), 3.5, Color32::from_white_alpha((a * 200.0) as u8));
        }
        ctx.request_repaint();
    }
}

fn bar_ui(ctx: &Context, id: &str, anchor: Align2, size: Vec2, alpha: f32, fill: Color32, add: impl FnOnce(&mut egui::Ui, Rect)) {
    egui::Area::new(Id::new(id)).order(Order::Middle).anchor(anchor, vec2(0.0, 0.0)).show(ctx, |ui| {
        ui.set_opacity(alpha);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        ui.painter().rect_filled(rect, 0.0, fill);
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect.shrink2(vec2(12.0, 0.0))).layout(Layout::left_to_right(Align::Center)));
        add(&mut child, rect);
    });
}

/// One button of the right-hand group of the top bar.
struct RightItem {
    icon: Icon,
    label: String,
    tip: String,
    active: bool,
    cmd: Command,
}

fn top_bar(ctx: &Context, st: &mut UiState, f: &mut FrameCtx, screen: Rect, alpha: f32) {
    let accent = theme::accent(f.settings);
    let fill = theme::bar_fill(f.settings);
    let km = f.keymap;

    // Right-hand buttons, most important first (they are the last to move into the menu).
    let act = |icon: Icon, a: Action, active: bool| RightItem {
        icon,
        label: a.label().to_string(),
        tip: format!("{}  ({})", a.label(), km.hint(a)),
        active,
        cmd: Command::Action(a),
    };
    let mut right = vec![
        act(Icon::Gear, Action::Settings, st.settings_open),
        act(Icon::Fullscreen, Action::ToggleFullscreen, f.fullscreen),
        act(Icon::Eye, Action::TogglePure, false),
        act(Icon::Grid, Action::ToggleThumbnails, f.settings.show_thumbnails),
        act(Icon::Actual, Action::ActualSize, false),
        act(Icon::Fit, Action::FitWindow, f.viewer.view.fit == Fit::Window),
        act(Icon::FlipH, Action::FlipH, f.viewer.view.flip_h),
        act(Icon::Rotate, Action::RotateCw, false),
        RightItem {
            icon: Icon::Pin,
            label: if f.pinned { "Unpin from top".into() } else { "Pin on top".into() },
            tip: format!("{}  ({})", if f.pinned { "Unpin from top" } else { "Pin on top of other windows" }, km.hint(Action::PinOnTop)),
            active: f.pinned,
            cmd: Command::TogglePin,
        },
    ];
    if f.can_fit_window && !f.fullscreen {
        right.push(RightItem { icon: Icon::FitWindow, label: "Fit window to image".into(), tip: format!("Fit window to image  ({})", km.hint(Action::FitWindowToImage)), active: false, cmd: Command::FitWindowToImage });
    }

    let mut burger: Option<Rect> = None;
    let mut hidden_right = 0usize; // how many of the least important right items moved to the menu
    let mut compact = false;
    let menu_open = st.menu_open;
    let mut toggle_menu = false;

    bar_ui(ctx, "top_bar", Align2::LEFT_TOP, vec2(screen.width(), BAR_H), alpha, fill, |ui, _rect| {
        let unit = 34.0 + ui.spacing().item_spacing.x;
        let avail = ui.available_width();
        let left_w = 2.0 * unit + 66.0; // two icon buttons + "Recent"
        let gap = 14.0;
        if avail >= left_w + right.len() as f32 * unit + gap {
            // Everything fits.
        } else {
            compact = true;
            let room = avail - unit - gap; // burger takes one slot
            let keep = if room <= 0.0 { 0 } else { ((room / unit).floor() as usize).min(right.len()) };
            hidden_right = right.len() - keep;
        }

        if compact {
            let r = icons::button(ui, Icon::Menu, "Menu", menu_open, accent);
            burger = Some(r.rect);
            if r.clicked() {
                toggle_menu = true;
            }
        } else {
            if icons::button(ui, Icon::Image, &format!("Open image  ({})", km.hint(Action::Open)), false, accent).clicked() {
                f.cmds.push(Command::Action(Action::Open));
            }
            if icons::button(ui, Icon::Folder, &format!("Open folder  ({})", km.hint(Action::OpenFolder)), false, accent).clicked() {
                f.cmds.push(Command::Action(Action::OpenFolder));
            }
            ui.menu_button("Recent", |ui| {
                if f.settings.recent.is_empty() {
                    ui.label("Nothing yet");
                }
                for p in f.settings.recent.clone() {
                    let label = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    if ui.button(label).on_hover_text(p.display().to_string()).clicked() {
                        f.cmds.push(Command::OpenPath(p));
                        ui.close();
                    }
                }
            });
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let keep = right.len() - hidden_right;
            for item in right.iter().take(keep) {
                if icons::button(ui, item.icon, &item.tip, item.active, accent).clicked() {
                    f.cmds.push(item.cmd.clone());
                }
            }
        });
    });

    if toggle_menu {
        st.menu_open = !st.menu_open;
    }
    if !compact {
        st.menu_open = false;
    }

    // The overflow menu: everything that no longer fits, stacked vertically, scrollable.
    if st.menu_open {
        let Some(b) = burger else { return };
        let max_h = (screen.height() - BAR_H - 24.0).max(80.0);
        let keep = right.len() - hidden_right;
        let recent = f.settings.recent.clone();
        let resp = egui::Area::new(Id::new("top_menu")).order(Order::Foreground).fixed_pos(pos2(b.left(), b.bottom() + 6.0)).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(210.0);
                egui::ScrollArea::vertical().max_height(max_h).auto_shrink([true, true]).show(ui, |ui| {
                    let mut chosen: Option<Command> = None;
                    if menu_row(ui, Icon::Image, &format!("Open image  ({})", km.hint(Action::Open)), false, accent) {
                        chosen = Some(Command::Action(Action::Open));
                    }
                    if menu_row(ui, Icon::Folder, &format!("Open folder  ({})", km.hint(Action::OpenFolder)), false, accent) {
                        chosen = Some(Command::Action(Action::OpenFolder));
                    }
                    egui::CollapsingHeader::new("Recent").id_salt("menu_recent").show(ui, |ui| {
                        if recent.is_empty() {
                            ui.label("Nothing yet");
                        }
                        for p in &recent {
                            let label = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            if ui.button(label).on_hover_text(p.display().to_string()).clicked() {
                                chosen = Some(Command::OpenPath(p.clone()));
                            }
                        }
                    });
                    if hidden_right > 0 {
                        ui.separator();
                    }
                    // Hidden right-hand items, in the order they appear on the bar (left to right).
                    for item in right.iter().skip(keep).rev() {
                        if menu_row(ui, item.icon, &item.label, item.active, accent) {
                            chosen = Some(item.cmd.clone());
                        }
                    }
                    if let Some(c) = chosen {
                        f.cmds.push(c);
                        st.menu_open = false;
                    }
                });
            });
        });
        // Click anywhere else closes it.
        let clicked_outside = ctx.input(|i| i.pointer.any_pressed())
            && ctx.input(|i| i.pointer.interact_pos()).map_or(false, |p| !resp.response.rect.contains(p) && !b.contains(p));
        if clicked_outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            st.menu_open = false;
        }
    }
}

/// A full-width menu row with an icon and a label. Returns true when clicked.
fn menu_row(ui: &mut egui::Ui, icon: Icon, label: &str, active: bool, accent: Color32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width().max(210.0), 32.0), Sense::click());
    if resp.hovered() || active {
        let fill = if active { accent.gamma_multiply(0.30) } else { Color32::from_white_alpha(22) };
        ui.painter().rect_filled(rect, 6.0, fill);
    }
    let base = ui.visuals().text_color();
    let color = if active { accent } else { base };
    icons::paint(ui.painter(), Rect::from_center_size(rect.left_center() + vec2(18.0, 0.0), vec2(20.0, 20.0)), icon, color);
    ui.painter().text(rect.left_center() + vec2(38.0, 0.0), Align2::LEFT_CENTER, label, FontId::proportional(14.0), color);
    resp.clicked()
}

fn side_arrows(ctx: &Context, f: &mut FrameCtx, screen: Rect, alpha: f32) {
    if f.viewer.folder.len() < 2 {
        return;
    }
    let accent = theme::accent(f.settings);
    for (left, icon, action) in [(true, Icon::Prev, Action::Prev), (false, Icon::Next, Action::Next)] {
        let pos = if left { pos2(screen.left() + 14.0, screen.center().y - 24.0) } else { pos2(screen.right() - 62.0, screen.center().y - 24.0) };
        egui::Area::new(Id::new(("arrow", left))).order(Order::Middle).fixed_pos(pos).show(ctx, |ui| {
            ui.set_opacity(alpha);
            let (rect, resp) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::click());
            let fill = if resp.hovered() { Color32::from_black_alpha(150) } else { Color32::from_black_alpha(70) };
            ui.painter().circle_filled(rect.center(), 24.0, fill);
            let c = if resp.hovered() { accent } else { Color32::from_white_alpha(230) };
            icons::paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(24.0, 24.0)), icon, c);
            if resp.clicked() {
                f.cmds.push(Command::Action(action));
            }
        });
    }
}

fn bottom_bar(ctx: &Context, st: &mut UiState, f: &mut FrameCtx, screen: Rect, alpha: f32) {
    let fill = theme::bar_fill(f.settings);
    let show_strip = f.settings.show_thumbnails && f.viewer.folder.len() > 0;
    let height = BAR_H - 12.0 + if show_strip { STRIP_H } else { 0.0 };
    // Info pieces in order of importance; the last ones are dropped when space runs out.
    let parts: Option<Vec<String>> = f.viewer.shown.as_ref().map(|img| {
        let m = &img.meta;
        let mut v = vec![format!("{} × {}", m.width, m.height), m.format.to_string(), human_bytes(m.file_size)];
        if m.frames > 1 {
            v.push(format!("{} frames", m.frames));
        }
        if m.reduced {
            v.push("reduced preview".to_string());
        }
        v
    });
    let zoom = (f.viewer.view.zoom * 100.0).round();
    let counter = if f.viewer.folder.len() > 0 { format!("{} / {}", f.viewer.folder.index() + 1, f.viewer.folder.len()) } else { String::new() };
    let exif = f.viewer.shown.as_ref().map(|i| i.meta.exif.clone()).unwrap_or_default();
    let accent = theme::accent(f.settings);

    egui::Area::new(Id::new("bottom_bar")).order(Order::Middle).anchor(Align2::LEFT_BOTTOM, vec2(0.0, 0.0)).show(ctx, |ui| {
        ui.set_opacity(alpha);
        let (rect, _) = ui.allocate_exact_size(vec2(screen.width(), height), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, fill);
        let info_rect = Rect::from_min_size(pos2(rect.left(), rect.bottom() - (BAR_H - 12.0)), vec2(rect.width(), BAR_H - 12.0));
        let text_color = ui.visuals().text_color();
        let font = FontId::proportional(13.0);
        let zoom_text = format!("{zoom}%");
        let left_end = {
            let g = ui.painter().layout_no_wrap(counter.clone(), font.clone(), text_color);
            ui.painter().galley(info_rect.left_center() + vec2(16.0, -g.size().y / 2.0), g.clone(), text_color);
            info_rect.left() + 16.0 + g.size().x
        };
        let right_start = {
            let g = ui.painter().layout_no_wrap(zoom_text, font.clone(), text_color);
            let x = info_rect.right() - 16.0 - g.size().x;
            ui.painter().galley(pos2(x, info_rect.center().y - g.size().y / 2.0), g, text_color);
            x
        };
        // The file information lives between the counter and the zoom; it never overlaps them.
        if let Some(parts) = &parts {
            let gap = 20.0;
            let (lo, hi) = (left_end + gap, right_start - gap);
            let avail = hi - lo;
            let color = text_color.gamma_multiply(0.85);
            let mut n = parts.len();
            let mut galley = None;
            while n >= 1 {
                let g = ui.painter().layout_no_wrap(parts[..n].join("  ·  "), font.clone(), color);
                if g.size().x <= avail {
                    galley = Some(g);
                    break;
                }
                n -= 1;
            }
            if let Some(g) = galley {
                // Centred on the bar when it fits there, otherwise pushed into the free space.
                let w = g.size().x;
                let x = (info_rect.center().x - w / 2.0).clamp(lo, (hi - w).max(lo));
                let r = Rect::from_min_size(pos2(x, info_rect.center().y - g.size().y / 2.0), g.size());
                ui.painter().galley(r.min, g, color);
                if !exif.is_empty() {
                    let resp = ui.interact(r.expand2(vec2(8.0, 8.0)), Id::new("info_hover"), Sense::hover());
                    resp.on_hover_ui(|ui| {
                        for (k, v) in &exif {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(k).weak());
                                ui.label(v);
                            });
                        }
                    });
                }
            }
        }

        if show_strip {
            let strip = Rect::from_min_size(rect.min, vec2(rect.width(), STRIP_H));
            thumb_strip(ui, st, f, strip, accent);
            ui.painter().line_segment([strip.left_bottom(), strip.right_bottom()], Stroke::new(1.0, Color32::from_white_alpha(18)));
        }
    });
}

fn thumb_strip(ui: &mut egui::Ui, st: &mut UiState, f: &mut FrameCtx, rect: Rect, accent: Color32) {
    let n = f.viewer.folder.len();
    let cur = f.viewer.folder.index();
    let ctx = ui.ctx().clone();
    let max_off = (n as f32 * ITEM_W - rect.width()).max(0.0);
    let center_on_cur = (cur as f32 * ITEM_W + ITEM_W / 2.0 - rect.width() / 2.0).clamp(0.0, max_off);

    // Smooth scrolling: wheel and selection changes move a target; the offset eases toward it.
    if st.strip_last_index.is_none() {
        st.strip_offset = center_on_cur;
        st.strip_target = center_on_cur;
    }
    if st.strip_last_index != Some(cur) {
        st.strip_last_index = Some(cur);
        st.strip_target = center_on_cur;
    }
    let over = ctx.input(|i| i.pointer.hover_pos()).map_or(false, |p| rect.contains(p));
    if over {
        let notches: f32 = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    Event::MouseWheel { unit, delta, .. } => Some(match unit {
                        MouseWheelUnit::Line => delta.y + delta.x,
                        MouseWheelUnit::Page => (delta.y + delta.x) * 3.0,
                        MouseWheelUnit::Point => (delta.y + delta.x) / 40.0,
                    }),
                    _ => None,
                })
                .sum()
        });
        st.strip_target -= notches * ITEM_W * 1.2;
    }
    st.strip_target = st.strip_target.clamp(0.0, max_off);
    let dt = ctx.input(|i| i.stable_dt).min(0.05);
    let diff = st.strip_target - st.strip_offset;
    if diff.abs() > 0.3 {
        st.strip_offset += diff * (1.0 - (-dt * 13.0).exp());
        ctx.request_repaint();
    } else {
        st.strip_offset = st.strip_target;
    }

    let mut child = ui.new_child(UiBuilder::new().max_rect(rect));
    let area = egui::ScrollArea::horizontal()
        .id_salt("thumb_strip")
        .auto_shrink([false, false])
        .scroll_source(egui::scroll_area::ScrollSource::NONE)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .horizontal_scroll_offset(st.strip_offset);
    area.show_viewport(&mut child, |ui, viewport| {
        ui.set_width(n as f32 * ITEM_W);
        ui.set_height(STRIP_H - 8.0);
        let first = ((viewport.left() / ITEM_W).floor().max(0.0)) as usize;
        let last = (((viewport.right() / ITEM_W).ceil()) as usize).min(n);
        let mut wanted: Vec<usize> = (first.saturating_sub(4)..(last + 4).min(n)).collect();
        wanted.sort_by_key(|i| (*i as isize - cur as isize).abs());
        let files = f.viewer.folder.files();
        f.thumbs.want(wanted.iter().map(|&i| files[i].clone()).collect());
        let origin = ui.min_rect().min;
        for i in first..last {
            let base = Rect::from_min_size(origin + vec2(i as f32 * ITEM_W + 4.0, 4.0), vec2(ITEM_W - 8.0, STRIP_H - 16.0));
            let resp = ui.interact(base, Id::new(("thumb", i)), Sense::click());
            let hover = ctx.animate_bool_with_time(Id::new(("thumb_hover", i)), resp.hovered(), 0.12);
            let selected = ctx.animate_bool_with_time(Id::new(("thumb_sel", i)), i == cur, 0.22);
            let r = base.expand(hover * 2.5);
            let path = &files[i];
            let p = ui.painter();
            p.rect_filled(r, 8.0, Color32::from_white_alpha((12.0 + hover * 18.0 + selected * 10.0) as u8));
            if let Some(tex) = f.thumbs.get(path) {
                let sz = tex.size_vec2();
                let k = ((r.width() - 8.0) / sz.x).min((r.height() - 8.0) / sz.y);
                let ir = Rect::from_center_size(r.center(), sz * k);
                p.image(tex.id(), ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            } else if f.thumbs.failed(path) {
                p.text(r.center(), Align2::CENTER_CENTER, "!", FontId::proportional(18.0), Color32::from_white_alpha(90));
            }
            if selected > 0.01 {
                p.rect_stroke(r, 8.0, Stroke::new(2.0, accent.gamma_multiply(selected)), StrokeKind::Inside);
            }
            if resp.clicked() {
                f.cmds.push(Command::Goto(i));
            }
            resp.on_hover_text(path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        }
    });
}

/// Minimise / maximise / close buttons for the borderless Pure mode window.
/// Faint while the mouse moves over the image, clearer under the pointer.
fn pure_window_buttons(ctx: &Context, f: &mut FrameCtx, screen: Rect) {
    const W: f32 = 46.0;
    const H: f32 = 34.0;
    let area = Rect::from_min_size(pos2(screen.right() - W * 4.0, screen.top()), vec2(W * 4.0, H));
    let ptr = ctx.input(|i| i.pointer.hover_pos());
    let over_area = ptr.map_or(false, |p| area.expand(6.0).contains(p));
    let recent = f.pointer_idle < f.settings.controls_hide_secs.max(1.5);
    let show = ptr.is_some() && (recent || over_area);
    let vis = ctx.animate_bool_with_time(Id::new("pure_btns_vis"), show, 0.18);
    if show && !over_area {
        ctx.request_repaint_after(Duration::from_secs_f32((f.settings.controls_hide_secs.max(1.5) - f.pointer_idle).max(0.0) + 0.05));
    }
    if vis < 0.01 {
        return;
    }
    egui::Area::new(Id::new("pure_buttons")).order(Order::Foreground).fixed_pos(area.min).show(ctx, |ui| {
        for (i, kind) in ["pin", "min", "max", "close"].into_iter().enumerate() {
            let rect = Rect::from_min_size(area.min + vec2(W * i as f32, 0.0), vec2(W, H));
            let resp = ui.interact(rect, Id::new(("pure_btn", kind)), Sense::click());
            let hover = ctx.animate_bool_with_time(Id::new(("pure_btn_h", kind)), resp.hovered(), 0.12);
            // No background: just the glyph, with a soft dark halo so it reads on any photo.
            let fg_rgb = if kind == "close" && hover > 0.01 { Color32::from_rgb(255, 110, 100) } else { Color32::WHITE };
            let alpha_f = (0.55 + 0.45 * hover) * vis;
            let fg = Color32::from_rgba_unmultiplied(fg_rgb.r(), fg_rgb.g(), fg_rgb.b(), (255.0 * alpha_f) as u8);
            let halo = Color32::from_black_alpha((150.0 * vis) as u8);
            let p = ui.painter();
            let c = rect.center();
            for st in [Stroke::new(3.6, halo), Stroke::new(1.5, fg)] {
                match kind {
                    "pin" => {}
                    "min" => {
                        p.line_segment([c + vec2(-5.0, 0.0), c + vec2(5.0, 0.0)], st);
                    }
                    "max" => {
                        p.rect_stroke(Rect::from_center_size(c, vec2(10.0, 10.0)), 0.0, st, egui::StrokeKind::Middle);
                    }
                    _ => {
                        p.line_segment([c + vec2(-5.0, -5.0), c + vec2(5.0, 5.0)], st);
                        p.line_segment([c + vec2(-5.0, 5.0), c + vec2(5.0, -5.0)], st);
                    }
                }
            }
            if kind == "pin" {
                let pin_col = if f.pinned { Color32::from_rgb(110, 170, 255) } else { fg };
                let r = Rect::from_center_size(c, vec2(18.0, 18.0));
                icons::paint(p, r.translate(vec2(0.0, 1.0)), Icon::Pin, halo);
                icons::paint(p, r, Icon::Pin, Color32::from_rgba_unmultiplied(pin_col.r(), pin_col.g(), pin_col.b(), (255.0 * alpha_f.max(if f.pinned { 0.9 * vis } else { 0.0 })) as u8));
            }
            if resp.clicked() {
                match kind {
                    "pin" => f.cmds.push(Command::TogglePin),
                    "min" => f.cmds.push(Command::Minimize),
                    "max" => f.cmds.push(Command::ToggleMaximize),
                    _ => f.cmds.push(Command::Action(Action::Quit)),
                }
            }
        }
    });
}
