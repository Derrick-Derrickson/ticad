//! Quiet-machine wait for performance measurements (T1.151).
//!
//! Every performance, scaling, latency and GPU measurement waits for a machine that other jobs
//! are not using. This module only reads: `/proc` for the CPU and run queue, and the GPU
//! driver's query interface for utilisation and memory. It never touches another process, and it
//! never changes a GPU setting. Load made by ticad's own process tree is not counted as foreign.

pub use serde_json::Value as Json;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Thresholds and periods. Recorded in every report.
#[derive(Clone, Debug, PartialEq)]
pub struct QuietSpec {
    /// Foreign CPU busy fraction must stay below this (0.10 = 10 per cent).
    pub cpu_busy_max: f64,
    /// Foreign runnable tasks must stay below this.
    pub run_queue_max: u32,
    /// Each GPU's utilisation (per cent) must stay below this.
    pub gpu_util_max: f64,
    /// Optional ceiling on each GPU's memory use (MiB); `None` records memory only.
    pub gpu_mem_max_mib: Option<f64>,
    /// The measurement uses the GPU: a sample whose GPU reading failed is not quiet, because
    /// the GPUs' state is then unknown.
    pub require_gpu: bool,
    /// All readings must stay below thresholds continuously for this long.
    pub settle: Duration,
    /// Give up (result *not measured*) after this long.
    pub timeout: Duration,
    /// Time between samples.
    pub interval: Duration,
}

impl Default for QuietSpec {
    fn default() -> Self {
        QuietSpec {
            cpu_busy_max: 0.10,
            run_queue_max: 2,
            gpu_util_max: 10.0,
            gpu_mem_max_mib: None,
            require_gpu: false,
            settle: Duration::from_secs(60),
            timeout: Duration::from_secs(12 * 3600),
            interval: Duration::from_secs(1),
        }
    }
}

