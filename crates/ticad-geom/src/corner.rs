//! Outline corner operations: fillet, chamfer, and dog-bone relief (T2.428).

use std::collections::{BTreeMap, HashSet};

use ticad_model::board::{Graphic, GraphicGeom, NetId, Shape};
use ticad_model::layer::LayerId;
use ticad_model::units::{Nm, Point};

use crate::poly::ring_area;
use crate::prim::{pt_in_poly, ArcC, P};

/// Endpoint matching tolerance (10 µm), matching `contour.rs`.
const CHAIN_EPS: f64 = 10_000.0;

/// Operation to apply to selected outline corners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CornerOp {
    /// Trim both adjacent edges and insert a tangent circular arc of `radius`.
    Fillet { radius: Nm },
    /// Trim both adjacent edges by `distance` and insert a straight chamfer segment.
    Chamfer { distance: Nm },
    /// Add a circular dog-bone relief arc of diameter `tool_diameter` to internal slot corners.
    Dogbone { tool_diameter: Nm },
}

/// Summary counts of a corner operation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CornerReport {
    pub applied: usize,
    pub skipped_short: usize,
    pub skipped_non_internal: usize,
}

/// Pure geometry plan produced by [`apply_corner_op`]: original graphic UUIDs to remove and
/// replacement/inserted graphics (with empty UUIDs for the caller to populate).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CornerPlan {
    pub removed_uuids: Vec<String>,
    pub added_graphics: Vec<Graphic>,
    pub report: CornerReport,
}

#[derive(Clone)]
struct LoopEdge {
    a: Point,
    b: Point,
    is_arc: bool,
    uuid: String,
    width: Nm,
    filled: bool,
    net: NetId,
}

struct ClosedLoop {
    edges: Vec<LoopEdge>,
    /// True if the loop came from a single `Rect` or `Poly` graphic (removed whole when edited).
    whole_graphic_uuid: Option<String>,
    /// Cached polygon points for containment / orientation checks.
    ring_pts: Vec<P>,
    area: f64,
}

fn round_point(p: P) -> Point {
    Point { x: p.x.round() as Nm, y: p.y.round() as Nm }
}

fn best_arc_mid(t1: Point, t2: Point, ideal_mid: P, target_r: f64) -> Point {
    let x0 = ideal_mid.x.floor() as Nm;
    let y0 = ideal_mid.y.floor() as Nm;
    let mut best = round_point(ideal_mid);
    let mut best_err = f64::INFINITY;
    for dx in 0..=1 {
        for dy in 0..=1 {
            let cand = Point { x: x0 + dx, y: y0 + dy };
            if let Some(arc) = ArcC::from_3pts(P::from(t1), P::from(cand), P::from(t2)) {
                let err = (arc.r - target_r).abs();
                if err < best_err {
                    best_err = err;
                    best = cand;
                }
            }
        }
    }
    best
}

fn dist(a: Point, b: Point) -> f64 {
    P::from(b).sub(P::from(a)).len()
}

fn close_pts(a: Point, b: Point) -> bool {
    (a.x as f64 - b.x as f64).abs() < CHAIN_EPS && (a.y as f64 - b.y as f64).abs() < CHAIN_EPS
}

fn cell_pt(p: Point) -> (i64, i64) {
    ((p.x as f64 / CHAIN_EPS).floor() as i64, (p.y as f64 / CHAIN_EPS).floor() as i64)
}

fn make_graphic(geom: GraphicGeom, width: Nm, filled: bool, net: NetId) -> Graphic {
    Graphic {
        geom,
        layer: LayerId::EDGE_CUTS,
        width,
        filled,
        net,
        uuid: String::new(),
    }
}

