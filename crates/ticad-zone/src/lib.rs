//! Native zone filler (Clipper2 polygon booleans, integer nanometres).
//!
//! Per zone and layer: outline ∩ board (inset by edge clearance) − knockouts (other-net
//! copper inflated by resolved clearance, holes, keepouts, higher-priority zones) − thermal
//! gaps + spokes, then island removal and min-width opening; results are fractured into
//! single outlines (KiCad's `filled_polygon` form).

pub mod antipad;
pub mod cleanup;
pub mod exclude;
pub mod gpu_stage;
pub mod hatch;
pub mod job;
pub mod pattern;
pub mod smooth;
pub mod split;
pub mod thermal;

pub use cleanup::is_island;

use ticad_geom::par::{one_task, par_items, Cancelled, NoCtx, TaskCtx};
use ticad_rules::Resolver;
use ticad_rules::Subject;
use ticad_geom::poly::{self, End, Join, Polys, Rule};
use ticad_geom::prim::P;
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::annot::vars::{resolved_graphic, resolved_text};
use ticad_model::padstack::LayerShape;
use ticad_model::*;

/// Arc/circle tessellation tolerance (nm), like KiCad's default max error (5 µm).
const MAX_ERR: f64 = 5_000.0;

/// A primitive as a polygon set, inflated by `extra` nm.
pub(crate) fn prim_shape(p: &Prim, extra: f64) -> Polys {
    // Polygonised curves lie inside the true outline; push knockouts out by the chord error.
    let extra = if extra > 0.0 { extra + knock_margin() } else { extra };
    match p {
        Prim::Cap { a, b, r } => {
            let rr = r + extra;
            if rr <= 0.0 {
                return Polys::new();
            }
            if a == b {
                // Circle polygon (Clipper's round end on a 1-point path is unreliable).
                let n = circle_segments(rr);
                let pts: Vec<P> = (0..n)
                    .map(|i| {
                        let t = std::f64::consts::TAU * i as f64 / n as f64;
                        P::new(a.x + rr * t.cos(), a.y + rr * t.sin())
                    })
                    .collect();
                return Polys::ring(&pts);
            }
            poly::stroke(&[*a, *b], rr, Join::Round, End::Round)
        }
        Prim::Poly { pts } => {
            if extra > 0.0 {
                poly::offset_ring(pts, extra)
            } else {
                Polys::ring(pts)
            }
        }
        Prim::Arc { w, .. } => {
            let a = p.arc_c().unwrap();
            let n = ((a.sweep.abs() / (2.0 * (1.0 - MAX_ERR / a.r.max(MAX_ERR * 2.0)).acos())).ceil() as usize).clamp(2, 720);
            let pts: Vec<P> = (0..=n).map(|i| a.point(i as f64 / n as f64)).collect();
            poly::stroke(&pts, w + extra, Join::Round, End::Round)
        }
    }
}

/// Zones whose bounding box is taller than this are split into horizontal strips when their
/// knockouts are merged (REQ_UI_293). Corpus zones are below it, so their results do not change.
pub const STRIP_SPAN: i64 = 150_000_000;

/// Copper prims of an anti-pad or thermal shape centred on `pos` and turned by `angle` degrees.
/// A circle and an oval are exact; every other shape is its bounding rectangle, which is the
/// safe side for a knockout.
pub(crate) fn shape_prims(s: &LayerShape, pos: Point, angle: f64) -> Vec<Prim> {
    let (w, h) = s.size;
    match s.shape {
        PadShape::Circle => vec![Prim::cap(pos, pos, w / 2)],
        PadShape::Oval => {
            let r = w.min(h) / 2;
            let half = Point::new(w / 2 - r, h / 2 - r).rotated(angle);
            vec![Prim::cap(pos - half, pos + half, r)]
        }
        _ => {
            let (hw, hh) = (w / 2, h / 2);
            let corner = |x: Nm, y: Nm| P::from(Point::new(x, y).rotated(angle) + pos);
            vec![Prim::Poly { pts: vec![corner(-hw, -hh), corner(hw, -hh), corner(hw, hh), corner(-hw, hh)] }]
        }
    }
}

/// Outward margin on knockouts (KiCad: polygonisation error is placed outside clearances).
fn knock_margin() -> f64 {
    std::env::var("TICAD_KNOCK_MARGIN").ok().and_then(|v| v.parse().ok()).unwrap_or(MAX_ERR)
}

pub(crate) fn circle_segments(r: f64) -> usize {
    if r <= MAX_ERR {
        return 8;
    }
    ((std::f64::consts::TAU / (2.0 * (1.0 - MAX_ERR / r).acos())).ceil() as usize).clamp(8, 360)
}

/// Board outline polygon(s) from Edge.Cuts, inset by `edge_clear` from outer edges and
/// expanded by `edge_clear` around internal cut-out holes.
fn board_inset_region(b: &Board, edge_clear: f64) -> Option<Polys> {
    let outline = ticad_geom::contour::chain(b);
    if outline.bodies.is_empty() {
        return None;
    }
    let hole_clear = if edge_clear > 0.0 { edge_clear + knock_margin() } else { 0.0 };
    let mut all = Polys::new();
    for body in outline.bodies {
        let mut region = if edge_clear > 0.0 {
            poly::offset_ring(&body.outer, -edge_clear)
        } else {
            Polys::ring(&body.outer)
        };
        for hole in &body.holes {
            let hole_grown = if hole_clear > 0.0 {
                poly::offset_ring(hole, hole_clear)
            } else {
                Polys::ring(hole)
            };
            region = poly::difference(region, hole_grown, Rule::NonZero);
        }
        all = if all.is_empty() {
            region
        } else {
            poly::union(all, region, Rule::NonZero)
        };
    }
    Some(all)
}

#[derive(Debug, Clone, Default)]
pub struct FillStats {
    pub zones: usize,
    pub polygons: usize,
    /// Remaining spoke count for each thermal-connected `(zone_idx, layer, fp, pad)` after
    /// dropping spokes that would end in clearance.
    pub spoke_counts: std::collections::BTreeMap<(usize, LayerId, u32, u32), u32>,
    /// Non-fatal warnings emitted during fill (e.g. undersized anti-pad ignored).
    pub warnings: Vec<String>,
}

impl FillStats {
    /// Remaining spoke count for pad `(fp, pad)` in `zone` on `layer`, if it used thermal relief.
    pub fn spokes(&self, zone: usize, layer: LayerId, fp: u32, pad: u32) -> Option<u32> {
        self.spoke_counts.get(&(zone, layer, fp, pad)).copied()
    }
}

pub type ZoneFills = Vec<Vec<(LayerId, Vec<Point>)>>;

/// Fill every (non-keepout) zone of the board; returns new fills per zone index.
pub fn fill_all(b: &Board) -> (ZoneFills, FillStats) {
    fill_all_with_span(b, STRIP_SPAN)
}

/// `fill_all` with the strip span given: zones whose bounding box is taller than `span` merge
/// their knockouts strip by strip. `i64::MAX` never splits, which is the unsplit reference.
pub fn fill_all_with_span(orig: &Board, span: i64) -> (ZoneFills, FillStats) {
    fill_all_core(orig, span, &NoCtx).expect("no cancellation")
}

