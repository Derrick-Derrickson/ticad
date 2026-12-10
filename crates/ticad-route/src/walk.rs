//! Walkaround routing mode: route around obstacles along their hulls at the resolved
//! clearance without moving any existing copper or keepouts (ARCH_ROUTE_002, REQ_RTE_003).

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashSet};
use ticad_core::{new_uuid, Snapshot};
use ticad_geom::contour::{pt_in_bodies, Body};
use ticad_geom::prim::{gap, P};
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::*;

use crate::line::{cross, f, pt, F};
use crate::session::{board_bodies, plan_waypoints, Blocker, Route};
use crate::settings::{RouteOptions, RouteSettings};

/// Safety margin (5 um) added to obstacle hulls so integer-nm rounding never dips below
/// the exact DRC clearance.
const HULL_MARGIN_NM: f64 = 5_000.0;

/// Search bounds to keep every interactive walkaround step responsive.
const MAX_OBSTACLES: usize = 16;
const MAX_EXPANSIONS: usize = 128;
const MAX_SEG_CHECKS: usize = 512;
const MAX_CANDIDATE_LINKS: usize = 24;

/// Uncommitted route state passed to [`around`].
#[derive(Clone, Debug)]
pub struct Pending<'a> {
    pub net: NetId,
    pub layer: LayerId,
    pub width: Nm,
    pub tracks: &'a [Track],
    pub vias: &'a [Via],
    pub opts: &'a RouteOptions,
}

impl<'a> Pending<'a> {
    /// Borrow the uncommitted state of an active [`Route`] session.
    pub fn from_route(r: &'a Route) -> Self {
        Self {
            net: r.net,
            layer: r.layer,
            width: r.width,
            tracks: &r.tracks,
            vias: &r.vias,
            opts: &r.opts,
        }
    }
}

/// Result of [`around`].
#[derive(Clone, Debug, PartialEq)]
pub struct Walked {
    /// New track segments from `head` to the final reached point (empty if blocked at `head` or `head == target`).
    pub tracks: Vec<Track>,
    /// Final head position (`target` when `reached` is `true`, otherwise the furthest legal point).
    pub head: Point,
    /// Whether `target` was legally reached.
    pub reached: bool,
    /// What blocked the route when `reached` is `false`.
    pub blocker: Option<Blocker>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ObstacleId {
    Copper(u32),
    Keepout(usize),
    PendingVia(usize),
    PendingTrack(usize),
    Edge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HeapEntry {
    f_nm: i64,
    node: usize,
}

impl Ord for HeapEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        // Min-heap by f_nm, deterministic tie-break by node index.
        other.f_nm.cmp(&self.f_nm).then_with(|| other.node.cmp(&self.node))
    }
}

impl PartialOrd for HeapEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

struct WalkCtx<'a> {
    b: &'a Board,
    idx: &'a CopperIndex,
    pending: &'a Pending<'a>,
    res: ticad_rules::Resolver,
    max_clear: Nm,
    edges: Vec<Prim>,
    bodies: Vec<Body>,
    seg_checks: usize,
}

impl<'a> WalkCtx<'a> {
    fn new(b: &'a Board, idx: &'a CopperIndex, pending: &'a Pending<'a>) -> Self {
        let res = ticad_rules::Resolver::new(b);
        let max_clear = res.max_clearance(b) + 1_000_000;
        let edges = if pending.opts.check_edges { ticad_drc::edge_prims(b) } else { Vec::new() };
        let bodies = if pending.opts.check_edges { board_bodies(b) } else { Vec::new() };
        Self {
            b,
            idx,
            pending,
            res,
            max_clear,
            edges,
            bodies,
            seg_checks: 0,
        }
    }

    fn clearance_for(&self, prim: &Prim, other: &ticad_geom::CopperItem) -> Nm {
        let me = ticad_rules::Subject {
            item: ItemRef::Track(u32::MAX),
            net: self.pending.net,
            prims: std::slice::from_ref(prim),
        };
        let them = ticad_rules::Subject {
            item: other.item,
            net: other.net,
            prims: &other.prims,
        };
        if other.hole_only {
            self.res.hole_clearance(self.b, me, false, them, true, Some(self.pending.layer))
        } else {
            self.res.clearance(self.b, me, them, Some(self.pending.layer))
        }
    }

