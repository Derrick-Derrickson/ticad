use std::path::{Path, PathBuf};
use ticad_engine::Engine;

/// Remove the temporary directory on drop, also when an assertion fails.
struct TmpDir(PathBuf);

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn setup_board(tag: &str) -> (TmpDir, PathBuf) {
    let root = std::env::var_os("TICAD_CORPUS")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"));
    let dir = TmpDir(std::env::temp_dir().join(format!("ticad-engine-file-history-{tag}-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    std::fs::create_dir_all(&dir.0).unwrap();
    let board = dir.0.join("pic_programmer.kicad_pcb");
    std::fs::copy(root.join("boards/pic_programmer/pic_programmer.kicad_pcb"), &board).unwrap();
    (dir, board)
}

// req: REQ_UI_186
#[test]
fn req_ui_186_revert_reloads_last_saved_file_and_drops_unsaved_changes() {
    let (_dir, board) = setup_board("revert");
    let mut engine = Engine::new();
    engine.open(&board).unwrap();

    // Save a known baseline, then make an unsaved edit.
    engine.place("U3", Some(135.0), Some(55.0), None).unwrap();
    engine.save(None).unwrap();
    let saved_pos = engine.board().unwrap().footprint("U3").unwrap().pos;
    let saved_text = engine.s().unwrap().to_kicad_string();

    engine.place("U3", Some(160.0), Some(80.0), None).unwrap();
    assert_ne!(engine.board().unwrap().footprint("U3").unwrap().pos, saved_pos);
    assert!(engine.s().unwrap().unsaved());

    let msg = engine.revert_to_saved().unwrap();
    assert!(msg.starts_with("reverted to "), "{msg}");
    assert_eq!(engine.board().unwrap().footprint("U3").unwrap().pos, saved_pos);
    assert_eq!(engine.s().unwrap().to_kicad_string(), saved_text);
    assert!(!engine.s().unwrap().unsaved());

    // Reverting is one undoable step.
    engine.undo().unwrap();
    assert_ne!(engine.board().unwrap().footprint("U3").unwrap().pos, saved_pos);
    assert!(engine.s().unwrap().unsaved());
}

// req: REQ_UI_185
#[test]
fn req_ui_185_board_restored_to_picked_history_version() {
    let (_dir, board) = setup_board("restore");
    let mut engine = Engine::new();
    engine.open(&board).unwrap();

    // Version 1: U3 at (130, 50)
    engine.place("U3", Some(130.0), Some(50.0), None).unwrap();
    engine.save(None).unwrap();
    let v1_pos = engine.board().unwrap().footprint("U3").unwrap().pos;

    // Version 2: U3 at (145, 65)
    engine.place("U3", Some(145.0), Some(65.0), None).unwrap();
    engine.save(None).unwrap();
    let v2_pos = engine.board().unwrap().footprint("U3").unwrap().pos;
    assert_ne!(v1_pos, v2_pos);

    let entries = engine.history_list(None).unwrap();
    assert_eq!(entries.len(), 2);
    // Newest first: entries[0] is v2, entries[1] is v1.
    let v1_id = &entries[1].id;

    let msg = engine.history_restore(v1_id).unwrap();
    assert!(msg.contains(v1_id), "{msg}");
    assert_eq!(engine.board().unwrap().footprint("U3").unwrap().pos, v1_pos);
}

#[test]
fn restore_can_be_undone() {
    let (_dir, board) = setup_board("undo_restore");
    let mut engine = Engine::new();
    engine.open(&board).unwrap();

    engine.place("U3", Some(130.0), Some(50.0), None).unwrap();
    engine.save(None).unwrap();
    let v1_pos = engine.board().unwrap().footprint("U3").unwrap().pos;

    engine.place("U3", Some(150.0), Some(70.0), None).unwrap();
    engine.save(None).unwrap();
    let v2_pos = engine.board().unwrap().footprint("U3").unwrap().pos;

    // Make an extra unsaved edit before restoring v1.
    engine.place("U3", Some(155.0), Some(75.0), None).unwrap();
    let pre_restore_pos = engine.board().unwrap().footprint("U3").unwrap().pos;
    assert_ne!(pre_restore_pos, v1_pos);
    assert_ne!(pre_restore_pos, v2_pos);

    let entries = engine.history_list(None).unwrap();
    let v1_id = entries[1].id.clone();
    engine.history_restore(&v1_id).unwrap();
    assert_eq!(engine.board().unwrap().footprint("U3").unwrap().pos, v1_pos);

    // One undo takes back the history restore.
    engine.undo().unwrap();
    assert_eq!(engine.board().unwrap().footprint("U3").unwrap().pos, pre_restore_pos);

    // Redo reapplies the history restore.
    engine.redo().unwrap();
    assert_eq!(engine.board().unwrap().footprint("U3").unwrap().pos, v1_pos);
}

#[test]
fn scoped_move_then_revert_undoes_to_pre_scope_board() {
    let (_dir, board) = setup_board("scoped_revert");
    let mut engine = Engine::new();
    engine.open(&board).unwrap();

    // Save baseline.
    engine.place("U3", Some(135.0), Some(55.0), None).unwrap();
    engine.save(None).unwrap();
    let saved_pos = engine.board().unwrap().footprint("U3").unwrap().pos;

    // Unsaved edit before the scope opens.
    engine.place("U3", Some(160.0), Some(80.0), None).unwrap();
    let pre_scope_pos = engine.board().unwrap().footprint("U3").unwrap().pos;
    let pre_scope_text = engine.s().unwrap().to_kicad_string();

    // One outer scope containing a move and a whole-board revert.
    engine.s_mut().unwrap().begin_scope();
    engine.place("U3", Some(170.0), Some(90.0), None).unwrap();
    engine.revert_to_saved().unwrap();
    engine.s_mut().unwrap().end_scope("move and revert");
    assert_eq!(engine.board().unwrap().footprint("U3").unwrap().pos, saved_pos);

    // Undoing the scope restores the exact pre-scope board, not the saved board with the move undone.
    engine.undo().unwrap();
    assert_eq!(engine.board().unwrap().footprint("U3").unwrap().pos, pre_scope_pos);
    assert_eq!(engine.s().unwrap().to_kicad_string(), pre_scope_text);

    // Redoing re-applies the revert.
    engine.redo().unwrap();
    assert_eq!(engine.board().unwrap().footprint("U3").unwrap().pos, saved_pos);
}
