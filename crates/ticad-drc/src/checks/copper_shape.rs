//! Minimum copper connection width (REQ_RUL_058), copper slivers / acid traps (REQ_RUL_059) and
//! acute track junctions (`acid_trap`, REQ_RUL_198).

use std::collections::{BTreeMap, HashMap};

use ticad_geom::par::{par_items, Cancelled};
use ticad_geom::poly::{self, End, Island, Join, Polys, Rule};
use ticad_geom::prim::{pt_in_poly, pt_seg, P};
use ticad_geom::{CopperIndex, CopperItem, ItemRef, Prim};
use ticad_model::{Board, LayerId, NetId, Nm, Point, Rect};
use ticad_rules::scope::Subject;
use ticad_rules::{Resolver, RuleKind, Severity};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{Violation, DRC_EPSILON};

/// Minimum residue area (nm^2, 1 um^2) and span (nm, 5 um) to suppress sub-micron tessellation noise.
const MIN_FEATURE_AREA_NM2: f64 = 1_000_000.0;
const MIN_FEATURE_SPAN_NM: f64 = 5_000.0;
/// Morphological closing/opening tolerance (nm, 1 um) to avoid false positives on tessellated arcs.
const MORPH_TOL_NM: f64 = 1_000.0;
/// Chord error target (nm, 5 um) when polygonising circles and arcs.
const ARC_ERR_NM: f64 = 5_000.0;

/// Checks each net per layer for connection paths (including zone necks) narrower than `connection_width`.
pub struct ConnectionWidthCheck;

impl Check for ConnectionWidthCheck {
    fn id(&self) -> &'static str {
        "connection_width"
    }

    fn unit(&self) -> Unit {
        Unit::Net
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        run_net_copper_shape(ctx, ShapeCheckKind::ConnectionWidth)
    }
}

/// Checks each net per layer for copper slivers and acute-angle features narrower than `copper_sliver`.
pub struct CopperSliverCheck;

impl Check for CopperSliverCheck {
    fn id(&self) -> &'static str {
        "copper_sliver"
    }

    fn unit(&self) -> Unit {
        Unit::Net
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        run_net_copper_shape(ctx, ShapeCheckKind::CopperSliver)
    }
}

/// Flags acute angles where two tracks meet and where a track leaves a pad edge (acid traps).
///
/// `copper_sliver` finds thin copper and narrow notches by shape; this check measures the angle
/// itself, with its own limit: the `acid_trap_angle` rule (`min`, degrees), looked up for each
/// track (the larger of the two tracks' values at a junction). With no such rule nothing is
/// checked, so a manufacturability profile sets the limit. Two tracks of one net meet at a
/// junction when they share an end point exactly (integer coordinates); the angle is the one
/// between their directions away from it (the chord to the mid point for an arc). A track ending
/// in a polygonal pad of its layer is measured against the pad edge it crosses, as the acute angle
/// between the track and that edge. Round and oval pads have no corner to trap etchant. A track
/// shorter than its width is copper with no straight edges to form a wedge, and its direction
/// is noise, so it takes no part.
pub struct AcidTrapCheck;

impl Check for AcidTrapCheck {
    fn id(&self) -> &'static str {
        "acid_trap"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        if ctx.task.cancelled() {
            return Err(Cancelled);
        }
        Ok(acid_traps(ctx, scope))
    }
}

/// Registers copper shape checks (`connection_width`, `copper_sliver` and `acid_trap`).
pub fn register(reg: &mut Registry) {
    reg.register(ConnectionWidthCheck);
    reg.register(CopperSliverCheck);
    reg.register(AcidTrapCheck);
}

/// The rule kind of the acid trap limit: the smallest angle, in degrees, between two tracks or a
/// track and a pad edge.
pub const ACID_TRAP_ANGLE: &str = "acid_trap_angle";

/// The direction of track `t` away from its end `at`: towards its other end, or its mid point
/// for an arc.
fn away(t: &ticad_model::Track, at: Point) -> (i64, i64) {
    let (a, b) = t.endpoints();
    let far = match t.geom {
        ticad_model::TrackGeom::Arc { mid, .. } => mid,
        _ => if a == at { b } else { a },
    };
    (far.x - at.x, far.y - at.y)
}

/// The angle in degrees between two integer vectors (0 to 180).
fn angle_deg(u: (i64, i64), v: (i64, i64)) -> f64 {
    let dot = u.0 as i128 * v.0 as i128 + u.1 as i128 * v.1 as i128;
    let cross = u.0 as i128 * v.1 as i128 - u.1 as i128 * v.0 as i128;
    (cross.abs() as f64).atan2(dot as f64).to_degrees()
}

