//! Job scheduler core (ARCH_CORE_004, ARCH_CORE_005): one worker pool, four job classes and
//! co-operative yielding between tasks. Keys, supersession, cancellation and progress live in
//! `supersede`; the thread limit is in `limit`.
//!
//! Every job is queued in a per-class FIFO, and pool tasks ("pumps") start queued jobs, highest
//! class first. A job starts only while no job of a higher class is queued or running. Inside a
//! job, [`JobCtx::scope`] splits work into tasks. Between tasks a job checks whether a higher
//! class is waiting; if so, the owner thread runs eligible higher-class jobs itself or helps
//! with other pool work, and a helper thread returns to the pool so the higher class can use
//! it; the owner respawns helpers once the higher classes are idle. No lock is held while a
//! task or a job runs.
//!
//! Rayon runs any pool work on a thread that waits inside a `join`, so a job or a helper can
//! start on top of rayon work of another job that the scheduler cannot see. Two rules keep this
//! from deadlocking:
//! - A job starts only while no higher class is pending. A job stays pending until it returns,
//!   so none of the work beneath a starting job belongs to a higher class; higher-class work
//!   that arrives later can only run above it.
//! - Only a scope owner waits for a higher class, and [`JobCtx`] is not `Sync`, so `scope` runs
//!   on the job's own stack and never inside rayon work. Helpers never wait: they return to the
//!   pool instead.

mod limit;
mod supersede;
pub use limit::{default_threads, set_default_threads, threads_from_env, ENV_THREADS};
pub use supersede::JobInfo;
use supersede::{JobState, Registry};

use std::cell::Cell;
use std::collections::VecDeque;
use std::marker::PhantomData;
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
type Queues = [VecDeque<Entry>; CLASSES];

thread_local! {
    /// Class of the innermost job or helper this scheduler runs on this thread, if any.
    static CURRENT: Cell<Option<JobClass>> = const { Cell::new(None) };
}

struct CurrentGuard(Option<JobClass>);
impl Drop for CurrentGuard {
    fn drop(&mut self) {
        CURRENT.with(|c| c.set(self.0));
    }
}

/// Classes this thread may start: those above the innermost job or helper on its stack.
fn current_limit() -> usize {
    CURRENT.with(|c| c.get()).map_or(CLASSES, |c| c as usize)
}

/// What a thread may start next.
enum Next {
    /// The front job of this class.
    Run(usize),
    /// Nothing is queued, or a higher class than the next queued job is still pending.
    Nothing,
    /// The next job may start, but not on this thread (it is inside a job of that class or a
    /// higher one).
    NotHere,
}

struct Inner {
    queues: Mutex<Queues>,
    /// Jobs queued or running, per class.
    pending: [AtomicUsize; CLASSES],
    /// Signalled (with `queues` held) when a job is queued or finishes, or helpers are spawned.
    changed: Condvar,
    /// Bumped (with `queues` held) whenever scope helpers are spawned, so a yielding owner that
    /// just found no pool work does not then sleep through them.
    helpers_spawned: AtomicUsize,
    registry: Registry,
    /// The worker pool. Replaced only while no job is pending (see `limit`).
    pool: Mutex<Arc<rayon::ThreadPool>>,
    /// Thread limit asked for, and the size of the pool built last.
    wanted: AtomicUsize,
    built: AtomicUsize,
    /// Pool generation, bumped (with `pool` held) at each rebuild. Entries and pumps carry the
    /// generation of the pool they were made for; a pump takes only entries of its own
    /// generation, so a pump still alive on a replaced pool never runs a job.
    generation: AtomicUsize,
}

impl Inner {
    fn higher_waiting(&self, class: JobClass) -> bool {
        self.higher_pending(class as usize)
    }

    fn higher_pending(&self, class: usize) -> bool {
        self.pending[..class]
            .iter()
            .any(|p| p.load(Ordering::Acquire) > 0)
    }

