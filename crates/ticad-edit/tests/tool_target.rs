use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::commands::registry;
use ticad_edit::pick::Filter;
use ticad_edit::tool::{Input, Key, Modifiers, MouseButton, Tool, ToolOutcome, ToolStep};
use ticad_edit::tools::target::{TargetEvent, TargetPhase, TargetPickTool, Targets};
use ticad_edit::{EditorState, Selection};
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_model::board::TrackGeom;
use ticad_model::units::Point;

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_tool_target_test_{}_{}_{:?}",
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

struct SelectStub;

impl Tool for SelectStub {
    fn id(&self) -> &str {
        "select"
    }

    fn on_input(&mut self, _input: &Input, _snapshot: &Snapshot) -> ToolStep {
        ToolStep::cont()
    }
}

// req: REQ_UI_123
#[test]
fn req_ui_123_command_acts_on_existing_selection() {
    let (_dir, mut engine, snap) = open_corpus_copy("req_ui_123");
    let reg = registry();

    // Commands that act on a selection declare it in their registry spec.
    for id in [
        "edit.lock",
        "edit.unlock",
        "edit.duplicate",
        "edit.copy",
        "edit.copy_data",
        "edit.move",
        "edit.rotate",
        "edit.rotate_by",
        "edit.flip",
        "component.swap",
    ] {
        let spec = reg.get(id).unwrap_or_else(|| panic!("missing {id}"));
        assert!(
            spec.acts_on_selection,
            "{id} should declare acts_on_selection = true"
        );
    }
    assert!(!reg.get("board.new").unwrap().acts_on_selection);
    assert!(!reg.get("component.explode").unwrap().acts_on_selection);
    assert!(!reg.get("component.absorb").unwrap().acts_on_selection);

    let fp = snap
        .board
        .footprints
        .iter()
        .next()
        .expect("corpus board should have footprints");
    let fp_uuid = fp.uuid.clone();
    assert!(!fp.locked);

    let mut state = EditorState::with_default_tool(Box::new(SelectStub));
    assert!(state.selection.add(fp_uuid.clone()));

    // Targets initialized from a non-empty selection is immediately Ready.
    let targets = Targets::from_selection(&state.selection);
    assert!(targets.is_ready());
    assert_eq!(targets.objects(), std::slice::from_ref(&fp_uuid));
    assert!(targets.status_hint().is_none());

    // Starting a selection-first command tool with existing selection acts immediately
    // without entering a pick phase and pops back to the default select tool.
    let tool = TargetPickTool::new("edit.lock", Params::new(), &state.selection);
    let step = state.push_tool(Box::new(tool), &snap);
    assert_eq!(step.outcome, ToolOutcome::Finish);
    assert_eq!(step.commands.len(), 1);
    assert_eq!(step.commands[0].id, "edit.lock");
    assert_eq!(step.commands[0].params.str("items"), Some(fp_uuid.as_str()));
    assert_eq!(state.active_tool_id(), Some("select"));

    // Executing the emitted command applies to the selected object.
    let reply = reg.invoke(&mut engine, &step.commands[0].id, step.commands[0].params.clone());
    assert!(!reply.is_error, "unexpected error: {}", reply.text);
    let after = engine.snapshot().unwrap();
    let fp_after = after
        .board
        .footprints
        .iter()
        .find(|f| f.uuid == fp_uuid)
        .unwrap();
    assert!(fp_after.locked);
}