/// `fill_all` with its work run through `ctx`: every stage of a (zone, layer) fill, and each strip
/// of a tall one, is its own task of the scope, so a scheduler's higher class waits for one small
/// task and never for a whole zone layer (ARCH_CORE_004, T1.158). The output is the one `fill_all`
/// gives. Returns `Err(Cancelled)` if the context cancels the fill before every task ran.
pub fn fill_all_in(orig: &Board, ctx: &dyn TaskCtx) -> Result<(ZoneFills, FillStats), Cancelled> {
    fill_all_core(orig, STRIP_SPAN, ctx)
}

/// `fill_all_in` with the strip span given (see [`fill_all_with_span`]).
pub fn fill_all_in_with_span(orig: &Board, span: i64, ctx: &dyn TaskCtx) -> Result<(ZoneFills, FillStats), Cancelled> {
    fill_all_core(orig, span, ctx)
}

/// `fill_all` with the candidate stages of the fill (obstacle cull, spoke cropping, island probe)
/// routed through `dispatch`, which may run them on the GPU. The fill has the same vertices as
/// [`fill_all`] whichever path each stage takes (REQ_UI_297).
pub fn fill_all_dispatch(orig: &Board, dispatch: &ticad_gpu::Dispatch) -> (ZoneFills, FillStats) {
    fill_selected_core(orig, None, STRIP_SPAN, &NoCtx, Some(dispatch)).expect("no cancellation")
}

/// [`fill_all_dispatch`] through a task context, as [`fill_all_in`] is for [`fill_all`].
pub fn fill_all_in_dispatch(orig: &Board, ctx: &dyn TaskCtx, dispatch: &ticad_gpu::Dispatch) -> Result<(ZoneFills, FillStats), Cancelled> {
    fill_selected_core(orig, None, STRIP_SPAN, ctx, Some(dispatch))
}

fn fill_all_core(orig: &Board, span: i64, ctx: &dyn TaskCtx) -> Result<(ZoneFills, FillStats), Cancelled> {
    fill_selected_core(orig, None, span, ctx, None)
}

pub(crate) fn fill_selected_core(
    orig: &Board,
    selected: Option<&std::collections::BTreeSet<&str>>,
    span: i64,
    ctx: &dyn TaskCtx,
    gpu: Option<&ticad_gpu::Dispatch>,
) -> Result<(ZoneFills, FillStats), Cancelled> {
    // Footprint keep-outs take part as zones of a board view (REQ_LIB_045); the view's extra
    // entries have no fill of their own here, so the output is cut back to the board's zones.
    // Limitation (follow-up): copper zones inside a footprint are read and kept but not filled;
    // their fills would need a footprint-frame home and write-back here. Only keep-outs act.
    // The serial stretches of setup: under a scheduler each is one task of the job's scope.
    let view = one_task(ctx, || orig.with_footprint_keepouts())?;
    let b: &Board = &view;
    let stripped = one_task(ctx, || strip_fills(b))?;
    let idx = CopperIndex::build_in(&stripped, ctx)?;
    // Every obstacle is a candidate of some zone: the whole table is primed before the fills.
    let res = one_task(ctx, || {
        let mut res = Resolver::new(b);
        res.prime_items(b, &idx, &(0..idx.items.len() as u32).collect::<Vec<_>>());
        res
    })?;
    let conn = if ticad_conn::any_unused_pad_removal(b) {
        Some(ticad_conn::compute_in(b, &idx, ctx)?)
    } else {
        None
    };
    let (board_inset, order) = one_task(ctx, || {
        let edge_clear = b.rules.min_copper_edge_clearance as f64;
        let board_inset = board_inset_region(b, edge_clear);
        // Higher priority first; other-net zones of higher priority are knocked out.
        let mut order: Vec<usize> = (0..b.zones.len())
            .filter(|&i| b.zones[i].keepout.is_none() && selected.is_none_or(|s| s.contains(b.zones[i].uuid.as_str())))
            .collect();
        order.sort_by_key(|&i| std::cmp::Reverse(b.zones[i].priority));
        (board_inset, order)
    })?;
    if order.is_empty() {
        return Ok((vec![Vec::new(); orig.zones.len()], FillStats::default()));
    }
    // Zones are filled priority wave by priority wave. The unit of work is one (zone, layer)
    // pair; a wave's pairs run in parallel and see only the fills of earlier waves (plus existing
    // fills of higher-priority zones not in `selected`).
    let mut done: Vec<(usize, LayerId, Polys)> = Vec::new();
    if let Some(sel) = selected {
        for (zi, z) in orig.zones.iter().enumerate() {
            if z.keepout.is_some() || sel.contains(z.uuid.as_str()) || z.fills.is_empty() {
                continue;
            }
            let mut by_layer: std::collections::BTreeMap<LayerId, Vec<Vec<P>>> = std::collections::BTreeMap::new();
            for (l, ring) in z.fills.iter() {
                by_layer.entry(*l).or_default().push(ring.iter().map(|p| P::from(*p)).collect());
            }
            for (l, rings) in by_layer {
                done.push((zi, l, Polys::from(rings)));
            }
        }
    }
    let filled_start = done.len();
    let mut spoke_counts: std::collections::BTreeMap<(usize, LayerId, u32, u32), u32> = std::collections::BTreeMap::new();
    let mut warnings: Vec<String> = Vec::new();
    let mut k = 0;
    while k < order.len() {
        let pri = b.zones[order[k]].priority;
        let level: Vec<usize> = order[k..].iter().copied().take_while(|&i| b.zones[i].priority == pri).collect();
        k += level.len();
        let mut units: Vec<(usize, LayerId)> = Vec::new();
        for &zi in &level {
            units.extend(b.zones[zi].layers.copper().iter().map(|l| (zi, l)));
        }
        // Temporaries (Clipper paths, point vectors) use the global allocator, not the worker's
        // `Scratch`: that holds integer points and bytes only (see T1.052 in the stage plan).
        let results = fill_wave(b, &idx, &res, conn.as_ref(), &units, board_inset.as_ref(), &done, span, ctx, gpu)?;
        for ((p, counts, unit_warnings), &(zi, l)) in results.into_iter().zip(&units) {
            for ((fp, pad), cnt) in counts {
                spoke_counts.insert((zi, l, fp, pad), cnt);
            }
            warnings.extend(unit_warnings);
            done.push((zi, l, p));
        }
    }
    let newly_done = &done[filled_start..];
    // Each (zone, layer) result's islands are grouped, then each island is fractured by its own task.
    let island_sets: Vec<Vec<poly::Island>> = par_items(newly_done, ctx, |_, (_, _, polys), _| poly::islands(polys))?;
    let mut flat_islands: Vec<(usize, poly::Island)> = Vec::new();
    for (di, set) in island_sets.into_iter().enumerate() {
        for isl in set {
            flat_islands.push((di, isl));
        }
    }
    let island_cells: Vec<std::sync::Mutex<Option<(usize, poly::Island)>>> = flat_islands.into_iter().map(|x| std::sync::Mutex::new(Some(x))).collect();
    let fractured_islands: Vec<(usize, Option<Vec<P>>)> = par_items(&island_cells, ctx, |_, c, _| {
        let (di, (outer, holes)) = c.lock().unwrap().take().expect("one task per island");
        (di, poly::fracture_island(outer, holes))
    })?;
    let mut fractured: Vec<Vec<Vec<Point>>> = vec![Vec::new(); newly_done.len()];
    for (di, ring) in fractured_islands {
        if let Some(r) = ring {
            fractured[di].push(r.into_iter().map(|p| Point::new(p.x.round() as i64, p.y.round() as i64)).collect());
        }
    }
    let zones_len = orig.zones.len();
    let total_zones = b.zones.len();
    one_task(ctx, move || {
        let mut out: Vec<Vec<(LayerId, Vec<Point>)>> = vec![Vec::new(); total_zones];
        let mut stats = FillStats { spoke_counts, warnings, ..Default::default() };
        for ((zi, l, _), outlines) in done[filled_start..].iter().zip(fractured) {
            stats.zones += 1;
            for outline in outlines {
                stats.polygons += 1;
                out[*zi].push((*l, outline));
            }
        }
        out.truncate(zones_len);
        (out, stats)
    })
}

