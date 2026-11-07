//! Connectivity and ratsnest: which copper items are electrically joined, and the minimum set of
//! connections still missing for each net.

use std::collections::HashMap;
use ticad_geom::{CopperIndex, ItemRef, P};
use ticad_model::{Board, NetId, Point, TrackGeom};

pub struct UnionFind {
    parent: Vec<u32>,
    rank: Vec<u8>,
}

impl UnionFind {
    pub fn new(n: usize) -> Self {
        UnionFind { parent: (0..n as u32).collect(), rank: vec![0; n] }
    }
    pub fn find(&mut self, mut x: u32) -> u32 {
        while self.parent[x as usize] != x {
            let p = self.parent[x as usize];
            self.parent[x as usize] = self.parent[p as usize];
            x = p;
        }
        x
    }
    pub fn union(&mut self, a: u32, b: u32) -> bool {
        let (a, b) = (self.find(a), self.find(b));
        if a == b {
            return false;
        }
        let (ra, rb) = (self.rank[a as usize], self.rank[b as usize]);
        if ra < rb {
            self.parent[a as usize] = b;
        } else {
            self.parent[b as usize] = a;
            if ra == rb {
                self.rank[a as usize] += 1;
            }
        }
        true
    }
}

/// A missing connection between two clusters of the same net.
#[derive(Clone, Debug, PartialEq)]
pub struct RatsnestEdge {
    pub net: NetId,
    pub a: Point,
    pub b: Point,
    pub a_item: ItemRef,
    pub b_item: ItemRef,
    pub length: f64,
}

pub struct Connectivity {
    /// cluster id (union-find root) per index item.
    pub cluster: Vec<u32>,
    pub ratsnest: Vec<RatsnestEdge>,
    /// Items (index ids) that are isolated copper not connected to any pad (dangling).
    pub dangling: Vec<u32>,
}

/// Anchor points of an item (where a ratsnest line may attach).
fn anchors(b: &Board, it: ItemRef) -> Vec<Point> {
    match it {
        ItemRef::Track(i) => {
            let t = &b.tracks[i as usize];
            match t.geom {
                TrackGeom::Segment { a, b } => vec![a, b],
                TrackGeom::Arc { start, end, .. } => vec![start, end],
            }
        }
        ItemRef::Via(i) => vec![b.vias[i as usize].pos],
        ItemRef::Pad { fp, pad } => vec![b.footprints[fp as usize].pads[pad as usize].pos],
        _ => vec![],
    }
}

