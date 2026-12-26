//! `ticad bench scale` (T1.105, REQ_UI_293): time the long operations at each worker count and
//! check that every result is identical to the one-thread result.
//!
//! Each operation (full DRC, full zone fill, connectivity rebuild, fabrication output) runs as one
//! job on a scheduler with the given number of workers, so the one-thread run is the same code on
//! a pool of one. Full DRC includes building the spatial index; board load (file parsing) is
//! reported separately and not bounded. Results are hashed after the timer stops. Timed runs are
//! wrapped in the quiet-machine wait by the caller (T1.151); this module never waits.
//!
//! Cold-start costs (first-touch page faults, malloc arena growth, cache misses on the freshly
//! loaded board, `OnceLock` initialisation such as the glyph table) must not land on the
//! one-thread reference. Method chosen: a timed measurement first runs every operation once on
//! one worker with the timings discarded (the warm-up), then runs each worker count
//! `REPEATS` times and reports the *minimum* time per operation (the fastest repeat, the usual
//! estimator for a noisy wall clock). An identity-only run has no timings to compare, so it
//! runs each count once and does not warm up. A repeat whose result differs from the
//! one-thread result counts as different, so a nondeterministic run cannot hide behind the
//! fastest repeat.
//!
//! The report names the worker count the speed-up is taken at (the largest requested count)
//! and the cores the machine offers; a count above the core count is flagged, because its
//! speed-up says nothing about scaling.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use ticad_conn::Connectivity;
use ticad_core::jobs::{JobClass, Jobs};
use ticad_core::latency::{LatencyProbe, LatencyReport};
use ticad_core::Snapshot;
use ticad_drc::{DrcOptions, Violation};
use ticad_engine::handle::EngineHandle;
use ticad_engine::Engine;
use ticad_geom::prim::P;
use ticad_geom::par::TaskCtx;
use ticad_geom::CopperIndex;
use ticad_model::{Board, LayerId, Point, Rect, TrackGeom};

/// The operations, in report order.
pub const OPS: [&str; 4] = ["drc", "zone_fill", "connectivity", "fab_output"];

/// Timed repeats per worker count (the report keeps the fastest). Seven, not three: on a shared
/// machine one foreign burst can slow every repeat of a short operation (connectivity takes about
/// 0.13 s at six workers), and interference only ever adds time, so more repeats only remove noise.
pub const REPEATS: usize = 7;

/// Maximum allowed rise in per-count serial fraction from 2 threads to P before flagging (T1.164).
pub const TREND_MAX_RISE: f64 = 0.03;

/// One operation at one worker count.
#[derive(Clone, Debug, PartialEq)]
pub struct Timing {
    pub op: &'static str,
    pub threads: usize,
    pub secs: f64,
    /// FNV-1a hash of the canonical result text.
    pub hash: u64,
}

/// One report row: an operation at a worker count, with its speed-up over one worker.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub op: &'static str,
    pub threads: usize,
    pub secs: f64,
    pub speedup: f64,
    /// Implied serial fraction (Amdahl); `None` at one worker.
    pub serial: Option<f64>,
    /// Same result as the one-thread run.
    pub identical: bool,
}

/// A complete scaling measurement of one board.
#[derive(Clone, Debug, PartialEq)]
pub struct Scale {
    pub board: String,
    pub timed: bool,
    pub load_secs: f64,
    pub index_secs: f64,
    /// Cores the machine offers (`available_parallelism`) when measured.
    pub cores: usize,
    pub rows: Vec<Row>,
}

/// Serial fraction `f` with `speedup = 1 / (f + (1 - f) / threads)`.
pub fn amdahl_serial(speedup: f64, threads: usize) -> Option<f64> {
    if threads <= 1 || !speedup.is_finite() || speedup <= 0.0 {
        return None;
    }
    let n = threads as f64;
    Some((1.0 / speedup - 1.0 / n) / (1.0 - 1.0 / n))
}