/// The board without zone fills (fills must not knock out themselves).
fn strip_fills(b: &Board) -> Board {
    let mut c = b.clone();
    // Only zones that have fills are touched, and a fresh empty Arc replaces their polygons (no
    // deep copy of the old ones).
    let filled: Vec<_> = c.zones.iter_ids().filter(|(_, z)| !z.fills.is_empty()).map(|(id, _)| id).collect();
    c.zones.for_each_mut(&filled, |_, z| z.fills = Default::default());
    c
}

pub(crate) fn zone_subject(zi: usize, z: &Zone) -> Subject<'static> {
    Subject { item: ItemRef::ZoneFill { zone: zi as u32, fill: 0 }, net: z.net, prims: &[] }
}

/// One (zone, layer) fill in progress. Each stage of the fill takes it by value and hands it
/// back, and every stage (and every strip of a tall zone) is a task of the scope, so no task holds
/// a whole zone layer (T1.158).
struct Unit {
    zi: usize,
    l: LayerId,
    /// An empty outline: no fill, and every stage passes the unit through.
    skip: bool,
    region: Polys,
    knock: Polys,
    gaps: Polys,
    full_pads: Polys,
    pad_conns: Polys,
    pad_spokes: Vec<thermal::PadSpokes>,
    spoke_counts: thermal::SpokeCounts,
    strips: Vec<Rect>,
    /// The knockout rings of a tall zone in groups ([`KnockSet::groups`]), with the vertical
    /// extent of each group, kept for its strips.
    knock_rings: Vec<KnockGroup>,
    /// Whether the groups may be clipped apart (in chunks) and the pieces still unite to the
    /// clip of all the rings together.
    knock_split: bool,
    knock_pieces: Vec<Polys>,
    fill: Polys,
    open: Option<cleanup::OpenStrips>,
    open_pieces: Vec<(Rect, Polys)>,
    warnings: Vec<String>,
}

impl Unit {
    fn tall(&self) -> bool {
        !self.skip && self.strips.len() > 1
    }
}

/// Pairwise tree union of `(unit_idx, rect, polys)` pieces: at each level only rings touching
/// the shared boundary between two adjacent boxes are unioned, so no task sees a whole layer.
pub(crate) fn tree_merge(mut per_unit: Vec<Vec<(Rect, Polys)>>, ctx: &dyn TaskCtx) -> Result<Vec<Polys>, Cancelled> {
    while per_unit.iter().any(|v| v.len() > 1) {
        let mut pairs: Vec<(usize, Rect, Polys, Rect, Polys)> = Vec::new();
        let mut carry: Vec<Vec<(Rect, Polys)>> = vec![Vec::new(); per_unit.len()];
        for (i, v) in per_unit.iter_mut().enumerate() {
            let mut it = std::mem::take(v).into_iter();
            while let Some((ra, pa)) = it.next() {
                if let Some((rb, pb)) = it.next() {
                    pairs.push((i, ra, pa, rb, pb));
                } else {
                    carry[i].push((ra, pa));
                }
            }
        }
        type MergePair = (usize, Rect, Polys, Rect, Polys);
        let pair_cells: Vec<std::sync::Mutex<Option<MergePair>>> = pairs.into_iter().map(|p| std::sync::Mutex::new(Some(p))).collect();
        let merged = par_items(&pair_cells, ctx, |_, c, _| {
            let (i, ra, pa, rb, pb) = c.lock().unwrap().take().expect("one task per pair");
            let rab = ra.union(&rb);
            let res = poly::union_seam(pa, pb, &ra, &rb);
            (i, rab, res)
        })?;
        for (i, r, p) in merged {
            per_unit[i].push((r, p));
        }
        for (i, rem) in carry.into_iter().enumerate() {
            per_unit[i].extend(rem);
        }
    }
    Ok(per_unit.into_iter().map(|mut v| v.pop().map_or_else(Polys::new, |(_, p)| p)).collect())
}

/// Runs `f` over the units, one task per unit, and returns them in order.
fn stage(units: Vec<Unit>, ctx: &dyn TaskCtx, f: impl Fn(Unit) -> Unit + Sync) -> Result<Vec<Unit>, Cancelled> {
    let cells: Vec<std::sync::Mutex<Option<Unit>>> = units.into_iter().map(|u| std::sync::Mutex::new(Some(u))).collect();
    par_items(&cells, ctx, |_, c, _| f(c.lock().unwrap().take().expect("one task per unit")))
}

