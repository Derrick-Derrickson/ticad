//! Outline contour chaining and defect detection.

use std::collections::{BTreeMap, VecDeque};

use ticad_model::annot::vars::resolved_graphic;
use ticad_model::board::{Board, Graphic, GraphicGeom, Shape};
use ticad_model::layer::LayerId;

use crate::index::graphic_prims;
use crate::poly::ring_area;
use crate::prim::{pt_in_poly, Prim, P};

/// Endpoint matching tolerance (10 µm), matching DRC's historical chaining epsilon.
const CHAIN_EPS: f64 = 10_000.0;
const ARC_STEPS: usize = 16;
const COLLINEAR_EPS: f64 = 10.0;
const OVERLAP_EPS: f64 = 10.0;

/// A closed board body: an outer contour (CCW, positive area) and its interior cutout holes (CW, negative area).
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    pub outer: Vec<P>,
    pub holes: Vec<Vec<P>>,
}

impl Body {
    /// True when `p` lies inside `self.outer` and outside every hole in `self.holes`.
    pub fn contains(&self, p: P) -> bool {
        pt_in_poly(p, &self.outer) && !self.holes.iter().any(|h| pt_in_poly(p, h))
    }
}

/// True when `p` lies inside any body in `bodies` (and outside its holes).
pub fn pt_in_bodies(p: P, bodies: &[Body]) -> bool {
    bodies.iter().any(|b| b.contains(p))
}

/// Kind of defect found while chaining outline contours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefectKind {
    /// An endpoint of an outline segment that does not connect to any other segment within tolerance.
    OpenEnd,
    /// Two non-adjacent outline segments cross or touch in an interior point.
    SelfIntersection,
    /// Two collinear outline segments overlap over a non-zero length.
    Overlap,
}

/// A geometric defect on the outline layer, with an exact position the user can zoom to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Defect {
    pub kind: DefectKind,
    pub pos: P,
}

/// Result of chaining all outline-layer primitives on a board.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outline {
    pub bodies: Vec<Body>,
    pub defects: Vec<Defect>,
}

struct Seg {
    a: P,
    b: P,
    src: usize,
    sub: usize,
    ring_len: usize,
}

impl Seg {
    fn end(&self, e: usize) -> P {
        if e == 0 {
            self.a
        } else {
            self.b
        }
    }

    fn bbox(&self) -> (f64, f64, f64, f64) {
        (
            self.a.x.min(self.b.x),
            self.a.x.max(self.b.x),
            self.a.y.min(self.b.y),
            self.a.y.max(self.b.y),
        )
    }
}

fn close(p: P, q: P) -> bool {
    (p.x - q.x).abs() < CHAIN_EPS && (p.y - q.y).abs() < CHAIN_EPS
}

fn cell(p: P) -> (i64, i64) {
    ((p.x / CHAIN_EPS).floor() as i64, (p.y / CHAIN_EPS).floor() as i64)
}

fn push_graphic_segs(g: &Graphic, src: usize, out: &mut Vec<Seg>) {
    let is_ring = matches!(
        g.geom,
        GraphicGeom::Simple(Shape::Circle { .. } | Shape::Rect { .. }) | GraphicGeom::Poly(_)
    );
    let mut g = g.clone();
    g.width = 0;
    g.filled = false;

    let mut raw: Vec<(P, P)> = Vec::new();
    for prim in graphic_prims(&g) {
        match prim {
            Prim::Cap { a, b, .. } => raw.push((a, b)),
            Prim::Arc { .. } => {
                if let Some(c) = prim.arc_c() {
                    for i in 0..ARC_STEPS {
                        let p0 = c.point(i as f64 / ARC_STEPS as f64);
                        let p1 = c.point((i + 1) as f64 / ARC_STEPS as f64);
                        raw.push((p0, p1));
                    }
                } else {
                    raw.push(prim.ends());
                }
            }
            Prim::Poly { .. } => {}
        }
    }

    let ring_len = if is_ring { raw.len() } else { 0 };
    for (sub, (a, b)) in raw.into_iter().enumerate() {
        if (a.x - b.x).abs() < 1.0 && (a.y - b.y).abs() < 1.0 {
            continue;
        }
        out.push(Seg { a, b, src, sub, ring_len });
    }
}

/// Chain all `Edge.Cuts` primitives on `b` into closed board bodies (outer contour with holes)
/// and report any open ends, self-intersections, or overlapping segments with their positions.
pub fn chain(b: &Board) -> Outline {
    let mut segs = Vec::new();
    let mut src = 0usize;

    for g in b.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS) {
        push_graphic_segs(&resolved_graphic(b, None, g), src, &mut segs);
        src += 1;
    }
    for f in &b.footprints {
        for (_, g) in f.board_graphics().filter(|(_, g)| g.layer == LayerId::EDGE_CUTS) {
            push_graphic_segs(&resolved_graphic(b, Some(f), g), src, &mut segs);
            src += 1;
        }
    }

    chain_segs(segs)
}

