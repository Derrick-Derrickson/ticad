//! Via style (REQ_RUL_066), via type/span (REQ_RUL_068), and microvia stack/stagger (REQ_RTE_103) checks.

use std::collections::{HashMap, VecDeque};

use ticad_geom::par::{one_task, Cancelled, TaskCtx};
use ticad_geom::{ItemRef, Prim};
use ticad_model::stack::{LayerUid, StackKind, ViaKind};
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

/// Via diameter check (`"sizes"`).
pub struct SizesCheck;

impl Check for SizesCheck {
    fn id(&self) -> &'static str {
        "sizes"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        sizes_in(ctx.board, ctx.task)
    }
}

/// Registers all via diameter, style, span, and microvia stack checks.
pub fn register(reg: &mut Registry) {
    reg.register(SizesCheck);
    reg.register(ViaStyleCheck);
    reg.register(ViaSpanCheck);
    reg.register(MicroviaStackCheck);
}

pub(crate) fn sizes_in(b: &Board, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let res = Resolver::new(b);
    par_chunks(b.vias.len(), 2000, ctx, |r| {
        let mut out = Vec::new();
        for i in r {
            let via = &b.vias[i];
            let it = ItemRef::Via(i as u32);
            let prims = [Prim::cap(via.pos, via.pos, via.size / 2)];
            let s = rules::Subject { item: it, net: via.net, prims: &prims };
            let (min, max, custom_rule, sev) = res.item_limits_rule(b, &RuleKind::ViaDiameter, s, None);
            let bad_min = min.is_some_and(|m| (via.size as f64) < m as f64 - DRC_EPSILON);
            let bad_max = max.is_some_and(|m| (via.size as f64) > m as f64 + DRC_EPSILON);
            if (bad_min || bad_max) && sev != Severity::Ignore {
                let rule = custom_rule.unwrap_or(if bad_min { "minimum via diameter" } else { "maximum via diameter" });
                out.push(
                    Violation::new(b, "via_diameter", rule, vec![it], via.pos, None, if bad_min { min } else { max }, Some(via.size))
                        .with_severity(sev),
                );
            }
        }
        out
    })
}

