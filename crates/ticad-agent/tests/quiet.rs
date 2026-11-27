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
    Sample { cpu_busy: cpu, run_queue: 0, gpus: vec![GpuSample { util_pct: 0.0, mem_used_mib: 500.0 }], gpu_error: None }
}

fn spec(settle: u64, timeout: u64) -> QuietSpec {
    QuietSpec { settle: secs(settle), timeout: secs(timeout), interval: secs(1), ..Default::default() }
}

// infrastructure, no requirement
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

// infrastructure, no requirement
#[test]
fn quiet_wait_times_out_as_not_measured() {
    let mut clock = FakeClock(Duration::ZERO);
    let out = wait_with(&spec(10, 30), &mut Script(vec![load(0.95)], 0), &mut clock);
    assert!(!out.is_quiet());
    assert!(matches!(out, Outcome::TimedOut(_)));
    assert_eq!(out.to_json()["status"], "not measured");
    assert!(out.report().waited >= secs(30));
}

// infrastructure, no requirement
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

// infrastructure, no requirement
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
    // Waited-for children's time (fields 16 and 17) is included.
    let p = parse_pid_stat("42 (x) S 7 0 0 0 0 0 0 0 0 0 30 12 5 6 20").unwrap();
    assert_eq!(p, (7, 53, 'S'));
}

// infrastructure, no requirement
#[test]
fn own_threads_and_children_are_excluded_by_classification() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    let stop = Arc::new(AtomicBool::new(false));
    let spin: Vec<_> = (0..4)
        .map(|_| {
            let s = stop.clone();
            std::thread::spawn(move || {
                let mut x = 0u64;
                while !s.load(Ordering::Relaxed) {
                    x = std::hint::black_box(x.wrapping_add(1));
                }
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(200));
    let tree = own_tree(&read_proc_table(), std::process::id());
    // Spinning threads are runnable threads of our own process: all counted as ours.
    assert!(own_running_threads(&tree) >= 4, "own runnable threads: {}", own_running_threads(&tree));
    stop.store(true, Ordering::Relaxed);
    for h in spin {
        h.join().unwrap();
    }

    // A busy child process adds its CPU ticks to the own sum, and they stay when it is waited for.
    let mut child = std::process::Command::new("sh").args(["-c", "while :; do :; done"]).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let t = read_proc_table();
    let tree = own_tree(&t, std::process::id());
    assert!(tree.contains(&child.id()));
    let before = own_cpu_ticks(&t, &tree);
    child.kill().unwrap();
    child.wait().unwrap();
    let t = read_proc_table();
    let after = own_cpu_ticks(&t, &own_tree(&t, std::process::id()));
    assert!(after >= before, "own ticks fell from {before} to {after} when a child was waited for");

    // Classification on fixed samples: no clock, no second reading of this machine.
    let spec = QuietSpec::default();
    let prev = CpuTicks { busy: 1000, total: 2000 };
    // The machine's busy ticks rose by 800 of 1000 over the window; 4 threads of ours are among 5 runnable.
    let cur = CpuTicks { busy: 1800, total: 3000 };
    let sample = |own_prev: u64, own_cur: u64, machine_running: u32| Sample {
        cpu_busy: foreign_cpu_busy(prev, cur, own_prev, own_cur),
        run_queue: foreign_run_queue(machine_running, 4),
        ..Default::default()
    };
    // All 800 busy ticks are ours (100 to 900): nothing foreign, the machine is quiet.
    let own_only = sample(100, 900, 5);
    assert_eq!(own_only.cpu_busy, 0.0);
    assert_eq!(own_only.run_queue, 1);
    assert!(own_only.is_quiet(&spec));
    // 300 of the 800 busy ticks are ours and 500 are foreign: 0.5 of the machine, above the threshold.
    let shared = sample(100, 400, 5);
    assert!((shared.cpu_busy - 0.5).abs() < 1e-9, "{}", shared.cpu_busy);
    assert!(!shared.is_quiet(&spec));
    // Our 4 threads are 4 of 7 runnable: 3 foreign, above the run-queue limit.
    let busy_queue = sample(100, 900, 7);
    assert_eq!(busy_queue.run_queue, 3);
    assert!(!busy_queue.is_quiet(&spec));
    // A machine with fewer runnable entities than our own count never goes negative.
    assert_eq!(foreign_run_queue(2, 4), 0);
}

// infrastructure, no requirement
#[test]
fn gpu_load_is_split_into_own_and_foreign() {
    let rows = parse_gpu_rows("0, GPU-aaa, 90, 5000\n1, GPU-bbb, 20, 1000\n").unwrap();
    assert_eq!(rows.len(), 2);
    assert!(parse_gpu_rows("0, GPU-aaa, [N/A], 5000").is_none());
    let apps = parse_compute_apps("GPU-aaa, 100, 3000\nGPU-aaa, 555, 2000\nGPU-bbb, 555, 900\n").unwrap();
    let pmon = parse_pmon("# gpu pid type sm mem enc dec jpg ofa command\n# Idx # C/G % % % % % % name\n 0 100 C 70 10 - - - - mine\n 0 555 C 5 1 - - - - other\n 1 555 C - - - - - - other\n");
    assert_eq!(pmon.len(), 3);
    let tree: std::collections::HashSet<u32> = [100].into();
    let (g, note) = foreign_gpus(&rows, &apps, Some(&pmon), &tree);
    assert!(note.is_none());
    assert_eq!(g[0], GpuSample { util_pct: 20.0, mem_used_mib: 2000.0 });
    assert_eq!(g[1], GpuSample { util_pct: 20.0, mem_used_mib: 1000.0 });
    // Without per-process utilisation, our use is not subtracted and the report says so.
    let (g, note) = foreign_gpus(&rows, &apps, None, &tree);
    assert_eq!(g[0].util_pct, 90.0);
    assert!(note.is_some());
}

// infrastructure, no requirement
#[test]
fn unavailable_gpu_reading_is_recorded_and_can_be_required() {
    let none = Sample { gpu_error: Some("nvidia-smi: not found".into()), ..Default::default() };
    let mut s = QuietSpec::default();
    assert!(none.is_quiet(&s));
    assert_eq!(Trace(vec![(Duration::ZERO, none.clone())]).to_json()[0]["gpu_error"], "nvidia-smi: not found");
    s.require_gpu = true;
    assert!(!none.is_quiet(&s));
    assert!(!Sample::default().is_quiet(&s));
    assert!(load(0.0).is_quiet(&s));
}

// infrastructure, no requirement
#[test]
fn dropping_a_guard_stops_its_thread() {
    let g = guard(&QuietSpec { interval: Duration::from_millis(10), ..Default::default() });
    std::thread::sleep(Duration::from_millis(50));
    let t = std::time::Instant::now();
    drop(g);
    assert!(t.elapsed() < Duration::from_secs(5));
}

// infrastructure, no requirement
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
