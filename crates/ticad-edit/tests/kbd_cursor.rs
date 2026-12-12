use std::sync::{Arc, Mutex};
use ticad_core::{Session, Snapshot};
use ticad_edit::commands::registry;
use ticad_edit::kbd_cursor::{
    apply_cursor_position, click_at_cursor, follow_cursor, move_cursor, CursorClickKind,
    CursorDirection, FAST_STEP_MULTIPLIER,
};
use ticad_edit::tool::{Input, Modifiers, MouseButton, Tool, ToolOutcome, ToolStep};
use ticad_edit::{EditorState, ViewportSize};
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_model::grid::{Grid, GridKind, GridList};
use ticad_model::units::Point;
use ticad_model::Board;

fn make_snapshot_with_grid(spacing_x_mm: f64, spacing_y_mm: f64) -> Arc<Snapshot> {
    let mut board = Board::new();
    let mut grids = GridList::default();
    grids
        .add(Grid {
            name: "test".into(),
            spacing_x: (spacing_x_mm * 1_000_000.0).round() as i64,
            spacing_y: (spacing_y_mm * 1_000_000.0).round() as i64,
            origin: Point::ZERO,
            kind: GridKind::Cartesian,
        })
        .unwrap();
    grids.set_active("test").unwrap();
    board.grids = grids;
    Session::from_board(board).snapshot()
}

fn make_engine_with_grid(spacing_x_mm: f64, spacing_y_mm: f64) -> Engine {
    let snap = make_snapshot_with_grid(spacing_x_mm, spacing_y_mm);
    Engine::reader(Some(&snap), None, None)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum RecordedEvent {
    Down(Point, MouseButton),
    Up(Point, MouseButton),
    Move(Point),
}

struct RecordingTool {
    events: Arc<Mutex<Vec<RecordedEvent>>>,
}

impl Tool for RecordingTool {
    fn id(&self) -> &str {
        "test.recording"
    }

    fn on_input(&mut self, input: &Input, _snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::PointerDown { point, button, .. } => {
                self.events
                    .lock()
                    .unwrap()
                    .push(RecordedEvent::Down(*point, *button));
            }
            Input::PointerUp { point, button, .. } => {
                self.events
                    .lock()
                    .unwrap()
                    .push(RecordedEvent::Up(*point, *button));
            }
            Input::PointerMove { point, .. } => {
                self.events.lock().unwrap().push(RecordedEvent::Move(*point));
            }
            _ => {}
        }
        ToolStep {
            outcome: ToolOutcome::Continue,
            commands: Vec::new(),
            status_hint: None,
        }
    }
}

