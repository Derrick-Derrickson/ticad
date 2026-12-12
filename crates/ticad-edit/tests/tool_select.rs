use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::pick::{pick, Filter};
use ticad_edit::prefs::{PrefValue, PrefsHandle};
use ticad_edit::tools::select::{
    LeftDragMode, SelectTool, PREF_DRAG_UNSELECTED, PREF_LEFT_DRAG_MODE,
};
use ticad_edit::commands::registry;
use ticad_edit::{
    EditorState, Input, Key, Modifiers, MouseButton, OverlayPrimitive, Selection, Tool,
    ToolCommand, ToolOutcome, ToolStep,
};
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_model::item::ItemKind;
use ticad_model::units::Point;
use ticad_model::Board;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_tool_select_test_{}_{}_{:?}",
            name,
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self { path: dir }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn corpus_board_src() -> PathBuf {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors()
        .map(|a| a.join(rel))
        .find(|p| p.exists())
        .expect("corpus board not found")
}

fn open_corpus_copy(name: &str) -> (TempDir, Engine, Arc<Snapshot>) {
    let dir = TempDir::new(name);
    let dst = dir.path.join("pic_programmer.kicad_pcb");
    fs::copy(corpus_board_src(), &dst).unwrap();

    let mut e = Engine::new();
    e.open(&dst).unwrap();
    let snap = e.snapshot().unwrap();
    (dir, e, snap)
}

fn empty_snapshot() -> Snapshot {
    Snapshot::new(0, Arc::new(Board::new()))
}

struct DummyMultiStepTool {
    points: Vec<Point>,
}

impl DummyMultiStepTool {
    fn new() -> Self {
        Self { points: Vec::new() }
    }
}

impl Tool for DummyMultiStepTool {
    fn id(&self) -> &str {
        "draw.line"
    }

    fn on_input(&mut self, input: &Input, _snapshot: &Snapshot) -> ToolStep {
        match input {
            Input::Point(p) => {
                self.points.push(*p);
                ToolStep::cont()
            }
            Input::Key { key: Key::Enter, .. } => self.finish(_snapshot),
            _ => ToolStep::cont(),
        }
    }

    fn cancel(&mut self) -> ToolStep {
        if !self.points.is_empty() {
            self.points.clear();
            ToolStep::cont()
        } else {
            ToolStep::cancel()
        }
    }

    fn finish(&mut self, _snapshot: &Snapshot) -> ToolStep {
        self.points.clear();
        ToolStep::finish(vec![ToolCommand::new("draw.commit", Params::new())])
    }
}

