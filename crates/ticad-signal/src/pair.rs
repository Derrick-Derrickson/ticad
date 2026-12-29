//! Differential pair coupling profile (ARCH_SIG_001).
//!
//! [`pair_profile`] walks both legs of a pair from one end and splits them into runs. A run is
//! *coupled* where the two legs run beside each other (parallel, the same direction, the same
//! layer) with an edge-to-edge gap inside the pair's range, and uncoupled elsewhere. A parallel
//! run outside the range is uncoupled but still states its gap, so a check can report it.
//!
//! **The walked path.** A leg is the copper path between two of its pads (or, while it is being
//! routed, a pad and a dead end): the longest of the shortest paths for the positive leg, and for
//! the negative leg the path whose ends are nearest to the positive leg's ends. Copper off that
//! path (stubs, branches) is in no run and is reported as [`PairProfile::off_path`]. Zones are
//! not considered. Via barrels and pad packages add no length here: [`crate::NetMetrics`] has
//! them.
//!
//! **The range** is the `diff_pair_gap` of the pair on the run's layer. A rule's `min` and `max`
//! are the limits; with no `max`, the limit is twice the preferred gap (or twice the `min`, when
//! that is larger), and with no gap set anywhere the preferred gap is [`DEFAULT_GAP`].
//!
//! **Corners.** Beside a corner the outer leg has a piece with no partner. Where that piece is no
//! longer than the legs are apart (twice the centre distance for both sides of a 90 degree
//! corner) it stays in the neighbouring runs, and the boundary between them is each leg's own
//! corner. The running length difference therefore steps at each corner.
//!
//! Runs are in order from the end of the positive leg with the smaller (x, y) position, and
//! depend on the copper only, not on the order of the tracks on the board.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use ticad_core::Snapshot;
use ticad_geom::index::{track_prims, via_layers};
use ticad_geom::prim::{ArcC, Prim};
use ticad_geom::ItemRef;
use ticad_model::diffpair::DiffPair;
use ticad_model::{Board, LayerId, NetId, Nm, Point, Track, TrackGeom};
use ticad_rules::scope::Subject;
use ticad_rules::{Resolver, RuleKind};

use crate::metrics::{integer_seg_len, interior_projection, track_length};

/// Preferred edge-to-edge gap when neither a rule nor the net class sets one.
pub const DEFAULT_GAP: Nm = 250_000;
/// Parallel legs further apart than this many times the upper gap limit are not beside each
/// other at all (no gap is stated).
const REACH: Nm = 4;
/// Rounding allowance on the range limits.
const GAP_TOL: Nm = 10;
/// Pieces shorter than this are rounding, not runs.
const SNAP: Nm = 10;
/// The least overlap of two pieces that counts as running beside each other.
const MIN_OVERLAP: Nm = 1_000;
/// Segments are parallel when the tangent of the angle between them is at most 1 / this.
const PARALLEL: i128 = 1_000;
/// Arcs are parallel when their centres are no further apart than this, or than a quarter of the
/// difference of their radii (hand-rounded pair corners are rarely exactly concentric).
const CONCENTRIC: f64 = 2_000.0;

const LEGS: [usize; 2] = [0, 1];

/// One stretch of the pair. Index 0 of each array is the positive leg, 1 the negative leg.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairRun {
    pub coupled: bool,
    /// The copper layer; `None` for an uncoupled stretch that changes layer.
    pub layer: Option<LayerId>,
    /// Edge-to-edge gap where the legs run beside each other (also outside the range).
    pub gap: Option<Nm>,
    /// Copper length of each leg in the run.
    pub length: [Nm; 2],
    /// Running length difference, positive minus negative, where the run starts and ends.
    pub skew_start: Nm,
    pub skew_end: Nm,
    /// Where each leg is at the start and the end of the run.
    pub from: [Point; 2],
    pub to: [Point; 2],
}

/// The coupling of a differential pair along its route.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PairProfile {
    /// The runs from one end to the other; empty while either leg has no copper.
    pub runs: Vec<PairRun>,
    /// Length of each leg's walked path.
    pub length: [Nm; 2],
    pub coupled: [Nm; 2],
    pub uncoupled: [Nm; 2],
    /// Track length of each net that is not on the walked path.
    pub off_path: [Nm; 2],
    /// End-to-end skew of the copper paths, positive minus negative.
    pub skew: Nm,
}