/// Checks each via against the same `via_style` resolver query used by the router, flagging
/// values outside the resolved `min..max` range that are not already reported by the base
/// `via_diameter` / `drill_out_of_range` checks (e.g. extended-net constraints).
pub(crate) fn via_style_in(b: &Board, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let res = Resolver::new(b);
    par_chunks(b.vias.len(), 2000, ctx, |range| {
        let mut out = Vec::new();
        for i in range {
            let via = &b.vias[i];
            let it = ItemRef::Via(i as u32);
            let probe = [Prim::cap(via.pos, via.pos, 1)];
            let subject = rules::Subject { item: it, net: via.net, prims: &probe };
            let style = res.via_style(b, subject);
            let out_of_range = |val: Nm, (min, max): (Option<Nm>, Option<Nm>)| -> Option<Nm> {
                if min.is_some_and(|m| (val as f64) < m as f64 - DRC_EPSILON) {
                    min
                } else if max.is_some_and(|m| (val as f64) > m as f64 + DRC_EPSILON) {
                    max
                } else {
                    None
                }
            };
            if let Some(req) = out_of_range(via.size, style.size_limits) {
                let base = res.item_limits(b, &RuleKind::ViaDiameter, subject, None);
                if out_of_range(via.size, base).is_none() {
                    out.push(Violation::new(b, "via_style", "via style diameter", vec![it], via.pos, None, Some(req), Some(via.size)));
                    continue;
                }
            }
            if let Some(req) = out_of_range(via.drill, style.drill_limits) {
                let base = res.item_limits(b, &RuleKind::HoleSize, subject, None);
                if out_of_range(via.drill, base).is_none() {
                    out.push(Violation::new(b, "via_style", "via style drill", vec![it], via.pos, None, Some(req), Some(via.drill)));
                }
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

fn covered_by_microvia_chain_span(b: &Board, copper: &[(LayerId, LayerUid)], lo: usize, hi: usize) -> bool {
    if hi - lo != 1 {
        return false;
    }
    let pos_uid = |uid: LayerUid| copper.iter().position(|(_, u)| *u == uid);
    b.stack.spans.iter().any(|s| {
        if !matches!(s.kind, ViaKind::StackedMicro | ViaKind::StaggeredMicro) {
            return false;
        }
        if b.stack.spans_between(s.from, s.to).iter().all(|v| v.name != s.name) {
            return false;
        }
        let (Some(a), Some(c)) = (pos_uid(s.from), pos_uid(s.to)) else {
            return false;
        };
        let (s_lo, s_hi) = (a.min(c), a.max(c));
        s_lo <= lo && hi <= s_hi
    })
}

/// Checks each via's type and layer span against `b.stack.spans` (or any two distinct copper
/// layers when `b.stack.spans` is empty, as on imported KiCad boards).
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
            if !b.stack.spans.is_empty()
                && b.stack.spans_between(copper[lo].1, copper[hi].1).is_empty()
                && !covered_by_microvia_chain_span(b, &copper, lo, hi)
            {
                out.push(Violation::new(b, "via_span", "via span not permitted", vec![it], via.pos, None, None, None));
            }
        }
        out
    })
}

fn dist(a: Point, b: Point) -> f64 {
    ((a.x - b.x) as f64).hypot((a.y - b.y) as f64)
}

fn is_stacked(a: &Via, b: &Via) -> bool {
    dist(a.pos, b.pos) <= (a.drill + b.drill) as f64 / 2.0 + DRC_EPSILON
}

struct HdiVia<'a> {
    idx: usize,
    lo: usize,
    hi: usize,
    is_micro: bool,
    is_buried: bool,
    stagger_min: Option<Nm>,
    stagger_rule: Option<&'a str>,
    stagger_sev: Severity,
}

