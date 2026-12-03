//! Macro recording and replay tests (REQ_UI_234, ARCH_UI_014, ARCH_API_002).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_edit::commands::registry;
use ticad_edit::tool::{Input, Modifiers, MouseButton, Tool, ToolCommand, ToolOutcome, ToolStep};
use ticad_edit::EditorState;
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

// req: REQ_UI_234
#[test]
fn req_ui_234_record_and_replay_gives_same_board() {
    let (dir1, mut e1, reg1) = open_corpus_copy("record");
    let mut editor = EditorState::new();
    editor.attach_macro(reg1.macro_rec());

    let r = reg1.invoke(&mut e1, "macro.record", Params::new());
    assert!(!r.is_error, "macro.record failed: {}", r.text);

    // Session of selects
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
    assert!(script.contains("select.all"), "missing select.all in:\n{script}");
    assert!(script.contains("select.store 1"), "missing select.store in:\n{script}");
    assert!(script.contains("place.move U1"), "missing place.move in:\n{script}");
    assert!(script.contains("place.move R3"), "missing tool place.move in:\n{script}");
    assert!(script.contains("# point 20 25"), "missing typed point coord in:\n{script}");
    assert!(script.contains("# point 45.5 62.25"), "missing clicked point coord in:\n{script}");

    // Replay on a fresh copy of the board
    let (_dir2, mut e2, reg2) = open_corpus_copy("replay");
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
