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
    Sample { cpu_busy: cpu, run_queue: 0, gpus: vec![GpuSample { util_pct: 0.0, mem_used_mib: 500.0 }], gpu_error: None, gpu_note: None }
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
    assert!(note.is_some(), "card 1 has over-limit load with 0% in pmon");
    assert_eq!(g[0], GpuSample { util_pct: 5.0, mem_used_mib: 2000.0 });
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

// infrastructure, no requirement
#[test]
fn foreign_gpu_from_one_pmon_reading() {
    use std::collections::HashSet;
    let rows = parse_gpu_rows("0, GPU-aaa, 85, 5000\n1, GPU-bbb, 25, 1000\n").unwrap();
    let apps = parse_compute_apps("GPU-aaa, 100, 3000\nGPU-aaa, 555, 2000\n").unwrap();
    // Own C+G process (100) has 70% sm; foreign (555) has 12%; card 1 has foreign '-' (0%).
    let pmon = parse_pmon(
        "# gpu pid type sm mem enc dec jpg ofa command\n\
         # Idx # C/G % % % % % % name\n\
         0 100 C+G 70 10 - - - - ticad\n\
         0 555 C 12 1 - - - - other\n\
         1 555 G - - - - - - Xorg\n",
    );
    let tree: HashSet<u32> = [100].into();
    // Card 0: pmon accounts for 82% >= 42.5% -> foreign_sm = 12.0 (not 85 - 70 = 15).
    // Card 1: whole-GPU 25% >= 10% and pmon accounts for 0% < 12.5% -> whole-GPU less own (25.0) + note.
    let (g, note) = foreign_gpus_with_limit(&rows, &apps, Some(&pmon), &tree, 10.0);
    assert_eq!(g[0], GpuSample { util_pct: 12.0, mem_used_mib: 2000.0 });
    assert_eq!(g[1], GpuSample { util_pct: 25.0, mem_used_mib: 1000.0 });
    assert!(note.is_some(), "shortfall note expected when pmon < half of over-limit whole-GPU");

    // When all cards are accounted for by pmon, no note.
    let rows0 = parse_gpu_rows("0, GPU-aaa, 85, 5000\n").unwrap();
    let (g0, note0) = foreign_gpus_with_limit(&rows0, &apps, Some(&pmon), &tree, 10.0);
    assert!(note0.is_none());
    assert_eq!(g0[0].util_pct, 12.0);

    // When pmon is unavailable (None), fall back to whole-GPU figure even with no compute apps, with note.
    let (g_none, note_none) = foreign_gpus_with_limit(&rows0, &[], None, &tree, 10.0);
    assert_eq!(g_none[0].util_pct, 85.0);
    assert!(note_none.is_some(), "fallback note expected when pmon is missing");
}

// infrastructure, no requirement
#[test]
fn own_load_classified_in_one_scan() {
    use std::collections::HashMap;
    let mut table = ProcTable::new();
    table.insert(10, (1, 100, 'S'));   // root (ticad)
    table.insert(11, (10, 50, 'R'));   // child
    table.insert(12, (11, 20, 'R'));   // grandchild
    table.insert(20, (1, 200, 'R'));   // foreign
    table.insert(21, (20, 30, 'S'));   // foreign child

    let mut runnable = HashMap::new();
    runnable.insert(10, 4); // 4 runnable threads in root
    runnable.insert(11, 2); // 2 runnable threads in child
    runnable.insert(12, 1); // 1 runnable thread in grandchild
    runnable.insert(20, 3); // 3 runnable threads in foreign
    runnable.insert(21, 0);

    let split = classify_runnable(&table, &runnable, 10);
    assert_eq!(split, RunQueueSplit { own: 7, foreign: 3 });
}

