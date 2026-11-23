//! Job keys, supersession, cancellation and progress (ARCH_CORE_004).
//!
//! Every queued or running job has a [`JobState`] in the scheduler's registry. Spawning a
//! pipeline or interactive job with the key of a live job of the same class marks the old one
//! cancelled and superseded: it stops at its next task boundary and its result is never
//! delivered. Foreground and background jobs are never superseded.

use super::JobClass;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Shared state of one job.
pub(crate) struct JobState {
    pub(crate) id: u64,
    pub(crate) class: JobClass,
    pub(crate) key: String,
    pub(crate) title: String,
    cancelled: AtomicBool,
    superseded: AtomicBool,
    done: AtomicUsize,
    total: AtomicUsize,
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

    pub(crate) fn set_progress(&self, done: usize, total: usize) {
        // Determinate: done never exceeds total. Total is stored first so a reader that sees
        // the new `done` also sees a total at least as large.
        self.total.store(total, Ordering::Release);
        self.done.store(done.min(total), Ordering::Release);
    }
}

/// One row of [`super::Jobs::list`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobInfo {
    pub class: JobClass,
    pub key: String,
    pub title: String,
    /// `(done, total)` once the job has reported progress.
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
            done: AtomicUsize::new(0),
            total: AtomicUsize::new(0),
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
            .map(|j| {
                let total = j.total.load(Ordering::Acquire);
                let done = j.done.load(Ordering::Acquire).min(total);
                JobInfo {
                    class: j.class,
                    key: j.key.clone(),
                    title: j.title.clone(),
                    progress: (total > 0).then_some((done, total)),
                    cancelled: j.cancelled(),
                }
            })
            .collect()
    }
}
