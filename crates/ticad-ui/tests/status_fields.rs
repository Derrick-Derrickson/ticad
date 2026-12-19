use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use ticad_edit::origin::PREF_Y_AXIS_DIRECTION;
use ticad_engine::command::Params;
use ticad_model::numeric::LengthUnit;
use ticad_model::units::Point;
use ticad_ui::app::HeadlessShell;
use ticad_ui::status_fields::{
    format_relative_readout, polar_radius_and_angle, set_polar_coords_enabled, PREF_POLAR_COORDS,
};
use ticad_ui::widgets::fields::{format_angle_readout, format_length_readout};

const TEST_PCB: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (gr_rect (start 0 0) (end 60 40) (stroke (width 0.1)) (layer "Edge.Cuts") (uuid "edge-1"))
)
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad-ui-status-fields-{name}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn wait_for_text(
    shell: &mut HeadlessShell,
    needle: &str,
    timeout: Duration,
    t_ms: &mut u64,
) -> String {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        shell.shell.state.poll_changes();
        *t_ms += 25;
        shell.step_input(
            egui::Event::PointerMoved(egui::pos2(10.0, 10.0)),
            Duration::from_millis(*t_ms),
        );
        let texts = shell.visible_strings().join("\n");
        if texts.contains(needle) {
            return texts;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    shell.visible_strings().join("\n")
}

// req: REQ_UI_073
#[test]
fn req_ui_073_status_bar_position_relative_grid_zoom_layer() {
    let tmp = TempDir::new("req-073");
    let board_path = tmp.0.join("board.kicad_pcb");
    std::fs::write(&board_path, TEST_PCB).unwrap();

    let mut shell =
        HeadlessShell::new(Some(board_path), [1280, 800]).expect("headless shell starts");
    shell.render_initial();

    let canvas = shell
        .regions()
        .canvas
        .expect("canvas region should be present");
    let center = canvas.center();

    // Move pointer onto the canvas: cursor and relative delta must update in the frame.
    let mut t_ms = 16u64;
    shell.step_input(
        egui::Event::PointerMoved(center),
        Duration::from_millis(t_ms),
    );
    t_ms += 16;
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(center.x + 20.0, center.y - 12.0)),
        Duration::from_millis(t_ms),
    );

    let cursor_pt = shell
        .shell
        .state
        .status
        .cursor
        .expect("cursor readout must be populated after pointer move");
    let delta_pt = shell
        .shell
        .state
        .status
        .delta
        .expect("relative delta readout must be populated after pointer move");
    assert_eq!(
        delta_pt, cursor_pt,
        "with default relative origin (0, 0), delta should equal cursor position"
    );

    let visible = shell.visible_strings();
    let joined = visible.join("\n");

    let expected_x = format_length_readout(cursor_pt.x, LengthUnit::Mm);
    let expected_y = format_length_readout(cursor_pt.y, LengthUnit::Mm);
    assert!(
        joined.contains(&expected_x) && joined.contains(&expected_y),
        "status bar must show cursor X/Y ({expected_x}, {expected_y}): {joined}"
    );
    assert!(
        joined.contains("dX:") && joined.contains("dY:") && joined.contains("D:"),
        "status bar must show Cartesian relative readout (dX, dY, D): {joined}"
    );
    assert!(
        joined.contains("Grid: 1.0000 mm"),
        "status bar must show active grid: {joined}"
    );
    assert!(
        joined.contains('%'),
        "status bar must show zoom percentage: {joined}"
    );
    assert!(
        visible.iter().any(|s| s == "F.Cu"),
        "status bar must show active layer F.Cu: {joined}"
    );
    assert!(
        visible.iter().any(|s| s == "mm"),
        "status bar must show unit system mm: {joined}"
    );
    assert!(
        visible.iter().any(|s| s == "Select"),
        "status bar must show active tool Select: {joined}"
    );

    // Verify guide order (UIG-015): cursor -> delta -> grid -> zoom -> layer -> units -> mode.
    let pos_cursor = visible.iter().position(|s| s.starts_with("X: ")).unwrap();
    let pos_delta = visible.iter().position(|s| s.starts_with("dX: ")).unwrap();
    let pos_grid = visible.iter().position(|s| s.starts_with("Grid: ")).unwrap();
    let pos_zoom = visible.iter().position(|s| s.ends_with('%')).unwrap();
    let pos_layer = visible.iter().position(|s| s == "F.Cu").unwrap();
    let pos_units = visible.iter().position(|s| s == "mm").unwrap();
    let pos_mode = visible.iter().position(|s| s == "Select").unwrap();
    assert!(
        pos_cursor < pos_delta
            && pos_delta < pos_grid
            && pos_grid < pos_zoom
            && pos_zoom < pos_layer
            && pos_layer < pos_units
            && pos_units < pos_mode,
        "status bar fields out of guide order: {visible:?}"
    );

    // Set relative origin to (10 mm, 5 mm) and verify delta updates relative to it.
    shell
        .shell
        .state
        .editor
        .relative_origin()
        .set(Point::mm(10.0, 5.0));
    t_ms += 16;
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(center.x + 20.0, center.y - 12.0)),
        Duration::from_millis(t_ms),
    );
    let updated_cursor = shell.shell.state.status.cursor.unwrap();
    let updated_delta = shell.shell.state.status.delta.unwrap();
    assert_eq!(
        updated_delta.x,
        updated_cursor.x - 10_000_000,
        "dx must be relative to user origin"
    );
    assert_eq!(
        updated_delta.y,
        updated_cursor.y - 5_000_000,
        "dy must be relative to user origin"
    );

    // Switch active layer to B.Cu via command and verify status bar updates.
    shell
        .shell
        .state
        .send_command("layer.set", Params::new().text("name", "B.Cu"));
    let after_layer = wait_for_text(&mut shell, "B.Cu", Duration::from_secs(2), &mut t_ms);
    assert!(
        after_layer.contains("B.Cu"),
        "status bar must update active layer to B.Cu: {after_layer}"
    );

    // Change zoom via command and verify zoom percentage updates.
    shell
        .shell
        .state
        .send_command("view.zoom", Params::new().text("level", "200%"));
    let after_zoom = wait_for_text(&mut shell, "200 %", Duration::from_secs(2), &mut t_ms);
    assert!(
        after_zoom.contains("200 %"),
        "status bar must update zoom to 200 %: {after_zoom}"
    );
}

