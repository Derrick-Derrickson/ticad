//! Acceptance tests for T2.151: overlap chooser and under-cursor pop-ups
//! (`REQ_UI_108`, `REQ_UI_134`, `REQ_UI_135`, `UIG-054`).

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;
use ticad_edit::view::{ScreenPoint, ViewportSize};
use ticad_engine::command::Params;
use ticad_model::{to_mm, Point};
use ticad_render::overlay::OverlayList;
use ticad_ui::app::HeadlessShell;
use ticad_ui::canvas::pick_menu::PickMenuMode;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad-ui-pick-menu-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn key_event(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

fn step_frame(shell: &mut HeadlessShell) {
    shell.step_inputs(Vec::new(), Duration::from_millis(16));
}

fn step_ev(shell: &mut HeadlessShell, ev: egui::Event) {
    shell.step_input(ev, Duration::from_millis(16));
}

fn write_overlapping_board(pcb: &Path) {
    std::fs::write(
        pcb,
        r#"(kicad_pcb (version 20240108) (generator "ticad-test")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "GND")
  (net 2 "VCC")
  (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "edge-1"))
  (segment (start 10 15) (end 30 15) (width 0.5) (layer "F.Cu") (net 1) (uuid "trk-fcu"))
  (segment (start 20 5) (end 20 25) (width 0.5) (layer "B.Cu") (net 2) (uuid "trk-bcu"))
  (via (at 20 15) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "via-1"))
)
"#,
    )
    .expect("write overlapping board");
}

fn board_to_egui_pos(shell: &HeadlessShell, canvas_rect: egui::Rect, pt: Point) -> egui::Pos2 {
    let vp = ViewportSize::new(canvas_rect.width() as f64, canvas_rect.height() as f64);
    let sp = shell.shell.state.editor.view.board_to_screen(pt, vp);
    egui::pos2(canvas_rect.min.x + sp.x as f32, canvas_rect.min.y + sp.y as f32)
}

