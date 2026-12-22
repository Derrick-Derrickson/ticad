//! Unroute operations by segment, connection, net, component, room, or board (REQ_RTE_090, ARCH_ROUTE_006).

use std::collections::{HashMap, HashSet, VecDeque};

use ticad_core::{Op, Snapshot};
use ticad_geom::index::{pad_prims, via_layers};
use ticad_geom::prim::gap;
use ticad_geom::Prim;
use ticad_model::area::{within, RuleArea};
use ticad_model::board::{Board, Pad, Track, TrackGeom, Via};
use ticad_model::{LayerId, LayerSet, NetId, Point};

/// Target scope for [`unroute`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UnrouteScope {
    /// Remove specific tracks and/or vias by UUID.
    Segments(Vec<String>),
    /// Remove the connection(s) containing the given track/via UUIDs, stopping at pads or junctions.
    Connection(Vec<String>),
    /// Remove all unlocked tracks and vias of a net.
    Net(NetId),
    /// Remove routing attached to a component's pads up to the first junction.
    Component(String),
    /// Remove all unlocked tracks and vias wholly inside a room (by UUID or name).
    Room(String),
    /// Remove all unlocked tracks and vias on the board (leaving zones untouched).
    Board,
}

/// Compute the operations to unroute `scope` on `snapshot`, skipping locked items.
pub fn unroute(snapshot: &Snapshot, scope: &UnrouteScope) -> Vec<Op> {
    let b = &snapshot.board;
    match scope {
        UnrouteScope::Segments(uuids) => unroute_segments(b, uuids),
        UnrouteScope::Connection(uuids) => unroute_connections(b, uuids),
        UnrouteScope::Net(net) => unroute_net(b, *net),
        UnrouteScope::Component(refdes) => unroute_component(b, refdes),
        UnrouteScope::Room(room_key) => unroute_room(b, room_key),
        UnrouteScope::Board => unroute_board(b),
    }
}

fn collect_ops(b: &Board, rem_tracks: &[bool], rem_vias: &[bool]) -> Vec<Op> {
    let mut ops = Vec::new();
    for (i, t) in b.tracks.iter().enumerate() {
        if rem_tracks[i] && !t.locked {
            ops.push(Op::RemoveTrack {
                uuid: t.uuid.clone(),
            });
        }
    }
    for (i, v) in b.vias.iter().enumerate() {
        if rem_vias[i] && !v.locked {
            ops.push(Op::RemoveVia {
                uuid: v.uuid.clone(),
            });
        }
    }
    ops
}

fn unroute_segments(b: &Board, uuids: &[String]) -> Vec<Op> {
    let wanted: HashSet<&str> = uuids.iter().map(String::as_str).collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    let rem_tracks: Vec<bool> = b
        .tracks
        .iter()
        .map(|t| !t.locked && wanted.contains(t.uuid.as_str()))
        .collect();
    let rem_vias: Vec<bool> = b
        .vias
        .iter()
        .map(|v| !v.locked && wanted.contains(v.uuid.as_str()))
        .collect();
    collect_ops(b, &rem_tracks, &rem_vias)
}

fn unroute_net(b: &Board, net: NetId) -> Vec<Op> {
    let rem_tracks: Vec<bool> = b
        .tracks
        .iter()
        .map(|t| !t.locked && t.net == net)
        .collect();
    let rem_vias: Vec<bool> = b
        .vias
        .iter()
        .map(|v| !v.locked && v.net == net)
        .collect();
    collect_ops(b, &rem_tracks, &rem_vias)
}

fn unroute_board(b: &Board) -> Vec<Op> {
    let rem_tracks: Vec<bool> = b.tracks.iter().map(|t| !t.locked).collect();
    let rem_vias: Vec<bool> = b.vias.iter().map(|v| !v.locked).collect();
    collect_ops(b, &rem_tracks, &rem_vias)
}

fn track_inside_room(outline: &[Vec<Point>], t: &Track) -> bool {
    match t.geom {
        TrackGeom::Segment { a, b } => within(outline, &[a, b]),
        TrackGeom::Arc { start, mid, end } => {
            within(outline, &[start, mid]) && within(outline, &[mid, end])
        }
    }
}

fn via_inside_room(outline: &[Vec<Point>], v: &Via) -> bool {
    if v.size <= 0 {
        return within(outline, &[v.pos]);
    }
    let r = v.size / 2;
    let d = (r * 7071) / 10_000;
    let ring = [
        v.pos + Point::new(r, 0),
        v.pos + Point::new(d, d),
        v.pos + Point::new(0, r),
        v.pos + Point::new(-d, d),
        v.pos + Point::new(-r, 0),
        v.pos + Point::new(-d, -d),
        v.pos + Point::new(0, -r),
        v.pos + Point::new(d, -d),
    ];
    within(outline, &ring)
}