/// Fills one priority wave's (zone, layer) units, as a pipeline of stages. Each stage is a
/// `par_items` over the whole wave (or over its strips), so under a scheduler the tasks are the
/// small ones: the knockout build, a knockout strip, a union, the difference, an opening strip.
/// The strip pieces are joined in strip order, so the result does not depend on task timing.
#[allow(clippy::too_many_arguments)]
fn fill_wave(b: &Board, idx: &CopperIndex, res: &Resolver, conn: Option<&ticad_conn::Connectivity>, pairs: &[(usize, LayerId)], board: Option<&Polys>, done: &[(usize, LayerId, Polys)], span: i64, ctx: &dyn TaskCtx, gpu: Option<&ticad_gpu::Dispatch>) -> Result<Vec<(Polys, thermal::SpokeCounts, Vec<String>)>, Cancelled> {
    // 0. The obstacles that can affect each unit, found for the whole wave in one stage when a
    // dispatch is given (the CPU path asks the index inside each unit instead).
    let culls: Option<Vec<Vec<u32>>> = match gpu {
        Some(_) => Some(one_task(ctx, || cull_wave(b, idx, res, pairs, gpu))?),
        None => None,
    };
    // 1. The knockouts, gaps and spokes of each unit (the strips of a tall zone are cut here).
    let units: Vec<Unit> = par_items(pairs, ctx, |k, &(zi, l), _| prepare_unit(b, idx, res, conn, zi, l, board, done, span, culls.as_ref().map(|c| c[k].as_slice())))?;
    // 2. Knockout strips of the tall zones, chunked so no single clip task takes thousands of rings.
    let mut tasks: Vec<(usize, usize, Vec<usize>)> = Vec::new();
    for (i, u) in units.iter().enumerate() {
        if !u.tall() {
            continue;
        }
        for (s, rect) in u.strips.iter().enumerate() {
            for chunk in knock_chunks(&u.knock_rings, u.knock_split, rect) {
                tasks.push((i, s, chunk));
            }
        }
    }
    let pieces = par_items(&tasks, ctx, |_, (i, s, group_ids), _| clip_groups(&units[*i].knock_rings, group_ids, &units[*i].strips[*s]))?;
    let mut units = units;
    for ((i, _, _), piece) in tasks.iter().zip(pieces) {
        units[*i].knock_pieces.push(piece);
    }
    // 3. The union of the knockouts (skipped for tall zones without spokes: `diff_tasks`
    // consumes `knock_pieces` directly in step 4).
    let units = stage(units, ctx, |mut u| {
        if !u.skip {
            if u.tall() && u.pad_spokes.is_empty() {
                u.knock_rings = Vec::new();
            } else {
                u.knock = if u.tall() {
                    let mut joined = Polys::new();
                    for p in std::mem::take(&mut u.knock_pieces) {
                        joined.extend(p);
                    }
                    poly::union_all(joined)
                } else {
                    poly::union_all(std::mem::take(&mut u.knock))
                };
                u.knock_rings = Vec::new();
            }
        }
        u
    })?;
    // 4. The fill: the region less the knockouts and the thermal gaps. Tall zones are differenced
    // in a 4x4 grid of tiles so no single Clipper difference sees the whole layer.
    let mut diff_tasks: Vec<(usize, Rect, Polys)> = Vec::new();
    let mut units = stage(units, ctx, |mut u| {
        if !u.skip {
            if u.tall() {
                let mut all = u.knock.clone();
                for p in std::mem::take(&mut u.knock_pieces) {
                    all.extend(p);
                }
                all.extend(std::mem::take(&mut u.gaps));
                u.fill = all;
            } else {
                let mut all = u.knock.clone();
                all.extend(std::mem::take(&mut u.gaps));
                let all = poly::union_all(all);
                u.fill = poly::difference(u.region.clone(), all, Rule::NonZero);
            }
        }
        u
    })?;
    for (i, u) in units.iter_mut().enumerate() {
        if u.tall() {
            let all = std::mem::take(&mut u.fill);
            let mut bb = Rect::EMPTY;
            for r in &u.strips {
                bb = bb.union(r);
            }
            let (dx, dy) = ((bb.max.x - bb.min.x).max(6) / 6 + 1, (bb.max.y - bb.min.y).max(6) / 6 + 1);
            let mut rects = Vec::with_capacity(36);
            let mut buckets: Vec<Polys> = (0..36).map(|_| Polys::new()).collect();
            for gy in 0..6 {
                for gx in 0..6 {
                    let x0 = bb.min.x + gx * dx;
                    let y0 = bb.min.y + gy * dy;
                    let r = Rect { min: Point::new(x0, y0), max: Point::new((x0 + dx).min(bb.max.x), (y0 + dy).min(bb.max.y)) };
                    if r.min.x <= r.max.x && r.min.y <= r.max.y {
                        rects.push(r);
                    }
                }
            }
            for ring in all.rings() {
                let mut rbb = Rect::EMPTY;
                for p in &ring {
                    rbb.add_point(Point::new(p.x.round() as i64, p.y.round() as i64));
                }
                for (ti, tr) in rects.iter().enumerate() {
                    if rbb.intersects(&tr.inflate(1)) {
                        buckets[ti].extend(Polys::ring(&ring));
                    }
                }
            }
            for (r, b_polys) in rects.into_iter().zip(buckets) {
                diff_tasks.push((i, r, b_polys));
            }
        }
    }
    if !diff_tasks.is_empty() {
        let pieces = par_items(&diff_tasks, ctx, |_, (i, r, all_t), _| {
            let reg_t = poly::intersection(units[*i].region.clone(), Polys::ring(&rect_ring(*r)), Rule::NonZero);
            (*r, poly::difference(reg_t, all_t.clone(), Rule::NonZero))
        })?;
        let mut per_unit: Vec<Vec<(Rect, Polys)>> = vec![Vec::new(); units.len()];
        for ((i, _, _), piece) in diff_tasks.iter().zip(pieces) {
            per_unit[*i].push(piece);
        }
        let merged = tree_merge(per_unit, ctx)?;
        for (u, fill) in units.iter_mut().zip(merged) {
            if u.tall() {
                u.fill = fill;
            }
        }
    }
    // 5. Min width: the opening. A tall zone is planned here and opened strip by strip next
    // (T1.153: the opening was one serial pass of about a second and a half per zone layer).
    let units = stage(units, ctx, |mut u| {
        let half = if u.skip { 0.0 } else { b.zones[u.zi].min_thickness as f64 / 2.0 };
        if half > 0.0 {
            let fill = std::mem::take(&mut u.fill);
            if u.tall() {
                match cleanup::open_plan(fill, half) {
                    Ok(plan) => u.open = Some(plan),
                    Err(plain) => u.fill = plain,
                }
            } else {
                u.fill = cleanup::open_plain(fill, half);
            }
        }
        u
    })?;
    let tasks: Vec<(usize, usize)> = units.iter().enumerate().filter_map(|(i, u)| u.open.as_ref().map(|o| (i, o.strips.len()))).flat_map(|(i, n)| (0..n).map(move |s| (i, s))).collect();
    let pieces = par_items(&tasks, ctx, |_, &(i, s), _| {
        let plan = units[i].open.as_ref().expect("planned");
        (plan.strips[s], cleanup::open_strip(plan, s))
    })?;
    let mut units = units;
    for (&(i, _), piece) in tasks.iter().zip(pieces) {
        units[i].open_pieces.push(piece);
    }
    let pieces: Vec<Vec<(Rect, Polys)>> = units.iter_mut().map(|u| std::mem::take(&mut u.open_pieces)).collect();
    let plans: Vec<Option<&cleanup::OpenStrips>> = units.iter().map(|u| u.open.as_ref()).collect();
    let merged = cleanup::merge_open_tiles(&plans, pieces, ctx)?;
    for (u, fill) in units.iter_mut().zip(merged) {
        if u.open.take().is_some() {
            u.fill = fill;
        }
    }
    // 5.5. Hatched fill (REQ_RTE_142): intersect solid fill with hatch grid, keeping a solid
    // border and solid copper around Full-connected same-net pads.
    let units = stage(units, ctx, |mut u| {
        if !u.skip
            && let Some(style) = hatch::hatch_style(b, &b.zones[u.zi])
        {
            u.fill = hatch::apply_hatch(
                std::mem::take(&mut u.fill),
                &std::mem::take(&mut u.full_pads),
                style,
            );
        }
        u
    })?;
    // 5.6. Zone degassing (REQ_RTE_149): punch a grid of voids in large solid areas away from
    // pad connections.
    let units = stage(units, ctx, |mut u| {
        if !u.skip
            && let Some(degas) = pattern::degassing_style(b, &b.zones[u.zi])
        {
            u.fill = pattern::apply_degassing(
                std::mem::take(&mut u.fill),
                &std::mem::take(&mut u.pad_conns),
                degas,
            );
        }
        u
    })?;
    // 6. Thermal spokes, clipped to the zone region: inside the zone and out of every knockout.
    let units = stage(units, ctx, |mut u| {
        if !u.skip && !u.pad_spokes.is_empty() {
            let (fill, counts) = thermal::apply_spokes(
                std::mem::take(&mut u.pad_spokes),
                &std::mem::take(&mut u.region),
                &std::mem::take(&mut u.knock),
                std::mem::take(&mut u.fill),
                gpu,
            );
            u.fill = fill;
            u.spoke_counts = counts;
        }
        u
    })?;
    // 7. Islands.
    let units = stage(units, ctx, |mut u| {
        if !u.skip {
            u.fill = cleanup::remove_islands_with(idx, &b.zones[u.zi], u.l, std::mem::take(&mut u.fill), gpu);
        }
        u
    })?;
    Ok(units.into_iter().map(|u| (u.fill, u.spoke_counts, u.warnings)).collect())
}

