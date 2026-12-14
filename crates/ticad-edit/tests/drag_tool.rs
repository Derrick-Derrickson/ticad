use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use ticad_core::{Op, Snapshot};
use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::commands::registry;
use ticad_edit::prefs::PrefsHandle;
use ticad_edit::tools::drag::{DragTool, DRAG_TOOL_ID};
use ticad_edit::tools::move_tool::MoveTool;
use ticad_edit::{
    DisplayUnits, EditorState, Input, Key, Modifiers, MouseButton, OverlayPrimitive, SelectTool,
    Selection, ToolOutcome, UnitsHandle,
};
use ticad_engine::command::{Params, Value};
use ticad_engine::{ConflictMode, Engine};
use ticad_model::numeric::LengthUnit;
use ticad_model::units::Point;
use ticad_model::TrackGeom;
use ticad_route::drag::{drag, DragItem, DragMode};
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

    // Verify N1 attached lead-in/lead-out and dragged segments keep 45/90-degree geometry.
    let board = engine.board().unwrap();
    let n1_segments: Vec<(Point, Point)> = board
        .tracks
        .iter()
        .filter(|t| board.nets.get(t.net.0 as usize).map(String::as_str) == Some("N1"))
        .filter_map(|t| match t.geom {
            TrackGeom::Segment { a, b } => Some((a, b)),
            TrackGeom::Arc { .. } => None,
        })
        .collect();
    assert!(
        n1_segments.len() >= 3,
        "N1 should have lead-in, middle, and lead-out segments, got {}",
        n1_segments.len()
    );
    for (a, b) in &n1_segments {
        let dx = (b.x - a.x).abs();
        let dy = (b.y - a.y).abs();
        assert!(
            dx == 0 || dy == 0 || (dx - dy).abs() <= 1,
            "N1 segment ({a:?} -> {b:?}) is not at 45 or 90 degrees (dx={dx}, dy={dy})"
        );
    }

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

    // Verify the preview track geometry itself matches dy=2.25 (not a stale job's tracks).
    let expected_ops = drag(
        &snap,
        &[DragItem::segment(&seg_uuid)],
        Point::mm(0.0, 2.25),
        DragMode::shove(),
    )
    .expect("direct drag at dy=2.25");
    let mut expected_segs: Vec<(Point, Point)> = expected_ops
        .iter()
        .filter_map(|op| match op {
            Op::AddTrack(t) => match t.geom {
                TrackGeom::Segment { a, b } => Some((a, b)),
                _ => None,
            },
            _ => None,
        })
        .collect();
    expected_segs.sort_by_key(|(a, b)| (a.x, a.y, b.x, b.y));

    let mut preview_segs: Vec<(Point, Point)> = preview
        .primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::Line { a, b, width_nm, .. } if *width_nm > 0 => Some((*a, *b)),
            _ => None,
        })
        .collect();
    preview_segs.sort_by_key(|(a, b)| (a.x, a.y, b.x, b.y));

    assert!(
        !expected_segs.is_empty(),
        "expected non-empty track geometry for dy=2.25"
    );
    assert_eq!(
        preview_segs, expected_segs,
        "preview track geometry must match the latest dy=2.25 drag, not a stale job"
    );
}

