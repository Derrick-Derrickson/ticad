//! Allowed routing layers (`routing_layers`, REQ_RUL_070) and vias under SMD pads
//! (`vias_under_smd`, REQ_RUL_071) DRC checks.
//!
//! Both checks query [`ticad_rules::Resolver`] (`permitted_layer_verdict` and
//! `via_in_pad_policy`) so the interactive router and DRC share one rule evaluation.
//!
//! ## Custom-rule syntax (`Board::custom_rules`)
//!
//! Allowed routing layers (`REQ_RUL_070`):
//!
//! ```text
//! (rule "rf_outer_only"
//!   (condition "A.NetClass == 'RF'")
//!   (constraint routing_layers (allowed F.Cu B.Cu)))
//!
//! (rule "clk_no_inner"
//!   (layer inner)
//!   (condition "A.NetName == 'CLK'")
//!   (constraint disallow track))
//! ```
//!
//! `routing_layers` and `permitted_layers` accept `(allowed ...)` or bare layer words:
//! `any`, `all`, `*`, `outer`, `inner`, or a copper layer name (`F.Cu`, `B.Cu`, `In1.Cu`, ...).
//! `disallow` accepts `track`, `tracks`, or `all` (restricted by `(layer ...)` when given).
//!
//! Vias under SMD pads (`REQ_RUL_071`):
//!
//! ```text
//! (rule "no_vip_restricted"
//!   (condition "A.NetClass == 'RESTRICTED'")
//!   (constraint via_in_pad (allowed no)))
//!
//! (rule "no_vip_u2"
//!   (condition "A.Reference == 'U2'")
//!   (constraint disallow via_in_pad))
//! ```
//!
//! `via_in_pad` and `vias_under_smd` accept `(allowed <word>)` or a bare word:
//! forbidding words (`no`, `false`, `disallow`, `forbid`, `forbidden`, `off`, `0`) or
//! allowing words (`yes`, `true`, `allow`, `allowed`, `on`, `1`). `disallow via_in_pad`
//! and `disallow vias_under_smd` also forbid vias in SMD pads. Unknown choice words are
//! rejected when parsing the rules file.
//!
//! As in the rule model, the last matching enabled rule wins, and `(severity ignore)`
//! exempts matching items.

use ticad_geom::index::{track_prims, via_layers};
use ticad_geom::par::{Cancelled, TaskCtx};
use ticad_geom::prim::gap;
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::{Board, PadKind, Rect};
use ticad_rules::scope::Subject;
use ticad_rules::{Resolver, ViaInPadPolicy};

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

pub(crate) fn routing_layers_in(
    b: &Board,
    scope: Region,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    if b.custom_rules.trim().is_empty() || b.tracks.is_empty() {
        return Ok(Vec::new());
    }
    let res = Resolver::new(b);
    if !res.has_routing_layer_rules() {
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
            if let Some((rule, sev)) = res.permitted_layer_verdict(b, subj, t.layer) {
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

pub(crate) fn vias_under_smd_in(
    b: &Board,
    idx: &CopperIndex,
    scope: Region,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    if b.custom_rules.trim().is_empty() || b.vias.is_empty() || b.footprints.is_empty() {
        return Ok(Vec::new());
    }
    let res = Resolver::new(b);
    if !res.has_via_in_pad_rules() {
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
                    if let Some((ViaInPadPolicy::Forbid, rule, sev)) =
                        res.via_in_pad_policy(b, via_subj, pad_subj, layer)
                    {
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
