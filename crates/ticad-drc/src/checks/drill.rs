//! Annular ring, drill/slot size, and aspect ratio checks (REQ_RUL_063, REQ_RUL_064, REQ_RUL_065).

use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_geom::prim::P;
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::stack::{StackKind, ViaKind};
use ticad_model::{Board, LayerId, LayerSet, Nm, PadKind, PadShape, Point, Via};
use ticad_rules::profile::ASPECT_SCALE;
use ticad_rules::{Resolver, RuleKind};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, rules, Violation, DRC_EPSILON};

/// Annular ring check on vias and plated pads per flashed copper layer.
pub struct AnnularRingCheck;

impl Check for AnnularRingCheck {
    fn id(&self) -> &'static str {
        "annular_width"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        annular_ring_in(ctx.board, ctx.index, ctx.task)
    }
}

/// Drill and slot size limits for through vias, blind/buried vias, microvias, and pad holes.
///
/// Microvias use the ticad-only `microvia_hole_size` custom constraint when present (there is no
/// board-setup default for microvia drills; without that constraint they fall back to `hole_size`).
pub struct DrillSizeCheck;

impl Check for DrillSizeCheck {
    fn id(&self) -> &'static str {
        "drill_out_of_range"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        drill_size_in(ctx.board, ctx.task)
    }
}

/// Drill aspect ratio (span thickness over hole diameter) for through holes and microvias.
pub struct AspectRatioCheck;

impl Check for AspectRatioCheck {
    fn id(&self) -> &'static str {
        "aspect_ratio"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        aspect_ratio_in(ctx.board, ctx.task)
    }
}

/// Registers the annular ring, drill size, and aspect ratio checks.
pub fn register(reg: &mut Registry) {
    reg.register(AnnularRingCheck);
    reg.register(DrillSizeCheck);
    reg.register(AspectRatioCheck);
}

fn flashed_layers(b: &Board, index: &CopperIndex) -> (Vec<LayerSet>, Vec<Vec<LayerSet>>) {
    let mut via_flash = vec![LayerSet::EMPTY; b.vias.len()];
    let mut pad_flash: Vec<Vec<LayerSet>> = b.footprints.iter().map(|f| vec![LayerSet::EMPTY; f.pads.len()]).collect();
    for ci in &index.items {
        if ci.hole_only {
            continue;
        }
        match ci.item {
            ItemRef::Via(i) => {
                if let Some(s) = via_flash.get_mut(i as usize) {
                    *s = s.union(ci.layers);
                }
            }
            ItemRef::Pad { fp, pad } => {
                if let Some(s) = pad_flash.get_mut(fp as usize).and_then(|v| v.get_mut(pad as usize)) {
                    *s = s.union(ci.layers);
                }
            }
            _ => {}
        }
    }
    (via_flash, pad_flash)
}

struct LimitTarget<'a> {
    item: ItemRef,
    prims: &'a [Prim],
    net: ticad_model::NetId,
    pos: Point,
    layer: Option<LayerId>,
}

fn check_limit_kind(
    b: &Board,
    res: &Resolver,
    kind: &'static str,
    rk: &RuleKind,
    t: LimitTarget<'_>,
    actual: Nm,
) -> Option<(bool, Violation)> {
    let s = rules::Subject { item: t.item, net: t.net, prims: t.prims };
    let (min, max, custom_rule, sev) = res.item_limits_rule(b, rk, s, t.layer);
    let bad_min = min.is_some_and(|m| (actual as f64) < m as f64 - DRC_EPSILON);
    let bad_max = max.is_some_and(|m| (actual as f64) > m as f64 + DRC_EPSILON);
    if (bad_min || bad_max) && sev != rules::Severity::Ignore {
        let rule = custom_rule.unwrap_or(match (kind, bad_min) {
            ("annular_width", true) => "minimum annular width",
            ("annular_width", false) => "maximum annular width",
            (_, true) => "minimum hole size",
            (_, false) => "maximum hole size",
        });
        Some((
            bad_min,
            Violation::new(b, kind, rule, vec![t.item], t.pos, t.layer, if bad_min { min } else { max }, Some(actual))
                .with_severity(sev),
        ))
    } else {
        None
    }
}

fn check_limit(
    b: &Board,
    res: &Resolver,
    kind: &'static str,
    rk: &RuleKind,
    t: LimitTarget<'_>,
    actual: Nm,
) -> Option<Violation> {
    check_limit_kind(b, res, kind, rk, t, actual).map(|(_, v)| v)
}

