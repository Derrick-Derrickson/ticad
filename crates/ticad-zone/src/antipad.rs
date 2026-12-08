//! Via anti-pad overrides and shared via-pair voids on plane layers (T2.490, REQ_RTE_116).

use std::collections::{BTreeSet, HashMap};

use ticad_conn::Connectivity;
use ticad_geom::poly::Polys;
use ticad_geom::prim::P;
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::board::{Board, Via, Zone};
use ticad_model::group::Generated;
use ticad_model::layer::LayerId;
use ticad_model::padstack::LayerShape;
use ticad_model::{PadShape, Point, Rect};
use ticad_rules::{Resolver, Subject};

use crate::{prim_shape, shape_prims, KnockSet};

/// Mark two vias as a pair so they share a single anti-pad void enclosing both on plane layers.
pub fn mark_via_pair(
    b: &mut Board,
    name: &str,
    via_a_uuid: &str,
    via_b_uuid: &str,
) -> Result<String, String> {
    if via_a_uuid == via_b_uuid {
        return Err("via pair requires two distinct vias".into());
    }
    if b.vias.by_uuid(via_a_uuid).is_none() {
        return Err(format!("unknown via '{via_a_uuid}'"));
    }
    if b.vias.by_uuid(via_b_uuid).is_none() {
        return Err(format!("unknown via '{via_b_uuid}'"));
    }
    let uuid = ticad_model::uuids::new_uuid();
    b.generated.push(Generated {
        uuid: uuid.clone(),
        kind: "via_pair".to_owned(),
        name: name.to_owned(),
        params: Vec::new(),
        members: vec![via_a_uuid.to_owned(), via_b_uuid.to_owned()],
    });
    Ok(uuid)
}

/// Map each paired via's positional index in `b.vias` to its partner's positional index.
pub(crate) fn via_pairs(b: &Board) -> HashMap<u32, u32> {
    let mut map = HashMap::new();
    for g in &b.generated {
        if g.kind != "via_pair" || g.members.len() != 2 {
            continue;
        }
        let Some(a_id) = b.vias.by_uuid(&g.members[0]) else { continue };
        let Some(b_id) = b.vias.by_uuid(&g.members[1]) else { continue };
        if a_id == b_id {
            continue;
        }
        let (Some(ai), Some(bi)) = (b.vias.position_of(a_id), b.vias.position_of(b_id)) else {
            continue;
        };
        let (ai, bi) = (ai as u32, bi as u32);
        map.insert(ai, bi);
        map.insert(bi, ai);
    }
    map
}

/// True when `v`'s span crosses `l`.
fn via_crosses_layer(b: &Board, v: &Via, l: LayerId) -> bool {
    if v.layers.0 == l || v.layers.1 == l {
        return true;
    }
    let stack = b.copper_stack();
    let a = stack.iter().position(|&x| x == v.layers.0);
    let c = stack.iter().position(|&x| x == v.layers.1);
    let cur = stack.iter().position(|&x| x == l);
    match (a, c, cur) {
        (Some(i), Some(j), Some(k)) => (i.min(j)..=i.max(j)).contains(&k),
        _ => false,
    }
}

/// Minimum diameter/width of `shape` in nanometres.
fn shape_min_span(shape: &LayerShape) -> f64 {
    match shape.shape {
        PadShape::Circle => shape.size.0 as f64,
        _ => shape.size.0.min(shape.size.1) as f64,
    }
}

/// Compute the void polygons for `shape` centred at `pos` (rotated by `angle` degrees),
/// or return `None` with a warning if `shape` is smaller than `req_diam`.
fn checked_antipad_polys(
    shape: &LayerShape,
    pos: Point,
    angle: f64,
    req_diam: f64,
    item_desc: &str,
    l: LayerId,
    warnings: &mut Vec<String>,
) -> Option<Polys> {
    let ap_min = shape_min_span(shape);
    if ap_min < req_diam {
        warnings.push(format!(
            "{item_desc} anti-pad on {} ({:.3} mm) is smaller than rule clearance ({:.3} mm); ignored",
            l.name(),
            ap_min / 1_000_000.0,
            req_diam / 1_000_000.0,
        ));
        return None;
    }
    let mut out = Polys::new();
    for pr in shape_prims(shape, pos, angle) {
        out.extend(prim_shape(&pr, 0.0));
    }
    Some(out)
}

/// Zone-layer context passed to anti-pad helpers.
pub(crate) struct ZoneLayerCtx<'a> {
    pub b: &'a Board,
    pub idx: &'a CopperIndex,
    pub res: &'a Resolver,
    pub conn: Option<&'a Connectivity>,
    pub zs: Subject<'a>,
    pub z: &'a Zone,
    pub l: LayerId,
}

