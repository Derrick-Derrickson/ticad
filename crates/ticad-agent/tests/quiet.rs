use std::time::Duration;
use ticad_agent::quiet::*;

fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

/// Injected clock: sleeping advances time.
struct FakeClock(Duration);
impl Clock for FakeClock {
    fn now(&mut self) -> Duration {
        self.0
    }
    fn sleep(&mut self, d: Duration) {
        self.0 += d;
    }
}

/// Injected readings: one per sample, by index; the last one repeats.
struct Script(Vec<Sample>, usize);
impl Sampler for Script {
    fn sample(&mut self) -> Sample {
        let s = self.0[self.1.min(self.0.len() - 1)].clone();
        self.1 += 1;
        s
    }
}

fn load(cpu: f64) -> Sample {
    Sample { cpu_busy: cpu, run_queue: 0, gpus: vec![GpuSample { util_pct: 0.0, mem_used_mib: 500.0 }] }
}

fn spec(settle: u64, timeout: u64) -> QuietSpec {
    QuietSpec { settle: secs(settle), timeout: secs(timeout), interval: secs(1), ..Default::default() }
}

// req: none (infrastructure)
#[test]
fn quiet_wait_returns_only_after_settling_period_below_thresholds() {
    // 5 busy samples, quiet for 3, one busy spike (restarts the period), then quiet for good.
    let mut v = vec![load(0.9); 5];
    v.extend(vec![load(0.01); 3]);
    v.push(Sample { gpus: vec![GpuSample { util_pct: 80.0, mem_used_mib: 9000.0 }], ..load(0.01) });
    v.push(load(0.01));
    let mut clock = FakeClock(Duration::ZERO);
    let out = wait_with(&spec(10, 1000), &mut Script(v, 0), &mut clock);
    assert!(out.is_quiet());
    let r = out.report();
    // Quiet restarts at t=9 (after the GPU spike at t=8): returns 10 s later, at t=19.
    assert_eq!(r.waited, secs(19));
    assert_eq!(r.samples.0.len(), 20);
    assert_eq!(r.spec.settle, secs(10));
    assert_eq!(out.to_json()["spec"]["cpu_busy_max"], 0.1);
}

// req: none (infrastructure)
#[test]
fn quiet_wait_times_out_as_not_measured() {
    let mut clock = FakeClock(Duration::ZERO);
    let out = wait_with(&spec(10, 30), &mut Script(vec![load(0.95)], 0), &mut clock);
    assert!(!out.is_quiet());
    assert!(matches!(out, Outcome::TimedOut(_)));
    assert_eq!(out.to_json()["status"], "not measured");
    assert!(out.report().waited >= secs(30));
}

// req: none (infrastructure)
#[test]
fn quiet_guard_voids_run_when_foreign_load_rises() {
    let spec = spec(1, 10);
    let g = Guard::manual(&spec, Box::new(Script(vec![load(0.0), load(0.0), load(0.7), load(0.0)], 0)));
    g.poll();
    g.poll();
    assert!(!g.is_void());
    g.poll();
    assert!(g.is_void());
    let v = g.finish();
    assert!(v.is_void());
    assert_eq!(v.to_json()["status"], "void");
    assert!(v.report().samples.0.len() >= 4);

    let g = Guard::manual(&spec, Box::new(Script(vec![load(0.0)], 0)));
    g.poll();
    assert!(!g.finish().is_void());
}

// req: none (infrastructure)
#[test]
fn own_child_load_is_not_counted_as_foreign() {
    // The whole machine is 100 per cent busy, but all of it is our own tree.
    let prev = CpuTicks { busy: 1000, total: 2000 };
    let cur = CpuTicks { busy: 1400, total: 2400 };
    assert_eq!(foreign_cpu_busy(prev, cur, 50, 450), 0.0);
    // Half of it ours: the rest is foreign.
    assert!((foreign_cpu_busy(prev, cur, 50, 250) - 0.5).abs() < 1e-9);

    // The process tree includes grandchildren and excludes unrelated processes.
    let mut t = ProcTable::new();
    t.insert(10, (1, 0, 'S'));
    t.insert(11, (10, 0, 'R'));
    t.insert(12, (11, 0, 'R'));
    t.insert(20, (1, 0, 'R'));
    let tree = own_tree(&t, 10);
    assert!(tree.contains(&10) && tree.contains(&11) && tree.contains(&12));
    assert!(!tree.contains(&20));

    // A real child process is found in this process's tree.
    let mut child = std::process::Command::new("sleep").arg("5").spawn().unwrap();
    let tree = own_tree(&read_proc_table(), std::process::id());
    assert!(tree.contains(&child.id()));
    let _ = child.kill();
    let _ = child.wait();

    // Parsing of the kernel's formats.
    let c = parse_proc_stat("cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 2 3 4").unwrap();
    assert_eq!(c, CpuTicks { busy: 150, total: 1000 });
    let p = parse_pid_stat("42 (a b) c) R 7 0 0 0 0 0 0 0 0 0 30 12 0 0 20").unwrap();
    assert_eq!(p, (7, 42, 'R'));
}

// req: none (infrastructure)
#[test]
fn quiet_helper_issues_no_signal_and_no_priority_call() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/quiet.rs")).unwrap().to_lowercase();
    for bad in [
        "kill", "signal", "nice", "taskset", "cgroup", "setpriority", "sched_", "affinity", "libc", "ptrace", "pkill",
        "--persistence-mode", "--power-limit", "-pl", "--lock-gpu-clocks", "-lgc", "--applications-clocks", "--gpu-reset", "--compute-mode",
        "std::fs::write", "std::fs::remove", "openoptions",
    ] {
        assert!(!src.contains(bad), "quiet.rs must be read-only, found `{bad}`");
    }
    // The only program it starts is the driver's query interface.
    assert_eq!(src.matches("command::new(").count(), 1);
    assert!(src.contains("command::new(\"nvidia-smi\")") && src.contains("--query-gpu"));
}
