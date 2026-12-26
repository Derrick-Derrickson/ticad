//! Initial spread of the components a netlist update adds (T3.080, REQ_BRD_123, ARCH_PLACE_002,
//! ARCH_IO_005): the shelf packer lays them out in a block to the right of the board outline,
//! kept together by sheet, room or value, clear of what is already there.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use ticad_core::{Op, Snapshot};
use ticad_model::board::Board;
use ticad_model::footprint::Footprint;
use ticad_model::item::ItemKind;
use ticad_model::layer::LayerId;
use ticad_model::units::{mm_f64, Nm, Point, Rect};
use ticad_model::Item;

use crate::eco::{Change, ChangeKind};
use crate::place_auto::pack::{arrange_components, ArrangeGroupBy, ArrangeOptions, ArrangeTarget};
use crate::transform::item_bbox;
use crate::{courtyard, EngineError};

/// Gap between the board outline and the block.
const MARGIN: Nm = 5_000_000;
/// Gap between courtyards inside the block.
const SPACING: Nm = 1_000_000;

/// Position the footprints of the `AddFootprint` changes; no other footprint changes. The positions
/// travel in the changes, so they are applied in the same commit as the update. A design block
/// layout, when applied, overrides the position given here.
pub(crate) fn spread_added(
    board: &Board,
    changes: &mut [Change],
    group_by: ArrangeGroupBy,
) -> Result<(), EngineError> {
    let (scratch, uuids) = planned_board(board, changes);
    if uuids.is_empty() {
        return Ok(());
    }

    let extents: Vec<Rect> = uuids.iter().filter_map(|u| extent(&scratch, u)).collect();
    let area: f64 = extents
        .iter()
        .map(|r| (r.width() + SPACING) as f64 * (r.height() + SPACING) as f64)
        .sum();
    let widest = extents.iter().map(Rect::width).max().unwrap_or(0);
    let width = ((area.sqrt() * 1.25).ceil() as Nm).max(widest).max(1);
    let start = block_start(board);
    // As tall as it needs to be: the packer fills rows downwards.
    let bounds = Rect::from_points(start, Point::new(start.x + width, Nm::MAX / 4));

    let options = ArrangeOptions { target: ArrangeTarget::Rect(bounds), spacing: SPACING, group_by };
    let outcome = arrange_components(&Snapshot::new(0, Arc::new(scratch)), &uuids, options)?;
    let moved: HashMap<String, Point> = outcome
        .ops
        .into_iter()
        .filter_map(|op| match op {
            Op::Replace(Item::Footprint(f)) => Some((f.uuid, f.pos)),
            _ => None,
        })
        .collect();

    for change in changes {
        if let ChangeKind::AddFootprint { footprint, .. } = &mut change.kind
            && let Some(&pos) = moved.get(&footprint.uuid)
        {
            let angle = footprint.angle;
            ticad_core::ops::place_footprint_in_place(footprint, pos, angle);
        }
    }
    Ok(())
}

/// A copy of the board for the packer to read, and the uuids of the footprints to pack. Any
/// change can be excluded before the update is applied, so the copy keeps every footprint where it
/// is now and adds the places the update may also fill: design block layouts and replacements.
/// Every footprint is put on one side, so the new ones keep clear of parts on both.
fn planned_board(board: &Board, changes: &[Change]) -> (Board, Vec<String>) {
    let mut scratch = board.clone();
    let mut added: BTreeMap<String, Footprint> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();
    for change in changes {
        if let ChangeKind::AddFootprint { footprint, .. } = &change.kind {
            order.push(footprint.uuid.clone());
            added.insert(footprint.uuid.clone(), (**footprint).clone());
        }
    }

    let mut obstacles: Vec<Footprint> = Vec::new();
    for change in changes {
        match &change.kind {
            ChangeKind::ReplaceFootprint { footprint, .. } => obstacles.push((**footprint).clone()),
            ChangeKind::ApplyDesignBlockLayout { uuid, pos, angle, .. } => {
                let target = added.get(uuid).or_else(|| board.footprints.iter().find(|f| f.uuid == *uuid));
                if let Some(mut f) = target.cloned() {
                    ticad_core::ops::place_footprint_in_place(&mut f, *pos, *angle);
                    obstacles.push(f);
                }
            }
            ChangeKind::TransferGroup { footprint_uuid, group_name, .. } => {
                if let Some(g) = scratch.groups.iter_mut().find(|g| g.name == *group_name) {
                    g.members.push(footprint_uuid.clone());
                }
            }
            _ => {}
        }
    }
    for (i, mut f) in obstacles.into_iter().enumerate() {
        // Its own identity: it only takes up room.
        f.uuid = format!("spread-obstacle-{i}");
        scratch.footprints.push(f);
    }

    for uuid in &order {
        let Some(mut f) = added.remove(uuid) else { continue };
        f.locked = false;
        if f.sheet_path().is_none()
            && let Some(sheet) = parent_sheet(f.symbol_path())
        {
            f.sheet_path = sheet;
        }
        scratch.footprints.push(f);
    }
    for f in scratch.footprints.iter_mut() {
        f.layer = LayerId::F_CU;
    }
    (scratch, order)
}

/// The sheet instance of a component from its symbol path, `/sheet/component`; `None` on the
/// root sheet. A netlist without sheet names still groups by sheet this way.
fn parent_sheet(symbol_path: &str) -> Option<String> {
    let (parent, _) = symbol_path.rsplit_once('/')?;
    (!parent.is_empty()).then(|| format!("{parent}/"))
}

/// The courtyard of a footprint, or the box of its items when it has none.
fn extent(board: &Board, uuid: &str) -> Option<Rect> {
    let f = &board.footprints[board.footprints.by_uuid(uuid)?];
    let r = courtyard(f);
    Some(if r.is_empty() { item_bbox(board, ItemKind::Footprint, uuid) } else { r })
}

/// Top left corner of the block: right of the outline, or of the parts when there is no outline.
fn block_start(board: &Board) -> Point {
    let mut area = board
        .graphics
        .iter()
        .filter(|g| g.layer == LayerId::EDGE_CUTS)
        .fold(Rect::EMPTY, |r, g| r.union(&ticad_model::geom::graphic_bbox(g)));
    if area.is_empty() {
        area = board.footprints.iter().filter_map(|f| extent(board, &f.uuid)).fold(Rect::EMPTY, |r, e| r.union(&e));
    }
    if area.is_empty() {
        Point::new(mm_f64(0.0), mm_f64(0.0))
    } else {
        Point::new(area.max.x + MARGIN, area.min.y)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parent_sheet_of_symbol_paths() {
        assert_eq!(parent_sheet("/aa/bb"), Some("/aa/".into()));
        assert_eq!(parent_sheet("/aa/bb/cc"), Some("/aa/bb/".into()));
        assert_eq!(parent_sheet("/bb"), None);
        assert_eq!(parent_sheet(""), None);
    }
}
