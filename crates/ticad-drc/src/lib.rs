//! Native DRC engine.
//!
//! Checks (KiCad violation type names in brackets):
//! copper clearance [clearance], shorts [shorting_items], board-edge clearance
//! [copper_edge_clearance], track width [track_width], via diameter [via_diameter],
//! annular ring [annular_width], minimum hole [drill_out_of_range], hole-to-hole
//! [hole_to_hole], unconnected [unconnected_items].

pub mod rules;
pub use ticad_rules::Resolver;
pub mod silk;

use ticad_model::annot::vars::resolved_graphic;
use rayon::prelude::*;
use ticad_geom::par::{one_task, par_items, tile_list, Cancelled, NoCtx, TaskCtx};
use ticad_geom::prim::{gap, seg_seg, P};
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::*;

/// KiCad's DRC epsilon (ADVANCED_CFG m_DRCEpsilon = 0.5 µm): violations must exceed this.
pub const DRC_EPSILON: f64 = 500.0;

/// Edge of the square tiles the pairwise checks are scheduled in (nm, 5 mm).
pub const DRC_TILE: Nm = 5_000_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Violation {
    pub kind: &'static str,
    pub items: Vec<ItemRef>,
    pub pos: Point,
    pub layer: Option<LayerId>,
    /// Required value (nm), if applicable.
    pub required: Option<Nm>,
    /// Actual value (nm), if applicable.
    pub actual: Option<Nm>,
}

#[derive(Default, Clone, Debug)]
pub struct DrcOptions {
    pub skip_unconnected: bool,
    /// Restrict copper checks to items intersecting this region.
    pub region: Option<Rect>,
}

/// KiCad's short-vs-clearance classification for an overlapping pair, which depends on the
/// DRC code path: pad/zone paths need real nets on both sides; track/graphic paths order the
/// pair by UUID and call it a short when the higher-UUID item is a connected item.
fn is_short(b: &Board, it: &ticad_geom::CopperItem, jt: &ticad_geom::CopperItem) -> bool {
    let graphic = |i: ItemRef| matches!(i, ItemRef::Graphic(_) | ItemRef::FpGraphic { .. } | ItemRef::Text(_) | ItemRef::Barcode(_) | ItemRef::FpBarcode { .. });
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
    let (ua, uc) = (item_uuid_any(b, a), item_uuid_any(b, c));
    let other = if ua > uc { a } else { c };
    connectable(other)
}

fn item_uuid_any(b: &Board, i: ItemRef) -> String {
    match i {
        ItemRef::Graphic(g) => b.graphics[g as usize].uuid.clone(),
        ItemRef::FpGraphic { fp, idx } => b.footprints[fp as usize].graphics[idx as usize].uuid.clone(),
        ItemRef::Text(t) => b.texts[t as usize].uuid.clone(),
        _ => item_uuid(b, i).unwrap_or_default(),
    }
}

/// Items KiCad treats as connected (BOARD_CONNECTED_ITEM with a real shape).
fn connectable(i: ItemRef) -> bool {
    matches!(i, ItemRef::Track(_) | ItemRef::Via(_) | ItemRef::Pad { .. } | ItemRef::ZoneFill { .. })
}

fn subj(it: &ticad_geom::CopperItem) -> rules::Subject<'_> {
    ticad_rules::resolver::copper_subject(it)
}

/// Maps `f` over `items` as one task per item through `par_items` (results in item order). The
/// fan-out of every kernel in this crate goes through these three helpers, never the pool.
pub(crate) fn fan<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    par_items(items, &NoCtx, |_, t, _| f(t)).expect("no cancellation")
}

/// `fan` for tasks that yield at most one result each, flattened in item order.
pub(crate) fn fan_some<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> Option<R> + Sync) -> Vec<R> {
    fan(items, f).into_iter().flatten().collect()
}

/// `fan` for tasks that yield a list each, concatenated in item order.
pub(crate) fn fan_vecs<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> Vec<R> + Sync) -> Vec<R> {
    fan(items, f).into_iter().flatten().collect()
}

/// Maps `f` over contiguous index ranges of `0..len` (size `chunk`) through `ctx`, flattening in order.
#[track_caller]
pub(crate) fn par_chunks<R: Send>(len: usize, chunk: usize, ctx: &dyn TaskCtx, f: impl Fn(std::ops::Range<usize>) -> Vec<R> + Sync) -> Result<Vec<R>, Cancelled> {
    if len == 0 {
        return Ok(Vec::new());
    }
    let ranges: Vec<std::ops::Range<usize>> = (0..len).step_by(chunk).map(|s| s..(s + chunk).min(len)).collect();
    let parts = par_items(&ranges, ctx, |_, r, _| f(r.clone()))?;
    Ok(parts.into_iter().flatten().collect())
}

/// The subjects a run can touch, primed into `res` before any fan-out. A whole-board run primes
/// every item, fills included. A region run primes the non-fill items whose box reaches the region
/// inflated by `max_clear` (the items it processes and their candidates); fills are left to the
/// lookup, which then computes the same membership on demand. Only speed depends on this choice.
fn prime(res: &mut Resolver, b: &Board, idx: &CopperIndex, opt: &DrcOptions, max_clear: Nm) {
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

/// Convenience for callers without geometry (no area conditions): required clearance.
pub fn pair_clearance(b: &Board, a: ItemRef, an: NetId, c: ItemRef, cn: NetId) -> Nm {
    Resolver::new(b).clearance(b, rules::Subject { item: a, net: an, prims: &[] }, rules::Subject { item: c, net: cn, prims: &[] }, None)
}

fn anchor(prims: &[Prim]) -> Point {
    match prims.first() {
        Some(p) => {
            let (a, b) = p.ends();
            Point::new(((a.x + b.x) / 2.0) as i64, ((a.y + b.y) / 2.0) as i64)
        }
        None => Point::ZERO,
    }
}

pub fn run(b: &Board, idx: &CopperIndex, opt: &DrcOptions) -> Vec<Violation> {
    run_with(b, idx, opt, None)
}

/// Full DRC including the spatial index build.
pub fn run_board(b: &Board, opt: &DrcOptions) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    run(b, &idx, opt)
}

/// Full DRC; the copper-clearance search runs on the GPU when `gpu` is given.
pub fn run_with(b: &Board, idx: &CopperIndex, opt: &DrcOptions, gpu: Option<&ticad_gpu::CapsuleBroadphase>) -> Vec<Violation> {
    run_core(b, idx, opt, gpu, &NoCtx).expect("no cancellation")
}

/// Full DRC (CPU) whose tile and rule tasks run through `ctx`: a scheduler's job runs each one
/// as a task of its scope, so an interactive job waits for at most one of them (ARCH_CORE_004,
/// T1.158). The result is the one `run` gives, whatever the context. Returns `Err(Cancelled)` if
/// the context cancels the run before every task ran.
pub fn run_in(b: &Board, idx: &CopperIndex, opt: &DrcOptions, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    run_core(b, idx, opt, None, ctx)
}

