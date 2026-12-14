//! The item index stage (ARCH_GEOM_002, ARCH_CORE_003): the [`ItemIndex`] of each revision.
//!
//! A commit that changes only some items is applied to the previous index with
//! [`ItemIndex::update_with_copper`], naming the items the commit added or modified. A change the
//! update cannot name (a removed item in an index of the same size, an added or modified item
//! that is not copper) gives a full build, which is the same result.

use super::{value, Changed};
use std::collections::BTreeMap;
use std::sync::Arc;
use ticad_core::jobs::JobCtx;
use ticad_core::pipeline::{Stage, StageKey};
use ticad_core::snapshot::{Part, Snapshot};
use ticad_core::ChangeSet;
use ticad_geom::{CopperIndex, ItemIndex};
use ticad_model::{Board, LayerId, Rect};

/// The stage key; the result is stored in the snapshot under it.
pub const KEY: StageKey = "index";

pub struct IndexStage;

impl Stage for IndexStage {
    fn key(&self) -> StageKey {
        KEY
    }

    fn after(&self) -> &[StageKey] {
        &[]
    }

    fn after_if_present(&self) -> &[StageKey] {
        &[super::zones::KEY]
    }

    fn run(&self, _ctx: &JobCtx, snap: &Snapshot, dirty: &ChangeSet, previous: Option<&Part>) -> Part {
        let auto_changed = super::zones::last_refilled_in(snap).is_some_and(|s| !s.is_empty())
            || dirty.settings.iter().any(|s| s == "zones.auto_refill");
        let idx = match (previous.and_then(value::<ItemIndex>), dirty.layer_areas.as_ref(), auto_changed) {
            (Some(prev), Some(layers), false) => update(&prev, snap, dirty, layers),
            _ => ItemIndex::build(&snap.board),
        };
        Part::Stage(KEY, Arc::new(idx))
    }
}

/// The item index of `snap`: the one its pipeline stored, else one built for its board.
pub fn of(snap: &Snapshot) -> Arc<ItemIndex> {
    snap.stage(KEY)
        .and_then(|v| v.clone().downcast::<ItemIndex>().ok())
        .unwrap_or_else(|| Arc::new(ItemIndex::build(&snap.board)))
}

/// The index of `snap`'s board from `prev`, the index of an earlier revision.
fn update(prev: &ItemIndex, snap: &Snapshot, dirty: &ChangeSet, layers: &BTreeMap<LayerId, Rect>) -> ItemIndex {
    let b = &snap.board;
    let copper = Arc::new(prev.copper().rebuild(b));
    let changed = changed_ids(b, prev, &copper, dirty);
    prev.update_with_copper(b, copper, Some(layers), changed.as_deref())
}

/// The ids, in the numbering of the new index, of the items the commit added or modified. `None`
/// when the ids cannot be complete: an item was removed from an index of the same size, or a
/// changed item is of a kind the stage does not map.
fn changed_ids(b: &Board, prev: &ItemIndex, copper: &CopperIndex, dirty: &ChangeSet) -> Option<Vec<u32>> {
    let same_size = copper.items.len() == prev.copper().items.len();
    if same_size && !dirty.removed.is_empty() {
        return None;
    }
    let changed = Changed::of(b, dirty)?;
    let mut ids: Vec<u32> = copper.items.iter().enumerate().filter(|(_, it)| changed.copper(it.item)).map(|(i, _)| i as u32).collect();
    if same_size {
        // Non-copper items follow the copper ones; their numbering is the one of `prev`.
        let n = copper.items.len() as u32;
        ids.extend(prev.extra().iter().enumerate().filter(|(_, e)| changed.extra(e.kind)).map(|(s, _)| n + s as u32));
    }
    Some(ids)
}
