//! Repeat-last-command state and `edit.repeat` command specification (REQ_UI_211, ARCH_UI_006, ARCH_UI_003).

use crate::{CommandSpec, Registry};
use std::sync::{Arc, Mutex};
use ticad_engine::command::Params;
use ticad_engine::Reply;

/// A repeatable registry command invocation with its canonical ID and bound parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordedCommand {
    pub id: String,
    pub params: Params,
}

/// Thread-safe storage for the most recent repeatable command invoked through a [`Registry`].
#[derive(Clone, Default)]
pub struct RepeatState {
    last: Arc<Mutex<Option<RecordedCommand>>>,
}

impl RepeatState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record `id` and `params` as the last repeatable command.
    pub fn record(&self, id: &str, params: &Params) {
        if let Ok(mut guard) = self.last.lock() {
            *guard = Some(RecordedCommand {
                id: id.to_string(),
                params: params.clone(),
            });
        }
    }

    /// Return the last recorded command, if any.
    pub fn last(&self) -> Option<RecordedCommand> {
        self.last.lock().ok().and_then(|g| g.clone())
    }

    /// Clear any recorded command.
    pub fn clear(&self) {
        if let Ok(mut guard) = self.last.lock() {
            *guard = None;
        }
    }

    /// Restore a previously saved recorded command.
    pub fn restore(&self, saved: Option<RecordedCommand>) {
        if let Ok(mut guard) = self.last.lock() {
            *guard = saved;
        }
    }
}

/// Returns `true` if a command with canonical ID `id` should be remembered for `edit.repeat`.
///
/// View, selection, history, board-open/new, `samples.open`, and `edit.repeat` itself are excluded.
pub fn is_repeatable(id: &str) -> bool {
    id != "edit.repeat"
        && id != "edit.undo"
        && id != "edit.redo"
        && id != "board.open"
        && id != "samples.open"
        && id != "project.open_file"
        && id != "project.open_recent"
        && id != "project.unarchive"
        && id != "board.new"
        && id != "project.new"
        && id != "import.board"
        && !id.starts_with("checkpoint.")
        && !id.starts_with("history.")
        && !id.starts_with("view.")
        && !id.starts_with("select.")
        && !id.starts_with("selection.")
}

/// Register the `edit.repeat` command in `r`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("edit.repeat", "Repeat Last Command");
    s.description = "Invoke the last repeatable command again with its previous parameters.".into();
    s.keywords = vec!["repeat".into(), "again".into(), "last".into()];
    s.menu = Some("Edit/Repeat".into());
    s.aliases = vec!["repeat".into()];
    s.bindings = vec!["Ctrl+.".into()];
    s.tl_short = Some("repeat".into());
    s.example = Some("edit.repeat".into());
    r.register(
        s,
        Box::new(|_, _| Reply::error("edit.repeat: must be invoked through the registry")),
    )
}
