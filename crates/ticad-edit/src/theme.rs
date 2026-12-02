//! Application chrome theme preference (REQ_UI_091, ARCH_UI_011).

use std::sync::{Arc, Mutex};

/// User-selected application theme preference.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemePreference {
    /// Follow the desktop's light or dark preference (XDG settings portal).
    #[default]
    System,
    Light,
    Dark,
}

impl ThemePreference {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "system" => Some(Self::System),
            "light" => Some(Self::Light),
            "dark" => Some(Self::Dark),
            _ => None,
        }
    }
}

/// Shared, switchable handle: the registry and the UI see the same theme preference.
#[derive(Clone, Debug, Default)]
pub struct ThemeHandle(Arc<Mutex<ThemePreference>>);

impl ThemeHandle {
    pub fn get(&self) -> ThemePreference {
        *self.0.lock().unwrap()
    }

    pub fn set(&self, pref: ThemePreference) {
        *self.0.lock().unwrap() = pref;
    }
}
