//! Persistent chunked item store (ARCH_CORE_008, ARCH_MODEL_001).
//!
//! Items live in chunks of [`CHUNK`] slots; each item is itself behind an `Arc`, and the chunk
//! list (the spine) is behind an `Arc`. Cloning a [`Store`] is therefore O(1) and shares
//! everything. Mutating one item through [`Store::get_mut`] clones the spine (one pointer per
//! chunk), the chunk that holds the item (one pointer per slot) and only that item, so a version
//! costs a few kilobytes per changed item, however large its chunks. Every other chunk and item
//! stays shared with older versions. There is no interior mutability: a version that is reachable
//! by a reader never changes, and memory is freed when the last version holding it drops.
//!
//! Each item gets a dense [`ItemId`] (its slot number, in insertion order). Removing an item
//! leaves an empty slot so the ids of the other items stay valid; iteration skips empty slots
//! and visits items in insertion order, identically in every clone. A chunk whose items are all
//! removed releases its allocation (the slot numbers stay reserved).
//!
//! The UUID index and the secondary key index (a footprint's reference designator, see
//! [`HasUuid::key`]) are persistent too: each is split into [`INDEX_SHARDS`] hash shards, each
//! behind an `Arc`, so inserting or removing one key copies one shard (and a fixed-size pointer
//! table), never the whole map.
//!
//! Positional indexing (`store[n]`) and `iter` agree: `n` counts live items only, so the `Vec`
//! idiom `for i in 0..s.len() { s[i] }` visits every item even after removals. It costs
//! O(chunks + CHUNK) once anything has been removed. `Index<ItemId>` is the O(1) lookup by id.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::ops::{Index, IndexMut};
use std::sync::Arc;

/// Items per chunk. A chunk is copied as one array of pointers when it is written (see the module
/// docs), so chunks of a few hundred slots keep the spine short on 200k-track boards while a copy
/// costs about 2 kB.
pub const CHUNK: usize = 256;

/// Number of hash shards in the UUID index.
pub const INDEX_SHARDS: usize = 1024;

/// Dense identifier of an item inside one [`Store`]: its slot number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemId(pub u32);

impl ItemId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// Items that carry a UUID the store can index.
pub trait HasUuid {
    fn uuid(&self) -> &str;

    /// A second, non-unique-by-contract name the store indexes (a footprint's reference). Empty
    /// means not indexed. The key may only change through [`Store::replace`] or
    /// [`Store::restore`]-style whole-item writes, never through [`Store::get_mut`] or
    /// [`Store::iter_mut`].
    fn key(&self) -> &str {
        ""
    }
}

#[derive(Clone, Debug)]
struct Chunk<T> {
    /// Slots of this chunk; empty (no allocation) once every item is removed, and possibly
    /// shorter than the slot range it covers (missing slots read as removed).
    items: Vec<Option<Arc<T>>>,
    live: usize,
}

impl<T> Chunk<T> {
    fn get(&self, off: usize) -> Option<&T> {
        self.items.get(off).and_then(|s| s.as_deref())
    }
}

/// The item out of its `Arc`: moved when this version is its only holder, else cloned.
fn unshare<T: Clone>(a: Arc<T>) -> T {
    Arc::try_unwrap(a).unwrap_or_else(|a| T::clone(&a))
}

type ShardMap = HashMap<String, ItemId>;

/// Persistent name index (UUID or key): a fixed table of shards, each behind an `Arc`.
#[derive(Clone, Debug)]
struct NameIndex {
    shards: Arc<Vec<Arc<ShardMap>>>,
}

impl NameIndex {
    fn new() -> Self {
        let empty = Arc::new(ShardMap::new());
        NameIndex { shards: Arc::new(vec![empty; INDEX_SHARDS]) }
    }

    fn shard_of(name: &str) -> usize {
        let mut h = DefaultHasher::new();
        name.hash(&mut h);
        (h.finish() as usize) % INDEX_SHARDS
    }

    fn get(&self, name: &str) -> Option<ItemId> {
        self.shards[Self::shard_of(name)].get(name).copied()
    }

    fn shard_mut(&mut self, name: &str) -> &mut ShardMap {
        let shards = Arc::make_mut(&mut self.shards);
        Arc::make_mut(&mut shards[Self::shard_of(name)])
    }

