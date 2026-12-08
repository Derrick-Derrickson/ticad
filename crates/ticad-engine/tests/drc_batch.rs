//! Batch DRC job tests: progress, cancellation, revision stamping, and first-or-all reporting
//! (T2.496, REQ_RUL_149, REQ_RUL_152).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use ticad_core::jobs::{JobClass, Jobs};
use ticad_core::ops::Op;
use ticad_drc::batch::parse_report_mode;
use ticad_engine::command::{Dispatch, Params};
use ticad_engine::handle::EngineHandle;
use ticad_engine::{Engine, Reply};
use ticad_geom::par::TaskCtx;
use ticad_model::Value;

/// Board with:
/// - Track t-1 on net N1, placed so it shorts with pad-2 (N2) and pad-3 (N2) -> two
///   `shorting_items` violations on t-1, and also violates `copper_edge_clearance` with Edge.Cuts.
const MULTI_VIOLATION_PCB: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "N1")
  (net 2 "N2")
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-1") (at 10 10)
    (property "Reference" "R1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "N1") (uuid "pad-1"))
    (pad "2" smd rect (at 3 0) (size 1 1) (layers "F.Cu") (net 2 "N2") (uuid "pad-2"))
    (pad "3" smd rect (at 6 0) (size 1 1) (layers "F.Cu") (net 2 "N2") (uuid "pad-3")))
  (segment (start 0.1 10) (end 16 10) (width 0.1) (layer "F.Cu") (net 1) (uuid "t-1"))
  (gr_rect (start 0 0) (end 30 20) (stroke (width 0.1)) (layer "Edge.Cuts") (uuid "edge-1")))
"#;

/// Clean board with a single valid track, used for revision-stamping tests.
const CLEAN_PCB: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "N1")
  (footprint "Lib:R" (layer "F.Cu") (uuid "fp-1") (at 10 10)
    (property "Reference" "R1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net 1 "N1") (uuid "pad-1"))
    (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (net 1 "N1") (uuid "pad-2")))
  (gr_rect (start 0 0) (end 30 20) (stroke (width 0.1)) (layer "Edge.Cuts") (uuid "edge-1")))
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad-drc-batch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

struct Commands {
    gate: Mutex<Receiver<()>>,
}

