//! Allowed routing layers (`routing_layers`, REQ_RUL_070) and vias under SMD pads
//! (`vias_under_smd`, REQ_RUL_071) DRC checks.

use ticad_geom::index::{track_prims, via_layers};
use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_geom::prim::gap;
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::{Board, LayerId, PadKind, Rect};
use ticad_rules::model::{LayerSel, Rule, RuleKind, RuleSet, Severity};
use ticad_rules::scope::{Ctx as RuleCtx, Subject};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, Violation, DRC_EPSILON};

const ITEM_CHUNK: usize = 2000;

/// Checks that every track lies on a copper layer permitted for its net or net class (REQ_RUL_070).
pub struct RoutingLayersCheck;

impl Check for RoutingLayersCheck {
    fn id(&self) -> &'static str {
        "routing_layers"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        routing_layers_in(ctx.board, scope, ctx.task)
    }
}

/// Checks that no via lies inside an SMD pad where the rule scope forbids via-in-pad (REQ_RUL_071).
pub struct ViasUnderSmdCheck;

impl Check for ViasUnderSmdCheck {
    fn id(&self) -> &'static str {
        "vias_under_smd"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        vias_under_smd_in(ctx.board, ctx.index, scope, ctx.task)
    }
}

/// Registers allowed routing layers and vias-under-SMD DRC checks.
pub fn register(reg: &mut Registry) {
    reg.register(RoutingLayersCheck);
    reg.register(ViasUnderSmdCheck);
}

fn is_routing_layers_rule(r: &Rule) -> bool {
    matches!(
        &r.kind,
        RuleKind::Other(k) if k == "routing_layers" || k == "permitted_layers"
    )
}

fn is_disallow_track_rule(r: &Rule) -> bool {
    matches!(&r.kind, RuleKind::Other(k) if k == "disallow")
        && r.choices
            .iter()
            .any(|c| matches!(c.to_ascii_lowercase().as_str(), "track" | "tracks" | "all"))
}

fn layer_matches_choice(b: &Board, layer: LayerId, choice: &str) -> bool {
    let lc = choice.trim().to_ascii_lowercase();
    match lc.as_str() {
        "any" | "all" | "*" => true,
        "outer" => layer == LayerId::F_CU || layer == LayerId::B_CU,
        "inner" => {
            layer.is_copper()
                && layer != LayerId::F_CU
                && layer != LayerId::B_CU
                && b.copper_layers().contains(layer)
        }
        _ => LayerId::from_name(choice.trim())
            .or_else(|| b.layer_by_name(choice.trim()))
            .is_some_and(|id| id == layer),
    }
}

fn rule_permits_layer(b: &Board, r: &Rule, layer: LayerId) -> bool {
    if r.choices.is_empty() {
        return r.value_on(&r.kind, Some(layer), b).is_some();
    }
    r.choices.iter().any(|c| layer_matches_choice(b, layer, c))
}

fn track_layer_violation<'a>(
    b: &Board,
    rules: &'a [Rule],
    subj: Subject<'_>,
    layer: LayerId,
) -> Option<(&'a str, Severity)> {
    let rctx = RuleCtx {
        b,
        a: subj,
        bb: None,
        layer: Some(layer),
        cache: None,
        maybe: None,
    };

    let mut permitted_verdict: Option<(&str, Severity, bool)> = None;
    let mut disallow_verdict: Option<(&str, Severity)> = None;

    for r in rules {
        if !r.enabled {
            continue;
        }
        if let Some(cond) = &r.condition
            && !rctx.matches(cond)
        {
            continue;
        }
        if is_routing_layers_rule(r) {
            if r.severity == Severity::Ignore {
                permitted_verdict = Some((r.name.as_str(), Severity::Ignore, true));
            } else {
                let ok = rule_permits_layer(b, r, layer);
                permitted_verdict = Some((r.name.as_str(), r.severity, ok));
            }
        } else if is_disallow_track_rule(r) && r.value_on(&r.kind, Some(layer), b).is_some() {
            if r.severity == Severity::Ignore {
                disallow_verdict = None;
            } else {
                disallow_verdict = Some((r.name.as_str(), r.severity));
            }
        }
    }

    if let Some((name, sev, ok)) = permitted_verdict
        && !ok
        && sev != Severity::Ignore
    {
        let label = if name.is_empty() {
            "track on unpermitted routing layer"
        } else {
            name
        };
        return Some((label, sev));
    }

    if let Some((name, sev)) = disallow_verdict {
        let label = if name.is_empty() {
            "track disallowed on layer"
        } else {
            name
        };
        return Some((label, sev));
    }

    None
}

