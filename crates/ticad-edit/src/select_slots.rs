//! Numbered selection memory slots (`select.store`, `select.recall`, `select.recall_add`,
//! `select.filter_by`) for REQ_UI_121 and REQ_UI_122 (ARCH_UI_008).
//!
//! Slots are per-board, per-session editor state: they survive commits and undo, drop deleted
//! items when reconciled against a board, and are cleared when a different board is opened.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::selection::{board_contains_uuid, SelectionHandle};
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_engine::{Engine, Reply};
use ticad_model::Board;

/// Lowest valid selection memory slot number (1-indexed, matching Altium `1..8`).
pub const MIN_SLOT: usize = 1;
/// Highest valid selection memory slot number.
pub const MAX_SLOT: usize = 8;

fn validate_slot(slot: usize) -> Result<usize, String> {
    if (MIN_SLOT..=MAX_SLOT).contains(&slot) {
        Ok(slot)
    } else {
        Err(format!(
            "selection slot must be between {MIN_SLOT} and {MAX_SLOT}, got {slot}"
        ))
    }
}

fn validate_slot_i64(slot: i64) -> Result<usize, String> {
    if slot < MIN_SLOT as i64 || slot > MAX_SLOT as i64 {
        return Err(format!(
            "selection slot must be between {MIN_SLOT} and {MAX_SLOT}, got {slot}"
        ));
    }
    Ok(slot as usize)
}

fn dedup_preserve_order(items: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::with_capacity(items.len());
    items
        .into_iter()
        .filter(|id| seen.insert(id.clone()))
        .collect()
}

/// Numbered selection memory slots (`1..=8`), holding deterministically ordered item UUIDs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SelectionSlots {
    slots: BTreeMap<usize, Vec<String>>,
}

impl SelectionSlots {
    pub fn new() -> Self {
        Self::default()
    }

    /// Store `items` (deduplicated, preserving order) in `slot`. Returns the stored item count.
    pub fn store(&mut self, slot: usize, items: Vec<String>) -> Result<usize, String> {
        let slot = validate_slot(slot)?;
        let deduped = dedup_preserve_order(items);
        let len = deduped.len();
        if deduped.is_empty() {
            self.slots.remove(&slot);
        } else {
            self.slots.insert(slot, deduped);
        }
        Ok(len)
    }

    /// Return the UUIDs currently stored in `slot` (empty slice if unset).
    pub fn get(&self, slot: usize) -> Result<&[String], String> {
        let slot = validate_slot(slot)?;
        Ok(self.slots.get(&slot).map_or(&[], Vec::as_slice))
    }

    /// Clear a single slot.
    pub fn clear_slot(&mut self, slot: usize) -> Result<(), String> {
        let slot = validate_slot(slot)?;
        self.slots.remove(&slot);
        Ok(())
    }

    /// Clear all slots (e.g. when opening or creating a new board).
    pub fn clear(&mut self) {
        self.slots.clear();
    }

    /// Drop any deleted UUIDs from `slot` that no longer exist on `board`.
    /// Returns `true` if any items were removed.
    pub fn reconcile_slot(&mut self, slot: usize, board: &Board) -> Result<bool, String> {
        let slot = validate_slot(slot)?;
        let Some(items) = self.slots.get_mut(&slot) else {
            return Ok(false);
        };
        let before = items.len();
        items.retain(|id| board_contains_uuid(board, id));
        let changed = items.len() != before;
        if items.is_empty() {
            self.slots.remove(&slot);
        }
        Ok(changed)
    }

    /// Drop any deleted UUIDs across all slots that no longer exist on `board`.
    /// Returns `true` if any items were removed.
    pub fn reconcile(&mut self, board: &Board) -> bool {
        let mut changed = false;
        self.slots.retain(|_, items| {
            let before = items.len();
            items.retain(|id| board_contains_uuid(board, id));
            if items.len() != before {
                changed = true;
            }
            !items.is_empty()
        });
        changed
    }

    /// Reconcile all slots against `snapshot.board`.
    pub fn reconcile_snapshot(&mut self, snapshot: &Snapshot) -> bool {
        self.reconcile(&snapshot.board)
    }
}

/// Shared, thread-safe handle to the session's [`SelectionSlots`].
#[derive(Clone, Debug, Default)]
pub struct SelectionSlotsHandle(Arc<Mutex<SelectionSlots>>);

