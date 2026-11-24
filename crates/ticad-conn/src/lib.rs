//! Connectivity and ratsnest: which copper items are electrically joined, and the minimum set of
//! connections still missing for each net.
//!
//! The unit of work is a net (ARCH_CORE_009, ARCH_CONN_001). A net with at least
//! [`SPLIT_MIN_ITEMS`] items is first split into one contact task per layer, so that a large
//! ground or power net does not run as one long task. The contacts of the net's layer tasks are
//! joined per net, in a fixed order (member, then layer). Only the contacts that cross nets (net
//! ties) are joined afterwards, in net order, over the cluster roots they touch.
//!
//! Serial work in [`compute_with_split`] is limited to linear passes over the item list that
//! group the items by net and assemble the output vectors; every per-net step runs on the
//! parallel helpers.

use std::collections::{BTreeMap, HashMap};
use ticad_geom::par::{par_items, NoCtx};
use ticad_geom::{CopperIndex, ItemRef, P};
use ticad_model::{Board, LayerId, LayerSet, NetId, Point, TrackGeom};

/// Nets with at least this many items run one contact task per layer instead of one per net.
pub const SPLIT_MIN_ITEMS: usize = 2048;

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
    /// Cluster label per index item. A label identifies a cluster only within this value: two
    /// items share a label exactly when they are connected. The label values themselves are
    /// not stable across versions and must not be relied on.
    pub cluster: Vec<u32>,
    pub ratsnest: Vec<RatsnestEdge>,
    /// Items (index ids) that are isolated copper not connected to any pad (dangling), ascending.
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

/// Contacts of item `i` on the layers in `filter`: `(i, j)` for each later item `j` it touches,
/// and `(i, f)` for each fill of its own net that contains its anchor. Reads the index only.
fn contacts_of(idx: &CopperIndex, i: usize, filter: LayerSet) -> Vec<(u32, u32)> {
    let it = &idx.items[i];
    let mut out = Vec::new();
    if it.net.is_none() || it.hole_only {
        return out;
    }
    let mut cand = Vec::new();
    for l in it.layers.intersect(filter).iter() {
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
    out
}

/// A contact task: the members of one net that have a layer in `filter` (`lis`, indices into the
/// net's member list, ascending). Its layer is `filter` when the net is split.
struct Unit {
    net: usize,
    filter: LayerSet,
    lis: Vec<u32>,
}

/// The contacts of one unit as `(member index, contact item)` pairs, in member order.
fn unit_contacts(idx: &CopperIndex, members: &[u32], u: &Unit) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    for &li in &u.lis {
        for (_, c) in contacts_of(idx, members[li as usize] as usize, u.filter) {
            out.push((li, c));
        }
    }
    out
}

/// One net's join: its members' union-find over the same-net contacts, the cluster root of each
/// member, whether each member's cluster holds a pad, and the contacts that reach another net.
struct NetJoin {
    /// Cluster root (a global item index) of each member.
    roots: Vec<u32>,
    /// Whether the member's cluster (before net ties) holds a pad.
    padded: Vec<bool>,
    /// Contacts `(member item, other-net item)`, in member order.
    cross: Vec<(u32, u32)>,
}

/// One net's join. `parts` are the contacts of the net's units in unit order (layers ascending);
/// a stable sort by member index gives each member its contacts in layer order, which is the
/// union order of a single-task net.
fn net_join(idx: &CopperIndex, net: NetId, members: &[u32], parts: &[Vec<(u32, u32)>]) -> NetJoin {
    let mut entries: Vec<(u32, u32)> = parts.iter().flatten().copied().collect();
    entries.sort_by_key(|e| e.0);
    let mut uf = UnionFind::new(members.len());
    let mut cross = Vec::new();
    for (li, c) in entries {
        if idx.items[c as usize].net == net {
            let lc = members.binary_search(&c).expect("a same-net contact is a member of the net");
            uf.union(li, lc as u32);
        } else {
            cross.push((members[li as usize], c));
        }
    }
    let root_l: Vec<u32> = (0..members.len() as u32).map(|l| uf.find(l)).collect();
    let mut has_pad = vec![false; members.len()];
    for (l, &i) in members.iter().enumerate() {
        let it = &idx.items[i as usize];
        if !it.hole_only && matches!(it.item, ItemRef::Pad { .. }) {
            has_pad[root_l[l] as usize] = true;
        }
    }
    NetJoin {
        roots: root_l.iter().map(|&r| members[r as usize]).collect(),
        padded: root_l.iter().map(|&r| has_pad[r as usize]).collect(),
        cross,
    }
}

