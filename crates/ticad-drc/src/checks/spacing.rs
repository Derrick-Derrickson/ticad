//! Same-net spacing (REQ_RUL_042) and net-agnostic physical clearance (REQ_RUL_043).

use std::collections::{BTreeMap, HashSet};

use ticad_conn::CONNECTIVITY_EPS_NM;
use ticad_geom::index::{graphic_prims, pad_prims, text_prims};
use ticad_geom::par::{one_task, par_items, tile_list, Cancelled, TaskCtx};
use ticad_geom::prim::{gap, P};
use ticad_geom::tiles::{build_layers, tile_cells, LayerTiles};
use ticad_geom::{CopperIndex, CopperItem, ItemRef, Prim};
use ticad_model::annot::vars::{resolved_graphic, resolved_text};
use ticad_model::*;
use ticad_rules::scope::{Ctx as ScopeCtx, Subject};
use ticad_rules::{Resolver, Rule, RuleKind, Severity};

use crate::variant_filter::items_of_alternates;
use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{anchor, sort_violations_in, DrcMode, DrcOptions, Violation, DRC_EPSILON, DRC_TILE};

const TILE_ITEMS: usize = 64;

/// Checks spacing between copper objects of the same net against `same_net_spacing` /
/// `same_net_clearance` rules, ignoring items that are directly joined (REQ_RUL_042).
pub struct SameNetSpacingCheck;

impl Check for SameNetSpacingCheck {
    fn id(&self) -> &'static str {
        "same_net_spacing"
    }

    fn unit(&self) -> Unit {
        Unit::Tile
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        let opts = DrcOptions {
            region: scope,
            ..ctx.options.clone()
        };
        let mut out = same_net_spacing_in(ctx.board, ctx.index, &opts, ctx.task)?;
        dedup_pair_violations(ctx.board, &mut out, ctx.task)?;
        Ok(out)
    }
}

/// Checks physical clearance between any two objects on any layer (copper or non-copper),
/// regardless of net, against `physical_clearance` / `mechanical_clearance` rules (REQ_RUL_043).
pub struct PhysicalClearanceCheck;

impl Check for PhysicalClearanceCheck {
    fn id(&self) -> &'static str {
        "physical_clearance"
    }

    fn unit(&self) -> Unit {
        Unit::Tile
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        let opts = DrcOptions {
            region: scope,
            ..ctx.options.clone()
        };
        let mut out = physical_clearance_in(ctx.board, ctx.index, &opts, ctx.task)?;
        dedup_pair_violations(ctx.board, &mut out, ctx.task)?;
        Ok(out)
    }
}

/// Registers the same-net spacing and physical clearance checks.
pub fn register(reg: &mut Registry) {
    reg.register(SameNetSpacingCheck);
    reg.register(PhysicalClearanceCheck);
}

fn dedup_pair_violations(
    b: &Board,
    out: &mut Vec<Violation>,
    ctx: &dyn TaskCtx,
) -> Result<(), Cancelled> {
    if out.is_empty() {
        return Ok(());
    }
    sort_violations_in(b, out, ctx)?;
    one_task(ctx, || {
        let mut seen = HashSet::new();
        out.retain(|v| {
            let mut k = v.items.clone();
            k.sort();
            seen.insert((v.kind, k))
        });
    })
}

fn is_same_net_rule(r: &Rule) -> bool {
    r.enabled
        && matches!(
            &r.kind,
            RuleKind::Other(k) if k == "same_net_spacing" || k == "same_net_clearance"
        )
}

fn is_physical_rule(r: &Rule) -> bool {
    r.enabled
        && matches!(
            &r.kind,
            RuleKind::Other(k) if k == "physical_clearance" || k == "mechanical_clearance"
        )
}

fn max_rule_clearance(res: &Resolver, pred: impl Fn(&Rule) -> bool) -> Nm {
    res.custom
        .iter()
        .filter(|r| pred(r))
        .flat_map(|r| r.values.0.iter())
        .filter_map(|(_, v)| v.min.or(v.opt).or(v.max))
        .max()
        .unwrap_or(0)
}

