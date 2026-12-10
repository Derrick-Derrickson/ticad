use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use ticad_core::Snapshot;
use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::commands::registry;
use ticad_edit::prefs::PrefsHandle;
use ticad_edit::tools::drag::{DragTool, DRAG_TOOL_ID};
use ticad_edit::{
    EditorState, Input, Key, Modifiers, MouseButton, OverlayPrimitive, SelectTool, Selection,
    ToolOutcome,
};
use ticad_engine::command::{Params, Value};
use ticad_engine::{ConflictMode, Engine};
use ticad_model::units::Point;
use ticad_testkit::boards::{assert_drc_clean, BoardBuilder};
use ticad_testkit::saved_bytes;

fn build_shove_board() -> Engine {
    let mut e = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 40.0, 40.0)
        // smd2 places pad "1" at (x - 1.0, y) and pad "2" at (x + 1.0, y).
        .smd2("R1", 9.0, 10.0)
        .smd2("R2", 21.0, 10.0)
        .smd2("R3", 9.0, 13.5)
        .smd2("R4", 21.0, 13.5)
        .net("N1", &[("R1", "2"), ("R2", "1")])
        .net("N2", &[("R3", "2"), ("R4", "1")])
        // N1: 45-degree lead-in, horizontal middle segment at y=12, 45-degree lead-out.
        .track("N1", "F.Cu", 10.0, 10.0, 12.0, 12.0, 0.25)
        .track("N1", "F.Cu", 12.0, 12.0, 18.0, 12.0, 0.25)
        .track("N1", "F.Cu", 18.0, 12.0, 20.0, 10.0, 0.25)
        // N2: parallel track just above N1 at y=13.5 so dragging N1 up to y=14.0 shoves N2.
        .track("N2", "F.Cu", 10.0, 13.5, 20.0, 13.5, 0.25)
        .build();
    e.set_dispatch(Arc::new(registry()));
    e.route_settings.conflict_mode = ConflictMode::Shove;
    e
}

fn new_editor_with_drag_tool() -> EditorState {
    let selection = Arc::new(Mutex::new(Selection::new()));
    let appearance = AppearanceHandle::default();
    let mut state = EditorState::with_default_tool(Box::new(SelectTool::new(
        selection.clone(),
        appearance.clone(),
        PrefsHandle::default(),
    )));
    state.push_tool(
        Box::new(DragTool::new(selection, appearance)),
        &Snapshot::new(0, Arc::new(ticad_model::Board::new())),
    );
    state
}

fn wait_for_preview_jobs(state: &mut EditorState) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while state.has_pending_work() {
        state.poll();
        if !state.has_pending_work() {
            break;
        }
        assert!(Instant::now() < deadline, "timed out waiting for drag preview job");
        std::thread::sleep(Duration::from_millis(2));
    }
    state.poll();
}

