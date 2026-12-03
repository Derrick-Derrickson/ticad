//! Shared vertex and edge editing for polygon-like objects: board outlines,
//! copper zones, rule areas, and graphic polygons (T2.430, REQ_BRD_004, REQ_RTE_126).
//!
//! ## Vertex and edge numbering
//!
//! For any polygon ring with `N >= 3` vertices `v[0], v[1], ..., v[N - 1]`:
//! - Vertex `index` (`0 <= index < N`) is `v[index]`.
//! - Edge `edge` (`0 <= edge < N`) is the directed segment from `v[edge]` to `v[(edge + 1) % N]`.
//!
//! ### How `v[0]` and ring direction are determined
//!
//! - **Chained `Edge.Cuts` loop** (`gr_line` / `gr_arc` segments): `v[0]` is `start` of the
//!   first `Edge.Cuts` graphic in board storage order (for the largest closed loop when
//!   `item = "outline"`), and the ring follows that graphic's `start -> end` direction.
//! - **Rectangle (`gr_rect`)**: `rect_vertices` orders vertices clockwise in board Y-down
//!   coordinates: `v[0]` = top-left `(min_x, min_y)`, `v[1]` = top-right `(max_x, min_y)`,
//!   `v[2]` = bottom-right `(max_x, max_y)`, `v[3]` = bottom-left `(min_x, max_y)`.
//! - **Zone, rule area, or graphic polygon (`gr_poly`)**: uses its stored point order
//!   (`v[0]` is the first stored point, following the stored sequence).
//!
//! Vertex order is preserved across edits (when `v[0]` is deleted, `v[1]` becomes `v[0]`):
//! - `vertex.move` updates `v[index]` in place.
//! - `vertex.add` inserts the new vertex at `edge + 1` (splitting edge `edge`; arc edges
//!   are split into two arcs along the same circle).
//! - `vertex.delete` removes `v[index]` (refused when `N <= 3` or when an adjacent
//!   `ChainedLoop` edge is an arc).
//! - `edge.move` translates both `v[edge]` and `v[(edge + 1) % N]` by `(dx, dy)`.
//! - `edge.to_arc` converts edge `edge` into a circular arc with sagitta `height`
//!   (using `Shape::Arc` on `Edge.Cuts` or sampled arc points on polygon rings;
//!   `height = 0` straightens an existing `ChainedLoop` arc or is a no-op on straight edges).
//!
//! Self-intersecting results are allowed and never silently repaired; contour
//! validation (`ticad_geom::contour::chain`) reports them as defects.

use std::collections::BTreeMap;

use ticad_core::ops::ItemRef;
use ticad_core::{new_uuid, Op};
use ticad_geom::poly::ring_area;
use ticad_geom::prim::{ArcC, P};
use ticad_model::board::{Board, Graphic, GraphicGeom, NetId, Shape, Zone};
use ticad_model::layer::LayerId;
use ticad_model::units::{Nm, Point};
use ticad_model::{Item, ItemKind};

use crate::{Engine, EngineError, R};

const CHAIN_EPS_NM: f64 = 10_000.0;
const ARC_APPROX_TOLERANCE_NM: f64 = 10_000.0;

#[derive(Clone)]
struct ChainSeg {
    graphic_idx: usize,
    uuid: String,
    layer: LayerId,
    width: Nm,
    filled: bool,
    net: NetId,
    start: Point,
    end: Point,
    mid: Option<Point>,
    reversed: bool,
}

enum Target {
    Zone(usize),
    GraphicPoly(usize),
    GraphicRect(usize),
    ChainedLoop(Vec<ChainSeg>),
}

fn close_pts(a: Point, b: Point) -> bool {
    (a.x as f64 - b.x as f64).abs() < CHAIN_EPS_NM
        && (a.y as f64 - b.y as f64).abs() < CHAIN_EPS_NM
}

fn cell_pt(p: Point) -> (i64, i64) {
    (
        (p.x as f64 / CHAIN_EPS_NM).floor() as i64,
        (p.y as f64 / CHAIN_EPS_NM).floor() as i64,
    )
}

fn rect_vertices(a: Point, b: Point) -> Vec<Point> {
    let (x0, x1) = (a.x.min(b.x), a.x.max(b.x));
    let (y0, y1) = (a.y.min(b.y), a.y.max(b.y));
    vec![
        Point { x: x0, y: y0 },
        Point { x: x1, y: y0 },
        Point { x: x1, y: y1 },
        Point { x: x0, y: y1 },
    ]
}

