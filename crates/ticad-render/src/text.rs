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
    let cap_start = g.caps.len();
    let tri_start = g.tris.len() / 3;
    let l: TextLayout = t.layout(parent_pos, parent_angle);
    match outline_for(fonts, t, parent_pos, parent_angle) {
        TextOutline::Outline(polys) => {
            let refs: Vec<&[Point]> = polys.iter().map(Vec::as_slice).collect();
            fill_poly(g, &refs, NetId::NONE, class);
            frame(g, &l, class);
        }
        TextOutline::Stroke { .. } => text_layout_inner(g, &l, class),
    }
    let height_mm = (t.size.1.abs() as f64 / 1e6) as f32;
    record_text_ranges(g, cap_start, tri_start, height_mm);
}

/// Draws an already laid-out text (a table cell, for one) with the stroke font. A knocked-out
/// text draws its knockout polygon in place of the strokes; a text box adds its frame.
pub fn text_layout(g: &mut LayerGeom, l: &TextLayout, class: ObjectClass) {
    let cap_start = g.caps.len();
    let tri_start = g.tris.len() / 3;
    text_layout_inner(g, l, class);
    let height_mm = layout_height_mm(l);
    record_text_ranges(g, cap_start, tri_start, height_mm);
}

fn text_layout_inner(g: &mut LayerGeom, l: &TextLayout, class: ObjectClass) {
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

fn record_text_ranges(g: &mut LayerGeom, cap_start: usize, tri_start: usize, height_mm: f32) {
    let cap_end = g.caps.len();
    if cap_end > cap_start {
        g.text_cap_ranges.push((cap_start..cap_end, height_mm));
    }
    let tri_end = g.tris.len() / 3;
    if tri_end > tri_start {
        g.text_tri_ranges.push((tri_start..tri_end, height_mm));
    }
}

fn layout_height_mm(l: &TextLayout) -> f32 {
    let mut min_y = i64::MAX;
    let mut max_y = i64::MIN;
    for pts in &l.strokes {
        for p in pts {
            min_y = min_y.min(p.y);
            max_y = max_y.max(p.y);
        }
    }
    for &(a, b) in &l.frame {
        min_y = min_y.min(a.y).min(b.y);
        max_y = max_y.max(a.y).max(b.y);
    }
    if min_y <= max_y {
        ((max_y - min_y + l.pen) as f64 / 1e6) as f32
    } else {
        (l.pen as f64 / 1e6) as f32
    }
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
