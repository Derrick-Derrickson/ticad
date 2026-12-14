//! The objects a rule scope matches, and the rules whose scope matches nothing (REQ_RUL_018,
//! REQ_RUL_020, ARCH_RULE_004).
//!
//! A scope matches an object when the object could take part in a pair the condition accepts, in
//! a role (`A` or `B`) the condition names, with the other object unknown: the evaluator's
//! [`Ctx::could_match`] pre-filter, the test the resolver uses to bound clearances, limited to
//! the roles named. The candidates are the copper
//! items of the index (tracks, vias, pads, zones, copper graphics and texts), the footprints, and
//! zones that have no fill yet. The work is split by index tile, each item evaluated in the first
//! tile that holds it, and run in parallel; the result is sorted, so it is the same at any number
//! of threads.
//!
//! These functions read a board and its index and nothing else: callers run them on a snapshot,
//! off the UI thread (UIG-107).

use rayon::prelude::*;

use crate::model::Rule;
use crate::scope::{Ctx, Expr, Subject};
use ticad_geom::{ItemIndex, ItemRef, Prim};
use ticad_model::{Board, ItemId, ItemKind, NetId};

/// One object a scope is tested against.
struct Candidate<'a> {
    item: ItemRef,
    net: NetId,
    prims: &'a [Prim],
}

impl Candidate<'_> {
    /// Whether the object could take one of the roles `roles` in a pair the scope accepts.
    fn could_match(&self, b: &Board, scope: &Expr, roles: Roles) -> bool {
        let a = Subject { item: self.item, net: self.net, prims: self.prims };
        let ctx = Ctx { b, a, bb: None, layer: None, maybe: None, cache: None };
        (roles.a && ctx.could_match_as(scope, 'A')) || (roles.b && ctx.could_match_as(scope, 'B'))
    }
}

/// The roles a scope names. An object is tested only in those: in a scope about `A` alone, any
/// object could be the unconstrained `B`, so testing that role would match everything.
#[derive(Clone, Copy)]
struct Roles {
    a: bool,
    b: bool,
}

impl Roles {
    fn of(e: &Expr) -> Roles {
        fn walk(e: &Expr, r: &mut Roles) {
            let mut mark = |t: char| match t {
                'A' => r.a = true,
                'B' => r.b = true,
                _ => {}
            };
            match e {
                Expr::Prop(t, _) => mark(*t),
                Expr::Call(t, _, args) => {
                    mark(*t);
                    args.iter().for_each(|x| walk(x, r));
                }
                Expr::Not(x) => walk(x, r),
                Expr::Bin(l, _, rr) => {
                    walk(l, r);
                    walk(rr, r);
                }
                _ => {}
            }
        }
        let mut r = Roles { a: false, b: false };
        walk(e, &mut r);
        // A scope that names neither role is about the object itself.
        if !r.a && !r.b {
            r.a = true;
        }
        r
    }
}

/// The candidates in batches: one per index tile (the copper items first held by that tile),
/// then the copper items no tile holds, then the footprints and the zones without a fill.
fn batches<'a>(b: &Board, ix: &'a ItemIndex) -> Vec<Vec<Candidate<'a>>> {
    let copper = &ix.copper().items;
    let n = copper.len();
    let cand = |i: usize| Candidate { item: copper[i].item, net: copper[i].net, prims: &copper[i].prims };
    let mut seen = vec![false; n];
    let mut out: Vec<Vec<Candidate>> = Vec::new();
    for (_, _, _, ids) in ix.tile_contents() {
        let batch: Vec<Candidate> = ids
            .into_iter()
            .map(|id| id as usize)
            .filter(|&i| i < n && !std::mem::replace(&mut seen[i], true))
            .map(cand)
            .collect();
        if !batch.is_empty() {
            out.push(batch);
        }
    }
    let rest: Vec<Candidate> = (0..n).filter(|&i| !seen[i]).map(cand).collect();
    if !rest.is_empty() {
        out.push(rest);
    }
    let mut filled = vec![false; b.zones.len()];
    for c in copper {
        if let ItemRef::ZoneFill { zone, .. } = c.item
            && let Some(f) = filled.get_mut(zone as usize)
        {
            *f = true;
        }
    }
    let mut whole: Vec<Candidate> = (0..b.footprints.len())
        .map(|i| Candidate { item: ItemRef::Footprint(i as u32), net: NetId::NONE, prims: &[] })
        .collect();
    whole.extend(
        b.zones
            .iter()
            .enumerate()
            .filter(|(i, _)| !filled[*i])
            .map(|(i, z)| Candidate { item: ItemRef::ZoneFill { zone: i as u32, fill: 0 }, net: z.net, prims: &[] }),
    );
    if !whole.is_empty() {
        out.push(whole);
    }
    out
}

