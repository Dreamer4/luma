//! Persistent configuration (TOML in the platform config directory).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Theme {
    Dark,
    Light,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewMode {
    /// Minimal toolbar, info and optional thumbnails.
    Normal,
    /// Only the image (native title bar stays).
    Clean,
    /// Only the image, no title bar, no borders, no UI.
    Pure,
}

impl ViewMode {
    pub fn label(self) -> &'static str {
        match self {
            ViewMode::Normal => "Normal",
            ViewMode::Clean => "Clean",
            ViewMode::Pure => "Pure Image",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum StartupMode {
    Remember,
    Normal,
    Clean,
    Pure,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Interpolation {
    /// Hard pixels.
    Nearest,
    /// Hardware bilinear / trilinear + anisotropic filtering.
    Linear,
    /// Bicubic (Catmull-Rom) when magnifying, trilinear + anisotropic when minifying.
    Smooth,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Backend {
    Auto,
    Dx12,
    Vulkan,
    Gl,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum FullscreenBehavior {
    /// Keep whatever mode is active.
    KeepMode,
    Clean,
    Pure,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SortOrder {
    /// Same as Explorer's "Name" sort (natural, case-insensitive).
    #[default]
    Name,
    NameDesc,
    Modified,
    ModifiedDesc,
    Size,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum DoubleClick {
    Fullscreen,
    Zoom,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct WindowGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

impl Default for WindowGeometry {
    fn default() -> Self {
        Self { x: i32::MIN, y: i32::MIN, width: 1280, height: 800, maximized: false }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    // Appearance
    pub theme: Theme,
    pub accent: [u8; 3],
    pub background: [u8; 3],
    pub ui_scale: f32,
    pub checkerboard: bool,
    // Viewing
    pub startup_mode: StartupMode,
    pub last_mode: ViewMode,
    pub hide_cursor: bool,
    /// Esc closes the viewer when there is no fullscreen / Pure mode to leave.
    pub esc_closes: bool,
    pub cursor_hide_secs: f32,
    pub auto_hide_controls: bool,
    pub controls_hide_secs: f32,
    pub reveal_on_move_in_pure: bool,
    pub interpolation: Interpolation,
    pub fullscreen_behavior: FullscreenBehavior,
    pub double_click: DoubleClick,
    pub enlarge_small_images: bool,
    pub pure_fit_window: bool,
    pub loop_navigation: bool,
    pub sort_order: SortOrder,
    pub show_thumbnails: bool,
    /// Check GitHub for a newer release shortly after startup.
    pub check_updates: bool,
    /// Rounded window corners in Pure Image Mode (Windows 11).
    pub pure_rounded_corners: bool,
    pub wheel_zoom_speed: f32,
    // Performance
    pub ram_cache_mb: u32,
    pub vram_cache_mb: u32,
    pub preload: bool,
    pub preload_count: u32,
    pub backend: Backend,
    pub vsync: bool,
    // Keyboard (action name -> binding strings). Empty = defaults.
    pub keybindings: BTreeMap<String, Vec<String>>,
    // State
    pub window: WindowGeometry,
    pub recent: Vec<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            accent: [94, 160, 255],
            background: [14, 14, 16],
            ui_scale: 1.0,
            checkerboard: true,
            startup_mode: StartupMode::Remember,
            last_mode: ViewMode::Normal,
            hide_cursor: true,
            esc_closes: true,
            cursor_hide_secs: 2.0,
            auto_hide_controls: true,
            controls_hide_secs: 1.5,
            reveal_on_move_in_pure: false,
            interpolation: Interpolation::Smooth,
            fullscreen_behavior: FullscreenBehavior::KeepMode,
            double_click: DoubleClick::Fullscreen,
            enlarge_small_images: false,
            pure_fit_window: true,
            loop_navigation: true,
            sort_order: SortOrder::Name,
            show_thumbnails: false,
            check_updates: true,
            pure_rounded_corners: true,
            wheel_zoom_speed: 1.0,
            ram_cache_mb: 512,
            vram_cache_mb: 512,
            preload: true,
            preload_count: 2,
            backend: Backend::Auto,
            vsync: true,
            keybindings: BTreeMap::new(),
            window: WindowGeometry::default(),
            recent: Vec::new(),
        }
    }
}

const MAX_RECENT: usize = 12;

impl Settings {
    pub fn config_path() -> Option<PathBuf> {
        directories::ProjectDirs::from("app", "Luma", "Luma").map(|d| d.config_dir().join("settings.toml"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::config_path() else { return Self::default() };
        match std::fs::read_to_string(&path) {
            Ok(text) => match toml::from_str::<Settings>(&text) {
                Ok(s) => s.sanitized(),
                Err(e) => {
                    tracing::warn!("settings file is invalid ({e}); using defaults");
                    Self::default()
                }
            },
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) {
        let Some(path) = Self::config_path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match toml::to_string_pretty(self) {
            Ok(text) => {
                // Write atomically so a crash never leaves a truncated file.
                let tmp = path.with_extension("toml.tmp");
                if std::fs::write(&tmp, text).is_ok() {
                    if std::fs::rename(&tmp, &path).is_err() {
                        let _ = std::fs::remove_file(&path);
                        let _ = std::fs::rename(&tmp, &path);
                    }
                }
            }
            Err(e) => tracing::warn!("could not serialize settings: {e}"),
        }
    }

    /// Clamp values read from disk to sane ranges.
    pub fn sanitized(mut self) -> Self {
        self.ui_scale = self.ui_scale.clamp(0.75, 2.0);
        self.cursor_hide_secs = self.cursor_hide_secs.clamp(0.5, 30.0);
        self.controls_hide_secs = self.controls_hide_secs.clamp(0.5, 30.0);
        self.wheel_zoom_speed = self.wheel_zoom_speed.clamp(0.25, 4.0);
        self.ram_cache_mb = self.ram_cache_mb.clamp(64, 16384);
        self.vram_cache_mb = self.vram_cache_mb.clamp(64, 16384);
        self.preload_count = self.preload_count.clamp(0, 6);
        self.recent.truncate(MAX_RECENT);
        self
    }

    pub fn push_recent(&mut self, path: PathBuf) {
        self.recent.retain(|p| p != &path);
        self.recent.insert(0, path);
        self.recent.truncate(MAX_RECENT);
    }

    pub fn startup_view_mode(&self) -> ViewMode {
        match self.startup_mode {
            StartupMode::Remember => self.last_mode,
            StartupMode::Normal => ViewMode::Normal,
            StartupMode::Clean => ViewMode::Clean,
            StartupMode::Pure => ViewMode::Pure,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let mut s = Settings::default();
        s.theme = Theme::Light;
        s.keybindings.insert("NextImage".into(), vec!["D".into()]);
        let text = toml::to_string_pretty(&s).unwrap();
        let back: Settings = toml::from_str(&text).unwrap();
        assert_eq!(s, back);
    }

    #[test]
    fn partial_file_uses_defaults() {
        let s: Settings = toml::from_str("theme = \"Light\"\n").unwrap();
        assert_eq!(s.theme, Theme::Light);
        assert_eq!(s.ram_cache_mb, 512);
    }

    #[test]
    fn recent_is_deduplicated_and_capped() {
        let mut s = Settings::default();
        for i in 0..30 {
            s.push_recent(PathBuf::from(format!("/x/{i}.png")));
        }
        s.push_recent(PathBuf::from("/x/5.png"));
        assert_eq!(s.recent.len(), MAX_RECENT);
        assert_eq!(s.recent[0], PathBuf::from("/x/5.png"));
        assert_eq!(s.recent.iter().filter(|p| **p == PathBuf::from("/x/5.png")).count(), 1);
    }
}
