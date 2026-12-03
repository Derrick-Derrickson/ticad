//! Editing commands: the command registry (stable IDs, specs as plain data, typed parameters).

pub mod angle;
pub mod appearance;
pub mod appearance_cmds;
pub mod canvas_theme;
pub mod canvas_theme_edit;
pub mod commands;
pub mod context;
pub mod grid;
pub mod grid_switch;
pub mod grid_types;
pub mod group_scope;
pub mod inspect_report;
pub mod keymap;
pub mod language;
pub mod lint;
pub mod macro_rec;
pub mod measure_objects;
pub mod menu;
pub mod online_drc;
pub mod palette;
pub mod params;
pub mod prefs;
pub mod pick;
pub mod props;
pub mod registry;
pub mod repeat;
pub mod rotation;
pub mod select_all;
pub mod select_slots;
pub mod selection;
pub mod state;
pub mod theme;
pub mod tl;
pub mod tool;
pub mod tools;
pub mod units;
pub mod view;
pub mod view_autopan;
pub mod view_config;
pub mod view_history;
pub mod view_pan;
pub mod view_zoom;
pub mod workspace;

pub use language::{parse_language, LanguageHandle, SUPPORTED_LANGUAGES};
pub use macro_rec::MacroHandle;
pub use menu::{MenuModel, Node, ToolbarModel};
pub use online_drc::OnlineDrcHandle;
pub use context::{context_menu, tooltip, ContextMenu, ContextMenuItem, ContextSpec, SelectionState, Tooltip};
pub use params::{ParamSpec, ParamType};
pub use pick::{pick, Candidate, Filter};
pub use registry::{CommandSpec, Handler, Registry};
pub use repeat::{RecordedCommand, RepeatState};
pub use select_slots::{SelectionSlots, SelectionSlotsHandle};
pub use selection::{Selection, SelectionChanged, SelectionFilter, SelectionHandle, SelectionListener};
pub use state::{EditorState, RuleMode, ViewState};
pub use theme::{ThemeHandle, ThemePreference};
pub use tool::{
    Input, Key, Modifiers, MouseButton, Overlay, OverlayColor, OverlayPrimitive, Schema, Tool,
    ToolCommand, ToolOutcome, ToolStack, ToolStep,
};
pub use tools::{LeftDragMode, SelectTool};
pub use units::{DisplayUnits, UnitsHandle};
pub use view::{ScreenPoint, ViewportSize};
pub use workspace::{PanelToggleEntry, WorkspaceHandle};
pub use view_history::{NamedViews, ViewHistory};
pub use view_zoom::ViewHandle;
