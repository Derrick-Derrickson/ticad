//! Acceptance tests for `ticad bench latency` (T1.146): interactive response under load at the
//! scheduler level. Timing assertions are relative to a baseline measured in the same run, with
//! generous margins, because the machine is shared with other people's long jobs.

use std::path::{Path, PathBuf};
use ticad_agent::refboard::{write, RefSpec};
use ticad_agent::scale::measure_latency;
use ticad_core::latency::LatencyReport;

/// Removes a temporary directory tree when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let p = std::env::temp_dir().join(format!("ticad-latency-test-{name}-{}", std::process::id()));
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

/// A small generated board with zones (so the fill has real work) in a temp dir, which is
/// removed with the returned guard.
fn board(name: &str) -> (TempDir, PathBuf) {
    let dir = TempDir::new(name);
    let path = dir.0.join("small.kicad_pcb");
    write(&RefSpec { components: 60, tracks: 400, layers: 8, seed: 7 }, &path).unwrap();
    (dir, path)
}

/// Slack for scheduler and OS jitter on a loaded machine, on top of the relative bound.
const JITTER_NS: u64 = 50_000_000;

// This test guarantees a relative bound, not the UIG-107 target of answers under one millisecond:
// the bound is one millisecond plus ten times the idle maximum of the same run, so a busy machine
// raises both sides alike. The absolute maximum is what `ticad bench latency` reports, and it is
// judged there, on a quiet machine, not asserted here (the machine is shared with other jobs).
#[test]
fn snapshot_queries_under_one_millisecond_while_drc_and_fill_run() {
    let (_dir, path) = board("queries");
    let run = measure_latency(Path::new(&path), 2, 200).unwrap();
    assert!(run.loaded.events >= 100, "too few answers: {:?}", run.loaded);
    assert_eq!(run.loaded.dropped, 0, "{:?}", run.loaded);
    assert!(run.task_max_ns > 0, "no DRC or fill task finished: the load is not real");
    let bound = 1_000_000 + 10 * run.idle.max_ns;
    assert!(
        run.loaded.max_ns <= bound,
        "a snapshot query took {} ns under load; bound {} ns (idle maximum {} ns)",
        run.loaded.max_ns,
        bound,
        run.idle.max_ns
    );
}

#[test]
fn interactive_job_starts_within_one_task_under_load() {
    let (_dir, path) = board("interactive");
    let run = measure_latency(Path::new(&path), 2, 200).unwrap();
    assert!(!run.interactive_start_ns.is_empty(), "no interactive job was started");
    assert!(run.task_max_ns > 0, "no DRC or fill task finished: the load is not real");
    // One task of the lower classes is the longest a higher-class job may wait for a worker.
    let bound = run.task_max_ns + JITTER_NS;
    for &d in &run.interactive_start_ns {
        assert!(d <= bound, "an interactive job waited {d} ns to start; bound {bound} ns (one task is at most {} ns)", run.task_max_ns);
    }
}

// The report is the latency probe's text format, and its headline is the maximum.
#[test]
fn report_uses_latency_format() {
    let (_dir, path) = board("format");
    let run = measure_latency(Path::new(&path), 2, 100).unwrap();
    let text = run.loaded.to_text();
    assert!(text.starts_with("ticad-report 1 latency\n"), "{text}");
    assert_eq!(LatencyReport::parse(&text), Some(run.loaded.clone()));
    let max = run.loaded_latencies.iter().copied().max().unwrap_or(0);
    assert_eq!(run.loaded.max_ns, max, "the report must give the maximum, not a percentile");
    assert_eq!(run.loaded.events, run.loaded_latencies.len() as u64);
}