impl SelectionSlotsHandle {
    pub fn new() -> Self {
        Self::default()
    }

    /// Return a copy of the UUIDs in `slot`.
    pub fn get(&self, slot: usize) -> Result<Vec<String>, String> {
        self.0.lock().unwrap().get(slot).map(ToOwned::to_owned)
    }

    /// Store `items` into `slot`.
    pub fn store(&self, slot: usize, items: Vec<String>) -> Result<usize, String> {
        self.0.lock().unwrap().store(slot, items)
    }

    /// Clear all slots.
    pub fn clear(&self) {
        self.0.lock().unwrap().clear();
    }

    /// Drop deleted UUIDs across all slots against `board`.
    pub fn reconcile(&self, board: &Board) -> bool {
        self.0.lock().unwrap().reconcile(board)
    }

    /// Store the current `selection` into `slot`, pruning deleted items if `board` is present.
    pub fn store_selection(
        &self,
        slot: usize,
        selection: &SelectionHandle,
        board: Option<&Board>,
    ) -> Result<usize, String> {
        let slot = validate_slot(slot)?;
        let mut items = selection.items();
        if let Some(b) = board {
            items.retain(|id| board_contains_uuid(b, id));
        }
        self.0.lock().unwrap().store(slot, items)
    }

    /// Replace `selection` with the items in `slot` (dropping deleted items first).
    pub fn recall(
        &self,
        slot: usize,
        selection: &SelectionHandle,
        board: Option<&Board>,
    ) -> Result<usize, String> {
        let items = self.reconciled_slot_items(slot, board)?;
        selection.replace(items);
        Ok(selection.len())
    }

    /// Add the items in `slot` (dropping deleted items first) to `selection`.
    pub fn recall_add(
        &self,
        slot: usize,
        selection: &SelectionHandle,
        board: Option<&Board>,
    ) -> Result<usize, String> {
        let items = self.reconciled_slot_items(slot, board)?;
        selection.with(|sel| {
            for id in items {
                sel.add(id);
            }
            sel.len()
        });
        Ok(selection.len())
    }

    /// Keep only items in `selection` that are also present in `slot` (dropping deleted items first).
    pub fn filter_by(
        &self,
        slot: usize,
        selection: &SelectionHandle,
        board: Option<&Board>,
    ) -> Result<usize, String> {
        let items = self.reconciled_slot_items(slot, board)?;
        let slot_set: HashSet<String> = items.into_iter().collect();
        selection.with(|sel| {
            let filtered: Vec<String> = sel
                .items()
                .iter()
                .filter(|id| slot_set.contains(id.as_str()))
                .cloned()
                .collect();
            sel.replace(filtered);
            sel.len()
        });
        Ok(selection.len())
    }

    fn reconciled_slot_items(&self, slot: usize, board: Option<&Board>) -> Result<Vec<String>, String> {
        let slot = validate_slot(slot)?;
        let mut guard = self.0.lock().unwrap();
        if let Some(b) = board {
            let _ = guard.reconcile_slot(slot, b)?;
        }
        Ok(guard.get(slot)?.to_vec())
    }
}

fn slot_param() -> ParamSpec {
    ParamSpec::required("slot", ParamType::Int)
        .doc("Selection memory slot number (1 to 8).")
}

fn slot_spec(id: &str, title: &str, description: &str, extra_kw: &[&str]) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    let mut keywords: Vec<String> = vec![
        "select".into(),
        "selection".into(),
        "slot".into(),
        "memory".into(),
    ];
    keywords.extend(extra_kw.iter().map(|k| (*k).to_string()));
    s.keywords = keywords;
    s.menu = Some("Edit/Selection Memory".into());
    s.example = Some(format!("{id} 1"));
    s.read_only = true;
    s.params = vec![slot_param()];
    s
}

fn register_slot_cmd<F>(
    r: &mut Registry,
    spec: CommandSpec,
    op: F,
) -> Result<(), String>
where
    F: Fn(
            &SelectionSlotsHandle,
            usize,
            &SelectionHandle,
            Option<&Board>,
            &crate::pick::Filter,
        ) -> Result<String, String>
        + Send
        + Sync
        + 'static,
{
    let id = spec.id.clone();
    let slots = r.select_slots();
    let selection = r.selection();
    let select_filter = r.select_filter();
    r.register(
        spec,
        Box::new(move |e: &mut Engine, p| {
            let raw = p.int("slot").unwrap_or_default();
            let slot = match validate_slot_i64(raw) {
                Ok(s) => s,
                Err(err) => return Reply::error(format!("{id}: {err}")),
            };
            let board = e.board().ok();
            let filter = select_filter.get();
            match op(&slots, slot, &selection, board, &filter) {
                Ok(msg) => Reply::text(msg),
                Err(err) => Reply::error(format!("{id}: {err}")),
            }
        }),
    )
}

