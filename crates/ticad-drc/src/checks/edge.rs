//! Board edge, internal cut-out, and slot clearance checks (REQ_RUL_047, REQ_BRD_021).

use std::collections::HashSet;

use ticad_geom::par::{one_task, Cancelled, NoCtx, TaskCtx};
use ticad_geom::prim::Prim;
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::annot::vars::resolved_graphic;
use ticad_model::{Board, Graphic, LayerId, Nm, Point, Rect};
use ticad_rules::Resolver;

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::checks::holes::holes;
use crate::silk::{anchor as silk_anchor, bbox_of, min_gap, silk_items_in, SILK_CHUNK_ITEMS};
use crate::{anchor, par_chunks, DrcOptions, Violation, DRC_EPSILON};

/// Copper and drilled-hole clearance against board outline, internal cut-outs, and slots.
pub struct EdgeClearanceCheck;

impl Check for EdgeClearanceCheck {
    fn id(&self) -> &'static str {
        "copper_edge_clearance"
    }

    fn unit(&self) -> Unit {
        Unit::Tile
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        let opts = DrcOptions { region: scope, ..ctx.options.clone() };
        edge_clearance_in(ctx.board, ctx.index, &opts, ctx.task)
    }
}

/// Silkscreen clearance against board outline, internal cut-outs, and slots.
pub struct SilkEdgeClearanceCheck;

impl Check for SilkEdgeClearanceCheck {
    fn id(&self) -> &'static str {
        "silk_edge_clearance"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        silk_edge_clearance_in(ctx.board, ctx.task)
    }
}

/// Registers board-edge clearance checks.
pub fn register(reg: &mut Registry) {
    reg.register(EdgeClearanceCheck);
    reg.register(SilkEdgeClearanceCheck);
}

/// All `Edge.Cuts` primitives (outer contours, internal cut-outs, and slots) with exact arcs.
pub fn edge_prims(b: &Board) -> Vec<Prim> {
    let mut v = Vec::new();
    let mut add = |g: &Graphic| {
        let mut g = g.clone();
        g.width = 0;
        g.filled = false;
        v.extend(ticad_geom::index::graphic_prims(&g).into_iter().filter(|p| !matches!(p, Prim::Poly { .. })));
    };
    for g in b.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS) {
        add(&resolved_graphic(b, None, g));
    }
    for f in &b.footprints {
        for (_, g) in f.board_graphics().filter(|(_, g)| g.layer == LayerId::EDGE_CUTS) {
            add(&resolved_graphic(b, Some(f), g));
        }
    }
    v
}

/// Board edges (`Edge.Cuts` and `Margin`) as `(item, primitives)` with exact arcs.
fn edge_items(b: &Board) -> Vec<(ItemRef, Vec<Prim>)> {
    let is_edge = |l: LayerId| l == LayerId::EDGE_CUTS || l.name() == "Margin";
    let prims = |g: &Graphic| {
        let mut g = g.clone();
        g.width = 0;
        g.filled = false;
        ticad_geom::index::graphic_prims(&g)
            .into_iter()
            .filter(|p| !matches!(p, Prim::Poly { .. }))
            .collect::<Vec<_>>()
    };
    let mut v = Vec::new();
    for (i, g) in b.graphics.iter().enumerate().filter(|(_, g)| is_edge(g.layer)) {
        v.push((ItemRef::Graphic(i as u32), prims(&resolved_graphic(b, None, g))));
    }
    for (fi, f) in b.footprints.iter().enumerate() {
        for (gi, g) in f.board_graphics().filter(|(_, g)| is_edge(g.layer)) {
            v.push((ItemRef::FpGraphic { fp: fi as u32, idx: gi as u32 }, prims(&resolved_graphic(b, Some(f), g))));
        }
    }
    v
}

/// Copper and drilled-hole clearance to the board outline, internal cut-outs, and slots.
pub fn edge_clearance(b: &Board, idx: &CopperIndex, opt: &DrcOptions) -> Vec<Violation> {
    edge_clearance_in(b, idx, opt, &NoCtx).expect("no cancellation")
}

