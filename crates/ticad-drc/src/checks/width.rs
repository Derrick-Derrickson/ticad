//! Track and arc width and neck-down allowance checks (REQ_RUL_056, REQ_RUL_057).

use std::collections::{HashMap, VecDeque};

use ticad_geom::par::{one_task, Cancelled, TaskCtx};
use ticad_geom::prim::ArcC;
use ticad_geom::ItemRef;
use ticad_model::{Board, LayerId, NetId, Nm, Point, Track, TrackGeom};
use ticad_rules::{RuleKind, Resolver};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, rules, Violation, DRC_EPSILON};

/// Track and arc width check, including neck-down width and maximum neck length.
pub struct TrackWidthCheck;

impl Check for TrackWidthCheck {
    fn id(&self) -> &'static str {
        "track_width"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        track_width_in(ctx.board, ctx.task)
    }
}

/// Registers the track-width check.
pub fn register(reg: &mut Registry) {
    reg.register(TrackWidthCheck);
}

struct NeckCandidate {
    idx: usize,
    max_len: Nm,
    rule: Option<String>,
    sev: rules::Severity,
    len: f64,
}

fn track_len(t: &Track) -> f64 {
    match t.geom {
        TrackGeom::Segment { a, b } => ((b.x - a.x) as f64).hypot((b.y - a.y) as f64),
        TrackGeom::Arc { start, mid, end } => match ArcC::from_3pts(start.into(), mid.into(), end.into()) {
            Some(arc) => arc.r * arc.sweep.abs(),
            None => ((end.x - start.x) as f64).hypot((end.y - start.y) as f64),
        },
    }
}

/// Checks every track and arc against resolved width limits and neck-down allowances.
pub(crate) fn track_width_in(b: &Board, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let res = Resolver::new(b);
    let parts = par_chunks(b.tracks.len(), 4000, ctx, |r| {
        let mut out = Vec::new();
        let mut necks = Vec::new();
        for i in r {
            let t = &b.tracks[i];
            let (a, _) = t.endpoints();
            let it = ItemRef::Track(i as u32);
            let prims = ticad_geom::index::track_prims(t);
            let s = rules::Subject { item: it, net: t.net, prims: &prims };
            let (min, max, custom_rule, sev) = res.item_limits_rule(b, &RuleKind::TrackWidth, s, Some(t.layer));
            let bad_min = min.is_some_and(|m| (t.width as f64) < m as f64 - DRC_EPSILON);
            let bad_max = max.is_some_and(|m| (t.width as f64) > m as f64 + DRC_EPSILON);

            if bad_max {
                if sev != rules::Severity::Ignore {
                    let rule = custom_rule.unwrap_or("maximum track width");
                    out.push(
                        Violation::new(b, "track_width", rule, vec![it], a, Some(t.layer), max, Some(t.width))
                            .with_severity(sev),
                    );
                }
                continue;
            }

            if bad_min {
                let (nw_min, _, _, _) = res.item_limits_rule(b, &RuleKind::NeckWidth, s, Some(t.layer));
                let neck_min = nw_min.or_else(|| res.value(b, &RuleKind::NeckWidth, s, Some(t.layer)).opt);
                let neck_len = if neck_min.is_some_and(|nm| (t.width as f64) >= nm as f64 - DRC_EPSILON) {
                    let (_, nl_max, nl_rule, nl_sev) =
                        res.item_limits_rule(b, &RuleKind::NeckLength, s, Some(t.layer));
                    let max_len = nl_max.or_else(|| res.value(b, &RuleKind::NeckLength, s, Some(t.layer)).opt);
                    max_len.map(|ml| (ml, nl_rule, nl_sev))
                } else {
                    None
                };

                if let Some((max_len, nl_rule, nl_sev)) = neck_len {
                    necks.push(NeckCandidate {
                        idx: i,
                        max_len,
                        rule: nl_rule.map(str::to_owned),
                        sev: nl_sev,
                        len: track_len(t),
                    });
                } else if sev != rules::Severity::Ignore {
                    let rule = custom_rule.unwrap_or("minimum track width");
                    out.push(
                        Violation::new(b, "track_width", rule, vec![it], a, Some(t.layer), min, Some(t.width))
                            .with_severity(sev),
                    );
                }
            }
        }
        vec![(out, necks)]
    })?;

    let mut violations = Vec::new();
    let mut necks = Vec::new();
    for (v, n) in parts {
        violations.extend(v);
        necks.extend(n);
    }

    if !necks.is_empty() {
        let neck_viols = one_task(ctx, move || check_neck_components(b, &necks))?;
        violations.extend(neck_viols);
    }

    Ok(violations)
}

fn check_neck_components(b: &Board, necks: &[NeckCandidate]) -> Vec<Violation> {
    // Note: joins only exact-matching endpoints on the same (layer, net) (no connectivity
    // tolerance or T-joint mid-segment splits), and sums all segments in a connected component
    // rather than finding the longest simple path on branching necks.
    let mut by_endpoint: HashMap<(LayerId, NetId, Point), Vec<usize>> = HashMap::new();
    for (ni, c) in necks.iter().enumerate() {
        let t = &b.tracks[c.idx];
        let (a, e) = t.endpoints();
        by_endpoint.entry((t.layer, t.net, a)).or_default().push(ni);
        if e != a {
            by_endpoint.entry((t.layer, t.net, e)).or_default().push(ni);
        }
    }

    let mut visited = vec![false; necks.len()];
    let mut out = Vec::new();
    let mut queue = VecDeque::new();
    let mut comp = Vec::new();

    for start in 0..necks.len() {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        queue.push_back(start);
        comp.clear();

        while let Some(cur) = queue.pop_front() {
            comp.push(cur);
            let t = &b.tracks[necks[cur].idx];
            let (a, e) = t.endpoints();
            for pt in [a, e] {
                if let Some(neighbors) = by_endpoint.get(&(t.layer, t.net, pt)) {
                    for &nxt in neighbors {
                        if !visited[nxt] {
                            visited[nxt] = true;
                            queue.push_back(nxt);
                        }
                    }
                }
            }
        }

        let total_len: f64 = comp.iter().map(|&ni| necks[ni].len).sum();
        for &ni in &comp {
            let c = &necks[ni];
            let max_len = c.max_len;
            if c.sev == rules::Severity::Ignore {
                continue;
            }
            if total_len > max_len as f64 + DRC_EPSILON {
                let t = &b.tracks[c.idx];
                let (a, _) = t.endpoints();
                let rule = c.rule.as_deref().unwrap_or("maximum neck length");
                out.push(
                    Violation::new(
                        b,
                        "track_width",
                        rule,
                        vec![ItemRef::Track(c.idx as u32)],
                        a,
                        Some(t.layer),
                        Some(max_len),
                        Some(total_len.round() as Nm),
                    )
                    .with_severity(c.sev),
                );
            }
        }
    }
    out
}
