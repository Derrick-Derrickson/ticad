//! Route start points, end snapping, and remaining head ratsnest
//! (REQ_RTE_024, REQ_RTE_025, REQ_RTE_026).

use crate::locked::{protection, Protection};
use std::collections::{HashMap, HashSet};
use ticad_conn::{Connectivity, UnionFind, CONNECTIVITY_EPS_NM};
use ticad_core::new_uuid;
use ticad_geom::prim::{closest_t, ArcC, P};
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::{Board, LayerId, LayerSet, NetId, Nm, Point, Track, TrackGeom};

use crate::session::{Route, RouteError};

/// Pending split of an existing track when a route starts from its middle (REQ_RTE_026).
#[derive(Clone, Debug, PartialEq)]
pub struct TrackSplit {
    pub remove_uuid: String,
    pub parts: [Track; 2],
}

/// Target point and item returned by [`snap_end`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapTarget {
    pub point: Point,
    pub item: ItemRef,
}

/// Remaining ratsnest connection from the active route head to the nearest unconnected
/// same-net item (REQ_RTE_025).
#[derive(Clone, Debug, PartialEq)]
pub struct HeadRatsnest {
    pub from: Point,
    pub to: Point,
    pub target: ItemRef,
    pub length: f64,
}

#[derive(Clone, Debug)]
struct NetItem {
    item: ItemRef,
    idx_id: u32,
    cluster: u32,
    layers: LayerSet,
}

/// Per-net endpoint state cached on a [`Route`] so `snap_end` and `head_ratsnest` stay
/// bounded to the single active net.
#[derive(Clone, Debug)]
pub(crate) struct NetEndpoints {
    net: NetId,
    items: Vec<NetItem>,
    by_idx: HashMap<u32, usize>,
    start_clusters: Vec<u32>,
}

fn round_point(p: P) -> Point {
    Point::new(p.x.round() as Nm, p.y.round() as Nm)
}

fn closest_point_on_track(geom: &TrackGeom, target: Point) -> Point {
    let tp = P::from(target);
    match *geom {
        TrackGeom::Segment { a, b } => {
            let t = closest_t(tp, P::from(a), P::from(b));
            if t <= 0.0 {
                a
            } else if t >= 1.0 {
                b
            } else {
                let pa = P::from(a);
                let pb = P::from(b);
                round_point(pa.add(pb.sub(pa).mul(t)))
            }
        }
        TrackGeom::Arc { start, mid, end } => {
            let Some(arc) = ArcC::from_3pts(P::from(start), P::from(mid), P::from(end)) else {
                return if target.dist(start) <= target.dist(end) { start } else { end };
            };
            let v = tp.sub(arc.c);
            let ang = v.y.atan2(v.x);
            if arc.contains_angle(ang) {
                let p = arc.c.add(P::new(arc.r * ang.cos(), arc.r * ang.sin()));
                round_point(p)
            } else if target.dist(start) <= target.dist(end) {
                start
            } else {
                end
            }
        }
    }
}

fn arc_split_mid(arc: &ArcC, a0: f64, a1: f64) -> Point {
    let mut da = a1 - a0;
    if arc.sweep >= 0.0 {
        while da <= 0.0 {
            da += std::f64::consts::TAU;
        }
        while da > std::f64::consts::TAU {
            da -= std::f64::consts::TAU;
        }
    } else {
        while da >= 0.0 {
            da -= std::f64::consts::TAU;
        }
        while da < -std::f64::consts::TAU {
            da += std::f64::consts::TAU;
        }
    }
    let am = a0 + 0.5 * da;
    round_point(arc.c.add(P::new(arc.r * am.cos(), arc.r * am.sin())))
}

/// Resolve a route start on an existing track, returning `(start_point, layer, net, split)`.
pub(crate) fn plan_track_start(
    b: &Board,
    index: usize,
    at: Point,
) -> Result<(Point, LayerId, NetId, Option<TrackSplit>), RouteError> {
    if index >= b.tracks.len() {
        return Err(RouteError(format!("no track at index {index}")));
    }
    let t = &b.tracks[index];
    let proj = closest_point_on_track(&t.geom, at);
    let (start_pt, end_pt) = t.endpoints();
    if proj == start_pt || proj == end_pt {
        return Ok((proj, t.layer, t.net, None));
    }
    match protection(b, t) {
        Some(Protection::Locked) => return Err(RouteError(format!("track {index} is locked"))),
        Some(Protection::Owned) => return Err(RouteError(format!("track {index} is mechanically owned"))),
        None => {}
    }

    let (geom1, geom2) = match t.geom {
        TrackGeom::Segment { a, b } => (
            TrackGeom::Segment { a, b: proj },
            TrackGeom::Segment { a: proj, b },
        ),
        TrackGeom::Arc { start, mid, end } => {
            if let Some(arc) = ArcC::from_3pts(P::from(start), P::from(mid), P::from(end)) {
                let pv = P::from(proj).sub(arc.c);
                let ap = pv.y.atan2(pv.x);
                let mid1 = arc_split_mid(&arc, arc.a0, ap);
                let mid2 = arc_split_mid(&arc, ap, arc.a0 + arc.sweep);
                (
                    TrackGeom::Arc { start, mid: mid1, end: proj },
                    TrackGeom::Arc { start: proj, mid: mid2, end },
                )
            } else {
                (
                    TrackGeom::Segment { a: start, b: proj },
                    TrackGeom::Segment { a: proj, b: end },
                )
            }
        }
    };

    let mut t1 = t.clone();
    t1.geom = geom1;
    t1.uuid = new_uuid();
    let mut t2 = t.clone();
    t2.geom = geom2;
    t2.uuid = new_uuid();

    Ok((
        proj,
        t.layer,
        t.net,
        Some(TrackSplit { remove_uuid: t.uuid.clone(), parts: [t1, t2] }),
    ))
}

