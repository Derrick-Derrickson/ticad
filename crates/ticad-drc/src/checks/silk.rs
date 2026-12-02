//! Silkscreen checks, after KiCad: silk over a solder mask opening or exposed copper
//! (`silk_over_copper`, REQ_RUL_086) and silk-to-silk clearance (`silk_overlap`, REQ_RUL_087).

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, Violation};
use ticad_geom::par::{one_task, Cancelled, NoCtx, TaskCtx};
use ticad_geom::prim::{gap, pt_in_poly, Prim, P};
use ticad_geom::ItemRef;
use ticad_model::annot::vars::{resolved_graphic, resolved_text};
use ticad_model::*;

/// Silkscreen over solder mask opening or exposed copper check (REQ_RUL_086).
pub struct SilkOverCopperCheck;

impl Check for SilkOverCopperCheck {
    fn id(&self) -> &'static str {
        "silk_over_copper"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        silk_over_copper_in(ctx.board, ctx.task)
    }
}

/// Silk-to-silk clearance check, including reference designators (REQ_RUL_087).
pub struct SilkClearanceCheck;

impl Check for SilkClearanceCheck {
    fn id(&self) -> &'static str {
        "silk_overlap"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        silk_clearance_in(ctx.board, ctx.task)
    }
}

/// Registers silkscreen DRC checks.
pub fn register(reg: &mut Registry) {
    reg.register(SilkOverCopperCheck);
    reg.register(SilkClearanceCheck);
}

/// Board graphics or texts per silk task. The chunks only bound the task length (T1.158: a task
/// must stay well under the 50 ms the scheduler allows on the reference board); the outputs are
/// joined in chunk order, so the result does not depend on them.
const SILK_CHUNK_GRAPHICS: usize = 400;
/// Footprints per silk task (each holds several silk graphics and pads).
const SILK_CHUNK_FOOTPRINTS: usize = 100;
/// Silk items per check task.
pub(crate) const SILK_CHUNK_ITEMS: usize = 200;

pub(crate) struct SilkItem {
    pub(crate) item: ItemRef,
    pub(crate) layer: LayerId,
    pub(crate) prims: Vec<Prim>,
    pub(crate) bbox: Rect,
    pub(crate) is_text: bool,
    pub(crate) parent: Option<u32>,
}

pub(crate) fn bbox_of(prims: &[Prim]) -> Rect {
    prims.iter().fold(Rect::EMPTY, |r, p| r.union(&p.bbox()))
}

/// Text in an outline font: ticad only has KiCad's stroke font, so its shape is unknown.
fn outline_font(g: &Graphic) -> bool {
    matches!(&g.geom, GraphicGeom::Text { face: Some(_), .. })
}

/// The silk items, in a fixed order (board graphics, board texts, then each footprint's graphics).
/// Each item's primitives are built by its own task (T1.153: this was one serial loop over every
/// silk item of the board).
pub(crate) fn silk_items_in(b: &Board, ctx: &dyn TaskCtx) -> Result<Vec<SilkItem>, Cancelled> {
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
                out.push(SilkItem {
                    item: ItemRef::Graphic(i as u32),
                    layer: g.layer,
                    bbox: bbox_of(&prims),
                    prims,
                    is_text: matches!(g.geom, GraphicGeom::Text { .. }),
                    parent: None,
                });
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
                out.push(SilkItem {
                    item: ItemRef::Text(i as u32),
                    layer: t.layer,
                    bbox: bbox_of(&prims),
                    prims,
                    is_text: true,
                    parent: None,
                });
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
                    out.push(SilkItem {
                        item: ItemRef::FpGraphic { fp: fi as u32, idx: gi as u32 },
                        layer: g.layer,
                        bbox: bbox_of(&prims),
                        prims,
                        is_text: matches!(g.geom, GraphicGeom::Text { .. }),
                        parent: Some(fi as u32),
                    });
                }
            }
        }
        out
    })?);
    Ok(v)
}

pub(crate) fn min_gap(a: &[Prim], b: &[Prim]) -> f64 {
    let mut best = f64::INFINITY;
    for p in a {
        for q in b {
            best = best.min(gap(p, q));
        }
    }
    best
}

pub(crate) fn anchor(prims: &[Prim]) -> Point {
    let a = prims[0].anchor();
    Point::new(a.x as i64, a.y as i64)
}

pub use crate::checks::edge::silk_edge_clearance;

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
    let grid = one_task(ctx, || {
        SpatialGrid::new(openings.iter().map(|(_, side, _, bb)| (*side, *bb)), req as Nm + 1)
    })?;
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

/// Silkscreen objects, including reference designators, closer than the silkscreen clearance.
pub fn silk_clearance(b: &Board) -> Vec<Violation> {
    silk_clearance_in(b, &NoCtx).expect("no cancellation")
}

pub(crate) fn silk_clearance_in(b: &Board, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let req = b.rules.min_silk_clearance.max(0) as f64;
    let items = silk_items_in(b, ctx)?;
    let grid = one_task(ctx, || {
        SpatialGrid::new(items.iter().map(|s| (s.layer, s.bbox)), req as Nm + 1)
    })?;
    par_chunks(items.len(), SILK_CHUNK_ITEMS, ctx, |r| {
        let mut out = Vec::new();
        for i in r {
            let s = &items[i];
            for k in grid.near(s.layer, &s.bbox) {
                if k as usize <= i {
                    continue;
                }
                let other = &items[k as usize];
                if other.layer != s.layer {
                    continue;
                }
                // Non-text graphics of the same parent (board or one footprint) routinely join at corners.
                if s.parent == other.parent && !s.is_text && !other.is_text {
                    continue;
                }
                if !other.bbox.inflate(req as Nm + 1).intersects(&s.bbox) {
                    continue;
                }
                let g = min_gap(&s.prims, &other.prims);
                if g < req - crate::DRC_EPSILON {
                    out.push(Violation::new(
                        b,
                        "silk_overlap",
                        "silkscreen clearance",
                        vec![s.item, other.item],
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
const GRID_CELL: Nm = 5_000_000;

/// Items bucketed by `(side, cell)` of their bounding boxes grown by `pad` nm.
struct SpatialGrid {
    cells: std::collections::HashMap<(u8, Nm, Nm), Vec<u32>>,
}

impl SpatialGrid {
    fn new(items: impl Iterator<Item = (LayerId, Rect)>, pad: Nm) -> SpatialGrid {
        let mut cells: std::collections::HashMap<(u8, Nm, Nm), Vec<u32>> = std::collections::HashMap::new();
        for (k, (side, bb)) in items.enumerate() {
            let r = bb.inflate(pad);
            for cy in r.min.y.div_euclid(GRID_CELL)..=r.max.y.div_euclid(GRID_CELL) {
                for cx in r.min.x.div_euclid(GRID_CELL)..=r.max.x.div_euclid(GRID_CELL) {
                    cells.entry((side.0, cx, cy)).or_default().push(k as u32);
                }
            }
        }
        SpatialGrid { cells }
    }
    /// Items on `side` whose grown box shares a cell with `r`, ascending and distinct.
    fn near(&self, side: LayerId, r: &Rect) -> Vec<u32> {
        let mut v = Vec::new();
        for cy in r.min.y.div_euclid(GRID_CELL)..=r.max.y.div_euclid(GRID_CELL) {
            for cx in r.min.x.div_euclid(GRID_CELL)..=r.max.x.div_euclid(GRID_CELL) {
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
