use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::tool_state::{decode_tool_state, encode_tool_state, ToolState};
use ticad_edit::tools::drag::DragTool;
use ticad_edit::tools::draw::{DrawShape, DrawTarget, DrawTool};
use ticad_edit::tools::move_tool::MoveTool;
use ticad_edit::{EditorState, Input, Key, Modifiers, MouseButton, Selection, Tool, UnitsHandle};
use ticad_engine::command::{Dispatch, Value};
use ticad_engine::journal_writer::replay_journal_on_board;
use ticad_engine::Engine;
use ticad_model::units::Point;
use ticad_project::{board_hash, Journal, RecordPayload};
use ticad_route::session_state::RouteSegmentGeom;
use ticad_route::{ConflictMode, CornerStyle, Route, Start};
use ticad_testkit::boards::BoardBuilder;

static SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "ticad_tool_state_{prefix}_{}_{id}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn build_test_board() -> Engine {
    BoardBuilder::new()
        .layers(2)
        .outline(0.0, 0.0, 60.0, 40.0)
        .smd2("R1", 10.0, 20.0)
        .smd2("R2", 40.0, 20.0)
        .net("SIG", &[("R1", "2"), ("R2", "1")])
        .track("SIG", "F.Cu", 11.0, 20.0, 15.0, 20.0, 0.25)
        .build()
}

fn open_saved_board_in_temp(prefix: &str) -> (TempDir, PathBuf, Engine, Vec<u8>) {
    let dir = TempDir::new(prefix);
    let board_path = dir.path().join("board.kicad_pcb");
    let mut e = build_test_board();
    e.save(Some(&board_path)).expect("save");
    e.close_clean().expect("close_clean");

    let saved_bytes = fs::read(&board_path).expect("read saved board");

    let mut e2 = Engine::new();
    e2.open(&board_path).expect("open saved board");
    (dir, board_path, e2, saved_bytes)
}

fn read_last_tool_state_record(board_path: &PathBuf, saved_bytes: &[u8]) -> Option<(String, Vec<u8>)> {
    let (_, records) = Journal::read_records(board_path, board_hash(saved_bytes)).ok()??;
    for rec in records.into_iter().rev() {
        if let RecordPayload::ToolState { tool, steps, .. } = rec {
            return Some((tool, steps));
        }
    }
    None
}

fn wait_for_tool_state<F>(
    board_path: &PathBuf,
    saved_bytes: &[u8],
    timeout: Duration,
    pred: F,
) -> (String, Vec<u8>)
where
    F: Fn(&str, &[u8]) -> bool,
{
    let deadline = Instant::now() + timeout;
    loop {
        if let Some((tool, steps)) = read_last_tool_state_record(board_path, saved_bytes)
            && pred(&tool, &steps)
        {
            return (tool, steps);
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for expected tool-state record in journal"
        );
        std::thread::sleep(Duration::from_millis(25));
    }
}

