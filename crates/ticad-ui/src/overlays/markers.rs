//! DRC violation marker overlay provider (ARCH_REND_004, UIG-061, UIG-133).

use super::{DEFAULT_PROVIDER_BUDGET, OverlayProvider};
use ticad_core::Snapshot;
use ticad_edit::overlays::markers::build_marker_overlay_with_budget;
use ticad_edit::state::EditorState;
use ticad_render::View;
use ticad_render::overlay::OverlayList;

/// Overlay provider that draws DRC violation markers from the current snapshot's check results.
#[derive(Clone, Copy, Debug, Default)]
pub struct MarkersProvider {
    budget: usize,
}

impl MarkersProvider {
    /// Create a marker overlay provider with [`DEFAULT_PROVIDER_BUDGET`].
    pub fn new() -> Self {
        Self {
            budget: DEFAULT_PROVIDER_BUDGET,
        }
    }

    /// Create a marker overlay provider with an explicit primitive budget.
    pub fn with_budget(budget: usize) -> Self {
        Self { budget }
    }
}

impl OverlayProvider for MarkersProvider {
    fn build(&self, snapshot: &Snapshot, editor: &EditorState, view: &View, out: &mut OverlayList) {
        if let Some(v) = snapshot.violations() {
            crate::latency::record_ui_item_visit(v.len().min(self.budget));
        }
        build_marker_overlay_with_budget(snapshot, editor, view, self.budget, out);
    }
}