fn run_core(b: &Board, idx: &CopperIndex, opt: &DrcOptions, gpu: Option<&ticad_gpu::CapsuleBroadphase>, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let out = match gpu {
        Some(bp) => copper_clearance_gpu(b, idx, bp, opt),
        None => copper_clearance_in(b, idx, opt, DRC_TILE, ctx)?,
    };
    // KiCad reports an item pair once, not once per shared layer. The entry kept is the first in
    // the stable key order, so it does not depend on the order the tasks finished in.
    let mut out = out;
    sort_violations_in(b, &mut out, ctx)?;
    let out = one_task(ctx, move || {
        let mut out = out;
        let mut seen = std::collections::HashSet::new();
        out.retain(|v| {
            let mut k = v.items.clone();
            k.sort();
            seen.insert((v.kind, k))
        });
        out
    })?;
    // The rule checks after the clearance search are independent of each other, and so is the
    // unconnected-items pass. The results are appended in the fixed order below, so the list is
    // the one the serial sequence gave (T1.153).
    let (parts, unconnected) = if ctx.scheduled() {
        // Under a scheduler each rule check chunks its work through `ctx`, and the unconnected
        // pass runs its net tasks through `ctx` (ARCH_CORE_004, T1.158).
        let parts = vec![
            edge_clearance_in(b, idx, opt, ctx)?,
            sizes_in(b, ctx)?,
            hole_to_hole_in(b, ctx)?,
            one_task(ctx, || starved_thermals(b))?,
            silk::silk_edge_clearance_in(b, ctx)?,
            silk::silk_over_copper_in(b, ctx)?,
        ];
        let unconnected = if opt.skip_unconnected { Vec::new() } else { ticad_conn::ratsnest_in(b, idx, ctx)? };
        (parts, unconnected)
    } else {
        let misc: [&(dyn Fn() -> Vec<Violation> + Sync); 6] = [
            &|| edge_clearance(b, idx, opt),
            &|| sizes(b),
            &|| hole_to_hole(b),
            &|| starved_thermals(b),
            &|| silk::silk_edge_clearance(b),
            &|| silk::silk_over_copper(b),
        ];
        let unconnected_pass = || if opt.skip_unconnected { Vec::new() } else { ticad_conn::compute(b, idx).ratsnest };
        // The plain path overlaps the rule checks with the unconnected pass on the pool.
        // `ctx` is passed on, so a cancellable but unscheduled context still stops the checks.
        let (parts, unconnected) = rayon::join(|| par_items(&misc, ctx, |_, t, _| t()), unconnected_pass);
        (parts?, unconnected)
    };
    let mut out = one_task(ctx, move || {
        let mut out = out;
        for part in parts {
            out.extend(part);
        }
        // Kinds the project sets to "ignore" are never reported (KiCad rule_severities).
        out.retain(|v| !b.rules.ignored.iter().any(|k| k == v.kind));
        out
    })?;
    let extra_unconnected = par_chunks(unconnected.len(), 2000, ctx, |r| {
        unconnected[r]
            .iter()
            .map(|e| Violation {
                kind: "unconnected_items",
                items: vec![e.a_item, e.b_item],
                pos: e.a,
                layer: None,
                required: None,
                actual: Some(e.length as Nm),
            })
            .collect()
    })?;
    let mut out = if out.is_empty() {
        extra_unconnected
    } else {
        one_task(ctx, move || {
            out.extend(extra_unconnected);
            out
        })?
    };
    sort_violations_in(b, &mut out, ctx)?;
    Ok(out)
}

