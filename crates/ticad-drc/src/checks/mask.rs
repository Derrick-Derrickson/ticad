//! Solder mask web, bridge, and per-footprint bridge allowance checks (ARCH_DRC_004):
//! - Solder mask web narrower than `min_mask_web` (`mask_web`, REQ_RUL_079)
//! - Solder mask opening exposing copper of two different nets (`solder_mask_bridge`, REQ_RUL_080)
//! - Per-footprint `allow_soldermask_bridges` attribute honoured (`solder_mask_bridge`, REQ_RUL_081)
//!
//! Uses [`ticad_rules::Resolver::mask_opening`] so checks and Gerber writers read the exact same
//! resolved solder mask openings.

use std::collections::{HashMap, HashSet};

use ticad_geom::index::{graphic_prims, text_prims};
use ticad_geom::par::{one_task, Cancelled, TaskCtx};
use ticad_geom::poly::{fracture, Polys};
use ticad_geom::prim::{gap, P};
use ticad_geom::{ItemRef, Prim};
use ticad_model::annot::vars::{resolved_graphic, resolved_text};
use ticad_model::{Board, LayerId, NetId, Nm, Point, Rect};
use ticad_rules::{Resolver, Side};

use crate::variant_filter::items_of_alternates;
use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, Violation, DRC_EPSILON};

const FOOTPRINT_CHUNK: usize = 100;
const ITEM_CHUNK: usize = 256;
const GRID_CELL: Nm = 5_000_000;

const MASK_SIDES: [(Side, LayerId, LayerId); 2] = [
    (Side::Top, LayerId::F_MASK, LayerId::F_CU),
    (Side::Bottom, LayerId::B_MASK, LayerId::B_CU),
];

/// Flags adjacent solder mask openings separated by a mask web narrower than `min_mask_web`
/// (REQ_RUL_079).
pub struct MaskWebCheck;

impl Check for MaskWebCheck {
    fn id(&self) -> &'static str {
        "mask_web"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        mask_web_in(ctx.board, scope, ctx.task)
    }
}

/// Flags solder mask openings that expose copper of two different nets, honouring
/// `allow_soldermask_bridges` on footprints (REQ_RUL_080, REQ_RUL_081).
pub struct SolderMaskBridgeCheck;

impl Check for SolderMaskBridgeCheck {
    fn id(&self) -> &'static str {
        "solder_mask_bridge"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        mask_bridge_in(ctx, scope)
    }
}

/// Registers solder mask web and bridge DRC checks.
pub fn register(reg: &mut Registry) {
    reg.register(MaskWebCheck);
    reg.register(SolderMaskBridgeCheck);
}

struct MaskOpening {
    item: ItemRef,
    net: Option<NetId>,
    allow_bridge: bool,
    prims: Vec<Prim>,
    bbox: Rect,
    center: Point,
}

fn prims_bbox_center(prims: &[Prim]) -> (Rect, Point) {
    let mut bb = Rect::EMPTY;
    for p in prims {
        bb = bb.union(&p.bbox());
    }
    let center = Point::new((bb.min.x + bb.max.x) / 2, (bb.min.y + bb.max.y) / 2);
    (bb, center)
}

pub(crate) fn polys_to_prims(polys: &Polys) -> Vec<Prim> {
    if polys.is_empty() {
        return Vec::new();
    }
    let rings = if polys.len() > 1 { fracture(polys) } else { polys.rings() };
    rings
        .into_iter()
        .filter(|r| r.len() >= 3)
        .map(|pts| Prim::Poly { pts })
        .collect()
}

