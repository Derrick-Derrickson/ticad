//! Persistent chunked item store (ARCH_CORE_008, ARCH_MODEL_001).
//!
//! Items live in chunks of [`CHUNK`] slots behind `Arc`; the chunk list (the spine) is itself
//! behind an `Arc`. Cloning a [`Store`] is therefore O(1) and shares everything. Mutating one
//! item through [`Store::get_mut`] clones the spine (one pointer per chunk) and only the chunk
//! that holds the item; every other chunk stays shared with older versions. There is no
//! interior mutability: a version that is reachable by a reader never changes, and memory is
//! freed when the last version holding a chunk drops.
//!
//! Each item gets a dense [`ItemId`] (its slot number, in insertion order). Removing an item
//! leaves an empty slot so the ids of the other items stay valid; iteration skips empty slots
//! and visits items in insertion order, identically in every clone. A chunk whose items are all
//! removed releases its allocation (the slot numbers stay reserved).
//!
//! The UUID index is persistent too: it is split into [`INDEX_SHARDS`] hash shards, each behind
//! an `Arc`, so inserting or removing one UUID copies one shard (and a fixed-size pointer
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

/// Items per chunk.
pub const CHUNK: usize = 64;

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
}

#[derive(Clone, Debug)]
struct Chunk<T> {
    /// Slots of this chunk; empty (no allocation) once every item is removed, and possibly
    /// shorter than the slot range it covers (missing slots read as removed).
    items: Vec<Option<T>>,
    live: usize,
}

impl<T> Chunk<T> {
    fn get(&self, off: usize) -> Option<&T> {
        self.items.get(off).and_then(|s| s.as_ref())
    }
}

type ShardMap = HashMap<String, ItemId>;

/// Persistent UUID index: a fixed table of shards, each behind an `Arc`.
#[derive(Clone, Debug)]
struct UuidIndex {
    shards: Arc<Vec<Arc<ShardMap>>>,
}

impl UuidIndex {
    fn new() -> Self {
        let empty = Arc::new(ShardMap::new());
        UuidIndex { shards: Arc::new(vec![empty; INDEX_SHARDS]) }
    }

    fn shard_of(uuid: &str) -> usize {
        let mut h = DefaultHasher::new();
        uuid.hash(&mut h);
        (h.finish() as usize) % INDEX_SHARDS
    }

    fn get(&self, uuid: &str) -> Option<ItemId> {
        self.shards[Self::shard_of(uuid)].get(uuid).copied()
    }

    fn shard_mut(&mut self, uuid: &str) -> &mut ShardMap {
        let shards = Arc::make_mut(&mut self.shards);
        Arc::make_mut(&mut shards[Self::shard_of(uuid)])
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
    by_uuid: UuidIndex,
}

impl<T> Default for Store<T> {
    fn default() -> Self {
        Store { spine: Arc::new(Vec::new()), slots: 0, live: 0, by_uuid: UuidIndex::new() }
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
                return c.items.iter().flatten().nth(rest);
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
                s.as_ref().map(|t| (ItemId(u32::try_from(ci * CHUNK + o).expect("slot fits u32")), t))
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
}

impl<T: Clone + HasUuid> Store<T> {
    /// Append an item; returns its id. Clones the spine, the last chunk and one index shard if
    /// shared. Panics if the store would need more than `u32::MAX` slots.
    ///
    /// UUIDs should be unique. If a live item already has this UUID, the index keeps pointing at
    /// the first item (the new one is stored but not findable by UUID), and removing the
    /// duplicate leaves the first item's entry alone. Empty UUIDs are not indexed.
    pub fn push(&mut self, item: T) -> ItemId {
        let id = ItemId(u32::try_from(self.slots).expect("store is full: more than u32::MAX slots"));
        if !item.uuid().is_empty() {
            self.by_uuid.shard_mut(item.uuid()).entry(item.uuid().to_string()).or_insert(id);
        }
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
        c.items.push(Some(item));
        c.live += 1;
        self.slots += 1;
        self.live += 1;
        id
    }

    /// Mutable access to one item. Clones the spine and only the chunk holding the item.
    /// The caller must not change the item's UUID (the index would go stale).
    pub fn get_mut(&mut self, id: ItemId) -> Option<&mut T> {
        self.get(id)?;
        let i = id.index();
        let spine = Arc::make_mut(&mut self.spine);
        Arc::make_mut(&mut spine[i / CHUNK]).items[i % CHUNK].as_mut()
    }

    /// Replace the item in slot `id` in place (same id, same position in iteration order),
    /// updating the UUID index if the UUID changed. Returns the old item, or `None` (and drops
    /// `item`) if the slot is empty.
    pub fn replace(&mut self, id: ItemId, item: T) -> Option<T> {
        let old_uuid = self.get(id)?.uuid().to_string();
        let new_uuid = item.uuid().to_string();
        if old_uuid != new_uuid {
            if self.by_uuid.get(&old_uuid) == Some(id) {
                self.by_uuid.shard_mut(&old_uuid).remove(&old_uuid);
            }
            if !new_uuid.is_empty() {
                self.by_uuid.shard_mut(&new_uuid).entry(new_uuid.clone()).or_insert(id);
            }
        }
        let i = id.index();
        let spine = Arc::make_mut(&mut self.spine);
        let slot = &mut Arc::make_mut(&mut spine[i / CHUNK]).items[i % CHUNK];
        slot.replace(item)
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
    /// [`Store::get_mut`], the caller must not change an item's UUID (the index would go stale).
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        Arc::make_mut(&mut self.spine)
            .iter_mut()
            .filter(|c| c.live > 0)
            .flat_map(|c| Arc::make_mut(c).items.iter_mut())
            .filter_map(|s| s.as_mut())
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
        if self.by_uuid.get(item.uuid()) == Some(id) {
            self.by_uuid.shard_mut(item.uuid()).remove(item.uuid());
        }
        self.live -= 1;
        Some(item)
    }

    /// Put `item` back into the empty slot `id` (the inverse of [`Store::remove`]), so it keeps its
    /// id and its place in iteration order. Returns the item back if `id` was never allocated or
    /// the slot is occupied. UUID indexing is as for [`Store::push`].
    pub fn restore(&mut self, id: ItemId, item: T) -> Result<(), T> {
        let i = id.index();
        if i >= self.slots || self.get(id).is_some() {
            return Err(item);
        }
        if !item.uuid().is_empty() {
            self.by_uuid.shard_mut(item.uuid()).entry(item.uuid().to_string()).or_insert(id);
        }
        let spine = Arc::make_mut(&mut self.spine);
        let c = Arc::make_mut(&mut spine[i / CHUNK]);
        if c.items.len() <= i % CHUNK {
            // The chunk released its allocation after it emptied (or is the partly filled last chunk).
            let len = if i / CHUNK == (self.slots - 1) / CHUNK { (self.slots - 1) % CHUNK + 1 } else { CHUNK };
            c.items.reserve_exact(CHUNK);
            c.items.resize_with(len, || None);
        }
        c.items[i % CHUNK] = Some(item);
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