/// Key of a violation for the stable order of the list: check, layer, position, item UUIDs and
/// the values. Items without a UUID (or with a repeated one) are told apart by their reference,
/// so two different violations never tie and the order does not depend on the merge order.
type ViolationKey = (&'static str, i32, Nm, Nm, Vec<String>, Option<Nm>, Option<Nm>, Vec<ItemRef>);

fn violation_key(b: &Board, v: &Violation) -> ViolationKey {
    (v.kind, v.layer.map_or(-1, |l| l.0 as i32), v.pos.x, v.pos.y, v.items.iter().map(|i| item_uuid_any(b, *i)).collect(), v.required, v.actual, v.items.clone())
}

/// Sorts violations by `violation_key`. The sort is stable, so equal keys keep their merge order.
fn sort_violations_in(b: &Board, v: &mut Vec<Violation>, ctx: &dyn TaskCtx) -> Result<(), Cancelled> {
    if v.len() <= 1 {
        return Ok(());
    }
    let keys: Vec<ViolationKey> = par_chunks(v.len(), 512, ctx, |r| v[r].iter().map(|x| violation_key(b, x)).collect())?;
    let mut order: Vec<usize> = (0..v.len()).collect();
    if ctx.scheduled() {
        order.sort_by(|&i, &j| keys[i].cmp(&keys[j]));
    } else {
        order.par_sort_by(|&i, &j| keys[i].cmp(&keys[j]));
    }
    let mut taken: Vec<Option<Violation>> = std::mem::take(v).into_iter().map(Some).collect();
    *v = order.into_iter().map(|i| taken[i].take().expect("each index once")).collect();
    Ok(())
}

fn is_capsule_item(it: &ticad_geom::CopperItem) -> bool {
    it.fill.is_none() && !it.hole_only && !it.prims.is_empty() && it.prims.iter().all(|p| matches!(p, Prim::Cap { .. }))
}

/// Exact check of one item pair on shared layers (CPU, f64, full rule resolution).
fn check_pair(b: &Board, idx: &CopperIndex, res: &Resolver, i: u32, j: u32, out: &mut Vec<Violation>) {
    let (it, jt) = (&idx.items[i as usize], &idx.items[j as usize]);
    if (jt.net == it.net && !it.net.is_none()) || it.has_net(jt.net) || jt.has_net(it.net) {
        return;
    }
    if it.hole_only && jt.hole_only {
        return;
    }
    // KiCad SameLogicalPadAs: pads with the same number in one footprint must share a net;
    // no-net or both "unconnected-(" nets are fine.
    if let (ItemRef::Pad { fp: f1, pad: p1 }, ItemRef::Pad { fp: f2, pad: p2 }) = (it.item, jt.item) {
        let fp = &b.footprints[f1 as usize];
        if f1 == f2 && fp.pads[p1 as usize].number == fp.pads[p2 as usize].number && !fp.pads[p1 as usize].number.is_empty() {
            let (n1, n2) = (b.net_name(it.net), b.net_name(jt.net));
            if it.net.is_none() || jt.net.is_none() || it.net == jt.net || (n1.starts_with("unconnected-(") && n2.starts_with("unconnected-(")) {
                return;
            }
        }
    }
    // Two copper graphics of the same (or no) net are never tested (itemNet == otherNet).
    let gfx = |i: ItemRef| matches!(i, ItemRef::Graphic(_) | ItemRef::FpGraphic { .. } | ItemRef::Text(_) | ItemRef::Barcode(_) | ItemRef::FpBarcode { .. });
    if gfx(it.item) && gfx(jt.item) && it.net == jt.net {
        return;
    }
    // KiCad: graphics of one footprint are compound shapes; never checked against each other.
    if let (ItemRef::FpGraphic { fp: f1, .. }, ItemRef::FpGraphic { fp: f2, .. }) = (it.item, jt.item) {
        if f1 == f2 {
            return;
        }
    }
    let hole = it.hole_only || jt.hole_only;
    for l in it.layers.intersect(jt.layers).iter() {
        let req = if hole { res.hole_clearance(b, subj(it), it.hole_only, subj(jt), jt.hole_only, Some(l)) } else { res.clearance(b, subj(it), subj(jt), Some(l)) };
        if !it.bbox.inflate(req).intersects(&jt.bbox) {
            continue;
        }
        let g = idx.gap_items(i, j, l, req as f64);
        if g < req as f64 - DRC_EPSILON {
            let short = !hole && g <= 0.0 && is_short(b, it, jt);
            out.push(Violation {
                kind: if hole { "hole_clearance" } else if short { "shorting_items" } else { "clearance" },
                items: vec![it.item, jt.item],
                pos: anchor(if it.fill.is_none() { &it.prims } else { &jt.prims }),
                layer: Some(l),
                required: Some(req),
                actual: Some(g.max(0.0) as Nm),
            });
        }
    }
}

/// Copper clearance with the pair search on the GPU.
///
/// Every primitive becomes capsules for the GPU (polygon and zone-fill edges as radius-0
/// capsules, arcs as chords padded by their sagitta), so the GPU finds *all* candidate item
/// pairs; the CPU confirms each candidate exactly (f64, full rule resolution). A cheap CPU
/// containment pass catches items lying wholly inside another net's polygon or fill.
pub fn copper_clearance_gpu(b: &Board, idx: &CopperIndex, bp: &ticad_gpu::CapsuleBroadphase, opt: &DrcOptions) -> Vec<Violation> {
    let tstart = std::time::Instant::now();
    let mut res = Resolver::new(b);
    let max_clear = res.max_clearance(b);
    prime(&mut res, b, idx, opt, max_clear);
    let bb = b.bbox().union(&idx.items.iter().fold(Rect::EMPTY, |r, it| r.union(&it.bbox)));
    let (ox, oy) = (bb.min.x as f64, bb.min.y as f64);
    let to = |p: P| [((p.x - ox) / 1e6) as f32, ((p.y - oy) / 1e6) as f32];
    // Exact geometry behind each GPU capsule: a segment (a, b, r) or a reference to an arc prim.
    #[derive(Clone, Copy)]
    enum Exact {
        Seg(P, P, f64),
        Arc(u32, u32),
    }
    let mut caps = Vec::new();
    let mut owner = Vec::new();
    let mut exact = Vec::new();
    let masks: Vec<(f32, u32, u32)> = fan(&idx.items, |it| res.gpu_masks(b, subj(it)));
    for (i, it) in idx.items.iter().enumerate() {
        if opt.region.is_some_and(|r| !r.intersects(&it.bbox)) {
            continue;
        }
        let lm = it.layers.0;
        let (base, ma, mb) = masks[i];
        let mut push = |a: P, e: P, r: f64, ex: Exact| {
            caps.push(ticad_gpu::GpuCap { a: to(a), b: to(e), r: (r / 1e6) as f32, net: it.net.0, layers_lo: lm as u32, layers_hi: (lm >> 32) as u32, reach: base, mask_a: ma, mask_b: mb, _pad: 0 });
            owner.push(i as u32);
            exact.push(ex);
        };
        if let Some(f) = &it.fill {
            for k in 0..f.pts.len() as u32 {
                let (a, e) = f.edge(k);
                push(a, e, 0.0, Exact::Seg(a, e, 0.0));
            }
            continue;
        }
        for (pi, p) in it.prims.iter().enumerate() {
            match p {
                Prim::Cap { a, b: e, r } => push(*a, *e, *r, Exact::Seg(*a, *e, *r)),
                Prim::Poly { pts } => {
                    for k in 0..pts.len() {
                        let (a, e) = (pts[k], pts[(k + 1) % pts.len()]);
                        push(a, e, 0.0, Exact::Seg(a, e, 0.0));
                    }
                }
                Prim::Arc { w, .. } => {
                    let a = p.arc_c().unwrap();
                    // Chords with the sagitta added to the radius: a conservative cover.
                    let n = ((a.sweep.abs() * a.r / 50_000.0).ceil() as usize).clamp(2, 256);
                    let sag = a.r * (1.0 - (a.sweep.abs() / n as f64 / 2.0).cos());
                    for k in 0..n {
                        push(a.point(k as f64 / n as f64), a.point((k + 1) as f64 / n as f64), *w + sag, Exact::Arc(i as u32, pi as u32));
                    }
                }
            }
        }
    }
    let exact_prim = |e: Exact| -> Prim {
        match e {
            Exact::Seg(a, b, r) => Prim::Cap { a, b, r },
            Exact::Arc(i, p) => idx.items[i as usize].prims[p as usize].clone(),
        }
    };
    let prof = std::env::var("TICAD_PROF").is_ok();
    if prof {
        eprintln!("  build caps: {:?}", tstart.elapsed());
    }
    let t0 = std::time::Instant::now();
    let margin = 0.002; // mm; covers f32 error, confirmed exactly on the CPU
    bp.set_rules(&res.gpu_rule_mins());
    let pairs = bp.pairs(&caps, (max_clear as f64 / 1e6) as f32 + margin);
    if prof {
        eprintln!("  gpu pairs: {} caps -> {} cap pairs in {:?}", caps.len(), pairs.len(), t0.elapsed());
    }
    let t1 = std::time::Instant::now();
    // Exact f64 distance for each candidate primitive pair; min per item pair.
    let mut gaps: Vec<((u32, u32), f64)> = fan_some(&pairs, |&(a, c)| {
        let (ia, ic) = (owner[a as usize], owner[c as usize]);
        if ia == ic {
            return None;
        }
        let g = gap(&exact_prim(exact[a as usize]), &exact_prim(exact[c as usize]));
        Some(((ia.min(ic), ia.max(ic)), g))
    });
    gaps.sort_unstable_by(|x, y| x.0.cmp(&y.0).then(x.1.total_cmp(&y.1)));
    gaps.dedup_by_key(|x| x.0);
    // Containment: an item entirely inside another net's fill or polygon has no nearby edges.
    let indices: Vec<u32> = (0..idx.items.len() as u32).collect();
    let contained: Vec<(u32, u32)> = fan_vecs(&indices, |&i| {
            let it = &idx.items[i as usize];
            let mut v = Vec::new();
            if it.fill.is_some() || it.prims.is_empty() || opt.region.is_some_and(|r| !r.intersects(&it.bbox)) {
                return v;
            }
            let probe = it.prims[0].anchor();
            let pt = Point::new(probe.x as i64, probe.y as i64);
            for l in it.layers.iter() {
                for f in idx.fills_containing(l, probe) {
                    v.push((i.min(f), i.max(f)));
                }
                for j in idx.query_items(l, &Rect::from_points(pt, pt)) {
                    let jt = &idx.items[j as usize];
                    if j != i && jt.prims.iter().any(|q| matches!(q, Prim::Poly { pts } if ticad_geom::prim::pt_in_poly(probe, pts))) {
                        v.push((i.min(j), i.max(j)));
                    }
                }
            }
            v
    });
    // Containment means overlap (gap 0).
    let mut map: std::collections::HashMap<(u32, u32), f64> = gaps.into_iter().collect();
    for p in contained {
        map.insert(p, 0.0);
    }
    if prof {
        eprintln!("  exact pair gaps + containment: {} item pairs in {:?}", map.len(), t1.elapsed());
    }
    // A gap at or beyond the largest clearance anywhere can never violate: skip rule work.
    // Sorted by item pair: the HashMap order is random, the judged list must not be.
    let mut pairs: Vec<((u32, u32), f64)> = map.into_iter().filter(|(_, g)| *g < max_clear as f64).collect();
    pairs.sort_unstable_by_key(|p| p.0);
    if prof {
        eprintln!("  {} pairs need rule resolution, {:?}", pairs.len(), t1.elapsed());
    }
    let t2 = std::time::Instant::now();
    let out: Vec<Violation> = fan_vecs(&pairs, |&((i, j), g)| {
        let mut v = Vec::new();
        judge_pair(b, idx, &res, i, j, g, &mut v);
        v
    });
    if prof {
        eprintln!("  judge: {:?}; total {:?}", t2.elapsed(), tstart.elapsed());
    }
    out
}

/// Rule check for an item pair whose exact gap is already known.
fn judge_pair(b: &Board, idx: &CopperIndex, res: &Resolver, i: u32, j: u32, g: f64, out: &mut Vec<Violation>) {
    let (it, jt) = (&idx.items[i as usize], &idx.items[j as usize]);
    if (jt.net == it.net && !it.net.is_none()) || it.has_net(jt.net) || jt.has_net(it.net) || (it.hole_only && jt.hole_only) {
        return;
    }
    // KiCad SameLogicalPadAs: pads with the same number in one footprint must share a net;
    // no-net or both "unconnected-(" nets are fine.
    if let (ItemRef::Pad { fp: f1, pad: p1 }, ItemRef::Pad { fp: f2, pad: p2 }) = (it.item, jt.item) {
        let fp = &b.footprints[f1 as usize];
        if f1 == f2 && fp.pads[p1 as usize].number == fp.pads[p2 as usize].number && !fp.pads[p1 as usize].number.is_empty() {
            let (n1, n2) = (b.net_name(it.net), b.net_name(jt.net));
            if it.net.is_none() || jt.net.is_none() || it.net == jt.net || (n1.starts_with("unconnected-(") && n2.starts_with("unconnected-(")) {
                return;
            }
        }
    }
    // Two copper graphics of the same (or no) net are never tested (itemNet == otherNet).
    let gfx = |i: ItemRef| matches!(i, ItemRef::Graphic(_) | ItemRef::FpGraphic { .. } | ItemRef::Text(_) | ItemRef::Barcode(_) | ItemRef::FpBarcode { .. });
    if gfx(it.item) && gfx(jt.item) && it.net == jt.net {
        return;
    }
    // KiCad: graphics of one footprint are compound shapes; never checked against each other.
    if let (ItemRef::FpGraphic { fp: f1, .. }, ItemRef::FpGraphic { fp: f2, .. }) = (it.item, jt.item) {
        if f1 == f2 {
            return;
        }
    }
    let hole = it.hole_only || jt.hole_only;
    for l in it.layers.intersect(jt.layers).iter() {
        let req = if hole { res.hole_clearance(b, subj(it), it.hole_only, subj(jt), jt.hole_only, Some(l)) } else { res.clearance(b, subj(it), subj(jt), Some(l)) };
        if g < req as f64 - DRC_EPSILON {
            let short = !hole && g <= 0.0 && is_short(b, it, jt);
            out.push(Violation {
                kind: if hole { "hole_clearance" } else if short { "shorting_items" } else { "clearance" },
                items: vec![it.item, jt.item],
                pos: anchor(if it.fill.is_none() { &it.prims } else { &jt.prims }),
                layer: Some(l),
                required: Some(req),
                actual: Some(g.max(0.0) as Nm),
            });
        }
    }
}

/// Hybrid: capsule-vs-capsule candidates from the GPU, everything involving polygons, arcs,
/// fills or holes on the CPU (fills stay in their slab index, which the CPU handles well).
pub fn copper_clearance_gpu_caps(b: &Board, idx: &CopperIndex, bp: &ticad_gpu::CapsuleBroadphase, opt: &DrcOptions) -> Vec<Violation> {
    let mut res = Resolver::new(b);
    let max_clear = res.max_clearance(b);
    prime(&mut res, b, idx, opt, max_clear);
    let bb = b.bbox().union(&idx.items.iter().fold(Rect::EMPTY, |r, it| r.union(&it.bbox)));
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
    let mut ip: Vec<(u32, u32)> = pairs.into_iter().map(|(a, c)| (owner[a as usize], owner[c as usize])).filter(|(a, c)| a != c).map(|(a, c)| (a.min(c), a.max(c))).collect();
    ip.sort_unstable();
    ip.dedup();
    let mut out: Vec<Violation> = fan_vecs(&ip, |&(i, j)| {
        let mut v = Vec::new();
        check_pair(b, idx, &res, i, j, &mut v);
        v
    });
    out.extend(cpu_pairs(b, idx, &res, max_clear, opt, true, DRC_TILE, &NoCtx).expect("no cancellation"));
    out
}

/// Checks every pair an item owns against the items it is near, for one item `i`.
#[allow(clippy::too_many_arguments)]
fn cpu_item(b: &Board, idx: &CopperIndex, res: &Resolver, max_clear: Nm, opt: &DrcOptions, skip_capsule_pairs: bool, i: u32, v: &mut Vec<Violation>) {
    let it = &idx.items[i as usize];
    // In a region check, fills (whose boxes span the board) are reached from the other
    // item: via their nearby edges or because they contain it.
    if opt.region.is_some_and(|r| !r.intersects(&it.bbox) || it.fill.is_some()) {
        return;
    }
    let cap_i = is_capsule_item(it);
    let mut cand = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for l in it.layers.iter() {
        cand.clear();
        idx.query(l, &it.bbox.inflate(max_clear + 1), &mut cand);
        // Fills are indexed by their edges: an item lying wholly inside another net's
        // fill has no nearby fill edge, so add the fills containing it explicitly.
        if it.fill.is_none() && !it.prims.is_empty() {
            for f in idx.fills_containing(l, it.prims[0].anchor()) {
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
            if skip_capsule_pairs && cap_i && is_capsule_item(&idx.items[j as usize]) {
                continue;
            }
            check_pair(b, idx, res, i, j, v);
        }
    }
}

/// The pairwise CPU checks as (check, tile) tasks: each item is checked in the fixed-size tile
/// that holds its box corner, tiles run through `par_tiles`, and their outputs are merged in tile
/// order. Items with an empty box run as one more task. Every pair is still produced by exactly
/// one item, as before, so the set of violations is the same at any tile size.
///
/// A task holds the items of all layers of its tile, not one (check, layer, tile) per task as
/// ARCH_DRC_001 sketches: an item's candidates are found once for all its layers, and a pair
/// shared by several layers is still judged by its one owning item. The result is the same; the
/// unit of work is the tile.
fn cpu_pairs(b: &Board, idx: &CopperIndex, res: &Resolver, max_clear: Nm, opt: &DrcOptions, skip_capsule_pairs: bool, tile: Nm, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    // The tiles scheduled: the whole board, or in a region check the boxes of the non-fill items
    // the run processes (`cpu_item` skips the rest). A processed item's box lies in this region, so
    // its tile is among them.
    let (region, by_tile, loose) = one_task(ctx, || {
        let region = match opt.region {
            None => idx.items.iter().fold(Rect::EMPTY, |r, it| r.union(&it.bbox)),
            Some(r) => idx.items.iter().filter(|it| it.fill.is_none() && r.intersects(&it.bbox)).fold(Rect::EMPTY, |acc, it| acc.union(&it.bbox)),
        };
        let mut by_tile: std::collections::BTreeMap<(Nm, Nm), Vec<u32>> = std::collections::BTreeMap::new();
        let mut loose = Vec::new();
        for (i, it) in idx.items.iter().enumerate() {
            if it.bbox.is_empty() {
                loose.push(i as u32);
                continue;
            }
            let p = it.bbox.min;
            by_tile.entry((p.x.div_euclid(tile), p.y.div_euclid(tile))).or_default().push(i as u32);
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
            cpu_item(b, idx, res, max_clear, opt, skip_capsule_pairs, i, &mut v);
        }
        v
    })?;
    let per_loose = par_items(&loose, ctx, |_, &i, _| {
        let mut v = Vec::new();
        cpu_item(b, idx, res, max_clear, opt, skip_capsule_pairs, i, &mut v);
        v
    })?;
    one_task(ctx, move || per_tile.into_iter().chain(per_loose).flatten().collect())
}

pub fn copper_clearance(b: &Board, idx: &CopperIndex, opt: &DrcOptions) -> Vec<Violation> {
    copper_clearance_with_tile(b, idx, opt, DRC_TILE)
}

/// `copper_clearance` with the tiles of the schedule set to `tile` nm.
pub fn copper_clearance_with_tile(b: &Board, idx: &CopperIndex, opt: &DrcOptions, tile: Nm) -> Vec<Violation> {
    copper_clearance_in(b, idx, opt, tile, &NoCtx).expect("no cancellation")
}

/// `copper_clearance_with_tile` with its tile tasks run through `ctx` (see [`run_in`]).
pub fn copper_clearance_in(b: &Board, idx: &CopperIndex, opt: &DrcOptions, tile: Nm, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    assert!(tile > 0, "tile size must be positive");
    // The resolver and its priming are one serial stretch (priming uses the pool inside it).
    let (res, max_clear) = one_task(ctx, || {
        let mut res = Resolver::new(b);
        let max_clear = res.max_clearance(b);
        prime(&mut res, b, idx, opt, max_clear);
        (res, max_clear)
    })?;
    cpu_pairs(b, idx, &res, max_clear, opt, false, tile, ctx)
}

/// Edge.Cuts segments approximated as capsules of zero radius.
/// Closed board outline polygon, if the Edge.Cuts form a single loop we can chain.
pub fn board_outline_poly(b: &Board) -> Option<Vec<P>> {
    let edges = edge_prims(b);
    let segs: Vec<(P, P)> = edges
        .iter()
        .flat_map(|e| match e {
            Prim::Cap { a, b, .. } => vec![(*a, *b)],
            Prim::Arc { .. } => {
                // Chain arcs by their end points (outline polygon approximates the arc chord).
                let c = e.arc_c().unwrap();
                (0..16).map(|i| (c.point(i as f64 / 16.0), c.point((i + 1) as f64 / 16.0))).collect()
            }
            _ => vec![],
        })
        .collect();
    if segs.len() < 3 {
        return None;
    }
    // Chain greedily from the first segment, matching endpoints within 10 µm.
    let close = |p: P, q: P| (p.x - q.x).abs() < 10_000.0 && (p.y - q.y).abs() < 10_000.0;
    // Try each starting segment; return the largest closed loop (the outer outline).
    let mut best: Option<Vec<P>> = None;
    for start in 0..segs.len() {
        if let Some(l) = chain(&segs, start, &close) {
            let area = poly_area(&l).abs();
            if best.as_ref().is_none_or(|b| poly_area(b).abs() < area) {
                best = Some(l);
            }
        }
        if start > 64 {
            break;
        }
    }
    best
}

fn poly_area(p: &[P]) -> f64 {
    let n = p.len();
    (0..n).map(|i| p[i].cross(p[(i + 1) % n])).sum::<f64>() / 2.0
}

fn chain(segs: &[(P, P)], start: usize, close: &impl Fn(P, P) -> bool) -> Option<Vec<P>> {
    let mut used = vec![false; segs.len()];
    let mut pts = vec![segs[start].0, segs[start].1];
    used[start] = true;
    loop {
        let last = *pts.last().unwrap();
        if close(last, pts[0]) && pts.len() > 3 {
            pts.pop();
            return Some(pts);
        }
        let Some((i, rev)) = segs.iter().enumerate().find_map(|(i, s)| {
            if used[i] {
                None
            } else if close(s.0, last) {
                Some((i, false))
            } else if close(s.1, last) {
                Some((i, true))
            } else {
                None
            }
        }) else {
            return None;
        };
        used[i] = true;
        pts.push(if rev { segs[i].0 } else { segs[i].1 });
    }
}

pub fn edge_prims(b: &Board) -> Vec<Prim> {
    let mut v = Vec::new();
    let mut add = |g: &Graphic| {
        let mut g = g.clone();
        g.width = 0;
        v.extend(ticad_geom::index::graphic_prims(&g).into_iter().filter(|p| !matches!(p, Prim::Poly { .. })));
    };
    for g in b.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS) {
        add(&resolved_graphic(b, None, g));
    }
    for f in &b.footprints {
        for (_, g) in f.board_graphics().filter(|(_, g)| g.layer == LayerId::EDGE_CUTS) {
            add(&resolved_graphic(b, Some(f), g));
        }
    }
    v
}

pub fn edge_clearance(b: &Board, idx: &CopperIndex, opt: &DrcOptions) -> Vec<Violation> {
    edge_clearance_in(b, idx, opt, &NoCtx).expect("no cancellation")
}

pub(crate) fn edge_clearance_in(b: &Board, idx: &CopperIndex, opt: &DrcOptions, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let edges = edge_prims(b);
    if edges.is_empty() {
        return Ok(Vec::new());
    }
    // The required clearance is per item (the board-outline cell of its type, else the board
    // minimum); the bounding-box prefilter uses the largest of them.
    let res = Resolver::new(b);
    let reach = res.max_edge_clearance(b);
    // With a zero edge clearance KiCad still flags copper touching/crossing the edge.
    let violates = |g: f64, req: Nm| if req > 0 { g < req as f64 - DRC_EPSILON } else { g <= 0.0 };
    let ebox: Vec<Rect> = edges.iter().map(|e| e.bbox()).collect();
    // Zone fills against the edge: KiCad checks them too (fills are normally inset already).
    // Fills only change on a refill, which is always a whole-board check: a region check
    // (incremental DRC) leaves them out.
    let mut fill_v: Vec<Violation> = if opt.region.is_some() {
        Vec::new()
    } else {
        let fill_ids: Vec<usize> = idx.items.iter().enumerate().filter_map(|(i, it)| it.fill.as_ref().map(|_| i)).collect();
        let parts = par_items(&fill_ids, ctx, |_, &fi, _| {
            let it = &idx.items[fi];
            let Some(f) = it.fill.as_ref() else { return None };
            let req = res.edge_clearance(b, it.item, false);
            let mut best = f64::INFINITY;
            for (e, eb) in edges.iter().zip(&ebox) {
                if !eb.inflate(reach).intersects(&it.bbox) {
                    continue;
                }
                for k in 0..f.pts.len() as u32 {
                    let (a, c) = f.edge(k);
                    best = best.min(ticad_geom::gap(&Prim::Cap { a, b: c, r: 0.0 }, e));
                }
            }
            violates(best, req).then(|| Violation {
                kind: "copper_edge_clearance",
                items: vec![it.item],
                pos: Point::new(f.pts[0].x as i64, f.pts[0].y as i64),
                layer: it.layers.iter().next(),
                required: Some(req),
                actual: Some(best.max(0.0) as Nm),
            })
        })?;
        parts.into_iter().flatten().collect()
    };
    let mut v: Vec<Violation> = par_chunks(idx.items.len(), 2000, ctx, |r| {
        let mut out = Vec::new();
        for it in &idx.items[r] {
            if it.fill.is_some() || !opt.region.is_none_or(|reg| reg.intersects(&it.bbox)) {
                continue;
            }
            let req = res.edge_clearance(b, it.item, it.hole_only);
            let mut best = f64::INFINITY;
            for (e, eb) in edges.iter().zip(&ebox) {
                if !eb.inflate(reach).intersects(&it.bbox) {
                    continue;
                }
                for p in &it.prims {
                    best = best.min(ticad_geom::gap(p, e));
                }
            }
            if violates(best, req) {
                out.push(Violation {
                    kind: "copper_edge_clearance",
                    items: vec![it.item],
                    pos: anchor(&it.prims),
                    layer: it.layers.iter().next(),
                    required: Some(req),
                    actual: Some(best.max(0.0) as Nm),
                });
            }
        }
        out
    })?;
    v.append(&mut fill_v);
    Ok(v)
}

pub fn sizes(b: &Board) -> Vec<Violation> {
    sizes_in(b, &NoCtx).expect("no cancellation")
}

pub(crate) fn sizes_in(b: &Board, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let res = Resolver::new(b);
    let check_one = |v: &mut Vec<Violation>, kind: &'static str, it: ItemRef, prims: &[Prim], net: NetId, pos: Point, layer: Option<LayerId>, actual: Nm| {
        let s = rules::Subject { item: it, net, prims };
        let rk = match kind {
            "track_width" => rules::RuleKind::TrackWidth,
            "via_diameter" => rules::RuleKind::ViaDiameter,
            "annular_width" => rules::RuleKind::AnnularWidth,
            _ => rules::RuleKind::HoleSize,
        };
        let (min, max) = res.item_limits(b, &rk, s, layer);
        let bad_min = min.is_some_and(|m| (actual as f64) < m as f64 - DRC_EPSILON);
        let bad_max = max.is_some_and(|m| (actual as f64) > m as f64 + DRC_EPSILON);
        if (bad_min || bad_max) && res.severity(b, &rk, s, layer) != rules::Severity::Ignore {
            v.push(Violation { kind, items: vec![it], pos, layer, required: if bad_min { min } else { max }, actual: Some(actual) });
        }
    };
    let mut v = par_chunks(b.tracks.len(), 4000, ctx, |r| {
        let mut out = Vec::new();
        for i in r {
            let t = &b.tracks[i];
            let (a, _) = t.endpoints();
            let prims = ticad_geom::index::track_prims(t);
            check_one(&mut out, "track_width", ItemRef::Track(i as u32), &prims, t.net, a, Some(t.layer), t.width);
        }
        out
    })?;
    v.extend(par_chunks(b.vias.len(), 2000, ctx, |r| {
        let mut out = Vec::new();
        for i in r {
            let via = &b.vias[i];
            let it = ItemRef::Via(i as u32);
            let prims = [Prim::cap(via.pos, via.pos, via.size / 2)];
            check_one(&mut out, "via_diameter", it, &prims, via.net, via.pos, None, via.size);
            // The ring is the smallest over the layers the via is flashed on.
            let ring = copper_stack_span(b, via.layers).into_iter().map(|l| (via.size_on(l) - via.drill) / 2).min().unwrap_or((via.size - via.drill) / 2);
            check_one(&mut out, "annular_width", it, &prims, via.net, via.pos, None, ring);
            check_one(&mut out, "drill_out_of_range", it, &prims, via.net, via.pos, None, via.drill);
        }
        out
    })?);
    let stack = b.copper_stack();
    v.extend(par_chunks(b.footprints.len(), 500, ctx, |r| {
        let mut out = Vec::new();
        for fi in r {
            let f = &b.footprints[fi];
            for (pi, p) in f.pads.iter().enumerate() {
                let Some(d) = &p.drill else { continue };
                let m = d.size.0.min(d.size.1);
                if m <= 0 {
                    continue;
                }
                let it = ItemRef::Pad { fp: fi as u32, pad: pi as u32 };
                let prims = ticad_geom::index::pad_prims(p);
                if p.kind == PadKind::ThruHole {
                    check_one(&mut out, "drill_out_of_range", it, &prims, p.net, p.pos, None, m);
                    let mut ring = (p.size.0.min(p.size.1) - m) / 2;
                    if p.padstack.is_per_layer() {
                        ring = p.layers.iter().filter(|l| stack.contains(l)).map(|l| {
                            let s = p.size_on(l);
                            (s.0.min(s.1) - m) / 2
                        }).min().unwrap_or(ring);
                    }
                    // KiCad aggregates same-number pads and subtracts *their* holes: if another
                    // same-number pad's hole covers this pad's centre, the ring is 0.
                    let centre = P::from(p.pos + d.offset.rotated(p.angle));
                    for (qi, q) in f.pads.iter().enumerate() {
                        if qi == pi || q.number != p.number {
                            continue;
                        }
                        if let Some(qd) = &q.drill {
                            let qc = P::from(q.pos + qd.offset.rotated(q.angle));
                            if ticad_geom::prim::pt_seg(centre, qc, qc) <= qd.size.0.min(qd.size.1) as f64 / 2.0 {
                                ring = 0;
                            }
                        }
                    }
                    if matches!(p.shape, PadShape::Circle | PadShape::Oval | PadShape::Rect | PadShape::RoundRect { .. } | PadShape::RoundRectAbs { .. } | PadShape::ChamferedRect { .. }) && d.offset == Point::ZERO {
                        check_one(&mut out, "annular_width", it, &prims, p.net, p.pos, None, ring);
                    }
                }
            }
        }
        out
    })?);
    Ok(v)
}