/// Least-squares serial fraction of Amdahl's law `T(n) = T(1) (s + (1 - s) / n)` over every
/// measured point. `points` are (worker count, time); the one-thread point is the reference
/// `T(1)`, and every point above one worker contributes to the fit. `None` without a one-thread
/// point or any point above it.
pub fn fit_serial(points: &[(usize, f64)]) -> Option<f64> {
    let t1 = points.iter().find(|p| p.0 == 1)?.1;
    if !(t1 > 0.0 && t1.is_finite()) {
        return None;
    }
    // T(n)/T(1) - 1/n = s (1 - 1/n): one-parameter least squares through the origin.
    let (mut sxy, mut sxx) = (0.0, 0.0);
    for &(n, t) in points.iter().filter(|p| p.0 > 1) {
        let x = 1.0 - 1.0 / n as f64;
        let y = t / t1 - 1.0 / n as f64;
        sxy += x * y;
        sxx += x * x;
    }
    (sxx > 0.0).then_some(sxy / sxx)
}

/// Parses `--threads`: a comma list (`1,2,4,8`) or an inclusive range (`1..6`). Every count
/// must be at least one; `None` otherwise (T1.153: the plan's `--threads 1..P` form).
pub fn parse_threads(text: &str) -> Option<Vec<usize>> {
    if let Some((lo, hi)) = text.split_once("..") {
        let lo: usize = lo.trim().parse().ok().filter(|&n| n >= 1)?;
        let hi: usize = hi.trim().parse().ok().filter(|&n| n >= lo)?;
        return Some((lo..=hi).collect());
    }
    text.split(',').map(|v| v.trim().parse::<usize>().ok().filter(|&n| n >= 1)).collect()
}

/// The fastest time over the repeats of one operation at one worker count.
fn best_secs(timings: &[Timing], op: &str, threads: usize) -> f64 {
    timings.iter().filter(|t| t.op == op && t.threads == threads).map(|t| t.secs).fold(f64::INFINITY, f64::min)
}

