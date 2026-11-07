//! Text rendering: strokes from the shared model stroke font, drawn as capsules.

use crate::scene::{cap, LayerGeom};
use ticad_model::{NetId, Nm, Point};

pub use ticad_model::text::line_width;

#[allow(clippy::too_many_arguments)]
pub fn stroke_text(g: &mut LayerGeom, at: Point, text: &str, size: (Nm, Nm), thickness: Nm, angle: f64, mirror: bool, justify: &str) {
    let r = (thickness as f64 / 2e6) as f32;
    let (strokes, _) = ticad_model::text::stroke(at, text, size, thickness, angle, mirror, justify);
    for pts in strokes {
        if pts.len() == 1 {
            g.caps.push(cap(pts[0], pts[0], r, NetId::NONE));
        }
        for w in pts.windows(2) {
            g.caps.push(cap(w[0], w[1], r, NetId::NONE));
        }
    }
}
