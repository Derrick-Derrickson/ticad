//! Unroute operations by segment, connection, net, component, room, or board (REQ_RTE_090, ARCH_ROUTE_006).

use std::collections::{HashMap, HashSet, VecDeque};

use ticad_core::mech_owner::is_owned;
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

/// Result of [`unroute_with_report`], including any locked or mechanically owned items in scope
/// that were skipped.
#[derive(Clone, Debug, PartialEq)]
pub struct UnrouteReport {
    /// Operations to remove unlocked routing items in scope.
    pub ops: Vec<Op>,
    /// UUIDs of locked tracks or vias in scope that were skipped.
    pub skipped_locked: Vec<String>,
    /// UUIDs of mechanically owned, unlocked tracks or vias in scope that were skipped.
    pub skipped_owned: Vec<String>,
}

/// Compute the operations to unroute `scope` on `snapshot`, skipping locked and mechanically
/// owned items.
pub fn unroute(snapshot: &Snapshot, scope: &UnrouteScope) -> Vec<Op> {
    unroute_with_report(snapshot, scope).ops
}

/// Compute the operations to unroute `scope` on `snapshot`, including locked and mechanically
/// owned items so callers that delegate enforcement to `Session::commit` preserve refusal
/// semantics.
pub fn unroute_including_locked(snapshot: &Snapshot, scope: &UnrouteScope) -> Vec<Op> {
    unroute_inner(snapshot, scope, true).ops
}

/// Compute the operations to unroute `scope` on `snapshot`, skipping locked and mechanically
/// owned items and reporting their UUIDs.
pub fn unroute_with_report(snapshot: &Snapshot, scope: &UnrouteScope) -> UnrouteReport {
    unroute_inner(snapshot, scope, false)
}

fn unroute_inner(
    snapshot: &Snapshot,
    scope: &UnrouteScope,
    include_locked: bool,
) -> UnrouteReport {
    let b = &snapshot.board;
    let mut report = match scope {
        UnrouteScope::Segments(uuids) => unroute_segments(b, uuids, include_locked),
        UnrouteScope::Connection(uuids) => unroute_connections(b, uuids, include_locked),
        UnrouteScope::Net(net) => unroute_net(b, *net, include_locked),
        UnrouteScope::Component(refdes) => unroute_component(b, refdes, include_locked),
        UnrouteScope::Room(room_key) => unroute_room(b, room_key, include_locked),
        UnrouteScope::Board => unroute_board(b, include_locked),
    };
    // The scope walks skip both kinds into one list; an item that is locked is reported as locked.
    let locked = |u: &str| {
        b.tracks.by_uuid(u).is_some_and(|i| b.tracks[i].locked) || b.vias.by_uuid(u).is_some_and(|i| b.vias[i].locked)
    };
    (report.skipped_locked, report.skipped_owned) =
        std::mem::take(&mut report.skipped_locked).into_iter().partition(|u| locked(u));
    report
}

fn collect_ops(
    b: &Board,
    rem_tracks: &[bool],
    rem_vias: &[bool],
    include_locked: bool,
) -> UnrouteReport {
    let mut ops = Vec::new();
    let mut skipped_locked = Vec::new();
    for (i, t) in b.tracks.iter().enumerate() {
        if rem_tracks[i] {
            if include_locked || !(t.locked || is_owned(b, &t.uuid)) {
                ops.push(Op::RemoveTrack {
                    uuid: t.uuid.clone(),
                });
            } else {
                skipped_locked.push(t.uuid.clone());
            }
        }
    }
    for (i, v) in b.vias.iter().enumerate() {
        if rem_vias[i] {
            if include_locked || !(v.locked || is_owned(b, &v.uuid)) {
                ops.push(Op::RemoveVia {
                    uuid: v.uuid.clone(),
                });
            } else {
                skipped_locked.push(v.uuid.clone());
            }
        }
    }
    UnrouteReport {
        ops,
        skipped_locked,
        skipped_owned: Vec::new(),
    }
}

fn unroute_segments(b: &Board, uuids: &[String], include_locked: bool) -> UnrouteReport {
    let wanted: HashSet<&str> = uuids.iter().map(String::as_str).collect();
    if wanted.is_empty() {
        return UnrouteReport {
            ops: Vec::new(),
            skipped_locked: Vec::new(),
            skipped_owned: Vec::new(),
        };
    }
    let rem_tracks: Vec<bool> = b
        .tracks
        .iter()
        .map(|t| wanted.contains(t.uuid.as_str()))
        .collect();
    let rem_vias: Vec<bool> = b
        .vias
        .iter()
        .map(|v| wanted.contains(v.uuid.as_str()))
        .collect();
    collect_ops(b, &rem_tracks, &rem_vias, include_locked)
}

fn unroute_net(b: &Board, net: NetId, include_locked: bool) -> UnrouteReport {
    let rem_tracks: Vec<bool> = b.tracks.iter().map(|t| t.net == net).collect();
    let rem_vias: Vec<bool> = b.vias.iter().map(|v| v.net == net).collect();
    collect_ops(b, &rem_tracks, &rem_vias, include_locked)
}

