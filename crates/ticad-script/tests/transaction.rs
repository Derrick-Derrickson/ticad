#![cfg(feature = "python")]
//! Undoable script transactions (ARCH_API_005, ARCH_CORE_001, REQ_UI_225): `with
//! ticad.commit("name"):` makes every change inside the block one history entry, an exception
//! or a cancel rolls the block back, and nested blocks join the outer one. The engine lives on its
//! own thread (a stand-in for the commit thread) and is reached through a channel; the scripts run
//! on a copy of a corpus board in a scratch directory that is removed when the test ends.

use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use ticad_core::Session;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::board::Board;
use ticad_script::{Host, Scripts};

enum Req {
    Invoke(String, Params, mpsc::Sender<Reply>),
    Begin(mpsc::Sender<usize>),
    End(String, mpsc::Sender<()>),
    Abort(usize, mpsc::Sender<()>),
    Undo(mpsc::Sender<bool>),
    State(mpsc::Sender<(String, usize)>),
    Board(mpsc::Sender<Arc<Board>>),
}

/// The engine of one scratch board, with the full command registry installed; its session takes
/// the commit scopes that `ticad.commit` opens.
struct EngineHost {
    tx: Mutex<mpsc::Sender<Req>>,
}

impl EngineHost {
    fn open(path: PathBuf) -> Arc<EngineHost> {
        let (tx, rx) = mpsc::channel::<Req>();
        std::thread::spawn(move || {
            let mut e = Engine::new();
            e.session = Some(Session::open(&path).expect("open scratch board"));
            e.set_dispatch(Arc::new(ticad_edit::commands::registry()));
            for req in rx {
                match req {
                    Req::Invoke(id, params, reply) => {
                        let _ = reply.send(e.invoke(&id, params));
                    }
                    Req::Begin(reply) => {
                        let _ = reply.send(e.session.as_mut().unwrap().begin_scope());
                    }
                    Req::End(title, reply) => {
                        e.session.as_mut().unwrap().end_scope(&title);
                        let _ = reply.send(());
                    }
                    Req::Abort(mark, reply) => {
                        e.session.as_mut().unwrap().abort_scope(mark);
                        let _ = reply.send(());
                    }
                    Req::Undo(reply) => {
                        let _ = reply.send(e.undo().is_ok());
                    }
                    Req::State(reply) => {
                        let s = e.session.as_ref().unwrap();
                        let _ = reply.send((s.to_kicad_string(), s.history().len()));
                    }
                    Req::Board(reply) => {
                        let _ = reply.send(e.session.as_ref().unwrap().snapshot().board.clone());
                    }
                }
            }
        });
        Arc::new(EngineHost { tx: Mutex::new(tx) })
    }

    fn ask<T>(&self, make: impl FnOnce(mpsc::Sender<T>) -> Req) -> T {
        let (rtx, rrx) = mpsc::channel();
        self.tx.lock().unwrap().send(make(rtx)).unwrap();
        rrx.recv().unwrap()
    }

    /// The board file text and the number of history entries, as the engine sees them now.
    fn state(&self) -> (String, usize) {
        self.ask(Req::State)
    }

    /// Undoes the last history entry (what `edit.undo` does).
    fn undo(&self) -> bool {
        self.ask(Req::Undo)
    }
}

impl Host for EngineHost {
    fn invoke(&self, id: &str, params: Params) -> Reply {
        self.ask(|reply| Req::Invoke(id.to_string(), params, reply))
    }
    fn tl(&self, line: &str) -> Reply {
        Reply::text(line)
    }
    fn board(&self) -> Result<Arc<Board>, String> {
        Ok(self.ask(Req::Board))
    }
    fn begin_commit(&self) -> Result<usize, String> {
        Ok(self.ask(Req::Begin))
    }
    fn end_commit(&self, title: &str) -> Result<(), String> {
        self.ask(|reply| Req::End(title.to_string(), reply));
        Ok(())
    }
    fn abort_commit(&self, mark: usize) -> Result<(), String> {
        self.ask(|reply| Req::Abort(mark, reply));
        Ok(())
    }
}

/// A copy of the pic_programmer corpus board in a scratch directory, removed on drop so no
/// temporary file outlives the test. The corpus itself is never opened for writing.
struct Scratch(PathBuf);