/// Rows from timings: one row per operation and worker count, in first-seen order. Repeats of
/// the same operation and count are collapsed: the time is the fastest repeat, and the row is
/// identical only when every repeat hashes like the first one-thread run.
pub fn analyse(timings: &[Timing]) -> Vec<Row> {
    let mut keys: Vec<(&'static str, usize)> = Vec::new();
    for t in timings {
        if !keys.contains(&(t.op, t.threads)) {
            keys.push((t.op, t.threads));
        }
    }
    keys.iter()
        .map(|&(op, threads)| {
            let runs = move || timings.iter().filter(move |t| t.op == op && t.threads == threads);
            let secs = best_secs(timings, op, threads);
            let reference = timings.iter().find(|r| r.op == op && r.threads == 1);
            let (speedup, identical) = match reference {
                Some(b) => (best_secs(timings, op, 1) / secs, runs().all(|t| t.hash == b.hash)),
                None => (f64::NAN, false),
            };
            Row { op, threads, secs, speedup, serial: amdahl_serial(speedup, threads), identical }
        })
        .collect()
}

impl Scale {
    /// The largest worker count in the report (the count speed-ups are checked at).
    pub fn bound_threads(&self) -> usize {
        self.rows.iter().map(|r| r.threads).max().unwrap_or(1)
    }

    /// The report, one fixed-format line per row.
    pub fn to_text(&self) -> String {
        let mut s = String::new();
        let mode = if self.timed { "timed" } else { "identity-only" };
        let _ = writeln!(s, "board {} ({mode})", self.board);
        let _ = writeln!(s, "load {:.3} s (not bounded)", self.load_secs);
        let _ = writeln!(s, "index build {:.3} s (included in drc)", self.index_secs);
        if self.timed {
            let max = self.bound_threads();
            let _ = writeln!(s, "speed-up bound applies at {max} threads (cores available {})", self.cores);
            if max > self.cores {
                let _ = writeln!(s, "WARNING: {max} threads is more than the {} cores; its speed-up is not a scaling measure", self.cores);
            }
        }
        let _ = writeln!(s, "{:<12}  {:>7}  {:>9}  {:>9}  {:>11}  identity", "operation", "threads", "time (s)", "speed-up", "serial frac");
        for r in &self.rows {
            let serial = r.serial.map_or("-".to_string(), |f| format!("{f:.3}"));
            let same = if r.identical { "same" } else { "DIFFERENT" };
            let _ = writeln!(s, "{:<12}  {:>7}  {:>9.3}  {:>8.2}x  {:>11}  {}", r.op, r.threads, r.secs, r.speedup, serial, same);
        }
        s
    }

    /// The Amdahl serial fraction of `op` fitted over every measured worker count (REQ_UI_293).
    pub fn fitted_serial(&self, op: &str) -> Option<f64> {
        let points: Vec<(usize, f64)> = self.rows.iter().filter(|r| r.op == op).map(|r| (r.threads, r.secs)).collect();
        fit_serial(&points)
    }

    /// Per-count serial fraction trend from 2 threads to the largest count `P` (`P > 2`) for `op`:
    /// returns `(s_at_2, s_at_p, flagged)` where `flagged` is true when `s_at_p - s_at_2 > TREND_MAX_RISE`.
    pub fn serial_trend(&self, op: &str) -> Option<(f64, f64, bool)> {
        let s2 = self.rows.iter().find(|r| r.op == op && r.threads == 2)?.serial?;
        let max_row = self.rows.iter().filter(|r| r.op == op && r.threads > 2).max_by_key(|r| r.threads)?;
        let sp = max_row.serial?;
        Some((s2, sp, sp - s2 > TREND_MAX_RISE))
    }

    /// One line per operation with its fitted serial fraction, plus the per-count serial fraction
    /// trend from 2 threads to P, for the report.
    pub fn fit_text(&self) -> String {
        let counts: Vec<String> = self.rows.iter().filter(|r| r.op == OPS[0]).map(|r| r.threads.to_string()).collect();
        let mut s = format!("serial fraction fitted over threads {}\n", counts.join(","));
        for op in OPS {
            match self.fitted_serial(op) {
                Some(f) => {
                    let _ = writeln!(s, "fit {op:<12}  {f:.3}");
                }
                None => {
                    let _ = writeln!(s, "fit {op:<12}  -");
                }
            }
        }
        let max = self.bound_threads();
        if max > 2 {
            let _ = writeln!(s, "serial fraction trend (2 to {max} threads, flag rise > {TREND_MAX_RISE:.2})");
            for op in OPS {
                if let Some((s2, sp, flagged)) = self.serial_trend(op) {
                    let rise = sp - s2;
                    let seq: Vec<String> = self
                        .rows
                        .iter()
                        .filter(|r| r.op == op && r.threads >= 2)
                        .filter_map(|r| r.serial.map(|v| format!("{v:.3}")))
                        .collect();
                    let warn = if flagged {
                        format!("  WARNING: rose by more than {TREND_MAX_RISE:.2}")
                    } else {
                        String::new()
                    };
                    let _ = writeln!(s, "trend {op:<12}  {s2:.3} -> {sp:.3} ({rise:+.3}) [{}]{warn}", seq.join(", "));
                }
            }
        }
        s
    }

    /// `Err` when an operation's fitted serial fraction is above `max` (`--max-serial`), when
    /// it cannot be fitted (no point above one worker), or when any row's result differs from the
    /// one-thread result (T1.153: `--max-serial` fails on any difference too).
    pub fn check_serial(&self, max: f64) -> Result<(), String> {
        let mut bad = Vec::new();
        for r in self.rows.iter().filter(|r| !r.identical) {
            bad.push(format!("{} at {} threads differs from one thread", r.op, r.threads));
        }
        for op in OPS {
            match self.fitted_serial(op) {
                Some(f) if f <= max => {}
                Some(f) => bad.push(format!("{op} serial fraction {f:.3} is above {max:.2}")),
                None => bad.push(format!("{op} has no fit: needs one-thread and multi-thread times")),
            }
        }
        if bad.is_empty() {
            Ok(())
        } else {
            Err(bad.join("; "))
        }
    }

    /// `Err` when a result differs from the one-thread result, or, for a timed report, when an
    /// operation's speed-up at the largest worker count (named in the message) is below
    /// `min_speedup`.
    pub fn check(&self, min_speedup: f64) -> Result<(), String> {
        let mut bad = Vec::new();
        for r in self.rows.iter().filter(|r| !r.identical) {
            bad.push(format!("{} at {} threads differs from one thread", r.op, r.threads));
        }
        if self.timed {
            let max = self.bound_threads();
            if max <= 1 {
                return Err("--check needs a thread count above 1".into());
            }
            for r in self.rows.iter().filter(|r| r.threads == max && (r.speedup < min_speedup || r.speedup.is_nan())) {
                bad.push(format!("{} speed-up {:.2} at {} threads is below {:.2}", r.op, r.speedup, max, min_speedup));
            }
        }
        if bad.is_empty() {
            Ok(())
        } else {
            Err(bad.join("; "))
        }
    }
}

/// FNV-1a, 64 bit: a hash that does not change between runs or Rust versions.
struct Fnv(u64);

impl Fnv {
    fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }
    fn bytes(&mut self, b: &[u8]) {
        for &c in b {
            self.0 ^= c as u64;
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
    fn text(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }
}

/// Output of one operation, kept until the timer has stopped.
enum Out {
    Drc(Vec<Violation>),
    Fill(Vec<Vec<(LayerId, Vec<Point>)>>),
    Conn(Connectivity),
    Fab(Vec<PathBuf>),
}

fn hash_out(out: &Out) -> Result<u64, String> {
    let mut h = Fnv::new();
    match out {
        Out::Drc(v) => v.iter().for_each(|x| h.text(&format!("{x:?}\n"))),
        Out::Fill(zones) => {
            for z in zones {
                for (layer, pts) in z {
                    h.text(&format!("{layer:?} {pts:?}\n"));
                }
            }
        }
        Out::Conn(c) => {
            // Cluster labels are arbitrary; number them by first appearance.
            let mut map: HashMap<u32, u32> = HashMap::new();
            for &label in &c.cluster {
                let next = map.len() as u32;
                let l = *map.entry(label).or_insert(next);
                h.text(&format!("{l},"));
            }
            h.text(&format!("\ndangling {:?}\n", c.dangling));
            c.ratsnest.iter().for_each(|e| h.text(&format!("{e:?}\n")));
        }
        Out::Fab(paths) => {
            for p in paths {
                h.text(&format!("{}\n", p.file_name().unwrap_or_default().to_string_lossy()));
                let bytes = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
                h.bytes(&bytes);
            }
        }
    }
    Ok(h.0)
}

/// Removes a scratch directory when dropped, so fabrication output never outlives its run.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs the four operations as jobs on a scheduler with `threads` workers, timing each one.
fn run_ops(board: &std::sync::Arc<ticad_model::Board>, idx: &std::sync::Arc<CopperIndex>, threads: usize, pin: bool) -> Result<Vec<Timing>, String> {
    let jobs = if pin { Jobs::new_pinned(threads, pinned_cpus(threads)?) } else { Jobs::new(threads) };
    static RUNS: AtomicU64 = AtomicU64::new(0);
    let run_id = RUNS.fetch_add(1, Ordering::Relaxed);
    let scratch = Scratch(std::env::temp_dir().join(format!("ticad-scale-{}-{run_id}-{threads}", std::process::id())));
    std::fs::create_dir_all(&scratch.0).map_err(|e| e.to_string())?;
    let mut timings = Vec::new();
    let mut run = |op: &'static str, f: Box<dyn FnOnce() -> Result<Out, String> + Send>| -> Result<(), String> {
        let t = Instant::now();
        let handle = jobs.spawn(JobClass::Foreground, format!("scale-{op}"), move |_| f());
        let out = match handle.recv() {
            Some(Ok(r)) => r?,
            _ => return Err(format!("{op}: the job did not finish")),
        };
        let secs = t.elapsed().as_secs_f64();
        timings.push(Timing { op, threads, secs, hash: hash_out(&out)? });
        Ok(())
    };
    let b = board.clone();
    run("drc", Box::new(move || Ok(Out::Drc(ticad_drc::run_board(&b, &ticad_drc::DrcOptions::default())))))?;
    let b = board.clone();
    run("zone_fill", Box::new(move || Ok(Out::Fill(ticad_zone::fill_all(&b).0))))?;
    let (b, i) = (board.clone(), idx.clone());
    run("connectivity", Box::new(move || Ok(Out::Conn(ticad_conn::compute(&b, &i)))))?;
    let b = board.clone();
    let dir = scratch.0.join("fab");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    run(
        "fab_output",
        Box::new(move || ticad_fab::write_fab(&b, &dir, "scale").map(Out::Fab).map_err(|e| e.to_string())),
    )?;
    Ok(timings)
}

/// One logical CPU per physical core of this machine, from the CPU topology (T1.153).
pub fn physical_cpus() -> Vec<usize> {
    ticad_platform::physical_cpus()
}

/// The first `threads` physical cores (one logical CPU each, T1.153). Errors when the machine
/// has fewer physical cores than workers, because a pinned count above that would share cores.
pub fn pinned_cpus(threads: usize) -> Result<Vec<usize>, String> {
    let cpus = physical_cpus();
    if cpus.len() < threads {
        return Err(format!("--pin-physical: {threads} threads need {threads} physical cores, the machine has {}", cpus.len()));
    }
    Ok(cpus[..threads].to_vec())
}

/// Measures `board` at each worker count in `threads` (one is always added as the reference).
/// Timings are only meaningful when `timed` is set and the caller has waited for a quiet machine.
/// A timed measurement warms up on one worker first and repeats each count `REPEATS` times (see
/// the module doc); the warm-up timings are discarded.
pub fn measure(board: &Path, threads: &[usize], timed: bool) -> Result<Scale, String> {
    measure_with(board, threads, timed, false)
}

/// [`measure`] with each worker pinned to its own physical core when `pin` is set (`--pin-physical`).
pub fn measure_with(board: &Path, threads: &[usize], timed: bool, pin: bool) -> Result<Scale, String> {
    let mut counts: Vec<usize> = threads.iter().copied().chain(std::iter::once(1)).filter(|&n| n >= 1).collect();
    counts.sort_unstable();
    counts.dedup();
    let t = Instant::now();
    let (loaded, _) = ticad_model::load(board).map_err(|e| format!("{}: {e}", board.display()))?;
    let load_secs = t.elapsed().as_secs_f64();
    let board_arc = std::sync::Arc::new(loaded);
    let t = Instant::now();
    let idx = std::sync::Arc::new(CopperIndex::build(&board_arc));
    let index_secs = t.elapsed().as_secs_f64();
    let repeats = if timed {
        // Cold-start costs land here, not on the one-thread reference. Result discarded.
        run_ops(&board_arc, &idx, 1, pin)?;
        REPEATS
    } else {
        1
    };
    let mut timings = Vec::new();
    for n in counts {
        for _ in 0..repeats {
            timings.extend(run_ops(&board_arc, &idx, n, pin)?);
        }
    }
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    Ok(Scale {
        board: board.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        timed,
        load_secs,
        index_secs,
        cores,
        rows: analyse(&timings),
    })
}

// ------------------------------------------------------------------------------------------
// `ticad bench latency` (T1.146, ARCH_CORE_004, ARCH_CORE_010).
//
// The headless half of the latency-under-load check. A board is opened in an engine that moves
// onto its commit thread (`EngineHandle`). On a pool of `threads` workers, DRC and zone fill run
// as foreground jobs, one task per scope so they yield between tasks, and interactive jobs (a
// short route search) are spawned while the pool is saturated. The measuring thread stands in for
// the UI thread: it issues read-only snapshot queries (`probe`, `pick`) through the handle and
// times each one with `LatencyProbe`. The measuring thread is not a pool thread. The queries are
// also run with nothing else running, so the bounds in the tests are relative to the same run.
// The timed run is wrapped in the quiet-machine wait by the caller (T1.151), not here.

/// Result of one `ticad bench latency` run.
#[derive(Clone, Debug)]
pub struct LatencyRun {
    pub board: String,
    pub threads: usize,
    /// Cores the machine offers (`available_parallelism`) when measured.
    pub cores: usize,
    /// Snapshot answers while DRC, zone fill and interactive jobs run on the pool. This is the
    /// report written by `ticad bench latency --report FILE`.
    pub loaded: LatencyReport,
    /// Each answer's latency in the loaded run, in order.
    pub loaded_latencies: Vec<u64>,
    /// The same answers with nothing else running: the baseline of this run.
    pub idle: LatencyReport,
    /// For each interactive job, the time from its spawn to its first instruction, in ns.
    pub interactive_start_ns: Vec<u64>,
    /// The longest DRC or zone fill task that finished during the loaded run, in ns.
    pub task_max_ns: u64,
    /// Source location of the longest task (`file:line`), if any ran.
    pub task_max_label: String,
}

impl LatencyRun {
    /// Judges this run against the T1.158 bounds: a snapshot answer under load within
    /// [`SNAPSHOT_MAX_NS`], the longest task within [`TASK_MAX_NS`], and every interactive job's
    /// start within the longest task plus [`START_SLACK_NS`]. The bounds are only meaningful when
    /// the run was measured on a quiet machine (T1.151); the caller waits for one.
    pub fn check(&self) -> Result<(), String> {
        let mut fails = Vec::new();
        if self.interactive_start_ns.is_empty() {
            fails.push("no interactive job was started".to_string());
        }
        if self.task_max_ns == 0 {
            fails.push("no DRC or fill task finished: the load is not real".to_string());
        }
        if self.loaded.max_ns > SNAPSHOT_MAX_NS {
            fails.push(format!("a snapshot answer took {} ns under load; bound {SNAPSHOT_MAX_NS} ns", self.loaded.max_ns));
        }
        if self.task_max_ns > TASK_MAX_NS {
            fails.push(format!("the longest DRC or fill task took {} ns ({}); bound {TASK_MAX_NS} ns", self.task_max_ns, self.task_max_label));
        }
        let bound = self.task_max_ns + START_SLACK_NS;
        for &d in &self.interactive_start_ns {
            if d > bound {
                fails.push(format!("an interactive job waited {d} ns to start; bound {bound} ns (longest task {} ns)", self.task_max_ns));
                break;
            }
        }
        if fails.is_empty() {
            Ok(())
        } else {
            Err(fails.join("; "))
        }
    }

    /// A short human summary for the terminal.
    pub fn summary(&self) -> String {
        let ms = |ns: u64| ns as f64 / 1e6;
        let start_max = self.interactive_start_ns.iter().copied().max().unwrap_or(0);
        format!(
            "board {} threads {} (cores {})\n\
             idle answers: max {:.3} ms over {} answers\n\
             loaded answers: max {:.3} ms over {} answers\n\
             interactive job start: max {:.3} ms over {} jobs; longest DRC or fill task {:.3} ms ({})\n",
            self.board,
            self.threads,
            self.cores,
            ms(self.idle.max_ns),
            self.idle.events,
            ms(self.loaded.max_ns),
            self.loaded.events,
            ms(start_max),
            self.interactive_start_ns.len(),
            ms(self.task_max_ns),
            self.task_max_label,
        )
    }
}

/// The copper points the queries cycle through: the start of every track, or the origin.
fn query_points(b: &Board) -> Vec<Point> {
    let mut pts: Vec<Point> = b
        .tracks
        .iter()
        .map(|t| match t.geom {
            TrackGeom::Segment { a, .. } => a,
            TrackGeom::Arc { start, .. } => start,
        })
        .collect();
    if pts.is_empty() {
        pts.push(Point::new(0, 0));
    }
    pts
}

/// One read-only snapshot query: `probe` (the copper items within 0.5 mm of a point) and `pick`
/// (the fill containing the point). Reads only.
///
/// This is a bench stand-in, not `Engine::probe`. It asks the index captured once before the run
/// (`idx`), against the board of each snapshot, rather than each snapshot's own index, and it does
/// not build the `Engine::probe` reply. The cost it times is the index query and the fill lookup.
fn answer(b: &Board, idx: &CopperIndex, at: Point) -> usize {
    let window = Rect::from_points(at, at).inflate(500_000);
    let pp = P::from(at);
    let mut hits = 0;
    for layer in b.copper_stack() {
        hits += idx.query_items(layer, &window).len();
        hits += idx.fills_containing(layer, pp).len();
    }
    hits
}

/// Issues `n` queries from the calling thread, each timed from input to answer with `probe`.
/// `before(i)` runs ahead of query `i`. Stops early if no board is open.
fn query_loop(handle: &EngineHandle, idx: &CopperIndex, points: &[Point], n: usize, probe: &mut LatencyProbe, mut before: impl FnMut(usize)) {
    for i in 0..n {
        before(i);
        let id = i as u64;
        probe.input(id);
        let Some(snap) = handle.latest() else { break };
        std::hint::black_box(answer(&snap.board, idx, points[i % points.len()]));
        probe.presented(id);
        std::thread::sleep(Duration::from_micros(500));
    }
}

/// A bounded stand-in for a short route search: breadth-first search across a 256 by 256 grid
/// with a fixed obstacle pattern.
fn short_route_search() -> usize {
    const N: usize = 256;
    let blocked = |x: usize, y: usize| (x * 7 + y * 13).is_multiple_of(11) && (x, y) != (0, 0) && (x, y) != (N - 1, N - 1);
    let mut dist = vec![u32::MAX; N * N];
    let mut queue = std::collections::VecDeque::new();
    dist[0] = 0;
    queue.push_back((0usize, 0usize));
    while let Some((x, y)) = queue.pop_front() {
        if (x, y) == (N - 1, N - 1) {
            break;
        }
        let d = dist[y * N + x];
        for (dx, dy) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
            let (nx, ny) = (x as i64 + dx, y as i64 + dy);
            if nx < 0 || ny < 0 || nx >= N as i64 || ny >= N as i64 {
                continue;
            }
            let (nx, ny) = (nx as usize, ny as usize);
            if blocked(nx, ny) || dist[ny * N + nx] != u32::MAX {
                continue;
            }
            dist[ny * N + nx] = d + 1;
            queue.push_back((nx, ny));
        }
    }
    dist[N * N - 1] as usize
}

