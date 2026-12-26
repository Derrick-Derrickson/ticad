//! Copper clearance, shorts, hole-to-copper clearance, and crossing tracks (REQ_RUL_040, REQ_RUL_041).

use ticad_geom::par::{one_task, par_items, tile_list, Cancelled, NoCtx, TaskCtx};
use ticad_geom::prim::gap;
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::*;

use crate::broadphase_stage;
use crate::variant_filter::items_of_alternates;
use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{
    anchor, fan_vecs, item_uuid, rules, sort_violations_in, DrcOptions, Resolver,
    Violation, DRC_EPSILON, DRC_TILE,
};

/// Copper clearance (CPU tiled or GPU broad phase), shorts, crossing tracks, and hole clearance.
pub struct CopperClearanceCheck;

impl Check for CopperClearanceCheck {
    fn id(&self) -> &'static str {
        "copper_clearance"
    }

    fn unit(&self) -> Unit {
        Unit::Tile
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        let opts = DrcOptions { region: scope, ..ctx.options.clone() };
        let mut out = match (ctx.dispatch, ctx.gpu) {
            (Some(d), _) => broadphase_stage::copper_clearance_dispatch(ctx.board, ctx.index, d, &opts, ctx.task)?,
            (None, Some(bp)) => copper_clearance_gpu(ctx.board, ctx.index, bp, &opts),
            (None, None) => copper_clearance_in(ctx.board, ctx.index, &opts, DRC_TILE, ctx.task)?,
        };
        // KiCad reports an item pair once, not once per shared layer. The entry kept is the first in
        // the stable key order, so it does not depend on the order the tasks finished in.
        sort_violations_in(ctx.board, &mut out, ctx.task)?;
        one_task(ctx.task, move || {
            let mut seen = std::collections::HashSet::new();
            out.retain(|v| {
                let mut k = v.items.clone();
                k.sort();
                seen.insert((v.kind, k))
            });
            out
        })
    }
}

/// Registers the copper clearance check.
pub fn register(reg: &mut Registry) {
    reg.register(CopperClearanceCheck);
}

pub(crate) fn subj(it: &ticad_geom::CopperItem) -> rules::Subject<'_> {
    ticad_rules::resolver::copper_subject(it)
}

/// The subjects a run can touch, primed into `res` before any fan-out. A whole-board run primes
/// every item, fills included. A region run primes the non-fill items whose box reaches the region
/// inflated by `max_clear` (the items it processes and their candidates); fills are left to the
/// lookup, which then computes the same membership on demand. Only speed depends on this choice.
pub(crate) fn prime(res: &mut Resolver, b: &Board, idx: &CopperIndex, opt: &DrcOptions, max_clear: Nm) {
    let subs: Vec<rules::Subject<'_>> = idx
        .items
        .iter()
        .filter(|it| match opt.region {
            None => true,
            Some(r) => it.fill.is_none() && r.inflate(max_clear).intersects(&it.bbox),
        })
        .map(subj)
        .collect();
    res.prime_areas(b, &subs);
}

/// KiCad's short-vs-clearance classification for an overlapping pair, which depends on the
/// DRC code path: pad/zone paths need real nets on both sides; track/graphic paths order the
/// pair by UUID and call it a short when the higher-UUID item is a connected item.
fn is_short(b: &Board, it: &ticad_geom::CopperItem, jt: &ticad_geom::CopperItem) -> bool {
    let graphic = |i: ItemRef| {
        matches!(
            i,
            ItemRef::Graphic(_)
                | ItemRef::FpGraphic { .. }
                | ItemRef::Text(_)
                | ItemRef::Barcode(_)
                | ItemRef::FpBarcode { .. }
        )
    };
    let track = |i: ItemRef| matches!(i, ItemRef::Track(_) | ItemRef::Via(_));
    let zone = |i: ItemRef| matches!(i, ItemRef::ZoneFill { .. });
    let (a, c) = (it.item, jt.item);
    // testItemAgainstZone only ever reports DRCE_CLEARANCE.
    if zone(a) || zone(c) {
        return false;
    }
    if !graphic(a) && !graphic(c) && !track(a) && !track(c) {
        return !it.net.is_none() && !jt.net.is_none();
    }
    let (ua, uc) = (item_uuid(b, a).unwrap_or_default(), item_uuid(b, c).unwrap_or_default());
    let other = if ua > uc { a } else { c };
    connectable(other)
}

