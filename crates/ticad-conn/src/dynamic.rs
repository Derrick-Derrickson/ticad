//! Dynamic ratsnest (ARCH_CONN_001): the live ratsnest of footprints being moved.
//!
//! During a move the snapshot does not change; the moved footprints are shifted by an offset.
//! For each netted pad with copper of a moved footprint, the line goes to the nearest same-net
//! anchor (a track or via end, or a pad centre) of an item that does not move, within
//! [`DYNAMIC_REACH`]. A pad with no such anchor gets no line: this is the intended limit, not a
//! fault (REQ_BRD_106 groundwork).
//!
//! Only footprints can be moved. Tracks, vias and zones are not supported as moving items: the
//! move tool of stage 2 moves footprints, and nothing else reaches this module.
//!
//! The move is a translation, as the move tool applies it; pad orientation stays as in the
//! snapshot. A pad that lands on copper of its own net still gets a line to the nearest anchor;
//! the ratsnest after the commit is the exact one.
//!
//! Cost. [`DynamicRatsnest::new`] reads the whole snapshot once, so it is built when the move
//! starts. Each pad of a move then looks at no more than `(2 * RINGS + 1)^2` cells of its own
//! net's anchor grid (see [`RINGS`]), and only at cells the net occupies, however large the
//! board is. The work per event is therefore bounded by the number of pads of the moved
//! footprints times that constant. Measured in a release build on the reference boards, the
//! densest footprint (699 netted pads) takes about 0.3 ms per call (UIG-107 is 1 ms).
//! [`dynamic_ratsnest`] builds the grid on every call; a move should keep one
//! [`DynamicRatsnest`] and call it per event.

use std::collections::{HashMap, HashSet};

use crate::anchors;
use crate::RatsnestEdge;
use ticad_geom::index::FastHash;
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::{Board, NetId, Nm, Point};

/// Longest line drawn during a move: a pad with no same-net anchor this near gets no line.
pub const DYNAMIC_REACH: Nm = 16_000_000;

/// Edge length of an anchor-grid cell.
const CELL: Nm = 2_000_000;

/// Rings of cells searched around a pad. An anchor within [`DYNAMIC_REACH`] lies in a cell at
/// most `DYNAMIC_REACH / CELL` rings away, so the search covers the reach exactly.
const RINGS: i64 = DYNAMIC_REACH / CELL + 1;

/// One anchor of an item in the grid.
#[derive(Clone, Copy, Debug)]
struct Anchor {
    at: Point,
    item: ItemRef,
    /// Tie order: the item index in the copper index, then the anchor's position in
    /// [`anchors`]. Equal distances go to the lower value, as in a full scan.
    order: u64,
}

/// Cell-index bounds (inclusive) of the anchors of one net.
#[derive(Clone, Copy, Debug)]
struct Bounds {
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
}

/// The anchors of the snapshot, by net and grid cell, and the pads with copper. Built once per
/// snapshot (when a move starts); the snapshot does not change while it is used.
pub struct DynamicRatsnest {
    cells: HashMap<(NetId, i64, i64), Vec<Anchor>, FastHash>,
    /// Bounds of each net's occupied cells, so a search never looks at cells the net does not use.
    bounds: HashMap<NetId, Bounds, FastHash>,
    /// Pads with copper on a copper layer (not only a drilled hole), as (footprint, pad).
    copper_pads: HashSet<(u32, u32)>,
}

impl DynamicRatsnest {
    /// Reads the whole snapshot: its board and copper index. Neither is changed.
    pub fn new(b: &Board, idx: &CopperIndex) -> DynamicRatsnest {
        let copper = b.copper_layers();
        let mut cells: HashMap<(NetId, i64, i64), Vec<Anchor>, FastHash> = HashMap::default();
        let mut bounds: HashMap<NetId, Bounds, FastHash> = HashMap::default();
        let mut copper_pads = HashSet::new();
        for (i, it) in idx.items.iter().enumerate() {
            if it.fill.is_some() || it.hole_only || it.layers.intersect(copper).0 == 0 {
                continue;
            }
            if let ItemRef::Pad { fp, pad } = it.item {
                copper_pads.insert((fp, pad));
            }
            if it.net.is_none() {
                continue;
            }
            for (k, at) in anchors(b, it.item).into_iter().enumerate() {
                let order = ((i as u64) << 1) | k as u64;
                let (x, y) = (at.x.div_euclid(CELL), at.y.div_euclid(CELL));
                cells.entry((it.net, x, y)).or_default().push(Anchor { at, item: it.item, order });
                let e = bounds.entry(it.net).or_insert(Bounds { x0: x, y0: y, x1: x, y1: y });
                e.x0 = e.x0.min(x);
                e.y0 = e.y0.min(y);
                e.x1 = e.x1.max(x);
                e.y1 = e.y1.max(y);
            }
        }
        DynamicRatsnest { cells, bounds, copper_pads }
    }

