//! Per-net and per-group check scope (ARCH_DRC_007, ARCH_DRC_001).
//!
//! The registry's [`Check`] already runs per tile, per net or per board; this module adds the
//! group unit (matched groups and differential pairs) and two convenience traits that adapt to
//! [`Check`], so a net or group check is written as one function of one net or one group and the
//! registry, cancellation and incremental runs stay the ones of stage 2:
//!
//! - [`NetCheck`] runs once per net, wrapped by [`PerNet`] (unit [`Unit::Net`]).
//! - [`GroupCheck`] runs once per group, wrapped by [`PerGroup`] (unit [`Unit::Group`]).
//!
//! An incremental run sets [`Ctx::nets`] to the nets a commit touched: a net check then runs on
//! those nets only, and a group check on every group with at least one of them, whole. A commit
//! that changes which nets a group holds touches the group's nets: [`changed_group_nets`] lists
//! them, for the caller to add to the touched nets.
//!
//! The output of one adapter is in a stable order: net (or group) order, then position. The
//! registry then sorts the whole run by its stable key.

use std::collections::{BTreeMap, BTreeSet};

use ticad_geom::par::{par_items, Cancelled};
use ticad_model::diffpair::all_pairs;
use ticad_model::netgroup::Member;
use ticad_model::{Board, NetId};

use crate::check::{Check, Ctx, Region, Unit};
use crate::Violation;

/// What a [`CheckGroup`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GroupKind {
    /// A differential pair, explicit or inferred from the net names.
    DiffPair,
    /// A net group that a matched group (length or delay) refers to.
    Matched,
}

/// A set of nets checked together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckGroup {
    pub kind: GroupKind,
    pub name: String,
    /// The member nets, ascending and without repeats.
    pub nets: Vec<NetId>,
}

impl CheckGroup {
    /// Whether any of `nets` is a member.
    pub fn touches(&self, nets: &[NetId]) -> bool {
        nets.iter().any(|n| self.nets.binary_search(n).is_ok())
    }
}

/// Every group of the board in a stable order: the differential pairs, then the matched groups,
/// each by name. A group with no net on the board is left out.
pub fn check_groups(b: &Board) -> Vec<CheckGroup> {
    let mut out: Vec<CheckGroup> = group_net_names(b)
        .into_iter()
        .filter_map(|((kind, name), names)| {
            let nets: Vec<NetId> = names.iter().filter_map(|n| b.net(n)).collect::<BTreeSet<_>>().into_iter().collect();
            (!nets.is_empty()).then_some(CheckGroup { kind, name, nets })
        })
        .collect();
    out.sort_by(|a, b| (a.kind, &a.name).cmp(&(b.kind, &b.name)));
    out
}

/// The member net names of every group of `b`, by (kind, name).
fn group_net_names(b: &Board) -> BTreeMap<(GroupKind, String), BTreeSet<String>> {
    let pairs = all_pairs(b);
    let mut out = BTreeMap::new();
    for p in &pairs {
        out.insert((GroupKind::DiffPair, p.name.clone()), BTreeSet::from([p.positive.clone(), p.negative.clone()]));
    }
    for m in &b.net_groups.matched {
        let Some(g) = b.net_groups.group(&m.group) else { continue };
        let names = out.entry((GroupKind::Matched, g.name.clone())).or_insert_with(BTreeSet::new);
        for member in &g.members {
            match member {
                Member::Net(n) | Member::PinPair { net: n, .. } => {
                    names.insert(n.clone());
                }
                Member::DiffPair(pair) => {
                    if let Some(p) = pairs.iter().find(|p| &p.name == pair) {
                        names.insert(p.positive.clone());
                        names.insert(p.negative.clone());
                    }
                }
            }
        }
    }
    out
}

