//! Application: event loop, mode management, command handling, frame orchestration.

pub mod viewer;

use crate::input::{Action, Capture, Input};
use crate::navigation::SUPPORTED_EXTENSIONS;
use crate::renderer::ImageRenderer;
use crate::settings::{Backend, FullscreenBehavior, Settings, ViewMode};
use crate::thumbnails::Thumbnails;
use crate::ui::{self, theme, Command, FrameCtx, UiState};
use crate::window;
use egui::{Context, ViewportId};
use egui_wgpu::{RenderState, WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use viewer::Viewer;
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::window::{Window, WindowId};

pub enum UserEvent {
    /// A worker finished something; redraw.
    Wake,
    /// A file/folder was picked in a native dialog.
    Open(PathBuf),
}

struct Gfx {
    window: Arc<Window>,
    painter: egui_wgpu::winit::Painter,
    state: egui_winit::State,
    ctx: Context,
    rs: RenderState,
    first_frame_done: bool,
}

pub struct App {
    proxy: EventLoopProxy<UserEvent>,
    settings: Settings,
    input: Input,
    gfx: Option<Gfx>,
    viewer: Viewer,
    thumbs: Thumbnails,
    ui: UiState,
    mode: ViewMode,
    /// Mode to return to when leaving Pure Image Mode.
    prev_mode: ViewMode,
    mode_before_fullscreen: Option<ViewMode>,
    pre_pure_geom: Option<(PhysicalPosition<i32>, PhysicalSize<u32>)>,
    /// Original viewing box (centre x/y, width, height in screen pixels) captured when entering Pure mode.
    pure_box: Option<(f64, f64, u32, u32)>,
    ignore_resize_until: Instant,
    last_mouse_move: Instant,
    cursor_hidden: bool,
    cursor_pos: PhysicalPosition<f64>,
    resize_dir: Option<winit::window::ResizeDirection>,
    next_wake: Option<Instant>,
    dirty_since: Option<Instant>,
    initial_path: Option<PathBuf>,
    initial_sized: bool,
    pinned: bool,
    last_frame: Instant,
    exiting: bool,
}

impl App {
    pub fn new(proxy: EventLoopProxy<UserEvent>, initial_path: Option<PathBuf>) -> Self {
        let settings = Settings::load();
        let wake: Arc<dyn Fn() + Send + Sync> = {
            let p = proxy.clone();
            Arc::new(move || {
                let _ = p.send_event(UserEvent::Wake);
            })
        };
        let mode = settings.startup_view_mode();
        let app = Self {
            input: Input::new(&settings),
            viewer: Viewer::new(&settings, wake.clone()),
            thumbs: Thumbnails::new(wake),
            ui: UiState::default(),
            mode,
            prev_mode: if mode == ViewMode::Pure { ViewMode::Normal } else { mode },
            mode_before_fullscreen: None,
            pre_pure_geom: None,
            pure_box: None,
            ignore_resize_until: Instant::now(),
            last_mouse_move: Instant::now(),
            cursor_hidden: false,
            cursor_pos: PhysicalPosition::new(0.0, 0.0),
            resize_dir: None,
            next_wake: None,
            dirty_since: None,
            initial_path,
            initial_sized: false,
            pinned: false,
            last_frame: Instant::now(),
            exiting: false,
            settings,
            proxy,
            gfx: None,
        };
        if let Some(p) = &app.initial_path {
            app.viewer.prefetch(p, &app.settings);
        }
        app
    }

    fn create_gfx(&mut self, event_loop: &ActiveEventLoop) -> Result<Gfx, String> {
        let g = &self.settings.window;
        let mut attrs = Window::default_attributes()
            .with_title("Luma")
            .with_inner_size(PhysicalSize::new(g.width.max(320), g.height.max(240)))
            .with_min_inner_size(PhysicalSize::new(160, 120))
            .with_visible(false)
            .with_maximized(g.maximized)
            .with_decorations(self.mode != ViewMode::Pure);
        if let Some(icon) = load_icon() {
            attrs = attrs.with_window_icon(Some(icon));
        }
        if g.x != i32::MIN && g.y != i32::MIN && position_is_visible(event_loop, g.x, g.y) {
            attrs = attrs.with_position(PhysicalPosition::new(g.x, g.y));
        }
        let window = Arc::new(event_loop.create_window(attrs).map_err(|e| e.to_string())?);

        let ctx = Context::default();
        theme::install_fonts(&ctx);
        theme::apply(&ctx, &self.settings);

        let mut last_err = String::from("no graphics backend available");
        let mut painter = None;
        for backends in backend_candidates(self.settings.backend) {
            let mut setup = WgpuSetupCreateNew::from_display_handle(event_loop.owned_display_handle());
            setup.instance_descriptor.backends = backends;
            setup.device_descriptor = Arc::new(|adapter| {
                let info = adapter.get_info();
                let mut limits = if info.backend == wgpu::Backend::Gl {
                    wgpu::Limits::downlevel_webgl2_defaults()
                } else {
                    wgpu::Limits::default()
                };
                // Ask for the largest textures the GPU supports (capped) so big photos
                // fit in one texture.
                limits.max_texture_dimension_2d = adapter.limits().max_texture_dimension_2d.min(16384);
                wgpu::DeviceDescriptor { label: Some("luma device"), required_limits: limits, ..Default::default() }
            });
            let mut config = WgpuConfiguration::default();
            config.wgpu_setup = WgpuSetup::CreateNew(setup);
            config.surface.present_mode =
                if self.settings.vsync { wgpu::PresentMode::AutoVsync } else { wgpu::PresentMode::AutoNoVsync };
            config.on_surface_status = Arc::new(|s| match s {
                wgpu::CurrentSurfaceTexture::Lost => egui_wgpu::SurfaceErrorAction::RecreateSurface,
                wgpu::CurrentSurfaceTexture::Outdated => egui_wgpu::SurfaceErrorAction::Reconfigure,
                _ => egui_wgpu::SurfaceErrorAction::SkipFrame,
            });
            let mut p = pollster::block_on(egui_wgpu::winit::Painter::new(
                ctx.clone(),
                config,
                false,
                egui_wgpu::RendererOptions::default(),
            ));
            match pollster::block_on(p.set_window(ViewportId::ROOT, Some(window.clone()))) {
                Ok(()) => {
                    painter = Some(p);
                    break;
                }
                Err(e) => {
                    tracing::warn!("graphics backend {backends:?} unavailable: {e}");
                    last_err = e.to_string();
                }
            }
        }
        let painter = painter.ok_or(last_err)?;
        let rs = painter.render_state().ok_or("no render state")?;
        let info = rs.adapter.get_info();
        tracing::info!("GPU: {} ({:?}), surface format {:?}", info.name, info.backend, rs.target_format);
        self.ui.gpu_info = format!("{} ({:?})", info.name, info.backend);

        let max_side = rs.device.limits().max_texture_dimension_2d;
        self.viewer.set_limits(max_side, &self.settings);
        self.viewer.set_texture_limit(max_side);
        rs.renderer.write().callback_resources.insert(ImageRenderer::new(
            &rs.device,
            rs.target_format,
            (self.settings.vram_cache_mb as usize) << 20,
        ));

        let state = egui_winit::State::new(
            ctx.clone(),
            ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(max_side as usize),
        );
        window::apply_mode(&window, self.mode, self.settings.pure_rounded_corners);
        crate::platform::set_dark_title_bar(&window, self.settings.theme == crate::settings::Theme::Dark);
        Ok(Gfx { window, painter, state, ctx, rs, first_frame_done: false })
    }

    // ----------------------------------------------------------------- helpers

    fn with_gpu<R>(rs: &RenderState, f: impl FnOnce(&mut ImageRenderer, &wgpu::Device, &wgpu::Queue) -> R) -> R {
        let mut r = rs.renderer.write();
        let ir = r.callback_resources.get_mut::<ImageRenderer>().expect("image renderer missing");
        f(ir, &rs.device, &rs.queue)
    }

    fn mark_dirty(&mut self) {
        self.dirty_since.get_or_insert_with(Instant::now);
    }

    fn viewport(window: &Window) -> egui::Vec2 {
        let s = window.inner_size();
        egui::vec2(s.width as f32, s.height as f32)
    }

    fn open_path(&mut self, path: PathBuf) {
        let Some(gfx) = &self.gfx else { return };
        let rs = gfx.rs.clone();
        let window = gfx.window.clone();
        let ok = Self::with_gpu(&rs, |gpu, dev, _| self.viewer.open_path(&path, gpu, dev, &self.settings));
        if ok {
            self.settings.push_recent(path);
            self.mark_dirty();
        }
        window.request_redraw();
    }

    fn navigate(&mut self, f: impl FnOnce(&mut Viewer, &mut ImageRenderer, &wgpu::Device, &Settings)) {
        let Some(gfx) = &self.gfx else { return };
        let rs = gfx.rs.clone();
        Self::with_gpu(&rs, |gpu, dev, _| f(&mut self.viewer, gpu, dev, &self.settings));
        gfx.window.request_redraw();
    }

    // ------------------------------------------------------------------ modes

    fn set_mode(&mut self, new: ViewMode, remember: bool) {
        let Some(gfx) = &self.gfx else { return };
        let window = gfx.window.clone();
        let fullscreen = window::is_fullscreen(&window);
        if new == ViewMode::Pure && self.mode != ViewMode::Pure && !fullscreen && !window.is_maximized() {
            if let (Ok(pos), size) = (window.outer_position(), window.inner_size()) {
                self.pre_pure_geom = Some((pos, size));
            }
            // Remember where the picture is shown *before* the title bar disappears.
            if let Ok(ip) = window.inner_position() {
                let s = window.inner_size();
                self.pure_box = Some((ip.x as f64 + s.width as f64 / 2.0, ip.y as f64 + s.height as f64 / 2.0, s.width, s.height));
            }
        }
        let was_pure = self.mode == ViewMode::Pure;
        self.mode = new;
        window::apply_mode(&window, new, self.settings.pure_rounded_corners);
        if remember {
            self.settings.last_mode = new;
            self.mark_dirty();
        }
        if new == ViewMode::Pure {
            self.fit_window_to_image();
        } else if was_pure {
            self.pure_box = None;
            self.ignore_resize_until = Instant::now() + Duration::from_millis(400);
            if let Some((pos, size)) = self.pre_pure_geom.take() {
                let _ = window.request_inner_size(size);
                window.set_outer_position(pos);
            }
        }
        window.request_redraw();
    }

    /// Size of the monitor the window is on, in physical pixels.
    fn monitor_size(window: &winit::window::Window) -> Option<(f64, f64)> {
        let m = window.current_monitor().or_else(|| window.primary_monitor())?;
        let s = m.size();
        Some((s.width as f64, s.height as f64))
    }

    /// First image on startup: the largest window with the image's shape inside 90 % of the screen.
    fn size_window_to_image(&mut self) {
        let Some(gfx) = &self.gfx else { return };
        let window = gfx.window.clone();
        if self.viewer.shown.is_none() || self.mode == ViewMode::Pure || window::is_fullscreen(&window) || window.is_maximized() {
            return;
        }
        let Some((mw, mh)) = Self::monitor_size(&window) else { return };
        let (inner, outer) = (window.inner_size(), window.outer_size());
        let (ex, ey) = (outer.width.saturating_sub(inner.width) as f64, outer.height.saturating_sub(inner.height) as f64);
        let s = self.viewer.view.oriented_size();
        let (iw, ih) = (s.x as f64, s.y as f64);
        if iw < 1.0 || ih < 1.0 {
            return;
        }
        let (bw, bh) = ((mw * 0.9 - ex).max(160.0), (mh * 0.9 - ey).max(120.0));
        let mut scale = (bw / iw).min(bh / ih);
        if !self.settings.enlarge_small_images {
            scale = scale.min(1.0);
        }
        let w = (iw * scale).round().max(160.0);
        let h = (ih * scale).round().max(120.0);
        let mp = window.current_monitor().map(|m| m.position()).unwrap_or(PhysicalPosition::new(0, 0));
        let (cx, cy) = (mp.x as f64 + mw / 2.0, mp.y as f64 + mh / 2.0);
        let _ = window.request_inner_size(PhysicalSize::new(w as u32, h as u32));
        window.set_outer_position(PhysicalPosition::new((cx - (w + ex) / 2.0).round() as i32, (cy - (h + ey) / 2.0).round() as i32));
        self.viewer.view.apply_fit(crate::image::view::Fit::Window, egui::vec2(w as f32, h as f32), true, true);
        window.request_redraw();
    }

    /// "Fit window to image": wrap the window around the image exactly as it is shown now
    /// (zoom and pan included). Where the image reaches past the screen the window stops at the
    /// screen edge and the image stays where it is, so nothing visible moves.
    fn fit_window_to_view(&mut self) {
        let Some(gfx) = &self.gfx else { return };
        let window = gfx.window.clone();
        if self.viewer.shown.is_none() || self.mode == ViewMode::Pure || window::is_fullscreen(&window) || window.is_maximized() {
            return;
        }
        let (Ok(ip), Ok(op)) = (window.inner_position(), window.outer_position()) else { return };
        let inner = window.inner_size();
        let vp = egui::vec2(inner.width as f32, inner.height as f32);
        let (tl, size) = self.viewer.view.image_rect(vp);
        if size.x < 1.0 || size.y < 1.0 {
            return;
        }
        // Image rectangle in screen coordinates.
        let (rx0, ry0) = (ip.x as f64 + tl.x as f64, ip.y as f64 + tl.y as f64);
        let (rx1, ry1) = (rx0 + size.x as f64, ry0 + size.y as f64);
        // Where the client area may go: the work area (monitor without taskbar), leaving room
        // for the title bar above it.
        let title = (ip.y - op.y).max(0) as f64;
        let (ml, mt, mr, mb) = match (crate::platform::work_area(), window.current_monitor()) {
            (Some((l, t, r, b)), Some(m)) if m.position().x == 0 && m.position().y == 0 => (l as f64, t as f64, r as f64, b as f64),
            (_, Some(m)) => (m.position().x as f64, m.position().y as f64, m.position().x as f64 + m.size().width as f64, m.position().y as f64 + m.size().height as f64),
            _ => return,
        };
        let (al, at, ar, ab) = (ml, mt + title, mr, mb);
        let (mut x0, mut y0, mut x1, mut y1) = (rx0.max(al), ry0.max(at), rx1.min(ar), ry1.min(ab));
        // A window can't be tiny (zoomed far out): keep a usable minimum around the image centre.
        let (min_w, min_h) = (200.0_f64, 120.0_f64);
        if x1 - x0 < min_w {
            let c = (rx0 + rx1) / 2.0;
            x0 = (c - min_w / 2.0).clamp(al, (ar - min_w).max(al));
            x1 = x0 + min_w;
        }
        if y1 - y0 < min_h {
            let c = (ry0 + ry1) / 2.0;
            y0 = (c - min_h / 2.0).clamp(at, (ab - min_h).max(at));
            y1 = y0 + min_h;
        }
        let (w, h) = ((x1 - x0).round().max(1.0), (y1 - y0).round().max(1.0));
        let (left_inset, top_inset) = ((ip.x - op.x) as f64, (ip.y - op.y) as f64);
        let _ = window.request_inner_size(PhysicalSize::new(w as u32, h as u32));
        window.set_outer_position(PhysicalPosition::new((x0 - left_inset).round() as i32, (y0 - top_inset).round() as i32));
        let new_vp = egui::vec2(w as f32, h as f32);
        let whole = rx0 >= x0 - 1.0 && ry0 >= y0 - 1.0 && rx1 <= x1 + 1.0 && ry1 <= y1 + 1.0;
        if whole {
            // Nothing is cut off: behave like a normal fitted image from now on.
            self.viewer.view.apply_fit(crate::image::view::Fit::Window, new_vp, true, true);
        } else {
            self.viewer.view.place_at(egui::vec2((rx0 - x0) as f32, (ry0 - y0) as f32), new_vp);
        }
        window.request_redraw();
    }

    /// Delete the current image with the system's own dialog ("Are you sure you want to move
    /// this file to the Recycle Bin?" on Windows), then show the next one.
    fn delete_current_image(&mut self) {
        let Some(path) = self.viewer.folder.current().map(|p| p.to_path_buf()) else { return };
        let Some(gfx) = &self.gfx else { return };
        let window = gfx.window.clone();
        let rs = gfx.rs.clone();
        match crate::platform::delete_to_recycle_bin(&window, &path) {
            Ok(false) => {} // cancelled in the dialog
            Ok(true) => {
                Self::with_gpu(&rs, |gpu, dev, _| self.viewer.after_delete(gpu, dev, &self.settings));
                if self.viewer.folder.is_empty() {
                    window.set_title("Luma Image Viewer");
                }
                self.viewer.just_changed = true;
            }
            Err(e) => {
                tracing::warn!("delete failed: {e}");
                self.viewer.error = Some(format!("Could not delete: {e}"));
            }
        }
        window.request_redraw();
    }

    fn toggle_pin(&mut self) {
        self.pinned = !self.pinned;
        if let Some(g) = &self.gfx {
            g.window.set_window_level(if self.pinned { winit::window::WindowLevel::AlwaysOnTop } else { winit::window::WindowLevel::Normal });
        }
    }

    fn start_update_check(&mut self, delay: Duration) {
        let proxy = self.proxy.clone();
        crate::update::check_async(self.ui.update.clone(), delay, move || {
            let _ = proxy.send_event(UserEvent::Wake);
        });
    }

    fn fit_window_to_image(&mut self) {
        let Some(gfx) = &self.gfx else { return };
        if self.mode == ViewMode::Pure
            && self.settings.pure_fit_window
            && self.viewer.view.fit == crate::image::view::Fit::Window
            && self.viewer.shown.is_some()
        {
            if let Some((cx, cy, bw, bh)) = self.pure_box {
                let s = self.viewer.view.oriented_size();
                window::fit_in_box(&gfx.window, (cx, cy), (bw, bh), (s.x as u32, s.y as u32), self.settings.enlarge_small_images);
                self.ignore_resize_until = Instant::now() + Duration::from_millis(400);
            }
        }
    }

    fn toggle_pure(&mut self) {
        if self.mode == ViewMode::Pure {
            let back = self.prev_mode;
            self.set_mode(back, true);
        } else {
            self.prev_mode = self.mode;
            self.set_mode(ViewMode::Pure, true);
        }
    }

    fn toggle_fullscreen(&mut self) {
        let Some(gfx) = &self.gfx else { return };
        let window = gfx.window.clone();
        if window::is_fullscreen(&window) {
            window::set_fullscreen(&window, false);
            if let Some(m) = self.mode_before_fullscreen.take() {
                self.set_mode(m, false);
            }
        } else {
            let m = self.mode;
            window::set_fullscreen(&window, true);
            match self.settings.fullscreen_behavior {
                FullscreenBehavior::KeepMode => {}
                FullscreenBehavior::Clean if m == ViewMode::Normal => {
                    self.mode_before_fullscreen = Some(m);
                    self.set_mode(ViewMode::Clean, false);
                }
                FullscreenBehavior::Pure if m != ViewMode::Pure => {
                    self.mode_before_fullscreen = Some(m);
                    self.set_mode(ViewMode::Pure, false);
                }
                _ => {}
            }
        }
        window.request_redraw();
    }

    // ---------------------------------------------------------------- actions

    fn exec(&mut self, action: Action) {
        let Some(gfx) = &self.gfx else { return };
        let window = gfx.window.clone();
        let vp = Self::viewport(&window);
        let enlarge = self.settings.enlarge_small_images;
        let center = vp / 2.0;
        use crate::image::view::Fit;
        match action {
            Action::TogglePure => self.toggle_pure(),
            Action::ToggleFullscreen => self.toggle_fullscreen(),
            Action::Escape => {
                if window::is_fullscreen(&window) {
                    self.toggle_fullscreen();
                } else if self.settings.esc_closes {
                    self.exiting = true;
                } else if self.mode == ViewMode::Pure {
                    self.toggle_pure();
                }
            }
            Action::Prev => self.navigate(|v, g, d, s| v.step(-1, g, d, s)),
            Action::Next => self.navigate(|v, g, d, s| v.step(1, g, d, s)),
            Action::First => self.navigate(|v, g, d, s| v.goto(0, g, d, s)),
            Action::Last => {
                let last = self.viewer.folder.len().saturating_sub(1);
                self.navigate(move |v, g, d, s| v.goto(last, g, d, s));
            }
            Action::ZoomIn => self.viewer.view.zoom_at(center, 1.25, vp),
            Action::ZoomOut => self.viewer.view.zoom_at(center, 1.0 / 1.25, vp),
            Action::FitWindow => self.viewer.view.apply_fit(Fit::Window, vp, enlarge, false),
            Action::FitWidth => self.viewer.view.apply_fit(Fit::Width, vp, enlarge, false),
            Action::FitHeight => self.viewer.view.apply_fit(Fit::Height, vp, enlarge, false),
            Action::ActualSize => self.viewer.view.apply_fit(Fit::Actual, vp, enlarge, false),
            Action::ToggleInterface => {
                let next = if self.mode == ViewMode::Normal { ViewMode::Clean } else { ViewMode::Normal };
                self.prev_mode = next;
                self.set_mode(next, true);
            }
            Action::RotateCw => {
                self.viewer.view.rotate(true, vp, enlarge);
                self.fit_window_to_image();
            }
            Action::RotateCcw => {
                self.viewer.view.rotate(false, vp, enlarge);
                self.fit_window_to_image();
            }
            Action::FlipH => self.viewer.view.flip(true, vp, enlarge),
            Action::FlipV => self.viewer.view.flip(false, vp, enlarge),
            Action::Open => {
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let exts: Vec<&str> = SUPPORTED_EXTENSIONS.to_vec();
                    if let Some(p) = rfd::FileDialog::new().add_filter("Images", &exts).pick_file() {
                        let _ = proxy.send_event(UserEvent::Open(p));
                    }
                });
            }
            Action::OpenFolder => {
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    if let Some(p) = rfd::FileDialog::new().pick_folder() {
                        let _ = proxy.send_event(UserEvent::Open(p));
                    }
                });
            }
            Action::Settings => self.ui.settings_open = !self.ui.settings_open,
            Action::ToggleThumbnails => {
                self.settings.show_thumbnails = !self.settings.show_thumbnails;
                self.mark_dirty();
            }
            Action::Refresh => self.viewer.refresh_folder(),
            Action::Delete => self.delete_current_image(),
            Action::PinOnTop => self.toggle_pin(),
            Action::FitWindowToImage => self.fit_window_to_view(),
            Action::Quit => self.exiting = true,
        }
        window.request_redraw();
    }

    fn handle_command(&mut self, cmd: Command) {
        match cmd {
            Command::Action(a) => self.exec(a),
            Command::Goto(i) => self.navigate(move |v, g, d, s| v.goto(i, g, d, s)),
            Command::OpenPath(p) => self.open_path(p),
            Command::SettingsChanged => self.apply_settings(),
            Command::StartCapture(_) => self.input.start_capture(),
            Command::ResetBinding(a) => {
                self.settings.keybindings.remove(a.id());
                self.input.rebuild(&self.settings);
                self.mark_dirty();
            }
            Command::ResetAllBindings => {
                self.settings.keybindings.clear();
                self.input.rebuild(&self.settings);
                self.mark_dirty();
            }
            Command::FitWindowToImage => self.fit_window_to_view(),
            Command::CheckUpdate => self.start_update_check(Duration::ZERO),
            Command::TogglePin => self.toggle_pin(),
            Command::Minimize => {
                if let Some(g) = &self.gfx {
                    g.window.set_minimized(true);
                }
            }
            Command::ToggleMaximize => {
                if let Some(g) = &self.gfx {
                    g.window.set_maximized(!g.window.is_maximized());
                }
            }
            Command::DragWindow => {
                if let Some(g) = &self.gfx {
                    let _ = g.window.drag_window();
                }
            }
        }
    }

    fn apply_settings(&mut self) {
        let Some(gfx) = &mut self.gfx else { return };
        theme::apply(&gfx.ctx, &self.settings);
        crate::platform::set_dark_title_bar(&gfx.window, self.settings.theme == crate::settings::Theme::Dark);
        crate::platform::set_borderless_chrome(&gfx.window, self.mode == ViewMode::Pure, self.settings.pure_rounded_corners);
        self.viewer.ram.set_budget((self.settings.ram_cache_mb as usize) << 20);
        let max_side = gfx.rs.device.limits().max_texture_dimension_2d;
        self.viewer.set_limits(max_side, &self.settings);
        self.viewer.folder.set_sort(self.settings.sort_order);
        let budget = (self.settings.vram_cache_mb as usize) << 20;
        Self::with_gpu(&gfx.rs, |gpu, _, _| gpu.set_budget(budget));
        let mut sc = gfx.painter.surface_config();
        sc.present_mode = if self.settings.vsync { wgpu::PresentMode::AutoVsync } else { wgpu::PresentMode::AutoNoVsync };
        gfx.painter.set_surface_config(sc);
        gfx.window.request_redraw();
        self.dirty_since.get_or_insert_with(Instant::now);
    }

    fn apply_capture(&mut self) {
        let Capture::Got(binding) = self.input.take_capture() else {
            if self.input_cancelled() {
                self.ui.capture_for = None;
            }
            return;
        };
        let Some(target) = self.ui.capture_for.take() else { return };
        // A key can only trigger one action: take it away from any other action.
        let mut map = std::collections::BTreeMap::new();
        for &a in Action::ALL {
            let mut list: Vec<String> = self.input.keymap.bindings(a).iter().map(|b| b.display()).collect();
            if a == target {
                list = vec![binding.display()];
            } else {
                list.retain(|s| crate::input::Binding::parse(s) != Some(binding));
            }
            map.insert(a.id().to_string(), list);
        }
        self.settings.keybindings = map;
        self.input.rebuild(&self.settings);
        self.mark_dirty();
    }

    fn input_cancelled(&self) -> bool {
        !self.input.is_capturing() && self.ui.capture_for.is_some()
    }

    fn save_state(&mut self) {
        if let Some(gfx) = &self.gfx {
            let w = &gfx.window;
            if !window::is_fullscreen(w) {
                let (pos, size) = match self.pre_pure_geom {
                    Some(g) => g,
                    None => (w.outer_position().unwrap_or(PhysicalPosition::new(0, 0)), w.inner_size()),
                };
                let g = &mut self.settings.window;
                if !w.is_maximized() {
                    g.x = pos.x;
                    g.y = pos.y;
                    g.width = size.width;
                    g.height = size.height;
                }
                g.maximized = w.is_maximized();
            }
        }
        self.settings.save();
        self.dirty_since = None;
    }

    // ------------------------------------------------------------------ frame

    fn redraw(&mut self, event_loop: &ActiveEventLoop) {
        let Some((window, ctx, rs)) = self.gfx.as_ref().map(|g| (g.window.clone(), g.ctx.clone(), g.rs.clone())) else { return };
        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        let now = Instant::now();
        let mut wake_after: Option<Duration> = None;
        let mut want = |d: Duration| wake_after = Some(wake_after.map_or(d, |w| w.min(d)));
        self.last_frame = now;

        // Mouse idle / cursor hiding.
        let idle = self.last_mouse_move.elapsed().as_secs_f32();
        let should_hide = self.settings.hide_cursor && idle > self.settings.cursor_hide_secs && !self.ui.settings_open;
        if should_hide != self.cursor_hidden {
            self.cursor_hidden = should_hide;
            window.set_cursor_visible(!should_hide);
        }
        if self.settings.hide_cursor && !self.cursor_hidden && !self.ui.settings_open {
            want(Duration::from_secs_f32((self.settings.cursor_hide_secs - idle).max(0.0) + 0.02));
        }

        // Gather input; shortcuts are removed from the event list before egui sees them.
        let mut raw = match self.gfx.as_mut() {
            Some(g) => g.state.take_egui_input(&window),
            None => return,
        };
        let actions = self.input.process(&mut raw.events, ctx.egui_wants_keyboard_input());
        self.apply_capture();

        // Background work: finished decodes, uploads, animation, thumbnails.
        let vp = egui::vec2(size.width as f32, size.height as f32);
        let anim = Self::with_gpu(&rs, |gpu, dev, q| self.viewer.tick(gpu, dev, q, &self.settings, vp));
        if let Some(d) = anim {
            want(d);
        }
        let uploading = Self::with_gpu(&rs, |gpu, _, _| gpu.has_pending_uploads());
        let thumbs_changed = self.thumbs.poll(&ctx);
        let _ = thumbs_changed;

        let mut cmds: Vec<Command> = actions.into_iter().map(Command::Action).collect();

        let can_fit = self.mode != ViewMode::Pure && !window.is_maximized() && self.viewer.shown.is_some();

        // UI.
        let full = ctx.run_pass(raw, |ctx| {
            let mut f = FrameCtx {
                settings: &mut self.settings,
                viewer: &mut self.viewer,
                thumbs: &mut self.thumbs,
                keymap: &self.input.keymap,
                mode: self.mode,
                fullscreen: window.fullscreen().is_some(),
                can_fit_window: can_fit,
                pinned: self.pinned,
                pointer_idle: idle,
                resize_cursor: self.resize_dir.map(window::cursor_for),
                cmds: &mut cmds,
            };
            ui::draw(ctx, &mut self.ui, &mut f);
        });

        if self.viewer.just_changed {
            self.viewer.just_changed = false;
            if let Some(img) = &self.viewer.shown {
                let name = img.meta.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                window.set_title(&format!("{name} — {} / {} — Luma", self.viewer.folder.index() + 1, self.viewer.folder.len()));
            }
            if !self.initial_sized {
                self.initial_sized = true;
                tracing::info!("[{} ms] first image on screen", crate::utils::ms_since_start());
                self.size_window_to_image();
            }
            self.fit_window_to_image();
        }
        for c in cmds {
            self.handle_command(c);
        }

        let Some(gfx) = self.gfx.as_mut() else { return };
        gfx.state.handle_platform_output(&window, full.platform_output);

        let ppp = full.pixels_per_point;
        let prims = ctx.tessellate(full.shapes, ppp);
        let mut textures = full.textures_delta;
        let clear = theme::background(&self.settings).to_normalized_gamma_f32();
        gfx.painter.paint_and_update_textures(ViewportId::ROOT, ppp, clear, &prims, &mut textures, Vec::new(), &window);

        if !gfx.first_frame_done {
            gfx.first_frame_done = true;
            window.set_visible(true);
            window.focus_window();
            tracing::info!("[{} ms] first frame", crate::utils::ms_since_start());
        }

        // Scheduling: sleep until something needs us (low idle CPU).
        let repaint = full.viewport_output.get(&ViewportId::ROOT).map(|v| v.repaint_delay).unwrap_or(Duration::MAX);
        let mut redraw_now = repaint.is_zero() || uploading;
        if self.viewer.is_busy() {
            want(Duration::from_millis(100));
        }
        if repaint != Duration::MAX && !repaint.is_zero() {
            want(repaint);
        }
        if let Some(since) = self.dirty_since {
            let elapsed = since.elapsed();
            if elapsed >= Duration::from_millis(750) {
                self.save_state();
            } else {
                want(Duration::from_millis(750) - elapsed);
            }
        }
        if self.exiting {
            self.save_state();
            event_loop.exit();
            return;
        }
        if redraw_now {
            window.request_redraw();
            self.next_wake = None;
        } else {
            self.next_wake = wake_after.map(|d| Instant::now() + d);
            redraw_now = false;
        }
        let _ = redraw_now;
    }
}

