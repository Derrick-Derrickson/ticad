//! Acceptance tests for automatic pan at the window edge (REQ_UI_034).

use std::sync::Arc;
use std::time::Duration;
use ticad_core::Snapshot;
use ticad_edit::prefs::{PrefValue, Prefs, PrefsHandle, Schema};
use ticad_edit::tool::{Input, MouseButton, Modifiers, Tool, ToolStep};
use ticad_edit::view_autopan::{
    AutoPanConfig, DEFAULT_AUTOPAN_MARGIN_PX, PREF_AUTOPAN_ENABLED, PREF_AUTOPAN_SPEED,
    autopan_delta_px, autopan_editor, register_autopan_prefs,
};
use ticad_edit::{EditorState, ScreenPoint, SelectTool, ViewState, ViewportSize};
use ticad_model::{Board, Point};

struct MoveOpTool {
    in_progress: bool,
}

impl MoveOpTool {
    fn new(in_progress: bool) -> Self {
        Self { in_progress }
    }
}

impl Tool for MoveOpTool {
    fn id(&self) -> &str {
        "move"
    }

    fn on_input(&mut self, input: &Input, _snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::PointerDown { button: MouseButton::Left, .. } => {
                self.in_progress = true;
                ToolStep::cont()
            }
            Input::PointerUp { button: MouseButton::Left, .. } => {
                self.in_progress = false;
                ToolStep::cont()
            }
            _ => ToolStep::cont(),
        }
    }

    fn operation_in_progress(&self) -> bool {
        self.in_progress
    }
}

fn empty_snapshot() -> Snapshot {
    Snapshot::new(0, Arc::new(Board::default()))
}

fn autopan_prefs(enabled: bool, speed: f64) -> PrefsHandle {
    let mut schema = Schema::new();
    register_autopan_prefs(&mut schema);
    let mut prefs = Prefs::new(schema);
    prefs
        .set(PREF_AUTOPAN_ENABLED, PrefValue::Bool(enabled))
        .unwrap();
    prefs
        .set(PREF_AUTOPAN_SPEED, PrefValue::Float(speed))
        .unwrap();
    PrefsHandle::new(prefs)
}

