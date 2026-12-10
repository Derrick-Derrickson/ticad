//! Acceptance tests for touchpad pan, pinch zoom, and `input.touchpad_defaults`
//! (T2.128, REQ_UI_030, REQ_UI_031, REQ_UI_032, UIG-085, UIG-086).

mod common;

use std::time::Duration;
use ticad_edit::prefs::PrefValue;
use ticad_edit::touchpad::{
    PREF_TOUCHPAD_PAN, PREF_TOUCHPAD_PAN_REVERSE, PREF_TOUCHPAD_PAN_SPEED,
    PREF_TOUCHPAD_PINCH_SPEED, PREF_TOUCHPAD_PINCH_ZOOM, TOUCHPAD_DEFAULTS,
};
use ticad_edit::view::{ScreenPoint, ViewportSize};
use ticad_edit::view_pan::{PREF_PAN_DRAG_BUTTON, PREF_WHEEL_PAN_REVERSE};
use ticad_edit::view_zoom::{PREF_ZOOM_ACCELERATION, PREF_ZOOM_REVERSE_SCROLL};
use ticad_ui::app::HeadlessShell;

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("ticad-ui-touchpad-{name}-{}", std::process::id()));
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

fn setup_canvas(shell: &mut HeadlessShell, name: &str) -> TempDir {
    let dir = TempDir::new(name);
    let pcb = dir.0.join("board.kicad_pcb");
    for line in [
        format!("board.new path=\"{}\"", pcb.display()),
        "outline 0,0 40,30".to_string(),
        "track F.Cu 0.5 5,5 35,25".to_string(),
    ] {
        let r = ticad_dsl::exec_line(&mut &shell.shell.state.handle, &line).expect("exec tl");
        assert!(!r.reply.is_error, "tl '{line}' failed: {}", r.reply.text);
    }
    shell.shell.state.poll_changes();
    shell.render_initial();
    dir
}

fn canvas_center(shell: &HeadlessShell) -> egui::Pos2 {
    shell
        .regions()
        .canvas
        .expect("canvas region must exist after first frame")
        .center()
}

// req: REQ_UI_030
#[test]
fn req_ui_030_two_finger_scroll_pans() {
    let mut shell = HeadlessShell::new(None, [800, 600]).expect("headless shell starts");
    let _dir = setup_canvas(&mut shell, "scroll-pans");

    let center_pos = canvas_center(&shell);
    let view_before = shell.shell.state.editor.view.clone();

    // Move pointer onto canvas, then send two-finger touchpad scroll:
    // MouseWheel with source = Trackpad, unit = Point.
    // UIG-085: two-finger scroll pans pixel by pixel, unlike a mouse wheel which zooms.
    shell.step_input(
        egui::Event::PointerMoved(center_pos),
        Duration::from_millis(16),
    );
    let delta = egui::vec2(24.0, -16.0);
    shell.step_input(
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Trackpad,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(32),
    );

    let view_after = shell.shell.state.editor.view.clone();
    assert_eq!(
        view_after.nm_per_px, view_before.nm_per_px,
        "two-finger touchpad scroll must pan without zooming"
    );
    let expected = view_before.pan_screen(ScreenPoint::new(delta.x as f64, delta.y as f64));
    assert_eq!(
        view_after.center, expected.center,
        "two-finger touchpad scroll must pan pixel by pixel"
    );

    // Verify momentum continuation also pans without zooming.
    let mom_delta = egui::vec2(-10.0, 8.0);
    shell.step_input(
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: mom_delta,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Momentum,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(48),
    );
    let view_mom = shell.shell.state.editor.view.clone();
    assert_eq!(view_mom.nm_per_px, view_after.nm_per_px);
    assert_eq!(
        view_mom.center,
        view_after
            .pan_screen(ScreenPoint::new(mom_delta.x as f64, mom_delta.y as f64))
            .center
    );

    // Verify a mouse wheel (source = Wheel) still zooms rather than panning.
    shell.step_input(
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 2.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(64),
    );
    let view_wheel = shell.shell.state.editor.view.clone();
    assert!(
        view_wheel.nm_per_px < view_mom.nm_per_px,
        "mouse wheel with source=Wheel must zoom in, not pan"
    );
}