impl QuietSpec {
    pub fn to_json(&self) -> Value {
        json!({
            "cpu_busy_max": self.cpu_busy_max, "run_queue_max": self.run_queue_max,
            "gpu_util_max": self.gpu_util_max, "gpu_mem_max_mib": self.gpu_mem_max_mib, "require_gpu": self.require_gpu,
            "settle_s": self.settle.as_secs_f64(), "timeout_s": self.timeout.as_secs_f64(),
            "interval_s": self.interval.as_secs_f64(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct GpuSample {
    pub util_pct: f64,
    pub mem_used_mib: f64,
}

/// One reading of foreign load.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Sample {
    pub cpu_busy: f64,
    pub run_queue: u32,
    /// Foreign load per GPU (ticad's own processes already excluded).
    pub gpus: Vec<GpuSample>,
    /// Why the GPU reading is missing or incomplete (driver tool absent, failed, unparseable
    /// output, or own use not attributable). `None` when every GPU was read in full.
    pub gpu_error: Option<String>,
}

impl Sample {
    pub fn is_quiet(&self, s: &QuietSpec) -> bool {
        (!s.require_gpu || (self.gpu_error.is_none() && !self.gpus.is_empty()))
            && self.cpu_busy < s.cpu_busy_max
            && self.run_queue < s.run_queue_max
            && self.gpus.iter().all(|g| g.util_pct < s.gpu_util_max && s.gpu_mem_max_mib.is_none_or(|m| g.mem_used_mib < m))
    }
    fn to_json(&self, t: Duration) -> Value {
        json!({
            "t_s": t.as_secs_f64(), "cpu_busy": self.cpu_busy, "run_queue": self.run_queue, "gpu_error": self.gpu_error,
            "gpus": self.gpus.iter().map(|g| json!({"util_pct": g.util_pct, "mem_used_mib": g.mem_used_mib})).collect::<Vec<_>>(),
        })
    }
}

/// Source of load readings (injected in tests).
pub trait Sampler {
    fn sample(&mut self) -> Sample;
}

/// Source of time (injected in tests).
pub trait Clock {
    fn now(&mut self) -> Duration;
    fn sleep(&mut self, d: Duration);
}

pub struct SystemClock(Instant);
impl SystemClock {
    pub fn new() -> Self {
        SystemClock(Instant::now())
    }
}
impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}
impl Clock for SystemClock {
    fn now(&mut self) -> Duration {
        self.0.elapsed()
    }
    fn sleep(&mut self, d: Duration) {
        std::thread::sleep(d)
    }
}

/// Load samples with their times, for the report.
#[derive(Clone, Debug, Default)]
pub struct Trace(pub Vec<(Duration, Sample)>);

impl Trace {
    pub fn to_json(&self) -> Value {
        Value::Array(self.0.iter().map(|(t, s)| s.to_json(*t)).collect())
    }
}

#[derive(Clone, Debug)]
pub struct Report {
    pub spec: QuietSpec,
    pub samples: Trace,
    pub waited: Duration,
}

impl Report {
    pub fn to_json(&self, status: &str) -> Value {
        json!({"status": status, "spec": self.spec.to_json(), "waited_s": self.waited.as_secs_f64(), "samples": self.samples.to_json()})
    }
}

/// Result of a wait. `TimedOut` means *not measured*: neither a pass nor a fail.
#[derive(Clone, Debug)]
pub enum Outcome {
    Quiet(Report),
    TimedOut(Report),
}

impl Outcome {
    pub fn is_quiet(&self) -> bool {
        matches!(self, Outcome::Quiet(_))
    }
    pub fn report(&self) -> &Report {
        match self {
            Outcome::Quiet(r) | Outcome::TimedOut(r) => r,
        }
    }
    pub fn to_json(&self) -> Value {
        self.report().to_json(if self.is_quiet() { "quiet" } else { "not measured" })
    }
}

/// Wait on this machine, with real readings and real time.
pub fn wait(spec: &QuietSpec) -> Outcome {
    wait_with(spec, &mut SystemSampler::new(), &mut SystemClock::new())
}

/// Wait with injected readings and time.
pub fn wait_with(spec: &QuietSpec, sampler: &mut dyn Sampler, clock: &mut dyn Clock) -> Outcome {
    let start = clock.now();
    let mut trace = Trace::default();
    let mut quiet_since: Option<Duration> = None;
    loop {
        let now = clock.now();
        let s = sampler.sample();
        let q = s.is_quiet(spec);
        trace.0.push((now - start, s));
        if q {
            let since = *quiet_since.get_or_insert(now);
            if now - since >= spec.settle {
                return Outcome::Quiet(Report { spec: spec.clone(), samples: trace, waited: now - start });
            }
        } else {
            quiet_since = None;
        }
        if now - start >= spec.timeout {
            return Outcome::TimedOut(Report { spec: spec.clone(), samples: trace, waited: now - start });
        }
        clock.sleep(spec.interval);
    }
}

/// Verdict of a guarded measurement.
#[derive(Clone, Debug)]
pub enum Verdict {
    /// Foreign load stayed below the thresholds throughout.
    Valid(Report),
    /// Foreign load rose above a threshold: the caller waits again and repeats.
    Void(Report),
}

impl Verdict {
    pub fn is_void(&self) -> bool {
        matches!(self, Verdict::Void(_))
    }
    /// One line for a human report: how many load samples were taken during the run and the
    /// largest foreign CPU busy fraction and run queue among them (T1.153: the scaling report
    /// records its load samples).
    pub fn summary(&self) -> String {
        let s = &self.report().samples.0;
        let busy = s.iter().map(|(_, x)| x.cpu_busy).fold(0.0_f64, f64::max);
        let queue = s.iter().map(|(_, x)| x.run_queue).max().unwrap_or(0);
        let verdict = if self.is_void() { "void" } else { "valid" };
        format!(
            "load samples {}: {} samples, max foreign cpu busy {:.1} per cent, max foreign run queue {}",
            verdict,
            s.len(),
            busy * 100.0,
            queue
        )
    }
    pub fn report(&self) -> &Report {
        match self {
            Verdict::Valid(r) | Verdict::Void(r) => r,
        }
    }
    pub fn to_json(&self) -> Value {
        self.report().to_json(if self.is_void() { "void" } else { "valid" })
    }
}

struct GuardData {
    trace: Trace,
    void: bool,
}

/// Keeps sampling during a measurement. Call [`Guard::finish`] when the measurement ends; a guard
/// dropped without it (a panic in the measured code) stops its sampling thread.
pub struct Guard {
    spec: QuietSpec,
    /// Held only while a reading is taken, so polls are serialised but `is_void` never waits on
    /// a driver query.
    sampler: Arc<Mutex<Box<dyn Sampler + Send>>>,
    data: Arc<Mutex<GuardData>>,
    start: Instant,
    stop: Arc<AtomicBool>,
    worker: Option<std::thread::JoinHandle<()>>,
}

/// Start guarding with the real sampler, sampling in the background.
pub fn guard(spec: &QuietSpec) -> Guard {
    let mut g = Guard::manual(spec, Box::new(SystemSampler::new()));
    g.spawn();
    g
}

impl Guard {
    /// A guard that samples only when [`Guard::poll`] is called (for injected readings).
    pub fn manual(spec: &QuietSpec, sampler: Box<dyn Sampler + Send>) -> Guard {
        Guard {
            spec: spec.clone(),
            sampler: Arc::new(Mutex::new(sampler)),
            data: Arc::new(Mutex::new(GuardData { trace: Trace::default(), void: false })),
            start: Instant::now(),
            stop: Arc::new(AtomicBool::new(false)),
            worker: None,
        }
    }
    fn spawn(&mut self) {
        let (sampler, data, stop, spec, start) =
            (self.sampler.clone(), self.data.clone(), self.stop.clone(), self.spec.clone(), self.start);
        self.worker = Some(std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                Guard::poll_state(&sampler, &data, &spec, start);
                // Sleep in short steps so that stopping does not wait a whole interval.
                let end = Instant::now() + spec.interval;
                while !stop.load(Ordering::Relaxed) && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(20).min(spec.interval));
                }
            }
        }));
    }
    fn poll_state(
        sampler: &Mutex<Box<dyn Sampler + Send>>,
        data: &Mutex<GuardData>,
        spec: &QuietSpec,
        start: Instant,
    ) {
        let s = sampler.lock().unwrap().sample();
        let quiet = s.is_quiet(spec);
        let mut d = data.lock().unwrap();
        d.void |= !quiet;
        d.trace.0.push((start.elapsed(), s));
    }
    /// Take one reading now.
    pub fn poll(&self) {
        Guard::poll_state(&self.sampler, &self.data, &self.spec, self.start);
    }
    /// True once any reading has been above a threshold.
    pub fn is_void(&self) -> bool {
        self.data.lock().unwrap().void
    }
    fn stop_worker(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
    pub fn finish(mut self) -> Verdict {
        self.stop_worker();
        self.poll();
        let d = self.data.lock().unwrap();
        let r = Report { spec: self.spec.clone(), samples: d.trace.clone(), waited: self.start.elapsed() };
        if d.void {
            Verdict::Void(r)
        } else {
            Verdict::Valid(r)
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.stop_worker();
    }
}

// ---------------------------------------------------------------------------------------------
// Real readings.

/// Cumulative CPU ticks: all busy, and all (busy + idle).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct CpuTicks {
    pub busy: u64,
    pub total: u64,
}