pub fn edge_clearance_in(b: &Board, idx: &CopperIndex, opt: &DrcOptions, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let edges = edge_prims(b);
    if edges.is_empty() {
        return Ok(Vec::new());
    }
    // The required clearance is per item (the board-outline cell of its type, else the board
    // minimum); the bounding-box prefilter uses the largest of them.
    let res = Resolver::new_for_mode(b, opt.mode == crate::DrcMode::Online);
    let reach = res.max_edge_clearance(b);
    // With a zero edge clearance KiCad still flags copper/holes touching or crossing the edge.
    let violates = |g: f64, req: Nm| if req > 0 { g < req as f64 - DRC_EPSILON } else { g <= 0.0 };
    let ebox: Vec<Rect> = edges.iter().map(|e| e.bbox()).collect();

    // Zone fills against the edge: whole-board only (fills only change on a refill).
    let mut fill_v: Vec<Violation> = if opt.region.is_some() {
        Vec::new()
    } else {
        let fill_ids: Vec<usize> = idx.items.iter().enumerate().filter_map(|(i, it)| it.fill.as_ref().map(|_| i)).collect();
        let parts = ticad_geom::par::par_items(&fill_ids, ctx, |_, &fi, _| {
            let it = &idx.items[fi];
            let f = it.fill.as_ref()?;
            let req = res.edge_clearance(b, it.item, false);
            let mut best = f64::INFINITY;
            for (e, eb) in edges.iter().zip(&ebox) {
                if !eb.inflate(reach).intersects(&it.bbox) {
                    continue;
                }
                for k in 0..f.pts.len() as u32 {
                    let (a, c) = f.edge(k);
                    best = best.min(ticad_geom::gap(&Prim::Cap { a, b: c, r: 0.0 }, e));
                }
            }
            violates(best, req).then(|| {
                Violation::new(
                    b,
                    "copper_edge_clearance",
                    "copper to edge clearance",
                    vec![it.item],
                    Point::new(f.pts[0].x as i64, f.pts[0].y as i64),
                    it.layers.iter().next(),
                    Some(req),
                    Some(best.max(0.0) as Nm),
                )
            })
        })?;
        parts.into_iter().flatten().collect()
    };

    let mut v: Vec<Violation> = par_chunks(idx.items.len(), 2000, ctx, |r| {
        let mut out = Vec::new();
        for it in &idx.items[r] {
            if it.fill.is_some() || !opt.region.is_none_or(|reg| reg.intersects(&it.bbox)) {
                continue;
            }
            let req = res.edge_clearance(b, it.item, it.hole_only);
            let mut best = f64::INFINITY;
            for (e, eb) in edges.iter().zip(&ebox) {
                if !eb.inflate(reach).intersects(&it.bbox) {
                    continue;
                }
                for p in &it.prims {
                    best = best.min(ticad_geom::gap(p, e));
                }
            }
            if violates(best, req) {
                out.push(Violation::new(
                    b,
                    "copper_edge_clearance",
                    "copper to edge clearance",
                    vec![it.item],
                    anchor(&it.prims),
                    it.layers.iter().next(),
                    Some(req),
                    Some(best.max(0.0) as Nm),
                ));
            }
        }
        out
    })?;

    let seen_items: HashSet<ItemRef> = v.iter().flat_map(|vio| vio.items.iter().copied()).collect();
    let all_holes = one_task(ctx, || holes(b))?;
    let mut hole_v: Vec<Violation> = par_chunks(all_holes.len(), 500, ctx, |r| {
        let mut out = Vec::new();
        for &(item, a, b_pt, rad) in &all_holes[r] {
            if seen_items.contains(&item) {
                continue;
            }
            let prim = Prim::Cap { a, b: b_pt, r: rad };
            let hbox = prim.bbox();
            if !opt.region.is_none_or(|reg| reg.intersects(&hbox)) {
                continue;
            }
            let req = res.edge_clearance(b, item, true);
            let mut best = f64::INFINITY;
            for (e, eb) in edges.iter().zip(&ebox) {
                if !eb.inflate(reach).intersects(&hbox) {
                    continue;
                }
                best = best.min(ticad_geom::gap(&prim, e));
            }
            if violates(best, req) {
                out.push(Violation::new(
                    b,
                    "copper_edge_clearance",
                    "copper to edge clearance",
                    vec![item],
                    Point::new(((a.x + b_pt.x) * 0.5) as i64, ((a.y + b_pt.y) * 0.5) as i64),
                    None,
                    Some(req),
                    Some(best.max(0.0) as Nm),
                ));
            }
        }
        out
    })?;

    v.append(&mut fill_v);
    v.append(&mut hole_v);
    Ok(v)
}

/// Silk too close to, or crossing, the board outline, internal cut-outs, or slots.
pub fn silk_edge_clearance(b: &Board) -> Vec<Violation> {
    silk_edge_clearance_in(b, &NoCtx).expect("no cancellation")
}

pub fn silk_edge_clearance_in(b: &Board, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let (es, boxes) = one_task(ctx, || {
        let es = edge_items(b);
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
            if g <= 0.0 || g < req - DRC_EPSILON {
                out.push(Violation::new(
                    b,
                    "silk_edge_clearance",
                    "silkscreen to edge clearance",
                    vec![e, s.item],
                    silk_anchor(&s.prims),
                    Some(s.layer),
                    Some(req as Nm),
                    Some(g.max(0.0) as Nm),
                ));
            }
        }
        out
    })
}

/// All closed board bodies on `Edge.Cuts` (outer contour with its holes).
pub fn board_bodies(b: &Board) -> Vec<ticad_geom::contour::Body> {
    ticad_geom::contour::chain(b).bodies
}

/// First closed board body's outer contour on `Edge.Cuts` (first-body only; use [`board_bodies`] for multi-body boards).
pub fn board_outline_poly(b: &Board) -> Option<Vec<ticad_geom::prim::P>> {
    board_bodies(b).into_iter().next().map(|body| body.outer)
}
