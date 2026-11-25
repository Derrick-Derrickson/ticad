//! `ticad bench scale` (T1.105, REQ_UI_293): time the long operations at each worker count and
//! check that every result is identical to the one-thread result.
//!
//! Each operation (full DRC, full zone fill, connectivity rebuild, fabrication output) runs as one
//! job on a scheduler with the given number of workers, so the one-thread run is the same code on
//! a pool of one. Only the operation is timed: load and index build are reported separately and
//! not bounded. Results are hashed after the timer stops. Timed runs are wrapped in the
//! quiet-machine wait by the caller (T1.151); this module never waits.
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
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use ticad_conn::Connectivity;
use ticad_core::jobs::{JobClass, Jobs};
use ticad_drc::Violation;
use ticad_geom::CopperIndex;
use ticad_model::{LayerId, Point};

/// The operations, in report order.
pub const OPS: [&str; 4] = ["drc", "zone_fill", "connectivity", "fab_output"];

/// Timed repeats per worker count (the report keeps the fastest).
pub const REPEATS: usize = 3;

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
        let _ = writeln!(s, "index build {:.3} s (not bounded)", self.index_secs);
        if self.timed {
            let max = self.bound_threads();
            let _ = writeln!(s, "speed-up bound applies at {max} threads (cores available {})", self.cores);
            if max > self.cores {
                let _ = writeln!(s, "WARNING: {max} threads is more than the {} cores; its speed-up is not a scaling measure", self.cores);
            }
        }
        let _ = writeln!(s, "{:<12}  {:>7}  {:>9}  {:>9}  {:>11}  {}", "operation", "threads", "time (s)", "speed-up", "serial frac", "identity");
        for r in &self.rows {
            let serial = r.serial.map_or("-".to_string(), |f| format!("{f:.3}"));
            let same = if r.identical { "same" } else { "DIFFERENT" };
            let _ = writeln!(s, "{:<12}  {:>7}  {:>9.3}  {:>8.2}x  {:>11}  {}", r.op, r.threads, r.secs, r.speedup, serial, same);
        }
        s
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
            for r in self.rows.iter().filter(|r| r.threads == max && !(r.speedup >= min_speedup)) {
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
fn run_ops(board: &std::sync::Arc<ticad_model::Board>, idx: &std::sync::Arc<CopperIndex>, threads: usize) -> Result<Vec<Timing>, String> {
    let jobs = Jobs::new(threads);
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
    let (b, i) = (board.clone(), idx.clone());
    run("drc", Box::new(move || Ok(Out::Drc(ticad_drc::run(&b, &i, &ticad_drc::DrcOptions::default())))))?;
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

/// Measures `board` at each worker count in `threads` (one is always added as the reference).
/// Timings are only meaningful when `timed` is set and the caller has waited for a quiet machine.
/// A timed measurement warms up on one worker first and repeats each count `REPEATS` times (see
/// the module doc); the warm-up timings are discarded.
pub fn measure(board: &Path, threads: &[usize], timed: bool) -> Result<Scale, String> {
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
        run_ops(&board_arc, &idx, 1)?;
        REPEATS
    } else {
        1
    };
    let mut timings = Vec::new();
    for n in counts {
        for _ in 0..repeats {
            timings.extend(run_ops(&board_arc, &idx, n)?);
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