/// The box of a zone's outline rings (empty for a zone with no outline).
fn zone_bounds(z: &Zone) -> Rect {
    let mut zb = Rect::EMPTY;
    for r in &z.outline {
        for p in r {
            zb.add_point(*p);
        }
    }
    zb
}

/// The obstacle ids of every unit of a wave, one list per unit in unit order: the items on the
/// unit's layer that can affect the zone (box meets the zone box grown by the largest clearance),
/// found by the [`gpu_stage::ObstacleCull`] stage. A unit with no outline gets an empty list.
fn cull_wave(b: &Board, idx: &CopperIndex, res: &Resolver, pairs: &[(usize, LayerId)], gpu: Option<&ticad_gpu::Dispatch>) -> Vec<Vec<u32>> {
    let max_clear = res.max_clearance(b).max(5_000_000);
    let mut live = Vec::new();
    let mut queries = Vec::new();
    for (k, &(zi, l)) in pairs.iter().enumerate() {
        let z = &b.zones[zi];
        if z.outline.is_empty() {
            continue;
        }
        live.push(k);
        queries.push(gpu_stage::CullQuery { layer: l, rect: zone_bounds(z).inflate(max_clear) });
    }
    let found = gpu_stage::ObstacleCull { idx }.obstacles(gpu, &queries);
    let mut out = vec![Vec::new(); pairs.len()];
    for (k, ids) in live.into_iter().zip(found) {
        out[k] = ids;
    }
    out
}

