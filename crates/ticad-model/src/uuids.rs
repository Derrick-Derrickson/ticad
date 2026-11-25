//! Fresh uuids for the model. On a thread where a sequence is set, they come from it, so two runs
//! of one command from the same sequence save the same bytes (the parity kit and the stage 1
//! scenario compare saved boards this way). `ticad_core` re-exports these functions.

thread_local! {
    /// The seed and counter of the deterministic uuid sequence of this thread, when one is set.
    static UUID_SEQUENCE: std::cell::Cell<Option<(u64, u64)>> = const { std::cell::Cell::new(None) };
}

/// A fresh uuid: random, or, on a thread where [`set_uuid_sequence`] set a sequence, the next one of it.
pub fn new_uuid() -> String {
    UUID_SEQUENCE.with(|c| match c.get() {
        Some((seed, n)) => {
            c.set(Some((seed, n + 1)));
            uuid::Uuid::from_u64_pair(seed, n).to_string()
        }
        None => uuid::Uuid::new_v4().to_string(),
    })
}

/// Make [`new_uuid`] deterministic on the calling thread: from now on it returns the uuids of the
/// sequence that starts at `(seed, 0)`. Two runs of one command from the same sequence give the
/// same uuids, so their saved boards can be compared (the parity kit does this). `None` restores
/// random uuids.
pub fn set_uuid_sequence(seq: Option<(u64, u64)>) {
    UUID_SEQUENCE.with(|c| c.set(seq));
}

/// The sequence set on this thread, if any: what [`set_uuid_sequence`] last set.
pub fn uuid_sequence() -> Option<(u64, u64)> {
    UUID_SEQUENCE.with(|c| c.get())
}

/// Puts back the uuid sequence of a thread when dropped, so that a panic inside a scope cannot
/// leave the job's sequence set.
struct RestoreSequence(Option<(u64, u64)>);

impl Drop for RestoreSequence {
    fn drop(&mut self) {
        set_uuid_sequence(self.0);
    }
}

/// Runs `f` with the uuid sequence `seq` set on this thread, then puts back the sequence that was
/// set before, also when `f` panics. A job that mints uuids in this scope mints the same ones
/// wherever it runs.
pub fn with_uuid_sequence<T>(seq: (u64, u64), f: impl FnOnce() -> T) -> T {
    let _restore = RestoreSequence(uuid_sequence());
    set_uuid_sequence(Some(seq));
    f()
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
}
