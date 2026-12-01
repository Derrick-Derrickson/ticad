//! Native zone filler (Clipper2 polygon booleans, integer nanometres).
//!
//! Per zone and layer: outline ∩ board (inset by edge clearance) − knockouts (other-net
//! copper inflated by resolved clearance, holes, keepouts, higher-priority zones) − thermal
//! gaps + spokes, then island removal and min-width opening; results are fractured into
//! single outlines (KiCad's `filled_polygon` form).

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
fn prim_shape(p: &Prim, extra: f64) -> Polys {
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
fn shape_prims(s: &LayerShape, pos: Point, angle: f64) -> Vec<Prim> {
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

/// The anti-pad of the pad or via `item` on `l`, as copper prims, when the padstack sets one.
fn anti_pad_prims(b: &Board, item: ItemRef, l: LayerId) -> Option<Vec<Prim>> {
    match item {
        ItemRef::Pad { fp, pad } => {
            let p = &b.footprints[fp as usize].pads[pad as usize];
            p.padstack.anti_pad_on(l).map(|s| shape_prims(s, p.pos, p.angle))
        }
        ItemRef::Via(i) => {
            let v = &b.vias[i as usize];
            v.padstack.anti_pad_on(l).map(|s| shape_prims(s, v.pos, 0.0))
        }
        _ => None,
    }
}

/// Outward margin on knockouts (KiCad: polygonisation error is placed outside clearances).
fn knock_margin() -> f64 {
    std::env::var("TICAD_KNOCK_MARGIN").ok().and_then(|v| v.parse().ok()).unwrap_or(MAX_ERR)
}

fn circle_segments(r: f64) -> usize {
    if r <= MAX_ERR {
        return 8;
    }
    ((std::f64::consts::TAU / (2.0 * (1.0 - MAX_ERR / r).acos())).ceil() as usize).clamp(8, 360)
}

/// Board outline polygon(s) from Edge.Cuts.
fn board_region(b: &Board) -> Option<Polys> {
    let outline = ticad_route_outline(b)?;
    Some(Polys::ring(&outline))
}

// The outline chainer lives in ticad-route; duplicate its small logic here to avoid a dependency
// cycle (route depends on core, not on zone).
fn ticad_route_outline(b: &Board) -> Option<Vec<P>> {
    let edges = ticad_drc::edge_prims(b);
    let mut segs: Vec<(P, P)> = Vec::new();
    for e in &edges {
        match e {
            Prim::Cap { a, b, .. } => segs.push((*a, *b)),
            Prim::Arc { .. } => {
                let c = e.arc_c().unwrap();
                let n = ((c.sweep.abs() * c.r / 100_000.0).ceil() as usize).clamp(2, 256);
                for i in 0..n {
                    segs.push((c.point(i as f64 / n as f64), c.point((i + 1) as f64 / n as f64)));
                }
            }
            _ => {}
        }
    }
    if segs.len() < 3 {
        return None;
    }
    let close = |p: P, q: P| (p.x - q.x).abs() < 10_000.0 && (p.y - q.y).abs() < 10_000.0;
    let mut best: Option<Vec<P>> = None;
    for start in 0..segs.len().min(64) {
        let mut used = vec![false; segs.len()];
        let mut pts = vec![segs[start].0, segs[start].1];
        used[start] = true;
        let ok = loop {
            let last = *pts.last().unwrap();
            if close(last, pts[0]) && pts.len() > 3 {
                pts.pop();
                break true;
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
                break false;
            };
            used[i] = true;
            pts.push(if rev { segs[i].0 } else { segs[i].1 });
        };
        if ok {
            let a = |v: &Vec<P>| {
                let n = v.len();
                (0..n).map(|i| v[i].cross(v[(i + 1) % n])).sum::<f64>().abs()
            };
            if best.as_ref().is_none_or(|bp| a(bp) < a(&pts)) {
                best = Some(pts);
            }
        }
    }
    best
}

#[derive(Debug, Clone, Default)]
pub struct FillStats {
    pub zones: usize,
    pub polygons: usize,
}

fn effective_connection(z: &Zone, f: &Footprint, p: &Pad) -> ZoneConnection {
    let c = p.effective(f).zone_connect.unwrap_or(z.pad_connection);
    match c {
        ZoneConnection::ThtThermal => {
            if p.kind == PadKind::ThruHole {
                ZoneConnection::Thermal
            } else {
                ZoneConnection::Full
            }
        }
        c => c,
    }
}

/// Fill every (non-keepout) zone of the board; returns new fills per zone index.
pub fn fill_all(b: &Board) -> (Vec<Vec<(LayerId, Vec<Point>)>>, FillStats) {
    fill_all_with_span(b, STRIP_SPAN)
}

/// `fill_all` with the strip span given: zones whose bounding box is taller than `span` merge
/// their knockouts strip by strip. `i64::MAX` never splits, which is the unsplit reference.
pub fn fill_all_with_span(orig: &Board, span: i64) -> (Vec<Vec<(LayerId, Vec<Point>)>>, FillStats) {
    fill_all_core(orig, span, &NoCtx).expect("no cancellation")
}

/// `fill_all` with its work run through `ctx`: every stage of a (zone, layer) fill, and each strip
/// of a tall one, is its own task of the scope, so a scheduler's higher class waits for one small
/// task and never for a whole zone layer (ARCH_CORE_004, T1.158). The output is the one `fill_all`
/// gives. Returns `Err(Cancelled)` if the context cancels the fill before every task ran.
pub fn fill_all_in(orig: &Board, ctx: &dyn TaskCtx) -> Result<(Vec<Vec<(LayerId, Vec<Point>)>>, FillStats), Cancelled> {
    fill_all_core(orig, STRIP_SPAN, ctx)
}

/// `fill_all_in` with the strip span given (see [`fill_all_with_span`]).
pub fn fill_all_in_with_span(orig: &Board, span: i64, ctx: &dyn TaskCtx) -> Result<(Vec<Vec<(LayerId, Vec<Point>)>>, FillStats), Cancelled> {
    fill_all_core(orig, span, ctx)
}

fn fill_all_core(orig: &Board, span: i64, ctx: &dyn TaskCtx) -> Result<(Vec<Vec<(LayerId, Vec<Point>)>>, FillStats), Cancelled> {
    // Footprint keep-outs take part as zones of a board view (REQ_LIB_045); the view's extra
    // entries have no fill of their own here, so the output is cut back to the board's zones.
    // Limitation (follow-up): copper zones inside a footprint are read and kept but not filled;
    // their fills would need a footprint-frame home and write-back here. Only keep-outs act.
    // The serial stretches of setup: under a scheduler each is one task of the job's scope.
    let view = one_task(ctx, || orig.with_footprint_keepouts())?;
    let b: &Board = &view;
    let idx = one_task(ctx, || CopperIndex::build(&strip_fills(b)))?;
    // Every obstacle is a candidate of some zone: the whole table is primed before the fills.
    let res = one_task(ctx, || {
        let mut res = Resolver::new(b);
        res.prime_items(b, &idx, &(0..idx.items.len() as u32).collect::<Vec<_>>());
        res
    })?;
    let (board_inset, order) = one_task(ctx, || {
        let board = board_region(b);
        let edge_clear = b.rules.min_copper_edge_clearance as f64;
        let board_inset = board.as_ref().map(|r| poly::offset(r.clone(), -edge_clear, Join::Round));
        // Higher priority first; other-net zones of higher priority are knocked out.
        let mut order: Vec<usize> = (0..b.zones.len()).filter(|&i| b.zones[i].keepout.is_none()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(b.zones[i].priority));
        (board_inset, order)
    })?;
    // Zones are filled priority wave by priority wave. The unit of work is one (zone, layer)
    // pair; a wave's pairs run in parallel and see only the fills of earlier waves.
    let mut done: Vec<(usize, LayerId, Polys)> = Vec::new();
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
        let results = fill_wave(b, &idx, &res, &units, board_inset.as_ref(), &done, span, ctx)?;
        done.extend(results.into_iter().zip(&units).map(|(p, &(zi, l))| (zi, l, p)));
    }
    // Each (zone, layer) result is fractured by its own task; they are added in wave order.
    let fractured: Vec<Vec<Vec<Point>>> = par_items(&done, ctx, |_, (_, _, polys), _| {
        poly::fracture(polys).into_iter().map(|outline| outline.into_iter().map(|p| Point::new(p.x.round() as i64, p.y.round() as i64)).collect()).collect()
    })?;
    let zones_len = orig.zones.len();
    let total_zones = b.zones.len();
    one_task(ctx, move || {
        let mut out: Vec<Vec<(LayerId, Vec<Point>)>> = vec![Vec::new(); total_zones];
        let mut stats = FillStats::default();
        for ((zi, l, _), outlines) in done.iter().zip(fractured) {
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

fn zone_subject(zi: usize, z: &Zone) -> Subject<'static> {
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
    spokes: Polys,
    strips: Vec<Rect>,
    /// The knockout rings with their vertical extents, kept for the strips of a tall zone.
    knock_rings: Vec<(f64, f64, Vec<P>)>,
    knock_pieces: Vec<Polys>,
    fill: Polys,
    open: Option<OpenStrips>,
    open_pieces: Vec<Polys>,
}

impl Unit {
    fn tall(&self) -> bool {
        !self.skip && self.strips.len() > 1
    }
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
fn fill_wave(b: &Board, idx: &CopperIndex, res: &Resolver, pairs: &[(usize, LayerId)], board: Option<&Polys>, done: &[(usize, LayerId, Polys)], span: i64, ctx: &dyn TaskCtx) -> Result<Vec<Polys>, Cancelled> {
    // 1. The knockouts, gaps and spokes of each unit (the strips of a tall zone are cut here).
    let units: Vec<Unit> = par_items(pairs, ctx, |_, &(zi, l), _| prepare_unit(b, idx, res, zi, l, board, done, span))?;
    // 2. Knockout strips of the tall zones, one task each, over all units.
    let tasks: Vec<(usize, usize)> = units.iter().enumerate().filter(|(_, u)| u.tall()).flat_map(|(i, u)| (0..u.strips.len()).map(move |s| (i, s))).collect();
    let pieces = par_items(&tasks, ctx, |_, &(i, s), _| clip_strip(&units[i].knock_rings, &units[i].strips[s]).0)?;
    let mut units = units;
    for (&(i, _), piece) in tasks.iter().zip(pieces) {
        units[i].knock_pieces.push(piece);
    }
    // 3. The union of the knockouts.
    let units = stage(units, ctx, |mut u| {
        if !u.skip {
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
        u
    })?;
    // 4. The fill: the region less the knockouts and the thermal gaps.
    let units = stage(units, ctx, |mut u| {
        if !u.skip {
            let mut all = u.knock.clone();
            all.extend(std::mem::take(&mut u.gaps));
            let all = poly::union_all(all);
            u.fill = poly::difference(u.region.clone(), all, Rule::NonZero);
        }
        u
    })?;
    // 5. Min width: the opening. A tall zone is planned here and opened strip by strip next
    // (T1.153: the opening was one serial pass of about a second and a half per zone layer).
    let units = stage(units, ctx, |mut u| {
        let half = if u.skip { 0.0 } else { b.zones[u.zi].min_thickness as f64 / 2.0 };
        if half > 0.0 {
            let fill = std::mem::take(&mut u.fill);
            if u.tall() {
                match open_plan(fill, half) {
                    Ok(plan) => u.open = Some(plan),
                    Err(plain) => u.fill = plain,
                }
            } else {
                let d = poly::offset(fill, -half, Join::Round);
                u.fill = poly::offset(d, half, Join::Round);
            }
        }
        u
    })?;
    let tasks: Vec<(usize, usize)> = units.iter().enumerate().filter_map(|(i, u)| u.open.as_ref().map(|o| (i, o.strips.len()))).flat_map(|(i, n)| (0..n).map(move |s| (i, s))).collect();
    let pieces = par_items(&tasks, ctx, |_, &(i, s), _| open_strip(units[i].open.as_ref().expect("planned"), s))?;
    let mut units = units;
    for (&(i, _), piece) in tasks.iter().zip(pieces) {
        units[i].open_pieces.push(piece);
    }
    let units = stage(units, ctx, |mut u| {
        if u.open.take().is_some() {
            let mut all = Polys::new();
            for p in std::mem::take(&mut u.open_pieces) {
                all.extend(p);
            }
            u.fill = poly::union_all(all);
        }
        u
    })?;
    // 6. Thermal spokes, clipped to the zone region: inside the zone and out of every knockout.
    let units = stage(units, ctx, |mut u| {
        if !u.skip && !u.spokes.is_empty() {
            let s = poly::intersection(poly::union_all(std::mem::take(&mut u.spokes)), std::mem::take(&mut u.region), Rule::NonZero);
            let s = poly::difference(s, std::mem::take(&mut u.knock), Rule::NonZero);
            u.fill = poly::union(std::mem::take(&mut u.fill), s, Rule::NonZero);
        }
        u
    })?;
    // 7. Islands.
    let units = stage(units, ctx, |mut u| {
        if !u.skip && b.zones[u.zi].island_removal != 1 {
            u.fill = remove_islands(b, idx, &b.zones[u.zi], u.l, std::mem::take(&mut u.fill));
        }
        u
    })?;
    Ok(units.into_iter().map(|u| u.fill).collect())
}

/// The first stage of a unit's fill: the outline region and the knockouts, gaps and spokes.
#[allow(clippy::too_many_arguments)]
fn prepare_unit(b: &Board, idx: &CopperIndex, res: &Resolver, zi: usize, l: LayerId, board: Option<&Polys>, done: &[(usize, LayerId, Polys)], span: i64) -> Unit {
    let z = &b.zones[zi];
    let mut unit = Unit {
        zi,
        l,
        skip: z.outline.is_empty(),
        region: Polys::new(),
        knock: Polys::new(),
        gaps: Polys::new(),
        spokes: Polys::new(),
        strips: Vec::new(),
        knock_rings: Vec::new(),
        knock_pieces: Vec::new(),
        fill: Polys::new(),
        open: None,
        open_pieces: Vec::new(),
    };
    if unit.skip {
        return unit;
    }
    let rings: Vec<Vec<P>> = z.outline.iter().map(|r| smooth(&r.iter().map(|p| P::from(*p)).collect::<Vec<_>>(), z.smoothing.as_ref())).collect();
    let mut region = poly::union(Polys::from(rings), Polys::new(), Rule::EvenOdd);
    if let Some(bd) = board {
        region = poly::intersection(region, bd.clone(), Rule::NonZero);
    }
    let mut zb = Rect::EMPTY;
    for r in &z.outline {
        for p in r {
            zb.add_point(*p);
        }
    }
    let max_clear = res.max_clearance(b).max(5_000_000);
    let mut knock = Polys::new();
    // Thermal-gap rings: removed from the fill but *not* from the spokes that cross them.
    let mut gaps = Polys::new();
    let mut spokes = Polys::new();
    let zs = zone_subject(zi, z);
    for j in idx.query_items(l, &zb.inflate(max_clear)) {
        let it = &idx.items[j as usize];
        if it.fill.is_some() {
            continue;
        }
        let same = !z.net.is_none() && (it.net == z.net || it.has_net(z.net));
        let them = Subject { item: it.item, net: it.net, prims: &it.prims };
        if it.hole_only {
            let hc = res.hole_clearance(b, zs, false, them, true, Some(l)).max(z.clearance) as f64;
            for p in &it.prims {
                knock.extend(prim_shape(p, hc));
            }
            continue;
        }
        if same {
            if let ItemRef::Pad { fp, pad } = it.item {
                let f = &b.footprints[fp as usize];
                let p = &f.pads[pad as usize];
                match effective_connection(z, f, p) {
                    ZoneConnection::Full => {}
                    ZoneConnection::None => {
                        let c = res.clearance(b, zs, them, Some(l)).max(z.clearance) as f64;
                        for pr in &it.prims {
                            knock.extend(prim_shape(pr, c));
                        }
                    }
                    _ => {
                        // Pad values where set, else the zone's (the resolver's one thermal rule).
                        let t = ticad_rules::Resolver::thermal(b, fp, pad, z);
                        let gap = t.gap as f64;
                        let spoke_w = t.bridge_width.max(z.min_thickness) as f64;
                        let thermal = p.padstack.thermal_on(l);
                        match thermal {
                            // A thermal shape is the whole cut-out: no rule gap is added to it.
                            Some(s) => {
                                for pr in &shape_prims(s, p.pos, p.angle) {
                                    gaps.extend(prim_shape(pr, 0.0));
                                }
                            }
                            None => {
                                for pr in &it.prims {
                                    gaps.extend(prim_shape(pr, gap));
                                }
                            }
                        }
                        let ang = t.bridge_angle;
                        let mut reach = (p.size.0.max(p.size.1) as f64) / 2.0 + gap + z.min_thickness as f64 * 2.0;
                        if let Some(s) = thermal {
                            // The spokes must end beyond the cut-out in every direction: its half diagonal, plus the margin.
                            let (w, h) = (s.size.0 as f64, s.size.1 as f64);
                            reach = reach.max((w * w + h * h).sqrt() / 2.0 + z.min_thickness as f64 * 2.0);
                        }
                        for k in 0..4 {
                            let a = (p.angle + ang + 90.0 * k as f64).to_radians();
                            let (dx, dy) = (a.cos(), -a.sin());
                            let c = P::from(p.pos);
                            let e = P::new(c.x + dx * reach, c.y + dy * reach);
                            spokes.extend(poly::stroke(&[c, e], spoke_w / 2.0, Join::Square, End::Butt));
                        }
                    }
                }
            }
            continue;
        }
        let c = res.clearance(b, zs, them, Some(l)).max(z.clearance) as f64;
        // An anti-pad replaces the copper inflated by the rule clearance.
        if let Some(ap) = anti_pad_prims(b, it.item, l) {
            for pr in &ap {
                knock.extend(prim_shape(pr, 0.0));
            }
            continue;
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
            knock.extend(poly::offset_ring(&bx, c + knock_margin()));
            continue;
        }
        for pr in &it.prims {
            knock.extend(prim_shape(pr, c));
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
                if !zb.inflate(max_clear).contains(c) {
                    continue;
                }
                // Pad (or footprint) local clearance wins; otherwise the hole clearance.
                let me = Subject { item: ItemRef::Pad { fp: fi as u32, pad: pi as u32 }, net: p.net, prims: &[] };
                let r = d.size.0.min(d.size.1) as f64 / 2.0 + p.effective(f).clearance.unwrap_or_else(|| res.hole_clearance(b, zs, false, me, true, Some(l))) as f64;
                knock.extend(prim_shape(&Prim::Cap { a: P::from(c), b: P::from(c), r: 0.0 }, r));
            }
        }
    }
    // Keepouts that forbid copper pours on this layer.
    for kz in &b.zones {
        if let Some(k) = &kz.keepout {
            if k.copperpour && kz.layers.contains(l) {
                for r in &kz.outline {
                    knock.push_ring(&r.iter().map(|p| P::from(*p)).collect::<Vec<_>>());
                }
            }
        }
    }
    // Already-filled higher-priority zones of other nets on this layer.
    for (oz, ol, polys) in done {
        let o = &b.zones[*oz];
        if *ol == l && o.net != z.net {
            // The clearance the rules require between the two zones (netclasses, custom rules,
            // board minimum), not just their local clearances.
            // +1 um: the inflated polygon's arcs are approximated inside the true curve.
            let c = res.clearance(b, zs, zone_subject(*oz, o), Some(l)).max(z.clearance).max(o.clearance) as f64 + 1_000.0;
            knock.extend(poly::offset(polys.clone(), c, Join::Round));
        }
    }
    // The strip path keeps only the part of the knockouts inside `zb`. That is enough: `region`
    // (the fill's outline) lies inside `zb`, so the difference and the spoke clip below do not
    // see the dropped part, and `remove_islands` does not use the knockouts.
    let strips = strip_rects(zb, span);
    if strips.len() > 1 {
        unit.knock_rings = ring_extents(std::mem::take(&mut knock));
    } else {
        unit.knock = knock;
    }
    unit.region = region;
    unit.gaps = gaps;
    unit.spokes = spokes;
    unit.strips = strips;
    unit
}

/// Most vertices of the fill that one strip of [`open_in_strips`] is meant to take.
const OPEN_STRIP_VERTICES: usize = 8000;
/// Most strips [`open_in_strips`] cuts a fill into.
const OPEN_STRIPS_MAX: usize = 64;

/// A fill's opening cut into strips: the data each strip task reads.
struct OpenStrips {
    half: f64,
    margin: i64,
    rings: Vec<(f64, f64, Vec<P>)>,
    strips: Vec<Rect>,
}

/// The plan of the morphological opening of `fill` (deflate by `half`, then inflate by `half`: it
/// removes the necks thinner than twice `half`), computed in horizontal strips. The opening at a
/// point depends only on the fill within twice `half` of it, so each strip ([`open_strip`]) opens
/// the part of the fill within a margin of it and keeps its own band; the bands share their edges
/// and are united in strip order. The cut lines are the quantiles of the vertex heights, so that
/// each strip holds about the same number of vertices (the work of an opening is the arcs at the
/// vertices, and a fill's vertices are far from evenly spread); they depend on the fill only, not
/// on the thread count. `Err` holds the plain opening, for a fill too small to be worth cutting.
fn open_plan(fill: Polys, half: f64) -> Result<OpenStrips, Polys> {
    // The opening at a point depends on the fill within twice `half` of it (the deflate reaches
    // `half` and the inflate another `half`); 30 um more covers the arc approximation.
    let margin = (half * 2.0).ceil() as i64 + 30_000;
    let rings = ring_extents(fill.clone());
    let mut ys: Vec<f64> = rings.iter().flat_map(|r| r.2.iter().map(|p| p.y)).collect();
    if ys.is_empty() {
        return Err(fill);
    }
    ys.sort_by(f64::total_cmp);
    let xs = rings.iter().flat_map(|r| r.2.iter().map(|p| p.x)).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| (lo.min(x), hi.max(x)));
    let n = (ys.len() / OPEN_STRIP_VERTICES).clamp(1, OPEN_STRIPS_MAX);
    let mut cuts: Vec<i64> = (1..n).map(|i| ys[i * ys.len() / n].floor() as i64).collect();
    cuts.dedup();
    let (x0, x1) = (xs.0.floor() as i64 - margin, xs.1.ceil() as i64 + margin);
    let (lo, hi) = (ys[0].floor() as i64 - margin, ys[ys.len() - 1].ceil() as i64 + margin);
    let bounds: Vec<i64> = std::iter::once(lo).chain(cuts.into_iter().filter(|&c| c > lo && c < hi)).chain(std::iter::once(hi)).collect();
    let strips: Vec<Rect> = bounds.windows(2).map(|w| Rect { min: ticad_model::Point::new(x0, w[0]), max: ticad_model::Point::new(x1, w[1]) }).collect();
    if strips.len() < 2 {
        // Too little fill to be worth cutting: the plain opening.
        return Err(poly::offset(poly::offset(fill, -half, Join::Round), half, Join::Round));
    }
    Ok(OpenStrips { half, margin, rings, strips })
}

/// Strip `i` of an opening plan: the band of the opened fill inside the strip.
fn open_strip(plan: &OpenStrips, i: usize) -> Polys {
    let (s, margin, half) = (&plan.strips[i], plan.margin, plan.half);
    let window = Rect { min: ticad_model::Point::new(s.min.x - margin, s.min.y - margin), max: ticad_model::Point::new(s.max.x + margin, s.max.y + margin) };
    let (y0, y1) = (window.min.y as f64, window.max.y as f64);
    let near: Vec<Vec<P>> = plan.rings.iter().filter(|(lo, hi, _)| *hi >= y0 && *lo <= y1).map(|(_, _, r)| r.clone()).collect();
    if near.is_empty() {
        return Polys::new();
    }
    let part = poly::intersection(Polys::from(near), Polys::ring(&rect_ring(window)), Rule::NonZero);
    let opened = poly::offset(poly::offset(part, -half, Join::Round), half, Join::Round);
    poly::intersection(opened, Polys::ring(&rect_ring(*s)), Rule::NonZero)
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
fn rect_ring(r: Rect) -> Vec<P> {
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

/// KiCad zone corner smoothing (ZONE::GetSmoothedPoly): chamfer or fillet every corner.
fn smooth(pts: &[P], s: Option<&(String, Nm)>) -> Vec<P> {
    let Some((kind, r)) = s else { return pts.to_vec() };
    let r = *r as f64;
    let n = pts.len();
    if n < 3 {
        return pts.to_vec();
    }
    let mut out = Vec::new();
    for i in 0..n {
        let (prev, cur, next) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
        let (a, b) = (prev.sub(cur), next.sub(cur));
        let (la, lb) = (a.len(), b.len());
        if la == 0.0 || lb == 0.0 {
            out.push(cur);
            continue;
        }
        let (ua, ub) = (a.mul(1.0 / la), b.mul(1.0 / lb));
        if kind == "chamfer" {
            let d = r.min(la / 2.0).min(lb / 2.0);
            out.push(cur.add(ua.mul(d)));
            out.push(cur.add(ub.mul(d)));
            continue;
        }
        // Fillet: arc tangent to both edges.
        let cos = ua.dot(ub).clamp(-1.0, 1.0);
        let half = cos.acos() / 2.0;
        if half <= 1e-6 || (std::f64::consts::FRAC_PI_2 - half).abs() < 1e-9 && false {
            out.push(cur);
            continue;
        }
        let t = (r / half.tan()).min(la / 2.0).min(lb / 2.0);
        let rr = t * half.tan();
        let bis = ua.add(ub);
        let bl = bis.len();
        if bl == 0.0 {
            out.push(cur);
            continue;
        }
        let c = cur.add(bis.mul(1.0 / bl).mul(rr / half.sin()));
        let (p0, p1) = (cur.add(ua.mul(t)), cur.add(ub.mul(t)));
        let (a0, mut a1) = ((p0.y - c.y).atan2(p0.x - c.x), (p1.y - c.y).atan2(p1.x - c.x));
        let mut sweep = a1 - a0;
        while sweep > std::f64::consts::PI {
            sweep -= std::f64::consts::TAU;
        }
        while sweep < -std::f64::consts::PI {
            sweep += std::f64::consts::TAU;
        }
        a1 = a0 + sweep;
        let k = circle_segments(rr).max(8) * (sweep.abs() / std::f64::consts::TAU) as usize + 2;
        for j in 0..=k {
            let ang = a0 + (a1 - a0) * j as f64 / k as f64;
            out.push(P::new(c.x + rr * ang.cos(), c.y + rr * ang.sin()));
        }
    }
    out
}

fn remove_islands(b: &Board, idx: &CopperIndex, z: &Zone, l: LayerId, fill: Polys) -> Polys {
    if z.net.is_none() {
        return fill;
    }
    let mut keep: Vec<Vec<P>> = Vec::new();
    for (outer, holes) in poly::islands(&fill) {
        let op = outer.clone();
        let mut ob = Rect::EMPTY;
        for p in &op {
            ob.add_point(Point::new(p.x as i64, p.y as i64));
        }
        let connected = idx.query_items(l, &ob).into_iter().any(|j| {
            let it = &idx.items[j as usize];
            if it.fill.is_some() || it.hole_only || !(it.net == z.net || it.has_net(z.net)) {
                return false;
            }
            it.prims.iter().any(|pr| {
                let a = pr.anchor();
                ticad_geom::prim::pt_in_poly(a, &op) && !holes.iter().any(|h| ticad_geom::prim::pt_in_poly(a, h))
                    || ticad_geom::prim::gap(pr, &Prim::Poly { pts: op.clone() }) <= 0.0
            })
        });
        let big = z.island_removal == 2 && poly::ring_area(&outer).abs() / 1e12 >= z.min_island_area;
        if connected || big {
            keep.push(outer);
            keep.extend(holes);
        }
    }
    let _ = b;
    Polys::from(keep)
}
