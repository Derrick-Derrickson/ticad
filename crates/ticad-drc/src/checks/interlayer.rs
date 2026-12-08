//! Inter-layer clearance check through dielectric (`inter_layer_clearance`, REQ_RUL_049, ARCH_DRC_002).

use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_geom::prim::seg_seg;
use ticad_geom::{CopperIndex, CopperItem, Prim};
use ticad_model::stack::StackKind;
use ticad_model::{Board, LayerId, Nm, Point, Rect};
use ticad_rules::model::{Rule, RuleKind, Severity};
use ticad_rules::scope::{Ctx as ScopeCtx, Subject};
use ticad_rules::Resolver;

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, sort_violations_in, DrcMode, DrcOptions, Violation, DRC_EPSILON};

const ITEM_CHUNK: usize = 64;

/// Checks 3D clearance through the dielectric between copper on adjacent stack layers
/// against `inter_layer_clearance` rules.
pub struct InterLayerCheck;

impl Check for InterLayerCheck {
    fn id(&self) -> &'static str {
        "inter_layer_clearance"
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
        interlayer_in(ctx.board, ctx.index, &opts, ctx.task)
    }

    fn enabled(&self, ctx: &Ctx<'_>) -> bool {
        let res = Resolver::new_for_mode(ctx.board, ctx.options.mode == DrcMode::Online);
        res.custom.iter().any(is_interlayer_rule)
    }
}

/// Registers the inter-layer clearance check.
pub fn register(reg: &mut Registry) {
    reg.register(InterLayerCheck);
}

fn is_interlayer_rule(r: &Rule) -> bool {
    r.enabled
        && matches!(
            &r.kind,
            RuleKind::Other(k)
                if k == "inter_layer_clearance"
                    || k == "interlayer_clearance"
                    || k == "z_axis_clearance"
        )
}

fn max_interlayer_distance(res: &Resolver) -> Nm {
    res.custom
        .iter()
        .filter(|r| is_interlayer_rule(r))
        .flat_map(|r| r.values.0.iter())
        .filter_map(|(_, v)| v.min.or(v.opt).or(v.max))
        .max()
        .unwrap_or(0)
}

fn subj(it: &CopperItem) -> Subject<'_> {
    Subject {
        item: it.item,
        net: it.net,
        prims: &it.prims,
    }
}