/// Copper layers from `span.0` to `span.1` inclusive.
fn copper_stack_span(b: &ticad_model::Board, span: (LayerId, LayerId)) -> Vec<LayerId> {
    let copper = b.copper_stack();
    let ti = copper.iter().position(|l| *l == span.0).unwrap_or(0);
    let bi = copper.iter().position(|l| *l == span.1).unwrap_or(copper.len().saturating_sub(1));
    copper[ti.min(bi)..=ti.max(bi)].to_vec()
}

/// Holes as capsules (centreline + radius).
/// Thermal reliefs with too few spokes ("starved"), as KiCad checks them: for a pad joined
/// to a zone by thermal relief, count the places where the zone fill crosses the pad outline
/// grown by half the thermal gap (only spokes cross there; 2 crossings per spoke), plus
/// same-net tracks with one end in that outline and the other in the fill. Fewer than 2 is
/// starved; pads the fill does not reach at all are left to the unconnected check.
pub fn starved_thermals(b: &Board) -> Vec<Violation> {
    let min_spokes = b.rules.min_resolved_spokes as usize;
    if min_spokes == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (zi, z) in b.zones.iter().enumerate() {
        if z.keepout.is_some() || z.net.is_none() {
            continue;
        }
        let fills: Vec<(usize, LayerId, &Vec<Point>, Rect, Vec<P>)> = z
            .fills
            .iter()
            .enumerate()
            .filter(|(_, (_, pts))| pts.len() >= 3)
            .map(|(k, (l, pts))| (k, *l, pts, pts.iter().fold(Rect::EMPTY, |r, p| r.union(&Rect::from_points(*p, *p))), pts.iter().map(|q| P::from(*q)).collect()))
            .collect();
        for &l in fills.iter().map(|f| &f.1).collect::<std::collections::BTreeSet<_>>() {
            let layer_fills: Vec<&(usize, LayerId, &Vec<Point>, Rect, Vec<P>)> = fills.iter().filter(|f| f.1 == l).collect();
            let zb = layer_fills.iter().fold(Rect::EMPTY, |r, f| r.union(&f.3));
            for (fi, f) in b.footprints.iter().enumerate() {
                for (pi, p) in f.pads.iter().enumerate() {
                    if p.net != z.net || p.kind == PadKind::NpThruHole || p.kind.is_aperture_only() || !p.layers.contains(l) || !ticad_model::geom::pad_bbox(p).intersects(&zb) {
                        continue;
                    }
                    let conn = match p.effective(f).zone_connect.unwrap_or(z.pad_connection) {
                        ZoneConnection::ThtThermal if p.kind == PadKind::ThruHole => ZoneConnection::Thermal,
                        ZoneConnection::ThtThermal => ZoneConnection::Full,
                        c => c,
                    };
                    if conn != ZoneConnection::Thermal {
                        continue;
                    }
                    let mid_gap = p.thermal_gap.unwrap_or(z.thermal_gap) as f64 / 2.0;
                    let outline = offset_convex(&ticad_model::geom::pad_polygon(p, 2_000.0), mid_gap, 2_000.0);
                    let ob = outline.iter().fold(Rect::EMPTY, |r, q| r.union(&Rect::from_points(*q, *q)));
                    let op: Vec<P> = outline.iter().map(|q| P::from(*q)).collect();
                    let mut spokes = 0usize;
                    let mut fill_k = layer_fills[0].0;
                    for (k, _, pts, fbb, _) in &layer_fills {
                        if !fbb.intersects(&ob) {
                            continue;
                        }
                        let mut uniq: Vec<(i64, i64)> = Vec::new();
                        for i in 0..pts.len() {
                            let (a, c) = (pts[i], pts[(i + 1) % pts.len()]);
                            if !Rect::from_points(a, c).intersects(&ob) {
                                continue;
                            }
                            for j in 0..outline.len() {
                                if let Some(x) = seg_intersection(a, c, outline[j], outline[(j + 1) % outline.len()]) {
                                    if !uniq.contains(&x) {
                                        uniq.push(x);
                                    }
                                }
                            }
                        }
                        if uniq.len() >= 2 {
                            spokes += uniq.len() / 2;
                            fill_k = *k;
                        }
                    }
                    if spokes == 0 || spokes >= min_spokes {
                        continue;
                    }
                    // Tracks acting as spokes: one end in the outline, the other in the fill.
                    let in_fill = |q: Point| layer_fills.iter().any(|f| f.3.contains(q) && ticad_geom::prim::pt_in_poly(P::from(q), &f.4));
                    for t in b.tracks.iter().filter(|t| t.net == p.net && t.layer == l) {
                        let (a, c) = t.endpoints();
                        let ia = ticad_geom::prim::pt_in_poly(P::from(a), &op);
                        let ic = ticad_geom::prim::pt_in_poly(P::from(c), &op);
                        if (ia && in_fill(c)) || (!ia && ic && in_fill(a)) {
                            spokes += 1;
                        }
                    }
                    if spokes < min_spokes {
                        out.push(Violation {
                            kind: "starved_thermal",
                            items: vec![ItemRef::ZoneFill { zone: zi as u32, fill: fill_k as u32 }, ItemRef::Pad { fp: fi as u32, pad: pi as u32 }],
                            pos: p.pos,
                            layer: Some(l),
                            required: Some(min_spokes as Nm),
                            actual: Some(spokes as Nm),
                        });
                    }
                }
            }
        }
    }
    out
}

