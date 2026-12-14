use super::{Command, FrameCtx, UiState};
use crate::input::Action;
use crate::settings::*;
use egui::{Context, Slider};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Appearance,
    Viewing,
    Performance,
    Keyboard,
    About,
}

pub fn show(ctx: &Context, st: &mut UiState, f: &mut FrameCtx) {
    if !st.settings_open {
        return;
    }
    let mut open = true;
    let before = f.settings.clone();
    egui::Window::new("Settings").order(egui::Order::Foreground).default_pos(egui::pos2(24.0, super::BAR_H + 16.0)).constrain(true).open(&mut open).collapsible(false).resizable(true).default_width(460.0).default_height(460.0).show(ctx, |ui| {
        ui.horizontal(|ui| {
            for (tab, label) in [(Tab::Appearance, "Appearance"), (Tab::Viewing, "Viewing"), (Tab::Performance, "Performance"), (Tab::Keyboard, "Keyboard"), (Tab::About, "About")] {
                ui.selectable_value(&mut st.tab, tab, label);
            }
        });
        ui.separator();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match st.tab {
            Tab::Appearance => appearance(ui, f.settings, &mut st.scale_edit),
            Tab::Viewing => viewing(ui, f.settings),
            Tab::Performance => performance(ui, f),
            Tab::Keyboard => keyboard(ui, st, f),
            Tab::About => about(ui, st, f),
        });
    });
    if !open {
        st.settings_open = false;
        st.capture_for = None;
    }
    if *f.settings != before {
        f.cmds.push(Command::SettingsChanged);
    }
}

fn appearance(ui: &mut egui::Ui, s: &mut Settings, scale_edit: &mut Option<f32>) {
    egui::Grid::new("appearance").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
        ui.label("Theme");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut s.theme, Theme::Dark, "Dark");
            ui.selectable_value(&mut s.theme, Theme::Light, "Light");
        });
        ui.end_row();
        ui.label("Accent color");
        ui.color_edit_button_srgb(&mut s.accent);
        ui.end_row();
        ui.label("Image background");
        ui.horizontal(|ui| {
            ui.color_edit_button_srgb(&mut s.background);
            if ui.small_button("Reset").clicked() {
                s.background = Settings::default().background;
            }
        });
        ui.end_row();
        ui.label("Interface scale");
        // Rescaling the UI while the slider is being dragged would move the slider under the
        // cursor and make the whole window flicker, so the new scale is applied on release.
        let mut v = scale_edit.unwrap_or(s.ui_scale);
        let resp = ui.add(Slider::new(&mut v, 0.75..=2.0).step_by(0.05));
        if resp.changed() {
            *scale_edit = Some(v);
        }
        if let Some(v) = *scale_edit {
            if resp.drag_stopped() || (!resp.dragged() && !resp.has_focus()) {
                s.ui_scale = v;
                *scale_edit = None;
            }
        }
        ui.end_row();
        ui.label("Transparency");
        ui.checkbox(&mut s.checkerboard, "Checkerboard behind transparent images");
        ui.end_row();
    });
}

