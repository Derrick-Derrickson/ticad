//! Application UI language preference (T2.016, groundwork for REQ_UI_260).

use std::sync::{Arc, Mutex};

/// Supported UI language codes.
pub const SUPPORTED_LANGUAGES: &[&str] = &["en", "qps"];

/// Parse and normalise a language code (`en` or `qps`).
pub fn parse_language(text: &str) -> Option<&'static str> {
    match text.trim().to_ascii_lowercase().as_str() {
        "en" | "en-us" | "en-gb" => Some("en"),
        "qps" | "qps-ploc" => Some("qps"),
        _ => None,
    }
}

/// Shared, switchable handle: the registry and the UI see the same language preference.
#[derive(Clone, Debug)]
pub struct LanguageHandle(Arc<Mutex<String>>);

impl Default for LanguageHandle {
    fn default() -> Self {
        Self(Arc::new(Mutex::new("en".to_owned())))
    }
}

impl LanguageHandle {
    pub fn get(&self) -> String {
        self.0.lock().unwrap().clone()
    }

    pub fn set(&self, lang: &str) {
        *self.0.lock().unwrap() = lang.to_owned();
    }
}