/// Grow a convex polygon by `d` (edges pushed out, round corners within `err`).
fn offset_convex(poly: &[Point], d: f64, err: f64) -> Vec<Point> {
    let n = poly.len();
    if n < 3 || d <= 0.0 {
        return poly.to_vec();
    }
    let area: f64 = (0..n).map(|i| poly[i].x as f64 * poly[(i + 1) % n].y as f64 - poly[(i + 1) % n].x as f64 * poly[i].y as f64).sum();
    let pts: Vec<(f64, f64)> = if area > 0.0 { poly.iter().map(|p| (p.x as f64, p.y as f64)).collect() } else { poly.iter().rev().map(|p| (p.x as f64, p.y as f64)).collect() };
    let step = (2.0 * (1.0 - err / (d + err)).acos()).max(0.05);
    let mut out = Vec::new();
    for i in 0..n {
        let (prev, cur, next) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
        let a0 = (cur.1 - prev.1).atan2(cur.0 - prev.0) - std::f64::consts::FRAC_PI_2;
        let mut a1 = (next.1 - cur.1).atan2(next.0 - cur.0) - std::f64::consts::FRAC_PI_2;
        while a1 < a0 {
            a1 += std::f64::consts::TAU;
        }
        // ERROR_OUTSIDE: corner arc points on a radius slightly larger than d.
        let r = d / (step / 2.0).cos().max(0.5);
        let k = ((a1 - a0) / step).ceil().max(1.0) as usize;
        for j in 0..=k {
            let a = a0 + (a1 - a0) * j as f64 / k as f64;
            let rr = if j == 0 || j == k { d } else { r };
            out.push(Point::new((cur.0 + rr * a.cos()).round() as i64, (cur.1 + rr * a.sin()).round() as i64));
        }
    }
    out.dedup();
    out
}

