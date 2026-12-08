//! Minimum copper connection width (REQ_RUL_058) and copper slivers / acid traps (REQ_RUL_059).

use std::collections::BTreeMap;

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

/// Registers copper shape checks (`connection_width` and `copper_sliver`).
pub fn register(reg: &mut Registry) {
    reg.register(ConnectionWidthCheck);
    reg.register(CopperSliverCheck);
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
    let b = ctx.board;
    if b.custom_rules.trim().is_empty() {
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
        by_net.entry(it.net).or_default().push(idx);
    }

    if by_net.is_empty() {
        return Ok(Vec::new());
    }

    let res = Resolver::new(b);
    let copper_layers = b.copper_stack();
    let rule_kind = match mode {
        ShapeCheckKind::ConnectionWidth => RuleKind::Other("connection_width".into()),
        ShapeCheckKind::CopperSliver => RuleKind::Other("copper_sliver".into()),
    };

    let nets: Vec<(NetId, Vec<usize>)> = by_net.into_iter().collect();
    let parts = par_items(&nets, ctx.task, |_, (_net, net_idxs), _| {
        let mut out = Vec::new();
        for &layer in &copper_layers {
            let layer_idxs: Vec<usize> = net_idxs
                .iter()
                .copied()
                .filter(|&i| ctx.index.items[i].layers.contains(layer))
                .collect();
            if layer_idxs.is_empty() {
                continue;
            }
            let Some((min_w, rule_name, sev)) =
                resolve_layer_min(b, &res, &rule_kind, ctx.index, &layer_idxs, layer)
            else {
                continue;
            };
            let merged = merge_copper(ctx.index, &layer_idxs);
            if merged.is_empty() {
                continue;
            }
            match mode {
                ShapeCheckKind::ConnectionWidth => {
                    check_connection_width(b, ctx.index, &layer_idxs, layer, &merged, min_w, &rule_name, sev, &mut out);
                }
                ShapeCheckKind::CopperSliver => {
                    check_copper_sliver(b, ctx.index, &layer_idxs, layer, &merged, min_w, &rule_name, sev, &mut out);
                }
            }
        }
        out
    })?;

    Ok(parts.into_iter().flatten().collect())
}

fn resolve_layer_min(
    b: &Board,
    res: &Resolver,
    kind: &RuleKind,
    index: &CopperIndex,
    layer_idxs: &[usize],
    layer: LayerId,
) -> Option<(Nm, String, Severity)> {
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
                let default_name = match kind {
                    RuleKind::Other(k) if k == "connection_width" => "minimum connection width",
                    _ => "copper sliver",
                };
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

fn append_prim_polys(p: &Prim, out: &mut Polys) {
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

    for orig in &orig_islands {
        let inside: Vec<&Island> = def_islands
            .iter()
            .filter(|d| d.0.first().is_some_and(|&pt| pt_in_island(pt, orig)))
            .collect();

        if inside.len() >= 2 {
            let (pa, pb) = closest_pair_between(&inside[0].0, &inside[1..]);
            let pos = Point::new(((pa.x + pb.x) / 2.0).round() as i64, ((pa.y + pb.y) / 2.0).round() as i64);
            let d_edge = min_dist_to_island(P::from(pos), orig);
            let actual = ((2.0 * d_edge).round() as Nm).min(min_w - 1).max(0);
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
            let island_items = items_in_island(index, layer_idxs, orig);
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
    for orig in poly::islands(merged) {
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
    let mut p = Polys::ring(&island.0);
    for hole in &island.1 {
        p = poly::difference(p, Polys::ring(hole), Rule::NonZero);
    }
    p
}

fn is_significant_feature(island: &Island) -> bool {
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
    let mut best_d2 = f64::INFINITY;
    let mut best = (a_pts[0], others[0].0[0]);
    for &pa in a_pts {
        for other in others {
            for &pb in &other.0 {
                let d2 = (pa.x - pb.x).powi(2) + (pa.y - pb.y).powi(2);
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

fn island_anchor(island: &Island) -> Point {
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

fn items_in_island(index: &CopperIndex, layer_idxs: &[usize], island: &Island) -> Vec<ItemRef> {
    let mut hits: Vec<ItemRef> = layer_idxs
        .iter()
        .map(|&i| &index.items[i])
        .filter(|it| item_probe(it).is_some_and(|p| pt_in_island(p, island)))
        .map(|it| it.item)
        .collect();
    hits.sort();
    hits.dedup();
    hits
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
