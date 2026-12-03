//! Macro recording and replay tests (REQ_UI_234, ARCH_UI_014, ARCH_API_002).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::commands::registry;
use ticad_edit::tool::{Input, Modifiers, MouseButton, Tool, ToolCommand, ToolOutcome, ToolStep};
use ticad_edit::tools::select::SelectTool;
use ticad_edit::{CommandSpec, EditorState, ParamSpec, ParamType, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_model::units::Point;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_macro_rec_{}_{tag}", std::process::id()));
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

fn open_corpus_copy(tag: &str) -> (TempDir, Engine, Arc<ticad_edit::Registry>) {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards/pic_programmer"))
        .find(|p| p.is_dir())
        .expect("corpus board not found");
    let dir = TempDir::new(tag);
    for entry in std::fs::read_dir(&src_dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), dir.0.join(entry.file_name())).unwrap();
        }
    }
    let board = dir.0.join("pic_programmer.kicad_pcb");
    let reg = Arc::new(registry());
    let mut engine = Engine::new();
    engine.set_dispatch(reg.clone());
    engine.open(&board).unwrap();
    (dir, engine, reg)
}

/// Minimal two-point tool accepting both typed (`Input::Point`) and clicked (`PointerDown`)
/// board-space points and emitting a `place.move` command for a target footprint.
struct TwoPointMoveTool {
    reference: String,
    points: Vec<Point>,
}

impl TwoPointMoveTool {
    fn new(reference: &str) -> Self {
        Self {
            reference: reference.to_string(),
            points: Vec::new(),
        }
    }
}

impl Tool for TwoPointMoveTool {
    fn id(&self) -> &str {
        "test.two_point_move"
    }

    fn on_input(&mut self, input: &Input, _snapshot: &Snapshot) -> ToolStep {
        let pt = match input {
            Input::Point(p) => *p,
            Input::PointerDown {
                point,
                button: MouseButton::Left,
                ..
            } => *point,
            _ => return ToolStep::cont(),
        };
        self.points.push(pt);
        if self.points.len() == 2 {
            let dest = self.points[1];
            ToolStep {
                commands: vec![ToolCommand::new(
                    "place.move",
                    Params::new()
                        .text("reference", &self.reference)
                        .with("x", Value::Length(dest.x))
                        .with("y", Value::Length(dest.y)),
                )],
                outcome: ToolOutcome::Finish,
                status_hint: None,
            }
        } else {
            ToolStep::cont()
        }
    }
}

fn register_flip_selected(reg: &mut Registry) {
    let sel = reg.selection();
    let spec = CommandSpec::new("test.flip_selected", "Flip selected footprints");
    reg.register(
        spec,
        Box::new(move |engine, _| {
            let items = sel.items();
            let refs: Vec<String> = {
                let board = match engine.board() {
                    Ok(b) => b,
                    Err(e) => return ticad_engine::Reply::error(e.0),
                };
                board
                    .footprints
                    .iter()
                    .filter(|fp| {
                        items.contains(&fp.uuid)
                            || fp.pads.iter().any(|p| items.contains(&p.uuid))
                    })
                    .map(|fp| fp.reference.clone())
                    .collect()
            };
            for r in refs {
                let rep = engine.invoke("place.flip", Params::new().text("ref", &r));
                if rep.is_error {
                    return rep;
                }
            }
            ticad_engine::Reply::text("flipped selection")
        }),
    )
    .unwrap();
}

