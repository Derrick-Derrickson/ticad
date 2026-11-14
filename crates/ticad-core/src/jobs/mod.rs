//! Job scheduler core (ARCH_CORE_004, ARCH_CORE_005): one worker pool, four job classes and
//! co-operative yielding between tasks. Keys, progress and the thread limit come later.
//!
//! Every job is queued in a per-class FIFO and one "pump" task per job is handed to the rayon
//! pool; a pump runs the highest-class job queued at that moment. Inside a job,
//! [`JobCtx::scope`] splits work into tasks. Between tasks a job checks whether a higher class
//! is queued or running; if so, the thread running the task loop runs queued jobs of a strictly
//! higher class itself, or waits on a condvar, until the higher classes are idle, then carries
//! on. A yielding thread never runs a job of its own or a lower class on its stack, so a lower
//! class cannot deadlock on a job beneath it. No lock is held while a task or a job runs.

use std::cell::Cell;
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Job class, highest priority first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum JobClass {
    Interactive = 0,
    Pipeline = 1,
    Foreground = 2,
    Background = 3,
}

const CLASSES: usize = 4;

type Entry = Box<dyn FnOnce() + Send>;

thread_local! {
    /// Class of the innermost job running on this thread, if any.
    static CURRENT: Cell<Option<JobClass>> = const { Cell::new(None) };
}

struct CurrentGuard(Option<JobClass>);
impl Drop for CurrentGuard {
    fn drop(&mut self) {
        CURRENT.with(|c| c.set(self.0));
    }
}

struct Inner {
    queues: Mutex<[VecDeque<Entry>; CLASSES]>,
    /// Jobs queued or running, per class.
    pending: [AtomicUsize; CLASSES],
    /// Signalled (with `queues` held) when a job is queued or finishes.
    changed: Condvar,
}

impl Inner {
    fn higher_waiting(&self, class: JobClass) -> bool {
        self.pending[..class as usize]
            .iter()
            .any(|p| p.load(Ordering::Acquire) > 0)
    }

    /// Pool task: run the highest-class queued job, if any. The lock is released before it
    /// runs. A thread that is already inside a job (rayon may hand it other pool work while it
    /// joins a scope) only takes jobs of a strictly higher class, so a job never ends up beneath
    /// one of its own or a lower class; the pump is re-queued for a free worker instead.
    fn pump(self: Arc<Self>) {
        let limit = CURRENT.with(|c| c.get()).map_or(CLASSES, |c| c as usize);
        let (entry, more) = {
            let mut q = self.queues.lock().unwrap();
            let e = q[..limit].iter_mut().find_map(|c| c.pop_front());
            (e, q.iter().any(|c| !c.is_empty()))
        };
        match entry {
            Some(e) => e(),
            None if more => {
                std::thread::yield_now();
                rayon::spawn(move || self.pump());
            }
            None => {}
        }
    }
}

struct PendingGuard(Arc<Inner>, JobClass);
impl Drop for PendingGuard {
    fn drop(&mut self) {
        self.0.pending[self.1 as usize].fetch_sub(1, Ordering::Release);
        // Take the lock so a waiter between its check and its wait cannot miss this.
        drop(self.0.queues.lock().unwrap());
        self.0.changed.notify_all();
    }
}

/// The scheduler: owns one rayon pool.
pub struct Jobs {
    pool: rayon::ThreadPool,
    inner: Arc<Inner>,
}

/// Handle to a spawned job. Results arrive on a channel; nothing here joins the pool.
pub struct JobHandle<R> {
    rx: Receiver<std::thread::Result<R>>,
}

impl<R> JobHandle<R> {
    /// The result if the job has finished. `Err` carries the panic payload of a panicked job.
    pub fn try_recv(&self) -> Option<std::thread::Result<R>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => None,
        }
    }

    pub fn recv_timeout(&self, d: Duration) -> Option<std::thread::Result<R>> {
        match self.rx.recv_timeout(d) {
            Ok(r) => Some(r),
            Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => None,
        }
    }

    /// Block the calling thread until the result is there (never call from the UI thread).
    pub fn recv(&self) -> Option<std::thread::Result<R>> {
        self.rx.recv().ok()
    }

    /// The raw channel, for `select`-style waiting.
    pub fn receiver(&self) -> &Receiver<std::thread::Result<R>> {
        &self.rx
    }
}

