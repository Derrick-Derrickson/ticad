//! Headless selection model over object UUIDs (ARCH_UI_008).
//!
//! Maintains a deterministically ordered set of unique object UUIDs with
//! `add`, `remove`, `toggle`, `replace`, change events, a filter hook, and
//! snapshot reconciliation so deleted objects leave the selection without
//! mutating the board.

use std::collections::HashSet;
use std::fmt;
use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_model::Board;

/// Emitted whenever the selected set changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectionChanged {
    /// UUIDs newly added to the selection, in selection order.
    pub added: Vec<String>,
    /// UUIDs removed from the selection, in their prior selection order.
    pub removed: Vec<String>,
    /// Monotonic selection revision after this change.
    pub revision: u64,
}

/// Predicate deciding whether a candidate object UUID may enter or remain in the selection.
pub type SelectionFilter = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// Observer invoked synchronously when the selection changes.
pub type SelectionListener = Arc<dyn Fn(&SelectionChanged) + Send + Sync>;

/// Deterministically ordered set of selected object UUIDs.
#[derive(Clone, Default)]
pub struct Selection {
    items: Vec<String>,
    revision: u64,
    events: Vec<SelectionChanged>,
    filter: Option<SelectionFilter>,
    listeners: Vec<SelectionListener>,
}

impl fmt::Debug for Selection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Selection")
            .field("items", &self.items)
            .field("revision", &self.revision)
            .finish()
    }
}

impl PartialEq for Selection {
    fn eq(&self, other: &Self) -> bool {
        self.items == other.items
    }
}

impl Eq for Selection {}

impl Selection {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn items(&self) -> &[String] {
        &self.items
    }

    pub fn iter(&self) -> std::slice::Iter<'_, String> {
        self.items.iter()
    }

    pub fn contains(&self, id: &str) -> bool {
        self.items.iter().any(|item| item == id)
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Drain all pending change events accumulated since the last drain.
    pub fn drain_events(&mut self) -> Vec<SelectionChanged> {
        std::mem::take(&mut self.events)
    }

    /// Register a listener called whenever the selection changes.
    pub fn on_change(&mut self, listener: impl Fn(&SelectionChanged) + Send + Sync + 'static) {
        self.listeners.push(Arc::new(listener));
    }

    /// Install a filter hook and prune any currently selected UUIDs that fail it.
    /// Returns `true` if any item was removed.
    pub fn set_filter(&mut self, filter: impl Fn(&str) -> bool + Send + Sync + 'static) -> bool {
        let hook: SelectionFilter = Arc::new(filter);
        self.filter = Some(hook);
        self.apply_filter()
    }

    /// Remove the active filter hook.
    pub fn clear_filter(&mut self) {
        self.filter = None;
    }

    /// Clone the active selection filter hook, if one is installed.
    pub fn filter_hook(&self) -> Option<SelectionFilter> {
        self.filter.clone()
    }

    /// Return `true` if `id` is allowed by the active selection filter hook.
    pub fn allows(&self, id: &str) -> bool {
        self.filter.as_ref().is_none_or(|f| f(id))
    }

    fn emit(&mut self, added: Vec<String>, removed: Vec<String>) {
        if added.is_empty() && removed.is_empty() {
            return;
        }
        self.revision += 1;
        let ev = SelectionChanged {
            added,
            removed,
            revision: self.revision,
        };
        for listener in &self.listeners {
            listener(&ev);
        }
        self.events.push(ev);
    }

    fn apply_filter(&mut self) -> bool {
        let Some(filter) = self.filter.clone() else {
            return false;
        };
        self.retain_with(|id| filter(id))
    }

    fn retain_with(&mut self, mut keep: impl FnMut(&str) -> bool) -> bool {
        let mut removed = Vec::new();
        self.items.retain(|id| {
            if keep(id) {
                true
            } else {
                removed.push(id.clone());
                false
            }
        });
        if removed.is_empty() {
            return false;
        }
        self.emit(Vec::new(), removed);
        true
    }

    /// Add `id` to the selection if not already present and allowed by the filter.
    /// Returns `true` if the selection changed.
    pub fn add(&mut self, id: String) -> bool {
        if self.contains(&id) || !self.allows(&id) {
            return false;
        }
        self.items.push(id.clone());
        self.emit(vec![id], Vec::new());
        true
    }

    /// Remove `id` from the selection, preserving the order of remaining items.
    /// Returns `true` if `id` was present.
    pub fn remove(&mut self, id: &str) -> bool {
        let Some(pos) = self.items.iter().position(|item| item == id) else {
            return false;
        };
        let removed = self.items.remove(pos);
        self.emit(Vec::new(), vec![removed]);
        true
    }

    /// Toggle `id`: remove if present, otherwise add (if allowed by the filter).
    /// Returns `true` if `id` is now selected.
    pub fn toggle(&mut self, id: String) -> bool {
        if self.remove(&id) {
            false
        } else {
            self.add(id)
        }
    }

    /// Clear all selected items. Returns `true` if the selection was non-empty.
    pub fn clear(&mut self) -> bool {
        if self.items.is_empty() {
            return false;
        }
        let removed = std::mem::take(&mut self.items);
        self.emit(Vec::new(), removed);
        true
    }

    /// Replace the selection with `items`, deduplicated and filtered while preserving
    /// first-seen order. Returns `true` if the selection changed.
    pub fn replace(&mut self, items: impl IntoIterator<Item = String>) -> bool {
        let mut seen = HashSet::new();
        let mut next = Vec::new();
        for id in items {
            if self.allows(&id) && seen.insert(id.clone()) {
                next.push(id);
            }
        }
        if next == self.items {
            return false;
        }
        let next_set: HashSet<&str> = next.iter().map(String::as_str).collect();
        let prev_set: HashSet<&str> = self.items.iter().map(String::as_str).collect();
        let removed: Vec<String> = self
            .items
            .iter()
            .filter(|id| !next_set.contains(id.as_str()))
            .cloned()
            .collect();
        let added: Vec<String> = next
            .iter()
            .filter(|id| !prev_set.contains(id.as_str()))
            .cloned()
            .collect();
        self.items = next;
        self.emit(added, removed);
        true
    }

    /// Keep only UUIDs that still exist in `snapshot.board` (or active DRC markers in `snapshot`),
    /// preserving deterministic order. Returns `true` if any deleted objects were removed.
    pub fn reconcile(&mut self, snapshot: &Snapshot) -> bool {
        if self.items.is_empty() {
            return false;
        }
        let markers = ticad_engine::markers::any_from_snapshot(snapshot);
        self.retain_with(|id| {
            if let Some(key_str) = crate::overlays::markers::parse_marker_selection_id(id) {
                if let Some(store) = &markers {
                    return store.iter().any(|m| m.key.to_string() == key_str);
                }
                if let Some(violations) = snapshot.violations() {
                    return violations.iter().any(|v| v.key().to_string() == key_str);
                }
                return false;
            }
            board_contains_uuid(&snapshot.board, id)
        })
    }

    /// Keep only UUIDs that still exist on `board`, preserving deterministic order.
    /// Returns `true` if any deleted objects were removed from the selection.
    pub fn retain_board(&mut self, board: &Board) -> bool {
        if self.items.is_empty() {
            return false;
        }
        self.retain_with(|id| board_contains_uuid(board, id))
    }
}

