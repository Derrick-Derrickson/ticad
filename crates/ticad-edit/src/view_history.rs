//! Bounded view extent history (`view.back`, `view.forward`) and named views
//! (`view.save`, `view.restore`, `view.delete`) (REQ_UI_026, REQ_UI_038, ARCH_UI_005).
//!
//! All operations act on editor/view state only and never reach the commit thread.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::view::ViewState;
use crate::view_zoom::ViewHandle;
use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};
use ticad_engine::{Engine, Reply};

/// Default maximum number of entries retained in [`ViewHistory`].
pub const DEFAULT_MAX_HISTORY: usize = 64;

/// Default idle duration after which a continuous pan or wheel zoom settles into one entry.
pub const DEFAULT_SETTLE_DELAY: Duration = Duration::from_millis(300);

#[derive(Clone, Debug)]
struct PendingView {
    state: ViewState,
    last_updated: Instant,
}

/// Bounded navigation history of settled [`ViewState`] extents.
///
/// Continuous gestures (mouse-wheel zoom, drag pan) update a pending pose via
/// [`ViewHistory::record_continuous`] and commit a single entry when settled.
#[derive(Clone, Debug)]
pub struct ViewHistory {
    entries: VecDeque<ViewState>,
    cursor: usize,
    max_entries: usize,
    settle_delay: Duration,
    pending: Option<PendingView>,
}

impl Default for ViewHistory {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_HISTORY)
    }
}

impl ViewHistory {
    /// Create a bounded view history holding at most `max_entries` (clamped to at least 1).
    pub fn new(max_entries: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            cursor: 0,
            max_entries: max_entries.max(1),
            settle_delay: DEFAULT_SETTLE_DELAY,
            pending: None,
        }
    }

    /// Override the idle settle delay for continuous gestures.
    pub fn with_settle_delay(mut self, delay: Duration) -> Self {
        self.settle_delay = delay;
        self
    }

    /// Seed the initial view state if the history is currently empty.
    pub fn seed(&mut self, state: ViewState) {
        if self.entries.is_empty() {
            self.entries.push_back(state);
            self.cursor = 0;
        }
    }

    /// Ensure `state` is recorded at the current cursor when no continuous gesture is pending.
    ///
    /// Seeds an empty history, or pushes `state` when `set_state` moved the view away from the
    /// last committed entry so `back()` can return to it.
    pub fn ensure_current(&mut self, state: ViewState) {
        if self.pending.is_some() {
            return;
        }
        if self.entries.get(self.cursor) != Some(&state) {
            self.push_entry(state);
        }
    }

    /// Commit a settled view state, truncating any forward history after the current cursor
    /// and evicting the oldest entry if the capacity bound is exceeded.
    pub fn push_settled(&mut self, state: ViewState) {
        if let Some(pending) = self.pending.take() {
            self.push_entry(pending.state);
        }
        self.push_entry(state);
    }

    /// Record an in-flight continuous pan or zoom update without creating a history entry yet.
    pub fn record_continuous(&mut self, state: ViewState, now: Instant) {
        self.pending = Some(PendingView {
            state,
            last_updated: now,
        });
    }

    /// Commit any pending continuous gesture as a single history entry.
    /// Returns `true` if a pending gesture was settled.
    pub fn settle(&mut self) -> bool {
        let Some(pending) = self.pending.take() else {
            return false;
        };
        self.push_entry(pending.state);
        true
    }

    /// Commit a pending continuous gesture if `now` is at least `settle_delay` past the last
    /// update. Returns `true` if a pending gesture was settled.
    pub fn settle_if_idle(&mut self, now: Instant) -> bool {
        let is_idle = self
            .pending
            .as_ref()
            .is_some_and(|p| now.saturating_duration_since(p.last_updated) >= self.settle_delay);
        if is_idle {
            self.settle()
        } else {
            false
        }
    }

    /// Whether stepping back in view history is possible.
    pub fn can_back(&self) -> bool {
        if self.entries.is_empty() {
            return false;
        }
        if self.cursor > 0 {
            return true;
        }
        self.pending
            .as_ref()
            .is_some_and(|p| p.state != self.entries[self.cursor])
    }

    /// Whether stepping forward in view history is possible.
    pub fn can_forward(&self) -> bool {
        !self.entries.is_empty() && self.cursor + 1 < self.entries.len()
    }

    /// Step back to the previous view extent, settling any pending continuous gesture first.
    pub fn back(&mut self) -> Result<ViewState, String> {
        self.settle();
        if self.entries.is_empty() || self.cursor == 0 {
            return Err("no previous view".into());
        }
        self.cursor -= 1;
        Ok(self.entries[self.cursor].clone())
    }

    /// Step forward to the next view extent, settling any pending continuous gesture first.
    pub fn forward(&mut self) -> Result<ViewState, String> {
        self.settle();
        if self.entries.is_empty() || self.cursor + 1 >= self.entries.len() {
            return Err("no next view".into());
        }
        self.cursor += 1;
        Ok(self.entries[self.cursor].clone())
    }

    /// Number of committed entries currently in the history.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the history has no committed entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Clear all history entries and any pending gesture.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.cursor = 0;
        self.pending = None;
    }

    fn push_entry(&mut self, state: ViewState) {
        if !self.entries.is_empty() {
            self.entries.truncate(self.cursor + 1);
            if self.entries.get(self.cursor) == Some(&state) {
                return;
            }
        }
        self.entries.push_back(state);
        while self.entries.len() > self.max_entries {
            self.entries.pop_front();
        }
        self.cursor = self.entries.len() - 1;
    }
}