/// Foreign busy fraction between two readings: the whole machine's busy ticks minus those used
/// by our own process tree, over all ticks.
pub fn foreign_cpu_busy(prev: CpuTicks, cur: CpuTicks, own_prev: u64, own_cur: u64) -> f64 {
    let total = cur.total.saturating_sub(prev.total);
    if total == 0 {
        return 0.0;
    }
    let busy = cur.busy.saturating_sub(prev.busy);
    let own = own_cur.saturating_sub(own_prev);
    busy.saturating_sub(own) as f64 / total as f64
}

/// Parse the first line of `/proc/stat`.
pub fn parse_proc_stat(text: &str) -> Option<CpuTicks> {
    let line = text.lines().next()?;
    let v: Vec<u64> = line.strip_prefix("cpu")?.split_whitespace().filter_map(|x| x.parse().ok()).collect();
    if v.len() < 4 {
        return None;
    }
    // user, (low-priority user), system, idle, iowait, irq, softirq, steal
    let idle = v[3] + v.get(4).copied().unwrap_or(0);
    let total: u64 = v.iter().take(8).sum();
    Some(CpuTicks { busy: total - idle, total })
}

/// Parse a `/proc/PID/stat` line into (parent pid, CPU ticks, state letter). The ticks are the
/// process's own user and system time plus that of its waited-for children (fields 16 and 17), so
/// the sum over a tree does not drop when a child exits between two samples.
pub fn parse_pid_stat(text: &str) -> Option<(u32, u64, char)> {
    let rest = &text[text.rfind(')')? + 1..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    // f[0] state, f[1] parent, f[11] user, f[12] system, f[13] child user, f[14] child system.
    let mut ticks = 0u64;
    for i in 11..=14 {
        ticks += f.get(i)?.parse::<u64>().ok()?;
    }
    Some((f.get(1)?.parse().ok()?, ticks, f.first()?.chars().next()?))
}

/// Process table: pid -> (parent pid, cpu ticks, state).
pub type ProcTable = HashMap<u32, (u32, u64, char)>;

pub fn read_proc_table() -> ProcTable {
    let mut m = ProcTable::new();
    if let Ok(rd) = std::fs::read_dir("/proc") {
        for e in rd.flatten() {
            if let Some(pid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) {
                if let Ok(t) = std::fs::read_to_string(format!("/proc/{pid}/stat")) {
                    if let Some(x) = parse_pid_stat(&t) {
                        m.insert(pid, x);
                    }
                }
            }
        }
    }
    m
}

/// `root` and all its descendants, by process tree.
pub fn own_tree(table: &ProcTable, root: u32) -> HashSet<u32> {
    let mut set = HashSet::from([root]);
    loop {
        let before = set.len();
        for (&pid, &(parent, _, _)) in table {
            if set.contains(&parent) {
                set.insert(pid);
            }
        }
        if set.len() == before {
            return set;
        }
    }
}

/// Number of threads of the processes in `tree` that are runnable now. `/proc/loadavg` counts
/// scheduling entities (threads), so ticad's own load must be counted the same way.
pub fn own_running_threads(tree: &HashSet<u32>) -> u32 {
    let mut n = 0;
    for pid in tree {
        let Ok(rd) = std::fs::read_dir(format!("/proc/{pid}/task")) else { continue };
        for t in rd.flatten() {
            let Some(tid) = t.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
            if let Ok(text) = std::fs::read_to_string(format!("/proc/{pid}/task/{tid}/stat")) {
                if parse_pid_stat(&text).is_some_and(|x| x.2 == 'R') {
                    n += 1;
                }
            }
        }
    }
    n
}

/// CPU ticks used by the processes of `tree`, including waited-for children.
pub fn own_cpu_ticks(table: &ProcTable, tree: &HashSet<u32>) -> u64 {
    tree.iter().filter_map(|p| table.get(p)).map(|x| x.1).sum()
}

/// One GPU as the driver lists it: index, uuid, whole-GPU utilisation and memory.
#[derive(Clone, Debug, PartialEq)]
pub struct GpuRow {
    pub index: u32,
    pub uuid: String,
    pub util_pct: f64,
    pub mem_used_mib: f64,
}

/// Parse `--query-gpu=index,uuid,utilization.gpu,memory.used` (csv, no header, no units).
pub fn parse_gpu_rows(text: &str) -> Option<Vec<GpuRow>> {
    let mut rows = vec![];
    for l in text.lines().filter(|l| !l.trim().is_empty()) {
        let p: Vec<&str> = l.split(',').map(str::trim).collect();
        if p.len() != 4 {
            return None;
        }
        rows.push(GpuRow {
            index: p[0].parse().ok()?,
            uuid: p[1].to_string(),
            util_pct: p[2].parse().ok()?,
            mem_used_mib: p[3].parse().ok()?,
        });
    }
    Some(rows)
}

/// Parse `--query-compute-apps=gpu_uuid,pid,used_memory`: (uuid, pid, MiB). A memory figure the
/// driver does not give is read as zero.
pub fn parse_compute_apps(text: &str) -> Option<Vec<(String, u32, f64)>> {
    let mut v = vec![];
    for l in text.lines().filter(|l| !l.trim().is_empty()) {
        let p: Vec<&str> = l.split(',').map(str::trim).collect();
        if p.len() != 3 {
            return None;
        }
        v.push((p[0].to_string(), p[1].parse().ok()?, p[2].parse().unwrap_or(0.0)));
    }
    Some(v)
}

/// Parse the driver's per-process utilisation listing: (gpu index, pid, sm per cent).
pub fn parse_pmon(text: &str) -> Vec<(u32, u32, f64)> {
    text.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            // gpu pid type sm ...; a dash means no reading, which counts as zero.
            Some((f.first()?.parse().ok()?, f.get(1)?.parse().ok()?, f.get(3)?.parse().unwrap_or(0.0)))
        })
        .collect()
}