fn via_layers_in_stack(b: &Board, v: &ticad_model::Via) -> Vec<LayerId> {
    let stack = b.copper_stack();
    let i0 = stack.iter().position(|&l| l == v.layers.0);
    let i1 = stack.iter().position(|&l| l == v.layers.1);
    match (i0, i1) {
        (Some(a), Some(c)) => stack[a.min(c)..=a.max(c)].to_vec(),
        _ => vec![v.layers.0, v.layers.1],
    }
}

impl NetEndpoints {
    /// Build per-net connectivity and target data bounded to `net`.
    pub(crate) fn build(
        b: &Board,
        idx: &CopperIndex,
        conn: Option<&Connectivity>,
        net: NetId,
        start: Point,
        start_layer: LayerId,
        start_item: Option<ItemRef>,
    ) -> Self {
        if net.is_none() {
            return Self {
                net,
                items: Vec::new(),
                by_idx: HashMap::new(),
                start_clusters: Vec::new(),
            };
        }

        let mut items = Vec::new();
        let mut by_idx = HashMap::new();
        for (i, it) in idx.items.iter().enumerate() {
            if it.hole_only || !it.has_net(net) {
                continue;
            }
            let local = items.len();
            by_idx.insert(i as u32, local);
            items.push(NetItem {
                item: it.item,
                idx_id: i as u32,
                cluster: conn.map_or(local as u32, |c| c.cluster[i]),
                layers: it.layers,
            });
        }

        if conn.is_none() && items.len() > 1 {
            let mut uf = UnionFind::new(items.len());
            let copper = b.copper_layers();
            for (local_i, ni) in items.iter().enumerate() {
                let it = &idx.items[ni.idx_id as usize];
                let box_inf = it.bbox.inflate(10);
                for l in it.layers.intersect(copper).iter() {
                    for j in idx.query_items(l, &box_inf) {
                        if let Some(&local_j) = by_idx.get(&j)
                            && local_j > local_i
                            && idx.gap_prims_item(&it.prims, l, j, 1.0) <= CONNECTIVITY_EPS_NM
                        {
                            uf.union(local_i as u32, local_j as u32);
                        }
                    }
                }
            }
            for (k, ni) in items.iter_mut().enumerate() {
                ni.cluster = uf.find(k as u32);
            }
        }

        let mut start_clusters = Vec::new();
        if let Some(si) = start_item {
            for ni in &items {
                if ni.item == si && !start_clusters.contains(&ni.cluster) {
                    start_clusters.push(ni.cluster);
                }
            }
        }
        let sp = P::from(start);
        let probe = Prim::Cap { a: sp, b: sp, r: 0.0 };
        let probe_box = ticad_model::Rect::from_points(start, start).inflate(10);
        for j in idx.query_items(start_layer, &probe_box) {
            if let Some(&local_j) = by_idx.get(&j)
                && idx.gap_prims_item(std::slice::from_ref(&probe), start_layer, j, 1.0) <= CONNECTIVITY_EPS_NM
            {
                let cl = items[local_j].cluster;
                if !start_clusters.contains(&cl) {
                    start_clusters.push(cl);
                }
            }
        }

        Self { net, items, by_idx, start_clusters }
    }

