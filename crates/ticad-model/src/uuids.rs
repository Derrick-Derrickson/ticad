//! Fresh uuids for the model. On a thread where a sequence is set, they come from it, so two runs
//! of one command from the same sequence save the same bytes (the parity kit and the stage 1
//! scenario compare saved boards this way). `ticad_core` re-exports these functions.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

#[derive(Debug)]
struct Sequence {
    seed: u64,
    next: AtomicU64,
}

/// Handle to a thread's active uuid sequence. Cloning and installing it on a worker thread shares
/// the caller's atomic counter instead of forking it, so every uuid minted on behalf of the caller
/// advances that sequence once regardless of which thread runs the work.
#[derive(Clone, Debug)]
pub struct UuidSequence(Arc<Sequence>);

thread_local! {
    /// The active deterministic uuid sequence of this thread, when one is set.
    static UUID_SEQUENCE: RefCell<Option<UuidSequence>> = const { RefCell::new(None) };
}

/// A fresh uuid: random, or, on a thread where [`set_uuid_sequence`] set a sequence, the next one of it.
pub fn new_uuid() -> String {
    let pair = UUID_SEQUENCE.with(|c| {
        c.borrow().as_ref().map(|seq| {
            let n = seq.0.next.fetch_add(1, Ordering::Relaxed);
            (seq.0.seed, n)
        })
    });
    match pair {
        Some((seed, n)) => uuid::Uuid::from_u64_pair(seed, n).to_string(),
        None => uuid::Uuid::new_v4().to_string(),
    }
}

/// Make [`new_uuid`] deterministic on the calling thread: from now on it returns the uuids of the
/// sequence that starts at `(seed, 0)`. Two runs of one command from the same sequence give the
/// same uuids, so their saved boards can be compared (the parity kit does this). `None` restores
/// random uuids.
pub fn set_uuid_sequence(seq: Option<(u64, u64)>) {
    let handle = seq.map(|(seed, next)| {
        UuidSequence(Arc::new(Sequence {
            seed,
            next: AtomicU64::new(next),
        }))
    });
    UUID_SEQUENCE.with(|c| *c.borrow_mut() = handle);
}

/// The sequence set on this thread, if any: what [`set_uuid_sequence`] last set, with its current
/// counter.
pub fn uuid_sequence() -> Option<(u64, u64)> {
    UUID_SEQUENCE.with(|c| {
        c.borrow()
            .as_ref()
            .map(|seq| (seq.0.seed, seq.0.next.load(Ordering::Relaxed)))
    })
}

/// Capture the calling thread's active uuid sequence handle (if any) so a worker thread can
/// mint from the same shared counter via [`with_captured_uuid_sequence`].
pub fn capture_uuid_sequence() -> Option<UuidSequence> {
    UUID_SEQUENCE.with(|c| c.borrow().clone())
}

/// Puts back the uuid sequence of a thread when dropped, so that a panic inside a scope cannot
/// leave the job's sequence set.
struct RestoreSequence(Option<UuidSequence>);

impl Drop for RestoreSequence {
    fn drop(&mut self) {
        let prev = self.0.take();
        UUID_SEQUENCE.with(|c| *c.borrow_mut() = prev);
    }
}

/// Runs `f` with the captured uuid sequence `seq` active on this thread, then puts back the
/// sequence that was set before, also when `f` panics.
pub fn with_captured_uuid_sequence<T>(seq: Option<UuidSequence>, f: impl FnOnce() -> T) -> T {
    let _restore = RestoreSequence(capture_uuid_sequence());
    UUID_SEQUENCE.with(|c| *c.borrow_mut() = seq);
    f()
}

/// Runs `f` with the uuid sequence `seq` set on this thread, then puts back the sequence that was
/// set before, also when `f` panics. A job that mints uuids in this scope mints the same ones
/// wherever it runs.
pub fn with_uuid_sequence<T>(seq: (u64, u64), f: impl FnOnce() -> T) -> T {
    let handle = UuidSequence(Arc::new(Sequence {
        seed: seq.0,
        next: AtomicU64::new(seq.1),
    }));
    with_captured_uuid_sequence(Some(handle), f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_uuid_sequence_restores_the_previous_sequence_after_a_panic() {
        set_uuid_sequence(None);
        let caught = std::panic::catch_unwind(|| {
            with_uuid_sequence((7, 0), || {
                let _ = new_uuid();
                panic!("job failed");
            })
        });
        assert!(caught.is_err());
        assert!(uuid_sequence().is_none(), "the job's sequence is still set after the panic");
    }

    #[test]
    fn with_uuid_sequence_restores_the_previous_sequence_after_a_normal_return() {
        set_uuid_sequence(Some((3, 5)));
        let inner = with_uuid_sequence((7, 0), uuid_sequence);
        assert_eq!(inner, Some((7, 0)));
        assert_eq!(uuid_sequence(), Some((3, 5)));
        set_uuid_sequence(None);
    }

    #[test]
    fn captured_uuid_sequence_advances_caller_counter_across_threads_without_forking() {
        with_uuid_sequence((9, 0), || {
            let first = new_uuid();
            let captured = capture_uuid_sequence();
            let second = std::thread::spawn(move || {
                set_uuid_sequence(Some((99, 42)));
                let minted = with_captured_uuid_sequence(captured, new_uuid);
                assert_eq!(uuid_sequence(), Some((99, 42)));
                set_uuid_sequence(None);
                minted
            })
            .join()
            .unwrap();
            let third = new_uuid();

            assert_ne!(first, second);
            assert_ne!(second, third);
            assert_eq!(uuid_sequence(), Some((9, 3)));
        });
    }
}
