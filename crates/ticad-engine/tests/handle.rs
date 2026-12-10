//! The commit thread and the engine handle (T1.107, ARCH_CORE_005, ARCH_API_001).
//!
//! The tests install a small command dispatcher of their own, so they do not depend on the
//! registry or on a corpus board. Each board is a minimal file in a temporary directory that the
//! guard removes on drop.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use ticad_engine::command::{Dispatch, Params};
use ticad_engine::handle::{BatchCommand, EngineHandle};
use ticad_engine::{Engine, Reply};

const PCB: &str = r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
)
"#;

const WAIT: Duration = Duration::from_secs(30);

/// Remove the temporary directory on drop, also when an assertion fails.
struct TmpDir(PathBuf);

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Test commands: `commit` makes one revision (`n` is echoed back with the new revision),
/// `open` opens the board at `path` (as `board.open` does), `thread` names the thread that ran
/// it, and `panic` panics.
struct TestCommands;

impl Dispatch for TestCommands {
    fn dispatch(&self, engine: &mut Engine, id: &str, params: Params) -> Reply {
        match id {
            "commit" => {
                let n = params.str("n").unwrap_or("").to_string();
                let board = engine.board().expect("board open").clone();
                let s = engine.s_mut().expect("session open");
                s.replace_board(board);
                Reply::text(format!("{n} rev {}", s.rev()))
            }
            "set_version" => {
                let v = params.int("v").unwrap_or(0) as u32;
                let mut board = engine.board().expect("board open").clone();
                board.version = v;
                let s = engine.s_mut().expect("session open");
                s.replace_board_undoable("set version", board);
                Reply::text(format!("version {v}"))
            }
            "fail" => Reply::error(params.str("msg").unwrap_or("bad value")),
            "open" => match engine.open(Path::new(params.str("path").unwrap_or(""))) {
                Ok(s) => Reply::text(s),
                Err(e) => Reply::error(e.to_string()),
            },
            "thread" => Reply::text(format!("{:?}", thread::current().id())),
            "panic" => panic!("boom"),
            other => Reply::error(format!("unknown test command {other}")),
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// Write a minimal board into a fresh temporary directory. The guard removes the directory.
fn write_board(name: &str) -> (PathBuf, TmpDir) {
    let dir = TmpDir(std::env::temp_dir().join(format!("ticad-handle-{name}-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("b.kicad_pcb");
    std::fs::write(&path, PCB).unwrap();
    (path, dir)
}

/// An engine with the test commands and no board open.
fn empty_engine() -> Engine {
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(TestCommands));
    e
}

/// Write a minimal board into a fresh temporary directory and open an engine on it.
fn engine_on_new_board(name: &str) -> (Engine, TmpDir) {
    let (path, dir) = write_board(name);
    let mut e = empty_engine();
    e.open(&path).unwrap();
    (e, dir)
}

fn commit(n: usize) -> Params {
    Params::new().text("n", &n.to_string())
}

#[test]
fn handle_commands_apply_in_send_order() {
    let (e, _dir) = engine_on_new_board("order");
    let h = EngineHandle::spawn(e);
    let pending: Vec<Receiver<Reply>> = (0..100).map(|i| h.invoke("commit", commit(i))).collect();
    for (i, rx) in pending.into_iter().enumerate() {
        let r = rx.recv_timeout(WAIT).expect("reply");
        assert!(!r.is_error, "{}", r.text);
        // Each command is one commit, so the i-th command sees revision i + 1.
        assert_eq!(r.text, format!("{i} rev {}", i + 1));
    }
}

#[test]
fn handle_readers_never_block_writer() {
    let (e, _dir) = engine_on_new_board("reader");
    let h = EngineHandle::spawn(e);
    let held = h.latest().expect("session open");
    let (held_tx, held_rx) = channel::<()>();
    let (release_tx, release_rx) = channel::<()>();
    // A reader keeps its snapshot until the commits below have all been answered.
    let reader = thread::spawn(move || {
        let snap = held;
        held_tx.send(()).unwrap();
        release_rx.recv().unwrap();
        snap.rev
    });
    held_rx.recv_timeout(WAIT).unwrap();
    let pending: Vec<Receiver<Reply>> = (0..1000).map(|i| h.invoke("commit", commit(i))).collect();
    for rx in pending {
        let r = rx.recv_timeout(WAIT).expect("commit answered while a reader holds a snapshot");
        assert!(!r.is_error, "{}", r.text);
    }
    assert_eq!(h.latest().unwrap().rev, 1000);
    release_tx.send(()).unwrap();
    // The held snapshot still shows the revision it was taken at.
    assert_eq!(reader.join().unwrap(), 0);
}

#[test]
fn handle_reply_arrives_as_message() {
    let (e, _dir) = engine_on_new_board("reply");
    let h = EngineHandle::spawn(e);
    let rx = h.invoke("commit", commit(7));
    // The caller gets the reply on its own receiver, not from shared state.
    let r = rx.recv_timeout(WAIT).expect("reply message");
    assert!(!r.is_error);
    assert_eq!(r.text, "7 rev 1");
    let waited = h.invoke_wait("commit", commit(8));
    assert_eq!(waited.text, "8 rev 2");
}

#[test]
fn handle_panic_is_an_error_reply_and_the_thread_lives() {
    let (e, _dir) = engine_on_new_board("panic");
    let h = EngineHandle::spawn(e);
    let r = h.invoke_wait("panic", Params::new());
    assert!(r.is_error);
    assert!(r.text.contains("boom"), "{}", r.text);
    // The board is untouched by the panic and the thread still answers.
    assert_eq!(h.latest().unwrap().rev, 0);
    let next = h.invoke_wait("commit", commit(1));
    assert!(!next.is_error);
    assert_eq!(next.text, "1 rev 1");
}

#[test]
fn handle_two_boards_two_commit_threads() {
    let (e1, _d1) = engine_on_new_board("two-a");
    let (e2, _d2) = engine_on_new_board("two-b");
    let h1 = EngineHandle::spawn(e1);
    let h2 = EngineHandle::spawn(e2);
    let t1 = h1.invoke_wait("thread", Params::new()).text;
    let t2 = h2.invoke_wait("thread", Params::new()).text;
    assert_ne!(t1, t2, "each board has its own commit thread");
    assert_ne!(t1, format!("{:?}", thread::current().id()));
    // Each board keeps its own revision count.
    assert_eq!(h1.invoke_wait("commit", commit(1)).text, "1 rev 1");
    assert_eq!(h1.invoke_wait("commit", commit(2)).text, "2 rev 2");
    assert_eq!(h2.invoke_wait("commit", commit(3)).text, "3 rev 1");
    assert_eq!(h1.latest().unwrap().rev, 2);
    assert_eq!(h2.latest().unwrap().rev, 1);
}

#[test]
fn handle_latest_is_none_without_a_board() {
    let h = EngineHandle::spawn(empty_engine());
    assert!(h.latest().is_none());
    assert!(h.changes().is_none());
}

#[test]
fn handle_latest_follows_board_open() {
    let (a, _da) = write_board("latest-a");
    let (b, _db) = write_board("latest-b");
    // Spawned with no board: a board opened through the handle is still what `latest` reads.
    let h = EngineHandle::spawn(empty_engine());
    assert!(!h.invoke_wait("open", Params::new().text("path", &a.display().to_string())).is_error);
    assert_eq!(h.latest().expect("board open").rev, 0);
    assert_eq!(h.invoke_wait("commit", commit(1)).text, "1 rev 1");
    assert_eq!(h.invoke_wait("commit", commit(2)).text, "2 rev 2");
    assert_eq!(h.latest().unwrap().rev, 2);

    // A second board replaces the first. `latest` must show the new board, not the old one's
    // frozen snapshot.
    let held = h.latest().unwrap();
    assert!(!h.invoke_wait("open", Params::new().text("path", &b.display().to_string())).is_error);
    assert_eq!(h.latest().expect("board open").rev, 0);
    assert_eq!(h.invoke_wait("commit", commit(3)).text, "3 rev 1");
    assert_eq!(h.latest().unwrap().rev, 1);
    // A snapshot taken before the switch still shows the old board's revision.
    assert_eq!(held.rev, 2);
}

#[test]
fn handle_changes_arrive_in_revision_order() {
    let (e, _dir) = engine_on_new_board("changes");
    let h = EngineHandle::spawn(e);
    let ch = h.changes().expect("board open");
    for i in 0..3 {
        assert!(!h.invoke_wait("commit", commit(i)).is_error);
    }
    // Each commit's change set is queued before its reply, so the three are already here.
    for rev in 1..=3 {
        let cs = ch.recv_timeout(WAIT).expect("change set");
        assert_eq!(cs.rev, rev);
    }
}

#[test]
fn handle_changes_follow_board_open() {
    let (a, _da) = write_board("changes-a");
    let (b, _db) = write_board("changes-b");
    let mut e = empty_engine();
    e.open(&a).unwrap();
    let h = EngineHandle::spawn(e);
    let ch = h.changes().expect("board open");
    assert!(!h.invoke_wait("commit", commit(1)).is_error);
    assert!(!h.invoke_wait("commit", commit(2)).is_error);
    assert_eq!(ch.recv_timeout(WAIT).expect("change set of A").rev, 1);
    assert_eq!(ch.recv_timeout(WAIT).expect("change set of A").rev, 2);
    // The subscription is not tied to the first board: after board.open the new board's
    // change sets still arrive on the same receiver.
    assert!(!h.invoke_wait("open", Params::new().text("path", &b.display().to_string())).is_error);
    assert!(!h.invoke_wait("commit", commit(3)).is_error);
    assert_eq!(ch.recv_timeout(WAIT).expect("change set of B").rev, 1);
}

fn batch_cmd(id: &str, params: Params, error_context: Option<&str>) -> BatchCommand {
    BatchCommand {
        id: id.to_string(),
        params,
        error_context: error_context.map(str::to_string),
    }
}

#[test]
fn handle_invoke_batch_commits_one_history_entry() {
    let (e, _dir) = engine_on_new_board("batch-ok");
    let h = EngineHandle::spawn(e);
    let r = h
        .invoke_batch(
            "Batch update",
            vec![
                batch_cmd("set_version", Params::new().with("v", ticad_engine::command::Value::Int(42)), None),
                batch_cmd("set_version", Params::new().with("v", ticad_engine::command::Value::Int(99)), None),
            ],
        )
        .recv_timeout(WAIT)
        .expect("batch reply");
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(h.latest().unwrap().board.version, 99);
    let hist = h.query(|e| e.s().unwrap().history()).unwrap();
    assert_eq!(hist, vec!["Batch update".to_string()]);
}

#[test]
fn handle_invoke_batch_rolls_back_on_error_with_context() {
    let (e, _dir) = engine_on_new_board("batch-err");
    let h = EngineHandle::spawn(e);
    let initial_version = h.latest().unwrap().board.version;
    let r = h
        .invoke_batch(
            "Failing batch",
            vec![
                batch_cmd("set_version", Params::new().with("v", ticad_engine::command::Value::Int(777)), None),
                batch_cmd(
                    "fail",
                    Params::new().text("msg", "must be positive"),
                    Some("row 2 (Width)"),
                ),
            ],
        )
        .recv_timeout(WAIT)
        .expect("batch reply");
    assert!(r.is_error);
    assert!(r.text.contains("row 2 (Width)"), "{}", r.text);
    assert!(r.text.contains("must be positive"), "{}", r.text);
    assert_eq!(h.latest().unwrap().board.version, initial_version);
    let hist = h.query(|e| e.s().unwrap().history()).unwrap();
    assert!(hist.is_empty(), "expected no history entry, got {hist:?}");
}

#[test]
fn handle_invoke_batch_rolls_back_on_panic() {
    let (e, _dir) = engine_on_new_board("batch-panic");
    let h = EngineHandle::spawn(e);
    let initial_version = h.latest().unwrap().board.version;
    let r = h
        .invoke_batch(
            "Panicking batch",
            vec![
                batch_cmd("set_version", Params::new().with("v", ticad_engine::command::Value::Int(888)), None),
                batch_cmd("panic", Params::new(), None),
            ],
        )
        .recv_timeout(WAIT)
        .expect("batch reply");
    assert!(r.is_error);
    assert!(r.text.contains("boom"), "{}", r.text);
    assert_eq!(h.latest().unwrap().board.version, initial_version);
    let hist = h.query(|e| e.s().unwrap().history()).unwrap();
    assert!(hist.is_empty(), "expected no history entry, got {hist:?}");
    // Commit thread remains alive after a panic inside a batch.
    let next = h.invoke_wait("commit", commit(1));
    assert!(!next.is_error, "{}", next.text);
}