/// Checks annular ring across an item's flashed layers, keeping at most the worst min and worst
/// max violation so an earlier-layer max failure never shadows a later-layer min failure.
fn check_annular_layers(
    b: &Board,
    res: &Resolver,
    base: LimitTarget<'_>,
    layers_and_rings: impl IntoIterator<Item = (LayerId, Nm)>,
    out: &mut Vec<Violation>,
) {
    let mut worst_min: Option<(Nm, Violation)> = None;
    let mut worst_max: Option<(Nm, Violation)> = None;
    for (l, ring) in layers_and_rings {
        let target = LimitTarget { item: base.item, prims: base.prims, net: base.net, pos: base.pos, layer: Some(l) };
        if let Some((is_min, viol)) = check_limit_kind(b, res, "annular_width", &RuleKind::AnnularWidth, target, ring) {
            if is_min {
                if worst_min.as_ref().is_none_or(|(best, _)| ring < *best) {
                    worst_min = Some((ring, viol));
                }
            } else if worst_max.as_ref().is_none_or(|(best, _)| ring > *best) {
                worst_max = Some((ring, viol));
            }
        }
    }
    if let Some((_, v)) = worst_min {
        out.push(v);
    }
    if let Some((_, v)) = worst_max {
        out.push(v);
    }
}

/// Checks annular ring width of vias and plated pads per flashed copper layer.
pub(crate) fn annular_ring_in(b: &Board, index: &CopperIndex, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let res = Resolver::new(b);
    let (via_flash, pad_flash) = flashed_layers(b, index);

    let mut out = par_chunks(b.vias.len(), 2000, ctx, |r| {
        let mut v = Vec::new();
        for i in r {
            let layers = via_flash[i];
            if layers.is_empty() {
                continue;
            }
            let via = &b.vias[i];
            let it = ItemRef::Via(i as u32);
            let prims = [Prim::cap(via.pos, via.pos, via.size / 2)];
            check_annular_layers(
                b,
                &res,
                LimitTarget { item: it, prims: &prims, net: via.net, pos: via.pos, layer: None },
                layers.iter().map(|l| (l, (via.size_on(l) - via.drill) / 2)),
                &mut v,
            );
        }
        v
    })?;

    out.extend(par_chunks(b.footprints.len(), 500, ctx, |r| {
        let mut v = Vec::new();
        for fi in r {
            let f = &b.footprints[fi];
            for (pi, p) in f.pads.iter().enumerate() {
                if !p.is_plated() {
                    continue;
                }
                let Some(d) = &p.drill else { continue };
                let m = d.size.0.min(d.size.1);
                if m <= 0 || d.offset != Point::ZERO {
                    continue;
                }
                let layers = pad_flash[fi][pi];
                if layers.is_empty() {
                    continue;
                }
                // KiCad aggregates same-number pads and subtracts their holes: if another
                // same-number pad's hole covers this pad's centre, the ring is 0.
                let centre = P::from(p.pos + d.offset.rotated(p.angle));
                let covered = f.pads.iter().enumerate().any(|(qi, q)| {
                    qi != pi
                        && q.number == p.number
                        && q.drill.as_ref().is_some_and(|qd| {
                            let qc = P::from(q.pos + qd.offset.rotated(q.angle));
                            ticad_geom::prim::pt_seg(centre, qc, qc) <= qd.size.0.min(qd.size.1) as f64 / 2.0
                        })
                });
                let it = ItemRef::Pad { fp: fi as u32, pad: pi as u32 };
                let prims = ticad_geom::index::pad_prims(p);
                let rings = layers.iter().filter_map(|l| {
                    let shape = p.shape_on(l);
                    if !matches!(
                        shape,
                        PadShape::Circle
                            | PadShape::Oval
                            | PadShape::Rect
                            | PadShape::RoundRect { .. }
                            | PadShape::RoundRectAbs { .. }
                            | PadShape::ChamferedRect { .. }
                    ) {
                        return None;
                    }
                    let ring = if covered {
                        0
                    } else {
                        let s = p.size_on(l);
                        (s.0.min(s.1) - m) / 2
                    };
                    Some((l, ring))
                });
                check_annular_layers(
                    b,
                    &res,
                    LimitTarget { item: it, prims: &prims, net: p.net, pos: p.pos, layer: None },
                    rings,
                    &mut v,
                );
            }
        }
        v
    })?);

    Ok(out)
}

fn copper_span_indices(b: &Board, span: (LayerId, LayerId)) -> Option<(usize, usize)> {
    let stack = b.copper_stack();
    let a = stack.iter().position(|l| *l == span.0)?;
    let c = stack.iter().position(|l| *l == span.1)?;
    Some((a.min(c), a.max(c)))
}