fn resolve_pair_rule<'a>(
    b: &Board,
    res: &'a Resolver,
    pred: impl Fn(&Rule) -> bool,
    a: Subject<'_>,
    c: Subject<'_>,
    l: LayerId,
) -> Option<(Nm, &'a str, Severity)> {
    let ctx_ab = ScopeCtx {
        b,
        a,
        bb: Some(c),
        layer: Some(l),
        cache: None,
        maybe: None,
    };
    let ctx_ba = ScopeCtx {
        b,
        a: c,
        bb: Some(a),
        layer: Some(l),
        cache: None,
        maybe: None,
    };
    for r in res.custom.iter().rev() {
        if !pred(r) {
            continue;
        }
        let Some(val) = r.value_on(&r.kind, Some(l), b) else {
            continue;
        };
        let Some(req) = val.min.or(val.opt).or(val.max) else {
            continue;
        };
        if r.condition
            .as_ref()
            .is_none_or(|e| ctx_ab.matches(e) || ctx_ba.matches(e))
        {
            return Some((req, r.name.as_str(), r.severity));
        }
    }
    None
}

fn same_fp_graphics(a: ItemRef, c: ItemRef) -> bool {
    matches!(
        (a, c),
        (ItemRef::FpGraphic { fp: f1, .. }, ItemRef::FpGraphic { fp: f2, .. }) if f1 == f2
    )
}

fn item_active_on(
    b: &Board,
    it: &CopperItem,
    l: LayerId,
    conn: Option<&ticad_conn::Connectivity>,
) -> bool {
    let has_remove = match it.item {
        ItemRef::Via(vi) => b.vias.nth(vi as usize).is_some_and(|v| v.unused.remove),
        ItemRef::Pad { fp, pad } => b
            .footprints
            .nth(fp as usize)
            .and_then(|f| f.pads.get(pad as usize))
            .is_some_and(|p| p.kind == PadKind::ThruHole && p.unused.remove),
        _ => false,
    };
    if has_remove {
        return ticad_conn::copper_on(b, it.item, l, conn);
    }
    true
}

fn copper_subj(it: &CopperItem) -> Subject<'_> {
    ticad_rules::resolver::copper_subject(it)
}

fn tiled_copper_run(
    idx: &CopperIndex,
    opt: &DrcOptions,
    ctx: &dyn TaskCtx,
    per_item: impl Fn(u32, &mut Vec<Violation>) + Sync,
) -> Result<Vec<Violation>, Cancelled> {
    let (region, by_tile, loose) = one_task(ctx, || {
        let region = match opt.region {
            None => idx.items.iter().fold(Rect::EMPTY, |r, it| r.union(&it.bbox)),
            Some(r) => idx
                .items
                .iter()
                .filter(|it| it.fill.is_none() && r.intersects(&it.bbox))
                .fold(Rect::EMPTY, |acc, it| acc.union(&it.bbox)),
        };
        let mut by_tile: BTreeMap<(Nm, Nm), Vec<u32>> = BTreeMap::new();
        let mut loose = Vec::new();
        for (i, it) in idx.items.iter().enumerate() {
            if it.bbox.is_empty() {
                loose.push(i as u32);
                continue;
            }
            let p = it.bbox.min;
            by_tile
                .entry((p.x.div_euclid(DRC_TILE), p.y.div_euclid(DRC_TILE)))
                .or_default()
                .push(i as u32);
        }
        (region, by_tile, loose)
    })?;

    let chunks: Vec<&[u32]> = tile_list(region, DRC_TILE)
        .into_iter()
        .filter_map(|rect| {
            by_tile.get(&(
                rect.min.x.div_euclid(DRC_TILE),
                rect.min.y.div_euclid(DRC_TILE),
            ))
        })
        .flat_map(|list| list.chunks(TILE_ITEMS))
        .collect();

    let per_tile = par_items(&chunks, ctx, |_, chunk, _| {
        let mut v = Vec::new();
        for &i in *chunk {
            per_item(i, &mut v);
        }
        v
    })?;
    let per_loose = par_items(&loose, ctx, |_, &i, _| {
        let mut v = Vec::new();
        per_item(i, &mut v);
        v
    })?;

    let mut out: Vec<Violation> = per_tile.into_iter().flatten().collect();
    out.extend(per_loose.into_iter().flatten());
    Ok(out)
}