fn extract_chained_loops(board: &Board, layer: LayerId) -> Vec<Vec<ChainSeg>> {
    struct RawSeg {
        graphic_idx: usize,
        a: Point,
        b: Point,
        mid: Option<Point>,
    }

    let mut raw = Vec::new();
    for (idx, g) in board.graphics.iter().enumerate() {
        if g.layer != layer {
            continue;
        }
        match &g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) => {
                raw.push(RawSeg { graphic_idx: idx, a: *a, b: *b, mid: None });
            }
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
                raw.push(RawSeg { graphic_idx: idx, a: *start, b: *end, mid: Some(*mid) });
            }
            _ => {}
        }
    }

    let mut grid: BTreeMap<(i64, i64), Vec<usize>> = BTreeMap::new();
    for (i, s) in raw.iter().enumerate() {
        grid.entry(cell_pt(s.a)).or_default().push(i);
        grid.entry(cell_pt(s.b)).or_default().push(i);
    }

    let mut used = vec![false; raw.len()];
    let mut loops = Vec::new();

    for start_i in 0..raw.len() {
        if used[start_i] {
            continue;
        }
        used[start_i] = true;
        let first = &raw[start_i];
        let g0 = &board.graphics[first.graphic_idx];
        let mut chain = vec![ChainSeg {
            graphic_idx: first.graphic_idx,
            uuid: g0.uuid.clone(),
            layer: g0.layer,
            width: g0.width,
            filled: g0.filled,
            net: g0.net,
            start: first.a,
            end: first.b,
            mid: first.mid,
            reversed: false,
        }];
        let loop_start = first.a;
        let mut cur = first.b;

        loop {
            if chain.len() >= 3 && close_pts(cur, loop_start) {
                if let Some(last) = chain.last_mut() {
                    last.end = loop_start;
                }
                loops.push(chain);
                break;
            }
            let c = cell_pt(cur);
            let mut next_seg = None;
            'search: for dx in -1..=1 {
                for dy in -1..=1 {
                    if let Some(cands) = grid.get(&(c.0 + dx, c.1 + dy)) {
                        for &cand in cands {
                            if used[cand] {
                                continue;
                            }
                            let r = &raw[cand];
                            if close_pts(cur, r.a) {
                                next_seg = Some((cand, false));
                                break 'search;
                            }
                            if close_pts(cur, r.b) {
                                next_seg = Some((cand, true));
                                break 'search;
                            }
                        }
                    }
                }
            }
            let Some((cand, rev)) = next_seg else {
                break;
            };
            used[cand] = true;
            let r = &raw[cand];
            let g = &board.graphics[r.graphic_idx];
            let (s, e) = if rev { (r.b, r.a) } else { (r.a, r.b) };
            chain.push(ChainSeg {
                graphic_idx: r.graphic_idx,
                uuid: g.uuid.clone(),
                layer: g.layer,
                width: g.width,
                filled: g.filled,
                net: g.net,
                start: s,
                end: e,
                mid: r.mid,
                reversed: rev,
            });
            cur = e;
        }
    }

    loops
}

fn loop_abs_area(segs: &[ChainSeg]) -> f64 {
    let pts: Vec<P> = segs.iter().map(|s| P::from(s.start)).collect();
    ring_area(&pts).abs()
}

fn graphic_loop_abs_area(g: &Graphic) -> f64 {
    match &g.geom {
        GraphicGeom::Poly(pts) => {
            let ps: Vec<P> = pts.iter().map(|&p| P::from(p)).collect();
            ring_area(&ps).abs()
        }
        GraphicGeom::Simple(Shape::Rect { a, b }) => {
            ((b.x - a.x) as f64).abs() * ((b.y - a.y) as f64).abs()
        }
        _ => 0.0,
    }
}

fn resolve_outline_target(board: &Board) -> R<Target> {
    let mut best_area = -1.0;
    let mut best: Option<Target> = None;

    for (idx, g) in board.graphics.iter().enumerate() {
        if g.layer != LayerId::EDGE_CUTS {
            continue;
        }
        match &g.geom {
            GraphicGeom::Poly(_) => {
                let area = graphic_loop_abs_area(g);
                if area > best_area {
                    best_area = area;
                    best = Some(Target::GraphicPoly(idx));
                }
            }
            GraphicGeom::Simple(Shape::Rect { .. }) => {
                let area = graphic_loop_abs_area(g);
                if area > best_area {
                    best_area = area;
                    best = Some(Target::GraphicRect(idx));
                }
            }
            _ => {}
        }
    }

    for lp in extract_chained_loops(board, LayerId::EDGE_CUTS) {
        let area = loop_abs_area(&lp);
        if area > best_area {
            best_area = area;
            best = Some(Target::ChainedLoop(lp));
        }
    }

    best.ok_or_else(|| EngineError("no closed board outline found on Edge.Cuts".into()))
}

