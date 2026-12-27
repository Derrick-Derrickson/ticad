//! T1.129: shortest-length ratsnest per net (ARCH_CONN_001) and the dynamic ratsnest of footprints
//! being moved. The full ratsnest is a minimum spanning tree over the clusters of each net; the
//! dynamic ratsnest reads only the snapshot and must agree with the full computation for pads that
//! are alone in their cluster.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{Duration, Instant};

use ticad_conn::{Connectivity, DynamicRatsnest, UnionFind, DYNAMIC_REACH};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::{Board, NetId, Point};

/// Corpus boards (read only); each test changes its own in-memory copy.
const BOARDS: [&str; 3] = ["ecc83/ecc83-pp.kicad_pcb", "pic_programmer/pic_programmer.kicad_pcb", "cm5_minima/CM5_MINIMA_3.kicad_pcb"];

/// Boards whose densest footprint is timed. The largest corpus board (jetson) stands in for the
/// reference board, as in the model load test; the other two are dense boards too.
const TIMED_BOARDS: [&str; 3] = ["cm5_minima/CM5_MINIMA_3.kicad_pcb", "video/video.kicad_pcb", "jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pcb"];

fn load(name: &str) -> Board {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    ticad_model::load(root.join(name)).unwrap().0
}

fn connectivity(b: &Board) -> (CopperIndex, Connectivity) {
    let idx = CopperIndex::build(b);
    let c = ticad_conn::compute(b, &idx);
    (idx, c)
}

/// Moves footprint `fi` by `o`: its position and the absolute positions of its pads.
fn translate_fp(b: &mut Board, fi: usize, o: Point) {
    let f = &mut b.footprints[fi];
    f.pos = Point::new(f.pos.x + o.x, f.pos.y + o.y);
    for p in &mut f.pads {
        p.pos = Point::new(p.pos.x + o.x, p.pos.y + o.y);
    }
}

/// Anchor points of an item (the same rule as the ratsnest: track ends, via and pad centres).
fn anchors_of(b: &Board, it: ItemRef) -> Vec<Point> {
    match it {
        ItemRef::Track(i) => match b.tracks[i as usize].geom {
            ticad_model::board::TrackGeom::Segment { a, b } => vec![a, b],
            ticad_model::board::TrackGeom::Arc { start, end, .. } => vec![start, end],
        },
        ItemRef::Via(i) => vec![b.vias[i as usize].pos],
        ItemRef::Pad { fp, pad } => vec![b.footprints[fp as usize].pads[pad as usize].pos],
        _ => vec![],
    }
}

/// The clusters of net `net`: the anchors of its items grouped by the connectivity label.
fn clusters_of_net(b: &Board, idx: &CopperIndex, c: &Connectivity, net: NetId) -> Vec<Vec<Point>> {
    let mut by: BTreeMap<u32, Vec<Point>> = BTreeMap::new();
    for (i, it) in idx.items.iter().enumerate() {
        if it.net != net || it.hole_only {
            continue;
        }
        let pts = anchors_of(b, it.item);
        if pts.is_empty() {
            continue;
        }
        by.entry(c.cluster[i]).or_default().extend(pts);
    }
    by.into_values().collect()
}

/// The weight of a minimum spanning tree over `cl`, by trying every set of k-1 cluster pairs.
fn brute_force_mst(cl: &[Vec<Point>]) -> f64 {
    let k = cl.len();
    if k < 2 {
        return 0.0;
    }
    let mut edges: Vec<(f64, usize, usize)> = Vec::new();
    for u in 0..k {
        for v in u + 1..k {
            let mut m = f64::INFINITY;
            for p in &cl[u] {
                for q in &cl[v] {
                    m = m.min(p.dist(*q));
                }
            }
            edges.push((m, u, v));
        }
    }
    let mut best = f64::INFINITY;
    for mask in 0u64..(1u64 << edges.len()) {
        if mask.count_ones() as usize != k - 1 {
            continue;
        }
        let mut uf = UnionFind::new(k);
        let mut w = 0.0;
        let mut tree = true;
        for (t, &(d, u, v)) in edges.iter().enumerate() {
            if mask >> t & 1 == 1 {
                if !uf.union(u as u32, v as u32) {
                    tree = false;
                    break;
                }
                w += d;
            }
        }
        if tree && w < best {
            best = w;
        }
    }
    best
}

