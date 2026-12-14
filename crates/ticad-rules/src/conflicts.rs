//! Conflicting design rules (REQ_RUL_019, ARCH_RULE_004): two enabled rules of one kind that both
//! apply to some object and whose limits leave no value that meets both, and rules that never
//! take effect because a later rule always overrides them.
//!
//! A rule's scope is judged on the objects of the board: the copper items of the index and the
//! footprints. The resolver takes the limits (`min`, `max`) of a kind from the last matching rule
//! that sets one and `opt` from the last that sets it, so a rule is *shadowed* when, on every
//! object and layer it applies to, a later rule matches too and replaces each value it sets.
//!
//! Only conditions the evaluator decides exactly for one object are judged: conditions about `A`
//! alone, calling only functions it works out ([`crate::scope::EVALUATED_FUNCTIONS`], without
//! `existsOnLayer`, which depends on the layer asked about). Rules about object pairs (naming `B`)
//! or using `fromTo` are left out rather than guessed at, so nothing is reported that is not
//! certain. These functions read a board and its index only: callers run them on a snapshot.

use rayon::prelude::*;

use crate::model::{MinOptMax, Rule, RuleKind, RuleSet};
use crate::scope::{Ctx, Expr, Subject, EVALUATED_FUNCTIONS};
use ticad_geom::{ItemIndex, ItemRef, Prim};
use ticad_model::{Board, LayerId, LayerSet, NetId};

/// How two rules conflict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConflictKind {
    /// Both apply to the example object on `layer` and their limits do not overlap.
    Disjoint,
    /// `rule` never takes effect: `other`, later in the file, overrides it everywhere it applies.
    Shadowed,
}

/// Two rules in conflict, with an object that shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub kind: ConflictKind,
    /// The constraint kind both rules set.
    pub constraint: RuleKind,
    /// The earlier rule (the shadowed one for [`ConflictKind::Shadowed`]).
    pub rule: String,
    /// The later rule.
    pub other: String,
    /// The object both rules apply to, described (`pad R1.2`, `track on GND`).
    pub example: String,
    /// The layer the example is judged on.
    pub layer: LayerId,
}

impl Conflict {
    /// The warning line for this conflict, naming both rules, the example and the fix.
    pub fn warning(&self) -> String {
        let k = self.constraint.as_str();
        match self.kind {
            ConflictKind::Disjoint => format!(
                "warning: rules '{}' and '{}' both set {k} for {} on {} and their limits do not overlap; '{}' wins there: narrow one condition or align the limits",
                self.rule,
                self.other,
                self.example,
                self.layer.name(),
                self.other
            ),
            ConflictKind::Shadowed => format!(
                "warning: rule '{}' never takes effect: '{}', later in the file, overrides its {k} everywhere it applies (e.g. {} on {}); remove it or move it after '{}'",
                self.rule,
                self.other,
                self.example,
                self.layer.name(),
                self.other
            ),
        }
    }
}

/// One object a rule is judged on.
struct Candidate<'a> {
    item: ItemRef,
    net: NetId,
    prims: &'a [Prim],
    layers: LayerSet,
}

fn candidates<'a>(b: &Board, ix: &'a ItemIndex) -> Vec<Candidate<'a>> {
    let mut v: Vec<Candidate> = ix
        .copper()
        .items
        .iter()
        .filter(|c| !c.hole_only)
        .map(|c| Candidate { item: c.item, net: c.net, prims: &c.prims, layers: c.layers })
        .collect();
    v.extend(
        b.footprints
            .iter()
            .enumerate()
            .map(|(i, f)| Candidate { item: ItemRef::Footprint(i as u32), net: NetId::NONE, prims: &[], layers: LayerSet::single(f.layer) }),
    );
    v
}

/// Whether the evaluator decides `e` exactly for one object (see the module doc).
pub fn decidable(e: &Expr) -> bool {
    match e {
        Expr::Prop(t, _) => *t == 'A',
        Expr::Call(t, name, args) => *t == 'A' && name != "existsOnLayer" && EVALUATED_FUNCTIONS.contains(&name.as_str()) && args.iter().all(decidable),
        Expr::Not(x) => decidable(x),
        Expr::Bin(l, _, r) => decidable(l) && decidable(r),
        _ => true,
    }
}

/// Whether the limits of `a` and `b` leave no value that meets both.
fn disjoint(a: &MinOptMax, b: &MinOptMax) -> bool {
    let below = |lo: Option<i64>, hi: Option<i64>| matches!((lo, hi), (Some(l), Some(h)) if l > h);
    below(a.min, b.max) || below(b.min, a.max)
}

fn sets_limit(v: &MinOptMax) -> bool {
    v.min.is_some() || v.max.is_some()
}