/// The coupling profile of `pair`. A net of the pair that is not on the board is an empty leg.
pub fn pair_profile(snapshot: &Snapshot, pair: &DiffPair) -> PairProfile {
    let resolver = Resolver::new(&snapshot.board);
    pair_profile_with(snapshot, &resolver, pair)
}

/// [`pair_profile`] with a resolver the caller already has (a check pass over many pairs).
pub fn pair_profile_with(snapshot: &Snapshot, resolver: &Resolver, pair: &DiffPair) -> PairProfile {
    let board = &*snapshot.board;
    let nets = [&pair.positive, &pair.negative].map(|n| board.net(n).filter(|n| !n.is_none()));
    let graphs = nets.map(|n| n.map(|n| Graph::new(board, n)).unwrap_or_default());
    let legs = walk(&graphs);

    let mut profile = PairProfile::default();
    for i in LEGS {
        profile.length[i] = legs[i].length;
        let total: Nm = board.tracks.iter().filter(|t| Some(t.net) == nets[i]).map(track_length).sum();
        profile.off_path[i] = (total - legs[i].length).max(0);
    }
    if let [Some(p), Some(n)] = nets
        && legs.iter().all(|l| !l.pieces.is_empty())
    {
        let chain = chain(candidates(board, resolver, [p, n], &legs));
        profile.runs = runs(&legs, &chain);
    }
    for r in profile.runs.iter().filter(|r| r.coupled) {
        for i in LEGS {
            profile.coupled[i] += r.length[i];
        }
    }
    for i in LEGS {
        profile.uncoupled[i] = profile.length[i] - profile.coupled[i];
    }
    profile.skew = profile.length[0] - profile.length[1];
    profile
}

/// A node of a leg's copper graph. The order of the keys (never the order of the tracks) breaks
/// ties between paths.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    At(Point, LayerId),
    Pad(Point, u32, u32),
    Via(Point, LayerId, LayerId),
}

impl Key {
    fn pos(self) -> Point {
        match self {
            Key::At(p, _) | Key::Pad(p, ..) | Key::Via(p, ..) => p,
        }
    }
}

/// The copper of one edge, oriented from its first node to its second.
#[derive(Clone, Debug)]
struct Copper {
    track: usize,
    layer: LayerId,
    width: Nm,
    geom: TrackGeom,
}

impl Copper {
    fn length(&self) -> Nm {
        track_length(&Track {
            geom: self.geom.clone(),
            width: self.width,
            layer: self.layer,
            net: NetId::NONE,
            locked: false,
            uuid: String::new(),
        })
    }

    fn reversed(self) -> Copper {
        let geom = match self.geom {
            TrackGeom::Segment { a, b } => TrackGeom::Segment { a: b, b: a },
            TrackGeom::Arc { start, mid, end } => TrackGeom::Arc { start: end, mid, end: start },
        };
        Copper { geom, ..self }
    }

    /// Geometry as a sort key (arcs carry their mid point).
    fn order(&self) -> (LayerId, Point, Point, Point, Nm) {
        match self.geom {
            TrackGeom::Segment { a, b } => (self.layer, a, b, a, self.width),
            TrackGeom::Arc { start, mid, end } => (self.layer, start, end, mid, self.width),
        }
    }
}

struct Edge {
    ends: [usize; 2],
    length: Nm,
    copper: Option<Copper>,
}

#[derive(Default)]
struct Graph {
    nodes: Vec<Key>,
    edges: Vec<Edge>,
    adj: Vec<Vec<usize>>,
}