// req: REQ_UI_180
#[test]
fn req_ui_180_partly_routed_track_in_journal_within_1_second() {
    let (_dir, board_path, mut engine, saved_bytes) = open_saved_board_in_temp("partly_routed");
    let mtime_before = fs::metadata(&board_path).expect("metadata").modified().ok();

    engine.route_begin("R1.2", Some("F.Cu"), None, None).expect("route_begin");

    // Step 1: first segment
    engine.route_to(16.0, 20.0).expect("route_to 1");
    let (_tool, bytes1) = wait_for_tool_state(&board_path, &saved_bytes, Duration::from_secs(1), |t, b| {
        t == "route"
            && matches!(
                decode_tool_state(t, b),
                Ok(Some(ToolState::Route(ref s))) if s.segments.len() == 1 && s.vias.is_empty()
            )
    });
    assert!(matches!(
        decode_tool_state("route", &bytes1),
        Ok(Some(ToolState::Route(ref s))) if s.segments.len() == 1
    ));

    // Step 2: second segment
    engine.route_to(22.0, 20.0).expect("route_to 2");
    wait_for_tool_state(&board_path, &saved_bytes, Duration::from_secs(1), |t, b| {
        t == "route"
            && matches!(
                decode_tool_state(t, b),
                Ok(Some(ToolState::Route(ref s))) if s.segments.len() == 2 && s.vias.is_empty()
            )
    });

    // Step 3: via to B.Cu
    engine.route_via(Some("B.Cu")).expect("route_via");
    wait_for_tool_state(&board_path, &saved_bytes, Duration::from_secs(1), |t, b| {
        t == "route"
            && matches!(
                decode_tool_state(t, b),
                Ok(Some(ToolState::Route(ref s))) if s.segments.len() == 2 && s.vias.len() == 1
            )
    });

    // Step 4: third segment on B.Cu (without committing)
    engine.route_to(28.0, 20.0).expect("route_to 3");
    let (tool, bytes4) = wait_for_tool_state(&board_path, &saved_bytes, Duration::from_secs(1), |t, b| {
        t == "route"
            && matches!(
                decode_tool_state(t, b),
                Ok(Some(ToolState::Route(ref s))) if s.segments.len() == 3 && s.vias.len() == 1
            )
    });
    let decoded = decode_tool_state(&tool, &bytes4)
        .expect("decode")
        .expect("non-empty");
    match decoded {
        ToolState::Route(state) => {
            assert_eq!(state.segments.len(), 3);
            assert_eq!(state.vias.len(), 1);
            assert_eq!(state.layer, "B.Cu");
            assert_eq!(state.head, [28_000_000, 20_000_000]);
            assert_eq!(state.segments[0].layer, "F.Cu");
            assert_eq!(state.segments[1].layer, "F.Cu");
            assert_eq!(state.segments[2].layer, "B.Cu");
            assert_eq!(
                state.segments[1].geom,
                RouteSegmentGeom::Segment {
                    a: [16_000_000, 20_000_000],
                    b: [22_000_000, 20_000_000],
                }
            );
            assert_eq!(
                state.segments[2].geom,
                RouteSegmentGeom::Segment {
                    a: [22_000_000, 20_000_000],
                    b: [28_000_000, 20_000_000],
                }
            );
            assert_eq!(state.vias[0].pos, [22_000_000, 20_000_000]);
        }
        other => panic!("expected Route state, got {other:?}"),
    }

    // Board file on disk is completely untouched.
    assert_eq!(fs::read(&board_path).expect("read board"), saved_bytes);
    assert_eq!(
        fs::metadata(&board_path).expect("metadata").modified().ok(),
        mtime_before
    );

    engine.route_abort().expect("route_abort");
}