/// The nets of `after` in every group whose member nets differ between `before` and `after`
/// (a group added, removed or with a member added or removed), ascending. Adding them to the
/// touched nets of an incremental run re-checks those groups whole.
pub fn changed_group_nets(before: &Board, after: &Board) -> Vec<NetId> {
    let old = group_net_names(before);
    let new = group_net_names(after);
    let mut names: BTreeSet<&String> = BTreeSet::new();
    for (key, set) in &new {
        if old.get(key) != Some(set) {
            names.extend(set);
        }
    }
    for (key, set) in &old {
        if !new.contains_key(key) {
            names.extend(set);
        }
    }
    names.into_iter().filter_map(|n| after.net(n)).collect::<BTreeSet<_>>().into_iter().collect()
}

/// A check of one net at a time. Register it wrapped in [`PerNet`].
pub trait NetCheck: Sync {
    /// Stable identifier of this check.
    fn id(&self) -> &'static str;

    /// The violations of `net`.
    fn run_net(&self, ctx: &Ctx<'_>, net: NetId) -> Vec<Violation>;

    /// Whether this check should run for `ctx`.
    fn enabled(&self, _ctx: &Ctx<'_>) -> bool {
        true
    }
}

/// A check of one group at a time. Register it wrapped in [`PerGroup`].
pub trait GroupCheck: Sync {
    /// Stable identifier of this check.
    fn id(&self) -> &'static str;

    /// The violations of `group`.
    fn run_group(&self, ctx: &Ctx<'_>, group: &CheckGroup) -> Vec<Violation>;

    /// Whether this check should run for `ctx`.
    fn enabled(&self, _ctx: &Ctx<'_>) -> bool {
        true
    }
}

/// Adapts a [`NetCheck`] to [`Check`]: runs it on every net of the board but the unconnected
/// one, or on [`Ctx::nets`] when set.
pub struct PerNet<C>(pub C);

/// Adapts a [`GroupCheck`] to [`Check`]: runs it on every group of [`check_groups`], or on the
/// groups with a member in [`Ctx::nets`] when set.
pub struct PerGroup<C>(pub C);

/// The nets a net check runs on, ascending.
fn nets_to_check(ctx: &Ctx<'_>) -> Vec<NetId> {
    let mut nets: Vec<NetId> = match ctx.nets {
        Some(n) => n.to_vec(),
        None => (1..ctx.board.nets.len() as u32).map(NetId).collect(),
    };
    nets.retain(|n| !n.is_none() && (n.0 as usize) < ctx.board.nets.len());
    nets.sort();
    nets.dedup();
    nets
}

/// The groups a group check runs on, in [`check_groups`] order.
pub fn groups_to_check(ctx: &Ctx<'_>) -> Vec<CheckGroup> {
    let mut groups = check_groups(ctx.board);
    if let Some(nets) = ctx.nets {
        groups.retain(|g| g.touches(nets));
    }
    groups
}

/// One unit's violations, by position (the check's own order among equal positions).
fn by_position(mut v: Vec<Violation>) -> Vec<Violation> {
    v.sort_by_key(|x| (x.pos.x, x.pos.y));
    v
}

impl<C: NetCheck> Check for PerNet<C> {
    fn id(&self) -> &'static str {
        self.0.id()
    }

    fn unit(&self) -> Unit {
        Unit::Net
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        let nets = nets_to_check(ctx);
        let parts = par_items(&nets, ctx.task, |_, net, _| by_position(self.0.run_net(ctx, *net)))?;
        Ok(parts.into_iter().flatten().collect())
    }

    fn enabled(&self, ctx: &Ctx<'_>) -> bool {
        self.0.enabled(ctx)
    }
}

impl<C: GroupCheck> Check for PerGroup<C> {
    fn id(&self) -> &'static str {
        self.0.id()
    }

    fn unit(&self) -> Unit {
        Unit::Group
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        let groups = groups_to_check(ctx);
        let parts = par_items(&groups, ctx.task, |_, g, _| by_position(self.0.run_group(ctx, g)))?;
        Ok(parts.into_iter().flatten().collect())
    }

    fn enabled(&self, ctx: &Ctx<'_>) -> bool {
        self.0.enabled(ctx)
    }
}