    /// Points `name` at `id` unless it already has an entry (the first item keeps the name).
    fn add(&mut self, name: &str, id: ItemId) {
        if !name.is_empty() {
            self.shard_mut(name).entry(name.to_string()).or_insert(id);
        }
    }

    /// Points `name` at `id`, whatever it pointed at before.
    fn set(&mut self, name: &str, id: ItemId) {
        self.shard_mut(name).insert(name.to_string(), id);
    }

    /// Drops `name` if it points at `id`.
    fn remove(&mut self, name: &str, id: ItemId) {
        if self.get(name) == Some(id) {
            self.shard_mut(name).remove(name);
        }
    }
}

/// Prints the items in iteration order, like a `Vec` (slot bookkeeping and sharing are internal).
impl<T: std::fmt::Debug> std::fmt::Debug for Store<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

/// Two stores are equal when they hold equal items in the same iteration order (slot ids and
/// sharing are not compared).
impl<T: PartialEq> PartialEq for Store<T> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

#[derive(Clone)]
pub struct Store<T> {
    spine: Arc<Vec<Arc<Chunk<T>>>>,
    /// Number of slots used (live or removed).
    slots: usize,
    live: usize,
    by_uuid: NameIndex,
    by_key: NameIndex,
    /// For each uuid held by more than one live item: how many of those items are not the indexed
    /// one. When the indexed item goes, the uuid is pointed at one of them (see `index_remove`).
    dup_uuid: HashMap<String, usize>,
}

impl<T> Default for Store<T> {
    fn default() -> Self {
        Store { spine: Arc::new(Vec::new()), slots: 0, live: 0, by_uuid: NameIndex::new(), by_key: NameIndex::new(), dup_uuid: HashMap::new() }
    }
}

impl<T> Store<T> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.live
    }

    pub fn is_empty(&self) -> bool {
        self.live == 0
    }

    /// Removes every item. Versions that share the old chunks are not affected.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Items whose `Arc` differs between `self` and `other` (added, removed, or modified).
    pub fn diff_items<'a>(&'a self, other: &'a Self) -> Vec<&'a T> {
        if Arc::ptr_eq(&self.spine, &other.spine) {
            return Vec::new();
        }
        let mut out = Vec::new();
        let n = self.spine.len().max(other.spine.len());
        for ci in 0..n {
            match (self.spine.get(ci), other.spine.get(ci)) {
                (Some(a), Some(b)) if Arc::ptr_eq(a, b) => {}
                (Some(a), Some(b)) => {
                    let m = a.items.len().max(b.items.len());
                    for si in 0..m {
                        match (
                            a.items.get(si).and_then(|x| x.as_ref()),
                            b.items.get(si).and_then(|x| x.as_ref()),
                        ) {
                            (Some(x), Some(y)) if Arc::ptr_eq(x, y) => {}
                            (x, y) => {
                                if let Some(v) = x {
                                    out.push(v.as_ref());
                                }
                                if let Some(v) = y {
                                    out.push(v.as_ref());
                                }
                            }
                        }
                    }
                }
                (Some(a), None) => out.extend(a.items.iter().filter_map(|x| x.as_deref())),
                (None, Some(b)) => out.extend(b.items.iter().filter_map(|x| x.as_deref())),
                (None, None) => {}
            }
        }
        out
    }

    pub fn get(&self, id: ItemId) -> Option<&T> {
        let i = id.index();
        if i >= self.slots {
            return None;
        }
        self.spine[i / CHUNK].get(i % CHUNK)
    }

    /// The `n`-th live item in insertion order (what `iter().nth(n)` returns).
    pub fn nth(&self, n: usize) -> Option<&T> {
        if n >= self.live {
            return None;
        }
        if self.live == self.slots {
            return self.spine[n / CHUNK].get(n % CHUNK);
        }
        let mut rest = n;
        for c in self.spine.iter() {
            if rest < c.live {
                return c.items.iter().flatten().nth(rest).map(|a| &**a);
            }
            rest -= c.live;
        }
        None
    }

    /// The id of the `n`-th live item in insertion order. O(1) while no slot has been removed,
    /// otherwise O(chunks + CHUNK). Positional access (`store[n]`, `nth`) has the same cost:
    /// hot loops over a store that has had removals should iterate with `iter_ids` and keep
    /// ids instead of positions (follow-up before the 200k-track targets).
    pub fn id_at(&self, n: usize) -> Option<ItemId> {
        if n >= self.live {
            return None;
        }
        if self.live == self.slots {
            return Some(ItemId(u32::try_from(n).expect("slot fits u32")));
        }
        let mut rest = n;
        for (ci, c) in self.spine.iter().enumerate() {
            if rest < c.live {
                let o = c.items.iter().enumerate().filter(|(_, s)| s.is_some()).nth(rest)?.0;
                return Some(ItemId(u32::try_from(ci * CHUNK + o).expect("slot fits u32")));
            }
            rest -= c.live;
        }
        None
    }

    /// Items in insertion order.
    pub fn iter(&self) -> Iter<'_, T> {
        Iter { store: self, slot: 0, remaining: self.live }
    }

    /// Items with their ids, in insertion order.
    pub fn iter_ids(&self) -> impl Iterator<Item = (ItemId, &T)> {
        self.spine.iter().enumerate().flat_map(|(ci, c)| {
            c.items.iter().enumerate().filter_map(move |(o, s)| {
                s.as_deref().map(|t| (ItemId(u32::try_from(ci * CHUNK + o).expect("slot fits u32")), t))
            })
        })
    }

    /// Number of chunks that are the same allocation in both stores.
    pub fn shared_chunks(&self, other: &Store<T>) -> usize {
        self.spine.iter().zip(other.spine.iter()).filter(|(a, b)| Arc::ptr_eq(a, b)).count()
    }

    /// Number of UUID-index shards that are the same allocation in both stores.
    pub fn shared_index_shards(&self, other: &Store<T>) -> usize {
        self.by_uuid
            .shards
            .iter()
            .zip(other.by_uuid.shards.iter())
            .filter(|(a, b)| Arc::ptr_eq(a, b))
            .count()
    }

    pub fn chunk_count(&self) -> usize {
        self.spine.len()
    }

    /// Chunks that currently hold an allocation for their slots.
    pub fn allocated_chunks(&self) -> usize {
        self.spine.iter().filter(|c| c.items.capacity() > 0).count()
    }
}