/// Runs `f` and records its duration as a candidate for the longest task.
fn timed(max: &TaskMax, label: String, f: impl FnOnce()) {
    let t = Instant::now();
    f();
    let ns = t.elapsed().as_nanos() as u64;
    if ns > max.ns.load(Ordering::Relaxed) {
        let mut guard = max.lock.lock().unwrap();
        if ns > max.ns.load(Ordering::Relaxed) {
            max.ns.store(ns, Ordering::Relaxed);
            *guard = label;
        }
    }
}

#[derive(Default)]
struct TaskMax {
    ns: AtomicU64,
    lock: Mutex<String>,
}

/// A task runner that passes every task to `inner` and records each task's duration in `max`.
/// The longest of them is the longest tile or zone task a higher class can have to wait for.
struct TimedTasks<'a> {
    inner: &'a dyn TaskCtx,
    max: &'a TaskMax,
}

impl TaskCtx for TimedTasks<'_> {
    fn cancelled(&self) -> bool {
        self.inner.cancelled()
    }

    fn scheduled(&self) -> bool {
        self.inner.scheduled()
    }

    #[track_caller]
    fn run_tasks(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        let loc = std::panic::Location::caller();
        let label = format!("{}:{}", loc.file(), loc.line());
        self.inner.run_tasks(n, &|i| timed(self.max, label.clone(), || f(i)));
    }
}

