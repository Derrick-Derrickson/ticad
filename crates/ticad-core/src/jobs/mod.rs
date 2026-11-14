//! Job scheduler core (ARCH_CORE_004, ARCH_CORE_005): one worker pool, four job classes and
//! co-operative yielding between tasks. Keys, progress and the thread limit come later.
//!
//! Every job is queued in a per-class FIFO and one "pump" task per job is handed to the rayon
//! pool; a pump runs the highest-class job queued at that moment. Inside a job,
//! [`JobCtx::scope`] splits work into tasks. Between tasks a job checks whether a higher class
//! is queued or running; if so, helper threads stop taking tasks, and the job's own thread runs
//! other pool work (which is where the higher-class job gets picked up) until the higher
//! classes are idle. No lock is held while a task or a job runs.

use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Mutex};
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

struct Inner {
    queues: Mutex<[VecDeque<Entry>; CLASSES]>,
    /// Jobs queued or running, per class.
    pending: [AtomicUsize; CLASSES],
}

impl Inner {
    fn higher_waiting(&self, class: JobClass) -> bool {
        self.pending[..class as usize]
            .iter()
            .any(|p| p.load(Ordering::Acquire) > 0)
    }

    /// Run the highest-class queued job, if any. The lock is released before it runs.
    fn run_next(&self) {
        let entry = {
            let mut q = self.queues.lock().unwrap();
            q.iter_mut().find_map(|c| c.pop_front())
        };
        if let Some(e) = entry {
            e();
        }
    }
}

struct PendingGuard(Arc<Inner>, JobClass);
impl Drop for PendingGuard {
    fn drop(&mut self) {
        self.0.pending[self.1 as usize].fetch_sub(1, Ordering::Release);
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
                let ctx = JobCtx { inner, class, key };
                let r = catch_unwind(AssertUnwindSafe(|| f(&ctx)));
                let _ = tx.send(r);
            })
        };
        inner.queues.lock().unwrap()[class as usize].push_back(entry);
        self.pool.spawn(move || inner.run_next());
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

    /// Wait (without idling the pool thread) until no higher class is waiting.
    fn yield_to_higher(&self) {
        while self.should_yield() {
            if rayon::yield_now().is_none() {
                std::thread::sleep(Duration::from_micros(50));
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
        rayon::scope(|s| {
            for _ in 0..helpers {
                s.spawn(|_| {
                    // Helpers stop for higher classes; the owner thread carries on.
                    while !self.should_yield() {
                        match next() {
                            Some(t) => t(),
                            None => break,
                        }
                    }
                });
            }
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
