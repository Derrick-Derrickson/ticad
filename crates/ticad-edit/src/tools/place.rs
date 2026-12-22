//! Placement-from-unplaced-list and find-by-reference helpers for `MoveTool`
//! (T2.550, REQ_BRD_086, REQ_BRD_087, ARCH_PLACE_001, ARCH_UI_006).

use crate::registry::Registry;
use crate::state::EditorState;
use crate::tool::ToolStep;
use crate::tools::move_tool::MoveTool;
use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_model::units::Point;

pub use ticad_engine::place_auto::unplaced::{
    is_unplaced_on_board, unplaced_components, UnplacedEntry, UnplacedReason,
};
pub type UnplacedKind = UnplacedReason;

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
