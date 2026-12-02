//! Editing commands: the command registry (stable IDs, specs as plain data, typed parameters).

pub mod appearance;
pub mod appearance_cmds;
pub mod canvas_theme;
pub mod commands;
pub mod context;
pub mod grid;
pub mod group_scope;
pub mod keymap;
pub mod language;
pub mod lint;
pub mod menu;
pub mod palette;
pub mod params;
pub mod prefs;
pub mod pick;
pub mod props;
pub mod query;
pub mod registry;
pub mod repeat;
pub mod selection;
pub mod state;
pub mod theme;
pub mod tl;
pub mod tool;
pub mod tools;
pub mod units;
pub mod view;

pub use language::{parse_language, LanguageHandle, SUPPORTED_LANGUAGES};
pub use menu::{MenuModel, Node, ToolbarModel};
pub use context::{context_menu, tooltip, ContextMenu, ContextMenuItem, ContextSpec, SelectionState, Tooltip};
pub use params::{ParamSpec, ParamType};
pub use pick::{pick, Candidate, Filter};
pub use query::{Query, QueryError, QueryFilter, QueryFilterHandle, SelectionHandle};
pub use registry::{CommandSpec, Handler, Registry};
pub use repeat::{RecordedCommand, RepeatState};
pub use selection::{Selection, SelectionChanged, SelectionFilter, SelectionListener};
pub use state::{EditorState, RuleMode, ViewState};
pub use theme::{ThemeHandle, ThemePreference};
pub use tool::{
    Input, Key, Modifiers, MouseButton, Overlay, OverlayColor, OverlayPrimitive, Schema, Tool,
    ToolCommand, ToolOutcome, ToolStack, ToolStep,
};
pub use tools::{LeftDragMode, SelectTool};
pub use units::{DisplayUnits, UnitsHandle};
pub use view::{ScreenPoint, ViewportSize};