impl Dispatch for Commands {
    fn dispatch(&self, engine: &mut Engine, id: &str, params: Params) -> Reply {
        match id {
            "check.drc" => {
                let limit = params.int("limit").unwrap_or(30).max(0) as usize;
                let report = match parse_report_mode(params.str("report").unwrap_or("all")) {
                    Some(m) => m,
                    None => return Reply::error("report: expected first or all"),
                };
                engine.drc_reply_with(None, limit, report)
            }
            "disable_online_track_width" => {
                let mut cfg = ticad_drc::DrcConfig::from_board(engine.board().unwrap());
                cfg.set_enabled("track_width", ticad_drc::DrcMode::Online, false);
                engine
                    .apply(vec![Op::SetSetting {
                        path: "drc.config".into(),
                        value: Value::Str(cfg.to_json()),
                    }])
                    .unwrap();
                Reply::text("ok")
            }
            "commit" => {
                let board = engine.board().unwrap().clone();
                let s = engine.s_mut().unwrap();
                s.replace_board(board);
                Reply::text(format!("rev {}", s.rev()))
            }
            "last_drc_result" => Reply::text(format!("{:?}", engine.last_drc_result())),
            "gate" => {
                let _ = self.gate.lock().unwrap().recv_timeout(Duration::from_secs(30));
                Reply::text("open")
            }
            other => Reply::error(format!("unknown command: {other}")),
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn spawn_handle(name: &str, pcb: &str) -> (EngineHandle, std::sync::mpsc::Sender<()>, TempDir) {
    let dir = TempDir::new(name);
    let path = dir.0.join("t.kicad_pcb");
    std::fs::write(&path, pcb).unwrap();
    let (open, gate) = channel();
    let mut e = Engine::new();
    e.set_dispatch(Arc::new(Commands { gate: Mutex::new(gate) }));
    e.open(Path::new(&path)).unwrap();
    (EngineHandle::spawn(e), open, dir)
}

/// `TaskCtx` wrapper that delegates to `JobTasks` and, once `armed`, pauses after the first
/// task batch until `release` is set, so tests can deterministically observe mid-job progress and
/// cancel.
struct PausingTaskCtx<T> {
    inner: T,
    armed: Arc<AtomicBool>,
    paused_once: AtomicBool,
    in_pause: Arc<(Mutex<bool>, Condvar)>,
    release: Arc<(Mutex<bool>, Condvar)>,
}

impl<T: TaskCtx> TaskCtx for PausingTaskCtx<T> {
    fn cancelled(&self) -> bool {
        self.inner.cancelled()
    }

    fn yield_point(&self) {
        self.inner.yield_point();
    }

    fn scheduled(&self) -> bool {
        self.inner.scheduled()
    }

    fn run_tasks(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        self.inner.run_tasks(n, f);
        if n > 0
            && self.armed.load(Ordering::SeqCst)
            && !self.paused_once.swap(true, Ordering::SeqCst)
        {
            {
                let (m, cv) = &*self.in_pause;
                *m.lock().unwrap() = true;
                cv.notify_all();
            }
            let (m, cv) = &*self.release;
            let mut go = m.lock().unwrap();
            while !*go && !self.inner.cancelled() {
                go = cv.wait_timeout(go, Duration::from_millis(5)).unwrap().0;
            }
        }
    }
}

// req: REQ_RUL_149
#[test]
fn req_rul_149_batch_drc_reports_progress_and_can_be_cancelled() {
    let dir = TempDir::new("progress-cancel");
    let path = dir.0.join("t.kicad_pcb");
    std::fs::write(&path, MULTI_VIOLATION_PCB).unwrap();

    let armed = Arc::new(AtomicBool::new(false));
    let in_pause = Arc::new((Mutex::new(false), Condvar::new()));
    let release = Arc::new((Mutex::new(false), Condvar::new()));

    let (_open, gate) = channel();
    let mut e = Engine::new();
    e.set_jobs(Arc::new(Jobs::new(2)));
    e.set_dispatch(Arc::new(Commands { gate: Mutex::new(gate) }));
    e.open(Path::new(&path)).unwrap();
    {
        let armed = armed.clone();
        let in_pause = in_pause.clone();
        let release = release.clone();
        e.set_drc_task_wrap(move |inner| {
            Box::new(PausingTaskCtx {
                inner,
                armed: armed.clone(),
                paused_once: AtomicBool::new(false),
                in_pause: in_pause.clone(),
                release: release.clone(),
            })
        });
    }
    let h = EngineHandle::spawn(e);

    // Ensure `check.drc` takes the foreground job path rather than reusing the online stage.
    let cfg = h.invoke_wait("disable_online_track_width", Params::new());
    assert!(!cfg.is_error, "{}", cfg.text);

    // Run a first DRC to completion so previous results are cached on the engine.
    let first_reply = h.invoke_wait("check.drc", Params::new());
    assert!(!first_reply.is_error, "{}", first_reply.text);
    let prev = h.invoke_wait("last_drc_result", Params::new());
    assert!(!prev.is_error && prev.text.starts_with("Some("), "{}", prev.text);

    // Arm the task gate and start a second `check.drc` through EngineHandle.
    armed.store(true, Ordering::SeqCst);
    let check = h.invoke("check.drc", Params::new());

    // Wait until the first task batch has completed and the job is paused mid-run.
    let deadline = Instant::now() + Duration::from_secs(10);
    {
        let (m, cv) = &*in_pause;
        let mut paused = m.lock().unwrap();
        while !*paused {
            let rem = deadline.saturating_duration_since(Instant::now());
            assert!(!rem.is_zero(), "timed out waiting for check.drc to pause after first task");
            paused = cv.wait_timeout(paused, rem).unwrap().0;
        }
    }

    let live = h.jobs().list();
    let job = live.iter().find(|j| j.key == "check.drc").expect("foreground check.drc job listed");
    assert_eq!(job.class, JobClass::Foreground);
    let (done, total) = job.progress.expect("progress reported by tasks done");
    assert!(done > 0 && total >= done, "unexpected progress ({done}, {total})");

    // Cancel the job through the jobs API and release the pause; reply must report cancellation.
    assert!(h.jobs().cancel("check.drc"));
    {
        let (m, cv) = &*release;
        *m.lock().unwrap() = true;
        cv.notify_all();
    }
    let reply = check.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(reply.is_error, "cancelled check.drc must return error reply: {}", reply.text);
    assert!(
        reply.text.contains("cancelled"),
        "cancelled check.drc reply must mention cancellation: {}",
        reply.text
    );

    // Previous cached DRC results on the engine must still match the earlier run.
    let after = h.invoke_wait("last_drc_result", Params::new());
    assert_eq!(after.text, prev.text);
}

// req: REQ_RUL_152
#[test]
fn req_rul_152_first_violation_only_or_every_violation_per_object() {
    let (h, _release, _dir) = spawn_handle("first-or-all", MULTI_VIOLATION_PCB);

    // Default (`all`) and explicit `report=all` must return identical violation lines, listing
    // both shorting_items violations on track t-1 as well as its copper_edge_clearance violation.
    let default_rep = h.invoke_wait("check.drc", Params::new());
    let all_rep = h.invoke_wait("check.drc", Params::new().text("report", "all"));
    assert!(!default_rep.is_error, "{}", default_rep.text);
    assert!(!all_rep.is_error, "{}", all_rep.text);

    let body = |s: &str| -> String { s.lines().skip(1).collect::<Vec<_>>().join("\n") };
    assert_eq!(body(&default_rep.text), body(&all_rep.text));
    assert_eq!(all_rep.text.matches("shorting_items @").count(), 2, "expected 2 shorting_items violations in all mode:\n{}", all_rep.text);
    assert_eq!(all_rep.text.matches("copper_edge_clearance @").count(), 1, "expected 1 copper_edge_clearance violation in all mode:\n{}", all_rep.text);

    // `report=first` keeps only the first violation of each check per object: 1 shorting_items + 1 copper_edge_clearance.
    let first_rep = h.invoke_wait("check.drc", Params::new().text("report", "first"));
    assert!(!first_rep.is_error, "{}", first_rep.text);
    assert_eq!(first_rep.text.matches("shorting_items @").count(), 1, "expected 1 shorting_items violation in first mode:\n{}", first_rep.text);
    assert_eq!(first_rep.text.matches("copper_edge_clearance @").count(), 1, "expected 1 copper_edge_clearance violation in first mode:\n{}", first_rep.text);

    // Invalid `report` option returns an error.
    let bad_rep = h.invoke_wait("check.drc", Params::new().text("report", "bogus"));
    assert!(bad_rep.is_error);
}

#[test]
fn result_is_for_the_revision_the_run_started_on() {
    let (h, release, _dir) = spawn_handle("rev-stamp", CLEAN_PCB);
    // Force foreground job execution even for whole-board check by diverging online vs batch enables.
    let cfg = h.invoke_wait("disable_online_track_width", Params::new());
    assert!(!cfg.is_error, "{}", cfg.text);

    let started_rev = h.latest().unwrap().rev;
    let gate = h.invoke("gate", Params::new());
    let check = h.invoke("check.drc", Params::new());
    let commit = h.invoke("commit", Params::new());
    release.send(()).unwrap();

    assert!(!gate.recv_timeout(Duration::from_secs(30)).unwrap().is_error);
    let committed = commit.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(!committed.is_error, "{}", committed.text);
    let after_rev = h.latest().unwrap().rev;
    assert_ne!(after_rev, started_rev);

    let r = check.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(!r.is_error, "{}", r.text);
    assert!(
        r.text.contains(&format!("(for revision {started_rev}; the board is at revision {after_rev} now)")),
        "{}",
        r.text
    );
}