impl Graph {
    /// The tracks of `net`, split at T-junctions, joined through its vias and pads.
    fn new(board: &Board, net: NetId) -> Graph {
        let stack = board.copper_stack();
        let tracks: Vec<(usize, &Track)> = board.tracks.iter().enumerate().filter(|(_, t)| t.net == net).collect();
        let vias: Vec<_> = board.vias.iter().filter(|v| v.net == net).collect();
        let pads: Vec<_> = board
            .footprints
            .iter()
            .enumerate()
            .flat_map(|(fi, f)| f.pads.iter().enumerate().map(move |(pi, p)| (fi as u32, pi as u32, p)))
            .filter(|(_, _, p)| p.net == net && !p.kind.is_aperture_only())
            .collect();

        let mut ends: BTreeMap<LayerId, Vec<Point>> = BTreeMap::new();
        for (_, t) in &tracks {
            let (a, b) = t.endpoints();
            ends.entry(t.layer).or_default().extend([a, b]);
        }
        let mut anchors = ends.clone();
        for v in &vias {
            for l in via_layers(&stack, v).iter() {
                anchors.entry(l).or_default().push(v.pos);
            }
        }
        for (_, _, p) in &pads {
            for l in p.layers.intersect(board.copper_layers()).iter() {
                anchors.entry(l).or_default().push(p.pos);
            }
        }
        for pts in ends.values_mut().chain(anchors.values_mut()) {
            pts.sort_unstable();
            pts.dedup();
        }

        let mut edges: Vec<(Key, Key, Option<Copper>)> = Vec::new();
        for &(track, t) in &tracks {
            let copper = |geom| Copper { track, layer: t.layer, width: t.width, geom };
            let mut push = |c: Copper| {
                let (a, b) = match c.geom {
                    TrackGeom::Segment { a, b } => (a, b),
                    TrackGeom::Arc { start, end, .. } => (start, end),
                };
                let c = if a <= b { c } else { c.reversed() };
                edges.push((Key::At(a.min(b), t.layer), Key::At(a.max(b), t.layer), Some(c)));
            };
            match t.geom {
                TrackGeom::Segment { a, b } => {
                    let mut splits: Vec<(i128, Point)> = anchors[&t.layer]
                        .iter()
                        .filter_map(|&p| Some((interior_projection(a, b, p)?, p)))
                        .collect();
                    splits.sort_unstable();
                    let mut prev = a;
                    for next in splits.into_iter().map(|s| s.1).chain([b]) {
                        push(copper(TrackGeom::Segment { a: prev, b: next }));
                        prev = next;
                    }
                }
                TrackGeom::Arc { .. } => push(copper(t.geom.clone())),
            }
        }
        // Track ends within a via or pad are joined to it.
        let mut join = |hub: Key, layer: LayerId, centre: Point, r: Nm| {
            let at = Key::At(centre, layer);
            edges.push((at, hub, None));
            for &p in ends.get(&layer).into_iter().flatten() {
                if p != centre && integer_seg_len(p, centre) <= r {
                    edges.push((Key::At(p, layer), hub, None));
                }
            }
        };
        for v in &vias {
            let hub = Key::Via(v.pos, v.layers.0, v.layers.1);
            for l in via_layers(&stack, v).iter() {
                join(hub, l, v.pos, v.size_on(l) / 2);
            }
        }
        for &(fi, pi, p) in &pads {
            let hub = Key::Pad(p.pos, fi, pi);
            for l in p.layers.intersect(board.copper_layers()).iter() {
                join(hub, l, p.pos, p.size.0.max(p.size.1) / 2);
            }
        }

        edges.sort_by_key(|(a, b, c)| (*a, *b, c.as_ref().map(Copper::order)));
        let mut nodes: Vec<Key> = edges.iter().flat_map(|e| [e.0, e.1]).collect();
        nodes.sort_unstable();
        nodes.dedup();
        let index = |k: &Key| nodes.binary_search(k).unwrap_or_default();
        let edges: Vec<Edge> = edges
            .iter()
            .filter(|(a, b, _)| a != b)
            .map(|(a, b, c)| Edge { ends: [index(a), index(b)], length: c.as_ref().map_or(0, Copper::length), copper: c.clone() })
            .collect();
        let mut adj = vec![Vec::new(); nodes.len()];
        for (i, e) in edges.iter().enumerate() {
            adj[e.ends[0]].push(i);
            adj[e.ends[1]].push(i);
        }
        Graph { nodes, edges, adj }
    }

    /// Shortest distances from `start`, and the edge each node was reached by.
    fn search(&self, start: usize) -> (Vec<Nm>, Vec<Option<usize>>) {
        let mut dist = vec![Nm::MAX; self.nodes.len()];
        let mut by = vec![None; self.nodes.len()];
        let mut heap = BinaryHeap::from([Reverse((0, start))]);
        dist[start] = 0;
        while let Some(Reverse((d, u))) = heap.pop() {
            if d > dist[u] {
                continue;
            }
            for &i in &self.adj[u] {
                let e = &self.edges[i];
                let v = e.ends[0] + e.ends[1] - u;
                let next = d + e.length;
                if next < dist[v] {
                    dist[v] = next;
                    by[v] = Some(i);
                    heap.push(Reverse((next, v)));
                }
            }
        }
        (dist, by)
    }