#[test]
fn touchpad_unknown_source_point_unit_pans_and_ctrl_scroll_zooms() {
    let mut shell = HeadlessShell::new(None, [800, 600]).expect("headless shell starts");
    let _dir = setup_canvas(&mut shell, "unknown-point");

    let center_pos = canvas_center(&shell);
    shell.step_input(
        egui::Event::PointerMoved(center_pos),
        Duration::from_millis(16),
    );

    // On Linux (Wayland/X11), egui-winit reports MouseWheelSource::Unknown with
    // MouseWheelUnit::Point for two-finger touchpad scrolling.
    let view_before = shell.shell.state.editor.view.clone();
    let delta = egui::vec2(18.0, -12.0);
    shell.step_input(
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(32),
    );
    let view_after = shell.shell.state.editor.view.clone();
    assert_eq!(
        view_after.nm_per_px, view_before.nm_per_px,
        "Unknown + Point touchpad scroll must pan without zooming"
    );
    assert_eq!(
        view_after.center,
        view_before
            .pan_screen(ScreenPoint::new(delta.x as f64, delta.y as f64))
            .center,
        "Unknown + Point touchpad scroll must pan pixel by pixel"
    );

    // Ctrl + two-finger scroll (Unknown + Point) zooms instead of panning (Linux zoom path).
    shell.step_input(
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 24.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::CTRL,
        },
        Duration::from_millis(48),
    );
    let view_ctrl_zoom = shell.shell.state.editor.view.clone();
    assert!(
        view_ctrl_zoom.nm_per_px < view_after.nm_per_px,
        "Ctrl + Unknown/Point touchpad scroll must zoom in"
    );

    // Ctrl + Trackpad scroll also zooms out when delta.y < 0.
    shell.step_input(
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -24.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Trackpad,
            modifiers: egui::Modifiers::CTRL,
        },
        Duration::from_millis(64),
    );
    let view_ctrl_out = shell.shell.state.editor.view.clone();
    assert!(
        view_ctrl_out.nm_per_px > view_ctrl_zoom.nm_per_px,
        "Ctrl + Trackpad negative scroll must zoom out"
    );

    // Unknown + Line is a mouse wheel, so unmodified scroll zooms.
    shell.step_input(
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 2.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        },
        Duration::from_millis(80),
    );
    let view_line_wheel = shell.shell.state.editor.view.clone();
    assert!(
        view_line_wheel.nm_per_px < view_ctrl_out.nm_per_px,
        "Unknown + Line must be treated as a mouse wheel and zoom"
    );
}

// req: REQ_UI_031
#[test]
fn req_ui_031_pinch_zooms() {
    let mut shell = HeadlessShell::new(None, [800, 600]).expect("headless shell starts");
    let _dir = setup_canvas(&mut shell, "pinch-zooms");

    let canvas_rect = shell.regions().canvas.expect("canvas region");
    // Pinch off-center so we can verify zooming is anchored about the gesture centre.
    let gesture_pos = egui::pos2(canvas_rect.left() + 120.0, canvas_rect.top() + 90.0);
    let vp = ViewportSize::new(canvas_rect.width() as f64, canvas_rect.height() as f64);
    let anchor = ScreenPoint::new(
        (gesture_pos.x - canvas_rect.left()) as f64,
        (gesture_pos.y - canvas_rect.top()) as f64,
    );

    let view_before = shell.shell.state.editor.view.clone();
    let board_at_gesture_before = view_before.screen_to_board(anchor, vp);

    // Pinch spread (factor > 1.0) zooms in about the gesture centre.
    shell.step_input(
        egui::Event::PointerMoved(gesture_pos),
        Duration::from_millis(16),
    );
    shell.step_input(egui::Event::Zoom(1.5), Duration::from_millis(32));

    let view_in = shell.shell.state.editor.view.clone();
    assert!(
        view_in.nm_per_px < view_before.nm_per_px,
        "pinch spread (> 1.0) must zoom in"
    );
    let board_at_gesture_after = view_in.screen_to_board(anchor, vp);
    let dx = (board_at_gesture_after.x - board_at_gesture_before.x).abs();
    let dy = (board_at_gesture_after.y - board_at_gesture_before.y).abs();
    assert!(
        dx <= view_in.nm_per_px.ceil() as i64 * 2 && dy <= view_in.nm_per_px.ceil() as i64 * 2,
        "pinch zoom must keep the board point under the gesture centre fixed (dx={dx}, dy={dy})"
    );

    // Pinch together (factor < 1.0) zooms out.
    shell.step_input(egui::Event::Zoom(0.5), Duration::from_millis(48));
    let view_out = shell.shell.state.editor.view.clone();
    assert!(
        view_out.nm_per_px > view_in.nm_per_px,
        "pinch together (< 1.0) must zoom out"
    );
}