/// Shared, thread-safe handle to the active editor [`Selection`].
#[derive(Clone, Debug, Default)]
pub struct SelectionHandle(Arc<Mutex<Selection>>);

impl SelectionHandle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn from_arc(selection: Arc<Mutex<Selection>>) -> Self {
        Self(selection)
    }

    pub fn inner(&self) -> &Arc<Mutex<Selection>> {
        &self.0
    }

    pub fn items(&self) -> Vec<String> {
        self.0.lock().unwrap().items().to_vec()
    }

    pub fn is_empty(&self) -> bool {
        self.0.lock().unwrap().is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.lock().unwrap().len()
    }

    pub fn add(&self, id: String) -> bool {
        self.0.lock().unwrap().add(id)
    }

    pub fn remove(&self, id: &str) -> bool {
        self.0.lock().unwrap().remove(id)
    }

    pub fn toggle(&self, id: String) -> bool {
        self.0.lock().unwrap().toggle(id)
    }

    pub fn clear(&self) -> bool {
        self.0.lock().unwrap().clear()
    }

    pub fn replace(&self, items: impl IntoIterator<Item = String>) -> bool {
        self.0.lock().unwrap().replace(items)
    }

    pub fn reconcile(&self, snapshot: &Snapshot) -> bool {
        self.0.lock().unwrap().reconcile(snapshot)
    }

    pub fn retain_board(&self, board: &Board) -> bool {
        self.0.lock().unwrap().retain_board(board)
    }

    pub fn with<R>(&self, f: impl FnOnce(&mut Selection) -> R) -> R {
        f(&mut self.0.lock().unwrap())
    }
}

impl<'a> IntoIterator for &'a Selection {
    type Item = &'a String;
    type IntoIter = std::slice::Iter<'a, String>;

    fn into_iter(self) -> Self::IntoIter {
        self.items.iter()
    }
}

pub(crate) fn board_contains_uuid(b: &Board, uuid: &str) -> bool {
    b.tracks.by_uuid(uuid).is_some()
        || b.vias.by_uuid(uuid).is_some()
        || b.footprints.by_uuid(uuid).is_some()
        || b.zones.by_uuid(uuid).is_some()
        || b.graphics.by_uuid(uuid).is_some()
        || b.stackups.by_uuid(uuid).is_some()
        || b.padstacks.by_uuid(uuid).is_some()
        || b.pad_shapes.by_uuid(uuid).is_some()
        || b.areas.by_uuid(uuid).is_some()
        || b.variants.by_uuid(uuid).is_some()
        || b.groups.by_uuid(uuid).is_some()
        || b.fab_notes.by_uuid(uuid).is_some()
        || b.regions.by_uuid(uuid).is_some()
        || b.texts.by_uuid(uuid).is_some()
        || b.dimensions.by_uuid(uuid).is_some()
        || b.tables.by_uuid(uuid).is_some()
        || b.barcodes.by_uuid(uuid).is_some()
        || b.leaders.by_uuid(uuid).is_some()
        || b.footprints.iter().any(|fp| {
            fp.pads.iter().any(|p| p.uuid == uuid)
                || fp.graphics.iter().any(|g| g.uuid == uuid)
                || fp.barcodes.iter().any(|bc| bc.uuid == uuid)
                || fp.zones.iter().any(|z| z.uuid == uuid)
        })
}
