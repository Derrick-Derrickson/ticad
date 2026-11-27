//! Worker thread limit (REQ_UI_294, ARCH_CORE_010). The pool has `max_threads` workers, by
//! default the cores the process may use. A changed limit is applied when the scheduler is
//! idle: at once if it is idle now, otherwise when the last queued or running job finishes
//! (from a short-lived thread, never a worker of the pool being replaced). Queued and running
//! jobs are never dropped. Workers run at reduced priority; none is pinned unless the scheduler was
//! built with [`Jobs::new_pinned`] (the pins are not kept when the limit changes).
//!
//! A job's result becomes visible after the scheduler counts it as finished, so a caller that
//! has the result and sets the limit sees an idle scheduler. Pool generations keep pumps that
//! are still alive on a replaced pool from running jobs of the new one.
//!
//! There is one source of the limit: [`default_threads`], which is the application's `--threads N`
//! ([`set_default_threads`]), else `TICAD_THREADS`, else the cores the process may use. The
//! process builds one pool, the engine's shared `Jobs`; rayon's global pool is never built. The
//! engine runs every command on that pool (`Jobs::install`), so rayon's `par_iter` calls in a
//! command use the same workers (REQ_UI_294). `RAYON_NUM_THREADS` is set to the same limit
//! only so that a parallel call from a thread outside the pool, should one slip through, still
//! cannot make a pool wider than the limit. The preference `performance.max_threads` is not
//! wired yet: no preferences store exists.

use super::{Inner, Jobs};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, MutexGuard};

/// Name of the environment variable that sets the thread limit at start.
pub const ENV_THREADS: &str = "TICAD_THREADS";

/// The limit from a `TICAD_THREADS` value: a positive integer, else `cores`.
pub fn threads_from_env(value: Option<&str>, cores: usize) -> usize {
    value
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(cores)
}

/// The limit the application set with [`set_default_threads`]; 0 when none is set.
static APP_THREADS: AtomicUsize = AtomicUsize::new(0);

/// Set the process-wide default limit (the `--threads N` option). It takes precedence over
/// `TICAD_THREADS`. Schedulers built before the call keep their own limit.
pub fn set_default_threads(n: usize) {
    APP_THREADS.store(n.max(1), Ordering::Release);
}

/// Default limit: the application's value if set, else `TICAD_THREADS` if set and valid, else
/// the cores the process may use.
pub fn default_threads() -> usize {
    match APP_THREADS.load(Ordering::Acquire) {
        0 => threads_from_env(std::env::var(ENV_THREADS).ok().as_deref(), ticad_platform::allowed_cores()),
        n => n,
    }
}

pub(super) fn build_pool(threads: usize) -> Arc<rayon::ThreadPool> {
    build_pool_pinned(threads, Vec::new())
}

/// A pool whose worker `i` is pinned to `cpus[i]` when `cpus` is not empty (T1.153: the
/// scaling bench pins each worker to its own physical core). Workers beyond `cpus` are not pinned.
pub(super) fn build_pool_pinned(threads: usize, cpus: Vec<usize>) -> Arc<rayon::ThreadPool> {
    Arc::new(
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads.max(1))
            .thread_name(|i| format!("ticad-job-{i}"))
            .start_handler(move |i| {
                if let Some(&cpu) = cpus.get(i) {
                    ticad_platform::pin_current_thread(cpu);
                }
                ticad_platform::lower_thread_priority();
            })
            .build()
            .expect("job pool"),
    )
}

impl Inner {
    pub(super) fn idle(&self) -> bool {
        self.pending.iter().all(|p| p.load(Ordering::Acquire) == 0)
    }

    /// Lock the pool, first rebuilding it if the limit changed and nothing is queued or
    /// running. A spawner keeps the guard until its job is counted as pending and tagged with
    /// the pool's generation, so the pool is never replaced under a job in flight, and pumps
    /// of the old pool (which may outlive the last job) ignore entries of the new one.
    pub(super) fn locked_pool(&self) -> MutexGuard<'_, Arc<rayon::ThreadPool>> {
        let mut pool = self.pool.lock().unwrap();
        let want = self.wanted.load(Ordering::Acquire);
        if self.built.load(Ordering::Acquire) != want && self.idle() {
            *pool = build_pool(want);
            self.built.store(want, Ordering::Release);
            self.generation.fetch_add(1, Ordering::AcqRel);
        }
        pool
    }

    /// Called when a job finishes: if that left the scheduler idle with a changed limit
    /// waiting, apply it from a short-lived thread (a worker must not replace its own pool).
    pub(super) fn apply_later(self: &Arc<Self>) {
        if self.built.load(Ordering::Acquire) != self.wanted.load(Ordering::Acquire)
            && self.idle()
        {
            let me = self.clone();
            // If the thread cannot start, the next spawn or `threads()` applies the limit.
            let _ = std::thread::Builder::new()
                .name("ticad-job-limit".into())
                .spawn(move || drop(me.locked_pool()));
        }
    }
}

impl Jobs {
    /// A scheduler with the default thread limit ([`default_threads`]).
    pub fn with_default_threads() -> Jobs {
        Jobs::new(default_threads())
    }

    /// Set the number of workers (at least one). Applied now if no job is queued or running,
    /// else when the last job finishes (see the module docs). Building a pool starts OS
    /// threads, so call this from a worker or a settings thread, not the UI thread.
    pub fn set_max_threads(&self, n: usize) {
        self.inner.wanted.store(n.max(1), Ordering::Release);
        drop(self.inner.locked_pool());
        self.inner.apply_later();
    }

    pub fn max_threads(&self) -> usize {
        self.inner.wanted.load(Ordering::Acquire)
    }
}
