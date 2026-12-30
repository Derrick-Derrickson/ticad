//! Editing commands: the command registry (stable IDs, specs as plain data, typed parameters).

pub use ticad_route::edit::cleanup;
pub mod angle;
pub mod appearance;
pub mod appearance_cmds;
pub mod appearance_opacity;
pub mod bug_report;
pub mod canvas_theme;
pub mod canvas_theme_edit;
pub mod commands;
pub mod console_echo;
pub mod context;
pub mod coord;
pub mod document_kind;
pub mod documents;
pub mod emphasis;
pub mod filter_display;
pub mod gesture;
pub mod grid;
pub mod grid_polar;
pub mod grid_region;
pub mod grid_switch;
pub mod grid_types;
pub mod goto;
pub mod group_scope;
pub mod guides;
pub mod help;
pub mod highlight;
pub mod inspect_report;
pub mod kbd_cursor;
pub mod keymap;
pub mod keymap_io;
pub mod keymap_preset;
pub mod language;
pub mod layer_cmds;
pub mod lint;
pub mod macro_rec;
pub mod markup;
pub mod measure_objects;
pub mod menu;
pub mod net_colours;
pub mod net_rows;
pub mod next_unrouted;
pub mod online_drc;
pub mod origin;
pub mod overlays;
pub mod palette;
pub mod params;
pub mod prefs;
pub mod prefs_network;
pub mod prefs_profiles;
pub mod pick;
pub mod props;
pub mod query;
pub mod query_store;
pub mod ratsnest_view;
pub mod registry;
pub mod repeat;
pub mod review;
pub mod rotation;
pub mod route_status;
pub mod select_all;
pub mod select_connected;
pub mod select_filter;
pub mod select_narrow;
pub mod select_net;
pub mod select_similar;
pub mod select_slots;
pub mod select_structure;
pub mod selection;
pub mod snap;
pub mod snap_align;
pub mod snap_guides;
pub mod snap_objects;
pub mod state;
pub mod theme;
pub mod tl;
pub mod tool;
pub mod tool_state;
pub mod tour;
pub mod tools;
pub mod touchpad;
pub mod units;
pub mod usage;
pub mod view;
pub mod view_autopan;
pub mod view_config;
pub mod view_fit;
pub mod view_flip;
pub mod view_history;
pub mod view_pan;
pub mod view_zoom;
pub mod violation_view;
pub mod vis_presets;
pub mod workspace;

pub use document_kind::DocumentKind;
pub use documents::{DocumentsHandle, OpenBoardEntry, ViewArrangeRequest};
pub use console_echo::{ConsoleEchoEntry, ConsoleEchoHandle, ConsoleEchoRecord};
pub use language::{parse_language, LanguageHandle, SUPPORTED_LANGUAGES};
pub use macro_rec::MacroHandle;
pub use menu::{MenuModel, Node, ToolbarModel};
pub use next_unrouted::{NextUnroutedHandle, UnroutedConnection, UnroutedConnectionKey};
pub use online_drc::OnlineDrcHandle;
pub use origin::{CoordDisplay, DisplayCoords, ReadoutOrigin, RelativeOriginHandle, YAxisDirection};
pub use context::{context_menu, tooltip, ContextMenu, ContextMenuItem, ContextSpec, SelectionState, Tooltip};
pub use filter_display::FilterDisplayMode;
pub use coord::{parse_coord, TypedCoord};
pub use params::{ParamSpec, ParamType};
pub use pick::{pick, Candidate, Filter, LockedFilter, SideFilter};
pub use query::{Query, QueryError, QueryFilter, QueryFilterHandle};
pub use query_store::{QueryScope, QueryStore, QueryStoreHandle, SavedQueryEntry};
pub use ratsnest_view::{RatsnestLineMode, RatsnestViewHandle, RatsnestViewSettings};
pub use registry::{CommandSpec, Handler, Registry};
pub use repeat::{RecordedCommand, RepeatState};
pub use route_status::{RouteStatus, RouteViaStatus};
pub use select_connected::{ConnectedLevel, SelectConnectedHandle};
pub use select_filter::{SelectFilterHandle, PREF_LOCKED_SELECTABLE};
pub use select_slots::{SelectionSlots, SelectionSlotsHandle};
pub use selection::{Selection, SelectionChanged, SelectionFilter, SelectionHandle, SelectionListener};
pub use snap::{SnapContext, SnapGuide, SnapKind, SnapResult, SnapSource, Snapper};
pub use snap_align::{AlignmentGuideSource, AlignmentSnapConfig};
pub use guides::{parse_typed_point, resolve_ref_point, GuideSnapSource};
pub use highlight::{Highlight, HighlightHandle, HighlightMode};
pub use kbd_cursor::{CursorClickHandle, CursorClickKind, CursorDirection};
pub use snap_guides::{
    build_alignment_guides_overlay, AlignmentGuideOptions, DynamicGuideSource,
    ALIGNMENT_GUIDE_PATTERN,
};
pub use snap_objects::{HotspotKind, ObjectHotspotSource, ObjectSnapOptions, ObjectSnapScope};
pub use state::{EditorState, RuleMode, ViewState};
pub use theme::{ThemeHandle, ThemePreference};
pub use tool::{
    Input, Key, Modifiers, MouseButton, Overlay, OverlayColor, OverlayPrimitive, Schema, Tool,
    ToolCommand, ToolOutcome, ToolStack, ToolStep,
};
pub use tool_state::{
    decode_tool_state, encode_tool_state, DragTargetState, DragToolState, DrawToolState,
    MoveToolState, ToolState,
};
pub use tools::{
    DragTool, DrawShape, DrawTarget, DrawTool, FreeAngleModifier, LeftDragMode, MeasureMode,
    MeasureTool, MoveTool, ObjectMeasurement, PlaceModeTool, PointMeasurement, RouteTool,
    SelectTool, VertexTool, DRAG_TOOL_ID, DRAW_TOOL_ID, MEASURE_TOOL_ID, MOVE_TOOL_ID,
    VERTEX_TOOL_ID,
};
pub use units::{DisplayUnits, UnitsHandle};
pub use usage::{UsageCount, UsageHandle, UsageRecord};
pub use view::{ScreenPoint, ViewportSize};
pub use view_fit::ZoomRectTool;
pub use workspace::{PanelToggleEntry, WorkspaceHandle};
pub use view_history::{NamedViews, ViewHistory};
pub use view_zoom::ViewHandle;