pub fn compute(b: &Board, idx: &CopperIndex) -> Connectivity {
    use rayon::prelude::*;
    let prof = std::env::var_os("TICAD_PROF_CONN").is_some();
    let t0 = std::time::Instant::now();
    let n = idx.items.len();
    // Contacts between same-net items, found in parallel; joined afterwards.
    let contacts: Vec<(u32, u32)> = (0..n)
        .into_par_iter()
        .flat_map_iter(|i| {
            let it = &idx.items[i];
            let mut out = Vec::new();
            if it.net.is_none() || it.hole_only {
                return out.into_iter();
            }
            let mut cand = Vec::new();
            for l in it.layers.iter() {
                cand.clear();
                if it.fill.is_some() {
                    // Items before the fills find their own contacts with fills; a fill only
                    // needs the other fills (all of which come after the non-fill items).
                    cand.extend(idx.fills_on(l).map(|j| (j, 0)));
                } else {
                    // Other items through the grid; fills of the same net by bounding box (the
                    // fill grid holds every fill edge, far too many candidates to sort).
                    let r = it.bbox.inflate(1);
                    idx.query_nonfill(l, &r, &mut cand);
                    cand.extend(idx.fills_on(l).filter(|&j| it.has_net(idx.items[j as usize].net) && idx.items[j as usize].bbox.intersects(&r)).map(|j| (j, 0)));
                }
                cand.sort_unstable();
                cand.dedup_by_key(|e| e.0);
                for &(j, _) in &cand {
                    if j as usize <= i {
                        continue;
                    }
                    let jt = &idx.items[j as usize];
                    if jt.hole_only || !(jt.net == it.net || jt.has_net(it.net) || it.has_net(jt.net)) || !jt.bbox.intersects(&it.bbox.inflate(1)) {
                        continue;
                    }
                    if idx.gap_items(i as u32, j, l, 1.0) <= 0.5 {
                        out.push((i as u32, j));
                    }
                }
                // Fills fully containing this item (no edge in its cells).
                if it.fill.is_none() {
                    if let Some(p) = it.prims.first() {
                        for f in idx.net_fills_containing(l, it.net, p.anchor()) {
                            out.push((i as u32, f));
                        }
                    }
                }
            }
            out.into_iter()
        })
        .collect();
    if prof { eprintln!("conn contacts {:?} ({} pairs)", t0.elapsed(), contacts.len()); }
    let mut uf = UnionFind::new(n);
    for (a, c) in contacts {
        uf.union(a, c);
    }
    let cluster: Vec<u32> = (0..n as u32).map(|i| uf.find(i)).collect();

    // Group anchor points per (net, cluster).
    let mut per_net: HashMap<NetId, HashMap<u32, Vec<(Point, ItemRef)>>> = HashMap::new();
    let mut has_pad: HashMap<u32, bool> = HashMap::new();
    for (i, it) in idx.items.iter().enumerate() {
        if it.net.is_none() || it.hole_only {
            continue;
        }
        let c = cluster[i];
        if matches!(it.item, ItemRef::Pad { .. }) {
            has_pad.insert(c, true);
        }
        let entry = per_net.entry(it.net).or_default().entry(c).or_default();
        for a in anchors(b, it.item) {
            entry.push((a, it.item));
        }
    }
    if prof { eprintln!("conn grouped {:?}", t0.elapsed()); }
    let mut ratsnest = Vec::new();
    let mut per_net: Vec<(NetId, HashMap<u32, Vec<(Point, ItemRef)>>)> = per_net.into_iter().collect();
    per_net.sort_by_key(|(n, _)| *n);
    for (net, clusters) in per_net {
        // Every cluster with an anchor participates (KiCad also links stray track/via clusters).
        // Clusters in id order, so equal-length choices come out the same every time.
        let mut cl: Vec<(u32, &Vec<(Point, ItemRef)>)> = clusters.iter().filter(|(_, v)| !v.is_empty()).map(|(c, v)| (*c, v)).collect();
        cl.sort_by_key(|(c, _)| *c);
        let cl: Vec<&Vec<(Point, ItemRef)>> = cl.into_iter().map(|(_, v)| v).collect();
        if cl.len() < 2 {
            continue;
        }
        // Prim's MST over clusters with nearest-anchor distances.
        let k = cl.len();
        let closest = |x: &Vec<(Point, ItemRef)>, y: &Vec<(Point, ItemRef)>| {
            let mut best = (f64::INFINITY, x[0], y[0]);
            for &p in x {
                for &q in y {
                    let d = p.0.dist(q.0);
                    if d < best.0 {
                        best = (d, p, q);
                    }
                }
            }
            best
        };
        let mut in_tree = vec![false; k];
        let mut best: Vec<(f64, usize)> = vec![(f64::INFINITY, 0); k];
        in_tree[0] = true;
        for j in 1..k {
            best[j] = (closest(cl[0], cl[j]).0, 0);
        }
        for _ in 1..k {
            let (j, _) = (0..k).filter(|&j| !in_tree[j]).map(|j| (j, best[j].0)).fold((usize::MAX, f64::INFINITY), |a, b| if b.1 < a.1 { b } else { a });
            if j == usize::MAX {
                break;
            }
            in_tree[j] = true;
            let (d, p, q) = closest(cl[best[j].1], cl[j]);
            ratsnest.push(RatsnestEdge { net, a: p.0, b: q.0, a_item: p.1, b_item: q.1, length: d });
            for m in 0..k {
                if !in_tree[m] {
                    let dm = closest(cl[j], cl[m]).0;
                    if dm < best[m].0 {
                        best[m] = (dm, j);
                    }
                }
            }
        }
    }
    if prof { eprintln!("conn mst {:?}", t0.elapsed()); }
    ratsnest.sort_by(|a, b| a.net.cmp(&b.net).then(a.length.total_cmp(&b.length)));
    let dangling = (0..n as u32)
        .filter(|&i| {
            let it = &idx.items[i as usize];
            !it.hole_only && matches!(it.item, ItemRef::Track(_) | ItemRef::Via(_)) && !has_pad.get(&cluster[i as usize]).copied().unwrap_or(false)
        })
        .collect();
    Connectivity { cluster, ratsnest, dangling }
}

/// Convenience: ratsnest for a board.
pub fn ratsnest(b: &Board) -> Vec<RatsnestEdge> {
    let idx = CopperIndex::build(b);
    compute(b, &idx).ratsnest
}

pub fn p(pt: Point) -> P {
    P::from(pt)
}
