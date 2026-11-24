//! Text as polygons: the ink of a laid-out text and the knockout background cut from it (REQ_LIB_049).
//!
//! The ink is every stroke of a [`TextLayout`] widened to the pen with round ends. A knocked-out
//! text is its background (the layout's bounding box grown by one pen width) minus that ink, so
//! the letters come out as holes in the background.

use crate::poly::{self, End, Join, Polys, Rule};
use crate::prim::P;
use ticad_model::annot::TextLayout;

/// The ink of a layout: every stroke widened to the pen, as one polygon set.
pub fn ink(l: &TextLayout) -> Polys {
    let half = l.pen as f64 / 2.0;
    let mut out = Polys::new();
    for s in &l.strokes {
        if s.is_empty() {
            continue;
        }
        let pts: Vec<P> = s.iter().copied().map(P::from).collect();
        out.extend(poly::stroke(&pts, half, Join::Round, End::Round));
    }
    poly::union_all(out)
}

/// The background of a knocked-out text: the bounding box grown by one pen width, round corners.
pub fn background(l: &TextLayout) -> Polys {
    let ring: Vec<P> = l.bbox.iter().copied().map(P::from).collect();
    poly::offset_ring(&ring, l.pen as f64)
}

/// The knockout polygon: the background minus the ink. Outer rings come out positive and the
/// letters as holes (negative), so a non-zero fill draws the background with the text cut out.
pub fn knockout(l: &TextLayout) -> Polys {
    poly::difference(background(l), ink(l), Rule::NonZero)
}
