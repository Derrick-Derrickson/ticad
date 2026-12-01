//! T1.158: DRC and zone fill run as tasks of a job's scope (so that interactive jobs can start
//! between their tasks) give the same results as the plain runs, at every thread count.

use std::path::PathBuf;
use std::sync::Arc;
use ticad_agent::refboard::{write, RefSpec};
use ticad_core::jobs::{JobClass, Jobs};
use ticad_core::session::Session;
use ticad_drc::DrcOptions;
use ticad_geom::CopperIndex;

/// Removes a temporary directory tree when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let p = std::env::temp_dir().join(format!("ticad-identity-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// Infrastructure test (ARCH_CORE_009 identity rule); no requirement ID.
#[test]
fn scheduled_drc_and_fill_identical_at_any_thread_count() {
    let dir = TempDir::new("identity");
    let path = dir.0.join("small.kicad_pcb");
    write(&RefSpec { components: 60, tracks: 400, layers: 8, seed: 7 }, &path).unwrap();
    let board = Arc::new(Session::open(&path).unwrap().board);
    let idx = Arc::new(CopperIndex::build(&board));
    let drc = ticad_drc::run(&board, &idx, &DrcOptions::default());
    let (fill, _) = ticad_zone::fill_all(&board);
    // The identity is trivial on an empty result: the board must have fill and violations.
    assert!(fill.iter().any(|z| !z.is_empty()), "the board has no zone fill");
    assert!(!drc.is_empty(), "the board has no DRC violations");
    for threads in [1, 2, 8] {
        let jobs = Jobs::new(threads);
        let (b, i) = (board.clone(), idx.clone());
        let drc_job = jobs.spawn(JobClass::Foreground, "identity-drc", move |ctx| {
            ticad_drc::run_in(&b, &i, &DrcOptions::default(), &ctx.tasks()).expect("not cancelled")
        });
        let b = board.clone();
        let fill_job = jobs.spawn(JobClass::Foreground, "identity-fill", move |ctx| {
            ticad_zone::fill_all_in(&b, &ctx.tasks()).expect("not cancelled").0
        });
        let scheduled_drc = drc_job.recv().unwrap().unwrap();
        let scheduled_fill = fill_job.recv().unwrap().unwrap();
        assert_eq!(scheduled_drc, drc, "DRC differs from the plain run at {threads} threads");
        assert_eq!(scheduled_fill, fill, "zone fill differs from the plain run at {threads} threads");
        assert!(!scheduled_drc.is_empty() && scheduled_fill.iter().any(|z| !z.is_empty()), "scheduled results are empty at {threads} threads");
    }
}

// Infrastructure test (ARCH_CORE_009 identity rule); no requirement ID.
#[test]
fn scheduled_strip_fill_identical_at_any_thread_count() {
    // A 5 mm span cuts every zone of the board into strips, so the scheduled strip tasks run.
    const SPAN: i64 = 5_000_000;
    let dir = TempDir::new("strips");
    let path = dir.0.join("strips.kicad_pcb");
    write(&RefSpec { components: 60, tracks: 400, layers: 8, seed: 7 }, &path).unwrap();
    let board = Arc::new(Session::open(&path).unwrap().board);
    let tall = board
        .zones
        .iter()
        .filter(|z| z.keepout.is_none())
        .filter(|z| {
            let ys = z.outline.iter().flatten().map(|p| p.y);
            ys.clone().max().unwrap_or(0) - ys.min().unwrap_or(0) > SPAN
        })
        .count();
    assert!(tall > 0, "no zone is taller than the span: the strip path would not run");
    let (plain, _) = ticad_zone::fill_all_with_span(&board, SPAN);
    assert!(plain.iter().any(|z| !z.is_empty()), "the board has no zone fill");
    for threads in [1, 2, 8] {
        let jobs = Jobs::new(threads);
        let b = board.clone();
        let job = jobs.spawn(JobClass::Foreground, "identity-strips", move |ctx| {
            ticad_zone::fill_all_in_with_span(&b, SPAN, &ctx.tasks()).expect("not cancelled").0
        });
        let scheduled = job.recv().unwrap().unwrap();
        assert_eq!(scheduled, plain, "strip fill differs from the plain run at {threads} threads");
    }
}

// Infrastructure test (ARCH_CORE_009 identity rule); no requirement ID.
#[test]
fn scheduled_conn_big_net_identical_at_any_thread_count() {
    // A lowered par_min and split_min exercise net_final_in's chunked path, the !scheduled switch
    // in net_join, and (with 300+ GND pads/clusters) mst_edges_in's k-d tree scheduled branches.
    const SPLIT_MIN: usize = 16;
    const PAR_MIN: usize = 16;
    let dir = TempDir::new("conn_big_net");
    let path = dir.0.join("big_net.kicad_pcb");
    write(&RefSpec { components: 300, tracks: 1200, layers: 8, seed: 7 }, &path).unwrap();
    let board = Arc::new(Session::open(&path).unwrap().board);
    let idx = Arc::new(CopperIndex::build(&board));
    let plain = ticad_conn::compute_with_limits(&board, &idx, SPLIT_MIN, PAR_MIN);
    assert!(!plain.ratsnest.is_empty(), "the board has no ratsnest edges");
    for threads in [1, 2, 8] {
        let jobs = Jobs::new(threads);
        let (b, i) = (board.clone(), idx.clone());
        let job = jobs.spawn(JobClass::Foreground, "identity-conn", move |ctx| {
            ticad_conn::compute_in_with_limits(&b, &i, SPLIT_MIN, PAR_MIN, &ctx.tasks()).expect("not cancelled")
        });
        let scheduled = job.recv().unwrap().unwrap();
        assert_eq!(scheduled.cluster, plain.cluster, "cluster differs from plain run at {threads} threads");
        assert_eq!(scheduled.ratsnest, plain.ratsnest, "ratsnest differs from plain run at {threads} threads");
        assert_eq!(scheduled.dangling, plain.dangling, "dangling differs from plain run at {threads} threads");
    }
}