    /// Every connected pair of path ends (pads, and dead ends of copper) with copper between
    /// them: the two nodes, how many are pads, and the distance.
    fn end_pairs(&self) -> Vec<(usize, usize, u8, Nm)> {
        let is_pad = |n: usize| matches!(self.nodes[n], Key::Pad(..));
        let ends: Vec<usize> = (0..self.nodes.len())
            .filter(|&n| is_pad(n) || matches!(self.adj[n][..], [e] if self.edges[e].copper.is_some()))
            .collect();
        let mut out = Vec::new();
        for (k, &a) in ends.iter().enumerate() {
            let (dist, _) = self.search(a);
            for &b in &ends[k + 1..] {
                if dist[b] > 0 && dist[b] < Nm::MAX {
                    out.push((a, b, u8::from(is_pad(a)) + u8::from(is_pad(b)), dist[b]));
                }
            }
        }
        out
    }

    /// The copper of the shortest path from `a` to `b`, in that order and oriented that way.
    fn path(&self, a: usize, b: usize) -> Leg {
        let (_, by) = self.search(a);
        let mut copper = Vec::new();
        let mut at = b;
        while let Some(i) = by[at] {
            let e = &self.edges[i];
            if let Some(c) = e.copper.clone() {
                copper.push(if e.ends[1] == at { c } else { c.reversed() });
            }
            at = e.ends[0] + e.ends[1] - at;
        }
        copper.reverse();
        Leg::new(copper)
    }
}

/// The paths of both legs, starting at the same end of the pair.
fn walk(graphs: &[Graph; 2]) -> [Leg; 2] {
    let [pg, ng] = graphs;
    let ps = pg.end_pairs();
    let ns = ng.end_pairs();
    let longest = |pairs: &[(usize, usize, u8, Nm)]| {
        pairs.iter().max_by_key(|&&(a, b, pads, d)| (pads, d, Reverse((a, b)))).map(|&(a, b, ..)| (a, b))
    };
    let Some((mut pa, mut pb)) = longest(&ps) else {
        return [Leg::default(), longest(&ns).map(|(a, b)| ng.path(a, b)).unwrap_or_default()];
    };
    // The pair starts at the end of the positive leg with the smaller position.
    if pg.nodes[pb].pos() < pg.nodes[pa].pos() {
        std::mem::swap(&mut pa, &mut pb);
    }
    let (start, end) = (pg.nodes[pa].pos(), pg.nodes[pb].pos());
    let apart = |a: usize, b: usize| integer_seg_len(ng.nodes[a].pos(), start) + integer_seg_len(ng.nodes[b].pos(), end);
    let n = ns
        .iter()
        .flat_map(|&(a, b, pads, d)| [(a, b, pads, d), (b, a, pads, d)])
        .min_by_key(|&(a, b, pads, d)| (apart(a, b), Reverse((pads, d)), a, b));
    [pg.path(pa, pb), n.map(|(a, b, ..)| ng.path(a, b)).unwrap_or_default()]
}

/// One straight section or arc of a leg's path, `start` along the leg.
struct Piece {
    copper: Copper,
    start: Nm,
    length: Nm,
}

#[derive(Default)]
struct Leg {
    pieces: Vec<Piece>,
    length: Nm,
}

impl Leg {
    /// Joins collinear segments, so a track drawn or split in parts is one straight section.
    fn new(copper: Vec<Copper>) -> Leg {
        let mut joined: Vec<Copper> = Vec::new();
        for c in copper {
            if let Some(last) = joined.last_mut()
                && last.layer == c.layer
                && last.width == c.width
                && let TrackGeom::Segment { a, b: mid } = last.geom
                && let TrackGeom::Segment { a: next, b } = c.geom
                && mid == next
                && interior_projection(a, b, mid).is_some()
            {
                last.geom = TrackGeom::Segment { a, b };
                continue;
            }
            joined.push(c);
        }
        let mut leg = Leg::default();
        for copper in joined {
            let length = copper.length();
            leg.pieces.push(Piece { copper, start: leg.length, length });
            leg.length += length;
        }
        leg
    }