fn resolve_interlayer_rule<'a>(
    b: &Board,
    res: &'a Resolver,
    it: &CopperItem,
    jt: &CopperItem,
    layer_a: LayerId,
    layer_b: LayerId,
) -> Option<(Nm, &'a str, Severity)> {
    let a = subj(it);
    let c = subj(jt);
    let ctx_ab = ScopeCtx {
        b,
        a,
        bb: Some(c),
        layer: Some(layer_a),
        cache: None,
        maybe: None,
    };
    let ctx_ba = ScopeCtx {
        b,
        a: c,
        bb: Some(a),
        layer: Some(layer_b),
        cache: None,
        maybe: None,
    };
    for r in res.custom.iter().rev() {
        if !is_interlayer_rule(r) {
            continue;
        }
        let Some(val) = r
            .value_on(&r.kind, Some(layer_a), b)
            .or_else(|| r.value_on(&r.kind, Some(layer_b), b))
        else {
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

struct AdjacentLayerPair {
    layer_a: LayerId,
    layer_b: LayerId,
    dielectric_nm: Nm,
}

fn adjacent_copper_pairs(b: &Board) -> Vec<AdjacentLayerPair> {
    let mut out = Vec::new();
    let mut prev_cu: Option<(LayerId, usize)> = None;
    for (idx, sl) in b.stack.layers.iter().enumerate() {
        if sl.kind != StackKind::Copper {
            continue;
        }
        let Some(lid) = LayerId::from_name(&sl.name) else {
            continue;
        };
        if let Some((prev_id, prev_idx)) = prev_cu {
            let dielectric_nm: Nm = b.stack.layers[prev_idx + 1..idx]
                .iter()
                .filter(|l| l.kind == StackKind::Dielectric)
                .map(|l| l.thickness().max(0))
                .sum();
            out.push(AdjacentLayerPair {
                layer_a: prev_id,
                layer_b: lid,
                dielectric_nm,
            });
        }
        prev_cu = Some((lid, idx));
    }
    out
}

fn gap_between_items(
    idx: &CopperIndex,
    i: u32,
    j: u32,
    layer_a: LayerId,
    layer_b: LayerId,
    maxd: f64,
) -> f64 {
    let (a, b) = (&idx.items[i as usize], &idx.items[j as usize]);
    match (&a.fill, &b.fill) {
        (None, _) => idx.gap_prims_item(&a.prims, layer_b, j, maxd),
        (Some(_), None) => idx.gap_prims_item(&b.prims, layer_a, i, maxd),
        (Some(fa), Some(fb)) => {
            if fb.contains(fa.pts[0]) || fa.contains(fb.pts[0]) {
                return 0.0;
            }
            let mut best = f64::INFINITY;
            let mut near = Vec::new();
            for e in 0..fa.pts.len() as u32 {
                let (p, q) = fa.edge(e);
                let pe = Prim::Cap { a: p, b: q, r: 0.0 };
                near.clear();
                idx.query_fills(layer_b, &pe.bbox().inflate(maxd.ceil() as i64 + 1), &mut near);
                for &(id, k) in &near {
                    if id == j {
                        let (c, d) = fb.edge(k);
                        best = best.min(seg_seg(p, q, c, d));
                    }
                }
            }
            best
        }
    }
}

fn pair_pos(a: Rect, b: Rect) -> Point {
    if a.intersects(&b) {
        let ix0 = a.min.x.max(b.min.x);
        let iy0 = a.min.y.max(b.min.y);
        let ix1 = a.max.x.min(b.max.x);
        let iy1 = a.max.y.min(b.max.y);
        Point::new((ix0 + ix1) / 2, (iy0 + iy1) / 2)
    } else {
        let ca = a.center();
        let cb = b.center();
        Point::new((ca.x + cb.x) / 2, (ca.y + cb.y) / 2)
    }
}

fn interlayer_in(
    b: &Board,
    idx: &CopperIndex,
    opt: &DrcOptions,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    let res = Resolver::new_for_mode(b, opt.mode == DrcMode::Online);
    if !res.custom.iter().any(is_interlayer_rule) {
        return Ok(Vec::new());
    }
    let max_req = max_interlayer_distance(&res);
    if max_req <= 0 {
        return Ok(Vec::new());
    }

    let pairs = adjacent_copper_pairs(b);
    if pairs.is_empty() {
        return Ok(Vec::new());
    }

    let mut out = Vec::new();
    for pair in pairs {
        if pair.dielectric_nm as f64 >= max_req as f64 - DRC_EPSILON {
            continue;
        }
        let max_xy = ((max_req as f64).powi(2) - (pair.dielectric_nm as f64).powi(2))
            .max(0.0)
            .sqrt()
            .ceil() as Nm;

        let items_a: Vec<u32> = idx
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| !it.hole_only && it.layers.contains(pair.layer_a))
            .map(|(i, _)| i as u32)
            .collect();

        let part = par_chunks(items_a.len(), ITEM_CHUNK, ctx, |range| {
            let mut local = Vec::new();
            for &i in &items_a[range] {
                let it = &idx.items[i as usize];
                let search = it.bbox.inflate(max_xy);
                for j in idx.query_items(pair.layer_b, &search) {
                    if i == j {
                        continue;
                    }
                    let jt = &idx.items[j as usize];
                    if jt.hole_only || jt.layers.contains(pair.layer_a) {
                        continue;
                    }
                    if it.net == jt.net && !it.net.is_none() {
                        continue;
                    }
                    if it.has_net(jt.net) || jt.has_net(it.net) {
                        continue;
                    }
                    let Some((req, rule_name, sev)) =
                        resolve_interlayer_rule(b, &res, it, jt, pair.layer_a, pair.layer_b)
                    else {
                        continue;
                    };
                    if sev == Severity::Ignore {
                        continue;
                    }
                    if pair.dielectric_nm as f64 >= req as f64 - DRC_EPSILON {
                        continue;
                    }
                    let req_xy = ((req as f64).powi(2) - (pair.dielectric_nm as f64).powi(2))
                        .max(0.0)
                        .sqrt();
                    if !it.bbox.inflate(req_xy.ceil() as Nm).intersects(&jt.bbox) {
                        continue;
                    }
                    let d_xy = gap_between_items(
                        idx,
                        i,
                        j,
                        pair.layer_a,
                        pair.layer_b,
                        req_xy,
                    )
                    .max(0.0);
                    let d_3d = d_xy.hypot(pair.dielectric_nm as f64);
                    if d_3d < req as f64 - DRC_EPSILON {
                        let pos = pair_pos(it.bbox, jt.bbox);
                        if opt.region.is_some_and(|r| !r.contains(pos)) {
                            continue;
                        }
                        local.push(
                            Violation::new(
                                b,
                                "inter_layer_clearance",
                                rule_name,
                                vec![it.item, jt.item],
                                pos,
                                Some(pair.layer_a),
                                Some(req),
                                Some(d_3d.round() as Nm),
                            )
                            .with_severity(sev),
                        );
                    }
                }
            }
            local
        })?;
        out.extend(part);
    }

    sort_violations_in(b, &mut out, ctx)?;
    Ok(out)
}