fn validate_view_name(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("view name must not be empty".into());
    }
    Ok(trimmed)
}

/// Named view locations and zoom levels stored with the board's view state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NamedViews {
    views: BTreeMap<String, ViewState>,
}

impl NamedViews {
    pub fn new() -> Self {
        Self::default()
    }

    /// Save (or overwrite) a named view under `name`.
    pub fn save(&mut self, name: &str, view: ViewState) -> Result<(), String> {
        let name = validate_view_name(name)?;
        self.views.insert(name.to_owned(), view);
        Ok(())
    }

    /// Look up a saved view by `name`.
    pub fn get(&self, name: &str) -> Option<&ViewState> {
        let name = name.trim();
        self.views.get(name)
    }

    /// Retrieve a cloned [`ViewState`] for `name`, returning an error if not found.
    pub fn restore(&self, name: &str) -> Result<ViewState, String> {
        let name = validate_view_name(name)?;
        self.views
            .get(name)
            .cloned()
            .ok_or_else(|| format!("unknown named view '{name}'"))
    }

    /// Remove and return a saved view by `name`, returning an error if not found.
    pub fn delete(&mut self, name: &str) -> Result<ViewState, String> {
        let name = validate_view_name(name)?;
        self.views
            .remove(name)
            .ok_or_else(|| format!("unknown named view '{name}'"))
    }

    /// Sorted names of all saved views.
    pub fn names(&self) -> Vec<&str> {
        self.views.keys().map(String::as_str).collect()
    }

    /// Number of saved named views.
    pub fn len(&self) -> usize {
        self.views.len()
    }

    /// Whether there are no saved named views.
    pub fn is_empty(&self) -> bool {
        self.views.is_empty()
    }

    /// Remove all saved named views.
    pub fn clear(&mut self) {
        self.views.clear();
    }
}

impl ViewHandle {
    /// Replace the active [`ViewState`] as a settled history entry and return the new revision.
    pub fn record_settled(&self, state: ViewState) -> u64 {
        let mut guard = self.0.lock().unwrap();
        if state != guard.state {
            let prev = guard.state.clone();
            guard.history.ensure_current(prev);
            guard.history.push_settled(state.clone());
            guard.state = state;
            guard.rev = guard.rev.saturating_add(1);
        }
        guard.rev
    }