/// Chain a specific set of graphics (e.g. a user selection) into closed board bodies and
/// report any open ends, self-intersections, or overlapping segments with their positions.
pub fn chain_graphics<'a>(b: &Board, graphics: impl IntoIterator<Item = &'a Graphic>) -> Outline {
    let mut segs = Vec::new();
    for (src, g) in graphics.into_iter().enumerate() {
        push_graphic_segs(&resolved_graphic(b, None, g), src, &mut segs);
    }
    chain_segs(segs)
}

fn chain_segs(segs: Vec<Seg>) -> Outline {
    let n = segs.len();
    if n == 0 {
        return Outline::default();
    }

    // 1. Build spatial hash of endpoints and compute adjacency within CHAIN_EPS.
    let mut grid: BTreeMap<(i64, i64), Vec<(usize, usize)>> = BTreeMap::new();
    for (i, s) in segs.iter().enumerate() {
        for e in 0..2 {
            grid.entry(cell(s.end(e))).or_default().push((i, e));
        }
    }

    let mut neighbors: Vec<[Vec<(usize, usize)>; 2]> = vec![[Vec::new(), Vec::new()]; n];
    for (i, s) in segs.iter().enumerate() {
        for (e, nb_slot) in neighbors[i].iter_mut().enumerate() {
            let p = s.end(e);
            let (cx, cy) = cell(p);
            let mut list = Vec::new();
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if let Some(bucket) = grid.get(&(cx + dx, cy + dy)) {
                        for &(j, ej) in bucket {
                            if j != i && close(p, segs[j].end(ej)) {
                                list.push((j, ej));
                            }
                        }
                    }
                }
            }
            list.sort_unstable();
            list.dedup();
            *nb_slot = list;
        }
    }

    let mut defects = Vec::new();

    // 2. Report OpenEnd for every endpoint with no neighboring segment.
    for (i, s) in segs.iter().enumerate() {
        for (e, nb_list) in neighbors[i].iter().enumerate() {
            if nb_list.is_empty() {
                defects.push(Defect { kind: DefectKind::OpenEnd, pos: s.end(e) });
            }
        }
    }

    // 3. K-core peeling: remove segments on open chains or spurs so only cycle segments remain.
    let mut alive = vec![true; n];
    let mut deg: Vec<[usize; 2]> = neighbors.iter().map(|nb| [nb[0].len(), nb[1].len()]).collect();
    let mut queue = VecDeque::new();
    for (i, d) in deg.iter().enumerate() {
        if d[0] == 0 || d[1] == 0 {
            queue.push_back(i);
        }
    }
    while let Some(i) = queue.pop_front() {
        if !alive[i] {
            continue;
        }
        alive[i] = false;
        for nb_list in &neighbors[i] {
            for &(j, ej) in nb_list {
                if alive[j] && deg[j][ej] > 0 {
                    deg[j][ej] -= 1;
                    if deg[j][ej] == 0 {
                        queue.push_back(j);
                    }
                }
            }
        }
    }

    // 4. Chain remaining alive segments into closed loops.
    let mut used = vec![false; n];
    let mut loops: Vec<Vec<P>> = Vec::new();
    for start in 0..n {
        if !alive[start] || used[start] {
            continue;
        }
        let mut pts = vec![segs[start].a, segs[start].b];
        let mut chain_idx = vec![start];
        let mut in_chain = vec![start];
        let mut cur_seg = start;
        let mut cur_exit = 1usize;

        loop {
            let last = *pts.last().unwrap();
            if pts.len() > 3 && close(last, pts[0]) {
                pts.pop();
                for &idx in &chain_idx {
                    used[idx] = true;
                }
                loops.push(pts);
                break;
            }
            let next = neighbors[cur_seg][cur_exit]
                .iter()
                .copied()
                .find(|&(j, _)| alive[j] && !used[j] && !in_chain.contains(&j));
            let Some((j, ej)) = next else {
                break;
            };
            let next_pt = segs[j].end(1 - ej);
            pts.push(next_pt);
            chain_idx.push(j);
            in_chain.push(j);
            cur_seg = j;
            cur_exit = 1 - ej;
        }
    }

    // 5. Detect Overlap and SelfIntersection defects via x-sweep over segment bounding boxes.
    let bboxes: Vec<(f64, f64, f64, f64)> = segs.iter().map(Seg::bbox).collect();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| bboxes[a].0.total_cmp(&bboxes[b].0));

    for (idx_a, &i) in order.iter().enumerate() {
        let bi = bboxes[i];
        for &j in &order[(idx_a + 1)..] {
            let bj = bboxes[j];
            if bj.0 > bi.1 + 1.0 {
                break;
            }
            if bj.3 + 1.0 < bi.2 || bj.2 - 1.0 > bi.3 {
                continue;
            }
            check_pair(&segs, &neighbors, i, j, &mut defects);
        }
    }

    // 6. Group closed loops into outer bodies and their interior holes.
    let bodies = group_bodies(loops);
    Outline { bodies, defects }
}

