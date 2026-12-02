//! Text rendering: the model's one layout (`TextItem::layout`) drawn as capsules, or as the
//! knockout polygon of `ticad_geom::text::knockout`. A text that names an outline font is drawn as
//! its glyph polygons (`ticad_model::font`), with the stroke font as the fallback. A text box's
//! frame is drawn in either case.

use crate::classes::ObjectClass;
use crate::scene::{fill_poly, LayerGeom};
use ticad_geom::text::knockout;
use ticad_model::annot::{TextItem, TextLayout};
use ticad_model::font::{outline_for, FontDb, TextOutline};
use ticad_model::{NetId, Point};

/// Draws a text or text box. The outline font comes from `fonts`, which the caller owns; a text
/// with no outline font draws its model layout as before.
pub fn text_item(fonts: &FontDb, g: &mut LayerGeom, t: &TextItem, parent_pos: Point, parent_angle: f64, class: ObjectClass) {
    let l: TextLayout = t.layout(parent_pos, parent_angle);
    match outline_for(fonts, t, parent_pos, parent_angle) {
        TextOutline::Outline(polys) => {
            let refs: Vec<&[Point]> = polys.iter().map(Vec::as_slice).collect();
            fill_poly(g, &refs, NetId::NONE, class);
            frame(g, &l, class);
        }
        TextOutline::Stroke { .. } => text_layout(g, &l, class),
    }
}

/// Draws an already laid-out text (a table cell, for one) with the stroke font. A knocked-out
/// text draws its knockout polygon in place of the strokes; a text box adds its frame.
pub fn text_layout(g: &mut LayerGeom, l: &TextLayout, class: ObjectClass) {
    let r = (l.pen as f64 / 2e6) as f32;
    if l.knockout {
        let rings: Vec<Vec<Point>> = knockout(l).rings().into_iter().map(|ring| ring.into_iter().map(|p| Point::new(p.x.round() as i64, p.y.round() as i64)).collect()).collect();
        let refs: Vec<&[Point]> = rings.iter().map(Vec::as_slice).collect();
        fill_poly(g, &refs, NetId::NONE, class);
    } else {
        push_strokes(g, &l.strokes, r, class);
    }
    frame(g, l, class);
}

fn frame(g: &mut LayerGeom, l: &TextLayout, class: ObjectClass) {
    let r = (l.pen as f64 / 2e6) as f32;
    for &(a, b) in &l.frame {
        g.push_cap(a, b, r, NetId::NONE, class);
    }
}

fn push_strokes(g: &mut LayerGeom, strokes: &[Vec<Point>], r: f32, class: ObjectClass) {
    for pts in strokes {
        if pts.len() == 1 {
            g.push_cap(pts[0], pts[0], r, NetId::NONE, class);
        }
        for w in pts.windows(2) {
            g.push_cap(w[0], w[1], r, NetId::NONE, class);
        }
    }
}
