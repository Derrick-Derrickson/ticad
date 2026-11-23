use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use ticad_core::jobs::{JobClass, Jobs};

#[test]
fn jobs_interactive_waits_at_most_one_task() {
    let workers = 4;
    let jobs = Jobs::new(workers);
    let stop = Arc::new(AtomicBool::new(false));
    let started = Arc::new(AtomicUsize::new(0));
    let (s2, st2) = (stop.clone(), started.clone());
    let fg = jobs.spawn(JobClass::Foreground, "fg", move |ctx| {
        ctx.scope(|s| {
            for _ in 0..5000 {
                let (stop, started) = (s2.clone(), st2.clone());
                s.spawn(move || {
                    started.fetch_add(1, Ordering::SeqCst);
                    if !stop.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                });
            }
        });
    });
    std::thread::sleep(Duration::from_millis(50));
    let before = started.load(Ordering::SeqCst);
    let (st3, stop3) = (started.clone(), stop.clone());
    let h = jobs.spawn(JobClass::Interactive, "i", move |_| {
        let at_start = st3.load(Ordering::SeqCst);
        stop3.store(true, Ordering::Relaxed);
        at_start
    });
    let at_start = h
        .recv_timeout(Duration::from_secs(5))
        .expect("ran")
        .unwrap();
    fg.recv().unwrap().unwrap();
    // Each worker may finish the task it is on and start at most one more.
    let extra = at_start - before;
    assert!(
        extra <= workers,
        "{extra} foreground tasks started after the interactive spawn"
    );
}

#[test]
fn jobs_classes_run_in_priority_order() {
    let jobs = Jobs::new(1);
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let (started_tx, started_rx) = mpsc::channel::<()>();
    let blocker = jobs.spawn(JobClass::Interactive, "block", move |_| {
        started_tx.send(()).unwrap();
        gate_rx.recv().unwrap();
    });
    started_rx.recv().unwrap();
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut hs = Vec::new();
    for c in [
        JobClass::Background,
        JobClass::Foreground,
        JobClass::Pipeline,
        JobClass::Interactive,
    ] {
        let o = order.clone();
        hs.push(jobs.spawn(c, "j", move |_| o.lock().unwrap().push(c)));
    }
    gate_tx.send(()).unwrap();
    blocker.recv().unwrap().unwrap();
    for h in hs {
        h.recv().unwrap().unwrap();
    }
    assert_eq!(
        *order.lock().unwrap(),
        vec![
            JobClass::Interactive,
            JobClass::Pipeline,
            JobClass::Foreground,
            JobClass::Background
        ]
    );
}

#[test]
fn jobs_result_arrives_on_channel_without_blocking() {
    let jobs = Jobs::new(2);
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let done = Arc::new(AtomicUsize::new(0));
    let d = done.clone();
    let t0 = Instant::now();
    let h = jobs.spawn(JobClass::Foreground, "k", move |ctx| {
        go_rx.recv().unwrap();
        ctx.scope(|s| {
            for _ in 0..8 {
                let d = d.clone();
                s.spawn(move || {
                    d.fetch_add(1, Ordering::SeqCst);
                });
            }
        });
        42
    });
    assert!(t0.elapsed() < Duration::from_millis(50), "spawn blocked");
    assert!(h.try_recv().is_none());
    go_tx.send(()).unwrap();
    assert_eq!(h.recv().unwrap().unwrap(), 42);
    assert_eq!(done.load(Ordering::SeqCst), 8);
}