fn drag(state: &mut EditorState, from: Point, to: Point, snap: &Snapshot) -> ToolStep {
    state.on_input(
        &Input::PointerDown {
            point: from,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        snap,
    );
    state.on_input(
        &Input::PointerMove { point: to, modifiers: Modifiers::NONE },
        snap,
    );
    state.on_input(
        &Input::PointerUp {
            point: to,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        snap,
    )
}

// req: REQ_UI_209
#[test]
fn req_ui_209_escape_cancels_then_leaves_tool() {
    let snap = empty_snapshot();
    let selection = Arc::new(Mutex::new(Selection::new()));
    let select = SelectTool::new(
        selection.clone(),
        AppearanceHandle::default(),
        PrefsHandle::default(),
    );
    let mut state = EditorState::with_default_tool(Box::new(select));

    // Push a multi-step tool and start an operation.
    state.activate_tool(Box::new(DummyMultiStepTool::new()), &snap);
    assert_eq!(state.active_tool_id(), Some("draw.line"));
    state.on_input(&Input::Point(Point::mm(10.0, 10.0)), &snap);

    // First Escape cancels the in-progress operation, staying in the tool.
    let s1 = state.on_input(
        &Input::Key { key: Key::Escape, modifiers: Modifiers::NONE },
        &snap,
    );
    assert_eq!(s1.outcome, ToolOutcome::Continue);
    assert_eq!(state.active_tool_id(), Some("draw.line"));

    // Second Escape (now idle) leaves the tool and returns to Select.
    let s2 = state.on_input(
        &Input::Key { key: Key::Escape, modifiers: Modifiers::NONE },
        &snap,
    );
    assert_eq!(s2.outcome, ToolOutcome::Cancel);
    assert_eq!(state.active_tool_id(), Some("select"));

    // Escape in Select while a rectangle drag is in progress cancels the drag without leaving Select.
    state.on_input(
        &Input::PointerDown {
            point: Point::mm(0.0, 0.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    state.on_input(
        &Input::PointerMove { point: Point::mm(20.0, 20.0), modifiers: Modifiers::NONE },
        &snap,
    );
    assert!(!state.preview().is_empty());

    let s3 = state.on_input(
        &Input::Key { key: Key::Escape, modifiers: Modifiers::NONE },
        &snap,
    );
    assert_eq!(s3.outcome, ToolOutcome::Continue);
    assert!(state.preview().is_empty());
    assert_eq!(state.active_tool_id(), Some("select"));
}

// req: REQ_UI_210
#[test]
fn req_ui_210_select_tool_when_no_other_tool() {
    let (_dir, _engine, snap) = open_corpus_copy("default_select");
    let selection = Arc::new(Mutex::new(Selection::new()));
    let appearance = AppearanceHandle::default();
    let prefs = PrefsHandle::default();

    let select = SelectTool::new(selection.clone(), appearance.clone(), prefs);
    let mut state = EditorState::with_default_tool(Box::new(select));

    // Select is active initially when no other tool is active.
    assert_eq!(state.active_tool_id(), Some("select"));
    assert_eq!(state.tools.depth(), 1);

    // Activating another tool makes it active; finishing returns to Select.
    state.activate_tool(Box::new(DummyMultiStepTool::new()), &snap);
    assert_eq!(state.active_tool_id(), Some("draw.line"));
    let fin = state.finish(&snap);
    assert_eq!(fin.outcome, ToolOutcome::Finish);
    assert_eq!(state.active_tool_id(), Some("select"));

    // Popping another tool also returns to Select.
    state.push_tool(Box::new(DummyMultiStepTool::new()), &snap);
    assert_eq!(state.active_tool_id(), Some("draw.line"));
    assert!(state.pop_tool(&snap).is_some());
    assert_eq!(state.active_tool_id(), Some("select"));

    // Clicking with Select active picks through `pick` and updates selection.
    let fp = snap.board.footprints.iter().next().expect("corpus board has footprints");
    let click_pt = fp.pos;
    let picked = pick(
        click_pt,
        500_000,
        &Filter::all(),
        &appearance.get(),
        &snap,
    );
    assert!(!picked.is_empty(), "expected a pickable item at footprint pos");

    state.on_input(
        &Input::PointerDown {
            point: click_pt,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    state.on_input(
        &Input::PointerUp {
            point: click_pt,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(selection.lock().unwrap().items(), &[picked[0].uuid.clone()]);
}

// req: REQ_UI_125
#[test]
fn req_ui_125_left_drag_rectangle_or_move() {
    let (_dir, mut engine, snap) = open_corpus_copy("left_drag_mode");
    let reg = registry();
    let selection = Arc::new(Mutex::new(Selection::new()));
    let appearance = AppearanceHandle::default();
    let prefs = PrefsHandle::default();

    let select = SelectTool::new(selection.clone(), appearance.clone(), prefs.clone());
    assert_eq!(select.left_drag_mode(), LeftDragMode::Rectangle);
    let mut state = EditorState::with_default_tool(Box::new(select));

    let fp = snap
        .board
        .footprints
        .iter()
        .find(|f| !f.locked)
        .expect("corpus board has unlocked footprints")
        .clone();
    let dx = 5_000_000;
    let dy = 3_000_000;
    let start = fp.pos;
    let end = Point::new(start.x + dx, start.y + dy);
    let picked = pick(start, 500_000, &Filter::all(), &appearance.get(), &snap);
    assert!(!picked.is_empty());
    selection.lock().unwrap().replace([picked[0].uuid.clone()]);

    // Mode 1: Rectangle (default) — dragging over a selected object draws a selection rectangle.
    prefs
        .set(PREF_LEFT_DRAG_MODE, PrefValue::String("rectangle".into()))
        .unwrap();
    state.on_input(
        &Input::PointerDown {
            point: start,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    state.on_input(
        &Input::PointerMove { point: end, modifiers: Modifiers::NONE },
        &snap,
    );
    assert!(
        state
            .preview()
            .primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::Rect { .. })),
        "expected selection rectangle preview in rectangle mode"
    );
    let rect_step = state.on_input(
        &Input::PointerUp {
            point: end,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(
        rect_step.commands.is_empty(),
        "rectangle drag must not emit a move command"
    );

    // Mode 2: Move — dragging over a selected object emits the registry's `place.move` command.
    prefs
        .set(PREF_LEFT_DRAG_MODE, PrefValue::String("move".into()))
        .unwrap();
    selection.lock().unwrap().replace([picked[0].uuid.clone()]);
    let move_step = drag(&mut state, start, end, &snap);
    assert_eq!(move_step.commands.len(), 1);
    let cmd = &move_step.commands[0];
    assert_eq!(cmd.id, "place.move");
    assert_eq!(cmd.params.str("reference"), Some(fp.reference.as_str()));
    assert_eq!(cmd.params.get("x"), Some(&Value::Length(fp.pos.x + dx)));
    assert_eq!(cmd.params.get("y"), Some(&Value::Length(fp.pos.y + dy)));

    let reply = reg.invoke(&mut engine, &cmd.id, cmd.params.clone());
    assert!(!reply.is_error, "place.move failed: {}", reply.text);
    let moved_snap = engine.snapshot().unwrap();
    let moved_fp = moved_snap
        .board
        .footprints
        .iter()
        .find(|f| f.reference == fp.reference)
        .unwrap();
    assert_eq!(moved_fp.pos, Point::new(fp.pos.x + dx, fp.pos.y + dy));
}

// req: REQ_UI_126
#[test]
fn req_ui_126_drag_unselected_object_setting() {
    let (_dir, mut engine, snap) = open_corpus_copy("drag_unselected");
    let reg = registry();
    let selection = Arc::new(Mutex::new(Selection::new()));
    let appearance = AppearanceHandle::default();
    let prefs = PrefsHandle::default();

    let select = SelectTool::new(selection.clone(), appearance.clone(), prefs.clone());
    assert!(!select.drag_unselected());
    let mut state = EditorState::with_default_tool(Box::new(select));

    prefs
        .set(PREF_LEFT_DRAG_MODE, PrefValue::String("move".into()))
        .unwrap();

    let fp = snap
        .board
        .footprints
        .iter()
        .find(|f| !f.locked)
        .expect("corpus board has unlocked footprints")
        .clone();
    let dx = 4_000_000;
    let dy = -2_000_000;
    let start = fp.pos;
    let end = Point::new(start.x + dx, start.y + dy);

    // Ensure nothing is selected.
    selection.lock().unwrap().clear();

    // Setting = false: dragging an unselected object must NOT move it.
    prefs.set(PREF_DRAG_UNSELECTED, PrefValue::Bool(false)).unwrap();
    let step_no = drag(&mut state, start, end, &snap);
    assert!(
        step_no.commands.is_empty(),
        "dragging unselected object with drag_unselected=false must not emit move command"
    );

    // Setting = true: dragging an unselected object moves it via the registry's `place.move` command.
    selection.lock().unwrap().clear();
    prefs.set(PREF_DRAG_UNSELECTED, PrefValue::Bool(true)).unwrap();
    let step_yes = drag(&mut state, start, end, &snap);
    assert_eq!(step_yes.commands.len(), 1);
    let cmd = &step_yes.commands[0];
    assert_eq!(cmd.id, "place.move");
    assert_eq!(cmd.params.str("reference"), Some(fp.reference.as_str()));
    assert_eq!(cmd.params.get("x"), Some(&Value::Length(fp.pos.x + dx)));
    assert_eq!(cmd.params.get("y"), Some(&Value::Length(fp.pos.y + dy)));

    let reply = reg.invoke(&mut engine, &cmd.id, cmd.params.clone());
    assert!(!reply.is_error, "place.move failed: {}", reply.text);
    let moved_snap = engine.snapshot().unwrap();
    let moved_fp = moved_snap
        .board
        .footprints
        .iter()
        .find(|f| f.reference == fp.reference)
        .unwrap();
    assert_eq!(moved_fp.pos, Point::new(fp.pos.x + dx, fp.pos.y + dy));
}

#[test]
fn move_drag_pad_hit_resolves_to_parent_footprint() {
    let (_dir, mut engine, snap) = open_corpus_copy("pad_hit_move");
    let reg = registry();
    let selection = Arc::new(Mutex::new(Selection::new()));
    let appearance = AppearanceHandle::default();
    let prefs = PrefsHandle::default();
    let select = SelectTool::new(selection.clone(), appearance.clone(), prefs.clone());
    let mut state = EditorState::with_default_tool(Box::new(select));
    prefs
        .set(PREF_LEFT_DRAG_MODE, PrefValue::String("move".into()))
        .unwrap();

    // Find an unlocked footprint with a pad whose position picks as Pad.
    let (fp, pad_pt) = snap
        .board
        .footprints
        .iter()
        .filter(|f| !f.locked)
        .find_map(|f| {
            f.pads.iter().find_map(|p| {
                let pt = p.pos;
                let picked = pick(pt, 500_000, &Filter::all(), &appearance.get(), &snap);
                if picked.first().is_some_and(|c| c.kind == ItemKind::Pad && c.uuid == p.uuid) {
                    Some((f.clone(), pt))
                } else {
                    None
                }
            })
        })
        .expect("expected a pickable pad on an unlocked footprint");

    // Parent footprint is selected, drag starts on its pad.
    selection.lock().unwrap().replace([fp.uuid.clone()]);
    let dx = 2_000_000;
    let dy = 1_500_000;
    let step = drag(&mut state, pad_pt, Point::new(pad_pt.x + dx, pad_pt.y + dy), &snap);
    assert_eq!(step.commands.len(), 1);
    let cmd = &step.commands[0];
    assert_eq!(cmd.id, "place.move");
    assert_eq!(cmd.params.str("reference"), Some(fp.reference.as_str()));
    assert_eq!(cmd.params.get("x"), Some(&Value::Length(fp.pos.x + dx)));
    assert_eq!(cmd.params.get("y"), Some(&Value::Length(fp.pos.y + dy)));

    let reply = reg.invoke(&mut engine, &cmd.id, cmd.params.clone());
    assert!(!reply.is_error, "place.move failed: {}", reply.text);
    let moved_snap = engine.snapshot().unwrap();
    let moved_fp = moved_snap
        .board
        .footprints
        .iter()
        .find(|f| f.reference == fp.reference)
        .unwrap();
    assert_eq!(moved_fp.pos, Point::new(fp.pos.x + dx, fp.pos.y + dy));
}

#[test]
fn move_drag_multi_footprint_emits_one_place_move_each() {
    let (_dir, mut engine, snap) = open_corpus_copy("multi_fp_move");
    let reg = registry();
    let selection = Arc::new(Mutex::new(Selection::new()));
    let appearance = AppearanceHandle::default();
    let prefs = PrefsHandle::default();
    let select = SelectTool::new(selection.clone(), appearance.clone(), prefs.clone());
    let mut state = EditorState::with_default_tool(Box::new(select));
    prefs
        .set(PREF_LEFT_DRAG_MODE, PrefValue::String("move".into()))
        .unwrap();

    let fps: Vec<_> = snap
        .board
        .footprints
        .iter()
        .filter(|f| !f.locked)
        .take(2)
        .cloned()
        .collect();
    assert_eq!(fps.len(), 2, "expected at least two unlocked footprints");

    selection
        .lock()
        .unwrap()
        .replace([fps[0].uuid.clone(), fps[1].uuid.clone()]);
    let dx = 3_000_000;
    let dy = -1_000_000;
    let start = fps[0].pos;
    let end = Point::new(start.x + dx, start.y + dy);
    let step = drag(&mut state, start, end, &snap);
    assert_eq!(step.commands.len(), 2);

    for (cmd, fp) in step.commands.iter().zip(fps.iter()) {
        assert_eq!(cmd.id, "place.move");
        assert_eq!(cmd.params.str("reference"), Some(fp.reference.as_str()));
        let reply = reg.invoke(&mut engine, &cmd.id, cmd.params.clone());
        assert!(!reply.is_error, "place.move failed: {}", reply.text);
    }

    let moved_snap = engine.snapshot().unwrap();
    for fp in &fps {
        let moved = moved_snap
            .board
            .footprints
            .iter()
            .find(|f| f.reference == fp.reference)
            .unwrap();
        assert_eq!(moved.pos, Point::new(fp.pos.x + dx, fp.pos.y + dy));
    }
}

#[test]
fn move_drag_non_footprint_falls_back_to_rectangle() {
    let (_dir, _engine, snap) = open_corpus_copy("non_fp_fallback");
    let selection = Arc::new(Mutex::new(Selection::new()));
    let appearance = AppearanceHandle::default();
    let prefs = PrefsHandle::default();
    let select = SelectTool::new(selection.clone(), appearance.clone(), prefs.clone());
    let mut state = EditorState::with_default_tool(Box::new(select));
    prefs
        .set(PREF_LEFT_DRAG_MODE, PrefValue::String("move".into()))
        .unwrap();
    prefs.set(PREF_DRAG_UNSELECTED, PrefValue::Bool(true)).unwrap();

    let track = snap
        .board
        .tracks
        .iter()
        .next()
        .expect("corpus board has tracks");
    let (start, _) = track.endpoints();
    let end = Point::new(start.x + 2_000_000, start.y + 2_000_000);

    selection.lock().unwrap().replace([track.uuid.clone()]);
    let step = drag(&mut state, start, end, &snap);
    assert!(
        step.commands.is_empty(),
        "dragging a non-footprint without edit.move must fall back to rectangle and emit no commands"
    );
}

#[test]
fn drag_unselected_with_remove_or_toggle_modifier_preserves_selection() {
    let (_dir, _engine, snap) = open_corpus_copy("drag_unselected_mods");
    let selection = Arc::new(Mutex::new(Selection::new()));
    let appearance = AppearanceHandle::default();
    let prefs = PrefsHandle::default();

    let select = SelectTool::new(selection.clone(), appearance, prefs.clone());
    let mut state = EditorState::with_default_tool(Box::new(select));
    prefs
        .set(PREF_LEFT_DRAG_MODE, PrefValue::String("move".into()))
        .unwrap();
    prefs.set(PREF_DRAG_UNSELECTED, PrefValue::Bool(true)).unwrap();

    let fp = snap
        .board
        .footprints
        .iter()
        .find(|f| !f.locked)
        .expect("corpus board has unlocked footprints")
        .clone();
    let other_uuid = "preserved-selection-uuid".to_string();
    selection.lock().unwrap().replace([other_uuid.clone()]);

    let start = fp.pos;
    let end = Point::new(start.x + 2_000_000, start.y + 2_000_000);
    let ctrl = Modifiers { shift: false, ctrl: true, alt: false };
    let ctrl_shift = Modifiers { shift: true, ctrl: true, alt: false };

    for mods in [ctrl, ctrl_shift] {
        state.on_input(
            &Input::PointerDown {
                point: start,
                button: MouseButton::Left,
                modifiers: mods,
            },
            &snap,
        );
        state.on_input(
            &Input::PointerMove {
                point: end,
                modifiers: mods,
            },
            &snap,
        );
        assert!(
            selection.lock().unwrap().contains(&other_uuid),
            "Remove/Toggle modifier drag on unselected object must not discard existing selection"
        );
        state.on_input(
            &Input::PointerUp {
                point: end,
                button: MouseButton::Left,
                modifiers: mods,
            },
            &snap,
        );
    }
}

#[test]
fn select_tool_move_drag_exposes_move_context() {
    let (_dir, _engine, snap) = open_corpus_copy("move_ctx");
    let selection = Arc::new(Mutex::new(Selection::new()));
    let appearance = AppearanceHandle::default();
    let prefs = PrefsHandle::default();
    let select = SelectTool::new(selection.clone(), appearance.clone(), prefs.clone());
    prefs
        .set(PREF_LEFT_DRAG_MODE, PrefValue::String("move".into()))
        .unwrap();
    let mut state = EditorState::with_default_tool(Box::new(select));

    let fp = snap
        .board
        .footprints
        .iter()
        .find(|f| !f.locked)
        .expect("corpus board has unlocked footprints")
        .clone();
    selection.lock().unwrap().replace([fp.uuid.clone()]);

    assert!(state.move_context().is_none());

    let start = fp.pos;
    let dx = 2_500_000;
    let dy = -1_500_000;
    let mid = Point::new(start.x + dx, start.y + dy);

    state.on_input(
        &Input::PointerDown {
            point: start,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
        },
        &snap,
    );
    state.on_input(
        &Input::PointerMove {
            point: mid,
            modifiers: Modifiers::default(),
        },
        &snap,
    );

    let ctx = state
        .move_context()
        .expect("MoveDrag must expose MoveContext");
    assert_eq!(ctx.footprints, vec![fp.uuid]);
    assert_eq!(ctx.offset, Point::new(dx, dy));
    assert!(ctx.track_ends.is_empty());

    state.on_input(
        &Input::PointerUp {
            point: mid,
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
        },
        &snap,
    );
    assert!(state.move_context().is_none());
}
