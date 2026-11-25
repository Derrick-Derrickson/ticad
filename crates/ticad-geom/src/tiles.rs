//! Fixed-size tiles of the item index, one set per layer (ARCH_GEOM_002).
//!
//! The tile grid is anchored at the board origin and its size is fixed in board units, so a
//! tile's contents depend only on the items, never on the thread count (ARCH_CORE_009). An item
//! is in a tile when its box meets the tile's grid cell. A full build and an incremental update
//! ([`update_layer`]) use the same membership rule, so they give equal tiles.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use ticad_model::{LayerId, LayerSet, Nm, Point, Rect};

/// Tile edge length in board units (nanometres): 10 mm.
pub const TILE_NM: Nm = 10_000_000;

/// Tile coordinates: the cell of the board-origin grid that contains a point.
pub type TileKey = (i64, i64);

/// The tiles of one layer. Only tiles that hold at least one item are stored; each is behind an
/// `Arc` so a later index can share the tiles it does not change.
#[derive(Clone, Debug, Default)]
pub struct LayerTiles {
    pub tiles: HashMap<TileKey, Arc<Vec<u32>>>,
}

/// The tile cell that contains `p`.
pub fn tile_of(p: Point, tile: Nm) -> TileKey {
    (p.x.div_euclid(tile), p.y.div_euclid(tile))
}

/// The tile cells that the box `bb` meets, row by row. `bb` must not be empty.
pub fn tile_cells(bb: &Rect, tile: Nm) -> impl Iterator<Item = TileKey> {
    let (c0, c1) = (tile_of(bb.min, tile), tile_of(bb.max, tile));
    (c0.1..=c1.1).flat_map(move |y| (c0.0..=c1.0).map(move |x| (x, y)))
}

/// Build the per-layer tiles of `meta`, one `(bounding box, layers)` pair per item, numbered by
/// its position in `meta`. Items with an empty box or no layer are in no tile. Every tile lists
/// its items in ascending id order.
pub fn build_layers(meta: &[(Rect, LayerSet)], tile: Nm) -> BTreeMap<u8, LayerTiles> {
    let mut out: BTreeMap<u8, LayerTiles> = BTreeMap::new();
    for (id, (bb, ls)) in meta.iter().enumerate() {
        if bb.is_empty() {
            continue;
        }
        for l in ls.iter() {
            let lt = out.entry(l.0).or_default();
            for key in tile_cells(bb, tile) {
                Arc::make_mut(lt.tiles.entry(key).or_default()).push(id as u32);
            }
        }
    }
    out
}

/// Recompute the tiles `keys` of one layer, in place, from `meta` (the new items). Every other
/// tile keeps its `Arc`. `changed` lists the ids whose box or layers differ from the previous
/// index, and `lt` must hold the previous index's tiles with the same numbering.
///
/// An item that did not change is in a tile exactly when it was before, so the candidates for a
/// recomputed tile are its old contents plus the changed items.
pub fn update_layer(lt: &mut LayerTiles, meta: &[(Rect, LayerSet)], layer: LayerId, keys: &BTreeSet<TileKey>, changed: &[u32], tile: Nm) {
    let mut cand: BTreeSet<u32> = changed.iter().copied().collect();
    for k in keys {
        if let Some(v) = lt.tiles.get(k) {
            cand.extend(v.iter().copied());
        }
    }
    let mut fresh: HashMap<TileKey, Vec<u32>> = keys.iter().map(|k| (*k, Vec::new())).collect();
    for id in cand {
        let (bb, ls) = meta[id as usize];
        if bb.is_empty() || !ls.contains(layer) {
            continue;
        }
        for k in tile_cells(&bb, tile) {
            if let Some(v) = fresh.get_mut(&k) {
                v.push(id);
            }
        }
    }
    for k in keys {
        match fresh.remove(k) {
            Some(v) if !v.is_empty() => {
                lt.tiles.insert(*k, Arc::new(v));
            }
            _ => {
                lt.tiles.remove(k);
            }
        }
    }
}