    /// The dynamic ratsnest of the footprints `moved` (indices into `b.footprints`) shifted by
    /// `offset`. `b` must be the board this value was built from. Lines are in the order of
    /// `moved`, then of the pads.
    pub fn lines(&self, b: &Board, moved: &[u32], offset: Point) -> Vec<RatsnestEdge> {
        let moved_set: HashSet<u32> = moved.iter().copied().collect();
        let mut out = Vec::new();
        for &fp in moved {
            let Some(f) = b.footprints.nth(fp as usize) else { continue };
            for (pi, pad) in f.pads.iter().enumerate() {
                if pad.net.is_none() || !self.copper_pads.contains(&(fp, pi as u32)) {
                    continue;
                }
                let q = Point::new(pad.pos.x + offset.x, pad.pos.y + offset.y);
                if let Some((length, b_point, b_item)) = self.nearest(pad.net, q, &moved_set) {
                    out.push(RatsnestEdge { net: pad.net, a: q, b: b_point, a_item: ItemRef::Pad { fp, pad: pi as u32 }, b_item, length });
                }
            }
        }
        out
    }

    /// The nearest anchor of net `net` to `q` among items that do not belong to a moved
    /// footprint, within [`DYNAMIC_REACH`]. Searches rings of cells around `q` outwards and
    /// stops once the best anchor lies inside the searched rings.
    fn nearest(&self, net: NetId, q: Point, moved: &HashSet<u32>) -> Option<(f64, Point, ItemRef)> {
        let bd = self.bounds.get(&net)?;
        let (cx, cy) = (q.x.div_euclid(CELL), q.y.div_euclid(CELL));
        // No cell of the net lies beyond ring `far` from `q`, so the rings stop there.
        let far = (cx - bd.x0).abs().max((cx - bd.x1).abs()).max((cy - bd.y0).abs()).max((cy - bd.y1).abs());
        let reach = DYNAMIC_REACH as f64;
        let mut best: Option<(f64, u64, Point, ItemRef)> = None;
        for r in 0..=RINGS.min(far) {
            visit_ring(cx, cy, r, |x, y| {
                if x < bd.x0 || x > bd.x1 || y < bd.y0 || y > bd.y1 {
                    return;
                }
                let Some(v) = self.cells.get(&(net, x, y)) else { return };
                for a in v {
                    if let ItemRef::Pad { fp, .. } = a.item {
                        if moved.contains(&fp) {
                            continue;
                        }
                    }
                    let d = q.dist(a.at);
                    if d > reach {
                        continue;
                    }
                    let better = match best {
                        None => true,
                        Some((bd, bo, _, _)) => d < bd || (d == bd && a.order < bo),
                    };
                    if better {
                        best = Some((d, a.order, a.at, a.item));
                    }
                }
            });
            // Anchors in rings beyond `r` are at least `r * CELL` away from `q`.
            if matches!(best, Some((d, _, _, _)) if d < (r * CELL) as f64) {
                break;
            }
        }
        best.map(|(d, _, at, item)| (d, at, item))
    }
}

/// Calls `f` on each cell at Chebyshev distance exactly `r` from `(cx, cy)`.
fn visit_ring(cx: i64, cy: i64, r: i64, mut f: impl FnMut(i64, i64)) {
    if r == 0 {
        f(cx, cy);
        return;
    }
    for x in cx - r..=cx + r {
        f(x, cy - r);
        f(x, cy + r);
    }
    for y in cy - r + 1..=cy + r - 1 {
        f(cx - r, y);
        f(cx + r, y);
    }
}

/// The dynamic ratsnest of the footprints `moved` shifted by `offset` (see
/// [`DynamicRatsnest::lines`]). This builds the grid of the whole snapshot on every call, so it
/// is for one-off queries; a move keeps one [`DynamicRatsnest`] instead.
pub fn dynamic_ratsnest(b: &Board, idx: &CopperIndex, moved: &[u32], offset: Point) -> Vec<RatsnestEdge> {
    DynamicRatsnest::new(b, idx).lines(b, moved, offset)
}