/// Foreign load per GPU. Rule: whole-GPU utilisation and memory, less what the processes of our
/// own tree use on that GPU (per-process memory and per-process utilisation from the driver).
/// If the driver does not give per-process utilisation while we use the GPU, the whole-GPU figure
/// is kept (conservative) and the shortfall is reported in the note.
pub fn foreign_gpus(
    rows: &[GpuRow],
    apps: &[(String, u32, f64)],
    pmon: Option<&[(u32, u32, f64)]>,
    tree: &HashSet<u32>,
) -> (Vec<GpuSample>, Option<String>) {
    let mut note = None;
    let gpus = rows
        .iter()
        .map(|g| {
            let own: Vec<&(String, u32, f64)> = apps.iter().filter(|a| a.0 == g.uuid && tree.contains(&a.1)).collect();
            let own_mem: f64 = own.iter().map(|a| a.2).sum();
            let own_sm: f64 = pmon
                .unwrap_or(&[])
                .iter()
                .filter(|p| p.0 == g.index && tree.contains(&p.1))
                .map(|p| p.2)
                .sum();
            if !own.is_empty() && pmon.is_none() {
                note = Some(format!("GPU {}: own use not subtracted from utilisation (per-process reading unavailable)", g.index));
            }
            GpuSample { util_pct: (g.util_pct - own_sm).max(0.0), mem_used_mib: (g.mem_used_mib - own_mem).max(0.0) }
        })
        .collect();
    (gpus, note)
}

