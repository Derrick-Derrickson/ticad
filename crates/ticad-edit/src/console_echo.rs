//! Registry command echo log and preferences for the Console panel
//! (T2.122, REQ_UI_200, ARCH_UI_014, UIG-066, UIG-139).

use crate::prefs::{PrefValue, Schema as PrefSchema, SettingDef};
use std::sync::{Arc, Mutex};

/// Preference path for echoing short `tl` command names instead of long IDs (UIG-139).
pub const PREF_CONSOLE_SHORT_NAMES: &str = "display.console_short_names";

/// Register console preferences (`display.console_short_names`) in `Schema`.
pub fn register_console_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_CONSOLE_SHORT_NAMES).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_CONSOLE_SHORT_NAMES,
            "Display",
            "Short command names in Console",
            "Echo short tl command aliases (for example 'mv' instead of 'place.move') in the Console panel.",
            PrefValue::Bool(false),
        ));
    }
}

/// One executed command recorded by [`crate::registry::Registry::invoke`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleEchoEntry {
    /// Monotonic 1-based sequence number.
    pub seq: u64,
    /// Canonical command ID (or raw ID if unknown).
    pub command_id: String,
    /// Canonical `tl` line using the long command ID.
    pub long_line: String,
    /// Equivalent `tl` line using `tl_short`, if the command declares one.
    pub short_line: Option<String>,
    /// Whether the command is declared `read_only` (view-only).
    pub read_only: bool,
    /// Reply message text returned by the command, if any.
    pub reply_text: String,
    /// Optional warning text from `Reply::warning`.
    pub warning: Option<String>,
    /// Whether the command failed or returned an error.
    pub is_error: bool,
}

impl ConsoleEchoEntry {
    /// The `tl` command line to display for this entry given `use_short`.
    pub fn display_line(&self, use_short: bool) -> &str {
        if use_short {
            self.short_line.as_deref().unwrap_or(&self.long_line)
        } else {
            &self.long_line
        }
    }
}

#[derive(Debug, Default)]
struct ConsoleEchoState {
    next_seq: u64,
    version: u64,
    entries: Vec<ConsoleEchoEntry>,
}

/// Thread-safe handle to the registry's command echo log.
#[derive(Clone, Debug, Default)]
pub struct ConsoleEchoHandle(Arc<Mutex<ConsoleEchoState>>);

/// Input payload for [`ConsoleEchoHandle::record`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleEchoRecord {
    pub command_id: String,
    pub long_line: String,
    pub short_line: Option<String>,
    pub read_only: bool,
    pub reply_text: String,
    pub warning: Option<String>,
    pub is_error: bool,
}

impl ConsoleEchoHandle {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record an executed command and its reply.
    pub fn record(&self, rec: ConsoleEchoRecord) {
        let mut g = self.0.lock().unwrap();
        g.next_seq += 1;
        g.version += 1;
        let seq = g.next_seq;
        g.entries.push(ConsoleEchoEntry {
            seq,
            command_id: rec.command_id,
            long_line: rec.long_line,
            short_line: rec.short_line,
            read_only: rec.read_only,
            reply_text: rec.reply_text,
            warning: rec.warning,
            is_error: rec.is_error,
        });
    }

    /// Monotonic version counter incremented on every record or clear.
    pub fn version(&self) -> u64 {
        self.0.lock().unwrap().version
    }

    /// Total number of recorded entries (including view-only entries).
    pub fn len(&self) -> usize {
        self.0.lock().unwrap().entries.len()
    }

    /// Whether the log has no recorded entries.
    pub fn is_empty(&self) -> bool {
        self.0.lock().unwrap().entries.is_empty()
    }

    /// Snapshot all recorded entries in chronological order.
    pub fn entries(&self) -> Vec<ConsoleEchoEntry> {
        self.0.lock().unwrap().entries.clone()
    }

    /// Clear all recorded entries.
    pub fn clear(&self) {
        let mut g = self.0.lock().unwrap();
        if !g.entries.is_empty() {
            g.entries.clear();
            g.version += 1;
        }
    }

    /// Format the log as a replayable `tl` script with reply messages as `#` comments.
    pub fn format_log_text(&self, use_short: bool, hide_view_only: bool) -> String {
        let g = self.0.lock().unwrap();
        let mut out = String::new();
        for entry in &g.entries {
            if hide_view_only && entry.read_only {
                continue;
            }
            out.push_str(entry.display_line(use_short));
            out.push('\n');
            if !entry.reply_text.is_empty() {
                for line in entry.reply_text.lines() {
                    if entry.is_error {
                        out.push_str("# error: ");
                    } else {
                        out.push_str("# ");
                    }
                    out.push_str(line);
                    out.push('\n');
                }
            }
            if let Some(w) = &entry.warning {
                for line in w.lines() {
                    out.push_str("# warning: ");
                    out.push_str(line);
                    out.push('\n');
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_filter_and_short_names() {
        let log = ConsoleEchoHandle::new();
        assert_eq!(log.version(), 0);
        assert!(log.is_empty());

        log.record(ConsoleEchoRecord {
            command_id: "view.zoom_in".into(),
            long_line: "view.zoom_in".into(),
            short_line: None,
            read_only: true,
            reply_text: "zoomed in".into(),
            warning: None,
            is_error: false,
        });
        log.record(ConsoleEchoRecord {
            command_id: "place.move".into(),
            long_line: "place.move U3 130 60".into(),
            short_line: Some("mv U3 130 60".into()),
            read_only: false,
            reply_text: "moved U3".into(),
            warning: Some("snapped".into()),
            is_error: false,
        });
        assert_eq!(log.len(), 2);
        assert_eq!(log.version(), 2);

        let full = log.format_log_text(false, false);
        assert!(full.contains("view.zoom_in\n# zoomed in\n"));
        assert!(full.contains("place.move U3 130 60\n# moved U3\n# warning: snapped\n"));

        let filtered = log.format_log_text(true, true);
        assert!(!filtered.contains("view.zoom_in"));
        assert!(filtered.contains("mv U3 130 60\n"));

        // Filtering does not drop entries from the underlying log.
        assert_eq!(log.len(), 2);

        log.clear();
        assert!(log.is_empty());
        assert_eq!(log.version(), 3);
    }
}
