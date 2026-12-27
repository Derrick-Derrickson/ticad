//! Anchors and the order that breaks ties between equally long ratsnest lines.
//!
//! The order comes from where an anchor is and what is there, so that it does not depend on the
//! order of the items. It is worked out once per net (or once per dynamic ratsnest) and carried by
//! each anchor as a rank, so that sorts and searches compare integers and never look at the board.

use rayon::prelude::*;
use ticad_geom::ItemRef;
use ticad_model::{Board, Footprint, LayerId, Nm, Point, Track, TrackGeom, Via};

/// One point of an item where a ratsnest line may attach.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Anchor {
    pub at: Point,
    pub item: ItemRef,
    /// Place of this anchor in the tie order of the anchors it was ranked with ([`rank`]).
    pub rank: u32,
}

/// The tracks, vias and footprints of a board by position. Built with one pass over each store:
/// `Store::nth` is not constant time once an item has been removed.
pub(crate) struct Items<'a> {
    tracks: Vec<&'a Track>,
    vias: Vec<&'a Via>,
    footprints: Vec<&'a Footprint>,
}

/// What is at an anchor. The variants are in the order of the copper index: a track, then a via,
/// then a pad. Tracks that end at the same point differ by layer, other end, width or arc; vias by
/// span, size or drill.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum What<'a> {
    Track { layer: LayerId, other: Point, width: Nm, mid: Option<Point> },
    Via { layers: (LayerId, LayerId), size: Nm, drill: Nm },
    Pad { layers: u128, reference: &'a str, number: &'a str },
    Other,
}

impl<'a> Items<'a> {
    pub fn new(b: &'a Board) -> Items<'a> {
        Items { tracks: b.tracks.iter().collect(), vias: b.vias.iter().collect(), footprints: b.footprints.iter().collect() }
    }

    /// Adds the anchors of `item` to `out`, not yet ranked.
    pub fn push_anchors(&self, item: ItemRef, out: &mut Vec<Anchor>) {
        let mut push = |at| out.push(Anchor { at, item, rank: 0 });
        match item {
            ItemRef::Track(i) => {
                let (a, b) = self.tracks[i as usize].endpoints();
                push(a);
                push(b);
            }
            ItemRef::Via(i) => push(self.vias[i as usize].pos),
            ItemRef::Pad { fp, pad } => push(self.footprints[fp as usize].pads[pad as usize].pos),
            _ => {}
        }
    }

    pub fn anchors(&self, item: ItemRef) -> Vec<Anchor> {
        let mut out = Vec::new();
        self.push_anchors(item, &mut out);
        out
    }

    fn what(&self, a: &Anchor) -> What<'a> {
        match a.item {
            ItemRef::Track(i) => {
                let t = self.tracks[i as usize];
                let (p, q) = t.endpoints();
                let mid = match t.geom {
                    TrackGeom::Arc { mid, .. } => Some(mid),
                    TrackGeom::Segment { .. } => None,
                };
                What::Track { layer: t.layer, other: if a.at == p { q } else { p }, width: t.width, mid }
            }
            ItemRef::Via(i) => {
                let v = self.vias[i as usize];
                What::Via { layers: v.layers, size: v.size, drill: v.drill }
            }
            ItemRef::Pad { fp, pad } => {
                let f = self.footprints[fp as usize];
                let p = &f.pads[pad as usize];
                What::Pad { layers: p.layers.0, reference: &f.reference, number: &p.number }
            }
            _ => What::Other,
        }
    }
}

/// Sets the rank of every anchor of `groups`: its place by position, then by what is there. The
/// item index comes last, only so that the order is total: it separates anchors that nothing in a
/// ratsnest line tells apart (two pads of one reference and number, or two tracks or vias with the
/// same geometry, on the same place). What is at an anchor is read only where anchors share a
/// position. `parallel` sorts on the current pool.
pub(crate) fn rank(items: &Items, groups: &mut [Vec<Anchor>], parallel: bool) {
    let mut keys = Vec::with_capacity(groups.iter().map(Vec::len).sum());
    for (g, group) in groups.iter().enumerate() {
        for (k, a) in group.iter().enumerate() {
            keys.push((a.at, g as u32, k as u32));
        }
    }
    if parallel {
        keys.par_sort_unstable();
    } else {
        keys.sort_unstable();
    }
    for run in keys.chunk_by_mut(|x, y| x.0 == y.0) {
        if run.len() > 1 {
            run.sort_by_cached_key(|&(_, g, k)| {
                let a = &groups[g as usize][k as usize];
                (items.what(a), a.item)
            });
        }
    }
    for (r, &(_, g, k)) in keys.iter().enumerate() {
        groups[g as usize][k as usize].rank = r as u32;
    }
}
