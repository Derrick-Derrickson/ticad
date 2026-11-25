//! Text rendering: the model's one layout (`TextItem::layout`) drawn as capsules, or as the
//! knockout polygon of `ticad_geom::text::knockout`.

use crate::scene::{cap, fill_poly, LayerGeom};
use ticad_geom::text::knockout;
use ticad_model::annot::{TextItem, TextLayout};
use ticad_model::{NetId, Point};

/// Draws a text or text box from its model layout (the same strokes the checks use). A
/// knocked-out text draws its knockout polygon in place of the strokes; a text box adds its frame.
pub fn text_item(g: &mut LayerGeom, t: &TextItem, parent_pos: Point, parent_angle: f64) {
    text_layout(g, &t.layout(parent_pos, parent_angle));
}

/// Draws an already laid-out text (a table cell, for one), as [`text_item`] draws a text.
pub fn text_layout(g: &mut LayerGeom, l: &TextLayout) {
    let r = (l.pen as f64 / 2e6) as f32;
    if l.knockout {
        let rings: Vec<Vec<Point>> = knockout(&l).rings().into_iter().map(|ring| ring.into_iter().map(|p| Point::new(p.x.round() as i64, p.y.round() as i64)).collect()).collect();
        let refs: Vec<&[Point]> = rings.iter().map(Vec::as_slice).collect();
        fill_poly(g, &refs, NetId::NONE);
    } else {
        push_strokes(g, &l.strokes, r);
    }
    for &(a, b) in &l.frame {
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
