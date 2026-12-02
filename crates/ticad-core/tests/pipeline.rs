use std::any::Any;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use ticad_core::jobs::{JobClass, JobCtx, Jobs};
use ticad_core::pipeline::{Pipeline, Stage, StageKey};
use ticad_core::snapshot::{Part, Snapshot};
use ticad_core::{ChangeSet, Op, Session};
use ticad_model::*;

const T: Duration = Duration::from_secs(10);

/// Poll until `f` holds, or fail after `T`.
fn until(what: &str, mut f: impl FnMut() -> bool) {
    let t0 = Instant::now();
    while !f() {
        assert!(t0.elapsed() < T, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Stages block here while the gate is closed.
#[derive(Clone, Default)]
struct Gate(Arc<(Mutex<bool>, Condvar)>);
impl Gate {
    fn wait(&self) {
        let t0 = Instant::now();
        let mut open = self.0.0.lock().unwrap();
        while !*open {
            assert!(t0.elapsed() < T, "gate never opened");
            let (g, _) = self
                .0
                .1
                .wait_timeout(open, Duration::from_millis(10))
                .unwrap();
            open = g;
        }
    }
    fn open(&self) {
        *self.0.0.lock().unwrap() = true;
        self.0.1.notify_all();
    }
}

type RunFn = dyn Fn(&JobCtx, &Snapshot, &ChangeSet, Option<&Part>) -> Part + Send + Sync;

/// A test stage: a key, its dependencies and a closure for `run`.
struct TestStage {
    key: StageKey,
    after: &'static [StageKey],
    class: JobClass,
    run: Box<RunFn>,
}

impl Stage for TestStage {
    fn key(&self) -> StageKey {
        self.key
    }
    fn after(&self) -> &[StageKey] {
        self.after
    }
    fn class(&self) -> JobClass {
        self.class
    }
    fn run(
        &self,
        ctx: &JobCtx,
        snap: &Snapshot,
        dirty: &ChangeSet,
        previous: Option<&Part>,
    ) -> Part {
        (self.run)(ctx, snap, dirty, previous)
    }
}

fn stage(
    key: StageKey,
    after: &'static [StageKey],
    f: impl Fn(&JobCtx, &Snapshot, &ChangeSet, Option<&Part>) -> Part + Send + Sync + 'static,
) -> Arc<dyn Stage> {
    stage_with_class(key, after, JobClass::Pipeline, f)
}

fn stage_with_class(
    key: StageKey,
    after: &'static [StageKey],
    class: JobClass,
    f: impl Fn(&JobCtx, &Snapshot, &ChangeSet, Option<&Part>) -> Part + Send + Sync + 'static,
) -> Arc<dyn Stage> {
    Arc::new(TestStage {
        key,
        after,
        class,
        run: Box::new(f),
    })
}

/// The value a stage published in `snap`, if it is current for the snapshot's revision.
fn value<T: Any + Clone>(snap: &Snapshot, key: &str) -> Option<T> {
    snap.stage(key).and_then(|v| v.downcast_ref::<T>().cloned())
}

/// Removes the temporary board directory when the test ends.
struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A session on a copy of a corpus board, so nothing can write the corpus file.
fn open() -> (Session, TempDir) {
    static N: AtomicUsize = AtomicUsize::new(0);
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer");
    let dir = TempDir(std::env::temp_dir().join(format!(
        "ticad-pipeline-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    )));
    fs::create_dir_all(&dir.0).unwrap();
    for f in ["pic_programmer.kicad_pcb", "pic_programmer.kicad_pro"] {
        fs::copy(src.join(f), dir.0.join(f)).unwrap();
    }
    let s = Session::open(dir.0.join("pic_programmer.kicad_pcb")).unwrap();
    (s, dir)
}

/// A 1 mm track at x (in mm), on the first net of the board.
fn add_track(s: &mut Session, x: f64) {
    let net = s.board.tracks[0].net;
    let t = Track {
        geom: TrackGeom::Segment {
            a: Point::mm(x, 100.0),
            b: Point::mm(x + 1.0, 100.0),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net,
        locked: false,
        uuid: String::new(),
    };
    s.apply(vec![Op::AddTrack(t)]).unwrap();
}

fn pipeline(s: &Session, jobs: &Arc<Jobs>, stages: Vec<Arc<dyn Stage>>) -> Arc<Pipeline> {
    Arc::new(Pipeline::new(jobs.clone(), s.latest(), stages).unwrap())
}

/// Wait until the pipeline has finished every stage for the latest commit.
fn idle(p: &Pipeline) {
    until("pipeline idle", || p.is_current());
}

#[test]
fn pipeline_runs_stages_in_dependency_order() {
    let jobs = Arc::new(Jobs::new(4));
    let (mut s, _dir) = open();
    let log = Arc::new(Mutex::new(Vec::<String>::new()));
    let mk = |key: StageKey, after: &'static [StageKey]| {
        let log = log.clone();
        stage(key, after, move |_ctx, snap, _dirty, _prev| {
            log.lock().unwrap().push(format!("{key}+"));
            std::thread::sleep(Duration::from_millis(5));
            log.lock().unwrap().push(format!("{key}-"));
            Part::Stage(key, Arc::new(snap.rev))
        })
    };
    let p = pipeline(
        &s,
        &jobs,
        vec![mk("A", &[]), mk("B", &["A"]), mk("C", &["B"])],
    );
    s.set_pipeline(p.clone());
    idle(&p);
    log.lock().unwrap().clear();
    add_track(&mut s, 10.0);
    idle(&p);
    assert_eq!(*log.lock().unwrap(), ["A+", "A-", "B+", "B-", "C+", "C-"]);
}

#[test]
fn pipeline_independent_stages_overlap_in_time() {
    let jobs = Arc::new(Jobs::new(4));
    let (mut s, _dir) = open();
    let inside = Arc::new(AtomicUsize::new(0));
    // How many stages have seen the other one running alongside them.
    let overlapped_seen = Arc::new(AtomicUsize::new(0));
    let mk = |key: StageKey| {
        let (inside, seen) = (inside.clone(), overlapped_seen.clone());
        stage(key, &[], move |_ctx, _snap, _dirty, _prev| {
            inside.fetch_add(1, Ordering::SeqCst);
            // Each stage waits (bounded) until both were running at the same time, and then
            // until both have observed it, so neither can finish before the other looks.
            let mut overlapped = false;
            let t0 = Instant::now();
            while t0.elapsed() < T && !(overlapped && seen.load(Ordering::SeqCst) >= 2) {
                if !overlapped && inside.load(Ordering::SeqCst) >= 2 {
                    overlapped = true;
                    seen.fetch_add(1, Ordering::SeqCst);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            inside.fetch_sub(1, Ordering::SeqCst);
            Part::Stage(key, Arc::new(overlapped))
        })
    };
    let p = pipeline(&s, &jobs, vec![mk("X"), mk("Y")]);
    s.set_pipeline(p.clone());
    idle(&p);
    let snap = s.snapshot();
    assert_eq!(value::<bool>(&snap, "X"), Some(true));
    assert_eq!(value::<bool>(&snap, "Y"), Some(true));
}

#[derive(Clone, Default)]
struct Hold(Arc<AtomicBool>);

/// Output of the test stage in the restart test: (revision run for, dirty area, revision of the
/// result handed in as `previous`).
type SOut = (u64, Option<Rect>, Option<u64>);

#[test]
fn pipeline_superseded_stage_restarts_from_union_of_dirty() {
    let jobs = Arc::new(Jobs::new(4));
    let (mut s, _dir) = open();
    let gate = Gate::default();
    let hold = Hold::default();
    let started = Arc::new(AtomicUsize::new(0));
    let (g, h, st) = (gate.clone(), hold.clone(), started.clone());
    let p = pipeline(
        &s,
        &jobs,
        vec![stage("S", &[], move |_ctx, snap, dirty, prev| {
            st.fetch_add(1, Ordering::SeqCst);
            if h.0.load(Ordering::SeqCst) {
                g.wait();
            }
            // Output: the revision this run was for, the dirty area, and the revision of the
            // result it was handed as `previous`.
            let prev_rev = prev.and_then(|p| match p {
                Part::Stage(_, v) => v.downcast_ref::<SOut>().map(|o| o.0),
                _ => None,
            });
            Part::Stage("S", Arc::new((snap.rev, dirty.area, prev_rev)))
        })],
    );
    // The first run covers the whole board (nothing published yet).
    s.set_pipeline(p.clone());
    idle(&p);
    hold.0.store(true, Ordering::SeqCst);
    add_track(&mut s, 10.0);
    until("first run started", || started.load(Ordering::SeqCst) == 2);
    // A newer commit supersedes the running stage while its first run is still blocked.
    add_track(&mut s, 50.0);
    until("second run started", || started.load(Ordering::SeqCst) == 3);
    gate.open();
    idle(&p);
    let snap = s.snapshot();
    assert_eq!(snap.rev, s.rev());
    let (run_rev, area, prev_rev) = value::<SOut>(&snap, "S").expect("S published");
    assert_eq!(run_rev, s.rev());
    assert_eq!(
        prev_rev,
        Some(0),
        "the restarted run must get the last published result (rev 0) as previous"
    );
    let area = area.expect("bounded area");
    assert!(
        area.min.x <= Point::mm(10.0, 0.0).x,
        "union misses the first commit"
    );
    assert!(
        area.max.x >= Point::mm(51.0, 0.0).x,
        "union misses the second commit"
    );
}

#[test]
fn pipeline_result_tagged_with_revision() {
    let jobs = Arc::new(Jobs::new(4));
    let (mut s, _dir) = open();
    let gate = Gate::default();
    let hold = Hold::default();
    let (g, h) = (gate.clone(), hold.clone());
    let p = pipeline(
        &s,
        &jobs,
        vec![stage("S", &[], move |_ctx, snap, _dirty, _prev| {
            if h.0.load(Ordering::SeqCst) {
                g.wait();
            }
            Part::Stage("S", Arc::new(snap.rev))
        })],
    );
    s.set_pipeline(p.clone());
    idle(&p);
    hold.0.store(true, Ordering::SeqCst);
    add_track(&mut s, 10.0);
    // The new revision has no result yet: the old one is not shown as current.
    assert!(s.snapshot().stage("S").is_none());
    gate.open();
    idle(&p);
    let snap = s.snapshot();
    assert_eq!(snap.rev, s.rev());
    assert_eq!(value::<u64>(&snap, "S"), Some(s.rev()));
}

#[test]
fn pipeline_idle_after_last_commit_has_all_parts_current() {
    let jobs = Arc::new(Jobs::new(4));
    let (mut s, _dir) = open();
    let p = pipeline(
        &s,
        &jobs,
        vec![
            stage("A", &[], |_ctx, snap, _dirty, _prev| {
                Part::Stage("A", Arc::new(snap.rev))
            }),
            stage("B", &["A"], |_ctx, snap, _dirty, _prev| {
                let a = value::<u64>(snap, "A");
                Part::Stage("B", Arc::new((snap.rev, a)))
            }),
            stage("C", &[], |_ctx, snap, _dirty, _prev| {
                Part::Stage("C", Arc::new(snap.rev))
            }),
        ],
    );
    s.set_pipeline(p.clone());
    idle(&p);
    // A rapid burst of commits: many runs are superseded, none may leave a stale part current.
    for i in 0..30 {
        add_track(&mut s, 10.0 + i as f64);
    }
    idle(&p);
    let snap = s.snapshot();
    let rev = s.rev();
    assert_eq!(snap.rev, rev);
    assert_eq!(value::<u64>(&snap, "A"), Some(rev));
    assert_eq!(value::<u64>(&snap, "C"), Some(rev));
    assert_eq!(
        value::<(u64, Option<u64>)>(&snap, "B"),
        Some((rev, Some(rev)))
    );
}

#[test]
fn session_index_while_stages_publish_keeps_every_part_current() {
    let jobs = Arc::new(Jobs::new(4));
    let (mut s, _dir) = open();
    // Slow enough that stage results land while the session thread is inside `index()`.
    let p = pipeline(
        &s,
        &jobs,
        vec![stage("S", &[], |_ctx, snap, _dirty, _prev| {
            std::thread::sleep(Duration::from_millis(1));
            Part::Stage("S", Arc::new(snap.rev))
        })],
    );
    s.set_pipeline(p.clone());
    for i in 0..12 {
        add_track(&mut s, 10.0 + i as f64);
        // The session attaches the copper index for the current revision on this thread, while
        // the pipeline workers attach stage results to the same latest snapshot.
        let _ = s.index();
    }
    idle(&p);
    let snap = s.snapshot();
    let rev = s.rev();
    assert_eq!(snap.rev, rev);
    assert!(snap.index().is_some(), "index for the last revision was lost");
    assert_eq!(
        value::<u64>(&snap, "S"),
        Some(rev),
        "pipeline is idle but its stage result was lost"
    );
}

#[test]
fn dropped_pipeline_cancels_its_jobs() {
    let jobs = Arc::new(Jobs::new(4));
    let (mut s, _dir) = open();
    let a_running = Arc::new(AtomicBool::new(false));
    let a_cancelled = Arc::new(AtomicBool::new(false));
    let b_ran = Arc::new(AtomicBool::new(false));
    let (ar, ac, br) = (a_running.clone(), a_cancelled.clone(), b_ran.clone());
    let p = pipeline(
        &s,
        &jobs,
        vec![
            stage("A", &[], move |ctx, snap, _dirty, _prev| {
                ar.store(true, Ordering::SeqCst);
                let t0 = Instant::now();
                while !ctx.cancelled() && t0.elapsed() < T {
                    std::thread::sleep(Duration::from_millis(1));
                }
                if ctx.cancelled() {
                    ac.store(true, Ordering::SeqCst);
                }
                Part::Stage("A", Arc::new(snap.rev))
            }),
            stage("B", &["A"], move |_ctx, snap, _dirty, _prev| {
                br.store(true, Ordering::SeqCst);
                Part::Stage("B", Arc::new(snap.rev))
            }),
        ],
    );
    add_track(&mut s, 10.0);
    s.set_pipeline(p.clone());
    until("stage A running", || a_running.load(Ordering::SeqCst));
    // Drop both the local handle and the Session so Pipeline::drop runs.
    drop(p);
    drop(s);
    until("stage A cancelled", || a_cancelled.load(Ordering::SeqCst));
    until("pipeline jobs gone", || jobs.list().is_empty());
    assert!(
        !b_ran.load(Ordering::SeqCst),
        "stage B must never run after pipeline drop"
    );
}

#[test]
fn stage_class_is_used_for_its_job() {
    let jobs = Arc::new(Jobs::new(2));
    let (mut s, _dir) = open();
    let running = Arc::new(AtomicBool::new(false));
    let gate = Gate::default();
    let (r, g) = (running.clone(), gate.clone());
    let p = pipeline(
        &s,
        &jobs,
        vec![stage_with_class(
            "BG",
            &[],
            JobClass::Background,
            move |_ctx, snap, _dirty, _prev| {
                r.store(true, Ordering::SeqCst);
                g.wait();
                Part::Stage("BG", Arc::new(snap.rev))
            },
        )],
    );
    s.set_pipeline(p.clone());
    // set_pipeline triggers on_commit, which already queues the BG job.
    until("bg stage running", || running.load(Ordering::SeqCst));
    let list = jobs.list();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].class, JobClass::Background);
    assert_eq!(list[0].title, "BG");
    gate.open();
    until("pipeline idle", || p.is_current());
    until("pipeline jobs gone", || jobs.list().is_empty());
}

#[test]
fn pipeline_stage_preempts_background_stage_on_shared_single_worker_pool() {
    let jobs = Arc::new(Jobs::new(1));
    let (mut s_a, _dir_a) = open();
    let (mut s_b, _dir_b) = open();

    let a_running = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let (ar, st) = (a_running.clone(), stop.clone());
    let p_a = pipeline(
        &s_a,
        &jobs,
        vec![stage_with_class(
            "BG",
            &[],
            JobClass::Background,
            move |ctx, snap, _dirty, _prev| {
                ar.store(true, Ordering::Release);
                let t0 = Instant::now();
                while !st.load(Ordering::Acquire) && t0.elapsed() < T {
                    ctx.scope(|s| {
                        s.spawn(|| std::thread::sleep(Duration::from_millis(1)));
                    });
                }
                Part::Stage("BG", Arc::new(snap.rev))
            },
        )],
    );
    s_a.set_pipeline(p_a.clone());
    add_track(&mut s_a, 10.0);
    until("background stage running", || a_running.load(Ordering::Acquire));

    let p_b = pipeline(
        &s_b,
        &jobs,
        vec![
            stage("B1", &[], |_ctx, snap, _dirty, _prev| {
                Part::Stage("B1", Arc::new(snap.rev))
            }),
            stage("B2", &["B1"], |_ctx, snap, _dirty, _prev| {
                Part::Stage("B2", Arc::new(snap.rev))
            }),
        ],
    );
    s_b.set_pipeline(p_b.clone());
    add_track(&mut s_b, 20.0);

    let t0 = Instant::now();
    assert!(
        p_b.wait_stage("B2", Duration::from_secs(2)),
        "Pipeline-class stage did not publish while Background stage was running"
    );
    assert!(t0.elapsed() < Duration::from_secs(2));
    assert!(!p_a.is_current(), "Background stage should still be running");

    stop.store(true, Ordering::Release);
    until("pipeline A idle", || p_a.is_current());
    until("all jobs gone", || jobs.list().is_empty());
}