// req: REQ_UI_234
#[test]
fn req_ui_234_record_and_replay_gives_same_board() {
    let (dir1, mut e1, _) = open_corpus_copy("record");
    let mut reg1 = registry();
    register_flip_selected(&mut reg1);
    let reg1 = Arc::new(reg1);
    e1.set_dispatch(reg1.clone());

    let select_tool = SelectTool::new(
        reg1.selection().inner().clone(),
        AppearanceHandle::default(),
        reg1.prefs(),
    );
    let mut editor = EditorState::with_default_tool(Box::new(select_tool));
    editor.attach_macro(reg1.macro_rec());
    editor.attach_selection(reg1.selection());

    let r = reg1.invoke(&mut e1, "macro.record", Params::new());
    assert!(!r.is_error, "macro.record failed: {}", r.text);

    // Click-select footprint U1 using the real SelectTool
    let snap = e1.s().unwrap().snapshot();
    let u1_pos = snap
        .board
        .footprints
        .iter()
        .find(|f| f.reference == "U1")
        .expect("U1 footprint")
        .pos;
    let step = editor.on_input(
        &Input::PointerDown {
            point: u1_pos,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    for cmd in step.commands {
        let r = reg1.invoke(&mut e1, &cmd.id, cmd.params);
        assert!(!r.is_error, "click down command failed: {}", r.text);
    }
    let step = editor.on_input(
        &Input::PointerUp {
            point: u1_pos,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    for cmd in step.commands {
        let r = reg1.invoke(&mut e1, &cmd.id, cmd.params);
        assert!(!r.is_error, "click up command failed: {}", r.text);
    }
    assert_eq!(
        reg1.selection().len(),
        1,
        "expected 1 item selected after click, got {:?}",
        reg1.selection().items()
    );
    let clicked_uuid = reg1.selection().items()[0].clone();

    // Rubber-band-select around R3 using the real SelectTool (right-to-left crossing box)
    let r3_pos = snap
        .board
        .footprints
        .iter()
        .find(|f| f.reference == "R3")
        .expect("R3 footprint")
        .pos;
    let drag_start = Point::new(r3_pos.x + 2_000_000, r3_pos.y - 2_000_000);
    let drag_end = Point::new(r3_pos.x - 2_000_000, r3_pos.y + 2_000_000);

    let step = editor.on_input(
        &Input::PointerDown {
            point: drag_start,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    for cmd in step.commands {
        let r = reg1.invoke(&mut e1, &cmd.id, cmd.params);
        assert!(!r.is_error, "drag down command failed: {}", r.text);
    }
    let step = editor.on_input(
        &Input::PointerMove {
            point: drag_end,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    for cmd in step.commands {
        let r = reg1.invoke(&mut e1, &cmd.id, cmd.params);
        assert!(!r.is_error, "drag move command failed: {}", r.text);
    }
    let step = editor.on_input(
        &Input::PointerUp {
            point: drag_end,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    for cmd in step.commands {
        let r = reg1.invoke(&mut e1, &cmd.id, cmd.params);
        assert!(!r.is_error, "drag up command failed: {}", r.text);
    }
    assert!(
        !reg1.selection().is_empty(),
        "expected items from rubber-band select"
    );

    // Selection-dependent edit acting on the rubber-band-selected items
    let r = reg1.invoke(&mut e1, "test.flip_selected", Params::new());
    assert!(!r.is_error, "test.flip_selected failed: {}", r.text);

    // Session of registry selects
    let r = reg1.invoke(&mut e1, "select.all", Params::new());
    assert!(!r.is_error, "select.all failed: {}", r.text);
    let r = reg1.invoke(&mut e1, "select.store", Params::new().text("slot", "1"));
    assert!(!r.is_error, "select.store failed: {}", r.text);
    let r = reg1.invoke(
        &mut e1,
        "select.all_on_layer",
        Params::new().text("layer", "F.Cu"),
    );
    assert!(!r.is_error, "select.all_on_layer failed: {}", r.text);
    let r = reg1.invoke(&mut e1, "select.recall", Params::new().text("slot", "1"));
    assert!(!r.is_error, "select.recall failed: {}", r.text);

    // A move command
    let r = reg1.invoke(
        &mut e1,
        "place.move",
        Params::new()
            .text("reference", "U1")
            .text("x", "12.5mm")
            .text("y", "30mm"),
    );
    assert!(!r.is_error, "place.move failed: {}", r.text);

    // A tool with typed and clicked points
    let snap = e1.s().unwrap().snapshot();
    editor.push_tool(Box::new(TwoPointMoveTool::new("R3")), &snap);
    let step1 = editor.on_input(&Input::Point(Point::mm(20.0, 25.0)), &snap);
    assert!(step1.commands.is_empty());
    let step2 = editor.on_input(
        &Input::PointerDown {
            point: Point::mm(45.5, 62.25),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert_eq!(step2.commands.len(), 1);
    for cmd in step2.commands {
        let r = reg1.invoke(&mut e1, &cmd.id, cmd.params);
        assert!(!r.is_error, "tool command failed: {}", r.text);
    }

    let r = reg1.invoke(&mut e1, "macro.stop", Params::new());
    assert!(!r.is_error, "macro.stop failed: {}", r.text);

    let macro_path = dir1.0.join("session.tl");
    let r = reg1.invoke(
        &mut e1,
        "macro.save",
        Params::new().text("file", &macro_path.display().to_string()),
    );
    assert!(!r.is_error, "macro.save failed: {}", r.text);

    let script = std::fs::read_to_string(&macro_path).unwrap();
    assert!(
        script.contains(&format!("select.set {clicked_uuid}")),
        "missing click-select select.set line in:\n{script}"
    );
    assert!(script.contains("test.flip_selected"), "missing test.flip_selected in:\n{script}");
    assert!(script.contains("select.all"), "missing select.all in:\n{script}");
    assert!(script.contains("select.store 1"), "missing select.store in:\n{script}");
    assert!(script.contains("place.move U1"), "missing place.move in:\n{script}");
    assert!(script.contains("place.move R3"), "missing tool place.move in:\n{script}");
    assert!(script.contains("# point 20 25"), "missing typed point coord in:\n{script}");
    assert!(script.contains("# point 45.5 62.25"), "missing clicked point coord in:\n{script}");

    // Replay on a fresh copy of the board
    let (_dir2, mut e2, _) = open_corpus_copy("replay");
    let mut reg2 = registry();
    register_flip_selected(&mut reg2);
    let reg2 = Arc::new(reg2);
    e2.set_dispatch(reg2.clone());
    let r = reg2.invoke(
        &mut e2,
        "macro.play",
        Params::new().text("file", &macro_path.display().to_string()),
    );
    assert!(!r.is_error, "macro.play failed: {}", r.text);

    assert_eq!(
        e1.s().unwrap().to_kicad_string(),
        e2.s().unwrap().to_kicad_string(),
        "replayed board differs from recorded board"
    );
    assert_eq!(reg1.selection().items(), reg2.selection().items());
}

#[test]
fn macro_errors_and_rollback_on_bad_script() {
    let (dir, mut e, reg) = open_corpus_copy("errors");
    assert!(reg.invoke(&mut e, "macro.stop", Params::new()).is_error);
    assert!(!reg.invoke(&mut e, "macro.record", Params::new()).is_error);
    assert!(reg.invoke(&mut e, "macro.record", Params::new()).is_error);
    assert!(!reg.invoke(&mut e, "macro.stop", Params::new()).is_error);

    assert!(reg
        .invoke(
            &mut e,
            "macro.play",
            Params::new().text("file", &dir.0.join("missing.tl").display().to_string()),
        )
        .is_error);

    let bad_path = dir.0.join("bad.tl");
    std::fs::write(&bad_path, "place.move U1 10mm 10mm\nunknown.command foo\n").unwrap();
    let before = e.s().unwrap().to_kicad_string();
    let r = reg.invoke(
        &mut e,
        "macro.play",
        Params::new().text("file", &bad_path.display().to_string()),
    );
    assert!(r.is_error);
    assert_eq!(
        e.s().unwrap().to_kicad_string(),
        before,
        "failed macro.play must roll back partial edits"
    );
}

fn register_nested_flip_wrapper(reg: &mut Registry) {
    let mut spec = CommandSpec::new("test.wrap_flip", "Wrap flip");
    spec.params = vec![ParamSpec::required("reference", ParamType::Text)];
    reg.register(
        spec,
        Box::new(|engine, p| {
            let reference = p.str("reference").unwrap_or_default().to_string();
            engine.invoke("place.flip", Params::new().text("ref", &reference))
        }),
    )
    .unwrap();
}

#[test]
fn nested_invoke_records_only_outer_command() {
    let (dir1, mut e1, _) = open_corpus_copy("nested_rec");
    let mut reg1 = registry();
    register_nested_flip_wrapper(&mut reg1);
    let reg1 = Arc::new(reg1);
    e1.set_dispatch(reg1.clone());

    assert!(!reg1.invoke(&mut e1, "macro.record", Params::new()).is_error);
    let r = reg1.invoke(
        &mut e1,
        "test.wrap_flip",
        Params::new().text("reference", "U1"),
    );
    assert!(!r.is_error, "test.wrap_flip failed: {}", r.text);
    assert!(!reg1.invoke(&mut e1, "macro.stop", Params::new()).is_error);

    let macro_path = dir1.0.join("nested.tl");
    assert!(!reg1
        .invoke(
            &mut e1,
            "macro.save",
            Params::new().text("file", &macro_path.display().to_string()),
        )
        .is_error);

    let recorded = std::fs::read_to_string(&macro_path).unwrap();
    assert_eq!(recorded.trim(), "test.wrap_flip U1");

    let (_dir2, mut e2, _) = open_corpus_copy("nested_rep");
    let mut reg2 = registry();
    register_nested_flip_wrapper(&mut reg2);
    let reg2 = Arc::new(reg2);
    e2.set_dispatch(reg2.clone());

    let r = reg2.invoke(
        &mut e2,
        "macro.play",
        Params::new().text("file", &macro_path.display().to_string()),
    );
    assert!(!r.is_error, "macro.play failed: {}", r.text);
    assert_eq!(
        e1.s().unwrap().to_kicad_string(),
        e2.s().unwrap().to_kicad_string(),
        "nested command must not apply inner non-idempotent edit twice on replay"
    );

    // If Python scripting is enabled in this build, also verify script.run specifically.
    let py_path = dir1.0.join("edit.py");
    std::fs::write(
        &py_path,
        "import ticad\nticad.invoke('place.flip', reference='R3')\n",
    )
    .unwrap();
    let (_dir3, mut e3, reg3) = open_corpus_copy("script_rec");
    assert!(!reg3.invoke(&mut e3, "macro.record", Params::new()).is_error);
    let r = reg3.invoke(
        &mut e3,
        "script.run",
        Params::new().text("FILE", &py_path.display().to_string()),
    );
    if !r.is_error {
        assert!(!reg3.invoke(&mut e3, "macro.stop", Params::new()).is_error);
        let py_macro = dir1.0.join("script_rec.tl");
        assert!(!reg3
            .invoke(
                &mut e3,
                "macro.save",
                Params::new().text("file", &py_macro.display().to_string()),
            )
            .is_error);
        let py_recorded = std::fs::read_to_string(&py_macro).unwrap();
        assert!(
            !py_recorded.contains("place.flip"),
            "inner script invoke must not be recorded alongside script.run:\n{py_recorded}"
        );
        let (_dir4, mut e4, reg4) = open_corpus_copy("script_rep");
        let r = reg4.invoke(
            &mut e4,
            "macro.play",
            Params::new().text("file", &py_macro.display().to_string()),
        );
        assert!(!r.is_error, "macro.play failed: {}", r.text);
        assert_eq!(
            e3.s().unwrap().to_kicad_string(),
            e4.s().unwrap().to_kicad_string(),
            "script.run replay must match recorded board"
        );
    } else {
        assert!(
            r.text.contains("scripting is disabled"),
            "unexpected script.run failure: {}",
            r.text
        );
    }
}

#[test]
fn macro_play_while_recording_captures_replayed_edits() {
    let (dir, mut e1, reg1) = open_corpus_copy("play_in_rec");
    let sub_path = dir.0.join("sub.tl");
    std::fs::write(&sub_path, "place.move U1 x=15mm y=25mm\n").unwrap();

    assert!(!reg1.invoke(&mut e1, "macro.record", Params::new()).is_error);
    let r = reg1.invoke(
        &mut e1,
        "macro.play",
        Params::new().text("file", &sub_path.display().to_string()),
    );
    assert!(!r.is_error, "macro.play failed: {}", r.text);
    let r = reg1.invoke(
        &mut e1,
        "place.move",
        Params::new()
            .text("reference", "R3")
            .text("x", "35mm")
            .text("y", "45mm"),
    );
    assert!(!r.is_error, "place.move failed: {}", r.text);
    assert!(!reg1.invoke(&mut e1, "macro.stop", Params::new()).is_error);

    let outer_path = dir.0.join("outer.tl");
    assert!(!reg1
        .invoke(
            &mut e1,
            "macro.save",
            Params::new().text("file", &outer_path.display().to_string()),
        )
        .is_error);

    let recorded = std::fs::read_to_string(&outer_path).unwrap();
    assert!(
        recorded.contains("place.move U1"),
        "expected inner macro.play edit in recording:\n{recorded}"
    );
    assert!(
        recorded.contains("place.move R3"),
        "expected post-play edit in recording:\n{recorded}"
    );

    let (_dir2, mut e2, reg2) = open_corpus_copy("play_in_rec_replay");
    let r = reg2.invoke(
        &mut e2,
        "macro.play",
        Params::new().text("file", &outer_path.display().to_string()),
    );
    assert!(!r.is_error, "macro.play failed: {}", r.text);
    assert_eq!(
        e1.s().unwrap().to_kicad_string(),
        e2.s().unwrap().to_kicad_string(),
        "replaying a recording that invoked macro.play must match"
    );
}

#[test]
fn plugin_reload_preserves_active_macro_recording() {
    let (dir, mut e1, reg1) = open_corpus_copy("reload_rec");
    assert!(!reg1.invoke(&mut e1, "macro.record", Params::new()).is_error);
    let r = reg1.invoke(
        &mut e1,
        "place.move",
        Params::new()
            .text("reference", "U1")
            .text("x", "14mm")
            .text("y", "24mm"),
    );
    assert!(!r.is_error);

    let r = reg1.invoke(&mut e1, "plugin.reload", Params::new());
    assert!(!r.is_error, "plugin.reload failed: {}", r.text);
    let new_disp = e1.dispatcher().expect("dispatcher after plugin.reload");

    let r = new_disp.dispatch(
        &mut e1,
        "place.move",
        Params::new()
            .text("reference", "R3")
            .text("x", "34mm")
            .text("y", "44mm"),
    );
    assert!(!r.is_error);
    assert!(!new_disp.dispatch(&mut e1, "macro.stop", Params::new()).is_error);

    let path = dir.0.join("reloaded.tl");
    assert!(!new_disp
        .dispatch(
            &mut e1,
            "macro.save",
            Params::new().text("file", &path.display().to_string()),
        )
        .is_error);

    let recorded = std::fs::read_to_string(&path).unwrap();
    assert!(recorded.contains("place.move U1"), "missing pre-reload edit:\n{recorded}");
    assert!(recorded.contains("place.move R3"), "missing post-reload edit:\n{recorded}");
}
