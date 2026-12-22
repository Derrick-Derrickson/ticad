//! DRC violation marker overlay provider (ARCH_REND_004, UIG-061, UIG-133).

use super::{CursorReadoutHandle, DEFAULT_PROVIDER_BUDGET, OverlayProvider};
use ticad_core::Snapshot;
use ticad_edit::overlays::markers::build_marker_overlay_with_budget_and_scale;
use ticad_edit::state::EditorState;
use ticad_render::View;
use ticad_render::overlay::OverlayList;

/// Overlay provider that draws DRC violation markers from the current snapshot's check results.
#[derive(Clone, Debug, Default)]
pub struct MarkersProvider {
    budget: usize,
    readout: Option<CursorReadoutHandle>,
}

impl MarkersProvider {
    /// Create a marker overlay provider with [`DEFAULT_PROVIDER_BUDGET`].
    pub fn new() -> Self {
        Self {
            budget: DEFAULT_PROVIDER_BUDGET,
            readout: None,
        }
    }

    /// Create a marker overlay provider that reads UI scale from `readout`.
    pub fn with_readout_handle(readout: CursorReadoutHandle) -> Self {
        Self {
            budget: DEFAULT_PROVIDER_BUDGET,
            readout: Some(readout),
        }
    }

    /// Create a marker overlay provider with an explicit primitive budget.
    pub fn with_budget(budget: usize) -> Self {
        Self {
            budget,
            readout: None,
        }
    }
}

impl OverlayProvider for MarkersProvider {
    fn build(&self, snapshot: &Snapshot, editor: &EditorState, view: &View, out: &mut OverlayList) {
        if let Some(v) = snapshot.violations() {
            crate::latency::record_ui_item_visit(v.len().min(self.budget));
        }
        let ui_scale = self
            .readout
            .as_ref()
            .map_or(1.0, |h| h.get().canvas_scale.max(crate::scale::MIN_SCALE_FACTOR));
        build_marker_overlay_with_budget_and_scale(
            snapshot,
            editor,
            view,
            self.budget,
            ui_scale,
            out,
        );
    }
}