// req: REQ_UI_074
#[test]
fn req_ui_074_cartesian_or_polar_relative_readout() {
    let tmp = TempDir::new("req-074");
    let board_path = tmp.0.join("board.kicad_pcb");
    std::fs::write(&board_path, TEST_PCB).unwrap();

    let mut shell =
        HeadlessShell::new(Some(board_path), [1280, 800]).expect("headless shell starts");
    shell.render_initial();

    // Unit-level verification of polar math & formatting (3 mm, 4 mm -> R = 5.0000 mm, angle = 53.1°).
    let (r_nm, ang_udeg) = polar_radius_and_angle(3_000_000, 4_000_000);
    assert_eq!(r_nm, 5_000_000);
    assert_eq!(format_angle_readout(ang_udeg), "53.1°");
    let polar_str = format_relative_readout(
        Some(Point::new(3_000_000, 4_000_000)),
        LengthUnit::Mm,
        true,
    );
    assert!(
        polar_str.contains("5.0000 mm") && polar_str.contains("53.1°"),
        "polar readout should show radius and angle: {polar_str}"
    );

    // Live shell verification: move pointer over canvas so delta is populated.
    let canvas = shell.regions().canvas.expect("canvas region");
    let mut t_ms = 16u64;
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(canvas.center().x + 24.0, canvas.center().y + 18.0)),
        Duration::from_millis(t_ms),
    );
    t_ms += 16;
    shell.step_input(
        egui::Event::PointerMoved(egui::pos2(canvas.center().x + 24.0, canvas.center().y + 18.0)),
        Duration::from_millis(t_ms),
    );

    let cart_joined = shell.visible_strings().join("\n");
    assert!(
        cart_joined.contains("dX:") && cart_joined.contains("dY:") && cart_joined.contains("D:"),
        "default relative readout must be Cartesian: {cart_joined}"
    );

    // Switch preference to polar coordinates.
    let prefs = shell
        .shell
        .state
        .prefs_handle()
        .expect("prefs handle should be attached")
        .clone();
    assert!(
        prefs.get(PREF_POLAR_COORDS).is_some(),
        "polar coords preference must be registered in schema"
    );
    set_polar_coords_enabled(&prefs, true).expect("enable polar coords");
    // Also verify Y-axis preference does not break polar toggle.
    assert!(prefs.get(PREF_Y_AXIS_DIRECTION).is_some());

    let polar_joined = wait_for_text(&mut shell, "R:", Duration::from_secs(2), &mut t_ms);
    assert!(
        polar_joined.contains("R:") && polar_joined.contains('°'),
        "polar mode must show radius and angle in status bar: {polar_joined}"
    );
    assert!(
        !polar_joined.contains("dX:"),
        "polar mode must replace Cartesian dX/dY/D: {polar_joined}"
    );

    // Switch back to Cartesian.
    set_polar_coords_enabled(&prefs, false).expect("disable polar coords");
    let back_cart = wait_for_text(&mut shell, "dX:", Duration::from_secs(2), &mut t_ms);
    assert!(
        back_cart.contains("dX:") && back_cart.contains("dY:") && back_cart.contains("D:"),
        "disabling polar mode must restore Cartesian readout: {back_cart}"
    );
}

