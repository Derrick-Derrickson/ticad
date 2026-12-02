//! View frustum (tile) culling and level-of-detail (LOD) primitive selection (ARCH_REND_002, ARCH_GEOM_002).
//!
//! Each [`LayerGeom`] is partitioned into spatial tiles with tight per-tile bounding boxes and
//! power-of-two LOD buckets so `Gpu::draw` and `LayerCache::draw` only issue draw calls for tiles
//! intersecting the view and drop sub-pixel primitives and unreadable dense text when zoomed out.

use crate::scene::{Capsule, LayerGeom};
use std::collections::BTreeMap;

/// Spatial tile size in board millimetres.
pub const TILE_SIZE_MM: f32 = 16.0;

/// Coarse tile size in board millimetres for primitives larger than [`TILE_SIZE_MM`].
pub const LARGE_TILE_SIZE_MM: f32 = 64.0;

/// Primitives whose largest bounding-box dimension is smaller than this many pixels are dropped.
pub const MIN_PRIMITIVE_PX: f32 = 0.25;

/// Text items whose character height is smaller than this many pixels are dropped.
pub const MIN_TEXT_PX: f32 = 3.5;

/// Conservative pixel margin added to the view rectangle when testing tile intersection
/// (covers the 1.5 px capsule antialiasing expansion in `shaders.wgsl`).
pub const VIEW_MARGIN_PX: f32 = 2.0;

/// Descending size thresholds (mm) for LOD buckets.
pub const LOD_THRESHOLDS_MM: [f32; 10] = [8.0, 4.0, 2.0, 1.0, 0.5, 0.25, 0.125, 0.0625, 0.03125, 0.015625];

/// Total number of LOD buckets (`LOD_THRESHOLDS_MM.len() + 1` for the smallest tail bucket).
pub const NUM_LOD_BUCKETS: usize = LOD_THRESHOLDS_MM.len() + 1;

/// Returns the LOD bucket index for a primitive of size `extent_mm`.
/// Bucket 0 holds `>= LOD_THRESHOLDS_MM[0]`, ..., bucket `NUM_LOD_BUCKETS - 1` holds `< LOD_THRESHOLDS_MM.last()`.
#[inline]
pub fn prim_bucket(extent_mm: f32) -> usize {
    for (i, &thresh) in LOD_THRESHOLDS_MM.iter().enumerate() {
        if extent_mm >= thresh {
            return i;
        }
    }
    NUM_LOD_BUCKETS - 1
}

/// Returns the highest LOD bucket index that must be drawn when dropping primitives smaller than `min_mm`.
#[inline]
pub fn lod_max_bucket(min_mm: f32) -> usize {
    if min_mm <= 0.0 {
        return NUM_LOD_BUCKETS - 1;
    }
    for (i, &thresh) in LOD_THRESHOLDS_MM.iter().enumerate() {
        if thresh <= min_mm {
            return i;
        }
    }
    NUM_LOD_BUCKETS - 1
}

/// Compute the view bounding box `[min_x, min_y, max_x, max_y]` in mm, expanded by [`VIEW_MARGIN_PX`].
#[inline]
pub fn view_bounds_mm(center_mm: (f64, f64), size_mm: (f64, f64), px_mm: f32) -> [f32; 4] {
    let margin = VIEW_MARGIN_PX * px_mm.max(0.0);
    let hx = (size_mm.0 * 0.5) as f32 + margin;
    let hy = (size_mm.1 * 0.5) as f32 + margin;
    let cx = center_mm.0 as f32;
    let cy = center_mm.1 as f32;
    [cx - hx, cy - hy, cx + hx, cy + hy]
}

/// Returns `true` if two `[min_x, min_y, max_x, max_y]` rectangles overlap.
#[inline]
pub fn rects_intersect(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] <= b[2] && a[2] >= b[0] && a[1] <= b[3] && a[3] >= b[1]
}

/// One spatial tile of a layer's GPU buffers, with tight bounds and LOD-bucket end offsets.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub bounds_mm: [f32; 4],
    pub cap_start: u32,
    pub cap_lod_ends: [u32; NUM_LOD_BUCKETS],
    pub text_cap_start: u32,
    pub text_cap_lod_ends: [u32; NUM_LOD_BUCKETS],
    /// Vertex start offset in the layer's triangle buffer.
    pub tri_start: u32,
    /// Cumulative vertex end offsets per LOD bucket.
    pub tri_lod_ends: [u32; NUM_LOD_BUCKETS],
    /// Vertex start offset for text triangles.
    pub text_tri_start: u32,
    /// Cumulative vertex end offsets per LOD bucket for text triangles.
    pub text_tri_lod_ends: [u32; NUM_LOD_BUCKETS],
}

