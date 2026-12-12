mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use ticad_engine::command::Params;
use ticad_ui::app::HeadlessShell;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_ui_docs_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy_corpus_dir(rel_dir: &str, pcb_name: &str, dest_dir: &Path) -> PathBuf {
    let src_dir = common::workspace_root().join("corpus/boards").join(rel_dir);
    std::fs::create_dir_all(dest_dir).expect("create board dest dir");
    // Only the board's own KiCad files: a corpus that other tests can write to (as on CI) may
    // hold a recovery journal or lock file, and copying a journal makes the board open modified.
    for entry in std::fs::read_dir(&src_dir).expect("read corpus dir") {
        let entry = entry.expect("dir entry");
        let kicad_file = entry
            .path()
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| matches!(e, "kicad_pcb" | "kicad_pro" | "kicad_prl" | "kicad_dru"));
        let hidden = entry.file_name().to_string_lossy().starts_with(['.', '~']);
        if kicad_file && !hidden && entry.file_type().expect("file type").is_file() {
            std::fs::copy(entry.path(), dest_dir.join(entry.file_name())).expect("copy corpus file");
        }
    }
    dest_dir.join(pcb_name)
}

fn pump_until(shell: &mut HeadlessShell, mut pred: impl FnMut(&HeadlessShell) -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let mut i = 0u64;
    while std::time::Instant::now() < deadline {
        if pred(shell) {
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
        i += 1;
        let _ = shell.step_inputs(Vec::new(), Duration::from_millis(i * 16));
    }
}

fn pump_frames(shell: &mut HeadlessShell, frames: usize) {
    for i in 0..frames {
        std::thread::sleep(Duration::from_millis(15));
        let _ = shell.step_inputs(Vec::new(), Duration::from_millis((i as u64 + 1) * 16));
    }
}

fn accesskit_labels(shell: &HeadlessShell) -> Vec<String> {
    let Some(update) = shell.accesskit_update() else {
        return Vec::new();
    };
    update
        .nodes
        .iter()
        .filter_map(|(_, node)| node.label().map(ToOwned::to_owned))
        .collect()
}

// req: REQ_UI_192
#[test]
fn req_ui_192_two_boards_open_at_once() {
    let tmp = TempDir::new("two_boards");
    let board_a = copy_corpus_dir(
        "pic_programmer",
        "pic_programmer.kicad_pcb",
        &tmp.0.join("dir_a"),
    );
    let board_b_orig = copy_corpus_dir(
        "pic_programmer",
        "pic_programmer.kicad_pcb",
        &tmp.0.join("dir_b"),
    );
    let board_b = tmp.0.join("dir_b").join("second_board.kicad_pcb");
    std::fs::rename(&board_b_orig, &board_b).expect("rename second board");

    let mut shell = HeadlessShell::new(Some(board_a.clone()), [1280, 800]).expect("start shell");
    shell.render_initial();
    assert_eq!(shell.shell.documents.len(), 1);
    assert!(!shell.shell.documents.tab_bar_visible());

    // Opening a second board via `board.open` adds a document instead of replacing the first.
    shell.shell.state.send_command(
        "board.open",
        Params::new().text("path", &board_b.to_string_lossy()),
    );
    pump_until(&mut shell, |s| {
        s.shell.documents.len() == 2
            && s.shell.state.board_path.as_deref() == Some(board_b.as_path())
            && s.shell.state.snapshot.is_some()
    });

    assert_eq!(shell.shell.documents.len(), 2);
    assert!(
        shell.shell.documents.tab_bar_visible(),
        "tab bar must be visible when more than one board is open (UIG-016)"
    );
    assert_eq!(
        shell.shell.state.board_path.as_deref(),
        Some(board_b.as_path())
    );

    let board_b_rev_before = shell.shell.state.snapshot.as_ref().unwrap().rev;
    let board_b_u1_before = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .unwrap()
        .board
        .footprints
        .iter()
        .find(|f| f.reference == "U1")
        .unwrap()
        .pos;

    // Switch to board A via `board.switch`.
    shell.shell.state.send_command(
        "board.switch",
        Params::new().text("board", "pic_programmer.kicad_pcb"),
    );
    pump_until(&mut shell, |s| {
        s.shell.state.board_path.as_deref() == Some(board_a.as_path())
    });
    assert_eq!(
        shell.shell.state.board_path.as_deref(),
        Some(board_a.as_path())
    );

    let board_a_u1_before = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .unwrap()
        .board
        .footprints
        .iter()
        .find(|f| f.reference == "U1")
        .unwrap()
        .pos;

    // Edit board A (move U1) — board B must remain unchanged.
    shell.shell.state.send_command(
        "place.move",
        Params::new()
            .text("reference", "U1")
            .text("x", "12.5")
            .text("y", "30"),
    );
    pump_until(&mut shell, |s| {
        s.shell
            .state
            .snapshot
            .as_ref()
            .and_then(|snap| snap.board.footprints.iter().find(|f| f.reference == "U1"))
            .is_some_and(|f| f.pos != board_a_u1_before)
    });
    let board_a_u1_after = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .unwrap()
        .board
        .footprints
        .iter()
        .find(|f| f.reference == "U1")
        .unwrap()
        .pos;
    assert_ne!(board_a_u1_after, board_a_u1_before);

    // Switch back to board B: its state and undo stack are separate and untouched.
    shell.shell.state.send_command(
        "board.switch",
        Params::new().text("board", "second_board.kicad_pcb"),
    );
    pump_until(&mut shell, |s| {
        s.shell.state.board_path.as_deref() == Some(board_b.as_path())
    });
    assert_eq!(
        shell.shell.state.board_path.as_deref(),
        Some(board_b.as_path())
    );
    assert_eq!(
        shell.shell.state.snapshot.as_ref().unwrap().rev,
        board_b_rev_before
    );
    assert_eq!(
        shell
            .shell
            .state
            .snapshot
            .as_ref()
            .unwrap()
            .board
            .footprints
            .iter()
            .find(|f| f.reference == "U1")
            .unwrap()
            .pos,
        board_b_u1_before
    );
    assert!(
        !shell.shell.documents.active_is_unsaved(),
        "board B must remain unmodified"
    );

    // Undo on board B does nothing because board B's undo stack is separate.
    let undo_b = shell.shell.state.handle.invoke_wait("edit.undo", Params::new());
    assert!(
        undo_b.is_error || undo_b.text.to_lowercase().contains("nothing"),
        "expected nothing to undo on board B, got: {}",
        undo_b.text
    );

    // Switch back to board A and undo its edit.
    shell.shell.state.send_command(
        "board.switch",
        Params::new().text("board", "pic_programmer.kicad_pcb"),
    );
    pump_until(&mut shell, |s| {
        s.shell.state.board_path.as_deref() == Some(board_a.as_path())
    });
    let undo_a = shell.shell.state.handle.invoke_wait("edit.undo", Params::new());
    assert!(!undo_a.is_error, "undo on board A failed: {}", undo_a.text);
    pump_frames(&mut shell, 4);
    assert_eq!(
        shell
            .shell
            .state
            .snapshot
            .as_ref()
            .unwrap()
            .board
            .footprints
            .iter()
            .find(|f| f.reference == "U1")
            .unwrap()
            .pos,
        board_a_u1_before
    );

    // Save board A (now back to original U1 position) so it is clean, then close via `board.close`.
    let save_a = shell.shell.state.handle.invoke_wait("board.save", Params::new());
    assert!(!save_a.is_error, "save on board A failed: {}", save_a.text);
    pump_until(&mut shell, |s| !s.shell.documents.active_is_unsaved());
    shell
        .shell
        .state
        .send_command("board.close", Params::new());
    pump_until(&mut shell, |s| s.shell.documents.len() == 1);
    assert_eq!(shell.shell.documents.len(), 1);
    assert!(!shell.shell.documents.tab_bar_visible());
    assert_eq!(
        shell.shell.state.board_path.as_deref(),
        Some(board_b.as_path())
    );
}

#[test]
fn placeholder_when_no_board() {
    let tmp = TempDir::new("placeholder");
    let recent_board = copy_corpus_dir(
        "pic_programmer",
        "pic_programmer.kicad_pcb",
        &tmp.0.join("recent"),
    );

    let mut shell = HeadlessShell::new(None, [1280, 800]).expect("start empty shell");
    shell
        .shell
        .documents
        .set_recent_boards(vec![recent_board.clone()]);
    shell.render_initial();

    assert!(shell.shell.documents.is_empty());
    let labels = accesskit_labels(&shell);
    assert!(
        labels.iter().any(|l| l.contains("Open Board")),
        "expected Open Board button in placeholder, labels: {labels:?}"
    );
    assert!(
        labels.iter().any(|l| l.contains("Import Netlist")),
        "expected Import Netlist button in placeholder, labels: {labels:?}"
    );
    assert!(
        labels.iter().any(|l| l.contains("New Board")),
        "expected New Board button in placeholder, labels: {labels:?}"
    );
    assert!(
        labels.iter().any(|l| l.contains("pic_programmer.kicad_pcb")),
        "expected recent board entry in placeholder, labels: {labels:?}"
    );

    // Opening a board hides the placeholder.
    shell.shell.state.send_command(
        "board.open",
        Params::new().text("path", &recent_board.to_string_lossy()),
    );
    pump_until(&mut shell, |s| {
        s.shell.documents.len() == 1 && s.shell.state.snapshot.is_some()
    });
    pump_frames(&mut shell, 2);
    assert_eq!(shell.shell.documents.len(), 1);
    let labels_after_open = accesskit_labels(&shell);
    assert!(
        !labels_after_open.iter().any(|l| l == "Open Board…"),
        "placeholder must hide once a board is open"
    );

    // Closing the only board brings the placeholder back.
    shell
        .shell
        .state
        .send_command("board.close", Params::new());
    pump_until(&mut shell, |s| s.shell.documents.is_empty());
    pump_frames(&mut shell, 2);
    assert!(shell.shell.documents.is_empty());
    let labels_after_close = accesskit_labels(&shell);
    assert!(
        labels_after_close.iter().any(|l| l.contains("Open Board")),
        "placeholder must return after closing last board"
    );
}

#[test]
fn window_title_shows_modified() {
    let tmp = TempDir::new("title");
    let board_a = copy_corpus_dir(
        "pic_programmer",
        "pic_programmer.kicad_pcb",
        &tmp.0.join("alpha"),
    );
    let board_b = copy_corpus_dir(
        "pic_programmer",
        "pic_programmer.kicad_pcb",
        &tmp.0.join("beta"),
    );

    let mut shell = HeadlessShell::new(None, [1280, 800]).expect("start empty shell");
    shell.render_initial();
    assert_eq!(shell.shell.window_title(), "ticad");

    // Open board A: file name only, no path, no version (UIG-018).
    shell.shell.state.send_command(
        "board.open",
        Params::new().text("path", &board_a.to_string_lossy()),
    );
    pump_until(&mut shell, |s| {
        s.shell.state.board_path.as_deref() == Some(board_a.as_path())
            && s.shell.state.snapshot.is_some()
    });
    assert_eq!(shell.shell.window_title(), "pic_programmer.kicad_pcb — ticad");

    // Edit board A: title gains " [modified]".
    shell.shell.state.send_command(
        "place.move",
        Params::new()
            .text("reference", "U1")
            .text("x", "12.5")
            .text("y", "30"),
    );
    pump_until(&mut shell, |s| s.shell.documents.active_is_unsaved());
    assert_eq!(
        shell.shell.window_title(),
        "pic_programmer.kicad_pcb [modified] — ticad"
    );

    // Save board A: " [modified]" clears.
    shell.shell.state.send_command("board.save", Params::new());
    pump_until(&mut shell, |s| !s.shell.documents.active_is_unsaved());
    assert_eq!(shell.shell.window_title(), "pic_programmer.kicad_pcb — ticad");

    // Open board B with the SAME file name in a different parent folder: disambiguated by parent folder.
    shell.shell.state.send_command(
        "board.open",
        Params::new().text("path", &board_b.to_string_lossy()),
    );
    pump_until(&mut shell, |s| {
        s.shell.documents.len() == 2
            && s.shell.state.board_path.as_deref() == Some(board_b.as_path())
    });
    assert_eq!(
        shell.shell.window_title(),
        "beta/pic_programmer.kicad_pcb — ticad"
    );

    // Switch to board A: shows alpha/pic_programmer.kicad_pcb.
    shell.shell.state.send_command(
        "board.switch",
        Params::new().text("board", &board_a.to_string_lossy()),
    );
    pump_until(&mut shell, |s| {
        s.shell.state.board_path.as_deref() == Some(board_a.as_path())
    });
    assert_eq!(
        shell.shell.window_title(),
        "alpha/pic_programmer.kicad_pcb — ticad"
    );
}

#[test]
fn unsaved_changes_confirmation_on_close() {
    let tmp = TempDir::new("confirm_close");
    let board_a = copy_corpus_dir(
        "pic_programmer",
        "pic_programmer.kicad_pcb",
        &tmp.0.join("dir_a"),
    );

    let mut shell = HeadlessShell::new(Some(board_a), [1280, 800]).expect("start shell");
    shell.render_initial();

    // Edit board A so it has unsaved changes.
    shell.shell.state.send_command(
        "place.move",
        Params::new()
            .text("reference", "U1")
            .text("x", "12.5")
            .text("y", "30"),
    );
    pump_until(&mut shell, |s| s.shell.documents.active_is_unsaved());
    assert!(shell.shell.documents.active_is_unsaved());

    // Request close: must NOT close immediately; confirmation prompt is shown (UIG-004).
    shell
        .shell
        .state
        .send_command("board.close", Params::new());
    pump_until(&mut shell, |s| {
        s.shell.documents.pending_close_confirmation().is_some()
    });
    assert_eq!(shell.shell.documents.len(), 1);
    assert!(
        shell.shell.documents.pending_close_confirmation().is_some(),
        "closing a modified board must prompt for confirmation (UIG-004)"
    );

    // Cancel keeps the board open.
    shell.shell.cancel_close();
    pump_frames(&mut shell, 2);
    assert_eq!(shell.shell.documents.len(), 1);
    assert!(shell.shell.documents.pending_close_confirmation().is_none());

    // Request close again, then discard changes.
    shell
        .shell
        .state
        .send_command("board.close", Params::new());
    pump_frames(&mut shell, 4);
    assert!(shell.shell.documents.pending_close_confirmation().is_some());
    shell.shell.confirm_close_discard();
    pump_frames(&mut shell, 4);
    assert!(shell.shell.documents.is_empty());
}

// Infrastructure test, no requirement (UIG-004: Save & Close keeps board open and posts error if save fails).
#[test]
fn confirm_close_save_keeps_board_open_on_readonly_error() {
    let tmp = TempDir::new("readonly_save");
    let ro_dir = tmp.0.join("ro");
    let board = copy_corpus_dir("pic_programmer", "pic_programmer.kicad_pcb", &ro_dir);

    let mut shell = HeadlessShell::new(Some(board.clone()), [1280, 800]).expect("start shell");
    shell.render_initial();

    // Edit board so it has unsaved changes.
    shell.shell.state.send_command(
        "place.move",
        Params::new()
            .text("reference", "U1")
            .text("x", "12.5")
            .text("y", "30"),
    );
    pump_until(&mut shell, |s| s.shell.documents.active_is_unsaved());
    assert!(shell.shell.documents.active_is_unsaved());

    // Make the parent directory (and file) read-only so Save & Close fails even with atomic rename.
    let mut file_perms = std::fs::metadata(&board).expect("stat board").permissions();
    file_perms.set_readonly(true);
    std::fs::set_permissions(&board, file_perms).expect("set board read-only");
    let mut dir_perms = std::fs::metadata(&ro_dir).expect("stat ro_dir").permissions();
    dir_perms.set_readonly(true);
    std::fs::set_permissions(&ro_dir, dir_perms).expect("set ro_dir read-only");

    shell
        .shell
        .state
        .send_command("board.close", Params::new());
    pump_until(&mut shell, |s| {
        s.shell.documents.pending_close_confirmation().is_some()
    });

    shell.shell.confirm_close_save();
    pump_frames(&mut shell, 2);

    assert_eq!(
        shell.shell.documents.len(),
        1,
        "board must stay open when Save & Close fails"
    );
    assert!(
        shell.shell.documents.active_is_unsaved(),
        "unsaved changes must not be discarded when Save & Close fails"
    );
    assert!(
        !shell.shell.state.messages.is_empty(),
        "error message bar must be posted when Save & Close fails"
    );

    // Restore write permission so TempDir cleanup succeeds cleanly.
    let mut dir_perms = std::fs::metadata(&ro_dir).expect("stat ro_dir").permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    dir_perms.set_readonly(false);
    let _ = std::fs::set_permissions(&ro_dir, dir_perms);
    let mut file_perms = std::fs::metadata(&board).expect("stat board").permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    file_perms.set_readonly(false);
    let _ = std::fs::set_permissions(&board, file_perms);
}

#[test]
fn second_board_open_same_path_reloads_in_place() {
    let tmp = TempDir::new("reload_same");
    let board = copy_corpus_dir("pic_programmer", "pic_programmer.kicad_pcb", &tmp.0);

    let mut shell = HeadlessShell::new(Some(board.clone()), [1280, 800]).expect("start shell");
    shell.render_initial();
    assert_eq!(shell.shell.documents.len(), 1);

    let u1_initial = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .unwrap()
        .board
        .footprints
        .iter()
        .find(|f| f.reference == "U1")
        .unwrap()
        .pos;

    // Make an unsaved edit so U1 moves away from its on-disk position.
    shell.shell.state.send_command(
        "place.move",
        Params::new()
            .text("reference", "U1")
            .text("x", "12.5")
            .text("y", "30"),
    );
    pump_until(&mut shell, |s| s.shell.documents.active_is_unsaved());
    assert!(shell.shell.documents.active_is_unsaved());

    // Calling board.open on the already-open path must reload that document in place,
    // discarding in-memory edits without opening a duplicate tab.
    shell.shell.state.send_command(
        "board.open",
        Params::new().text("path", &board.to_string_lossy()),
    );
    pump_until(&mut shell, |s| {
        !s.shell.documents.active_is_unsaved()
            && s.shell
                .state
                .snapshot
                .as_ref()
                .and_then(|snap| snap.board.footprints.iter().find(|f| f.reference == "U1"))
                .is_some_and(|u1| u1.pos == u1_initial)
    });

    assert_eq!(shell.shell.documents.len(), 1);
    assert!(!shell.shell.documents.active_is_unsaved());
    let u1_after = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .unwrap()
        .board
        .footprints
        .iter()
        .find(|f| f.reference == "U1")
        .unwrap()
        .pos;
    assert_eq!(u1_after, u1_initial);
}