/// Minimum spanning tree over the clusters of one net (Prim, nearest anchors), in cluster order.
fn mst_edges(net: NetId, cl: &[&Vec<(Point, ItemRef)>]) -> Vec<RatsnestEdge> {
    let mut ratsnest = Vec::new();
    let k = cl.len();
    if k < 2 {
        return ratsnest;
    }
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
    ratsnest
}

/// One net after the net ties: the final cluster label of each member, the members that dangle,
/// and the net's ratsnest sorted by length.
struct NetFinal {
    labels: Vec<u32>,
    dangling: Vec<u32>,
    ratsnest: Vec<RatsnestEdge>,
}

/// One net's labels, dangling items and ratsnest, after the net ties (`tie` maps a touched
/// cluster root to its final root; `class_padded` holds the final roots whose class has a pad).
fn net_final(b: &Board, idx: &CopperIndex, net: NetId, members: &[u32], j: &NetJoin, tie: &HashMap<u32, u32>, class_padded: &HashMap<u32, bool>) -> NetFinal {
    // Every cluster with an anchor participates (KiCad also links stray track/via clusters).
    let mut labels = Vec::with_capacity(members.len());
    let mut dangling = Vec::new();
    let mut clusters: BTreeMap<u32, Vec<(Point, ItemRef)>> = BTreeMap::new();
    for (li, &i) in members.iter().enumerate() {
        let root = j.roots[li];
        let (label, padded) = match tie.get(&root) {
            Some(&f) => (f, class_padded.get(&f).copied().unwrap_or(false)),
            None => (root, j.padded[li]),
        };
        labels.push(label);
        let it = &idx.items[i as usize];
        if it.hole_only {
            continue;
        }
        if matches!(it.item, ItemRef::Track(_) | ItemRef::Via(_)) && !padded {
            dangling.push(i);
        }
        let entry = clusters.entry(label).or_default();
        for a in anchors(b, it.item) {
            entry.push((a, it.item));
        }
    }
    let cl: Vec<&Vec<(Point, ItemRef)>> = clusters.values().filter(|v| !v.is_empty()).collect();
    let mut ratsnest = mst_edges(net, &cl);
    // A stable sort by length within the net equals the (net, length) sort over all nets.
    ratsnest.sort_by(|a, b| a.length.total_cmp(&b.length));
    NetFinal { labels, dangling, ratsnest }
}

pub fn compute(b: &Board, idx: &CopperIndex) -> Connectivity {
    compute_with_split(b, idx, SPLIT_MIN_ITEMS)
}