/// Snapshot answers under load: at most this many ns (UIG-107, absolute).
pub const SNAPSHOT_MAX_NS: u64 = 1_000_000;
/// The longest DRC or fill task, serial stretches included: at most this many ns (T1.158).
pub const TASK_MAX_NS: u64 = 50_000_000;
/// Slack on top of the longest task for an interactive job's start (T1.158).
pub const START_SLACK_NS: u64 = 5_000_000;

/// Logical CPUs that `ticad bench latency` leaves outside the worker pool by default.
///
/// The UI thread is outside the pool (ARCH_CORE_004); in the bench the query loop stands in for
/// it, and the engine thread answers it. The workers run at reduced priority (nice 10), so a
/// worker that shares a CPU with any normal-priority thread gets about a tenth of that CPU, and a
/// tile task of a millisecond or two of CPU can take tens of milliseconds of wall time: the
/// other thread's time, not the task's. A pool as large as the machine always shares: the query
/// loop and the engine thread are two more runnable threads, and the quiet-machine wait still
/// admits other work up to its CPU limit (20 % in the reference runs, two logical CPUs of 12).
/// So the bench leaves two logical CPUs to them and measures the tasks themselves. Measured on
/// the reference board (bench/t1158-latency-2026-12-01.txt): with 12 workers on 12 logical CPUs
/// most runs had a task over 50 ms (51 to 77 ms, on tasks of at most about 23 ms of CPU); with
/// 10 workers every run stayed under 50 ms. `--threads N` still sets any pool size.
pub const LATENCY_RESERVED_CPUS: usize = 2;