/// A short description of an object for a message.
pub fn describe(b: &Board, item: ItemRef) -> String {
    let net = |n: NetId| if n.is_none() { "no net".to_owned() } else { b.net_name(n).to_owned() };
    match item {
        ItemRef::Track(i) => b.tracks.nth(i as usize).map_or_else(String::new, |t| format!("track on {}", net(t.net))),
        ItemRef::Via(i) => b.vias.nth(i as usize).map_or_else(String::new, |v| format!("via on {}", net(v.net))),
        ItemRef::Pad { fp, pad } => b
            .footprints
            .nth(fp as usize)
            .and_then(|f| f.pads.get(pad as usize).map(|p| format!("pad {}.{}", f.reference, p.number)))
            .unwrap_or_default(),
        ItemRef::ZoneFill { zone, .. } => b.zones.nth(zone as usize).map_or_else(String::new, |z| format!("zone on {}", net(z.net))),
        ItemRef::Footprint(i) | ItemRef::FpGraphic { fp: i, .. } | ItemRef::FpBarcode { fp: i, .. } => {
            b.footprints.nth(i as usize).map_or_else(String::new, |f| format!("footprint {}", f.reference))
        }
        ItemRef::Graphic(_) | ItemRef::Text(_) | ItemRef::Barcode(_) => "copper graphic".to_owned(),
    }
}

/// The conflicts among the enabled rules of `rules` on board `b` (with index `ix`), in rule order.
/// Each pair of rules is reported once, with the first object that shows the conflict.
pub fn conflicts(rules: &RuleSet, b: &Board, ix: &ItemIndex) -> Vec<Conflict> {
    let rules: &[Rule] = rules;
    // The judged rules: enabled, setting a value, with a condition decided exactly.
    let judged: Vec<usize> = (0..rules.len())
        .filter(|&i| {
            let r = &rules[i];
            r.enabled && r.values.0.iter().any(|(_, v)| sets_limit(v) || v.opt.is_some()) && r.condition.as_ref().is_none_or(decidable)
        })
        .collect();
    // Only rules with another judged rule of the same kind can conflict.
    let judged: Vec<usize> = judged.iter().copied().filter(|&i| judged.iter().any(|&j| j != i && rules[j].kind == rules[i].kind)).collect();
    if judged.is_empty() {
        return Vec::new();
    }
    let cands = candidates(b, ix);
    // Which objects each judged rule's condition matches.
    let hits: Vec<Vec<bool>> = judged
        .par_iter()
        .map(|&i| match &rules[i].condition {
            None => vec![true; cands.len()],
            Some(e) => cands
                .iter()
                .map(|c| {
                    let a = Subject { item: c.item, net: c.net, prims: c.prims };
                    Ctx { b, a, bb: None, layer: None, maybe: None, cache: None }.matches(e)
                })
                .collect(),
        })
        .collect();
    let copper: Vec<LayerId> = b.copper_layers().iter().collect();
    let layers_of = |c: &Candidate| -> Vec<LayerId> { copper.iter().copied().filter(|l| c.layers.contains(*l)).collect() };

    let mut out = Vec::new();
    for (x, &i) in judged.iter().enumerate() {
        for (y, &j) in judged.iter().enumerate().skip(x + 1) {
            let (lo, hi) = (&rules[i], &rules[j]);
            if lo.kind != hi.kind {
                continue;
            }
            let kind = &lo.kind;
            // Shadowed: wherever `lo` sets something, `hi` matches and replaces it.
            let mut applies = None;
            let mut shadowed = true;
            let mut clash = None;
            for (k, c) in cands.iter().enumerate() {
                if !hits[x][k] {
                    continue;
                }
                for l in layers_of(c) {
                    let Some(vl) = lo.value_on(kind, Some(l), b) else { continue };
                    if !sets_limit(&vl) && vl.opt.is_none() {
                        continue;
                    }
                    applies.get_or_insert((k, l));
                    let vh = if hits[y][k] { hi.value_on(kind, Some(l), b) } else { None };
                    let covered = vh.as_ref().is_some_and(|vh| (!sets_limit(&vl) || sets_limit(vh)) && (vl.opt.is_none() || vh.opt.is_some()));
                    if !covered {
                        shadowed = false;
                    }
                    if clash.is_none()
                        && let Some(vh) = &vh
                        && disjoint(&vl, vh)
                    {
                        clash = Some((k, l));
                    }
                    if !shadowed && clash.is_some() {
                        break;
                    }
                }
                if !shadowed && clash.is_some() {
                    break;
                }
            }
            let found = match (applies, shadowed, clash) {
                (Some(at), true, _) => Some((ConflictKind::Shadowed, at)),
                (_, _, Some(at)) => Some((ConflictKind::Disjoint, at)),
                _ => None,
            };
            if let Some((ck, (k, l))) = found {
                out.push(Conflict {
                    kind: ck,
                    constraint: kind.clone(),
                    rule: lo.name.clone(),
                    other: hi.name.clone(),
                    example: describe(b, cands[k].item),
                    layer: l,
                });
            }
        }
    }
    out
}