fn microvia_stack(b: &Board) -> Vec<Violation> {
    let copper = copper_layers(b);
    let n = copper.len();
    if n < 3 || b.vias.is_empty() {
        return Vec::new();
    }
    let pos_of = |layer: LayerId| copper.iter().position(|(id, _)| *id == layer);
    let has_spans = !b.stack.spans.is_empty();

    let res = Resolver::new(b);
    let stack_height_kind = RuleKind::Other("microvia_stack_height".into());
    let stagger_kind = RuleKind::Other("microvia_stagger".into());

    let mut hdi = Vec::new();
    let mut max_cell: Nm = 1_000_000;
    for (idx, via) in b.vias.iter().enumerate() {
        let (Some(a), Some(c)) = (pos_of(via.layers.0), pos_of(via.layers.1)) else {
            continue;
        };
        if a == c {
            continue;
        }
        let (lo, hi) = (a.min(c), a.max(c));
        let (is_micro, is_buried) = if has_spans {
            let matching = b.stack.spans_between(copper[lo].1, copper[hi].1);
            let is_buried = matching.iter().any(|s| s.kind == ViaKind::Buried);
            let is_micro = matching.iter().any(|s| s.kind == ViaKind::Micro)
                || (!is_buried && covered_by_microvia_chain_span(b, &copper, lo, hi));
            (is_micro, is_buried)
        } else {
            let outer_ends = (lo == 0 || lo + 1 == n) as u8 + (hi == 0 || hi + 1 == n) as u8;
            (outer_ends == 1 && hi - lo == 1, outer_ends == 0)
        };
        if !is_micro && !is_buried {
            continue;
        }
        let probe = [Prim::cap(via.pos, via.pos, 1)];
        let subj = rules::Subject { item: ItemRef::Via(idx as u32), net: via.net, prims: &probe };
        let (stagger_min, _, stagger_rule, stagger_sev) = res.item_limits_rule(b, &stagger_kind, subj, None);
        max_cell = max_cell.max(via.size).max(stagger_min.unwrap_or(0));
        hdi.push(HdiVia { idx, lo, hi, is_micro, is_buried, stagger_min, stagger_rule, stagger_sev });
    }
    if hdi.is_empty() {
        return Vec::new();
    }

    let cell_of = |p: Point| (p.x.div_euclid(max_cell), p.y.div_euclid(max_cell));
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::with_capacity(hdi.len());
    for (hi_idx, hv) in hdi.iter().enumerate() {
        grid.entry(cell_of(b.vias[hv.idx].pos)).or_default().push(hi_idx);
    }

    let mut out = Vec::new();

    // 1. Maximum stack height across connected stacked microvia stages.
    let mut visited = vec![false; hdi.len()];
    for start in 0..hdi.len() {
        if visited[start] || !hdi[start].is_micro {
            continue;
        }
        let mut comp = Vec::new();
        let mut q = VecDeque::new();
        visited[start] = true;
        q.push_back(start);
        while let Some(u) = q.pop_front() {
            comp.push(hdi[u].idx);
            let via_u = &b.vias[hdi[u].idx];
            let (cx, cy) = cell_of(via_u.pos);
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let Some(bucket) = grid.get(&(cx + dx, cy + dy)) else { continue };
                    for &v in bucket {
                        if visited[v] || !hdi[v].is_micro {
                            continue;
                        }
                        let via_v = &b.vias[hdi[v].idx];
                        if via_v.net != via_u.net {
                            continue;
                        }
                        if (hdi[u].hi == hdi[v].lo || hdi[v].hi == hdi[u].lo) && is_stacked(via_u, via_v) {
                            visited[v] = true;
                            q.push_back(v);
                        }
                    }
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
        let Some(max_height) = max_raw.filter(|&m| m > 0).map(|m| m as usize) else {
            continue;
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
    for (hi_i, hv_i) in hdi.iter().enumerate() {
        let via_i = &b.vias[hv_i.idx];
        let (cx, cy) = cell_of(via_i.pos);
        for dx in -1..=1 {
            for dy in -1..=1 {
                let Some(bucket) = grid.get(&(cx + dx, cy + dy)) else { continue };
                for &hi_j in bucket {
                    if hi_j <= hi_i {
                        continue;
                    }
                    let hv_j = &hdi[hi_j];
                    let via_j = &b.vias[hv_j.idx];
                    if via_i.net != via_j.net {
                        continue;
                    }
                    if hv_i.hi != hv_j.lo && hv_j.hi != hv_i.lo {
                        continue;
                    }
                    if !hv_i.is_micro && !hv_j.is_micro {
                        continue;
                    }
                    let stacked = is_stacked(via_i, via_j);
                    if stacked && ((hv_i.is_micro && hv_j.is_buried) || (hv_j.is_micro && hv_i.is_buried)) {
                        out.push(Violation::new(
                            b,
                            "microvia_stack",
                            "microvia stacked on buried via",
                            vec![ItemRef::Via(hv_i.idx as u32), ItemRef::Via(hv_j.idx as u32)],
                            via_i.pos,
                            None,
                            None,
                            None,
                        ));
                        continue;
                    }
                    if !stacked {
                        let d = dist(via_i.pos, via_j.pos);
                        let min_stagger = hv_i.stagger_min.unwrap_or((via_i.size + via_j.size) / 2);
                        if d < min_stagger as f64 - DRC_EPSILON && hv_i.stagger_sev != Severity::Ignore {
                            let rule = hv_i.stagger_rule.unwrap_or("microvia minimum stagger");
                            out.push(
                                Violation::new(
                                    b,
                                    "microvia_stack",
                                    rule,
                                    vec![ItemRef::Via(hv_i.idx as u32), ItemRef::Via(hv_j.idx as u32)],
                                    via_i.pos,
                                    None,
                                    Some(min_stagger),
                                    Some(d.round() as Nm),
                                )
                                .with_severity(hv_i.stagger_sev),
                            );
                        }
                    }
                }
            }
        }
    }

    out
}
