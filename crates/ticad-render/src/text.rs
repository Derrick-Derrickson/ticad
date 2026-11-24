//! Text rendering: strokes from the shared model stroke font, drawn as capsules.

use crate::scene::{cap, LayerGeom};
use ticad_model::annot::TextItem;
use ticad_model::{NetId, Nm, Point};

pub use ticad_model::text::line_width;

#[allow(clippy::too_many_arguments)]
pub fn stroke_text(g: &mut LayerGeom, at: Point, text: &str, size: (Nm, Nm), thickness: Nm, angle: f64, mirror: bool, justify: &str) {
    let r = (thickness as f64 / 2e6) as f32;
    let (strokes, _) = ticad_model::text::stroke(at, text, size, thickness, angle, mirror, justify);
    push_strokes(g, &strokes, r);
}

/// Draws a text or text box item from its model layout (the same strokes the checks use). The
/// knockout flag is not drawn here; see `TextLayout::knockout`.
pub fn text_item(g: &mut LayerGeom, t: &TextItem, parent_pos: Point, parent_angle: f64) {
    let l = t.layout(parent_pos, parent_angle);
    let r = (l.pen as f64 / 2e6) as f32;
    push_strokes(g, &l.strokes, r);
    for (a, b) in l.frame {
        g.caps.push(cap(a, b, r, NetId::NONE));
    }
}

fn push_strokes(g: &mut LayerGeom, strokes: &[Vec<Point>], r: f32) {
    for pts in strokes {
        if pts.len() == 1 {
            g.caps.push(cap(pts[0], pts[0], r, NetId::NONE));
        }
        for w in pts.windows(2) {
            g.caps.push(cap(w[0], w[1], r, NetId::NONE));
        }
    }
}