    /// Update the active [`ViewState`] during a continuous pan or zoom gesture without creating
    /// a history entry until [`ViewHandle::settle_history`] or [`ViewHandle::settle_history_if_idle`]
    /// is called.
    pub fn record_continuous(&self, state: ViewState, now: Instant) -> u64 {
        let mut guard = self.0.lock().unwrap();
        let prev = guard.state.clone();
        guard.history.ensure_current(prev);
        guard.history.record_continuous(state.clone(), now);
        if guard.state != state {
            guard.state = state;
            guard.rev = guard.rev.saturating_add(1);
        }
        guard.rev
    }

    /// Commit any pending continuous pan/zoom gesture as a single history entry.
    pub fn settle_history(&self) -> bool {
        self.0.lock().unwrap().history.settle()
    }

    /// Commit a pending continuous pan/zoom gesture if the settle delay has elapsed by `now`.
    pub fn settle_history_if_idle(&self, now: Instant) -> bool {
        self.0.lock().unwrap().history.settle_if_idle(now)
    }

    /// Step back in view history, updating the active [`ViewState`].
    pub fn back(&self) -> Result<ViewState, String> {
        let mut guard = self.0.lock().unwrap();
        let prev = guard.history.back()?;
        if guard.state != prev {
            guard.state = prev.clone();
            guard.rev = guard.rev.saturating_add(1);
        }
        Ok(prev)
    }

    /// Step forward in view history, updating the active [`ViewState`].
    pub fn forward(&self) -> Result<ViewState, String> {
        let mut guard = self.0.lock().unwrap();
        let next = guard.history.forward()?;
        if guard.state != next {
            guard.state = next.clone();
            guard.rev = guard.rev.saturating_add(1);
        }
        Ok(next)
    }

    /// Whether stepping back in view history is currently possible.
    pub fn can_back(&self) -> bool {
        self.0.lock().unwrap().history.can_back()
    }

    /// Whether stepping forward in view history is currently possible.
    pub fn can_forward(&self) -> bool {
        self.0.lock().unwrap().history.can_forward()
    }

    /// Number of committed entries in the view history.
    pub fn history_len(&self) -> usize {
        self.0.lock().unwrap().history.len()
    }

    /// Save the current view state under `name`.
    pub fn save_named_view(&self, name: &str) -> Result<(), String> {
        let mut guard = self.0.lock().unwrap();
        let current = guard.state.clone();
        guard.named_views.save(name, current)
    }

    /// Restore the named view `name`, updating the active [`ViewState`] and recording it in history.
    pub fn restore_named_view(&self, name: &str) -> Result<ViewState, String> {
        let mut guard = self.0.lock().unwrap();
        let target = guard.named_views.restore(name)?;
        if guard.state != target {
            let prev = guard.state.clone();
            guard.history.ensure_current(prev);
            guard.history.push_settled(target.clone());
            guard.state = target.clone();
            guard.rev = guard.rev.saturating_add(1);
        }
        Ok(target)
    }

    /// Delete the named view `name`.
    pub fn delete_named_view(&self, name: &str) -> Result<ViewState, String> {
        self.0.lock().unwrap().named_views.delete(name)
    }

    /// Look up a saved named view by `name`.
    pub fn named_view(&self, name: &str) -> Option<ViewState> {
        self.0.lock().unwrap().named_views.get(name).cloned()
    }

    /// Sorted list of all saved named view names.
    pub fn named_view_names(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap()
            .named_views
            .names()
            .into_iter()
            .map(str::to_owned)
            .collect()
    }
}

