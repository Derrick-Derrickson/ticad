//! Track angle (REQ_RUL_060), segment length (REQ_RUL_061), and off-centre via entry (REQ_RUL_062) checks.

use std::collections::{HashMap, HashSet};

use ticad_conn::CONNECTIVITY_EPS_NM;
use ticad_geom::index::via_layers;
use ticad_geom::par::{one_task, Cancelled, TaskCtx};
use ticad_geom::prim::ArcC;
use ticad_geom::ItemRef;
use ticad_model::{Board, LayerId, NetId, Nm, Point, Track, TrackGeom};
use ticad_rules::{Resolver, RuleKind, Severity};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, rules, Violation, DRC_EPSILON};

/// Angular tolerance in millidegrees (0.001 deg) to avoid floating-point boundary false positives.
const ANGLE_EPS_MDEG: f64 = 1.0;

/// Checks the angle between connected track segments against `track_angle` min/max rules.
pub struct TrackAngleCheck;

impl Check for TrackAngleCheck {
    fn id(&self) -> &'static str {
        "track_angle"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        one_task(ctx.task, || track_angle(ctx.board))
    }
}

/// Checks each track segment's length against `track_segment_length` min/max rules.
pub struct TrackSegmentLengthCheck;

impl Check for TrackSegmentLengthCheck {
    fn id(&self) -> &'static str {
        "track_segment_length"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        track_segment_length_in(ctx.board, ctx.task)
    }
}

/// Checks for track endpoints that lie inside a via pad on the same net and layer, off its centre.
pub struct TrackNotCenteredOnViaCheck;

impl Check for TrackNotCenteredOnViaCheck {
    fn id(&self) -> &'static str {
        "track_not_centered_on_via"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        track_not_centered_on_via_in(ctx.board, ctx.task)
    }
}

