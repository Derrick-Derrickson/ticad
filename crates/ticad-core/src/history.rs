//! The commit history of a session: named entries, a depth limit, and the position between
//! applied and undone entries.
//!
//! Each entry keeps the operations that flip its change: while the entry is applied they undo
//! it, and once undone they redo it. Flipping an entry stores the operations that flip it back,
//! so undo, redo and jumps share one mechanism.

use crate::ops::{ItemRef, Op};
use std::collections::VecDeque;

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

pub(crate) struct Commit {
    pub(crate) entry: Entry,
    /// Operations that flip this entry (see the module comment).
    ops: Vec<Op>,
    /// Net names the commit interned, in the order they got their ids: undoing the entry
    /// removes them from the board's net table, redoing it interns them again.
    nets: Vec<String>,
    /// Objects the commit added, removed or changed (by kind and UUID): a per-user undo is
    /// refused when another user has since changed one of them.
    pub(crate) touched: Vec<ItemRef>,
    /// The entry this commit undoes, when it is a per-user undo (see `Session::undo_for`).
    pub(crate) reverts: Option<EntryId>,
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
    pub(crate) fn push(&mut self, title: String, user: u32, inverse: Vec<Op>, nets: Vec<String>, touched: Vec<ItemRef>, reverts: Option<EntryId>) -> EntryId {
        self.commits.truncate(self.applied);
        let id = self.next_id;
        self.next_id += 1;
        self.commits.push_back(Commit { entry: Entry { id, title, user, applied: true }, ops: inverse, nets, touched, reverts });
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

    fn enforce_depth(&mut self) {
        let extra = self.commits.len().saturating_sub(self.depth);
        if extra > 0 {
            self.commits.drain(..extra);
            self.applied = self.applied.saturating_sub(extra);
        }
    }

    /// Take the flip operations of the newest applied entry, moving the position back.
    /// Returns its index, to be given back with [`History::put`], and the net names it interned.
    pub(crate) fn step_back(&mut self) -> Option<(usize, Vec<Op>, Vec<String>)> {
        if self.applied == 0 {
            return None;
        }
        self.applied -= 1;
        let i = self.applied;
        Some((i, std::mem::take(&mut self.commits[i].ops), self.commits[i].nets.clone()))
    }

    /// Take the flip operations of the oldest undone entry, moving the position forward.
    pub(crate) fn step_forward(&mut self) -> Option<(usize, Vec<Op>, Vec<String>)> {
        if self.applied == self.commits.len() {
            return None;
        }
        let i = self.applied;
        self.applied += 1;
        Some((i, std::mem::take(&mut self.commits[i].ops), self.commits[i].nets.clone()))
    }

    /// Store the flip operations of entry `i` after it was flipped.
    pub(crate) fn put(&mut self, i: usize, ops: Vec<Op>) {
        self.commits[i].ops = ops;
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

    /// Index of the newest applied entry of `user` that is not an undo and has not been undone
    /// by a per-user undo, if any.
    pub(crate) fn undo_candidate(&self, user: u32) -> Option<usize> {
        (0..self.applied).rev().find(|&i| {
            let c = &self.commits[i];
            c.entry.user == user && c.reverts.is_none() && !self.is_reverted(c.entry.id)
        })
    }

    /// True when an applied undo entry reverts entry `id`.
    fn is_reverted(&self, id: EntryId) -> bool {
        self.commits.iter().take(self.applied).any(|c| c.reverts == Some(id))
    }

    pub(crate) fn commit(&self, i: usize) -> &Commit {
        &self.commits[i]
    }

    /// The applied entries newer than entry `i`, oldest first.
    pub(crate) fn applied_after(&self, i: usize) -> impl Iterator<Item = &Commit> {
        self.commits.iter().take(self.applied).skip(i + 1)
    }

    /// The flip operations of entry `i` as stored now.
    pub(crate) fn flip_ops(&self, i: usize) -> Vec<Op> {
        self.commits[i].ops.clone()
    }

    pub(crate) fn clear(&mut self) {
        self.commits.clear();
        self.applied = 0;
    }
}