fn resolve_target(board: &Board, item: &str) -> R<Target> {
    let item = item.trim();
    if item.is_empty() {
        return Err(EngineError("item selector must not be empty".into()));
    }
    if item.eq_ignore_ascii_case("outline") {
        return resolve_outline_target(board);
    }

    // 1. Exact UUID match on Zone (covers copper zones and rule areas).
    if let Some(idx) = board.zones.iter().position(|z| z.uuid == item) {
        return Ok(Target::Zone(idx));
    }

    // 2. Exact UUID match on Graphic.
    if let Some(idx) = board.graphics.iter().position(|g| g.uuid == item) {
        return target_from_graphic(board, idx);
    }

    // 3. Unique zone name or UUID prefix (>= 4 chars).
    let mut zone_matches: Vec<usize> = board
        .zones
        .iter()
        .enumerate()
        .filter(|(_, z)| (!z.name.is_empty() && z.name == item) || (item.len() >= 4 && z.uuid.starts_with(item)))
        .map(|(i, _)| i)
        .collect();
    let graphic_prefix_matches: Vec<usize> = if item.len() >= 4 {
        board
            .graphics
            .iter()
            .enumerate()
            .filter(|(_, g)| g.uuid.starts_with(item))
            .map(|(i, _)| i)
            .collect()
    } else {
        Vec::new()
    };

    if zone_matches.len() + graphic_prefix_matches.len() == 1 {
        if let Some(zi) = zone_matches.pop() {
            return Ok(Target::Zone(zi));
        }
        return target_from_graphic(board, graphic_prefix_matches[0]);
    }
    if zone_matches.len() + graphic_prefix_matches.len() > 1 {
        return Err(EngineError(format!("ambiguous item selector '{item}'")));
    }

    Err(EngineError(format!("no polygon-like item found matching '{item}'")))
}

fn target_from_graphic(board: &Board, idx: usize) -> R<Target> {
    let g = &board.graphics[idx];
    match &g.geom {
        GraphicGeom::Poly(_) => Ok(Target::GraphicPoly(idx)),
        GraphicGeom::Simple(Shape::Rect { .. }) => Ok(Target::GraphicRect(idx)),
        GraphicGeom::Simple(Shape::Segment { .. } | Shape::Arc { .. }) => {
            for lp in extract_chained_loops(board, g.layer) {
                if lp.iter().any(|s| s.graphic_idx == idx) {
                    return Ok(Target::ChainedLoop(lp));
                }
            }
            Err(EngineError(format!(
                "graphic '{}' is not part of a closed outline loop",
                g.uuid
            )))
        }
        GraphicGeom::Simple(Shape::Circle { .. }) => {
            Err(EngineError(format!("circle '{}' does not have editable vertices", g.uuid)))
        }
        GraphicGeom::Text { .. } => {
            Err(EngineError(format!("text '{}' does not have editable vertices", g.uuid)))
        }
    }
}

fn fmt_mm_coord(nm: Nm) -> String {
    let mm = nm as f64 / 1_000_000.0;
    let s = format!("{mm:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".to_string() } else { s.to_string() }
}

fn target_vertices(board: &Board, target: &Target) -> Vec<Point> {
    match target {
        Target::Zone(zi) => board.zones[*zi].outline.first().cloned().unwrap_or_default(),
        Target::GraphicPoly(gi) => match &board.graphics[*gi].geom {
            GraphicGeom::Poly(pts) => pts.clone(),
            _ => Vec::new(),
        },
        Target::GraphicRect(gi) => match &board.graphics[*gi].geom {
            GraphicGeom::Simple(Shape::Rect { a, b }) => rect_vertices(*a, *b),
            _ => Vec::new(),
        },
        Target::ChainedLoop(segs) => segs.iter().map(|s| s.start).collect(),
    }
}

fn fmt_vertex_summary(pts: &[Point]) -> String {
    let n = pts.len();
    let fmt_one = |i: usize, p: Point| format!("{i}:({},{})", fmt_mm_coord(p.x), fmt_mm_coord(p.y));
    if n <= 12 {
        let list: Vec<String> = pts.iter().enumerate().map(|(i, &p)| fmt_one(i, p)).collect();
        format!("{n} vertices: [{}]", list.join(", "))
    } else {
        let head: Vec<String> = pts.iter().take(6).enumerate().map(|(i, &p)| fmt_one(i, p)).collect();
        let tail: Vec<String> = pts.iter().enumerate().skip(n - 3).map(|(i, &p)| fmt_one(i, p)).collect();
        format!("{n} vertices: [{}, ..., {}]", head.join(", "), tail.join(", "))
    }
}