fn extract_loops<'a, I: IntoIterator<Item = &'a Graphic>>(graphics: I) -> Vec<ClosedLoop> {
    let mut loops = Vec::new();
    let mut raw_edges: Vec<LoopEdge> = Vec::new();

    for g in graphics.into_iter().filter(|g| g.layer == LayerId::EDGE_CUTS) {
        match &g.geom {
            GraphicGeom::Simple(Shape::Rect { a, b }) => {
                let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
                let (y0, y1) = (a.y.min(b.y), a.y.max(b.y));
                let pts = [
                    Point { x: x0, y: y0 },
                    Point { x: x1, y: y0 },
                    Point { x: x1, y: y1 },
                    Point { x: x0, y: y1 },
                ];
                let edges = (0..4)
                    .map(|i| LoopEdge {
                        a: pts[i],
                        b: pts[(i + 1) % 4],
                        is_arc: false,
                        uuid: g.uuid.clone(),
                        width: g.width,
                        filled: g.filled,
                        net: g.net,
                    })
                    .collect();
                let ring_pts: Vec<P> = pts.iter().copied().map(P::from).collect();
                let area = ring_area(&ring_pts);
                loops.push(ClosedLoop {
                    edges,
                    whole_graphic_uuid: Some(g.uuid.clone()),
                    ring_pts,
                    area,
                });
            }
            GraphicGeom::Poly(pts) => {
                let mut clean = pts.clone();
                if clean.len() > 1 && clean.first() == clean.last() {
                    clean.pop();
                }
                if clean.len() >= 3 {
                    let n = clean.len();
                    let edges = (0..n)
                        .map(|i| LoopEdge {
                            a: clean[i],
                            b: clean[(i + 1) % n],
                            is_arc: false,
                            uuid: g.uuid.clone(),
                            width: g.width,
                            filled: g.filled,
                            net: g.net,
                        })
                        .collect();
                    let ring_pts: Vec<P> = clean.iter().copied().map(P::from).collect();
                    let area = ring_area(&ring_pts);
                    loops.push(ClosedLoop {
                        edges,
                        whole_graphic_uuid: Some(g.uuid.clone()),
                        ring_pts,
                        area,
                    });
                }
            }
            GraphicGeom::Simple(Shape::Segment { a, b }) => {
                if !close_pts(*a, *b) {
                    raw_edges.push(LoopEdge {
                        a: *a,
                        b: *b,
                        is_arc: false,
                        uuid: g.uuid.clone(),
                        width: g.width,
                        filled: g.filled,
                        net: g.net,
                    });
                }
            }
            GraphicGeom::Simple(Shape::Arc { start, end, .. }) => {
                if !close_pts(*start, *end) {
                    raw_edges.push(LoopEdge {
                        a: *start,
                        b: *end,
                        is_arc: true,
                        uuid: g.uuid.clone(),
                        width: g.width,
                        filled: g.filled,
                        net: g.net,
                    });
                }
            }
            GraphicGeom::Simple(Shape::Circle { .. }) | GraphicGeom::Text { .. } => {}
        }
    }

    chain_raw_edges(raw_edges, &mut loops);
    loops
}

fn chain_raw_edges(raw: Vec<LoopEdge>, loops: &mut Vec<ClosedLoop>) {
    let n = raw.len();
    if n < 2 {
        return;
    }

    let mut grid: BTreeMap<(i64, i64), Vec<(usize, usize)>> = BTreeMap::new();
    for (i, e) in raw.iter().enumerate() {
        grid.entry(cell_pt(e.a)).or_default().push((i, 0));
        grid.entry(cell_pt(e.b)).or_default().push((i, 1));
    }

    let endpoint = |idx: usize, end: usize| if end == 0 { raw[idx].a } else { raw[idx].b };

    let mut used = vec![false; n];
    for start in 0..n {
        if used[start] {
            continue;
        }
        let mut chain: Vec<(usize, bool)> = Vec::new();
        used[start] = true;
        chain.push((start, false));

        let loop_start = raw[start].a;
        let mut cur_pt = raw[start].b;
        let mut closed = false;

        loop {
            if chain.len() >= 2 && close_pts(cur_pt, loop_start) {
                closed = true;
                break;
            }
            let (cx, cy) = cell_pt(cur_pt);
            let mut next_found: Option<(usize, usize)> = None;
            'search: for dx in -1..=1 {
                for dy in -1..=1 {
                    if let Some(bucket) = grid.get(&(cx + dx, cy + dy)) {
                        for &(j, ej) in bucket {
                            if !used[j] && close_pts(cur_pt, endpoint(j, ej)) {
                                next_found = Some((j, ej));
                                break 'search;
                            }
                        }
                    }
                }
            }
            match next_found {
                Some((j, ej)) => {
                    used[j] = true;
                    let reversed = ej == 1;
                    chain.push((j, reversed));
                    cur_pt = endpoint(j, 1 - ej);
                }
                None => break,
            }
        }

        if closed {
            let edges: Vec<LoopEdge> = chain
                .into_iter()
                .map(|(idx, rev)| {
                    let mut e = raw[idx].clone();
                    if rev {
                        std::mem::swap(&mut e.a, &mut e.b);
                    }
                    e
                })
                .collect();
            let ring_pts: Vec<P> = edges.iter().map(|e| P::from(e.a)).collect();
            let area = ring_area(&ring_pts);
            loops.push(ClosedLoop {
                edges,
                whole_graphic_uuid: None,
                ring_pts,
                area,
            });
        }
    }
}