// req: REQ_UI_040
#[test]
fn req_ui_040_arrow_keys_move_cursor_by_grid_step() {
    let snapshot = make_snapshot_with_grid(1.27, 2.54);
    let vp = ViewportSize::new(800.0, 600.0);
    let mut editor = EditorState::new();
    editor.view.center = Point::ZERO;
    editor.view.nm_per_px = 100_000.0; // 0.1 mm/px -> 80 mm x 60 mm viewport

    // Single grid step in each cardinal direction.
    let p1 = move_cursor(&mut editor, CursorDirection::Right, Modifiers::NONE, &snapshot, vp);
    assert_eq!(p1, Point::mm(1.27, 0.0));
    assert_eq!(editor.cursor().unwrap().snapped, Point::mm(1.27, 0.0));

    let p2 = move_cursor(&mut editor, CursorDirection::Down, Modifiers::NONE, &snapshot, vp);
    assert_eq!(p2, Point::mm(1.27, 2.54));

    let p3 = move_cursor(&mut editor, CursorDirection::Left, Modifiers::NONE, &snapshot, vp);
    assert_eq!(p3, Point::mm(0.0, 2.54));

    let p4 = move_cursor(&mut editor, CursorDirection::Up, Modifiers::NONE, &snapshot, vp);
    assert_eq!(p4, Point::ZERO);

    // Larger step when Shift or Ctrl modifier is held.
    let shift = Modifiers {
        shift: true,
        ctrl: false,
        alt: false,
    };
    let p_fast = move_cursor(&mut editor, CursorDirection::Right, shift, &snapshot, vp);
    assert_eq!(
        p_fast,
        Point::new(1_270_000 * FAST_STEP_MULTIPLIER, 0)
    );

    let ctrl = Modifiers {
        shift: false,
        ctrl: true,
        alt: false,
    };
    let p_fast_down = move_cursor(&mut editor, CursorDirection::Down, ctrl, &snapshot, vp);
    assert_eq!(
        p_fast_down,
        Point::new(
            1_270_000 * FAST_STEP_MULTIPLIER,
            2_540_000 * FAST_STEP_MULTIPLIER
        )
    );

    // Registry commands cursor.left|right|up|down work, update ViewHandle, and notify EditorState + active tool.
    let mut engine = make_engine_with_grid(1.0, 2.0);
    let reg_snap = engine.snapshot().unwrap();
    let reg_events = Arc::new(Mutex::new(Vec::new()));
    let reg_editor = Arc::new(Mutex::new(EditorState::with_default_tool(Box::new(
        RecordingTool {
            events: Arc::clone(&reg_events),
        },
    ))));
    let reg = registry();
    reg.view().set_context(vp, None);
    let editor_move = Arc::clone(&reg_editor);
    let snap_move = Arc::clone(&reg_snap);
    reg.cursor_move().set_handler(move |pt, mods| {
        let _ = apply_cursor_position(&mut editor_move.lock().unwrap(), pt, mods, &snap_move);
    });

    let r = reg.invoke(&mut engine, "cursor.right", Params::new());
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(reg.view().board_cursor(), Some(Point::mm(1.0, 0.0)));
    assert_eq!(
        reg_editor.lock().unwrap().cursor().map(|c| c.snapped),
        Some(Point::mm(1.0, 0.0))
    );
    assert_eq!(
        *reg_events.lock().unwrap(),
        vec![RecordedEvent::Move(Point::mm(1.0, 0.0))]
    );

    let r = reg.invoke(
        &mut engine,
        "cursor.down",
        Params::new().with("fast", Value::Bool(true)),
    );
    assert!(!r.is_error, "{}", r.text);
    let down_pt = Point::new(1_000_000, 2_000_000 * FAST_STEP_MULTIPLIER);
    assert_eq!(reg.view().board_cursor(), Some(down_pt));
    assert_eq!(
        reg_editor.lock().unwrap().cursor().map(|c| c.snapped),
        Some(down_pt)
    );

    let r = reg.invoke(&mut engine, "cursor.left", Params::new());
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(
        reg.view().board_cursor(),
        Some(Point::new(0, 2_000_000 * FAST_STEP_MULTIPLIER))
    );

    let r = reg.invoke(
        &mut engine,
        "cursor.up",
        Params::new().with("fast", Value::Bool(true)),
    );
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(reg.view().board_cursor(), Some(Point::ZERO));
    assert_eq!(
        reg_editor.lock().unwrap().cursor().map(|c| c.snapped),
        Some(Point::ZERO)
    );
}