/// Intersection point of segments a-b and c-d (rounded to nm), if they meet.
fn seg_intersection(a: Point, b: Point, c: Point, d: Point) -> Option<(i64, i64)> {
    let (r, s) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let (u, v) = ((d.x - c.x) as f64, (d.y - c.y) as f64);
    let den = r * v - s * u;
    if den.abs() < 1e-9 {
        return None;
    }
    let (qx, qy) = ((c.x - a.x) as f64, (c.y - a.y) as f64);
    let t = (qx * v - qy * u) / den;
    let w = (qx * s - qy * r) / den;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&w)).then(|| ((a.x as f64 + t * r).round() as i64, (a.y as f64 + t * s).round() as i64))
}

pub fn holes(b: &Board) -> Vec<(ItemRef, P, P, f64)> {
    let mut h = Vec::new();
    for (i, v) in b.vias.iter().enumerate() {
        h.push((ItemRef::Via(i as u32), P::from(v.pos), P::from(v.pos), v.drill as f64 / 2.0));
    }
    for (fi, f) in b.footprints.iter().enumerate() {
        for (pi, p) in f.pads.iter().enumerate() {
            if let Some(d) = &p.drill {
                let c = p.pos + d.offset.rotated(p.angle);
                let (w, hh) = d.size;
                let half = Point::new((w - w.min(hh)) / 2, (hh - hh.min(w)) / 2).rotated(p.angle);
                h.push((ItemRef::Pad { fp: fi as u32, pad: pi as u32 }, P::from(c - half), P::from(c + half), w.min(hh) as f64 / 2.0));
            }
        }
    }
    h
}

