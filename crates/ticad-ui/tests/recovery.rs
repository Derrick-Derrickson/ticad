//! Acceptance tests for crash recovery from the recovery journal (T2.553, REQ_UI_181).

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ticad_engine::command::Params;
use ticad_engine::{Engine, RecoveryStatus};
use ticad_project::Journal;
use ticad_ui::app::HeadlessShell;
use ticad_ui::recovery::{
    ACTION_COMPARE_SAVED, ACTION_DISCARD_RECOVERED, KEY_RECOVERY_FAILED, KEY_RECOVERY_RESTORED,
};
use ticad_ui::status::MessageSeverity;
use ticad_ui::Live;

fn temp_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "ticad-recovery-{name}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn minimal_board_kicad() -> &'static str {
    "(kicad_pcb (version 20241229) (generator \"ticad\")\n  (general (thickness 1.6))\n  (layers\n    (0 \"F.Cu\" signal)\n    (31 \"B.Cu\" signal)\n    (44 \"Edge.Cuts\" user)\n  )\n  (net 0 \"\")\n  (net 1 \"GND\")\n)\n"
}

fn write_board(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, minimal_board_kicad()).expect("write minimal board");
    path
}

fn add_via(engine: &mut Engine, x: f64, y: f64) {
    let r = engine.invoke(
        "via.place",
        Params::new().text("at", &format!("{x},{y}")).text("net", "GND"),
    );
    assert!(!r.is_error, "via.place failed: {}", r.text);
}

fn via_count(engine: &Engine) -> usize {
    engine.board().expect("board").vias.len()
}

fn run_child_editor_and_wait_for_kill() {
    let board_path = PathBuf::from(
        std::env::var("TICAD_TEST_BOARD").expect("TICAD_TEST_BOARD set for child"),
    );
    let state_dir = PathBuf::from(
        std::env::var("TICAD_TEST_STATE_DIR").expect("TICAD_TEST_STATE_DIR set for child"),
    );

    let mut engine = ticad_dsl::front_end_engine();
    engine.open(&board_path).expect("child open board");
    ticad_ui::recovery::record_open_board_in(&state_dir, &board_path);

    add_via(&mut engine, 10.0, 10.0);
    add_via(&mut engine, 20.0, 10.0);
    engine.flush_journal();

    // Signal parent that edits are flushed to the journal on disk.
    println!("READY");
    use std::io::Write as _;
    let _ = std::io::stdout().flush();

    // Wait to be killed by parent handle without saving or running Drop.
    std::thread::sleep(Duration::from_secs(60));
}

