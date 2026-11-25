//! Silkscreen checks, after KiCad: silk clipped by the board edge (`silk_edge_clearance`) and
//! silk over a solder mask opening (`silk_over_copper`).

use ticad_model::annot::vars::{resolved_graphic, resolved_text};
use crate::{fan_some, fan_vecs, Violation};
use ticad_geom::prim::{gap, pt_in_poly, Prim, P};
use ticad_geom::ItemRef;
use ticad_model::*;

struct SilkItem {
    item: ItemRef,
    layer: LayerId,
    prims: Vec<Prim>,
    bbox: Rect,
}

fn bbox_of(prims: &[Prim]) -> Rect {
    prims.iter().fold(Rect::EMPTY, |r, p| r.union(&p.bbox()))
}

/// Text in an outline font: ticad only has KiCad's stroke font, so its shape is unknown.
fn outline_font(g: &Graphic) -> bool {
    matches!(&g.geom, GraphicGeom::Text { face: Some(_), .. })
}

fn silk_items(b: &Board) -> Vec<SilkItem> {
    let silk = |l: LayerId| l == LayerId::F_SILKS || l == LayerId::B_SILKS;
    let mut v = Vec::new();
    for (i, g) in b.graphics.iter().enumerate().filter(|(_, g)| silk(g.layer) && !outline_font(g)) {
        let prims = ticad_geom::index::graphic_prims(&resolved_graphic(b, None, g));
        v.push(SilkItem { item: ItemRef::Graphic(i as u32), layer: g.layer, bbox: bbox_of(&prims), prims });
    }
    for (ti, t) in b.texts.iter().enumerate().filter(|(_, t)| silk(t.layer)) {
        let prims = ticad_geom::index::text_prims(&resolved_text(b, None, t));
        v.push(SilkItem { item: ItemRef::Text(ti as u32), layer: t.layer, bbox: bbox_of(&prims), prims });
    }
    for (fi, f) in b.footprints.iter().enumerate() {
        for (gi, g) in f.board_graphics().filter(|(_, g)| silk(g.layer) && !outline_font(g)) {
            let prims = ticad_geom::index::graphic_prims(&resolved_graphic(b, Some(f), g));
            v.push(SilkItem { item: ItemRef::FpGraphic { fp: fi as u32, idx: gi as u32 }, layer: g.layer, bbox: bbox_of(&prims), prims });
        }
    }
    v.retain(|s| !s.prims.is_empty());
    v
}

/// Board edges (Edge.Cuts and Margin) as (item, primitives).
fn edges(b: &Board) -> Vec<(ItemRef, Vec<Prim>)> {
    let edge = |l: LayerId| l == LayerId::EDGE_CUTS || l.name() == "Margin";
    let prims = |g: &Graphic| {
        let mut g = g.clone();
        g.width = 0;
        ticad_geom::index::graphic_prims(&g).into_iter().filter(|p| !matches!(p, Prim::Poly { .. })).collect::<Vec<_>>()
    };
    let mut v = Vec::new();
    for (i, g) in b.graphics.iter().enumerate().filter(|(_, g)| edge(g.layer)) {
        v.push((ItemRef::Graphic(i as u32), prims(&resolved_graphic(b, None, g))));
    }
    for (fi, f) in b.footprints.iter().enumerate() {
        for (gi, g) in f.board_graphics().filter(|(_, g)| edge(g.layer)) {
            v.push((ItemRef::FpGraphic { fp: fi as u32, idx: gi as u32 }, prims(&resolved_graphic(b, Some(f), g))));
        }
    }
    v
}

fn min_gap(a: &[Prim], b: &[Prim]) -> f64 {
    let mut best = f64::INFINITY;
    for p in a {
        for q in b {
            best = best.min(gap(p, q));
        }
    }
    best
}

fn anchor(prims: &[Prim]) -> Point {
    let a = prims[0].anchor();
    Point::new(a.x as i64, a.y as i64)
}

/// Silk too close to, or crossing, the board edge. One violation per silk item (nearest edge).
pub fn silk_edge_clearance(b: &Board) -> Vec<Violation> {
    let es = edges(b);
    if es.is_empty() {
        return Vec::new();
    }
    let req = b.rules.min_silk_clearance as f64;
    // One task per silk item; each reads the edge list and writes only its own violation.
    fan_some(&silk_items(b), |s| {
        let mut best: Option<(f64, ItemRef)> = None;
        for (e, ep) in &es {
            let bb = bbox_of(ep);
            if !bb.inflate(req as Nm + 1).intersects(&s.bbox) {
                continue;
            }
            let g = min_gap(&s.prims, ep);
            if best.is_none_or(|(d, _)| g < d) {
                best = Some((g, *e));
            }
        }
        // With no clearance set, only touching or crossing counts (KiCad's collide test).
        let (g, e) = best?;
        (g <= 0.0 || g < req - crate::DRC_EPSILON).then(|| Violation { kind: "silk_edge_clearance", items: vec![e, s.item], pos: anchor(&s.prims), layer: Some(s.layer), required: Some(req as Nm), actual: Some(g.max(0.0) as Nm) })
    })
}

