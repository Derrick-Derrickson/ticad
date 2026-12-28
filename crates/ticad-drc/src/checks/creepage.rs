//! Creepage distance check (REQ_RUL_050, ARCH_DRC_002).
//!
//! Computes the shortest path over the board surface between conductors of nets/net classes
//! named by `creepage` rules, routing around slots, cut-outs, and board outline edges via a
//! visibility graph over the body polygons.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashSet};
use std::sync::OnceLock;

use ticad_geom::contour::Body;
use ticad_geom::par::{one_task, Cancelled, TaskCtx};
use ticad_geom::prim::{closest_t, pt_in_poly, pt_seg, seg_seg, ArcC, P};
use ticad_geom::{CopperIndex, CopperItem, Prim};
use ticad_model::{Board, LayerId, Nm, Point, Rect};
use ticad_rules::model::{Rule, RuleKind, Severity};
use ticad_rules::scope::{Ctx as ScopeCtx, Subject};
use ticad_rules::Resolver;

use crate::variant_filter::items_of_alternates;
use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{
    board_bodies, fmt_mm_readout, par_chunks, sort_violations_in, DrcOptions, Violation, DRC_EPSILON,
};

const ITEM_CHUNK: usize = 64;
const EPS: f64 = 1e-6;

/// Creepage distance check over the board surface around slots, cut-outs, and outline edges.
pub struct CreepageCheck;

impl Check for CreepageCheck {
    fn id(&self) -> &'static str {
        "creepage"
    }

    fn unit(&self) -> Unit {
        Unit::Tile
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        let opts = DrcOptions {
            region: scope,
            ..ctx.options.clone()
        };
        creepage_in(ctx.board, ctx.index, &opts, ctx.task)
    }

    fn enabled(&self, ctx: &Ctx<'_>) -> bool {
        let res = Resolver::new(ctx.board);
        res.custom.iter().any(is_creepage_rule)
    }
}

/// Registers the creepage check.
pub fn register(reg: &mut Registry) {
    reg.register(CreepageCheck);
}

fn is_creepage_rule(r: &Rule) -> bool {
    r.enabled && matches!(&r.kind, RuleKind::Other(k) if k == "creepage")
}

fn max_creepage_distance(res: &Resolver) -> Nm {
    res.custom
        .iter()
        .filter(|r| is_creepage_rule(r))
        .flat_map(|r| r.values.0.iter())
        .filter_map(|(_, v)| v.min.or(v.opt).or(v.max))
        .max()
        .unwrap_or(0)
}

fn resolve_creepage_rule<'a>(
    b: &Board,
    res: &'a Resolver,
    a: Subject<'_>,
    c: Subject<'_>,
    l: LayerId,
) -> Option<(Nm, &'a str, Severity)> {
    let ctx_ab = ScopeCtx {
        b,
        a,
        bb: Some(c),
        layer: Some(l),
        cache: None,
        maybe: None,
    };
    let ctx_ba = ScopeCtx {
        b,
        a: c,
        bb: Some(a),
        layer: Some(l),
        cache: None,
        maybe: None,
    };
    for r in res.custom.iter().rev() {
        if !is_creepage_rule(r) {
            continue;
        }
        let Some(val) = r.value_on(&r.kind, Some(l), b) else {
            continue;
        };
        let Some(req) = val.min.or(val.opt).or(val.max) else {
            continue;
        };
        if r.condition
            .as_ref()
            .is_none_or(|e| ctx_ab.matches(e) || ctx_ba.matches(e))
        {
            return Some((req, r.name.as_str(), r.severity));
        }
    }
    None
}

fn bbox_gap(a: Rect, b: Rect) -> f64 {
    let dx = if a.max.x < b.min.x {
        (b.min.x - a.max.x) as f64
    } else if b.max.x < a.min.x {
        (a.min.x - b.max.x) as f64
    } else {
        0.0
    };
    let dy = if a.max.y < b.min.y {
        (b.min.y - a.max.y) as f64
    } else if b.max.y < a.min.y {
        (a.min.y - b.max.y) as f64
    } else {
        0.0
    };
    dx.hypot(dy)
}