impl Scratch {
    fn copy_of_pic_programmer(tag: &str) -> Scratch {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer");
        let d = std::env::temp_dir().join(format!("ticad_script_tx_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let scratch = Scratch(d);
        for f in std::fs::read_dir(&src).unwrap().flatten() {
            let n = f.file_name();
            let n = n.to_string_lossy();
            if n.starts_with("pic_programmer.kicad_p") || n.ends_with(".kicad_dru") {
                std::fs::copy(f.path(), scratch.0.join(&*n)).unwrap();
            }
        }
        scratch
    }
    fn board_file(&self) -> PathBuf {
        self.0.join("pic_programmer.kicad_pcb")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(scripts: &Scripts, source: &str) -> ticad_script::ScriptResult {
    scripts.run(source).wait()
}

// req: REQ_UI_225
#[test]
fn req_ui_225_script_transaction_is_one_undo_step() {
    let scratch = Scratch::copy_of_pic_programmer("one_step");
    let host = EngineHost::open(scratch.board_file());
    let scripts = Scripts::new(host.clone());
    let (saved_file, steps_before) = host.state();

    let r = run(
        &scripts,
        r#"import ticad
board = ticad.board
moved = 0
with ticad.commit("Move ten footprints and add a zone"):
    for fp in list(board.footprints)[:10]:
        fp.Position = "%d 40" % (20 + moved)
        moved += 1
    board.add("zone", Name="transaction_zone")
if moved != 10:
    raise AssertionError(f"moved {moved}")
print("transaction done")
"#,
    );
    assert!(r.error.is_none(), "{:?}", r.error);
    assert!(r.output.lines().any(|l| l == "transaction done"), "{}", r.output);

    let (changed_file, steps_after) = host.state();
    assert_ne!(changed_file, saved_file, "the block changed the board");
    assert_eq!(steps_after - steps_before, 1, "the block is one history entry");

    assert!(host.undo(), "one undo step is available");
    let (undone_file, steps_undone) = host.state();
    assert_eq!(steps_undone, steps_before, "the undo removed the one entry");
    assert_eq!(undone_file, saved_file, "one undo restores the saved bytes");
}

// req: REQ_UI_225
#[test]
fn script_exception_rolls_back_transaction() {
    let scratch = Scratch::copy_of_pic_programmer("rollback");
    let host = EngineHost::open(scratch.board_file());
    let scripts = Scripts::new(host.clone());
    let (saved_file, steps_before) = host.state();

    let r = run(
        &scripts,
        r#"import ticad
board = ticad.board
with ticad.commit("Move then fail"):
    for fp in list(board.footprints)[:3]:
        fp.Position = "30 60"
    board.add("zone", Name="never_kept")
    raise RuntimeError("stop in the middle")
"#,
    );
    assert!(r.error.as_deref().is_some_and(|e| e.contains("stop in the middle")), "{:?}", r.error);

    let (file, steps) = host.state();
    assert_eq!(steps, steps_before, "a failed block leaves no history entry");
    assert_eq!(file, saved_file, "a failed block leaves the board as it was");
}

// req: REQ_UI_225
#[test]
fn script_nested_transactions_join_the_outer() {
    let scratch = Scratch::copy_of_pic_programmer("nested");
    let host = EngineHost::open(scratch.board_file());
    let scripts = Scripts::new(host.clone());
    let (saved_file, steps_before) = host.state();

    let r = run(
        &scripts,
        r#"import ticad
board = ticad.board
with ticad.commit("Outer"):
    board.footprints[0].Position = "25 25"
    with ticad.commit("Inner"):
        board.footprints[1].Position = "26 26"
    board.add("zone", Name="outer_zone")
"#,
    );
    assert!(r.error.is_none(), "{:?}", r.error);

    let (_, steps_after) = host.state();
    assert_eq!(steps_after - steps_before, 1, "nested blocks make one history entry");
    assert!(host.undo());
    let (undone_file, _) = host.state();
    assert_eq!(undone_file, saved_file, "one undo reverses the outer and the inner block");
}

// req: REQ_UI_225
#[test]
fn script_cancelled_mid_block_leaves_no_partial_commit() {
    let scratch = Scratch::copy_of_pic_programmer("cancel");
    let host = EngineHost::open(scratch.board_file());
    let scripts = Scripts::new(host.clone());
    let (saved_file, steps_before) = host.state();

    // The block applies changes, reports that it has, then waits until it is cancelled. The
    // KeyboardInterrupt reaches the block's exit, which must abort the scope.
    let handle = scripts.run(
        r#"import ticad, time
board = ticad.board
with ticad.commit("Cancelled block"):
    for fp in list(board.footprints)[:3]:
        fp.Position = "30 60"
    board.add("zone", Name="cancel_zone")
    print("applied")
    while True:
        time.sleep(0.01)
"#,
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    while !handle.output().lines().any(|l| l == "applied") {
        assert!(Instant::now() < deadline, "the block never applied its changes");
        std::thread::sleep(Duration::from_millis(5));
    }
    handle.cancel();
    let r = handle.wait();
    assert!(r.cancelled, "the script was cancelled: {:?}", r.error);

    let (file, steps) = host.state();
    assert_eq!(steps, steps_before, "a cancelled block leaves no history entry");
    assert_eq!(file, saved_file, "a cancelled block leaves the board bytes as they were");
}
