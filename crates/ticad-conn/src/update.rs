//! Incremental connectivity (ARCH_CONN_001, REQ_RTE_135): [`Connectivity::update`] recomputes the
//! nets a change touched, and every net that a contact joins to them, and reuses the rest of the
//! previous value. It is the join of [`crate::compute`] applied to fewer nets, through the same
//! code (`crate::run`), so it gives what a full rebuild gives.
//!
//! The previous value is mapped onto the new index by a key per item taken from the item's uuid
//! (the index numbering changes when items are added or removed). The nets joined by a contact
//! with a net-less item are recomputed with it, as are the net-less items themselves, which
//! follows the tie classes exactly.

use crate::{pair, run, Connectivity, Scope, PAR_NET_MIN, SPLIT_MIN_ITEMS};
use rayon::prelude::*;
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::{Board, NetId};

/// What an update reads from the value it extends: a key and a net per index item, and the pairs
/// of nets joined by a contact (`NetId::NONE` for a net-less item), each pair ordered.
pub(crate) struct Memo {
    keys: Vec<(u64, NetId)>,
    /// The index reference of each item (ratsnest edges name items by position in the board).
    refs: Vec<ItemRef>,
    ties: BTreeSet<(NetId, NetId)>,
}

impl Memo {
    /// The memo of a value computed from `idx` (the board `b`) with the joins `ties`.
    pub(crate) fn of(b: &Board, idx: &CopperIndex, ties: BTreeSet<(NetId, NetId)>) -> Memo {
        // Chunked parallel pass over every index item (T1.153, T3.197).
        let (keys, refs): (Vec<(u64, NetId)>, Vec<ItemRef>) = idx
            .items
            .par_iter()
            .with_min_len(1024)
            .map(|it| ((item_key(b, it.item), it.net), it.item))
            .unzip();
        Memo { keys, refs, ties }
    }
}

/// A key for an index item that does not change when other items are added or removed: the kind
/// and the uuid of the item itself, or for a pad or footprint graphic the uuid of its footprint
/// and of the item. Pads and graphics are not named by their position, which shifts when an
/// earlier sibling is removed. Empty or duplicate uuids make keys collide; [`Connectivity::update`]
/// detects a collision and falls back to a full computation.
fn item_key(b: &Board, it: ItemRef) -> u64 {
    let mut h = DefaultHasher::new();
    match it {
        ItemRef::Track(i) => (1u8, b.tracks.nth(i as usize).map(|t| t.uuid.as_str())).hash(&mut h),
        ItemRef::Via(i) => (2u8, b.vias.nth(i as usize).map(|v| v.uuid.as_str())).hash(&mut h),
        ItemRef::Pad { fp, pad } => {
            let f = b.footprints.nth(fp as usize);
            (3u8, f.map(|f| f.uuid.as_str()), f.and_then(|f| f.pads.get(pad as usize)).map(|p| p.uuid.as_str())).hash(&mut h)
        }
        ItemRef::ZoneFill { zone, fill } => (4u8, b.zones.nth(zone as usize).map(|z| z.uuid.as_str()), fill).hash(&mut h),
        ItemRef::Graphic(i) => (5u8, b.graphics.nth(i as usize).map(|g| g.uuid.as_str())).hash(&mut h),
        ItemRef::FpGraphic { fp, idx } => {
            let f = b.footprints.nth(fp as usize);
            (6u8, f.map(|f| f.uuid.as_str()), f.and_then(|f| f.graphics.get(idx as usize)).map(|g| g.uuid.as_str())).hash(&mut h)
        }
        ItemRef::Text(i) => (7u8, b.texts.nth(i as usize).map(|t| t.uuid.as_str())).hash(&mut h),
        ItemRef::Barcode(i) => (8u8, b.barcodes.nth(i as usize).map(|c| c.uuid.as_str())).hash(&mut h),
        ItemRef::FpBarcode { fp, idx } => {
            let f = b.footprints.nth(fp as usize);
            (9u8, f.map(|f| f.uuid.as_str()), f.and_then(|f| f.barcodes.get(idx as usize)).map(|c| c.uuid.as_str())).hash(&mut h)
        }
        ItemRef::Footprint(fp) => (10u8, b.footprints.nth(fp as usize).map(|f| f.uuid.as_str())).hash(&mut h),
    }
    h.finish()
}

