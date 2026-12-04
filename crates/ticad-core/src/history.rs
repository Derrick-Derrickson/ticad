//! The commit history of a session: named entries, a depth limit, and the position between
//! applied and undone entries.
//!
//! Each entry keeps the operations that flip its change: while the entry is applied they undo
//! it, and once undone they redo it. Flipping an entry stores the operations that flip it back,
//! so undo, redo and jumps share one mechanism.

use crate::ops::{ItemRef, Op};
use std::collections::{BTreeSet, VecDeque};

/// Stable identity of a commit for the life of the session (never reused).
pub type EntryId = u64;

/// One commit as the user sees it in the history list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: EntryId,
    /// The command that made the commit, or a label describing its operations.
    pub title: String,
    /// The user who made the commit.
    pub user: u32,
    /// False once undone: the entry is then only redoable.
    pub applied: bool,
}

/// What a commit is, for the per-user undo and redo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// An edit made by a user.
    Change,
    /// A per-user undo of the entry with this ID (see `Session::undo_for`).
    Undo(EntryId),
    /// A per-user redo of the undo entry with this ID (see `Session::redo_for`).
    Redo(EntryId),
}

/// What a commit changed, for the conflict check of a per-user undo or redo: the objects it
/// added, removed or changed, the design settings it changed by path, or a whole-board
/// replacement that touches everything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Touched {
    pub(crate) whole: bool,
    pub(crate) items: Vec<ItemRef>,
    pub(crate) settings: BTreeSet<String>,
}

impl Touched {
    pub(crate) fn whole() -> Self {
        Self { whole: true, items: Vec::new(), settings: BTreeSet::new() }
    }

    pub(crate) fn is_empty(&self) -> bool {
        !self.whole && self.items.is_empty() && self.settings.is_empty()
    }

    /// What this and `later` both changed, as `kind uuid` for objects, `setting path` for
    /// settings, and `whole board` when a whole-board replacement is involved. Empty when they do
    /// not clash.
    pub(crate) fn clashes(&self, later: &Touched) -> Vec<String> {
        if (self.whole && !later.is_empty()) || (later.whole && !self.is_empty()) {
            return vec!["whole board".to_owned()];
        }
        let mut out: BTreeSet<String> = self
            .items
            .iter()
            .filter(|r| later.items.contains(r))
            .map(|r| format!("{} {}", r.kind.name(), r.uuid))
            .collect();
        out.extend(self.settings.intersection(&later.settings).map(|p| format!("setting {p}")));
        out.into_iter().collect()
    }
}

/// Flip payload stored in a history entry: either inverse operations or a whole-board snapshot.
#[derive(Clone)]
pub(crate) enum Payload {
    Ops(Vec<Op>),
    WholeBoard(Box<ticad_model::Board>),
}

pub(crate) struct Commit {
    pub(crate) entry: Entry,
    /// Operations (or whole-board snapshot) that flip this entry (see the module comment).
    payload: Payload,
    /// Net names the commit interned, in the order they got their ids: undoing the entry
    /// removes them from the board's net table, redoing it interns them again.
    nets: Vec<String>,
    /// What the commit changed: a per-user undo or redo is refused when another user has since
    /// changed one of these objects or settings.
    pub(crate) touched: Touched,
    /// What the commit is (an edit, or a per-user undo or redo of an entry).
    pub(crate) kind: Kind,
}

pub(crate) struct History {
    /// Oldest first; `commits[..applied]` are applied, the rest are undone.
    commits: VecDeque<Commit>,
    applied: usize,
    next_id: EntryId,
    depth: usize,
}

impl History {
    pub(crate) fn new() -> History {
        History { commits: VecDeque::new(), applied: 0, next_id: 1, depth: usize::MAX }
    }

    /// Record a new commit after the current position; undone entries are dropped.
    pub(crate) fn push(&mut self, title: String, user: u32, inverse: Vec<Op>, nets: Vec<String>, touched: Touched, kind: Kind) -> EntryId {
        self.push_payload(title, user, Payload::Ops(inverse), nets, touched, kind)
    }

    /// Record a new commit with an explicit [`Payload`] after the current position.
    pub(crate) fn push_payload(&mut self, title: String, user: u32, payload: Payload, nets: Vec<String>, touched: Touched, kind: Kind) -> EntryId {
        self.commits.truncate(self.applied);
        let id = self.next_id;
        self.next_id += 1;
        self.commits.push_back(Commit { entry: Entry { id, title, user, applied: true }, payload, nets, touched, kind });
        self.applied += 1;
        self.enforce_depth();
        id
    }