// infrastructure, no requirement
#[test]
#[ignore = "GPU machine test: saturates own thread pool on an idle machine"]
fn saturated_own_pool_is_not_foreign() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    let mut sampler = SystemSampler::new();
    // Prime CPU prev reading.
    let _ = sampler.sample();
    std::thread::sleep(Duration::from_millis(200));

    let mut baseline = Vec::new();
    for _ in 0..10 {
        baseline.push(sampler.sample().run_queue as f64);
        std::thread::sleep(Duration::from_millis(100));
    }
    let base_mean = baseline.iter().sum::<f64>() / baseline.len() as f64;

    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let stop = Arc::new(AtomicBool::new(false));
    let workers: Vec<_> = (0..threads)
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
    let mut loaded = Vec::new();
    for _ in 0..15 {
        loaded.push(sampler.sample().run_queue as f64);
        std::thread::sleep(Duration::from_millis(100));
    }
    stop.store(true, Ordering::Relaxed);
    for w in workers {
        w.join().unwrap();
    }

    let load_mean = loaded.iter().sum::<f64>() / loaded.len() as f64;
    assert!(
        load_mean - base_mean < 0.5,
        "foreign run queue mean rose from {base_mean:.3} to {load_mean:.3} while saturating own pool"
    );
}

// infrastructure, no requirement
#[test]
fn span_zero_keeps_todays_rule() {
    let s = QuietSpec { span: Duration::ZERO, ..spec(1, 10) };
    let trace = Trace(vec![
        (secs(0), load(0.0)),
        (secs(1), load(0.5)), // single spike
        (secs(2), load(0.0)),
    ]);
    let v = evaluate_trace(&trace, &s, secs(3));
    assert!(v.is_void(), "span=0 must void on any single over-limit sample");
}

// infrastructure, no requirement
#[test]
fn span_counts_elapsed_seconds_per_limit() {
    let s = QuietSpec {
        span: secs(3),
        cpu_busy_max: 0.10,
        run_queue_max: 2,
        gpu_util_max: 10.0,
        interval: secs(1),
        ..Default::default()
    };
    let gpu = |u: f64| Sample {
        cpu_busy: 0.0,
        run_queue: 0,
        gpus: vec![GpuSample { util_pct: u, mem_used_mib: 0.0 }],
        gpu_error: None,
        gpu_note: None,
    };
    let rq = |q: u32| Sample {
        cpu_busy: 0.0,
        run_queue: q,
        gpus: vec![GpuSample { util_pct: 0.0, mem_used_mib: 0.0 }],
        gpu_error: None,
        gpu_note: None,
    };

    // Alternating different quantities (CPU at t=1, RQ at t=2, GPU at t=3) do NOT combine to 3s.
    let alternating = Trace(vec![
        (secs(0), load(0.0)),
        (secs(1), load(0.5)),
        (secs(2), rq(5)),
        (secs(3), gpu(50.0)),
        (secs(4), load(0.0)),
        (secs(5), load(0.0)),
        (secs(6), load(0.0)),
        (secs(7), load(0.0)),
        (secs(8), load(0.0)),
        (secs(9), load(0.0)),
    ]);
    assert!(
        !evaluate_trace(&alternating, &s, secs(10)).is_void(),
        "different quantities must not add up into one span"
    );

    // 2 consecutive samples of CPU over limit (t=1, t=2 -> 1+1 = 2s < 3s) is valid.
    let two_cpu = Trace(vec![
        (secs(0), load(0.0)),
        (secs(1), load(0.2)),
        (secs(2), load(0.2)),
        (secs(3), load(0.0)),
        (secs(4), load(0.0)),
        (secs(5), load(0.0)),
        (secs(6), load(0.0)),
        (secs(7), load(0.0)),
        (secs(8), load(0.0)),
        (secs(9), load(0.0)),
    ]);
    assert!(!evaluate_trace(&two_cpu, &s, secs(10)).is_void());

    // 3 consecutive samples of CPU over limit (t=1, t=2, t=3 -> (3-1)+1 = 3s >= 3s) voids.
    let three_cpu = Trace(vec![
        (secs(0), load(0.0)),
        (secs(1), load(0.2)),
        (secs(2), load(0.2)),
        (secs(3), load(0.2)),
        (secs(4), load(0.0)),
        (secs(5), load(0.0)),
        (secs(6), load(0.0)),
        (secs(7), load(0.0)),
        (secs(8), load(0.0)),
        (secs(9), load(0.0)),
    ]);
    assert!(evaluate_trace(&three_cpu, &s, secs(10)).is_void());
}