/// Adds the nets joined to a net in `s` by the previous value, and every net joined to a net-less
/// item (those are always recomputed together with it). Repeats until nothing is added.
fn close(ties: &BTreeSet<(NetId, NetId)>, s: &mut BTreeSet<NetId>) {
    loop {
        let before = s.len();
        for &(a, c) in ties {
            // A pair with a net-less item (`NetId::NONE` sorts first) seeds its netted side.
            if a.is_none() {
                s.insert(c);
                continue;
            }
            if s.contains(&a) {
                s.insert(c);
            }
            if s.contains(&c) {
                s.insert(a);
            }
        }
        if s.len() == before {
            break;
        }
    }
}

/// The index, in the new board, of the item that old index `o` stands for. None unless the item
/// is still there under the same key and with the same net.
fn new_index(new_at: &HashMap<u64, u32>, keys: &[(u64, NetId)], old_keys: &[(u64, NetId)], o: usize) -> Option<usize> {
    let (key, net) = old_keys[o];
    let n = *new_at.get(&key)? as usize;
    (keys[n].1 == net).then_some(n)
}

/// The index, in the previous value, of the item that new index `i` stands for. None unless the
/// key is there under the same net.
fn old_index(old_at: &HashMap<u64, u32>, old_keys: &[(u64, NetId)], key: u64, net: NetId) -> Option<usize> {
    let o = *old_at.get(&key)? as usize;
    (old_keys[o].1 == net).then_some(o)
}

/// The reference, in the new index, of the item that an old reference named.
fn remap(old_ref_at: &HashMap<ItemRef, u32>, new_at: &HashMap<u64, u32>, keys: &[(u64, NetId)], old_keys: &[(u64, NetId)], idx: &CopperIndex, r: ItemRef) -> Option<ItemRef> {
    let old = *old_ref_at.get(&r)? as usize;
    let new = new_index(new_at, keys, old_keys, old)?;
    Some(idx.items[new].item)
}

impl Connectivity {
    /// The connectivity of `b` after a change, given this value is the connectivity of the board
    /// before the change and `idx` is the index of the board after it.
    ///
    /// `touched` is the set of nets the change may have altered, as [`NetId`]s: the nets of the
    /// items it added, removed or modified, before and after the change, and the nets of the
    /// other copper it may join (the `ChangeSet.nets` names of the commit, resolved to NetIds,
    /// including the nets of removed items). The caller builds it; it is passed as NetIds rather
    /// than as a `ChangeSet` because `ChangeSet` lives in `ticad-core`, which depends on this
    /// crate. A change to a whole board is not an update: use [`crate::compute`]. Nets that are
    /// not touched keep their clusters (by membership), ratsnest and dangling items; the result
    /// equals `compute(b, idx)` up to the cluster labels.
    pub fn update(&self, b: &Board, idx: &CopperIndex, touched: &[NetId]) -> Connectivity {
        match self.try_update(b, idx, touched) {
            Some(c) => c,
            // The previous value does not map onto this board: item keys collide (empty or
            // duplicate uuids), or an item of an untouched net was added, removed or moved to
            // another net. The full computation is the answer. A net that was missed without
            // any such change is not detected here: a change to an untouched net's geometry
            // then gives a stale result, so the caller's touched set must be complete.
            None => crate::compute(b, idx),
        }
    }

