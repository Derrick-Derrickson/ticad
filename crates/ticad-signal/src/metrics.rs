//! Net metrics core and incremental cache (ARCH_SIG_001, ARCH_CORE_003, ARCH_CORE_009).

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

use ticad_conn::Connectivity;
use ticad_core::jobs::Jobs;
use ticad_core::{ChangeSet, Snapshot};
use ticad_geom::prim::ArcC;
use ticad_geom::index::via_layers;
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::par::{par_items, Cancelled, NoCtx, TaskCtx};
use ticad_model::{Board, ItemKind, LayerId, NetId, Nm, Point, Track, TrackGeom};

use crate::delay::{self, Fs, Velocity};
use crate::package::{self, Package};

/// Identifies a pad on a board by its footprint index and pad index within that footprint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PinId {
    pub fp: u32,
    pub pad: u32,
}

impl PinId {
    /// Creates a `PinId` from `(footprint_index, pad_index)`.
    pub fn new(fp: usize, pad: usize) -> Self {
        Self {
            fp: fp as u32,
            pad: pad as u32,
        }
    }

    /// Looks up a pad by footprint reference (e.g. `"U1"`) and pad number (e.g. `"1"`).
    pub fn from_ref(board: &Board, reference: &str, number: &str) -> Option<Self> {
        let (fi, fp) = board
            .footprints
            .iter()
            .enumerate()
            .find(|(_, f)| f.reference == reference)?;
        let pi = fp.pads.iter().position(|p| p.number == number)?;
        Some(Self::new(fi, pi))
    }
}

impl From<(u32, u32)> for PinId {
    fn from((fp, pad): (u32, u32)) -> Self {
        Self { fp, pad }
    }
}

impl From<(usize, usize)> for PinId {
    fn from((fp, pad): (usize, usize)) -> Self {
        Self::new(fp, pad)
    }
}

impl TryFrom<ItemRef> for PinId {
    type Error = ();

    fn try_from(item: ItemRef) -> Result<Self, Self::Error> {
        match item {
            ItemRef::Pad { fp, pad } => Ok(Self { fp, pad }),
            _ => Err(()),
        }
    }
}

/// Exact integer segment length in nanometres, rounded to nearest integer.
pub(crate) fn integer_seg_len(a: Point, b: Point) -> Nm {
    let dx = (b.x - a.x).unsigned_abs() as u128;
    let dy = (b.y - a.y).unsigned_abs() as u128;
    let d2 = dx * dx + dy * dy;
    let r = d2.isqrt();
    let rem = d2 - r * r;
    (if rem > r { r + 1 } else { r }) as Nm
}

/// Length of a track segment or arc in integer nanometres.
///
/// Segments use exact 128-bit integer arithmetic; arcs are rounded once per arc in a fixed way.
pub fn track_length(t: &Track) -> Nm {
    match t.geom {
        TrackGeom::Segment { a, b } => integer_seg_len(a, b),
        TrackGeom::Arc { start, mid, end } => {
            match ArcC::from_3pts(start.into(), mid.into(), end.into()) {
                Some(arc) => (arc.r * arc.sweep.abs()).round() as Nm,
                None => integer_seg_len(start, end),
            }
        }
    }
}

/// What a node of a [`NetGraph`] stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Node {
    /// A point of the copper on one layer.
    Point(LayerId),
    Pad,
    /// The barrel of a via, by its board index.
    Via(u32),
}

/// One piece of a [`Walk`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Track { layer: LayerId, width: Nm, length: Nm },
    /// Through a via barrel from one layer to another.
    Via { via: u32, from: LayerId, to: LayerId },
}

/// The shortest copper path from a pad to another node.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Walk {
    pub length: Nm,
    pub steps: Vec<Step>,
    /// The node reached, and the layer of the copper it was reached on.
    pub end: Option<Node>,
    pub end_layer: Option<LayerId>,
}

/// Copper connectivity graph of a single net for pin-to-pin path queries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct NetGraph {
    /// Neighbour, length and track width (zero for a join) of each edge.
    adj: Vec<Vec<(usize, Nm, Nm)>>,
    nodes: Vec<Node>,
    pad_nodes: BTreeMap<PinId, usize>,
}

impl NetGraph {
    fn add_node(&mut self, node: Node) -> usize {
        let id = self.adj.len();
        self.adj.push(Vec::new());
        self.nodes.push(node);
        id
    }