    fn check_seg(&mut self, from: Point, to: Point) -> Result<(), (Blocker, ObstacleId)> {
        self.seg_checks += 1;
        let prim = Prim::cap(from, to, self.pending.width / 2);
        let bb = prim.bbox();
        let l = self.pending.layer;
        let cands = self.idx.query_items(l, &bb.inflate(self.max_clear));
        self.res.prime_items(self.b, self.idx, &cands);

        let mut worst: Option<(f64, Blocker, ObstacleId)> = None;
        for j in cands {
            let it = &self.idx.items[j as usize];
            if crate::net_tie::copper_item_connectable_from(self.b, it, self.pending.net) {
                continue;
            }
            if it.fill.is_some() && !self.pending.opts.zones_are_obstacles {
                continue;
            }
            let req = self.clearance_for(&prim, it);
            let g = self.idx.gap_prims_item(std::slice::from_ref(&prim), l, j, req as f64);
            if g < req as f64 - ticad_drc::DRC_EPSILON {
                let deficit = req as f64 - g;
                if worst.as_ref().is_none_or(|w| deficit > w.0) {
                    worst = Some((
                        deficit,
                        Blocker {
                            item: Some(it.item),
                            what: format!("{} on {}", ticad_drc::describe(self.b, it.item), l),
                            required: req,
                            actual: g.max(0.0) as Nm,
                            at: it.bbox.center(),
                        },
                        ObstacleId::Copper(j),
                    ));
                }
            }
        }

        // Pending other-net vias and tracks (e.g. from placed via structures).
        if !self.pending.vias.is_empty() || !self.pending.tracks.is_empty() {
            let stack = self.b.copper_stack();
            let me = ticad_rules::Subject {
                item: ItemRef::Track(u32::MAX),
                net: self.pending.net,
                prims: std::slice::from_ref(&prim),
            };
            for (vi, pv) in self.pending.vias.iter().enumerate() {
                if pv.net == self.pending.net || !crate::via::span_layers_of(&stack, pv.layers).contains(&l) {
                    continue;
                }
                let pv_prim = Prim::cap(pv.pos, pv.pos, pv.size / 2);
                let them = ticad_rules::Subject {
                    item: ItemRef::Via(u32::MAX),
                    net: pv.net,
                    prims: std::slice::from_ref(&pv_prim),
                };
                let req = self.res.clearance(self.b, me, them, Some(l));
                let g = gap(&prim, &pv_prim);
                if g < req as f64 - ticad_drc::DRC_EPSILON {
                    let deficit = req as f64 - g;
                    if worst.as_ref().is_none_or(|w| deficit > w.0) {
                        worst = Some((
                            deficit,
                            Blocker {
                                item: None,
                                what: format!("pending via ({}) on {l}", self.b.net_name(pv.net)),
                                required: req,
                                actual: g.max(0.0) as Nm,
                                at: pv.pos,
                            },
                            ObstacleId::PendingVia(vi),
                        ));
                    }
                }
            }
            for (ti, pt) in self.pending.tracks.iter().enumerate() {
                if pt.net == self.pending.net || pt.layer != l {
                    continue;
                }
                let pt_prim = match pt.geom {
                    TrackGeom::Segment { a, b: tb } => Prim::cap(a, tb, pt.width / 2),
                    TrackGeom::Arc { start, mid, end } => Prim::arc(start, mid, end, pt.width / 2),
                };
                let them = ticad_rules::Subject {
                    item: ItemRef::Track(u32::MAX),
                    net: pt.net,
                    prims: std::slice::from_ref(&pt_prim),
                };
                let req = self.res.clearance(self.b, me, them, Some(l));
                let g = gap(&prim, &pt_prim);
                if g < req as f64 - ticad_drc::DRC_EPSILON {
                    let deficit = req as f64 - g;
                    if worst.as_ref().is_none_or(|w| deficit > w.0) {
                        worst = Some((
                            deficit,
                            Blocker {
                                item: None,
                                what: format!("pending track ({}) on {l}", self.b.net_name(pt.net)),
                                required: req,
                                actual: g.max(0.0) as Nm,
                                at: pt.endpoints().0,
                            },
                            ObstacleId::PendingTrack(ti),
                        ));
                    }
                }
            }
        }

        // Keepouts.
        for (zi, z) in self.b.zones.iter().enumerate() {
            let Some(k) = &z.keepout else { continue };
            if !z.layers.contains(l) || !k.tracks {
                continue;
            }
            for ring in &z.outline {
                let poly = Prim::Poly { pts: ring.iter().map(|p| P::from(*p)).collect() };
                if gap(&prim, &poly) <= 0.0 {
                    return Err((
                        Blocker {
                            item: None,
                            what: format!("rule area '{}' on {} (no tracks allowed)", z.name, l),
                            required: 0,
                            actual: 0,
                            at: ring[0],
                        },
                        ObstacleId::Keepout(zi),
                    ));
                }
            }
        }

        // Board edges and outline.
        if self.pending.opts.check_edges {
            let req = self.res.edge_clearance(self.b, ItemRef::Track(u32::MAX), false);
            for e in &self.edges {
                let g = gap(&prim, e);
                if g < req as f64 - ticad_drc::DRC_EPSILON {
                    let deficit = req as f64 - g;
                    if worst.as_ref().is_none_or(|w| deficit > w.0) {
                        let a = e.anchor();
                        worst = Some((
                            deficit,
                            Blocker {
                                item: None,
                                what: "board edge (Edge.Cuts)".into(),
                                required: req,
                                actual: g.max(0.0) as Nm,
                                at: Point::new(a.x as i64, a.y as i64),
                            },
                            ObstacleId::Edge,
                        ));
                    }
                }
            }
            if !self.bodies.is_empty() {
                let (a, bpt) = prim.ends();
                if !pt_in_bodies(a, &self.bodies) || !pt_in_bodies(bpt, &self.bodies) {
                    return Err((
                        Blocker {
                            item: None,
                            what: "outside the board outline".into(),
                            required: 0,
                            actual: 0,
                            at: Point::new(bpt.x as i64, bpt.y as i64),
                        },
                        ObstacleId::Edge,
                    ));
                }
            }
        }

        if let Some((_, blk, obs)) = worst {
            Err((blk, obs))
        } else {
            Ok(())
        }
    }

