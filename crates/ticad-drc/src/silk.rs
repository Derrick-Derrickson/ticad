//! Silkscreen checks, after KiCad: silk clipped by the board edge (`silk_edge_clearance`) and
//! silk over a solder mask opening (`silk_over_copper`).

use ticad_model::annot::vars::{resolved_graphic, resolved_text};
use crate::{par_chunks, Violation};
use ticad_geom::par::{one_task, Cancelled, NoCtx, TaskCtx};
use ticad_geom::prim::{gap, pt_in_poly, Prim, P};
use ticad_geom::ItemRef;
use ticad_model::*;

/// Board graphics or texts per silk task. The chunks only bound the task length (T1.158: a task
/// must stay well under the 50 ms the scheduler allows on the reference board); the outputs are
/// joined in chunk order, so the result does not depend on them.
const SILK_CHUNK_GRAPHICS: usize = 400;
/// Footprints per silk task (each holds several silk graphics and pads).
const SILK_CHUNK_FOOTPRINTS: usize = 100;
/// Silk items per check task.
const SILK_CHUNK_ITEMS: usize = 200;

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

/// The silk items, in a fixed order (board graphics, board texts, then each footprint's graphics).
/// Each item's primitives are built by its own task (T1.153: this was one serial loop over every
/// silk item of the board).
fn silk_items_in(b: &Board, ctx: &dyn TaskCtx) -> Result<Vec<SilkItem>, Cancelled> {
    let silk = |l: LayerId| l == LayerId::F_SILKS || l == LayerId::B_SILKS;
    let mut v: Vec<SilkItem> = par_chunks(b.graphics.len(), SILK_CHUNK_GRAPHICS, ctx, |r| {
        let mut out = Vec::new();
        for i in r {
            let g = &b.graphics[i];
            if !silk(g.layer) || outline_font(g) {
                continue;
            }
            let prims = ticad_geom::index::graphic_prims(&resolved_graphic(b, None, g));
            if !prims.is_empty() {
                out.push(SilkItem { item: ItemRef::Graphic(i as u32), layer: g.layer, bbox: bbox_of(&prims), prims });
            }
        }
        out
    })?;
    v.extend(par_chunks(b.texts.len(), SILK_CHUNK_GRAPHICS, ctx, |r| {
        let mut out = Vec::new();
        for i in r {
            let t = &b.texts[i];
            if !silk(t.layer) {
                continue;
            }
            let prims = ticad_geom::index::text_prims(&resolved_text(b, None, t));
            if !prims.is_empty() {
                out.push(SilkItem { item: ItemRef::Text(i as u32), layer: t.layer, bbox: bbox_of(&prims), prims });
            }
        }
        out
    })?);
    v.extend(par_chunks(b.footprints.len(), SILK_CHUNK_FOOTPRINTS, ctx, |r| {
        let mut out = Vec::new();
        for fi in r {
            let f = &b.footprints[fi];
            for (gi, g) in f.board_graphics().filter(|(_, g)| silk(g.layer) && !outline_font(g)) {
                let prims = ticad_geom::index::graphic_prims(&resolved_graphic(b, Some(f), g));
                if !prims.is_empty() {
                    out.push(SilkItem { item: ItemRef::FpGraphic { fp: fi as u32, idx: gi as u32 }, layer: g.layer, bbox: bbox_of(&prims), prims });
                }
            }
        }
        out
    })?);
    Ok(v)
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
    silk_edge_clearance_in(b, &NoCtx).expect("no cancellation")
}

pub(crate) fn silk_edge_clearance_in(b: &Board, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let (es, boxes) = one_task(ctx, || {
        let es = edges(b);
        let boxes: Vec<Rect> = es.iter().map(|(_, ep)| bbox_of(ep)).collect();
        (es, boxes)
    })?;
    if es.is_empty() {
        return Ok(Vec::new());
    }
    let req = b.rules.min_silk_clearance as f64;
    let items = silk_items_in(b, ctx)?;
    par_chunks(items.len(), SILK_CHUNK_ITEMS, ctx, |r| {
        let mut out = Vec::new();
        for s in &items[r] {
            let mut best: Option<(f64, ItemRef)> = None;
            for ((e, ep), bb) in es.iter().zip(&boxes) {
                if !bb.inflate(req as Nm + 1).intersects(&s.bbox) {
                    continue;
                }
                let g = min_gap(&s.prims, ep);
                if best.is_none_or(|(d, _)| g < d) {
                    best = Some((g, *e));
                }
            }
            // With no clearance set, only touching or crossing counts (KiCad's collide test).
            let Some((g, e)) = best else { continue };
            if g <= 0.0 || g < req - crate::DRC_EPSILON {
                out.push(Violation::new(
                    b,
                    "silk_edge_clearance",
                    "silkscreen to edge clearance",
                    vec![e, s.item],
                    anchor(&s.prims),
                    Some(s.layer),
                    Some(req as Nm),
                    Some(g.max(0.0) as Nm),
                ));
            }
        }
        out
    })
}

/// Silk over a pad's solder mask opening (the pad's shape on the mask layer), for pads inside
/// the board. KiCad's individual-item test (used when the board sets no minimum mask web).
pub fn silk_over_copper(b: &Board) -> Vec<Violation> {
    silk_over_copper_in(b, &NoCtx).expect("no cancellation")
}

