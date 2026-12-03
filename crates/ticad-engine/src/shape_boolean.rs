//! Boolean operations on closed graphic shapes: `shape.merge`, `shape.subtract`,
//! `shape.intersect` (T2.429, REQ_BRD_011).

use std::collections::{BTreeMap, HashSet};

use ticad_core::ops::ItemRef;
use ticad_core::{new_uuid, Op};
use ticad_geom::poly::{difference, fracture, intersection, ring_area, union, Polys, Rule};
use ticad_geom::prim::{ArcC, P};
use ticad_model::board::{Graphic, GraphicGeom, NetId, Shape};
use ticad_model::layer::LayerId;
use ticad_model::units::{Nm, Point};
use ticad_model::{Board, Item, ItemKind};

use crate::{Engine, EngineError, R};

const CIRCLE_STEPS: usize = 64;
const ARC_STEPS: usize = 16;
const CHAIN_EPS: f64 = 10_000.0;

/// Boolean operation on selected closed shapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShapeBoolOp {
    Merge,
    Subtract,
    Intersect,
}

#[derive(Clone)]
struct PreservedArc {
    mid: Point,
    samples: Vec<Point>,
}

#[derive(Clone)]
struct PreservedCircle {
    center: Point,
    radius: Nm,
    samples: Vec<Point>,
}

struct InputShape {
    order: usize,
    polys: Polys,
}

struct OpenPrim {
    order: usize,
    a: Point,
    b: Point,
    mid: Option<Point>,
}

fn close_pts(a: Point, b: Point) -> bool {
    (a.x as f64 - b.x as f64).abs() < CHAIN_EPS && (a.y as f64 - b.y as f64).abs() < CHAIN_EPS
}

fn cell_pt(p: Point) -> (i64, i64) {
    ((p.x as f64 / CHAIN_EPS).floor() as i64, (p.y as f64 / CHAIN_EPS).floor() as i64)
}

fn round_point(p: P) -> Point {
    Point { x: p.x.round() as Nm, y: p.y.round() as Nm }
}

fn normalized_ring(mut pts: Vec<P>) -> Polys {
    if ring_area(&pts) < 0.0 {
        pts.reverse();
    }
    Polys::ring(&pts)
}

fn sample_arc(start: Point, mid: Point, end: Point) -> Vec<Point> {
    let Some(arc) = ArcC::from_3pts(P::from(start), P::from(mid), P::from(end)) else {
        return vec![start, end];
    };
    let mut pts = Vec::with_capacity(ARC_STEPS + 1);
    pts.push(start);
    for i in 1..ARC_STEPS {
        pts.push(round_point(arc.point(i as f64 / ARC_STEPS as f64)));
    }
    pts.push(end);
    pts
}

fn sample_circle(center: Point, radius: Nm) -> Vec<Point> {
    let r = radius as f64;
    (0..CIRCLE_STEPS)
        .map(|i| {
            let ang = (i as f64) * std::f64::consts::TAU / (CIRCLE_STEPS as f64);
            Point {
                x: (center.x as f64 + r * ang.cos()).round() as Nm,
                y: (center.y as f64 + r * ang.sin()).round() as Nm,
            }
        })
        .collect()
}