/// Register `select.store`, `select.recall`, `select.recall_add`, and `select.filter_by`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    register_slot_cmd(
        r,
        slot_spec(
            "select.store",
            "Store selection in memory slot",
            "Store the current selection in a numbered selection memory slot.",
            &["store", "save"],
        ),
        |slots, slot, sel, board, _| {
            let n = slots.store_selection(slot, sel, board)?;
            Ok(format!("stored {n} item(s) in selection slot {slot}"))
        },
    )?;

    register_slot_cmd(
        r,
        slot_spec(
            "select.recall",
            "Recall selection from memory slot",
            "Replace the current selection with the items stored in a numbered memory slot.",
            &["recall", "load"],
        ),
        |slots, slot, sel, board, filter| {
            let n = slots.recall(slot, sel, board)?;
            if let Some(b) = board {
                sel.with(|s| {
                    let filtered = crate::select_filter::filter_uuids(
                        b,
                        filter,
                        s.items().to_vec(),
                    );
                    s.replace(filtered);
                });
                return Ok(format!("recalled {} item(s) from selection slot {slot}", sel.len()));
            }
            Ok(format!("recalled {n} item(s) from selection slot {slot}"))
        },
    )?;

    register_slot_cmd(
        r,
        slot_spec(
            "select.recall_add",
            "Add memory slot to selection",
            "Add the items stored in a numbered memory slot to the current selection.",
            &["recall", "add", "union"],
        ),
        |slots, slot, sel, board, filter| {
            let n = slots.recall_add(slot, sel, board)?;
            if let Some(b) = board {
                sel.with(|s| {
                    let filtered = crate::select_filter::filter_uuids(
                        b,
                        filter,
                        s.items().to_vec(),
                    );
                    s.replace(filtered);
                });
                return Ok(format!(
                    "selection now has {} item(s) after adding slot {slot}",
                    sel.len()
                ));
            }
            Ok(format!("selection now has {n} item(s) after adding slot {slot}"))
        },
    )?;

    register_slot_cmd(
        r,
        slot_spec(
            "select.filter_by",
            "Filter selection by memory slot",
            "Keep only currently selected items that are also stored in a numbered memory slot.",
            &["filter", "intersect"],
        ),
        |slots, slot, sel, board, _| {
            let n = slots.filter_by(slot, sel, board)?;
            Ok(format!("selection filtered to {n} item(s) by slot {slot}"))
        },
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_bounds_checked() {
        let mut slots = SelectionSlots::new();
        assert!(slots.store(0, vec!["a".into()]).is_err());
        assert!(slots.store(9, vec!["a".into()]).is_err());
        assert!(slots.get(0).is_err());
        assert!(slots.get(9).is_err());
        assert!(slots.store(1, vec!["a".into(), "a".into(), "b".into()]).is_ok());
        assert_eq!(slots.get(1).unwrap(), &["a", "b"]);
    }

    #[test]
    fn handle_store_recall_add_filter() {
        let slots = SelectionSlotsHandle::new();
        let sel = SelectionHandle::new();

        sel.replace(vec!["u1".into(), "u2".into()]);
        assert_eq!(slots.store_selection(1, &sel, None).unwrap(), 2);

        sel.replace(vec!["u2".into(), "u3".into()]);
        assert_eq!(slots.store_selection(2, &sel, None).unwrap(), 2);

        sel.replace(vec!["u4".into()]);
        assert_eq!(slots.recall_add(1, &sel, None).unwrap(), 3);
        assert_eq!(sel.items(), vec!["u4", "u1", "u2"]);

        assert_eq!(slots.filter_by(2, &sel, None).unwrap(), 1);
        assert_eq!(sel.items(), vec!["u2"]);

        assert_eq!(slots.recall(1, &sel, None).unwrap(), 2);
        assert_eq!(sel.items(), vec!["u1", "u2"]);
    }
}