fn is_through_via(b: &Board, via: &Via) -> bool {
    let stack = b.copper_stack();
    let Some((lo, hi)) = copper_span_indices(b, via.layers) else {
        return true;
    };
    lo == 0 && hi + 1 == stack.len()
}

fn is_microvia(b: &Board, via: &Via) -> bool {
    if let (Some(a), Some(c)) = (b.stack.layer(&via.layers.0.name()), b.stack.layer(&via.layers.1.name())) {
        let spans = b.stack.spans_between(a.uid, c.uid);
        if !spans.is_empty() {
            return spans
                .iter()
                .any(|sp| matches!(sp.kind, ViaKind::Micro | ViaKind::StackedMicro | ViaKind::StaggeredMicro));
        }
    }
    if !b.stack.spans.is_empty() {
        let Some((lo, hi)) = copper_span_indices(b, via.layers) else {
            return false;
        };
        if hi - lo != 1 {
            return false;
        }
        let stack = b.copper_stack();
        return b.stack.spans.iter().any(|sp| {
            if !matches!(sp.kind, ViaKind::StackedMicro | ViaKind::StaggeredMicro) {
                return false;
            }
            let (Some(sn_a), Some(sn_b)) = (b.stack.layer_by_uid(sp.from), b.stack.layer_by_uid(sp.to)) else {
                return false;
            };
            let (Some(la), Some(lb)) = (b.layer_by_name(&sn_a.name), b.layer_by_name(&sn_b.name)) else {
                return false;
            };
            let (Some(pa), Some(pb)) = (stack.iter().position(|&l| l == la), stack.iter().position(|&l| l == lb)) else {
                return false;
            };
            let (s_lo, s_hi) = (pa.min(pb), pa.max(pb));
            s_lo <= lo && hi <= s_hi
        });
    }
    let stack = b.copper_stack();
    let Some((lo, hi)) = copper_span_indices(b, via.layers) else {
        return false;
    };
    let last = stack.len().saturating_sub(1);
    let outer_ends = (lo == 0 || lo == last) as u8 + (hi == 0 || hi == last) as u8;
    outer_ends == 1 && hi - lo == 1
}

/// Checks drill and slot sizes for through vias, blind/buried vias, microvias, and pad holes.
pub(crate) fn drill_size_in(b: &Board, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let res = Resolver::new(b);
    let micro_kind = RuleKind::Other("microvia_hole_size".into());

    let mut out = par_chunks(b.vias.len(), 2000, ctx, |r| {
        let mut v = Vec::new();
        for i in r {
            let via = &b.vias[i];
            let it = ItemRef::Via(i as u32);
            let prims = [Prim::cap(via.pos, via.pos, via.size / 2)];
            let s = rules::Subject { item: it, net: via.net, prims: &prims };
            let use_micro = is_microvia(b, via) && {
                let (m_min, m_max, _, _) = res.item_limits_rule(b, &micro_kind, s, None);
                m_min.is_some() || m_max.is_some()
            };
            let rk = if use_micro { &micro_kind } else { &RuleKind::HoleSize };
            let target = LimitTarget { item: it, prims: &prims, net: via.net, pos: via.pos, layer: None };
            if let Some(viol) = check_limit(b, &res, "drill_out_of_range", rk, target, via.drill) {
                v.push(viol);
            }
        }
        v
    })?;

    out.extend(par_chunks(b.footprints.len(), 500, ctx, |r| {
        let mut v = Vec::new();
        for fi in r {
            let f = &b.footprints[fi];
            for (pi, p) in f.pads.iter().enumerate() {
                if !matches!(p.kind, PadKind::ThruHole | PadKind::NpThruHole) {
                    continue;
                }
                let Some(d) = &p.drill else { continue };
                let min_d = d.size.0.min(d.size.1);
                let max_d = d.size.0.max(d.size.1);
                if min_d <= 0 {
                    continue;
                }
                let it = ItemRef::Pad { fp: fi as u32, pad: pi as u32 };
                let prims = ticad_geom::index::pad_prims(p);
                let s = rules::Subject { item: it, net: p.net, prims: &prims };
                let (min, max, custom_rule, sev) = res.item_limits_rule(b, &RuleKind::HoleSize, s, None);
                let bad_min = min.is_some_and(|m| (min_d as f64) < m as f64 - DRC_EPSILON);
                let bad_max = max.is_some_and(|m| (max_d as f64) > m as f64 + DRC_EPSILON);
                if (bad_min || bad_max) && sev != rules::Severity::Ignore {
                    let (req, actual, default_rule) = if bad_min {
                        (min, min_d, "minimum hole size")
                    } else {
                        (max, max_d, "maximum hole size")
                    };
                    let rule = custom_rule.unwrap_or(default_rule);
                    v.push(
                        Violation::new(b, "drill_out_of_range", rule, vec![it], p.pos, None, req, Some(actual))
                            .with_severity(sev),
                    );
                }
            }
        }
        v
    })?);

    Ok(out)
}