// req: REQ_UI_181
#[test]
fn req_ui_181_board_restored_from_journal_on_next_open_after_abnormal_exit() {
    if std::env::var("TICAD_RECOVERY_CHILD").as_deref() == Ok("editor") {
        run_child_editor_and_wait_for_kill();
        return;
    }

    let dir = temp_dir("abnormal-exit");
    let state_dir = dir.join("state");
    std::fs::create_dir_all(&state_dir).unwrap();
    let board_path = write_board(&dir, "board.kicad_pcb");

    let exe = std::env::current_exe().expect("current exe");
    let mut child = Command::new(exe)
        .arg("--exact")
        .arg("req_ui_181_board_restored_from_journal_on_next_open_after_abnormal_exit")
        .arg("--nocapture")
        .env("TICAD_RECOVERY_CHILD", "editor")
        .env("TICAD_TEST_BOARD", &board_path)
        .env("TICAD_TEST_STATE_DIR", &state_dir)
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn child editor");

    let stdout = child.stdout.take().expect("child stdout");
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    let mut got_ready = false;
    loop {
        line.clear();
        if reader.read_line(&mut line).expect("read child stdout") == 0 {
            break;
        }
        if line.trim() == "READY" {
            got_ready = true;
            break;
        }
    }
    assert!(got_ready, "child did not signal READY");

    // Kill the child process by its handle without saving (simulates crash / power loss / kill).
    child.kill().expect("kill child");
    let _ = child.wait();

    // Verify saved board on disk still has 0 vias.
    let (saved_only, _) = ticad_model::read::load(&board_path).expect("load saved board");
    assert_eq!(saved_only.vias.len(), 0);

    // Reopen in HeadlessShell and verify restored board + inline message bar.
    let live = Live {
        reopen_recovered: true,
        state_dir: Some(state_dir.clone()),
        ..Default::default()
    };
    let mut shell = HeadlessShell::new_with_live(Some(board_path.clone()), [1280, 800], live)
        .expect("headless shell opens");
    shell.render_initial();

    let snap = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .expect("restored snapshot present");
    assert_eq!(
        snap.board.vias.len(),
        2,
        "board must equal the state at the last journal record"
    );

    let msgs = shell.shell.state.messages.messages();
    let msg = msgs
        .iter()
        .find(|m| m.key.as_deref() == Some(KEY_RECOVERY_RESTORED))
        .expect("recovery message bar must be shown");
    assert_eq!(msg.severity, MessageSeverity::Info);
    assert!(
        msg.actions.iter().any(|a| a.id == ACTION_COMPARE_SAVED),
        "Compare With Saved Board action missing"
    );
    assert!(
        msg.actions.iter().any(|a| a.id == ACTION_DISCARD_RECOVERED),
        "Discard Recovered Changes action missing"
    );

    drop(shell);
    let _ = std::fs::remove_dir_all(&dir);
}

