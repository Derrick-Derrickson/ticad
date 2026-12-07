//! Native DRC engine.
//!
//! Checks (KiCad violation type names in brackets):
//! copper clearance [clearance], shorts [shorting_items], crossing tracks
//! [tracks_crossing], board-edge clearance [copper_edge_clearance], track width
//! [track_width], via diameter [via_diameter], annular ring [annular_width],
//! minimum hole [drill_out_of_range], hole-to-hole [hole_to_hole], unconnected
//! [unconnected_items].

pub mod batch;
pub mod check;
pub mod checks;
pub mod config;
pub mod rules;
pub use ticad_rules::Resolver;
pub use checks::silk;
pub mod violation;

pub use batch::{apply_report_mode, parse_report_mode, run_batch, BatchOptions, ReportMode};
pub use checks::clearance::{
    copper_clearance, copper_clearance_gpu, copper_clearance_gpu_caps, copper_clearance_in,
    copper_clearance_with_tile,
};
pub use checks::holes::{hole_to_hole, hole_to_hole_in, holes};
pub use config::{DrcConfig, DrcMode, EnableState};
pub use violation::{describe, fmt_mm_readout, item_uuid, Severity, Violation, ViolationKey, ViolationState};
pub(crate) use violation::sort_violations_in;

use ticad_geom::par::{par_items, Cancelled, NoCtx, TaskCtx};
use ticad_geom::prim::P;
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
    /// Whether this run is an online (interactive) or batch check.
    pub mode: DrcMode,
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
    run_core(b, idx, opt, gpu, None, &NoCtx).expect("no cancellation")
}

/// Full DRC with precomputed library comparison results; the copper-clearance search runs on the
/// GPU when `gpu` is given.
pub fn run_with_library(
    b: &Board,
    idx: &CopperIndex,
    opt: &DrcOptions,
    gpu: Option<&ticad_gpu::CapsuleBroadphase>,
    library: Option<&checks::library::LibraryComparison>,
) -> Vec<Violation> {
    run_core(b, idx, opt, gpu, library, &NoCtx).expect("no cancellation")
}

/// Full DRC (CPU) whose tile and rule tasks run through `ctx`: a scheduler's job runs each one
/// as a task of its scope, so an interactive job waits for at most one of them (ARCH_CORE_004,
/// T1.158). The result is the one `run` gives, whatever the context. Returns `Err(Cancelled)` if
/// the context cancels the run before every task ran.
pub fn run_in(b: &Board, idx: &CopperIndex, opt: &DrcOptions, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    run_core(b, idx, opt, None, None, ctx)
}

fn run_core(
    b: &Board,
    idx: &CopperIndex,
    opt: &DrcOptions,
    gpu: Option<&ticad_gpu::CapsuleBroadphase>,
    library: Option<&checks::library::LibraryComparison>,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    let c = check::Ctx::new(b, idx, opt)
        .with_gpu(gpu)
        .with_library(library)
        .with_task(ctx);
    check::Registry::default_checks().run_in(&c, opt.region)
}

/// All closed board bodies on `Edge.Cuts` (outer contour with its holes).
pub fn board_bodies(b: &Board) -> Vec<ticad_geom::contour::Body> {
    ticad_geom::contour::chain(b).bodies
}

/// First closed board body's outer contour on `Edge.Cuts` (first-body only; use [`board_bodies`] for multi-body boards).
pub fn board_outline_poly(b: &Board) -> Option<Vec<P>> {
    board_bodies(b).into_iter().next().map(|body| body.outer)
}

pub use checks::edge::{edge_clearance, edge_clearance_in, edge_prims};

pub fn sizes(b: &Board) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    sizes_with_index(b, &idx)
}

/// Runs per-item size, annular ring, drill size, and aspect ratio checks using a prebuilt
/// [`CopperIndex`].
pub fn sizes_with_index(b: &Board, idx: &CopperIndex) -> Vec<Violation> {
    sizes_with_index_for_mode(b, idx, DrcMode::Batch)
}

/// Runs enabled per-item size, annular ring, drill size, and aspect ratio checks for `mode`.
pub fn sizes_with_index_for_mode(b: &Board, idx: &CopperIndex, mode: DrcMode) -> Vec<Violation> {
    sizes_with_index_for_mode_in(b, idx, mode, &NoCtx).expect("no cancellation")
}

/// Runs enabled per-item size, annular ring, drill size, and aspect ratio checks for `mode`
/// through `ctx`.
pub fn sizes_with_index_for_mode_in(
    b: &Board,
    idx: &CopperIndex,
    mode: DrcMode,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    let cfg = DrcConfig::from_board(b);
    let mut v = Vec::new();
    if cfg.is_enabled("track_width", mode) {
        v.extend(checks::width::track_width_in(b, ctx)?);
    }
    if cfg.is_enabled("sizes", mode) {
        v.extend(sizes_in(b, ctx)?);
    }
    if cfg.is_enabled("annular_width", mode) {
        v.extend(checks::drill::annular_ring_in(b, idx, ctx)?);
    }
    if cfg.is_enabled("drill_out_of_range", mode) {
        v.extend(checks::drill::drill_size_in(b, ctx)?);
    }
    if cfg.is_enabled("aspect_ratio", mode) {
        v.extend(checks::drill::aspect_ratio_in(b, ctx)?);
    }
    Ok(v)
}

pub(crate) fn sizes_in(b: &Board, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let res = Resolver::new(b);
    par_chunks(b.vias.len(), 2000, ctx, |r| {
        let mut out = Vec::new();
        for i in r {
            let via = &b.vias[i];
            let it = ItemRef::Via(i as u32);
            let prims = [Prim::cap(via.pos, via.pos, via.size / 2)];
            let s = rules::Subject { item: it, net: via.net, prims: &prims };
            let (min, max, custom_rule, sev) = res.item_limits_rule(b, &rules::RuleKind::ViaDiameter, s, None);
            let bad_min = min.is_some_and(|m| (via.size as f64) < m as f64 - DRC_EPSILON);
            let bad_max = max.is_some_and(|m| (via.size as f64) > m as f64 + DRC_EPSILON);
            if (bad_min || bad_max) && sev != rules::Severity::Ignore {
                let rule = custom_rule.unwrap_or(if bad_min { "minimum via diameter" } else { "maximum via diameter" });
                out.push(
                    Violation::new(b, "via_diameter", rule, vec![it], via.pos, None, if bad_min { min } else { max }, Some(via.size))
                        .with_severity(sev),
                );
            }
        }
        out
    })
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