fn chain_open_prims(
    prims: Vec<OpenPrim>,
    preserved_arcs: &mut Vec<PreservedArc>,
) -> R<Vec<InputShape>> {
    if prims.is_empty() {
        return Ok(Vec::new());
    }
    let mut adj: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    for (idx, p) in prims.iter().enumerate() {
        adj.entry(cell_pt(p.a)).or_default().push(idx);
        adj.entry(cell_pt(p.b)).or_default().push(idx);
    }

    let mut used = vec![false; prims.len()];
    let mut shapes = Vec::new();

    for start_idx in 0..prims.len() {
        if used[start_idx] {
            continue;
        }
        used[start_idx] = true;
        let first = &prims[start_idx];
        let loop_start = first.a;
        let mut cur = first.b;
        let mut min_order = first.order;
        let mut chain: Vec<(usize, bool)> = vec![(start_idx, false)];

        while !close_pts(cur, loop_start) {
            let c = cell_pt(cur);
            let mut next_edge: Option<(usize, bool)> = None;
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if let Some(list) = adj.get(&(c.0 + dx, c.1 + dy)) {
                        for &cand in list {
                            if used[cand] {
                                continue;
                            }
                            let p = &prims[cand];
                            if close_pts(cur, p.a) {
                                next_edge = Some((cand, false));
                                break;
                            } else if close_pts(cur, p.b) {
                                next_edge = Some((cand, true));
                                break;
                            }
                        }
                    }
                    if next_edge.is_some() {
                        break;
                    }
                }
                if next_edge.is_some() {
                    break;
                }
            }
            let Some((ni, rev)) = next_edge else {
                return Err(EngineError("selected segment/arc graphics do not form a closed shape".into()));
            };
            used[ni] = true;
            min_order = min_order.min(prims[ni].order);
            cur = if rev { prims[ni].a } else { prims[ni].b };
            chain.push((ni, rev));
        }

        if chain.len() < 2 {
            return Err(EngineError("selected segment/arc graphics do not form a closed shape".into()));
        }

        let mut ring = Vec::new();
        for (idx, rev) in chain {
            let p = &prims[idx];
            let (s, e) = if rev { (p.b, p.a) } else { (p.a, p.b) };
            if let Some(mid) = p.mid {
                let samples = sample_arc(s, mid, e);
                for &pt in &samples[..samples.len() - 1] {
                    ring.push(P::from(pt));
                }
                preserved_arcs.push(PreservedArc { mid, samples });
            } else {
                ring.push(P::from(s));
            }
        }
        if ring.len() < 3 || ring_area(&ring).abs() < 1.0 {
            return Err(EngineError("closed segment/arc loop has zero area".into()));
        }
        shapes.push(InputShape { order: min_order, polys: normalized_ring(ring) });
    }

    Ok(shapes)
}

fn match_preserved_arc(ring: &[Point], start_idx: usize, arc: &PreservedArc) -> Option<(usize, Shape)> {
    let n = ring.len();
    let k = arc.samples.len() - 1;
    if k == 0 || n < k {
        return None;
    }
    let forward = (0..=k).all(|j| ring[(start_idx + j) % n] == arc.samples[j]);
    if forward {
        return Some((
            k,
            Shape::Arc {
                start: arc.samples[0],
                mid: arc.mid,
                end: arc.samples[k],
            },
        ));
    }
    let backward = (0..=k).all(|j| ring[(start_idx + j) % n] == arc.samples[k - j]);
    if backward {
        return Some((
            k,
            Shape::Arc {
                start: arc.samples[k],
                mid: arc.mid,
                end: arc.samples[0],
            },
        ));
    }
    None
}

fn match_preserved_circle(ring: &[Point], circle: &PreservedCircle) -> bool {
    let n = circle.samples.len();
    if ring.len() != n || n == 0 {
        return false;
    }
    for start in 0..n {
        if ring[0] != circle.samples[start] {
            continue;
        }
        if (0..n).all(|j| ring[j] == circle.samples[(start + j) % n])
            || (0..n).all(|j| ring[j] == circle.samples[(start + n - j) % n])
        {
            return true;
        }
    }
    false
}

