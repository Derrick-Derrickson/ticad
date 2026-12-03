use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_select_slots_{}_{}_{}",
            std::process::id(),
            tag,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy_corpus_board(tag: &str) -> (TempDir, PathBuf) {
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
    (dir, board)
}

fn setup(tag: &str) -> (TempDir, PathBuf, Arc<ticad_edit::Registry>, Engine) {
    let (dir, board) = copy_corpus_board(tag);
    let reg = Arc::new(registry());
    let mut engine = Engine::new();
    engine.open(&board).unwrap();
    engine.set_dispatch(reg.clone());
    (dir, board, reg, engine)
}

fn call_slot(engine: &mut Engine, id: &str, slot: i64) -> Reply {
    engine.invoke(id, Params::new().with("slot", Value::Int(slot)))
}

fn board_uuids(engine: &Engine) -> Vec<String> {
    let b = engine.board().unwrap();
    let mut out: Vec<String> = b.footprints.iter().map(|f| f.uuid.clone()).collect();
    out.extend(b.tracks.iter().take(4).map(|t| t.uuid.clone()));
    assert!(out.len() >= 5, "expected at least 5 items on corpus board");
    out
}

// req: REQ_UI_121
#[test]
fn req_ui_121_store_selection_in_slot() {
    let (_dir, _board, reg, mut engine) = setup("req_ui_121");
    let uuids = board_uuids(&engine);
    let a = uuids[0].clone();
    let b = uuids[1].clone();
    let c = uuids[2].clone();

    let sel = reg.selection();
    sel.replace(vec![a.clone(), b.clone()]);

    let r = call_slot(&mut engine, "select.store", 1);
    assert!(!r.is_error, "{}", r.text);

    // Store a different selection in slot 2.
    sel.replace(vec![c.clone()]);
    let r = call_slot(&mut engine, "select.store", 2);
    assert!(!r.is_error, "{}", r.text);

    // Clear selection, then recall slot 1 and slot 2 to verify both were stored independently.
    sel.clear();
    assert!(sel.is_empty());

    let r = call_slot(&mut engine, "select.recall", 1);
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(sel.items(), vec![a, b]);

    let r = call_slot(&mut engine, "select.recall", 2);
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(sel.items(), vec![c]);

    // Invalid slot numbers are rejected cleanly.
    assert!(call_slot(&mut engine, "select.store", 0).is_error);
    assert!(call_slot(&mut engine, "select.store", 9).is_error);
    assert!(call_slot(&mut engine, "select.recall", -1).is_error);
}

// req: REQ_UI_122
#[test]
fn req_ui_122_recall_add_and_filter_by_slot() {
    let (_dir, _board, reg, mut engine) = setup("req_ui_122");
    let uuids = board_uuids(&engine);
    let a = uuids[0].clone();
    let b = uuids[1].clone();
    let c = uuids[2].clone();
    let d = uuids[3].clone();

    let sel = reg.selection();

    // Slot 1 = [a, b], Slot 2 = [b, c]
    sel.replace(vec![a.clone(), b.clone()]);
    assert!(!call_slot(&mut engine, "select.store", 1).is_error);
    sel.replace(vec![b.clone(), c.clone()]);
    assert!(!call_slot(&mut engine, "select.store", 2).is_error);

    // Start with [d]; recall_add 1 -> [d, a, b]
    sel.replace(vec![d.clone()]);
    let r = call_slot(&mut engine, "select.recall_add", 1);
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(sel.items(), vec![d.clone(), a.clone(), b.clone()]);

    // recall_add 2 -> [d, a, b, c] (b is not duplicated)
    let r = call_slot(&mut engine, "select.recall_add", 2);
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(sel.items(), vec![d, a, b.clone(), c.clone()]);

    // filter_by 2 -> keeps only items also in slot 2 ([b, c])
    let r = call_slot(&mut engine, "select.filter_by", 2);
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(sel.items(), vec![b, c]);

    // Recalling an empty slot clears selection without error.
    let r = call_slot(&mut engine, "select.recall", 8);
    assert!(!r.is_error, "{}", r.text);
    assert!(sel.is_empty());
}

#[test]
fn slots_drop_deleted_items_and_survive_commits_and_undo() {
    let (_dir, _board, reg, mut engine) = setup("deleted_and_undo");
    let uuids = board_uuids(&engine);
    let keep = uuids[0].clone();
    let doomed = uuids[1].clone();
    let other = uuids[2].clone();

    let sel = reg.selection();
    sel.replace(vec![keep.clone(), doomed.clone()]);
    assert!(!call_slot(&mut engine, "select.store", 3).is_error);

    // Commit an unrelated edit, then undo it: slot 3 must survive both.
    let r = engine.invoke("object.remove", Params::new().text("target", &other));
    assert!(!r.is_error, "{}", r.text);
    let r = engine.invoke("edit.undo", Params::new());
    assert!(!r.is_error, "{}", r.text);

    sel.clear();
    assert!(!call_slot(&mut engine, "select.recall", 3).is_error);
    assert_eq!(sel.items(), vec![keep.clone(), doomed.clone()]);

    // Delete `doomed` from the board: recalling slot 3 must drop `doomed`.
    let r = engine.invoke("object.remove", Params::new().text("target", &doomed));
    assert!(!r.is_error, "{}", r.text);

    sel.clear();
    assert!(!call_slot(&mut engine, "select.recall", 3).is_error);
    assert_eq!(sel.items(), vec![keep.clone()]);
    assert_eq!(reg.select_slots().get(3).unwrap(), vec![keep]);
}

#[test]
fn slots_are_per_board_per_session() {
    let (_dir, board, reg, mut engine) = setup("per_board");
    let uuids = board_uuids(&engine);
    let a = uuids[0].clone();

    let sel = reg.selection();
    sel.replace(vec![a.clone()]);
    assert!(!call_slot(&mut engine, "select.store", 1).is_error);
    assert_eq!(reg.select_slots().get(1).unwrap(), vec![a]);

    // Opening a board clears session slots and selection.
    let r = engine.invoke("board.open", Params::new().text("path", board.to_str().unwrap()));
    assert!(!r.is_error, "{}", r.text);
    assert!(reg.select_slots().get(1).unwrap().is_empty());
    assert!(sel.is_empty());
}