    fn add_edge(&mut self, u: usize, v: usize, w: Nm) {
        self.add_track(u, v, w, 0);
    }

    fn add_track(&mut self, u: usize, v: usize, length: Nm, width: Nm) {
        if u != v {
            self.adj[u].push((v, length, width));
            self.adj[v].push((u, length, width));
        }
    }

    /// Dijkstra from `start` until `goal` accepts a node: the distances found, the edge each
    /// node was reached by and the accepted node.
    #[allow(clippy::type_complexity)]
    fn search(&self, start: usize, goal: impl Fn(usize, Node) -> bool) -> (Vec<Nm>, Vec<Option<(usize, Nm, Nm)>>, Option<usize>) {
        let mut dist = vec![Nm::MAX; self.adj.len()];
        let mut prev: Vec<Option<(usize, Nm, Nm)>> = vec![None; self.adj.len()];
        dist[start] = 0;
        let mut heap = BinaryHeap::new();
        heap.push(Reverse((0_i64, start)));

        while let Some(Reverse((d, u))) = heap.pop() {
            if d > dist[u] {
                continue;
            }
            if goal(u, self.nodes[u]) {
                return (dist, prev, Some(u));
            }
            for &(v, w, width) in &self.adj[u] {
                let nd = d.saturating_add(w);
                if nd < dist[v] {
                    dist[v] = nd;
                    prev[v] = Some((u, w, width));
                    heap.push(Reverse((nd, v)));
                }
            }
        }
        (dist, prev, None)
    }

    /// The shortest path from `pin` to the nearest node `goal` accepts.
    fn walk(&self, pin: PinId, goal: impl Fn(usize, Node) -> bool) -> Option<Walk> {
        let &start = self.pad_nodes.get(&pin)?;
        let (dist, prev, end) = self.search(start, goal);
        let end = end?;

        let mut path = vec![(end, 0, 0)];
        let mut at = end;
        while let Some((u, length, width)) = prev[at] {
            path.push((u, length, width));
            at = u;
        }
        path.reverse();

        let mut walk = Walk { length: dist[end], end: Some(self.nodes[end]), ..Walk::default() };
        let mut via = None;
        for &(node, length, width) in &path {
            match self.nodes[node] {
                Node::Point(layer) => {
                    if let (Some(via), Some(from)) = (via.take(), walk.end_layer)
                        && from != layer
                    {
                        walk.steps.push(Step::Via { via, from, to: layer });
                    }
                    walk.end_layer = Some(layer);
                    if length > 0 {
                        walk.steps.push(Step::Track { layer, width, length });
                    }
                }
                Node::Via(v) => via = Some(v),
                Node::Pad => via = None,
            }
        }
        Some(walk)
    }

    fn shortest_path(&self, pin_a: PinId, pin_b: PinId) -> Option<Nm> {
        let &start = self.pad_nodes.get(&pin_a)?;
        let &goal = self.pad_nodes.get(&pin_b)?;
        if start == goal {
            return Some(0);
        }

        let mut dist = vec![Nm::MAX; self.adj.len()];
        dist[start] = 0;
        let mut heap = BinaryHeap::new();
        heap.push(Reverse((0_i64, start)));

        while let Some(Reverse((d, u))) = heap.pop() {
            if u == goal {
                return Some(d);
            }
            if d > dist[u] {
                continue;
            }
            for &(v, w, _) in &self.adj[u] {
                let nd = d.saturating_add(w);
                if nd < dist[v] {
                    dist[v] = nd;
                    heap.push(Reverse((nd, v)));
                }
            }
        }
        None
    }
}

/// Measured copper metrics for a single net.
///
/// Marked `#[non_exhaustive]` so later tasks can add delay, package-length, and extended-net
/// fields with defaults without breaking callers.
#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetMetrics {
    pub net: NetId,
    pub length_by_layer: BTreeMap<LayerId, Nm>,
    pub total_length: Nm,
    pub pad_count: usize,
    pub via_count: usize,
    pub unrouted_count: usize,
    /// Via barrel (z-axis) length: for each via, the stack distance between the outermost two
    /// layers this net's copper uses at that via (REQ_RTE_071). Separate from `total_length`.
    pub via_length: Nm,
    /// Delay of the routed copper, summed per segment in integer femtoseconds.
    pub routed_delay_fs: Fs,
    /// Delay of the via barrels, summed per via in integer femtoseconds.
    pub via_delay_fs: Fs,
    /// The board setting that includes the via terms in [`NetMetrics::total`] and
    /// [`NetMetrics::total_delay_fs`] (on by default).
    pub include_via_length: bool,
    /// Pad package (pad-to-die) length and delay summed over the pads of the net (REQ_RTE_072).
    /// Separate from `total_length` and the via terms; zero when no pad has the properties.
    pub package: Package,
    /// The package term of each pad that has one, for pin-to-pin paths.
    pad_package: BTreeMap<PinId, Package>,
    graph: NetGraph,
}

