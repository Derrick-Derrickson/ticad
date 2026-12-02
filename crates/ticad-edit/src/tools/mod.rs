//! Interactive headless tools built on [`crate::tool::Tool`].

pub mod select;

pub use select::{
    register_select_prefs, LeftDragMode, SelectTool, PREF_DRAG_UNSELECTED, PREF_LEFT_DRAG_MODE,
};