fn collect_openings(
    b: &Board,
    side: Side,
    mask_layer: LayerId,
    ctx: &dyn TaskCtx,
) -> Result<Vec<MaskOpening>, Cancelled> {
    let res = Resolver::new(b);

    let mut openings = par_chunks(b.footprints.len(), FOOTPRINT_CHUNK, ctx, |range| {
        let mut out = Vec::new();
        for fi in range {
            let fp = &b.footprints[fi];
            for (pi, pad) in fp.pads.iter().enumerate() {
                let item = ItemRef::Pad { fp: fi as u32, pad: pi as u32 };
                let polys = res.mask_opening(b, item, side);
                let prims = polys_to_prims(&polys);
                if !prims.is_empty() {
                    let (bbox, center) = prims_bbox_center(&prims);
                    out.push(MaskOpening {
                        item,
                        net: Some(pad.net),
                        allow_bridge: fp.attrs.allow_soldermask_bridges,
                        prims,
                        bbox,
                        center,
                    });
                }
            }
            for (gi, g) in fp.board_graphics() {
                if g.layer != mask_layer {
                    continue;
                }
                let prims = graphic_prims(&resolved_graphic(b, Some(fp), g));
                if !prims.is_empty() {
                    let (bbox, center) = prims_bbox_center(&prims);
                    out.push(MaskOpening {
                        item: ItemRef::FpGraphic { fp: fi as u32, idx: gi as u32 },
                        net: None,
                        allow_bridge: fp.attrs.allow_soldermask_bridges,
                        prims,
                        bbox,
                        center,
                    });
                }
            }
        }
        out
    })?;

    openings.extend(par_chunks(b.vias.len(), ITEM_CHUNK, ctx, |range| {
        let mut out = Vec::new();
        for vi in range {
            let via = &b.vias[vi];
            let item = ItemRef::Via(vi as u32);
            let polys = res.mask_opening(b, item, side);
            let prims = polys_to_prims(&polys);
            if !prims.is_empty() {
                let (bbox, center) = prims_bbox_center(&prims);
                out.push(MaskOpening {
                    item,
                    net: Some(via.net),
                    allow_bridge: false,
                    prims,
                    bbox,
                    center,
                });
            }
        }
        out
    })?);

    openings.extend(par_chunks(b.graphics.len(), ITEM_CHUNK, ctx, |range| {
        let mut out = Vec::new();
        for gi in range {
            let g = &b.graphics[gi];
            if g.layer != mask_layer {
                continue;
            }
            let prims = graphic_prims(&resolved_graphic(b, None, g));
            if !prims.is_empty() {
                let (bbox, center) = prims_bbox_center(&prims);
                out.push(MaskOpening {
                    item: ItemRef::Graphic(gi as u32),
                    net: None,
                    allow_bridge: false,
                    prims,
                    bbox,
                    center,
                });
            }
        }
        out
    })?);

    openings.extend(par_chunks(b.texts.len(), ITEM_CHUNK, ctx, |range| {
        let mut out = Vec::new();
        for ti in range {
            let t = &b.texts[ti];
            if t.layer != mask_layer {
                continue;
            }
            let prims = text_prims(&resolved_text(b, None, t));
            if !prims.is_empty() {
                let (bbox, center) = prims_bbox_center(&prims);
                out.push(MaskOpening {
                    item: ItemRef::Text(ti as u32),
                    net: None,
                    allow_bridge: false,
                    prims,
                    bbox,
                    center,
                });
            }
        }
        out
    })?);

    for (zi, z) in b.zones.iter().enumerate() {
        if !z.layers.contains(mask_layer) {
            continue;
        }
        for (fi, (zl, pts)) in z.fills.iter().enumerate() {
            if *zl != mask_layer || pts.len() < 3 {
                continue;
            }
            let prims = vec![Prim::Poly { pts: pts.iter().copied().map(P::from).collect() }];
            let (bbox, center) = prims_bbox_center(&prims);
            openings.push(MaskOpening {
                item: ItemRef::ZoneFill { zone: zi as u32, fill: fi as u32 },
                net: None,
                allow_bridge: false,
                prims,
                bbox,
                center,
            });
        }
    }

    Ok(openings)
}

