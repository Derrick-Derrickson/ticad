//! Interactive headless tools built on [`crate::tool::Tool`].

pub mod drag;
pub mod draw;
pub mod measure;
pub mod move_collision;
pub mod move_tool;
pub mod pair_readout;
pub mod place;
pub mod place_footprint;
pub mod place_mode;
pub mod route;
mod route_live;
pub mod select;
pub mod select_rect;
pub mod select_shapes;
pub mod steps;
pub mod target;
pub mod vertex;
pub mod wire_bond;

pub use drag::{DragTool, FreeAngleModifier, DRAG_TOOL_ID};
pub use draw::{DrawShape, DrawTarget, DrawTool, DRAW_TOOL_ID};
pub use measure::{
    MeasureMode, MeasureTool, ObjectMeasurement, PointMeasurement, MEASURE_TOOL_ID,
};
pub use move_tool::{MovePreviewData, MoveTool, MovedFootprintPreview, MOVE_TOOL_ID};
pub use place::{
    consume_place_attach, is_unplaced_on_board, unplaced_components, PlaceAttachHandle,
    PlaceAttachRequest, UnplacedEntry, UnplacedKind,
};
pub use place_footprint::{PlaceFootprintTool, PLACE_FOOTPRINT_TOOL_ID};
pub use place_mode::{PlaceModeTool, PLACE_MODE_TOOL_ID};
pub use route::{RouteTool, ROUTE_TOOL_ID};
pub use select::{
    register_select_prefs, LeftDragMode, SelectTool, PREF_DRAG_UNSELECTED, PREF_LEFT_DRAG_MODE,
};
pub use select_rect::{
    register_select_rect_prefs, RectMode, SelectModifiers, SelectionOp,
    DEFAULT_OFF_THREAD_THRESHOLD, PREF_MOD_ADD, PREF_MOD_REMOVE, PREF_MOD_TOGGLE,
};
pub use steps::{Segment, StepList, ToolBackHandle};
pub use target::{TargetEvent, TargetPhase, TargetPickTool, Targets};
pub use vertex::{VertexTool, VERTEX_TOOL_ID};
pub use wire_bond::{WireBondTool, WIRE_BOND_TOOL_ID};

/// All interactive tool titles returned by [`crate::tool::Tool::title`].
pub const ALL_TOOL_TITLES: &[&str] = &[
    "Select",
    "Move",
    "Route",
    "Draw",
    "Drag",
    "Vertex Editor",
    "Wire Bond",
    "Measure",
    "Lasso Select",
    "Select by Line",
    "Select Outside Area",
    "Placement Mode",
    "Place Footprint",
    "Pick targets",
    "Zoom to Rectangle",
];