#[test]
fn jobs_lower_classes_complete_after_higher_class_interrupts() {
    let jobs = Jobs::new(2);
    let fg = jobs.spawn(JobClass::Foreground, "fg", |ctx| {
        ctx.scope(|s| {
            for _ in 0..300 {
                s.spawn(|| std::thread::sleep(Duration::from_millis(1)));
            }
        });
    });
    std::thread::sleep(Duration::from_millis(20));
    let hi = jobs.spawn(JobClass::Interactive, "i", |_| {
        std::thread::sleep(Duration::from_millis(100));
    });
    let bg = jobs.spawn(JobClass::Background, "bg", |ctx| {
        let n = AtomicUsize::new(0);
        ctx.scope(|s| {
            s.spawn(|| {
                n.fetch_add(1, Ordering::SeqCst);
            });
        });
        n.load(Ordering::SeqCst)
    });
    hi.recv_timeout(Duration::from_secs(5))
        .expect("interactive")
        .unwrap();
    fg.recv_timeout(Duration::from_secs(5))
        .expect("foreground")
        .unwrap();
    let n = bg
        .recv_timeout(Duration::from_secs(5))
        .expect("background")
        .unwrap();
    assert_eq!(n, 1);
}

#[test]
fn jobs_scope_uses_all_workers_after_higher_class_finishes() {
    let jobs = Jobs::new(4);
    let after = Arc::new(AtomicBool::new(false));
    let seen = Arc::new(Mutex::new(std::collections::HashSet::new()));
    let (a, s2) = (after.clone(), seen.clone());
    let fg = jobs.spawn(JobClass::Foreground, "fg", move |ctx| {
        ctx.scope(|s| {
            for _ in 0..1500 {
                let (a, s2) = (a.clone(), s2.clone());
                s.spawn(move || {
                    if a.load(Ordering::SeqCst) {
                        s2.lock().unwrap().insert(std::thread::current().id());
                    }
                    std::thread::sleep(Duration::from_millis(1));
                });
            }
        });
    });
    std::thread::sleep(Duration::from_millis(50));
    let hi = jobs.spawn(JobClass::Interactive, "i", |_| ());
    hi.recv_timeout(Duration::from_secs(5))
        .expect("interactive")
        .unwrap();
    std::thread::sleep(Duration::from_millis(20));
    after.store(true, Ordering::SeqCst);
    fg.recv_timeout(Duration::from_secs(10))
        .expect("foreground")
        .unwrap();
    assert_eq!(
        seen.lock().unwrap().len(),
        4,
        "workers used after the interrupt"
    );
}

#[test]
fn jobs_rayon_inside_job_does_not_deadlock_with_higher_class_beneath() {
    let jobs = Jobs::new(3);
    let hi = jobs.spawn(JobClass::Interactive, "i", |_| {
        rayon::join(
            || std::thread::sleep(Duration::from_millis(200)),
            || std::thread::sleep(Duration::from_millis(600)),
        );
    });
    std::thread::sleep(Duration::from_millis(100));
    let n = Arc::new(AtomicUsize::new(0));
    let n2 = n.clone();
    let fg = jobs.spawn(JobClass::Foreground, "fg", move |ctx| {
        ctx.scope(|s| {
            for _ in 0..50 {
                let n = n2.clone();
                s.spawn(move || {
                    std::thread::sleep(Duration::from_millis(1));
                    n.fetch_add(1, Ordering::SeqCst);
                });
            }
        });
    });
    hi.recv_timeout(Duration::from_secs(5))
        .expect("interactive")
        .unwrap();
    fg.recv_timeout(Duration::from_secs(5))
        .expect("foreground")
        .unwrap();
    assert_eq!(n.load(Ordering::SeqCst), 50);
}

#[test]
fn jobs_rayon_inside_scope_tasks_of_every_class_completes() {
    let jobs = Jobs::new(3);
    let mut hs = Vec::new();
    for c in [
        JobClass::Background,
        JobClass::Foreground,
        JobClass::Pipeline,
        JobClass::Interactive,
    ] {
        hs.push(jobs.spawn(c, "j", |ctx| {
            let sum = AtomicUsize::new(0);
            ctx.scope(|s| {
                for _ in 0..20 {
                    s.spawn(|| {
                        rayon::join(
                            || std::thread::sleep(Duration::from_millis(2)),
                            || {
                                sum.fetch_add(1, Ordering::SeqCst);
                            },
                        );
                    });
                }
            });
            sum.load(Ordering::SeqCst)
        }));
    }
    for h in hs {
        assert_eq!(
            h.recv_timeout(Duration::from_secs(10))
                .expect("finished")
                .unwrap(),
            20
        );
    }
}