/// Register `view.back`, `view.forward`, `view.save`, `view.restore`, and `view.delete`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let view_back = r.view();
    let view_forward = r.view();
    let view_save = r.view();
    let view_restore = r.view();
    let view_delete = r.view();

    let mut back_cmd = CommandSpec::new("view.back", "Previous view");
    back_cmd.description = "Step back to the previous view extent in history.".into();
    back_cmd.keywords = vec!["view".into(), "back".into(), "previous".into(), "history".into()];
    back_cmd.menu = Some("View/History/Back".into());
    back_cmd.example = Some("view.back".into());
    back_cmd.read_only = true;
    r.register(
        back_cmd,
        Box::new(move |_: &mut Engine, _| match view_back.back() {
            Ok(_) => Reply::text("view back"),
            Err(err) => Reply::error(format!("view.back: {err}")),
        }),
    )?;

    let mut forward_cmd = CommandSpec::new("view.forward", "Next view");
    forward_cmd.description = "Step forward to the next view extent in history.".into();
    forward_cmd.keywords = vec!["view".into(), "forward".into(), "next".into(), "history".into()];
    forward_cmd.menu = Some("View/History/Forward".into());
    forward_cmd.example = Some("view.forward".into());
    forward_cmd.read_only = true;
    r.register(
        forward_cmd,
        Box::new(move |_: &mut Engine, _| match view_forward.forward() {
            Ok(_) => Reply::text("view forward"),
            Err(err) => Reply::error(format!("view.forward: {err}")),
        }),
    )?;

    let mut save_cmd = CommandSpec::new("view.save", "Save named view");
    save_cmd.description = "Save the current view location and zoom level under a name.".into();
    save_cmd.keywords = vec![
        "view".into(),
        "save".into(),
        "bookmark".into(),
        "viewport".into(),
        "named".into(),
    ];
    save_cmd.menu = Some("View/Named Views/Save…".into());
    save_cmd.example = Some("view.save u1_pin1".into());
    save_cmd.read_only = true;
    let mut save_name = ParamSpec::required("name", ParamType::Text);
    save_name.doc = "Name for the saved view.".into();
    save_cmd.params = vec![save_name];
    r.register(
        save_cmd,
        Box::new(move |_: &mut Engine, p| {
            let name = p.str("name").unwrap_or_default();
            match view_save.save_named_view(name) {
                Ok(()) => Reply::text(format!("saved view '{}'", name.trim())),
                Err(err) => Reply::error(format!("view.save: {err}")),
            }
        }),
    )?;

    let mut restore_cmd = CommandSpec::new("view.restore", "Restore named view");
    restore_cmd.description = "Restore a previously saved named view location and zoom level.".into();
    restore_cmd.keywords = vec![
        "view".into(),
        "restore".into(),
        "bookmark".into(),
        "viewport".into(),
        "named".into(),
    ];
    restore_cmd.menu = Some("View/Named Views/Restore…".into());
    restore_cmd.example = Some("view.restore u1_pin1".into());
    restore_cmd.read_only = true;
    let mut restore_name = ParamSpec::required("name", ParamType::Text);
    restore_name.doc = "Name of the saved view to restore.".into();
    restore_cmd.params = vec![restore_name];
    r.register(
        restore_cmd,
        Box::new(move |_: &mut Engine, p| {
            let name = p.str("name").unwrap_or_default();
            match view_restore.restore_named_view(name) {
                Ok(_) => Reply::text(format!("restored view '{}'", name.trim())),
                Err(err) => Reply::error(format!("view.restore: {err}")),
            }
        }),
    )?;

    let mut delete_cmd = CommandSpec::new("view.delete", "Delete named view");
    delete_cmd.description = "Delete a previously saved named view.".into();
    delete_cmd.keywords = vec![
        "view".into(),
        "delete".into(),
        "remove".into(),
        "bookmark".into(),
        "named".into(),
    ];
    delete_cmd.menu = Some("View/Named Views/Delete…".into());
    delete_cmd.example = Some("view.delete u1_pin1".into());
    delete_cmd.read_only = true;
    let mut delete_name = ParamSpec::required("name", ParamType::Text);
    delete_name.doc = "Name of the saved view to delete.".into();
    delete_cmd.params = vec![delete_name];
    r.register(
        delete_cmd,
        Box::new(move |_: &mut Engine, p| {
            let name = p.str("name").unwrap_or_default();
            match view_delete.delete_named_view(name) {
                Ok(_) => Reply::text(format!("deleted view '{}'", name.trim())),
                Err(err) => Reply::error(format!("view.delete: {err}")),
            }
        }),
    )?;

    Ok(())
}