    fn probe_seg(&mut self, from: Point, to: Point) -> Result<(), (Blocker, ObstacleId, Point)> {
        let Err((full_blk, full_obs)) = self.check_seg(from, to) else {
            return Ok(());
        };
        let lerp = |t: f64| {
            Point::new(
                from.x + ((to.x - from.x) as f64 * t).round() as i64,
                from.y + ((to.y - from.y) as f64 * t).round() as i64,
            )
        };
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..22 {
            let mid = (lo + hi) * 0.5;
            let pm = lerp(mid);
            if self.check_seg(from, pm).is_ok() {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let furthest = lerp(lo);
        let (blk, obs) = self.check_seg(from, lerp(hi)).err().unwrap_or((full_blk, full_obs));
        Err((blk, obs, furthest))
    }

    fn obstacle_hull(&mut self, obs: ObstacleId) -> Vec<Point> {
        let mut pts: Vec<F> = Vec::new();
        let half_w = self.pending.width as f64 * 0.5;
        match obs {
            ObstacleId::Copper(j) => {
                let it = &self.idx.items[j as usize];
                let probe = Prim::cap(Point::new(0, 0), Point::new(0, 0), self.pending.width / 2);
                let req = self.clearance_for(&probe, it) as f64;
                let d_base = req + half_w + HULL_MARGIN_NM;
                for pr in &it.prims {
                    match pr {
                        Prim::Cap { a, b, r } => {
                            push_octagon(&mut pts, (a.x, a.y), d_base + r);
                            if a != b {
                                push_octagon(&mut pts, (b.x, b.y), d_base + r);
                            }
                        }
                        Prim::Poly { pts: poly_pts } => {
                            for p in poly_pts {
                                push_octagon(&mut pts, (p.x, p.y), d_base);
                            }
                        }
                        Prim::Arc { c, rad, a0, sweep, w } => {
                            let steps = 12;
                            for s in 0..=steps {
                                let ang = a0 + sweep * (s as f64 / steps as f64);
                                let p = (c.x + rad * ang.cos(), c.y + rad * ang.sin());
                                push_octagon(&mut pts, p, d_base + w);
                            }
                        }
                    }
                }
            }
            ObstacleId::Keepout(zi) => {
                let d = half_w + HULL_MARGIN_NM;
                for ring in &self.b.zones[zi].outline {
                    for p in ring {
                        push_octagon(&mut pts, f(*p), d);
                    }
                }
            }
            ObstacleId::PendingVia(vi) => {
                let pv = &self.pending.vias[vi];
                let probe = Prim::cap(Point::new(0, 0), Point::new(0, 0), self.pending.width / 2);
                let pv_prim = Prim::cap(pv.pos, pv.pos, pv.size / 2);
                let me = ticad_rules::Subject {
                    item: ItemRef::Track(u32::MAX),
                    net: self.pending.net,
                    prims: std::slice::from_ref(&probe),
                };
                let them = ticad_rules::Subject {
                    item: ItemRef::Via(u32::MAX),
                    net: pv.net,
                    prims: std::slice::from_ref(&pv_prim),
                };
                let req = self.res.clearance(self.b, me, them, Some(self.pending.layer)) as f64;
                let d = req + half_w + HULL_MARGIN_NM + pv.size as f64 * 0.5;
                push_octagon(&mut pts, f(pv.pos), d);
            }
            ObstacleId::PendingTrack(ti) => {
                let pt = &self.pending.tracks[ti];
                let probe = Prim::cap(Point::new(0, 0), Point::new(0, 0), self.pending.width / 2);
                let (a, tb) = pt.endpoints();
                let pt_prim = Prim::cap(a, tb, pt.width / 2);
                let me = ticad_rules::Subject {
                    item: ItemRef::Track(u32::MAX),
                    net: self.pending.net,
                    prims: std::slice::from_ref(&probe),
                };
                let them = ticad_rules::Subject {
                    item: ItemRef::Track(u32::MAX),
                    net: pt.net,
                    prims: std::slice::from_ref(&pt_prim),
                };
                let req = self.res.clearance(self.b, me, them, Some(self.pending.layer)) as f64;
                let d = req + half_w + HULL_MARGIN_NM + pt.width as f64 * 0.5;
                push_octagon(&mut pts, f(a), d);
                if a != tb {
                    push_octagon(&mut pts, f(tb), d);
                }
            }
            ObstacleId::Edge => return Vec::new(),
        }
        let hull_f = convex_hull_ccw(pts);
        let mut out: Vec<Point> = Vec::with_capacity(hull_f.len());
        for p in hull_f {
            let q = pt(p);
            if out.last() != Some(&q) {
                out.push(q);
            }
        }
        if out.len() > 1 && out.first() == out.last() {
            out.pop();
        }
        out
    }
}

fn push_octagon(out: &mut Vec<F>, c: F, d: f64) {
    let t = d * (std::f64::consts::PI / 8.0).tan();
    for (dx, dy) in [(d, t), (t, d), (-t, d), (-d, t), (-d, -t), (-t, -d), (t, -d), (d, -t)] {
        out.push((c.0 + dx, c.1 + dy));
    }
}

fn convex_hull_ccw(mut v: Vec<F>) -> Vec<F> {
    if v.len() < 3 {
        return v;
    }
    v.sort_by(|p, q| p.partial_cmp(q).unwrap_or(Ordering::Equal));
    v.dedup();
    let mut lower: Vec<F> = Vec::new();
    for &p in &v {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<F> = Vec::new();
    for &p in v.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn make_tracks(pts: &[Point], pending: &Pending) -> Vec<Track> {
    pts.windows(2)
        .filter(|w| w[0] != w[1])
        .map(|w| Track {
            geom: TrackGeom::Segment { a: w[0], b: w[1] },
            width: pending.width,
            layer: pending.layer,
            net: pending.net,
            locked: false,
            uuid: new_uuid(),
        })
        .collect()
}

fn simplify_path(ctx: &mut WalkCtx, path: &[Point]) -> Vec<Point> {
    if path.len() <= 2 {
        return path.to_vec();
    }
    let mut out = vec![path[0]];
    let mut i = 0;
    while i + 1 < path.len() {
        let mut next = i + 1;
        for j in (i + 2..path.len()).rev() {
            if ctx.seg_checks < MAX_SEG_CHECKS + 64 && ctx.check_seg(path[i], path[j]).is_ok() {
                next = j;
                break;
            }
        }
        out.push(path[next]);
        i = next;
    }
    out
}

/// Route from `head` to `target` around obstacles along their hulls at the resolved clearance,
/// moving nothing. Where no legal path exists, stops at the furthest legal point and names
/// what blocks.
pub fn around(
    snapshot: &Snapshot,
    pending: &Pending,
    head: Point,
    target: Point,
    settings: &RouteSettings,
) -> Walked {
    if let Some(idx) = snapshot.index() {
        around_board(&snapshot.board, idx, pending, head, target, settings)
    } else {
        let idx = CopperIndex::build(&snapshot.board);
        around_board(&snapshot.board, &idx, pending, head, target, settings)
    }
}

/// Like [`around`], using an explicit [`Board`] and [`CopperIndex`].
pub fn around_board(
    b: &Board,
    idx: &CopperIndex,
    pending: &Pending,
    head: Point,
    target: Point,
    settings: &RouteSettings,
) -> Walked {
    if head == target {
        return Walked {
            tracks: Vec::new(),
            head,
            reached: true,
            blocker: None,
        };
    }

    let mut ctx = WalkCtx::new(b, idx, pending);

    // Fast path: try the unobstructed planned waypoints first.
    let wps = plan_waypoints(head, target, settings.corner_style, settings.posture);
    let mut planned_ok = !wps.is_empty();
    let mut cur = head;
    for &wp in &wps {
        if wp != cur && ctx.check_seg(cur, wp).is_err() {
            planned_ok = false;
            break;
        }
        cur = wp;
    }
    if planned_ok {
        let mut pts = Vec::with_capacity(wps.len() + 1);
        pts.push(head);
        pts.extend(wps);
        return Walked {
            tracks: make_tracks(&pts, pending),
            head: target,
            reached: true,
            blocker: None,
        };
    }

    // Local search window around head and target.
    let span = (head.dist(target) as Nm).clamp(5_000_000, 25_000_000);
    let window = Rect::from_points(head, target).inflate(span);

    // Graph: node 0 = head, node 1 = target, nodes 2.. = legal hull vertices.
    let mut nodes = vec![head, target];
    let mut g_score = vec![0.0_f64, f64::INFINITY];
    let mut parent: Vec<Option<usize>> = vec![None, None];
    let mut closed = vec![false, false];
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(), Vec::new()];
    let mut expanded_obs: HashSet<ObstacleId> = HashSet::new();

    let mut heap = BinaryHeap::new();
    heap.push(HeapEntry {
        f_nm: head.dist(target).round() as i64,
        node: 0,
    });

    let add_obstacle_hull = |ctx: &mut WalkCtx,
                             obs: ObstacleId,
                             expanded_obs: &mut HashSet<ObstacleId>,
                             nodes: &mut Vec<Point>,
                             g_score: &mut Vec<f64>,
                             parent: &mut Vec<Option<usize>>,
                             closed: &mut Vec<bool>,
                             adj: &mut Vec<Vec<usize>>|
     -> Vec<usize> {
        if expanded_obs.len() >= MAX_OBSTACLES || !expanded_obs.insert(obs) {
            return Vec::new();
        }
        let hull = ctx.obstacle_hull(obs);
        if hull.is_empty() {
            return Vec::new();
        }
        let mut hull_nodes: Vec<Option<usize>> = Vec::with_capacity(hull.len());
        let mut added = Vec::new();
        for v in hull {
            if !window.contains(v) || ctx.check_seg(v, v).is_err() {
                hull_nodes.push(None);
                continue;
            }
            if let Some(existing) = nodes.iter().position(|&p| p.dist(v) < 100.0) {
                hull_nodes.push(Some(existing));
            } else {
                let id = nodes.len();
                nodes.push(v);
                g_score.push(f64::INFINITY);
                parent.push(None);
                closed.push(false);
                adj.push(Vec::new());
                hull_nodes.push(Some(id));
                added.push(id);
            }
        }
        let m = hull_nodes.len();
        for i in 0..m {
            if let (Some(a), Some(b)) = (hull_nodes[i], hull_nodes[(i + 1) % m])
                && a != b
                && !adj[a].contains(&b)
            {
                adj[a].push(b);
                adj[b].push(a);
            }
        }
        added
    };

    let mut expansions = 0;
    while let Some(HeapEntry { node: u, .. }) = heap.pop() {
        if u == 1 {
            break;
        }
        if closed[u] {
            continue;
        }
        closed[u] = true;
        expansions += 1;
        if expansions > MAX_EXPANSIONS || ctx.seg_checks >= MAX_SEG_CHECKS {
            break;
        }

        // 1. Try direct segment from u to target.
        let mut newly_added = Vec::new();
        match ctx.check_seg(nodes[u], target) {
            Ok(()) => {
                let ng = g_score[u] + nodes[u].dist(target);
                if ng < g_score[1] {
                    g_score[1] = ng;
                    parent[1] = Some(u);
                    heap.push(HeapEntry { f_nm: ng.round() as i64, node: 1 });
                }
            }
            Err((_blk, obs)) => {
                newly_added = add_obstacle_hull(
                    &mut ctx,
                    obs,
                    &mut expanded_obs,
                    &mut nodes,
                    &mut g_score,
                    &mut parent,
                    &mut closed,
                    &mut adj,
                );
            }
        }

        // 2. Collect candidate neighbors: hull perimeter neighbors, newly added hull vertices,
        //    and a bounded set of closest unclosed nodes.
        let mut cands: Vec<usize> = adj[u].clone();
        for &id in &newly_added {
            if !cands.contains(&id) {
                cands.push(id);
            }
        }
        let mut others: Vec<(f64, usize)> = (2..nodes.len())
            .filter(|&v| v != u && !closed[v] && !cands.contains(&v))
            .map(|v| (nodes[u].dist(nodes[v]) + nodes[v].dist(target), v))
            .collect();
        others.sort_by(|a, c| a.0.total_cmp(&c.0).then_with(|| a.1.cmp(&c.1)));
        cands.extend(others.into_iter().take(MAX_CANDIDATE_LINKS).map(|(_, v)| v));

        for v in cands {
            if closed[v] || ctx.seg_checks >= MAX_SEG_CHECKS {
                continue;
            }
            let ng = g_score[u] + nodes[u].dist(nodes[v]);
            if ng >= g_score[v] {
                continue;
            }
            match ctx.check_seg(nodes[u], nodes[v]) {
                Ok(()) => {
                    g_score[v] = ng;
                    parent[v] = Some(u);
                    let f_val = ng + nodes[v].dist(target);
                    heap.push(HeapEntry { f_nm: f_val.round() as i64, node: v });
                }
                Err((_blk, obs2)) => {
                    let extra = add_obstacle_hull(
                        &mut ctx,
                        obs2,
                        &mut expanded_obs,
                        &mut nodes,
                        &mut g_score,
                        &mut parent,
                        &mut closed,
                        &mut adj,
                    );
                    for nv in extra {
                        if ctx.seg_checks >= MAX_SEG_CHECKS {
                            break;
                        }
                        let ng2 = g_score[u] + nodes[u].dist(nodes[nv]);
                        if ng2 < g_score[nv] && ctx.check_seg(nodes[u], nodes[nv]).is_ok() {
                            g_score[nv] = ng2;
                            parent[nv] = Some(u);
                            let f_val = ng2 + nodes[nv].dist(target);
                            heap.push(HeapEntry { f_nm: f_val.round() as i64, node: nv });
                        }
                    }
                }
            }
        }
    }

    if g_score[1].is_finite() {
        let mut rev = Vec::new();
        let mut cur = Some(1);
        while let Some(n) = cur {
            rev.push(nodes[n]);
            cur = parent[n];
        }
        rev.reverse();
        let simplified = simplify_path(&mut ctx, &rev);
        return Walked {
            tracks: make_tracks(&simplified, pending),
            head: target,
            reached: true,
            blocker: None,
        };
    }

    // No legal path to target: pick the reachable legal node closest to target, then advance
    // as far as legally possible toward target and report what blocks.
    let mut u_best = 0;
    let mut best_dist = head.dist(target);
    for (i, &g) in g_score.iter().enumerate() {
        if i != 1 && g.is_finite() {
            let d = nodes[i].dist(target);
            if d < best_dist {
                best_dist = d;
                u_best = i;
            }
        }
    }

    let mut rev = Vec::new();
    let mut cur = Some(u_best);
    while let Some(n) = cur {
        rev.push(nodes[n]);
        cur = parent[n];
    }
    rev.reverse();

    let (final_head, blocker) = match ctx.probe_seg(nodes[u_best], target) {
        Ok(()) => (target, None),
        Err((blk, _obs, furthest)) => {
            if furthest != nodes[u_best] {
                rev.push(furthest);
            }
            (furthest, Some(blk))
        }
    };

    let reached = blocker.is_none() && final_head == target;
    let simplified = simplify_path(&mut ctx, &rev);
    Walked {
        tracks: make_tracks(&simplified, pending),
        head: final_head,
        reached,
        blocker,
    }
}
