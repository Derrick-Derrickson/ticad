//! Immutable board versions for readers, and the lock-free pointer to the latest one
//! (ARCH_CORE_008, ARCH_CORE_005).
//!
//! A [`Snapshot`] is written once: the session builds it after each commit and never changes
//! it. Derived parts (copper index, connectivity, violations) are attached later, each tagged
//! with the revision it was computed for. A part is only returned by the accessors when its tag
//! equals the snapshot's own revision, so a part of an older revision is never presented as
//! current. Attaching makes a new snapshot value; the old one stays valid for whoever holds it.
//!
//! [`Latest`] holds the pointer to the newest snapshot. Readers call [`Latest::load`], which
//! takes no lock and never waits for the writer; the single writer (the session) swaps the
//! pointer in [`Latest::store`]. A reader that holds an old snapshot keeps it alive, and the
//! memory is freed when the last holder drops it.

use arc_swap::ArcSwap;
use std::sync::Arc;
use ticad_conn::Connectivity;
use ticad_drc::Violation;
use ticad_geom::CopperIndex;
use ticad_model::Board;

/// A derived part, valid for the revision `rev` only.
#[derive(Clone, Debug)]
pub struct Tagged<T> {
    pub rev: u64,
    pub value: T,
}

/// A derived part to attach to the snapshot of a revision.
#[derive(Clone)]
pub enum Part {
    Index(Arc<CopperIndex>),
    Connectivity(Arc<Connectivity>),
    Violations(Arc<Vec<Violation>>),
}

/// One revision of the board, as readers see it. Never changes after it is built.
#[derive(Clone)]
pub struct Snapshot {
    pub rev: u64,
    pub board: Arc<Board>,
    index: Option<Tagged<Arc<CopperIndex>>>,
    connectivity: Option<Tagged<Arc<Connectivity>>>,
    violations: Option<Tagged<Arc<Vec<Violation>>>>,
}

impl Snapshot {
    /// A snapshot of revision `rev` with no derived parts yet.
    pub fn new(rev: u64, board: Arc<Board>) -> Snapshot {
        Snapshot { rev, board, index: None, connectivity: None, violations: None }
    }

    /// The copper index, if it was computed for this revision.
    pub fn index(&self) -> Option<&Arc<CopperIndex>> {
        current(&self.index, self.rev)
    }

    /// The connectivity, if it was computed for this revision.
    pub fn connectivity(&self) -> Option<&Arc<Connectivity>> {
        current(&self.connectivity, self.rev)
    }

    /// The violations, if they were computed for this revision.
    pub fn violations(&self) -> Option<&Arc<Vec<Violation>>> {
        current(&self.violations, self.rev)
    }

    /// This snapshot with `part` attached, tagged with `rev`, the revision the part was computed
    /// for. The accessors only return it while `rev` equals this snapshot's revision, so a part
    /// tagged with another revision is kept out of sight. The session checks `rev` before it
    /// publishes anything (see `Session::attach`).
    pub fn with_part(&self, rev: u64, part: Part) -> Snapshot {
        let mut s = self.clone();
        match part {
            Part::Index(v) => s.index = Some(Tagged { rev, value: v }),
            Part::Connectivity(v) => s.connectivity = Some(Tagged { rev, value: v }),
            Part::Violations(v) => s.violations = Some(Tagged { rev, value: v }),
        }
        s
    }
}

fn current<T>(part: &Option<Tagged<T>>, rev: u64) -> Option<&T> {
    part.as_ref().filter(|t| t.rev == rev).map(|t| &t.value)
}

/// The pointer to the newest snapshot. Cloning the handle shares the pointer.
pub struct Latest {
    cur: ArcSwap<Snapshot>,
}

impl Latest {
    pub fn new(first: Arc<Snapshot>) -> Latest {
        Latest { cur: ArcSwap::new(first) }
    }

    /// The newest snapshot. Takes no lock and does not wait for the writer.
    pub fn load(&self) -> Arc<Snapshot> {
        self.cur.load_full()
    }

    /// Publish `s` as the newest snapshot. Only the session (the single writer) calls this, so
    /// it is not visible outside the crate: readers get `Latest` only to call `load`.
    pub(crate) fn store(&self, s: Arc<Snapshot>) {
        self.cur.store(s);
    }
}