struct SpatialGrid {
    cells: HashMap<(Nm, Nm), Vec<u32>>,
}

impl SpatialGrid {
    fn new(items: &[MaskOpening], pad: Nm) -> Self {
        let mut cells: HashMap<(Nm, Nm), Vec<u32>> = HashMap::new();
        for (k, op) in items.iter().enumerate() {
            let r = op.bbox.inflate(pad);
            for cy in r.min.y.div_euclid(GRID_CELL)..=r.max.y.div_euclid(GRID_CELL) {
                for cx in r.min.x.div_euclid(GRID_CELL)..=r.max.x.div_euclid(GRID_CELL) {
                    cells.entry((cx, cy)).or_default().push(k as u32);
                }
            }
        }
        Self { cells }
    }

    fn near(&self, r: &Rect) -> Vec<u32> {
        let mut v = Vec::new();
        for cy in r.min.y.div_euclid(GRID_CELL)..=r.max.y.div_euclid(GRID_CELL) {
            for cx in r.min.x.div_euclid(GRID_CELL)..=r.max.x.div_euclid(GRID_CELL) {
                if let Some(c) = self.cells.get(&(cx, cy)) {
                    v.extend_from_slice(c);
                }
            }
        }
        v.sort_unstable();
        v.dedup();
        v
    }
}

fn min_prim_gap(a: &[Prim], b: &[Prim]) -> f64 {
    let mut best = f64::INFINITY;
    for pa in a {
        for pb in b {
            best = best.min(gap(pa, pb));
            if best <= 0.0 {
                return best;
            }
        }
    }
    best
}

fn midpoint(a: Point, b: Point) -> Point {
    Point::new((a.x + b.x) / 2, (a.y + b.y) / 2)
}

fn same_net(a: NetId, b: NetId) -> bool {
    a != NetId::NONE && a == b
}

fn canonical_pair(a: ItemRef, b: ItemRef) -> (ItemRef, ItemRef) {
    if a <= b { (a, b) } else { (b, a) }
}