// req: REQ_RTE_078
#[test]
fn req_rte_078_canvas_drag_of_segment_previews_and_commits_with_shove() {
    let mut engine = build_shove_board();
    let snap = engine.snapshot().unwrap();
    let reg = registry();

    let mut state = new_editor_with_drag_tool();
    let start = Point::mm(15.0, 12.0);
    let end = Point::mm(15.0, 14.0);

    // Press on the N1 middle segment.
    let step_down = state.on_input(
        &Input::PointerDown {
            point: start,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(step_down.commands.is_empty());
    assert!(state.operation_in_progress());

    // Move cursor to y=14.0; this triggers an interactive preview job.
    state.on_input(
        &Input::PointerMove {
            point: end,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    wait_for_preview_jobs(&mut state);

    let preview = state.preview();
    let has_line = preview
        .primitives
        .iter()
        .any(|p| matches!(p, OverlayPrimitive::Line { .. }));
    let has_offset_readout = preview.primitives.iter().any(|p| {
        matches!(p, OverlayPrimitive::Text { text, .. } if text.contains("2.00"))
    });
    assert!(has_line, "drag preview should include track segment lines");
    assert!(
        has_offset_readout,
        "drag preview should include offset readout (UIG-060): {:?}",
        preview.primitives
    );

    // Release commits through route.drag.
    let step_up = state.on_input(
        &Input::PointerUp {
            point: end,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(!state.operation_in_progress());
    assert_eq!(step_up.commands.len(), 1, "release should emit one route.drag command");
    let cmd = &step_up.commands[0];
    assert_eq!(cmd.id, "route.drag");

    let n2_before_y: Vec<i64> = engine
        .board()
        .unwrap()
        .tracks
        .iter()
        .filter(|t| engine.board().unwrap().nets.get(t.net.0 as usize).map(String::as_str) == Some("N2"))
        .map(|t| t.endpoints().0.y)
        .collect();

    let reply = reg.invoke(&mut engine, &cmd.id, cmd.params.clone());
    assert!(!reply.is_error, "route.drag failed: {}", reply.text);

    // Verify N2 was shoved away from y=13.5mm.
    let n2_after_y: Vec<i64> = engine
        .board()
        .unwrap()
        .tracks
        .iter()
        .filter(|t| engine.board().unwrap().nets.get(t.net.0 as usize).map(String::as_str) == Some("N2"))
        .map(|t| t.endpoints().0.y)
        .collect();
    assert_ne!(n2_before_y, n2_after_y, "N2 should have been shoved");

    assert_drc_clean(&mut engine);
}

#[test]
fn drag_cancelled_by_escape_leaves_board_unchanged() {
    let mut engine = build_shove_board();
    let snap = engine.snapshot().unwrap();
    let before_rev = snap.rev;
    let before_bytes = saved_bytes(&mut engine);

    let mut state = new_editor_with_drag_tool();
    assert_eq!(state.active_tool_id(), Some(DRAG_TOOL_ID));

    state.on_input(
        &Input::PointerDown {
            point: Point::mm(15.0, 12.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    state.on_input(
        &Input::PointerMove {
            point: Point::mm(15.0, 14.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    wait_for_preview_jobs(&mut state);
    assert!(state.operation_in_progress());

    // First Escape cancels the active drag operation while staying in DragTool (UIG-056).
    let esc1 = state.on_input(
        &Input::Key {
            key: Key::Escape,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(esc1.outcome, ToolOutcome::Continue);
    assert!(esc1.commands.is_empty());
    assert!(!state.operation_in_progress());
    assert!(state.preview().is_empty());
    assert_eq!(state.active_tool_id(), Some(DRAG_TOOL_ID));

    // Second Escape when idle returns to SelectTool (UIG-056).
    let esc2 = state.cancel(&snap);
    assert_eq!(esc2.outcome, ToolOutcome::Cancel);
    assert_eq!(state.active_tool_id(), Some("select"));

    // Board was never mutated.
    assert_eq!(engine.s().unwrap().rev(), before_rev);
    assert_eq!(saved_bytes(&mut engine), before_bytes);
}

#[test]
fn canvas_drag_equals_route_drag_command() {
    let mut e1 = build_shove_board();
    let mut e2 = build_shove_board();
    let reg = registry();

    let snap = e1.snapshot().unwrap();
    let seg_uuid = snap
        .board
        .tracks
        .iter()
        .find(|t| {
            let (a, b) = t.endpoints();
            a.y == Point::mm(12.0, 12.0).y && b.y == Point::mm(12.0, 12.0).y
        })
        .expect("middle segment")
        .uuid
        .clone();

    // Board 1: drag via DragTool on the canvas.
    let mut state = new_editor_with_drag_tool();
    state.on_input(
        &Input::PointerDown {
            point: Point::mm(15.0, 12.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    state.on_input(
        &Input::PointerMove {
            point: Point::mm(15.0, 14.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    wait_for_preview_jobs(&mut state);
    let step = state.on_input(
        &Input::PointerUp {
            point: Point::mm(15.0, 14.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(step.commands.len(), 1);
    let cmd = &step.commands[0];
    let r1 = reg.invoke(&mut e1, &cmd.id, cmd.params.clone());
    assert!(!r1.is_error, "{}", r1.text);

    // Board 2: invoke route.drag directly with the same segment and delta.
    let r2 = e2.invoke(
        "route.drag",
        Params::new()
            .text("item", &seg_uuid)
            .text("delta", "0,2")
            .with("free", Value::Bool(false)),
    );
    assert!(!r2.is_error, "{}", r2.text);

    let tracks_sig = |e: &Engine| {
        let b = e.board().unwrap();
        let mut v: Vec<_> = b
            .tracks
            .iter()
            .map(|t| (t.net, t.layer, t.width, format!("{:?}", t.geom)))
            .collect();
        v.sort();
        v
    };
    assert_eq!(tracks_sig(&e1), tracks_sig(&e2));
}

#[test]
fn free_angle_modifier_option_and_no_alt_drag() {
    let engine = build_shove_board();
    let snap = engine.snapshot().unwrap();
    let mut state = new_editor_with_drag_tool();

    // Tool options must expose free_angle_modifier.
    let opts = state.active_tool().unwrap().options();
    assert!(
        opts.options.iter().any(|p| p.name == "free_angle_modifier"),
        "DragTool options must declare free_angle_modifier"
    );

    // Configure modifier to "shift" via tool options.
    state.on_input(
        &Input::Value {
            name: "free_angle_modifier".into(),
            value: Value::Text("shift".into()),
        },
        &snap,
    );

    // Drag a corner with Shift held -> free=true.
    let corner = Point::mm(12.0, 12.0);
    let target = Point::mm(12.5, 13.0);
    state.on_input(
        &Input::PointerDown {
            point: corner,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let step_shift = state.on_input(
        &Input::PointerUp {
            point: target,
            button: MouseButton::Left,
            modifiers: Modifiers {
                shift: true,
                ctrl: false,
                alt: false,
            },
        },
        &snap,
    );
    assert_eq!(step_shift.commands.len(), 1);
    assert_eq!(step_shift.commands[0].params.bool("free"), Some(true));

    // Attempting to set modifier to "alt" is ignored (UIG-088: no Alt with drag).
    state.on_input(
        &Input::Value {
            name: "free_angle_modifier".into(),
            value: Value::Text("alt".into()),
        },
        &snap,
    );
    state.on_input(
        &Input::PointerDown {
            point: corner,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let step_alt = state.on_input(
        &Input::PointerUp {
            point: target,
            button: MouseButton::Left,
            modifiers: Modifiers {
                shift: false,
                ctrl: false,
                alt: true,
            },
        },
        &snap,
    );
    assert_eq!(step_alt.commands.len(), 1);
    assert_eq!(
        step_alt.commands[0].params.bool("free"),
        Some(false),
        "Alt must never trigger free-angle drag (UIG-088)"
    );
}

#[test]
fn only_latest_cursor_position_job_survives() {
    let engine = build_shove_board();
    let snap = engine.snapshot().unwrap();
    let mut state = new_editor_with_drag_tool();

    state.on_input(
        &Input::PointerDown {
            point: Point::mm(15.0, 12.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );

    // Fire several cursor moves in rapid succession without polling.
    for dy in [0.5, 1.0, 1.5, 2.25] {
        state.on_input(
            &Input::PointerMove {
                point: Point::mm(15.0, 12.0 + dy),
                modifiers: Modifiers::NONE,
            },
            &snap,
        );
    }

    wait_for_preview_jobs(&mut state);
    let preview = state.preview();
    let has_latest_offset = preview.primitives.iter().any(|p| {
        matches!(p, OverlayPrimitive::Text { text, .. } if text.contains("2.25"))
    });
    assert!(
        has_latest_offset,
        "only the latest cursor position (dy=2.25) should survive: {:?}",
        preview.primitives
    );
}