// req: REQ_UI_181
#[test]
fn req_ui_181_restored_at_start_without_open_command() {
    if std::env::var("TICAD_RECOVERY_CHILD").as_deref() == Ok("editor") {
        run_child_editor_and_wait_for_kill();
        return;
    }

    let dir = temp_dir("reopen-at-start");
    let state_dir = dir.join("state");
    std::fs::create_dir_all(&state_dir).unwrap();
    let board_path = write_board(&dir, "board.kicad_pcb");

    let exe = std::env::current_exe().expect("current exe");
    let mut child = Command::new(exe)
        .arg("--exact")
        .arg("req_ui_181_restored_at_start_without_open_command")
        .arg("--nocapture")
        .env("TICAD_RECOVERY_CHILD", "editor")
        .env("TICAD_TEST_BOARD", &board_path)
        .env("TICAD_TEST_STATE_DIR", &state_dir)
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn child editor");

    let stdout = child.stdout.take().expect("child stdout");
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    let mut got_ready = false;
    loop {
        line.clear();
        if reader.read_line(&mut line).expect("read child stdout") == 0 {
            break;
        }
        if line.trim() == "READY" {
            got_ready = true;
            break;
        }
    }
    assert!(got_ready, "child did not signal READY");

    child.kill().expect("kill child");
    let _ = child.wait();

    // Start HeadlessShell with NO board path (None).
    let live = Live {
        reopen_recovered: true,
        state_dir: Some(state_dir.clone()),
        ..Default::default()
    };
    let mut shell = HeadlessShell::new_with_live(None, [1280, 800], live)
        .expect("headless shell starts without board arg");
    shell.render_initial();

    let snap = shell
        .shell
        .state
        .snapshot
        .as_ref()
        .expect("board must be reopened at start after abnormal exit");
    assert_eq!(snap.board.vias.len(), 2);
    assert_eq!(
        shell.shell.state.board_path.as_deref(),
        Some(board_path.as_path())
    );
    assert!(
        shell
            .shell
            .state
            .messages
            .messages()
            .iter()
            .any(|m| m.key.as_deref() == Some(KEY_RECOVERY_RESTORED)),
        "recovery message bar must be shown"
    );

    drop(shell);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn no_restore_and_no_message_after_clean_exit() {
    let dir = temp_dir("clean-exit");
    let state_dir = dir.join("state");
    std::fs::create_dir_all(&state_dir).unwrap();
    let board_path = write_board(&dir, "board.kicad_pcb");

    {
        let live = Live {
            reopen_recovered: true,
            state_dir: Some(state_dir.clone()),
            ..Default::default()
        };
        let mut shell = HeadlessShell::new_with_live(Some(board_path.clone()), [1280, 800], live)
            .expect("open board");
        shell.render_initial();
        let rx = shell.shell.state.handle.invoke(
            "via.place",
            Params::new().text("at", "10,10").text("net", "GND"),
        );
        assert!(!rx.recv().unwrap().is_error);
        let save_rx = shell.shell.state.handle.invoke("board.save", Params::new());
        assert!(!save_rx.recv().unwrap().is_error);
        // Clean drop closes the board and removes the journal and active-board entry.
    }

    assert!(
        !Journal::path_for_board(&board_path).exists(),
        "clean exit with no unsaved changes must remove journal"
    );

    let live = Live {
        reopen_recovered: true,
        state_dir: Some(state_dir.clone()),
        ..Default::default()
    };
    let mut shell =
        HeadlessShell::new_with_live(Some(board_path.clone()), [1280, 800], live).expect("reopen");
    // Without a GPU (CI's lavapipe) the software-renderer notice is showing; clear it first.
    shell
        .shell
        .state
        .messages
        .dismiss_key(ticad_ui::sw_notice::KEY_SOFTWARE_RENDERER);
    shell.render_initial();

    assert!(
        shell.shell.state.messages.messages().is_empty(),
        "no recovery message bar after clean exit"
    );

    drop(shell);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn discard_reopens_saved_board_and_keeps_journal_file() {
    let dir = temp_dir("discard");
    let board_path = write_board(&dir, "board.kicad_pcb");

    // Simulate an abnormal session leaving a journal with 1 commit.
    {
        let mut engine = ticad_dsl::front_end_engine();
        engine.open(&board_path).unwrap();
        add_via(&mut engine, 10.0, 10.0);
        engine.flush_journal();
        std::mem::forget(engine);
    }
    assert!(Journal::path_for_board(&board_path).exists());

    let mut shell = HeadlessShell::new(Some(board_path.clone()), [1280, 800]).expect("reopen");
    shell.render_initial();
    assert_eq!(shell.shell.state.snapshot.as_ref().unwrap().board.vias.len(), 1);
    assert!(
        shell
            .shell
            .state
            .messages
            .messages()
            .iter()
            .any(|m| m.key.as_deref() == Some(KEY_RECOVERY_RESTORED))
    );

    // Trigger Discard Recovered Changes action.
    let handled = ticad_ui::recovery::handle_recovery_action(
        &mut shell.shell.state,
        ACTION_DISCARD_RECOVERED,
    );
    assert!(handled, "discard action should be handled");

    assert_eq!(
        shell.shell.state.snapshot.as_ref().unwrap().board.vias.len(),
        0,
        "discard must reopen the saved board"
    );
    assert!(
        !shell
            .shell
            .state
            .messages
            .messages()
            .iter()
            .any(|m| m.key.as_deref() == Some(KEY_RECOVERY_RESTORED)),
        "recovery banner dismissed after discard"
    );

    // Dated journal file must exist beside the board until the next clean save.
    let has_dated = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .any(|e| {
            e.file_name()
                .to_string_lossy()
                .contains(".ticad-journal.discarded-")
        });
    assert!(has_dated, "dated discarded journal file must be kept");

    // Next clean save removes the dated discarded journal file.
    let save_rx = shell.shell.state.handle.invoke("board.save", Params::new());
    assert!(!save_rx.recv().unwrap().is_error);
    let has_dated_after_save = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .any(|e| {
            e.file_name()
                .to_string_lossy()
                .contains(".ticad-journal.discarded-")
        });
    assert!(
        !has_dated_after_save,
        "dated discarded journal file must be removed on next clean save"
    );

    drop(shell);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn recovered_commits_can_be_undone() {
    let dir = temp_dir("undo-recovered");
    let board_path = write_board(&dir, "board.kicad_pcb");

    {
        let mut engine = ticad_dsl::front_end_engine();
        engine.open(&board_path).unwrap();
        add_via(&mut engine, 10.0, 10.0);
        add_via(&mut engine, 20.0, 10.0);
        engine.flush_journal();
        std::mem::forget(engine);
    }

    let mut engine = ticad_dsl::front_end_engine();
    let reply = engine.open_with_recovery(&board_path, true).expect("open with recovery");
    assert!(
        reply.contains("Recovered 2"),
        "headless open reply should report recovery: {reply}"
    );
    assert_eq!(via_count(&engine), 2);
    assert!(engine.s().unwrap().unsaved(), "recovered board is unsaved");

    // Undo second recovered commit.
    let u1 = engine.invoke("edit.undo", Params::new());
    assert!(!u1.is_error, "first undo failed: {}", u1.text);
    assert_eq!(via_count(&engine), 1);

    // Undo first recovered commit.
    let u2 = engine.invoke("edit.undo", Params::new());
    assert!(!u2.is_error, "second undo failed: {}", u2.text);
    assert_eq!(via_count(&engine), 0);

    let _ = engine.close_clean();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unapplicable_journal_is_reported_with_path_and_never_deleted() {
    let dir = temp_dir("mismatch");
    let board_path = write_board(&dir, "board.kicad_pcb");
    let j_path = Journal::path_for_board(&board_path);

    {
        let mut engine = ticad_dsl::front_end_engine();
        engine.open(&board_path).unwrap();
        add_via(&mut engine, 10.0, 10.0);
        engine.flush_journal();
        std::mem::forget(engine);
    }

    // Modify the board file on disk so the journal's base hash no longer matches.
    let text = std::fs::read_to_string(&board_path)
        .unwrap()
        .replace("(net 1 \"GND\")", "(net 1 \"GND\")\n  (net 2 \"VCC\")");
    std::fs::write(&board_path, text).unwrap();

    let mut engine = ticad_dsl::front_end_engine();
    let reply = engine.open_with_recovery(&board_path, true).expect("open succeeds with warning");
    assert!(
        matches!(engine.recovery_status(), Some(RecoveryStatus::Failed { .. })),
        "expected failed recovery status"
    );
    assert!(
        reply.contains(&j_path.display().to_string()),
        "reply must name journal path: {reply}"
    );
    assert!(
        j_path.exists(),
        "unapplicable journal must NEVER be deleted"
    );

    let mut shell = HeadlessShell::new(Some(board_path.clone()), [1280, 800]).expect("open in UI");
    shell.render_initial();
    let failed_msg = shell
        .shell
        .state
        .messages
        .messages()
        .iter()
        .find(|m| m.key.as_deref() == Some(KEY_RECOVERY_FAILED))
        .expect("UI must show error message bar for unapplicable journal");
    assert_eq!(failed_msg.severity, MessageSeverity::Error);
    assert!(
        failed_msg.text.contains(&j_path.display().to_string()),
        "UI error message must name journal path: {}",
        failed_msg.text
    );
    assert!(j_path.exists(), "journal must still exist on disk");

    drop(shell);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn headless_shell_without_state_dir_does_not_touch_platform_data_dir() {
    let dir = temp_dir("no-platform-leak");
    let board_path = write_board(&dir, "unique-headless-board.kicad_pcb");

    let shell = HeadlessShell::new(Some(board_path.clone()), [640, 480]).expect("open headless");
    if let Some(data_dir) = ticad_platform::data_dir() {
        let active_file = data_dir.join("ticad").join("active_boards.txt");
        if let Ok(contents) = std::fs::read_to_string(&active_file) {
            assert!(
                !contents.contains(&board_path.display().to_string()),
                "HeadlessShell::new must not record board in platform active_boards.txt"
            );
        }
    }
    drop(shell);
    let _ = std::fs::remove_dir_all(&dir);
}
