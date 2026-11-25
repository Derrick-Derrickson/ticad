//! Dynamic ratsnest (ARCH_CONN_001): the live ratsnest of footprints being moved.
//!
//! During a move the snapshot does not change; the moved footprints are shifted by an offset.
//! For each netted pad of a moved footprint, the line goes to the nearest same-net anchor (a
//! track or via end, or a pad centre) of an item that does not move, within [`DYNAMIC_REACH`].
//! The search reads the snapshot's copper index only. It looks in a square around the pad whose
//! half-size doubles from one index cell, and stops as soon as the nearest anchor found lies
//! inside the square, which makes the answer exact for that reach.
//!
//! The move is a translation, as the move tool applies it; pad orientation stays as in the
//! snapshot. A pad that lands on copper of its own net still gets a line to the nearest anchor;
//! the ratsnest after the commit is the exact one.

use crate::anchors;
use crate::RatsnestEdge;
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::{Board, Nm, NetId, Point, Rect};

/// Longest line drawn during a move: a pad with no same-net anchor this near gets no line.
pub const DYNAMIC_REACH: Nm = 16_000_000;

/// The first search half-size: one index cell.
const FIRST_REACH: Nm = 1_000_000;

/// The dynamic ratsnest of the footprints `moved` (indices into `b.footprints`) shifted by
/// `offset`. `b` and `idx` are the snapshot the move starts from (its board and copper index);
/// neither is changed. Lines are in the order of `moved`, then of the pads.
pub fn dynamic_ratsnest(b: &Board, idx: &CopperIndex, moved: &[u32], offset: Point) -> Vec<RatsnestEdge> {
    let mut out = Vec::new();
    for &fp in moved {
        let Some(f) = b.footprints.nth(fp as usize) else { continue };
        for (pi, pad) in f.pads.iter().enumerate() {
            if pad.net.is_none() || !has_copper(b, idx, fp, pi as u32, pad.pos) {
                continue;
            }
            let q = Point::new(pad.pos.x + offset.x, pad.pos.y + offset.y);
            if let Some((length, b_point, b_item)) = nearest_anchor(b, idx, moved, pad.net, q) {
                out.push(RatsnestEdge { net: pad.net, a: q, b: b_point, a_item: ItemRef::Pad { fp, pad: pi as u32 }, b_item, length });
            }
        }
    }
    out
}

/// Whether pad `pad` of footprint `fp` (at `at` in the snapshot) has copper in the index. A pad
/// that is only a drilled hole is not a contact, as in the full computation.
fn has_copper(b: &Board, idx: &CopperIndex, fp: u32, pad: u32, at: Point) -> bool {
    let r = Rect::from_points(at, at).inflate(1);
    b.copper_layers().iter().any(|l| {
        idx.query_items(l, &r).into_iter().any(|i| {
            let it = &idx.items[i as usize];
            !it.hole_only && it.item == ItemRef::Pad { fp, pad }
        })
    })
}

/// The nearest anchor of net `net` to `q` among items that do not belong to a moved footprint,
/// within [`DYNAMIC_REACH`]. Ties go to the lower item index, then to the earlier anchor.
fn nearest_anchor(b: &Board, idx: &CopperIndex, moved: &[u32], net: NetId, q: Point) -> Option<(f64, Point, ItemRef)> {
    let mut reach = FIRST_REACH;
    loop {
        let best = nearest_in(b, idx, moved, net, q, reach);
        match best {
            // Every anchor within `d` lies inside the square of half-size `d`, so when the best
            // one found is no farther than the square, nothing closer was missed.
            Some(x) if x.0 <= reach as f64 => return best,
            _ if reach >= DYNAMIC_REACH => return best.filter(|x| x.0 <= DYNAMIC_REACH as f64),
            _ => reach = (reach * 2).min(DYNAMIC_REACH),
        }
    }
}

/// The nearest anchor of net `net` to `q` among the items whose boxes meet the square of
/// half-size `reach` around `q`.
fn nearest_in(b: &Board, idx: &CopperIndex, moved: &[u32], net: NetId, q: Point, reach: Nm) -> Option<(f64, Point, ItemRef)> {
    let r = Rect::from_points(Point::new(q.x - reach, q.y - reach), Point::new(q.x + reach, q.y + reach));
    // Only the entries of the right net are sorted: a dense board has many other items here.
    let mut entries = Vec::new();
    for l in b.copper_layers().iter() {
        idx.query_nonfill(l, &r, &mut entries);
    }
    let mut ids: Vec<u32> = entries
        .into_iter()
        .map(|e| e.0)
        .filter(|&i| {
            let it = &idx.items[i as usize];
            it.net == net && !it.hole_only && !matches!(it.item, ItemRef::Pad { fp, .. } if moved.contains(&fp))
        })
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let mut best: Option<(f64, Point, ItemRef)> = None;
    for i in ids {
        let it = &idx.items[i as usize];
        for a in anchors(b, it.item) {
            let d = q.dist(a);
            if best.map_or(true, |x| d < x.0) {
                best = Some((d, a, it.item));
            }
        }
    }
    best
}