fn describe_target_vertices(board: &Board, item: &str) -> String {
    match resolve_target(board, item) {
        Ok(t) => fmt_vertex_summary(&target_vertices(board, &t)),
        Err(_) => String::new(),
    }
}

fn split_arc_segment(s: &ChainSeg, edge: usize, pos: Point) -> R<(Graphic, Graphic)> {
    let Some(m) = s.mid else {
        return Ok((
            make_line_graphic(s.layer, s.width, s.filled, s.net, s.start, pos, s.uuid.clone()),
            make_line_graphic(s.layer, s.width, s.filled, s.net, pos, s.end, new_uuid()),
        ));
    };
    let Some(arc) = ArcC::from_3pts(P::from(s.start), P::from(m), P::from(s.end)) else {
        return Err(EngineError(format!(
            "cannot split arc edge {edge}: degenerate arc geometry"
        )));
    };
    let pos_p = P::from(pos);
    let a_pos = (pos_p.y - arc.c.y).atan2(pos_p.x - arc.c.x);
    if !arc.contains_angle(a_pos) {
        return Err(EngineError(format!(
            "cannot split arc edge {edge}: new vertex is outside the arc's angular span"
        )));
    }
    let tau = std::f64::consts::TAU;
    let t = if arc.sweep >= 0.0 {
        (a_pos - arc.a0).rem_euclid(tau) / arc.sweep
    } else {
        -((arc.a0 - a_pos).rem_euclid(tau)) / arc.sweep
    };
    if !(1e-6..=(1.0 - 1e-6)).contains(&t) || close_pts(pos, s.start) || close_pts(pos, s.end) {
        return Err(EngineError(format!(
            "cannot split arc edge {edge}: new vertex coincides with an arc endpoint"
        )));
    }
    let p1 = arc.point(t * 0.5);
    let p2 = arc.point((t + 1.0) * 0.5);
    let mid1 = Point { x: p1.x.round() as Nm, y: p1.y.round() as Nm };
    let mid2 = Point { x: p2.x.round() as Nm, y: p2.y.round() as Nm };
    let first = ChainSeg {
        graphic_idx: s.graphic_idx,
        uuid: s.uuid.clone(),
        layer: s.layer,
        width: s.width,
        filled: s.filled,
        net: s.net,
        start: s.start,
        end: pos,
        mid: Some(mid1),
        reversed: false,
    };
    let second = ChainSeg {
        graphic_idx: s.graphic_idx,
        uuid: new_uuid(),
        layer: s.layer,
        width: s.width,
        filled: s.filled,
        net: s.net,
        start: pos,
        end: s.end,
        mid: Some(mid2),
        reversed: false,
    };
    Ok((seg_to_graphic(&first), seg_to_graphic(&second)))
}

fn check_index(index: usize, len: usize, kind: &str) -> R<()> {
    if index >= len {
        return Err(EngineError(format!(
            "{kind} {index} out of range (polygon has {len} vertices)"
        )));
    }
    Ok(())
}

fn make_line_graphic(layer: LayerId, width: Nm, filled: bool, net: NetId, a: Point, b: Point, uuid: String) -> Graphic {
    Graphic {
        geom: GraphicGeom::Simple(Shape::Segment { a, b }),
        layer,
        width,
        filled,
        net,
        uuid,
    }
}

fn seg_to_graphic(seg: &ChainSeg) -> Graphic {
    let (a, b) = if seg.reversed {
        (seg.end, seg.start)
    } else {
        (seg.start, seg.end)
    };
    let geom = match seg.mid {
        Some(mid) => GraphicGeom::Simple(Shape::Arc { start: a, mid, end: b }),
        None => GraphicGeom::Simple(Shape::Segment { a, b }),
    };
    Graphic {
        geom,
        layer: seg.layer,
        width: seg.width,
        filled: seg.filled,
        net: seg.net,
        uuid: seg.uuid.clone(),
    }
}

fn shift_arc_mid(old_a: Point, old_b: Point, old_mid: Point, new_a: Point, new_b: Point) -> Point {
    let da_x = new_a.x - old_a.x;
    let da_y = new_a.y - old_a.y;
    let db_x = new_b.x - old_b.x;
    let db_y = new_b.y - old_b.y;
    Point {
        x: old_mid.x + (da_x + db_x) / 2,
        y: old_mid.y + (da_y + db_y) / 2,
    }
}

fn arc_midpoint_for_sagitta(a: Point, b: Point, height_nm: Nm) -> R<Point> {
    let dx = (b.x - a.x) as f64;
    let dy = (b.y - a.y) as f64;
    let len = dx.hypot(dy);
    if len < 1.0 {
        return Err(EngineError("edge has zero length".into()));
    }
    let nx = -dy / len;
    let ny = dx / len;
    let mx = (a.x as f64 + b.x as f64) * 0.5 + nx * (height_nm as f64);
    let my = (a.y as f64 + b.y as f64) * 0.5 + ny * (height_nm as f64);
    Ok(Point { x: mx.round() as Nm, y: my.round() as Nm })
}

