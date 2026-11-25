//! Fixed-size tiles of the item index, one set per layer (ARCH_GEOM_002).
//!
//! The tile grid is anchored at the board origin and its size is fixed in board units, so a
//! tile's contents depend only on the items, never on the thread count (ARCH_CORE_009). Tiles
//! are built by [`par_tiles`]: each task reads the layer's candidate list and writes only its
//! own output, and the outputs are stored in tile order.
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use ticad_model::par::{par_tiles, NoCtx};
use ticad_model::{LayerSet, Nm, Point, Rect};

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

/// Build the per-layer tiles of `meta`, one `(bounding box, layers)` pair per item, numbered by
/// its position in `meta`. Items with an empty box or no layer are in no tile. Each layer is
/// built from its own candidate list, in item order, so every tile lists its items in ascending
/// id order.
pub fn build_layers(meta: &[(Rect, LayerSet)], tile: Nm) -> BTreeMap<u8, LayerTiles> {
    let region = meta.iter().filter(|(b, _)| !b.is_empty()).fold(Rect::EMPTY, |r, (b, _)| r.union(b));
    let mut cand: BTreeMap<u8, Vec<(u32, Rect)>> = BTreeMap::new();
    for (id, (bb, ls)) in meta.iter().enumerate() {
        if bb.is_empty() {
            continue;
        }
        for l in ls.iter() {
            cand.entry(l.0).or_default().push((id as u32, *bb));
        }
    }
    let mut out = BTreeMap::new();
    for (layer, c) in &cand {
        let tiles = par_tiles(region, tile, &NoCtx, |_, t, _| {
            let ids: Vec<u32> = c.iter().filter(|(_, bb)| bb.intersects(&t)).map(|(id, _)| *id).collect();
            (tile_of(t.min, tile), ids)
        })
        .expect("no job context, so nothing cancels the build");
        let mut lt = LayerTiles::default();
        for (key, ids) in tiles {
            if !ids.is_empty() {
                lt.tiles.insert(key, Arc::new(ids));
            }
        }
        out.insert(*layer, lt);
    }
    out
}