    /// The point `s` along the leg.
    fn point(&self, s: Nm) -> Point {
        let k = self.pieces.partition_point(|p| p.start + p.length < s).min(self.pieces.len() - 1);
        let p = &self.pieces[k];
        let t = (s - p.start).clamp(0, p.length);
        match p.copper.geom.clone() {
            TrackGeom::Segment { a, b } => {
                let along = |a: Nm, b: Nm| a + div_round((b - a) as i128 * t as i128, p.length.max(1) as i128);
                Point { x: along(a.x, b.x), y: along(a.y, b.y) }
            }
            TrackGeom::Arc { start, mid, end } => match ArcC::from_3pts(start.into(), mid.into(), end.into()) {
                _ if t == 0 => start,
                _ if t == p.length => end,
                Some(arc) => {
                    let q = arc.point(t as f64 / p.length.max(1) as f64);
                    Point { x: q.x.round() as Nm, y: q.y.round() as Nm }
                }
                None => start,
            },
        }
    }

    /// The pieces with copper strictly between `a` and `b` along the leg.
    fn between(&self, a: Nm, b: Nm) -> impl Iterator<Item = &Piece> {
        self.pieces.iter().filter(move |p| p.start < b - SNAP && p.start + p.length > a + SNAP)
    }

    /// Where to divide the unpartnered stretch `a..b` between two runs: the corner in it
    /// nearest its middle, else the middle.
    fn corner(&self, a: Nm, b: Nm) -> Nm {
        let mid = a + (b - a) / 2;
        self.pieces
            .iter()
            .skip(1)
            .map(|p| p.start)
            .filter(|&s| s >= a - SNAP && s <= b + SNAP)
            .min_by_key(|&s| (s - mid).abs())
            .map_or(mid, |s| s.clamp(a, b.max(a)))
    }
}

/// `n / d` to the nearest integer, halves away from zero; `d` is positive.
fn div_round(n: i128, d: i128) -> Nm {
    ((n + n.signum() * (d / 2)) / d) as Nm
}

/// Where two pieces run beside each other: the range along each leg and the distance between
/// their centre lines.
#[derive(Clone, Copy, Debug)]
struct Beside {
    from: [Nm; 2],
    to: [Nm; 2],
    centre: Nm,
}

fn beside(p: &Piece, n: &Piece) -> Option<Beside> {
    let (from, to, centre) = match (p.copper.geom.clone(), n.copper.geom.clone()) {
        (TrackGeom::Segment { a, b }, TrackGeom::Segment { a: c, b: d }) => {
            beside_segments((a, b, p.length), (c, d, n.length))?
        }
        (TrackGeom::Arc { start, mid, end }, TrackGeom::Arc { start: s2, mid: m2, end: e2 }) => beside_arcs(
            (ArcC::from_3pts(start.into(), mid.into(), end.into())?, p.length),
            (ArcC::from_3pts(s2.into(), m2.into(), e2.into())?, n.length),
        )?,
        _ => return None,
    };
    if to[0] - from[0] < MIN_OVERLAP || to[1] - from[1] < MIN_OVERLAP {
        return None;
    }
    Some(Beside { from: [p.start + from[0], n.start + from[1]], to: [p.start + to[0], n.start + to[1]], centre })
}

pub(crate) type Overlap = ([Nm; 2], [Nm; 2], Nm);

/// Two segments (ends and length) running the same way.
pub(crate) fn beside_segments((a, b, lp): (Point, Point, Nm), (c, d, ln): (Point, Point, Nm)) -> Option<Overlap> {
    let v = |from: Point, to: Point| ((to.x - from.x) as i128, (to.y - from.y) as i128);
    let dot = |u: (i128, i128), w: (i128, i128)| u.0 * w.0 + u.1 * w.1;
    let cross = |u: (i128, i128), w: (i128, i128)| u.0 * w.1 - u.1 * w.0;
    let (p, n) = (v(a, b), v(c, d));
    if lp == 0 || ln == 0 || dot(p, n) <= 0 || cross(p, n).abs() * PARALLEL > dot(p, n) {
        return None;
    }
    let along_p = |q: Point| div_round(dot(p, v(a, q)), lp as i128);
    let along_n = |q: Point| div_round(dot(n, v(c, q)), ln as i128);
    let (t0, t1) = (along_p(c), along_p(d));
    let from = [t0.max(0), along_n(a).max(0)];
    let to = [t1.min(lp), along_n(b).min(ln)];
    // Distance of the second segment from the first line, at the middle of the overlap.
    let (s0, s1) = (cross(p, v(a, c)), cross(p, v(a, d)));
    let middle = (from[0] + to[0]) / 2;
    let s = s0 + (s1 - s0) * (middle - t0) as i128 / (t1 - t0).max(1) as i128;
    Some((from, to, div_round(s.abs(), lp as i128)))
}