// req: REQ_UI_032
#[test]
fn req_ui_032_touchpad_defaults_command() {
    let shell = HeadlessShell::new(None, [800, 600]).expect("headless shell starts");
    let prefs = shell
        .shell
        .state
        .prefs_handle()
        .expect("prefs handle");

    // Pre-populate settings with non-touchpad-default values.
    let non_defaults = [
        (PREF_TOUCHPAD_PAN, PrefValue::Bool(false)),
        (PREF_TOUCHPAD_PINCH_ZOOM, PrefValue::Bool(false)),
        (PREF_TOUCHPAD_PAN_SPEED, PrefValue::Float(2.5)),
        (PREF_TOUCHPAD_PINCH_SPEED, PrefValue::Float(2.0)),
        (PREF_TOUCHPAD_PAN_REVERSE, PrefValue::Bool(true)),
        (PREF_PAN_DRAG_BUTTON, PrefValue::String("middle".into())),
        (PREF_ZOOM_ACCELERATION, PrefValue::Bool(true)),
        (PREF_ZOOM_REVERSE_SCROLL, PrefValue::Bool(true)),
        (PREF_WHEEL_PAN_REVERSE, PrefValue::Bool(true)),
    ];
    for (k, v) in &non_defaults {
        prefs.set(k, v.clone()).expect("set non-default pref");
    }

    // Run `input.touchpad_defaults` via tl / command dispatch.
    let res = ticad_dsl::exec_line(&mut &shell.shell.state.handle, "input.touchpad_defaults")
        .expect("exec input.touchpad_defaults");
    assert!(
        !res.reply.is_error,
        "input.touchpad_defaults failed: {}",
        res.reply.text
    );

    // Every setting in the documented touchpad set must match.
    for (key, expected) in TOUCHPAD_DEFAULTS {
        assert_eq!(
            prefs.get(key),
            Some(expected.to_pref_value()),
            "setting '{key}' did not match documented touchpad default"
        );
    }

    // One undoable preferences change restores all pre-command values in a single undo step
    // via the user-facing `prefs.undo` / `prefs.redo` commands.
    let undo_res = ticad_dsl::exec_line(&mut &shell.shell.state.handle, "prefs.undo")
        .expect("exec prefs.undo");
    assert!(!undo_res.reply.is_error, "prefs.undo failed: {}", undo_res.reply.text);
    for (k, v) in &non_defaults {
        assert_eq!(
            prefs.get(k).as_ref(),
            Some(v),
            "single undo must restore '{k}' to its pre-command value"
        );
    }

    // Redoing restores the touchpad defaults again.
    let redo_res = ticad_dsl::exec_line(&mut &shell.shell.state.handle, "prefs.redo")
        .expect("exec prefs.redo");
    assert!(!redo_res.reply.is_error, "prefs.redo failed: {}", redo_res.reply.text);
    for (key, expected) in TOUCHPAD_DEFAULTS {
        assert_eq!(prefs.get(key), Some(expected.to_pref_value()));
    }
}
