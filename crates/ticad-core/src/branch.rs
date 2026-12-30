//! Branches: a private line of commits on a snapshot of the board (ARCH_CORE_002).
//!
//! [`Session::branch`] takes the board as it is now. Commits made on the [`Branch`] change only
//! its own copy, which shares storage with the main line (ARCH_CORE_008). [`Session::accept`]
//! lands the branch's operations on the main line as one commit, so the whole run is one undo
//! step; [`Branch::discard`] drops it and leaves the main line as it was.
//!
//! The operations a branch records are the ones it actually applied: an added track or via has
//! its uuid fixed before it is applied, so the recorded op replays to the same item on the main
//! line. Net ids are indices into the net table, so accepting also requires the two tables to
//! agree on every index the branch uses.

use crate::changes::ChangeSet;
use crate::ops::{self, ItemRef, Op};
use crate::session::{Session, SessionError};
use std::collections::BTreeSet;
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
    /// Operations the branch has applied, in order, with every new item's uuid fixed; accepting
    /// replays them on the main line.
    ops: Vec<Op>,
    /// Every item a branch commit added, removed or modified. Ordered, so that a refusal names
    /// the same item every time.
    touched: BTreeSet<ItemRef>,
    /// Whether a branch commit changed board-level settings (design settings, net classes or net
    /// groups). Those are whole values, so they cannot be merged with a main line that moved.
    board_level: bool,
}

/// Give every add in `op` the uuid that applying it would otherwise assign, so the op recorded
/// for replay names the same item the branch holds.
pub(crate) fn fix_new_uuids(op: &mut Op) {
    match op {
        Op::AddTrack(t) if t.uuid.is_empty() => t.uuid = ops::new_uuid(),
        Op::AddVia(v) if v.uuid.is_empty() => v.uuid = ops::new_uuid(),
        Op::Insert { item: ticad_model::Item::Track(t), .. } if t.uuid.is_empty() => t.uuid = ops::new_uuid(),
        Op::Insert { item: ticad_model::Item::Via(v), .. } if v.uuid.is_empty() => v.uuid = ops::new_uuid(),
        Op::Group(ops) => ops.iter_mut().for_each(fix_new_uuids),
        _ => {}
    }
}

/// Whether `op` changes board-level settings rather than items.
fn is_board_level(op: &Op) -> bool {
    match op {
        Op::SetSetting { .. } | Op::SetNetGroups(_) | Op::SetPairs { .. } | Op::SetNetclasses { .. } | Op::SetBoardPart(_) | Op::SetRooms(_) => true,
        Op::Group(ops) => ops.iter().any(is_board_level),
        _ => false,
    }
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
        let mut board_level = self.board_level;
        for mut op in group {
            fix_new_uuids(&mut op);
            if let Err(e) = crate::lock::check_op(&self.board, &op).and_then(|()| crate::mech_owner::check_op(&self.board, &op)) {
                for i in inv.into_iter().rev() {
                    let r = ops::apply(&mut self.board, i);
                    debug_assert!(r.is_ok(), "rollback failed: {r:?}");
                }
                self.board.truncate_nets(self.net_mark);
                return Err(e.into());
            }
            let applied = op.clone();
            match ops::apply(&mut self.board, op) {
                Ok(i) => {
                    changes.record(&self.board, &applied, &i, None);
                    board_level |= is_board_level(&applied);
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
        ticad_model::annot::leader::refresh_all(&mut self.board);
        // The generated tables follow the stack and the copper of this branch, and are touched too.
        for r in ticad_model::annot::table_gen::refresh_all(&mut self.board) {
            self.touched.insert(ItemRef::new(ticad_model::ItemKind::Table, r.uuid));
        }
        self.touched.extend(changes.added.into_iter().chain(changes.removed).chain(changes.modified));
        self.ops.extend(applied_ops);
        self.board_level = board_level;
        self.net_mark = self.board.nets.len();
        Ok(())
    }

    /// Apply a group of operations, after taking on the net names a run interned past the
    /// branch's table (in order). The names come from a working copy (see
    /// [`Session::working_copy`]) whose operations name nets by index.
    pub fn apply_run(&mut self, nets: &[String], group: Vec<Op>) -> Result<(), SessionError> {
        for n in nets {
            self.board.intern_net(n);
        }
        self.net_mark = self.board.nets.len();
        self.apply(group)
    }

    /// Drop the branch. The session is not affected.
    pub fn discard(self) {}

    /// A branch on `board` as it is at revision `base_rev` of its session.
    pub(crate) fn on(board: &Board, base_rev: u64) -> Branch {
        Branch {
            base_rev,
            base: board.clone(),
            board: board.clone(),
            net_mark: board.nets.len(),
            ops: Vec::new(),
            touched: BTreeSet::new(),
            board_level: false,
        }
    }
}

impl Session {
    /// Start a branch on the board as it is now.
    pub fn branch(&self) -> Branch {
        Branch::on(&self.board, self.rev())
    }

    /// Land a branch's net change on the main line as one commit titled `title`, one undo step.
    ///
    /// The accept is refused, and nothing changed, when:
    /// - the branch changed board-level settings and the main line has moved since it started;
    /// - an item the branch touched differs on the main line now from when the branch started;
    /// - the two net tables disagree on an index (the branch's net ids would land on other nets).
    pub fn accept(&mut self, branch: Branch, title: &str) -> Result<(), SessionError> {
        if branch.ops.is_empty() {
            return Ok(());
        }
        if branch.base_rev != self.rev() {
            if branch.board_level {
                return Err(SessionError(
                    "branch not accepted: board settings changed on the branch, and the main line changed since the branch started".into(),
                ));
            }
            for r in &branch.touched {
                if ops::find_item(&branch.base, r) != ops::find_item(&self.board, r) {
                    return Err(SessionError(format!(
                        "branch not accepted: {} {} changed on the main line since the branch started; start a new branch",
                        r.kind.name(), r.uuid
                    )));
                }
            }
        }
        // Net ids in the ops are indices into the branch's table. Both tables must agree on every
        // index they share; names the branch interned past the main table are added in order.
        let common = self.board.nets.len().min(branch.board.nets.len());
        if self.board.nets[..common] != branch.board.nets[..common] {
            return Err(SessionError(
                "branch not accepted: the net table changed on the main line since the branch started".into(),
            ));
        }
        let Branch { board, ops, .. } = branch;
        let have = self.board.nets.len();
        for name in board.nets.iter().skip(have) {
            self.board.intern_net(name);
        }
        debug_assert!(self.board.nets[..board.nets.len()] == board.nets[..]);
        self.apply_named(title, ops)
    }
}
