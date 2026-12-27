//! Alternate components (REQ_BRD_200, ARCH_MODEL_005, ARCH_DRC_005): two components that are
//! never fitted in the same variant do not conflict, so they may share a location, pads and
//! courtyards. Each is still checked against everything else.
//!
//! The checks ask about a pair only when they are about to report it or to test its geometry.
//! Shorts and crossing tracks are not filtered: the copper of both alternates is on the board
//! whichever is fitted.

use ticad_geom::ItemRef;
use ticad_model::footprint::Footprint;
use ticad_model::Board;

/// Whether the footprints at `a` and `c` (indices into `Board::footprints`) are alternates: no
/// configuration (the base board or any variant) fits both, and each is fitted in at least one.
/// A part that is merely marked not fitted, and that no variant fits, is nobody's alternate and
/// stays checked against its neighbours.
///
/// The fitted state follows `ticad_model::variant::resolve_footprint`; keep the two the same.
pub fn alternates(b: &Board, a: usize, c: usize) -> bool {
    if a == c {
        return false;
    }
    let (fa, fc) = (&b.footprints[a], &b.footprints[c]);
    let (mut a_used, mut c_used) = (false, false);
    for v in std::iter::once(None).chain(b.variants.iter().map(Some)) {
        let fitted = |f: &Footprint| {
            v.and_then(|v| v.overlay.get(&f.uuid))
                .and_then(|o| o.fitted)
                .unwrap_or_else(|| !f.has_attr("dnp"))
        };
        let (in_a, in_c) = (fitted(fa), fitted(fc));
        if in_a && in_c {
            return false;
        }
        a_used |= in_a;
        c_used |= in_c;
    }
    a_used && c_used
}

/// Whether two items belong to components that are [`alternates`] of each other. Items of the
/// board itself (tracks, vias, zones, drawings) belong to no component.
pub fn items_of_alternates(b: &Board, a: ItemRef, c: ItemRef) -> bool {
    matches!((owner(a), owner(c)), (Some(x), Some(y)) if alternates(b, x, y))
}

/// The footprint an item belongs to, by index.
fn owner(item: ItemRef) -> Option<usize> {
    match item {
        ItemRef::Pad { fp, .. }
        | ItemRef::FpGraphic { fp, .. }
        | ItemRef::FpBarcode { fp, .. }
        | ItemRef::Footprint(fp) => Some(fp as usize),
        ItemRef::Track(_)
        | ItemRef::Via(_)
        | ItemRef::ZoneFill { .. }
        | ItemRef::Graphic(_)
        | ItemRef::Text(_)
        | ItemRef::Barcode(_) => None,
    }
}