/// [`compute`] with the item count from which a net is split by layer given explicitly. The
/// result does not depend on the threshold; tests compare thresholds to check that.
pub fn compute_with_split(b: &Board, idx: &CopperIndex, split_min: usize) -> Connectivity {
    let prof = std::env::var_os("TICAD_PROF_CONN").is_some();
    let t0 = std::time::Instant::now();
    let n = idx.items.len();
    // The nets in NetId order, each with its items in index order (one linear pass).
    let mut by_net: Vec<Vec<u32>> = Vec::new();
    for (i, it) in idx.items.iter().enumerate() {
        let k = it.net.0 as usize;
        if k == 0 {
            continue;
        }
        if by_net.len() <= k {
            by_net.resize_with(k + 1, Vec::new);
        }
        by_net[k].push(i as u32);
    }
    let nets: Vec<(NetId, Vec<u32>)> = by_net.into_iter().enumerate().filter(|(_, m)| !m.is_empty()).map(|(k, m)| (NetId(k as u32), m)).collect();

    // Contact tasks: one per net, or one per (net, layer) for a net of at least `split_min` items.
    let mut units: Vec<Unit> = Vec::new();
    let mut net_units: Vec<std::ops::Range<usize>> = Vec::with_capacity(nets.len());
    for (k, (_, members)) in nets.iter().enumerate() {
        let start = units.len();
        if members.len() < split_min {
            units.push(Unit { net: k, filter: LayerSet(u128::MAX), lis: (0..members.len() as u32).collect() });
        } else {
            let mut by_layer: BTreeMap<u8, Vec<u32>> = BTreeMap::new();
            for (li, &i) in members.iter().enumerate() {
                for l in idx.items[i as usize].layers.iter() {
                    by_layer.entry(l.0).or_default().push(li as u32);
                }
            }
            for (l, lis) in by_layer {
                units.push(Unit { net: k, filter: LayerSet::single(LayerId(l)), lis });
            }
        }
        net_units.push(start..units.len());
    }
    let unit_out = par_items(&units, &NoCtx, |_, u, _| unit_contacts(idx, &nets[u.net].1, u)).expect("no job to cancel");

    // Per-net joins.
    let outs = par_items(&nets, &NoCtx, |k, (net, members), _| net_join(idx, *net, members, &unit_out[net_units[k].clone()])).expect("no job to cancel");
    if prof {
        eprintln!("conn clusters {:?}", t0.elapsed());
    }

    // Net ties: the cluster roots joined by a cross-net contact, unioned in the order found. Only
    // the touched roots take part; every other cluster keeps its root.
    let net_ids: Vec<NetId> = nets.iter().map(|(n, _)| *n).collect();
    let slot = |x: u32| -> Option<(usize, usize)> {
        let net = idx.items[x as usize].net;
        if net.is_none() {
            return None;
        }
        let k = net_ids.binary_search(&net).expect("a netted item is in a net");
        let li = nets[k].1.binary_search(&x).expect("a netted item is a member of its net");
        Some((k, li))
    };
    let root_of = |x: u32| slot(x).map_or(x, |(k, li)| outs[k].roots[li]);
    let padded_of = |x: u32| slot(x).is_some_and(|(k, li)| outs[k].padded[li]);
    let mut ties: Vec<(u32, u32)> = Vec::new();
    for j in &outs {
        for &(a, c) in &j.cross {
            ties.push((root_of(a), root_of(c)));
        }
    }
    let mut tie: HashMap<u32, u32> = HashMap::new();
    let mut class_padded: HashMap<u32, bool> = HashMap::new();
    if !ties.is_empty() {
        let mut ids: Vec<u32> = ties.iter().flat_map(|&(a, c)| [a, c]).collect();
        ids.sort_unstable();
        ids.dedup();
        let mut uf = UnionFind::new(ids.len());
        for &(a, c) in &ties {
            let la = ids.binary_search(&a).expect("a tie root is touched") as u32;
            let lc = ids.binary_search(&c).expect("a tie root is touched") as u32;
            uf.union(la, lc);
        }
        for (l, &t) in ids.iter().enumerate() {
            let f = ids[uf.find(l as u32) as usize];
            tie.insert(t, f);
            if padded_of(t) {
                class_padded.insert(f, true);
            }
        }
    }
    if prof {
        eprintln!("conn ties {:?}", t0.elapsed());
    }

    // Labels, dangling items and ratsnest: one task per net, after the net ties.
    let fins = par_items(&nets, &NoCtx, |k, (net, members), _| net_final(b, idx, *net, members, &outs[k], &tie, &class_padded)).expect("no job to cancel");
    if prof {
        eprintln!("conn mst {:?}", t0.elapsed());
    }

    // Final assembly: each netted item takes its net's label; a net-less item takes its tie
    // label; a net-less track or via dangles unless its class holds a pad.
    let mut cluster: Vec<u32> = (0..n as u32).collect();
    let mut ratsnest = Vec::new();
    let mut dangling = Vec::new();
    for ((_, members), f) in nets.iter().zip(fins) {
        for (&i, l) in members.iter().zip(f.labels) {
            cluster[i as usize] = l;
        }
        ratsnest.extend(f.ratsnest);
        dangling.extend(f.dangling);
    }
    for (&t, &f) in &tie {
        if idx.items[t as usize].net.is_none() {
            cluster[t as usize] = f;
        }
    }
    for (i, it) in idx.items.iter().enumerate() {
        if it.net.is_none() && !it.hole_only && matches!(it.item, ItemRef::Track(_) | ItemRef::Via(_)) {
            let f = tie.get(&(i as u32)).copied().unwrap_or(i as u32);
            if !class_padded.get(&f).copied().unwrap_or(false) {
                dangling.push(i as u32);
            }
        }
    }
    dangling.sort_unstable();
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