impl<T: HasUuid> Store<T> {
    pub fn by_uuid(&self, uuid: &str) -> Option<ItemId> {
        self.by_uuid.get(uuid)
    }

    /// The first live item whose [`HasUuid::key`] is `key` (O(1); see [`HasUuid::key`]).
    pub fn by_key(&self, key: &str) -> Option<ItemId> {
        self.by_key.get(key)
    }

    /// Positional index (among live items, as `store[n]`) of the item in slot `id`.
    /// O(1) while no slot has been removed, otherwise O(chunks + CHUNK).
    pub fn position_of(&self, id: ItemId) -> Option<usize> {
        self.get(id)?;
        let i = id.index();
        if self.live == self.slots {
            return Some(i);
        }
        let ci = i / CHUNK;
        let before: usize = self.spine[..ci].iter().map(|c| c.live).sum();
        let within = self.spine[ci].items.iter().take(i % CHUNK).filter(|s| s.is_some()).count();
        Some(before + within)
    }
}

impl<T: Clone + HasUuid> Store<T> {
    /// Indexes the item. The uuid points at the lowest-numbered live copy, which is the first in
    /// iteration order; a copy that is not pointed at is counted in `dup_uuid`.
    fn index_add(&mut self, id: ItemId, item: &T) {
        let uuid = item.uuid();
        match self.by_uuid.get(uuid) {
            Some(other) if !uuid.is_empty() => {
                // One copy becomes uncounted-indexed and the other is counted: the total goes up by one.
                *self.dup_uuid.entry(uuid.to_string()).or_insert(0) += 1;
                if id < other {
                    self.by_uuid.set(uuid, id);
                }
            }
            _ => self.by_uuid.add(uuid, id),
        }
        self.by_key.add(item.key(), id);
    }

