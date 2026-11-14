//! Job scheduler core (ARCH_CORE_004, ARCH_CORE_005): one worker pool, four job classes and
//! co-operative yielding between tasks. Keys, progress and the thread limit come later.
//!
//! Every job is queued in a per-class FIFO and one "pump" task per job is handed to the rayon
//! pool; a pump runs the highest-class job queued at that moment. Inside a job,
//! [`JobCtx::scope`] splits work into tasks. Between tasks a job checks whether a higher class
//! is queued or running; if so, the owner thread runs queued jobs of a strictly higher class
//! itself or helps with other pool work, and a helper thread returns to the pool so the higher
//! class's tasks can use it; the owner respawns helpers once the higher classes are idle.
//! A yielding thread never runs a job of its own or a lower class on its stack, and a
//! helper never runs beneath a job of a higher class, so a lower class cannot deadlock on a job beneath it. No lock is held while a task or a job runs.

use std::cell::Cell;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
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

    /// Pool task: run queued jobs, highest class first, until none is eligible. The lock is
    /// released before a job runs. A thread that is already inside a job (rayon may hand it
    /// other pool work while it waits) only takes jobs of a strictly higher class, so a job
    /// never ends up beneath one of its own or a lower class. If jobs are queued but none is
    /// eligible here, a pump is re-queued for a free worker after a short pause.
    fn pump(self: Arc<Self>) {
        loop {
            let limit = CURRENT.with(|c| c.get()).map_or(CLASSES, |c| c as usize);
            let (entry, more) = {
                let mut q = self.queues.lock().unwrap();
                let e = q[..limit].iter_mut().find_map(|c| c.pop_front());
                (e, q.iter().any(|c| !c.is_empty()))
            };
            match entry {
                Some(e) => e(),
                None => {
                    if more {
                        std::thread::sleep(Duration::from_micros(200));
                        rayon::spawn(move || self.pump());
                    }
                    return;
                }
            }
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

    /// Until no higher class is waiting, run queued jobs of a strictly higher class on this
    /// thread. With nothing queued, the job's owner helps with other pool work (the higher
    /// class's scope helpers) or waits; a helper (`owner == false`) instead gives up and returns
    /// `Err(())` so its worker is free for the higher class. Never runs the job's own or a lower
    /// class.
    fn yield_to_higher(&self, owner: bool) -> Result<(), ()> {
        let inner = &*self.inner;
        let higher = self.class as usize;
        while inner.higher_waiting(self.class) {
            let e = inner.queues.lock().unwrap()[..higher]
                .iter_mut()
                .find_map(|c| c.pop_front());
            if let Some(e) = e {
                e();
                continue;
            }
            if !owner {
                return Err(());
            }
            if let Some(rayon::Yield::Executed) = rayon::yield_now() {
                continue;
            }
            let q = inner.queues.lock().unwrap();
            if inner.higher_waiting(self.class) && q[..higher].iter().all(|c| c.is_empty()) {
                // The timeout only guards against a missed wake-up.
                drop(
                    inner
                        .changed
                        .wait_timeout(q, Duration::from_millis(5))
                        .unwrap(),
                );
            }
        }
        Ok(())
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
        let want = rayon::current_num_threads().saturating_sub(1);
        // Helpers spawned and not yet finished.
        let alive = AtomicUsize::new(0);
        // (finished, helpers running): the owner waits on this itself rather than in rayon's
        // join, which would run unrelated pool work (other jobs) on this stack.
        let latch = (Mutex::new((false, 0usize)), Condvar::new());
        let class = self.class;
        let helper = || {
            let _alive = Defer(|| {
                alive.fetch_sub(1, Ordering::AcqRel);
            });
            // Never run beneath a job of a higher class: yielding to it would wait for ever.
            if CURRENT.with(|c| c.get()).is_some_and(|c| c < class) {
                return;
            }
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
            let _cur = CurrentGuard(CURRENT.with(|c| c.replace(Some(class))));
            // Helpers give their worker up to a higher class; the owner respawns them later.
            while self.yield_to_higher(false).is_ok() {
                match next() {
                    Some(t) => t(),
                    None => break,
                }
            }
        };
        rayon::scope(|s| {
            let spawn_helpers = || {
                while !self.should_yield() && alive.load(Ordering::Acquire) < want {
                    alive.fetch_add(1, Ordering::AcqRel);
                    s.spawn(|_| helper());
                }
            };
            spawn_helpers();
            let _wait = Defer(|| {
                let mut st = latch.0.lock().unwrap();
                st.0 = true;
                while st.1 > 0 {
                    st = latch.1.wait(st).unwrap();
                }
            });
            loop {
                let _ = self.yield_to_higher(true);
                spawn_helpers();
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