// req: REQ_UI_124
#[test]
fn req_ui_124_command_then_pick_objects() {
    let (_dir, mut engine, snap) = open_corpus_copy("req_ui_124");
    let reg = registry();

    let mut fps = snap.board.footprints.iter();
    let fp1 = fps.next().expect("first footprint");
    let fp2 = fps.next().expect("second footprint");
    let fp1_uuid = fp1.uuid.clone();
    let fp1_pos = fp1.pos;
    let fp2_pos = fp2.pos;

    let mut state = EditorState::with_default_tool(Box::new(SelectStub));
    assert!(state.selection.is_empty());

    // Starting a command tool with nothing selected enters the pick phase.
    let mut filter = Filter::all();
    filter.pads = false;
    filter.tracks = false;
    filter.vias = false;
    filter.graphics = false;
    filter.text = false;
    filter.zones = false;
    filter.rule_areas = false;
    filter.barcodes = false;

    let tool = TargetPickTool::new("edit.lock", Params::new(), &state.selection)
        .with_filter(filter)
        .with_prompt("Click footprints to lock");

    let step = state.push_tool(Box::new(tool), &snap);
    assert_eq!(step.outcome, ToolOutcome::Continue);
    assert_eq!(state.active_tool_id(), Some("pick_targets"));
    assert!(state.operation_in_progress());
    assert!(state.status_hint().is_some());

    // Pressing Enter before picking any object does not finish.
    let empty_enter = state.on_input(
        &Input::Key {
            key: Key::Enter,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(empty_enter.outcome, ToolOutcome::Continue);
    assert!(empty_enter.commands.is_empty());

    // Pick first footprint by clicking its position.
    let pick1 = state.on_input(
        &Input::PointerDown {
            point: fp1_pos,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(pick1.outcome, ToolOutcome::Continue);
    assert!(
        state
            .status_hint()
            .as_deref()
            .is_some_and(|h| h.contains("(1 selected)")),
        "expected 1 picked object in status hint, got {:?}",
        state.status_hint()
    );

    // Pick second footprint, verify picked_count == 2, then step back (Backspace) to remove it without cancelling.
    let pick2 = state.on_input(
        &Input::PointerDown {
            point: fp2_pos,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(pick2.outcome, ToolOutcome::Continue);
    assert!(
        state
            .status_hint()
            .as_deref()
            .is_some_and(|h| h.contains("(2 selected)")),
        "expected 2 picked objects before step_back, got {:?}",
        state.status_hint()
    );
    let back = state.step_back();
    assert_eq!(back.outcome, ToolOutcome::Continue);
    assert!(
        state
            .status_hint()
            .as_deref()
            .is_some_and(|h| h.contains("(1 selected)")),
        "expected 1 picked object after step_back, got {:?}",
        state.status_hint()
    );

    // Confirm with Enter -> emits command with the first footprint and pops back to select.
    let confirm = state.on_input(
        &Input::Key {
            key: Key::Enter,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(confirm.outcome, ToolOutcome::Finish);
    assert_eq!(confirm.commands.len(), 1);
    assert_eq!(confirm.commands[0].id, "edit.lock");
    assert_eq!(
        confirm.commands[0].params.str("items"),
        Some(fp1_uuid.as_str())
    );
    assert_eq!(state.active_tool_id(), Some("select"));

    let reply = reg.invoke(
        &mut engine,
        &confirm.commands[0].id,
        confirm.commands[0].params.clone(),
    );
    assert!(!reply.is_error, "unexpected error: {}", reply.text);
    let after = engine.snapshot().unwrap();
    assert!(after
        .board
        .footprints
        .iter()
        .find(|f| f.uuid == fp1_uuid)
        .unwrap()
        .locked);
    assert!(!after
        .board
        .footprints
        .iter()
        .find(|f| f.uuid == fp2.uuid)
        .unwrap()
        .locked);
}

#[test]
fn pick_phase_respects_selection_filter() {
    let (_dir, _engine, snap) = open_corpus_copy("pick_filter");

    let fp = snap.board.footprints.iter().next().expect("footprint");
    let track = snap.board.tracks.iter().next().expect("track");
    let track_mid = match track.geom {
        TrackGeom::Segment { a, b } => Point::new((a.x + b.x) / 2, (a.y + b.y) / 2),
        TrackGeom::Arc { mid, .. } => mid,
    };

    // Spatial Filter: only footprints enabled (tracks disabled).
    let mut fp_only = Filter {
        tracks: false,
        vias: false,
        pads: false,
        footprints: true,
        zones: false,
        rule_areas: false,
        text: false,
        graphics: false,
        dimensions: false,
        points: false,
        other: false,
        barcodes: false,
        include_locked: true,
        ..Default::default()
    };
    let no_items = Filter {
        footprints: false,
        ..fp_only.clone()
    };

    // With tracks disabled (and all other kinds disabled), clicking the track picks nothing.
    let mut blocked_tracks = Targets::picking()
        .with_filter(no_items)
        .with_appearance(AppearanceHandle::default());
    let ev = blocked_tracks.on_input(&Input::Point(track_mid), &snap);
    assert_eq!(ev, TargetEvent::Picking);
    assert!(blocked_tracks.objects().is_empty());

    // With footprints enabled and a SelectionFilter blocking `fp.uuid`, `fp.uuid` is never picked.
    fp_only.footprints = true;
    let mut targets = Targets::picking()
        .with_filter(fp_only)
        .with_appearance(AppearanceHandle::default())
        .with_selection_filter(Arc::new({
            let blocked = fp.uuid.clone();
            move |uuid| uuid != blocked
        }));

    assert_eq!(targets.phase(), TargetPhase::Picking);
    let _ = targets.on_input(&Input::Point(fp.pos), &snap);
    assert!(!targets.objects().contains(&fp.uuid));

    // Clicking an allowed footprint picks it.
    let fp2 = snap
        .board
        .footprints
        .iter()
        .find(|f| f.uuid != fp.uuid)
        .expect("second footprint");
    let ev = targets.on_input(&Input::Point(fp2.pos), &snap);
    assert_eq!(ev, TargetEvent::Picking);
    assert!(targets.objects().contains(&fp2.uuid));
}

#[test]
fn agent_can_pass_objects_as_parameter() {
    let empty_sel = Selection::new();

    let mut params = Params::new();
    params.0.insert("items".into(), Value::Text("U1 U2".into()));

    // Even with an empty selection, explicit parameter skips the pick phase.
    let targets = Targets::from_params_or_selection(&params, &empty_sel);
    assert!(targets.is_ready());
    assert_eq!(targets.objects(), &["U1".to_string(), "U2".to_string()]);

    // Also works via TargetPickTool.
    let snap = Snapshot::new(0, Arc::new(ticad_model::Board::new()));
    let mut state = EditorState::with_default_tool(Box::new(SelectStub));
    let tool = TargetPickTool::new("edit.lock", params, &empty_sel);
    let step = state.push_tool(Box::new(tool), &snap);
    assert_eq!(step.outcome, ToolOutcome::Finish);
    assert_eq!(step.commands.len(), 1);
    assert_eq!(step.commands[0].params.str("items"), Some("U1 U2"));
    assert_eq!(state.active_tool_id(), Some("select"));

    // Custom param_name ("reference"): explicit object skips pick phase and is not overwritten.
    let mut ref_params = Params::new();
    ref_params.0.insert("reference".into(), Value::Text("U1".into()));
    let tool = TargetPickTool::new("component.explode", ref_params.clone(), &empty_sel)
        .with_param_name("reference");
    let step = state.push_tool(Box::new(tool), &snap);
    assert_eq!(step.outcome, ToolOutcome::Finish);
    assert_eq!(step.commands.len(), 1);
    assert_eq!(step.commands[0].id, "component.explode");
    assert_eq!(step.commands[0].params.str("reference"), Some("U1"));
    assert_eq!(state.active_tool_id(), Some("select"));

    // Explicit param_name also takes precedence over an existing non-empty selection.
    let mut non_empty_sel = Selection::new();
    non_empty_sel.add("U2".into());
    let tool = TargetPickTool::new("component.explode", ref_params, &non_empty_sel)
        .with_param_name("reference");
    let step = state.push_tool(Box::new(tool), &snap);
    assert_eq!(step.outcome, ToolOutcome::Finish);
    assert_eq!(step.commands[0].params.str("reference"), Some("U1"));
}

#[test]
fn all_acts_on_selection_commands_run_via_target_pick_tool() {
    let (_dir, mut engine, snap) = open_corpus_copy("all_acts_on_selection");
    let reg = registry();

    let fp_uuid = snap
        .board
        .footprints
        .iter()
        .next()
        .expect("corpus board should have footprints")
        .uuid
        .clone();

    let mut sel = Selection::new();
    assert!(sel.add(fp_uuid));
    // distribute.* needs at least three items.
    let mut sel3 = Selection::new();
    for f in snap.board.footprints.iter().take(3) {
        assert!(sel3.add(f.uuid.clone()));
    }
    // via.structure_define needs a via.
    let mut sel_via = Selection::new();
    assert!(sel_via.add(snap.board.vias.iter().next().expect("corpus board should have vias").uuid.clone()));

    // padstack.apply needs a definition: one in the project library beside the temp board.
    let mut def = Params::new();
    for (k, v) in [("name", "TEST_PAD"), ("scope", "project")] {
        def.0.insert(k.into(), Value::Text(v.into()));
    }
    def.0.insert("size".into(), Value::Length(2_000_000));
    def.0.insert("drill".into(), Value::Length(900_000));
    let reply = reg.invoke(&mut engine, "padstack.new", def);
    assert!(!reply.is_error, "padstack.new failed: {}", reply.text);

    let flagged: Vec<_> = reg.iter().filter(|s| s.acts_on_selection).collect();
    assert!(
        !flagged.is_empty(),
        "expected at least one command with acts_on_selection = true"
    );

    for spec in flagged {
        let mut state = EditorState::with_default_tool(Box::new(SelectStub));
        let mut params = Params::new();
        match spec.id.as_str() {
            "edit.move" => {
                params.0.insert("target".into(), Value::Text("+1,+0".into()));
            }
            "edit.move_each" => {
                // One selected item, so one target.
                params.0.insert("targets".into(), Value::Text("+1,+0".into()));
            }
            "edit.rotate_by" => {
                params.0.insert("angle".into(), Value::Text("90".into()));
            }
            "edit.set" => {
                params.0.insert("name".into(), Value::Text("Value".into()));
                params.0.insert("value".into(), Value::Text("NEW_VAL".into()));
            }
            "array.polar" => {
                params.0.insert("centre".into(), Value::Text("0,0".into()));
                params.0.insert("step".into(), Value::Text("90".into()));
                params.0.insert("count".into(), Value::Int(2));
            }
            "array.rect" => {
                for (k, v) in [("rows", 1), ("cols", 2)] {
                    params.0.insert(k.into(), Value::Int(v));
                }
                params.0.insert("dx".into(), Value::Text("5".into()));
                params.0.insert("dy".into(), Value::Text("5".into()));
            }
            "component.swap" => {
                let two: Vec<String> = snap
                    .board
                    .footprints
                    .iter()
                    .take(2)
                    .map(|f| f.uuid.clone())
                    .collect();
                params.0.insert("items".into(), Value::Text(two.join(" ")));
            }
            "via.structure_define" => {
                params.0.insert("name".into(), Value::Text("TEST_VIA".into()));
            }
            "pads.unused_layers" => {
                params.0.insert("mode".into(), Value::Text("remove_all".into()));
            }
            "padstack.apply" => {
                params.0.insert("name".into(), Value::Text("TEST_PAD".into()));
            }
            "place.arrange" => {
                params.0.insert("target".into(), Value::Text("outside".into()));
            }
            // An unlisted library is a directory beside the temp board.
            "block.save" => {
                params.0.insert("target".into(), Value::Text("Tool:Blk".into()));
            }
            _ => {}
        }
        let spec_sel = if spec.id.starts_with("distribute.") {
            &sel3
        } else if spec.id == "via.structure_define" {
            &sel_via
        } else {
            &sel
        };
        let tool = TargetPickTool::new(&spec.id, params, spec_sel);
        let step = state.push_tool(Box::new(tool), &snap);
        assert_eq!(
            step.outcome,
            ToolOutcome::Finish,
            "TargetPickTool for {} should finish immediately with selection",
            spec.id
        );
        assert_eq!(step.commands.len(), 1);
        let cmd = &step.commands[0];
        let reply = reg.invoke(&mut engine, &cmd.id, cmd.params.clone());
        assert!(
            !reply.is_error,
            "invoking {} via TargetPickTool failed: {}",
            spec.id, reply.text
        );
        if !spec.read_only {
            let _ = engine.undo();
        }
    }
}

#[test]
fn escape_cancels_pick_phase() {
    let empty_sel = Selection::new();
    let snap = Snapshot::new(0, Arc::new(ticad_model::Board::new()));
    let mut state = EditorState::with_default_tool(Box::new(SelectStub));

    let tool = TargetPickTool::new("edit.lock", Params::new(), &empty_sel);
    let step = state.push_tool(Box::new(tool), &snap);
    assert_eq!(step.outcome, ToolOutcome::Continue);
    assert_eq!(state.active_tool_id(), Some("pick_targets"));

    let esc = state.on_input(
        &Input::Key {
            key: Key::Escape,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(esc.outcome, ToolOutcome::Cancel);
    assert!(esc.commands.is_empty());
    assert_eq!(state.active_tool_id(), Some("select"));
}