fn scope_uses_all_workers_while_lower_class_yields(lower: JobClass, higher: JobClass) {
    let jobs = Jobs::new(4);
    let stop = Arc::new(AtomicBool::new(false));
    let s2 = stop.clone();
    let low = jobs.spawn(lower, "low", move |ctx| {
        ctx.scope(|s| {
            for _ in 0..4000 {
                let stop = s2.clone();
                s.spawn(move || {
                    if !stop.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                });
            }
        });
    });
    std::thread::sleep(Duration::from_millis(50));
    let seen = Arc::new(Mutex::new(std::collections::HashSet::new()));
    let s3 = seen.clone();
    let hi = jobs.spawn(higher, "high", move |ctx| {
        ctx.scope(|s| {
            for _ in 0..200 {
                let s3 = s3.clone();
                s.spawn(move || {
                    s3.lock().unwrap().insert(std::thread::current().id());
                    std::thread::sleep(Duration::from_millis(2));
                });
            }
        });
    });
    hi.recv_timeout(Duration::from_secs(10))
        .expect("higher")
        .unwrap();
    stop.store(true, Ordering::Relaxed);
    low.recv_timeout(Duration::from_secs(10))
        .expect("lower")
        .unwrap();
    assert_eq!(
        seen.lock().unwrap().len(),
        4,
        "workers used by the higher class"
    );
}

#[test]
fn jobs_interactive_scope_uses_all_workers_while_foreground_yields() {
    scope_uses_all_workers_while_lower_class_yields(JobClass::Foreground, JobClass::Interactive);
}

#[test]
fn jobs_pipeline_scope_uses_all_workers_while_foreground_yields() {
    scope_uses_all_workers_while_lower_class_yields(JobClass::Foreground, JobClass::Pipeline);
}

fn wait<R>(h: &ticad_core::jobs::JobHandle<R>, what: &str) -> R {
    match h.recv_timeout(Duration::from_secs(10)) {
        Some(r) => r.unwrap(),
        None => panic!("{what} did not finish (deadlock?)"),
    }
}

#[test]
fn jobs_lower_class_does_not_start_on_stolen_nested_rayon_work_of_higher_class() {
    // An idle worker steals the outer join's second half; while it waits in the nested join it
    // must not start the background job (or its helpers) on top of the interactive work.
    let jobs = Jobs::new(3);
    let hi = jobs.spawn(JobClass::Interactive, "i", |_| {
        rayon::join(
            || std::thread::sleep(Duration::from_millis(400)),
            || {
                rayon::join(
                    || std::thread::sleep(Duration::from_millis(200)),
                    || std::thread::sleep(Duration::from_millis(400)),
                );
            },
        );
    });
    std::thread::sleep(Duration::from_millis(100));
    let bg = jobs.spawn(JobClass::Background, "bg", |ctx| {
        ctx.scope(|s| s.spawn(|| ()));
    });
    wait(&hi, "interactive");
    wait(&bg, "background");
}

/// Sum of 0..n by nested rayon joins down to leaves of one, sleeping a little at each leaf.
fn nested_sum(lo: u64, hi: u64) -> u64 {
    if hi - lo == 1 {
        std::thread::sleep(Duration::from_micros(200));
        return lo;
    }
    let mid = lo + (hi - lo) / 2;
    let (a, b) = rayon::join(|| nested_sum(lo, mid), || nested_sum(mid, hi));
    a + b
}