/// Void polygons for a single via on `l`, honouring any valid anti-pad override.
fn via_void_polys(
    ctx: &ZoneLayerCtx<'_>,
    vi: u32,
    hole_only: bool,
    prims: &[Prim],
    warnings: &mut Vec<String>,
) -> Polys {
    let v = &ctx.b.vias[vi as usize];
    let them = Subject { item: ItemRef::Via(vi), net: v.net, prims };
    let (copper_diam, req_clear) = if hole_only {
        (
            v.drill as f64,
            ctx.res.hole_clearance(ctx.b, ctx.zs, false, them, true, Some(ctx.l)).max(ctx.z.clearance) as f64,
        )
    } else {
        (
            v.size_on(ctx.l) as f64,
            ctx.res.clearance(ctx.b, ctx.zs, them, Some(ctx.l)).max(ctx.z.clearance) as f64,
        )
    };
    let req_diam = copper_diam + 2.0 * req_clear;
    if let Some(shape) = v.padstack.anti_pad_on(ctx.l)
        && let Some(ap) = checked_antipad_polys(
            shape,
            v.pos,
            0.0,
            req_diam,
            &format!("via {}", v.uuid),
            ctx.l,
            warnings,
        )
    {
        return ap;
    }
    let mut out = Polys::new();
    for pr in prims {
        out.extend(prim_shape(pr, req_clear));
    }
    out
}

/// Look up the active `CopperItem` primitives and `hole_only` state for partner via `vj` in `idx`.
fn partner_via_item<'a>(ctx: &ZoneLayerCtx<'a>, vj: u32) -> Option<(&'a [Prim], bool)> {
    let partner = &ctx.b.vias[vj as usize];
    let want_hole_only = partner.unused.remove && !ticad_conn::copper_on(ctx.b, ItemRef::Via(vj), ctx.l, ctx.conn);
    let mut q = Rect::EMPTY;
    q.add_point(partner.pos);
    for j in ctx.idx.query_items(ctx.l, &q.inflate(1)) {
        let it = &ctx.idx.items[j as usize];
        if it.item == ItemRef::Via(vj) && it.hole_only == want_hole_only {
            return Some((&it.prims, it.hole_only));
        }
    }
    None
}

/// Fallback copper primitive for partner via `vj` if not found in `idx`.
fn partner_via_prims(b: &Board, vj: u32, l: LayerId, conn: Option<&Connectivity>) -> (Vec<Prim>, bool) {
    let v = &b.vias[vj as usize];
    let hole_only = v.unused.remove && !ticad_conn::copper_on(b, ItemRef::Via(vj), l, conn);
    let r = if hole_only { v.drill / 2 } else { v.size_on(l) / 2 };
    (vec![Prim::cap(v.pos, v.pos, r)], hole_only)
}

/// 2D convex hull (Andrew's monotone chain) in counter-clockwise order.
fn convex_hull(pts: &[P]) -> Vec<P> {
    let mut sorted = pts.to_vec();
    sorted.sort_by(|a, b| a.x.total_cmp(&b.x).then_with(|| a.y.total_cmp(&b.y)));
    sorted.dedup_by(|a, b| (a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() < 1e-6);
    if sorted.len() <= 2 {
        return sorted;
    }
    let cross = |o: P, a: P, b: P| (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x);
    let mut lower = Vec::with_capacity(sorted.len());
    for &p in &sorted {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper = Vec::with_capacity(sorted.len());
    for &p in sorted.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Combine two voids into a single convex void enclosing both.
fn shared_pair_void(void_a: Polys, void_b: Polys) -> Polys {
    let mut pts = Vec::new();
    for ring in void_a.rings() {
        pts.extend(ring);
    }
    for ring in void_b.rings() {
        pts.extend(ring);
    }
    let hull = convex_hull(&pts);
    if hull.len() < 3 {
        let mut combined = void_a;
        combined.extend(void_b);
        return combined;
    }
    Polys::ring(&hull)
}

/// Add the knockout for a via (including paired-via shared voids and anti-pad overrides).
#[allow(clippy::too_many_arguments)]
pub(crate) fn add_via_knockout(
    ctx: &ZoneLayerCtx<'_>,
    vi: u32,
    hole_only: bool,
    prims: &[Prim],
    pairs: &HashMap<u32, u32>,
    emitted_pairs: &mut BTreeSet<(u32, u32)>,
    knock: &mut KnockSet,
    warnings: &mut Vec<String>,
) {
    if let Some(&vj) = pairs.get(&vi) {
        let partner = &ctx.b.vias[vj as usize];
        if partner.net != ctx.z.net && via_crosses_layer(ctx.b, partner, ctx.l) {
            let key = (vi.min(vj), vi.max(vj));
            if emitted_pairs.insert(key) {
                let void_a = via_void_polys(ctx, vi, hole_only, prims, warnings);
                let void_b = match partner_via_item(ctx, vj) {
                    Some((p_prims, p_hole_only)) => via_void_polys(ctx, vj, p_hole_only, p_prims, warnings),
                    None => {
                        let (p_prims, p_hole_only) = partner_via_prims(ctx.b, vj, ctx.l, ctx.conn);
                        via_void_polys(ctx, vj, p_hole_only, &p_prims, warnings)
                    }
                };
                knock.add(shared_pair_void(void_a, void_b));
            }
            return;
        }
    }
    knock.add(via_void_polys(ctx, vi, hole_only, prims, warnings));
}