fn fmt_deg(a: f64) -> String {
    let t = format!("{a:.1}");
    t.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn acid_traps(ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
    let b = ctx.board;
    if !b.custom_rules.contains(ACID_TRAP_ANGLE) {
        return Vec::new();
    }
    let res = Resolver::new(b);
    let kind = RuleKind::Other(ACID_TRAP_ANGLE.into());
    if !res.has_enabled_rule(&kind) {
        return Vec::new();
    }
    // The limit of each track, in degrees, with its rule.
    let limit = |i: usize| -> Option<(f64, String, Severity)> {
        let t = &b.tracks[i];
        let prims = ticad_geom::index::track_prims(t);
        let s = Subject { item: ItemRef::Track(i as u32), net: t.net, prims: &prims };
        match res.item_limits_rule(b, &kind, s, Some(t.layer)) {
            (Some(m), _, Some(rule), sev) if m > 0 && sev != Severity::Ignore => Some((m as f64 / 1000.0, rule.to_owned(), sev)),
            _ => None,
        }
    };
    let in_scope = |p: Point| scope.is_none_or(|r| r.contains(p));
    let mut out = Vec::new();

    let has_edges = |t: &ticad_model::Track| {
        let (a, c) = t.endpoints();
        ((c.x - a.x) as f64).hypot((c.y - a.y) as f64) >= t.width as f64
    };
    // Junctions: track ends that coincide exactly, by layer and net.
    let mut ends: BTreeMap<(LayerId, NetId, i64, i64), Vec<usize>> = BTreeMap::new();
    for (i, t) in b.tracks.iter().enumerate() {
        if !has_edges(t) {
            continue;
        }
        let (a, c) = t.endpoints();
        for p in [a, c] {
            ends.entry((t.layer, t.net, p.x, p.y)).or_default().push(i);
        }
    }
    for ((layer, _, x, y), ts) in &ends {
        let at = Point::new(*x, *y);
        if ts.len() < 2 || !in_scope(at) {
            continue;
        }
        for (k, &i) in ts.iter().enumerate() {
            for &j in &ts[k + 1..] {
                if i == j {
                    continue;
                }
                let lim = match (limit(i), limit(j)) {
                    (Some(a), Some(c)) => if c.0 > a.0 { c } else { a },
                    (Some(a), None) | (None, Some(a)) => a,
                    (None, None) => continue,
                };
                let ang = angle_deg(away(&b.tracks[i], at), away(&b.tracks[j], at));
                if ang > 0.0 && ang + 1e-9 < lim.0 {
                    let text = format!("tracks meet at {} degrees; rule '{}' requires at least {} degrees", fmt_deg(ang), lim.1, fmt_deg(lim.0));
                    out.push(Violation::new(b, "acid_trap", text, vec![ItemRef::Track(i as u32), ItemRef::Track(j as u32)], at, Some(*layer), None, None).with_severity(lim.2));
                }
            }
        }
    }

    // Track ends inside a polygonal pad: the angle to the pad edge the track crosses.
    for (i, t) in b.tracks.iter().enumerate() {
        if !matches!(t.geom, ticad_model::TrackGeom::Segment { .. }) || !has_edges(t) {
            continue;
        }
        let Some(lim) = limit(i) else { continue };
        let (a, c) = t.endpoints();
        for (at, other) in [(a, c), (c, a)] {
            if !in_scope(at) {
                continue;
            }
            let probe = Rect::from_points(at, at);
            for j in ctx.index.query_items(t.layer, &probe) {
                let it = &ctx.index.items[j as usize];
                if !matches!(it.item, ItemRef::Pad { .. }) || it.net != t.net {
                    continue;
                }
                for p in &it.prims {
                    let Prim::Poly { pts } = p else { continue };
                    let pa = P::new(at.x as f64, at.y as f64);
                    if !pt_in_poly(pa, pts) {
                        continue;
                    }
                    let po = P::new(other.x as f64, other.y as f64);
                    // The edges the track crosses on its way out of the pad: one, or two when it
                    // leaves through a corner or runs along an edge; the largest angle counts.
                    let n = pts.len();
                    let tv = (other.x - at.x, other.y - at.y);
                    let ang = (0..n)
                        .filter(|&e| ticad_geom::prim::seg_intersect(pa, po, pts[e], pts[(e + 1) % n]))
                        .map(|e| {
                            let (e0, e1) = (pts[e], pts[(e + 1) % n]);
                            let raw = angle_deg(((e1.x - e0.x).round() as i64, (e1.y - e0.y).round() as i64), tv);
                            raw.min(180.0 - raw)
                        })
                        .fold(None, |m: Option<f64>, a| Some(m.map_or(a, |m| m.max(a))));
                    if let Some(ang) = ang
                        && ang + 1e-9 < lim.0
                    {
                        let text = format!("track leaves the pad edge at {} degrees; rule '{}' requires at least {} degrees", fmt_deg(ang), lim.1, fmt_deg(lim.0));
                        out.push(Violation::new(b, "acid_trap", text, vec![ItemRef::Track(i as u32), it.item], at, Some(t.layer), None, None).with_severity(lim.2));
                    }
                }
            }
        }
    }
    out
}

#[derive(Clone, Copy)]
enum ShapeCheckKind {
    ConnectionWidth,
    CopperSliver,
}

fn run_net_copper_shape(ctx: &Ctx<'_>, mode: ShapeCheckKind) -> Result<Vec<Violation>, Cancelled> {
    if ctx.task.cancelled() {
        return Err(Cancelled);
    }
    if ctx.nets.is_some_and(<[NetId]>::is_empty) {
        return Ok(Vec::new());
    }
    let b = ctx.board;
    let default_min = match mode {
        ShapeCheckKind::ConnectionWidth => b.rules.min_connection,
        ShapeCheckKind::CopperSliver => b.rules.min_sliver,
    };
    let res = Resolver::new(b);
    let rule_kind = match mode {
        ShapeCheckKind::ConnectionWidth => RuleKind::Other("connection_width".into()),
        ShapeCheckKind::CopperSliver => RuleKind::Other("copper_sliver".into()),
    };
    if default_min <= 0 && !res.has_enabled_rule(&rule_kind) {
        return Ok(Vec::new());
    }

    let mut by_net: BTreeMap<NetId, Vec<usize>> = BTreeMap::new();
    for (idx, it) in ctx.index.items.iter().enumerate() {
        if it.hole_only {
            continue;
        }
        if matches!(mode, ShapeCheckKind::ConnectionWidth) && it.net.is_none() {
            continue;
        }
        if ctx.nets.is_some_and(|n| !n.contains(&it.net)) {
            continue;
        }
        by_net.entry(it.net).or_default().push(idx);
    }

    if by_net.is_empty() {
        return Ok(Vec::new());
    }

    let copper_layers = b.copper_stack();
    let layer_active: Vec<bool> = copper_layers
        .iter()
        .map(|&layer| default_min > 0 || res.has_enabled_rule_on_layer(b, &rule_kind, layer))
        .collect();
    if !layer_active.iter().any(|&a| a) {
        return Ok(Vec::new());
    }

    // Fan out per (net, layer) so large plane nets (e.g. GND across 32 layers) run in parallel.
    let mut jobs: Vec<(LayerId, Vec<usize>)> = Vec::new();
    for (_net, net_idxs) in by_net {
        let mut per_layer: Vec<Vec<usize>> = vec![Vec::new(); copper_layers.len()];
        for idx in net_idxs {
            let layers = ctx.index.items[idx].layers;
            for (li, &layer) in copper_layers.iter().enumerate() {
                if layer_active[li] && layers.contains(layer) {
                    per_layer[li].push(idx);
                }
            }
        }
        for (li, layer_idxs) in per_layer.into_iter().enumerate() {
            if layer_idxs.is_empty() {
                continue;
            }
            if matches!(mode, ShapeCheckKind::ConnectionWidth)
                && (!layer_idxs.iter().any(|&i| ctx.index.items[i].fill.is_some())
                    || layer_is_isolated_convex_items(ctx.index, &layer_idxs))
            {
                continue;
            }
            jobs.push((copper_layers[li], layer_idxs));
        }
    }

    if jobs.is_empty() {
        return Ok(Vec::new());
    }

    let parts = par_items(&jobs, ctx.task, |_, (layer, layer_idxs), _| {
        let mut out = Vec::new();
        let Some((min_w, rule_name, sev)) =
            resolve_layer_min(b, &res, &rule_kind, default_min, ctx.index, layer_idxs, *layer)
        else {
            return out;
        };
        if matches!(mode, ShapeCheckKind::CopperSliver)
            && layer_is_isolated_wide_caps(ctx.index, layer_idxs, min_w)
        {
            return out;
        }
        let merged = merge_copper(ctx.index, layer_idxs);
        if merged.is_empty() {
            return out;
        }
        match mode {
            ShapeCheckKind::ConnectionWidth => {
                check_connection_width(b, ctx.index, layer_idxs, *layer, &merged, min_w, &rule_name, sev, &mut out);
            }
            ShapeCheckKind::CopperSliver => {
                check_copper_sliver(b, ctx.index, layer_idxs, *layer, &merged, min_w, &rule_name, sev, &mut out);
            }
        }
        out
    })?;

    Ok(parts.into_iter().flatten().collect())
}

fn item_can_neck(it: &CopperItem) -> bool {
    if it.fill.is_some() {
        return true;
    }
    it.prims.len() != 1 || !matches!(it.prims[0], Prim::Cap { .. })
}

/// True when every item is a single convex capsule/circle (`Prim::Cap`) and no two items' bounding
/// boxes overlap — meaning every merged island is a single item that cannot neck.
fn layer_is_isolated_convex_items(index: &CopperIndex, layer_idxs: &[usize]) -> bool {
    if layer_idxs.len() == 1 {
        return !item_can_neck(&index.items[layer_idxs[0]]);
    }
    let mut bboxes: Vec<Rect> = Vec::with_capacity(layer_idxs.len());
    for &idx in layer_idxs {
        let it = &index.items[idx];
        if item_can_neck(it) {
            return false;
        }
        bboxes.push(it.bbox);
    }
    bboxes_non_overlapping(&mut bboxes)
}

/// True when every item is a single `Prim::Cap` at least `min_w` wide and no two items' bounding
/// boxes overlap — meaning every merged island is a wide convex capsule/circle with no slivers or notches.
fn layer_is_isolated_wide_caps(index: &CopperIndex, layer_idxs: &[usize], min_w: Nm) -> bool {
    let min_r = min_w as f64 / 2.0;
    let mut bboxes: Vec<Rect> = Vec::with_capacity(layer_idxs.len());
    for &idx in layer_idxs {
        let it = &index.items[idx];
        if it.fill.is_some() || it.prims.len() != 1 {
            return false;
        }
        let Prim::Cap { r, .. } = it.prims[0] else {
            return false;
        };
        if r < min_r {
            return false;
        }
        bboxes.push(it.bbox);
    }
    bboxes_non_overlapping(&mut bboxes)
}

fn bboxes_non_overlapping(bboxes: &mut [Rect]) -> bool {
    if bboxes.len() <= 1 {
        return true;
    }
    bboxes.sort_unstable_by_key(|r| (r.min.x, r.min.y));
    for i in 0..bboxes.len() {
        let a = bboxes[i];
        for b in &bboxes[i + 1..] {
            if b.min.x > a.max.x {
                break;
            }
            if b.min.y <= a.max.y && b.max.y >= a.min.y {
                return false;
            }
        }
    }
    true
}

fn resolve_layer_min(
    b: &Board,
    res: &Resolver,
    kind: &RuleKind,
    default_min: Nm,
    index: &CopperIndex,
    layer_idxs: &[usize],
    layer: LayerId,
) -> Option<(Nm, String, Severity)> {
    let default_name = match kind {
        RuleKind::Other(k) if k == "connection_width" => "minimum connection width",
        _ => "copper sliver",
    };
    // Fast path: when no custom rule applies to `layer`, every item gets the same board default.
    if !res.has_enabled_rule_on_layer(b, kind, layer) {
        if default_min <= 0 {
            return None;
        }
        let it = &index.items[layer_idxs[0]];
        let s = Subject { item: it.item, net: it.net, prims: &it.prims };
        let (min, _, custom_rule, sev) = res.item_limits_rule(b, kind, s, Some(layer));
        if sev == Severity::Ignore {
            return None;
        }
        return min.filter(|&m| m > 0).map(|m| (m, custom_rule.unwrap_or(default_name).to_owned(), sev));
    }
    let mut best: Option<(Nm, String, Severity)> = None;
    for &idx in layer_idxs {
        let it = &index.items[idx];
        let s = Subject { item: it.item, net: it.net, prims: &it.prims };
        let (min, _, custom_rule, sev) = res.item_limits_rule(b, kind, s, Some(layer));
        if sev == Severity::Ignore {
            continue;
        }
        if let Some(m) = min.filter(|&m| m > 0) {
            let replace = best.as_ref().is_none_or(|(bm, _, _)| m > *bm);
            if replace {
                best = Some((m, custom_rule.unwrap_or(default_name).to_owned(), sev));
            }
        }
    }
    best
}

fn merge_copper(index: &CopperIndex, layer_idxs: &[usize]) -> Polys {
    let mut raw = Polys::new();
    for &idx in layer_idxs {
        let it = &index.items[idx];
        if let Some(fill) = &it.fill {
            raw.push_ring(&fill.pts);
        } else {
            for p in &it.prims {
                append_prim_polys(p, &mut raw);
            }
        }
    }
    poly::union_all(raw)
}

pub(crate) fn append_prim_polys(p: &Prim, out: &mut Polys) {
    match p {
        Prim::Cap { a, b, r } => {
            if *r <= 0.0 {
                return;
            }
            if a == b {
                let n = circle_segments(*r);
                let pts: Vec<P> = (0..n)
                    .map(|i| {
                        let t = std::f64::consts::TAU * i as f64 / n as f64;
                        P::new(a.x + r * t.cos(), a.y + r * t.sin())
                    })
                    .collect();
                out.push_ring(&pts);
            } else {
                out.extend(poly::stroke(&[*a, *b], *r, Join::Round, End::Round));
            }
        }
        Prim::Poly { pts } => {
            if pts.len() >= 3 {
                out.push_ring(pts);
            }
        }
        Prim::Arc { w, .. } => {
            if let Some(arc) = p.arc_c() {
                let n = ((arc.sweep.abs() / (2.0 * (1.0 - ARC_ERR_NM / arc.r.max(ARC_ERR_NM * 2.0)).acos())).ceil()
                    as usize)
                    .clamp(2, 720);
                let pts: Vec<P> = (0..=n).map(|i| arc.point(i as f64 / n as f64)).collect();
                out.extend(poly::stroke(&pts, *w, Join::Round, End::Round));
            }
        }
    }
}

fn circle_segments(r: f64) -> usize {
    let ratio = (1.0 - ARC_ERR_NM / r.max(ARC_ERR_NM * 2.0)).clamp(-1.0, 1.0);
    let step = 2.0 * ratio.acos();
    if step > 0.0 {
        ((std::f64::consts::TAU / step).ceil() as usize).clamp(16, 128)
    } else {
        32
    }
}

/// Checks one `(net, layer)` merged copper geometry for necks narrower than `min_w`.
///
/// Note on marker granularity: reports at most one violation per connected island, placed at the
/// closest pair between deflated piece 0 and the remaining pieces (so an island with multiple
/// separate necks receives a single marker). When an entire island deflates away (`inside.is_empty()`),
/// it is flagged only if it joins at least 2 items, leaving standalone sub-minimum tracks/pads to width checks.
#[allow(clippy::too_many_arguments)]
fn check_connection_width(
    b: &Board,
    index: &CopperIndex,
    layer_idxs: &[usize],
    layer: LayerId,
    merged: &Polys,
    min_w: Nm,
    rule_name: &str,
    sev: Severity,
    out: &mut Vec<Violation>,
) {
    let half_w = (min_w as f64 - DRC_EPSILON) / 2.0;
    if half_w <= 0.0 {
        return;
    }

    let orig_islands = poly::islands(merged);
    if orig_islands.is_empty() {
        return;
    }

    let deflated = poly::offset(merged.clone(), -half_w, Join::Round);
    let def_islands = poly::islands(&deflated);

    // Assign each deflated island to its enclosing original island using a spatial grid of
    // original-island bounding boxes instead of an O(I_orig * I_def * V) scan.
    let orig_bboxes: Vec<F64BBox> = orig_islands.iter().map(|i| ring_bbox(&i.0)).collect();
    let grid = IslandGrid::build(&orig_bboxes);
    let mut assigned: Vec<Vec<&Island>> = vec![Vec::new(); orig_islands.len()];
    for def in &def_islands {
        let Some(&pt) = def.0.first() else {
            continue;
        };
        if let Some(oi) = grid.find_enclosing(pt, &orig_bboxes, &orig_islands) {
            assigned[oi].push(def);
        }
    }

    let mut item_grid: Option<ItemGrid> = None;

    for (oi, orig) in orig_islands.iter().enumerate() {
        let inside = &assigned[oi];
        if inside.len() >= 2 {
            let (pa, pb) = closest_pair_between(&inside[0].0, &inside[1..]);
            let pos = Point::new(((pa.x + pb.x) / 2.0).round() as i64, ((pa.y + pb.y) / 2.0).round() as i64);
            let d_edge = min_dist_to_island(P::from(pos), orig);
            let actual_f = 2.0 * d_edge;
            if actual_f >= min_w as f64 - DRC_EPSILON {
                continue;
            }
            let actual = (actual_f.round() as Nm).max(0);
            let items = items_near_point(index, layer_idxs, pos);
            out.push(
                Violation::new(
                    b,
                    "connection_width",
                    rule_name,
                    items,
                    pos,
                    Some(layer),
                    Some(min_w),
                    Some(actual),
                )
                .with_severity(sev),
            );
        } else if inside.is_empty() {
            let ig = item_grid.get_or_insert_with(|| ItemGrid::build(index, layer_idxs));
            let island_items = ig.items_in_island(index, orig, orig_bboxes[oi]);
            if island_items.len() >= 2 {
                let pos = island_anchor(orig);
                out.push(
                    Violation::new(b, "connection_width", rule_name, island_items, pos, Some(layer), Some(min_w), None)
                        .with_severity(sev),
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn check_copper_sliver(
    b: &Board,
    index: &CopperIndex,
    layer_idxs: &[usize],
    layer: LayerId,
    merged: &Polys,
    min_w: Nm,
    rule_name: &str,
    sev: Severity,
    out: &mut Vec<Violation>,
) {
    let half_w = (min_w as f64 - DRC_EPSILON) / 2.0;
    if half_w <= 0.0 {
        return;
    }

    // Pass 1: thin copper slivers and acute-angle copper tips via morphological opening.
    let deflated = poly::offset(merged.clone(), -half_w, Join::Miter);
    let opened = poly::offset(deflated, half_w + MORPH_TOL_NM, Join::Miter);
    let slivers = poly::difference(merged.clone(), opened, Rule::NonZero);
    for sliv in poly::islands(&slivers) {
        if !is_significant_feature(&sliv) {
            continue;
        }
        let pos = island_anchor(&sliv);
        let items = items_near_point(index, layer_idxs, pos);
        out.push(
            Violation::new(b, "copper_sliver", rule_name, items, pos, Some(layer), Some(min_w), None)
                .with_severity(sev),
        );
    }

    // Pass 2: acute-angle notches (acid traps) within each connected copper island via closing.
    // Skip convex islands without holes and sub-span islands, which cannot produce significant notches.
    for orig in poly::islands(merged) {
        if orig.0.len() < 3 {
            continue;
        }
        let bb = ring_bbox(&orig.0);
        if (bb.max_x - bb.min_x).max(bb.max_y - bb.min_y) < MIN_FEATURE_SPAN_NM {
            continue;
        }
        if orig.1.is_empty() && is_convex_ring(&orig.0) {
            continue;
        }
        let island_poly = island_to_polys(&orig);
        let inflated = poly::offset(island_poly.clone(), half_w, Join::Miter);
        let closed = poly::offset(inflated, -half_w - MORPH_TOL_NM, Join::Miter);
        let notches = poly::difference(closed, island_poly, Rule::NonZero);
        for notch in poly::islands(&notches) {
            if !is_significant_feature(&notch) {
                continue;
            }
            let pos = island_anchor(&notch);
            let items = items_near_point(index, layer_idxs, pos);
            out.push(
                Violation::new(b, "copper_sliver", rule_name, items, pos, Some(layer), Some(min_w), None)
                    .with_severity(sev),
            );
        }
    }
}

fn island_to_polys(island: &Island) -> Polys {
    let p = Polys::ring(&island.0);
    if island.1.is_empty() {
        return p;
    }
    let mut holes = Polys::new();
    for hole in &island.1 {
        holes.push_ring(hole);
    }
    poly::difference(p, holes, Rule::NonZero)
}

pub(crate) fn is_significant_feature(island: &Island) -> bool {
    if island.0.len() < 3 {
        return false;
    }
    let area = poly::ring_area(&island.0).abs()
        - island.1.iter().map(|h| poly::ring_area(h).abs()).sum::<f64>();
    if area < MIN_FEATURE_AREA_NM2 {
        return false;
    }
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for p in &island.0 {
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    (max_x - min_x).max(max_y - min_y) >= MIN_FEATURE_SPAN_NM
}

fn pt_in_island(p: P, island: &Island) -> bool {
    pt_in_poly(p, &island.0) && !island.1.iter().any(|h| pt_in_poly(p, h))
}

fn closest_pair_between(a_pts: &[P], others: &[&Island]) -> (P, P) {
    let bb_a = ring_bbox(a_pts);
    let mut ranked: Vec<(usize, F64BBox, f64)> = others
        .iter()
        .enumerate()
        .filter(|(_, o)| !o.0.is_empty())
        .map(|(i, o)| {
            let bb_b = ring_bbox(&o.0);
            (i, bb_b, bbox_dist_sq(bb_a, bb_b))
        })
        .collect();
    ranked.sort_by(|x, y| x.2.total_cmp(&y.2));

    let mut best_d2 = f64::INFINITY;
    let mut best = (a_pts[0], others[0].0[0]);
    for (oi, bb_b, bb_d2) in ranked {
        if bb_d2 >= best_d2 {
            break;
        }
        let b_pts = &others[oi].0;
        if a_pts.len() * b_pts.len() <= 256 {
            for &pa in a_pts {
                if pt_bbox_dist_sq(pa, bb_b) >= best_d2 {
                    continue;
                }
                for &pb in b_pts {
                    let d2 = (pa.x - pb.x).powi(2) + (pa.y - pb.y).powi(2);
                    if d2 < best_d2 {
                        best_d2 = d2;
                        best = (pa, pb);
                    }
                }
            }
            continue;
        }
        let mut b_sorted: Vec<P> = b_pts.to_vec();
        b_sorted.sort_by(|u, v| u.x.total_cmp(&v.x));
        for &pa in a_pts {
            if pt_bbox_dist_sq(pa, bb_b) >= best_d2 {
                continue;
            }
            let slice = if best_d2.is_finite() {
                let dx_max = best_d2.sqrt();
                let lo = b_sorted.partition_point(|pb| pb.x < pa.x - dx_max);
                &b_sorted[lo..]
            } else {
                &b_sorted[..]
            };
            let dx_limit = if best_d2.is_finite() { best_d2.sqrt() } else { f64::INFINITY };
            for &pb in slice {
                if pb.x - pa.x > dx_limit {
                    break;
                }
                let dy = pa.y - pb.y;
                if dy * dy >= best_d2 {
                    continue;
                }
                let dx = pa.x - pb.x;
                let d2 = dx * dx + dy * dy;
                if d2 < best_d2 {
                    best_d2 = d2;
                    best = (pa, pb);
                }
            }
        }
    }
    best
}

fn min_dist_to_island(p: P, island: &Island) -> f64 {
    let mut best = f64::INFINITY;
    for ring in std::iter::once(&island.0).chain(island.1.iter()) {
        let n = ring.len();
        for i in 0..n {
            best = best.min(pt_seg(p, ring[i], ring[(i + 1) % n]));
        }
    }
    best
}

pub(crate) fn island_anchor(island: &Island) -> Point {
    if island.0.is_empty() {
        return Point::ZERO;
    }
    let n = island.0.len() as f64;
    let (sx, sy) = island.0.iter().fold((0.0, 0.0), |(ax, ay), p| (ax + p.x, ay + p.y));
    let c = P::new(sx / n, sy / n);
    if pt_in_island(c, island) {
        return Point::new(c.x.round() as i64, c.y.round() as i64);
    }
    let p = island.0[0];
    Point::new(p.x.round() as i64, p.y.round() as i64)
}

fn items_near_point(index: &CopperIndex, layer_idxs: &[usize], pos: Point) -> Vec<ItemRef> {
    let mut hits: Vec<ItemRef> = layer_idxs
        .iter()
        .map(|&i| &index.items[i])
        .filter(|it| it.bbox.inflate(10_000).contains(pos))
        .map(|it| it.item)
        .collect();
    if hits.is_empty()
        && let Some(closest) = layer_idxs
            .iter()
            .map(|&i| &index.items[i])
            .min_by_key(|it| rect_dist_sq(&it.bbox, pos))
    {
        hits.push(closest.item);
    }
    hits.sort();
    hits.dedup();
    hits
}

const GRID_CELL_NM: f64 = 2_000_000.0;

#[derive(Clone, Copy)]
struct F64BBox {
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
}

impl F64BBox {
    fn contains(&self, p: P) -> bool {
        p.x >= self.min_x && p.x <= self.max_x && p.y >= self.min_y && p.y <= self.max_y
    }
}

fn ring_bbox(pts: &[P]) -> F64BBox {
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for &p in pts {
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    F64BBox { min_x, min_y, max_x, max_y }
}

fn pt_bbox_dist_sq(p: P, bb: F64BBox) -> f64 {
    let dx = if p.x < bb.min_x {
        bb.min_x - p.x
    } else if p.x > bb.max_x {
        p.x - bb.max_x
    } else {
        0.0
    };
    let dy = if p.y < bb.min_y {
        bb.min_y - p.y
    } else if p.y > bb.max_y {
        p.y - bb.max_y
    } else {
        0.0
    };
    dx * dx + dy * dy
}

fn bbox_dist_sq(a: F64BBox, b: F64BBox) -> f64 {
    let dx = if a.max_x < b.min_x {
        b.min_x - a.max_x
    } else if b.max_x < a.min_x {
        a.min_x - b.max_x
    } else {
        0.0
    };
    let dy = if a.max_y < b.min_y {
        b.min_y - a.max_y
    } else if b.max_y < a.min_y {
        a.min_y - b.max_y
    } else {
        0.0
    };
    dx * dx + dy * dy
}

fn is_convex_ring(pts: &[P]) -> bool {
    let n = pts.len();
    if n < 3 {
        return true;
    }
    let area = poly::ring_area(pts);
    if area.abs() < 1.0 {
        return true;
    }
    let want_pos = area > 0.0;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let c = pts[(i + 2) % n];
        let cross = (b.x - a.x) * (c.y - b.y) - (b.y - a.y) * (c.x - b.x);
        if want_pos && cross < 0.0 {
            return false;
        }
        if !want_pos && cross > 0.0 {
            return false;
        }
    }
    true
}

struct IslandGrid {
    cells: HashMap<(i32, i32), Vec<usize>>,
    large: Vec<usize>,
}

impl IslandGrid {
    fn build(bboxes: &[F64BBox]) -> Self {
        let mut cells: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        let mut large = Vec::new();
        for (oi, bb) in bboxes.iter().enumerate() {
            let x0 = (bb.min_x / GRID_CELL_NM).floor() as i32;
            let x1 = (bb.max_x / GRID_CELL_NM).floor() as i32;
            let y0 = (bb.min_y / GRID_CELL_NM).floor() as i32;
            let y1 = (bb.max_y / GRID_CELL_NM).floor() as i32;
            let span = (x1 as i64 - x0 as i64 + 1).saturating_mul(y1 as i64 - y0 as i64 + 1);
            if span > 16 {
                large.push(oi);
            } else {
                for ix in x0..=x1 {
                    for iy in y0..=y1 {
                        cells.entry((ix, iy)).or_default().push(oi);
                    }
                }
            }
        }
        IslandGrid { cells, large }
    }

    fn find_enclosing(&self, pt: P, bboxes: &[F64BBox], islands: &[Island]) -> Option<usize> {
        let key = ((pt.x / GRID_CELL_NM).floor() as i32, (pt.y / GRID_CELL_NM).floor() as i32);
        if let Some(cands) = self.cells.get(&key) {
            for &oi in cands {
                if bboxes[oi].contains(pt) && pt_in_island(pt, &islands[oi]) {
                    return Some(oi);
                }
            }
        }
        self.large
            .iter()
            .find(|&&oi| bboxes[oi].contains(pt) && pt_in_island(pt, &islands[oi]))
            .copied()
    }
}

struct ItemGrid {
    probes: Vec<(usize, P)>,
    cells: HashMap<(i32, i32), Vec<usize>>,
}

impl ItemGrid {
    fn build(index: &CopperIndex, layer_idxs: &[usize]) -> Self {
        let mut probes = Vec::with_capacity(layer_idxs.len());
        let mut cells: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        for &idx in layer_idxs {
            if let Some(p) = item_probe(&index.items[idx]) {
                let pi = probes.len();
                probes.push((idx, p));
                let key = ((p.x / GRID_CELL_NM).floor() as i32, (p.y / GRID_CELL_NM).floor() as i32);
                cells.entry(key).or_default().push(pi);
            }
        }
        ItemGrid { probes, cells }
    }

    fn items_in_island(&self, index: &CopperIndex, island: &Island, bb: F64BBox) -> Vec<ItemRef> {
        let x0 = (bb.min_x / GRID_CELL_NM).floor() as i32;
        let x1 = (bb.max_x / GRID_CELL_NM).floor() as i32;
        let y0 = (bb.min_y / GRID_CELL_NM).floor() as i32;
        let y1 = (bb.max_y / GRID_CELL_NM).floor() as i32;
        let cell_count = (x1 as i64 - x0 as i64 + 1).saturating_mul(y1 as i64 - y0 as i64 + 1);
        let mut hits = Vec::new();
        if cell_count <= self.probes.len() as i64 {
            for ix in x0..=x1 {
                for iy in y0..=y1 {
                    if let Some(cands) = self.cells.get(&(ix, iy)) {
                        for &pi in cands {
                            let (idx, p) = self.probes[pi];
                            if bb.contains(p) && pt_in_island(p, island) {
                                hits.push(index.items[idx].item);
                            }
                        }
                    }
                }
            }
        } else {
            for &(idx, p) in &self.probes {
                if bb.contains(p) && pt_in_island(p, island) {
                    hits.push(index.items[idx].item);
                }
            }
        }
        hits.sort();
        hits.dedup();
        hits
    }
}

fn item_probe(it: &CopperItem) -> Option<P> {
    if let Some(fill) = &it.fill {
        return fill.pts.first().copied();
    }
    it.prims.first().map(|p| match p {
        Prim::Poly { pts } => pts.first().copied().unwrap_or(P::new(0.0, 0.0)),
        _ => p.ends().0,
    })
}

fn rect_dist_sq(r: &Rect, p: Point) -> i128 {
    let dx = if p.x < r.min.x {
        r.min.x - p.x
    } else if p.x > r.max.x {
        p.x - r.max.x
    } else {
        0
    } as i128;
    let dy = if p.y < r.min.y {
        r.min.y - p.y
    } else if p.y > r.max.y {
        p.y - r.max.y
    } else {
        0
    } as i128;
    dx * dx + dy * dy
}
