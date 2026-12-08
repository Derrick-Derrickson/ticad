//! Disallow rules, keep-out rule areas, and keep-in areas (REQ_RUL_016, ARCH_DRC_002).

use ticad_geom::index::{graphic_prims, pad_prims, track_prims, via_layers};
use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_geom::prim::P;
use ticad_geom::{ItemRef, Prim};
use ticad_model::area::{interior_overlaps, KeepIn, ObjectKind, RuleArea};
use ticad_model::geom::pad_polygon;
use ticad_model::stack::ViaKind;
use ticad_model::{Board, Footprint, GraphicGeom, LayerId, LayerSet, Point, TrackGeom, Via};
use ticad_rules::scope::{Ctx as RuleCtx, Subject};
use ticad_rules::{Rule, RuleKind, RuleSet, Severity};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::Violation;

const ARC_ERR: f64 = 10_000.0;

/// Checks tracks, vias, pads, zones, text, graphics, holes, and footprints against
/// `disallow` custom rules, keep-out rule areas, and placement/routing keep-in areas.
pub struct DisallowCheck;

impl Check for DisallowCheck {
    fn id(&self) -> &'static str {
        "items_not_allowed"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        disallow_in(ctx.board, scope, ctx.task)
    }
}

/// Registers the disallow / keep-out / keep-in check.
pub fn register(reg: &mut Registry) {
    reg.register(DisallowCheck);
}

#[derive(Clone, Copy, Default)]
struct DisallowTargets {
    track: bool,
    via_through: bool,
    via_blind: bool,
    via_buried: bool,
    via_micro: bool,
    pad: bool,
    zone: bool,
    text: bool,
    graphic: bool,
    hole: bool,
    footprint: bool,
}

impl DisallowTargets {
    fn from_choices(choices: &[String]) -> Self {
        let mut t = Self::default();
        for c in choices {
            match c.trim().to_ascii_lowercase().as_str() {
                "track" | "tracks" => t.track = true,
                "via" | "vias" => {
                    t.via_through = true;
                    t.via_blind = true;
                    t.via_buried = true;
                    t.via_micro = true;
                }
                "through_via" | "thru_via" => t.via_through = true,
                "blind_via" => t.via_blind = true,
                "buried_via" => t.via_buried = true,
                "blind_buried_via" => {
                    t.via_blind = true;
                    t.via_buried = true;
                }
                "micro_via" | "microvia" => t.via_micro = true,
                "pad" | "pads" => t.pad = true,
                "zone" | "zones" => t.zone = true,
                "text" | "texts" => t.text = true,
                "graphic" | "graphics" => t.graphic = true,
                "hole" | "holes" => t.hole = true,
                "footprint" | "footprints" => t.footprint = true,
                "all" => {
                    t.track = true;
                    t.via_through = true;
                    t.via_blind = true;
                    t.via_buried = true;
                    t.via_micro = true;
                    t.pad = true;
                    t.zone = true;
                    t.text = true;
                    t.graphic = true;
                    t.hole = true;
                    t.footprint = true;
                }
                _ => {}
            }
        }
        t
    }

    fn any(&self) -> bool {
        self.track
            || self.via_through
            || self.via_blind
            || self.via_buried
            || self.via_micro
            || self.pad
            || self.zone
            || self.text
            || self.graphic
            || self.hole
            || self.footprint
    }

    fn matches_via(&self, kind: ViaKind) -> bool {
        match kind {
            ViaKind::Through => self.via_through,
            ViaKind::Blind => self.via_blind,
            ViaKind::Buried => self.via_buried,
            ViaKind::Micro | ViaKind::StackedMicro | ViaKind::StaggeredMicro => self.via_micro,
        }
    }
}

struct DisallowRule<'a> {
    rule: &'a Rule,
    targets: DisallowTargets,
}

struct AreaEntry {
    area: RuleArea,
    parent_fp: Option<usize>,
    idx: usize,
}

