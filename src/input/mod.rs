//! Keyboard actions, customizable key bindings and event pre-processing.
//!
//! Key events are intercepted *before* egui sees them so shortcuts such as Space or Tab
//! never activate focused widgets, and so Pure Image Mode works with zero UI present.

use crate::settings::Settings;
use egui::{Event, Key, Modifiers};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Action {
    TogglePure,
    ToggleFullscreen,
    Escape,
    Prev,
    Next,
    First,
    Last,
    ZoomIn,
    ZoomOut,
    FitWindow,
    FitWidth,
    FitHeight,
    ActualSize,
    ToggleInterface,
    RotateCw,
    RotateCcw,
    FlipH,
    FlipV,
    Open,
    OpenFolder,
    Settings,
    ToggleThumbnails,
    Refresh,
    Delete,
    PinOnTop,
    FitWindowToImage,
    Quit,
}

impl Action {
    pub const ALL: &'static [Action] = &[
        Action::TogglePure,
        Action::ToggleFullscreen,
        Action::Escape,
        Action::Prev,
        Action::Next,
        Action::First,
        Action::Last,
        Action::ZoomIn,
        Action::ZoomOut,
        Action::FitWindow,
        Action::FitWidth,
        Action::FitHeight,
        Action::ActualSize,
        Action::ToggleInterface,
        Action::RotateCw,
        Action::RotateCcw,
        Action::FlipH,
        Action::FlipV,
        Action::Open,
        Action::OpenFolder,
        Action::Settings,
        Action::ToggleThumbnails,
        Action::Refresh,
        Action::Delete,
        Action::PinOnTop,
        Action::FitWindowToImage,
        Action::Quit,
    ];

    /// Stable identifier used in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            Action::TogglePure => "TogglePure",
            Action::ToggleFullscreen => "ToggleFullscreen",
            Action::Escape => "Escape",
            Action::Prev => "Prev",
            Action::Next => "Next",
            Action::First => "First",
            Action::Last => "Last",
            Action::ZoomIn => "ZoomIn",
            Action::ZoomOut => "ZoomOut",
            Action::FitWindow => "FitWindow",
            Action::FitWidth => "FitWidth",
            Action::FitHeight => "FitHeight",
            Action::ActualSize => "ActualSize",
            Action::ToggleInterface => "ToggleInterface",
            Action::RotateCw => "RotateCw",
            Action::RotateCcw => "RotateCcw",
            Action::FlipH => "FlipH",
            Action::FlipV => "FlipV",
            Action::Open => "Open",
            Action::OpenFolder => "OpenFolder",
            Action::Settings => "Settings",
            Action::ToggleThumbnails => "ToggleThumbnails",
            Action::Refresh => "Refresh",
            Action::Delete => "Delete",
            Action::PinOnTop => "PinOnTop",
            Action::FitWindowToImage => "FitWindowToImage",
            Action::Quit => "Quit",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Action::TogglePure => "Pure Image Mode",
            Action::ToggleFullscreen => "Fullscreen",
            Action::Escape => "Exit Pure / fullscreen / close",
            Action::Prev => "Previous image",
            Action::Next => "Next image",
            Action::First => "First image",
            Action::Last => "Last image",
            Action::ZoomIn => "Zoom in",
            Action::ZoomOut => "Zoom out",
            Action::FitWindow => "Fit to window",
            Action::FitWidth => "Fit to width",
            Action::FitHeight => "Fit to height",
            Action::ActualSize => "Actual size (100%)",
            Action::ToggleInterface => "Toggle interface",
            Action::RotateCw => "Rotate clockwise",
            Action::RotateCcw => "Rotate counter-clockwise",
            Action::FlipH => "Flip horizontally",
            Action::FlipV => "Flip vertically",
            Action::Open => "Open image…",
            Action::OpenFolder => "Open folder…",
            Action::Settings => "Settings",
            Action::ToggleThumbnails => "Thumbnail browser",
            Action::Refresh => "Reload folder",
            Action::Delete => "Delete image (Recycle Bin)",
            Action::PinOnTop => "Pin on top of other windows",
            Action::FitWindowToImage => "Fit window to image",
            Action::Quit => "Quit",
        }
    }

    pub fn defaults(self) -> &'static [&'static str] {
        match self {
            Action::TogglePure => &["Tab"],
            Action::ToggleFullscreen => &["F11"],
            Action::Escape => &["Escape"],
            Action::Prev => &["Left", "PageUp"],
            Action::Next => &["Right", "PageDown"],
            Action::First => &["Home"],
            Action::Last => &["End"],
            Action::ZoomIn => &["Plus", "Equals"],
            Action::ZoomOut => &["Minus"],
            Action::FitWindow => &["0"],
            Action::FitWidth => &["W"],
            Action::FitHeight => &["H"],
            Action::ActualSize => &["1"],
            Action::ToggleInterface => &["Space"],
            Action::RotateCw => &["R"],
            Action::RotateCcw => &["Shift+R"],
            Action::FlipH => &["F"],
            Action::FlipV => &["Shift+F"],
            Action::Open => &["Ctrl+O"],
            Action::OpenFolder => &["Ctrl+Shift+O"],
            Action::Settings => &["Ctrl+Comma"],
            Action::ToggleThumbnails => &["T"],
            Action::Refresh => &["F5"],
            Action::Delete => &["Delete"],
            Action::PinOnTop => &["P"],
            Action::FitWindowToImage => &["Ctrl+0"],
            Action::Quit => &["Ctrl+Q", "Ctrl+W"],
        }
    }

    /// Whether holding the key should repeat the action.
    fn repeats(self) -> bool {
        matches!(self, Action::Prev | Action::Next | Action::ZoomIn | Action::ZoomOut)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Binding {
    pub key: Key,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Binding {
    pub fn parse(s: &str) -> Option<Binding> {
        let mut ctrl = false;
        let mut shift = false;
        let mut alt = false;
        let mut key = None;
        for part in s.split('+').map(str::trim) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" | "cmd" | "command" => ctrl = true,
                "shift" => shift = true,
                "alt" | "option" => alt = true,
                _ => key = Key::from_name(part),
            }
        }
        // A literal "+" key: "Ctrl++" splits into empty parts.
        key.map(|key| Binding { key, ctrl, shift, alt })
    }

    pub fn from_event(key: Key, m: &Modifiers) -> Binding {
        Binding { key, ctrl: m.ctrl || m.command, shift: m.shift, alt: m.alt }
    }

    pub fn display(&self) -> String {
        let mut s = String::new();
        if self.ctrl {
            s.push_str("Ctrl+");
        }
        if self.alt {
            s.push_str("Alt+");
        }
        if self.shift {
            s.push_str("Shift+");
        }
        s.push_str(self.key.name());
        s
    }

    fn matches(&self, key: Key, m: &Modifiers) -> bool {
        self.key == key && self.ctrl == (m.ctrl || m.command) && self.alt == m.alt && self.shift == m.shift
    }
}