impl ApplicationHandler<UserEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        match self.create_gfx(event_loop) {
            Ok(gfx) => {
                // Show immediately: Windows never delivers redraw requests to a hidden
                // window, so waiting for the first frame would leave it hidden forever.
                gfx.window.set_visible(true);
                gfx.window.request_redraw();
                self.gfx = Some(gfx);
                tracing::info!("[{} ms] graphics ready", crate::utils::ms_since_start());
                // Open the first image now (its decode has been running since start-up).
                if let Some(p) = self.initial_path.take() {
                    self.open_path(p);
                }
                if self.settings.check_updates {
                    // Not during start-up: keep the CPU and network free for the first image.
                    self.start_update_check(Duration::from_secs(4));
                }
            }
            Err(e) => {
                tracing::error!("cannot initialise graphics: {e}");
                rfd::MessageDialog::new()
                    .set_title("Luma")
                    .set_description(format!("Luma could not start the graphics system.\n\n{e}"))
                    .set_level(rfd::MessageLevel::Error)
                    .show();
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Wake => {
                if let Some(g) = &self.gfx {
                    g.window.request_redraw();
                }
            }
            UserEvent::Open(p) => self.open_path(p),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(gfx) = self.gfx.as_mut() else { return };
        let window = gfx.window.clone();

        match &event {
            WindowEvent::CloseRequested => {
                self.save_state();
                event_loop.exit();
                return;
            }
            WindowEvent::RedrawRequested => {
                self.redraw(event_loop);
                return;
            }
            WindowEvent::Resized(size) => {
                if let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) {
                    gfx.painter.on_window_resized(ViewportId::ROOT, w, h);
                    let vp = egui::vec2(size.width as f32, size.height as f32);
                    self.viewer.view.on_resize(vp, self.settings.enlarge_small_images);
                    // A resize we did not cause is the user's: remember it as the new viewing box.
                    if self.mode == ViewMode::Pure
                        && Instant::now() > self.ignore_resize_until
                        && !window::is_fullscreen(&window)
                        && !window.is_maximized()
                    {
                        if let Ok(ip) = window.inner_position() {
                            self.pure_box = Some((ip.x as f64 + size.width as f64 / 2.0, ip.y as f64 + size.height as f64 / 2.0, size.width, size.height));
                        }
                    }
                }
                window::guard_decorations(&window, self.mode);
                window.request_redraw();
            }
            WindowEvent::Focused(true) => {
                window::guard_decorations(&window, self.mode);
                self.viewer.refresh_folder();
            }
            WindowEvent::DroppedFile(p) => {
                let p = p.clone();
                self.open_path(p);
                return;
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor_pos = *position;
                self.last_mouse_move = Instant::now();
                if self.cursor_hidden {
                    self.cursor_hidden = false;
                    window.set_cursor_visible(true);
                }
                self.resize_dir = if self.mode == ViewMode::Pure && !window::is_fullscreen(&window) && !window.is_maximized() {
                    window::resize_direction(*position, window.inner_size(), window::RESIZE_BORDER)
                } else {
                    None
                };
                window.request_redraw();
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.last_mouse_move = Instant::now();
                if self.cursor_hidden {
                    self.cursor_hidden = false;
                    window.set_cursor_visible(true);
                }
                if *state == ElementState::Pressed && *button == MouseButton::Left {
                    if let Some(dir) = self.resize_dir {
                        let _ = window.drag_resize_window(dir);
                        return;
                    }
                }
            }
            WindowEvent::CursorLeft { .. } => {
                self.resize_dir = None;
                window.request_redraw();
            }
            WindowEvent::MouseWheel { .. } => self.last_mouse_move = Instant::now(),
            _ => {}
        }