    /// Keep at most `n` entries, dropping the oldest. Only commits made after this call are
    /// subject to a raised limit: dropped entries are not restored.
    pub(crate) fn set_depth(&mut self, n: usize) {
        self.depth = n;
        self.enforce_depth();
    }

    pub(crate) fn depth(&self) -> usize {
        self.depth
    }

    fn enforce_depth(&mut self) {
        let extra = self.commits.len().saturating_sub(self.depth);
        if extra > 0 {
            self.commits.drain(..extra);
            self.applied = self.applied.saturating_sub(extra);
        }
    }

    /// Take the flip payload of the newest applied entry, moving the position back.
    /// Returns its index, to be given back with [`History::put`], and the net names it interned.
    pub(crate) fn step_back(&mut self) -> Option<(usize, Payload, Vec<String>)> {
        if self.applied == 0 {
            return None;
        }
        self.applied -= 1;
        let i = self.applied;
        let payload = std::mem::replace(&mut self.commits[i].payload, Payload::Ops(Vec::new()));
        Some((i, payload, self.commits[i].nets.clone()))
    }

    /// Take the flip payload of the oldest undone entry, moving the position forward.
    pub(crate) fn step_forward(&mut self) -> Option<(usize, Payload, Vec<String>)> {
        if self.applied == self.commits.len() {
            return None;
        }
        let i = self.applied;
        self.applied += 1;
        let payload = std::mem::replace(&mut self.commits[i].payload, Payload::Ops(Vec::new()));
        Some((i, payload, self.commits[i].nets.clone()))
    }

    /// Store the flip payload of entry `i` after it was flipped.
    pub(crate) fn put(&mut self, i: usize, payload: Payload) {
        self.commits[i].payload = payload;
    }

    /// Index of the entry with this ID, if it is still kept.
    pub(crate) fn index_of(&self, id: EntryId) -> Option<usize> {
        self.commits.iter().position(|c| c.entry.id == id)
    }

    /// Number of applied entries (those that undo can remove).
    pub(crate) fn applied(&self) -> usize {
        self.applied
    }

    pub(crate) fn redo_len(&self) -> usize {
        self.commits.len() - self.applied
    }

    pub(crate) fn entries(&self) -> Vec<Entry> {
        self.commits
            .iter()
            .enumerate()
            .map(|(i, c)| Entry { applied: i < self.applied, ..c.entry.clone() })
            .collect()
    }

    /// Index of the newest applied edit of `user` that is not reverted by an applied undo, if any.
    pub(crate) fn undo_candidate(&self, user: u32) -> Option<usize> {
        (0..self.applied).rev().find(|&i| {
            let c = &self.commits[i];
            c.entry.user == user && c.kind == Kind::Change && !self.is_reverted(c.entry.id)
        })
    }

    /// Index of the newest applied undo of `user` that is not redone, if any: its redo is the
    /// next per-user redo of that user.
    pub(crate) fn redo_candidate(&self, user: u32) -> Option<usize> {
        (0..self.applied).rev().find(|&i| {
            let c = &self.commits[i];
            c.entry.user == user && matches!(c.kind, Kind::Undo(_)) && !self.is_redone(c.entry.id)
        })
    }

    /// True when an applied undo reverts entry `id` and no applied redo has redone that undo.
    fn is_reverted(&self, id: EntryId) -> bool {
        self.commits.iter().take(self.applied).any(|c| c.kind == Kind::Undo(id) && !self.is_redone(c.entry.id))
    }

    /// True when an applied redo has redone the undo entry `id`.
    fn is_redone(&self, id: EntryId) -> bool {
        self.commits.iter().take(self.applied).any(|c| c.kind == Kind::Redo(id))
    }

    pub(crate) fn commit(&self, i: usize) -> &Commit {
        &self.commits[i]
    }

    /// The applied entries newer than entry `i`, oldest first.
    pub(crate) fn applied_after(&self, i: usize) -> impl Iterator<Item = &Commit> {
        self.commits.iter().take(self.applied).skip(i + 1)
    }

    /// The flip payload of entry `i` as stored now.
    pub(crate) fn flip_payload(&self, i: usize) -> Payload {
        self.commits[i].payload.clone()
    }

    pub(crate) fn clear(&mut self) {
        self.commits.clear();
        self.applied = 0;
    }
}
