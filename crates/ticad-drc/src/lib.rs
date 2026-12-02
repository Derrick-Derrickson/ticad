//! Native DRC engine.
//!
//! Checks (KiCad violation type names in brackets):
//! copper clearance [clearance], shorts [shorting_items], crossing tracks
//! [tracks_crossing], board-edge clearance [copper_edge_clearance], track width
//! [track_width], via diameter [via_diameter], annular ring [annular_width],
//! minimum hole [drill_out_of_range], hole-to-hole [hole_to_hole], unconnected
//! [unconnected_items].

pub mod check;
pub mod checks;
pub mod rules;
pub use ticad_rules::Resolver;
pub mod silk;
pub mod violation;

pub use checks::clearance::{
    copper_clearance, copper_clearance_gpu, copper_clearance_gpu_caps, copper_clearance_in,
    copper_clearance_with_tile,
};
pub use violation::{describe, fmt_mm_readout, item_uuid, Severity, Violation, ViolationKey, ViolationState};
pub(crate) use violation::sort_violations_in;

use ticad_model::annot::vars::resolved_graphic;
use ticad_geom::par::{one_task, par_items, Cancelled, NoCtx, TaskCtx};
use ticad_geom::prim::{seg_seg, P};
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::*;

/// KiCad's DRC epsilon (ADVANCED_CFG m_DRCEpsilon = 0.5 µm): violations must exceed this.
pub const DRC_EPSILON: f64 = 500.0;

/// Edge of the square tiles the pairwise checks are scheduled in (nm, 5 mm).
pub const DRC_TILE: Nm = 5_000_000;

#[derive(Default, Clone, Debug)]
pub struct DrcOptions {
    pub skip_unconnected: bool,
    /// Restrict copper checks to items intersecting this region.
    pub region: Option<Rect>,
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

/// Convenience for callers without geometry (no area conditions): required clearance.
pub fn pair_clearance(b: &Board, a: ItemRef, an: NetId, c: ItemRef, cn: NetId) -> Nm {
    Resolver::new(b).clearance(b, rules::Subject { item: a, net: an, prims: &[] }, rules::Subject { item: c, net: cn, prims: &[] }, None)
}

pub(crate) fn anchor(prims: &[Prim]) -> Point {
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
    let c = check::Ctx::new(b, idx, opt).with_gpu(gpu).with_task(ctx);
    check::Registry::default_checks().run_in(&c, opt.region)
}

/// Edge.Cuts segments approximated as capsules of zero radius.
/// Closed board outline polygon, if the Edge.Cuts form a single loop we can chain.
pub fn board_outline_poly(b: &Board) -> Option<Vec<P>> {
    ticad_geom::contour::chain(b).bodies.into_iter().next().map(|body| body.outer)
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
            let f = it.fill.as_ref()?;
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
            violates(best, req).then(|| {
                Violation::new(
                    b,
                    "copper_edge_clearance",
                    "copper to edge clearance",
                    vec![it.item],
                    Point::new(f.pts[0].x as i64, f.pts[0].y as i64),
                    it.layers.iter().next(),
                    Some(req),
                    Some(best.max(0.0) as Nm),
                )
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
                out.push(Violation::new(
                    b,
                    "copper_edge_clearance",
                    "copper to edge clearance",
                    vec![it.item],
                    anchor(&it.prims),
                    it.layers.iter().next(),
                    Some(req),
                    Some(best.max(0.0) as Nm),
                ));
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
        let (min, max, custom_rule, sev) = res.item_limits_rule(b, &rk, s, layer);
        let bad_min = min.is_some_and(|m| (actual as f64) < m as f64 - DRC_EPSILON);
        let bad_max = max.is_some_and(|m| (actual as f64) > m as f64 + DRC_EPSILON);
        if (bad_min || bad_max) && sev != rules::Severity::Ignore {
            let rule = custom_rule.unwrap_or(match (kind, bad_min) {
                ("track_width", true) => "minimum track width",
                ("track_width", false) => "maximum track width",
                ("via_diameter", true) => "minimum via diameter",
                ("via_diameter", false) => "maximum via diameter",
                ("annular_width", true) => "minimum annular width",
                ("annular_width", false) => "maximum annular width",
                (_, true) => "minimum hole size",
                (_, false) => "maximum hole size",
            });
            v.push(
                Violation::new(b, kind, rule, vec![it], pos, layer, if bad_min { min } else { max }, Some(actual))
                    .with_severity(sev),
            );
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
        type ZoneFillGeom<'a> = (usize, LayerId, &'a Vec<Point>, Rect, Vec<P>);
        let fills: Vec<ZoneFillGeom<'_>> = z
            .fills
            .iter()
            .enumerate()
            .filter(|(_, (_, pts))| pts.len() >= 3)
            .map(|(k, (l, pts))| (k, *l, pts, pts.iter().fold(Rect::EMPTY, |r, p| r.union(&Rect::from_points(*p, *p))), pts.iter().map(|q| P::from(*q)).collect()))
            .collect();
        for &l in fills.iter().map(|f| &f.1).collect::<std::collections::BTreeSet<_>>() {
            let layer_fills: Vec<&ZoneFillGeom<'_>> = fills.iter().filter(|f| f.1 == l).collect();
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
                                if let Some(x) = seg_intersection(a, c, outline[j], outline[(j + 1) % outline.len()])
                                    && !uniq.contains(&x) {
                                        uniq.push(x);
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
                        out.push(Violation::new(
                            b,
                            "starved_thermal",
                            "starved thermal",
                            vec![ItemRef::ZoneFill { zone: zi as u32, fill: fill_k as u32 }, ItemRef::Pad { fp: fi as u32, pad: pi as u32 }],
                            p.pos,
                            Some(l),
                            Some(min_spokes as Nm),
                            Some(spokes as Nm),
                        ));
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
                    v.push(Violation::new(
                        b,
                        "hole_to_hole",
                        "hole to hole clearance",
                        vec![hs[i].0, hs[j].0],
                        Point::new(hs[i].1.x as i64, hs[i].1.y as i64),
                        None,
                        Some(req as Nm),
                        Some(d.max(0.0) as Nm),
                    ));
                }
            }
        }
        v
    })
}
