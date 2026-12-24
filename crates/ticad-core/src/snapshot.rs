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
use std::any::Any;
use std::collections::BTreeMap;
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
    /// The result of a pipeline stage (see `pipeline`), stored under the stage's key.
    Stage(&'static str, Arc<dyn Any + Send + Sync>),
    /// A pipeline stage result together with an updated board (such as auto-refilled zones)
    /// for the same revision.
    StageWithBoard(&'static str, Arc<dyn Any + Send + Sync>, Arc<Board>),
}

/// One revision of the board, as readers see it. Never changes after it is built.
#[derive(Clone)]
pub struct Snapshot {
    pub rev: u64,
    pub board: Arc<Board>,
    has_stage_board: bool,
    index: Option<Tagged<Arc<CopperIndex>>>,
    connectivity: Option<Tagged<Arc<Connectivity>>>,
    violations: Option<Tagged<Arc<Vec<Violation>>>>,
    stages: BTreeMap<String, Tagged<Arc<dyn Any + Send + Sync>>>,
    /// Set on a read-only session: whether undo and redo may move its history.
    pub(crate) read_only: Option<(bool, bool)>,
}

impl Snapshot {
    /// A snapshot of revision `rev` with no derived parts yet.
    pub fn new(rev: u64, board: Arc<Board>) -> Snapshot {
        Snapshot { rev, board, has_stage_board: false, index: None, connectivity: None, violations: None, stages: BTreeMap::new(), read_only: None }
    }

    /// The stage-updated board if a pipeline stage replaced `board` for this revision.
    pub fn stage_board(&self) -> Option<&Arc<Board>> {
        self.has_stage_board.then_some(&self.board)
    }

    /// The copper index, if it was computed for this revision.
    pub fn index(&self) -> Option<&Arc<CopperIndex>> {
        current(&self.index, self.rev)
    }

    /// The connectivity, if it was computed for this revision.
    pub fn connectivity(&self) -> Option<&Arc<Connectivity>> {
        current(&self.connectivity, self.rev)
    }

    /// The connectivity from either `Part::Connectivity` or the `"conn"` pipeline stage.
    pub fn resolved_connectivity(&self) -> Option<&Connectivity> {
        self.connectivity()
            .map(Arc::as_ref)
            .or_else(|| self.stage("conn").and_then(|v| v.downcast_ref::<Connectivity>()))
    }

    /// The violations, if they were computed for this revision.
    pub fn violations(&self) -> Option<&Arc<Vec<Violation>>> {
        current(&self.violations, self.rev)
    }

    /// The result of pipeline stage `key`, if it was computed for this revision.
    pub fn stage(&self, key: &str) -> Option<&Arc<dyn Any + Send + Sync>> {
        self.stages.get(key).filter(|t| t.rev == self.rev).map(|t| &t.value)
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
            Part::Stage(key, v) => {
                s.stages.insert(key.to_owned(), Tagged { rev, value: v });
            }
            Part::StageWithBoard(key, v, b) => {
                s.stages.insert(key.to_owned(), Tagged { rev, value: v });
                if rev == self.rev {
                    s.board = b;
                    s.has_stage_board = true;
                }
            }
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

    /// Attach `part` to the newest snapshot if it is still revision `rev`, in one atomic step.
    /// Returns false (and changes nothing) when a newer revision was published meanwhile, so a
    /// result computed for an old revision is never shown as current.
    pub fn attach_if_current(&self, rev: u64, part: Part) -> bool {
        let old = self.cur.rcu(|cur| {
            if cur.rev == rev {
                Arc::new(cur.with_part(rev, part.clone()))
            } else {
                cur.clone()
            }
        });
        old.rev == rev
    }

    /// Publish `s` as the newest snapshot. Only the session (the single writer) calls this, so
    /// it is not visible outside the crate: readers get `Latest` only to call `load`.
    pub(crate) fn store(&self, s: Arc<Snapshot>) {
        self.cur.store(s);
    }

    /// Mark the newest snapshot as that of a read-only session, keeping its derived parts.
    pub(crate) fn set_read_only(&self, moves: (bool, bool)) {
        self.cur.rcu(|cur| {
            let mut s = Snapshot::clone(cur);
            s.read_only = Some(moves);
            Arc::new(s)
        });
    }
}