fn pt_eq(a: P, b: P) -> bool {
    (a.x - b.x).abs() < 1e-3 && (a.y - b.y).abs() < 1e-3
}

/// Directed edge of a body ring (outer CCW or hole CW, so board interior is always to the left).
#[derive(Clone, Copy)]
struct RingEdge {
    a: P,
    b: P,
    min_x: f64,
    max_x: f64,
    min_y: f64,
    max_y: f64,
}

impl RingEdge {
    fn new(a: P, b: P) -> Self {
        Self {
            a,
            b,
            min_x: a.x.min(b.x),
            max_x: a.x.max(b.x),
            min_y: a.y.min(b.y),
            max_y: a.y.max(b.y),
        }
    }
}

#[derive(Clone, Copy)]
struct ReflexVertex {
    pt: P,
    prev: P,
    next: P,
    ring_id: usize,
    idx_in_ring: usize,
    ring_len: usize,
}

/// Checks whether ray `v -> target` leaves `v` into (or along) the board interior cone.
fn in_interior_cone(prev: P, v: P, next: P, target: P) -> bool {
    let e_in = v.sub(prev);
    let e_out = next.sub(v);
    let d = target.sub(v);
    if e_in.cross(e_out) >= 0.0 {
        // Convex corner of board interior: left of both edges.
        e_in.cross(d) >= -EPS && e_out.cross(d) >= -EPS
    } else {
        // Reflex corner of board interior: left of at least one edge.
        e_in.cross(d) >= -EPS || e_out.cross(d) >= -EPS
    }
}

/// True when two segments properly cross strictly in the interior of both.
fn proper_cross(a: P, b: P, c: P, d: P) -> bool {
    let u = b.sub(a);
    let v = d.sub(c);
    let denom = u.cross(v);
    if denom.abs() <= 1e-9 {
        return false;
    }
    let w = a.sub(c);
    let t = v.cross(w) / denom;
    let s = u.cross(w) / denom;
    t > 1e-6 && t < 1.0 - 1e-6 && s > 1e-6 && s < 1.0 - 1e-6
}

/// True when point `p` lies strictly in the interior of segment `(a, b)`.
fn pt_strictly_on_seg(p: P, a: P, b: P) -> bool {
    let ab = b.sub(a);
    let len = ab.len();
    if len <= 1e-6 {
        return false;
    }
    let ap = p.sub(a);
    if ab.cross(ap).abs() > 1.0 * len {
        return false;
    }
    let t = ap.dot(ab) / (len * len);
    t > 1e-5 && t < 1.0 - 1e-5
}

fn body_contains_or_on_edge(body: &Body, p: P, edges: &[RingEdge]) -> bool {
    if body.contains(p) {
        return true;
    }
    edges.iter().any(|e| pt_seg(p, e.a, e.b) <= 1.0)
}

fn body_edges(body: &Body) -> Vec<RingEdge> {
    let mut edges = Vec::new();
    let mut push_ring = |ring: &[P]| {
        for i in 0..ring.len() {
            let a = ring[i];
            let b = ring[(i + 1) % ring.len()];
            if !pt_eq(a, b) {
                edges.push(RingEdge::new(a, b));
            }
        }
    };
    push_ring(&body.outer);
    for h in &body.holes {
        push_ring(h);
    }
    edges
}

fn segment_visible_in_body(a: P, b: P, body: &Body, edges: &[RingEdge]) -> bool {
    if pt_eq(a, b) {
        return true;
    }
    let min_x = a.x.min(b.x) - 1.0;
    let max_x = a.x.max(b.x) + 1.0;
    let min_y = a.y.min(b.y) - 1.0;
    let max_y = a.y.max(b.y) + 1.0;

    for e in edges {
        if e.max_x < min_x || e.min_x > max_x || e.max_y < min_y || e.min_y > max_y {
            continue;
        }
        if proper_cross(a, b, e.a, e.b) {
            return false;
        }
        // If a boundary vertex lies strictly on (a, b), split/reject unless collinear along edge.
        if pt_strictly_on_seg(e.a, a, b) && !pt_eq(e.a, a) && !pt_eq(e.a, b) {
            // Check midpoints on both sides; if either leaves the body, it's blocked.
            let m1 = a.add(e.a).mul(0.5);
            let m2 = e.a.add(b).mul(0.5);
            if !body_contains_or_on_edge(body, m1, edges)
                || !body_contains_or_on_edge(body, m2, edges)
            {
                return false;
            }
        }
    }
    let mid = a.add(b).mul(0.5);
    body_contains_or_on_edge(body, mid, edges)
}