// infrastructure, no requirement
#[test]
fn mean_over_limit_voids() {
    let s = QuietSpec {
        span: secs(3),
        cpu_busy_max: 0.10,
        run_queue_max: 2,
        interval: secs(1),
        ..Default::default()
    };
    // Alternating 1-second spikes: never 3s in a row, but mean CPU = 0.125 >= 0.10 -> void.
    let trace = Trace(vec![
        (secs(0), load(0.25)),
        (secs(1), load(0.0)),
        (secs(2), load(0.25)),
        (secs(3), load(0.0)),
    ]);
    assert!(evaluate_trace(&trace, &s, secs(4)).is_void());
}

// infrastructure, no requirement
#[test]
fn spikes_listed_in_report() {
    let s = QuietSpec {
        span: secs(3),
        cpu_busy_max: 0.10,
        run_queue_max: 2,
        gpu_util_max: 10.0,
        interval: secs(1),
        ..Default::default()
    };
    let spike = Sample {
        cpu_busy: 0.20,
        run_queue: 0,
        gpus: vec![GpuSample { util_pct: 42.5, mem_used_mib: 500.0 }],
        gpu_error: None,
        gpu_note: None,
    };
    let trace = Trace(vec![
        (secs(0), load(0.0)),
        (secs(1), spike),
        (secs(2), load(0.0)),
        (secs(3), load(0.0)),
        (secs(4), load(0.0)),
    ]);
    let v = evaluate_trace(&trace, &s, secs(5));
    assert!(!v.is_void());
    let j = v.to_json();
    assert_eq!(j["over_limit_count"], 1);
    assert_eq!(j["over_limit_samples"].as_array().unwrap().len(), 1);
    assert_eq!(j["over_limit_samples"][0]["t_s"], 1.0);
    let summary = v.summary();
    assert!(summary.contains("1 over limit"), "{summary}");
    assert!(summary.contains("42.5"), "{summary}");
}