// req: REQ_UI_034
#[test]
fn req_ui_034_autopan_at_edge_during_operation() {
    let reg = ticad_edit::commands::registry();
    assert!(reg.prefs().get(PREF_AUTOPAN_ENABLED).is_some());
    assert!(reg.prefs().get(PREF_AUTOPAN_SPEED).is_some());

    let snap = empty_snapshot();
    let vp = ViewportSize::new(1000.0, 800.0);
    let dt = Duration::from_millis(100);
    let speed = 400.0;
    let prefs = autopan_prefs(true, speed);

    let initial_view = ViewState {
        center: Point::mm(50.0, 50.0),
        nm_per_px: 100_000.0, // 0.1 mm / px
        rotation_deg: 0.0,
        mirrored: false,
    };

    // 1. Idle tool (operation_in_progress == false): must NOT pan even at edge.
    let mut editor = EditorState::with_default_tool(Box::new(MoveOpTool::new(false)));
    editor.view = initial_view.clone();
    assert!(!editor.operation_in_progress());
    assert!(!autopan_editor(&mut editor, ScreenPoint::new(0.0, 400.0), vp, &prefs, dt));
    assert_eq!(editor.view.center, initial_view.center);

    // 2. Start operation (move/route/draw in progress): pans at the set speed at the edge.
    editor.on_input(
        &Input::PointerDown {
            point: Point::ZERO,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(editor.operation_in_progress());

    // Right edge (x = 1000.0): moves center +X by speed * dt = 40 px = 4_000_000 nm.
    assert!(autopan_editor(&mut editor, ScreenPoint::new(1000.0, 400.0), vp, &prefs, dt));
    assert_eq!(
        editor.view.center,
        Point::new(initial_view.center.x + 4_000_000, initial_view.center.y)
    );

    // Left edge (x = 0.0): moves center -X by 40 px = -4_000_000 nm, back to initial.
    assert!(autopan_editor(&mut editor, ScreenPoint::new(0.0, 400.0), vp, &prefs, dt));
    assert_eq!(editor.view.center, initial_view.center);

    // Bottom edge (y = 800.0): moves center +Y by 40 px = +4_000_000 nm.
    assert!(autopan_editor(&mut editor, ScreenPoint::new(500.0, 800.0), vp, &prefs, dt));
    assert_eq!(
        editor.view.center,
        Point::new(initial_view.center.x, initial_view.center.y + 4_000_000)
    );

    // Top edge (y = 0.0): moves center -Y by 40 px = -4_000_000 nm, back to initial.
    assert!(autopan_editor(&mut editor, ScreenPoint::new(500.0, 0.0), vp, &prefs, dt));
    assert_eq!(editor.view.center, initial_view.center);

    // 3. Scaled by proximity to edge: halfway into margin -> half speed (20 px = 2_000_000 nm).
    let half_margin_x = DEFAULT_AUTOPAN_MARGIN_PX * 0.5;
    assert!(autopan_editor(&mut editor, ScreenPoint::new(half_margin_x, 400.0), vp, &prefs, dt));
    assert_eq!(
        editor.view.center,
        Point::new(initial_view.center.x - 2_000_000, initial_view.center.y)
    );

    // 4. Stops at once when cursor leaves the margin.
    let just_inside = ScreenPoint::new(DEFAULT_AUTOPAN_MARGIN_PX + 1.0, 400.0);
    let before_leave = editor.view.center;
    assert!(!autopan_editor(&mut editor, just_inside, vp, &prefs, dt));
    assert_eq!(editor.view.center, before_leave);

    // 5. User-set speed change takes effect immediately.
    prefs.set(PREF_AUTOPAN_SPEED, PrefValue::Float(800.0)).unwrap();
    editor.view = initial_view.clone();
    assert!(autopan_editor(&mut editor, ScreenPoint::new(1000.0, 400.0), vp, &prefs, dt));
    assert_eq!(
        editor.view.center,
        Point::new(initial_view.center.x + 8_000_000, initial_view.center.y)
    );

    // 6. Setting to switch it off disables auto-pan even during an active operation.
    prefs.set(PREF_AUTOPAN_ENABLED, PrefValue::Bool(false)).unwrap();
    let before_disabled = editor.view.center;
    assert!(!autopan_editor(&mut editor, ScreenPoint::new(1000.0, 400.0), vp, &prefs, dt));
    assert_eq!(editor.view.center, before_disabled);
}

#[test]
fn autopan_is_frame_rate_independent() {
    let vp = ViewportSize::new(1000.0, 800.0);
    let config = AutoPanConfig {
        enabled: true,
        speed_px_per_sec: 600.0,
        margin_px: 32.0,
    };
    let cursor = ScreenPoint::new(992.0, 400.0); // 75% into right margin

    // 1 step of 100 ms vs 10 steps of 10 ms.
    let mut single_view = ViewState::default();
    let delta_single = autopan_delta_px(cursor, vp, config, Duration::from_millis(100)).unwrap();
    single_view = single_view.pan_screen(delta_single);

    let mut multi_view = ViewState::default();
    for _ in 0..10 {
        let delta = autopan_delta_px(cursor, vp, config, Duration::from_millis(10)).unwrap();
        multi_view = multi_view.pan_screen(delta);
    }

    let diff_x = (single_view.center.x - multi_view.center.x).abs();
    let diff_y = (single_view.center.y - multi_view.center.y).abs();
    assert!(diff_x <= 10, "frame-rate drift too large: diff_x={diff_x}");
    assert_eq!(diff_y, 0);
}

#[test]
fn select_tool_reports_operation_in_progress_during_rect_drag() {
    let snap = empty_snapshot();
    let mut editor = EditorState::with_default_tool(Box::new(SelectTool::default()));
    assert!(!editor.operation_in_progress());

    // Press and move past drag threshold -> RectSelect starts.
    editor.on_input(
        &Input::PointerDown {
            point: Point::mm(0.0, 0.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    editor.on_input(
        &Input::PointerMove {
            point: Point::mm(5.0, 5.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(editor.operation_in_progress());

    // Release -> idle again.
    editor.on_input(
        &Input::PointerUp {
            point: Point::mm(5.0, 5.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(!editor.operation_in_progress());
}
