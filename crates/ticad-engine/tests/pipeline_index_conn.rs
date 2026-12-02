//! The index and connectivity stages on the pipeline (ARCH_CORE_003, ARCH_GEOM_002, ARCH_CONN_001):
//! after each commit their parts equal full rebuilds, a query sees the commit it follows, and a
//! burst of commits supersedes intermediate connectivity runs.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use ticad_conn::Connectivity;
use ticad_core::jobs::{JobClass, JobCtx, Jobs};
use ticad_core::pipeline::{Pipeline, Stage, StageKey};
use ticad_core::snapshot::{Part, Snapshot};
use ticad_core::{ChangeSet, Op, Session};
use ticad_engine::pipeline::conn::{self, ConnStage};
use ticad_engine::pipeline::index::{self, IndexStage};
use ticad_engine::pipeline::stages;
use ticad_engine::Engine;
use ticad_geom::ItemIndex;
use ticad_model::*;

const T: Duration = Duration::from_secs(20);

/// Removes its directory when dropped, so the copy of the board does not outlive the test.
struct TmpDir(PathBuf);

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The corpus root: `TICAD_CORPUS` when set (a worktree may not have the corpus checked out).
fn corpus_root() -> PathBuf {
    std::env::var_os("TICAD_CORPUS")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus"))
}

/// A copy of the board `stem` of corpus directory `name` in a fresh temp directory; returns the
/// directory guard and the path of the copied `.kicad_pcb`. Nothing can write the corpus board.
fn copy_board(name: &str, stem: &str, tag: &str) -> (TmpDir, PathBuf) {
    let src = corpus_root().join("boards").join(name);
    let dir = TmpDir(std::env::temp_dir().join(format!("ticad-pipe-idx-{tag}-{}", std::process::id())));
    fs::create_dir_all(&dir.0).unwrap();
    let pcb = format!("{stem}.kicad_pcb");
    fs::copy(src.join(&pcb), dir.0.join(&pcb)).unwrap();
    let pro = src.join(format!("{stem}.kicad_pro"));
    if pro.exists() {
        fs::copy(&pro, dir.0.join(format!("{stem}.kicad_pro"))).unwrap();
    }
    let path = dir.0.join(pcb);
    (dir, path)
}