fn find_room_area(b: &Board, key: &str) -> Option<RuleArea> {
    let key = key.trim();
    if key.is_empty() {
        return None;
    }
    let areas = b.areas();
    if let Some(a) = areas.iter().find(|a| a.uuid == key && a.room.is_some()) {
        return Some(a.clone());
    }
    let mut named: Vec<RuleArea> = areas
        .into_iter()
        .filter(|a| a.room.is_some() && a.name == key)
        .collect();
    if named.len() == 1 {
        Some(named.remove(0))
    } else {
        None
    }
}

fn unroute_room(b: &Board, room_key: &str) -> Vec<Op> {
    let Some(room) = find_room_area(b, room_key) else {
        return Vec::new();
    };
    let rem_tracks: Vec<bool> = b
        .tracks
        .iter()
        .map(|t| !t.locked && track_inside_room(&room.outline, t))
        .collect();
    let rem_vias: Vec<bool> = b
        .vias
        .iter()
        .map(|v| !v.locked && via_inside_room(&room.outline, v))
        .collect();
    collect_ops(b, &rem_tracks, &rem_vias)
}

struct PadInfo {
    layers: LayerSet,
    prims: Vec<Prim>,
}

struct ViaInfo {
    idx: usize,
    pos: Point,
    radius: f64,
    span: LayerSet,
}

struct NetGraph<'a> {
    board: &'a Board,
    tracks: Vec<usize>,
    vias: Vec<ViaInfo>,
    pads: Vec<PadInfo>,
    endpoints: HashMap<(LayerId, Point), Vec<usize>>,
}

impl<'a> NetGraph<'a> {
    fn build(board: &'a Board, stack: &[LayerId], net: NetId) -> Self {
        let mut tracks = Vec::new();
        let mut endpoints: HashMap<(LayerId, Point), Vec<usize>> = HashMap::new();
        for (ti, t) in board.tracks.iter().enumerate() {
            if t.net != net {
                continue;
            }
            tracks.push(ti);
            let (a, b) = t.endpoints();
            endpoints.entry((t.layer, a)).or_default().push(ti);
            if b != a {
                endpoints.entry((t.layer, b)).or_default().push(ti);
            }
        }

        let mut vias = Vec::new();
        for (vi, v) in board.vias.iter().enumerate() {
            if v.net != net {
                continue;
            }
            vias.push(ViaInfo {
                idx: vi,
                pos: v.pos,
                radius: (v.size.max(0) as f64) * 0.5,
                span: via_layers(stack, v),
            });
        }

        let mut pads = Vec::new();
        for f in &board.footprints {
            for p in &f.pads {
                if p.net != net {
                    continue;
                }
                pads.push(PadInfo {
                    layers: p.layers,
                    prims: pad_prims(p),
                });
            }
        }

        Self {
            board,
            tracks,
            vias,
            pads,
            endpoints,
        }
    }

    fn point_hits_pad(&self, pt: Point, layer: LayerId) -> bool {
        let probe = Prim::cap(pt, pt, 0);
        self.pads.iter().any(|p| {
            p.layers.contains(layer) && p.prims.iter().any(|pr| gap(&probe, pr) <= 0.0)
        })
    }

    fn via_hits_pad(&self, v: &ViaInfo) -> bool {
        let probe = Prim::cap(v.pos, v.pos, 0);
        self.pads.iter().any(|p| {
            !p.layers.intersect(v.span).is_empty()
                && p.prims.iter().any(|pr| gap(&probe, pr) <= 0.0)
        })
    }

    fn via_at(&self, pt: Point, layer: LayerId) -> Option<&ViaInfo> {
        self.vias
            .iter()
            .find(|v| v.span.contains(layer) && (v.pos == pt || v.pos.dist(pt) <= v.radius))
    }

    fn tracks_attached_to_via(&self, v: &ViaInfo) -> Vec<usize> {
        let mut out = Vec::new();
        for &ti in &self.tracks {
            let t = &self.board.tracks[ti];
            if !v.span.contains(t.layer) {
                continue;
            }
            let (a, b) = t.endpoints();
            if a == v.pos
                || b == v.pos
                || a.dist(v.pos) <= v.radius
                || b.dist(v.pos) <= v.radius
            {
                out.push(ti);
            }
        }
        out
    }