/// The board object an index item belongs to. A footprint's copper graphic or barcode, which an
/// [`ItemId`] cannot name, is reported as its footprint.
pub fn item_id(item: ItemRef) -> ItemId {
    match item {
        ItemRef::Track(i) => ItemId::new(ItemKind::Track, i),
        ItemRef::Via(i) => ItemId::new(ItemKind::Via, i),
        ItemRef::Pad { fp, pad } => ItemId::pad(fp, pad),
        ItemRef::ZoneFill { zone, .. } => ItemId::new(ItemKind::Zone, zone),
        ItemRef::Graphic(i) => ItemId::new(ItemKind::Graphic, i),
        ItemRef::Text(i) => ItemId::new(ItemKind::Text, i),
        ItemRef::Barcode(i) => ItemId::new(ItemKind::Barcode, i),
        ItemRef::FpGraphic { fp, .. } | ItemRef::FpBarcode { fp, .. } | ItemRef::Footprint(fp) => ItemId::new(ItemKind::Footprint, fp),
    }
}

/// The UUID of an object [`matches`] returns, or None when the id is out of range.
pub fn uuid_of(b: &Board, id: ItemId) -> Option<&str> {
    let i = id.index as usize;
    Some(match id.kind {
        ItemKind::Track => b.tracks.nth(i)?.uuid.as_str(),
        ItemKind::Via => b.vias.nth(i)?.uuid.as_str(),
        ItemKind::Pad => b.footprints.nth(i)?.pads.get(id.sub as usize)?.uuid.as_str(),
        ItemKind::Footprint => b.footprints.nth(i)?.uuid.as_str(),
        ItemKind::Zone => b.zones.nth(i)?.uuid.as_str(),
        ItemKind::Graphic => b.graphics.nth(i)?.uuid.as_str(),
        ItemKind::Text => b.texts.nth(i)?.uuid.as_str(),
        ItemKind::Barcode => b.barcodes.nth(i)?.uuid.as_str(),
        _ => return None,
    })
}

/// The objects of `b` that `scope` matches, sorted and without repeats. `ix` is the index of `b`.
pub fn matches(scope: &Expr, b: &Board, ix: &ItemIndex) -> Vec<ItemId> {
    let roles = Roles::of(scope);
    let mut out: Vec<ItemId> = batches(b, ix)
        .par_iter()
        .flat_map_iter(|batch| batch.iter().filter(|c| c.could_match(b, scope, roles)).map(|c| item_id(c.item)))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Every object a scope can match (what a rule without a condition applies to), sorted.
pub fn all(b: &Board, ix: &ItemIndex) -> Vec<ItemId> {
    let mut out: Vec<ItemId> = batches(b, ix).iter().flatten().map(|c| item_id(c.item)).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Whether `scope` matches any object of `b`; stops at the first.
pub fn matches_any(scope: &Expr, b: &Board, ix: &ItemIndex) -> bool {
    any_in(&batches(b, ix), scope, b)
}

fn any_in(batches: &[Vec<Candidate>], scope: &Expr, b: &Board) -> bool {
    let roles = Roles::of(scope);
    batches.par_iter().any(|batch| batch.iter().any(|c| c.could_match(b, scope, roles)))
}

/// A rule whose scope matches no object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreachable {
    pub name: String,
    /// The rule's position in the rule text (see [`Rule::priority`]).
    pub priority: usize,
    /// The condition, as written back.
    pub condition: String,
}

impl Unreachable {
    /// The warning line for this rule.
    pub fn warning(&self) -> String {
        format!("warning: rule '{}' matches no object (condition: {}); check its condition or disable it", self.name, self.condition)
    }
}

/// The enabled rules of `rules` whose condition matches no object of `b`, once per rule block, in
/// rule order. A rule without a condition matches everything. A rule that matches objects but is
/// always overridden by a higher-priority rule is not listed: that is a conflict, not an empty
/// scope.
pub fn unreachable(rules: &[Rule], b: &Board, ix: &ItemIndex) -> Vec<Unreachable> {
    let mut out: Vec<Unreachable> = Vec::new();
    let mut checked = std::collections::BTreeSet::new();
    let batches = batches(b, ix);
    for r in rules.iter().filter(|r| r.enabled) {
        let Some(cond) = &r.condition else { continue };
        // The constraints of one block share its condition: test it once.
        if !checked.insert((r.name.as_str(), r.priority)) {
            continue;
        }
        if !any_in(&batches, cond, b) {
            out.push(Unreachable { name: r.name.clone(), priority: r.priority, condition: crate::file::expr_text(cond) });
        }
    }
    out
}
