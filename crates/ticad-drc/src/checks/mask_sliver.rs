//! Solder mask slivers away from pads (T3.037, REQ_RUL_198, ARCH_DRC_009, ARCH_DRC_003).
//!
//! `mask_sliver` finds the strips of solder mask narrower than the `mask_sliver` rule (`min`, a
//! length) left between the mask openings of one mask layer: those of pads and vias (as the
//! resolver expands them) and the zones, graphics and tracks drawn on the mask layer. The
//! openings are merged per layer, and a closing by half the limit fills every strip of mask
//! narrower than the limit; what it fills is a sliver. A sliver between pad openings only is the
//! mask web between pads, which `mask_web` checks, so it is not reported again here.
//!
//! The work is split into clusters, not clipped tiles: openings closer than the limit to each
//! other are in one cluster, merged and closed as a whole, and every sliver lies inside one
//! cluster. So no sliver is cut at a tile border or reported twice, and the clusters run in
//! parallel. With no `mask_sliver` rule nothing is checked, so a manufacturability profile sets
//! the limit.

use ticad_geom::index::graphic_prims;
use ticad_geom::par::{par_items, Cancelled};
use ticad_geom::poly::{self, Join, Polys, Rule};
use ticad_geom::prim::{gap, P};
use ticad_geom::{ItemRef, Prim};
use ticad_model::annot::vars::resolved_graphic;
use ticad_model::{Board, LayerId, Nm, Rect};
use ticad_rules::scope::Subject;
use ticad_rules::{Resolver, RuleKind, Severity, Side};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::checks::copper_shape::{append_prim_polys, is_significant_feature, island_anchor};
use crate::checks::mask::polys_to_prims;
use crate::{Violation, DRC_EPSILON};

/// The rule kind of the mask sliver limit.
pub const MASK_SLIVER: &str = "mask_sliver";
/// Closing tolerance (1 um), as for copper slivers.
const MORPH_TOL_NM: f64 = 1_000.0;
/// How close an opening is to touch a sliver (10 um: the closing's tessellation).
const TOUCH_NM: f64 = 10_000.0;

/// Flags slivers of solder mask between openings that are not all pads.
pub struct MaskSliverCheck;

impl Check for MaskSliverCheck {
    fn id(&self) -> &'static str {
        "mask_sliver"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        mask_slivers(ctx, scope)
    }
}

/// Registers the mask sliver check.
pub fn register(reg: &mut Registry) {
    reg.register(MaskSliverCheck);
}

/// One mask opening: its shapes, its item (or uuid) and whether it is a pad's.
struct Opening {
    prims: Vec<Prim>,
    item: Option<ItemRef>,
    uuid: String,
    pad: bool,
    bbox: Rect,
}

fn prims_box(prims: &[Prim]) -> Option<Rect> {
    prims.iter().map(Prim::bbox).reduce(|a, b| a.union(&b))
}

fn openings(b: &Board, res: &Resolver, side: Side, mask: LayerId) -> Vec<Opening> {
    let mut out = Vec::new();
    let mut push = |prims: Vec<Prim>, item: Option<ItemRef>, uuid: String, pad: bool| {
        if let Some(bbox) = prims_box(&prims) {
            out.push(Opening { prims, item, uuid, pad, bbox });
        }
    };
    for (fi, f) in b.footprints.iter().enumerate() {
        for pi in 0..f.pads.len() {
            let item = ItemRef::Pad { fp: fi as u32, pad: pi as u32 };
            push(polys_to_prims(&res.mask_opening(b, item, side)), Some(item), String::new(), true);
        }
        for (gi, g) in f.board_graphics() {
            if g.layer == mask {
                push(graphic_prims(&resolved_graphic(b, Some(f), g)), Some(ItemRef::FpGraphic { fp: fi as u32, idx: gi as u32 }), String::new(), false);
            }
        }
    }
    for vi in 0..b.vias.len() {
        let item = ItemRef::Via(vi as u32);
        push(polys_to_prims(&res.mask_opening(b, item, side)), Some(item), String::new(), false);
    }
    for (gi, g) in b.graphics.iter().enumerate() {
        if g.layer == mask {
            push(graphic_prims(&resolved_graphic(b, None, g)), Some(ItemRef::Graphic(gi as u32)), String::new(), false);
        }
    }
    for z in b.zones.iter() {
        if z.layers.contains(mask) && z.keepout.is_none() {
            let prims = z.outline.iter().filter(|r| r.len() >= 3).take(1).map(|r| Prim::Poly { pts: r.iter().map(|p| P::from(*p)).collect() }).collect();
            push(prims, None, z.uuid.clone(), false);
        }
    }
    for (ti, t) in b.tracks.iter().enumerate() {
        if t.layer == mask {
            push(ticad_geom::index::track_prims(t), Some(ItemRef::Track(ti as u32)), String::new(), false);
        }
    }
    out
}