impl NetMetrics {
    /// Computes metrics for `net` from `snapshot`.
    ///
    /// Uses the snapshot's resolved connectivity if attached; otherwise computes connectivity
    /// on demand.
    pub fn of(snapshot: &Snapshot, net: NetId) -> Self {
        let unrouted_count = if net.is_none() {
            0
        } else if let Some(conn) = snapshot.resolved_connectivity() {
            count_unrouted(conn, net)
        } else {
            let owned_idx;
            let idx = match snapshot.index() {
                Some(idx) => idx.as_ref(),
                None => {
                    owned_idx = CopperIndex::build(&snapshot.board);
                    &owned_idx
                }
            };
            let conn = ticad_conn::compute(&snapshot.board, idx);
            count_unrouted(&conn, net)
        };
        compute_net_metrics(&snapshot.board, net, unrouted_count)
    }

    /// Net length for totals: the routed length (`total_length`), plus the via barrel length when
    /// the board setting includes it, plus the pad package length.
    pub fn total(&self) -> Nm {
        self.total_length + if self.include_via_length { self.via_length } else { 0 } + self.package.length
    }

    /// Net delay for totals in femtoseconds: routed, plus via delay when the board setting
    /// includes it, plus the pad package delay.
    pub fn total_delay_fs(&self) -> Fs {
        self.routed_delay_fs + if self.include_via_length { self.via_delay_fs } else { 0 } + self.package.delay_fs
    }

    /// Package term of one pad of this net; zero if the pad has none or is not on the net.
    pub fn pad_package(&self, pin: PinId) -> Package {
        self.pad_package.get(&pin).copied().unwrap_or_default()
    }

    /// Package term of a path between two pins: the two pads' own terms (one pad's, if they are
    /// the same pad), and nothing from the other pads of the net. `None` where [`NetMetrics::path`]
    /// finds no copper path.
    pub fn path_package(&self, pin_a: PinId, pin_b: PinId) -> Option<Package> {
        self.path(pin_a, pin_b)?;
        let a = self.pad_package(pin_a);
        Some(if pin_a == pin_b { a } else { a + self.pad_package(pin_b) })
    }

    /// Length of a path between two pins for totals: the copper path plus the package length of
    /// its two pads. `None` where there is no copper path.
    pub fn path_total(&self, pin_a: PinId, pin_b: PinId) -> Option<Nm> {
        Some(self.path(pin_a, pin_b)? + self.path_package(pin_a, pin_b)?.length)
    }

    /// Package part only of the delay of a path between two pins, in femtoseconds: the package
    /// delay of its two pads. This is not the full path delay; the routed (copper) delay is not
    /// tracked per path yet.
    pub fn path_package_delay_fs(&self, pin_a: PinId, pin_b: PinId) -> Option<Fs> {
        Some(self.path_package(pin_a, pin_b)?.delay_fs)
    }

    /// Returns the shortest copper path length in nanometres between `pin_a` and `pin_b` on this
    /// net, or `None` if either pin is not on this net or they are not connected by copper.
    ///
    /// Notes on geometric precision and scope:
    /// - Straight segments split at interior T-junctions are measured piece by piece, so `path()`
    ///   along a split segment can differ from [`track_length`] by up to 1 nm per split.
    /// - Arcs are not split at interior T-junctions.
    /// - A track endpoint landing mid-way on another track's width (off its centerline) is not
    ///   joined.
    /// - Zone copper is not included in `path()`.
    pub fn path(&self, pin_a: PinId, pin_b: PinId) -> Option<Nm> {
        self.graph.shortest_path(pin_a, pin_b)
    }

    /// The metrics of the copper of `net` alone, without the connectivity pass behind
    /// `unrouted_count` (which is left zero).
    pub(crate) fn copper(board: &Board, net: NetId) -> Self {
        compute_net_metrics(board, net, 0)
    }