fn span_thickness(b: &Board, span: (LayerId, LayerId)) -> Nm {
    let idx = |l: LayerId| {
        b.stack
            .layers
            .iter()
            .position(|sl| sl.kind == StackKind::Copper && LayerId::from_name(&sl.name) == Some(l))
    };
    if let (Some(a), Some(c)) = (idx(span.0), idx(span.1)) {
        let (lo, hi) = (a.min(c), a.max(c));
        return b.stack.layers[lo..=hi].iter().map(|l| l.thickness()).sum();
    }
    b.thickness()
}

fn through_thickness(b: &Board) -> Nm {
    let stack = b.copper_stack();
    if stack.len() >= 2 {
        span_thickness(b, (stack[0], *stack.last().unwrap()))
    } else {
        b.thickness()
    }
}

/// Checks drill aspect ratio (span thickness over hole diameter) for through holes and microvias.
pub(crate) fn aspect_ratio_in(b: &Board, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let res = Resolver::new(b);
    let aspect_kind = RuleKind::Other("aspect_ratio".into());

    let mut out = par_chunks(b.vias.len(), 2000, ctx, |r| {
        let mut v = Vec::new();
        for i in r {
            let via = &b.vias[i];
            if via.drill <= 0 || (!is_through_via(b, via) && !is_microvia(b, via)) {
                continue;
            }
            let it = ItemRef::Via(i as u32);
            let prims = [Prim::cap(via.pos, via.pos, via.size / 2)];
            let s = rules::Subject { item: it, net: via.net, prims: &prims };
            let (_, max, custom_rule, sev) = res.item_limits_rule(b, &aspect_kind, s, None);
            let Some(max_scaled) = max else { continue };
            if sev == rules::Severity::Ignore {
                continue;
            }
            let thick = span_thickness(b, via.layers);
            let ratio = thick as f64 / via.drill as f64;
            let max_ratio = max_scaled as f64 / ASPECT_SCALE;
            if ratio > max_ratio + 1e-6 {
                let rule = custom_rule.unwrap_or("maximum aspect ratio");
                v.push(
                    Violation::new(
                        b,
                        "aspect_ratio",
                        rule,
                        vec![it],
                        via.pos,
                        None,
                        Some(max_scaled),
                        Some((ratio * ASPECT_SCALE).round() as Nm),
                    )
                    .with_severity(sev),
                );
            }
        }
        v
    })?;

    let thru_thick = through_thickness(b);
    out.extend(par_chunks(b.footprints.len(), 500, ctx, |r| {
        let mut v = Vec::new();
        for fi in r {
            let f = &b.footprints[fi];
            for (pi, p) in f.pads.iter().enumerate() {
                if !matches!(p.kind, PadKind::ThruHole | PadKind::NpThruHole) {
                    continue;
                }
                let Some(d) = &p.drill else { continue };
                let diam = d.size.0.min(d.size.1);
                if diam <= 0 {
                    continue;
                }
                let it = ItemRef::Pad { fp: fi as u32, pad: pi as u32 };
                let prims = ticad_geom::index::pad_prims(p);
                let s = rules::Subject { item: it, net: p.net, prims: &prims };
                let (_, max, custom_rule, sev) = res.item_limits_rule(b, &aspect_kind, s, None);
                let Some(max_scaled) = max else { continue };
                if sev == rules::Severity::Ignore {
                    continue;
                }
                let ratio = thru_thick as f64 / diam as f64;
                let max_ratio = max_scaled as f64 / ASPECT_SCALE;
                if ratio > max_ratio + 1e-6 {
                    let rule = custom_rule.unwrap_or("maximum aspect ratio");
                    v.push(
                        Violation::new(
                            b,
                            "aspect_ratio",
                            rule,
                            vec![it],
                            p.pos,
                            None,
                            Some(max_scaled),
                            Some((ratio * ASPECT_SCALE).round() as Nm),
                        )
                        .with_severity(sev),
                    );
                }
            }
        }
        v
    })?);

    Ok(out)
}
