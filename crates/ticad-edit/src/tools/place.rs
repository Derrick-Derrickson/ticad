//! Placement-from-unplaced-list and find-by-reference helpers for `MoveTool`
//! (T2.550, REQ_BRD_086, REQ_BRD_087, ARCH_PLACE_001, ARCH_UI_006).

use crate::registry::Registry;
use crate::state::EditorState;
use crate::tool::ToolStep;
use crate::tools::move_tool::MoveTool;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_engine::eco::{ChangeKind, Eco};
use ticad_model::units::Point;
use ticad_model::{Board, Footprint};

/// Source of an unplaced component returned by [`unplaced_components`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum UnplacedKind {
    /// Footprint already present on the board but positioned outside the board outline.
    OffBoard,
    /// Footprint addition in a pending netlist ECO (`netlist.plan`).
    PendingNetlistAdd,
}

impl UnplacedKind {
    pub fn label(self) -> &'static str {
        match self {
            UnplacedKind::OffBoard => "unplaced",
            UnplacedKind::PendingNetlistAdd => "pending netlist add",
        }
    }
}

/// Entry in the unplaced components list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnplacedEntry {
    pub reference: String,
    pub lib_id: String,
    pub kind: UnplacedKind,
}

/// Return `true` when `fp` is on a board with an outline and its origin lies outside it.
pub fn is_unplaced_on_board(board: &Board, fp: &Footprint) -> bool {
    let bodies = ticad_route::board_bodies(board);
    !bodies.is_empty()
        && !ticad_geom::contour::pt_in_bodies(ticad_geom::P::from(fp.pos), &bodies)
}

/// Collect all unplaced components: footprints outside the board outline plus included
/// `AddFootprint` changes from `pending_eco`, sorted deterministically by reference.
pub fn unplaced_components(board: &Board, pending_eco: Option<&Eco>) -> Vec<UnplacedEntry> {
    let mut entries = Vec::new();
    let mut seen_refs = BTreeSet::new();

    let bodies = ticad_route::board_bodies(board);
    if !bodies.is_empty() {
        for fp in &board.footprints {
            if !ticad_geom::contour::pt_in_bodies(ticad_geom::P::from(fp.pos), &bodies)
                && seen_refs.insert(fp.reference.clone())
            {
                entries.push(UnplacedEntry {
                    reference: fp.reference.clone(),
                    lib_id: fp.lib_id.clone(),
                    kind: UnplacedKind::OffBoard,
                });
            }
        }
    }

    if let Some(eco) = pending_eco {
        for c in eco.changes.iter().filter(|c| c.included) {
            if let ChangeKind::AddFootprint {
                reference, lib_id, ..
            } = &c.kind
                && seen_refs.insert(reference.clone())
            {
                entries.push(UnplacedEntry {
                    reference: reference.clone(),
                    lib_id: lib_id.clone(),
                    kind: UnplacedKind::PendingNetlistAdd,
                });
            }
        }
    }

    entries.sort_by(|a, b| a.reference.cmp(&b.reference).then_with(|| a.lib_id.cmp(&b.lib_id)));
    entries
}

/// Pending request from `place.pick` or `place.find` to attach a footprint to the cursor
/// in [`MoveTool`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceAttachRequest {
    pub uuid: String,
    pub reference: String,
    pub cursor: Option<Point>,
}

/// Shared handle on [`Registry`] queuing a footprint attachment for the active [`EditorState`].
#[derive(Clone, Debug, Default)]
pub struct PlaceAttachHandle(Arc<Mutex<Option<PlaceAttachRequest>>>);

impl PlaceAttachHandle {
    pub fn set(&self, req: PlaceAttachRequest) {
        *self.0.lock().unwrap() = Some(req);
    }

    pub fn take(&self) -> Option<PlaceAttachRequest> {
        self.0.lock().unwrap().take()
    }

    pub fn peek(&self) -> Option<PlaceAttachRequest> {
        self.0.lock().unwrap().clone()
    }

    pub fn clear(&self) {
        *self.0.lock().unwrap() = None;
    }
}

/// Consume any pending [`PlaceAttachRequest`] from `reg` and activate [`MoveTool`] on `state`
/// with the requested footprint attached to the cursor.
pub fn consume_place_attach(
    reg: &Registry,
    state: &mut EditorState,
    snapshot: &Snapshot,
) -> Option<Result<ToolStep, String>> {
    let req = reg.place_attach().take()?;
    let mut move_tool = MoveTool::new(
        Arc::clone(reg.selection().inner()),
        reg.appearance(),
        reg.units(),
    );
    let step = match move_tool.attach_footprint(&req.uuid, req.cursor, snapshot) {
        Ok(step) => step,
        Err(err) => return Some(Err(err)),
    };
    let push_step = state.push_tool(Box::new(move_tool), snapshot);
    let merged = ToolStep {
        commands: push_step.commands,
        outcome: push_step.outcome,
        status_hint: step.status_hint.or(push_step.status_hint),
    };
    Some(Ok(merged))
}