    fn walk(
        &self,
        seed_tracks: &[usize],
        seed_vias: &[usize],
        rem_tracks: &mut [bool],
        rem_vias: &mut [bool],
    ) {
        #[derive(Clone, Copy)]
        enum Node {
            Track(usize),
            Via(usize),
        }

        let mut queue = VecDeque::new();
        for &ti in seed_tracks {
            if !self.board.tracks[ti].locked && !rem_tracks[ti] {
                rem_tracks[ti] = true;
                queue.push_back(Node::Track(ti));
            }
        }
        for &vi in seed_vias {
            if !self.board.vias[vi].locked && !rem_vias[vi] {
                rem_vias[vi] = true;
                queue.push_back(Node::Via(vi));
            }
        }

        while let Some(node) = queue.pop_front() {
            match node {
                Node::Track(ti) => {
                    let t = &self.board.tracks[ti];
                    let (a, b) = t.endpoints();
                    let pts = if a == b { vec![a] } else { vec![a, b] };
                    for pt in pts {
                        if self.point_hits_pad(pt, t.layer) {
                            continue;
                        }
                        if let Some(v) = self.via_at(pt, t.layer) {
                            if self.via_hits_pad(v) {
                                continue;
                            }
                            let attached = self.tracks_attached_to_via(v);
                            if attached.len() <= 2
                                && !self.board.vias[v.idx].locked
                                && !rem_vias[v.idx]
                            {
                                rem_vias[v.idx] = true;
                                queue.push_back(Node::Via(v.idx));
                            }
                            continue;
                        }
                        if let Some(at_pt) = self.endpoints.get(&(t.layer, pt))
                            && at_pt.len() == 2
                        {
                            for &other in at_pt {
                                if other != ti
                                    && !self.board.tracks[other].locked
                                    && !rem_tracks[other]
                                {
                                    rem_tracks[other] = true;
                                    queue.push_back(Node::Track(other));
                                }
                            }
                        }
                    }
                }
                Node::Via(vi) => {
                    let Some(v) = self.vias.iter().find(|info| info.idx == vi) else {
                        continue;
                    };
                    if self.via_hits_pad(v) {
                        continue;
                    }
                    let attached = self.tracks_attached_to_via(v);
                    if attached.len() <= 2 {
                        for other in attached {
                            if !self.board.tracks[other].locked && !rem_tracks[other] {
                                rem_tracks[other] = true;
                                queue.push_back(Node::Track(other));
                            }
                        }
                    }
                }
            }
        }
    }
}

fn unroute_connections(b: &Board, uuids: &[String]) -> Vec<Op> {
    if uuids.is_empty() {
        return Vec::new();
    }
    let stack = b.copper_stack();
    let mut by_net: HashMap<NetId, (Vec<usize>, Vec<usize>)> = HashMap::new();
    for u in uuids {
        if let Some(ti) = b.tracks.by_uuid(u) {
            by_net.entry(b.tracks[ti].net).or_default().0.push(ti.index());
        } else if let Some(vi) = b.vias.by_uuid(u) {
            by_net.entry(b.vias[vi].net).or_default().1.push(vi.index());
        }
    }

    let mut rem_tracks = vec![false; b.tracks.len()];
    let mut rem_vias = vec![false; b.vias.len()];
    let mut nets: Vec<NetId> = by_net.keys().copied().collect();
    nets.sort();
    for net in nets {
        let (seed_tracks, seed_vias) = &by_net[&net];
        let graph = NetGraph::build(b, &stack, net);
        graph.walk(seed_tracks, seed_vias, &mut rem_tracks, &mut rem_vias);
    }
    collect_ops(b, &rem_tracks, &rem_vias)
}

fn pad_touches_point(p: &Pad, pt: Point, layer: LayerId) -> bool {
    if !p.layers.contains(layer) {
        return false;
    }
    let probe = Prim::cap(pt, pt, 0);
    pad_prims(p).iter().any(|pr| gap(&probe, pr) <= 0.0)
}

fn unroute_component(b: &Board, refdes: &str) -> Vec<Op> {
    let Some(fp) = b.footprints.iter().find(|f| f.reference == refdes) else {
        return Vec::new();
    };
    let stack = b.copper_stack();
    let mut by_net: HashMap<NetId, Vec<usize>> = HashMap::new();
    for (ti, t) in b.tracks.iter().enumerate() {
        let (a, end) = t.endpoints();
        let touches = fp.pads.iter().any(|p| {
            p.net == t.net
                && (pad_touches_point(p, a, t.layer) || pad_touches_point(p, end, t.layer))
        });
        if touches {
            by_net.entry(t.net).or_default().push(ti);
        }
    }

    let mut rem_tracks = vec![false; b.tracks.len()];
    let mut rem_vias = vec![false; b.vias.len()];
    let mut nets: Vec<NetId> = by_net.keys().copied().collect();
    nets.sort();
    for net in nets {
        let seed_tracks = &by_net[&net];
        let graph = NetGraph::build(b, &stack, net);
        graph.walk(seed_tracks, &[], &mut rem_tracks, &mut rem_vias);
    }
    collect_ops(b, &rem_tracks, &rem_vias)
}