/// Precomputed visibility graph over the reflex vertices of one [`Body`].
struct BodyVisGraph {
    edges: Vec<RingEdge>,
    vertices: Vec<ReflexVertex>,
    adj: Vec<Vec<(usize, f64)>>,
}

impl BodyVisGraph {
    fn build(body: &Body, max_dist: Nm) -> Self {
        let edges = body_edges(body);
        let mut vertices = Vec::new();
        let mut add_ring = |ring_id: usize, ring: &[P]| {
            let n = ring.len();
            if n < 3 {
                return;
            }
            for i in 0..n {
                let prev = ring[(i + n - 1) % n];
                let pt = ring[i];
                let next = ring[(i + 1) % n];
                let e_in = pt.sub(prev);
                let e_out = next.sub(pt);
                if e_in.cross(e_out) < -1e-6 {
                    vertices.push(ReflexVertex {
                        pt,
                        prev,
                        next,
                        ring_id,
                        idx_in_ring: i,
                        ring_len: n,
                    });
                }
            }
        };
        add_ring(0, &body.outer);
        for (hi, h) in body.holes.iter().enumerate() {
            add_ring(hi + 1, h);
        }

        let nv = vertices.len();
        let mut adj = vec![Vec::new(); nv];
        let limit = max_dist as f64;

        for i in 0..nv {
            let vi = vertices[i];
            for j in (i + 1)..nv {
                let vj = vertices[j];
                let d = vi.pt.sub(vj.pt).len();
                if d > limit {
                    continue;
                }
                let same_ring_adj = vi.ring_id == vj.ring_id
                    && (vi.idx_in_ring + 1 == vj.idx_in_ring
                        || vj.idx_in_ring + 1 == vi.idx_in_ring
                        || (vi.idx_in_ring == 0 && vj.idx_in_ring + 1 == vi.ring_len)
                        || (vj.idx_in_ring == 0 && vi.idx_in_ring + 1 == vi.ring_len));
                let visible = if same_ring_adj {
                    true
                } else {
                    in_interior_cone(vi.prev, vi.pt, vi.next, vj.pt)
                        && in_interior_cone(vj.prev, vj.pt, vj.next, vi.pt)
                        && segment_visible_in_body(vi.pt, vj.pt, body, &edges)
                };
                if visible {
                    adj[i].push((j, d));
                    adj[j].push((i, d));
                }
            }
        }

        Self {
            edges,
            vertices,
            adj,
        }
    }
}

fn closest_pt_on_seg(p: P, a: P, b: P) -> P {
    let t = closest_t(p, a, b);
    a.add(b.sub(a).mul(t))
}

fn closest_pt_on_poly(q: P, pts: &[P]) -> P {
    if pts.is_empty() {
        return q;
    }
    if pt_in_poly(q, pts) {
        return q;
    }
    let mut best = pts[0];
    let mut best_d = q.sub(best).len();
    for i in 0..pts.len() {
        let c = closest_pt_on_seg(q, pts[i], pts[(i + 1) % pts.len()]);
        let d = q.sub(c).len();
        if d < best_d {
            best_d = d;
            best = c;
        }
    }
    best
}