pub(crate) fn silk_over_copper_in(b: &Board, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let (outline, outline_edges) = one_task(ctx, || {
        let outline: Option<Vec<P>> = ticad_route_outline(b);
        let outline_edges: Vec<Prim> = outline.as_deref().map(outline_prims).unwrap_or_default();
        (outline, outline_edges)
    })?;
    let req = b.rules.min_silk_clearance.max(0) as f64;
    // Mask openings per side: (pad, prims grown by the mask margin, bbox).
    type Opening = (ItemRef, LayerId, Vec<Prim>, Rect);
    let mut openings: Vec<Opening> = par_chunks(b.footprints.len(), SILK_CHUNK_FOOTPRINTS, ctx, |r| {
        let mut out: Vec<Opening> = Vec::new();
        for fi in r {
            let f = &b.footprints[fi];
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
                        if !pt_in_poly(P::from(c), o) && min_gap(&prims, &outline_edges) > 0.0 {
                            continue;
                        }
                    }
                    let bb = bbox_of(&prims);
                    out.push((ItemRef::Pad { fp: fi as u32, pad: pi as u32 }, silk, prims, bb));
                }
            }
        }
        out
    })?;
    // Graphics drawn on a mask layer are openings too.
    let mask_side = |l: LayerId| match l {
        LayerId::F_MASK => Some(LayerId::F_SILKS),
        LayerId::B_MASK => Some(LayerId::B_SILKS),
        _ => None,
    };
    openings.extend(par_chunks(b.graphics.len(), SILK_CHUNK_GRAPHICS, ctx, |r| {
        let mut out = Vec::new();
        for i in r {
            let g = &b.graphics[i];
            let Some(side) = mask_side(g.layer) else { continue };
            let prims = ticad_geom::index::graphic_prims(&resolved_graphic(b, None, g));
            if !prims.is_empty() {
                let bb = bbox_of(&prims);
                out.push((ItemRef::Graphic(i as u32), side, prims, bb));
            }
        }
        out
    })?);
    openings.extend(par_chunks(b.texts.len(), SILK_CHUNK_GRAPHICS, ctx, |r| {
        let mut out = Vec::new();
        for i in r {
            let t = &b.texts[i];
            let Some(side) = mask_side(t.layer) else { continue };
            let prims = ticad_geom::index::text_prims(&resolved_text(b, None, t));
            if !prims.is_empty() {
                let bb = bbox_of(&prims);
                out.push((ItemRef::Text(i as u32), side, prims, bb));
            }
        }
        out
    })?);
    openings.extend(par_chunks(b.footprints.len(), SILK_CHUNK_FOOTPRINTS, ctx, |r| {
        let mut out = Vec::new();
        for fi in r {
            let f = &b.footprints[fi];
            for (gi, g) in f.board_graphics() {
                let Some(side) = mask_side(g.layer) else { continue };
                let prims = ticad_geom::index::graphic_prims(&resolved_graphic(b, Some(f), g));
                if !prims.is_empty() {
                    let bb = bbox_of(&prims);
                    out.push((ItemRef::FpGraphic { fp: fi as u32, idx: gi as u32 }, side, prims, bb));
                }
            }
        }
        out
    })?);
    // The openings by grid cell (per side), so that a silk item looks only at the openings near it.
    // A cell lists opening numbers in ascending order, and a silk item visits the candidates in
    // that order, so its violations come out in the order of the full scan.
    let grid = one_task(ctx, || OpeningGrid::new(&openings, req as Nm + 1))?;
    let items = silk_items_in(b, ctx)?;
    par_chunks(items.len(), SILK_CHUNK_ITEMS, ctx, |r| {
        let mut out = Vec::new();
        for s in &items[r] {
            for k in grid.near(s.layer, &s.bbox) {
                let (pad, side, prims, bb) = &openings[k as usize];
                if *side != s.layer || !bb.inflate(req as Nm + 1).intersects(&s.bbox) {
                    continue;
                }
                let g = min_gap(&s.prims, prims);
                // Strict, as KiCad's collide: silk just touching an opening is fine.
                if g < req - crate::DRC_EPSILON {
                    out.push(Violation::new(
                        b,
                        "silk_over_copper",
                        "silkscreen over copper",
                        vec![s.item, *pad],
                        anchor(&s.prims),
                        Some(s.layer),
                        Some(req as Nm),
                        Some(g.max(0.0) as Nm),
                    ));
                }
            }
        }
        out
    })
}

/// Side of a grid cell, in nm.
const OPENING_CELL: Nm = 5_000_000;

/// The mask openings bucketed by (side, cell) of their boxes grown by `pad` nm.
struct OpeningGrid {
    cells: std::collections::HashMap<(u8, Nm, Nm), Vec<u32>>,
}

impl OpeningGrid {
    fn new(openings: &[(ItemRef, LayerId, Vec<Prim>, Rect)], pad: Nm) -> OpeningGrid {
        let mut cells: std::collections::HashMap<(u8, Nm, Nm), Vec<u32>> = std::collections::HashMap::new();
        for (k, (_, side, _, bb)) in openings.iter().enumerate() {
            let r = bb.inflate(pad);
            for cy in r.min.y.div_euclid(OPENING_CELL)..=r.max.y.div_euclid(OPENING_CELL) {
                for cx in r.min.x.div_euclid(OPENING_CELL)..=r.max.x.div_euclid(OPENING_CELL) {
                    cells.entry((side.0, cx, cy)).or_default().push(k as u32);
                }
            }
        }
        OpeningGrid { cells }
    }
    /// The openings on `side` whose grown box shares a cell with `r`, ascending and distinct.
    fn near(&self, side: LayerId, r: &Rect) -> Vec<u32> {
        let mut v = Vec::new();
        for cy in r.min.y.div_euclid(OPENING_CELL)..=r.max.y.div_euclid(OPENING_CELL) {
            for cx in r.min.x.div_euclid(OPENING_CELL)..=r.max.x.div_euclid(OPENING_CELL) {
                if let Some(c) = self.cells.get(&(side.0, cx, cy)) {
                    v.extend_from_slice(c);
                }
            }
        }
        v.sort_unstable();
        v.dedup();
        v
    }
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