fn ring_to_graphics(
    pts: Vec<Point>,
    arcs: &[PreservedArc],
    circles: &[PreservedCircle],
    layer: LayerId,
    width: Nm,
    filled: bool,
    net: NetId,
) -> Vec<Graphic> {
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }

    for circle in circles {
        if match_preserved_circle(&pts, circle) {
            return vec![Graphic {
                geom: GraphicGeom::Simple(Shape::Circle {
                    center: circle.center,
                    radius: circle.radius,
                }),
                layer,
                width,
                filled,
                net,
                uuid: new_uuid(),
            }];
        }
    }

    if !arcs.is_empty() {
        // Find all preserved arcs in this ring.
        let mut edge_arcs: Vec<(usize, usize, Shape)> = Vec::new();
        let mut covered = vec![false; n];
        let mut i = 0;
        while i < n {
            if covered[i] {
                i += 1;
                continue;
            }
            let mut matched = None;
            for arc in arcs {
                if let Some((k, shape)) = match_preserved_arc(&pts, i, arc)
                    && (0..k).all(|j| !covered[(i + j) % n])
                {
                    matched = Some((k, shape));
                    break;
                }
            }
            if let Some((k, shape)) = matched {
                for j in 0..k {
                    covered[(i + j) % n] = true;
                }
                edge_arcs.push((i, k, shape));
                i += k;
            } else {
                i += 1;
            }
        }

        if !edge_arcs.is_empty() {
            let mut out = Vec::new();
            let mut idx = 0;
            // Walk edges in order, emitting preserved arcs and straight segments.
            let arc_starts: BTreeMap<usize, (usize, Shape)> =
                edge_arcs.into_iter().map(|(s, k, sh)| (s, (k, sh))).collect();
            while idx < n {
                if let Some((k, shape)) = arc_starts.get(&idx) {
                    out.push(Graphic {
                        geom: GraphicGeom::Simple(*shape),
                        layer,
                        width,
                        filled,
                        net,
                        uuid: new_uuid(),
                    });
                    idx += k;
                } else {
                    if !covered[idx] {
                        let a = pts[idx];
                        let b = pts[(idx + 1) % n];
                        out.push(Graphic {
                            geom: GraphicGeom::Simple(Shape::Segment { a, b }),
                            layer,
                            width,
                            filled,
                            net,
                            uuid: new_uuid(),
                        });
                    }
                    idx += 1;
                }
            }
            return out;
        }
    }

    vec![Graphic {
        geom: GraphicGeom::Poly(pts),
        layer,
        width,
        filled,
        net,
        uuid: new_uuid(),
    }]
}