fn closest_pt_on_prim(q: P, prim: &Prim) -> P {
    match prim {
        Prim::Cap { a, b, r } => {
            let c = closest_pt_on_seg(q, *a, *b);
            let v = q.sub(c);
            let d = v.len();
            if d <= *r || d <= 1e-9 {
                q
            } else {
                c.add(v.mul(*r / d))
            }
        }
        Prim::Poly { pts } => closest_pt_on_poly(q, pts),
        Prim::Arc { c, rad, a0, sweep, w } => {
            let arc = ArcC {
                c: *c,
                r: *rad,
                a0: *a0,
                sweep: *sweep,
            };
            let v = q.sub(*c);
            let d = v.len();
            let on_c = if d > 1e-9 && arc.contains_angle(v.y.atan2(v.x)) {
                c.add(v.mul(*rad / d))
            } else {
                let s = arc.start();
                let e = arc.end();
                if q.sub(s).len() <= q.sub(e).len() {
                    s
                } else {
                    e
                }
            };
            let dv = q.sub(on_c);
            let dd = dv.len();
            if dd <= *w || dd <= 1e-9 {
                q
            } else {
                on_c.add(dv.mul(*w / dd))
            }
        }
    }
}

fn closest_pt_on_item(q: P, it: &CopperItem) -> (P, f64) {
    let mut best = q;
    let mut best_d = f64::INFINITY;
    if let Some(fill) = &it.fill {
        if fill.contains(q) {
            return (q, 0.0);
        }
        let c = closest_pt_on_poly(q, &fill.pts);
        let d = q.sub(c).len();
        if d < best_d {
            best_d = d;
            best = c;
        }
    }
    for prim in &it.prims {
        let c = closest_pt_on_prim(q, prim);
        let d = q.sub(c).len();
        if d < best_d {
            best_d = d;
            best = c;
        }
    }
    (best, best_d)
}

fn seg_seg_closest(a: P, b: P, c: P, d: P) -> (P, P, f64) {
    if seg_seg(a, b, c, d) == 0.0 {
        // Segments intersect; find intersection or closest endpoint.
        let u = b.sub(a);
        let v = d.sub(c);
        let denom = u.cross(v);
        if denom.abs() > 1e-9 {
            let t = (v.cross(a.sub(c)) / denom).clamp(0.0, 1.0);
            let p = a.add(u.mul(t));
            return (p, p, 0.0);
        }
    }
    let candidates = [
        (a, closest_pt_on_seg(a, c, d)),
        (b, closest_pt_on_seg(b, c, d)),
        (closest_pt_on_seg(c, a, b), c),
        (closest_pt_on_seg(d, a, b), d),
    ];
    let mut best = (a, c, f64::INFINITY);
    for (p, q) in candidates {
        let dist = p.sub(q).len();
        if dist < best.2 {
            best = (p, q, dist);
        }
    }
    best
}

