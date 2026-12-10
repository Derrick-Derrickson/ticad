use std::sync::{Arc, Mutex};
use ticad_core::{Op, Snapshot};
use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::commands::registry;
use ticad_edit::prefs::PrefsHandle;
use ticad_edit::select_filter::SelectFilterHandle;
use ticad_edit::tools::select_shapes::{SelectLassoTool, SelectLineTool, SelectOutsideTool};
use ticad_edit::{
    EditorState, Input, Key, Modifiers, MouseButton, OverlayPrimitive, Selection, ToolOutcome,
};
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::units::Point;
use ticad_model::{Board, DrillInfo, LayerId, NetId, Track, TrackGeom, UnusedLayers, Via};

fn make_track(uuid: &str, a: Point, b: Point) -> Track {
    Track {
        geom: TrackGeom::Segment { a, b },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId::NONE,
        locked: false,
        uuid: uuid.to_string(),
    }
}

fn make_via(uuid: &str, pos: Point) -> Via {
    Via {
        pos,
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Default::default(),
        uuid: uuid.to_string(),
        drill_info: DrillInfo::default(),
    }
}

fn snapshot_from_board(board: Board) -> Snapshot {
    Snapshot::new(1, Arc::new(board))
}

fn engine_from_board(board: Board) -> Engine {
    let mut engine = Engine::new();
    let dir = std::env::temp_dir().join(format!(
        "ticad_select_shapes_test_{}_{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("board.kicad_pcb");
    engine.new_board(&path, 2, &[], None).unwrap();
    let mut ops = Vec::new();
    for t in &board.tracks {
        ops.push(Op::AddTrack(t.clone()));
    }
    for v in &board.vias {
        ops.push(Op::AddVia(v.clone()));
    }
    if !ops.is_empty() {
        engine.apply(ops).unwrap();
    }
    let _ = std::fs::remove_dir_all(&dir);
    engine
}

// req: REQ_UI_111
#[test]
fn req_ui_111_lasso_selects_enclosed() {
    let mut board = Board::new();
    // Diagonal track inside an L-shaped / diagonal lasso corridor, whose AABB sticks outside.
    // Lasso polygon is a diagonal corridor around (0,0)->(20,20):
    // (2,-2) -> (22,18) -> (18,22) -> (-2,2)
    // Track from (4,4) to (16,16) is completely enclosed by this diagonal corridor,
    // even though its AABB [4..16, 4..16] has corners (4,16) and (16,4) outside the corridor!
    board.tracks.push(make_track(
        "diag-inside",
        Point::mm(4.0, 4.0),
        Point::mm(16.0, 16.0),
    ));
    // Track crossing the lasso boundary: starts inside at (10,10), ends outside at (25,10).
    board.tracks.push(make_track(
        "track-crossing",
        Point::mm(10.0, 10.0),
        Point::mm(25.0, 10.0),
    ));
    // Via completely outside at (30,30).
    board.vias.push(make_via("via-outside", Point::mm(30.0, 30.0)));
    // Via inside at (10,10).
    board.vias.push(make_via("via-inside", Point::mm(10.0, 10.0)));

    let snap = snapshot_from_board(board.clone());
    let selection = Arc::new(Mutex::new(Selection::new()));
    let appearance = AppearanceHandle::default();
    let prefs = PrefsHandle::default();
    let filter = SelectFilterHandle::default();

    let tool = SelectLassoTool::new(
        ticad_edit::selection::SelectionHandle::from_arc(selection.clone()),
        appearance.clone(),
        prefs.clone(),
        filter.clone(),
    );
    let mut state = EditorState::with_default_tool(Box::new(tool));

    let lasso_pts = [
        Point::mm(2.0, -2.0),
        Point::mm(22.0, 18.0),
        Point::mm(18.0, 22.0),
        Point::mm(-2.0, 2.0),
    ];

    state.on_input(
        &Input::PointerDown {
            point: lasso_pts[0],
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    for &pt in &lasso_pts[1..3] {
        state.on_input(
            &Input::PointerMove {
                point: pt,
                modifiers: Modifiers::NONE,
            },
            &snap,
        );
    }
    let preview = state.preview();
    assert!(
        preview
            .primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::Polyline { closed: true, .. })),
        "lasso tool should preview a closed polyline while dragging"
    );

    let step = state.on_input(
        &Input::PointerUp {
            point: lasso_pts[3],
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(step.outcome, ToolOutcome::Finish);

    let sel = selection.lock().unwrap().items().to_vec();
    assert!(sel.contains(&"diag-inside".to_string()), "diagonal track inside lasso must be selected: {sel:?}");
    assert!(sel.contains(&"via-inside".to_string()), "via inside lasso must be selected: {sel:?}");
    assert!(!sel.contains(&"track-crossing".to_string()), "crossing track must not be selected: {sel:?}");
    assert!(!sel.contains(&"via-outside".to_string()), "outside via must not be selected: {sel:?}");

    // Also verify the `select.lasso` registry command accepts its shape as a parameter.
    let reg = registry();
    let mut engine = engine_from_board(board);
    let reply = reg.invoke(
        &mut engine,
        "select.lasso",
        Params::new().text("points", "2,-2 22,18 18,22 -2,2"),
    );
    assert!(!reply.is_error, "select.lasso command failed: {}", reply.text);
    let cmd_sel = reg.selection().items();
    assert!(cmd_sel.contains(&"diag-inside".to_string()));
    assert!(cmd_sel.contains(&"via-inside".to_string()));
    assert!(!cmd_sel.contains(&"track-crossing".to_string()));
    assert!(!cmd_sel.contains(&"via-outside".to_string()));
}

// req: REQ_UI_112
#[test]
fn req_ui_112_line_selects_crossed() {
    let mut board = Board::new();
    // Diagonal track from (0,0) to (20,20). Its AABB is [0..20, 0..20].
    board.tracks.push(make_track(
        "diag-track",
        Point::mm(0.0, 0.0),
        Point::mm(20.0, 20.0),
    ));
    // Horizontal track from (0,10) to (20,10) - crosses the diagonal line (5,15)->(15,5) at (10,10).
    board.tracks.push(make_track(
        "horiz-crossed",
        Point::mm(0.0, 10.0),
        Point::mm(20.0, 10.0),
    ));
    // Track far away.
    board.tracks.push(make_track(
        "far-track",
        Point::mm(50.0, 50.0),
        Point::mm(60.0, 50.0),
    ));

    let snap = snapshot_from_board(board.clone());
    let selection = Arc::new(Mutex::new(Selection::new()));
    let appearance = AppearanceHandle::default();
    let prefs = PrefsHandle::default();
    let filter = SelectFilterHandle::default();

    // Test 1: Draw a line (1,19) -> (5,15) which is inside diag-track's AABB [0..20, 0..20],
    // but does NOT cross diag-track (0,0)->(20,20)! Exact geometry must NOT select diag-track.
    let tool = SelectLineTool::new(
        ticad_edit::selection::SelectionHandle::from_arc(selection.clone()),
        appearance.clone(),
        prefs.clone(),
        filter.clone(),
    );
    let mut state = EditorState::with_default_tool(Box::new(tool));
    state.on_input(
        &Input::PointerDown {
            point: Point::mm(1.0, 19.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let step = state.on_input(
        &Input::PointerUp {
            point: Point::mm(5.0, 15.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(step.outcome, ToolOutcome::Finish);
    assert!(
        selection.lock().unwrap().is_empty(),
        "line inside AABB but not touching diagonal track must select nothing: {:?}",
        selection.lock().unwrap().items()
    );

    // Test 2: Draw a line (5,15) -> (15,5) that crosses both diag-track and horiz-crossed.
    let tool2 = SelectLineTool::new(
        ticad_edit::selection::SelectionHandle::from_arc(selection.clone()),
        appearance.clone(),
        prefs.clone(),
        filter.clone(),
    );
    let mut state2 = EditorState::with_default_tool(Box::new(tool2));
    state2.on_input(&Input::Point(Point::mm(5.0, 15.0)), &snap);
    let preview = state2.preview();
    assert!(
        preview
            .primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::Line { .. })),
        "line tool should preview a Line primitive"
    );
    let step2 = state2.on_input(&Input::Point(Point::mm(15.0, 5.0)), &snap);
    assert_eq!(step2.outcome, ToolOutcome::Finish);

    let sel = selection.lock().unwrap().items().to_vec();
    assert!(sel.contains(&"diag-track".to_string()));
    assert!(sel.contains(&"horiz-crossed".to_string()));
    assert!(!sel.contains(&"far-track".to_string()));

    // Also verify `select.line` command via registry.
    let reg = registry();
    let mut engine = engine_from_board(board);
    let reply = reg.invoke(
        &mut engine,
        "select.line",
        Params::new().text("points", "5,15 15,5"),
    );
    assert!(!reply.is_error, "select.line command failed: {}", reply.text);
    let cmd_sel = reg.selection().items();
    assert!(cmd_sel.contains(&"diag-track".to_string()));
    assert!(cmd_sel.contains(&"horiz-crossed".to_string()));
    assert!(!cmd_sel.contains(&"far-track".to_string()));
}

// req: REQ_UI_113
#[test]
fn req_ui_113_selects_outside_area() {
    let mut board = Board::new();
    // Diagonal track (0,0)->(20,20): AABB [0..20, 0..20] overlaps area [2..6, 14..18],
    // yet the track itself is completely OUTSIDE [2..6, 14..18]!
    board.tracks.push(make_track(
        "diag-outside",
        Point::mm(0.0, 0.0),
        Point::mm(20.0, 20.0),
    ));
    // Via inside the drawn area [2..6, 14..18].
    board.vias.push(make_via("via-inside-area", Point::mm(4.0, 16.0)));
    // Track crossing the drawn area [2..6, 14..18].
    board.tracks.push(make_track(
        "track-crossing-area",
        Point::mm(0.0, 16.0),
        Point::mm(10.0, 16.0),
    ));
    // Via far outside.
    board.vias.push(make_via("via-far-outside", Point::mm(50.0, 50.0)));

    let snap = snapshot_from_board(board.clone());
    let selection = Arc::new(Mutex::new(Selection::new()));
    let appearance = AppearanceHandle::default();
    let prefs = PrefsHandle::default();
    let filter = SelectFilterHandle::default();

    let tool = SelectOutsideTool::new(
        ticad_edit::selection::SelectionHandle::from_arc(selection.clone()),
        appearance.clone(),
        prefs.clone(),
        filter.clone(),
    );
    let mut state = EditorState::with_default_tool(Box::new(tool));
    state.on_input(
        &Input::PointerDown {
            point: Point::mm(2.0, 14.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    state.on_input(
        &Input::PointerMove {
            point: Point::mm(6.0, 18.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let preview = state.preview();
    assert!(
        preview
            .primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::DashedRect { .. })),
        "outside-area tool should preview a DashedRect while dragging"
    );
    let step = state.on_input(
        &Input::PointerUp {
            point: Point::mm(6.0, 18.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(step.outcome, ToolOutcome::Finish);

    let sel = selection.lock().unwrap().items().to_vec();
    assert!(
        sel.contains(&"diag-outside".to_string()),
        "diagonal track outside area (despite AABB overlap) must be selected: {sel:?}"
    );
    assert!(sel.contains(&"via-far-outside".to_string()));
    assert!(!sel.contains(&"via-inside-area".to_string()));
    assert!(!sel.contains(&"track-crossing-area".to_string()));

    // Verify `select.outside` command with polygon parameter.
    let reg = registry();
    let mut engine = engine_from_board(board);
    let reply = reg.invoke(
        &mut engine,
        "select.outside",
        Params::new().text("points", "2,14 6,14 6,18 2,18"),
    );
    assert!(!reply.is_error, "select.outside command failed: {}", reply.text);
    let cmd_sel = reg.selection().items();
    assert!(cmd_sel.contains(&"diag-outside".to_string()));
    assert!(cmd_sel.contains(&"via-far-outside".to_string()));
    assert!(!cmd_sel.contains(&"via-inside-area".to_string()));
    assert!(!cmd_sel.contains(&"track-crossing-area".to_string()));
}

#[test]
fn select_shapes_cancel_and_modifiers() {
    let mut board = Board::new();
    board.vias.push(make_via("v1", Point::mm(5.0, 5.0)));
    board.vias.push(make_via("v2", Point::mm(25.0, 25.0)));
    let snap = snapshot_from_board(board);

    let selection = Arc::new(Mutex::new(Selection::new()));
    selection.lock().unwrap().replace(["v2".to_string()]);
    let appearance = AppearanceHandle::default();
    let prefs = PrefsHandle::default();
    let filter = SelectFilterHandle::default();

    // Cancel clears in-progress lasso without changing selection.
    let tool = SelectLassoTool::new(
        ticad_edit::selection::SelectionHandle::from_arc(selection.clone()),
        appearance.clone(),
        prefs.clone(),
        filter.clone(),
    );
    let mut state = EditorState::with_default_tool(Box::new(tool));
    state.on_input(&Input::Point(Point::mm(0.0, 0.0)), &snap);
    let cancel_step = state.on_input(
        &Input::Key {
            key: Key::Escape,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(cancel_step.outcome, ToolOutcome::Continue);
    assert_eq!(selection.lock().unwrap().items(), &["v2".to_string()]);

    // Shift+lasso adds v1 to existing selection [v2].
    let shift = Modifiers {
        shift: true,
        ctrl: false,
        alt: false,
    };
    state.on_input(
        &Input::PointerDown {
            point: Point::mm(0.0, 0.0),
            button: MouseButton::Left,
            modifiers: shift,
        },
        &snap,
    );
    state.on_input(
        &Input::PointerMove {
            point: Point::mm(10.0, 0.0),
            modifiers: shift,
        },
        &snap,
    );
    state.on_input(
        &Input::PointerMove {
            point: Point::mm(10.0, 10.0),
            modifiers: shift,
        },
        &snap,
    );
    state.on_input(
        &Input::PointerUp {
            point: Point::mm(0.0, 10.0),
            button: MouseButton::Left,
            modifiers: shift,
        },
        &snap,
    );
    let items = selection.lock().unwrap().items().to_vec();
    assert!(items.contains(&"v1".to_string()));
    assert!(items.contains(&"v2".to_string()));
}
