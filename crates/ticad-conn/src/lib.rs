//! Connectivity and ratsnest: which copper items are electrically joined, and the minimum set of
//! connections still missing for each net.
//!
//! The unit of work is a net (ARCH_CORE_009, ARCH_CONN_001). A net with at least
//! [`SPLIT_MIN_ITEMS`] items is first split into one contact task per layer (cut into chunks of
//! members), so that a large ground or power net does not run as one long task. The contacts of the net's layer tasks are
//! joined per net, in a fixed order (member, then layer). Only the contacts that cross nets (net
//! ties) are joined afterwards, in net order, over the cluster roots they touch.
//!
//! Serial work in [`compute_with_split`] is limited to linear passes over the item list that
//! group the items by net and assemble the output vectors; every per-net step runs on the
//! parallel helpers. [`Connectivity::update`] (in `update.rs`) runs the same join over the nets a
//! change touched and reuses the rest of the previous value.

use rayon::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use ticad_geom::par::{one_task, par_items, Cancelled, NoCtx, TaskCtx};
use ticad_geom::{CopperIndex, ItemRef, P};
use ticad_model::{Board, LayerId, LayerSet, NetId, Point, TrackGeom};

mod dynamic;
pub mod gpu_stage;
mod mst;
mod unused_layers;
mod update;

use gpu_stage::PairTable;
use mst::{mst_edges, mst_edges_in};

pub use dynamic::{dynamic_ratsnest, DynamicRatsnest, DYNAMIC_REACH};
pub use unused_layers::{any_unused_pad_removal, copper_on, UnusedLayerMode};

/// Nets with at least this many items run one contact task per layer instead of one per net.
pub const SPLIT_MIN_ITEMS: usize = 2048;

/// From this many contacts, or members, in one net the steps of the join and of the final pass
/// that touch every one run on the pool (T1.153: a ground net's join was the last serial stretch).
const PAR_NET_MIN: usize = 4096;

/// Most members of one layer a contact task of a split net takes.
const UNIT_MEMBERS: usize = 512;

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
    /// Copper layers on which each via or through-hole pad (with unused-layer removal enabled)
    /// has a copper connection.
    pub(crate) item_layers: HashMap<ItemRef, LayerSet>,
    /// What [`Connectivity::update`] reads from this value (see `update.rs`).
    memo: update::Memo,
}