    /// [`NetMetrics::path`] from `from` to every pad it reaches, in one search.
    pub(crate) fn paths_from(&self, from: PinId) -> BTreeMap<PinId, Nm> {
        let Some(&start) = self.graph.pad_nodes.get(&from) else { return BTreeMap::new() };
        let (dist, ..) = self.graph.search(start, |_, _| false);
        let pads = self.graph.pad_nodes.iter();
        pads.filter_map(|(&pin, &node)| (dist[node] != Nm::MAX).then_some((pin, dist[node]))).collect()
    }

    /// The pieces of the path of [`NetMetrics::path`].
    pub(crate) fn walk_to_pin(&self, from: PinId, to: PinId) -> Option<Walk> {
        let &end = self.graph.pad_nodes.get(&to)?;
        self.graph.walk(from, |node, _| node == end)
    }

    /// The path from a pad to the nearest via whose board index `wanted` accepts.
    pub(crate) fn walk_to_via(&self, from: PinId, wanted: impl Fn(u32) -> bool) -> Option<Walk> {
        self.graph.walk(from, |_, node| matches!(node, Node::Via(v) if wanted(v)))
    }
}

fn count_unrouted(conn: &Connectivity, net: NetId) -> usize {
    conn.ratsnest.iter().filter(|e| e.net == net).count()
}

fn dist_sq(a: Point, b: Point) -> u128 {
    let dx = (b.x - a.x).unsigned_abs() as u128;
    let dy = (b.y - a.y).unsigned_abs() as u128;
    dx * dx + dy * dy
}

/// Checks if `p` lies strictly in the interior of segment `a..b` within 1 nm.
pub(crate) fn interior_projection(a: Point, b: Point, p: Point) -> Option<i128> {
    if p == a || p == b {
        return None;
    }
    let dx = (b.x - a.x) as i128;
    let dy = (b.y - a.y) as i128;
    let len2 = dx * dx + dy * dy;
    if len2 == 0 {
        return None;
    }
    let px = (p.x - a.x) as i128;
    let py = (p.y - a.y) as i128;
    let dot = px * dx + py * dy;
    if dot <= 0 || dot >= len2 {
        return None;
    }
    let cross = px * dy - py * dx;
    let cross2 = cross.unsigned_abs().saturating_mul(cross.unsigned_abs());
    if cross2 <= len2 as u128 {
        Some(dot)
    } else {
        None
    }
}