#[test]
fn tool_state_round_trips_for_route_draw_move_and_drag() {
    let engine = build_test_board();
    let snap = engine.snapshot().expect("snapshot");

    // 1. Route session round-trip
    let mut route = Route::begin_on(
        snap.clone(),
        Start::Pad("R1.2"),
        Some(ticad_model::LayerId::F_CU),
        None,
        ticad_route::RouteSettings::default(),
    )
    .expect("begin route");
    let snap = route.snapshot().expect("route snap").clone();
    let idx = snap.index().expect("index");
    route.settings.conflict_mode = ConflictMode::Walkaround;
    route.settings.corner_style = CornerStyle::Ortho90;
    let _ = route.to(&snap.board, idx, Point::mm(16.0, 20.0));
    let _ = route.via(&snap.board, idx, ticad_model::LayerId::B_CU);
    let _ = route.to(&snap.board, idx, Point::mm(22.0, 20.0));

    let route_state = ToolState::Route(Box::new(route.persist(&snap.board)));
    let (tool_id, encoded) = encode_tool_state(&route_state);
    let decoded = decode_tool_state(&tool_id, &encoded)
        .expect("decode")
        .expect("some");
    assert_eq!(decoded, route_state);

    if let ToolState::Route(rs) = decoded {
        let resumed = Route::resume(*rs, Arc::clone(&snap)).expect("resume route");
        assert_eq!(resumed.start, route.start);
        assert_eq!(resumed.head, route.head);
        assert_eq!(resumed.layer, route.layer);
        assert_eq!(resumed.tracks.len(), route.tracks.len());
        assert_eq!(resumed.vias.len(), route.vias.len());
        assert_eq!(resumed.settings.conflict_mode, ConflictMode::Walkaround);
        assert_eq!(resumed.settings.corner_style, CornerStyle::Ortho90);
        assert_eq!(resumed.tracks[0].uuid, route.tracks[0].uuid);
        assert_eq!(resumed.vias[0].uuid, route.vias[0].uuid);
    } else {
        panic!("expected Route");
    }

    // 2. DrawTool round-trip
    let mut draw = DrawTool::new(AppearanceHandle::default())
        .with_shape(DrawShape::Polygon)
        .with_target(DrawTarget::Zone);
    draw.on_input(&Input::Point(Point::mm(2.0, 2.0)), &snap);
    draw.on_input(&Input::Point(Point::mm(10.0, 2.0)), &snap);
    draw.on_input(&Input::Point(Point::mm(10.0, 10.0)), &snap);
    let draw_state = draw.persist().expect("draw persist");
    let (tool_id, encoded) = encode_tool_state(&draw_state);
    let decoded = decode_tool_state(&tool_id, &encoded)
        .expect("decode")
        .expect("some");
    assert_eq!(decoded, draw_state);

    let mut draw_resumed = DrawTool::new(AppearanceHandle::default());
    draw_resumed.resume(decoded, &snap).expect("resume draw");
    assert_eq!(draw_resumed.persist(), Some(draw_state));

    // 3. MoveTool round-trip (uses footprint UUID)
    let fp_uuid = snap.board.footprints[0].uuid.clone();
    let sel = Arc::new(Mutex::new(Selection::new()));
    sel.lock().unwrap().replace(vec![fp_uuid.clone()]);
    let mut move_tool = MoveTool::new(sel.clone(), AppearanceHandle::default(), UnitsHandle::default());
    move_tool.on_input(
        &Input::PointerDown {
            point: Point::mm(10.0, 20.0),
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
        },
        &snap,
    );
    move_tool.on_input(
        &Input::PointerMove {
            point: Point::mm(13.0, 22.0),
            modifiers: Modifiers::default(),
        },
        &snap,
    );
    let move_state = move_tool.persist().expect("move persist");
    match &move_state {
        ToolState::Move(ms) => {
            assert_eq!(ms.item_uuids, vec![fp_uuid.clone()]);
            assert_eq!(ms.anchor, [10_000_000, 20_000_000]);
            assert_eq!(ms.offset, [3_000_000, 2_000_000]);
        }
        other => panic!("expected Move state, got {other:?}"),
    }
    let (tool_id, encoded) = encode_tool_state(&move_state);
    let decoded = decode_tool_state(&tool_id, &encoded)
        .expect("decode")
        .expect("some");
    assert_eq!(decoded, move_state);

    let mut move_resumed = MoveTool::new(
        Arc::new(Mutex::new(Selection::new())),
        AppearanceHandle::default(),
        UnitsHandle::default(),
    );
    move_resumed.resume(decoded, &snap).expect("resume move");
    assert_eq!(move_resumed.persist(), Some(move_state));

    // 4. DragTool round-trip (uses track UUID)
    let trk_uuid = snap.board.tracks[0].uuid.clone();
    let mut drag_tool = DragTool::new(sel, AppearanceHandle::default());
    drag_tool.on_input(
        &Input::PointerDown {
            point: Point::mm(13.0, 20.0),
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
        },
        &snap,
    );
    drag_tool.on_input(
        &Input::PointerMove {
            point: Point::mm(13.0, 22.0),
            modifiers: Modifiers::default(),
        },
        &snap,
    );
    let drag_state = drag_tool.persist().expect("drag persist");
    match &drag_state {
        ToolState::Drag(ds) => {
            assert_eq!(ds.anchor, [13_000_000, 20_000_000]);
            assert_eq!(ds.offset, [0, 2_000_000]);
            assert!(format!("{:?}", ds.target).contains(&trk_uuid));
        }
        other => panic!("expected Drag state, got {other:?}"),
    }
    let (tool_id, encoded) = encode_tool_state(&drag_state);
    let decoded = decode_tool_state(&tool_id, &encoded)
        .expect("decode")
        .expect("some");
    assert_eq!(decoded, drag_state);

    let mut drag_resumed = DragTool::new(Arc::new(Mutex::new(Selection::new())), AppearanceHandle::default());
    drag_resumed.resume(decoded, &snap).expect("resume drag");
    assert_eq!(drag_resumed.persist(), Some(drag_state));
}