fn same_net_spacing_in(
    b: &Board,
    idx: &CopperIndex,
    opt: &DrcOptions,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    let res = Resolver::new_for_mode(b, opt.mode == DrcMode::Online);
    let max_clear = max_rule_clearance(&res, is_same_net_rule);
    if max_clear <= 0 {
        return Ok(Vec::new());
    }
    let conn = ticad_conn::any_unused_pad_removal(b).then(|| ticad_conn::compute(b, idx));

    tiled_copper_run(idx, opt, ctx, |i, out| {
        let it = &idx.items[i as usize];
        if it.hole_only || it.net.is_none() {
            return;
        }
        if opt
            .region
            .is_some_and(|r| !r.intersects(&it.bbox) || it.fill.is_some())
        {
            return;
        }
        let mut cand = Vec::new();
        let mut seen = HashSet::new();
        for l in it.layers.iter() {
            if !item_active_on(b, it, l, conn.as_ref()) {
                continue;
            }
            cand.clear();
            idx.query(l, &it.bbox.inflate(max_clear + 1), &mut cand);
            if it.fill.is_none() && !it.prims.is_empty() {
                for f in idx.fills_containing(l, it.prims[0].anchor()) {
                    cand.push((f, 0));
                }
            }
            for &(j, _) in &cand {
                let jt = &idx.items[j as usize];
                let lower_checked = opt
                    .region
                    .is_none_or(|r| jt.fill.is_none() && r.intersects(&jt.bbox));
                if j == i || (j < i && lower_checked) || !seen.insert(j) {
                    continue;
                }
                if jt.hole_only
                    || jt.net != it.net
                    || same_fp_graphics(it.item, jt.item)
                    || items_of_alternates(b, it.item, jt.item)
                {
                    continue;
                }
                for sl in it.layers.intersect(jt.layers).iter() {
                    if !item_active_on(b, it, sl, conn.as_ref())
                        || !item_active_on(b, jt, sl, conn.as_ref())
                    {
                        continue;
                    }
                    let Some((req, rule_name, sev)) = resolve_pair_rule(
                        b,
                        &res,
                        is_same_net_rule,
                        copper_subj(it),
                        copper_subj(jt),
                        sl,
                    ) else {
                        continue;
                    };
                    if sev == Severity::Ignore || !it.bbox.inflate(req).intersects(&jt.bbox) {
                        continue;
                    }
                    let g = idx.gap_items(i, j, sl, req as f64);
                    // Directly joined same-net items (e.g. a track into its via) are ignored.
                    if g <= CONNECTIVITY_EPS_NM {
                        continue;
                    }
                    if g < req as f64 - DRC_EPSILON {
                        out.push(
                            Violation::new(
                                b,
                                "same_net_spacing",
                                rule_name,
                                vec![it.item, jt.item],
                                anchor(if it.fill.is_none() { &it.prims } else { &jt.prims }),
                                Some(sl),
                                Some(req),
                                Some(g.max(0.0) as Nm),
                            )
                            .with_severity(sev),
                        );
                    }
                }
            }
        }
    })
}

struct NonCopperItem {
    item: ItemRef,
    layers: LayerSet,
    prims: Vec<Prim>,
    bbox: Rect,
}

fn prims_bbox(prims: &[Prim]) -> Rect {
    prims.iter().fold(Rect::EMPTY, |r, p| r.union(&p.bbox()))
}

fn prims_gap(a: &[Prim], c: &[Prim]) -> f64 {
    let mut best = f64::INFINITY;
    for p in a {
        for q in c {
            best = best.min(gap(p, q));
            if best <= 0.0 {
                return 0.0;
            }
        }
    }
    best
}

fn barcode_prims(layout: &ticad_model::annot::BarcodeLayout) -> Vec<Prim> {
    layout
        .cells
        .iter()
        .map(|r| Prim::Poly {
            pts: r.iter().map(|p| P::from(*p)).collect(),
        })
        .collect()
}

