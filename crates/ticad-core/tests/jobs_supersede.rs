use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};
use ticad_core::jobs::{JobClass, JobHandle, Jobs};

const T: Duration = Duration::from_secs(10);

/// Tasks block here until the gate is opened.
#[derive(Clone, Default)]
struct Gate(Arc<(Mutex<bool>, Condvar)>);
impl Gate {
    fn wait(&self) {
        let mut open = self.0.0.lock().unwrap();
        while !*open {
            open = self.0.1.wait(open).unwrap();
        }
    }
    fn open(&self) {
        *self.0.0.lock().unwrap() = true;
        self.0.1.notify_all();
    }
}

/// Poll until `f` holds.
fn until(what: &str, mut f: impl FnMut() -> bool) {
    let t0 = Instant::now();
    while !f() {
        assert!(t0.elapsed() < T, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A job of `n` tasks that each count themselves in `started`, then block on `gate`. Returns
/// the number of tasks that started.
fn gated(
    jobs: &Jobs,
    class: JobClass,
    key: &str,
    n: usize,
    started: Arc<AtomicUsize>,
    gate: Gate,
) -> JobHandle<usize> {
    jobs.spawn(class, key, move |ctx| {
        ctx.scope(|s| {
            for _ in 0..n {
                let (started, gate) = (started.clone(), gate.clone());
                s.spawn(move || {
                    started.fetch_add(1, Ordering::SeqCst);
                    gate.wait();
                });
            }
        });
        started.load(Ordering::SeqCst)
    })
}

/// Supersede a gated job of `class`: once every worker is inside one of its tasks, spawn a
/// same-key job, release the gate and check that no further task started and no result arrives.
fn check_superseded(class: JobClass) {
    let workers = 2;
    let jobs = Jobs::new(workers);
    let started = Arc::new(AtomicUsize::new(0));
    let gate = Gate::default();
    let old = gated(&jobs, class, "k", 1000, started.clone(), gate.clone());
    until("all workers in a task", || {
        started.load(Ordering::SeqCst) == workers
    });
    let new = jobs.spawn(class, "k", |_| 7);
    gate.open();
    assert_eq!(new.recv_timeout(T).unwrap().unwrap(), 7);
    until("old job ended", || jobs.list().is_empty());
    // Exactly the tasks in flight at the supersede ran; none started after it.
    assert_eq!(started.load(Ordering::SeqCst), workers);
    // Its result is never delivered.
    assert!(old.try_recv().is_none());
    assert!(old.recv_timeout(Duration::from_millis(50)).is_none());
    assert!(old.recv().is_none());
}

#[test]
fn jobs_same_key_supersedes_within_one_task() {
    check_superseded(JobClass::Pipeline);
}

#[test]
fn jobs_interactive_same_key_supersedes() {
    check_superseded(JobClass::Interactive);
}

#[test]
fn jobs_foreground_not_superseded() {
    check_not_superseded(JobClass::Foreground);
}

#[test]
fn jobs_background_not_superseded() {
    check_not_superseded(JobClass::Background);
}

fn check_not_superseded(class: JobClass) {
    let jobs = Jobs::new(2);
    let started = Arc::new(AtomicUsize::new(0));
    let gate = Gate::default();
    let a = gated(&jobs, class, "k", 6, started.clone(), gate.clone());
    until("started", || started.load(Ordering::SeqCst) >= 1);
    let b = jobs.spawn(class, "k", |_| 1usize);
    gate.open();
    assert_eq!(b.recv_timeout(T).unwrap().unwrap(), 1);
    assert_eq!(a.recv_timeout(T).unwrap().unwrap(), 6);
}

#[test]
fn jobs_superseded_while_queued_never_runs() {
    // One worker: the blocker occupies it, so both same-key jobs queue behind it.
    let jobs = Jobs::new(1);
    let started = Arc::new(AtomicUsize::new(0));
    let gate = Gate::default();
    let blocker = gated(
        &jobs,
        JobClass::Pipeline,
        "blocker",
        1,
        started.clone(),
        gate.clone(),
    );
    until("blocker running", || started.load(Ordering::SeqCst) == 1);
    let ran = Arc::new(AtomicUsize::new(0));
    let r = ran.clone();
    let queued = jobs.spawn(JobClass::Pipeline, "q", move |_| {
        r.fetch_add(1, Ordering::SeqCst);
        1
    });
    let newer = jobs.spawn(JobClass::Pipeline, "q", |_| 2);
    gate.open();
    blocker.recv_timeout(T).unwrap().unwrap();
    assert_eq!(newer.recv_timeout(T).unwrap().unwrap(), 2);
    until("all ended", || jobs.list().is_empty());
    assert_eq!(ran.load(Ordering::SeqCst), 0);
    assert!(queued.try_recv().is_none());
}

#[test]
fn jobs_superseded_while_running_result_hidden() {
    // The old job is still running when a newer same-key job supersedes it. Its result must
    // never reach the old handle (the send-then-supersede window is a unit test in jobs/mod.rs).
    let jobs = Jobs::new(2);
    let (tx, rx) = mpsc::channel::<()>();
    let gate = Gate::default();
    let g = gate.clone();
    let old = jobs.spawn(JobClass::Pipeline, "k", move |_| {
        let _ = tx.send(());
        g.wait();
        5
    });
    rx.recv_timeout(T).unwrap();
    let new = jobs.spawn(JobClass::Pipeline, "k", |_| 6);
    gate.open();
    assert_eq!(new.recv_timeout(T).unwrap().unwrap(), 6);
    until("ended", || jobs.list().is_empty());
    assert!(old.try_recv().is_none());
}

#[test]
fn jobs_cancel_takes_effect_within_one_task() {
    let workers = 2;
    let jobs = Jobs::new(workers);
    let started = Arc::new(AtomicUsize::new(0));
    let gate = Gate::default();
    let h = gated(
        &jobs,
        JobClass::Foreground,
        "c",
        1000,
        started.clone(),
        gate.clone(),
    );
    until("all workers in a task", || {
        started.load(Ordering::SeqCst) == workers
    });
    assert_eq!(jobs.list().len(), 1);
    assert!(jobs.cancel("c"));
    assert!(jobs.list()[0].cancelled);
    gate.open();
    let total = h.recv_timeout(T).expect("returns").unwrap();
    // No task started after the cancel.
    assert_eq!(total, workers);
    assert!(!jobs.cancel("c"));
}

#[test]
fn jobs_progress_is_tasks_done_over_known() {
    let jobs = Jobs::new(2);
    let (permit_tx, permit_rx) = mpsc::channel::<()>();
    let permits = Arc::new(Mutex::new(permit_rx));
    let h = jobs.spawn_titled(JobClass::Foreground, "p", "Meshing", move |ctx| {
        ctx.scope(|s| {
            for _ in 0..4 {
                let permits = permits.clone();
                s.spawn(move || {
                    let _ = permits.lock().unwrap().recv();
                });
            }
        });
    });
    let progress = || jobs.list().first().and_then(|j| j.progress);
    until("known", || progress() == Some((0, 4)));
    for finished in 1..=4usize {
        permit_tx.send(()).unwrap();
        until("done", || {
            let (d, t) = progress().unwrap_or((finished, 4));
            assert!(d <= t, "{d} of {t}");
            assert_eq!(t, 4);
            d == finished || jobs.list().is_empty()
        });
    }
    h.recv_timeout(T).unwrap().unwrap();
}

#[test]
fn jobs_progress_explicit_override_is_clamped() {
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
