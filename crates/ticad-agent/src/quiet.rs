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
            "gpu_util_max": self.gpu_util_max, "gpu_mem_max_mib": self.gpu_mem_max_mib,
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
    pub gpus: Vec<GpuSample>,
}

impl Sample {
    pub fn is_quiet(&self, s: &QuietSpec) -> bool {
        self.cpu_busy < s.cpu_busy_max
            && self.run_queue < s.run_queue_max
            && self.gpus.iter().all(|g| g.util_pct < s.gpu_util_max && s.gpu_mem_max_mib.is_none_or(|m| g.mem_used_mib < m))
    }
    fn to_json(&self, t: Duration) -> Value {
        json!({
            "t_s": t.as_secs_f64(), "cpu_busy": self.cpu_busy, "run_queue": self.run_queue,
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
    pub fn report(&self) -> &Report {
        match self {
            Verdict::Valid(r) | Verdict::Void(r) => r,
        }
    }
    pub fn to_json(&self) -> Value {
        self.report().to_json(if self.is_void() { "void" } else { "valid" })
    }
}

struct GuardState {
    sampler: Box<dyn Sampler + Send>,
    trace: Trace,
    void: bool,
    start: Instant,
}

/// Keeps sampling during a measurement. Call [`Guard::finish`] when the measurement ends.
pub struct Guard {
    spec: QuietSpec,
    state: Arc<Mutex<GuardState>>,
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
        let state = GuardState { sampler, trace: Trace::default(), void: false, start: Instant::now() };
        Guard { spec: spec.clone(), state: Arc::new(Mutex::new(state)), stop: Arc::new(AtomicBool::new(false)), worker: None }
    }
    fn spawn(&mut self) {
        let (state, stop, spec) = (self.state.clone(), self.stop.clone(), self.spec.clone());
        self.worker = Some(std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                Guard::poll_state(&state, &spec);
                std::thread::sleep(spec.interval);
            }
        }));
    }
    fn poll_state(state: &Arc<Mutex<GuardState>>, spec: &QuietSpec) {
        let mut st = state.lock().unwrap();
        let s = st.sampler.sample();
        st.void |= !s.is_quiet(spec);
        let t = st.start.elapsed();
        st.trace.0.push((t, s));
    }
    /// Take one reading now.
    pub fn poll(&self) {
        Guard::poll_state(&self.state, &self.spec);
    }
    /// True once any reading has been above a threshold.
    pub fn is_void(&self) -> bool {
        self.state.lock().unwrap().void
    }
    pub fn finish(mut self) -> Verdict {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        self.poll();
        let st = self.state.lock().unwrap();
        let r = Report { spec: self.spec.clone(), samples: st.trace.clone(), waited: st.start.elapsed() };
        if st.void {
            Verdict::Void(r)
        } else {
            Verdict::Valid(r)
        }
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

/// Parse a `/proc/PID/stat` line into (parent pid, user+system ticks, state letter).
pub fn parse_pid_stat(text: &str) -> Option<(u32, u64, char)> {
    let rest = &text[text.rfind(')')? + 1..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    // f[0] state, f[1] parent, f[11] user ticks, f[12] system ticks.
    let ticks = f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?;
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

/// Reads this machine: `/proc` for CPU and run queue, a driver query for each GPU.
pub struct SystemSampler {
    prev: Option<(CpuTicks, u64)>,
    root: u32,
}

impl SystemSampler {
    pub fn new() -> Self {
        SystemSampler { prev: None, root: std::process::id() }
    }
    fn gpus() -> Vec<GpuSample> {
        let out = std::process::Command::new("nvidia-smi")
            .args(["--query-gpu=utilization.gpu,memory.used", "--format=csv,noheader,nounits"])
            .stderr(std::process::Stdio::null())
            .output();
        let Ok(out) = out else { return vec![] };
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| {
                let mut p = l.split(',').map(|x| x.trim().parse::<f64>());
                Some(GpuSample { util_pct: p.next()?.ok()?, mem_used_mib: p.next()?.ok()? })
            })
            .collect()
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
        let own_ticks: u64 = tree.iter().filter_map(|p| table.get(p)).map(|x| x.1).sum();
        let own_running = tree.iter().filter_map(|p| table.get(p)).filter(|x| x.2 == 'R').count() as u32;
        let cur = std::fs::read_to_string("/proc/stat").ok().and_then(|t| parse_proc_stat(&t)).unwrap_or_default();
        let cpu_busy = match self.prev {
            Some((p, o)) => foreign_cpu_busy(p, cur, o, own_ticks),
            None => 0.0,
        };
        self.prev = Some((cur, own_ticks));
        // Fourth `/proc/loadavg` field is "running/total" scheduling entities.
        let running = std::fs::read_to_string("/proc/loadavg")
            .ok()
            .and_then(|t| t.split_whitespace().nth(3).and_then(|x| x.split('/').next()?.parse::<u32>().ok()))
            .unwrap_or(0);
        Sample { cpu_busy, run_queue: running.saturating_sub(own_running), gpus: Self::gpus() }
    }
}
