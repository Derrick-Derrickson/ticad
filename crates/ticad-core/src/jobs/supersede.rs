//! Job keys, supersession, cancellation and progress (ARCH_CORE_004).
//!
//! Every queued or running job has a [`JobState`] in the scheduler's registry. Spawning a
//! pipeline or interactive job with the key of a live job of the same class marks the old one
//! cancelled and superseded: it stops at its next task boundary and its result is never
//! delivered. Foreground and background jobs are never superseded.
//!
//! Decision: supersession matches the same class and key only, so an interactive job with the
//! key of a running pipeline job does not supersede it. [`super::Jobs::cancel`] by contrast
//! cancels live jobs with the key in every class.

use super::JobClass;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Shared state of one job.
pub(crate) struct JobState {
    pub(crate) id: u64,
    pub(crate) class: JobClass,
    pub(crate) key: String,
    pub(crate) title: String,
    cancelled: AtomicBool,
    superseded: AtomicBool,
    /// `(done << 32) | total` in one word, so a reader always sees a pair that was reported
    /// (or a scope's running count), never an old total with a new done.
    progress: AtomicU64,
}

fn pack(done: usize, total: usize) -> u64 {
    let total = total.min(u32::MAX as usize) as u64;
    (done.min(total as usize) as u64) << 32 | total
}

impl JobState {
    pub(crate) fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub(crate) fn superseded(&self) -> bool {
        self.superseded.load(Ordering::Acquire)
    }

    pub(crate) fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    /// Explicit report: `done` of `total`, `done` clamped to `total`. Replaces the count kept by
    /// scopes; later scopes add to it.
    pub(crate) fn set_progress(&self, done: usize, total: usize) {
        self.progress.store(pack(done, total), Ordering::Release);
    }

    /// A scope of `n` tasks starts: they join the known total.
    pub(crate) fn add_known(&self, n: usize) {
        self.progress
            .fetch_add(n.min(u32::MAX as usize) as u64, Ordering::AcqRel);
    }

    /// One scope task finished.
    pub(crate) fn add_done(&self) {
        self.progress.fetch_add(1 << 32, Ordering::AcqRel);
    }

    fn snapshot(&self) -> Option<(usize, usize)> {
        let v = self.progress.load(Ordering::Acquire);
        let total = (v & 0xffff_ffff) as usize;
        let done = ((v >> 32) as usize).min(total);
        (total > 0).then_some((done, total))
    }
}

/// One row of [`super::Jobs::list`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobInfo {
    pub class: JobClass,
    pub key: String,
    pub title: String,
    /// `(done, total)`: tasks finished over tasks known (scopes add their tasks as they start;
    /// `JobCtx::progress` overrides). `None` until something is known.
    pub progress: Option<(usize, usize)>,
    pub cancelled: bool,
}

#[derive(Default)]
pub(crate) struct Registry {
    next_id: AtomicUsize,
    jobs: Mutex<Vec<Arc<JobState>>>,
}

impl Registry {
    /// Register a new job, superseding live jobs of the same class and key when the class
    /// allows it.
    pub(crate) fn register(&self, class: JobClass, key: &str, title: &str) -> Arc<JobState> {
        let state = Arc::new(JobState {
            id: self.next_id.fetch_add(1, Ordering::Relaxed) as u64,
            class,
            key: key.to_string(),
            title: title.to_string(),
            cancelled: AtomicBool::new(false),
            superseded: AtomicBool::new(false),
            progress: AtomicU64::new(0),
        });
        let mut jobs = self.jobs.lock().unwrap();
        if matches!(class, JobClass::Pipeline | JobClass::Interactive) {
            for old in jobs.iter().filter(|j| j.class == class && j.key == key) {
                old.superseded.store(true, Ordering::Release);
                old.cancel();
            }
        }
        jobs.push(state.clone());
        state
    }

    pub(crate) fn remove(&self, id: u64) {
        self.jobs.lock().unwrap().retain(|j| j.id != id);
    }

    /// Cancel every live job with this key; true if any was found.
    pub(crate) fn cancel_key(&self, key: &str) -> bool {
        let jobs = self.jobs.lock().unwrap();
        let mut any = false;
        for j in jobs.iter().filter(|j| j.key == key) {
            j.cancel();
            any = true;
        }
        any
    }

    pub(crate) fn list(&self) -> Vec<JobInfo> {
        let jobs = self.jobs.lock().unwrap();
        jobs.iter()
            .map(|j| JobInfo {
                class: j.class,
                key: j.key.clone(),
                title: j.title.clone(),
                progress: j.snapshot(),
                cancelled: j.cancelled(),
            })
            .collect()
    }
}