// Infrastructure task (no requirement): ARCH_CONN_001.
#[test]
fn ratsnest_is_shortest_total_length_per_net() {
    let mut checked = 0;
    let mut with_three_or_more = 0;
    for name in BOARDS {
        let base = load(name);
        // The board as loaded, and two boards as they are after a footprint move is committed.
        let fi = base.footprints.iter().position(|f| f.pads.iter().any(|p| !p.net.is_none())).expect("a footprint with a netted pad");
        let mut variants = vec![base.clone()];
        for o in [Point::new(2_000_000, 0), Point::new(-1_000_000, 3_000_000)] {
            let mut m = base.clone();
            translate_fp(&mut m, fi, o);
            variants.push(m);
        }
        for b in &variants {
            let (idx, c) = connectivity(b);
            let nets: BTreeSet<NetId> = idx.items.iter().map(|it| it.net).filter(|n| !n.is_none()).collect();
            for net in nets {
                let cl = clusters_of_net(b, &idx, &c, net);
                if cl.len() < 2 || cl.len() > 6 {
                    continue;
                }
                let lines: Vec<f64> = c.ratsnest.iter().filter(|e| e.net == net).map(|e| e.length).collect();
                assert_eq!(lines.len(), cl.len() - 1, "{name}: a net of {} clusters has a spanning tree of {} lines", cl.len(), cl.len() - 1);
                let total: f64 = lines.iter().sum();
                let best = brute_force_mst(&cl);
                assert!((total - best).abs() <= 1e-6 * (1.0 + best), "{name}: net {net:?} ratsnest length {total} is not the minimum {best}");
                checked += 1;
                if cl.len() >= 3 {
                    with_three_or_more += 1;
                }
            }
        }
    }
    assert!(checked > 0, "no net with 2 to 6 clusters on the boards tried");
    assert!(with_three_or_more > 0, "no net with 3 to 6 clusters on the boards tried");
}

/// Corpus boards with their tracks and zone fills removed in memory: most nets are unrouted, so
/// the pads are alone in their clusters and every offset contributes checks.
fn load_unrouted(name: &str) -> Board {
    let mut b = load(name);
    b.tracks = Default::default();
    for z in b.zones.iter_mut() {
        std::sync::Arc::make_mut(&mut z.fills).clear();
    }
    b
}

/// Number of netted pads of footprint `fi`.
fn netted_pads(b: &Board, fi: usize) -> usize {
    b.footprints[fi].pads.iter().filter(|p| !p.net.is_none()).count()
}

/// The footprint of `b` with the most netted pads (the first one on ties), if it has two or more.
fn movable_footprint(b: &Board) -> Option<usize> {
    let fi = densest_footprint(b)?;
    (netted_pads(b, fi) >= 2).then_some(fi)
}

/// Offsets of the moved footprint; each one is a commit tried on its own.
const OFFSETS: [Point; 6] =
    [Point::new(0, 0), Point::new(300_000, 0), Point::new(300_000, 200_000), Point::new(-1_200_000, 700_000), Point::new(2_500_000, -1_000_000), Point::new(6_000_000, 4_000_000)];

/// Pads that must be checked against a full recomputation over all boards and offsets. The
/// check is only meaningful when it covers many pads, not a handful at the larger offsets.
const MIN_CHECKED: usize = 250;

// Infrastructure task (no requirement): ARCH_CONN_001.
#[test]
fn ratsnest_follows_component_during_move() {
    let mut checked = 0;
    let mut found_board = false;
    for name in BOARDS {
        for unrouted in [false, true] {
            let base = if unrouted { load_unrouted(name) } else { load(name) };
            let what = if unrouted { format!("{name} (unrouted)") } else { name.to_string() };
            let Some(fi) = movable_footprint(&base) else { continue };
            found_board = true;
            // The snapshot stays as it is during the move: one index, one dynamic index.
            let (bidx, _) = connectivity(&base);
            let dyn_index = DynamicRatsnest::new(&base, &bidx);
            let before = checked;
            for o in OFFSETS {
                let dynamic = dyn_index.lines(&base, &[fi as u32], o);
                let mut m = base.clone();
                translate_fp(&mut m, fi, o);
                let (midx, c) = connectivity(&m);
                for (pi, pad) in m.footprints[fi].pads.iter().enumerate() {
                    // Two pads of the moved footprint on one net: a full recomputation may join
                    // the nearest anchor to the sibling pad, which is moving too. Not compared.
                    let sibling = m.footprints[fi].pads.iter().enumerate().any(|(j, q)| j != pi && q.net == pad.net);
                    if pad.net.is_none() || sibling {
                        continue;
                    }
                    let item = ItemRef::Pad { fp: fi as u32, pad: pi as u32 };
                    let Some(ii) = midx.items.iter().position(|it| !it.hole_only && it.item == item) else { continue };
                    let label = c.cluster[ii];
                    if c.cluster.iter().filter(|&&x| x == label).count() != 1 {
                        // Not alone in its cluster: copper of its own net touches it after the move.
                        continue;
                    }
                    let nearest = c.ratsnest.iter().filter(|e| e.a_item == item || e.b_item == item).min_by(|x, y| x.length.total_cmp(&y.length));
                    let line = dynamic.iter().find(|e| e.a_item == item);
                    match nearest {
                        Some(w) if w.length <= DYNAMIC_REACH as f64 => {
                            let g = line.unwrap_or_else(|| panic!("{what}: pad {pi} has no dynamic line at offset {o:?}"));
                            assert!((g.length - w.length).abs() < 1e-6, "{what}: pad {pi} at {o:?}: dynamic {} vs full {}", g.length, w.length);
                            let other = if w.a_item == item { w.b } else { w.a };
                            assert_eq!(g.b, other, "{what}: pad {pi} at {o:?} attaches to another anchor");
                            checked += 1;
                        }
                        _ => assert!(line.is_none(), "{what}: pad {pi} at {o:?} has a dynamic line but no line within reach"),
                    }
                }
            }
            eprintln!("{what}: footprint {fi}, {} pads checked", checked - before);
        }
    }
    assert!(found_board, "no board with a footprint of two netted pads on different nets");
    eprintln!("ratsnest_follows_component_during_move: {checked} pads checked");
    assert!(checked >= MIN_CHECKED, "only {checked} pads checked during a move, expected at least {MIN_CHECKED}");
}

