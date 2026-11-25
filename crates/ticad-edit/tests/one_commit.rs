//! One command, one commit (UIG-065, REQ_UI_176): a command's operations form one history entry,
//! and a failed command leaves none.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_core::Op;
use ticad_edit::{CommandSpec, Registry};
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::Point;

/// A directory under the system temp dir, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_one_commit_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Copy of the corpus board (and the files beside it) in a temp dir: commands may save, so the
/// corpus itself is never opened for editing.
fn board_copy(tag: &str) -> (TempDir, PathBuf) {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().map(|a| a.join("corpus/boards/pic_programmer")).find(|p| p.is_dir()).expect("corpus board not found");
    let dir = TempDir::new(tag);
    for entry in std::fs::read_dir(&src_dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), dir.0.join(entry.file_name())).unwrap();
        }
    }
    let board = dir.0.join("pic_programmer.kicad_pcb");
    (dir, board)
}

fn engine_with(reg: Registry, tag: &str) -> (TempDir, Engine) {
    let (dir, board) = board_copy(tag);
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(reg));
    e.open(&board).unwrap();
    (dir, e)
}

/// The board as the KiCad text a save writes: equal strings mean equal boards.
fn state(e: &Engine) -> String {
    e.s().unwrap().to_kicad_string()
}

/// History commands act on the history itself, so they are not operations of their own.
fn is_history_command(id: &str) -> bool {
    id.starts_with("edit.undo") || id.starts_with("edit.redo") || id.starts_with("checkpoint.")
}

/// Arguments for the board-editing commands that cannot run with none. Others run with none.
fn args(id: &str) -> Params {
    match id {
        "place.move" => Params::new().text("reference", "U3").text("x", "140").text("y", "60"),
        "place.flip" => Params::new().text("ref", "U3"),
        _ => Params::new(),
    }
}

// req: REQ_UI_176
#[test]
fn req_ui_176_each_operation_is_one_undo_step() {
    // Commands that open a file dialog, write output files or run as jobs are not board edits
    // checked here.
    let ids: Vec<String> = ticad_edit::commands::registry()
        .iter()
        .filter(|s| !s.read_only && !s.long && !is_history_command(&s.id) && !s.id.starts_with("board.") && !s.id.starts_with("fab."))
        .map(|s| s.id.clone())
        .collect();
    let mut edited = Vec::new();
    for id in &ids {
        let (_dir, mut e) = engine_with(ticad_edit::commands::registry(), &id.replace('.', "_"));
        let before = state(&e);
        let before_len = e.s().unwrap().history().len();
        let r = e.invoke(id, args(id));
        if r.is_error {
            continue;
        }
        if state(&e) == before {
            continue;
        }
        let len = e.s().unwrap().history().len();
        assert_eq!(len, before_len + 1, "{id} changed the board in {} history entries", len - before_len);
        e.undo().unwrap();
        assert!(state(&e) == before, "one undo did not restore the board after {id}");
        edited.push(id.clone());
    }
    assert!(edited.len() >= 3, "too few board-editing commands ran: {edited:?}");
}

/// Two operations in one command, then a failing one; the failed command must leave nothing.
fn failing_registry() -> Registry {
    let mut r = Registry::new();
    r.register(
        CommandSpec::new("test.partial", "Partial edit"),
        Box::new(|e: &mut Engine, _| {
            let s = match e.s_mut() {
                Ok(s) => s,
                Err(x) => return Reply::error(x.0),
            };
            let moved = Op::PlaceFootprint { reference: "U3".into(), pos: Point::mm(140.0, 60.0), angle: 0.0 };
            if let Err(x) = s.apply(vec![moved]) {
                return Reply::error(x.0);
            }
            let missing = Op::PlaceFootprint { reference: "U999".into(), pos: Point::mm(10.0, 10.0), angle: 0.0 };
            match s.apply(vec![missing]) {
                Ok(()) => Reply::text("unexpected"),
                Err(x) => Reply::error(x.0),
            }
        }),
    )
    .unwrap();
    r
}

// req: REQ_UI_176
#[test]
fn failed_command_leaves_no_history_entry() {
    let (_dir, mut e) = engine_with(failing_registry(), "failed_command");
    let before = state(&e);
    let before_len = e.s().unwrap().history().len();
    let r = e.invoke("test.partial", Params::new());
    assert!(r.is_error, "{}", r.text);
    assert_eq!(e.s().unwrap().history().len(), before_len, "a failed command added a history entry");
    assert!(state(&e) == before, "a failed command left its operations applied");
    assert!(!e.s_mut().unwrap().undo(), "a failed command left an undo step");
}