fn sample_arc_interior(start: Point, mid: Point, end: Point) -> Vec<Point> {
    let Some(arc) = ArcC::from_3pts(P::from(start), P::from(mid), P::from(end)) else {
        return Vec::new();
    };
    let ratio = if arc.r > ARC_APPROX_TOLERANCE_NM {
        (1.0 - ARC_APPROX_TOLERANCE_NM / arc.r).clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let max_half_step = ratio.acos().max(1e-4);
    let steps = ((arc.sweep.abs() / (2.0 * max_half_step)).ceil() as usize).clamp(8, 256);
    (1..steps)
        .map(|i| {
            let p = arc.point(i as f64 / steps as f64);
            Point { x: p.x.round() as Nm, y: p.y.round() as Nm }
        })
        .collect()
}

fn edit_ring_vertex_move(pts: &mut [Point], index: usize, pos: Point) -> R<()> {
    check_index(index, pts.len(), "vertex index")?;
    pts[index] = pos;
    Ok(())
}

fn edit_ring_vertex_add(pts: &mut Vec<Point>, edge: usize, pos: Point) -> R<()> {
    check_index(edge, pts.len(), "edge index")?;
    pts.insert(edge + 1, pos);
    Ok(())
}

fn edit_ring_vertex_delete(pts: &mut Vec<Point>, index: usize) -> R<()> {
    check_index(index, pts.len(), "vertex index")?;
    if pts.len() <= 3 {
        return Err(EngineError(
            "cannot delete vertex: a polygon requires at least 3 vertices".into(),
        ));
    }
    pts.remove(index);
    Ok(())
}

fn edit_ring_edge_move(pts: &mut [Point], edge: usize, delta: Point) -> R<()> {
    let n = pts.len();
    check_index(edge, n, "edge index")?;
    let next = (edge + 1) % n;
    pts[edge].x += delta.x;
    pts[edge].y += delta.y;
    pts[next].x += delta.x;
    pts[next].y += delta.y;
    Ok(())
}

fn edit_ring_edge_to_arc(pts: &mut Vec<Point>, edge: usize, height_nm: Nm) -> R<()> {
    let n = pts.len();
    check_index(edge, n, "edge index")?;
    if height_nm == 0 {
        return Ok(());
    }
    let next = (edge + 1) % n;
    let a = pts[edge];
    let b = pts[next];
    let mid = arc_midpoint_for_sagitta(a, b, height_nm)?;
    let interior = sample_arc_interior(a, mid, b);
    if interior.is_empty() {
        pts.insert(edge + 1, mid);
    } else {
        pts.splice((edge + 1)..(edge + 1), interior);
    }
    Ok(())
}

fn apply_zone_ring_edit<F>(zone: &Zone, edit: F) -> R<Vec<Op>>
where
    F: FnOnce(&mut Vec<Point>) -> R<()>,
{
    if zone.outline.is_empty() || zone.outline[0].len() < 3 {
        return Err(EngineError(format!("zone '{}' has no valid outline ring", zone.uuid)));
    }
    let mut updated = zone.clone();
    edit(&mut updated.outline[0])?;
    Ok(vec![Op::Replace(Item::Zone(updated))])
}

fn apply_graphic_ring_edit<F>(g: &Graphic, pts: Vec<Point>, edit: F) -> R<Vec<Op>>
where
    F: FnOnce(&mut Vec<Point>) -> R<()>,
{
    let mut ring = pts;
    edit(&mut ring)?;
    let mut updated = g.clone();
    updated.geom = GraphicGeom::Poly(ring);
    Ok(vec![Op::Replace(Item::Graphic(updated))])
}

impl Engine {
    /// Move vertex `index` of `item` to `(x_mm, y_mm)`.
    pub fn vertex_move(&mut self, item: &str, index: usize, pos_mm: (f64, f64)) -> R<String> {
        let pos = Point::mm(pos_mm.0, pos_mm.1);
        let ops = {
            let board = self.board()?;
            match resolve_target(board, item)? {
                Target::Zone(zi) => {
                    apply_zone_ring_edit(&board.zones[zi], |r| edit_ring_vertex_move(r, index, pos))?
                }
                Target::GraphicPoly(gi) => {
                    let g = &board.graphics[gi];
                    let GraphicGeom::Poly(pts) = &g.geom else { unreachable!() };
                    apply_graphic_ring_edit(g, pts.clone(), |r| edit_ring_vertex_move(r, index, pos))?
                }
                Target::GraphicRect(gi) => {
                    let g = &board.graphics[gi];
                    let GraphicGeom::Simple(Shape::Rect { a, b }) = &g.geom else { unreachable!() };
                    apply_graphic_ring_edit(g, rect_vertices(*a, *b), |r| {
                        edit_ring_vertex_move(r, index, pos)
                    })?
                }
                Target::ChainedLoop(mut segs) => {
                    let n = segs.len();
                    check_index(index, n, "vertex index")?;
                    let prev = (index + n - 1) % n;
                    let old_p = segs[index].start;
                    if let Some(m) = segs[prev].mid {
                        segs[prev].mid = Some(shift_arc_mid(segs[prev].start, old_p, m, segs[prev].start, pos));
                    }
                    segs[prev].end = pos;
                    if let Some(m) = segs[index].mid {
                        segs[index].mid = Some(shift_arc_mid(old_p, segs[index].end, m, pos, segs[index].end));
                    }
                    segs[index].start = pos;
                    vec![
                        Op::Replace(Item::Graphic(seg_to_graphic(&segs[prev]))),
                        Op::Replace(Item::Graphic(seg_to_graphic(&segs[index]))),
                    ]
                }
            }
        };
        self.apply(ops)?;
        self.invalidate_drc();
        let summary = describe_target_vertices(self.board()?, item);
        Ok(format!("moved vertex {index} to {},{} mm ({summary})", pos_mm.0, pos_mm.1))
    }

    /// Add a vertex at `(x_mm, y_mm)` on `edge` of `item`.
    pub fn vertex_add(&mut self, item: &str, edge: usize, pos_mm: (f64, f64)) -> R<String> {
        let pos = Point::mm(pos_mm.0, pos_mm.1);
        let ops = {
            let board = self.board()?;
            match resolve_target(board, item)? {
                Target::Zone(zi) => {
                    apply_zone_ring_edit(&board.zones[zi], |r| edit_ring_vertex_add(r, edge, pos))?
                }
                Target::GraphicPoly(gi) => {
                    let g = &board.graphics[gi];
                    let GraphicGeom::Poly(pts) = &g.geom else { unreachable!() };
                    apply_graphic_ring_edit(g, pts.clone(), |r| edit_ring_vertex_add(r, edge, pos))?
                }
                Target::GraphicRect(gi) => {
                    let g = &board.graphics[gi];
                    let GraphicGeom::Simple(Shape::Rect { a, b }) = &g.geom else { unreachable!() };
                    apply_graphic_ring_edit(g, rect_vertices(*a, *b), |r| {
                        edit_ring_vertex_add(r, edge, pos)
                    })?
                }
                Target::ChainedLoop(segs) => {
                    check_index(edge, segs.len(), "edge index")?;
                    let (first_half, second_half) = split_arc_segment(&segs[edge], edge, pos)?;
                    vec![
                        Op::Replace(Item::Graphic(first_half)),
                        Op::Add(Item::Graphic(second_half)),
                    ]
                }
            }
        };
        self.apply(ops)?;
        self.invalidate_drc();
        let summary = describe_target_vertices(self.board()?, item);
        Ok(format!("added vertex at {},{} mm on edge {edge} ({summary})", pos_mm.0, pos_mm.1))
    }

    /// Delete vertex `index` of `item`. Refused when the polygon has 3 or fewer vertices,
    /// or when an adjacent `ChainedLoop` edge is an arc.
    pub fn vertex_delete(&mut self, item: &str, index: usize) -> R<String> {
        let mut fallback_item: Option<String> = None;
        let ops = {
            let board = self.board()?;
            match resolve_target(board, item)? {
                Target::Zone(zi) => {
                    apply_zone_ring_edit(&board.zones[zi], |r| edit_ring_vertex_delete(r, index))?
                }
                Target::GraphicPoly(gi) => {
                    let g = &board.graphics[gi];
                    let GraphicGeom::Poly(pts) = &g.geom else { unreachable!() };
                    apply_graphic_ring_edit(g, pts.clone(), |r| edit_ring_vertex_delete(r, index))?
                }
                Target::GraphicRect(gi) => {
                    let g = &board.graphics[gi];
                    let GraphicGeom::Simple(Shape::Rect { a, b }) = &g.geom else { unreachable!() };
                    apply_graphic_ring_edit(g, rect_vertices(*a, *b), |r| {
                        edit_ring_vertex_delete(r, index)
                    })?
                }
                Target::ChainedLoop(segs) => {
                    let n = segs.len();
                    check_index(index, n, "vertex index")?;
                    if n <= 3 {
                        return Err(EngineError(
                            "cannot delete vertex: a polygon requires at least 3 vertices".into(),
                        ));
                    }
                    let prev = (index + n - 1) % n;
                    if segs[prev].mid.is_some() || segs[index].mid.is_some() {
                        return Err(EngineError(format!(
                            "cannot delete vertex {index}: adjacent edge is an arc (straighten it with edge.to_arc height 0 first)"
                        )));
                    }
                    fallback_item = Some(segs[prev].uuid.clone());
                    let merged = make_line_graphic(
                        segs[prev].layer,
                        segs[prev].width,
                        segs[prev].filled,
                        segs[prev].net,
                        segs[prev].start,
                        segs[index].end,
                        segs[prev].uuid.clone(),
                    );
                    vec![
                        Op::Remove(ItemRef::new(ItemKind::Graphic, segs[index].uuid.clone())),
                        Op::Replace(Item::Graphic(merged)),
                    ]
                }
            }
        };
        self.apply(ops)?;
        self.invalidate_drc();
        let board = self.board()?;
        let summary = match resolve_target(board, item) {
            Ok(t) => fmt_vertex_summary(&target_vertices(board, &t)),
            Err(_) => fallback_item
                .as_deref()
                .map(|fb| describe_target_vertices(board, fb))
                .unwrap_or_default(),
        };
        Ok(format!("deleted vertex {index} ({summary})"))
    }

    /// Translate both endpoints of `edge` of `item` by `(dx_mm, dy_mm)`.
    pub fn edge_move(&mut self, item: &str, edge: usize, delta_mm: (f64, f64)) -> R<String> {
        let delta = Point::mm(delta_mm.0, delta_mm.1);
        let ops = {
            let board = self.board()?;
            match resolve_target(board, item)? {
                Target::Zone(zi) => {
                    apply_zone_ring_edit(&board.zones[zi], |r| edit_ring_edge_move(r, edge, delta))?
                }
                Target::GraphicPoly(gi) => {
                    let g = &board.graphics[gi];
                    let GraphicGeom::Poly(pts) = &g.geom else { unreachable!() };
                    apply_graphic_ring_edit(g, pts.clone(), |r| edit_ring_edge_move(r, edge, delta))?
                }
                Target::GraphicRect(gi) => {
                    let g = &board.graphics[gi];
                    let GraphicGeom::Simple(Shape::Rect { a, b }) = &g.geom else { unreachable!() };
                    apply_graphic_ring_edit(g, rect_vertices(*a, *b), |r| {
                        edit_ring_edge_move(r, edge, delta)
                    })?
                }
                Target::ChainedLoop(mut segs) => {
                    let n = segs.len();
                    check_index(edge, n, "edge index")?;
                    let prev = (edge + n - 1) % n;
                    let next = (edge + 1) % n;

                    let old_a = segs[edge].start;
                    let old_b = segs[edge].end;
                    let new_a = Point { x: old_a.x + delta.x, y: old_a.y + delta.y };
                    let new_b = Point { x: old_b.x + delta.x, y: old_b.y + delta.y };

                    if let Some(m) = segs[prev].mid {
                        segs[prev].mid = Some(shift_arc_mid(segs[prev].start, old_a, m, segs[prev].start, new_a));
                    }
                    segs[prev].end = new_a;

                    if let Some(m) = segs[edge].mid {
                        segs[edge].mid = Some(Point { x: m.x + delta.x, y: m.y + delta.y });
                    }
                    segs[edge].start = new_a;
                    segs[edge].end = new_b;

                    if let Some(m) = segs[next].mid {
                        segs[next].mid = Some(shift_arc_mid(old_b, segs[next].end, m, new_b, segs[next].end));
                    }
                    segs[next].start = new_b;

                    vec![
                        Op::Replace(Item::Graphic(seg_to_graphic(&segs[prev]))),
                        Op::Replace(Item::Graphic(seg_to_graphic(&segs[edge]))),
                        Op::Replace(Item::Graphic(seg_to_graphic(&segs[next]))),
                    ]
                }
            }
        };
        self.apply(ops)?;
        self.invalidate_drc();
        let summary = describe_target_vertices(self.board()?, item);
        Ok(format!("moved edge {edge} by {},{} mm ({summary})", delta_mm.0, delta_mm.1))
    }

    /// Convert `edge` of `item` into a circular arc with sagitta `height_nm`.
    pub fn edge_to_arc(&mut self, item: &str, edge: usize, height_nm: Nm) -> R<String> {
        let mut converted_poly_uuid: Option<String> = None;
        let ops = {
            let board = self.board()?;
            let target = resolve_target(board, item)?;
            match target {
                Target::Zone(zi) => {
                    let z = &board.zones[zi];
                    let ring = z.outline.first().ok_or_else(|| {
                        EngineError(format!("zone '{}' has no valid outline ring", z.uuid))
                    })?;
                    check_index(edge, ring.len(), "edge index")?;
                    if height_nm == 0 {
                        return Ok(format!(
                            "edge {edge} unchanged (height is 0 mm; {})",
                            fmt_vertex_summary(ring)
                        ));
                    }
                    apply_zone_ring_edit(z, |r| edit_ring_edge_to_arc(r, edge, height_nm))?
                }
                Target::GraphicPoly(gi) => {
                    let g = &board.graphics[gi];
                    let GraphicGeom::Poly(pts) = &g.geom else { unreachable!() };
                    check_index(edge, pts.len(), "edge index")?;
                    if height_nm == 0 {
                        return Ok(format!(
                            "edge {edge} unchanged (height is 0 mm; {})",
                            fmt_vertex_summary(pts)
                        ));
                    }
                    if g.layer == LayerId::EDGE_CUTS {
                        let (ops, first_uuid) = poly_to_edge_cuts_arc(g, pts, edge, height_nm)?;
                        converted_poly_uuid = Some(first_uuid);
                        ops
                    } else {
                        apply_graphic_ring_edit(g, pts.clone(), |r| {
                            edit_ring_edge_to_arc(r, edge, height_nm)
                        })?
                    }
                }
                Target::GraphicRect(gi) => {
                    let g = &board.graphics[gi];
                    let GraphicGeom::Simple(Shape::Rect { a, b }) = &g.geom else { unreachable!() };
                    let pts = rect_vertices(*a, *b);
                    check_index(edge, pts.len(), "edge index")?;
                    if height_nm == 0 {
                        return Ok(format!(
                            "edge {edge} unchanged (height is 0 mm; {})",
                            fmt_vertex_summary(&pts)
                        ));
                    }
                    if g.layer == LayerId::EDGE_CUTS {
                        let (ops, first_uuid) = poly_to_edge_cuts_arc(g, &pts, edge, height_nm)?;
                        converted_poly_uuid = Some(first_uuid);
                        ops
                    } else {
                        apply_graphic_ring_edit(g, pts, |r| edit_ring_edge_to_arc(r, edge, height_nm))?
                    }
                }
                Target::ChainedLoop(mut segs) => {
                    check_index(edge, segs.len(), "edge index")?;
                    if height_nm == 0 && segs[edge].mid.is_none() {
                        let pts: Vec<Point> = segs.iter().map(|s| s.start).collect();
                        return Ok(format!(
                            "edge {edge} unchanged (height is 0 mm; {})",
                            fmt_vertex_summary(&pts)
                        ));
                    }
                    let a = segs[edge].start;
                    let b = segs[edge].end;
                    segs[edge].mid = if height_nm == 0 {
                        None
                    } else {
                        Some(arc_midpoint_for_sagitta(a, b, height_nm)?)
                    };
                    vec![Op::Replace(Item::Graphic(seg_to_graphic(&segs[edge])))]
                }
            }
        };
        self.apply(ops)?;
        self.invalidate_drc();
        let board = self.board()?;
        let summary = match resolve_target(board, item) {
            Ok(t) => fmt_vertex_summary(&target_vertices(board, &t)),
            Err(_) => converted_poly_uuid
                .as_deref()
                .map(|u| describe_target_vertices(board, u))
                .unwrap_or_default(),
        };
        if height_nm == 0 {
            Ok(format!("straightened edge {edge} ({summary})"))
        } else {
            Ok(format!("converted edge {edge} to arc ({summary})"))
        }
    }
}

fn poly_to_edge_cuts_arc(g: &Graphic, pts: &[Point], edge: usize, height_nm: Nm) -> R<(Vec<Op>, String)> {
    let n = pts.len();
    check_index(edge, n, "edge index")?;
    let mut ops = vec![Op::Remove(ItemRef::new(ItemKind::Graphic, g.uuid.clone()))];
    let mut first_uuid = String::new();
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let geom = if i == edge && height_nm != 0 {
            let mid = arc_midpoint_for_sagitta(a, b, height_nm)?;
            GraphicGeom::Simple(Shape::Arc { start: a, mid, end: b })
        } else {
            GraphicGeom::Simple(Shape::Segment { a, b })
        };
        let u = new_uuid();
        if i == 0 {
            first_uuid = u.clone();
        }
        ops.push(Op::Add(Item::Graphic(Graphic {
            geom,
            layer: g.layer,
            width: g.width,
            filled: g.filled,
            net: g.net,
            uuid: u,
        })));
    }
    Ok((ops, first_uuid))
}