    fn try_update(&self, b: &Board, idx: &CopperIndex, touched: &[NetId]) -> Option<Connectivity> {
        let n = idx.items.len();
        // The previous value's labels and keys describe the same items; the index may have grown or shrunk.
        if self.cluster.len() != self.memo.keys.len() {
            return None;
        }
        let keys: Vec<(u64, NetId)> = idx.items.iter().map(|it| (item_key(b, it.item), it.net)).collect();
        let new_at: HashMap<u64, u32> = keys.iter().enumerate().map(|(i, k)| (k.0, i as u32)).collect();
        let old_at: HashMap<u64, u32> = self.memo.keys.iter().enumerate().map(|(i, k)| (k.0, i as u32)).collect();
        // A key names one item only when no two items share it; a collision would map an untouched
        // item to the wrong old one.
        if new_at.len() != n || old_at.len() != self.memo.keys.len() {
            return None;
        }
        let old_ref_at: HashMap<ItemRef, u32> = self.memo.refs.iter().enumerate().map(|(i, r)| (*r, i as u32)).collect();
        let netless: Vec<u32> = (0..n as u32).filter(|&i| idx.items[i as usize].net.is_none() && !idx.items[i as usize].hole_only).collect();

        // The nets to join, closed under the previous value's joins; then the run's own joins,
        // until the run finds no net it does not join yet.
        let mut s: BTreeSet<NetId> = touched.iter().copied().filter(|n| !n.is_none()).collect();
        let joined = loop {
            close(&self.memo.ties, &mut s);
            let j = run(b, idx, &Scope { nets: Some(&s), reverse: true, netless: &netless, split_min: SPLIT_MIN_ITEMS, par_min: PAR_NET_MIN, touch: None });
            let before = s.len();
            for &(a, c) in &j.adjacency {
                for x in [a, c] {
                    if !x.is_none() {
                        s.insert(x);
                    }
                }
            }
            if s.len() == before {
                break j;
            }
        };

        // Every untouched net's items must pair up with the previous value's: the same count here
        // (a removed item of an untouched net shows as a missing pair). The pairing itself is
        // checked item by item below, by key and net.
        let untouched = |net: &NetId| !net.is_none() && !s.contains(net);
        if self.memo.keys.iter().filter(|k| untouched(&k.1)).count() != keys.iter().filter(|k| untouched(&k.1)).count() {
            return None;
        }

        // Clusters: a net not joined keeps the previous labels, mapped to the new numbering; the
        // joined nets and the net-less items take the run's labels.
        let mut cluster: Vec<u32> = (0..n as u32).collect();
        for (i, &(key, net)) in keys.iter().enumerate() {
            if net.is_none() || s.contains(&net) {
                continue;
            }
            let o = old_index(&old_at, &self.memo.keys, key, net)?;
            cluster[i] = new_index(&new_at, &keys, &self.memo.keys, self.cluster[o] as usize)? as u32;
        }
        for (_, members, f) in &joined.nets {
            for (&i, &l) in members.iter().zip(&f.labels) {
                cluster[i as usize] = l;
            }
        }
        for (&t, &f) in &joined.tie {
            if idx.items[t as usize].net.is_none() {
                cluster[t as usize] = f;
            }
        }

        // Dangling items: the untouched nets' from the previous value, the rest from the run.
        let mut dangling = Vec::new();
        for &p in &self.dangling {
            let (_, net) = self.memo.keys[p as usize];
            if net.is_none() || s.contains(&net) {
                continue;
            }
            dangling.push(new_index(&new_at, &keys, &self.memo.keys, p as usize)? as u32);
        }
        for (_, _, f) in &joined.nets {
            dangling.extend(f.dangling.iter().copied());
        }
        dangling.extend(joined.netless_dangling.iter().copied());
        dangling.sort_unstable();

        // Ratsnest: the untouched nets' edges from the previous value and the joined nets' from the
        // run, in net order (a stable sort keeps each net's edges in their order).
        let mut ratsnest = Vec::with_capacity(self.ratsnest.len());
        for e in self.ratsnest.iter().filter(|e| !s.contains(&e.net)) {
            let mut e = e.clone();
            e.a_item = remap(&old_ref_at, &new_at, &keys, &self.memo.keys, idx, e.a_item)?;
            e.b_item = remap(&old_ref_at, &new_at, &keys, &self.memo.keys, idx, e.b_item)?;
            ratsnest.push(e);
        }
        for (_, _, f) in joined.nets {
            ratsnest.extend(f.ratsnest);
        }
        ratsnest.sort_by_key(|e| e.net);

        // Joins: the run's, and the previous ones between untouched nets (which are unchanged).
        let mut ties = joined.adjacency;
        for &(a, c) in &self.memo.ties {
            if !s.contains(&a) && !s.contains(&c) {
                ties.insert(pair(a, c));
            }
        }
        let item_layers = crate::unused_layers::compute_item_layers(b, idx);
        Some(Connectivity { cluster, ratsnest, dangling, item_layers, memo: Memo { keys, refs: idx.items.iter().map(|it| it.item).collect(), ties } })
    }
}
