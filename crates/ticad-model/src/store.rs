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
//! and visits items in insertion order, identically in every clone.

use std::collections::HashMap;
use std::ops::Index;
use std::sync::Arc;

/// Items per chunk.
pub const CHUNK: usize = 256;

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

type Chunk<T> = Vec<Option<T>>;

#[derive(Clone)]
pub struct Store<T> {
    spine: Arc<Vec<Arc<Chunk<T>>>>,
    /// Number of slots used (live or removed).
    slots: usize,
    live: usize,
    by_uuid: Arc<HashMap<String, ItemId>>,
}

impl<T> Default for Store<T> {
    fn default() -> Self {
        Store { spine: Arc::new(Vec::new()), slots: 0, live: 0, by_uuid: Arc::new(HashMap::new()) }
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

    pub fn get(&self, id: ItemId) -> Option<&T> {
        let i = id.index();
        if i >= self.slots {
            return None;
        }
        self.spine[i / CHUNK][i % CHUNK].as_ref()
    }

    /// Items in insertion order.
    pub fn iter(&self) -> Iter<'_, T> {
        Iter { store: self, slot: 0 }
    }

    /// Items with their ids, in insertion order.
    pub fn iter_ids(&self) -> impl Iterator<Item = (ItemId, &T)> {
        self.spine
            .iter()
            .flat_map(|c| c.iter())
            .enumerate()
            .filter_map(|(i, s)| s.as_ref().map(|t| (ItemId(i as u32), t)))
    }

    /// Number of chunks that are the same allocation in both stores.
    pub fn shared_chunks(&self, other: &Store<T>) -> usize {
        self.spine.iter().zip(other.spine.iter()).filter(|(a, b)| Arc::ptr_eq(a, b)).count()
    }

    pub fn chunk_count(&self) -> usize {
        self.spine.len()
    }
}

impl<T: HasUuid> Store<T> {
    pub fn by_uuid(&self, uuid: &str) -> Option<ItemId> {
        self.by_uuid.get(uuid).copied()
    }
}

impl<T: Clone + HasUuid> Store<T> {
    /// Append an item; returns its id. Clones the spine and the last chunk if shared.
    pub fn push(&mut self, item: T) -> ItemId {
        let id = ItemId(self.slots as u32);
        if !item.uuid().is_empty() {
            Arc::make_mut(&mut self.by_uuid).insert(item.uuid().to_string(), id);
        }
        let spine = Arc::make_mut(&mut self.spine);
        if self.slots % CHUNK == 0 {
            spine.push(Arc::new(Vec::with_capacity(CHUNK)));
        }
        Arc::make_mut(spine.last_mut().unwrap()).push(Some(item));
        self.slots += 1;
        self.live += 1;
        id
    }

    /// Mutable access to one item. Clones the spine and only the chunk holding the item.
    /// The caller must not change the item's UUID (the index would go stale).
    pub fn get_mut(&mut self, id: ItemId) -> Option<&mut T> {
        let i = id.index();
        if i >= self.slots || self.spine[i / CHUNK][i % CHUNK].is_none() {
            return None;
        }
        let spine = Arc::make_mut(&mut self.spine);
        Arc::make_mut(&mut spine[i / CHUNK])[i % CHUNK].as_mut()
    }

    /// Apply `f` to the chosen items only; clones just the chunks that hold them.
    pub fn for_each_mut(&mut self, ids: &[ItemId], mut f: impl FnMut(ItemId, &mut T)) {
        for &id in ids {
            if let Some(t) = self.get_mut(id) {
                f(id, t);
            }
        }
    }

    /// Mutable iteration over every item. This clones every shared chunk (and the spine); use
    /// [`Store::for_each_mut`] to touch only chosen items.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        Arc::make_mut(&mut self.spine)
            .iter_mut()
            .flat_map(|c| Arc::make_mut(c).iter_mut())
            .filter_map(|s| s.as_mut())
    }

    /// Remove an item, returning it. Other ids stay valid.
    pub fn remove(&mut self, id: ItemId) -> Option<T> {
        self.get(id)?;
        let i = id.index();
        let spine = Arc::make_mut(&mut self.spine);
        let item = Arc::make_mut(&mut spine[i / CHUNK])[i % CHUNK].take()?;
        if self.by_uuid.get(item.uuid()) == Some(&id) {
            Arc::make_mut(&mut self.by_uuid).remove(item.uuid());
        }
        self.live -= 1;
        Some(item)
    }

    /// Keep only items for which `f` is true. Only chunks that lose an item are cloned.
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
}

impl<'a, T> Iterator for Iter<'a, T> {
    type Item = &'a T;
    fn next(&mut self) -> Option<&'a T> {
        while self.slot < self.store.slots {
            let i = self.slot;
            self.slot += 1;
            if let Some(t) = self.store.spine[i / CHUNK][i % CHUNK].as_ref() {
                return Some(t);
            }
        }
        None
    }
}

impl<'a, T> IntoIterator for &'a Store<T> {
    type Item = &'a T;
    type IntoIter = Iter<'a, T>;
    fn into_iter(self) -> Iter<'a, T> {
        self.iter()
    }
}

/// Indexes by slot number (the `ItemId` value); with no removals this equals the position in
/// insertion order. Panics on an empty or out-of-range slot.
impl<T> Index<usize> for Store<T> {
    type Output = T;
    fn index(&self, i: usize) -> &T {
        self.get(ItemId(i as u32)).expect("no item in slot")
    }
}