/// Plan a boolean operation on `uuids` (in selection order), returning the commit operations
/// and a human-readable summary.
pub fn plan_shape_boolean(board: &Board, uuids: &[String], op: ShapeBoolOp) -> R<(Vec<Op>, String)> {
    let mut seen = HashSet::new();
    let mut ordered_uuids = Vec::with_capacity(uuids.len());
    for u in uuids {
        if seen.insert(u.as_str()) {
            ordered_uuids.push(u.as_str());
        }
    }
    if ordered_uuids.is_empty() {
        return Err(EngineError("select at least two closed graphics".into()));
    }

    let mut first_graphic: Option<&Graphic> = None;
    let mut shapes: Vec<InputShape> = Vec::new();
    let mut open_prims: Vec<OpenPrim> = Vec::new();
    let mut preserved_circles: Vec<PreservedCircle> = Vec::new();

    for (order, uuid) in ordered_uuids.iter().enumerate() {
        let g = board
            .graphics
            .iter()
            .find(|g| g.uuid == *uuid)
            .ok_or_else(|| EngineError(format!("graphic '{uuid}' not found")))?;
        if first_graphic.is_none() {
            first_graphic = Some(g);
        }
        match &g.geom {
            GraphicGeom::Simple(Shape::Rect { a, b }) => {
                if (a.x - b.x).abs() == 0 || (a.y - b.y).abs() == 0 {
                    return Err(EngineError(format!("rectangle '{uuid}' has zero area")));
                }
                let ring = vec![
                    P::from(*a),
                    P::from(Point::new(b.x, a.y)),
                    P::from(*b),
                    P::from(Point::new(a.x, b.y)),
                ];
                shapes.push(InputShape { order, polys: normalized_ring(ring) });
            }
            GraphicGeom::Simple(Shape::Circle { center, radius }) => {
                if *radius <= 0 {
                    return Err(EngineError(format!("circle '{uuid}' must have positive radius")));
                }
                let samples = sample_circle(*center, *radius);
                let ring: Vec<P> = samples.iter().map(|&p| P::from(p)).collect();
                preserved_circles.push(PreservedCircle {
                    center: *center,
                    radius: *radius,
                    samples,
                });
                shapes.push(InputShape { order, polys: normalized_ring(ring) });
            }
            GraphicGeom::Poly(pts) => {
                if pts.len() < 3 {
                    return Err(EngineError(format!("polygon '{uuid}' needs at least 3 points")));
                }
                let ring: Vec<P> = pts.iter().map(|&p| P::from(p)).collect();
                if ring_area(&ring).abs() < 1.0 {
                    return Err(EngineError(format!("polygon '{uuid}' has zero area")));
                }
                shapes.push(InputShape { order, polys: normalized_ring(ring) });
            }
            GraphicGeom::Simple(Shape::Segment { a, b }) => {
                open_prims.push(OpenPrim { order, a: *a, b: *b, mid: None });
            }
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
                open_prims.push(OpenPrim { order, a: *start, b: *end, mid: Some(*mid) });
            }
            GraphicGeom::Text { .. } => {
                return Err(EngineError(format!("text graphic '{uuid}' is not a closed shape")));
            }
        }
    }

    let mut preserved_arcs = Vec::new();
    shapes.extend(chain_open_prims(open_prims, &mut preserved_arcs)?);
    shapes.sort_by_key(|s| s.order);

    if shapes.len() < 2 {
        return Err(EngineError("shape boolean requires at least two closed shapes".into()));
    }

    let first = first_graphic.expect("non-empty ordered_uuids");
    let target_layer = first.layer;
    let width = first.width;
    let filled = first.filled;
    let net = first.net;

    let result = match op {
        ShapeBoolOp::Merge => {
            let mut acc = shapes[0].polys.clone();
            for s in &shapes[1..] {
                acc = union(acc, s.polys.clone(), Rule::NonZero);
            }
            acc
        }
        ShapeBoolOp::Subtract => {
            let minuend = shapes[0].polys.clone();
            let mut subtrahend = Polys::new();
            for s in &shapes[1..] {
                subtrahend.extend(s.polys.clone());
            }
            difference(minuend, subtrahend, Rule::NonZero)
        }
        ShapeBoolOp::Intersect => {
            let mut acc = shapes[0].polys.clone();
            for s in &shapes[1..] {
                acc = intersection(acc, s.polys.clone(), Rule::NonZero);
            }
            acc
        }
    };

    let out_rings: Vec<Vec<P>> = if target_layer != LayerId::EDGE_CUTS && filled {
        fracture(&result)
    } else {
        result.rings()
    };

    let mut ops: Vec<Op> = ordered_uuids
        .iter()
        .map(|u| Op::Remove(ItemRef::new(ItemKind::Graphic, (*u).to_owned())))
        .collect();

    let mut added_rings = 0usize;
    for ring in out_rings {
        if ring.len() < 3 || ring_area(&ring).abs() < 1.0 {
            continue;
        }
        added_rings += 1;
        let pts: Vec<Point> = ring.into_iter().map(round_point).collect();
        for g in ring_to_graphics(pts, &preserved_arcs, &preserved_circles, target_layer, width, filled, net) {
            ops.push(Op::Add(Item::Graphic(g)));
        }
    }

    let verb = match op {
        ShapeBoolOp::Merge => "merged",
        ShapeBoolOp::Subtract => "subtracted",
        ShapeBoolOp::Intersect => "intersected",
    };
    let summary = format!(
        "{verb} {} shape(s) -> {added_rings} ring(s) on {target_layer}",
        shapes.len()
    );
    Ok((ops, summary))
}

impl Engine {
    /// Perform a boolean operation (`merge`, `subtract`, or `intersect`) on the selected
    /// closed graphics (identified by `uuids` in selection order), replacing the inputs on
    /// the layer of the first selected shape in one commit.
    pub fn shape_boolean(&mut self, uuids: &[String], op: ShapeBoolOp) -> R<String> {
        let (ops, summary) = {
            let board = self.board()?;
            plan_shape_boolean(board, uuids, op)?
        };
        self.apply(ops)?;
        Ok(summary)
    }
}