fn compute_net_metrics(board: &Board, net: NetId, unrouted_count: usize) -> NetMetrics {
    let mut length_by_layer: BTreeMap<LayerId, Nm> = BTreeMap::new();
    let mut total_length: Nm = 0;
    let mut routed_delay_fs: Fs = 0;
    let mut velocities: BTreeMap<LayerId, Velocity> = BTreeMap::new();

    let copper_layers = board.copper_layers();
    let stack = board.copper_stack();

    // Collect tracks, vias, and pads belonging to `net` in board order.
    let mut net_tracks: Vec<&Track> = Vec::new();
    for t in board.tracks.iter() {
        if t.net == net {
            let len = track_length(t);
            *length_by_layer.entry(t.layer).or_insert(0) += len;
            total_length += len;
            let vel = velocities
                .entry(t.layer)
                .or_insert_with(|| delay::velocity(&board.stack, &board.layers, t.layer));
            routed_delay_fs += vel.delay_fs(len);
            net_tracks.push(t);
        }
    }

    let mut net_vias = Vec::new();
    let mut via_ids = Vec::new();
    for (i, v) in board.vias.iter().enumerate() {
        if v.net == net {
            net_vias.push(v);
            via_ids.push(i as u32);
        }
    }

    let mut net_pads = Vec::new();
    for (fi, fp) in board.footprints.iter().enumerate() {
        for (pi, pad) in fp.pads.iter().enumerate() {
            if pad.net == net && !pad.kind.is_aperture_only() {
                net_pads.push((PinId::new(fi, pi), pad));
            }
        }
    }

    let mut net_package = Package::default();
    let mut pad_package: BTreeMap<PinId, Package> = BTreeMap::new();
    for &(pin, pad) in &net_pads {
        let pk = package::pad_package(&board.stack, pad);
        if pk != Package::default() {
            net_package = net_package + pk;
            pad_package.insert(pin, pk);
        }
    }

    let pad_count = net_pads.len();
    let via_count = net_vias.len();

    // Build deterministic copper graph for `path(pin_a, pin_b)`.
    let mut graph = NetGraph::default();
    let mut point_nodes: BTreeMap<(LayerId, Point), usize> = BTreeMap::new();
    let mut get_point_node = |g: &mut NetGraph, layer: LayerId, pt: Point| -> usize {
        *point_nodes
            .entry((layer, pt))
            .or_insert_with(|| g.add_node(Node::Point(layer)))
    };

    // Collect all anchor points per layer (sorted by (x, y)) for T-junction and pad/via hits.
    let mut layer_points: BTreeMap<LayerId, Vec<Point>> = BTreeMap::new();
    let mut track_ends_by_layer: BTreeMap<LayerId, Vec<Point>> = BTreeMap::new();
    for t in &net_tracks {
        let (p0, p1) = t.endpoints();
        layer_points.entry(t.layer).or_default().extend([p0, p1]);
        track_ends_by_layer
            .entry(t.layer)
            .or_default()
            .extend([p0, p1]);
    }
    for v in &net_vias {
        let span = via_layers(&stack, v);
        if span.is_empty() {
            layer_points.entry(v.layers.0).or_default().push(v.pos);
            layer_points.entry(v.layers.1).or_default().push(v.pos);
        } else {
            for l in span.iter() {
                layer_points.entry(l).or_default().push(v.pos);
            }
        }
    }
    for &(_, pad) in &net_pads {
        for l in pad.layers.intersect(copper_layers).iter() {
            layer_points.entry(l).or_default().push(pad.pos);
        }
    }
    for pts in layer_points.values_mut() {
        pts.sort_unstable_by_key(|p| (p.x, p.y));
        pts.dedup();
    }
    for pts in track_ends_by_layer.values_mut() {
        pts.sort_unstable_by_key(|p| (p.x, p.y));
        pts.dedup();
    }

    // Add track edges, splitting segments at any interior anchor points on the same layer.
    for t in &net_tracks {
        match t.geom {
            TrackGeom::Segment { a, b } => {
                let mut splits: Vec<(i128, Point)> = Vec::new();
                if let Some(pts) = layer_points.get(&t.layer) {
                    let min_x = a.x.min(b.x) - 1;
                    let max_x = a.x.max(b.x) + 1;
                    let min_y = a.y.min(b.y) - 1;
                    let max_y = a.y.max(b.y) + 1;
                    let start_idx = pts.partition_point(|p| p.x < min_x);
                    for &p in &pts[start_idx..] {
                        if p.x > max_x {
                            break;
                        }
                        if p.y < min_y || p.y > max_y {
                            continue;
                        }
                        if let Some(dot) = interior_projection(a, b, p) {
                            splits.push((dot, p));
                        }
                    }
                }
                if splits.is_empty() {
                    let u = get_point_node(&mut graph, t.layer, a);
                    let v = get_point_node(&mut graph, t.layer, b);
                    graph.add_track(u, v, integer_seg_len(a, b), t.width);
                } else {
                    splits.sort_unstable_by_key(|&(dot, p)| (dot, p.x, p.y));
                    let mut prev = a;
                    let mut prev_node = get_point_node(&mut graph, t.layer, prev);
                    for &(_, pt) in &splits {
                        let cur_node = get_point_node(&mut graph, t.layer, pt);
                        graph.add_track(prev_node, cur_node, integer_seg_len(prev, pt), t.width);
                        prev = pt;
                        prev_node = cur_node;
                    }
                    let end_node = get_point_node(&mut graph, t.layer, b);
                    graph.add_track(prev_node, end_node, integer_seg_len(prev, b), t.width);
                }
            }
            TrackGeom::Arc { start, end, .. } => {
                let u = get_point_node(&mut graph, t.layer, start);
                let v = get_point_node(&mut graph, t.layer, end);
                graph.add_track(u, v, track_length(t), t.width);
            }
        }
    }

    // Add via hub nodes connecting all layers in each via's span.
    for (v, &id) in net_vias.iter().zip(&via_ids) {
        let hub = graph.add_node(Node::Via(id));
        let span = via_layers(&stack, v);
        let layers: Vec<LayerId> = if span.is_empty() {
            vec![v.layers.0, v.layers.1]
        } else {
            span.iter().collect()
        };
        for l in layers {
            let n = get_point_node(&mut graph, l, v.pos);
            graph.add_edge(hub, n, 0);
            let r = v.size_on(l) / 2;
            if r > 0
                && let Some(pts) = track_ends_by_layer.get(&l)
            {
                let r2 = (r as u128) * (r as u128);
                let start_idx = pts.partition_point(|p| p.x < v.pos.x - r);
                for &pt in &pts[start_idx..] {
                    if pt.x > v.pos.x + r {
                        break;
                    }
                    if pt != v.pos && dist_sq(pt, v.pos) <= r2 {
                        let tn = get_point_node(&mut graph, l, pt);
                        graph.add_edge(hub, tn, 0);
                    }
                }
            }
        }
    }

    // Add pad nodes connecting all copper layers of each pad.
    for &(pin_id, pad) in &net_pads {
        let pad_node = graph.add_node(Node::Pad);
        graph.pad_nodes.insert(pin_id, pad_node);
        let r = pad.size.0.max(pad.size.1) / 2;
        let r2 = (r as u128) * (r as u128);
        for l in pad.layers.intersect(copper_layers).iter() {
            let n = get_point_node(&mut graph, l, pad.pos);
            graph.add_edge(pad_node, n, 0);
            if r > 0
                && let Some(pts) = track_ends_by_layer.get(&l)
            {
                let start_idx = pts.partition_point(|p| p.x < pad.pos.x - r);
                for &pt in &pts[start_idx..] {
                    if pt.x > pad.pos.x + r {
                        break;
                    }
                    if pt != pad.pos && dist_sq(pt, pad.pos) <= r2 {
                        let tn = get_point_node(&mut graph, l, pt);
                        graph.add_edge(pad_node, tn, 0);
                    }
                }
            }
        }
    }

    // Via barrels: each via counts from the first to the last layer this net's copper uses at it.
    let mut via_length: Nm = 0;
    let mut via_delay_fs: Fs = 0;
    // Limitation: a via that joins a track to a zone on another layer counts only the track side,
    // because zones are not considered here, so its barrel length is 0.
    for (vi, v) in net_vias.iter().enumerate() {
        let span = via_layers(&stack, v);
        let mut used: Vec<LayerId> = Vec::new();
        for l in span.iter() {
            let r = v.size_on(l) / 2;
            let track_hit = track_ends_by_layer
                .get(&l)
                .is_some_and(|pts| pts.iter().any(|&pt| dist_sq(pt, v.pos) <= (r as u128) * (r as u128)));
            let pad_hit = net_pads.iter().any(|&(_, pad)| {
                let pr = pad.size.0.max(pad.size.1) / 2;
                pad.layers.contains(l) && dist_sq(pad.pos, v.pos) <= (pr as u128) * (pr as u128)
            });
            // A same-net via at the same position that also spans this layer continues the barrel
            // (stacked microvias), so it counts as a use of the layer.
            let via_hit = net_vias.iter().enumerate().any(|(oi, o)| {
                oi != vi && o.pos == v.pos && via_layers(&stack, o).contains(l)
            });
            if track_hit || pad_hit || via_hit {
                used.push(l);
            }
        }
        let pos_of = |l: &LayerId| stack.iter().position(|x| x == l).unwrap_or(0);
        let (Some(&top), Some(&bot)) = (
            used.iter().min_by_key(|l| pos_of(l)),
            used.iter().max_by_key(|l| pos_of(l)),
        ) else {
            continue;
        };
        via_length += delay::barrel_length(&board.stack, top, bot);
        via_delay_fs += delay::barrel_delay_fs(&board.stack, top, bot);
    }

    NetMetrics {
        net,
        length_by_layer,
        total_length,
        pad_count,
        via_count,
        unrouted_count,
        via_length,
        routed_delay_fs,
        via_delay_fs,
        include_via_length: board.stack.via_length_in_totals,
        package: net_package,
        pad_package,
        graph,
    }
}

