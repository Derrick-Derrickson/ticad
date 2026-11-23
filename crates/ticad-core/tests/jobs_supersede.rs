use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;
use ticad_core::jobs::{JobClass, JobHandle, Jobs};

/// A job of `n` 1 ms tasks; reports each task start on `started`.
fn ticking(
    jobs: &Jobs,
    class: JobClass,
    key: &str,
    n: usize,
    ran: Arc<AtomicUsize>,
    started: mpsc::Sender<()>,
) -> JobHandle<usize> {
    jobs.spawn(class, key, move |ctx| {
        ctx.scope(|s| {
            for _ in 0..n {
                let (ran, started) = (ran.clone(), started.clone());
                s.spawn(move || {
                    let _ = started.send(());
                    ran.fetch_add(1, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(1));
                });
            }
        });
        ran.load(Ordering::SeqCst)
    })
}

#[test]
fn jobs_same_key_supersedes_within_one_task() {
    let workers = 2;
    let jobs = Jobs::new(workers);
    let ran = Arc::new(AtomicUsize::new(0));
    let (tx, rx) = mpsc::channel();
    let old = ticking(&jobs, JobClass::Pipeline, "k", 5000, ran.clone(), tx);
    rx.recv_timeout(Duration::from_secs(5)).expect("started");
    let before = ran.load(Ordering::SeqCst);
    let new = jobs.spawn(JobClass::Pipeline, "k", |_| 7);
    assert_eq!(new.recv_timeout(Duration::from_secs(5)).unwrap().unwrap(), 7);
    std::thread::sleep(Duration::from_millis(100));
    let after = ran.load(Ordering::SeqCst);
    assert!(after - before <= workers + 1, "{} tasks ran", after - before);
    assert!(after < 5000);
    // Its result is never delivered.
    assert!(old.recv_timeout(Duration::from_millis(200)).is_none());
    assert!(jobs.list().is_empty());
}

#[test]
fn jobs_foreground_not_superseded() {
    let jobs = Jobs::new(2);
    let ran = Arc::new(AtomicUsize::new(0));
    let (tx, rx) = mpsc::channel();
    let a = ticking(&jobs, JobClass::Foreground, "k", 50, ran.clone(), tx);
    rx.recv_timeout(Duration::from_secs(5)).expect("started");
    let b = jobs.spawn(JobClass::Foreground, "k", |_| 1usize);
    assert_eq!(b.recv().unwrap().unwrap(), 1);
    assert_eq!(a.recv().unwrap().unwrap(), 50);
}

#[test]
fn jobs_cancel_takes_effect_within_one_task() {
    let workers = 2;
    let jobs = Jobs::new(workers);
    let ran = Arc::new(AtomicUsize::new(0));
    let (tx, rx) = mpsc::channel();
    let h = ticking(&jobs, JobClass::Foreground, "c", 5000, ran.clone(), tx);
    rx.recv_timeout(Duration::from_secs(5)).expect("started");
    assert_eq!(jobs.list().len(), 1);
    let before = ran.load(Ordering::SeqCst);
    assert!(jobs.cancel("c"));
    let total = h
        .recv_timeout(Duration::from_secs(5))
        .expect("returns")
        .unwrap();
    assert!(total - before <= workers + 1, "{} tasks ran", total - before);
    assert!(total < 5000);
    assert!(!jobs.cancel("c"));
}

#[test]
fn jobs_progress_is_tasks_done_over_known() {
    let jobs = Jobs::new(2);
    let (rep_tx, rep_rx) = mpsc::channel::<()>();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let h = jobs.spawn_titled(JobClass::Background, "p", "Indexing", move |ctx| {
        assert!(!ctx.cancelled());
        ctx.progress(0, 4);
        rep_tx.send(()).unwrap();
        go_rx.recv().unwrap();
        ctx.progress(3, 4);
        rep_tx.send(()).unwrap();
        go_rx.recv().unwrap();
        ctx.progress(9, 4);
        rep_tx.send(()).unwrap();
        go_rx.recv().unwrap();
    });
    rep_rx.recv().unwrap();
    let l = jobs.list();
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].class, JobClass::Background);
    assert_eq!(l[0].key, "p");
    assert_eq!(l[0].title, "Indexing");
    assert_eq!(l[0].progress, Some((0, 4)));
    go_tx.send(()).unwrap();
    rep_rx.recv().unwrap();
    assert_eq!(jobs.list()[0].progress, Some((3, 4)));
    go_tx.send(()).unwrap();
    rep_rx.recv().unwrap();
    // Never more done than known.
    assert_eq!(jobs.list()[0].progress, Some((4, 4)));
    go_tx.send(()).unwrap();
    h.recv().unwrap().unwrap();
}
