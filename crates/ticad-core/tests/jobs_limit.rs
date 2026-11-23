use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use ticad_core::jobs::{default_threads, threads_from_env, JobClass, Jobs};

/// Highest number of the 64 tasks of one job that ever ran at the same time.
fn peak_running(jobs: &Jobs) -> usize {
    let now = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    let (n2, p2) = (now.clone(), peak.clone());
    let h = jobs.spawn(JobClass::Foreground, "fan", move |ctx| {
        ctx.scope(|s| {
            for _ in 0..64 {
                let (n, p) = (n2.clone(), p2.clone());
                s.spawn(move || {
                    let c = n.fetch_add(1, Ordering::SeqCst) + 1;
                    p.fetch_max(c, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(3));
                    n.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
    });
    h.recv().unwrap().unwrap();
    peak.load(Ordering::SeqCst)
}

// req: REQ_UI_294
#[test]
fn req_ui_294_thread_limit_bounds_workers() {
    let jobs = Jobs::new(8);
    jobs.set_max_threads(2);
    assert_eq!(jobs.threads(), 2);
    assert!(peak_running(&jobs) <= 2);
    // Raised while idle: takes effect, and the wider pool really runs more at once.
    jobs.set_max_threads(4);
    assert_eq!(jobs.threads(), 4);
    let p = peak_running(&jobs);
    assert!(p <= 4);
    assert!(p > 2, "peak {p}");
}

#[test]
fn thread_limit_applies_after_running_job_and_keeps_queue() {
    let jobs = Jobs::new(4);
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let first = jobs.spawn(JobClass::Foreground, "a", move |_| {
        rx.recv().unwrap();
        1
    });
    let second = jobs.spawn(JobClass::Foreground, "b", |_| 2);
    jobs.set_max_threads(1);
    assert_eq!(jobs.threads(), 4, "not rebuilt while busy");
    tx.send(()).unwrap();
    assert_eq!(first.recv().unwrap().unwrap(), 1);
    assert_eq!(second.recv().unwrap().unwrap(), 2);
    let third = jobs.spawn(JobClass::Foreground, "c", |_| 3);
    assert_eq!(third.recv().unwrap().unwrap(), 3);
    assert_eq!(jobs.threads(), 1);
}

#[test]
fn thread_limit_default_follows_affinity() {
    let cores = ticad_platform::allowed_cores();
    assert_eq!(threads_from_env(None, cores), cores);
    if std::env::var_os("TICAD_THREADS").is_none() {
        assert_eq!(default_threads(), cores);
        assert_eq!(Jobs::with_default_threads().threads(), cores);
    }
}

#[test]
fn thread_limit_applies_when_last_job_finishes() {
    let jobs = Jobs::new(4);
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let h = jobs.spawn(JobClass::Foreground, "a", move |_| rx.recv().unwrap());
    jobs.set_max_threads(2);
    tx.send(()).unwrap();
    h.recv().unwrap().unwrap();
    // Nobody spawns or sets anything: the pool is rebuilt by the scheduler itself.
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while jobs.threads() != 2 {
        assert!(std::time::Instant::now() < end, "limit never applied");
        std::thread::yield_now();
    }
}

#[test]
fn thread_limit_stress_never_exceeded_after_lowering() {
    for i in 0..60 {
        let jobs = Jobs::new(8);
        let h = jobs.spawn(JobClass::Foreground, "warm", |_| 0);
        h.recv().unwrap().unwrap();
        jobs.set_max_threads(2);
        let p = peak_running(&jobs);
        assert!(p <= 2, "iteration {i}: peak {p}");
    }
}

#[test]
fn thread_limit_env_var() {
    assert_eq!(threads_from_env(Some("3"), 16), 3);
    assert_eq!(threads_from_env(Some(" 2 "), 16), 2);
    assert_eq!(threads_from_env(Some("0"), 16), 16);
    assert_eq!(threads_from_env(Some("abc"), 16), 16);
    assert_eq!(threads_from_env(Some(""), 16), 16);
}
