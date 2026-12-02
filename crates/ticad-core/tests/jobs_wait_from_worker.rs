use std::time::Duration;
use ticad_core::jobs::{JobClass, Jobs};

#[test]
#[should_panic(expected = "JobHandle::recv called from a rayon pool worker")]
fn recv_from_pool_worker_panics() {
    let jobs = Jobs::new(1);
    jobs.install(|| {
        let h = jobs.spawn(JobClass::Foreground, "fg", |_| 42);
        let _ = h.recv();
    });
}

#[test]
#[should_panic(expected = "JobHandle::recv_timeout called from a rayon pool worker")]
fn recv_timeout_from_pool_worker_panics() {
    let jobs = Jobs::new(1);
    jobs.install(|| {
        let h = jobs.spawn(JobClass::Foreground, "fg", |_| 42);
        let _ = h.recv_timeout(Duration::from_millis(50));
    });
}