    fn connected_clusters(&self, b: &Board, idx: &CopperIndex, route: &Route) -> HashSet<u32> {
        let mut connected: HashSet<u32> = self.start_clusters.iter().copied().collect();
        for t in &route.tracks {
            let prim = match t.geom {
                TrackGeom::Segment { a, b } => Prim::cap(a, b, t.width / 2),
                TrackGeom::Arc { start, mid, end } => Prim::arc(start, mid, end, t.width / 2),
            };
            let bb = prim.bbox().inflate(10);
            for j in idx.query_items(t.layer, &bb) {
                if let Some(&local_j) = self.by_idx.get(&j)
                    && idx.gap_prims_item(std::slice::from_ref(&prim), t.layer, j, 1.0) <= CONNECTIVITY_EPS_NM
                {
                    connected.insert(self.items[local_j].cluster);
                }
            }
        }
        for v in &route.vias {
            let prim = Prim::cap(v.pos, v.pos, v.size / 2);
            let bb = prim.bbox().inflate(10);
            for l in via_layers_in_stack(b, v) {
                for j in idx.query_items(l, &bb) {
                    if let Some(&local_j) = self.by_idx.get(&j)
                        && idx.gap_prims_item(std::slice::from_ref(&prim), l, j, 1.0) <= CONNECTIVITY_EPS_NM
                    {
                        connected.insert(self.items[local_j].cluster);
                    }
                }
            }
        }
        connected
    }
}

fn target_point_for_item(b: &Board, item: ItemRef, from: Point) -> Option<Point> {
    match item {
        ItemRef::Pad { fp, pad } => {
            let fi = fp as usize;
            (fi < b.footprints.len())
                .then(|| b.footprints[fi].pads.get(pad as usize))
                .flatten()
                .map(|p| p.pos)
        }
        ItemRef::Track(i) => {
            let idx = i as usize;
            (idx < b.tracks.len()).then(|| closest_point_on_track(&b.tracks[idx].geom, from))
        }
        ItemRef::Via(i) => {
            let idx = i as usize;
            (idx < b.vias.len()).then_some(b.vias[idx].pos)
        }
        _ => None,
    }
}

/// Snap the end of `route` to the nearest unconnected pad or track of the same net on the
/// current routing layer within `snap_radius` of `cursor` (REQ_RTE_024).
pub fn snap_end(
    route: &Route,
    b: &Board,
    idx: &CopperIndex,
    head: Point,
    cursor: Point,
    snap_radius: Nm,
) -> Option<SnapTarget> {
    if route.net.is_none() || snap_radius < 0 {
        return None;
    }
    let endpoints = route.net_endpoints();
    let owned;
    let ep = match endpoints {
        Some(e) if e.net == route.net => e,
        _ => {
            owned = NetEndpoints::build(b, idx, None, route.net, route.start, route.layer, None);
            &owned
        }
    };
    if ep.items.is_empty() {
        return None;
    }
    let connected = ep.connected_clusters(b, idx, route);
    let max_d = snap_radius as f64;

    let mut best: Option<(f64, f64, u8, SnapTarget)> = None;
    for ni in &ep.items {
        if connected.contains(&ni.cluster) || !ni.layers.contains(route.layer) {
            continue;
        }
        let kind_rank = match ni.item {
            ItemRef::Pad { .. } => 0u8,
            ItemRef::Track(_) => 1u8,
            _ => continue,
        };
        let Some(pt) = target_point_for_item(b, ni.item, cursor) else {
            continue;
        };
        let d_cursor = pt.dist(cursor);
        if d_cursor > max_d {
            continue;
        }
        let d_head = pt.dist(head);
        let replace = match &best {
            None => true,
            Some((bd, bh, br, bt)) => {
                (d_cursor, d_head, kind_rank) < (*bd, *bh, *br)
                    || ((d_cursor, d_head, kind_rank) == (*bd, *bh, *br) && ni.item < bt.item)
            }
        };
        if replace {
            best = Some((d_cursor, d_head, kind_rank, SnapTarget { point: pt, item: ni.item }));
        }
    }
    best.map(|(_, _, _, target)| target)
}

/// Compute the remaining ratsnest connection from `route.head` to the nearest unconnected item
/// of the active net (REQ_RTE_025). Bounded to the single active net.
pub fn head_ratsnest(route: &Route, b: &Board, idx: &CopperIndex) -> Option<HeadRatsnest> {
    if route.net.is_none() {
        return None;
    }
    let endpoints = route.net_endpoints();
    let owned;
    let ep = match endpoints {
        Some(e) if e.net == route.net => e,
        _ => {
            owned = NetEndpoints::build(b, idx, None, route.net, route.start, route.layer, None);
            &owned
        }
    };
    if ep.items.is_empty() {
        return None;
    }
    let connected = ep.connected_clusters(b, idx, route);

    let mut best: Option<HeadRatsnest> = None;
    for ni in &ep.items {
        if connected.contains(&ni.cluster) {
            continue;
        }
        let Some(to) = target_point_for_item(b, ni.item, route.head) else {
            continue;
        };
        let length = route.head.dist(to);
        let replace = match &best {
            None => true,
            Some(cur) => length < cur.length || (length == cur.length && ni.item < cur.target),
        };
        if replace {
            best = Some(HeadRatsnest { from: route.head, to, target: ni.item, length });
        }
    }
    best
}
