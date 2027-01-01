//! Dockable panel trait and registration metadata (ARCH_UI_002, REQ_UI_189, UIG-019 to UIG-021).
//!
//! Later tasks implement [`Panel`] in their own submodules and register them with
//! [`crate::workspace::Workspace`] or [`crate::app::Shell::add_panel`] without editing `app.rs`
//! or `workspace.rs`.

pub mod analysis;
pub mod console;
pub mod constraints;
pub mod design_status;
pub mod eco_review;

use crate::app::ShellState;

pub mod history;
pub mod history_versions;
pub mod jobs;
pub mod layers;
pub mod library;
pub mod library_filter;
pub mod model_paths;
pub mod net_stats;
pub mod nets;
pub mod nets_actions;
pub mod object_list;
pub mod overview;
pub mod padstack_editor;
pub mod project;
pub mod properties;
pub mod query_builder;
pub mod route_settings;
pub mod search;
pub mod select_filter;
pub mod unplaced;
pub mod violations;
pub mod violations_actions;

/// A dockable panel that later tasks register without editing `app.rs` or `workspace.rs` (ARCH_UI_002).
pub trait Panel {
    /// Stable panel identifier used in saved layouts and `panel.show <id>` (UIG-021).
    fn id(&self) -> &str;

    /// Title-case noun title shown on tabs, floating window titles, and View > Panels (UIG-021).
    fn title(&self) -> String;

    /// Draw the panel's contents.
    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState);

    /// Optional downcast hook for typed panel inspection.
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }

    /// Optional mutable downcast hook for typed panel inspection.
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        None
    }

    /// Optional minimum height when docked in the bottom dock band.
    fn min_bottom_dock_height(&self) -> Option<f32> {
        None
    }
}

/// Which edge (or center) of the workspace a panel is docked to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DockEdge {
    Leading,
    Trailing,
    Top,
    Bottom,
    Center,
}

/// Maximum number of panels in a single tab group (UIG-020).
pub const MAX_PANELS_PER_TAB_GROUP: usize = 5;

/// Default placement recorded when a panel is registered, used by `workspace.reset` (REQ_UI_191).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DefaultPlacement {
    pub edge: DockEdge,
    /// Optional tab group index within `edge`; panels sharing `(edge, Some(group))` are tabbed together.
    pub tab_group: Option<usize>,
    pub visible: bool,
}

impl DefaultPlacement {
    /// Docked and visible on `edge` in its own default slot.
    pub fn docked(edge: DockEdge) -> Self {
        Self {
            edge,
            tab_group: None,
            visible: true,
        }
    }

    /// Hidden by default, restoring to `edge` when shown.
    pub fn hidden(edge: DockEdge) -> Self {
        Self {
            edge,
            tab_group: None,
            visible: false,
        }
    }

    /// Group this panel into a shared tab group on its default edge (UIG-020: max 5 per group).
    pub fn with_tab_group(mut self, group: usize) -> Self {
        self.tab_group = Some(group);
        self
    }
}

/// Entry for View > Panels toggles generated from panel registration (UIG-021).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PanelToggle {
    pub id: String,
    pub title: String,
    pub visible: bool,
}