/// Incremental per-net metrics cache (ARCH_CORE_003, ARCH_CORE_009).
///
/// Recomputes only the nets touched by a [`ChangeSet`], parallel per net on the worker pool.
#[derive(Clone, Debug, Default)]
pub struct MetricsCache {
    rev: Option<u64>,
    by_net: BTreeMap<NetId, NetMetrics>,
}

impl MetricsCache {
    /// Creates an empty cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// Revision of the snapshot this cache is valid for, if built or updated.
    pub fn rev(&self) -> Option<u64> {
        self.rev
    }

    /// Returns the cached metrics for `net`, if present.
    pub fn get(&self, net: NetId) -> Option<&NetMetrics> {
        self.by_net.get(&net)
    }

    /// Returns all cached metrics keyed by `NetId`.
    pub fn nets(&self) -> &BTreeMap<NetId, NetMetrics> {
        &self.by_net
    }

    /// Builds a cache for all non-empty nets of `snapshot`, parallel per net via `ctx`.
    pub fn build(snapshot: &Snapshot, ctx: &dyn TaskCtx) -> Result<Self, Cancelled> {
        let mut cache = Self::new();
        let whole = ChangeSet::whole_board(snapshot.rev);
        cache.update(snapshot, &whole, ctx)?;
        Ok(cache)
    }