#[test]
fn tool_state_cleared_on_commit_and_on_cancel() {
    // Part A: Engine route commit and abort clear tool state in journal
    {
        let (_dir, board_path, mut engine, saved_bytes) = open_saved_board_in_temp("clear_commit");
        engine.route_begin("R1.2", Some("F.Cu"), None, None).expect("route_begin");
        engine.route_to(16.0, 20.0).expect("route_to");
        wait_for_tool_state(&board_path, &saved_bytes, Duration::from_secs(1), |t, _| t == "route");

        engine.route_commit().expect("route_commit");
        wait_for_tool_state(&board_path, &saved_bytes, Duration::from_secs(1), |t, b| {
            t.is_empty() && b.is_empty()
        });

        let base_board = build_test_board().board().expect("board").clone();
        let replayed = replay_journal_on_board(&board_path, &saved_bytes, base_board)
            .expect("replay")
            .expect("some");
        assert!(replayed.last_tool_state.is_none());
    }

    {
        let (_dir, board_path, mut engine, saved_bytes) = open_saved_board_in_temp("clear_abort");
        engine.route_begin("R1.2", Some("F.Cu"), None, None).expect("route_begin");
        engine.route_to(16.0, 20.0).expect("route_to");
        wait_for_tool_state(&board_path, &saved_bytes, Duration::from_secs(1), |t, _| t == "route");

        engine.route_abort().expect("route_abort");
        wait_for_tool_state(&board_path, &saved_bytes, Duration::from_secs(1), |t, b| {
            t.is_empty() && b.is_empty()
        });

        let base_board = build_test_board().board().expect("board").clone();
        let replayed = replay_journal_on_board(&board_path, &saved_bytes, base_board)
            .expect("replay")
            .expect("some");
        assert!(replayed.last_tool_state.is_none());
    }

    // Part B: EditorState with DrawTool: pointer moves do not grow journal; cancel clears it
    {
        let (_dir, board_path, engine, saved_bytes) = open_saved_board_in_temp("clear_editor");
        let snap = engine.snapshot().expect("snapshot");
        let mut editor = EditorState::new();
        if let Some(sender) = engine.tool_state_sender() {
            editor.attach_tool_state_sender(sender);
        }
        let draw = DrawTool::new(AppearanceHandle::default()).with_shape(DrawShape::Polygon);
        editor.push_tool(Box::new(draw), &snap);

        editor.on_input(&Input::Point(Point::mm(2.0, 2.0)), &snap);
        wait_for_tool_state(&board_path, &saved_bytes, Duration::from_secs(1), |t, _| t == "draw");

        let count_before_moves = Journal::read_records(&board_path, board_hash(&saved_bytes))
            .expect("read")
            .expect("some")
            .1
            .len();

        for i in 1..=20 {
            editor.on_input(
                &Input::PointerMove {
                    point: Point::mm(2.0 + i as f64, 5.0),
                    modifiers: Modifiers::default(),
                },
                &snap,
            );
        }
        engine.flush_journal();

        let count_after_moves = Journal::read_records(&board_path, board_hash(&saved_bytes))
            .expect("read")
            .expect("some")
            .1
            .len();
        assert_eq!(
            count_before_moves, count_after_moves,
            "pointer-move previews must not grow the journal"
        );

        // Changing an option DOES update tool state
        editor.on_input(
            &Input::Value {
                name: "width".into(),
                value: Value::Length(400_000),
            },
            &snap,
        );
        wait_for_tool_state(&board_path, &saved_bytes, Duration::from_secs(1), |t, b| {
            t == "draw"
                && matches!(
                    decode_tool_state(t, b),
                    Ok(Some(ToolState::Draw(ref d))) if d.width_nm == Some(400_000)
                )
        });

        // Cancelling writes an empty tool-state record
        editor.on_input(
            &Input::Key {
                key: Key::Escape,
                modifiers: Modifiers::default(),
            },
            &snap,
        );
        wait_for_tool_state(&board_path, &saved_bytes, Duration::from_secs(1), |t, b| {
            t.is_empty() && b.is_empty()
        });
    }
}

#[test]
fn persist_costs_under_budget_on_ui_thread() {
    let engine = build_test_board();
    let snap = engine.snapshot().expect("snapshot");

    let mut draw = DrawTool::new(AppearanceHandle::default()).with_shape(DrawShape::Polygon);
    for i in 0..16 {
        draw.on_input(&Input::Point(Point::mm(i as f64, 5.0)), &snap);
    }

    let mut route = Route::begin_on(
        snap.clone(),
        Start::Pad("R1.2"),
        Some(ticad_model::LayerId::F_CU),
        None,
        ticad_route::RouteSettings::default(),
    )
    .expect("begin route");
    let snap = route.snapshot().expect("route snap").clone();
    let idx = snap.index().expect("index");
    for i in 1..=8 {
        let _ = route.to(&snap.board, idx, Point::mm(11.0 + i as f64, 20.0));
    }

    let t0 = Instant::now();
    for _ in 0..100 {
        let _ = std::hint::black_box(draw.persist());
        let _ = std::hint::black_box(route.persist(&snap.board));
    }
    let elapsed_per_call = t0.elapsed() / 200;
    assert!(
        elapsed_per_call < Duration::from_millis(1),
        "persist() took {:?} per call, exceeding 1 ms UI-thread budget",
        elapsed_per_call
    );
}

