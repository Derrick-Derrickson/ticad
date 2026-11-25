//! T1.129: shortest-length ratsnest per net (ARCH_CONN_001) and the dynamic ratsnest of footprints
//! being moved. The full ratsnest is a minimum spanning tree over the clusters of each net; the
//! dynamic ratsnest reads only the snapshot and must agree with the full computation for pads that
//! are alone in their cluster.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{Duration, Instant};

use ticad_conn::{dynamic_ratsnest, Connectivity, UnionFind, DYNAMIC_REACH};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::{Board, NetId, Point};

/// Corpus boards (read only); each test changes its own in-memory copy.
const BOARDS: [&str; 3] = ["ecc83/ecc83-pp.kicad_pcb", "pic_programmer/pic_programmer.kicad_pcb", "cm5_minima/CM5_MINIMA_3.kicad_pcb"];

fn load(name: &str) -> Board {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    ticad_model::load(&root.join(name)).unwrap().0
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

/// A footprint whose netted pads are on pairwise different nets (so no two moving pads share a net).
fn movable_footprint(b: &Board) -> Option<usize> {
    b.footprints.iter().position(|f| {
        let mut nets: Vec<NetId> = f.pads.iter().filter(|p| !p.net.is_none()).map(|p| p.net).collect();
        let n = nets.len();
        nets.sort();
        nets.dedup();
        n >= 2 && nets.len() == n
    })
}

// Infrastructure task (no requirement): ARCH_CONN_001.
#[test]
fn ratsnest_follows_component_during_move() {
    let offsets = [Point::new(0, 0), Point::new(300_000, 0), Point::new(300_000, 200_000), Point::new(-1_200_000, 700_000), Point::new(2_500_000, -1_000_000), Point::new(6_000_000, 4_000_000)];
    let mut checked = 0;
    let mut found_board = false;
    for name in BOARDS {
        let base = load(name);
        let Some(fi) = movable_footprint(&base) else { continue };
        found_board = true;
        // The snapshot stays as it is during the move; each offset is a commit tried on its own.
        let (bidx, _) = connectivity(&base);
        for o in offsets {
            let dynamic = dynamic_ratsnest(&base, &bidx, &[fi as u32], o);
            let mut m = base.clone();
            translate_fp(&mut m, fi, o);
            let (midx, c) = connectivity(&m);
            for (pi, pad) in m.footprints[fi].pads.iter().enumerate() {
                if pad.net.is_none() {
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
                        let g = line.unwrap_or_else(|| panic!("{name}: pad {pi} has no dynamic line at offset {o:?}"));
                        assert!((g.length - w.length).abs() < 1e-6, "{name}: pad {pi} at {o:?}: dynamic {} vs full {}", g.length, w.length);
                        let other = if w.a_item == item { w.b } else { w.a };
                        assert_eq!(g.b, other, "{name}: pad {pi} at {o:?} attaches to another anchor");
                        checked += 1;
                    }
                    _ => assert!(line.is_none(), "{name}: pad {pi} at {o:?} has a dynamic line but no line within reach"),
                }
            }
        }
        // Timing: the reference board, a call per offset (best of five, to ride out a busy machine).
        for o in offsets {
            let mut best = Duration::MAX;
            for _ in 0..5 {
                let t = Instant::now();
                let _ = dynamic_ratsnest(&base, &bidx, &[fi as u32], o);
                best = best.min(t.elapsed());
            }
            assert!(best < Duration::from_millis(1), "{name}: dynamic ratsnest took {best:?} at {o:?}");
        }
    }
    assert!(found_board, "no board with a footprint of two netted pads on different nets");
    assert!(checked > 0, "no pad alone in its cluster was checked during a move");
}
