//! Unrouted connection count status-bar readout and click action
//! (T2.118, REQ_RUL_104, ARCH_UI_013, ARCH_CORE_003).

use egui::{RichText, Ui};
use ticad_core::snapshot::Snapshot;
use ticad_engine::command::Params;

use crate::app::ShellState;
use crate::tokens::Tokens;

/// Registry command invoked when the user clicks the unrouted count in the status bar.
pub const NEXT_UNROUTED_COMMAND: &str = "inspect.next_unrouted";

/// Read the unrouted connection count from connectivity data already attached to `snapshot`.
/// Performs no connectivity computation on the UI thread (ARCH_CORE_003).
pub fn unrouted_count_from_snapshot(snapshot: &Snapshot) -> Option<usize> {
    snapshot
        .resolved_connectivity()
        .map(|conn| conn.ratsnest.len())
}

/// Synchronize `state.status.unrouted_count` with `state.snapshot`.
/// Returns `true` if the displayed count changed.
pub fn sync_unrouted_count(state: &mut ShellState) -> bool {
    let next = state
        .snapshot
        .as_deref()
        .and_then(unrouted_count_from_snapshot);
    if state.status.unrouted_count == next {
        return false;
    }
    state.status.unrouted_count = next;
    true
}

/// Render the clickable unrouted connection count in the status bar; returns `true` when clicked.
pub fn show_unrouted_cell(ui: &mut Ui, tokens: &Tokens, count: usize) -> bool {
    let unrouted_text = crate::tr!(
        "status-unrouted",
        context: "Number of unrouted nets shown in the status bar",
        count = count
    );
    let color = if count > 0 {
        tokens.fg_text
    } else {
        tokens.fg_inactive
    };
    let button = egui::Button::new(
        RichText::new(&unrouted_text)
            .font(tokens.text_small.clone())
            .color(color),
    )
    .frame(false);
    let resp = ui
        .add(button)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    crate::a11y::label_response(&resp, egui::accesskit::Role::Button, &unrouted_text);
    resp.clicked()
}

/// Handle a click on the status-bar unrouted connection count by running the next-unrouted command.
pub fn on_unrouted_clicked(state: &mut ShellState) {
    state.send_command(NEXT_UNROUTED_COMMAND, Params::new());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use ticad_engine::Engine;
    use ticad_model::Board;

    #[test]
    fn unrouted_count_from_snapshot_returns_none_without_connectivity() {
        let snap = Snapshot::new(1, Arc::new(Board::default()));
        assert_eq!(unrouted_count_from_snapshot(&snap), None);
    }

    #[test]
    fn unrouted_count_from_snapshot_reads_connectivity_part() {
        let pcb = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "")
  (net 1 "SIG")
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-1") (at 10 10)
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "SIG") (uuid "pad-1")))
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-2") (at 20 10)
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "SIG") (uuid "pad-2")))
)"#;
        let dir = std::env::temp_dir().join(format!("ticad-ui-status-unrouted-unit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("unit.kicad_pcb");
        std::fs::write(&path, pcb).unwrap();

        let mut eng = Engine::new();
        eng.open(&path).unwrap();
        let _ = eng.connectivity().unwrap();
        let snap = eng.snapshot().unwrap();
        assert_eq!(unrouted_count_from_snapshot(&snap), Some(1));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