fn collect_non_copper_items(b: &Board, res: &Resolver) -> Vec<NonCopperItem> {
    let layer_has_rule = |l: LayerId| -> bool {
        !l.is_copper()
            && res
                .custom
                .iter()
                .any(|r| is_physical_rule(r) && r.value_on(&r.kind, Some(l), b).is_some())
    };
    let mut out = Vec::new();

    for (gi, g) in b.graphics.iter().enumerate() {
        if layer_has_rule(g.layer) {
            let prims = graphic_prims(&resolved_graphic(b, None, g));
            let bbox = prims_bbox(&prims);
            if !prims.is_empty() && !bbox.is_empty() {
                out.push(NonCopperItem {
                    item: ItemRef::Graphic(gi as u32),
                    layers: LayerSet::single(g.layer),
                    prims,
                    bbox,
                });
            }
        }
    }
    for (ti, t) in b.texts.iter().enumerate() {
        if layer_has_rule(t.layer) {
            let prims = text_prims(&resolved_text(b, None, t));
            let bbox = prims_bbox(&prims);
            if !prims.is_empty() && !bbox.is_empty() {
                out.push(NonCopperItem {
                    item: ItemRef::Text(ti as u32),
                    layers: LayerSet::single(t.layer),
                    prims,
                    bbox,
                });
            }
        }
    }
    for (bi, bc) in b.barcodes.iter().enumerate() {
        if layer_has_rule(bc.layer)
            && let Ok(layout) = bc.layout_in(b, None)
        {
            let prims = barcode_prims(&layout);
            let bbox = prims_bbox(&prims);
            if !prims.is_empty() && !bbox.is_empty() {
                out.push(NonCopperItem {
                    item: ItemRef::Barcode(bi as u32),
                    layers: LayerSet::single(bc.layer),
                    prims,
                    bbox,
                });
            }
        }
    }
    for (fi, f) in b.footprints.iter().enumerate() {
        for (pi, p) in f.pads.iter().enumerate() {
            let mut active = LayerSet::EMPTY;
            for l in p.layers.iter() {
                if layer_has_rule(l) {
                    active.insert(l);
                }
            }
            if active.0 != 0 {
                let prims = pad_prims(p);
                let bbox = prims_bbox(&prims);
                if !prims.is_empty() && !bbox.is_empty() {
                    out.push(NonCopperItem {
                        item: ItemRef::Pad {
                            fp: fi as u32,
                            pad: pi as u32,
                        },
                        layers: active,
                        prims,
                        bbox,
                    });
                }
            }
        }
        for (gi, g) in f.board_graphics() {
            if layer_has_rule(g.layer) {
                let prims = graphic_prims(&resolved_graphic(b, Some(f), g));
                let bbox = prims_bbox(&prims);
                if !prims.is_empty() && !bbox.is_empty() {
                    out.push(NonCopperItem {
                        item: ItemRef::FpGraphic {
                            fp: fi as u32,
                            idx: gi as u32,
                        },
                        layers: LayerSet::single(g.layer),
                        prims,
                        bbox,
                    });
                }
            }
        }
        for (bi, bc) in f.barcodes.iter().enumerate() {
            if layer_has_rule(bc.layer)
                && let Ok(layout) = bc.layout_in(b, Some(f))
            {
                let prims = barcode_prims(&layout);
                let bbox = prims_bbox(&prims);
                if !prims.is_empty() && !bbox.is_empty() {
                    out.push(NonCopperItem {
                        item: ItemRef::FpBarcode {
                            fp: fi as u32,
                            idx: bi as u32,
                        },
                        layers: LayerSet::single(bc.layer),
                        prims,
                        bbox,
                    });
                }
            }
        }
    }
    out
}