/// Registers the track geometry checks.
pub fn register(reg: &mut Registry) {
    reg.register(TrackAngleCheck);
    reg.register(TrackSegmentLengthCheck);
    reg.register(TrackNotCenteredOnViaCheck);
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

/// Unit tangent vector pointing away from the chosen endpoint (`end_idx`: 0 = start, 1 = end).
fn outgoing_unit_dir(t: &Track, end_idx: u8) -> Option<(f64, f64)> {
    let (dx, dy) = match t.geom {
        TrackGeom::Segment { a, b } => {
            if end_idx == 0 {
                ((b.x - a.x) as f64, (b.y - a.y) as f64)
            } else {
                ((a.x - b.x) as f64, (a.y - b.y) as f64)
            }
        }
        TrackGeom::Arc { start, mid, end } => {
            if let Some(arc) = ArcC::from_3pts(start.into(), mid.into(), end.into()) {
                let p = if end_idx == 0 { start } else { end };
                let rx = p.x as f64 - arc.c.x;
                let ry = p.y as f64 - arc.c.y;
                // Sweep > 0 is CCW; sweep < 0 is CW. Tangent points into the arc.
                let ccw = arc.sweep >= 0.0;
                match (end_idx == 0, ccw) {
                    (true, true) | (false, false) => (-ry, rx),
                    (true, false) | (false, true) => (ry, -rx),
                }
            } else if end_idx == 0 {
                ((end.x - start.x) as f64, (end.y - start.y) as f64)
            } else {
                ((start.x - end.x) as f64, (start.y - end.y) as f64)
            }
        }
    };
    let len = dx.hypot(dy);
    if len <= 0.0 {
        None
    } else {
        Some((dx / len, dy / len))
    }
}

fn stricter_limits<'a>(
    a: (Option<Nm>, Option<Nm>, Option<&'a str>, Severity),
    b: (Option<Nm>, Option<Nm>, Option<&'a str>, Severity),
) -> (Option<Nm>, Option<Nm>, Option<&'a str>, Severity) {
    let min = match (a.0, b.0) {
        (Some(x), Some(y)) => Some(x.max(y)),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    };
    let max = match (a.1, b.1) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    };
    let rule = a.2.or(b.2);
    let sev = if a.3 == Severity::Error || b.3 == Severity::Error {
        Severity::Error
    } else if a.3 == Severity::Warning || b.3 == Severity::Warning {
        Severity::Warning
    } else {
        Severity::Ignore
    };
    (min, max, rule, sev)
}

fn track_angle(b: &Board) -> Vec<Violation> {
    if b.tracks.len() < 2 {
        return Vec::new();
    }
    let angle_kind = RuleKind::Other("track_angle".into());
    let res = Resolver::new(b);
    if !res.custom.iter().any(|r| r.enabled && r.kind == angle_kind) {
        return Vec::new();
    }

    type EndpointBuckets = HashMap<(LayerId, NetId, i64, i64), Vec<(usize, Point, u8)>>;
    const CELL: i64 = 1000;
    let mut buckets: EndpointBuckets = HashMap::new();
    for (i, t) in b.tracks.iter().enumerate() {
        let (a, e) = t.endpoints();
        for (end_idx, p) in [(0u8, a), (1u8, e)] {
            buckets
                .entry((t.layer, t.net, p.x.div_euclid(CELL), p.y.div_euclid(CELL)))
                .or_default()
                .push((i, p, end_idx));
        }
    }

    let mut out = Vec::new();
    let mut seen_pairs: HashSet<(usize, usize)> = HashSet::new();

    for (i, ti) in b.tracks.iter().enumerate() {
        let (a, e) = ti.endpoints();
        for (end_i, pi) in [(0u8, a), (1u8, e)] {
            let Some(ui) = outgoing_unit_dir(ti, end_i) else { continue };
            let cx = pi.x.div_euclid(CELL);
            let cy = pi.y.div_euclid(CELL);
            let mut neighbors: Vec<(usize, Point, u8)> = Vec::new();
            for dx in -1..=1 {
                for dy in -1..=1 {
                    if let Some(list) = buckets.get(&(ti.layer, ti.net, cx + dx, cy + dy)) {
                        for &(j, pj, end_j) in list {
                            if j > i && pi.dist(pj) <= CONNECTIVITY_EPS_NM {
                                neighbors.push((j, pj, end_j));
                            }
                        }
                    }
                }
            }
            neighbors.sort_unstable_by_key(|&(j, _, end_j)| (j, end_j));

            for (j, _, end_j) in neighbors {
                if !seen_pairs.insert((i, j)) {
                    continue;
                }
                let tj = &b.tracks[j];
                let Some(uj) = outgoing_unit_dir(tj, end_j) else { continue };

                let it_i = ItemRef::Track(i as u32);
                let it_j = ItemRef::Track(j as u32);
                let prims_i = ticad_geom::index::track_prims(ti);
                let prims_j = ticad_geom::index::track_prims(tj);
                let s_i = rules::Subject { item: it_i, net: ti.net, prims: &prims_i };
                let s_j = rules::Subject { item: it_j, net: tj.net, prims: &prims_j };

                let lim_i = res.item_limits_rule(b, &angle_kind, s_i, Some(ti.layer));
                let lim_j = res.item_limits_rule(b, &angle_kind, s_j, Some(tj.layer));
                let (min, max, custom_rule, sev) = stricter_limits(lim_i, lim_j);
                if (min.is_none() && max.is_none()) || sev == Severity::Ignore {
                    continue;
                }

                let dot = (ui.0 * uj.0 + ui.1 * uj.1).clamp(-1.0, 1.0);
                let angle_mdeg = dot.acos().to_degrees() * 1000.0;
                let bad_min = min.is_some_and(|m| angle_mdeg < m as f64 - ANGLE_EPS_MDEG);
                let bad_max = max.is_some_and(|m| angle_mdeg > m as f64 + ANGLE_EPS_MDEG);

                if bad_min || bad_max {
                    let rule = custom_rule.unwrap_or(if bad_min { "minimum track angle" } else { "maximum track angle" });
                    out.push(
                        Violation::new(
                            b,
                            "track_angle",
                            rule,
                            vec![it_i, it_j],
                            pi,
                            Some(ti.layer),
                            if bad_min { min } else { max },
                            Some(angle_mdeg.round() as Nm),
                        )
                        .with_severity(sev),
                    );
                }
            }
        }
    }

    out
}

pub(crate) fn track_segment_length_in(b: &Board, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let len_kind = RuleKind::Other("track_segment_length".into());
    let res = Resolver::new(b);
    if !res.custom.iter().any(|r| r.enabled && r.kind == len_kind) {
        return Ok(Vec::new());
    }

    let mut centered_vias: HashSet<(LayerId, NetId, Point)> = HashSet::with_capacity(b.tracks.len() * 2);
    for t in &b.tracks {
        let (a, e) = t.endpoints();
        centered_vias.insert((t.layer, t.net, a));
        centered_vias.insert((t.layer, t.net, e));
    }

    par_chunks(b.tracks.len(), 4000, ctx, |r| {
        let mut out = Vec::new();
        for i in r {
            let t = &b.tracks[i];
            let (a, _) = t.endpoints();
            let it = ItemRef::Track(i as u32);
            let prims = ticad_geom::index::track_prims(t);
            let s = rules::Subject { item: it, net: t.net, prims: &prims };
            let (min, max, custom_rule, sev) = res.item_limits_rule(b, &len_kind, s, Some(t.layer));
            if (min.is_none() && max.is_none()) || sev == Severity::Ignore {
                continue;
            }
            let len = track_len(t);
            let bad_min = min.is_some_and(|m| len < m as f64 - DRC_EPSILON);
            let bad_max = max.is_some_and(|m| len > m as f64 + DRC_EPSILON);
            if bad_min || bad_max {
                let rule = custom_rule.unwrap_or(if bad_min {
                    "minimum track segment length"
                } else {
                    "maximum track segment length"
                });
                out.push(
                    Violation::new(
                        b,
                        "track_segment_length",
                        rule,
                        vec![it],
                        a,
                        Some(t.layer),
                        if bad_min { min } else { max },
                        Some(len.round() as Nm),
                    )
                    .with_severity(sev),
                );
            }
        }
        out
    })
}

pub(crate) fn track_not_centered_on_via_in(b: &Board, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    // KiCad 10 defaults `track_not_centered_on_via` to "ignore" unless .kicad_pro raises it.
    let sev = match b.rules.rule_severities.get("track_not_centered_on_via").map(String::as_str) {
        Some("warning") => Severity::Warning,
        Some("error") => Severity::Error,
        _ => return Ok(Vec::new()),
    };
    if b.vias.is_empty() || b.tracks.is_empty() {
        return Ok(Vec::new());
    }
    let stack = b.copper_stack();
    let max_r = b
        .vias
        .iter()
        .map(|v| {
            let mut r = v.size / 2;
            if v.padstack.is_per_layer() {
                for l in via_layers(&stack, v).iter() {
                    r = r.max(v.size_on(l) / 2);
                }
            }
            r
        })
        .max()
        .unwrap_or(0)
        .max(1);

    let cell = (max_r * 2).max(1);
    let mut via_grid: HashMap<(NetId, i64, i64), Vec<usize>> = HashMap::new();
    for (vi, v) in b.vias.iter().enumerate() {
        via_grid
            .entry((v.net, v.pos.x.div_euclid(cell), v.pos.y.div_euclid(cell)))
            .or_default()
            .push(vi);
    }

    let mut centered_vias: HashSet<(LayerId, NetId, Point)> = HashSet::with_capacity(b.tracks.len() * 2);
    for t in &b.tracks {
        let (a, e) = t.endpoints();
        centered_vias.insert((t.layer, t.net, a));
        centered_vias.insert((t.layer, t.net, e));
    }

    par_chunks(b.tracks.len(), 4000, ctx, |r| {
        let mut out = Vec::new();
        for ti in r {
            let t = &b.tracks[ti];
            let (a, e) = t.endpoints();
            let pts = if a == e { vec![a] } else { vec![a, e] };
            let mut seen_vias: HashSet<usize> = HashSet::new();
            for p in pts {
                let cx0 = (p.x - max_r).div_euclid(cell);
                let cx1 = (p.x + max_r).div_euclid(cell);
                let cy0 = (p.y - max_r).div_euclid(cell);
                let cy1 = (p.y + max_r).div_euclid(cell);
                let mut candidates = Vec::new();
                for cx in cx0..=cx1 {
                    for cy in cy0..=cy1 {
                        if let Some(vs) = via_grid.get(&(t.net, cx, cy)) {
                            candidates.extend_from_slice(vs);
                        }
                    }
                }
                candidates.sort_unstable();
                candidates.dedup();
                for vi in candidates {
                    if seen_vias.contains(&vi) {
                        continue;
                    }
                    let v = &b.vias[vi];
                    if centered_vias.contains(&(t.layer, t.net, v.pos)) {
                        continue;
                    }
                    if !via_layers(&stack, v).contains(t.layer) {
                        continue;
                    }
                    let pad_r = v.size_on(t.layer) as f64 * 0.5;
                    if pad_r <= 0.0 {
                        continue;
                    }
                    let d = p.dist(v.pos);
                    if p != v.pos && d <= pad_r {
                        seen_vias.insert(vi);
                        out.push(
                            Violation::new(
                                b,
                                "track_not_centered_on_via",
                                "track not centered on via",
                                vec![ItemRef::Track(ti as u32), ItemRef::Via(vi as u32)],
                                p,
                                Some(t.layer),
                                Some(0),
                                Some(d.round() as Nm),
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