#[test]
fn pointer_over_popup_above_canvas_keeps_cursor_and_readouts_unchanged() {
    let tmp = TempDir::new("popup-gate");
    let board_path = tmp.0.join("board.kicad_pcb");
    std::fs::write(&board_path, TEST_PCB).unwrap();

    let mut shell =
        HeadlessShell::new(Some(board_path), [1280, 800]).expect("headless shell starts");
    shell.render_initial();

    let canvas = shell
        .regions()
        .canvas
        .expect("canvas region should be present");

    // Move pointer onto the canvas to establish an initial cursor and status readout.
    let initial_pos = egui::pos2(canvas.left() + 40.0, canvas.top() + 40.0);
    shell.step_input(
        egui::Event::PointerMoved(initial_pos),
        Duration::from_millis(16),
    );

    assert!(
        shell.shell.state.editor.cursor().is_some(),
        "editor cursor should be set over canvas"
    );
    let status_cursor_before = shell
        .shell
        .state
        .status
        .cursor
        .expect("status.cursor should be set over canvas");
    let status_delta_before = shell
        .shell
        .state
        .status
        .delta
        .expect("status.delta should be set over canvas");

    // Open a context menu popup sitting on top of the canvas.
    shell
        .shell
        .menus
        .open_canvas_context_menu(canvas.center(), canvas, &shell.shell.state);
    shell.render_frame(Duration::from_millis(32));
    shell.render_frame(Duration::from_millis(48));

    let menu_rect = shell
        .shell
        .menus
        .context_menu_rect()
        .expect("context menu must have a rect");
    assert!(
        canvas.intersects(menu_rect),
        "context menu {menu_rect:?} must lie over canvas {canvas:?}"
    );

    // Move the pointer over the popup; both status_fields pre-sync and canvas input must ignore it.
    let popup_pos = menu_rect.center();
    shell.step_input(
        egui::Event::PointerMoved(popup_pos),
        Duration::from_millis(64),
    );

    assert!(
        shell.shell.state.editor.cursor().is_none(),
        "editor cursor must be cleared rather than tracking the pointer under the popup"
    );
    assert_eq!(
        shell.shell.state.status.cursor,
        Some(status_cursor_before),
        "status.cursor must not change while pointer is over popup"
    );
    assert_eq!(
        shell.shell.state.status.delta,
        Some(status_delta_before),
        "status.delta must not change while pointer is over popup"
    );
}