fn physical_clearance_in(
    b: &Board,
    idx: &CopperIndex,
    opt: &DrcOptions,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    let res = Resolver::new_for_mode(b, opt.mode == DrcMode::Online);
    let max_clear = max_rule_clearance(&res, is_physical_rule);
    if max_clear <= 0 {
        return Ok(Vec::new());
    }
    let conn = ticad_conn::any_unused_pad_removal(b).then(|| ticad_conn::compute(b, idx));

    // 1. Copper-layer physical clearance via CopperIndex, regardless of net.
    let mut out = tiled_copper_run(idx, opt, ctx, |i, v| {
        let it = &idx.items[i as usize];
        if it.hole_only {
            return;
        }
        if opt
            .region
            .is_some_and(|r| !r.intersects(&it.bbox) || it.fill.is_some())
        {
            return;
        }
        let mut cand = Vec::new();
        let mut seen = HashSet::new();
        for l in it.layers.iter() {
            if !item_active_on(b, it, l, conn.as_ref()) {
                continue;
            }
            cand.clear();
            idx.query(l, &it.bbox.inflate(max_clear + 1), &mut cand);
            if it.fill.is_none() && !it.prims.is_empty() {
                for f in idx.fills_containing(l, it.prims[0].anchor()) {
                    cand.push((f, 0));
                }
            }
            for &(j, _) in &cand {
                let jt = &idx.items[j as usize];
                let lower_checked = opt
                    .region
                    .is_none_or(|r| jt.fill.is_none() && r.intersects(&jt.bbox));
                if j == i || (j < i && lower_checked) || !seen.insert(j) {
                    continue;
                }
                if jt.hole_only || same_fp_graphics(it.item, jt.item) || items_of_alternates(b, it.item, jt.item) {
                    continue;
                }
                for sl in it.layers.intersect(jt.layers).iter() {
                    if !item_active_on(b, it, sl, conn.as_ref())
                        || !item_active_on(b, jt, sl, conn.as_ref())
                    {
                        continue;
                    }
                    let Some((req, rule_name, sev)) = resolve_pair_rule(
                        b,
                        &res,
                        is_physical_rule,
                        copper_subj(it),
                        copper_subj(jt),
                        sl,
                    ) else {
                        continue;
                    };
                    if sev == Severity::Ignore || !it.bbox.inflate(req).intersects(&jt.bbox) {
                        continue;
                    }
                    let g = idx.gap_items(i, j, sl, req as f64);
                    // Joined copper items of the same net (e.g. a track into its via) are not a collision.
                    let same_net = (it.net == jt.net && !it.net.is_none())
                        || it.has_net(jt.net)
                        || jt.has_net(it.net);
                    if same_net && g <= CONNECTIVITY_EPS_NM {
                        continue;
                    }
                    if g < req as f64 - DRC_EPSILON {
                        v.push(
                            Violation::new(
                                b,
                                "physical_clearance",
                                rule_name,
                                vec![it.item, jt.item],
                                anchor(if it.fill.is_none() { &it.prims } else { &jt.prims }),
                                Some(sl),
                                Some(req),
                                Some(g.max(0.0) as Nm),
                            )
                            .with_severity(sev),
                        );
                    }
                }
            }
        }
    })?;

    // 2. Non-copper-layer physical clearance via LayerTiles spatial index.
    let (items, layer_tiles): (Vec<NonCopperItem>, BTreeMap<u8, LayerTiles>) =
        one_task(ctx, || {
            let items = collect_non_copper_items(b, &res);
            let meta: Vec<(Rect, LayerSet)> =
                items.iter().map(|it| (it.bbox, it.layers)).collect();
            let tiles = build_layers(&meta, DRC_TILE);
            (items, tiles)
        })?;

    if items.is_empty() {
        return Ok(out);
    }

    let indices: Vec<u32> = (0..items.len() as u32).collect();
    let chunks: Vec<&[u32]> = indices.chunks(TILE_ITEMS).collect();
    let non_cu_parts = par_items(&chunks, ctx, |_, chunk, _| {
        let mut v = Vec::new();
        let mut seen = HashSet::new();
        for &i in *chunk {
            let it = &items[i as usize];
            if opt.region.is_some_and(|r| !r.intersects(&it.bbox)) {
                continue;
            }
            seen.clear();
            for l in it.layers.iter() {
                let Some(lt) = layer_tiles.get(&l.0) else {
                    continue;
                };
                let query_box = it.bbox.inflate(max_clear + 1);
                for key in tile_cells(&query_box, DRC_TILE) {
                    let Some(cell_items) = lt.tiles.get(&key) else {
                        continue;
                    };
                    for &j in cell_items.iter() {
                        let jt = &items[j as usize];
                        let lower_checked = opt.region.is_none_or(|r| r.intersects(&jt.bbox));
                        if j == i || (j < i && lower_checked) || !seen.insert(j) {
                            continue;
                        }
                        if same_fp_graphics(it.item, jt.item) || items_of_alternates(b, it.item, jt.item) {
                            continue;
                        }
                        let s_i = Subject {
                            item: it.item,
                            net: NetId::NONE,
                            prims: &it.prims,
                        };
                        let s_j = Subject {
                            item: jt.item,
                            net: NetId::NONE,
                            prims: &jt.prims,
                        };
                        for sl in it.layers.intersect(jt.layers).iter() {
                            let Some((req, rule_name, sev)) =
                                resolve_pair_rule(b, &res, is_physical_rule, s_i, s_j, sl)
                            else {
                                continue;
                            };
                            if sev == Severity::Ignore
                                || !it.bbox.inflate(req).intersects(&jt.bbox)
                            {
                                continue;
                            }
                            let g = prims_gap(&it.prims, &jt.prims);
                            // Edge.Cuts segments meeting at a vertex form a continuous board outline.
                            if sl == LayerId::EDGE_CUTS && g <= CONNECTIVITY_EPS_NM {
                                continue;
                            }
                            if g < req as f64 - DRC_EPSILON {
                                v.push(
                                    Violation::new(
                                        b,
                                        "physical_clearance",
                                        rule_name,
                                        vec![it.item, jt.item],
                                        anchor(&it.prims),
                                        Some(sl),
                                        Some(req),
                                        Some(g.max(0.0) as Nm),
                                    )
                                    .with_severity(sev),
                                );
                            }
                        }
                    }
                }
            }
        }
        v
    })?;

    out.extend(non_cu_parts.into_iter().flatten());
    Ok(out)
}