/// Two arcs about (nearly) one centre turning the same way.
pub(crate) fn beside_arcs((p, lp): (ArcC, Nm), (n, ln): (ArcC, Nm)) -> Option<Overlap> {
    use std::f64::consts::{PI, TAU};
    let allowed = CONCENTRIC.max((p.r - n.r).abs() / 4.0);
    if p.c.sub(n.c).len() > allowed || p.sweep.signum() != n.sweep.signum() {
        return None;
    }
    // The start of the second arc, as an angle along the first.
    let mut shift = ((n.a0 - p.a0) * p.sweep.signum()).rem_euclid(TAU);
    if shift > PI {
        shift -= TAU;
    }
    let (lo, hi) = (shift.max(0.0), p.sweep.abs().min(shift + n.sweep.abs()));
    if hi <= lo {
        return None;
    }
    let along = |r: f64, angle: f64, length: Nm| ((r * angle).round() as Nm).clamp(0, length);
    // Distance of the second arc from the first circle, at the middle of the overlap.
    let middle = n.point(((lo + hi) / 2.0 - shift) / n.sweep.abs());
    Some((
        [along(p.r, lo, lp), along(n.r, lo - shift, ln)],
        [along(p.r, hi, lp), along(n.r, hi - shift, ln)],
        (middle.sub(p.c).len() - p.r).abs().round() as Nm,
    ))
}

/// A stretch the two legs could share: parallel, in or out of the range.
#[derive(Clone, Copy, Debug)]
struct Candidate {
    at: Beside,
    layer: LayerId,
    gap: Nm,
    in_range: bool,
}

/// The lower and upper gap limits of the pair made of the two subjects on `layer`.
fn gap_range(board: &Board, resolver: &Resolver, a: Subject, b: Subject, layer: LayerId) -> (Nm, Nm) {
    let kind = RuleKind::DiffPairGap;
    let v = resolver
        .pair_value(board, &kind, a, b, Some(layer))
        .unwrap_or_else(|| resolver.value(board, &kind, a, Some(layer)));
    let min = v.min.unwrap_or(0);
    (min, v.max.unwrap_or_else(|| 2 * v.opt.unwrap_or(DEFAULT_GAP).max(min)))
}

fn candidates(board: &Board, resolver: &Resolver, nets: [NetId; 2], legs: &[Leg; 2]) -> Vec<Candidate> {
    let mut out = Vec::new();
    let mut prims: BTreeMap<usize, Vec<Prim>> = BTreeMap::new();
    for p in &legs[0].pieces {
        for n in legs[1].pieces.iter().filter(|n| n.copper.layer == p.copper.layer) {
            let Some(at) = beside(p, n) else { continue };
            for t in [p.copper.track, n.copper.track] {
                prims.entry(t).or_insert_with(|| board.tracks.nth(t).map(track_prims).unwrap_or_default());
            }
            let subject = |k: usize, net| Subject { item: ItemRef::Track(k as u32), net, prims: &prims[&k] };
            let layer = p.copper.layer;
            let (a, b) = (subject(p.copper.track, nets[0]), subject(n.copper.track, nets[1]));
            let (min, max) = gap_range(board, resolver, a, b, layer);
            let gap = at.centre - (p.copper.width + n.copper.width) / 2;
            if gap > max.saturating_mul(REACH) {
                continue;
            }
            let in_range = gap >= min - GAP_TOL && gap <= max.saturating_add(GAP_TOL);
            out.push(Candidate { at, layer, gap, in_range });
        }
    }
    out
}