fn check_pair(segs: &[Seg], neighbors: &[[Vec<(usize, usize)>; 2]], i: usize, j: usize, defects: &mut Vec<Defect>) {
    let (si, sj) = (&segs[i], &segs[j]);
    let (a, b) = (si.a, si.b);
    let (c, d) = (sj.a, sj.b);

    let u = b.sub(a);
    let len_u = u.len();
    let du = P::new(u.x / len_u, u.y / len_u);
    let nu = P::new(-du.y, du.x);

    let dist_c = c.sub(a).dot(nu).abs();
    let dist_d = d.sub(a).dot(nu).abs();
    if dist_c <= COLLINEAR_EPS && dist_d <= COLLINEAR_EPS {
        let tc = c.sub(a).dot(du);
        let td = d.sub(a).dot(du);
        let o_min = tc.min(td).max(0.0);
        let o_max = tc.max(td).min(len_u);
        if o_max - o_min > OVERLAP_EPS {
            let mid = a.add(du.mul((o_min + o_max) * 0.5));
            defects.push(Defect { kind: DefectKind::Overlap, pos: mid });
        }
        return;
    }

    let same_prim_adj = si.src == sj.src
        && (si.sub + 1 == sj.sub
            || sj.sub + 1 == si.sub
            || (si.ring_len > 2
                && ((si.sub == 0 && sj.sub + 1 == si.ring_len) || (sj.sub == 0 && si.sub + 1 == sj.ring_len))));
    if same_prim_adj {
        return;
    }

    let v = d.sub(c);
    let denom = u.cross(v);
    if denom.abs() <= 1e-9 {
        return;
    }
    let w = a.sub(c);
    let t = v.cross(w) / denom;
    let s = u.cross(w) / denom;
    if !(-1e-9..=1.0 + 1e-9).contains(&t) || !(-1e-9..=1.0 + 1e-9).contains(&s) {
        return;
    }

    let pt = a.add(u.mul(t.clamp(0.0, 1.0)));
    let is_shared_corner = (0..2).any(|ei| {
        close(pt, si.end(ei)) && neighbors[i][ei].iter().any(|&(nb, _)| nb == j)
    });
    if !is_shared_corner {
        defects.push(Defect { kind: DefectKind::SelfIntersection, pos: pt });
    }
}

fn group_bodies(loops: Vec<Vec<P>>) -> Vec<Body> {
    let mut ranked: Vec<(Vec<P>, f64)> = loops
        .into_iter()
        .filter(|l| l.len() >= 3)
        .filter_map(|l| {
            let area = ring_area(&l).abs();
            (area >= 1.0).then_some((l, area))
        })
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));

    let bboxes: Vec<(f64, f64, f64, f64)> = ranked
        .iter()
        .map(|(pts, _)| {
            let (mut min_x, mut max_x, mut min_y, mut max_y) =
                (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
            for p in pts {
                min_x = min_x.min(p.x);
                max_x = max_x.max(p.x);
                min_y = min_y.min(p.y);
                max_y = max_y.max(p.y);
            }
            (min_x, max_x, min_y, max_y)
        })
        .collect();

    let mut bodies: Vec<Body> = Vec::new();
    let mut loop_to_body: Vec<Option<usize>> = vec![None; ranked.len()];

    for i in 0..ranked.len() {
        let probe = ranked[i].0[0];
        let mut depth = 0usize;
        let mut parent_outer = None;
        for j in 0..i {
            let (min_x, max_x, min_y, max_y) = bboxes[j];
            if probe.x >= min_x
                && probe.x <= max_x
                && probe.y >= min_y
                && probe.y <= max_y
                && pt_in_poly(probe, &ranked[j].0)
            {
                depth += 1;
                if loop_to_body[j].is_some() {
                    parent_outer = loop_to_body[j];
                }
            }
        }

        let mut pts = ranked[i].0.clone();
        if depth.is_multiple_of(2) {
            if ring_area(&pts) < 0.0 {
                pts.reverse();
            }
            let bi = bodies.len();
            bodies.push(Body { outer: pts, holes: Vec::new() });
            loop_to_body[i] = Some(bi);
        } else if let Some(bi) = parent_outer {
            if ring_area(&pts) > 0.0 {
                pts.reverse();
            }
            bodies[bi].holes.push(pts);
        }
    }

    bodies
}