/// The footprint of `b` with the most netted pads (the first one on ties).
fn densest_footprint(b: &Board) -> Option<usize> {
    (0..b.footprints.len()).max_by_key(|&fi| (netted_pads(b, fi), std::cmp::Reverse(fi)))
}

// Infrastructure task (no requirement): ARCH_CONN_001 and UIG-107 (1 ms per call on the largest
// reference board). The densest footprint of each board is timed, so the largest per-call work
// is measured. Release builds are held to 1 ms; debug builds to 20 ms (the same split as the
// palette budget test), because debug timings say little about the release code.
#[test]
fn dynamic_ratsnest_call_time_on_densest_footprint() {
    let budget = if cfg!(debug_assertions) { Duration::from_millis(20) } else { Duration::from_millis(1) };
    for name in TIMED_BOARDS {
        let base = load(name);
        let fi = densest_footprint(&base).expect("a footprint");
        let pads = netted_pads(&base, fi);
        let bidx = CopperIndex::build(&base);
        let dyn_index = DynamicRatsnest::new(&base, &bidx);
        let mut worst = Duration::ZERO;
        for o in OFFSETS {
            // Best of five, to ride out a busy machine.
            let mut best = Duration::MAX;
            for _ in 0..5 {
                let t = Instant::now();
                let lines = dyn_index.lines(&base, &[fi as u32], o);
                best = best.min(t.elapsed());
                std::hint::black_box(lines);
            }
            worst = worst.max(best);
        }
        eprintln!("{name}: footprint {fi} with {pads} netted pads, worst call {worst:?}");
        assert!(worst < budget, "{name}: footprint {fi} with {pads} netted pads took {worst:?} per call, budget {budget:?}");
    }
}

/// Equal-length edges are chosen by where their ends are, not by the order of the items: a board
/// whose footprints and pads are listed backwards has the same ratsnest.
#[test]
fn ratsnest_ties_do_not_depend_on_item_order() {
    for name in BOARDS {
        let mut b = load(name);
        b.tracks.retain(|_| false);
        b.vias.retain(|_| false);
        let mut reversed = b.clone();
        let footprints: Vec<_> = b.footprints.iter().cloned().collect();
        reversed.footprints.clear();
        for mut f in footprints.into_iter().rev() {
            f.pads.reverse();
            reversed.footprints.push(f);
        }
        let lines = |b: &Board| {
            let mut v: Vec<(NetId, Point, Point)> = connectivity(b).1.ratsnest.iter().map(|e| (e.net, e.a.min(e.b), e.a.max(e.b))).collect();
            v.sort();
            v
        };
        assert_eq!(lines(&b), lines(&reversed), "{name}");
    }
}

/// What a ratsnest line names at one end: the point and the item by what it is, not by its index.
fn end_of(b: &Board, at: Point, item: ItemRef) -> (Point, String) {
    let what = match item {
        ItemRef::Track(i) => {
            let t = &b.tracks[i as usize];
            let (p, q) = t.endpoints();
            format!("track {:?} {:?} {:?} {}", t.layer, p.min(q), p.max(q), t.width)
        }
        ItemRef::Via(i) => {
            let v = &b.vias[i as usize];
            format!("via {:?} {} {}", v.layers, v.size, v.drill)
        }
        ItemRef::Pad { fp, pad } => format!("pad {}.{}", b.footprints[fp as usize].reference, b.footprints[fp as usize].pads[pad as usize].number),
        other => format!("{other:?}"),
    };
    (at, what)
}

