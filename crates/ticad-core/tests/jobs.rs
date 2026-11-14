use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use ticad_core::jobs::{JobClass, Jobs};

#[test]
fn jobs_interactive_waits_at_most_one_task() {
    let jobs = Jobs::new(4);
    let stop = Arc::new(AtomicBool::new(false));
    let s2 = stop.clone();
    let fg = jobs.spawn(JobClass::Foreground, "fg", move |ctx| {
        ctx.scope(|s| {
            for _ in 0..5000 {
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
    let t0 = Instant::now();
    let h = jobs.spawn(JobClass::Interactive, "i", move |_| Instant::now());
    let started = h.recv_timeout(Duration::from_secs(5)).expect("ran").unwrap();
    let lat = started.duration_since(t0);
    stop.store(true, Ordering::Relaxed);
    fg.recv().unwrap().unwrap();
    assert!(lat < Duration::from_millis(100), "latency {lat:?}");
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
    hi.recv_timeout(Duration::from_secs(5)).expect("interactive").unwrap();
    fg.recv_timeout(Duration::from_secs(5)).expect("foreground").unwrap();
    let n = bg.recv_timeout(Duration::from_secs(5)).expect("background").unwrap();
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
    hi.recv_timeout(Duration::from_secs(5)).expect("interactive").unwrap();
    std::thread::sleep(Duration::from_millis(20));
    after.store(true, Ordering::SeqCst);
    fg.recv_timeout(Duration::from_secs(10)).expect("foreground").unwrap();
    assert_eq!(seen.lock().unwrap().len(), 4, "workers used after the interrupt");
}