        let resp = gfx.state.on_window_event(&window, &event);
        if resp.repaint {
            window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        match self.next_wake {
            Some(t) if t > Instant::now() => event_loop.set_control_flow(ControlFlow::WaitUntil(t)),
            Some(_) => {
                self.next_wake = None;
                if let Some(g) = &self.gfx {
                    g.window.request_redraw();
                }
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}

fn backend_candidates(b: Backend) -> Vec<wgpu::Backends> {
    match b {
        Backend::Auto => {
            if cfg!(windows) {
                vec![wgpu::Backends::DX12, wgpu::Backends::VULKAN, wgpu::Backends::GL]
            } else {
                vec![wgpu::Backends::PRIMARY, wgpu::Backends::GL]
            }
        }
        Backend::Dx12 => vec![wgpu::Backends::DX12],
        Backend::Vulkan => vec![wgpu::Backends::VULKAN],
        Backend::Gl => vec![wgpu::Backends::GL],
    }
}

fn position_is_visible(event_loop: &ActiveEventLoop, x: i32, y: i32) -> bool {
    event_loop.available_monitors().any(|m| {
        let p = m.position();
        let s = m.size();
        x >= p.x - 50 && y >= p.y - 10 && x < p.x + s.width as i32 - 100 && y < p.y + s.height as i32 - 100
    })
}

fn load_icon() -> Option<winit::window::Icon> {
    let img = image::load_from_memory(include_bytes!("../../assets/luma-256.png")).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    winit::window::Icon::from_rgba(img.into_raw(), w, h).ok()
}