/// Poll until `f` holds, or fail after `T`.
fn until(what: &str, mut f: impl FnMut() -> bool) {
    let t0 = Instant::now();
    while !f() {
        assert!(t0.elapsed() < T, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// The index and connectivity stages of `s`'s newest snapshot (both must be attached).
fn parts(s: &Session) -> (Arc<ItemIndex>, Arc<Connectivity>) {
    let snap = s.snapshot();
    let idx = snap
        .stage(index::KEY)
        .and_then(|v| v.clone().downcast::<ItemIndex>().ok())
        .expect("index attached");
    let conn = snap
        .stage(conn::KEY)
        .and_then(|v| v.clone().downcast::<Connectivity>().ok())
        .expect("connectivity attached");
    (idx, conn)
}

/// Equal item index: same ids, boxes, layers and kinds.
fn assert_index_eq(a: &ItemIndex, b: &ItemIndex, what: &str) {
    assert_eq!(a.len(), b.len(), "{what}: item counts differ");
    for id in 0..b.len() as u32 {
        assert_eq!(
            (a.bbox(id), a.layers(id), a.kind(id)),
            (b.bbox(id), b.layers(id), b.kind(id)),
            "{what}: item {id} differs"
        );
    }
}

/// A stage that counts how often the wrapped stage runs.
struct Counted {
    inner: Arc<dyn Stage>,
    runs: Arc<AtomicUsize>,
}

impl Stage for Counted {
    fn key(&self) -> StageKey {
        self.inner.key()
    }
    fn after(&self) -> &[StageKey] {
        self.inner.after()
    }
    fn run(&self, ctx: &JobCtx, snap: &Snapshot, dirty: &ChangeSet, previous: Option<&Part>) -> Part {
        self.runs.fetch_add(1, Ordering::SeqCst);
        self.inner.run(ctx, snap, dirty, previous)
    }
}

/// Move footprint `reference` to `(x, y)` mm, as one commit.
fn place(s: &mut Session, reference: &str, x: f64, y: f64) {
    s.apply(vec![Op::PlaceFootprint { reference: reference.to_owned(), pos: Point::mm(x, y), angle: 0.0 }]).unwrap();
}

/// The corpus boards the commit sequence runs on, as (directory, board file stem): a small board,
/// a board with many graphics and one with many tracks, so that the index and connectivity paths
/// see different shapes.
const BOARDS: &[(&str, &str)] = &[("pic_programmer", "pic_programmer"), ("ecc83", "ecc83-pp"), ("stickhub", "StickHub")];

/// Assert that the index and connectivity parts of `s`'s newest snapshot equal full rebuilds.
fn check_current(s: &Session, p: &Pipeline, what: &str) {
    until("pipeline idle", || p.is_current());
    let (idx, conn) = parts(s);
    let board = s.snapshot().board.clone();
    let full = ItemIndex::build(&board);
    assert_index_eq(&idx, &full, what);
    assert_eq!(conn.ratsnest, ticad_conn::ratsnest(&board), "{what}: ratsnest differs from a full rebuild");
    assert_eq!(conn.dangling, ticad_conn::compute(&board, full.copper()).dangling, "{what}: dangling differs");
}

/// The name of a net that has tracks on `b` and is not `not`.
fn other_net(b: &Board, not: NetId) -> String {
    let n = b.tracks.iter().map(|t| t.net).find(|&n| n != not && !b.net_name(n).is_empty()).expect("two nets with tracks");
    b.net_name(n).to_owned()
}

/// Commit `ops` as one step and check the derived parts against full rebuilds.
fn step(s: &mut Session, p: &Pipeline, what: &str, ops: Vec<Op>) {
    s.apply(ops).unwrap();
    check_current(s, p, what);
}

/// Every commit kind (move, add, net change, graphic edit, delete) and the undo and redo of each
/// leaves the parts equal to full rebuilds of the board.
/// Run the commit sequence on board file `name` (without extension) of corpus directory `dir`.
fn each_commit_equals_full_rebuild(dir: &str, name: &str) {
    let (_dir, path) = copy_board(dir, name, name);
    let mut s = Session::open(&path).unwrap();
    let p = Arc::new(Pipeline::new(Arc::new(Jobs::new(4)), s.latest(), stages()).unwrap());
    s.set_pipeline(p.clone());
    check_current(&s, &p, &format!("{name}: initial board"));
    let reference = s.board.footprints[0].reference.clone();
    let n_tracks = s.board.tracks.len();
    assert!(n_tracks >= 2, "{name}: the board needs two tracks");
    let first = s.board.tracks[0].clone();
    let last = s.board.tracks[n_tracks - 1].clone();

    // A footprint move (items move).
    place(&mut s, &reference, 100.0, 80.0);
    check_current(&s, &p, &format!("{name}: move"));
    // A new track (items are added).
    let t = Track {
        geom: TrackGeom::Segment { a: Point::mm(50.0, 50.0), b: Point::mm(52.0, 50.0) },
        width: 250_000,
        layer: LayerId::F_CU,
        net: first.net,
        locked: false,
        uuid: String::new(),
    };
    step(&mut s, &p, &format!("{name}: add track"), vec![Op::AddTrack(t)]);
    // A net change (the track keeps its place, its copper changes net).
    let other = other_net(&s.board, first.net);
    step(&mut s, &p, &format!("{name}: net change"), vec![Op::SetNet { uuid: first.uuid.clone(), net: other }]);
    // A graphic edit (a non-copper item).
    if let Some(g) = s.board.graphics.iter().next().cloned() {
        let edited = Graphic { width: g.width + 100_000, ..g };
        step(&mut s, &p, &format!("{name}: graphic edit"), vec![Op::Replace(Item::Graphic(edited))]);
    }
    // A delete: the items after the removed track are renumbered.
    step(&mut s, &p, &format!("{name}: delete"), vec![Op::RemoveTrack { uuid: last.uuid.clone() }]);

    // Undo every commit, then redo every commit; each intermediate board is checked.
    let mut undone = 0;
    while s.undo() {
        undone += 1;
        check_current(&s, &p, &format!("{name}: undo {undone}"));
    }
    assert!(undone >= 4, "{name}: expected the commits to be undone one by one");
    let mut redone = 0;
    while s.redo() {
        redone += 1;
        check_current(&s, &p, &format!("{name}: redo {redone}"));
    }
    assert_eq!(redone, undone, "{name}: redo does not restore every undone commit");
}

#[test]
fn pipeline_index_and_conn_current_after_each_commit_on_corpus() {
    for (dir, name) in BOARDS {
        each_commit_equals_full_rebuild(dir, name);
    }
}

#[test]
fn query_after_commit_sees_that_commit() {
    let (_dir, path) = copy_board("pic_programmer", "pic_programmer", "query");
    let mut e = Engine::new();
    e.open(&path).unwrap();
    let before = e.unrouted(0).unwrap();
    // Move U3 far away: more airwire (the same case as the placement score test).
    e.place("U3", Some(140.0), Some(60.0), None).unwrap();
    let after = e.unrouted(0).unwrap();
    let board = e.board().unwrap();
    let n = ticad_conn::ratsnest(board).len();
    let header = |t: &str| t.lines().next().unwrap().to_owned();
    assert_eq!(header(&after), format!("{n} unrouted connections"), "query did not see the commit");
    assert_ne!(header(&before), header(&after), "the move changed nothing in the test board");
}

#[test]
fn drag_burst_supersedes_intermediate_connectivity() {
    let (_dir, path) = copy_board("pic_programmer", "pic_programmer", "burst");
    let mut s = Session::open(&path).unwrap();
    let jobs = Arc::new(Jobs::new(4));
    let runs = Arc::new(AtomicUsize::new(0));
    let conn_stage: Arc<dyn Stage> = Arc::new(Counted { inner: Arc::new(ConnStage), runs: runs.clone() });
    let p = Arc::new(Pipeline::new(jobs, s.latest(), vec![Arc::new(IndexStage), conn_stage]).unwrap());
    s.set_pipeline(p.clone());
    until("initial pipeline idle", || p.is_current());
    runs.store(0, Ordering::SeqCst);
    let reference = s.board.footprints[0].reference.clone();
    // A drag: 100 moves of one footprint, committed back to back.
    for i in 0..100 {
        place(&mut s, &reference, 60.0 + i as f64 * 0.1, 60.0);
    }
    until("pipeline idle after the burst", || p.is_current());
    let ran = runs.load(Ordering::SeqCst);
    // A run for a commit that is superseded before it finishes is cancelled, so the burst leaves
    // one or two runs. The bound allows a few more when the machine is busy.
    assert!(ran <= 10, "{ran} connectivity runs for 100 commits: intermediate runs were not superseded");
    let (_, conn) = parts(&s);
    assert_eq!(conn.ratsnest, ticad_conn::ratsnest(&s.snapshot().board), "final connectivity is not current");
}

#[test]
fn conn_publishes_promptly_while_drc_class_jobs_queued() {
    let jobs = ticad_engine::shared_jobs();
    let workers = jobs.threads().max(1);
    let stop = Arc::new(AtomicBool::new(false));
    let active = Arc::new(AtomicUsize::new(0));
    let mut bg = Vec::new();
    for k in 0..(workers * 2) {
        let (stop, active) = (stop.clone(), active.clone());
        bg.push(jobs.spawn(JobClass::Background, format!("heavy-drc-{k}"), move |ctx| {
            active.fetch_add(1, Ordering::Release);
            let t0 = Instant::now();
            while !stop.load(Ordering::Acquire) && t0.elapsed() < T {
                ctx.scope(|s| {
                    for _ in 0..workers {
                        s.spawn(|| std::thread::sleep(Duration::from_millis(2)));
                    }
                });
            }
        }));
    }
    until("background jobs active", || active.load(Ordering::Acquire) >= 1);

    let (_dir, path) = copy_board("pic_programmer", "pic_programmer", "prio");
    let mut e = Engine::new();
    e.open(&path).unwrap();
    let t_conn = Instant::now();
    let conn = e.connectivity().unwrap();
    assert!(
        t_conn.elapsed() < Duration::from_secs(10),
        "connectivity took {:?} behind Background DRC-class jobs",
        t_conn.elapsed()
    );
    assert_eq!(conn.ratsnest, ticad_conn::ratsnest(e.board().unwrap()));

    stop.store(true, Ordering::Release);
    for h in bg {
        h.recv_timeout(T).expect("background job timed out").unwrap();
    }
}
