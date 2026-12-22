//! Unplaced components report and shared placement status (T3.026, REQ_BRD_210, ARCH_PLACE_002).
//!
//! Defines "placed" / "unplaced" once so the report command (`place.unplaced`), the stage 2
//! unplaced-component picker (`place.pick`), and the UI unplaced-components table agree.

use crate::eco::{ChangeKind, Eco};
use std::collections::BTreeSet;
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_model::{Board, Footprint};

/// Why a component is reported as unplaced.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum UnplacedReason {
    /// Footprint is on the board, but its origin lies outside the board outline.
    OffBoard,
    /// Footprint has never been moved since it was added to the board.
    NeverMoved,
    /// Footprint addition in a pending netlist ECO (`netlist.plan`).
    PendingNetlistAdd,
}

impl UnplacedReason {
    /// Short human-readable label for text reports and table views.
    pub fn label(self) -> &'static str {
        match self {
            UnplacedReason::OffBoard => "unplaced",
            UnplacedReason::NeverMoved => "never moved",
            UnplacedReason::PendingNetlistAdd => "pending netlist add",
        }
    }
}

/// One entry in the unplaced components report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnplacedEntry {
    pub uuid: String,
    pub reference: String,
    pub value: String,
    pub footprint: String,
    pub sheet: String,
    pub reason: UnplacedReason,
}

/// Return `true` when `board` has an outline and `fp`'s origin lies outside it.
pub fn is_outside_board(board: &Board, fp: &Footprint) -> bool {
    let bodies = ticad_route::board_bodies(board);
    !bodies.is_empty()
        && !ticad_geom::contour::pt_in_bodies(ticad_geom::P::from(fp.pos), &bodies)
}

/// Single shared definition of whether an on-board footprint is unplaced:
/// either its origin lies outside the board outline, or it has never been moved since it was added.
pub fn is_unplaced_on_board(board: &Board, fp: &Footprint) -> bool {
    is_outside_board(board, fp) || board.never_moved.contains(&fp.uuid)
}

/// Collect all unplaced components: footprints outside the board outline or never moved since they
/// were added, plus included `AddFootprint` changes from `pending_eco`, sorted deterministically by
/// reference then footprint.
pub fn unplaced_components(board: &Board, pending_eco: Option<&Eco>) -> Vec<UnplacedEntry> {
    let mut entries = Vec::new();
    let mut seen_refs = BTreeSet::new();

    let bodies = ticad_route::board_bodies(board);
    let has_outline = !bodies.is_empty();

    for fp in &board.footprints {
        let off_board = has_outline
            && !ticad_geom::contour::pt_in_bodies(ticad_geom::P::from(fp.pos), &bodies);
        let never_moved = board.never_moved.contains(&fp.uuid);
        if (off_board || never_moved) && seen_refs.insert(fp.reference.clone()) {
            let reason = if off_board {
                UnplacedReason::OffBoard
            } else {
                UnplacedReason::NeverMoved
            };
            entries.push(UnplacedEntry {
                uuid: fp.uuid.clone(),
                reference: fp.reference.clone(),
                value: fp.value.clone(),
                footprint: fp.lib_id.clone(),
                sheet: fp.sheet_path().unwrap_or_default(),
                reason,
            });
        }
    }

    if let Some(eco) = pending_eco {
        for c in eco.changes.iter().filter(|c| c.included) {
            if let ChangeKind::AddFootprint {
                reference,
                lib_id,
                footprint,
            } = &c.kind
                && seen_refs.insert(reference.clone())
            {
                entries.push(UnplacedEntry {
                    uuid: footprint.uuid.clone(),
                    reference: reference.clone(),
                    value: footprint.value.clone(),
                    footprint: lib_id.clone(),
                    sheet: footprint.sheet_path().unwrap_or_default(),
                    reason: UnplacedReason::PendingNetlistAdd,
                });
            }
        }
    }

    entries.sort_by(|a, b| {
        a.reference
            .cmp(&b.reference)
            .then_with(|| a.footprint.cmp(&b.footprint))
    });
    entries
}

/// Build an [`Op`] clearing `uuids` from `board.never_moved`, if any of them are present.
pub fn mark_placed_op(board: &Board, uuids: &[&str]) -> Option<Op> {
    if uuids.iter().all(|u| !board.never_moved.contains(*u)) {
        return None;
    }
    let mut next = board.never_moved.clone();
    for u in uuids {
        next.remove(*u);
    }
    Some(Op::SetBoardPart(BoardPart::NeverMoved(next)))
}

/// Build an [`Op`] adding `uuids` to `board.never_moved`, if any of them are absent.
pub fn mark_never_moved_op(board: &Board, uuids: &[&str]) -> Option<Op> {
    if uuids.iter().all(|u| board.never_moved.contains(*u)) {
        return None;
    }
    let mut next = board.never_moved.clone();
    for u in uuids {
        next.insert((*u).to_owned());
    }
    Some(Op::SetBoardPart(BoardPart::NeverMoved(next)))
}

fn collect_moved_footprint_uuids(board: &Board, ops: &[Op], out: &mut Vec<String>) {
    for op in ops {
        match op {
            Op::PlaceFootprint { reference, .. } => {
                if let Some(fp) = board.footprint(reference)
                    && board.never_moved.contains(&fp.uuid)
                {
                    out.push(fp.uuid.clone());
                }
            }
            Op::Replace(ticad_model::Item::Footprint(new_fp)) => {
                if board.never_moved.contains(&new_fp.uuid)
                    && board
                        .footprints
                        .iter()
                        .find(|f| f.uuid == new_fp.uuid)
                        .is_some_and(|old| old.pos != new_fp.pos)
                {
                    out.push(new_fp.uuid.clone());
                }
            }
            Op::Group(inner) => collect_moved_footprint_uuids(board, inner, out),
            _ => {}
        }
    }
}

fn strip_from_never_moved_ops(ops: &mut [Op], moved: &[String]) -> bool {
    let mut found = false;
    for op in ops {
        match op {
            Op::SetBoardPart(BoardPart::NeverMoved(set)) => {
                for uuid in moved {
                    set.remove(uuid);
                }
                found = true;
            }
            Op::Group(inner) => {
                if strip_from_never_moved_ops(inner, moved) {
                    found = true;
                }
            }
            _ => {}
        }
    }
    found
}

/// Append (or update) a `NeverMoved` op so any footprint positioned by `ops` is marked placed.
pub(crate) fn clear_never_moved_for_placed_ops(board: &Board, ops: &mut Vec<Op>) {
    if board.never_moved.is_empty() {
        return;
    }
    let mut moved = Vec::new();
    collect_moved_footprint_uuids(board, ops, &mut moved);
    if moved.is_empty() {
        return;
    }
    if strip_from_never_moved_ops(ops, &moved) {
        return;
    }
    let refs: Vec<&str> = moved.iter().map(String::as_str).collect();
    if let Some(op) = mark_placed_op(board, &refs) {
        ops.push(op);
    }
}
