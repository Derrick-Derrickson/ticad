//! Via style (REQ_RUL_066), via type/span (REQ_RUL_068), and microvia stack/stagger (REQ_RTE_103) checks.

use std::collections::VecDeque;

use ticad_geom::par::{one_task, Cancelled, TaskCtx};
use ticad_geom::{ItemRef, Prim};
use ticad_model::stack::{LayerUid, StackKind};
use ticad_model::{Board, LayerId, Nm, Point, Via};
use ticad_rules::{Resolver, RuleKind, Severity};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, rules, Violation, DRC_EPSILON};

/// Checks that every via's pad diameter and drill match the via style allowed for its net and region.
pub struct ViaStyleCheck;

impl Check for ViaStyleCheck {
    fn id(&self) -> &'static str {
        "via_style"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        via_style_in(ctx.board, ctx.task)
    }
}

/// Checks that every via's type and layer span are permitted for its layer pair.
pub struct ViaSpanCheck;

impl Check for ViaSpanCheck {
    fn id(&self) -> &'static str {
        "via_span"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        via_span_in(ctx.board, ctx.task)
    }
}

/// Checks HDI rules for stacked and staggered microvias (max stack height, buried-via stacking, min stagger).
pub struct MicroviaStackCheck;

impl Check for MicroviaStackCheck {
    fn id(&self) -> &'static str {
        "microvia_stack"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        one_task(ctx.task, || microvia_stack(ctx.board))
    }
}

/// Registers all via style, span, and microvia stack checks.
pub fn register(reg: &mut Registry) {
    reg.register(ViaStyleCheck);
    reg.register(ViaSpanCheck);
    reg.register(MicroviaStackCheck);
}

/// Checks each via against the same `via_for` resolver query used by the router.
pub(crate) fn via_style_in(b: &Board, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let res = Resolver::new(b);
    let r = &b.rules;
    par_chunks(b.vias.len(), 2000, ctx, |range| {
        let mut out = Vec::new();
        for i in range {
            let via = &b.vias[i];
            let it = ItemRef::Via(i as u32);
            let probe = [Prim::cap(via.pos, via.pos, 1)];
            let subject = rules::Subject { item: it, net: via.net, prims: &probe };
            let dv = res.value_extended(b, &RuleKind::HoleSize, subject, None);
            let sv = res.value_extended(b, &RuleKind::ViaDiameter, subject, None);
            let has_netclass_style = b
                .net_params(via.net)
                .is_some_and(|c| c.name != "Default" && (c.via_diameter > 0 || c.via_drill > 0));
            let default_drill_opt = r.via_drill.max(r.min_through_hole);
            let default_size_opt = r.via_size.max(r.min_via_diameter);
            let has_custom_style = dv.opt != Some(default_drill_opt) || sv.opt != Some(default_size_opt);
            if !has_netclass_style && !has_custom_style {
                continue;
            }
            let allowed_drill = dv.preferred().unwrap_or(r.min_through_hole);
            let allowed_size = sv
                .preferred()
                .unwrap_or(r.min_via_diameter)
                .max(allowed_drill + 2 * r.min_annular_ring);
            let size_diff = (via.size - allowed_size).abs() as f64 > DRC_EPSILON;
            let drill_diff = (via.drill - allowed_drill).abs() as f64 > DRC_EPSILON;
            if size_diff || drill_diff {
                let (rule, req, act) = if size_diff {
                    ("via style diameter", allowed_size, via.size)
                } else {
                    ("via style drill", allowed_drill, via.drill)
                };
                out.push(Violation::new(b, "via_style", rule, vec![it], via.pos, None, Some(req), Some(act)));
            }
        }
        out
    })
}

fn copper_layers(b: &Board) -> Vec<(LayerId, LayerUid)> {
    let from_stack: Vec<(LayerId, LayerUid)> = b
        .stack
        .layers
        .iter()
        .filter(|l| l.kind == StackKind::Copper)
        .filter_map(|l| b.layer_by_name(&l.name).map(|id| (id, l.uid)))
        .collect();
    if from_stack.len() >= 2 {
        return from_stack;
    }
    b.copper_stack().into_iter().map(|id| (id, LayerUid(0))).collect()
}

/// Checks each via's type and layer span against `b.stack.spans` (or through-only if empty).
pub(crate) fn via_span_in(b: &Board, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let copper = copper_layers(b);
    let pos_of = |layer: LayerId| copper.iter().position(|(id, _)| *id == layer);
    par_chunks(b.vias.len(), 2000, ctx, |range| {
        let mut out = Vec::new();
        for i in range {
            let via = &b.vias[i];
            let it = ItemRef::Via(i as u32);
            let (Some(a), Some(c)) = (pos_of(via.layers.0), pos_of(via.layers.1)) else {
                out.push(Violation::new(b, "via_span", "via layer not in copper stack", vec![it], via.pos, None, None, None));
                continue;
            };
            if a == c {
                out.push(Violation::new(b, "via_span", "via requires two distinct copper layers", vec![it], via.pos, None, None, None));
                continue;
            }
            let (lo, hi) = (a.min(c), a.max(c));
            if b.stack.spans.is_empty() {
                if lo != 0 || hi + 1 != copper.len() {
                    out.push(Violation::new(b, "via_span", "via span not permitted", vec![it], via.pos, None, None, None));
                }
            } else if b.stack.spans_between(copper[lo].1, copper[hi].1).is_empty() {
                out.push(Violation::new(b, "via_span", "via span not permitted", vec![it], via.pos, None, None, None));
            }
        }
        out
    })
}

fn dist(a: Point, b: Point) -> f64 {
    ((a.x - b.x) as f64).hypot((a.y - b.y) as f64)
}