/// Pre-built tile and LOD index for a [`LayerGeom`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TileIndex {
    pub tiles: Vec<Tile>,
    /// Permutation of `LayerGeom::caps` indices, grouped by tile and LOD bucket.
    pub cap_order: Vec<u32>,
    /// Permutation of triangle indices (`0..tris.len() / 3`), grouped by tile and LOD bucket.
    pub tri_order: Vec<u32>,
}

/// Draw call statistics returned by [`crate::Gpu::draw_with_stats`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrawStats {
    pub tiles_total: u64,
    pub tiles_drawn: u64,
    pub caps_total: u64,
    pub caps_drawn: u64,
    pub tris_total: u64,
    pub tris_drawn: u64,
    pub text_caps_drawn: u64,
    pub text_tris_drawn: u64,
}

impl DrawStats {
    pub fn total_primitives(&self) -> u64 {
        self.caps_total + self.tris_total
    }

    pub fn drawn_primitives(&self) -> u64 {
        self.caps_drawn + self.tris_drawn
    }

    pub(crate) fn add_assign(&mut self, other: DrawStats) {
        self.tiles_total += other.tiles_total;
        self.tiles_drawn += other.tiles_drawn;
        self.caps_total += other.caps_total;
        self.caps_drawn += other.caps_drawn;
        self.tris_total += other.tris_total;
        self.tris_drawn += other.tris_drawn;
        self.text_caps_drawn += other.text_caps_drawn;
        self.text_tris_drawn += other.text_tris_drawn;
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TileKey {
    Small(i32, i32),
    Large(i32, i32),
}

struct BucketAccum {
    bounds: [f32; 4],
    geom_caps: [Vec<u32>; NUM_LOD_BUCKETS],
    text_caps: [Vec<u32>; NUM_LOD_BUCKETS],
    geom_tris: [Vec<u32>; NUM_LOD_BUCKETS],
    text_tris: [Vec<u32>; NUM_LOD_BUCKETS],
}

impl BucketAccum {
    fn new(bounds: [f32; 4]) -> Self {
        Self {
            bounds,
            geom_caps: std::array::from_fn(|_| Vec::new()),
            text_caps: std::array::from_fn(|_| Vec::new()),
            geom_tris: std::array::from_fn(|_| Vec::new()),
            text_tris: std::array::from_fn(|_| Vec::new()),
        }
    }

    fn expand(&mut self, b: [f32; 4]) {
        self.bounds[0] = self.bounds[0].min(b[0]);
        self.bounds[1] = self.bounds[1].min(b[1]);
        self.bounds[2] = self.bounds[2].max(b[2]);
        self.bounds[3] = self.bounds[3].max(b[3]);
    }
}

fn tile_key_for(bounds: [f32; 4]) -> TileKey {
    let w = bounds[2] - bounds[0];
    let h = bounds[3] - bounds[1];
    let cx = 0.5 * (bounds[0] + bounds[2]);
    let cy = 0.5 * (bounds[1] + bounds[3]);
    if w <= TILE_SIZE_MM && h <= TILE_SIZE_MM {
        TileKey::Small((cx / TILE_SIZE_MM).floor() as i32, (cy / TILE_SIZE_MM).floor() as i32)
    } else {
        TileKey::Large((cx / LARGE_TILE_SIZE_MM).floor() as i32, (cy / LARGE_TILE_SIZE_MM).floor() as i32)
    }
}

#[inline]
fn capsule_bounds(c: &Capsule) -> [f32; 4] {
    let r = c.radius.max(0.0);
    [
        c.a[0].min(c.b[0]) - r,
        c.a[1].min(c.b[1]) - r,
        c.a[0].max(c.b[0]) + r,
        c.a[1].max(c.b[1]) + r,
    ]
}

#[inline]
fn tri_bounds(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2]) -> [f32; 4] {
    [
        p0[0].min(p1[0]).min(p2[0]),
        p0[1].min(p1[1]).min(p2[1]),
        p0[0].max(p1[0]).max(p2[0]),
        p0[1].max(p1[1]).max(p2[1]),
    ]
}

fn build_text_lookup(len: usize, ranges: &[(std::ops::Range<usize>, f32)]) -> Vec<Option<f32>> {
    let mut out = vec![None; len];
    for (range, height_mm) in ranges {
        let start = range.start.min(len);
        let end = range.end.min(len);
        for slot in &mut out[start..end] {
            *slot = Some(*height_mm);
        }
    }
    out
}

impl TileIndex {
    /// Build spatial tiles and LOD buckets from a [`LayerGeom`].
    pub fn build(g: &LayerGeom) -> Self {
        let num_caps = g.caps.len();
        let num_tris = g.tris.len() / 3;
        if num_caps == 0 && num_tris == 0 {
            return Self::default();
        }

        let cap_text = build_text_lookup(num_caps, &g.text_cap_ranges);
        let tri_text = build_text_lookup(num_tris, &g.text_tri_ranges);

        let mut map: BTreeMap<TileKey, BucketAccum> = BTreeMap::new();

        for (idx, c) in g.caps.iter().enumerate() {
            let b = capsule_bounds(c);
            let key = tile_key_for(b);
            let acc = map.entry(key).or_insert_with(|| BucketAccum::new(b));
            acc.expand(b);
            if let Some(text_h) = cap_text[idx] {
                acc.text_caps[prim_bucket(text_h)].push(idx as u32);
            } else {
                let extent = (b[2] - b[0]).max(b[3] - b[1]);
                acc.geom_caps[prim_bucket(extent)].push(idx as u32);
            }
        }

        for (t_idx, &text_opt) in tri_text.iter().enumerate() {
            let v0 = t_idx * 3;
            let b = tri_bounds(g.tris[v0], g.tris[v0 + 1], g.tris[v0 + 2]);
            let key = tile_key_for(b);
            let acc = map.entry(key).or_insert_with(|| BucketAccum::new(b));
            acc.expand(b);
            if let Some(text_h) = text_opt {
                acc.text_tris[prim_bucket(text_h)].push(t_idx as u32);
            } else {
                let extent = (b[2] - b[0]).max(b[3] - b[1]);
                acc.geom_tris[prim_bucket(extent)].push(t_idx as u32);
            }
        }

        let mut tiles = Vec::with_capacity(map.len());
        let mut cap_order = Vec::with_capacity(num_caps);
        let mut tri_order = Vec::with_capacity(num_tris);

        for acc in map.into_values() {
            let cap_start = cap_order.len() as u32;
            let mut cap_lod_ends = [cap_start; NUM_LOD_BUCKETS];
            for (b_i, bucket) in acc.geom_caps.into_iter().enumerate() {
                cap_order.extend(bucket);
                cap_lod_ends[b_i] = cap_order.len() as u32;
            }

            let text_cap_start = cap_order.len() as u32;
            let mut text_cap_lod_ends = [text_cap_start; NUM_LOD_BUCKETS];
            for (b_i, bucket) in acc.text_caps.into_iter().enumerate() {
                cap_order.extend(bucket);
                text_cap_lod_ends[b_i] = cap_order.len() as u32;
            }

            let tri_start = (tri_order.len() * 3) as u32;
            let mut tri_lod_ends = [tri_start; NUM_LOD_BUCKETS];
            for (b_i, bucket) in acc.geom_tris.into_iter().enumerate() {
                tri_order.extend(bucket);
                tri_lod_ends[b_i] = (tri_order.len() * 3) as u32;
            }

            let text_tri_start = (tri_order.len() * 3) as u32;
            let mut text_tri_lod_ends = [text_tri_start; NUM_LOD_BUCKETS];
            for (b_i, bucket) in acc.text_tris.into_iter().enumerate() {
                tri_order.extend(bucket);
                text_tri_lod_ends[b_i] = (tri_order.len() * 3) as u32;
            }

            tiles.push(Tile {
                bounds_mm: acc.bounds,
                cap_start,
                cap_lod_ends,
                text_cap_start,
                text_cap_lod_ends,
                tri_start,
                tri_lod_ends,
                text_tri_start,
                text_tri_lod_ends,
            });
        }

        TileIndex { tiles, cap_order, tri_order }
    }
}