fn is_hole_loop(loops: &[ClosedLoop], idx: usize) -> bool {
    let Some(pt) = loops[idx].ring_pts.first().copied() else {
        return false;
    };
    let depth = loops
        .iter()
        .enumerate()
        .filter(|(j, other)| *j != idx && pt_in_poly(pt, &other.ring_pts))
        .count();
    depth % 2 == 1
}

#[derive(Clone)]
struct CornerCut {
    trim: f64,
    t1: Point,
    t2: Point,
    inserted: Shape,
}

fn compute_corner_cut(
    prev_pt: Point,
    vertex: Point,
    next_pt: Point,
    op: CornerOp,
    is_internal: bool,
) -> Result<CornerCut, bool> {
    // Returns Err(true) if skipped as non-internal, Err(false) if degenerate/collinear.
    let v_p = P::from(vertex);
    let d1 = P::from(prev_pt).sub(v_p);
    let d2 = P::from(next_pt).sub(v_p);
    let l1 = d1.len();
    let l2 = d2.len();
    if l1 < 1.0 || l2 < 1.0 {
        return Err(false);
    }
    let u = d1.mul(1.0 / l1);
    let v = d2.mul(1.0 / l2);

    let cos_theta = u.dot(v).clamp(-1.0, 1.0);
    if cos_theta >= 1.0 - 1e-9 || cos_theta <= -1.0 + 1e-9 {
        return Err(false);
    }

    if matches!(op, CornerOp::Dogbone { .. }) && !is_internal {
        return Err(true);
    }

    let theta = cos_theta.acos();
    let half = theta * 0.5;

    let trim = match op {
        CornerOp::Fillet { radius } => {
            if radius <= 0 {
                return Err(false);
            }
            (radius as f64) / half.tan()
        }
        CornerOp::Chamfer { distance } => {
            if distance <= 0 {
                return Err(false);
            }
            distance as f64
        }
        CornerOp::Dogbone { tool_diameter } => {
            if tool_diameter <= 0 {
                return Err(false);
            }
            let r = (tool_diameter as f64) * 0.5;
            2.0 * r * half.cos()
        }
    };

    let t1 = round_point(v_p.add(u.mul(trim)));
    let t2 = round_point(v_p.add(v.mul(trim)));

    let inserted = match op {
        CornerOp::Fillet { radius } => {
            let bis = u.add(v);
            let bis_len = bis.len();
            if bis_len < 1e-9 {
                return Err(false);
            }
            let b = bis.mul(1.0 / bis_len);
            let r = radius as f64;
            let center = v_p.add(b.mul(r / half.sin()));
            let mid = best_arc_mid(t1, t2, center.sub(b.mul(r)), r);
            Shape::Arc { start: t1, mid, end: t2 }
        }
        CornerOp::Chamfer { .. } => Shape::Segment { a: t1, b: t2 },
        CornerOp::Dogbone { .. } => Shape::Arc { start: t1, mid: vertex, end: t2 },
    };

    Ok(CornerCut { trim, t1, t2, inserted })
}