fn viewing(ui: &mut egui::Ui, s: &mut Settings) {
    egui::Grid::new("viewing").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
        ui.label("Startup mode");
        egui::ComboBox::from_id_salt("startup").selected_text(format!("{:?}", s.startup_mode)).show_ui(ui, |ui| {
            for (m, l) in [(StartupMode::Remember, "Remember last"), (StartupMode::Normal, "Normal"), (StartupMode::Clean, "Clean"), (StartupMode::Pure, "Pure Image")] {
                ui.selectable_value(&mut s.startup_mode, m, l);
            }
        });
        ui.end_row();
        ui.label("Pure mode edges");
        ui.checkbox(&mut s.pure_rounded_corners, "Rounded window corners (Windows 11)");
        ui.end_row();
        ui.label("Esc");
        ui.checkbox(&mut s.esc_closes, "Close Luma when nothing else to exit");
        ui.end_row();
        ui.label("Fullscreen (F11)");
        egui::ComboBox::from_id_salt("fs").selected_text(match s.fullscreen_behavior {
            FullscreenBehavior::KeepMode => "Keep current mode",
            FullscreenBehavior::Clean => "Switch to Clean",
            FullscreenBehavior::Pure => "Switch to Pure Image",
        }).show_ui(ui, |ui| {
            ui.selectable_value(&mut s.fullscreen_behavior, FullscreenBehavior::KeepMode, "Keep current mode");
            ui.selectable_value(&mut s.fullscreen_behavior, FullscreenBehavior::Clean, "Switch to Clean");
            ui.selectable_value(&mut s.fullscreen_behavior, FullscreenBehavior::Pure, "Switch to Pure Image");
        });
        ui.end_row();
        ui.label("Interpolation");
        egui::ComboBox::from_id_salt("interp").selected_text(match s.interpolation {
            Interpolation::Nearest => "Nearest (pixels)",
            Interpolation::Linear => "Linear",
            Interpolation::Smooth => "Smooth (bicubic)",
        }).show_ui(ui, |ui| {
            ui.selectable_value(&mut s.interpolation, Interpolation::Nearest, "Nearest (pixels)");
            ui.selectable_value(&mut s.interpolation, Interpolation::Linear, "Linear");
            ui.selectable_value(&mut s.interpolation, Interpolation::Smooth, "Smooth (bicubic)");
        });
        ui.end_row();
        ui.label("Double-click");
        egui::ComboBox::from_id_salt("dbl").selected_text(if s.double_click == DoubleClick::Fullscreen { "Toggle fullscreen" } else { "Toggle zoom" }).show_ui(ui, |ui| {
            ui.selectable_value(&mut s.double_click, DoubleClick::Fullscreen, "Toggle fullscreen");
            ui.selectable_value(&mut s.double_click, DoubleClick::Zoom, "Toggle zoom");
        });
        ui.end_row();
        ui.label("Mouse wheel zoom speed");
        ui.add(Slider::new(&mut s.wheel_zoom_speed, 0.25..=3.0));
        ui.end_row();
        ui.label("Cursor");
        ui.horizontal(|ui| {
            ui.checkbox(&mut s.hide_cursor, "Auto-hide after");
            ui.add_enabled(s.hide_cursor, Slider::new(&mut s.cursor_hide_secs, 0.5..=10.0).suffix(" s"));
        });
        ui.end_row();
        ui.label("Controls");
        ui.horizontal(|ui| {
            ui.checkbox(&mut s.auto_hide_controls, "Auto-hide after");
            ui.add_enabled(s.auto_hide_controls, Slider::new(&mut s.controls_hide_secs, 0.5..=10.0).suffix(" s"));
        });
        ui.end_row();
        ui.label("Pure Image Mode");
        ui.vertical(|ui| {
            ui.checkbox(&mut s.pure_fit_window, "Fit window to the image (no padding)");
            ui.checkbox(&mut s.reveal_on_move_in_pure, "Reveal controls when the mouse moves");
        });
        ui.end_row();
        ui.label("Folder order");
        egui::ComboBox::from_id_salt("sort").selected_text(match s.sort_order {
            SortOrder::Name => "Name (like Explorer)",
            SortOrder::NameDesc => "Name, descending",
            SortOrder::Modified => "Date modified, oldest first",
            SortOrder::ModifiedDesc => "Date modified, newest first",
            SortOrder::Size => "Size",
        }).show_ui(ui, |ui| {
            ui.selectable_value(&mut s.sort_order, SortOrder::Name, "Name (like Explorer)");
            ui.selectable_value(&mut s.sort_order, SortOrder::NameDesc, "Name, descending");
            ui.selectable_value(&mut s.sort_order, SortOrder::Modified, "Date modified, oldest first");
            ui.selectable_value(&mut s.sort_order, SortOrder::ModifiedDesc, "Date modified, newest first");
            ui.selectable_value(&mut s.sort_order, SortOrder::Size, "Size");
        });
        ui.end_row();
        ui.label("Images");
        ui.vertical(|ui| {
            ui.checkbox(&mut s.enlarge_small_images, "Enlarge small images to fit");
            ui.checkbox(&mut s.loop_navigation, "Wrap around at the ends of a folder");
            ui.checkbox(&mut s.show_thumbnails, "Show thumbnail browser");
        });
        ui.end_row();
    });
}

fn performance(ui: &mut egui::Ui, f: &mut FrameCtx) {
    let stats = (f.viewer.ram.len(), f.viewer.ram.bytes() as u64, f.viewer.folder.len());
    let s = &mut *f.settings;
    egui::Grid::new("perf").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
        ui.label("RAM cache");
        ui.add(Slider::new(&mut s.ram_cache_mb, 64..=8192).logarithmic(true).suffix(" MB"));
        ui.end_row();
        ui.label("GPU texture cache");
        ui.add(Slider::new(&mut s.vram_cache_mb, 64..=8192).logarithmic(true).suffix(" MB"));
        ui.end_row();
        ui.label("Preloading");
        ui.horizontal(|ui| {
            ui.checkbox(&mut s.preload, "Preload");
            ui.add_enabled(s.preload, Slider::new(&mut s.preload_count, 1..=6).suffix(" each way"));
        });
        ui.end_row();
        ui.label("Graphics backend");
        egui::ComboBox::from_id_salt("backend").selected_text(format!("{:?}", s.backend)).show_ui(ui, |ui| {
            for (b, l) in [(Backend::Auto, "Auto (DirectX 12 first)"), (Backend::Dx12, "DirectX 12"), (Backend::Vulkan, "Vulkan"), (Backend::Gl, "OpenGL")] {
                ui.selectable_value(&mut s.backend, b, l);
            }
        });
        ui.end_row();
        ui.label("");
        ui.weak("Backend and VSync take effect after restart.");
        ui.end_row();
        ui.label("VSync");
        ui.checkbox(&mut s.vsync, "Wait for display refresh");
        ui.end_row();
    });
    ui.separator();
    ui.weak(format!("In use: {} images cached in RAM ({}), folder has {} files.", stats.0, crate::utils::human_bytes(stats.1), stats.2));
}