    /// Drops the item's index entries. If the item was the one the uuid points at and another live
    /// item holds the same uuid, the uuid now points at that item, so it stays findable.
    fn index_remove(&mut self, id: ItemId, item: &T) {
        let uuid = item.uuid();
        let indexed = self.by_uuid.get(uuid) == Some(id);
        match self.dup_uuid.get(uuid).copied() {
            Some(n) if !indexed => {
                self.dup_uuid.insert(uuid.to_string(), n - 1);
                if n == 1 {
                    self.dup_uuid.remove(uuid);
                }
            }
            Some(n) if indexed => {
                // One of the other copies becomes the indexed one; the rest stay counted.
                self.by_uuid.remove(uuid, id);
                let next = self.iter_ids().find(|(other, t)| *other != id && t.uuid() == uuid).map(|(other, _)| other);
                self.dup_uuid.remove(uuid);
                if let Some(next) = next {
                    self.by_uuid.add(uuid, next);
                    if n > 1 {
                        self.dup_uuid.insert(uuid.to_string(), n - 1);
                    }
                }
            }
            _ if indexed => self.by_uuid.remove(uuid, id),
            _ => {}
        }
        self.by_key.remove(item.key(), id);
    }

    /// Append an item; returns its id. Clones the spine, the last chunk and one index shard if
    /// shared. Panics if the store would need more than `u32::MAX` slots.
    ///
    /// UUIDs should be unique. If a live item already has this UUID, the index keeps pointing at
    /// the first item; the new one is stored but not findable by UUID until the first one goes.
    /// Removing the indexed item points the UUID at another live holder, so it stays findable.
    /// Empty UUIDs are not indexed.
    pub fn push(&mut self, item: T) -> ItemId {
        let id = ItemId(u32::try_from(self.slots).expect("store is full: more than u32::MAX slots"));
        self.index_add(id, &item);
        let spine = Arc::make_mut(&mut self.spine);
        let off = self.slots % CHUNK;
        if off == 0 {
            spine.push(Arc::new(Chunk { items: Vec::with_capacity(CHUNK), live: 0 }));
        }
        let c = Arc::make_mut(spine.last_mut().unwrap());
        if c.items.len() < off {
            // The chunk released its allocation after it emptied.
            c.items.reserve_exact(CHUNK);
            c.items.resize_with(off, || None);
        }
        c.items.push(Some(Arc::new(item)));
        c.live += 1;
        self.slots += 1;
        self.live += 1;
        id
    }

    /// Mutable access to one item. Clones the spine, the chunk holding the item (pointers only)
    /// and that item; nothing else. The caller must not change the item's UUID or key (the index
    /// would go stale).
    pub fn get_mut(&mut self, id: ItemId) -> Option<&mut T> {
        self.get(id)?;
        let i = id.index();
        let spine = Arc::make_mut(&mut self.spine);
        Arc::make_mut(&mut spine[i / CHUNK]).items[i % CHUNK].as_mut().map(|a| Arc::make_mut(a))
    }

    /// Replace the item in slot `id` in place (same id, same position in iteration order),
    /// updating the UUID index if the UUID changed. Returns the old item, or `None` (and drops
    /// `item`) if the slot is empty.
    pub fn replace(&mut self, id: ItemId, item: T) -> Option<T> {
        let old = self.get(id)?;
        if old.uuid() != item.uuid() || old.key() != item.key() {
            let old = old.clone();
            self.index_remove(id, &old);
            self.index_add(id, &item);
        }
        let i = id.index();
        let spine = Arc::make_mut(&mut self.spine);
        let slot = &mut Arc::make_mut(&mut spine[i / CHUNK]).items[i % CHUNK];
        slot.replace(Arc::new(item)).map(unshare)
    }

    /// Apply `f` to the chosen items only; clones just the chunks that hold them.
    pub fn for_each_mut(&mut self, ids: &[ItemId], mut f: impl FnMut(ItemId, &mut T)) {
        for &id in ids {
            if let Some(t) = self.get_mut(id) {
                f(id, t);
            }
        }
    }

