//! Fixed-size tiles of the item index, one set per layer (ARCH_GEOM_002).
//!
//! The tile grid is anchored at the board origin and its size is fixed in board units, so a
//! tile's contents depend only on the items, never on the thread count (ARCH_CORE_009). An item
//! is in a tile when its box meets the tile's grid cell.
//!
//! There is one code path. A full build is [`update_layer`] applied to every tile of every layer
//! from an empty [`LayerTiles`], with every id listed as changed ([`build_layers`]). An
//! incremental update is the same call with only the changed ids and the dirty tiles. The
//! membership rule therefore lives in one place, and the two paths give equal tiles by
//! construction.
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
    // The tiles each layer needs: every tile that an item on that layer meets.
    let mut keys: BTreeMap<u8, BTreeSet<TileKey>> = BTreeMap::new();
    for (bb, ls) in meta {
        if bb.is_empty() {
            continue;
        }
        for l in ls.iter() {
            keys.entry(l.0).or_default().extend(tile_cells(bb, tile));
        }
    }
    let all: Vec<u32> = (0..meta.len() as u32).collect();
    let mut out = BTreeMap::new();
    for (l, ks) in keys {
        let mut lt = LayerTiles::default();
        update_layer(&mut lt, |id| meta[id as usize], LayerId(l), &ks, &all, tile);
        out.insert(l, lt);
    }
    out
}

/// Recompute the tiles `keys` of one layer, in place. `meta(id)` gives the new `(box, layers)` of
/// item `id`. `changed` lists the ids whose box or layers differ from the previous index (or all
/// ids for a full build), and `lt` must hold the previous index's tiles with the same numbering.
/// Every other tile keeps its `Arc`.
///
/// An item that did not change is in a tile exactly when it was before, so the candidates for a
/// recomputed tile are its old contents plus the changed items.
pub fn update_layer(lt: &mut LayerTiles, meta: impl Fn(u32) -> (Rect, LayerSet), layer: LayerId, keys: &BTreeSet<TileKey>, changed: &[u32], tile: Nm) {
    let mut cand: BTreeSet<u32> = changed.iter().copied().collect();
    for k in keys {
        if let Some(v) = lt.tiles.get(k) {
            cand.extend(v.iter().copied());
        }
    }
    let mut fresh: HashMap<TileKey, Vec<u32>> = keys.iter().map(|k| (*k, Vec::new())).collect();
    for id in cand {
        let (bb, ls) = meta(id);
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

/// How the item numbering moved between two indexes whose item counts differ: ids below `pre` are
/// unchanged, ids in `pre..old_end` were removed, and ids from `old_end` on moved by `delta`.
#[derive(Clone, Copy, Debug)]
pub struct Remap {
    pub pre: u32,
    pub old_end: u32,
    pub delta: i64,
}

/// Renumber the tiles of one layer by `r`. A tile that holds only ids below `r.pre` keeps its
/// `Arc`; the others are replaced by a renumbered copy (empty ones are dropped). Ascending order
/// is kept, because the shift is the same for every id from `old_end` on.
pub fn remap_tiles(lt: &mut LayerTiles, r: &Remap) {
    let mut gone = Vec::new();
    for (k, v) in lt.tiles.iter_mut() {
        if v.last().is_none_or(|&last| last < r.pre) {
            continue;
        }
        let nv: Vec<u32> = v
            .iter()
            .filter_map(|&id| if id < r.pre { Some(id) } else if id >= r.old_end { Some((id as i64 + r.delta) as u32) } else { None })
            .collect();
        if nv.is_empty() {
            gone.push(*k);
        } else {
            *v = Arc::new(nv);
        }
    }
    for k in gone {
        lt.tiles.remove(&k);
    }
}
