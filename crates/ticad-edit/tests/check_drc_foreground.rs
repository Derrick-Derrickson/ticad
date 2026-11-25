//! `check.drc` through the engine handle (T1.135): the check runs as a foreground job, the commit
//! thread keeps committing while it runs, and the reply names the revision it checked when the
//! board moved on. The board is a small temporary file, never a corpus board, and its directory
//! is removed by a drop guard.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use ticad_edit::commands::check;
use ticad_engine::command::{Dispatch, Params};
use ticad_engine::handle::EngineHandle;
use ticad_engine::{Engine, Reply};

const PCB: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "N1")
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-1") (at 10 10)
    (property "Reference" "R1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net 1 "N1") (uuid "pad-1"))
    (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (uuid "pad-2"))))
"#;

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// The real `check.drc`, plus `commit` (one new revision) and `gate` (waits until released).
struct Commands {
    inner: ticad_edit::Registry,
    gate: Mutex<Receiver<()>>,
}

impl Dispatch for Commands {
    fn dispatch(&self, engine: &mut Engine, id: &str, params: Params) -> Reply {
        match id {
            "commit" => {
                let board = engine.board().unwrap().clone();
                let s = engine.s_mut().unwrap();
                s.replace_board(board);
                Reply::text(format!("rev {}", s.rev()))
            }
            "nested" => {
                // Two nested checks: each must return its real report, not a deferral.
                let a = engine.invoke("check.drc", Params::new().text("region", "0,0,100,100"));
                let b = engine.invoke("check.drc", Params::new().text("region", "0,0,100,100"));
                Reply::text(format!("outer own reply\n{}\n{}", a.text, b.text))
            }
            "gate" => {
                let _ = self.gate.lock().unwrap().recv_timeout(Duration::from_secs(30));
                Reply::text("open")
            }
            _ => self.inner.dispatch(engine, id, params),
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn handle(name: &str) -> (EngineHandle, std::sync::mpsc::Sender<()>, TempDir) {
    let dir = TempDir(std::env::temp_dir().join(format!("ticad-check-drc-fg-{name}-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("t.kicad_pcb");
    std::fs::write(&path, PCB).unwrap();
    let mut inner = ticad_edit::Registry::new();
    check::register(&mut inner).unwrap();
    let (open, gate) = channel();
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(Commands { inner, gate: Mutex::new(gate) }));
    e.open(Path::new(&path)).unwrap();
    (EngineHandle::spawn(e), open, dir)
}

/// A check of a region always runs as a job (the stage's published result covers the whole board).
fn drc() -> Params {
    Params::new().text("region", "0,0,100,100")
}

#[test]
fn check_drc_command_says_which_revision_it_checked_when_the_board_moved_on() {
    let (h, release, _dir) = handle("moved");
    let before = h.latest().unwrap().rev;
    // Queue the gate, the check and a commit before the commit thread gets to the check, so the
    // commit is ahead of the check's reply.
    let gate = h.invoke("gate", Params::new());
    let check = h.invoke("check.drc", drc());
    let commit = h.invoke("commit", Params::new());
    release.send(()).unwrap();
    assert!(!gate.recv_timeout(Duration::from_secs(30)).unwrap().is_error);
    let committed = commit.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(!committed.is_error, "{}", committed.text);
    let after = h.latest().unwrap().rev;
    assert!(after != before, "the commit made no revision");
    let r = check.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.contains(&format!("(for revision {before}; the board is at revision {after} now)")), "{}", r.text);
}

#[test]
fn check_drc_command_on_the_current_board_does_not_name_a_revision() {
    let (h, _release, _dir) = handle("current");
    let r = h.invoke_wait("check.drc", drc());
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.starts_with("DRC "), "{}", r.text);
    assert!(!r.text.contains("for revision"), "{}", r.text);
}

#[test]
fn nested_check_drc_returns_its_report_and_the_outer_reply_stays_its_own() {
    let (h, _release, _dir) = handle("nested");
    let r = h.invoke_wait("nested", Params::new());
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.starts_with("outer own reply\n"), "{}", r.text);
    assert_eq!(r.text.matches("DRC ").count(), 2, "{}", r.text);
    // The top-level check still defers and answers afterwards.
    let r = h.invoke_wait("check.drc", drc());
    assert!(r.text.starts_with("DRC "), "{}", r.text);
}