/// Openings within `reach` of each other, grouped: a sort-and-sweep over the x extent with a
/// union-find, so the groups do not depend on the order of the board's items.
fn clusters(ops: &[Opening], reach: Nm) -> Vec<Vec<usize>> {
    let mut parent: Vec<usize> = (0..ops.len()).collect();
    fn find(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    let mut order: Vec<usize> = (0..ops.len()).collect();
    order.sort_by_key(|&i| (ops[i].bbox.min.x, ops[i].bbox.min.y, i));
    for (k, &i) in order.iter().enumerate() {
        let grown = ops[i].bbox.inflate(reach);
        for &j in &order[k + 1..] {
            if ops[j].bbox.min.x > grown.max.x {
                break;
            }
            if grown.intersects(&ops[j].bbox) {
                let (a, c) = (find(&mut parent, i), find(&mut parent, j));
                if a != c {
                    parent[a.max(c)] = a.min(c);
                }
            }
        }
    }
    let mut groups: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for i in 0..ops.len() {
        let r = find(&mut parent, i);
        groups.entry(r).or_default().push(i);
    }
    groups.into_values().collect()
}

fn mask_slivers(ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
    let b = ctx.board;
    if !b.custom_rules.contains(MASK_SLIVER) {
        return Ok(Vec::new());
    }
    let res = Resolver::new(b);
    let kind = RuleKind::Other(MASK_SLIVER.into());
    if !res.has_enabled_rule(&kind) {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for (side, mask) in [(Side::Top, LayerId::F_MASK), (Side::Bottom, LayerId::B_MASK)] {
        // The limit on this mask layer: the board-wide rule, looked up with no particular item.
        let probe = [Prim::Cap { a: P::new(0.0, 0.0), b: P::new(0.0, 0.0), r: 0.0 }];
        let s = Subject { item: ItemRef::Track(u32::MAX), net: ticad_model::NetId::NONE, prims: &probe };
        let (Some(min), _, Some(rule), sev) = res.item_limits_rule(b, &kind, s, Some(mask)) else { continue };
        if min <= 0 || sev == Severity::Ignore {
            continue;
        }
        let ops = openings(b, &res, side, mask);
        let groups: Vec<Vec<usize>> = clusters(&ops, min).into_iter().filter(|g| g.len() > 1 || !convex(&ops[g[0]])).collect();
        let half = (min as f64 - DRC_EPSILON) / 2.0;
        let found = par_items(&groups, ctx.task, |_, g, _| {
            let close = |only_pads: bool| {
                let mut raw = Polys::new();
                for &i in g.iter().filter(|&&i| !only_pads || ops[i].pad) {
                    for p in &ops[i].prims {
                        append_prim_polys(p, &mut raw);
                    }
                }
                let merged = poly::union_all(raw);
                let grown = poly::offset(merged.clone(), half, Join::Miter);
                let closed = poly::offset(grown, -half - MORPH_TOL_NM, Join::Miter);
                poly::difference(closed, merged, Rule::NonZero)
            };
            // The mask the closing fills, less the webs between pads only (`mask_web`'s).
            let mut filled = close(false);
            if g.iter().filter(|&&i| ops[i].pad).count() > 1 {
                filled = poly::difference(filled, close(true), Rule::NonZero);
            }
            let mut v = Vec::new();
            for island in poly::islands(&filled) {
                if !is_significant_feature(&island) {
                    continue;
                }
                let at = island_anchor(&island);
                if scope.is_some_and(|r| !r.contains(at)) {
                    continue;
                }
                // The openings the sliver lies between: those that touch it.
                let shape = Prim::Poly { pts: island.0.clone() };
                let mut near: Vec<usize> = g.iter().copied().filter(|&i| ops[i].prims.iter().any(|p| gap(p, &shape) <= TOUCH_NM)).collect();
                near.sort_unstable();
                if near.is_empty() || near.iter().all(|&i| ops[i].pad) {
                    continue;
                }
                v.push((at, near));
            }
            v
        })?;
        for (at, near) in found.into_iter().flatten() {
            let what: Vec<&str> = near.iter().map(|&i| match ops[i].item {
                Some(ItemRef::Pad { .. }) => "pad",
                Some(ItemRef::Via(_)) => "via",
                Some(ItemRef::Track(_)) => "track",
                _ if ops[i].item.is_none() => "zone",
                _ => "graphic",
            }).collect();
            let text = format!("solder mask sliver narrower than {} mm between {} openings; rule '{rule}'", fmt_mm(min), what.join(", "));
            let mut v = Violation::new(b, "mask_sliver", text, near.iter().filter_map(|&i| ops[i].item).collect(), at, Some(mask), Some(min), None).with_severity(sev);
            v.item_uuids.extend(near.iter().filter(|&&i| ops[i].item.is_none()).map(|&i| ops[i].uuid.clone()));
            out.push(v);
        }
    }
    out.sort_by(|a, c| (a.layer.map(|l| l.0), a.pos.x, a.pos.y).cmp(&(c.layer.map(|l| l.0), c.pos.x, c.pos.y)));
    Ok(out)
}

/// A lone opening that cannot hold a sliver of mask: one round or convex shape.
fn convex(o: &Opening) -> bool {
    o.prims.len() == 1 && matches!(o.prims[0], Prim::Cap { .. })
}

fn fmt_mm(n: Nm) -> String {
    let t = format!("{:.3}", n as f64 / 1e6);
    t.trim_end_matches('0').trim_end_matches('.').to_owned()
}