fn keyboard(ui: &mut egui::Ui, st: &mut UiState, f: &mut FrameCtx) {
    if ui.button("Restore default shortcuts").clicked() {
        f.cmds.push(Command::ResetAllBindings);
    }
    ui.add_space(4.0);
    ui.weak("Click a shortcut, then press the new key combination. Esc cancels.");
    ui.add_space(6.0);
    egui::Grid::new("keys").num_columns(3).spacing([16.0, 6.0]).striped(true).show(ui, |ui| {
        for &a in Action::ALL {
            ui.label(a.label());
            let capturing = st.capture_for == Some(a);
            let text = if capturing {
                "Press a key…".to_string()
            } else {
                let b: Vec<_> = f.keymap.bindings(a).iter().map(|b| b.display()).collect();
                if b.is_empty() { "—".into() } else { b.join("  /  ") }
            };
            if ui.add_sized([180.0, 24.0], egui::Button::new(text).selected(capturing)).clicked() {
                st.capture_for = Some(a);
                f.cmds.push(Command::StartCapture(a));
            }
            if ui.small_button("Reset").clicked() {
                f.cmds.push(Command::ResetBinding(a));
            }
            ui.end_row();
        }
    });
}

fn about(ui: &mut egui::Ui, st: &mut UiState, f: &mut FrameCtx) {
    use crate::update::{self, UpdateState};
    let accent = super::theme::accent(f.settings);
    ui.add_space(6.0);
    ui.vertical_centered(|ui| {
        ui.heading("Luma");
        ui.label(format!("Version {}", update::VERSION));
        ui.label(egui::RichText::new("A fast, GPU-accelerated image viewer").weak());
    });
    ui.add_space(10.0);
    ui.separator();

    egui::Grid::new("about_grid").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
        ui.label("GitHub");
        if ui.link(update::REPO_URL).clicked() {
            update::open_url(update::REPO_URL);
        }
        ui.end_row();
        ui.label("Releases");
        if ui.link("Download page").clicked() {
            update::open_url(update::RELEASES_URL);
        }
        ui.end_row();
        ui.label("Report a problem");
        let issues = format!("{}/issues", update::REPO_URL);
        if ui.link("Open an issue").clicked() {
            update::open_url(&issues);
        }
        ui.end_row();
        ui.label("License");
        ui.label("MIT");
        ui.end_row();
        if !st.gpu_info.is_empty() {
            ui.label("Graphics");
            ui.label(&st.gpu_info);
            ui.end_row();
        }
    });

    ui.add_space(8.0);
    ui.separator();
    ui.add_space(4.0);
    ui.strong("Updates");
    let state = st.update.lock().unwrap().clone();
    match &state {
        UpdateState::Available { version, page, download } => {
            ui.colored_label(accent, format!("Version {version} is available."));
            ui.horizontal(|ui| {
                let target = download.clone().unwrap_or_else(|| page.clone());
                if ui.add(egui::Button::new(egui::RichText::new(format!("Update to {version}")).strong()).fill(accent.gamma_multiply(0.45))).clicked() {
                    update::open_url(&target);
                }
                if ui.button("Release notes").clicked() {
                    update::open_url(page);
                }
            });
            ui.label(egui::RichText::new("Downloads the installer; run it to update.").weak().small());
        }
        UpdateState::Checking => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Checking for updates...");
            });
        }
        UpdateState::UpToDate => {
            ui.label("You are using the latest version.");
        }
        UpdateState::Failed(e) => {
            ui.colored_label(egui::Color32::from_rgb(230, 120, 100), format!("Could not check: {e}"));
        }
        UpdateState::Idle => {
            ui.label("Not checked yet.");
        }
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.add_enabled(state != UpdateState::Checking, egui::Button::new("Check for updates")).clicked() {
            f.cmds.push(Command::CheckUpdate);
        }
    });
    ui.checkbox(&mut f.settings.check_updates, "Check automatically at startup");
    ui.label(egui::RichText::new("The check contacts github.com only; nothing about you or your files is sent.").weak().small());
}