// req: REQ_UI_041
#[test]
fn req_ui_041_key_acts_as_click_and_double_click() {
    let snapshot = make_snapshot_with_grid(1.0, 1.0);
    let vp = ViewportSize::new(800.0, 600.0);
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut editor = EditorState::with_default_tool(Box::new(RecordingTool {
        events: Arc::clone(&events),
    }));
    editor.view.center = Point::ZERO;
    editor.view.nm_per_px = 100_000.0;

    // Move cursor to (3 mm, 2 mm) via keyboard.
    move_cursor(&mut editor, CursorDirection::Right, Modifiers::NONE, &snapshot, vp);
    move_cursor(&mut editor, CursorDirection::Right, Modifiers::NONE, &snapshot, vp);
    move_cursor(&mut editor, CursorDirection::Right, Modifiers::NONE, &snapshot, vp);
    move_cursor(&mut editor, CursorDirection::Down, Modifiers::NONE, &snapshot, vp);
    move_cursor(&mut editor, CursorDirection::Down, Modifiers::NONE, &snapshot, vp);
    events.lock().unwrap().clear();

    let expected_pt = Point::mm(3.0, 2.0);
    click_at_cursor(&mut editor, CursorClickKind::Single, Modifiers::NONE, &snapshot);
    assert_eq!(
        *events.lock().unwrap(),
        vec![
            RecordedEvent::Down(expected_pt, MouseButton::Left),
            RecordedEvent::Up(expected_pt, MouseButton::Left),
        ]
    );

    events.lock().unwrap().clear();
    click_at_cursor(&mut editor, CursorClickKind::Double, Modifiers::NONE, &snapshot);
    assert_eq!(
        *events.lock().unwrap(),
        vec![
            RecordedEvent::Down(expected_pt, MouseButton::Left),
            RecordedEvent::Up(expected_pt, MouseButton::Left),
            RecordedEvent::Down(expected_pt, MouseButton::Left),
            RecordedEvent::Up(expected_pt, MouseButton::Left),
        ]
    );

    // Without an attached handler, cursor.click and cursor.double_click are disabled and return an error.
    let mut engine = make_engine_with_grid(1.0, 1.0);
    let reg = registry();
    reg.view().set_context(vp, None);
    assert!(reg.enabled("cursor.click", &engine).is_err());
    assert!(reg.enabled("cursor.double_click", &engine).is_err());
    assert!(reg.invoke(&mut engine, "cursor.click", Params::new()).is_error);
    assert!(
        reg.invoke(&mut engine, "cursor.double_click", Params::new())
            .is_error
    );

    // End-to-end via registry commands: cursor.right / cursor.down move the editor cursor and
    // notify the tool, and cursor.click / cursor.double_click deliver PointerDown/Up at that point.
    let reg_snap = engine.snapshot().unwrap();
    let reg_events = Arc::new(Mutex::new(Vec::new()));
    let reg_editor = Arc::new(Mutex::new(EditorState::with_default_tool(Box::new(
        RecordingTool {
            events: Arc::clone(&reg_events),
        },
    ))));
    {
        let mut ed = reg_editor.lock().unwrap();
        ed.view.center = Point::ZERO;
        ed.view.nm_per_px = 100_000.0;
    }
    let editor_move = Arc::clone(&reg_editor);
    let snap_move = Arc::clone(&reg_snap);
    reg.cursor_move().set_handler(move |pt, mods| {
        let _ = apply_cursor_position(&mut editor_move.lock().unwrap(), pt, mods, &snap_move);
    });
    let editor_click = Arc::clone(&reg_editor);
    let snap_click = Arc::clone(&reg_snap);
    reg.cursor_click().set_handler(move |kind| {
        click_at_cursor(
            &mut editor_click.lock().unwrap(),
            kind,
            Modifiers::NONE,
            &snap_click,
        );
        true
    });

    assert!(reg.enabled("cursor.click", &engine).is_ok());
    assert!(reg.enabled("cursor.double_click", &engine).is_ok());

    assert!(!reg.invoke(&mut engine, "cursor.right", Params::new()).is_error);
    assert!(!reg.invoke(&mut engine, "cursor.right", Params::new()).is_error);
    assert!(!reg.invoke(&mut engine, "cursor.down", Params::new()).is_error);

    let moved_pt = Point::mm(2.0, 1.0);
    assert_eq!(
        *reg_events.lock().unwrap(),
        vec![
            RecordedEvent::Move(Point::mm(1.0, 0.0)),
            RecordedEvent::Move(Point::mm(2.0, 0.0)),
            RecordedEvent::Move(moved_pt),
        ]
    );
    reg_events.lock().unwrap().clear();

    let r1 = reg.invoke(&mut engine, "cursor.click", Params::new());
    assert!(!r1.is_error, "{}", r1.text);
    assert_eq!(
        *reg_events.lock().unwrap(),
        vec![
            RecordedEvent::Down(moved_pt, MouseButton::Left),
            RecordedEvent::Up(moved_pt, MouseButton::Left),
        ]
    );

    reg_events.lock().unwrap().clear();
    let r2 = reg.invoke(&mut engine, "cursor.double_click", Params::new());
    assert!(!r2.is_error, "{}", r2.text);
    assert_eq!(
        *reg_events.lock().unwrap(),
        vec![
            RecordedEvent::Down(moved_pt, MouseButton::Left),
            RecordedEvent::Up(moved_pt, MouseButton::Left),
            RecordedEvent::Down(moved_pt, MouseButton::Left),
            RecordedEvent::Up(moved_pt, MouseButton::Left),
        ]
    );

    // Clearing the handler disables the commands again.
    reg.cursor_click().clear_handler();
    assert!(reg.enabled("cursor.click", &engine).is_err());
    assert!(reg.invoke(&mut engine, "cursor.click", Params::new()).is_error);
}