// infrastructure, no requirement
#[test]
fn bound_miss_with_spikes_is_void_and_repeated() {
    let s = QuietSpec {
        span: secs(3),
        settle: secs(0),
        timeout: secs(60),
        interval: secs(1),
        ..Default::default()
    };
    let spike = load(0.15);
    let quiet_s = load(0.0);

    // Attempt 1: has a tolerated spike (mean 0.0375 < 0.10, span 1s < 3s) and misses bound ->
    // treated as void, repeated!
    // Attempt 2: clean (0 spikes) and meets bound -> Measured & bound_met=true.
    let attempt_idx = std::sync::atomic::AtomicUsize::new(0);
    let mut clock = FakeClock(Duration::ZERO);
    let out = run_with_quiet_using(
        &s,
        3,
        || {
            let idx = attempt_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
            if idx <= 2 {
                // before_wait (attempt 1) or guard (attempt 1):
                Script(vec![quiet_s.clone(), spike.clone(), quiet_s.clone(), quiet_s.clone()], 0)
            } else {
                Script(vec![quiet_s.clone()], 0)
            }
        },
        &mut clock,
        false,
        |g| {
            g.poll();
            g.poll();
            g.poll();
            if attempt_idx.load(std::sync::atomic::Ordering::Relaxed) == 2 {
                ("first", false)
            } else {
                ("second", true)
            }
        },
    );
    match out {
        RetryOutcome::Measured { value, bound_met, report, .. } => {
            assert_eq!(value, "second");
            assert!(bound_met);
            assert_eq!(report["attempts"].as_array().unwrap().len(), 2);
            assert_eq!(report["attempts"][0]["run"]["status"], "void");
            assert_eq!(report["attempts"][1]["run"]["status"], "valid");
        }
        RetryOutcome::NotMeasured { reason, .. } => panic!("unexpected NotMeasured: {reason}"),
    }

    // Now test: clean run (0 spikes) that misses bound -> Measured with bound_met=false (not repeated).
    let mut calls = 0usize;
    let mut clock2 = FakeClock(Duration::ZERO);
    let out2 = run_with_quiet_using(
        &s,
        3,
        || Script(vec![quiet_s.clone()], 0),
        &mut clock2,
        false,
        |g| {
            calls += 1;
            g.poll();
            ("clean-miss", false)
        },
    );
    assert_eq!(calls, 1);
    match out2 {
        RetryOutcome::Measured { value, bound_met, .. } => {
            assert_eq!(value, "clean-miss");
            assert!(!bound_met);
        }
        RetryOutcome::NotMeasured { reason, .. } => panic!("unexpected NotMeasured: {reason}"),
    }

    // Same tolerated-spike trace as attempt 1 above, but with the bound met -> Measured on attempt 1.
    let mut calls3 = 0usize;
    let mut clock3 = FakeClock(Duration::ZERO);
    let out3 = run_with_quiet_using(
        &s,
        3,
        || Script(vec![quiet_s.clone(), spike.clone(), quiet_s.clone(), quiet_s.clone()], 0),
        &mut clock3,
        false,
        |g| {
            calls3 += 1;
            g.poll();
            g.poll();
            g.poll();
            ("first-met", true)
        },
    );
    assert_eq!(calls3, 1);
    match out3 {
        RetryOutcome::Measured { value, bound_met, report, .. } => {
            assert_eq!(value, "first-met");
            assert!(bound_met);
            assert_eq!(report["attempts"].as_array().unwrap().len(), 1);
            assert_eq!(report["attempts"][0]["run"]["status"], "valid");
        }
        RetryOutcome::NotMeasured { reason, .. } => panic!("unexpected NotMeasured: {reason}"),
    }
}

// infrastructure, no requirement
#[test]
fn gpu_note_does_not_void_when_under_limit() {
    let spec = QuietSpec {
        require_gpu: true,
        gpu_util_max: 10.0,
        ..Default::default()
    };
    let with_note = Sample {
        cpu_busy: 0.0,
        run_queue: 0,
        gpus: vec![GpuSample { util_pct: 5.0, mem_used_mib: 100.0 }],
        gpu_error: None,
        gpu_note: Some("GPU 0: pmon accounted for 0% of 5% whole-GPU utilisation; using whole-GPU less own".into()),
    };
    assert!(with_note.is_quiet(&spec));

    let with_error = Sample {
        cpu_busy: 0.0,
        run_queue: 0,
        gpus: vec![],
        gpu_error: Some("nvidia-smi: failed".into()),
        gpu_note: None,
    };
    assert!(!with_error.is_quiet(&spec));
}