impl AreaEntry {
    fn forbids_shape(&self, shape: &[Point], layer: LayerId) -> bool {
        self.area.layers.contains(layer) && interior_overlaps(&self.area.outline, shape)
    }
}

fn collect_areas(b: &Board) -> Vec<AreaEntry> {
    let mut out = Vec::new();
    for z in &b.zones {
        if let Some(mut area) = RuleArea::from_zone(z) {
            area.room = b.rooms.get(&area.uuid).cloned();
            let idx = out.len();
            out.push(AreaEntry {
                area,
                parent_fp: None,
                idx,
            });
        }
    }
    for (fi, fp) in b.footprints.iter().enumerate() {
        for z in &fp.zones {
            let bz = fp.zone_on_board(z);
            if let Some(area) = RuleArea::from_zone(&bz) {
                let idx = out.len();
                out.push(AreaEntry {
                    area,
                    parent_fp: Some(fi),
                    idx,
                });
            }
        }
    }
    out
}

pub(crate) fn disallow_in(
    b: &Board,
    scope: Region,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    if ctx.cancelled() {
        return Err(Cancelled);
    }

    let areas = collect_areas(b);
    let parsed_rules = if b.custom_rules.trim().is_empty() {
        RuleSet::default()
    } else {
        RuleSet::parse(&b.custom_rules)
    };
    let disallow_rules: Vec<DisallowRule<'_>> = parsed_rules
        .iter()
        .filter(|r| r.enabled && matches!(&r.kind, RuleKind::Other(k) if k == "disallow"))
        .filter_map(|r| {
            let targets = DisallowTargets::from_choices(&r.choices);
            targets.any().then_some(DisallowRule { rule: r, targets })
        })
        .collect();

    if areas.is_empty() && disallow_rules.is_empty() {
        return Ok(Vec::new());
    }

    let routing_keep_ins: Vec<&AreaEntry> = areas
        .iter()
        .filter(|a| a.area.keep_in == Some(KeepIn::Routing))
        .collect();
    let placement_keep_ins: Vec<&AreaEntry> = areas
        .iter()
        .filter(|a| a.area.keep_in == Some(KeepIn::Placement))
        .collect();

    let in_scope = |pos: Point| scope.is_none_or(|r| r.contains(pos));
    let mut out = Vec::new();

    check_tracks(b, &areas, &routing_keep_ins, &disallow_rules, &in_scope, &mut out);
    check_vias(b, &areas, &routing_keep_ins, &disallow_rules, &in_scope, &mut out);
    check_footprints(b, &areas, &placement_keep_ins, &disallow_rules, &in_scope, &mut out);
    check_pads(b, &areas, &disallow_rules, &in_scope, &mut out);
    check_zones(b, &areas, &disallow_rules, &in_scope, &mut out);
    check_texts_and_graphics(b, &disallow_rules, &in_scope, &mut out);

    Ok(out)
}

