//! Editing commands: the command registry (stable IDs, specs as plain data, typed parameters).

pub mod appearance;
pub mod commands;
pub mod context;
pub mod group_scope;
pub mod keymap;
pub mod lint;
pub mod menu;
pub mod palette;
pub mod params;
pub mod registry;
pub mod state;
pub mod tl;
pub mod tool;
pub mod units;

pub use menu::{MenuModel, Node, ToolbarModel};
pub use context::{context_menu, tooltip, ContextMenu, ContextMenuItem, ContextSpec, SelectionState, Tooltip};
pub use params::{ParamSpec, ParamType};
pub use registry::{CommandSpec, Handler, Registry};
pub use state::{EditorState, RuleMode, Selection, ViewState};
pub use tool::{
    Input, Key, Modifiers, MouseButton, Overlay, OverlayColor, OverlayPrimitive, Schema, Tool,
    ToolCommand, ToolOutcome, ToolStack, ToolStep,
};
pub use units::{DisplayUnits, UnitsHandle};