pub fn hole_to_hole(b: &Board) -> Vec<Violation> {
    hole_to_hole_in(b, &NoCtx).expect("no cancellation")
}

pub(crate) fn hole_to_hole_in(b: &Board, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let req = b.rules.min_hole_to_hole as f64;
    if req <= 0.0 {
        return Ok(Vec::new());
    }
    let (hs, maxr) = one_task(ctx, || {
        let mut hs = holes(b);
        hs.sort_by(|x, y| x.1.x.total_cmp(&y.1.x));
        let maxr = hs.iter().map(|h| h.3 + (h.2.sub(h.1)).len()).fold(0.0, f64::max);
        (hs, maxr)
    })?;
    // Each hole owns the pairs with the holes after it, so every pair is produced once.
    par_chunks(hs.len(), 500, ctx, |r| {
        let mut v = Vec::new();
        for i in r {
            for j in i + 1..hs.len() {
                if hs[j].1.x - hs[i].1.x > 2.0 * maxr + req {
                    break;
                }
                let d = seg_seg(hs[i].1, hs[i].2, hs[j].1, hs[j].2) - hs[i].3 - hs[j].3;
                // Co-located identical holes are a different check (holes_co_located); skip them.
                if d < req - DRC_EPSILON && seg_seg(hs[i].1, hs[i].2, hs[j].1, hs[j].2) > 1.0 {
                    v.push(Violation {
                        kind: "hole_to_hole",
                        items: vec![hs[i].0, hs[j].0],
                        pos: Point::new(hs[i].1.x as i64, hs[i].1.y as i64),
                        layer: None,
                        required: Some(req as Nm),
                        actual: Some(d.max(0.0) as Nm),
                    });
                }
            }
        }
        v
    })
}