/// Items KiCad treats as connected (BOARD_CONNECTED_ITEM with a real shape).
fn connectable(i: ItemRef) -> bool {
    matches!(
        i,
        ItemRef::Track(_) | ItemRef::Via(_) | ItemRef::Pad { .. } | ItemRef::ZoneFill { .. }
    )
}

/// Returns true when both items are straight-segment tracks of different nets whose centrelines intersect.
fn tracks_cross(it: &ticad_geom::CopperItem, jt: &ticad_geom::CopperItem) -> bool {
    if !matches!(it.item, ItemRef::Track(_)) || !matches!(jt.item, ItemRef::Track(_)) {
        return false;
    }
    if it.net == jt.net {
        return false;
    }
    for p in &it.prims {
        let Prim::Cap { a, b, .. } = p else { continue };
        let cp = Prim::Cap { a: *a, b: *b, r: 0.0 };
        for q in &jt.prims {
            let Prim::Cap { a: qa, b: qb, .. } = q else { continue };
            let cq = Prim::Cap { a: *qa, b: *qb, r: 0.0 };
            if gap(&cp, &cq) <= 0.0 {
                return true;
            }
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn clearance_rule_name(
    b: &Board,
    res: &Resolver,
    it: &ticad_geom::CopperItem,
    jt: &ticad_geom::CopperItem,
    l: LayerId,
    hole: bool,
    short: bool,
    level: Option<ticad_rules::precedence::Level>,
    custom_rule: Option<&str>,
) -> String {
    if short {
        let n1 = b.net_name(it.net);
        let n2 = b.net_name(jt.net);
        if !n1.is_empty() && !n2.is_empty() {
            return format!("shorting items ({n1}, {n2})");
        }
        return "shorting items".to_owned();
    }
    if let Some(name) = custom_rule {
        return name.to_owned();
    }
    if hole {
        return "hole clearance".to_owned();
    }
    if let Some(lt) = res.explain_clearance(b, it, jt).layers.into_iter().find(|x| x.layer == l) {
        return lt.source;
    }
    level.map_or_else(|| "clearance".to_owned(), |lvl| lvl.name().to_owned())
}

fn is_capsule_item(it: &ticad_geom::CopperItem) -> bool {
    it.fill.is_none()
        && !it.hole_only
        && !it.prims.is_empty()
        && it.prims.iter().all(|p| matches!(p, Prim::Cap { .. }))
}

fn is_pad_connectable(b: &Board, item: &ticad_geom::CopperItem, net: ticad_model::NetId) -> bool {
    if item.hole_only {
        if let ItemRef::Pad { fp, pad } = item.item {
            return ticad_geom::net_tie::pad_connectable_from(b, fp as usize, pad as usize, net);
        }
        return false;
    }
    ticad_geom::net_tie::copper_item_connectable_from(b, item, net)
}

pub(crate) fn pair_excluded(b: &Board, it: &ticad_geom::CopperItem, jt: &ticad_geom::CopperItem) -> bool {
    if (jt.net == it.net && !it.net.is_none()) || it.has_net(jt.net) || jt.has_net(it.net) {
        return true;
    }
    if it.hole_only && jt.hole_only {
        return true;
    }
    if (!it.hole_only
        && matches!(it.item, ItemRef::Track(_) | ItemRef::Via(_))
        && is_pad_connectable(b, jt, it.net))
        || (!jt.hole_only
            && matches!(jt.item, ItemRef::Track(_) | ItemRef::Via(_))
            && is_pad_connectable(b, it, jt.net))
    {
        return true;
    }
    // KiCad SameLogicalPadAs: pads with the same number in one footprint must share a net;
    // no-net or both "unconnected-(" nets are fine. Also exempt pads in the same net-tie group.
    if let (ItemRef::Pad { fp: f1, pad: p1 }, ItemRef::Pad { fp: f2, pad: p2 }) = (it.item, jt.item) {
        let fp = &b.footprints[f1 as usize];
        if f1 == f2 {
            let n1_num = &fp.pads[p1 as usize].number;
            let n2_num = &fp.pads[p2 as usize].number;
            if fp.net_tie_groups.iter().any(|g| g.contains(n1_num) && g.contains(n2_num)) {
                return true;
            }
            if n1_num == n2_num && !n1_num.is_empty() {
                let (n1, n2) = (b.net_name(it.net), b.net_name(jt.net));
                if it.net.is_none()
                    || jt.net.is_none()
                    || it.net == jt.net
                    || (n1.starts_with("unconnected-(") && n2.starts_with("unconnected-("))
                {
                    return true;
                }
            }
        }
    }
    // Two copper graphics of the same (or no) net are never tested (itemNet == otherNet).
    let gfx = |i: ItemRef| {
        matches!(
            i,
            ItemRef::Graphic(_)
                | ItemRef::FpGraphic { .. }
                | ItemRef::Text(_)
                | ItemRef::Barcode(_)
                | ItemRef::FpBarcode { .. }
        )
    };
    if gfx(it.item) && gfx(jt.item) && it.net == jt.net {
        return true;
    }
    // KiCad: graphics of one footprint are compound shapes; never checked against each other.
    if let (ItemRef::FpGraphic { fp: f1, .. }, ItemRef::FpGraphic { fp: f2, .. }) =
        (it.item, jt.item)
        && f1 == f2
    {
        return true;
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn emit_pair_violation(
    b: &Board,
    res: &Resolver,
    it: &ticad_geom::CopperItem,
    jt: &ticad_geom::CopperItem,
    l: LayerId,
    hole: bool,
    req: Nm,
    level: Option<ticad_rules::precedence::Level>,
    custom_rule: Option<&str>,
    sev: rules::Severity,
    g: f64,
    out: &mut Vec<Violation>,
) {
    let crossing = !hole && tracks_cross(it, jt);
    if !crossing && g >= req as f64 - DRC_EPSILON {
        return;
    }
    let short = !hole && !crossing && g <= 0.0 && is_short(b, it, jt);
    let kind = if hole {
        "hole_clearance"
    } else if crossing {
        "tracks_crossing"
    } else if short {
        "shorting_items"
    } else {
        "clearance"
    };
    // Alternates do not conflict, but their copper still shorts (REQ_BRD_200).
    if matches!(kind, "clearance" | "hole_clearance") && items_of_alternates(b, it.item, jt.item) {
        return;
    }
    let rule = if crossing {
        "tracks crossing".to_owned()
    } else {
        clearance_rule_name(b, res, it, jt, l, hole, short, level, custom_rule)
    };
    let (req_val, act_val) = if crossing {
        (None, None)
    } else {
        (Some(req), Some(g.max(0.0) as Nm))
    };
    out.push(
        Violation::new(
            b,
            kind,
            rule,
            vec![it.item, jt.item],
            anchor(if it.fill.is_none() { &it.prims } else { &jt.prims }),
            Some(l),
            req_val,
            act_val,
        )
        .with_severity(sev),
    );
}

fn layer_rule<'a>(
    b: &Board,
    res: &'a Resolver,
    it: &ticad_geom::CopperItem,
    jt: &ticad_geom::CopperItem,
    l: LayerId,
    hole: bool,
) -> (Nm, Option<ticad_rules::precedence::Level>, Option<&'a str>, rules::Severity) {
    if hole {
        let (v, cr) = res.hole_clearance_rule(b, subj(it), it.hole_only, subj(jt), jt.hole_only, Some(l));
        let sev = cr.map_or(rules::Severity::Error, |(_, s)| s);
        (v, None, cr.map(|(n, _)| n), sev)
    } else {
        let (v, lvl, cr) = res.clearance_rule(b, subj(it), subj(jt), Some(l));
        let sev = cr.map_or(rules::Severity::Error, |(_, s)| s);
        (v, Some(lvl), cr.map(|(n, _)| n), sev)
    }
}

/// Returns `true` if `it` is active on `l` according to [`ticad_conn::copper_on`].
fn item_active_on(
    b: &Board,
    it: &ticad_geom::CopperItem,
    l: LayerId,
    conn: Option<&ticad_conn::Connectivity>,
) -> bool {
    let has_remove = match it.item {
        ItemRef::Via(vi) => b.vias.nth(vi as usize).is_some_and(|v| v.unused.remove),
        ItemRef::Pad { fp, pad } => b
            .footprints
            .nth(fp as usize)
            .and_then(|f| f.pads.get(pad as usize))
            .is_some_and(|p| p.kind == PadKind::ThruHole && p.unused.remove),
        _ => false,
    };
    if has_remove {
        let has_copper = ticad_conn::copper_on(b, it.item, l, conn);
        return if it.hole_only { !has_copper } else { has_copper };
    }
    true
}

/// Exact check of one item pair on shared layers (CPU, f64, full rule resolution).
pub(crate) fn check_pair(
    b: &Board,
    idx: &CopperIndex,
    res: &Resolver,
    conn: Option<&ticad_conn::Connectivity>,
    i: u32,
    j: u32,
    out: &mut Vec<Violation>,
) {
    let (it, jt) = (&idx.items[i as usize], &idx.items[j as usize]);
    if pair_excluded(b, it, jt) {
        return;
    }
    let hole = it.hole_only || jt.hole_only;
    for l in it.layers.intersect(jt.layers).iter() {
        if !item_active_on(b, it, l, conn) || !item_active_on(b, jt, l, conn) {
            continue;
        }
        let (req, level, custom_rule, sev) = layer_rule(b, res, it, jt, l, hole);
        if sev == rules::Severity::Ignore || !it.bbox.inflate(req).intersects(&jt.bbox) {
            continue;
        }
        let g = idx.gap_items(i, j, l, req as f64);
        emit_pair_violation(b, res, it, jt, l, hole, req, level, custom_rule, sev, g, out);
    }
}

/// Copper clearance with the pair search on the GPU of `bp`.
///
/// The candidates are those of the broad-phase stage ([`CopperPairs`](broadphase_stage::CopperPairs))
/// and every one is confirmed by the same exact check as on the CPU. Panics when the GPU pass
/// fails; a caller with a CPU fallback runs the stage through a `Dispatch` instead.
pub fn copper_clearance_gpu(
    b: &Board,
    idx: &CopperIndex,
    bp: &ticad_gpu::CapsuleBroadphase,
    opt: &DrcOptions,
) -> Vec<Violation> {
    let stage = broadphase_stage::CopperPairs::new(b, idx, opt, &NoCtx).expect("no cancellation");
    let pairs = stage.gpu_pairs(bp).unwrap_or_else(|e| panic!("{e}"));
    stage.confirm(pairs).expect("no cancellation")
}

/// Hybrid: capsule-vs-capsule candidates from the GPU, everything involving polygons, arcs,
/// fills or holes on the CPU (fills stay in their slab index, which the CPU handles well).
pub fn copper_clearance_gpu_caps(
    b: &Board,
    idx: &CopperIndex,
    bp: &ticad_gpu::CapsuleBroadphase,
    opt: &DrcOptions,
) -> Vec<Violation> {
    let mut res = Resolver::new_for_mode(b, opt.mode == crate::DrcMode::Online);
    let max_clear = res.max_clearance(b);
    prime(&mut res, b, idx, opt, max_clear);
    let bb = b
        .bbox()
        .union(&idx.items.iter().fold(Rect::EMPTY, |r, it| r.union(&it.bbox)));
    let (ox, oy) = (bb.min.x as f64, bb.min.y as f64);
    let mut caps = Vec::new();
    let mut owner = Vec::new();
    for (i, it) in idx.items.iter().enumerate() {
        if !is_capsule_item(it) || opt.region.is_some_and(|r| !r.intersects(&it.bbox)) {
            continue;
        }
        let lm = it.layers.0;
        for p in &it.prims {
            if let Prim::Cap { a, b: e, r } = p {
                caps.push(ticad_gpu::GpuCap {
                    a: [((a.x - ox) / 1e6) as f32, ((a.y - oy) / 1e6) as f32],
                    b: [((e.x - ox) / 1e6) as f32, ((e.y - oy) / 1e6) as f32],
                    r: (*r / 1e6) as f32,
                    net: it.net.0,
                    layers_lo: lm as u32,
                    layers_hi: (lm >> 32) as u32,
                    reach: (max_clear as f64 / 1e6) as f32,
                    mask_a: 0,
                    mask_b: 0,
                    _pad: 0,
                });
                owner.push(i as u32);
            }
        }
    }
    let pairs = bp.pairs(&caps, (max_clear as f64 / 1e6) as f32 + 0.002);
    let mut ip: Vec<(u32, u32)> = pairs
        .into_iter()
        .map(|(a, c)| (owner[a as usize], owner[c as usize]))
        .filter(|(a, c)| a != c)
        .map(|(a, c)| (a.min(c), a.max(c)))
        .collect();
    ip.sort_unstable();
    ip.dedup();
    let conn = ticad_conn::any_unused_pad_removal(b).then(|| ticad_conn::compute(b, idx));
    let mut out: Vec<Violation> = fan_vecs(&ip, |&(i, j)| {
        let mut v = Vec::new();
        check_pair(b, idx, &res, conn.as_ref(), i, j, &mut v);
        v
    });
    out.extend(cpu_pairs(b, idx, &res, conn.as_ref(), max_clear, opt, true, DRC_TILE, &NoCtx).expect("no cancellation"));
    out
}

/// Visits every item `j` that item `i` owns a pair with: the items near it on a shared layer and
/// the fills around it. Each pair is visited from one of its two items only, and the order
/// `(i, j)` is the order the pair is checked in.
pub(crate) fn sweep_item(
    idx: &CopperIndex,
    max_clear: Nm,
    opt: &DrcOptions,
    i: u32,
    mut visit: impl FnMut(u32),
) {
    let it = &idx.items[i as usize];
    // In a region check, fills (whose boxes span the board) are reached from the other
    // item: via their nearby edges or because they contain it.
    if opt.region.is_some_and(|r| !r.intersects(&it.bbox) || it.fill.is_some()) {
        return;
    }
    let mut cand = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for l in it.layers.iter() {
        cand.clear();
        idx.query(l, &it.bbox.inflate(max_clear + 1), &mut cand);
        // Fills are indexed by their edges: an item (or fill) lying wholly inside another net's
        // fill has no nearby fill edge, so add the fills containing it explicitly.
        let probe = match &it.fill {
            Some(f) => f.pts.first().copied(),
            None => it.prims.first().map(Prim::anchor),
        };
        if let Some(probe) = probe {
            for f in idx.fills_containing(l, probe) {
                cand.push((f, 0));
            }
        }
        for &(j, _) in &cand {
            // Each pair once, from its lower index. In a region check a pair whose
            // lower item lies outside the region is checked from the higher one.
            let lower_checked = opt.region.is_none_or(|r| {
                let jt = &idx.items[j as usize];
                jt.fill.is_none() && r.intersects(&jt.bbox)
            });
            if j == i || (j < i && lower_checked) || !seen.insert(j) {
                continue;
            }
            visit(j);
        }
    }
}

/// Checks every pair an item owns against the items it is near, for one item `i`.
#[allow(clippy::too_many_arguments)]
fn cpu_item(
    b: &Board,
    idx: &CopperIndex,
    res: &Resolver,
    conn: Option<&ticad_conn::Connectivity>,
    max_clear: Nm,
    opt: &DrcOptions,
    skip_capsule_pairs: bool,
    i: u32,
    v: &mut Vec<Violation>,
) {
    let cap_i = is_capsule_item(&idx.items[i as usize]);
    sweep_item(idx, max_clear, opt, i, |j| {
        if skip_capsule_pairs && cap_i && is_capsule_item(&idx.items[j as usize]) {
            return;
        }
        check_pair(b, idx, res, conn, i, j, v);
    });
}

/// Runs `f` once for every item as (check, tile) tasks: each item runs in the fixed-size tile
/// that holds its box corner, tiles run through `par_tiles`, and their outputs are merged in tile
/// order. Items with an empty box run as one more task.
pub(crate) fn per_owner<R: Send>(
    idx: &CopperIndex,
    opt: &DrcOptions,
    tile: Nm,
    ctx: &dyn TaskCtx,
    f: impl Fn(u32, &mut Vec<R>) + Sync,
) -> Result<Vec<R>, Cancelled> {
    let (region, by_tile, loose) = one_task(ctx, || {
        let region = match opt.region {
            None => idx.items.iter().fold(Rect::EMPTY, |r, it| r.union(&it.bbox)),
            Some(r) => idx
                .items
                .iter()
                .filter(|it| it.fill.is_none() && r.intersects(&it.bbox))
                .fold(Rect::EMPTY, |acc, it| acc.union(&it.bbox)),
        };
        let mut by_tile: std::collections::BTreeMap<(Nm, Nm), Vec<u32>> =
            std::collections::BTreeMap::new();
        let mut loose = Vec::new();
        for (i, it) in idx.items.iter().enumerate() {
            if it.bbox.is_empty() {
                loose.push(i as u32);
                continue;
            }
            let p = it.bbox.min;
            by_tile
                .entry((p.x.div_euclid(tile), p.y.div_euclid(tile)))
                .or_default()
                .push(i as u32);
        }
        (region, by_tile, loose)
    })?;
    const TILE_ITEMS: usize = 64;
    let chunks: Vec<&[u32]> = tile_list(region, tile)
        .into_iter()
        .filter_map(|rect| by_tile.get(&(rect.min.x.div_euclid(tile), rect.min.y.div_euclid(tile))))
        .flat_map(|list| list.chunks(TILE_ITEMS))
        .collect();
    let per_tile = par_items(&chunks, ctx, |_, chunk, _| {
        let mut v = Vec::new();
        for &i in *chunk {
            f(i, &mut v);
        }
        v
    })?;
    let per_loose = par_items(&loose, ctx, |_, &i, _| {
        let mut v = Vec::new();
        f(i, &mut v);
        v
    })?;
    one_task(ctx, move || per_tile.into_iter().chain(per_loose).flatten().collect())
}

/// The pairwise CPU checks. Every pair is produced by exactly one item, so the set of violations
/// is the same at any tile size.
#[allow(clippy::too_many_arguments)]
fn cpu_pairs(
    b: &Board,
    idx: &CopperIndex,
    res: &Resolver,
    conn: Option<&ticad_conn::Connectivity>,
    max_clear: Nm,
    opt: &DrcOptions,
    skip_capsule_pairs: bool,
    tile: Nm,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    per_owner(idx, opt, tile, ctx, |i, v| cpu_item(b, idx, res, conn, max_clear, opt, skip_capsule_pairs, i, v))
}

pub fn copper_clearance(b: &Board, idx: &CopperIndex, opt: &DrcOptions) -> Vec<Violation> {
    copper_clearance_with_tile(b, idx, opt, DRC_TILE)
}

/// `copper_clearance` with the tiles of the schedule set to `tile` nm.
pub fn copper_clearance_with_tile(
    b: &Board,
    idx: &CopperIndex,
    opt: &DrcOptions,
    tile: Nm,
) -> Vec<Violation> {
    copper_clearance_in(b, idx, opt, tile, &NoCtx).expect("no cancellation")
}

/// `copper_clearance_with_tile` with its tile tasks run through `ctx` (see [`run_in`](crate::run_in)).
pub fn copper_clearance_in(
    b: &Board,
    idx: &CopperIndex,
    opt: &DrcOptions,
    tile: Nm,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    assert!(tile > 0, "tile size must be positive");
    // The resolver and its priming are one serial stretch (priming uses the pool inside it).
    let (res, max_clear, conn) = one_task(ctx, || {
        let mut res = Resolver::new_for_mode(b, opt.mode == crate::DrcMode::Online);
        let max_clear = res.max_clearance(b);
        prime(&mut res, b, idx, opt, max_clear);
        let conn = ticad_conn::any_unused_pad_removal(b).then(|| ticad_conn::compute(b, idx));
        (res, max_clear, conn)
    })?;
    cpu_pairs(b, idx, &res, conn.as_ref(), max_clear, opt, false, tile, ctx)
}

/// Convenience for callers without geometry (no area conditions): required clearance.
pub fn pair_clearance(b: &Board, a: ItemRef, an: NetId, c: ItemRef, cn: NetId) -> Nm {
    Resolver::new(b).clearance(
        b,
        rules::Subject { item: a, net: an, prims: &[] },
        rules::Subject { item: c, net: cn, prims: &[] },
        None,
    )
}