#[test]
fn tool_state_survives_save_mid_route() {
    let (_dir, board_path, mut engine, saved_bytes) = open_saved_board_in_temp("save_mid_route");
    engine.route_begin("R1.2", Some("F.Cu"), None, None).expect("route_begin");
    engine.route_to(16.0, 20.0).expect("route_to");
    wait_for_tool_state(&board_path, &saved_bytes, Duration::from_secs(1), |t, b| {
        t == "route"
            && matches!(
                decode_tool_state(t, b),
                Ok(Some(ToolState::Route(ref s))) if s.segments.len() == 1
            )
    });

    // Save mid-route (compacts the journal against the newly saved board hash).
    engine.save(None).expect("save mid-route");
    let new_saved_bytes = fs::read(&board_path).expect("read saved board");
    let (tool, bytes) = wait_for_tool_state(&board_path, &new_saved_bytes, Duration::from_secs(1), |t, b| {
        t == "route"
            && matches!(
                decode_tool_state(t, b),
                Ok(Some(ToolState::Route(ref s))) if s.segments.len() == 1
            )
    });
    assert_eq!(tool, "route");
    assert!(matches!(
        decode_tool_state(&tool, &bytes),
        Ok(Some(ToolState::Route(ref s)))
            if s.segments.len() == 1 && s.head == [16_000_000, 20_000_000]
    ));

    engine.route_abort().expect("route_abort");
}

#[test]
fn tool_state_cleared_on_restore_and_persists_route_options() {
    let (_dir, board_path, mut engine, saved_bytes) = open_saved_board_in_temp("restore_mid_route");
    engine.checkpoint("before_route").expect("checkpoint");
    engine.route_begin("R1.2", Some("F.Cu"), None, None).expect("route_begin");
    engine.route_to(16.0, 20.0).expect("route_to");
    wait_for_tool_state(&board_path, &saved_bytes, Duration::from_secs(1), |t, _| t == "route");

    // Changing route.options while a route is active persists the updated settings.
    let reg = ticad_edit::commands::registry();
    let mut params = ticad_engine::command::Params::new();
    params.0.insert("corner".into(), Value::Text("90".into()));
    let reply = reg.dispatch(&mut engine, "route.options", params);
    assert!(!reply.is_error, "route.options failed: {}", reply.text);
    wait_for_tool_state(&board_path, &saved_bytes, Duration::from_secs(1), |t, b| {
        t == "route"
            && matches!(
                decode_tool_state(t, b),
                Ok(Some(ToolState::Route(ref s))) if s.settings.corner_style == "90"
            )
    });

    // Restoring the checkpoint discards the active route and writes an empty tool-state record.
    engine.restore("before_route").expect("restore");
    wait_for_tool_state(&board_path, &saved_bytes, Duration::from_secs(1), |t, b| {
        t.is_empty() && b.is_empty()
    });
}

#[test]
fn clean_close_and_reopen_mid_route_leave_no_journal() {
    // 1. close_clean while a route is active must remove the journal and not recreate it.
    {
        let (_dir, board_path, mut engine, saved_bytes) = open_saved_board_in_temp("clean_close_route");
        engine.route_begin("R1.2", Some("F.Cu"), None, None).expect("route_begin");
        engine.route_to(16.0, 20.0).expect("route_to");
        wait_for_tool_state(&board_path, &saved_bytes, Duration::from_secs(1), |t, _| t == "route");
        assert!(Journal::path_for_board(&board_path).exists());

        engine.close_clean().expect("close_clean");
        assert!(
            !Journal::path_for_board(&board_path).exists(),
            "journal must not exist after close_clean with active route"
        );
    }

    // 2. Reopening the same path while a route is active must not leave a journal behind.
    {
        let (_dir, board_path, mut engine, saved_bytes) = open_saved_board_in_temp("reopen_route");
        engine.route_begin("R1.2", Some("F.Cu"), None, None).expect("route_begin");
        engine.route_to(16.0, 20.0).expect("route_to");
        wait_for_tool_state(&board_path, &saved_bytes, Duration::from_secs(1), |t, _| t == "route");
        assert!(Journal::path_for_board(&board_path).exists());

        engine.open(&board_path).expect("reopen same path");
        assert!(
            !Journal::path_for_board(&board_path).exists(),
            "journal must not exist after reopening the same path with active route"
        );
    }
}
