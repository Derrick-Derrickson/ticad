//! T2.575: Batch DRC performance on 100,000 objects (REQ_RUL_151).

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use ticad_agent::quiet::{self, QuietSpec};
use ticad_agent::refboard::{write, RefSpec};
use ticad_agent::scale;
use ticad_core::jobs::{JobClass, Jobs};
use ticad_drc::check::{Ctx, Registry};
use ticad_drc::{waiver, DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::Board;

/// Removes a temporary directory tree when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!(
            "ticad-drc-perf-{name}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 100,000-object clearance-plausible reference board:
/// 10,000 footprints + 20,000 pads + 3,333 vias + 66,667 tracks = 100,000 objects.
fn refboard_100k_spec() -> RefSpec {
    RefSpec {
        components: 10_000,
        tracks: 66_667,
        seed: 1,
        ..RefSpec::default()
    }
}

fn write_and_load_100k(name: &str) -> (TempDir, PathBuf, Board) {
    let dir = TempDir::new(name);
    let path = dir.0.join("refboard_100k.kicad_pcb");
    write(&refboard_100k_spec(), &path).expect("write 100k refboard");
    let (board, _) = ticad_model::load(&path).expect("load 100k refboard");
    let obj_count = board.footprints.len()
        + board.footprints.iter().map(|f| f.pads.len()).sum::<usize>()
        + board.vias.len()
        + board.tracks.len();
    assert_eq!(obj_count, 100_000);
    (dir, path, board)
}

fn machine_quiet() -> bool {
    let spec = QuietSpec {
        cpu_busy_max: 0.20,
        run_queue_max: 6,
        settle: Duration::from_secs(2),
        timeout: Duration::from_secs(10),
        interval: Duration::from_millis(500),
        ..QuietSpec::default()
    };
    quiet::wait(&spec).is_quiet()
}

fn run_scheduled(board: &Arc<Board>, idx: &Arc<CopperIndex>, threads: usize) -> Vec<Violation> {
    let jobs = Jobs::new(threads);
    let (b, i) = (board.clone(), idx.clone());
    let handle = jobs.spawn(JobClass::Foreground, "perf-batch-drc", move |ctx| {
        ticad_drc::run_in(&b, &i, &DrcOptions::default(), &ctx.tasks()).expect("not cancelled")
    });
    handle.recv().unwrap().unwrap()
}

// req: REQ_RUL_151
#[test]
fn req_rul_151_batch_drc_of_100000_objects_within_10_seconds() {
    let (_dir, path, _board) = write_and_load_100k("measure");
    let in_ci = std::env::var_os("CI").is_some() || cfg!(debug_assertions);

    if in_ci {
        let report = scale::measure(&path, &[4], false).expect("scale::measure untimed");
        assert!(!report.timed);
        let drc_rows: Vec<_> = report.rows.iter().filter(|r| r.op == "drc").collect();
        assert!(!drc_rows.is_empty());
        for r in &drc_rows {
            assert!(
                r.identical,
                "drc at {} threads differs from 1 thread",
                r.threads
            );
        }
        let drc_par = drc_rows
            .iter()
            .find(|r| r.threads == 4)
            .expect("4-thread drc row");
        let relaxed_bound = if cfg!(debug_assertions) { 120.0 } else { 30.0 };
        eprintln!(
            "REQ_RUL_151 CI relaxed check: batch DRC on 100,000 objects ({} threads): {:.3}s (bound {:.1}s)",
            drc_par.threads, drc_par.secs, relaxed_bound
        );
        assert!(
            drc_par.secs <= relaxed_bound,
            "CI relaxed bound exceeded: {:.3}s > {:.1}s",
            drc_par.secs,
            relaxed_bound
        );
        return;
    }

    if !machine_quiet() {
        eprintln!("not measured: machine busy");
        return;
    }

    let report = scale::measure(&path, &[4], true).expect("scale::measure timed");
    assert!(report.timed);
    let drc_rows: Vec<_> = report.rows.iter().filter(|r| r.op == "drc").collect();
    assert!(!drc_rows.is_empty());
    for r in &drc_rows {
        assert!(
            r.identical,
            "drc at {} threads differs from 1 thread",
            r.threads
        );
    }
    let drc_1 = drc_rows
        .iter()
        .find(|r| r.threads == 1)
        .expect("1-thread drc row");
    let drc_par = drc_rows
        .iter()
        .find(|r| r.threads == 4)
        .expect("4-thread drc row");
    eprintln!(
        "REQ_RUL_151 batch DRC on 100,000 objects ({} threads): {:.3}s (1 thread: {:.3}s, speedup: {:.2}x)",
        drc_par.threads, drc_par.secs, drc_1.secs, drc_par.speedup
    );
    assert!(
        drc_par.secs <= 10.0,
        "batch DRC on 100,000 objects took {:.3}s, exceeding 10.0s budget",
        drc_par.secs
    );
}

#[test]
fn scheduled_path_identical_at_1_and_n_workers_on_100k_board() {
    let (_dir, _path, board) = write_and_load_100k("sched-identity");
    let board = Arc::new(board);
    let idx = Arc::new(CopperIndex::build(&board));

    let plain = ticad_drc::run(&board, &idx, &DrcOptions::default());
    let sched_1 = run_scheduled(&board, &idx, 1);
    let sched_4 = run_scheduled(&board, &idx, 4);

    assert_eq!(
        sched_1, plain,
        "scheduled DRC at 1 worker differs from plain output"
    );
    assert_eq!(
        sched_4, plain,
        "scheduled DRC at 4 workers differs from plain output"
    );
}

#[test]
fn results_identical_before_and_after_tuning() {
    let (_dir, _path, board) = write_and_load_100k("before-after");
    let board = Arc::new(board);
    let idx = Arc::new(CopperIndex::build(&board));
    let opts = DrcOptions::default();

    let ctx = Ctx::new(&board, &idx, &opts);
    let mut untuned = Registry::default_checks()
        .run_sequential(&ctx, opts.region)
        .expect("not cancelled");
    waiver::apply_waivers(&board, &mut untuned);

    let plain = ticad_drc::run(&board, &idx, &opts);
    let sched_1 = run_scheduled(&board, &idx, 1);
    let sched_4 = run_scheduled(&board, &idx, 4);

    assert_eq!(
        sched_1, untuned,
        "tuned scheduled DRC (1 worker) differs from untuned sequential order"
    );
    assert_eq!(
        sched_4, untuned,
        "tuned scheduled DRC (4 workers) differs from untuned sequential order"
    );
    assert_eq!(
        plain, untuned,
        "plain DRC differs from untuned sequential order"
    );
}