/// The default worker count of `ticad bench latency` on a machine with `cores` logical CPUs:
/// all but [`LATENCY_RESERVED_CPUS`], and at least one.
pub fn latency_threads(cores: usize) -> usize {
    cores.saturating_sub(LATENCY_RESERVED_CPUS).max(1)
}

/// Measures snapshot-query latency and interactive start latency on `board` with `threads`
/// workers, issuing `queries` answers per phase. Timings are meaningful only when the caller has
/// waited for a quiet machine (T1.151); this function never waits.
pub fn measure_latency(board: &Path, threads: usize, queries: usize) -> Result<LatencyRun, String> {
    let threads = threads.max(1);
    let mut engine = Engine::new();
    engine.open(board).map_err(|e| format!("{}: {}", board.display(), e.0))?;
    let handle = EngineHandle::spawn(engine);
    let snap: Arc<Snapshot> = handle.latest().ok_or("no board open")?;
    let idx: Arc<CopperIndex> = match snap.index() {
        Some(i) => i.clone(),
        None => Arc::new(CopperIndex::build(&snap.board)),
    };
    let points = query_points(&snap.board);
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());

    // Baseline: the same queries with nothing else running.
    let mut idle_probe = LatencyProbe::new(queries);
    query_loop(&handle, &idx, &points, queries, &mut idle_probe, |_| {});
    let idle = idle_probe.report();

    // Loaded: DRC and zone fill saturate the pool; interactive jobs are spawned during the queries.
    let jobs = Jobs::new(threads);
    let stop = Arc::new(AtomicBool::new(false));
    let task_max = Arc::new(TaskMax::default());
    let load: Vec<_> = (0..threads)
        .map(|k| {
            let (b, idx, stop, tm) = (snap.board.clone(), idx.clone(), stop.clone(), task_max.clone());
            jobs.spawn(JobClass::Foreground, format!("latency-load-{k}"), move |ctx| {
                // DRC and fill run their tile and zone tasks through the job's scope, so the
                // interactive jobs wait for one task at most (ARCH_CORE_004).
                let tasks = ctx.tasks();
                let timed_tasks = TimedTasks { inner: &tasks, max: &tm };
                while !stop.load(Ordering::Relaxed) && !ctx.cancelled() {
                    drop(ticad_drc::run_in(&b, &idx, &DrcOptions::default(), &timed_tasks));
                    drop(ticad_zone::fill_all_in(&b, &timed_tasks));
                }
            })
        })
        .collect();
    let starts = Arc::new(Mutex::new(Vec::new()));
    let mut interactive = Vec::new();
    let mut loaded_probe = LatencyProbe::new(queries);
    // At most one interactive job in flight at a time so start-latency measures yielding from the
    // lower-class load rather than interactive jobs queuing behind each other (e.g. unoptimized
    // debug builds where `short_route_search` takes longer than the 5 ms query interval).
    let interactive_active = Arc::new(AtomicBool::new(false));
    query_loop(&handle, &idx, &points, queries, &mut loaded_probe, |i| {
        if i % 10 == 5 && interactive_active.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            let spawned = Instant::now();
            let starts = starts.clone();
            let active = interactive_active.clone();
            interactive.push(jobs.spawn(JobClass::Interactive, format!("latency-route-{i}"), move |_| {
                starts.lock().unwrap().push(spawned.elapsed().as_nanos() as u64);
                let res = short_route_search();
                active.store(false, Ordering::Release);
                res
            }));
        }
    });
    stop.store(true, Ordering::Relaxed);
    for h in interactive {
        let _ = h.recv();
    }
    for h in load {
        let _ = h.recv();
    }
    let interactive_start_ns = std::mem::take(&mut *starts.lock().unwrap());
    let task_max_label = task_max.lock.lock().unwrap().clone();
    Ok(LatencyRun {
        board: board.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        threads,
        cores,
        loaded: loaded_probe.report(),
        loaded_latencies: loaded_probe.latencies().to_vec(),
        idle,
        interactive_start_ns,
        task_max_ns: task_max.ns.load(Ordering::Relaxed),
        task_max_label,
    })
}