    /// Mutable iteration over every item. This clones every shared non-empty chunk (and the
    /// spine); use [`Store::for_each_mut`] to touch only chosen items. As with
    /// [`Store::get_mut`], the caller must not change an item's UUID or key (the index would go
    /// stale).
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        Arc::make_mut(&mut self.spine)
            .iter_mut()
            .filter(|c| c.live > 0)
            .flat_map(|c| Arc::make_mut(c).items.iter_mut())
            .filter_map(|s| s.as_mut())
            .map(|a| Arc::make_mut(a))
    }

    /// Remove an item, returning it. Other ids stay valid. A chunk that becomes empty releases
    /// its allocation.
    pub fn remove(&mut self, id: ItemId) -> Option<T> {
        self.get(id)?;
        let i = id.index();
        let spine = Arc::make_mut(&mut self.spine);
        let c = Arc::make_mut(&mut spine[i / CHUNK]);
        let item = c.items[i % CHUNK].take()?;
        c.live -= 1;
        if c.live == 0 {
            c.items = Vec::new();
        }
        self.index_remove(id, &item);
        self.live -= 1;
        Some(unshare(item))
    }

    /// Put `item` back into the empty slot `id` (the inverse of [`Store::remove`]), so it keeps its
    /// id and its place in iteration order. Returns the item back if `id` was never allocated or
    /// the slot is occupied. UUID indexing is as for [`Store::push`].
    pub fn restore(&mut self, id: ItemId, item: T) -> Result<(), T> {
        let i = id.index();
        if i >= self.slots || self.get(id).is_some() {
            return Err(item);
        }
        self.index_add(id, &item);
        let spine = Arc::make_mut(&mut self.spine);
        let c = Arc::make_mut(&mut spine[i / CHUNK]);
        if c.items.len() <= i % CHUNK {
            // The chunk released its allocation after it emptied (or is the partly filled last chunk).
            let len = if i / CHUNK == (self.slots - 1) / CHUNK { (self.slots - 1) % CHUNK + 1 } else { CHUNK };
            c.items.reserve_exact(CHUNK);
            c.items.resize_with(len, || None);
        }
        c.items[i % CHUNK] = Some(Arc::new(item));
        c.live += 1;
        self.live += 1;
        Ok(())
    }

    /// Keep only items for which `f` is true. Only chunks that lose an item are cloned; if
    /// nothing is removed nothing is cloned.
    pub fn retain(&mut self, mut f: impl FnMut(&T) -> bool) {
        let drop: Vec<ItemId> = self.iter_ids().filter(|(_, t)| !f(t)).map(|(id, _)| id).collect();
        for id in drop {
            self.remove(id);
        }
    }
}

pub struct Iter<'a, T> {
    store: &'a Store<T>,
    slot: usize,
    remaining: usize,
}

impl<'a, T> Iterator for Iter<'a, T> {
    type Item = &'a T;
    fn next(&mut self) -> Option<&'a T> {
        while self.slot < self.store.slots {
            let i = self.slot;
            let c = &self.store.spine[i / CHUNK];
            if c.live == 0 {
                self.slot = (i / CHUNK + 1) * CHUNK;
                continue;
            }
            self.slot += 1;
            if let Some(t) = c.get(i % CHUNK) {
                self.remaining -= 1;
                return Some(t);
            }
        }
        None
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl<T> ExactSizeIterator for Iter<'_, T> {}

impl<'a, T> IntoIterator for &'a Store<T> {
    type Item = &'a T;
    type IntoIter = Iter<'a, T>;
    fn into_iter(self) -> Iter<'a, T> {
        self.iter()
    }
}

/// Indexes by position among the live items, like `Vec`: `store[n]` is the `n`-th item of
/// `iter()`, and `0..len()` is always valid, also after `remove` or `retain`. This is NOT the
/// slot number; use `Index<ItemId>` or `get` for that. Panics if `n >= len()`.
impl<T> Index<usize> for Store<T> {
    type Output = T;
    fn index(&self, n: usize) -> &T {
        self.nth(n).expect("store index out of range")
    }
}

/// Mutable positional access, as `Index<usize>`: clones only the chunk holding the item (see
/// [`Store::get_mut`], whose UUID rule applies). Panics if `n >= len()`.
impl<T: Clone + HasUuid> IndexMut<usize> for Store<T> {
    fn index_mut(&mut self, n: usize) -> &mut T {
        let id = self.id_at(n).expect("store index out of range");
        self.get_mut(id).expect("live item")
    }
}

/// Indexes by id. Panics on a removed or unknown id.
impl<T> Index<ItemId> for Store<T> {
    type Output = T;
    fn index(&self, id: ItemId) -> &T {
        self.get(id).expect("no item with this id")
    }
}

/// Collects the items in order into a new store (the ids are the positions).
impl<T: Clone + HasUuid> FromIterator<T> for Store<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        let mut s = Store::new();
        for t in iter {
            s.push(t);
        }
        s
    }
}