#[test]
fn jobs_nested_rayon_in_jobs_and_tasks_of_mixed_classes_completes() {
    use rayon::prelude::*;
    let jobs = Jobs::new(4);
    let classes = [
        JobClass::Background,
        JobClass::Interactive,
        JobClass::Foreground,
        JobClass::Pipeline,
    ];
    let mut hs = Vec::new();
    for round in 0..3 {
        for (k, &c) in classes.iter().enumerate() {
            // Jobs that use rayon directly, nested joins and par_iter.
            hs.push(jobs.spawn(c, format!("direct{round}"), |_| {
                let a = nested_sum(0, 32);
                let b: u64 = (0..32u64)
                    .into_par_iter()
                    .map(|i| nested_sum(i, i + 2))
                    .sum();
                a + b - 496 - (0..32u64).map(|i| 2 * i + 1).sum::<u64>() + 1
            }));
            // Jobs whose scope tasks use nested rayon.
            hs.push(jobs.spawn(c, format!("scope{round}"), |ctx| {
                let sum = AtomicUsize::new(0);
                ctx.scope(|s| {
                    for _ in 0..12 {
                        s.spawn(|| {
                            let v: u64 = (0..8u64)
                                .into_par_iter()
                                .map(|i| nested_sum(0, i + 1))
                                .sum();
                            assert_eq!(v, (0..8u64).map(|i| i * (i + 1) / 2).sum::<u64>());
                            sum.fetch_add(1, Ordering::SeqCst);
                        });
                    }
                });
                (sum.load(Ordering::SeqCst) == 12) as u64
            }));
            std::thread::sleep(Duration::from_millis(3 + (round * 4 + k) as u64 % 7));
        }
    }
    for (i, h) in hs.iter().enumerate() {
        assert_eq!(wait(h, &format!("job {i}")), 1, "job {i}");
    }
}

#[test]
fn jobs_lower_class_scope_while_higher_class_waits_in_nested_par_iter() {
    use rayon::prelude::*;
    for lower in [
        JobClass::Pipeline,
        JobClass::Foreground,
        JobClass::Background,
    ] {
        let jobs = Jobs::new(3);
        let hi = jobs.spawn(JobClass::Interactive, "i", |_| {
            (0..6u64)
                .into_par_iter()
                .map(|i| {
                    rayon::join(
                        || std::thread::sleep(Duration::from_millis(20 + 10 * i)),
                        || std::thread::sleep(Duration::from_millis(60)),
                    );
                    i
                })
                .sum::<u64>()
        });
        std::thread::sleep(Duration::from_millis(10));
        let lo = jobs.spawn(lower, "lo", |ctx| {
            let n = AtomicUsize::new(0);
            ctx.scope(|s| {
                for _ in 0..20 {
                    s.spawn(|| {
                        rayon::join(
                            || std::thread::sleep(Duration::from_millis(1)),
                            || rayon::join(|| (), || ()),
                        );
                        n.fetch_add(1, Ordering::SeqCst);
                    });
                }
            });
            n.load(Ordering::SeqCst)
        });
        assert_eq!(wait(&hi, "interactive"), 15);
        assert_eq!(wait(&lo, "lower"), 20);
    }
}

#[test]
fn jobs_same_class_job_starts_on_a_free_worker_while_another_waits_in_rayon() {
    // The first job waits in a join whose other half is stolen; a pump picked up by that
    // waiting thread cannot start a second job of the same class there, so another worker must.
    let jobs = Jobs::new(3);
    let (tx, rx) = mpsc::channel::<()>();
    let a = jobs.spawn(JobClass::Foreground, "a", move |_| {
        rayon::join(
            || std::thread::sleep(Duration::from_millis(5)),
            || {
                tx.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(1500));
            },
        );
    });
    rx.recv().unwrap();
    std::thread::sleep(Duration::from_millis(20));
    let t0 = Instant::now();
    let b = jobs.spawn(JobClass::Foreground, "b", |_| ());
    wait(&b, "second job");
    assert!(
        t0.elapsed() < Duration::from_millis(1000),
        "second job waited {:?} for the first",
        t0.elapsed()
    );
    wait(&a, "first job");
}