/// The first stage of a unit's fill: the outline region and the knockouts, gaps and spokes.
#[allow(clippy::too_many_arguments)]
fn prepare_unit(b: &Board, idx: &CopperIndex, res: &Resolver, conn: Option<&ticad_conn::Connectivity>, zi: usize, l: LayerId, board: Option<&Polys>, done: &[(usize, LayerId, Polys)], span: i64, cull: Option<&[u32]>) -> Unit {
    let z = &b.zones[zi];
    let mut unit = Unit {
        zi,
        l,
        skip: z.outline.is_empty(),
        region: Polys::new(),
        knock: Polys::new(),
        gaps: Polys::new(),
        full_pads: Polys::new(),
        pad_conns: Polys::new(),
        pad_spokes: Vec::new(),
        spoke_counts: Vec::new(),
        strips: Vec::new(),
        knock_rings: Vec::new(),
        knock_split: false,
        knock_pieces: Vec::new(),
        fill: Polys::new(),
        open: None,
        open_pieces: Vec::new(),
        warnings: Vec::new(),
    };
    if unit.skip {
        return unit;
    }
    let rings: Vec<Vec<P>> = z.outline.iter().map(|r| smooth::smooth(&r.iter().map(|p| P::from(*p)).collect::<Vec<_>>(), z.smoothing.as_ref())).collect();
    let mut region = poly::union(Polys::from(rings), Polys::new(), Rule::EvenOdd);
    if let Some(bd) = board {
        region = poly::intersection(region, bd.clone(), Rule::NonZero);
    }
    let zb = zone_bounds(z);
    let max_clear = res.max_clearance(b).max(5_000_000);
    let via_pairs = antipad::via_pairs(b);
    let mut emitted_pairs = std::collections::BTreeSet::new();
    let mut knock = KnockSet::default();
    // Thermal-gap rings: removed from the fill but *not* from the spokes that cross them.
    let mut gaps = Polys::new();
    let mut full_pads = Polys::new();
    let mut pad_conns = Polys::new();
    let hatch_margin = hatch::hatch_style(b, z).map(|s| s.hatch_width as f64);
    let degas_margin = pattern::degassing_style(b, z).map(|d| d.size as f64);
    let mut pad_spokes = Vec::new();
    let zs = zone_subject(zi, z);
    let cull_ids: std::borrow::Cow<[u32]> = match cull {
        Some(c) => std::borrow::Cow::Borrowed(c),
        None => std::borrow::Cow::Owned(idx.query_items(l, &zb.inflate(max_clear))),
    };
    for &j in cull_ids.iter() {
        let it = &idx.items[j as usize];
        if it.fill.is_some() {
            continue;
        }
        let same = !z.net.is_none() && (it.net == z.net || it.has_net(z.net));
        let them = Subject { item: it.item, net: it.net, prims: &it.prims };
        let has_copper = match it.item {
            ItemRef::Via(vi) if b.vias[vi as usize].unused.remove => ticad_conn::copper_on(b, it.item, l, conn),
            ItemRef::Pad { fp, pad } => {
                let p = &b.footprints[fp as usize].pads[pad as usize];
                if p.kind == PadKind::ThruHole && p.unused.remove {
                    ticad_conn::copper_on(b, it.item, l, conn)
                } else {
                    true
                }
            }
            _ => true,
        };
        if it.hole_only {
            if has_copper {
                continue;
            }
            // A same-net via or through-hole pad sitting inside this zone's outline connects to
            // the zone on layer `l` (fills were stripped before `idx` was built, so `idx` marked
            // it `hole_only`); do not knock out a hole-clearance ring around it.
            if same {
                match it.item {
                    ItemRef::Via(vi) if poly::contains(&region, P::from(b.vias[vi as usize].pos)) => {
                        if let Some(m) = hatch_margin {
                            for pr in &it.prims {
                                full_pads.extend(prim_shape(pr, m));
                            }
                        }
                        if let Some(m) = degas_margin {
                            for pr in &it.prims {
                                pad_conns.extend(prim_shape(pr, m));
                            }
                        }
                        continue;
                    }
                    ItemRef::Pad { fp, pad } => {
                        let p = &b.footprints[fp as usize].pads[pad as usize];
                        if poly::contains(&region, P::from(p.pos)) {
                            let prims = if p.padstack.is_per_layer() {
                                ticad_geom::index::pad_prims(&p.on_layer(l))
                            } else {
                                ticad_geom::index::pad_prims(p)
                            };
                            let pad_item = ticad_geom::CopperItem {
                                item: it.item,
                                net: it.net,
                                layers: LayerSet::single(l),
                                prims,
                                fill: None,
                                bbox: it.bbox,
                                hole_only: false,
                                alt_nets: it.alt_nets.clone(),
                            };
                            let pad_them = Subject { item: it.item, net: it.net, prims: &pad_item.prims };
                            if res.resolve_thermal_subject(b, pad_them, zi, l).connection != ZoneConnection::None {
                                if let Some(m) = degas_margin {
                                    for pr in &pad_item.prims {
                                        pad_conns.extend(prim_shape(pr, m));
                                    }
                                }
                                thermal::add_pad_connection(
                                    b,
                                    res,
                                    zi,
                                    z,
                                    l,
                                    fp,
                                    pad,
                                    &pad_item,
                                    pad_them,
                                    &mut knock,
                                    &mut gaps,
                                    &mut pad_spokes,
                                    hatch_margin.map(|m| (&mut full_pads, m)),
                                );
                                continue;
                            }
                        }
                    }
                    _ => {}
                }
            }
            if let ItemRef::Via(vi) = it.item {
                let ap_ctx = antipad::ZoneLayerCtx { b, idx, res, conn, zs, z, l };
                antipad::add_via_knockout(
                    &ap_ctx,
                    vi,
                    true,
                    &it.prims,
                    &via_pairs,
                    &mut emitted_pairs,
                    &mut knock,
                    &mut unit.warnings,
                );
            } else {
                let hc = res.hole_clearance(b, zs, false, them, true, Some(l)).max(z.clearance) as f64;
                for p in &it.prims {
                    knock.add_prim(p, hc);
                }
            }
            continue;
        }
        if !has_copper {
            continue;
        }
        if same {
            match it.item {
                ItemRef::Pad { fp, pad } => {
                    if let Some(m) = degas_margin {
                        for pr in &it.prims {
                            pad_conns.extend(prim_shape(pr, m));
                        }
                    }
                    thermal::add_pad_connection(
                        b,
                        res,
                        zi,
                        z,
                        l,
                        fp,
                        pad,
                        it,
                        them,
                        &mut knock,
                        &mut gaps,
                        &mut pad_spokes,
                        hatch_margin.map(|m| (&mut full_pads, m)),
                    );
                }
                ItemRef::Via(_) => {
                    if let Some(m) = hatch_margin {
                        for pr in &it.prims {
                            full_pads.extend(prim_shape(pr, m));
                        }
                    }
                    if let Some(m) = degas_margin {
                        for pr in &it.prims {
                            pad_conns.extend(prim_shape(pr, m));
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        let c = res.clearance(b, zs, them, Some(l)).max(z.clearance) as f64;
        if let ItemRef::Via(vi) = it.item {
            let ap_ctx = antipad::ZoneLayerCtx { b, idx, res, conn, zs, z, l };
            antipad::add_via_knockout(
                &ap_ctx,
                vi,
                false,
                &it.prims,
                &via_pairs,
                &mut emitted_pairs,
                &mut knock,
                &mut unit.warnings,
            );
            continue;
        }
        if let ItemRef::Pad { fp, pad } = it.item {
            let p = &b.footprints[fp as usize].pads[pad as usize];
            if let Some(s) = p.padstack.anti_pad_on(l) {
                for pr in shape_prims(s, p.pos, p.angle) {
                    knock.add_prim(&pr, 0.0);
                }
                continue;
            }
        }
        // KiCad knocks text out of zones as its bounding box (+ clearance), not glyph by glyph.
        let text_box = match it.item {
            ItemRef::Graphic(gi) => text_bbox(&resolved_graphic(b, None, &b.graphics[gi as usize])),
            ItemRef::FpGraphic { fp, idx } => {
                let f = &b.footprints[fp as usize];
                text_bbox(&resolved_graphic(b, Some(f), &f.graphics[idx as usize]))
            }
            ItemRef::Text(ti) => Some(layout_bbox(&resolved_text(b, None, &b.texts[ti as usize]))),
            _ => None,
        };
        if let Some(bx) = text_box {
            knock.add(poly::offset_ring(&bx, c + knock_margin()));
            continue;
        }
        for pr in &it.prims {
            knock.add_prim(pr, c);
        }
    }
    // NPTH holes: hole clearance.
    for (fi, f) in b.footprints.iter().enumerate() {
        for (pi, p) in f.pads.iter().enumerate() {
            if p.kind != PadKind::NpThruHole {
                continue;
            }
            if let Some(d) = &p.drill {
                let c = p.pos + d.offset.rotated(p.angle);
                let (w, h) = d.size;
                if !zb.inflate(max_clear + w.max(h) / 2).contains(c) {
                    continue;
                }
                // Pad (or footprint) local clearance wins; otherwise the hole clearance.
                let me = Subject { item: ItemRef::Pad { fp: fi as u32, pad: pi as u32 }, net: p.net, prims: &[] };
                let clear = p.effective(f).clearance.unwrap_or_else(|| res.hole_clearance(b, zs, false, me, true, Some(l))) as f64;
                let half = Point::new((w - w.min(h)) / 2, (h - h.min(w)) / 2).rotated(p.angle);
                knock.add_prim(&Prim::Cap { a: P::from(c - half), b: P::from(c + half), r: 0.0 }, w.min(h) as f64 / 2.0 + clear);
            }
        }
    }
    // Zone cut-outs on this layer and keepouts that forbid copper pours on this layer.
    exclude::add_exclusions(b, z, l, &mut knock);
    // Already-filled higher-priority zones of other nets on this layer.
    for (oz, ol, polys) in done {
        let o = &b.zones[*oz];
        if *ol == l && o.net != z.net && o.priority > z.priority {
            // The clearance the rules require between the two zones (netclasses, custom rules,
            // board minimum), not just their local clearances.
            // +1 um: the inflated polygon's arcs are approximated inside the true curve.
            let c = res.clearance(b, zs, zone_subject(*oz, o), Some(l)).max(z.clearance).max(o.clearance) as f64 + 1_000.0;
            knock.add(poly::offset(polys.clone(), c, Join::Round));
        }
    }
    // The strip path keeps only the part of the knockouts inside `zb`. That is enough: `region`
    // (the fill's outline) lies inside `zb`, so the difference and the spoke clip below do not
    // see the dropped part, and `remove_islands` does not use the knockouts.
    let mut strips = strip_rects(zb, span);
    if strips.len() > 1 {
        strips = strip_rects(zb, (span / 4).max(1));
    }
    if strips.len() > 1 {
        (unit.knock_rings, unit.knock_split) = knock.groups();
    } else {
        unit.knock = knock.polys;
    }
    unit.region = region;
    unit.gaps = gaps;
    unit.full_pads = full_pads;
    unit.pad_conns = pad_conns;
    unit.pad_spokes = pad_spokes;
    unit.strips = strips;
    unit
}

/// A group of knockout rings with its vertical extent (lowest and highest y).
type KnockGroup = (f64, f64, Vec<Vec<P>>);

/// Most knockout rings one clip task of a tall zone's strip takes (a group is never split).
const CLIP_CHUNK: usize = 512;

/// The knockout rings of one unit, with the source of each run of rings, so that a tall zone can
/// cut them into groups that are safe to clip apart ([`KnockSet::groups`]).
#[derive(Default)]
pub(crate) struct KnockSet {
    polys: Polys,
    /// `(end, clean)` for each source, in order: the source's rings end at ring `end`. A clean
    /// source is Clipper output or a generated circle: its outer rings are positive, simple, and
    /// its holes lie inside them. Other sources are rings as found in the board (any orientation).
    srcs: Vec<(usize, bool)>,
}

impl KnockSet {
    /// The rings of a Clipper result (or of a generated circle).
    pub(crate) fn add(&mut self, p: Polys) {
        self.polys.extend(p);
        self.srcs.push((self.polys.len(), true));
    }

    /// One ring as found in the board.
    pub(crate) fn add_raw(&mut self, ring: &[P]) {
        self.polys.push_ring(ring);
        self.srcs.push((self.polys.len(), false));
    }

    /// [`prim_shape`]`(p, extra)`: a polygon prim that is not inflated is the board's own ring.
    pub(crate) fn add_prim(&mut self, p: &Prim, extra: f64) {
        match p {
            Prim::Poly { pts } if extra <= 0.0 => self.add_raw(pts),
            _ => self.add(prim_shape(p, extra)),
        }
    }

    /// The rings in groups, in source order, and whether the groups may be clipped apart. The
    /// union of the non-zero clips of a split of the rings equals the non-zero clip of all of them
    /// when the winding number of every part of the split is never negative. So a group is a
    /// single positive simple ring, or an outer ring of a Clipper result with the holes inside it
    /// (a hole clipped without its outer would knock out the hole: T1.158 review). A negative or
    /// self-crossing ring from the board, or a hole of a Clipper result left without an outer,
    /// makes the split unsafe (`false`): the strip then clips all its rings in one task.
    fn groups(self) -> (Vec<KnockGroup>, bool) {
        let mut rings = self.polys.rings().into_iter();
        let mut out: Vec<KnockGroup> = Vec::new();
        let mut split = true;
        let mut start = 0;
        let push = |rs: Vec<Vec<P>>, out: &mut Vec<KnockGroup>| {
            let (lo, hi) = rs.iter().flatten().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p.y), hi.max(p.y)));
            out.push((lo, hi, rs));
        };
        for &(end, clean) in &self.srcs {
            let src: Vec<Vec<P>> = rings.by_ref().take(end - start).collect();
            start = end;
            if !clean {
                for r in src {
                    split &= poly::ring_area(&r) > 0.0 && ring_simple(&r);
                    push(vec![r], &mut out);
                }
            } else if src.iter().all(|r| poly::ring_area(r) >= 0.0) {
                for r in src {
                    push(vec![r], &mut out);
                }
            } else {
                let n = src.len();
                let src = Polys::from(src);
                let isl = poly::islands(&src);
                let kept: usize = isl.iter().map(|(_, hs)| 1 + hs.len()).sum();
                if kept != n {
                    split = false;
                    push(src.rings(), &mut out);
                    continue;
                }
                for (o, hs) in isl {
                    let mut g = Vec::with_capacity(1 + hs.len());
                    g.push(o);
                    g.extend(hs);
                    push(g, &mut out);
                }
            }
        }
        (out, split)
    }
}

/// Is the closed ring `pts` simple (no two non-adjacent edges meet)? Rings over 512 vertices
/// count as not simple: the check is quadratic, and the answer only gates a speed-up.
fn ring_simple(pts: &[P]) -> bool {
    let n = pts.len();
    if !(3..=512).contains(&n) {
        return false;
    }
    for i in 0..n {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        for j in i + 2..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            if ticad_geom::prim::seg_intersect(a, b, pts[j], pts[(j + 1) % n]) {
                return false;
            }
        }
    }
    true
}

/// The clip tasks of strip `s` of a tall zone: the indices of the knockout groups whose extent
/// overlaps it, in chunks of about [`CLIP_CHUNK`] rings (whole groups), or in one chunk when the
/// groups must not be clipped apart.
fn knock_chunks(groups: &[KnockGroup], split: bool, s: &Rect) -> Vec<Vec<usize>> {
    let (y0, y1) = (s.min.y as f64, s.max.y as f64);
    let mut out: Vec<Vec<usize>> = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    let mut n = 0;
    for (gi, (lo, hi, rs)) in groups.iter().enumerate() {
        if *hi < y0 || *lo > y1 {
            continue;
        }
        cur.push(gi);
        n += rs.len();
        if split && n >= CLIP_CHUNK {
            out.push(std::mem::take(&mut cur));
            n = 0;
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// The part of the knockout groups `ids` inside strip `s`.
fn clip_groups(groups: &[KnockGroup], ids: &[usize], s: &Rect) -> Polys {
    let near: Vec<Vec<P>> = ids.iter().flat_map(|&gi| groups[gi].2.iter().cloned()).collect();
    poly::intersection(Polys::from(near), Polys::ring(&rect_ring(*s)), Rule::NonZero)
}

/// The rings of `p` with their vertical extents (lowest and highest y), computed once before a fan-out.
fn ring_extents(p: Polys) -> Vec<(f64, f64, Vec<P>)> {
    p.rings()
        .into_iter()
        .map(|r| {
            let (lo, hi) = r.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p.y), hi.max(p.y)));
            (lo, hi, r)
        })
        .collect()
}

/// The part of the knockout `rings` inside strip `s` (clipping only the rings whose vertical
/// extent overlaps it), and the number of rings handed to the strip.
fn clip_strip(rings: &[(f64, f64, Vec<P>)], s: &Rect) -> (Polys, usize) {
    let (y0, y1) = (s.min.y as f64, s.max.y as f64);
    let near: Vec<Vec<P>> = rings.iter().filter(|(lo, hi, _)| *hi >= y0 && *lo <= y1).map(|(_, _, r)| r.clone()).collect();
    if near.is_empty() {
        return (Polys::new(), 0);
    }
    let n = near.len();
    (poly::intersection(Polys::from(near), Polys::ring(&rect_ring(*s)), Rule::NonZero), n)
}

/// The strips of `zb` in order: horizontal bands of height `span`, bottom to top. Adjacent strips
/// share their edge, and the strips cover `zb` exactly. A zone no taller than `span` gives one strip.
pub fn strip_rects(zb: Rect, span: i64) -> Vec<Rect> {
    if zb.is_empty() || span <= 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut y = zb.min.y;
    while y < zb.max.y {
        let y1 = y.saturating_add(span).min(zb.max.y);
        out.push(Rect { min: ticad_model::Point::new(zb.min.x, y), max: ticad_model::Point::new(zb.max.x, y1) });
        y = y1;
    }
    out
}

/// The four corners of `r` as a ring.
pub(crate) fn rect_ring(r: Rect) -> Vec<P> {
    vec![
        P::new(r.min.x as f64, r.min.y as f64),
        P::new(r.max.x as f64, r.min.y as f64),
        P::new(r.max.x as f64, r.max.y as f64),
        P::new(r.min.x as f64, r.max.y as f64),
    ]
}

/// Union of a knockout set, computed strip by strip (REQ_UI_293). The result is the part of the
/// knockouts inside the strips, so when the strips cover a zone's bounding box it equals
/// `union_all(knock)` inside that box, and outside the box it is empty. Each strip clips only the
/// rings whose vertical extent overlaps it, in parallel; the clipped pieces are concatenated in
/// strip order and unioned once, so the result does not depend on task timing.
pub fn union_in_strips(knock: Polys, strips: &[Rect]) -> Polys {
    union_strips_core(knock, strips, &NoCtx).expect("NoCtx never cancels").0
}

/// `union_in_strips`, and the number of knockout rings handed to the strips in total (the work
/// count: each ring is handed to every strip its extent overlaps).
pub fn union_in_strips_counted(knock: Polys, strips: &[Rect]) -> (Polys, usize) {
    union_strips_core(knock, strips, &NoCtx).expect("NoCtx never cancels")
}

fn union_strips_core(knock: Polys, strips: &[Rect], ctx: &dyn TaskCtx) -> Result<(Polys, usize), Cancelled> {
    let rings = ring_extents(knock);
    let parts: Vec<(Polys, usize)> = par_items(strips, ctx, |_, s, _| clip_strip(&rings, s))?;
    let mut joined = Polys::new();
    let mut work = 0;
    for (piece, n) in parts {
        work += n;
        joined.extend(piece);
    }
    Ok((poly::union_all(joined), work))
}

fn text_bbox(g: &Graphic) -> Option<Vec<P>> {
    if let GraphicGeom::Text { item, .. } = &g.geom {
        return Some(layout_bbox(item));
    }
    None
}

/// The bounding box corners of a text's layout (pen included, rotated), as the zone sees them.
fn layout_bbox(t: &ticad_model::annot::TextItem) -> Vec<P> {
    t.layout(Point::ZERO, 0.0).bbox.iter().map(|p| P::from(*p)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) const MM: f64 = 1_000_000.0;

    pub(super) fn area(p: &Polys) -> f64 {
        p.rings().iter().map(|r| poly::ring_area(r)).sum()
    }

    /// Area where `a` and `b` differ.
    fn xor_area(a: &Polys, b: &Polys) -> f64 {
        let x = poly::union(poly::difference(a.clone(), b.clone(), Rule::NonZero), poly::difference(b.clone(), a.clone(), Rule::NonZero), Rule::NonZero);
        x.rings().iter().map(|r| poly::ring_area(r).abs()).sum()
    }

    /// A 100 x 10 mm higher-priority fill with 125 x 12 square holes, inflated by a clearance as
    /// `prepare_unit` does: one outer ring and 1500 holes.
    fn holed_offset() -> Polys {
        let sq = |x0: f64, y0: f64, s: f64| vec![P::new(x0, y0), P::new(x0 + s, y0), P::new(x0 + s, y0 + s), P::new(x0, y0 + s)];
        let mut p = Polys::ring(&[P::new(0.0, 0.0), P::new(100.0 * MM, 0.0), P::new(100.0 * MM, 10.0 * MM), P::new(0.0, 10.0 * MM)]);
        for gy in 0..12 {
            for gx in 0..125 {
                let mut h = sq(0.15 * MM + gx as f64 * 0.8 * MM, 0.2 * MM + gy as f64 * 0.8 * MM, 0.5 * MM);
                h.reverse();
                p.push_ring(&h);
            }
        }
        poly::offset(poly::union_all(p), 0.1 * MM, Join::Round)
    }

    /// A knockout set with 300 pad circles, the holed fill, then 300 more circles: well over
    /// `CLIP_CHUNK` rings, with the fill's outer and holes straddling a chunk boundary of the
    /// plain ring order.
    fn knock_set() -> KnockSet {
        let mut k = KnockSet::default();
        let circles = |k: &mut KnockSet, seed: u64| {
            for i in 0..300u64 {
                let h = (i + seed).wrapping_mul(0x9e3779b97f4a7c15);
                let (x, y) = ((h % 1000) as f64 * 0.1 * MM, ((h >> 20) % 100) as f64 * 0.1 * MM);
                let c = P::new(x, y);
                k.add_prim(&Prim::Cap { a: c, b: c, r: 0.0 }, 0.15 * MM);
            }
        };
        circles(&mut k, 0);
        k.add(holed_offset());
        circles(&mut k, 7_000);
        k
    }

    // T1.158 review: a hole of a higher-priority fill clipped in another chunk than its outer
    // knocked out the lower-priority zone's fill inside the hole.
    #[test]
    fn knock_chunks_keep_holes_with_their_outer() {
        let k = knock_set();
        let flat = k.polys.rings();
        assert!(flat.len() > 3 * CLIP_CHUNK, "{} rings", flat.len());
        let strip = Rect { min: Point::new(-1_000_000, 2_000_000), max: Point::new(101_000_000, 6_000_000) };
        let all: Vec<(f64, f64, Vec<P>)> = ring_extents(k.polys.clone());
        let (whole, n) = clip_strip(&all, &strip);
        assert!(n > CLIP_CHUNK, "{n} rings in the strip");
        let whole = poly::union_all(whole);

        let (groups, split) = k.groups();
        assert!(split, "the knockouts are Clipper output and circles: safe to split");
        let chunks = knock_chunks(&groups, split, &strip);
        assert!(chunks.len() > 1, "the strip is clipped in {} chunks", chunks.len());
        let mut joined = Polys::new();
        for c in &chunks {
            joined.extend(clip_groups(&groups, c, &strip));
        }
        let chunked = poly::union_all(joined);
        let a = area(&whole);
        assert!(xor_area(&chunked, &whole) <= a * 1e-9, "chunked knockouts differ from the unchunked clip");

        // The plain ring chunking (the bug) loses the holes that land in a chunk of their own.
        let mut naive = Polys::new();
        for c in all.chunks(CLIP_CHUNK) {
            naive.extend(clip_strip(c, &strip).0);
        }
        assert!(xor_area(&poly::union_all(naive), &whole) > 0.5 * MM * MM, "the test must catch a split hole");
    }

    #[test]
    fn knock_groups_unsafe_for_clockwise_board_rings() {
        let mut k = KnockSet::default();
        let ring = vec![P::new(0.0, 0.0), P::new(MM, 0.0), P::new(MM, MM), P::new(0.0, MM)];
        k.add_raw(&ring);
        assert!(k.groups().1, "a counter-clockwise square is safe");
        let mut k = KnockSet::default();
        k.add_raw(&ring.iter().rev().copied().collect::<Vec<_>>());
        let (groups, split) = k.groups();
        assert!(!split, "a clockwise ring must not be clipped apart from the rest");
        let strip = Rect { min: Point::new(-10, -10), max: Point::new(2_000_000, 2_000_000) };
        assert_eq!(knock_chunks(&groups, split, &strip).len(), 1);
        let mut k = KnockSet::default();
        k.add_raw(&[P::new(0.0, 0.0), P::new(MM, MM), P::new(MM, 0.0), P::new(0.0, MM)]);
        assert!(!k.groups().1, "a self-crossing ring is not safe");
    }

    /// A fill above `SIMPLIFY_ABOVE` vertices: a 24 x 15 mm rectangle less 600 pairs of
    /// overlapping circles (the knockouts of via pairs). The opening rounds the cusps where two
    /// circles meet, so the fill has both convex arcs and concave runs around the knockouts.
    pub(super) fn big_holed_fill() -> (Polys, Polys) {
        let circle = |cx: f64, cy: f64, r: f64| -> Vec<P> { (0..24).map(|k| { let a = k as f64 * std::f64::consts::TAU / 24.0; P::new((cx + r * a.cos()).round(), (cy + r * a.sin()).round()) }).collect() };
        let mut knock = Polys::new();
        for gy in 0..25 {
            for gx in 0..24 {
                let (x, y) = (0.5 * MM + gx as f64 * MM, 0.4 * MM + gy as f64 * 0.6 * MM + (gx % 3) as f64 * 1_000.0);
                knock.push_ring(&circle(x, y, 0.2 * MM));
                knock.push_ring(&circle(x + 0.3 * MM, y, 0.2 * MM));
            }
        }
        let knock = poly::union_all(knock);
        let region = Polys::ring(&[P::new(0.0, 0.0), P::new(24.0 * MM, 0.0), P::new(24.0 * MM, 15.0 * MM), P::new(0.0, 15.0 * MM)]);
        (poly::difference(region, knock.clone(), Rule::NonZero), knock)
    }

    /// Each ring without repeated or collinear vertices, starting at its least vertex; the rings
    /// sorted. Two sets with the same normal form are the same rings.
    pub(super) fn normal_rings(p: &Polys) -> Vec<Vec<(i64, i64)>> {
        let mut out: Vec<Vec<(i64, i64)>> = Vec::new();
        for r in p.rings() {
            let mut v: Vec<(i64, i64)> = r.iter().map(|q| (q.x as i64, q.y as i64)).collect();
            v.dedup();
            while v.len() > 1 && v.first() == v.last() {
                v.pop();
            }
            loop {
                let n = v.len();
                let drop = (0..n).find(|&i| {
                    let (a, b, c) = (v[(i + n - 1) % n], v[i], v[(i + 1) % n]);
                    (b.0 - a.0) as i128 * (c.1 - b.1) as i128 - (b.1 - a.1) as i128 * (c.0 - b.0) as i128 == 0
                });
                match drop {
                    Some(i) if n > 3 => {
                        v.remove(i);
                    }
                    _ => break,
                }
            }
            let start = (0..v.len()).min_by_key(|&i| v[i]).unwrap_or(0);
            v.rotate_left(start);
            out.push(v);
        }
        out.sort();
        out
    }
}