fn span_indices(stack: &[LayerId], via: &Via) -> Option<(usize, usize)> {
    let a = stack.iter().position(|&l| l == via.layers.0)?;
    let c = stack.iter().position(|&l| l == via.layers.1)?;
    Some((a.min(c), a.max(c)))
}

fn is_stacked(a: &Via, b: &Via) -> bool {
    dist(a.pos, b.pos) <= (a.drill + b.drill) as f64 / 2.0 + DRC_EPSILON
}

fn microvia_stack(b: &Board) -> Vec<Violation> {
    let stack = b.copper_stack();
    let n = stack.len();
    if n < 3 || b.vias.is_empty() {
        return Vec::new();
    }

    let spans: Vec<Option<(usize, usize)>> = b.vias.iter().map(|v| span_indices(&stack, v)).collect();
    let is_micro_stage = |idx: usize| -> bool {
        spans[idx].is_some_and(|(lo, hi)| hi - lo == 1)
    };
    let is_buried_core = |idx: usize| -> bool {
        spans[idx].is_some_and(|(lo, hi)| lo > 0 && hi + 1 < n && hi - lo >= 2)
    };

    let res = Resolver::new(b);
    let stack_height_kind = RuleKind::Other("microvia_stack_height".into());
    let stagger_kind = RuleKind::Other("microvia_stagger".into());
    let mut out = Vec::new();

    // 1. Maximum stack height across connected stacked microvia stages.
    let mut visited = vec![false; b.vias.len()];
    for start in 0..b.vias.len() {
        if visited[start] || !is_micro_stage(start) {
            continue;
        }
        let mut comp = Vec::new();
        let mut q = VecDeque::new();
        visited[start] = true;
        q.push_back(start);
        while let Some(u) = q.pop_front() {
            comp.push(u);
            let (lo_u, hi_u) = spans[u].unwrap();
            for v in 0..b.vias.len() {
                if visited[v] || !is_micro_stage(v) || b.vias[v].net != b.vias[u].net {
                    continue;
                }
                let (lo_v, hi_v) = spans[v].unwrap();
                if (hi_u == lo_v || hi_v == lo_u) && is_stacked(&b.vias[u], &b.vias[v]) {
                    visited[v] = true;
                    q.push_back(v);
                }
            }
        }
        if comp.len() <= 1 {
            continue;
        }
        comp.sort_unstable();
        let anchor = &b.vias[comp[0]];
        let probe = [Prim::cap(anchor.pos, anchor.pos, 1)];
        let subj = rules::Subject { item: ItemRef::Via(comp[0] as u32), net: anchor.net, prims: &probe };
        let (_, max_raw, custom_rule, sev) = res.item_limits_rule(b, &stack_height_kind, subj, None);
        let max_height = match max_raw {
            Some(m) if m >= 1_000_000 => (m / 1_000_000) as usize,
            Some(m) if m > 0 => m as usize,
            _ => 2,
        };
        if comp.len() > max_height && sev != Severity::Ignore {
            let items: Vec<ItemRef> = comp.iter().map(|&i| ItemRef::Via(i as u32)).collect();
            let rule = custom_rule.unwrap_or("maximum microvia stack height");
            out.push(
                Violation::new(
                    b,
                    "microvia_stack",
                    rule,
                    items,
                    anchor.pos,
                    None,
                    Some(max_height as Nm),
                    Some(comp.len() as Nm),
                )
                .with_severity(sev),
            );
        }
    }

    // 2. Microvia stacked on a buried via & 3. Minimum stagger between offset microvias.
    for i in 0..b.vias.len() {
        let Some((lo_i, hi_i)) = spans[i] else { continue };
        let micro_i = is_micro_stage(i);
        let buried_i = is_buried_core(i);
        if !micro_i && !buried_i {
            continue;
        }
        for (j, span_j) in spans.iter().enumerate().skip(i + 1) {
            if b.vias[i].net != b.vias[j].net {
                continue;
            }
            let Some((lo_j, hi_j)) = *span_j else { continue };
            if hi_i != lo_j && hi_j != lo_i {
                continue;
            }
            let micro_j = is_micro_stage(j);
            let buried_j = is_buried_core(j);
            if !micro_i && !micro_j {
                continue;
            }
            let stacked = is_stacked(&b.vias[i], &b.vias[j]);
            if stacked && ((micro_i && buried_j) || (micro_j && buried_i)) {
                out.push(Violation::new(
                    b,
                    "microvia_stack",
                    "microvia stacked on buried via",
                    vec![ItemRef::Via(i as u32), ItemRef::Via(j as u32)],
                    b.vias[i].pos,
                    None,
                    None,
                    None,
                ));
                continue;
            }
            if !stacked && (micro_i || buried_i) && (micro_j || buried_j) {
                let d = dist(b.vias[i].pos, b.vias[j].pos);
                let probe = [Prim::cap(b.vias[i].pos, b.vias[i].pos, 1)];
                let subj = rules::Subject { item: ItemRef::Via(i as u32), net: b.vias[i].net, prims: &probe };
                let (min_rule, _, custom_rule, sev) = res.item_limits_rule(b, &stagger_kind, subj, None);
                let min_stagger = min_rule.unwrap_or((b.vias[i].size + b.vias[j].size) / 2);
                if d < min_stagger as f64 - DRC_EPSILON && sev != Severity::Ignore {
                    let rule = custom_rule.unwrap_or("microvia minimum stagger");
                    out.push(
                        Violation::new(
                            b,
                            "microvia_stack",
                            rule,
                            vec![ItemRef::Via(i as u32), ItemRef::Via(j as u32)],
                            b.vias[i].pos,
                            None,
                            Some(min_stagger),
                            Some(d.round() as Nm),
                        )
                        .with_severity(sev),
                    );
                }
            }
        }
    }

    out
}
