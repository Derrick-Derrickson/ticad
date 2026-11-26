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
//! parallel helpers. [`Connectivity::update`] (in `update.rs`) runs the same join over the nets a
//! change touched and reuses the rest of the previous value.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use rayon::prelude::*;
use ticad_geom::par::{par_items, NoCtx};
use ticad_geom::{CopperIndex, ItemRef, P};
use ticad_model::{Board, LayerId, LayerSet, NetId, Point, TrackGeom};

mod dynamic;
mod update;

pub use dynamic::{dynamic_ratsnest, DynamicRatsnest, DYNAMIC_REACH};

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
    /// What [`Connectivity::update`] reads from this value (see `update.rs`).
    memo: update::Memo,
}

/// Anchor points of an item (where a ratsnest line may attach).
pub(crate) fn anchors(b: &Board, it: ItemRef) -> Vec<Point> {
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

/// Which contacts of an item a search reports (ARCH_CONN_001).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dir {
    /// Contacts with the later items. The full computation uses only this direction: a contact
    /// is found from its lower-indexed netted item.
    Forward,
    /// Contacts with the earlier netted items: what a partial computation needs from the items
    /// it does not join.
    Reverse,
}

/// Contacts of item `i` on the layers in `filter`, as `(i, j)` pairs. Forward: each later item
/// `j` it touches, and each fill of its own net that contains its anchor. Reverse: each earlier
/// netted item `j` whose forward search would reach `i`. Reads the index only.
fn contacts_of(idx: &CopperIndex, i: usize, filter: LayerSet, dir: Dir) -> Vec<(u32, u32)> {
    let it = &idx.items[i];
    let forward = dir == Dir::Forward;
    let mut out = Vec::new();
    if it.hole_only || (forward && it.net.is_none()) {
        return out;
    }
    let r = it.bbox.inflate(1);
    let mut cand = Vec::new();
    for l in it.layers.intersect(filter).iter() {
        cand.clear();
        if it.fill.is_some() {
            if forward {
                // Items before the fills find their own contacts with fills; a fill only
                // needs the other fills (all of which come after the non-fill items).
                cand.extend(idx.fills_on(l).map(|j| (j, 0)));
            } else {
                // The non-fill items whose forward search lists this fill (they carry its net),
                // and the earlier fills.
                idx.query_nonfill(l, &r, &mut cand);
                cand.retain(|e| idx.items[e.0 as usize].has_net(it.net));
                cand.extend(idx.fills_on(l).map(|j| (j, 0)));
            }
        } else {
            // Other items through the grid; fills of the same net by bounding box (the
            // fill grid holds every fill edge, far too many candidates to sort). Non-fill
            // items come before every fill, so a reverse search has no fills to add.
            idx.query_nonfill(l, &r, &mut cand);
            if forward {
                cand.extend(idx.fills_on(l).filter(|&j| it.has_net(idx.items[j as usize].net) && idx.items[j as usize].bbox.intersects(&r)).map(|j| (j, 0)));
            }
        }
        cand.sort_unstable();
        cand.dedup_by_key(|e| e.0);
        for &(j, _) in &cand {
            let in_order = if forward { j as usize > i } else { (j as usize) < i && !idx.items[j as usize].net.is_none() };
            if !in_order {
                continue;
            }
            let jt = &idx.items[j as usize];
            if jt.hole_only || !(jt.net == it.net || jt.has_net(it.net) || it.has_net(jt.net)) || !jt.bbox.intersects(&r) {
                continue;
            }
            // The gap is measured from the lower item, as the forward search does.
            let gap = if forward { idx.gap_items(i as u32, j, l, 1.0) } else { idx.gap_items(j, i as u32, l, 1.0) };
            if gap <= 0.5 {
                out.push((i as u32, j));
            }
        }
        // Fills fully containing this item (no edge in its cells).
        if forward && it.fill.is_none() {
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
fn unit_contacts(idx: &CopperIndex, members: &[u32], u: &Unit, dirs: &[Dir]) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    for &li in &u.lis {
        for &dir in dirs {
            for (_, c) in contacts_of(idx, members[li as usize] as usize, u.filter, dir) {
                out.push((li, c));
            }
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
    /// Contacts `(member item, other item)`, in member order.
    cross: Vec<(u32, u32)>,
}

/// One net's join. `parts` are the contacts of the net's units in unit order (layers ascending),
/// `extra` the contacts of net-less items attached to its members. A stable sort by member index
/// gives each member its contacts in layer order, which is the union order of a single-task net.
fn net_join(idx: &CopperIndex, net: NetId, members: &[u32], parts: &[Vec<(u32, u32)>], extra: &[(u32, u32)]) -> NetJoin {
    let mut entries: Vec<(u32, u32)> = parts.iter().flatten().chain(extra.iter()).copied().collect();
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

/// From this many clusters in one net, the Prim steps (the nearest-candidate search and the
/// distance update) run on the pool (T1.153). A net with tens of thousands of clusters, such as a
/// ground plane's many pads, is otherwise one serial stretch of O(k^2) work.
const MST_PAR_MIN: usize = 256;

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
    // A one-thread run keeps the serial loops (its time is the reference of the scaling fit).
    let par = k >= MST_PAR_MIN && rayon::current_num_threads() > 1;
    // The nearest candidate outside the tree (index, distance); on a tie the lowest index wins,
    // as in a serial scan. An unreachable candidate (infinite distance) is never chosen.
    let pick = |a: Option<(usize, f64)>, c: Option<(usize, f64)>| match (a, c) {
        (Some(x), Some(y)) => Some(if y.1 < x.1 || (y.1 == x.1 && y.0 < x.0) { y } else { x }),
        (x, None) => x,
        (None, y) => y,
    };
    let mut in_tree = vec![false; k];
    let mut best: Vec<(f64, usize)> = vec![(f64::INFINITY, 0); k];
    in_tree[0] = true;
    if par {
        best.par_iter_mut().enumerate().skip(1).for_each(|(j, b)| *b = (closest(cl[0], cl[j]).0, 0));
    } else {
        for j in 1..k {
            best[j] = (closest(cl[0], cl[j]).0, 0);
        }
    }
    // Each Prim step selects the nearest candidate, adds it, and updates every other candidate's
    // distance to the tree. The update and the next selection share one pass over `best`.
    let mut next: Option<(usize, f64)> = None;
    for (m, b) in best.iter().enumerate() {
        if !in_tree[m] && b.0 < f64::INFINITY {
            next = pick(next, Some((m, b.0)));
        }
    }
    while let Some((j, _)) = next {
        in_tree[j] = true;
        let (d, p, q) = closest(cl[best[j].1], cl[j]);
        ratsnest.push(RatsnestEdge { net, a: p.0, b: q.0, a_item: p.1, b_item: q.1, length: d });
        let tree = &in_tree;
        let update = |m: usize, b: &mut (f64, usize)| -> Option<(usize, f64)> {
            if !tree[m] {
                let dm = closest(cl[j], cl[m]).0;
                if dm < b.0 {
                    *b = (dm, j);
                }
                (b.0 < f64::INFINITY).then_some((m, b.0))
            } else {
                None
            }
        };
        next = if par {
            best.par_iter_mut().enumerate().map(|(m, b)| update(m, b)).reduce(|| None, pick)
        } else {
            let mut found = None;
            for (m, b) in best.iter_mut().enumerate() {
                found = pick(found, update(m, b));
            }
            found
        };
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

/// Jumper pad groups (T1.117): the pads of one group that share a net are joined inside the part,
/// as extra contacts of that net; pads of different nets are not joined by the group. A group
/// cannot override this same-net rule (the T1.117 review asked whether it should; no override is
/// planned, so a group only ever joins same-net pads). Read only when some footprint has a group,
/// so boards without groups take the same path as before.
fn jumper_contacts(b: &Board, idx: &CopperIndex, nets: &[(NetId, Vec<u32>)], extra: &mut [Vec<(u32, u32)>]) {
    if b.footprints.iter().all(|f| f.jumper_groups.is_empty()) {
        return;
    }
    let mut pad_item: HashMap<(u32, u32), u32> = HashMap::new();
    for (i, it) in idx.items.iter().enumerate() {
        if let ItemRef::Pad { fp, pad } = it.item {
            if !it.hole_only {
                pad_item.insert((fp, pad), i as u32);
            }
        }
    }
    let net_ids: Vec<NetId> = nets.iter().map(|(n, _)| *n).collect();
    for (fi, f) in b.footprints.iter().enumerate() {
        for group in &f.jumper_groups {
            let members: Vec<u32> = f
                .pads
                .iter()
                .enumerate()
                .filter(|(_, p)| group.contains(&p.number))
                .filter_map(|(pi, _)| pad_item.get(&(fi as u32, pi as u32)).copied())
                .collect();
            for (n, &a) in members.iter().enumerate() {
                for &c in &members[n + 1..] {
                    let net = idx.items[a as usize].net;
                    if net.is_none() || net != idx.items[c as usize].net {
                        continue;
                    }
                    let Ok(k) = net_ids.binary_search(&net) else { continue };
                    let Ok(li) = nets[k].1.binary_search(&a) else { continue };
                    extra[k].push((li as u32, c));
                }
            }
        }
    }
}

/// Which part of the board one run joins.
pub(crate) struct Scope<'a> {
    /// The nets to join; `None` joins every net.
    pub nets: Option<&'a BTreeSet<NetId>>,
    /// Also find the contacts with earlier netted items. Needed when some nets are left out.
    pub reverse: bool,
    /// Nets with at least this many items run one contact task per layer.
    pub split_min: usize,
    /// Net-less items whose contacts with netted items are computed (with `reverse`).
    pub netless: &'a [u32],
}

/// The result of one run of the join.
pub(crate) struct Joined {
    /// Each joined net, in net order, with its members (index ids, ascending) and its final
    /// labels, dangling items and ratsnest.
    pub nets: Vec<(NetId, Vec<u32>, NetFinal)>,
    /// Net-tie relabelling of cluster roots: a root maps to the root of its tie class.
    pub tie: HashMap<u32, u32>,
    /// Net-less copper items that dangle, ascending.
    pub netless_dangling: Vec<u32>,
    /// Pairs of nets joined by a contact, each pair ordered; `NetId::NONE` stands for a net-less
    /// item.
    pub adjacency: BTreeSet<(NetId, NetId)>,
}

/// An unordered pair of nets, smallest first.
pub(crate) fn pair(a: NetId, b: NetId) -> (NetId, NetId) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

/// The join of the nets in `scope`: the single code path of [`compute`] and of
/// [`Connectivity::update`]. With every net and no reverse search it is the full computation.
pub(crate) fn run(b: &Board, idx: &CopperIndex, scope: &Scope) -> Joined {
    let prof = std::env::var_os("TICAD_PROF_CONN").is_some();
    let t0 = std::time::Instant::now();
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
    let nets: Vec<(NetId, Vec<u32>)> = by_net
        .into_iter()
        .enumerate()
        .filter(|(k, m)| !m.is_empty() && scope.nets.map_or(true, |s| s.contains(&NetId(*k as u32))))
        .map(|(k, m)| (NetId(k as u32), m))
        .collect();
    let net_ids: Vec<NetId> = nets.iter().map(|(n, _)| *n).collect();
    let dirs: &[Dir] = if scope.reverse { &[Dir::Forward, Dir::Reverse] } else { &[Dir::Forward] };

    // Contact tasks: one per net, or one per (net, layer) for a net of at least `scope.split_min` items.
    let mut units: Vec<Unit> = Vec::new();
    let mut net_units: Vec<std::ops::Range<usize>> = Vec::with_capacity(nets.len());
    for (k, (_, members)) in nets.iter().enumerate() {
        let start = units.len();
        if members.len() < scope.split_min {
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
    let unit_out = par_items(&units, &NoCtx, |_, u, _| unit_contacts(idx, &nets[u.net].1, u, dirs)).expect("no job to cancel");

    // Contacts of the net-less items with the netted items (reverse runs only). Each is routed to
    // its netted member's net when that net is joined; the pair of nets is recorded either way.
    let mut adjacency: BTreeSet<(NetId, NetId)> = BTreeSet::new();
    let mut extra: Vec<Vec<(u32, u32)>> = vec![Vec::new(); nets.len()];
    if scope.reverse {
        let found = par_items(scope.netless, &NoCtx, |_, &x, _| contacts_of(idx, x as usize, LayerSet(u128::MAX), Dir::Reverse)).expect("no job to cancel");
        for (x, pairs) in scope.netless.iter().zip(found) {
            for (_, u) in pairs {
                let nu = idx.items[u as usize].net;
                adjacency.insert(pair(nu, NetId::NONE));
                if let Ok(k) = net_ids.binary_search(&nu) {
                    let li = nets[k].1.binary_search(&u).expect("a netted contact is a member of its net");
                    extra[k].push((li as u32, *x));
                }
            }
        }
    }

    jumper_contacts(b, idx, &nets, &mut extra);

    // Per-net joins.
    let outs = par_items(&nets, &NoCtx, |k, (net, members), _| net_join(idx, *net, members, &unit_out[net_units[k].clone()], &extra[k])).expect("no job to cancel");
    if prof {
        eprintln!("conn clusters {:?}", t0.elapsed());
    }
    for j in &outs {
        for &(a, c) in &j.cross {
            adjacency.insert(pair(idx.items[a as usize].net, idx.items[c as usize].net));
        }
    }

    // Net ties: the cluster roots joined by a cross-net contact, unioned in the order found. Only
    // the touched roots take part, and only contacts whose both sides are joined (or net-less).
    let slot = |x: u32| -> Option<(usize, usize)> {
        let net = idx.items[x as usize].net;
        if net.is_none() {
            return None;
        }
        let k = net_ids.binary_search(&net).ok()?;
        let li = nets[k].1.binary_search(&x).ok()?;
        Some((k, li))
    };
    let root_of = |x: u32| -> Option<u32> {
        if idx.items[x as usize].net.is_none() {
            return Some(x);
        }
        slot(x).map(|(k, li)| outs[k].roots[li])
    };
    let padded_of = |x: u32| slot(x).is_some_and(|(k, li)| outs[k].padded[li]);
    let mut ties: Vec<(u32, u32)> = Vec::new();
    for j in &outs {
        for &(a, c) in &j.cross {
            if let (Some(ra), Some(rc)) = (root_of(a), root_of(c)) {
                ties.push((ra, rc));
            }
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

    // Net-less copper: a track or via dangles unless its tie class holds a pad.
    let mut netless_dangling = Vec::new();
    for (i, it) in idx.items.iter().enumerate() {
        if it.net.is_none() && !it.hole_only && matches!(it.item, ItemRef::Track(_) | ItemRef::Via(_)) {
            let f = tie.get(&(i as u32)).copied().unwrap_or(i as u32);
            if !class_padded.get(&f).copied().unwrap_or(false) {
                netless_dangling.push(i as u32);
            }
        }
    }
    let nets = nets.into_iter().zip(fins).map(|((net, members), f)| (net, members, f)).collect();
    Joined { nets, tie, netless_dangling, adjacency }
}

pub fn compute(b: &Board, idx: &CopperIndex) -> Connectivity {
    compute_with_split(b, idx, SPLIT_MIN_ITEMS)
}

/// [`compute`] with the item count from which a net is split by layer given explicitly. The
/// result does not depend on the threshold; tests compare thresholds to check that.
pub fn compute_with_split(b: &Board, idx: &CopperIndex, split_min: usize) -> Connectivity {
    let j = run(b, idx, &Scope { nets: None, reverse: false, netless: &[], split_min });
    let n = idx.items.len();
    let mut cluster: Vec<u32> = (0..n as u32).collect();
    let mut ratsnest = Vec::new();
    let mut dangling = Vec::new();
    for (_, members, f) in j.nets {
        for (&i, l) in members.iter().zip(f.labels) {
            cluster[i as usize] = l;
        }
        ratsnest.extend(f.ratsnest);
        dangling.extend(f.dangling);
    }
    for (&t, &f) in &j.tie {
        if idx.items[t as usize].net.is_none() {
            cluster[t as usize] = f;
        }
    }
    dangling.extend(j.netless_dangling);
    dangling.sort_unstable();
    Connectivity { cluster, ratsnest, dangling, memo: update::Memo::of(b, idx, j.adjacency) }
}

/// Convenience: ratsnest for a board.
pub fn ratsnest(b: &Board) -> Vec<RatsnestEdge> {
    let idx = CopperIndex::build(b);
    compute(b, &idx).ratsnest
}

pub fn p(pt: Point) -> P {
    P::from(pt)
}

#[cfg(test)]
mod mst_tests {
    use super::*;

    /// `n` single-anchor clusters at pseudo-random points (fixed seed).
    fn clusters(n: usize, seed: u64) -> Vec<Vec<(Point, ItemRef)>> {
        let mut s = seed;
        let mut next = move || {
            s = s.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (s >> 33) as i64 % 1_000_000
        };
        (0..n).map(|i| vec![(Point::new(next(), next()), ItemRef::Track(i as u32))]).collect()
    }

    // The distance rows and the nearest-candidate search run on the pool for a large net; the
    // edges must be the ones the serial scan gives (same length, same endpoints, same order).
    #[test]
    fn mst_is_identical_on_one_and_four_threads() {
        let cl = clusters(600, 7);
        let refs: Vec<&Vec<(Point, ItemRef)>> = cl.iter().collect();
        let net = NetId(1);
        let run = |threads: usize| {
            rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap().install(|| mst_edges(net, &refs))
        };
        let one = run(1);
        assert_eq!(one.len(), 599, "a spanning tree of 600 clusters has 599 edges");
        assert_eq!(one, run(4));
    }
}