    /// The oldest job of the highest queued class may start only once no higher class is
    /// pending: anything beneath the thread that starts it is then of its class or lower.
    fn next(&self, q: &Queues, limit: usize) -> Next {
        match q.iter().position(|c| !c.is_empty()) {
            None => Next::Nothing,
            Some(i) if self.higher_pending(i) => Next::Nothing,
            Some(i) if i >= limit => Next::NotHere,
            Some(i) => Next::Run(i),
        }
    }

    /// Pop the next job this thread may start, if any.
    fn take(&self, limit: usize, generation: usize) -> Result<Entry, Next> {
        let mut q = self.queues.lock().unwrap();
        if self.generation.load(Ordering::Acquire) != generation {
            return Err(Next::Nothing);
        }
        match self.next(&q, limit) {
            Next::Run(i) => Ok(q[i].pop_front().expect("queued")),
            other => Err(other),
        }
    }

    fn queued(&self) -> bool {
        self.queues.lock().unwrap().iter().any(|c| !c.is_empty())
    }

    /// Pool task: start queued jobs until none may start here. A thread inside a job (rayon
    /// may hand it other pool work while it waits) only starts jobs of a strictly higher class,
    /// so a job never runs on top of one of its own or a lower class. When the next job may
    /// start but not here, a pump with `spread` set asks every worker once; jobs held back by a
    /// pending higher class are started when that class finishes (see [`PendingGuard`]).
    fn pump(self: Arc<Self>, spread: bool, generation: usize) {
        loop {
            match self.take(current_limit(), generation) {
                Ok(e) => e(),
                Err(Next::NotHere) => {
                    if spread {
                        self.spread(generation);
                    }
                    return;
                }
                Err(_) => return,
            }
        }
    }