// infrastructure, no requirement
#[test]
fn recorded_traces_under_span_3() {
    fn load_attempts(json_str: &str) -> (QuietSpec, Vec<Trace>) {
        let v: serde_json::Value = serde_json::from_str(json_str).unwrap();
        let sp = &v["spec"];
        let spec = QuietSpec {
            cpu_busy_max: sp["cpu_busy_max"].as_f64().unwrap(),
            run_queue_max: sp["run_queue_max"].as_u64().unwrap() as u32,
            gpu_util_max: sp["gpu_util_max"].as_f64().unwrap(),
            gpu_mem_max_mib: sp["gpu_mem_max_mib"].as_f64(),
            require_gpu: sp["require_gpu"].as_bool().unwrap(),
            settle: Duration::from_secs_f64(sp["settle_s"].as_f64().unwrap()),
            timeout: Duration::from_secs_f64(sp["timeout_s"].as_f64().unwrap()),
            interval: Duration::from_secs_f64(sp["interval_s"].as_f64().unwrap()),
            span: Duration::ZERO,
        };
        let traces = v["attempts"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| {
                let samples = a["run"]["samples"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|s| {
                        let t = Duration::from_secs_f64(s["t_s"].as_f64().unwrap());
                        let gpus = s["gpus"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|g| GpuSample {
                                util_pct: g["util_pct"].as_f64().unwrap(),
                                mem_used_mib: g["mem_used_mib"].as_f64().unwrap(),
                            })
                            .collect();
                        let sample = Sample {
                            cpu_busy: s["cpu_busy"].as_f64().unwrap(),
                            run_queue: s["run_queue"].as_u64().unwrap() as u32,
                            gpus,
                            gpu_error: s["gpu_error"].as_str().map(String::from),
                            gpu_note: s["gpu_note"].as_str().map(String::from),
                        };
                        (t, sample)
                    })
                    .collect();
                Trace(samples)
            })
            .collect();
        (spec, traces)
    }

    let (mut spec_4070, traces_4070) =
        load_attempts(include_str!("data/quiet_latency_rtx4070.json"));
    let (mut spec_4070ti, traces_4070ti) =
        load_attempts(include_str!("data/quiet_latency_rtx4070ti.json"));

    spec_4070.span = secs(3);
    spec_4070ti.span = secs(3);

    let valid_4070: Vec<bool> = traces_4070
        .iter()
        .map(|t| !evaluate_trace(t, &spec_4070, secs(120)).is_void())
        .collect();
    assert_eq!(valid_4070, vec![false, false, false, false, false], "RTX 4070 at span 3");

    let valid_4070ti: Vec<bool> = traces_4070ti
        .iter()
        .map(|t| !evaluate_trace(t, &spec_4070ti, secs(120)).is_void())
        .collect();
    assert_eq!(valid_4070ti, vec![true, false, false, true, false], "RTX 4070 Ti at span 3");

    // Every void at span 3 voids on the run queue; only RTX 4070 Ti attempt 2 also voids on CPU.
    for (spec, traces, valid, also_cpu_indices, label) in [
        (&spec_4070, &traces_4070, &valid_4070, &[false; 5][..], "RTX 4070"),
        (&spec_4070ti, &traces_4070ti, &valid_4070ti, &[false, false, true, false, false][..], "RTX 4070 Ti"),
    ] {
        let rq_only = QuietSpec {
            cpu_busy_max: 1.1,
            gpu_util_max: 101.0,
            gpu_mem_max_mib: None,
            ..spec.clone()
        };
        let no_rq = QuietSpec {
            run_queue_max: u32::MAX,
            ..spec.clone()
        };
        for (i, ((t, &is_valid), &also_cpu)) in
            traces.iter().zip(valid.iter()).zip(also_cpu_indices.iter()).enumerate()
        {
            if !is_valid {
                assert!(
                    evaluate_trace(t, &rq_only, secs(120)).is_void(),
                    "{label} attempt {i} should still void on run_queue alone"
                );
                assert_eq!(
                    evaluate_trace(t, &no_rq, secs(120)).is_void(),
                    also_cpu,
                    "{label} attempt {i} voidness when run_queue_max is raised"
                );
            }
        }
    }

    // At span 5, 10 of 10 valid.
    spec_4070.span = secs(5);
    spec_4070ti.span = secs(5);
    assert!(traces_4070.iter().all(|t| !evaluate_trace(t, &spec_4070, secs(120)).is_void()));
    assert!(traces_4070ti.iter().all(|t| !evaluate_trace(t, &spec_4070ti, secs(120)).is_void()));
}