/// Silk over a pad's solder mask opening (the pad's shape on the mask layer), for pads inside
/// the board. KiCad's individual-item test (used when the board sets no minimum mask web).
pub fn silk_over_copper(b: &Board) -> Vec<Violation> {
    let outline: Option<Vec<P>> = ticad_route_outline(b);
    let req = b.rules.min_silk_clearance.max(0) as f64;
    // Mask openings per side: (pad, prims grown by the mask margin, bbox).
    let mut openings: Vec<(ItemRef, LayerId, Vec<Prim>, Rect)> = Vec::new();
    for (fi, f) in b.footprints.iter().enumerate() {
        for (pi, p) in f.pads.iter().enumerate() {
            // KiCad tests silk against the pad's shape on the mask layer, which (checked with its
            // pcbnew module) does not include the mask expansion.
            let margin = 0;
            for (mask, silk) in [(LayerId::F_MASK, LayerId::F_SILKS), (LayerId::B_MASK, LayerId::B_SILKS)] {
                if !p.layers.contains(mask) {
                    continue;
                }
                let mut prims = ticad_geom::index::pad_prims(p);
                for q in &mut prims {
                    grow(q, margin as f64);
                }
                if prims.is_empty() {
                    continue;
                }
                // Only openings on the board count.
                if let Some(o) = &outline {
                    let c = p.pos;
                    if !pt_in_poly(P::from(c), o) && min_gap(&prims, &outline_prims(o)) > 0.0 {
                        continue;
                    }
                }
                let bb = bbox_of(&prims);
                openings.push((ItemRef::Pad { fp: fi as u32, pad: pi as u32 }, silk, prims, bb));
            }
        }
    }
    // Graphics drawn on a mask layer are openings too.
    let mask_side = |l: LayerId| match l {
        LayerId::F_MASK => Some(LayerId::F_SILKS),
        LayerId::B_MASK => Some(LayerId::B_SILKS),
        _ => None,
    };
    for (i, g) in b.graphics.iter().enumerate() {
        if let Some(side) = mask_side(g.layer) {
            let prims = ticad_geom::index::graphic_prims(&resolved_graphic(b, None, g));
            if !prims.is_empty() {
                openings.push((ItemRef::Graphic(i as u32), side, prims.clone(), bbox_of(&prims)));
            }
        }
    }
    for (ti, t) in b.texts.iter().enumerate() {
        if let Some(side) = mask_side(t.layer) {
            let prims = ticad_geom::index::text_prims(&resolved_text(b, None, t));
            if !prims.is_empty() {
                openings.push((ItemRef::Text(ti as u32), side, prims.clone(), bbox_of(&prims)));
            }
        }
    }
    for (fi, f) in b.footprints.iter().enumerate() {
        for (gi, g) in f.board_graphics() {
            if let Some(side) = mask_side(g.layer) {
                let prims = ticad_geom::index::graphic_prims(&resolved_graphic(b, Some(f), g));
                if !prims.is_empty() {
                    openings.push((ItemRef::FpGraphic { fp: fi as u32, idx: gi as u32 }, side, prims.clone(), bbox_of(&prims)));
                }
            }
        }
    }
    // One task per silk item; it checks the openings on its side and returns its own violations.
    fan_vecs(&silk_items(b), |s| {
        let mut out = Vec::new();
        for (pad, side, prims, bb) in &openings {
            if *side != s.layer || !bb.inflate(req as Nm + 1).intersects(&s.bbox) {
                continue;
            }
            let g = min_gap(&s.prims, prims);
            // Strict, as KiCad's collide: silk just touching an opening is fine.
            if g < req - crate::DRC_EPSILON {
                out.push(Violation { kind: "silk_over_copper", items: vec![s.item, *pad], pos: anchor(&s.prims), layer: Some(s.layer), required: Some(req as Nm), actual: Some(g.max(0.0) as Nm) });
            }
        }
        out
    })
}

fn grow(p: &mut Prim, d: f64) {
    match p {
        Prim::Cap { r, .. } => *r += d,
        Prim::Arc { w, .. } => *w += d,
        Prim::Poly { pts } => {
            // Convex pad polygons: push each vertex out from the centroid.
            let n = pts.len() as f64;
            let c = pts.iter().fold((0.0, 0.0), |a, q| (a.0 + q.x / n, a.1 + q.y / n));
            for q in pts.iter_mut() {
                let (dx, dy) = (q.x - c.0, q.y - c.1);
                let l = (dx * dx + dy * dy).sqrt().max(1.0);
                q.x += dx / l * d;
                q.y += dy / l * d;
            }
        }
    }
}

fn outline_prims(o: &[P]) -> Vec<Prim> {
    (0..o.len()).map(|i| Prim::Cap { a: o[i], b: o[(i + 1) % o.len()], r: 0.0 }).collect()
}

/// The board outline as one closed polygon (the largest loop of Edge.Cuts).
fn ticad_route_outline(b: &Board) -> Option<Vec<P>> {
    crate::board_outline_poly(b)
}