pub(crate) fn routing_layers_in(
    b: &Board,
    scope: Region,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    if b.custom_rules.trim().is_empty() || b.tracks.is_empty() {
        return Ok(Vec::new());
    }
    let rule_set = RuleSet::parse(&b.custom_rules);
    let relevant: Vec<Rule> = rule_set
        .0
        .into_iter()
        .filter(|r| r.enabled && (is_routing_layers_rule(r) || is_disallow_track_rule(r)))
        .collect();
    if relevant.is_empty() {
        return Ok(Vec::new());
    }

    par_chunks(b.tracks.len(), ITEM_CHUNK, ctx, |range| {
        let mut out = Vec::new();
        for i in range {
            let t = &b.tracks[i];
            let pos = t.endpoints().0;
            if let Some(reg) = scope
                && !reg.contains(pos)
            {
                continue;
            }
            let prims = track_prims(t);
            let subj = Subject {
                item: ItemRef::Track(i as u32),
                net: t.net,
                prims: &prims,
            };
            if let Some((rule, sev)) = track_layer_violation(b, &relevant, subj, t.layer) {
                out.push(
                    Violation::new(
                        b,
                        "routing_layers",
                        rule,
                        vec![ItemRef::Track(i as u32)],
                        pos,
                        Some(t.layer),
                        None,
                        None,
                    )
                    .with_severity(sev),
                );
            }
        }
        out
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VipPolicy {
    Allow,
    Forbid,
}

fn parse_vip_policy(r: &Rule) -> Option<VipPolicy> {
    match &r.kind {
        RuleKind::Other(k) if k == "via_in_pad" || k == "vias_under_smd" => {
            if r.severity == Severity::Ignore {
                return Some(VipPolicy::Allow);
            }
            for c in &r.choices {
                match c.trim().to_ascii_lowercase().as_str() {
                    "no" | "false" | "disallow" | "forbid" | "forbidden" | "off" | "0" => {
                        return Some(VipPolicy::Forbid);
                    }
                    "yes" | "true" | "allow" | "allowed" | "on" | "1" => {
                        return Some(VipPolicy::Allow);
                    }
                    _ => {}
                }
            }
            if let Some((_, v)) = r.values.0.first()
                && let Some(opt) = v.opt
            {
                return Some(if opt == 0 {
                    VipPolicy::Forbid
                } else {
                    VipPolicy::Allow
                });
            }
            None
        }
        RuleKind::Other(k) if k == "disallow" => {
            let targets_vip = r.choices.iter().any(|c| {
                matches!(
                    c.trim().to_ascii_lowercase().as_str(),
                    "via_in_pad" | "vias_under_smd"
                )
            });
            if !targets_vip {
                return None;
            }
            if r.severity == Severity::Ignore {
                Some(VipPolicy::Allow)
            } else {
                Some(VipPolicy::Forbid)
            }
        }
        _ => None,
    }
}

fn is_vip_rule(r: &Rule) -> bool {
    parse_vip_policy(r).is_some()
}

fn layer_sel_covers(r: &Rule, layer: LayerId, b: &Board) -> bool {
    r.values.0.iter().any(|(sel, _)| match sel {
        LayerSel::Any => true,
        LayerSel::Outer => layer == LayerId::F_CU || layer == LayerId::B_CU,
        LayerSel::Inner => {
            layer.is_copper()
                && layer != LayerId::F_CU
                && layer != LayerId::B_CU
                && b.copper_layers().contains(layer)
        }
        LayerSel::One(target) => *target == layer,
    }) || r.values.0.is_empty()
}

fn vip_forbidden<'a>(
    b: &Board,
    rules: &'a [Rule],
    via_subj: Subject<'_>,
    pad_subj: Subject<'_>,
    layer: LayerId,
) -> Option<(&'a str, Severity)> {
    let via_ctx = RuleCtx {
        b,
        a: via_subj,
        bb: Some(pad_subj),
        layer: Some(layer),
        cache: None,
        maybe: None,
    };
    let pad_ctx = RuleCtx {
        b,
        a: pad_subj,
        bb: Some(via_subj),
        layer: Some(layer),
        cache: None,
        maybe: None,
    };

    let mut verdict: Option<(&str, Severity, VipPolicy)> = None;
    for r in rules {
        if !r.enabled || !layer_sel_covers(r, layer, b) {
            continue;
        }
        let Some(policy) = parse_vip_policy(r) else {
            continue;
        };
        if let Some(cond) = &r.condition
            && !(via_ctx.matches(cond) || pad_ctx.matches(cond))
        {
            continue;
        }
        verdict = Some((r.name.as_str(), r.severity, policy));
    }

    match verdict {
        Some((name, sev, VipPolicy::Forbid)) if sev != Severity::Ignore => {
            let label = if name.is_empty() {
                "via in SMD pad forbidden"
            } else {
                name
            };
            Some((label, sev))
        }
        _ => None,
    }
}

pub(crate) fn vias_under_smd_in(
    b: &Board,
    idx: &CopperIndex,
    scope: Region,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    if b.custom_rules.trim().is_empty() || b.vias.is_empty() || b.footprints.is_empty() {
        return Ok(Vec::new());
    }
    let rule_set = RuleSet::parse(&b.custom_rules);
    let relevant: Vec<Rule> = rule_set
        .0
        .into_iter()
        .filter(|r| r.enabled && is_vip_rule(r))
        .collect();
    if relevant.is_empty() {
        return Ok(Vec::new());
    }

    let copper_stack = b.copper_stack();

    par_chunks(b.vias.len(), ITEM_CHUNK, ctx, |range| {
        let mut out = Vec::new();
        for i in range {
            let via = &b.vias[i];
            if let Some(reg) = scope
                && !reg.contains(via.pos)
            {
                continue;
            }
            let via_probe = [Prim::cap(via.pos, via.pos, 1)];
            let via_item = ItemRef::Via(i as u32);
            let via_subj = Subject {
                item: via_item,
                net: via.net,
                prims: &via_probe,
            };
            let pt_box = Rect::from_points(via.pos, via.pos);
            let mut seen_pads: Vec<(u32, u32)> = Vec::new();

            for layer in via_layers(&copper_stack, via).iter() {
                for cand_id in idx.query_items(layer, &pt_box) {
                    let cand = &idx.items[cand_id as usize];
                    let ItemRef::Pad { fp, pad } = cand.item else {
                        continue;
                    };
                    if seen_pads.contains(&(fp, pad)) {
                        continue;
                    }
                    let Some(fp_ref) = b.footprints.nth(fp as usize) else {
                        continue;
                    };
                    let Some(pad_ref) = fp_ref.pads.get(pad as usize) else {
                        continue;
                    };
                    if pad_ref.kind != PadKind::Smd {
                        continue;
                    }
                    let inside = cand.prims.iter().any(|p| gap(p, &via_probe[0]) <= DRC_EPSILON);
                    if !inside {
                        continue;
                    }
                    seen_pads.push((fp, pad));
                    let pad_subj = Subject {
                        item: cand.item,
                        net: pad_ref.net,
                        prims: &cand.prims,
                    };
                    if let Some((rule, sev)) = vip_forbidden(b, &relevant, via_subj, pad_subj, layer) {
                        out.push(
                            Violation::new(
                                b,
                                "vias_under_smd",
                                rule,
                                vec![via_item, cand.item],
                                via.pos,
                                Some(layer),
                                None,
                                None,
                            )
                            .with_severity(sev),
                        );
                    }
                }
            }
        }
        out
    })
}
