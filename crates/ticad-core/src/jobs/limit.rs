//! Worker thread limit (REQ_UI_294, ARCH_CORE_010). The pool has `max_threads` workers, by
//! default the cores the process may use. A changed limit is applied when the scheduler is
//! idle: at once if it is idle now, otherwise when the next job is spawned after it went idle.
//! Queued and running jobs are never dropped. Workers run at reduced priority; none is pinned.

use super::{Inner, Jobs};
use std::sync::atomic::Ordering;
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

/// Default limit: `TICAD_THREADS` if set and valid, else the cores the process may use.
pub fn default_threads() -> usize {
    threads_from_env(
        std::env::var(ENV_THREADS).ok().as_deref(),
        ticad_platform::allowed_cores(),
    )
}

pub(super) fn build_pool(threads: usize) -> Arc<rayon::ThreadPool> {
    Arc::new(
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads.max(1))
            .thread_name(|i| format!("ticad-job-{i}"))
            .start_handler(|_| {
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
}

impl Jobs {
    /// A scheduler with the default thread limit ([`default_threads`]).
    pub fn with_default_threads() -> Jobs {
        Jobs::new(default_threads())
    }

    /// Set the number of workers (at least one). Applied now if no job is queued or running,
    /// else at the next idle moment (see the module docs).
    pub fn set_max_threads(&self, n: usize) {
        self.wanted.store(n.max(1), Ordering::Release);
        self.apply_limit();
    }

    pub fn max_threads(&self) -> usize {
        self.wanted.load(Ordering::Acquire)
    }

    /// Lock the pool, first rebuilding it if the limit changed and nothing is queued or
    /// running. A spawner keeps the guard until its job is counted as pending and handed to
    /// the pool, so the pool is never replaced under a job in flight.
    pub(super) fn locked_pool(&self) -> MutexGuard<'_, Arc<rayon::ThreadPool>> {
        let mut pool = self.pool.lock().unwrap();
        let want = self.wanted.load(Ordering::Acquire);
        if pool.current_num_threads() != want && self.inner.idle() {
            *pool = build_pool(want);
        }
        pool
    }

    fn apply_limit(&self) {
        drop(self.locked_pool());
    }
}