/// Foreign runnable threads: the machine's runnable scheduling entities less our own tree's.
pub fn foreign_run_queue(machine_running: u32, own_running: u32) -> u32 {
    machine_running.saturating_sub(own_running)
}

/// Reads this machine: `/proc` for CPU and run queue, driver queries for each GPU.
pub struct SystemSampler {
    prev: Option<(CpuTicks, u64)>,
    root: u32,
}

impl SystemSampler {
    pub fn new() -> Self {
        SystemSampler { prev: None, root: std::process::id() }
    }
    fn smi(args: &[&str]) -> Result<String, String> {
        let out = std::process::Command::new("nvidia-smi")
            .args(args)
            .stderr(std::process::Stdio::null())
            .output()
            .map_err(|e| format!("nvidia-smi: {e}"))?;
        if !out.status.success() {
            return Err(format!("nvidia-smi {}: {}", args[0], out.status));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }
    fn gpus(tree: &HashSet<u32>) -> (Vec<GpuSample>, Option<String>) {
        let csv = "--format=csv,noheader,nounits";
        let rows = match Self::smi(&["--query-gpu=index,uuid,utilization.gpu,memory.used", csv]) {
            Ok(t) => parse_gpu_rows(&t),
            Err(e) => return (vec![], Some(e)),
        };
        let Some(rows) = rows.filter(|r| !r.is_empty()) else {
            return (vec![], Some("nvidia-smi: no GPU readings could be parsed".into()));
        };
        let apps = Self::smi(&["--query-compute-apps=gpu_uuid,pid,used_memory", csv]).ok().and_then(|t| parse_compute_apps(&t));
        let Some(apps) = apps else {
            // Own use cannot be told apart: report whole-GPU figures and say so.
            let g = rows.iter().map(|g| GpuSample { util_pct: g.util_pct, mem_used_mib: g.mem_used_mib }).collect();
            return (g, Some("per-process GPU readings unavailable: own use not subtracted".into()));
        };
        let pmon = if apps.iter().any(|a| tree.contains(&a.1)) {
            Self::smi(&["pmon", "-c", "1", "-s", "u"]).ok().map(|t| parse_pmon(&t))
        } else {
            Some(vec![])
        };
        foreign_gpus(&rows, &apps, pmon.as_deref(), tree)
    }
}

impl Default for SystemSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Sampler for SystemSampler {
    fn sample(&mut self) -> Sample {
        let table = read_proc_table();
        let tree = own_tree(&table, self.root);
        let own_ticks = own_cpu_ticks(&table, &tree);
        let cur = std::fs::read_to_string("/proc/stat").ok().and_then(|t| parse_proc_stat(&t)).unwrap_or_default();
        let cpu_busy = match self.prev {
            Some((p, o)) => foreign_cpu_busy(p, cur, o, own_ticks),
            None => 0.0,
        };
        self.prev = Some((cur, own_ticks));
        // Fourth `/proc/loadavg` field is "running/total" scheduling entities, that is threads:
        // our own runnable threads are subtracted in the same unit.
        let running = std::fs::read_to_string("/proc/loadavg")
            .ok()
            .and_then(|t| t.split_whitespace().nth(3).and_then(|x| x.split('/').next()?.parse::<u32>().ok()))
            .unwrap_or(0);
        let own_running = own_running_threads(&tree);
        let (gpus, gpu_error) = Self::gpus(&tree);
        Sample { cpu_busy, run_queue: foreign_run_queue(running, own_running), gpus, gpu_error }
    }
}