    /// Builds a cache for `snapshot` on `jobs`'s worker pool.
    pub fn build_on_pool(jobs: &Jobs, snapshot: &Snapshot) -> Self {
        jobs.install(|| Self::build(snapshot, &NoCtx).expect("NoCtx cannot be cancelled"))
    }

    /// Updates the cache for `snapshot` using `dirty`, recomputing only the touched nets in
    /// parallel via `ctx`. Returns the sorted list of recomputed `NetId`s.
    ///
    /// Falls back to a full rebuild if the cache is empty, `dirty` is whole-board, any footprint
    /// or pad was added or removed (which shifts positional [`PinId`]s), or `dirty.rev` does not
    /// immediately follow the cached revision.
    pub fn update(
        &mut self,
        snapshot: &Snapshot,
        dirty: &ChangeSet,
        ctx: &dyn TaskCtx,
    ) -> Result<Vec<NetId>, Cancelled> {
        let board = &snapshot.board;
        let num_nets = board.nets.len();

        // Drop any nets that were removed by undo/abort.
        self.by_net.retain(|id, _| (id.0 as usize) < num_nets);

        // Adding or removing a footprint or pad shifts positional PinId indices across the board
        // or within that footprint, so cached graphs on untouched nets would hold stale keys.
        let indices_shifted = dirty
            .added
            .iter()
            .chain(dirty.removed.iter())
            .any(|r| matches!(r.kind, ItemKind::Footprint | ItemKind::Pad));
        let rev_skipped = self.rev.is_some_and(|r| dirty.rev != r + 1);
        let full_rebuild =
            self.rev.is_none() || dirty.is_whole_board() || indices_shifted || rev_skipped;
        let target_nets: Vec<NetId> = if full_rebuild {
            (1..num_nets).map(|i| NetId(i as u32)).collect()
        } else {
            let mut set = BTreeSet::new();
            for name in dirty.nets.iter().chain(dirty.added_nets.iter()) {
                if let Some(id) = board.net(name)
                    && !id.is_none()
                {
                    set.insert(id);
                }
            }
            set.into_iter().collect()
        };

        if target_nets.is_empty() {
            self.rev = Some(snapshot.rev);
            return Ok(Vec::new());
        }

        // Resolve connectivity once before the parallel fan-out.
        let owned_conn;
        let conn = if let Some(c) = snapshot.resolved_connectivity() {
            c
        } else {
            let owned_idx;
            let idx = match snapshot.index() {
                Some(idx) => idx.as_ref(),
                None => {
                    owned_idx = CopperIndex::build(board);
                    &owned_idx
                }
            };
            owned_conn = ticad_conn::compute(board, idx);
            &owned_conn
        };

        let mut unrouted_by_net: Vec<usize> = vec![0; num_nets];
        for e in &conn.ratsnest {
            if let Some(slot) = unrouted_by_net.get_mut(e.net.0 as usize) {
                *slot += 1;
            }
        }

        let results = par_items(&target_nets, ctx, |_, &net, _| {
            let unrouted = unrouted_by_net.get(net.0 as usize).copied().unwrap_or(0);
            compute_net_metrics(board, net, unrouted)
        })?;

        for m in results {
            self.by_net.insert(m.net, m);
        }
        self.rev = Some(snapshot.rev);
        Ok(target_nets)
    }

    /// Updates the cache for `snapshot` on `jobs`'s worker pool.
    pub fn update_on_pool(
        &mut self,
        jobs: &Jobs,
        snapshot: &Snapshot,
        dirty: &ChangeSet,
    ) -> Vec<NetId> {
        jobs.install(|| {
            self.update(snapshot, dirty, &NoCtx)
                .expect("NoCtx cannot be cancelled")
        })
    }
}
