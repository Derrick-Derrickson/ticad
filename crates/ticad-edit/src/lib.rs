//! Editing commands: the command registry (stable IDs, specs as plain data, typed parameters).

pub mod appearance;
pub mod canvas_theme;
pub mod commands;
pub mod context;
pub mod group_scope;
pub mod lint;
pub mod menu;
pub mod palette;
pub mod params;
pub mod registry;
pub mod tl;
pub mod units;

pub use menu::{MenuModel, Node, ToolbarModel};
pub use context::{context_menu, tooltip, ContextMenu, ContextMenuItem, ContextSpec, SelectionState, Tooltip};
pub use params::{ParamSpec, ParamType};
pub use registry::{CommandSpec, Handler, Registry};
pub use units::{DisplayUnits, UnitsHandle};