/// Compute the removals and additions needed to apply `op` to `graphics` (on `Edge.Cuts`).
///
/// If `selected` is `Some`, only corners whose incident edges (or parent `Rect`/`Poly`) are
/// present in `selected` are modified; if `None`, all `Edge.Cuts` corners are considered.
pub fn apply_corner_op<'a, I: IntoIterator<Item = &'a Graphic>>(
    graphics: I,
    selected: Option<&HashSet<String>>,
    op: CornerOp,
) -> CornerPlan {
    let loops = extract_loops(graphics);
    let mut plan = CornerPlan::default();

    for (loop_idx, lp) in loops.iter().enumerate() {
        let n = lp.edges.len();
        if n < 2 {
            continue;
        }
        let is_hole = is_hole_loop(&loops, loop_idx);
        let area_sign = if lp.area >= 0.0 { 1.0 } else { -1.0 };

        let mut cuts: Vec<Option<CornerCut>> = vec![None; n];
        let mut trim_start = vec![0.0f64; n];
        let mut trim_end = vec![0.0f64; n];
        let mut new_start: Vec<Option<Point>> = vec![None; n];
        let mut new_end: Vec<Option<Point>> = vec![None; n];

        for (i, cut_slot) in cuts.iter_mut().enumerate() {
            let prev_e = (i + n - 1) % n;
            let next_e = i;

            if lp.edges[prev_e].is_arc || lp.edges[next_e].is_arc {
                continue;
            }
            if let Some(sel) = selected
                && (!sel.contains(&lp.edges[prev_e].uuid) || !sel.contains(&lp.edges[next_e].uuid))
            {
                continue;
            }

            let prev_pt = lp.edges[prev_e].a;
            let vertex = lp.edges[next_e].a;
            let next_pt = lp.edges[next_e].b;

            let v_in = P::from(vertex).sub(P::from(prev_pt));
            let v_out = P::from(next_pt).sub(P::from(vertex));
            let is_convex = v_in.cross(v_out) * area_sign > 0.0;
            let is_internal = if is_hole { is_convex } else { !is_convex };

            let cut = match compute_corner_cut(prev_pt, vertex, next_pt, op, is_internal) {
                Ok(c) => c,
                Err(true) => {
                    plan.report.skipped_non_internal += 1;
                    continue;
                }
                Err(false) => continue,
            };

            let avail_prev = dist(lp.edges[prev_e].a, lp.edges[prev_e].b) - trim_start[prev_e];
            let avail_next = dist(lp.edges[next_e].a, lp.edges[next_e].b) - trim_end[next_e];
            if cut.trim > avail_prev + 1.0 || cut.trim > avail_next + 1.0 {
                plan.report.skipped_short += 1;
                continue;
            }

            trim_end[prev_e] = cut.trim;
            trim_start[next_e] = cut.trim;
            new_end[prev_e] = Some(cut.t1);
            new_start[next_e] = Some(cut.t2);
            *cut_slot = Some(cut);
            plan.report.applied += 1;
        }

        if cuts.iter().all(Option::is_none) {
            continue;
        }

        if let Some(whole_uuid) = &lp.whole_graphic_uuid {
            plan.removed_uuids.push(whole_uuid.clone());
            for i in 0..n {
                if let Some(cut) = &cuts[i] {
                    let e = &lp.edges[i];
                    plan.added_graphics.push(make_graphic(
                        GraphicGeom::Simple(cut.inserted),
                        e.width,
                        e.filled,
                        e.net,
                    ));
                }
                let e = &lp.edges[i];
                let a = new_start[i].unwrap_or(e.a);
                let b = new_end[i].unwrap_or(e.b);
                if dist(a, b) > 1.0 {
                    plan.added_graphics.push(make_graphic(
                        GraphicGeom::Simple(Shape::Segment { a, b }),
                        e.width,
                        e.filled,
                        e.net,
                    ));
                }
            }
        } else {
            for i in 0..n {
                if let Some(cut) = &cuts[i] {
                    let e = &lp.edges[i];
                    plan.added_graphics.push(make_graphic(
                        GraphicGeom::Simple(cut.inserted),
                        e.width,
                        e.filled,
                        e.net,
                    ));
                }
                if new_start[i].is_some() || new_end[i].is_some() {
                    let e = &lp.edges[i];
                    plan.removed_uuids.push(e.uuid.clone());
                    let a = new_start[i].unwrap_or(e.a);
                    let b = new_end[i].unwrap_or(e.b);
                    if dist(a, b) > 1.0 {
                        plan.added_graphics.push(make_graphic(
                            GraphicGeom::Simple(Shape::Segment { a, b }),
                            e.width,
                            e.filled,
                            e.net,
                        ));
                    }
                }
            }
        }
    }

    plan
}
