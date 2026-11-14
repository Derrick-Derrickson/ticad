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
    assert!(lat < Duration::from_millis(20), "latency {lat:?}");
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