#[test]
fn canvas_drag_of_via_previews_and_commits() {
    let mut engine = BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 40.0, 40.0)
        .smd2("R1", 9.0, 10.0)
        .smd2("R2", 21.0, 10.0)
        .net("N1", &[("R1", "2"), ("R2", "1")])
        // REQ_RUL_150 / REQ_RUL_108: batch DRC runs `via_dangling`, so the dragged via must
        // connect two layers (F.Cu -> via -> B.Cu -> second via at R2.1).
        .track("N1", "F.Cu", 10.0, 10.0, 15.0, 10.0, 0.25)
        .via("N1", 15.0, 10.0, 0.6, 0.3)
        .track("N1", "B.Cu", 15.0, 10.0, 20.0, 10.0, 0.25)
        .via("N1", 20.0, 10.0, 0.6, 0.3)
        .build();
    engine.set_dispatch(Arc::new(registry()));
    let reg = registry();
    let snap = engine.snapshot().unwrap();
    let via_uuid = snap.board.vias[0].uuid.clone();

    let mut state = new_editor_with_drag_tool();
    let start = Point::mm(15.0, 10.0);
    let end = Point::mm(15.0, 12.0);

    state.on_input(
        &Input::PointerDown {
            point: start,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(state.operation_in_progress());

    state.on_input(
        &Input::PointerMove {
            point: end,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    wait_for_preview_jobs(&mut state);

    let preview = state.preview();
    let has_error_marker = preview
        .primitives
        .iter()
        .any(|p| matches!(p, OverlayPrimitive::Marker { .. }));
    assert!(
        !has_error_marker,
        "via drag preview must not fail: {:?}",
        preview.primitives
    );
    let has_moved_via = preview.primitives.iter().any(|p| {
        matches!(p, OverlayPrimitive::Circle { center, .. } if *center == end)
    });
    assert!(
        has_moved_via,
        "via drag preview should show moved via circle at {end:?}: {:?}",
        preview.primitives
    );

    let step_up = state.on_input(
        &Input::PointerUp {
            point: end,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(step_up.commands.len(), 1);
    let cmd = &step_up.commands[0];
    assert_eq!(cmd.id, "route.drag");
    assert_eq!(cmd.params.str("item"), Some(via_uuid.as_str()));

    let reply = reg.invoke(&mut engine, &cmd.id, cmd.params.clone());
    assert!(!reply.is_error, "route.drag via failed: {}", reply.text);

    let board = engine.board().unwrap();
    let moved_via = board
        .vias
        .iter()
        .find(|v| v.uuid == via_uuid)
        .expect("via still exists");
    assert_eq!(moved_via.pos, end, "via should have moved to {end:?}");
    assert_drc_clean(&mut engine);
}

#[test]
fn preview_and_commit_use_same_conflict_mode_when_engine_differs() {
    let mut engine = build_shove_board();
    // Engine defaults to Reject, while DragTool defaults to Shove.
    engine.route_settings.conflict_mode = ConflictMode::Reject;
    let snap = engine.snapshot().unwrap();
    let reg = registry();

    let mut state = new_editor_with_drag_tool();
    let start = Point::mm(15.0, 12.0);
    let end = Point::mm(15.0, 14.0);

    state.on_input(
        &Input::PointerDown {
            point: start,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    state.on_input(
        &Input::PointerMove {
            point: end,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    wait_for_preview_jobs(&mut state);
    assert!(
        !state
            .preview()
            .primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::Marker { .. })),
        "shove preview should succeed"
    );

    let step_up = state.on_input(
        &Input::PointerUp {
            point: end,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(step_up.commands.len(), 1);
    let cmd = &step_up.commands[0];
    assert_eq!(cmd.params.str("mode"), Some("shove"));

    let reply = reg.invoke(&mut engine, &cmd.id, cmd.params.clone());
    assert!(
        !reply.is_error,
        "commit must use preview's mode=shove instead of engine's Reject: {}",
        reply.text
    );
    assert_drc_clean(&mut engine);
}

#[test]
fn offset_readout_follows_units_handle() {
    let engine = build_shove_board();
    let snap = engine.snapshot().unwrap();
    let units = UnitsHandle::default();
    units.set(DisplayUnits::new(LengthUnit::Mil, 1));

    let selection = Arc::new(Mutex::new(Selection::new()));
    let appearance = AppearanceHandle::default();
    let mut state = EditorState::with_default_tool(Box::new(SelectTool::new(
        selection.clone(),
        appearance.clone(),
        PrefsHandle::default(),
    )));
    state.push_tool(
        Box::new(DragTool::new(selection, appearance).with_units(units)),
        &snap,
    );

    let start = Point::mm(15.0, 12.0);
    let end = Point::mm(15.254, 11.492); // +10.0mil, -20.0mil
    state.on_input(
        &Input::PointerDown {
            point: start,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    state.on_input(
        &Input::PointerMove {
            point: end,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let preview = state.preview();
    let readout = preview
        .primitives
        .iter()
        .find_map(|p| match p {
            OverlayPrimitive::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .expect("offset readout text");
    assert!(
        readout.contains("+10.00 mil") && readout.contains("-20.00 mil"),
        "expected offset readout in mil, got: {readout}"
    );
}

#[test]
fn drag_and_move_readouts_use_fixed_precision() {
    // DisplayUnits fixed-precision readout formatting (UIG-124, UIG-126).
    let mm = DisplayUnits::new(LengthUnit::Mm, 6);
    assert_eq!(mm.format_readout(0), "0.0000 mm");
    assert_eq!(mm.format_readout_signed(0), "0.0000 mm");
    assert_eq!(mm.format_readout_signed(5_000_000), "+5.0000 mm");
    assert_eq!(mm.format_readout_signed(-5_000_000), "-5.0000 mm");

    let mil = DisplayUnits::new(LengthUnit::Mil, 1);
    assert_eq!(mil.format_readout(254_000), "10.00 mil");
    assert_eq!(mil.format_readout_signed(254_000), "+10.00 mil");

    let inch = DisplayUnits::new(LengthUnit::In, 3);
    assert_eq!(inch.format_readout(25_400_000), "1.00000 in");
    assert_eq!(inch.format_readout_signed(25_400_000), "+1.00000 in");

    let um = DisplayUnits::new(LengthUnit::Um, 0);
    assert_eq!(um.format_readout(35_000), "35.0 µm");
    assert_eq!(um.format_readout_signed(35_000), "+35.0 µm");

    // DragTool readout: "ΔX 0.0000 mm, ΔY +5.0000 mm"
    let engine = build_shove_board();
    let snap = engine.snapshot().unwrap();
    let units = UnitsHandle::default();
    let selection = Arc::new(Mutex::new(Selection::new()));
    let appearance = AppearanceHandle::default();
    let mut state = EditorState::with_default_tool(Box::new(SelectTool::new(
        selection.clone(),
        appearance.clone(),
        PrefsHandle::default(),
    )));
    state.push_tool(
        Box::new(DragTool::new(selection.clone(), appearance.clone()).with_units(units.clone())),
        &snap,
    );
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
            point: Point::mm(15.0, 17.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let drag_text = state
        .preview()
        .primitives
        .iter()
        .find_map(|p| match p {
            OverlayPrimitive::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .expect("drag readout text");
    assert_eq!(drag_text, "ΔX 0.0000 mm, ΔY +5.0000 mm");

    // MoveTool readout: "ΔX +6.0000 mm, ΔY +4.0000 mm"
    let r1_uuid = snap.board.footprints[0].uuid.clone();
    {
        let mut sel = selection.lock().unwrap();
        sel.clear();
        sel.add(r1_uuid);
    }
    let mut move_state = EditorState::with_default_tool(Box::new(SelectTool::new(
        selection.clone(),
        appearance.clone(),
        PrefsHandle::default(),
    )));
    move_state.push_tool(
        Box::new(MoveTool::new(selection, appearance, units)),
        &snap,
    );
    let start = snap.board.footprints[0].pos;
    move_state.on_input(
        &Input::PointerDown {
            point: start,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    move_state.on_input(
        &Input::PointerMove {
            point: Point::new(start.x + 6_000_000, start.y + 4_000_000),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let move_text = move_state
        .preview()
        .primitives
        .iter()
        .find_map(|p| match p {
            OverlayPrimitive::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .expect("move readout text");
    assert_eq!(move_text, "ΔX +6.0000 mm, ΔY +4.0000 mm");
}