/// Human-readable description of an item for reports and tool results.
pub fn describe(b: &Board, it: ItemRef) -> String {
    match it {
        ItemRef::Track(i) => {
            let t = &b.tracks[i as usize];
            let (a, e) = t.endpoints();
            format!("track [{}] {} {}->{} w{}", b.net_name(t.net), t.layer, a, e, fmt_mm(t.width))
        }
        ItemRef::Via(i) => {
            let v = &b.vias[i as usize];
            format!("via [{}] at {} d{}", b.net_name(v.net), v.pos, fmt_mm(v.size))
        }
        ItemRef::Pad { fp, pad } => {
            let f = &b.footprints[fp as usize];
            let p = &f.pads[pad as usize];
            format!("pad {}.{} [{}] at {}", f.reference, p.number, b.net_name(p.net), p.pos)
        }
        ItemRef::ZoneFill { zone, .. } => {
            let z = &b.zones[zone as usize];
            format!("zone [{}] {}", b.net_name(z.net), z.name)
        }
        ItemRef::Graphic(i) => format!("{} on {}", graphic_kind(&b.graphics[i as usize]), b.graphics[i as usize].layer),
        ItemRef::Text(i) => {
            let t = &b.texts[i as usize];
            format!("text \"{}\" on {}", t.text.chars().take(24).collect::<String>(), t.layer)
        }
        ItemRef::FpGraphic { fp, idx } => {
            let f = &b.footprints[fp as usize];
            let g = &f.graphics[idx as usize];
            format!("{} of {} on {}", graphic_kind(g), f.reference, g.layer)
        }
        ItemRef::Barcode(i) => {
            let c = &b.barcodes[i as usize];
            format!("{} barcode on {}", c.kind.name(), c.layer)
        }
        ItemRef::FpBarcode { fp, idx } => {
            let f = &b.footprints[fp as usize];
            let c = &f.barcodes[idx as usize];
            format!("{} barcode of {} on {}", c.kind.name(), f.reference, c.layer)
        }
    }
}

fn graphic_kind(g: &Graphic) -> String {
    match &g.geom {
        GraphicGeom::Text { item, .. } => format!("text \"{}\"", item.text.chars().take(24).collect::<String>()),
        GraphicGeom::Simple(Shape::Segment { .. }) => "line".into(),
        GraphicGeom::Simple(Shape::Arc { .. }) => "arc".into(),
        GraphicGeom::Simple(Shape::Circle { .. }) => "circle".into(),
        GraphicGeom::Simple(Shape::Rect { .. }) => "rectangle".into(),
        GraphicGeom::Poly(_) => "polygon".into(),
    }
}

/// Stable KiCad uuid for an item (for cross-checking with KiCad).
pub fn item_uuid(b: &Board, it: ItemRef) -> Option<String> {
    Some(match it {
        ItemRef::Track(i) => b.tracks.nth(i as usize)?.uuid.clone(),
        ItemRef::Via(i) => b.vias.nth(i as usize)?.uuid.clone(),
        ItemRef::Pad { fp, pad } => b.footprints.nth(fp as usize)?.pads.get(pad as usize)?.uuid.clone(),
        ItemRef::ZoneFill { zone, .. } => b.zones.nth(zone as usize)?.uuid.clone(),
        ItemRef::Graphic(i) => b.graphics.nth(i as usize)?.uuid.clone(),
        ItemRef::FpGraphic { fp, idx } => b.footprints.nth(fp as usize)?.graphics.get(idx as usize)?.uuid.clone(),
        ItemRef::Text(t) => b.texts.nth(t as usize)?.uuid.clone(),
        ItemRef::Barcode(i) => b.barcodes.nth(i as usize)?.uuid.clone(),
        ItemRef::FpBarcode { fp, idx } => b.footprints.nth(fp as usize)?.barcodes.get(idx as usize)?.uuid.clone(),
    })
}