fn unroute_board(b: &Board, include_locked: bool) -> UnrouteReport {
    let rem_tracks = vec![true; b.tracks.len()];
    let rem_vias = vec![true; b.vias.len()];
    collect_ops(b, &rem_tracks, &rem_vias, include_locked)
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

fn unroute_room(b: &Board, room_key: &str, include_locked: bool) -> UnrouteReport {
    let Some(room) = find_room_area(b, room_key) else {
        return UnrouteReport {
            ops: Vec::new(),
            skipped_locked: Vec::new(),
            skipped_owned: Vec::new(),
        };
    };
    let rem_tracks: Vec<bool> = b
        .tracks
        .iter()
        .map(|t| track_inside_room(&room.outline, t))
        .collect();
    let rem_vias: Vec<bool> = b
        .vias
        .iter()
        .map(|v| via_inside_room(&room.outline, v))
        .collect();
    collect_ops(b, &rem_tracks, &rem_vias, include_locked)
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

struct WalkState<'a> {
    rem_tracks: &'a mut [bool],
    rem_vias: &'a mut [bool],
    include_locked: bool,
    skipped_locked: Vec<String>,
    skipped_seen: HashSet<String>,
}

impl<'a> WalkState<'a> {
    fn new(rem_tracks: &'a mut [bool], rem_vias: &'a mut [bool], include_locked: bool) -> Self {
        Self {
            rem_tracks,
            rem_vias,
            include_locked,
            skipped_locked: Vec::new(),
            skipped_seen: HashSet::new(),
        }
    }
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

    fn walk(&self, seed_tracks: &[usize], seed_vias: &[usize], state: &mut WalkState<'_>) {
        #[derive(Clone, Copy)]
        enum Node {
            Track(usize),
            Via(usize),
        }

        let try_visit = |node: Node, state: &mut WalkState<'_>, queue: &mut VecDeque<Node>| {
            match node {
                Node::Track(ti) => {
                    let t = &self.board.tracks[ti];
                    if !state.include_locked && (t.locked || is_owned(self.board, &t.uuid)) {
                        if state.skipped_seen.insert(t.uuid.clone()) {
                            state.skipped_locked.push(t.uuid.clone());
                        }
                        return;
                    }
                    if !state.rem_tracks[ti] {
                        state.rem_tracks[ti] = true;
                        queue.push_back(Node::Track(ti));
                    }
                }
                Node::Via(vi) => {
                    let v = &self.board.vias[vi];
                    if !state.include_locked && (v.locked || is_owned(self.board, &v.uuid)) {
                        if state.skipped_seen.insert(v.uuid.clone()) {
                            state.skipped_locked.push(v.uuid.clone());
                        }
                        return;
                    }
                    if !state.rem_vias[vi] {
                        state.rem_vias[vi] = true;
                        queue.push_back(Node::Via(vi));
                    }
                }
            }
        };

        let mut queue = VecDeque::new();
        for &ti in seed_tracks {
            try_visit(Node::Track(ti), state, &mut queue);
        }
        for &vi in seed_vias {
            try_visit(Node::Via(vi), state, &mut queue);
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
                            if attached.len() <= 2 {
                                try_visit(Node::Via(v.idx), state, &mut queue);
                            }
                            continue;
                        }
                        if let Some(at_pt) = self.endpoints.get(&(t.layer, pt))
                            && at_pt.len() == 2
                        {
                            for &other in at_pt {
                                if other != ti {
                                    try_visit(Node::Track(other), state, &mut queue);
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
                            try_visit(Node::Track(other), state, &mut queue);
                        }
                    }
                }
            }
        }
    }
}

fn unroute_connections(b: &Board, uuids: &[String], include_locked: bool) -> UnrouteReport {
    if uuids.is_empty() {
        return UnrouteReport {
            ops: Vec::new(),
            skipped_locked: Vec::new(),
            skipped_owned: Vec::new(),
        };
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
    let mut state = WalkState::new(&mut rem_tracks, &mut rem_vias, include_locked);
    let mut nets: Vec<NetId> = by_net.keys().copied().collect();
    nets.sort();
    for net in nets {
        let (seed_tracks, seed_vias) = &by_net[&net];
        let graph = NetGraph::build(b, &stack, net);
        graph.walk(seed_tracks, seed_vias, &mut state);
    }
    let skipped_locked = state.skipped_locked;
    let mut report = collect_ops(b, &rem_tracks, &rem_vias, include_locked);
    report.skipped_locked = skipped_locked;
    report
}

fn pad_touches_point(p: &Pad, pt: Point, layer: LayerId) -> bool {
    if !p.layers.contains(layer) {
        return false;
    }
    let probe = Prim::cap(pt, pt, 0);
    pad_prims(p).iter().any(|pr| gap(&probe, pr) <= 0.0)
}

fn unroute_component(b: &Board, refdes: &str, include_locked: bool) -> UnrouteReport {
    let Some(fp) = b.footprints.iter().find(|f| f.reference == refdes) else {
        return UnrouteReport {
            ops: Vec::new(),
            skipped_locked: Vec::new(),
            skipped_owned: Vec::new(),
        };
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
    let mut state = WalkState::new(&mut rem_tracks, &mut rem_vias, include_locked);
    let mut nets: Vec<NetId> = by_net.keys().copied().collect();
    nets.sort();
    for net in nets {
        let seed_tracks = &by_net[&net];
        let graph = NetGraph::build(b, &stack, net);
        graph.walk(seed_tracks, &[], &mut state);
    }
    let skipped_locked = state.skipped_locked;
    let mut report = collect_ops(b, &rem_tracks, &rem_vias, include_locked);
    report.skipped_locked = skipped_locked;
    report
}