pub struct Keymap {
    map: HashMap<Action, Vec<Binding>>,
}

impl Keymap {
    pub fn from_settings(settings: &Settings) -> Keymap {
        let mut map = HashMap::new();
        for &a in Action::ALL {
            let strings: Vec<String> = match settings.keybindings.get(a.id()) {
                Some(custom) => custom.clone(),
                None => a.defaults().iter().map(|s| s.to_string()).collect(),
            };
            let bindings: Vec<Binding> = strings.iter().filter_map(|s| Binding::parse(s)).collect();
            map.insert(a, bindings);
        }
        Keymap { map }
    }

    pub fn bindings(&self, a: Action) -> &[Binding] {
        self.map.get(&a).map(|v| v.as_slice()).unwrap_or(&[])
    }

    /// Short text for tooltips: the first binding.
    pub fn hint(&self, a: Action) -> String {
        self.bindings(a).first().map(|b| b.display()).unwrap_or_default()
    }

    pub fn lookup(&self, key: Key, m: &Modifiers) -> Option<Action> {
        Action::ALL
            .iter()
            .copied()
            .find(|a| self.bindings(*a).iter().any(|b| b.matches(key, m)))
    }
}

pub enum Capture {
    Idle,
    Waiting,
    Got(Binding),
    Cancelled,
}

pub struct Input {
    pub keymap: Keymap,
    capture: Capture,
}

impl Input {
    pub fn new(settings: &Settings) -> Self {
        Self { keymap: Keymap::from_settings(settings), capture: Capture::Idle }
    }

    pub fn rebuild(&mut self, settings: &Settings) {
        self.keymap = Keymap::from_settings(settings);
    }

    pub fn start_capture(&mut self) {
        self.capture = Capture::Waiting;
    }

    pub fn is_capturing(&self) -> bool {
        matches!(self.capture, Capture::Waiting)
    }

    pub fn take_capture(&mut self) -> Capture {
        match self.capture {
            Capture::Got(_) | Capture::Cancelled => std::mem::replace(&mut self.capture, Capture::Idle),
            _ => Capture::Idle,
        }
    }

    /// Remove shortcut key events from `events` and return the actions they trigger.
    /// `text_focus` is true while a text field owns the keyboard.
    pub fn process(&mut self, events: &mut Vec<Event>, text_focus: bool) -> Vec<Action> {
        let mut actions = Vec::new();
        events.retain(|ev| {
            let Event::Key { key, pressed, repeat, modifiers, .. } = ev else { return true };
            if !*pressed {
                return true;
            }
            if matches!(self.capture, Capture::Waiting) {
                if *key == Key::Escape {
                    self.capture = Capture::Cancelled;
                } else if !is_modifier_only(*key) {
                    self.capture = Capture::Got(Binding::from_event(*key, modifiers));
                }
                return false;
            }
            if text_focus {
                return true;
            }
            match self.keymap.lookup(*key, modifiers) {
                Some(action) => {
                    if !*repeat || action.repeats() {
                        actions.push(action);
                    }
                    false
                }
                None => true,
            }
        });
        actions
    }
}

fn is_modifier_only(_key: Key) -> bool {
    // egui reports modifiers separately from keys, so a Key event is never modifier-only.
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_bindings_all_parse() {
        for &a in Action::ALL {
            for s in a.defaults() {
                assert!(Binding::parse(s).is_some(), "{} / {s}", a.id());
            }
        }
    }

    #[test]
    fn display_roundtrip() {
        for &a in Action::ALL {
            for s in a.defaults() {
                let b = Binding::parse(s).unwrap();
                assert_eq!(Binding::parse(&b.display()), Some(b), "{s}");
            }
        }
    }

    #[test]
    fn no_duplicate_default_bindings() {
        let mut seen = std::collections::HashMap::new();
        for &a in Action::ALL {
            for s in a.defaults() {
                let b = Binding::parse(s).unwrap();
                if let Some(prev) = seen.insert(format!("{b:?}"), a.id()) {
                    panic!("{s} bound to both {prev} and {}", a.id());
                }
            }
        }
    }

    #[test]
    fn tab_toggles_pure() {
        let settings = Settings::default();
        let mut input = Input::new(&settings);
        let mut events = vec![Event::Key {
            key: Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }];
        let actions = input.process(&mut events, false);
        assert_eq!(actions, vec![Action::TogglePure]);
        assert!(events.is_empty());
    }
}