fn mask_web_in(b: &Board, scope: Region, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let min_web = Resolver::new(b).min_mask_web(b);
    if min_web <= 0 {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for (side, mask_layer, _) in MASK_SIDES {
        let openings = collect_openings(b, side, mask_layer, ctx)?;
        if openings.len() < 2 {
            continue;
        }
        let grid = one_task(ctx, || SpatialGrid::new(&openings, min_web + 1))?;
        let side_v = par_chunks(openings.len(), ITEM_CHUNK, ctx, |range| {
            let mut v = Vec::new();
            for i in range {
                let a = &openings[i];
                let query_rect = a.bbox.inflate(min_web + 1);
                for j in grid.near(&query_rect) {
                    let j = j as usize;
                    if j <= i {
                        continue;
                    }
                    let op_b = &openings[j];
                    if items_of_alternates(b, a.item, op_b.item) {
                        continue;
                    }
                    if scope.is_some_and(|r| !r.intersects(&a.bbox) && !r.intersects(&op_b.bbox)) {
                        continue;
                    }
                    if !a.bbox.inflate(min_web).intersects(&op_b.bbox) {
                        continue;
                    }
                    let d = min_prim_gap(&a.prims, &op_b.prims);
                    if d > 0.0 && d + DRC_EPSILON < min_web as f64 {
                        v.push(Violation::new(
                            b,
                            "mask_web",
                            "Minimum solder mask web",
                            vec![a.item, op_b.item],
                            midpoint(a.center, op_b.center),
                            Some(mask_layer),
                            Some(min_web),
                            Some(d.round() as Nm),
                        ));
                    }
                }
            }
            v
        })?;
        out.extend(side_v);
    }
    Ok(out)
}

fn mask_bridge_in(ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
    let b = ctx.board;
    let mut out = Vec::new();

    for (side, mask_layer, cu_layer) in MASK_SIDES {
        let openings = collect_openings(b, side, mask_layer, ctx.task)?;
        if openings.is_empty() {
            continue;
        }
        let grid = one_task(ctx.task, || SpatialGrid::new(&openings, 1))?;
        let mut seen: HashSet<(ItemRef, ItemRef)> = HashSet::new();

        // 1. Overlapping pad/via mask openings of different nets.
        let pair_v = par_chunks(openings.len(), ITEM_CHUNK, ctx.task, |range| {
            let mut v = Vec::new();
            for i in range {
                let a = &openings[i];
                let Some(net_a) = a.net else { continue };
                if a.allow_bridge {
                    continue;
                }
                for j in grid.near(&a.bbox.inflate(1)) {
                    let j = j as usize;
                    if j <= i {
                        continue;
                    }
                    let op_b = &openings[j];
                    let Some(net_b) = op_b.net else { continue };
                    if same_net(net_a, net_b) || op_b.allow_bridge || items_of_alternates(b, a.item, op_b.item) {
                        continue;
                    }
                    if scope.is_some_and(|r| !r.intersects(&a.bbox) && !r.intersects(&op_b.bbox)) {
                        continue;
                    }
                    if a.bbox.intersects(&op_b.bbox) && min_prim_gap(&a.prims, &op_b.prims) <= 0.0 {
                        v.push((a.item, op_b.item, midpoint(a.center, op_b.center)));
                    }
                }
            }
            v
        })?;

        for (ia, ib, pos) in pair_v {
            if seen.insert(canonical_pair(ia, ib)) {
                out.push(Violation::new(
                    b,
                    "solder_mask_bridge",
                    "Solder mask bridge",
                    vec![ia, ib],
                    pos,
                    Some(mask_layer),
                    None,
                    None,
                ));
            }
        }

        // 2. Mask openings exposing copper items on `cu_layer` of another net.
        let cu_v = par_chunks(openings.len(), ITEM_CHUNK, ctx.task, |range| {
            let mut v = Vec::new();
            for i in range {
                let a = &openings[i];
                if scope.is_some_and(|r| !r.intersects(&a.bbox)) {
                    continue;
                }
                if a.allow_bridge {
                    continue;
                }
                let cu_items = ctx.index.query_items(cu_layer, &a.bbox);
                if let Some(net_a) = a.net {
                    for &cu_idx in &cu_items {
                        let ci = &ctx.index.items[cu_idx as usize];
                        if ci.item == a.item || same_net(net_a, ci.net) || items_of_alternates(b, a.item, ci.item) {
                            continue;
                        }
                        if ctx.index.gap_prims_item(&a.prims, cu_layer, cu_idx, 1.0) <= 0.0 {
                            v.push((a.item, ci.item, a.center));
                        }
                    }
                } else {
                    let mut exposed: Vec<(ItemRef, NetId)> = Vec::new();
                    for &cu_idx in &cu_items {
                        let ci = &ctx.index.items[cu_idx as usize];
                        if !items_of_alternates(b, a.item, ci.item)
                            && ctx.index.gap_prims_item(&a.prims, cu_layer, cu_idx, 1.0) <= 0.0
                        {
                            exposed.push((ci.item, ci.net));
                        }
                    }
                    if let Some(&(first_item, _)) = exposed.iter().find(|(i1, n1)| {
                        exposed.iter().any(|(i2, n2)| i1 != i2 && !same_net(*n1, *n2) && !items_of_alternates(b, *i1, *i2))
                    }) {
                        v.push((a.item, first_item, a.center));
                    }
                }
            }
            v
        })?;

        for (ia, ib, pos) in cu_v {
            if seen.insert(canonical_pair(ia, ib)) {
                out.push(Violation::new(
                    b,
                    "solder_mask_bridge",
                    "Solder mask bridge",
                    vec![ia, ib],
                    pos,
                    Some(mask_layer),
                    None,
                    None,
                ));
            }
        }
    }

    Ok(out)
}