fn closest_pair_prims(p1: &Prim, p2: &Prim) -> (P, P, f64) {
    match (p1, p2) {
        (
            Prim::Cap {
                a: a1,
                b: b1,
                r: r1,
            },
            Prim::Cap {
                a: a2,
                b: b2,
                r: r2,
            },
        ) => {
            let (c1, c2, d) = seg_seg_closest(*a1, *b1, *a2, *b2);
            if d <= r1 + r2 {
                let m = c1.add(c2).mul(0.5);
                (m, m, 0.0)
            } else {
                let u = c2.sub(c1).mul(1.0 / d);
                (c1.add(u.mul(*r1)), c2.sub(u.mul(*r2)), d - r1 - r2)
            }
        }
        (Prim::Cap { a, b, r }, Prim::Poly { pts }) => {
            let mut best = (P::new(0.0, 0.0), P::new(0.0, 0.0), f64::INFINITY);
            if pt_in_poly(*a, pts) || pt_in_poly(*b, pts) {
                return (*a, *a, 0.0);
            }
            for i in 0..pts.len() {
                let (c1, c2, d) = seg_seg_closest(*a, *b, pts[i], pts[(i + 1) % pts.len()]);
                let gap = (d - *r).max(0.0);
                if gap < best.2 {
                    let pa = if d <= *r || d <= 1e-9 {
                        c2
                    } else {
                        c1.add(c2.sub(c1).mul(*r / d))
                    };
                    best = (pa, c2, gap);
                }
            }
            best
        }
        (Prim::Poly { .. }, Prim::Cap { .. }) => {
            let (q, p, g) = closest_pair_prims(p2, p1);
            (p, q, g)
        }
        (Prim::Poly { pts: p_a }, Prim::Poly { pts: p_b }) => {
            if p_a.iter().any(|&p| pt_in_poly(p, p_b)) || p_b.iter().any(|&p| pt_in_poly(p, p_a)) {
                let p = p_a.first().copied().unwrap_or(P::new(0.0, 0.0));
                return (p, p, 0.0);
            }
            let mut best = (P::new(0.0, 0.0), P::new(0.0, 0.0), f64::INFINITY);
            for i in 0..p_a.len() {
                for j in 0..p_b.len() {
                    let (c1, c2, d) = seg_seg_closest(
                        p_a[i],
                        p_a[(i + 1) % p_a.len()],
                        p_b[j],
                        p_b[(j + 1) % p_b.len()],
                    );
                    if d < best.2 {
                        best = (c1, c2, d);
                    }
                }
            }
            best
        }
        _ => {
            // Fallback for Arc primitives: sample points along arc centreline.
            let pts1 = prim_sample_pts(p1);
            let pts2 = prim_sample_pts(p2);
            let mut best = (P::new(0.0, 0.0), P::new(0.0, 0.0), f64::INFINITY);
            for &q in &pts1 {
                let c = closest_pt_on_prim(q, p2);
                let c1 = closest_pt_on_prim(c, p1);
                let d = c1.sub(c).len();
                if d < best.2 {
                    best = (c1, c, d);
                }
            }
            for &q in &pts2 {
                let c = closest_pt_on_prim(q, p1);
                let c2 = closest_pt_on_prim(c, p2);
                let d = c.sub(c2).len();
                if d < best.2 {
                    best = (c, c2, d);
                }
            }
            best
        }
    }
}

fn prim_sample_pts(p: &Prim) -> Vec<P> {
    match p {
        Prim::Cap { a, b, .. } => vec![*a, *b],
        Prim::Poly { pts } => pts.clone(),
        Prim::Arc {
            c, rad, a0, sweep, ..
        } => {
            let arc = ArcC {
                c: *c,
                r: *rad,
                a0: *a0,
                sweep: *sweep,
            };
            (0..=8).map(|i| arc.point(i as f64 / 8.0)).collect()
        }
    }
}

fn closest_pair_items(it: &CopperItem, jt: &CopperItem) -> (P, P, f64) {
    let mut best = (P::new(0.0, 0.0), P::new(0.0, 0.0), f64::INFINITY);
    let it_poly;
    let it_prims: &[Prim] = if let Some(fill) = &it.fill {
        it_poly = [Prim::Poly {
            pts: fill.pts.clone(),
        }];
        &it_poly
    } else {
        &it.prims
    };
    let jt_poly;
    let jt_prims: &[Prim] = if let Some(fill) = &jt.fill {
        jt_poly = [Prim::Poly {
            pts: fill.pts.clone(),
        }];
        &jt_poly
    } else {
        &jt.prims
    };
    for p1 in it_prims {
        for p2 in jt_prims {
            let cand = closest_pair_prims(p1, p2);
            if cand.2 < best.2 {
                best = cand;
            }
        }
    }
    best
}

#[derive(Clone, Copy)]
struct HeapState {
    dist: f64,
    node: usize,
}

impl PartialEq for HeapState {
    fn eq(&self, other: &Self) -> bool {
        self.dist == other.dist && self.node == other.node
    }
}
impl Eq for HeapState {}

impl Ord for HeapState {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .dist
            .total_cmp(&self.dist)
            .then_with(|| self.node.cmp(&other.node))
    }
}

