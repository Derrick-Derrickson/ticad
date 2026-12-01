//! Acceptance tests for `ticad bench latency` (T1.146, T1.158): interactive response under load at
//! the scheduler level. The timing tests run only on a quiet machine (T1.151): on a busy one they
//! print "not measured" and assert nothing, because the machine is shared with other people's
//! long jobs. The absolute bounds are judged by `LatencyRun::check` here and by `ticad bench
//! latency` on the reference board (the required evidence for T1.158; a test board is too small to
//! stand in for it). The timing tests share one lock: each runs its own load jobs, and two runs at
//! once would disturb each other's quiet check and timings.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use ticad_agent::quiet::{self, QuietSpec};
use ticad_agent::refboard::{write, RefSpec};
use ticad_agent::scale::{latency_threads, measure_latency, LATENCY_RESERVED_CPUS, START_SLACK_NS};
use ticad_core::latency::LatencyReport;

/// Held by every test that measures: the timing tests run one at a time.
static MEASURE: Mutex<()> = Mutex::new(());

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

/// True when the machine is quiet now. The limits are the relaxed ones of `scripts/scale_check.sh`
/// for a shared machine: one core of unrelated work is allowed.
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

/// Snapshot answers during DRC and fill are answered within one millisecond (UIG-107), absolute.
#[test]
fn snapshot_query_under_1ms_during_drc_and_fill() {
    let _lock = MEASURE.lock().unwrap_or_else(|e| e.into_inner());
    if !machine_quiet() {
        eprintln!("not measured: machine busy");
        return;
    }
    let (_dir, path) = board("queries");
    let run = measure_latency(Path::new(&path), 2, 200).unwrap();
    assert!(run.loaded.events >= 100, "too few answers: {:?}", run.loaded);
    assert_eq!(run.loaded.dropped, 0, "{:?}", run.loaded);
    assert!(run.task_max_ns > 0, "no DRC or fill task finished: the load is not real");
    assert!(run.loaded.max_ns <= 1_000_000, "a snapshot query took {} ns under load; bound 1000000 ns", run.loaded.max_ns);
    run.check().unwrap();
}

/// An interactive job starts within the longest DRC or fill task plus 5 ms: DRC and fill yield
/// between their tasks (serial stretches are tasks too), so no job of a higher class waits for a
/// whole operation. The per-task limit and the snapshot limit are checked by `LatencyRun::check`.
#[test]
fn interactive_start_bounded_by_longest_tile_task() {
    let _lock = MEASURE.lock().unwrap_or_else(|e| e.into_inner());
    if !machine_quiet() {
        eprintln!("not measured: machine busy");
        return;
    }
    let (_dir, path) = board("interactive");
    let run = measure_latency(Path::new(&path), 2, 200).unwrap();
    assert!(!run.interactive_start_ns.is_empty(), "no interactive job was started");
    assert!(run.task_max_ns > 0, "no DRC or fill task finished: the load is not real");
    let bound = run.task_max_ns + START_SLACK_NS;
    for &d in &run.interactive_start_ns {
        assert!(d <= bound, "an interactive job waited {d} ns to start; bound {bound} ns (the longest task is {} ns)", run.task_max_ns);
    }
    run.check().unwrap();
}

// The report is the latency probe's text format, and its headline is the maximum.
#[test]
fn report_uses_latency_format() {
    let _lock = MEASURE.lock().unwrap_or_else(|e| e.into_inner());
    let (_dir, path) = board("format");
    let run = measure_latency(Path::new(&path), 2, 100).unwrap();
    let text = run.loaded.to_text();
    assert!(text.starts_with("ticad-report 1 latency\n"), "{text}");
    assert_eq!(LatencyReport::parse(&text), Some(run.loaded.clone()));
    let max = run.loaded_latencies.iter().copied().max().unwrap_or(0);
    assert_eq!(run.loaded.max_ns, max, "the report must give the maximum, not a percentile");
    assert_eq!(run.loaded.events, run.loaded_latencies.len() as u64);
}

// The bench's default pool leaves logical CPUs to the threads outside it (the query loop, the
// engine thread), so a worker's task time is its own and not another thread's (T1.158 review).
#[test]
fn bench_pool_leaves_cpus_for_threads_outside_it() {
    assert_eq!(LATENCY_RESERVED_CPUS, 2);
    assert_eq!(latency_threads(12), 10);
    assert_eq!(latency_threads(3), 1);
    assert_eq!(latency_threads(2), 1);
    assert_eq!(latency_threads(1), 1);
}
