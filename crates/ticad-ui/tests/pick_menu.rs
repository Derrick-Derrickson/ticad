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
  (segment (start 10 15) (end 30 15) (width 0.5) (layer "F.Cu") (net 1) (uuid "trk-fcu-1"))
  (segment (start 20 5) (end 20 25) (width 0.5) (layer "F.Cu") (net 2) (uuid "trk-fcu-2"))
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
    let popup_rect = shell
        .shell
        .state
        .pick_menu
        .popup_rect()
        .expect("overlap chooser pop-up must record its screen rect");
    assert!(
        !popup_rect.contains(click_pos),
        "transient pop-up {popup_rect:?} must never cover cursor {click_pos:?}"
    );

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

    // Action 1: Select the second object via keyboard navigation (ArrowDown + Enter).
    let target_uuid = entries[1].uuid.clone();
    step_ev(&mut shell, key_event(egui::Key::ArrowDown));
    step_ev(&mut shell, key_event(egui::Key::Enter));
    assert!(
        !shell.shell.state.pick_menu.is_open(),
        "Enter must close the objects-under-cursor pop-up after Select"
    );
    assert_eq!(
        shell.shell.state.editor.selection.items(),
        &[target_uuid],
        "Select action via Enter must select the chosen object"
    );

    // Re-open and test Action 2: Zoom to an object via ArrowRight + Enter.
    shell.shell.state.send_command("inspect.under_cursor", Params::new());
    step_frame(&mut shell);
    let view_before = shell.shell.state.editor.view.clone();
    // Pan away first so Zoom measurably changes the view.
    shell.shell.state.editor.view = view_before.pan_screen(ScreenPoint::new(120.0, 80.0));
    let view_panned = shell.shell.state.editor.view.clone();
    step_ev(&mut shell, key_event(egui::Key::ArrowRight));
    step_ev(&mut shell, key_event(egui::Key::Enter));
    assert!(
        !shell.shell.state.pick_menu.is_open(),
        "Enter must close the objects-under-cursor pop-up after Zoom"
    );
    let view_after_zoom = shell.shell.state.editor.view.clone();
    assert_ne!(
        view_after_zoom.center, view_panned.center,
        "Zoom action via ArrowRight + Enter must center/frame the chosen object"
    );

    // Re-open and test Action 3: Inspect an object via ArrowLeft (wraps Select -> Inspect) + Enter.
    shell.shell.state.send_command("inspect.under_cursor", Params::new());
    step_frame(&mut shell);
    let log_len_before = shell.shell.state.log.len();
    step_ev(&mut shell, key_event(egui::Key::ArrowLeft));
    step_ev(&mut shell, key_event(egui::Key::Enter));
    assert!(
        !shell.shell.state.pick_menu.is_open(),
        "Enter must close the objects-under-cursor pop-up after Inspect"
    );
    assert!(
        shell.shell.state.log.len() > log_len_before,
        "Inspect action via ArrowLeft + Enter must produce an inspection report in the log"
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

    // Action 1: Select violation marker via Enter (focused_action defaults to Select).
    step_ev(&mut shell, key_event(egui::Key::Enter));
    assert!(
        !shell.shell.state.pick_menu.is_open(),
        "Enter must close the violations-under-cursor pop-up after Select"
    );
    assert_eq!(
        shell.shell.state.editor.selection.items(),
        &[expected_sel_id],
        "Select action via Enter must select the violation marker"
    );

    // Re-open and test Action 2: Zoom to violation via ArrowRight + Enter.
    shell.shell.state.send_command("drc.under_cursor", Params::new());
    step_frame(&mut shell);
    let view_panned = shell
        .shell
        .state
        .editor
        .view
        .pan_screen(ScreenPoint::new(150.0, 90.0));
    shell.shell.state.editor.view = view_panned.clone();
    step_ev(&mut shell, key_event(egui::Key::ArrowRight));
    step_ev(&mut shell, key_event(egui::Key::Enter));
    assert!(
        !shell.shell.state.pick_menu.is_open(),
        "Enter must close the violations-under-cursor pop-up after Zoom"
    );
    assert_ne!(
        shell.shell.state.editor.view.center, view_panned.center,
        "Zoom action via ArrowRight + Enter must center/frame the violation"
    );

    // Re-open and test Action 3: Inspect violation via ArrowLeft + Enter.
    shell.shell.state.send_command("drc.under_cursor", Params::new());
    step_frame(&mut shell);
    let log_len_before = shell.shell.state.log.len();
    step_ev(&mut shell, key_event(egui::Key::ArrowLeft));
    step_ev(&mut shell, key_event(egui::Key::Enter));
    assert!(
        !shell.shell.state.pick_menu.is_open(),
        "Enter must close the violations-under-cursor pop-up after Inspect"
    );
    assert!(
        shell.shell.state.log.len() > log_len_before,
        "Inspect action via ArrowLeft + Enter must log the violation details"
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

#[test]
fn plain_click_on_pad_or_track_over_zone_skips_chooser_and_keeps_shortcuts() {
    let tmp = TempDirGuard::new("no_false_overlap");
    let pcb = tmp.path().join("board.kicad_pcb");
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
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-1") (at 10 10)
    (property "Reference" "R1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND") (uuid "pad-1"))
    (pad "2" smd rect (at 3 0) (size 1 1) (layers "F.Cu") (net 2 "VCC") (uuid "pad-2")))
  (segment (start 5 20) (end 30 20) (width 0.5) (layer "F.Cu") (net 2) (uuid "trk-vcc"))
  (zone (net 1) (net_name "GND") (layer "F.Cu") (uuid "zone-gnd") (name "Z_GND")
    (connect_pads (clearance 0.2))
    (min_thickness 0.2)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.4))
    (polygon (pts (xy 2 2) (xy 38 2) (xy 38 28) (xy 2 28))))
)
"#,
    )
    .expect("write pad/zone board");
    let mut shell =
        HeadlessShell::new(Some(pcb.clone()), [900, 650]).expect("headless shell starts");
    {
        let km_handle = shell
            .shell
            .state
            .keymap_handle()
            .expect("keymap handle");
        let mut km = km_handle.lock();
        km.bind(
            ticad_edit::keymap::Context::Canvas,
            ticad_edit::keymap::KeySequence::parse("K").unwrap(),
            "view.toggle_units",
        )
        .expect("bind K");
    }
    let r = ticad_dsl::exec_line(&mut &shell.shell.state.handle, "zone.fill Z_GND")
        .expect("exec zone.fill");
    assert!(!r.reply.is_error, "zone.fill failed: {}", r.reply.text);
    shell.shell.state.poll_changes();

    shell.render_initial();
    let canvas_rect = shell.regions().canvas.expect("canvas region");

    // 1. Plain click on footprint pad-1: must NOT open overlap chooser, must select pad-1,
    // and canvas shortcut 'M' must work immediately.
    let pad_pos = board_to_egui_pos(&shell, canvas_rect, Point::mm(10.0, 10.0));
    step_ev(&mut shell, egui::Event::PointerMoved(pad_pos));
    step_ev(
        &mut shell,
        egui::Event::PointerButton {
            pos: pad_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
    );
    step_ev(
        &mut shell,
        egui::Event::PointerButton {
            pos: pad_pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
    );
    step_frame(&mut shell);
    assert!(
        !shell.shell.state.pick_menu.is_open(),
        "plain click on a footprint pad must not open the overlap chooser"
    );
    assert_eq!(
        shell.shell.state.editor.selection.items(),
        &["pad-1".to_string()],
        "plain click on a pad must select the pad"
    );
    let units_before = shell.shell.state.status.units;
    step_ev(&mut shell, key_event(egui::Key::K));
    assert_ne!(
        shell.shell.state.status.units, units_before,
        "canvas shortcut (M) after clicking a pad must work instead of being swallowed"
    );

    // 2. Plain click on track over filled zone: must NOT open overlap chooser, must select track,
    // and canvas shortcut 'M' must work immediately.
    let trk_pos = board_to_egui_pos(&shell, canvas_rect, Point::mm(20.0, 20.0));
    step_ev(&mut shell, egui::Event::PointerMoved(trk_pos));
    step_ev(
        &mut shell,
        egui::Event::PointerButton {
            pos: trk_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
    );
    step_ev(
        &mut shell,
        egui::Event::PointerButton {
            pos: trk_pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
    );
    step_frame(&mut shell);
    assert!(
        !shell.shell.state.pick_menu.is_open(),
        "plain click on a track over a filled zone must not open the overlap chooser"
    );
    assert_eq!(
        shell.shell.state.editor.selection.items(),
        &["trk-vcc".to_string()],
        "plain click on a track over a zone must select the track"
    );
    let units_before_trk = shell.shell.state.status.units;
    step_ev(&mut shell, key_event(egui::Key::K));
    assert_ne!(
        shell.shell.state.status.units, units_before_trk,
        "canvas shortcut (M) after clicking a track over a zone must work"
    );
}

#[test]
fn plain_click_on_via_or_routed_pad_skips_chooser_and_keeps_shortcuts() {
    let tmp = TempDirGuard::new("via_and_routed_pad");
    let pcb = tmp.path().join("board.kicad_pcb");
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
  (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "edge-1"))
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-1") (at 10 10)
    (property "Reference" "R1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND") (uuid "pad-1")))
  (segment (start 10 10) (end 25 10) (width 0.4) (layer "F.Cu") (net 1) (uuid "trk-1"))
  (via (at 25 10) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "via-1"))
)
"#,
    )
    .expect("write via/routed-pad board");
    let mut shell =
        HeadlessShell::new(Some(pcb.clone()), [900, 650]).expect("headless shell starts");
    {
        let km_handle = shell
            .shell
            .state
            .keymap_handle()
            .expect("keymap handle");
        let mut km = km_handle.lock();
        km.bind(
            ticad_edit::keymap::Context::Canvas,
            ticad_edit::keymap::KeySequence::parse("K").unwrap(),
            "view.toggle_units",
        )
        .expect("bind K");
    }

    shell.render_initial();
    let canvas_rect = shell.regions().canvas.expect("canvas region");

    // 1. Plain click on a routed pad (track ending at its centre): must NOT open chooser,
    // must select the pad, and 'M' must work immediately.
    let pad_pos = board_to_egui_pos(&shell, canvas_rect, Point::mm(10.0, 10.0));
    step_ev(&mut shell, egui::Event::PointerMoved(pad_pos));
    step_ev(
        &mut shell,
        egui::Event::PointerButton {
            pos: pad_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
    );
    step_ev(
        &mut shell,
        egui::Event::PointerButton {
            pos: pad_pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
    );
    step_frame(&mut shell);
    assert!(
        !shell.shell.state.pick_menu.is_open(),
        "plain click on a routed pad must not open the overlap chooser"
    );
    assert_eq!(
        shell.shell.state.editor.selection.items(),
        &["pad-1".to_string()],
        "plain click on a routed pad must select the pad"
    );
    let units_before_pad = shell.shell.state.status.units;
    step_ev(&mut shell, key_event(egui::Key::K));
    assert_ne!(
        shell.shell.state.status.units, units_before_pad,
        "canvas shortcut (M) after clicking a routed pad must work"
    );

    // 2. Plain click on a via (track ending at its centre): must NOT open chooser,
    // must select the via, and 'M' must work immediately.
    let via_pos = board_to_egui_pos(&shell, canvas_rect, Point::mm(25.0, 10.0));
    step_ev(&mut shell, egui::Event::PointerMoved(via_pos));
    step_ev(
        &mut shell,
        egui::Event::PointerButton {
            pos: via_pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
    );
    step_ev(
        &mut shell,
        egui::Event::PointerButton {
            pos: via_pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
    );
    step_frame(&mut shell);
    assert!(
        !shell.shell.state.pick_menu.is_open(),
        "plain click on a via with a track ending on it must not open the overlap chooser"
    );
    assert_eq!(
        shell.shell.state.editor.selection.items(),
        &["via-1".to_string()],
        "plain click on a via must select the via"
    );
    let units_before_via = shell.shell.state.status.units;
    step_ev(&mut shell, key_event(egui::Key::K));
    assert_ne!(
        shell.shell.state.status.units, units_before_via,
        "canvas shortcut (M) after clicking a via must work"
    );
}

#[test]
fn marker_status_message_has_no_bracket_code() {
    use ticad_drc::{Severity, ViolationKey, ViolationState};
    use ticad_engine::markers::Marker;
    use ticad_model::LayerId;
    use ticad_ui::canvas::pick_menu::ViolationEntry;

    ticad_ui::i18n::set_locale("en");
    for (sev, expected_word) in [
        (Severity::Error, "Error"),
        (Severity::Warning, "Warning"),
        (Severity::Ignore, "Ignore"),
    ] {
        let m = Marker {
            key: ViolationKey {
                check: "shorting_items",
                item_uuids: vec!["trk-1".into()],
                layer: Some(LayerId::F_CU),
            },
            kind: "shorting_items",
            rule: String::new(),
            severity: sev,
            state: ViolationState::Open,
            pos: Point::mm(5.0, 5.0),
            boxes: vec![],
            layer: Some(LayerId::F_CU),
            items: vec!["track [SIG_A] F.Cu (0, 0)->(10, 0) w0.25 mm".into()],
            required: None,
            actual: None,
        };
        let entry = ViolationEntry::from_marker(&m);
        assert!(
            !entry.label.contains('[') && !entry.label.contains(']'),
            "marker label must not contain bracket code like [ERR]: {:?}",
            entry.label
        );
        assert!(
            entry.label.starts_with(expected_word),
            "marker label must start with severity word {expected_word:?}: {:?}",
            entry.label
        );
        assert!(
            entry.label.contains("Shorting Items") && !entry.label.contains("shorting_items"),
            "marker label must use display title 'Shorting Items': {:?}",
            entry.label
        );
        assert!(
            entry.detail.contains('–') && !entry.detail.contains("->"),
            "marker detail must use '–' instead of '->': {:?}",
            entry.detail
        );
    }
}