impl Connectivity {
    /// Returns `true` if `item` has a recorded copper connection on `layer`.
    pub fn is_connected_on(&self, item: ItemRef, layer: LayerId) -> bool {
        self.item_layers.get(&item).is_some_and(|s| s.contains(layer))
    }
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

/// Maximum gap (nm) between two primitives considered connected at a point.
pub const CONNECTIVITY_EPS_NM: f64 = 0.5;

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
/// netted item `j` whose forward search would reach `i`. Reads the index only. With a `touch` table
/// (forward only) the candidates of an item come from the table instead of the item grid; the
/// contacts, and their order, are the same (see `gpu_stage`).
fn contacts_of(idx: &CopperIndex, i: usize, filter: LayerSet, dir: Dir, touch: Option<&PairTable>) -> Vec<(u32, u32)> {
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
        if let (Some(t), true) = (touch, forward) {
            // The later items whose box meets this one's on a shared layer: for a fill, only
            // fills come later; for another item, every later item except the fills of nets it
            // does not carry (the grid path adds only those fills).
            cand.extend(
                t.later(i as u32)
                    .iter()
                    .filter(|&&j| {
                        let jt = &idx.items[j as usize];
                        jt.layers.contains(l) && (it.fill.is_some() || jt.fill.is_none() || it.has_net(jt.net))
                    })
                    .map(|&j| (j, 0)),
            );
        } else if it.fill.is_some() {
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
            if gap <= CONNECTIVITY_EPS_NM {
                out.push((i as u32, j));
            }
        }
        // Fills fully containing this item (no edge in its cells).
        if forward && it.fill.is_none()
            && let Some(p) = it.prims.first() {
                for f in idx.net_fills_containing(l, it.net, p.anchor()) {
                    out.push((i as u32, f));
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
fn unit_contacts(idx: &CopperIndex, members: &[u32], u: &Unit, dirs: &[Dir], touch: Option<&PairTable>) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    for &li in &u.lis {
        for &dir in dirs {
            for (_, c) in contacts_of(idx, members[li as usize] as usize, u.filter, dir, touch) {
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
fn net_join(idx: &CopperIndex, net: NetId, members: &[u32], parts: &[Vec<(u32, u32)>], extra: &[(u32, u32)], par_min: usize, scheduled: bool) -> NetJoin {
    let mut entries: Vec<(u32, u32)> = parts.iter().flatten().chain(extra.iter()).copied().collect();
    // The sort is stable on both paths (`par_sort_by_key` is), so the order of a member's contacts
    // is the same. The position of each same-net contact among the members is found beforehand,
    // one task per contact, on a big net.
    let big = entries.len() >= par_min && !scheduled;
    let slots: Vec<u32> = if big {
        entries.par_sort_by_key(|e| e.0);
        entries
            .par_iter()
            .map(|&(_, c)| if idx.items[c as usize].net == net { members.binary_search(&c).expect("a same-net contact is a member of the net") as u32 } else { u32::MAX })
            .collect()
    } else {
        entries.sort_by_key(|e| e.0);
        Vec::new()
    };
    let mut uf = UnionFind::new(members.len());
    let mut cross = Vec::new();
    for (k, &(li, c)) in entries.iter().enumerate() {
        if idx.items[c as usize].net == net {
            let lc = if big { slots[k] as usize } else { members.binary_search(&c).expect("a same-net contact is a member of the net") };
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

/// One net after the net ties: the final cluster label of each member, the members that dangle,
/// and the net's ratsnest sorted by length.
struct NetFinal {
    labels: Vec<u32>,
    dangling: Vec<u32>,
    ratsnest: Vec<RatsnestEdge>,
}

fn item_kind_rank(item: ItemRef) -> (u8, u32, u32) {
    match item {
        ItemRef::Pad { fp, pad } => (0, fp, pad),
        ItemRef::Via(_) => (1, 0, 0),
        ItemRef::Track(_) => (2, 0, 0),
        ItemRef::Graphic(_) => (3, 0, 0),
        ItemRef::FpGraphic { fp, idx } => (4, fp, idx),
        ItemRef::ZoneFill { .. } => (5, 0, 0),
        ItemRef::Text(_) => (6, 0, 0),
        ItemRef::Barcode(_) => (7, 0, 0),
        ItemRef::FpBarcode { fp, idx } => (8, fp, idx),
        ItemRef::Footprint(fp) => (9, fp, 0),
    }
}

fn canonical_anchor_key(a: &(Point, ItemRef)) -> ((u8, u32, u32), i64, i64) {
    (item_kind_rank(a.1), a.0.x, a.0.y)
}

/// Sort each cluster's anchors and the cluster list by geometry/item kind so MST tie-breaking is
/// independent of track/via/zone list order.
fn canonicalize_clusters(owned: &mut Vec<Vec<(Point, ItemRef)>>) {
    owned.retain(|v| !v.is_empty());
    for v in owned.iter_mut() {
        v.sort_by_key(canonical_anchor_key);
    }
    owned.sort_by(|a, b| a.iter().map(canonical_anchor_key).cmp(b.iter().map(canonical_anchor_key)));
}

/// One net's labels, dangling items and ratsnest, after the net ties (`tie` maps a touched
/// cluster root to its final root; `class_padded` holds the final roots whose class has a pad).
#[allow(clippy::too_many_arguments)] // private helper joining per-net cluster state
fn net_final(b: &Board, idx: &CopperIndex, net: NetId, members: &[u32], j: &NetJoin, tie: &HashMap<u32, u32>, class_padded: &HashMap<u32, bool>, par_min: usize) -> NetFinal {
    // Every cluster with an anchor participates (KiCad also links stray track/via clusters).
    let label_of = |li: usize| -> (u32, bool) {
        let root = j.roots[li];
        match tie.get(&root) {
            Some(&f) => (f, class_padded.get(&f).copied().unwrap_or(false)),
            None => (root, j.padded[li]),
        }
    };
    let mut labels = Vec::with_capacity(members.len());
    let mut dangling = Vec::new();
    
    let mut owned: Vec<Vec<(Point, ItemRef)>> = if members.len() >= par_min {
        // One task per member for its label and anchors; the map below groups anchors by label in
        // ascending label order, each in member order (T1.153: this pass was serial for a ground
        // net of tens of thousands of members), and `canonicalize_clusters` then normalizes both
        // orders.
        type MemberRow = (u32, bool, Vec<(Point, ItemRef)>);
        let rows: Vec<MemberRow> = members
            .par_iter()
            .enumerate()
            .map(|(li, &i)| {
                let (label, padded) = label_of(li);
                let it = &idx.items[i as usize];
                if it.hole_only {
                    return (label, false, Vec::new());
                }
                let dangles = matches!(it.item, ItemRef::Track(_) | ItemRef::Via(_)) && !padded;
                (label, dangles, anchors(b, it.item).into_iter().map(|a| (a, it.item)).collect())
            })
            .collect();
        labels.extend(rows.iter().map(|r| r.0));
        dangling.extend(rows.iter().zip(members).filter(|(r, _)| r.1).map(|(_, &i)| i));
        let mut order: Vec<usize> = (0..rows.len()).filter(|&k| !rows[k].2.is_empty()).collect();
        order.par_sort_by_key(|&k| rows[k].0);
        let mut groups: Vec<Vec<(Point, ItemRef)>> = Vec::new();
        let mut last = None;
        for k in order {
            if last != Some(rows[k].0) {
                groups.push(Vec::new());
                last = Some(rows[k].0);
            }
            groups.last_mut().expect("a group was just added").extend(rows[k].2.iter().copied());
        }
        groups
    } else {
        let mut clusters: BTreeMap<u32, Vec<(Point, ItemRef)>> = BTreeMap::new();
        for (li, &i) in members.iter().enumerate() {
            let (label, padded) = label_of(li);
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
        clusters.into_values().collect()
    };
    canonicalize_clusters(&mut owned);
    let cl: Vec<&Vec<(Point, ItemRef)>> = owned.iter().collect();
    let mut ratsnest = mst_edges(net, &cl);
    // A stable sort by length within the net equals the (net, length) sort over all nets.
    if ratsnest.len() >= PAR_NET_MIN {
        ratsnest.par_sort_by(|a, b| a.length.total_cmp(&b.length));
    } else {
        ratsnest.sort_by(|a, b| a.length.total_cmp(&b.length));
    }
    NetFinal { labels, dangling, ratsnest }
}

#[allow(clippy::too_many_arguments)]
fn net_final_in(b: &Board, idx: &CopperIndex, net: NetId, members: &[u32], join: &NetJoin, tie: &HashMap<u32, u32>, class_padded: &HashMap<u32, bool>, par_min: usize, ctx: &dyn TaskCtx) -> Result<NetFinal, Cancelled> {
    if !ctx.scheduled() || members.len() < par_min {
        return Ok(net_final(b, idx, net, members, join, tie, class_padded, par_min));
    }
    let label_of = |li: usize| -> (u32, bool) {
        let r = join.roots[li];
        if let Some(&f) = tie.get(&r) {
            (f, class_padded.get(&f).copied().unwrap_or(false))
        } else {
            (r, join.padded[li])
        }
    };
    let ranges: Vec<std::ops::Range<usize>> = (0..members.len()).step_by(1000).map(|s| s..(s + 1000).min(members.len())).collect();
    let row_parts = par_items(&ranges, ctx, |_, r, _| {
        r.clone()
            .map(|li| {
                let i = members[li];
                let (label, padded) = label_of(li);
                let it = &idx.items[i as usize];
                if it.hole_only {
                    return (label, false, Vec::new());
                }
                let dangles = matches!(it.item, ItemRef::Track(_) | ItemRef::Via(_)) && !padded;
                (label, dangles, anchors(b, it.item).into_iter().map(|a| (a, it.item)).collect())
            })
            .collect::<Vec<_>>()
    })?;
    let (labels, dangling, owned) = one_task(ctx, move || {
        let mut labels = Vec::with_capacity(members.len());
        let mut dangling = Vec::new();
        let mut rows: Vec<(u32, Vec<(Point, ItemRef)>)> = Vec::with_capacity(members.len());
        let mut li_base = 0;
        for part in row_parts {
            for (k, (label, dangles, anch)) in part.into_iter().enumerate() {
                labels.push(label);
                if dangles {
                    dangling.push(members[li_base + k]);
                }
                rows.push((label, anch));
            }
            li_base += labels.len() - li_base;
        }
        let mut order: Vec<usize> = (0..rows.len()).filter(|&k| !rows[k].1.is_empty()).collect();
        order.sort_by_key(|&k| rows[k].0);
        let mut groups: Vec<Vec<(Point, ItemRef)>> = Vec::new();
        let mut last = None;
        for k in order {
            if last != Some(rows[k].0) {
                groups.push(Vec::new());
                last = Some(rows[k].0);
            }
            groups.last_mut().expect("a group was just added").extend(rows[k].1.iter().copied());
        }
        (labels, dangling, groups)
    })?;
    let mut owned = owned;
    canonicalize_clusters(&mut owned);
    let cl: Vec<&Vec<(Point, ItemRef)>> = owned.iter().collect();
    let mut ratsnest = mst_edges_in(net, &cl, ctx)?;
    one_task(ctx, move || {
        ratsnest.sort_by(|a, b| a.length.total_cmp(&b.length));
        NetFinal { labels, dangling, ratsnest }
    })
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
        if let ItemRef::Pad { fp, pad } = it.item
            && !it.hole_only {
                pad_item.insert((fp, pad), i as u32);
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

/// Contacts from wire bonds: each wire bond joins its die pad and finger pad on the same net.
fn wire_bond_contacts(b: &Board, idx: &CopperIndex, nets: &[(NetId, Vec<u32>)], extra: &mut [Vec<(u32, u32)>]) {
    if b.wire_bonds.is_empty() {
        return;
    }
    let mut pad_item: HashMap<(u32, u32), u32> = HashMap::new();
    for (i, it) in idx.items.iter().enumerate() {
        if let ItemRef::Pad { fp, pad } = it.item
            && !it.hole_only
        {
            pad_item.insert((fp, pad), i as u32);
        }
    }
    let net_ids: Vec<NetId> = nets.iter().map(|(n, _)| *n).collect();
    for w in b.wire_bonds.iter() {
        let Some((fi_a, pi_a)) = ticad_model::wire_bond::locate_pad(b, &w.die_pad) else { continue };
        let Some((fi_b, pi_b)) = ticad_model::wire_bond::locate_pad(b, &w.finger_pad) else { continue };
        let Some(&a) = pad_item.get(&(fi_a as u32, pi_a as u32)) else { continue };
        let Some(&c) = pad_item.get(&(fi_b as u32, pi_b as u32)) else { continue };
        let net = idx.items[a as usize].net;
        if net.is_none() || net != idx.items[c as usize].net {
            continue;
        }
        let Ok(k) = net_ids.binary_search(&net) else { continue };
        let Ok(li) = nets[k].1.binary_search(&a) else { continue };
        extra[k].push((li as u32, c));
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
    /// Nets with at least this many members (or contacts) use the parallel steps of the join and
    /// of the final pass.
    pub par_min: usize,
    /// Net-less items whose contacts with netted items are computed (with `reverse`).
    pub netless: &'a [u32],
    /// The touching pairs found by the GPU stage for a full rebuild (forward contacts only).
    pub touch: Option<&'a PairTable>,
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
    run_in(b, idx, scope, &NoCtx).expect("no job to cancel")
}

pub(crate) fn run_in(b: &Board, idx: &CopperIndex, scope: &Scope, ctx: &dyn TaskCtx) -> Result<Joined, Cancelled> {
    let dirs: &[Dir] = if scope.reverse { &[Dir::Forward, Dir::Reverse] } else { &[Dir::Forward] };
    let (nets, net_ids, units, net_units) = if ctx.scheduled() {
        const BUCKETS: usize = 64;
        let item_ranges: Vec<std::ops::Range<usize>> = (0..idx.items.len()).step_by(16384).map(|s| s..(s + 16384).min(idx.items.len())).collect();
        let chunk_buckets = par_items(&item_ranges, ctx, |_, r, _| {
            let mut out = vec![Vec::<(u32, u32)>::new(); BUCKETS];
            for i in r.clone() {
                let net = idx.items[i].net.0;
                if net != 0 {
                    out[(net as usize) & (BUCKETS - 1)].push((net, i as u32));
                }
            }
            out
        })?;
        let bucket_ids: Vec<usize> = (0..BUCKETS).collect();
        let bucket_nets = par_items(&bucket_ids, ctx, |_, &bk, _| {
            let total: usize = chunk_buckets.iter().map(|c| c[bk].len()).sum();
            let mut pairs = Vec::with_capacity(total);
            for c in &chunk_buckets {
                pairs.extend_from_slice(&c[bk]);
            }
            pairs.sort_unstable();
            let mut out: Vec<(NetId, Vec<u32>)> = Vec::new();
            let mut at = 0;
            while at < pairs.len() {
                let k = pairs[at].0;
                let end = at + pairs[at..].iter().take_while(|p| p.0 == k).count();
                if scope.nets.is_none_or(|s| s.contains(&NetId(k))) {
                    out.push((NetId(k), pairs[at..end].iter().map(|p| p.1).collect()));
                }
                at = end;
            }
            out
        })?;
        let (nets, net_ids, big_nets) = one_task(ctx, move || {
            let mut nets: Vec<(NetId, Vec<u32>)> = bucket_nets.into_iter().flatten().collect();
            nets.sort_unstable_by_key(|(n, _)| *n);
            let net_ids: Vec<NetId> = nets.iter().map(|(n, _)| *n).collect();
            let big_nets: Vec<usize> = (0..nets.len()).filter(|&k| nets[k].1.len() >= scope.split_min).collect();
            (nets, net_ids, big_nets)
        })?;
        let big_units = par_items(&big_nets, ctx, |_, &k, _| {
            let members = &nets[k].1;
            let mut by_layer: Vec<Vec<u32>> = vec![Vec::new(); 128];
            for (li, &i) in members.iter().enumerate() {
                for l in idx.items[i as usize].layers.iter() {
                    by_layer[l.0 as usize].push(li as u32);
                }
            }
            let mut out = Vec::new();
            for (l_idx, lis) in by_layer.into_iter().enumerate() {
                if lis.is_empty() {
                    continue;
                }
                let filter = LayerSet::single(LayerId(l_idx as u8));
                for chunk in lis.chunks(UNIT_MEMBERS) {
                    out.push(Unit { net: k, filter, lis: chunk.to_vec() });
                }
            }
            out
        })?;
        let net_lens: Vec<usize> = nets.iter().map(|(_, m)| m.len()).collect();
        let (units, net_units) = one_task(ctx, move || {
            let mut big_iter = big_units.into_iter();
            let mut units: Vec<Unit> = Vec::new();
            let mut net_units: Vec<std::ops::Range<usize>> = Vec::with_capacity(net_lens.len());
            for (k, len) in net_lens.into_iter().enumerate() {
                let start = units.len();
                if len < scope.split_min {
                    units.push(Unit { net: k, filter: LayerSet(u128::MAX), lis: (0..len as u32).collect() });
                } else {
                    units.extend(big_iter.next().expect("one unit list per big net"));
                }
                net_units.push(start..units.len());
            }
            (units, net_units)
        })?;
        (nets, net_ids, units, net_units)
    } else {
        // The nets in NetId order, each with its items in index order (one linear pass).
        let mut pairs: Vec<(u32, u32)> = idx.items.par_iter().enumerate().filter_map(|(i, it)| (it.net.0 != 0).then_some((it.net.0, i as u32))).collect();
        pairs.par_sort_unstable();
        let mut nets: Vec<(NetId, Vec<u32>)> = Vec::new();
        let mut at = 0;
        while at < pairs.len() {
            let k = pairs[at].0;
            let end = at + pairs[at..].iter().take_while(|p| p.0 == k).count();
            if scope.nets.is_none_or(|s| s.contains(&NetId(k))) {
                nets.push((NetId(k), pairs[at..end].iter().map(|p| p.1).collect()));
            }
            at = end;
        }
        let net_ids: Vec<NetId> = nets.iter().map(|(n, _)| *n).collect();

        // Contact tasks: one per net, or one per (net, layer) for a net of at least `scope.split_min` items.
        let mut units: Vec<Unit> = Vec::new();
        let mut net_units: Vec<std::ops::Range<usize>> = Vec::with_capacity(nets.len());
        for (k, (_, members)) in nets.iter().enumerate() {
            let start = units.len();
            if members.len() < scope.split_min {
                units.push(Unit { net: k, filter: LayerSet(u128::MAX), lis: (0..members.len() as u32).collect() });
            } else {
                // The members on each layer, one task per layer present, in ascending layer order.
                let present = members.iter().fold(0u128, |acc, &i| acc | idx.items[i as usize].layers.0);
                let layers: Vec<LayerId> = LayerSet(present).iter().collect();
                let by_layer: Vec<(LayerId, Vec<u32>)> = layers
                    .into_par_iter()
                    .map(|l| (l, members.iter().enumerate().filter(|&(_, &i)| idx.items[i as usize].layers.contains(l)).map(|(li, _)| li as u32).collect()))
                    .collect();
                // A layer of a big net is cut into chunks of members, in member order: the units of a
                // layer come one after the other, so a member's contacts keep their order (T1.153: one
                // task per layer left a few long tasks at the end of the pool's work).
                for (l, lis) in &by_layer {
                    for chunk in lis.chunks(UNIT_MEMBERS) {
                        units.push(Unit { net: k, filter: LayerSet::single(*l), lis: chunk.to_vec() });
                    }
                }
            }
            net_units.push(start..units.len());
        }
        (nets, net_ids, units, net_units)
    };
    let unit_out = par_items(&units, ctx, |_, u, _| unit_contacts(idx, &nets[u.net].1, u, dirs, scope.touch))?;

    // Contacts of the net-less items with the netted items (reverse runs only). Each is routed to
    // its netted member's net when that net is joined; the pair of nets is recorded either way.
    let found = if scope.reverse {
        par_items(scope.netless, ctx, |_, &x, _| contacts_of(idx, x as usize, LayerSet(u128::MAX), Dir::Reverse, None))?
    } else {
        Vec::new()
    };
    let (adjacency, extra) = one_task(ctx, || {
        let mut adjacency: BTreeSet<(NetId, NetId)> = BTreeSet::new();
        let mut extra: Vec<Vec<(u32, u32)>> = vec![Vec::new(); nets.len()];
        if scope.reverse {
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
        wire_bond_contacts(b, idx, &nets, &mut extra);
        (adjacency, extra)
    })?;

    // Per-net joins.
    let scheduled = ctx.scheduled();
    let outs = par_items(&nets, ctx, |k, (net, members), _| net_join(idx, *net, members, &unit_out[net_units[k].clone()], &extra[k], scope.par_min, scheduled))?;

    let (adjacency, tie, class_padded) = one_task(ctx, || {
        let mut adjacency = adjacency;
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
        (adjacency, tie, class_padded)
    })?;

    // Labels, dangling items and ratsnest: small nets run one task per net; big nets split via `ctx`.
    let fins: Vec<NetFinal> = if ctx.scheduled() {
        let small: Vec<usize> = (0..nets.len()).filter(|&k| nets[k].1.len() < scope.par_min).collect();
        let small_fins = par_items(&small, ctx, |_, &k, _| {
            let (net, members) = &nets[k];
            net_final(b, idx, *net, members, &outs[k], &tie, &class_padded, scope.par_min)
        })?;
        let mut out: Vec<Option<NetFinal>> = (0..nets.len()).map(|_| None).collect();
        for (k, f) in small.into_iter().zip(small_fins) {
            out[k] = Some(f);
        }
        for k in 0..nets.len() {
            if out[k].is_none() {
                let (net, members) = &nets[k];
                out[k] = Some(net_final_in(b, idx, *net, members, &outs[k], &tie, &class_padded, scope.par_min, ctx)?);
            }
        }
        out.into_iter().map(|o| o.expect("every net finished")).collect()
    } else {
        par_items(&nets, ctx, |k, (net, members), _| net_final(b, idx, *net, members, &outs[k], &tie, &class_padded, scope.par_min))?
    };

    one_task(ctx, move || {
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
    })
}

pub fn compute(b: &Board, idx: &CopperIndex) -> Connectivity {
    compute_with_split(b, idx, SPLIT_MIN_ITEMS)
}

/// [`compute`] whose tasks run through `ctx` (T1.158).
pub fn compute_in(b: &Board, idx: &CopperIndex, ctx: &dyn TaskCtx) -> Result<Connectivity, Cancelled> {
    compute_in_with_limits(b, idx, SPLIT_MIN_ITEMS, PAR_NET_MIN, ctx)
}

/// [`compute_with_limits`] whose tasks run through `ctx` (T1.158).
pub fn compute_in_with_limits(b: &Board, idx: &CopperIndex, split_min: usize, par_min: usize, ctx: &dyn TaskCtx) -> Result<Connectivity, Cancelled> {
    compute_in_touch(b, idx, split_min, par_min, None, ctx)
}

/// [`compute_in_with_limits`] with the touching pairs of a GPU stage, when there are any.
fn compute_in_touch(b: &Board, idx: &CopperIndex, split_min: usize, par_min: usize, touch: Option<&PairTable>, ctx: &dyn TaskCtx) -> Result<Connectivity, Cancelled> {
    let j = run_in(b, idx, &Scope { nets: None, reverse: false, netless: &[], split_min, par_min, touch }, ctx)?;
    one_task(ctx, move || {
        let n = idx.items.len();
        let mut cluster: Vec<u32> = (0..n as u32).collect();
        let total_rats: usize = j.nets.iter().map(|(_, _, f)| f.ratsnest.len()).sum();
        let total_dang: usize = j.nets.iter().map(|(_, _, f)| f.dangling.len()).sum::<usize>() + j.netless_dangling.len();
        let mut ratsnest = Vec::with_capacity(total_rats);
        let mut dangling = Vec::with_capacity(total_dang);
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
        if ctx.scheduled() {
            dangling.sort_unstable();
        } else {
            dangling.par_sort_unstable();
        }
        let item_layers = unused_layers::compute_item_layers(b, idx);
        let memo = update::Memo::of(b, idx, j.adjacency);
        Connectivity { cluster, ratsnest, dangling, item_layers, memo }
    })
}

/// Ratsnest edges of `b`, running its tasks through `ctx` (T1.158).
pub fn ratsnest_in(b: &Board, idx: &CopperIndex, ctx: &dyn TaskCtx) -> Result<Vec<RatsnestEdge>, Cancelled> {
    let j = run_in(b, idx, &Scope { nets: None, reverse: false, netless: &[], split_min: SPLIT_MIN_ITEMS, par_min: PAR_NET_MIN, touch: None }, ctx)?;
    one_task(ctx, move || {
        let total: usize = j.nets.iter().map(|(_, _, f)| f.ratsnest.len()).sum();
        let mut ratsnest = Vec::with_capacity(total);
        for (_, _, f) in j.nets {
            ratsnest.extend(f.ratsnest);
        }
        ratsnest
    })
}

/// [`compute`] with the item count from which a net is split by layer given explicitly. The
/// result does not depend on the threshold; tests compare thresholds to check that.
pub fn compute_with_split(b: &Board, idx: &CopperIndex, split_min: usize) -> Connectivity {
    compute_with_limits(b, idx, split_min, PAR_NET_MIN)
}

/// [`compute_with_split`] with the size from which a net uses the parallel steps of its join and
/// final pass given as well. The result depends on neither; tests compare the two paths.
pub fn compute_with_limits(b: &Board, idx: &CopperIndex, split_min: usize, par_min: usize) -> Connectivity {
    compute_touch(b, idx, split_min, par_min, None)
}

/// [`compute_with_limits`] with the touching pairs of a GPU stage, when there are any.
fn compute_touch(b: &Board, idx: &CopperIndex, split_min: usize, par_min: usize, touch: Option<&PairTable>) -> Connectivity {
    let j = run(b, idx, &Scope { nets: None, reverse: false, netless: &[], split_min, par_min, touch });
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
    dangling.par_sort_unstable();
    let item_layers = unused_layers::compute_item_layers(b, idx);
    let memo = update::Memo::of(b, idx, j.adjacency);
    Connectivity { cluster, ratsnest, dangling, item_layers, memo }
}

/// [`compute`] with the touching-pair stage routed through `dispatch`: on a board the dispatch
/// sends to the GPU, the GPU finds the candidate pairs and the CPU confirms them; otherwise this
/// is [`compute`]. The result, cluster labels and ratsnest edges included, is the same either way
/// (REQ_UI_297).
pub fn compute_dispatch(b: &Board, idx: &CopperIndex, dispatch: &ticad_gpu::Dispatch) -> Connectivity {
    let touch = gpu_stage::touch_table(idx, dispatch);
    compute_touch(b, idx, SPLIT_MIN_ITEMS, PAR_NET_MIN, touch.as_ref())
}

/// [`compute_dispatch`] whose tasks run through `ctx`, as [`compute_in`] is for [`compute`].
pub fn compute_in_dispatch(b: &Board, idx: &CopperIndex, ctx: &dyn TaskCtx, dispatch: &ticad_gpu::Dispatch) -> Result<Connectivity, Cancelled> {
    let touch = gpu_stage::touch_table(idx, dispatch);
    compute_in_touch(b, idx, SPLIT_MIN_ITEMS, PAR_NET_MIN, touch.as_ref(), ctx)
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
    use super::mst::{mst_edges, mst_naive};
    use super::*;

    /// `n` clusters of one to three anchors at pseudo-random points of a coarse grid (so that many
    /// distances tie), from a fixed seed.
    fn clusters(n: usize, seed: u64, grid: i64) -> Vec<Vec<(Point, ItemRef)>> {
        let mut s = seed;
        let mut next = move |m: i64| {
            s = s.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            ((s >> 33) as i64) % m
        };
        (0..n)
            .map(|i| (0..1 + next(3)).map(|_| (Point::new(next(grid) * 1000, next(grid) * 1000), ItemRef::Track(i as u32))).collect())
            .collect()
    }

    // The tree search must give the textbook loop's edges, ties included (same endpoints and
    // order), on spread points and on a coarse grid full of equal distances.
    #[test]
    fn mst_equals_the_textbook_prim() {
        for (n, seed, grid) in (1..=6u64).flat_map(|s| [(300usize, s, 1000i64), (500, s, 12), (800, s, 40), (400, s, 6), (260, s, 30)]) {
            let cl = clusters(n, seed, grid);
            let refs: Vec<&Vec<(Point, ItemRef)>> = cl.iter().collect();
            let fast = mst_edges(NetId(1), &refs);
            assert_eq!(fast.len(), n - 1);
            let four = rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap().install(|| mst_edges(NetId(1), &refs));
            assert_eq!(fast, four, "n {n} seed {seed} grid {grid}: one and four threads differ");
            assert_eq!(fast, mst_naive(NetId(1), &refs), "n {n} seed {seed} grid {grid}");
        }
    }
}
