//! Branches: a private line of commits on a snapshot of the board (ARCH_CORE_002).
//!
//! [`Session::branch`] takes the board as it is now. Commits made on the [`Branch`] change only
//! its own copy, which shares storage with the main line (ARCH_CORE_008). [`Session::accept`]
//! lands the branch's operations on the main line as one commit, so the whole run is one undo
//! step; [`Branch::discard`] drops it and leaves the main line as it was.

use crate::changes::ChangeSet;
use crate::ops::{self, ItemRef, Op};
use crate::session::{Session, SessionError};
use std::collections::HashSet;
use ticad_model::Board;

/// A line of commits on a snapshot of the board, separate from the session's history.
pub struct Branch {
    /// Revision of the session the branch started from.
    base_rev: u64,
    /// The board the branch started from; compared with the main line on accept.
    base: Board,
    /// The branch's own board, changed by its commits.
    board: Board,
    /// Length of the net table when the branch last moved: names past it were interned by the
    /// branch and are dropped again if one of its commits fails.
    net_mark: usize,
    /// Operations the branch has applied, in order; accepting replays them on the main line.
    ops: Vec<Op>,
    /// Every item a branch commit added, removed or modified.
    touched: HashSet<ItemRef>,
}

impl Branch {
    /// The branch's board, with its commits applied.
    pub fn board(&self) -> &Board {
        &self.board
    }

    /// Revision of the session the branch started from.
    pub fn base_rev(&self) -> u64 {
        self.base_rev
    }

    /// Apply a group of operations to the branch atomically (all or nothing). Nothing is
    /// recorded in the session's history.
    pub fn apply(&mut self, group: Vec<Op>) -> Result<(), SessionError> {
        if group.is_empty() {
            return Ok(());
        }
        let mut inv = Vec::with_capacity(group.len());
        let mut applied_ops = Vec::with_capacity(group.len());
        let mut changes = ChangeSet::new(0);
        for op in group {
            let applied = op.clone();
            match ops::apply(&mut self.board, op) {
                Ok(i) => {
                    changes.record(&self.board, &applied, &i, None);
                    applied_ops.push(applied);
                    inv.push(i);
                }
                Err(e) => {
                    for i in inv.into_iter().rev() {
                        let r = ops::apply(&mut self.board, i);
                        debug_assert!(r.is_ok(), "rollback failed: {r:?}");
                    }
                    self.board.truncate_nets(self.net_mark);
                    return Err(e.into());
                }
            }
        }
        ticad_model::annot::dimension::refresh_all(&mut self.board);
        self.touched.extend(changes.added.into_iter().chain(changes.removed).chain(changes.modified));
        self.ops.extend(applied_ops);
        self.net_mark = self.board.nets.len();
        Ok(())
    }

    /// Drop the branch. The session is not affected.
    pub fn discard(self) {}
}

impl Session {
    /// Start a branch on the board as it is now.
    pub fn branch(&self) -> Branch {
        Branch {
            base_rev: self.rev(),
            base: self.board.clone(),
            board: self.board.clone(),
            net_mark: self.board.nets.len(),
            ops: Vec::new(),
            touched: HashSet::new(),
        }
    }

    /// Land a branch's net change on the main line as one commit titled `title`, one undo step.
    /// If the main line has changed since the branch started, the accept is refused (and nothing
    /// is changed) when an item the branch touched differs now from when the branch started.
    /// Otherwise the branch's operations are applied to the main line.
    pub fn accept(&mut self, branch: Branch, title: &str) -> Result<(), SessionError> {
        if branch.ops.is_empty() {
            return Ok(());
        }
        if branch.base_rev != self.rev() {
            for r in &branch.touched {
                if ops::find_item(&branch.base, r) != ops::find_item(&self.board, r) {
                    return Err(SessionError(format!(
                        "branch not accepted: {:?} {} changed on the main line since the branch started",
                        r.kind, r.uuid
                    )));
                }
            }
        }
        self.apply_named(title, branch.ops)
    }
}