impl PartialOrd for HeapState {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Shortest path over `body` between `it` and `jt` within `limit`, returning `(distance, waypoints)`.
fn shortest_surface_path(
    it: &CopperItem,
    jt: &CopperItem,
    direct: (P, P, f64),
    body: &Body,
    vg: &BodyVisGraph,
    limit: f64,
) -> Option<(f64, Vec<P>)> {
    let (p_a, p_b, straight_gap) = direct;
    if segment_visible_in_body(p_a, p_b, body, &vg.edges) {
        return Some((straight_gap, vec![p_a, p_b]));
    }

    let nv = vg.vertices.len();
    let goal_node = nv;
    let start_node = nv + 1;

    // Precompute start -> vertex and vertex -> goal edges.
    let mut start_edges: Vec<(usize, f64, P)> = Vec::new();
    let mut goal_edges: Vec<Option<(f64, P)>> = vec![None; nv];

    for (vi, rv) in vg.vertices.iter().enumerate() {
        let (ca, da) = closest_pt_on_item(rv.pt, it);
        if da <= limit
            && in_interior_cone(rv.prev, rv.pt, rv.next, ca)
            && segment_visible_in_body(ca, rv.pt, body, &vg.edges)
        {
            start_edges.push((vi, da, ca));
        }
        let (cb, db) = closest_pt_on_item(rv.pt, jt);
        if db <= limit
            && in_interior_cone(rv.prev, rv.pt, rv.next, cb)
            && segment_visible_in_body(rv.pt, cb, body, &vg.edges)
        {
            goal_edges[vi] = Some((db, cb));
        }
    }

    let mut dist = vec![f64::INFINITY; nv + 2];
    let mut prev = vec![usize::MAX; nv + 2];
    let mut heap = BinaryHeap::new();

    dist[start_node] = 0.0;
    for &(vi, d, _) in &start_edges {
        if d < dist[vi] {
            dist[vi] = d;
            prev[vi] = start_node;
            heap.push(HeapState { dist: d, node: vi });
        }
    }

    while let Some(HeapState { dist: d, node: u }) = heap.pop() {
        if u == goal_node {
            // Reconstruct waypoints.
            let mut rev_nodes = Vec::new();
            let mut cur = goal_node;
            while cur != start_node && cur != usize::MAX {
                rev_nodes.push(cur);
                cur = prev[cur];
            }
            rev_nodes.reverse();
            let mut path = Vec::new();
            if let Some(&first_v) = rev_nodes.first()
                && first_v < nv
                && let Some((_, _, ca)) = start_edges.iter().find(|&&(vi, _, _)| vi == first_v)
            {
                path.push(*ca);
            }
            for &node in &rev_nodes {
                if node < nv {
                    path.push(vg.vertices[node].pt);
                }
            }
            if rev_nodes.len() >= 2
                && let Some(last_v) = rev_nodes.get(rev_nodes.len() - 2).copied()
                && last_v < nv
                && let Some((_, cb)) = goal_edges[last_v]
            {
                path.push(cb);
            }
            return Some((d, path));
        }
        if d > dist[u] || d > limit {
            continue;
        }
        if let Some((dg, _)) = goal_edges[u] {
            let nd = d + dg;
            if nd < dist[goal_node] && nd <= limit {
                dist[goal_node] = nd;
                prev[goal_node] = u;
                heap.push(HeapState {
                    dist: nd,
                    node: goal_node,
                });
            }
        }
        for &(v, w) in &vg.adj[u] {
            let nd = d + w;
            if nd < dist[v] && nd <= limit {
                dist[v] = nd;
                prev[v] = u;
                heap.push(HeapState { dist: nd, node: v });
            }
        }
    }

    None
}

fn format_path(path: &[P]) -> String {
    path.iter()
        .map(|p| {
            format!(
                "({}, {})",
                fmt_mm_readout(p.x.round() as Nm),
                fmt_mm_readout(p.y.round() as Nm)
            )
        })
        .collect::<Vec<_>>()
        .join(" -> ")
}

fn body_of_point(p: P, bodies: &[Body]) -> Option<usize> {
    if let Some(i) = bodies.iter().position(|b| b.contains(p)) {
        return Some(i);
    }
    // Fallback if point lies right on an outline/hole edge.
    let mut best = None;
    let mut best_d = 10_000.0;
    for (bi, b) in bodies.iter().enumerate() {
        for i in 0..b.outer.len() {
            let d = pt_seg(p, b.outer[i], b.outer[(i + 1) % b.outer.len()]);
            if d < best_d {
                best_d = d;
                best = Some(bi);
            }
        }
    }
    best
}

fn creepage_in(
    b: &Board,
    idx: &CopperIndex,
    opt: &DrcOptions,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    let res = Resolver::new(b);
    let max_creep = max_creepage_distance(&res);
    if max_creep <= 0 {
        return Ok(Vec::new());
    }

    let bodies = one_task(ctx, || board_bodies(b))?;
    let vis_graphs: Vec<OnceLock<BodyVisGraph>> = (0..bodies.len()).map(|_| OnceLock::new()).collect();

    let mut out = par_chunks(idx.items.len(), ITEM_CHUNK, ctx, |range| {
        let mut local = Vec::new();
        for i in range {
            let it = &idx.items[i];
            if it.hole_only || it.net.is_none() {
                continue;
            }
            if opt
                .region
                .is_some_and(|r| !r.inflate(max_creep).intersects(&it.bbox))
            {
                continue;
            }
            for l in it.layers.iter() {
                let mut cands = idx.query_items(l, &it.bbox.inflate(max_creep));
                cands.sort_unstable();
                cands.dedup();
                for j in cands {
                    let jt = &idx.items[j as usize];
                    if jt.hole_only || jt.net.is_none() {
                        continue;
                    }
                    let lower_checked = opt
                        .region
                        .is_none_or(|r| r.inflate(max_creep).intersects(&jt.bbox));
                    if j as usize == i || (j as usize <= i && lower_checked) {
                        continue;
                    }
                    if it.net == jt.net || it.has_net(jt.net) || jt.has_net(it.net) || items_of_alternates(b, it.item, jt.item) {
                        continue;
                    }
                    if bbox_gap(it.bbox, jt.bbox) >= max_creep as f64 - DRC_EPSILON {
                        continue;
                    }
                    let Some((req, rule_name, sev)) = resolve_creepage_rule(
                        b,
                        &res,
                        ticad_rules::resolver::copper_subject(it),
                        ticad_rules::resolver::copper_subject(jt),
                        l,
                    ) else {
                        continue;
                    };
                    if sev == Severity::Ignore || req <= 0 {
                        continue;
                    }
                    if bbox_gap(it.bbox, jt.bbox) >= req as f64 - DRC_EPSILON {
                        continue;
                    }
                    let (p_a, p_b, straight_gap) = closest_pair_items(it, jt);
                    if straight_gap >= req as f64 - DRC_EPSILON {
                        continue;
                    }

                    let limit = req as f64 - DRC_EPSILON;
                    let result = if bodies.is_empty() {
                        Some((straight_gap, vec![p_a, p_b]))
                    } else {
                        match (body_of_point(p_a, &bodies), body_of_point(p_b, &bodies)) {
                            (Some(ba), Some(bb)) if ba == bb => {
                                let vg = vis_graphs[ba]
                                    .get_or_init(|| BodyVisGraph::build(&bodies[ba], max_creep));
                                shortest_surface_path(
                                    it,
                                    jt,
                                    (p_a, p_b, straight_gap),
                                    &bodies[ba],
                                    vg,
                                    limit,
                                )
                            }
                            _ => None,
                        }
                    };

                    if let Some((actual_f, path)) = result
                        && actual_f < limit
                    {
                        let pos_p = path.first().copied().unwrap_or(p_a);
                        let pos = Point::new(pos_p.x.round() as Nm, pos_p.y.round() as Nm);
                        let rule_label = format!("{rule_name} (path: {})", format_path(&path));
                        local.push(
                            Violation::new(
                                b,
                                "creepage",
                                rule_label,
                                vec![it.item, jt.item],
                                pos,
                                Some(l),
                                Some(req),
                                Some(actual_f.round() as Nm),
                            )
                            .with_severity(sev),
                        );
                    }
                }
            }
        }
        local
    })?;

    if out.is_empty() {
        return Ok(out);
    }
    sort_violations_in(b, &mut out, ctx)?;
    one_task(ctx, move || {
        let mut seen = HashSet::new();
        out.retain(|v| {
            let mut k = v.items.clone();
            k.sort();
            seen.insert((v.kind, k))
        });
        out
    })
}