impl Jobs {
    /// A scheduler with `threads` workers (at least one).
    pub fn new(threads: usize) -> Jobs {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads.max(1))
            .thread_name(|i| format!("ticad-job-{i}"))
            .build()
            .expect("job pool");
        Jobs {
            pool,
            inner: Arc::new(Inner {
                queues: Mutex::new(Default::default()),
                pending: Default::default(),
                changed: Condvar::new(),
            }),
        }
    }

    pub fn threads(&self) -> usize {
        self.pool.current_num_threads()
    }

    /// Queue `f` as a job of `class`. Returns at once; the caller's thread never joins the pool.
    pub fn spawn<R, F>(&self, class: JobClass, key: impl Into<String>, f: F) -> JobHandle<R>
    where
        R: Send + 'static,
        F: FnOnce(&JobCtx) -> R + Send + 'static,
    {
        let (tx, rx) = mpsc::channel();
        let inner = self.inner.clone();
        let key = key.into();
        inner.pending[class as usize].fetch_add(1, Ordering::AcqRel);
        let entry: Entry = {
            let inner = inner.clone();
            Box::new(move || {
                let _guard = PendingGuard(inner.clone(), class);
                let _cur = CurrentGuard(CURRENT.with(|c| c.replace(Some(class))));
                let ctx = JobCtx { inner, class, key };
                let r = catch_unwind(AssertUnwindSafe(|| f(&ctx)));
                let _ = tx.send(r);
            })
        };
        inner.queues.lock().unwrap()[class as usize].push_back(entry);
        inner.changed.notify_all();
        self.pool.spawn(move || inner.pump());
        JobHandle { rx }
    }
}

/// Passed to a running job.
pub struct JobCtx {
    inner: Arc<Inner>,
    class: JobClass,
    key: String,
}

/// Collects the tasks of one [`JobCtx::scope`].
pub struct TaskScope<'s> {
    tasks: Vec<Box<dyn FnOnce() + Send + 's>>,
}

impl<'s> TaskScope<'s> {
    pub fn spawn(&mut self, f: impl FnOnce() + Send + 's) {
        self.tasks.push(Box::new(f));
    }
}

impl JobCtx {
    pub fn class(&self) -> JobClass {
        self.class
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    /// True while a job of a higher class is queued or running.
    pub fn should_yield(&self) -> bool {
        self.inner.higher_waiting(self.class)
    }

    /// Until no higher class is waiting: run queued jobs of a strictly higher class on this
    /// thread, or wait for the running ones to finish. Never runs the job's own or a lower class.
    fn yield_to_higher(&self) {
        let inner = &*self.inner;
        let higher = self.class as usize;
        let mut q = inner.queues.lock().unwrap();
        while inner.higher_waiting(self.class) {
            if let Some(e) = q[..higher].iter_mut().find_map(|c| c.pop_front()) {
                drop(q);
                e();
                q = inner.queues.lock().unwrap();
            } else {
                // The timeout only guards against a missed wake-up.
                q = inner.changed.wait_timeout(q, Duration::from_millis(5)).unwrap().0;
            }
        }
    }

    /// Fan tasks out onto the pool and return when all have run. Tasks start in the order
    /// spawned. Before each task a lower-class job yields to any higher class that is waiting.
    pub fn scope<'s, F>(&self, f: F)
    where
        F: FnOnce(&mut TaskScope<'s>),
    {
        let mut ts = TaskScope { tasks: Vec::new() };
        f(&mut ts);
        let queue: Mutex<VecDeque<Box<dyn FnOnce() + Send + 's>>> = Mutex::new(ts.tasks.into());
        let next = || queue.lock().unwrap().pop_front();
        let helpers = rayon::current_num_threads().saturating_sub(1);
        // (finished, helpers running): the owner waits on this itself rather than in rayon's
        // join, which would run unrelated pool work (other jobs) on this stack.
        let latch = (Mutex::new((false, 0usize)), Condvar::new());
        rayon::scope(|s| {
            for _ in 0..helpers {
                s.spawn(|_| {
                    {
                        let mut st = latch.0.lock().unwrap();
                        if st.0 {
                            return;
                        }
                        st.1 += 1;
                    }
                    let _done = Defer(|| {
                        latch.0.lock().unwrap().1 -= 1;
                        latch.1.notify_all();
                    });
                    // Helpers wait out higher classes, then resume taking tasks.
                    while !queue.lock().unwrap().is_empty() {
                        self.yield_to_higher();
                        match next() {
                            Some(t) => t(),
                            None => break,
                        }
                    }
                });
            }
            let _wait = Defer(|| {
                let mut st = latch.0.lock().unwrap();
                st.0 = true;
                while st.1 > 0 {
                    st = latch.1.wait(st).unwrap();
                }
            });
            loop {
                self.yield_to_higher();
                match next() {
                    Some(t) => t(),
                    None => break,
                }
            }
        });
    }
}

struct Defer<F: FnMut()>(F);
impl<F: FnMut()> Drop for Defer<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}