fn check_tracks(
    b: &Board,
    areas: &[AreaEntry],
    routing_keep_ins: &[&AreaEntry],
    rules: &[DisallowRule<'_>],
    in_scope: &impl Fn(Point) -> bool,
    out: &mut Vec<Violation>,
) {
    for (ti, t) in b.tracks.iter().enumerate() {
        let pos = t.endpoints().0;
        if !in_scope(pos) {
            continue;
        }
        let shape = track_shape(t);
        for entry in areas {
            if entry.area.forbids.track && entry.forbids_shape(&shape, t.layer) {
                out.push(Violation::new(
                    b,
                    "items_not_allowed",
                    area_rule_label("track", entry),
                    vec![ItemRef::Track(ti as u32)],
                    pos,
                    Some(t.layer),
                    None,
                    None,
                ));
            }
        }
        let layer_keep_ins: Vec<&&AreaEntry> = routing_keep_ins
            .iter()
            .filter(|a| a.area.layers.contains(t.layer))
            .collect();
        if !layer_keep_ins.is_empty()
            && !layer_keep_ins
                .iter()
                .any(|a| a.area.permits(ObjectKind::Track, &shape, t.layer))
        {
            out.push(Violation::new(
                b,
                "items_not_allowed",
                keep_in_label("track", "routing", layer_keep_ins[0]),
                vec![ItemRef::Track(ti as u32)],
                pos,
                Some(t.layer),
                None,
                None,
            ));
        }

        let prims = track_prims(t);
        let subj = Subject {
            item: ItemRef::Track(ti as u32),
            net: t.net,
            prims: &prims,
        };
        if let Some((label, sev)) = eval_disallow_single(b, rules, subj, t.layer, |dt| dt.track) {
            out.push(
                Violation::new(
                    b,
                    "items_not_allowed",
                    label,
                    vec![ItemRef::Track(ti as u32)],
                    pos,
                    Some(t.layer),
                    None,
                    None,
                )
                .with_severity(sev),
            );
        }
    }
}

fn check_vias(
    b: &Board,
    areas: &[AreaEntry],
    routing_keep_ins: &[&AreaEntry],
    rules: &[DisallowRule<'_>],
    in_scope: &impl Fn(Point) -> bool,
    out: &mut Vec<Violation>,
) {
    let stack = b.copper_stack();
    for (vi, v) in b.vias.iter().enumerate() {
        if !in_scope(v.pos) {
            continue;
        }
        let layers = via_layers(&stack, v);
        let shape = [v.pos];

        for entry in areas {
            if !entry.area.forbids.via {
                continue;
            }
            if let Some(l) = first_forbidding_layer(entry, &shape, layers) {
                out.push(Violation::new(
                    b,
                    "items_not_allowed",
                    area_rule_label("via", entry),
                    vec![ItemRef::Via(vi as u32)],
                    v.pos,
                    Some(l),
                    None,
                    None,
                ));
            }
        }

        'keepin: for l in layers.iter() {
            let layer_keep_ins: Vec<&&AreaEntry> = routing_keep_ins
                .iter()
                .filter(|a| a.area.layers.contains(l))
                .collect();
            if !layer_keep_ins.is_empty()
                && !layer_keep_ins
                    .iter()
                    .any(|a| a.area.permits(ObjectKind::Via, &shape, l))
            {
                out.push(Violation::new(
                    b,
                    "items_not_allowed",
                    keep_in_label("via", "routing", layer_keep_ins[0]),
                    vec![ItemRef::Via(vi as u32)],
                    v.pos,
                    Some(l),
                    None,
                    None,
                ));
                break 'keepin;
            }
        }

        let vkind = classify_via(b, v);
        let prims = [Prim::cap(v.pos, v.pos, v.size / 2)];
        let subj = Subject {
            item: ItemRef::Via(vi as u32),
            net: v.net,
            prims: &prims,
        };
        if let Some((label, sev, layer)) =
            eval_disallow_multi(b, rules, subj, layers, |dt| dt.matches_via(vkind))
        {
            out.push(
                Violation::new(
                    b,
                    "items_not_allowed",
                    label,
                    vec![ItemRef::Via(vi as u32)],
                    v.pos,
                    layer,
                    None,
                    None,
                )
                .with_severity(sev),
            );
        }
        if v.drill > 0
            && let Some((label, sev, layer)) =
                eval_disallow_multi(b, rules, subj, layers, |dt| dt.hole)
        {
            out.push(
                Violation::new(
                    b,
                    "items_not_allowed",
                    label,
                    vec![ItemRef::Via(vi as u32)],
                    v.pos,
                    layer,
                    None,
                    None,
                )
                .with_severity(sev),
            );
        }
    }
}

fn check_footprints(
    b: &Board,
    areas: &[AreaEntry],
    placement_keep_ins: &[&AreaEntry],
    rules: &[DisallowRule<'_>],
    in_scope: &impl Fn(Point) -> bool,
    out: &mut Vec<Violation>,
) {
    for (fi, fp) in b.footprints.iter().enumerate() {
        if !in_scope(fp.pos) {
            continue;
        }
        let (rings, basis) = footprint_shapes(fp);

        for entry in areas {
            if entry.parent_fp == Some(fi) {
                continue;
            }
            if entry.area.forbids.footprint
                && rings
                    .iter()
                    .any(|r| entry.forbids_shape(r, fp.layer))
            {
                let mut v = Violation::new(
                    b,
                    "items_not_allowed",
                    format!(
                        "footprint ({basis}) forbidden in {}",
                        area_desc(entry)
                    ),
                    Vec::new(),
                    fp.pos,
                    Some(fp.layer),
                    None,
                    None,
                );
                if !fp.uuid.is_empty() {
                    v.item_uuids.push(fp.uuid.clone());
                }
                out.push(v);
            }
        }

        let layer_keep_ins: Vec<&&AreaEntry> = placement_keep_ins
            .iter()
            .filter(|a| a.parent_fp != Some(fi) && a.area.layers.contains(fp.layer))
            .collect();
        if !layer_keep_ins.is_empty()
            && !layer_keep_ins.iter().any(|a| {
                rings
                    .iter()
                    .all(|r| a.area.permits(ObjectKind::Footprint, r, fp.layer))
            })
        {
            let mut v = Violation::new(
                b,
                "items_not_allowed",
                format!(
                    "footprint ({basis}) outside placement {}",
                    area_desc(layer_keep_ins[0])
                ),
                Vec::new(),
                fp.pos,
                Some(fp.layer),
                None,
                None,
            );
            if !fp.uuid.is_empty() {
                v.item_uuids.push(fp.uuid.clone());
            }
            out.push(v);
        }

        let prims: Vec<Prim> = rings
            .iter()
            .filter_map(|r| {
                if r.len() >= 3 {
                    Some(Prim::Poly {
                        pts: r.iter().map(|p| P::from(*p)).collect(),
                    })
                } else {
                    r.first().map(|p| Prim::cap(*p, *p, 0))
                }
            })
            .collect();
        let item = ItemRef::Footprint(fi as u32);
        let subj = Subject {
            item,
            net: Default::default(),
            prims: &prims,
        };
        if let Some((label, sev)) =
            eval_disallow_single(b, rules, subj, fp.layer, |dt| dt.footprint)
        {
            out.push(
                Violation::new(
                    b,
                    "items_not_allowed",
                    format!("{label} ({basis})"),
                    vec![item],
                    fp.pos,
                    Some(fp.layer),
                    None,
                    None,
                )
                .with_severity(sev),
            );
        }
    }
}

fn check_pads(
    b: &Board,
    areas: &[AreaEntry],
    rules: &[DisallowRule<'_>],
    in_scope: &impl Fn(Point) -> bool,
    out: &mut Vec<Violation>,
) {
    let copper = b.copper_layers();
    for (fi, fp) in b.footprints.iter().enumerate() {
        for (pi, pad) in fp.pads.iter().enumerate() {
            if !in_scope(pad.pos) {
                continue;
            }
            let shape = pad_polygon(pad, ARC_ERR);
            let pad_copper = pad.layers.intersect(copper);
            let layers = if pad_copper.is_empty() {
                pad.layers
            } else {
                pad_copper
            };
            let item = ItemRef::Pad {
                fp: fi as u32,
                pad: pi as u32,
            };

            for entry in areas {
                if entry.parent_fp == Some(fi) || !entry.area.forbids.pad {
                    continue;
                }
                if let Some(l) = first_forbidding_layer(entry, &shape, layers) {
                    out.push(Violation::new(
                        b,
                        "items_not_allowed",
                        area_rule_label("pad", entry),
                        vec![item],
                        pad.pos,
                        Some(l),
                        None,
                        None,
                    ));
                }
            }

            let prims = pad_prims(pad);
            let subj = Subject {
                item,
                net: pad.net,
                prims: &prims,
            };
            if let Some((label, sev, layer)) =
                eval_disallow_multi(b, rules, subj, layers, |dt| dt.pad)
            {
                out.push(
                    Violation::new(
                        b,
                        "items_not_allowed",
                        label,
                        vec![item],
                        pad.pos,
                        layer,
                        None,
                        None,
                    )
                    .with_severity(sev),
                );
            }
            if pad.drill.as_ref().is_some_and(|d| d.size.0 > 0)
                && let Some((label, sev, layer)) =
                    eval_disallow_multi(b, rules, subj, layers, |dt| dt.hole)
            {
                out.push(
                    Violation::new(
                        b,
                        "items_not_allowed",
                        label,
                        vec![item],
                        pad.pos,
                        layer,
                        None,
                        None,
                    )
                    .with_severity(sev),
                );
            }
        }
    }
}

fn check_zones(
    b: &Board,
    areas: &[AreaEntry],
    rules: &[DisallowRule<'_>],
    in_scope: &impl Fn(Point) -> bool,
    out: &mut Vec<Violation>,
) {
    for (zi, z) in b.zones.iter().enumerate() {
        if z.keepout.is_some() {
            continue;
        }
        let Some(pos) = z.outline.first().and_then(|r| r.first()).copied() else {
            continue;
        };
        if !in_scope(pos) {
            continue;
        }
        let item = ItemRef::ZoneFill {
            zone: zi as u32,
            fill: 0,
        };

        for entry in areas {
            if !entry.area.forbids.zone {
                continue;
            }
            let overlap_layers = z.layers.intersect(entry.area.layers);
            let hit_layer = overlap_layers.iter().find(|&l| {
                z.fills
                    .iter()
                    .any(|(fl, ring)| *fl == l && interior_overlaps(&entry.area.outline, ring))
            });
            if let Some(l) = hit_layer {
                out.push(Violation::new(
                    b,
                    "items_not_allowed",
                    area_rule_label("zone", entry),
                    vec![item],
                    pos,
                    Some(l),
                    None,
                    None,
                ));
            }
        }

        let prims: Vec<Prim> = z
            .outline
            .iter()
            .filter(|r| r.len() >= 3)
            .map(|r| Prim::Poly {
                pts: r.iter().map(|p| P::from(*p)).collect(),
            })
            .collect();
        let subj = Subject {
            item,
            net: z.net,
            prims: &prims,
        };
        if let Some((label, sev, layer)) =
            eval_disallow_multi(b, rules, subj, z.layers, |dt| dt.zone)
        {
            out.push(
                Violation::new(
                    b,
                    "items_not_allowed",
                    label,
                    vec![item],
                    pos,
                    layer,
                    None,
                    None,
                )
                .with_severity(sev),
            );
        }
    }
}

fn check_texts_and_graphics(
    b: &Board,
    rules: &[DisallowRule<'_>],
    in_scope: &impl Fn(Point) -> bool,
    out: &mut Vec<Violation>,
) {
    if rules.is_empty() {
        return;
    }

    for (ti, t) in b.texts.iter().enumerate() {
        if !in_scope(t.at) {
            continue;
        }
        let prims = [Prim::cap(t.at, t.at, 0)];
        let item = ItemRef::Text(ti as u32);
        let subj = Subject {
            item,
            net: Default::default(),
            prims: &prims,
        };
        if let Some((label, sev)) = eval_disallow_single(b, rules, subj, t.layer, |dt| dt.text) {
            out.push(
                Violation::new(
                    b,
                    "items_not_allowed",
                    label,
                    vec![item],
                    t.at,
                    Some(t.layer),
                    None,
                    None,
                )
                .with_severity(sev),
            );
        }
    }

    for (gi, g) in b.graphics.iter().enumerate() {
        let pos = graphic_anchor(g);
        if !in_scope(pos) {
            continue;
        }
        let is_text = matches!(&g.geom, GraphicGeom::Text { .. });
        let prims = graphic_prims(g);
        let prims = if prims.is_empty() {
            vec![Prim::cap(pos, pos, 0)]
        } else {
            prims
        };
        let item = ItemRef::Graphic(gi as u32);
        let subj = Subject {
            item,
            net: g.net,
            prims: &prims,
        };
        let pred = |dt: DisallowTargets| if is_text { dt.text } else { dt.graphic };
        if let Some((label, sev)) = eval_disallow_single(b, rules, subj, g.layer, pred) {
            out.push(
                Violation::new(
                    b,
                    "items_not_allowed",
                    label,
                    vec![item],
                    pos,
                    Some(g.layer),
                    None,
                    None,
                )
                .with_severity(sev),
            );
        }
    }

    for (fi, fp) in b.footprints.iter().enumerate() {
        for (gi, g) in fp.graphics.iter().enumerate() {
            if fp.is_private(g.layer) {
                continue;
            }
            let pos = graphic_anchor(g);
            if !in_scope(pos) {
                continue;
            }
            let is_text = matches!(&g.geom, GraphicGeom::Text { .. });
            let prims = graphic_prims(g);
            let prims = if prims.is_empty() {
                vec![Prim::cap(pos, pos, 0)]
            } else {
                prims
            };
            let item = ItemRef::FpGraphic {
                fp: fi as u32,
                idx: gi as u32,
            };
            let subj = Subject {
                item,
                net: g.net,
                prims: &prims,
            };
            let pred = |dt: DisallowTargets| if is_text { dt.text } else { dt.graphic };
            if let Some((label, sev)) = eval_disallow_single(b, rules, subj, g.layer, pred) {
                out.push(
                    Violation::new(
                        b,
                        "items_not_allowed",
                        label,
                        vec![item],
                        pos,
                        Some(g.layer),
                        None,
                        None,
                    )
                    .with_severity(sev),
                );
            }
        }
    }
}

fn eval_disallow_single<'a>(
    b: &Board,
    rules: &[DisallowRule<'a>],
    subj: Subject<'_>,
    layer: LayerId,
    pred: impl Fn(DisallowTargets) -> bool,
) -> Option<(&'a str, Severity)> {
    let rctx = RuleCtx {
        b,
        a: subj,
        bb: None,
        layer: Some(layer),
        cache: None,
        maybe: None,
    };
    let mut verdict = None;
    for dr in rules {
        if !pred(dr.targets) {
            continue;
        }
        if dr.rule.value_on(&dr.rule.kind, Some(layer), b).is_none() {
            continue;
        }
        if let Some(cond) = &dr.rule.condition
            && !rctx.matches(cond)
        {
            continue;
        }
        if dr.rule.severity == Severity::Ignore {
            verdict = None;
        } else {
            let label = if dr.rule.name.is_empty() {
                "item disallowed by rule"
            } else {
                dr.rule.name.as_str()
            };
            verdict = Some((label, dr.rule.severity));
        }
    }
    verdict
}

fn eval_disallow_multi<'a>(
    b: &Board,
    rules: &[DisallowRule<'a>],
    subj: Subject<'_>,
    layers: LayerSet,
    pred: impl Fn(DisallowTargets) -> bool,
) -> Option<(&'a str, Severity, Option<LayerId>)> {
    let mut verdict = None;
    for dr in rules {
        if !pred(dr.targets) {
            continue;
        }
        let matched_layer = layers.iter().find(|&l| {
            if dr.rule.value_on(&dr.rule.kind, Some(l), b).is_none() {
                return false;
            }
            if let Some(cond) = &dr.rule.condition {
                let rctx = RuleCtx {
                    b,
                    a: subj,
                    bb: None,
                    layer: Some(l),
                    cache: None,
                    maybe: None,
                };
                rctx.matches(cond)
            } else {
                true
            }
        });
        let Some(l) = matched_layer else {
            continue;
        };
        if dr.rule.severity == Severity::Ignore {
            verdict = None;
        } else {
            let label = if dr.rule.name.is_empty() {
                "item disallowed by rule"
            } else {
                dr.rule.name.as_str()
            };
            verdict = Some((label, dr.rule.severity, Some(l)));
        }
    }
    verdict
}

fn first_forbidding_layer(
    entry: &AreaEntry,
    shape: &[Point],
    layers: LayerSet,
) -> Option<LayerId> {
    layers
        .intersect(entry.area.layers)
        .iter()
        .find(|&l| entry.forbids_shape(shape, l))
}

fn track_shape(t: &ticad_model::Track) -> Vec<Point> {
    match t.geom {
        TrackGeom::Segment { a, b } => vec![a, b],
        TrackGeom::Arc { start, mid, end } => ticad_model::geom::arc_points(start, mid, end, ARC_ERR),
    }
}

fn footprint_shapes(fp: &Footprint) -> (Vec<Vec<Point>>, &'static str) {
    let crtyd_layer = if fp.layer == LayerId::B_CU {
        LayerId::B_CRTYD
    } else {
        LayerId::F_CRTYD
    };
    if let Some(poly) = fp.courtyard(crtyd_layer)
        && !poly.rings.is_empty()
    {
        return (poly.rings, "courtyard");
    }

    let pads: Vec<Vec<Point>> = fp
        .pads
        .iter()
        .map(|p| pad_polygon(p, ARC_ERR))
        .filter(|poly| !poly.is_empty())
        .collect();
    if !pads.is_empty() {
        (pads, "pads' bounds")
    } else {
        (vec![vec![fp.pos]], "pads' bounds")
    }
}

fn classify_via(b: &Board, v: &Via) -> ViaKind {
    let stack = b.copper_stack();
    let at = |l: LayerId| stack.iter().position(|x| *x == l);
    match (at(v.layers.0), at(v.layers.1)) {
        (Some(x), Some(y)) => {
            let last = stack.len().saturating_sub(1);
            let outer = |p: usize| p == 0 || p == last;
            match (outer(x), outer(y)) {
                (true, true) => ViaKind::Through,
                (false, false) => ViaKind::Buried,
                _ if x.abs_diff(y) == 1 => ViaKind::Micro,
                _ => ViaKind::Blind,
            }
        }
        _ => ViaKind::Through,
    }
}

fn graphic_anchor(g: &ticad_model::Graphic) -> Point {
    match &g.geom {
        GraphicGeom::Simple(ticad_model::Shape::Segment { a, .. }) => *a,
        GraphicGeom::Simple(ticad_model::Shape::Arc { start, .. }) => *start,
        GraphicGeom::Simple(ticad_model::Shape::Circle { center, .. }) => *center,
        GraphicGeom::Simple(ticad_model::Shape::Rect { a, .. }) => *a,
        GraphicGeom::Poly(pts) => pts.first().copied().unwrap_or(Point::ZERO),
        GraphicGeom::Text { item, .. } => item.at,
    }
}

fn area_desc(entry: &AreaEntry) -> String {
    if !entry.area.name.is_empty() {
        format!("rule area '{}'", entry.area.name)
    } else if !entry.area.uuid.is_empty() {
        format!("keep-out area ({})", entry.area.uuid)
    } else {
        format!("keep-out area #{}", entry.idx)
    }
}

fn area_rule_label(kind: &str, entry: &AreaEntry) -> String {
    format!("{kind} forbidden in {}", area_desc(entry))
}

fn keep_in_label(kind: &str, keep_in_kind: &str, entry: &AreaEntry) -> String {
    if !entry.area.name.is_empty() {
        format!("{kind} outside {keep_in_kind} keep-in area '{}'", entry.area.name)
    } else if !entry.area.uuid.is_empty() {
        format!("{kind} outside {keep_in_kind} keep-in area ({})", entry.area.uuid)
    } else {
        format!("{kind} outside {keep_in_kind} keep-in area #{}", entry.idx)
    }
}