/// The candidates used as runs: a sequence that moves forward along both legs, with the most
/// coupled length, then the most parallel length, then the smallest gaps.
fn chain(mut all: Vec<Candidate>) -> Vec<Candidate> {
    all.sort_by_key(|c| (c.at.from, c.at.to, c.gap));
    let mut best: Vec<((Nm, Nm, Nm), Option<usize>)> = Vec::with_capacity(all.len());
    for (k, c) in all.iter().enumerate() {
        let shared = (c.at.to[0] - c.at.from[0]).min(c.at.to[1] - c.at.from[1]);
        let own = (if c.in_range { shared } else { 0 }, shared, -c.gap);
        let mut entry = (own, None);
        for (j, prev) in all[..k].iter().enumerate() {
            if LEGS.iter().all(|&i| c.at.from[i] >= prev.at.to[i] - SNAP) {
                let s = best[j].0;
                let score = (s.0 + own.0, s.1 + own.1, s.2 + own.2);
                if score > entry.0 {
                    entry = (score, Some(j));
                }
            }
        }
        best.push(entry);
    }
    let mut at = (0..all.len()).max_by_key(|&k| (best[k].0, Reverse(k)));
    let mut out = Vec::new();
    while let Some(k) = at {
        out.push(all[k]);
        at = best[k].1;
    }
    out.reverse();
    out
}

/// Is the unpartnered stretch `from..to` between two candidates just the two sides of a corner?
fn is_corner(legs: &[Leg; 2], prev: &Candidate, next: &Candidate, from: [Nm; 2], to: [Nm; 2]) -> bool {
    let allow = 2 * prev.at.centre.max(next.at.centre) + MIN_OVERLAP;
    prev.layer == next.layer
        && LEGS.iter().all(|&i| {
            to[i] - from[i] <= allow && legs[i].between(from[i], to[i]).all(|p| p.copper.layer == prev.layer)
        })
}

/// A run as ranges along the legs.
struct Span {
    from: [Nm; 2],
    to: [Nm; 2],
    layer: Option<LayerId>,
    gap: Option<Nm>,
    coupled: bool,
}

fn uncoupled(legs: &[Leg; 2], from: [Nm; 2], to: [Nm; 2]) -> Span {
    let mut layers = LEGS.iter().flat_map(|&i| legs[i].between(from[i], to[i]).map(|p| p.copper.layer));
    let first = layers.next();
    Span { from, to, layer: first.filter(|&f| layers.all(|l| l == f)), gap: None, coupled: false }
}

fn runs(legs: &[Leg; 2], chain: &[Candidate]) -> Vec<PairRun> {
    let mut spans: Vec<Span> = Vec::new();
    let mut cursor = [0, 0];
    let mut last: Option<&Candidate> = None;
    for c in chain {
        let start = LEGS.map(|i| c.at.from[i].max(cursor[i]));
        let end = LEGS.map(|i| c.at.to[i].max(start[i]));
        let open = LEGS.iter().any(|&i| start[i] - cursor[i] > SNAP);
        let mut begin = cursor;
        if let (Some(prev), Some(span)) = (last, spans.last_mut())
            && is_corner(legs, prev, c, cursor, start)
        {
            begin = LEGS.map(|i| legs[i].corner(cursor[i], start[i]));
            span.to = begin;
        } else if open {
            spans.push(uncoupled(legs, cursor, start));
            begin = start;
        }
        spans.push(Span { from: begin, to: end, layer: Some(c.layer), gap: Some(c.gap), coupled: c.in_range });
        cursor = end;
        last = Some(c);
    }
    let length = LEGS.map(|i| legs[i].length);
    match spans.last_mut() {
        Some(span) if LEGS.iter().all(|&i| length[i] - cursor[i] <= SNAP) => span.to = length,
        _ => spans.push(uncoupled(legs, cursor, length)),
    }
    spans
        .into_iter()
        .map(|s| PairRun {
            coupled: s.coupled,
            layer: s.layer,
            gap: s.gap,
            length: LEGS.map(|i| s.to[i] - s.from[i]),
            skew_start: s.from[0] - s.from[1],
            skew_end: s.to[0] - s.to[1],
            from: LEGS.map(|i| legs[i].point(s.from[i])),
            to: LEGS.map(|i| legs[i].point(s.to[i])),
        })
        .collect()
}