/// Who drew a line (0 for the full ratsnest, footprint index + 1 for the dynamic one), its net
/// and its two ends.
type NamedLine = (usize, NetId, (Point, String), (Point, String));

/// The lines of the full ratsnest, and of the dynamic ratsnest of every footprint moved on its
/// own, in an order and direction that do not depend on item indices.
fn named_lines(b: &Board) -> Vec<NamedLine> {
    let (idx, c) = connectivity(b);
    let name = |who: usize, e: &ticad_conn::RatsnestEdge| {
        let (p, q) = (end_of(b, e.a, e.a_item), end_of(b, e.b, e.b_item));
        if p <= q { (who, e.net, p, q) } else { (who, e.net, q, p) }
    };
    let mut out: Vec<_> = c.ratsnest.iter().map(|e| name(0, e)).collect();
    let dynamic = DynamicRatsnest::new(b, &idx);
    for fi in 0..b.footprints.len() {
        out.extend(dynamic.lines(b, &[fi as u32], Point::new(300_000, 200_000)).iter().map(|e| name(fi + 1, e)));
    }
    out.sort();
    out
}

/// The same board with its track and via stores rebuilt in reverse order.
fn reversed_copper(b: &Board) -> Board {
    let mut r = b.clone();
    let tracks: Vec<_> = b.tracks.iter().cloned().collect();
    r.tracks = Default::default();
    for t in tracks.into_iter().rev() {
        r.tracks.push(t);
    }
    let vias: Vec<_> = b.vias.iter().cloned().collect();
    r.vias = Default::default();
    for v in vias.into_iter().rev() {
        r.vias.push(v);
    }
    r
}

/// Tracks, and vias, that end at one point are told apart by their geometry: a board whose tracks
/// and vias are listed backwards names the same items in its ratsnest.
#[test]
fn ratsnest_ties_do_not_depend_on_track_or_via_order() {
    // Some copper removed, so that there are lines that end on the rest of it.
    for name in BOARDS {
        let mut b = load(name);
        let mut n = 0;
        b.tracks.retain(|_| {
            n += 1;
            n % 3 != 0
        });
        assert_eq!(named_lines(&b), named_lines(&reversed_copper(&b)), "{name}");
    }

    // Built by hand on a net of two pads P and Q: two tracks, and two vias, at a point J between
    // them.
    let mut b = load(BOARDS[0]);
    b.tracks = Default::default();
    b.vias = Default::default();
    for z in b.zones.iter_mut() {
        std::sync::Arc::make_mut(&mut z.fills).clear();
    }
    let template = load(BOARDS[0]).tracks[0].clone();
    let mut pads: BTreeMap<NetId, Vec<Point>> = BTreeMap::new();
    for p in b.footprints.iter().flat_map(|f| f.pads.iter()).filter(|p| !p.net.is_none() && p.layers.contains(template.layer)) {
        pads.entry(p.net).or_default().push(p.pos);
    }
    let (net, ends) = pads.into_iter().find(|(_, v)| v.len() == 2 && v[0].dist(v[1]) > 2_000_000.0).expect("a net of two pads");
    let (p, q) = (ends[0], ends[1]);
    let j = Point::new(p.x + (q.x - p.x) / 4, p.y + (q.y - p.y) / 4);
    let k = Point::new(p.x - (q.x - p.x) / 8, p.y - (q.y - p.y) / 8);
    let track = |from: Point, to: Point, width: i64, uuid: &str| {
        let mut t = template.clone();
        t.geom = ticad_model::board::TrackGeom::Segment { a: from, b: to };
        (t.width, t.net, t.uuid) = (width, net, uuid.to_string());
        t
    };
    let mut tracks_only = b.clone();
    tracks_only.tracks.push(track(p, j, 200_000, "a"));
    tracks_only.tracks.push(track(p, k, 200_000, "b"));
    tracks_only.tracks.push(track(k, j, 300_000, "c"));
    assert_eq!(named_lines(&tracks_only), named_lines(&reversed_copper(&tracks_only)), "two tracks at one point");

    let mut with_vias = b.clone();
    let mut via = load("pic_programmer/pic_programmer.kicad_pcb").vias.iter().next().expect("a via").clone();
    (via.pos, via.net) = (j, net);
    for (size, uuid) in [(600_000, "d"), (800_000, "e")] {
        (via.size, via.uuid) = (size, uuid.to_string());
        with_vias.vias.push(via.clone());
    }
    assert_eq!(named_lines(&with_vias), named_lines(&reversed_copper(&with_vias)), "two vias at one point");
}
