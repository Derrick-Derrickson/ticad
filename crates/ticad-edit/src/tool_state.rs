//! Plain serialisable in-progress tool state for the recovery journal
//! (T2.581, REQ_UI_180, ARCH_IO_006, ARCH_UI_006).

use serde::{Deserialize, Serialize};
use ticad_model::units::Nm;
pub use ticad_route::session_state::{RouteSegmentGeom, RouteSessionState};

/// Serialisable state of an in-progress [`crate::tools::DrawTool`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrawToolState {
    pub shape: String,
    pub target: String,
    pub layer_override: Option<String>,
    pub width_nm: Option<Nm>,
    pub zone_net: String,
    pub zone_layers: Vec<String>,
    pub zone_settings: String,
    pub points: Vec<[i64; 2]>,
}

/// Serialisable state of an in-progress [`crate::tools::MoveTool`], naming items by UUID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveToolState {
    pub item_uuids: Vec<String>,
    pub anchor: [i64; 2],
    pub offset: [i64; 2],
    pub mode: String,
    pub move_each: bool,
    pub active_index: usize,
    pub recorded_deltas: Vec<[i64; 2]>,
}

/// Target of an in-progress [`crate::tools::DragTool`], naming tracks/vias by UUID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DragTargetState {
    Segment { uuid: String },
    Via { uuid: String },
    Corner { pos: [i64; 2], layer: String, net_id: u32 },
}

/// Serialisable state of an in-progress [`crate::tools::DragTool`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DragToolState {
    pub target: DragTargetState,
    pub anchor: [i64; 2],
    pub offset: [i64; 2],
    pub free_angle: bool,
    pub free_angle_modifier: String,
}

/// Plain serialisable snapshot of an in-progress edit, referencing board objects by UUID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolState {
    Route(Box<RouteSessionState>),
    Draw(DrawToolState),
    Move(MoveToolState),
    Drag(DragToolState),
}

impl ToolState {
    /// Stable tool identifier stored alongside the encoded payload in the recovery journal.
    pub fn tool_id(&self) -> &'static str {
        match self {
            Self::Route(_) => "route",
            Self::Draw(_) => "draw",
            Self::Move(_) => "move",
            Self::Drag(_) => "drag",
        }
    }
}

/// Encode `state` into `(tool_id, payload_bytes)` for the recovery journal.
///
/// Intended to run on the background journal writer thread (UIG-107).
pub fn encode_tool_state(state: &ToolState) -> (String, Vec<u8>) {
    let tool = state.tool_id().to_owned();
    let bytes = serde_json::to_vec(state).unwrap_or_default();
    (tool, bytes)
}

/// Decode a journal `ToolState` record payload. An empty record (`tool == ""` and `steps.is_empty()`)
/// decodes to `Ok(None)`.
pub fn decode_tool_state(tool: &str, steps: &[u8]) -> Result<Option<ToolState>, String> {
    if tool.is_empty() && steps.is_empty() {
        return Ok(None);
    }
    let state: ToolState =
        serde_json::from_slice(steps).map_err(|e| format!("decode tool state '{tool}': {e}"))?;
    Ok(Some(state))
}