// req: REQ_UI_108
#[test]
fn req_ui_108_candidate_list_with_hover_preview() {
    let tmp = TempDirGuard::new("req108");
    let pcb = tmp.path().join("board.kicad_pcb");
    write_overlapping_board(&pcb);
    let mut shell = HeadlessShell::new(Some(pcb.clone()), [900, 650]).expect("headless shell starts");

    shell.render_initial();
    let canvas_rect = shell.regions().canvas.expect("canvas region");
    let overlap_pt = Point::mm(20.0, 15.0);
    let click_pos = board_to_egui_pos(&shell, canvas_rect, overlap_pt);

    // Click at the overlapping objects with the Select tool active.
    step_ev(&mut shell, egui::Event::PointerMoved(click_pos));
    step_ev(
        &mut shell,
        egui::Event::PointerButton {
            pos: click_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
    );
    step_ev(
        &mut shell,
        egui::Event::PointerButton {
            pos: click_pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
    );

    assert!(
        shell.shell.state.pick_menu.is_open(),
        "overlap chooser pop-up must open when multiple candidates lie under the click"
    );
    assert_eq!(
        shell.shell.state.pick_menu.mode(),
        Some(PickMenuMode::OverlapChooser)
    );
    let entries = shell.shell.state.pick_menu.object_entries().to_vec();
    assert!(
        entries.len() >= 2,
        "expected >= 2 overlapping candidates, got {}",
        entries.len()
    );

    // Verify pop-up is positioned as a transient overlay that never covers the cursor (UIG-054).
    if let Some(popup_rect) = shell.shell.state.pick_menu.popup_rect() {
        assert!(
            !popup_rect.contains(click_pos),
            "transient pop-up {popup_rect:?} must never cover cursor {click_pos:?}"
        );
    }

    // Hover / keyboard-navigate to the second candidate and verify hover preview changes.
    let snap = shell.shell.state.snapshot.clone().expect("snapshot");
    let mut ov0 = OverlayList::new();
    shell.shell.state.pick_menu.preview_overlay(&snap.board, &mut ov0);
    assert!(
        !ov0.is_empty(),
        "hover preview must emit overlay primitives for the focused candidate"
    );

    step_ev(&mut shell, key_event(egui::Key::ArrowDown));
    assert_eq!(
        shell.shell.state.pick_menu.focused_index(),
        1,
        "ArrowDown must move focus to the second candidate"
    );

    let mut ov1 = OverlayList::new();
    shell.shell.state.pick_menu.preview_overlay(&snap.board, &mut ov1);
    assert!(
        !ov1.is_empty(),
        "hover preview must emit overlay primitives for the second candidate"
    );
    assert_ne!(
        ov0.primitives, ov1.primitives,
        "hover preview must differ between distinct overlapping candidates"
    );

    // Confirming with Enter selects that candidate and closes the pop-up.
    let expected_uuid = entries[1].uuid.clone();
    step_ev(&mut shell, key_event(egui::Key::Enter));
    assert!(
        !shell.shell.state.pick_menu.is_open(),
        "Enter must close the overlap chooser"
    );
    assert_eq!(
        shell.shell.state.editor.selection.items(),
        &[expected_uuid],
        "Enter must select the focused candidate"
    );
}

// req: REQ_UI_134
#[test]
fn req_ui_134_objects_under_cursor_popup_actions() {
    let tmp = TempDirGuard::new("req134");
    let pcb = tmp.path().join("board.kicad_pcb");
    write_overlapping_board(&pcb);
    let mut shell = HeadlessShell::new(Some(pcb.clone()), [900, 650]).expect("headless shell starts");

    shell.render_initial();
    let canvas_rect = shell.regions().canvas.expect("canvas region");
    let overlap_pt = Point::mm(20.0, 15.0);
    let cursor_pos = board_to_egui_pos(&shell, canvas_rect, overlap_pt);

    // Aim cursor at the overlapping objects and invoke `inspect.under_cursor`.
    step_ev(&mut shell, egui::Event::PointerMoved(cursor_pos));
    shell.shell.state.send_command("inspect.under_cursor", Params::new());
    step_frame(&mut shell);

    assert!(
        shell.shell.state.pick_menu.is_open(),
        "inspect.under_cursor must open the objects-under-cursor pop-up"
    );
    assert_eq!(
        shell.shell.state.pick_menu.mode(),
        Some(PickMenuMode::ObjectsUnderCursor)
    );
    let entries = shell.shell.state.pick_menu.object_entries().to_vec();
    assert!(
        entries.len() >= 2,
        "objects-under-cursor pop-up must list all objects under cursor, got {}",
        entries.len()
    );

    // Action 1: Select the second object.
    let target_uuid = entries[1].uuid.clone();
    shell.shell.state.trigger_pick_menu_object_select(&target_uuid);
    step_frame(&mut shell);
    assert_eq!(
        shell.shell.state.editor.selection.items(),
        &[target_uuid],
        "Select action must select the chosen object"
    );

    // Re-open and test Action 2: Zoom to an object.
    shell.shell.state.send_command("inspect.under_cursor", Params::new());
    step_frame(&mut shell);
    let view_before = shell.shell.state.editor.view.clone();
    // Pan away first so Zoom measurably changes the view.
    shell.shell.state.editor.view = view_before.pan_screen(ScreenPoint::new(120.0, 80.0));
    let view_panned = shell.shell.state.editor.view.clone();
    shell.shell.state.trigger_pick_menu_object_zoom(&entries[0].uuid);
    step_frame(&mut shell);
    let view_after_zoom = shell.shell.state.editor.view.clone();
    assert_ne!(
        view_after_zoom.center, view_panned.center,
        "Zoom action must center/frame the chosen object"
    );

    // Re-open and test Action 3: Inspect an object.
    shell.shell.state.send_command("inspect.under_cursor", Params::new());
    step_frame(&mut shell);
    let log_len_before = shell.shell.state.log.len();
    shell.shell.state.trigger_pick_menu_object_inspect(&entries[0].uuid);
    step_frame(&mut shell);
    assert!(
        shell.shell.state.log.len() > log_len_before,
        "Inspect action must produce an inspection report in the log"
    );

    // Escape closes the pop-up cleanly.
    shell.shell.state.send_command("inspect.under_cursor", Params::new());
    step_frame(&mut shell);
    assert!(shell.shell.state.pick_menu.is_open());
    step_ev(&mut shell, key_event(egui::Key::Escape));
    assert!(
        !shell.shell.state.pick_menu.is_open(),
        "Escape must close the objects-under-cursor pop-up"
    );
}

// req: REQ_UI_135
#[test]
fn req_ui_135_violations_under_cursor_popup_actions() {
    let tmp = TempDirGuard::new("req135");
    let pcb = tmp.path().join("board.kicad_pcb");
    // Create two tracks on F.Cu that violate clearance at (15mm, 10mm) and run DRC.
    std::fs::write(
        &pcb,
        r#"(kicad_pcb (version 20240108) (generator "ticad-test")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "GND")
  (net 2 "VCC")
  (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "edge-1"))
  (segment (start 10 10) (end 20 10) (width 0.25) (layer "F.Cu") (net 1) (uuid "trk-gnd"))
  (segment (start 10 10.30) (end 20 10.30) (width 0.25) (layer "F.Cu") (net 2) (uuid "trk-vcc"))
)
"#,
    )
    .expect("write drc board");
    let mut shell = HeadlessShell::new(Some(pcb.clone()), [900, 650]).expect("headless shell starts");
    let r = ticad_dsl::exec_line(&mut &shell.shell.state.handle, "check.drc").expect("exec tl");
    assert!(!r.reply.is_error, "check.drc failed: {}", r.reply.text);
    shell.shell.state.poll_changes();

    shell.render_initial();
    let canvas_rect = shell.regions().canvas.expect("canvas region");

    // Locate the first marker from the snapshot.
    let snap = shell.shell.state.snapshot.clone().expect("snapshot");
    let markers = ticad_engine::markers::from_snapshot(&snap).expect("marker store on snapshot");
    let first_marker = markers.iter().next().expect("at least one DRC marker");
    let marker_pt = first_marker.pos;
    let marker_key_str = first_marker.key.to_string();
    let expected_sel_id = ticad_edit::overlays::markers::marker_selection_id(&first_marker.key);
    let cursor_pos = board_to_egui_pos(&shell, canvas_rect, marker_pt);

    step_ev(&mut shell, egui::Event::PointerMoved(cursor_pos));
    shell.shell.state.send_command("drc.under_cursor", Params::new());
    step_frame(&mut shell);

    assert!(
        shell.shell.state.pick_menu.is_open(),
        "drc.under_cursor must open the violations-under-cursor pop-up"
    );
    assert_eq!(
        shell.shell.state.pick_menu.mode(),
        Some(PickMenuMode::ViolationsUnderCursor)
    );
    let v_entries = shell.shell.state.pick_menu.violation_entries().to_vec();
    assert!(
        !v_entries.is_empty(),
        "violations-under-cursor pop-up must list violations at ({}mm, {}mm)",
        to_mm(marker_pt.x),
        to_mm(marker_pt.y)
    );

    // Action 1: Select violation marker.
    shell.shell.state.trigger_pick_menu_violation_select(&expected_sel_id);
    step_frame(&mut shell);
    assert_eq!(
        shell.shell.state.editor.selection.items(),
        &[expected_sel_id],
        "Select action must select the violation marker"
    );

    // Action 2: Zoom to violation.
    let view_panned = shell
        .shell
        .state
        .editor
        .view
        .pan_screen(ScreenPoint::new(150.0, 90.0));
    shell.shell.state.editor.view = view_panned.clone();
    shell.shell.state.trigger_pick_menu_violation_zoom(&marker_key_str);
    step_frame(&mut shell);
    assert_ne!(
        shell.shell.state.editor.view.center, view_panned.center,
        "Zoom action must center/frame the violation"
    );

    // Action 3: Inspect violation.
    let log_len_before = shell.shell.state.log.len();
    shell.shell.state.trigger_pick_menu_violation_inspect(&v_entries[0].key);
    step_frame(&mut shell);
    assert!(
        shell.shell.state.log.len() > log_len_before,
        "Inspect action must log the violation details"
    );

    // Escape closes the pop-up cleanly.
    shell.shell.state.send_command("drc.under_cursor", Params::new());
    step_frame(&mut shell);
    assert!(shell.shell.state.pick_menu.is_open());
    step_ev(&mut shell, key_event(egui::Key::Escape));
    assert!(
        !shell.shell.state.pick_menu.is_open(),
        "Escape must close the violations-under-cursor pop-up"
    );
}