#[test]
fn view_follows_cursor_when_leaving_canvas() {
    let snapshot = make_snapshot_with_grid(5.0, 5.0);
    let vp = ViewportSize::new(200.0, 100.0);
    let mut editor = EditorState::new();
    editor.view.center = Point::ZERO;
    editor.view.nm_per_px = 100_000.0; // 0.1 mm/px -> 20 mm x 10 mm visible: x in [-10, 10], y in [-5, 5]

    // Step right to +10 mm (right edge of canvas: screen x = 200.0) -> no pan yet.
    move_cursor(&mut editor, CursorDirection::Right, Modifiers::NONE, &snapshot, vp);
    move_cursor(&mut editor, CursorDirection::Right, Modifiers::NONE, &snapshot, vp);
    assert_eq!(editor.view.center, Point::ZERO);

    // Step right again to +15 mm (leaves right edge) -> view pans right by 5 mm so cursor stays on canvas.
    let p = move_cursor(&mut editor, CursorDirection::Right, Modifiers::NONE, &snapshot, vp);
    assert_eq!(p, Point::mm(15.0, 0.0));
    assert_eq!(editor.view.center, Point::mm(5.0, 0.0));
    let sp = editor.view.board_to_screen(p, vp);
    assert!(sp.x >= 0.0 && sp.x <= vp.width && sp.y >= 0.0 && sp.y <= vp.height);

    // Step down to +5 mm (bottom edge), then +10 mm (leaves bottom edge) -> view pans down by 5 mm.
    move_cursor(&mut editor, CursorDirection::Down, Modifiers::NONE, &snapshot, vp);
    let p_down = move_cursor(&mut editor, CursorDirection::Down, Modifiers::NONE, &snapshot, vp);
    assert_eq!(p_down, Point::mm(15.0, 10.0));
    assert_eq!(editor.view.center, Point::mm(5.0, 5.0));
    let sp_down = editor.view.board_to_screen(p_down, vp);
    assert!(sp_down.x >= 0.0 && sp_down.x <= vp.width && sp_down.y >= 0.0 && sp_down.y <= vp.height);

    // Direct follow_cursor check on left and top edges.
    let v_left = follow_cursor(&editor.view, Point::mm(-10.0, 5.0), vp);
    assert!(v_left.center.x < editor.view.center.x);
    let sp_left = v_left.board_to_screen(Point::mm(-10.0, 5.0), vp);
    assert!(sp_left.x >= 0.0 && sp_left.x <= vp.width);
}

#[test]
fn cursor_movement_and_follow_work_in_flipped_and_rotated_view() {
    let snapshot = make_snapshot_with_grid(2.0, 3.0);
    let vp = ViewportSize::new(200.0, 200.0);
    let mut editor = EditorState::new();
    editor.view.center = Point::ZERO;
    editor.view.nm_per_px = 100_000.0; // 20 mm x 20 mm visible
    editor.view.mirrored = true;

    // In a horizontally flipped view, pressing Right moves +X on screen, which is -X in board space.
    let p_right = move_cursor(&mut editor, CursorDirection::Right, Modifiers::NONE, &snapshot, vp);
    assert_eq!(p_right, Point::mm(-2.0, 0.0));
    let sp_before = editor.view.board_to_screen(Point::ZERO, vp);
    let sp_after = editor.view.board_to_screen(p_right, vp);
    assert!(sp_after.x > sp_before.x, "Right key must move right on screen in flipped view");

    // Pressing Left moves -X on screen (+X in board space).
    let p_left = move_cursor(&mut editor, CursorDirection::Left, Modifiers::NONE, &snapshot, vp);
    assert_eq!(p_left, Point::ZERO);

    // Stepping off the right edge in a flipped view pans the view so the cursor stays visible.
    let shift = Modifiers {
        shift: true,
        ctrl: false,
        alt: false,
    };
    let p_far = move_cursor(&mut editor, CursorDirection::Right, shift, &snapshot, vp);
    assert_eq!(p_far, Point::mm(-20.0, 0.0));
    let sp_far = editor.view.board_to_screen(p_far, vp);
    assert!(
        sp_far.x >= 0.0 && sp_far.x <= vp.width,
        "cursor {sp_far:?} should stay in viewport"
    );
    assert_eq!(editor.view.center, Point::mm(-10.0, 0.0));

    // Also test 90-degree rotated view (non-mirrored): Right on screen is +Y in board space.
    let mut rot_editor = EditorState::new();
    rot_editor.view.center = Point::ZERO;
    rot_editor.view.nm_per_px = 100_000.0;
    rot_editor.view.rotation_deg = 90.0;
    let p_rot = move_cursor(&mut rot_editor, CursorDirection::Right, Modifiers::NONE, &snapshot, vp);
    let sp0 = rot_editor.view.board_to_screen(Point::ZERO, vp);
    let sp1 = rot_editor.view.board_to_screen(p_rot, vp);
    assert!(sp1.x > sp0.x && (sp1.y - sp0.y).abs() < 1e-6);
}