    /// Until no higher class is waiting, start queued jobs of a strictly higher class on this
    /// thread when they may start. Otherwise the job's owner helps with other pool work (the
    /// higher class's scope helpers) or waits; a helper (`owner == false`) instead gives up and
    /// returns `Err(())` so its worker is free for the higher class. Never runs the job's own or
    /// a lower class.
    fn yield_to_higher(&self, class: JobClass, owner: bool, generation: usize) -> Result<(), ()> {
        let inner = self;
        let limit = class as usize;
        while inner.higher_waiting(class) {
            let spawned = inner.helpers_spawned.load(Ordering::Acquire);
            if let Ok(e) = inner.take(limit, generation) {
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
            if inner.higher_waiting(class)
                && inner.helpers_spawned.load(Ordering::Acquire) == spawned
                && !matches!(inner.next(&q, limit), Next::Run(_))
            {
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

    /// One pump per worker; these do not spread again.
    fn spread(self: &Arc<Self>, generation: usize) {
        let me = self.clone();
        rayon::spawn_broadcast(move |_| me.clone().pump(false, generation));
    }
}

struct PendingGuard(Arc<Inner>, JobClass, usize);
impl Drop for PendingGuard {
    fn drop(&mut self) {
        self.0.pending[self.1 as usize].fetch_sub(1, Ordering::Release);
        // Take the lock so a waiter between its check and its wait cannot miss this.
        let queued = self.0.queues.lock().unwrap().iter().any(|c| !c.is_empty());
        self.0.changed.notify_all();
        // Queued jobs may have been held back by this one; offer them to every worker.
        if queued {
            self.0.spread(self.2);
        }
        self.0.apply_later();
    }
}

/// The scheduler: owns one rayon pool.
pub struct Jobs {
    inner: Arc<Inner>,
}

/// Handle to a spawned job. Results arrive on a channel; nothing here joins the pool.
pub struct JobHandle<R> {
    rx: Receiver<std::thread::Result<R>>,
    state: Arc<JobState>,
}

impl<R> JobHandle<R> {
    /// A result is delivered only while the job is not superseded, however late the read.
    fn live(&self, r: std::thread::Result<R>) -> Option<std::thread::Result<R>> {
        (!self.state.superseded()).then_some(r)
    }

    /// The result if the job has finished. `Err` carries the panic payload of a panicked job.
    /// Always `None` once a newer job superseded this one.
    pub fn try_recv(&self) -> Option<std::thread::Result<R>> {
        match self.rx.try_recv() {
            Ok(r) => self.live(r),
            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => None,
        }
    }

    pub fn recv_timeout(&self, d: Duration) -> Option<std::thread::Result<R>> {
        if rayon::current_thread_index().is_some() {
            return self.helping_recv(Some(std::time::Instant::now() + d));
        }
        match self.rx.recv_timeout(d) {
            Ok(r) => self.live(r),
            Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => None,
        }
    }

    /// Block the calling thread until the result is there (never call from the UI thread).
    /// `None` if the job was superseded or never delivered.
    ///
    /// Callable on a worker of the pool the job runs on (the engine runs its commands there,
    /// REQ_UI_294): a worker does not block while it waits, it runs other queued pool work, so a
    /// pool of one worker still finishes the job it waits for.
    pub fn recv(&self) -> Option<std::thread::Result<R>> {
        if rayon::current_thread_index().is_some() {
            return self.helping_recv(None);
        }
        self.rx.recv().ok().and_then(|r| self.live(r))
    }

    /// The wait of a rayon worker: take the result if it is there, else run one task of the
    /// pool (the job's pump) and look again, sleeping briefly when there is none.
    fn helping_recv(&self, until: Option<std::time::Instant>) -> Option<std::thread::Result<R>> {
        loop {
            match self.rx.try_recv() {
                Ok(r) => return self.live(r),
                Err(TryRecvError::Disconnected) => return None,
                Err(TryRecvError::Empty) => {}
            }
            if until.is_some_and(|t| std::time::Instant::now() >= t) {
                return None;
            }
            if !matches!(rayon::yield_now(), Some(rayon::Yield::Executed)) {
                match self.rx.recv_timeout(Duration::from_millis(1)) {
                    Ok(r) => return self.live(r),
                    Err(RecvTimeoutError::Disconnected) => return None,
                    Err(RecvTimeoutError::Timeout) => {}
                }
            }
        }
    }
}

impl Jobs {
    /// A scheduler with `threads` workers (at least one).
    pub fn new(threads: usize) -> Jobs {
        Jobs::with_pool(threads, limit::build_pool(threads))
    }

    fn with_pool(threads: usize, pool: Arc<rayon::ThreadPool>) -> Jobs {
        Jobs {
            inner: Arc::new(Inner {
                pool: Mutex::new(pool),
                wanted: AtomicUsize::new(threads.max(1)),
                built: AtomicUsize::new(threads.max(1)),
                generation: AtomicUsize::new(0),
                queues: Mutex::new(Default::default()),
                pending: Default::default(),
                changed: Condvar::new(),
                helpers_spawned: AtomicUsize::new(0),
                registry: Registry::default(),
            }),
        }
    }

    /// A scheduler whose worker `i` is pinned to logical CPU `cpus[i]` (T1.153, `bench scale
    /// --pin-physical`). Only the first build is pinned; a later limit change rebuilds unpinned.
    pub fn new_pinned(threads: usize, cpus: Vec<usize>) -> Jobs {
        Jobs::with_pool(threads, limit::build_pool_pinned(threads, cpus))
    }

    pub fn threads(&self) -> usize {
        self.inner.locked_pool().current_num_threads()
    }

    /// Run `f` on this scheduler's pool and wait for it, so rayon work inside `f` (`par_iter`,
    /// `join`) uses these workers and not rayon's global pool (REQ_UI_294). The caller must not
    /// be a worker of this pool.
    pub fn install<R, F>(&self, f: F) -> R
    where
        R: Send,
        F: FnOnce() -> R + Send,
    {
        let pool = Arc::clone(&self.inner.locked_pool());
        pool.install(f)
    }

    /// Queue `f` as a job of `class`. Returns at once; the caller's thread never joins the pool.
    /// The key doubles as the title.
    pub fn spawn<R, F>(&self, class: JobClass, key: impl Into<String>, f: F) -> JobHandle<R>
    where
        R: Send + 'static,
        F: FnOnce(&JobCtx) -> R + Send + 'static,
    {
        let key = key.into();
        let title = key.clone();
        self.spawn_titled(class, key, title, f)
    }

    /// Like [`Jobs::spawn`] with a human-readable title for [`Jobs::list`]. A pipeline or
    /// interactive job supersedes a live job of the same class and key: the old one stops at
    /// its next task boundary and its result is never delivered (its handle just closes).
    pub fn spawn_titled<R, F>(
        &self,
        class: JobClass,
        key: impl Into<String>,
        title: impl Into<String>,
        f: F,
    ) -> JobHandle<R>
    where
        R: Send + 'static,
        F: FnOnce(&JobCtx) -> R + Send + 'static,
    {
        let (tx, rx) = mpsc::channel();
        let inner = self.inner.clone();
        let key = key.into();
        let state = inner.registry.register(class, &key, &title.into());
        let state_h = state.clone();
        let pool = inner.locked_pool();
        let generation = inner.generation.load(Ordering::Acquire);
        inner.pending[class as usize].fetch_add(1, Ordering::AcqRel);
        let entry: Entry = {
            let inner = inner.clone();
            Box::new(move || {
                let guard = PendingGuard(inner.clone(), class, generation);
                let _reg = Defer(|| inner.registry.remove(state.id));
                // Superseded before it started: never run.
                if state.superseded() {
                    return;
                }
                let _cur = CurrentGuard(CURRENT.with(|c| c.replace(Some(class))));
                let ctx = JobCtx {
                    inner: inner.clone(),
                    class,
                    generation,
                    key,
                    state: state.clone(),
                    _not_sync: PhantomData,
                };
                let r = catch_unwind(AssertUnwindSafe(|| f(&ctx)));
                if state.superseded() {
                    // The result is dropped, but a panic must not vanish silently.
                    if let Err(p) = r {
                        let msg = p
                            .downcast_ref::<&str>()
                            .map(|s| s.to_string())
                            .or_else(|| p.downcast_ref::<String>().cloned())
                            .unwrap_or_default();
                        eprintln!("superseded job '{}' panicked: {msg}", state.key);
                    }
                } else {
                    // The handle re-checks supersession on every read, so a supersede that
                    // lands after this check still hides the result.
                    // Unlist the job first so a delivered result implies it is no longer
                    // listed (or cancellable); the guard's later removal is a no-op.
                    inner.registry.remove(state.id);
                    // Pending is counted down before the result is visible, so a caller that
                    // has the result sees an idle scheduler.
                    drop(guard);
                    let _ = tx.send(r);
                }
            })
        };
        inner.queues.lock().unwrap()[class as usize].push_back(entry);
        inner.changed.notify_all();
        let pumper = inner.clone();
        pool.spawn(move || pumper.pump(true, generation));
        drop(pool);
        JobHandle { rx, state: state_h }
    }

    /// Queued and running jobs, for the status bar and the API.
    pub fn list(&self) -> Vec<JobInfo> {
        self.inner.registry.list()
    }

    /// User cancel: every live job with this key stops at its next task boundary. Returns
    /// whether one was found. A cancelled job still returns normally with what it has.
    pub fn cancel(&self, key: &str) -> bool {
        self.inner.registry.cancel_key(key)
    }
}

/// Passed to a running job.
///
/// Not `Sync`: it stays on the job's own thread, so it cannot be used from scope tasks or from
/// rayon work, and [`JobCtx::scope`] always runs on the job's own stack.
///
/// ```compile_fail
/// fn sync<T: Sync>() {}
/// sync::<ticad_core::jobs::JobCtx>();
/// ```
pub struct JobCtx {
    inner: Arc<Inner>,
    class: JobClass,
    generation: usize,
    key: String,
    state: Arc<JobState>,
    _not_sync: PhantomData<Cell<()>>,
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

    /// True once the job was cancelled by the user or superseded by a newer job with its key.
    /// Scopes stop starting tasks then; long single tasks may poll this too.
    pub fn cancelled(&self) -> bool {
        self.state.cancelled()
    }

    /// Explicitly report `done` of `total` (`done` is clamped to `total`). Scopes already count
    /// their own tasks; this overrides that count.
    pub fn progress(&self, done: usize, total: usize) {
        self.state.set_progress(done, total);
    }

    /// True while a job of a higher class is queued or running.
    pub fn should_yield(&self) -> bool {
        self.inner.higher_waiting(self.class)
    }

    /// Fan tasks out onto the pool and return when all have run. Tasks start in the order
    /// spawned. Before each task a lower-class job yields to any higher class that is waiting.
    ///
    /// A cancelled job returns from here with tasks left unrun, and its return value is still
    /// delivered as a normal result: check [`JobCtx::cancelled`] after `scope` before assuming
    /// every task ran.
    pub fn scope<'s, F>(&self, f: F)
    where
        F: FnOnce(&mut TaskScope<'s>),
    {
        let mut ts = TaskScope { tasks: Vec::new() };
        f(&mut ts);
        self.state.add_known(ts.tasks.len());
        let queue: Mutex<VecDeque<Box<dyn FnOnce() + Send + 's>>> = Mutex::new(ts.tasks.into());
        let state = &self.state;
        // A cancelled job starts no further tasks.
        let next = || {
            if state.cancelled() {
                return None;
            }
            queue.lock().unwrap().pop_front()
        };
        // Run one task and count it as done (also on the helpers, which cannot see `JobCtx`).
        let run = |t: Box<dyn FnOnce() + Send + '_>| {
            t();
            state.add_done();
        };
        let want = rayon::current_num_threads().saturating_sub(1);
        // Helpers spawned and not yet finished.
        let alive = AtomicUsize::new(0);
        // (finished, helpers running): the owner waits on this itself rather than in rayon's
        // join, which would run unrelated pool work (other jobs) on this stack.
        let latch = (Mutex::new((false, 0usize)), Condvar::new());
        let class = self.class;
        let generation = self.generation;
        // Not `self`: `JobCtx` is not `Sync`, and helpers run on other workers.
        let inner = &self.inner;
        let helper = || {
            let _alive = Defer(|| {
                alive.fetch_sub(1, Ordering::AcqRel);
            });
            // Never run lower-class tasks on top of a job of a higher class.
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
            while inner.yield_to_higher(class, false, generation).is_ok() {
                match next() {
                    Some(t) => run(t),
                    None => break,
                }
            }
            // This worker may be free now; a job no other worker could start may start here.
            if inner.queued() {
                let inner = inner.clone();
                rayon::spawn(move || inner.pump(false, generation));
            }
        };
        rayon::scope(|s| {
            let spawn_helpers = || {
                let mut spawned = false;
                while !inner.higher_waiting(class) && alive.load(Ordering::Acquire) < want {
                    alive.fetch_add(1, Ordering::AcqRel);
                    s.spawn(|_| helper());
                    spawned = true;
                }
                if spawned {
                    // Wake owners of lower classes that are waiting for pool work to help with.
                    let _q = inner.queues.lock().unwrap();
                    inner.helpers_spawned.fetch_add(1, Ordering::AcqRel);
                    inner.changed.notify_all();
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
                let _ = inner.yield_to_higher(class, true, generation);
                spawn_helpers();
                match next() {
                    Some(t) => run(t),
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A supersede that lands after the result was sent but before it is read hides the result.
    #[test]
    fn handle_hides_result_superseded_after_send() {
        let reg = Registry::default();
        let state = reg.register(JobClass::Pipeline, "k", "");
        let (tx, rx) = mpsc::channel();
        let h = JobHandle { rx, state };
        tx.send(Ok(5)).unwrap();
        reg.register(JobClass::Pipeline, "k", "");
        assert!(h.try_recv().is_none());

        let state = reg.register(JobClass::Pipeline, "j", "");
        let (tx, rx) = mpsc::channel();
        let h = JobHandle { rx, state };
        tx.send(Ok(6)).unwrap();
        assert_eq!(h.try_recv().unwrap().unwrap(), 6);
    }
}
