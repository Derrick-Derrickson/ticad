//! SMD pad entry (REQ_RUL_072) and fanout (REQ_RUL_073) checks.
//!
//! These checks resolve standard `ticad_rules::Rule` constraints via [`ticad_rules::Resolver`]
//! using `RuleKind::Other(...)` so `(layer ...)`, `(severity ...)`, `(condition ...)`,
//! `(enabled no)`, `# ticad: disabled`, rule sets, and precedence work identically to every
//! other DRC check, and rules round-trip through `RuleSet::parse` / `write_rules`.
//!
//! Accepted constraints and grammar:
//!
//! ```text
//! (rule "smd_entry_sig"
//!   (condition "A.NetName == 'SIG'")
//!   (constraint smd_entry_side (allowed long))
//!   (constraint smd_entry_angle (min 90deg) (max 90deg))
//!   (constraint smd_to_corner (min 0.5mm)))
//!
//! (rule "u1_fanout"
//!   (condition "A.Reference == 'U1'")
//!   (constraint fanout_style (allowed out))
//!   (constraint fanout_via (allowed outside))
//!   (constraint fanout_length (min 0.5mm) (max 2.0mm)))
//! ```
//!
//! - `smd_entry_side`: `(allowed <side>...)` where `<side>` is one of `any`, `side`, `long`,
//!   `short`, `left`, `right`, `top`, `bottom`, `corner`, `center`.
//! - `smd_entry_angle`: `(min <angle>)`, `(max <angle>)`, and/or `(allowed <angle>...)` in
//!   degrees (e.g. `45deg`, `90deg`, `45`, `90`). Measured between the track tangent at the pad
//!   and the pad edge (90° is perpendicular entry).
//! - `smd_to_corner`: `(min <len>)` and/or `(max <len>)` from the pad edge to the first bend.
//! - `fanout_style`: `(allowed <style>...)` where `<style>` is one of `any`, `in`, `out`,
//!   `in_out`, `via_in_pad`, `dog_bone`, `diagonal`, `orthogonal`, `left`, `right`, `up`, `down`.
//! - `fanout_via`: `(allowed <pos>...)` where `<pos>` is `in_pad` or `outside`.
//! - `fanout_length`: `(min <len>)` and/or `(max <len>)` for the summed track length from the
//!   pad to the fanout via (`0` for via-in-pad).

use std::collections::{HashMap, HashSet};

use ticad_conn::CONNECTIVITY_EPS_NM;
use ticad_geom::index::{pad_prims, via_layers};
use ticad_geom::par::{one_task, Cancelled};
use ticad_geom::prim::{gap, ArcC, P};
use ticad_geom::{ItemRef, Prim};
use ticad_model::{Board, Footprint, LayerId, NetId, Nm, Pad, PadKind, PadShape, Point, Track, TrackGeom};
use ticad_rules::scope::Subject;
use ticad_rules::{Resolver, RuleKind, Severity};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{Violation, DRC_EPSILON};

/// Tolerance in nanometres for pad containment and alignment.
const TOL_NM: f64 = 1_000.0;
/// Angular tolerance in millidegrees (0.5 deg) for entry angle checks.
const ANGLE_EPS_MDEG: Nm = 500;
/// Cosine threshold for collinearity (~1 deg).
const COLLINEAR_MIN_COS: f64 = 0.999_847_7;

/// Checks SMD pad entry side, entry angle, and distance to first corner (REQ_RUL_072).
pub struct SmdEntryCheck;

impl Check for SmdEntryCheck {
    fn id(&self) -> &'static str {
        "smd_entry"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        one_task(ctx.task, || smd_entry_checks(ctx.board))
    }
}

/// Checks SMD pin fanout direction, via position, and length against fanout rules (REQ_RUL_073).
pub struct SmdFanoutCheck;

impl Check for SmdFanoutCheck {
    fn id(&self) -> &'static str {
        "smd_fanout"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        one_task(ctx.task, || smd_fanout_checks(ctx.board))
    }
}

/// Registers SMD pad entry and fanout checks.
pub fn register(reg: &mut Registry) {
    reg.register(SmdEntryCheck);
    reg.register(SmdFanoutCheck);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EntrySide {
    Any,
    Side,
    Long,
    Short,
    Left,
    Right,
    Top,
    Bottom,
    Corner,
    Center,
}

impl EntrySide {
    fn parse(s: &str) -> Option<Self> {
        Some(match s.to_ascii_lowercase().as_str() {
            "any" => Self::Any,
            "side" => Self::Side,
            "long" => Self::Long,
            "short" => Self::Short,
            "left" => Self::Left,
            "right" => Self::Right,
            "top" => Self::Top,
            "bottom" => Self::Bottom,
            "corner" => Self::Corner,
            "center" => Self::Center,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FanoutStyle {
    Any,
    In,
    Out,
    InOut,
    ViaInPad,
    DogBone,
    Diagonal,
    Orthogonal,
    Left,
    Right,
    Up,
    Down,
}

impl FanoutStyle {
    fn parse(s: &str) -> Option<Self> {
        Some(match s.to_ascii_lowercase().as_str() {
            "any" => Self::Any,
            "in" => Self::In,
            "out" => Self::Out,
            "in_out" => Self::InOut,
            "via_in_pad" => Self::ViaInPad,
            "dog_bone" => Self::DogBone,
            "diagonal" => Self::Diagonal,
            "orthogonal" => Self::Orthogonal,
            "left" => Self::Left,
            "right" => Self::Right,
            "up" => Self::Up,
            "down" => Self::Down,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ViaPosition {
    InPad,
    Outside,
}

impl ViaPosition {
    fn parse(s: &str) -> Option<Self> {
        Some(match s.to_ascii_lowercase().as_str() {
            "in_pad" => Self::InPad,
            "outside" => Self::Outside,
            _ => return None,
        })
    }
}

fn parse_angle_mdeg(s: &str) -> Option<Nm> {
    let s = s.trim();
    s.strip_suffix("deg").unwrap_or(s).trim().parse::<f64>().ok().map(|d| (d * 1000.0).round() as Nm)
}

fn pad_contains(pad: &Pad, layer: LayerId, p: Point) -> bool {
    if !pad.layers.contains(layer) {
        return false;
    }
    let prims = pad_prims(pad);
    let pp = P::from(p);
    prims.iter().any(|pr| gap(pr, &Prim::Cap { a: pp, b: pp, r: 0.0 }) <= TOL_NM)
}

fn to_local(p: Point, pad: &Pad) -> (f64, f64) {
    let d = p - pad.pos;
    to_local_dir(d.x as f64, d.y as f64, pad)
}

fn to_local_dir(dx: f64, dy: f64, pad: &Pad) -> (f64, f64) {
    let deg = (-pad.angle).rem_euclid(360.0);
    if deg == 0.0 {
        return (dx, dy);
    }
    if deg == 90.0 {
        return (dy, -dx);
    }
    if deg == 180.0 {
        return (-dx, -dy);
    }
    if deg == 270.0 {
        return (-dy, dx);
    }
    let (s, c) = deg.to_radians().sin_cos();
    (dx * c + dy * s, -dx * s + dy * c)
}

fn from_local(lx: f64, ly: f64, pad: &Pad) -> Point {
    let lp = Point::new(lx.round() as i64, ly.round() as i64);
    lp.rotated(pad.angle) + pad.pos
}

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
    if len < 1.0 {
        None
    } else {
        Some((dx / len, dy / len))
    }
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

type EndpointBuckets = HashMap<(LayerId, NetId, i64, i64), Vec<(usize, Point, u8)>>;
const CELL: i64 = 1000;

fn build_endpoint_buckets(b: &Board) -> EndpointBuckets {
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
    buckets
}

fn connected_tracks_at(
    buckets: &EndpointBuckets,
    layer: LayerId,
    net: NetId,
    p: Point,
    visited: &HashSet<usize>,
) -> Vec<(usize, u8)> {
    let cx = p.x.div_euclid(CELL);
    let cy = p.y.div_euclid(CELL);
    let mut res = Vec::new();
    for dx in -1..=1 {
        for dy in -1..=1 {
            if let Some(list) = buckets.get(&(layer, net, cx + dx, cy + dy)) {
                for &(j, pj, end_j) in list {
                    if !visited.contains(&j) && p.dist(pj) <= CONNECTIVITY_EPS_NM {
                        res.push((j, end_j));
                    }
                }
            }
        }
    }
    res.sort_unstable();
    res
}

fn dist_to_first_corner(
    b: &Board,
    buckets: &EndpointBuckets,
    start_track: usize,
    out_end_idx: u8,
    mut dist_from_exit: f64,
) -> Option<Nm> {
    let mut visited = HashSet::new();
    visited.insert(start_track);
    let t0 = &b.tracks[start_track];
    let (a0, e0) = t0.endpoints();
    let mut curr_pt = if out_end_idx == 1 { e0 } else { a0 };
    // Direction of travel *into* curr_pt.
    let mut dir_travel = outgoing_unit_dir(t0, 1 - out_end_idx)?;

    for _ in 0..256 {
        let nexts = connected_tracks_at(buckets, t0.layer, t0.net, curr_pt, &visited);
        if nexts.is_empty() {
            return None;
        }
        let mut collinear_next: Option<(usize, u8)> = None;
        for &(j, end_j) in &nexts {
            let Some(out_dir) = outgoing_unit_dir(&b.tracks[j], end_j) else { continue };
            let dot = dir_travel.0 * out_dir.0 + dir_travel.1 * out_dir.1;
            if dot < COLLINEAR_MIN_COS {
                return Some(dist_from_exit.round() as Nm);
            }
            collinear_next = Some((j, end_j));
        }
        let (j, end_j) = collinear_next?;
        visited.insert(j);
        let tj = &b.tracks[j];
        dist_from_exit += track_len(tj);
        let (aj, ej) = tj.endpoints();
        curr_pt = if end_j == 0 { ej } else { aj };
        dir_travel = outgoing_unit_dir(tj, end_j)?;
    }
    None
}

struct EntryGeom {
    is_corner: bool,
    crossed_x_edge: bool,
    bx: f64,
    by: f64,
    nx: f64,
    ny: f64,
    on_center_line: bool,
    t_exit: f64,
    ux: f64,
    uy: f64,
}

fn analyze_entry(pad: &Pad, p_in: Point, board_dir: (f64, f64)) -> Option<EntryGeom> {
    let (lx0, ly0) = to_local(p_in, pad);
    let (ux, uy) = to_local_dir(board_dir.0, board_dir.1, pad);

    if matches!(pad.shape, PadShape::Circle) {
        let r = (pad.size.0 as f64) / 2.0;
        let b = lx0 * ux + ly0 * uy;
        let c = lx0 * lx0 + ly0 * ly0 - r * r;
        let disc = (b * b - c).max(0.0);
        let t_exit = (-b + disc.sqrt()).max(0.0);
        let bx = lx0 + t_exit * ux;
        let by = ly0 + t_exit * uy;
        let blen = bx.hypot(by).max(1.0);
        let on_center = lx0.hypot(ly0) <= TOL_NM || (lx0 * uy - ly0 * ux).abs() <= TOL_NM;
        return Some(EntryGeom {
            is_corner: false,
            crossed_x_edge: bx.abs() >= by.abs(),
            bx,
            by,
            nx: bx / blen,
            ny: by / blen,
            on_center_line: on_center,
            t_exit,
            ux,
            uy,
        });
    }

    let hw = (pad.size.0 as f64) / 2.0;
    let hh = (pad.size.1 as f64) / 2.0;
    if hw <= 0.0 || hh <= 0.0 {
        return None;
    }
    let tx = if ux.abs() > 1e-9 {
        let bound = if ux > 0.0 { hw } else { -hw };
        (bound - lx0) / ux
    } else {
        f64::INFINITY
    };
    let ty = if uy.abs() > 1e-9 {
        let bound = if uy > 0.0 { hh } else { -hh };
        (bound - ly0) / uy
    } else {
        f64::INFINITY
    };
    let t_exit = tx.min(ty);
    if !t_exit.is_finite() || t_exit < -TOL_NM {
        return None;
    }
    let t_exit = t_exit.max(0.0);
    let bx = lx0 + t_exit * ux;
    let by = ly0 + t_exit * uy;

    let corner_tol = match &pad.shape {
        PadShape::RoundRect { .. } | PadShape::RoundRectAbs { .. } => {
            (pad.shape.corner_radius(pad.size) as f64).max(TOL_NM)
        }
        _ => TOL_NM,
    };
    let near_x = (bx.abs() - hw).abs() <= corner_tol;
    let near_y = (by.abs() - hh).abs() <= corner_tol;
    let is_corner = near_x && near_y;
    let crossed_x_edge = (bx.abs() - hw).abs() <= (by.abs() - hh).abs();
    let (nx, ny) = if crossed_x_edge {
        (if bx >= 0.0 { 1.0 } else { -1.0 }, 0.0)
    } else {
        (0.0, if by >= 0.0 { 1.0 } else { -1.0 })
    };
    let on_center_line = if is_corner {
        lx0.hypot(ly0) <= TOL_NM || (lx0 * uy - ly0 * ux).abs() <= TOL_NM
    } else if crossed_x_edge {
        ly0.abs() <= TOL_NM && by.abs() <= TOL_NM
    } else {
        lx0.abs() <= TOL_NM && bx.abs() <= TOL_NM
    };

    Some(EntryGeom {
        is_corner,
        crossed_x_edge,
        bx,
        by,
        nx,
        ny,
        on_center_line,
        t_exit,
        ux,
        uy,
    })
}

fn side_matches(allowed: &[EntrySide], pad: &Pad, g: &EntryGeom) -> bool {
    if allowed.is_empty() || allowed.contains(&EntrySide::Any) {
        return true;
    }
    allowed.iter().any(|s| match s {
        EntrySide::Any => true,
        EntrySide::Corner => g.is_corner,
        EntrySide::Side => !g.is_corner,
        EntrySide::Center => g.on_center_line,
        EntrySide::Left => !g.is_corner && g.crossed_x_edge && g.bx < 0.0,
        EntrySide::Right => !g.is_corner && g.crossed_x_edge && g.bx >= 0.0,
        EntrySide::Top => !g.is_corner && !g.crossed_x_edge && g.by < 0.0,
        EntrySide::Bottom => !g.is_corner && !g.crossed_x_edge && g.by >= 0.0,
        EntrySide::Long => {
            if g.is_corner {
                return false;
            }
            if pad.size.0 == pad.size.1 {
                return true;
            }
            if g.crossed_x_edge {
                pad.size.1 > pad.size.0
            } else {
                pad.size.0 > pad.size.1
            }
        }
        EntrySide::Short => {
            if g.is_corner {
                return false;
            }
            if pad.size.0 == pad.size.1 {
                return true;
            }
            if g.crossed_x_edge {
                pad.size.0 > pad.size.1
            } else {
                pad.size.1 > pad.size.0
            }
        }
    })
}

fn smd_entry_checks(b: &Board) -> Vec<Violation> {
    let res = Resolver::new(b);
    let side_kind = RuleKind::Other("smd_entry_side".into());
    let angle_kind = RuleKind::Other("smd_entry_angle".into());
    let corner_kind = RuleKind::Other("smd_to_corner".into());

    let has_any = res.custom.iter().any(|r| {
        r.enabled && (r.kind == side_kind || r.kind == angle_kind || r.kind == corner_kind)
    });
    if !has_any {
        return Vec::new();
    }

    let mut tracks_by_ln: HashMap<(LayerId, NetId), Vec<usize>> = HashMap::new();
    for (i, t) in b.tracks.iter().enumerate() {
        tracks_by_ln.entry((t.layer, t.net)).or_default().push(i);
    }
    let buckets = build_endpoint_buckets(b);
    let mut out = Vec::new();

    for (fp_idx, fp) in b.footprints.iter().enumerate() {
        for (pad_idx, pad) in fp.pads.iter().enumerate() {
            if pad.kind != PadKind::Smd {
                continue;
            }
            let pad_ref = ItemRef::Pad { fp: fp_idx as u32, pad: pad_idx as u32 };
            let subj = Subject { item: pad_ref, net: pad.net, prims: &[] };

            for layer in pad.layers.iter() {
                let Some(tracks) = tracks_by_ln.get(&(layer, pad.net)) else { continue };

                let side_rule = res
                    .item_choices_rule(b, &side_kind, subj, Some(layer))
                    .filter(|(_, _, sev)| *sev != Severity::Ignore)
                    .map(|(words, name, sev)| {
                        let sides: Vec<EntrySide> = words.iter().filter_map(|w| EntrySide::parse(w)).collect();
                        (sides, name, sev)
                    })
                    .filter(|(sides, _, _)| !sides.is_empty());

                let (min_ang, max_ang, ang_lim_name, ang_lim_sev) =
                    res.item_limits_rule(b, &angle_kind, subj, Some(layer));
                let ang_lim_active = (min_ang.is_some() || max_ang.is_some()) && ang_lim_sev != Severity::Ignore;

                let ang_choices = res
                    .item_choices_rule(b, &angle_kind, subj, Some(layer))
                    .filter(|(_, _, sev)| *sev != Severity::Ignore)
                    .map(|(words, name, sev)| {
                        let angs: Vec<Nm> = words.iter().filter_map(|w| parse_angle_mdeg(w)).collect();
                        (angs, name, sev)
                    })
                    .filter(|(angs, _, _)| !angs.is_empty());

                let (min_corner, max_corner, corner_name, corner_sev) =
                    res.item_limits_rule(b, &corner_kind, subj, Some(layer));
                let corner_active =
                    (min_corner.is_some() || max_corner.is_some()) && corner_sev != Severity::Ignore;

                if side_rule.is_none() && !ang_lim_active && ang_choices.is_none() && !corner_active {
                    continue;
                }

                for &ti in tracks {
                    let tr = &b.tracks[ti];
                    let (a, e) = tr.endpoints();
                    let a_in = pad_contains(pad, layer, a);
                    let e_in = pad_contains(pad, layer, e);
                    let (p_in, out_end_idx) = match (a_in, e_in) {
                        (true, false) => (a, 1u8),
                        (false, true) => (e, 0u8),
                        _ => continue,
                    };
                    let Some(board_dir) = outgoing_unit_dir(tr, 1 - out_end_idx) else { continue };
                    let Some(geom) = analyze_entry(pad, p_in, board_dir) else { continue };
                    let exit_pos = from_local(geom.bx, geom.by, pad);
                    let items = vec![ItemRef::Track(ti as u32), pad_ref];

                    if let Some((allowed_sides, rule_name, sev)) = &side_rule
                        && !side_matches(allowed_sides, pad, &geom)
                    {
                        out.push(
                            Violation::new(b, "smd_entry", *rule_name, items, exit_pos, Some(layer), None, None)
                                .with_severity(*sev),
                        );
                        continue;
                    }

                    if ang_lim_active || ang_choices.is_some() {
                        let cos_n = (geom.ux * geom.nx + geom.uy * geom.ny).clamp(-1.0, 1.0);
                        let edge_angle_mdeg = ((90.0 - cos_n.acos().to_degrees()) * 1000.0).round() as Nm;

                        if ang_lim_active {
                            let bad_min = min_ang.is_some_and(|m| edge_angle_mdeg < m - ANGLE_EPS_MDEG);
                            let bad_max = max_ang.is_some_and(|m| edge_angle_mdeg > m + ANGLE_EPS_MDEG);
                            if bad_min || bad_max {
                                let req = if bad_min { min_ang } else { max_ang };
                                let rule_name = ang_lim_name.unwrap_or("smd_entry_angle");
                                out.push(
                                    Violation::new(
                                        b,
                                        "smd_entry",
                                        rule_name,
                                        items,
                                        exit_pos,
                                        Some(layer),
                                        req,
                                        Some(edge_angle_mdeg),
                                    )
                                    .with_severity(ang_lim_sev),
                                );
                                continue;
                            }
                        }

                        if let Some((allowed_angs, rule_name, sev)) = &ang_choices
                            && !allowed_angs.iter().any(|&m| (edge_angle_mdeg - m).abs() <= ANGLE_EPS_MDEG)
                        {
                            let req = allowed_angs.first().copied();
                            out.push(
                                Violation::new(
                                    b,
                                    "smd_entry",
                                    *rule_name,
                                    items,
                                    exit_pos,
                                    Some(layer),
                                    req,
                                    Some(edge_angle_mdeg),
                                )
                                .with_severity(*sev),
                            );
                            continue;
                        }
                    }

                    if corner_active {
                        let seg_dist_outside = (track_len(tr) - geom.t_exit).max(0.0);
                        if let Some(corner_dist) =
                            dist_to_first_corner(b, &buckets, ti, out_end_idx, seg_dist_outside)
                        {
                            let bad_min =
                                min_corner.is_some_and(|m| (corner_dist as f64) < m as f64 - DRC_EPSILON);
                            let bad_max =
                                max_corner.is_some_and(|m| (corner_dist as f64) > m as f64 + DRC_EPSILON);
                            if bad_min || bad_max {
                                let req = if bad_min { min_corner } else { max_corner };
                                let rule_name = corner_name.unwrap_or("smd_to_corner");
                                out.push(
                                    Violation::new(
                                        b,
                                        "smd_entry",
                                        rule_name,
                                        items,
                                        exit_pos,
                                        Some(layer),
                                        req,
                                        Some(corner_dist),
                                    )
                                    .with_severity(corner_sev),
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    out
}

fn footprint_center(fp: &Footprint) -> Point {
    if fp.pads.is_empty() {
        return fp.pos;
    }
    let n = fp.pads.len() as i128;
    let sx: i128 = fp.pads.iter().map(|p| p.pos.x as i128).sum();
    let sy: i128 = fp.pads.iter().map(|p| p.pos.y as i128).sum();
    Point::new((sx / n) as i64, (sy / n) as i64)
}

fn find_pad_fanout(
    b: &Board,
    stack: &[LayerId],
    pad: &Pad,
    vias_by_net: &HashMap<NetId, Vec<usize>>,
    tracks_by_ln: &HashMap<(LayerId, NetId), Vec<usize>>,
    buckets: &EndpointBuckets,
) -> Option<(usize, Point, Nm, bool, Option<LayerId>)> {
    // 1. Check via-in-pad first.
    if let Some(vias) = vias_by_net.get(&pad.net) {
        for &vi in vias {
            let via = &b.vias[vi];
            let vlayers = via_layers(stack, via);
            if pad.layers.iter().any(|l| vlayers.contains(l) && pad_contains(pad, l, via.pos)) {
                return Some((vi, via.pos, 0, true, None));
            }
        }
    }

    // 2. Check dog-bone trace(s) from this pad to a via.
    let vias = vias_by_net.get(&pad.net)?;
    for layer in pad.layers.iter() {
        let Some(tracks) = tracks_by_ln.get(&(layer, pad.net)) else { continue };
        for &ti in tracks {
            let tr = &b.tracks[ti];
            let (a, e) = tr.endpoints();
            let a_in = pad_contains(pad, layer, a);
            let e_in = pad_contains(pad, layer, e);
            let mut curr_pt = match (a_in, e_in) {
                (true, false) => e,
                (false, true) => a,
                _ => continue,
            };
            let mut total_len = track_len(tr);
            let mut visited = HashSet::new();
            visited.insert(ti);

            for _step in 0..4 {
                if let Some(&vi) = vias.iter().find(|&&vi| {
                    let via = &b.vias[vi];
                    via_layers(stack, via).contains(layer) && curr_pt.dist(via.pos) <= CONNECTIVITY_EPS_NM
                }) {
                    let via_pos = b.vias[vi].pos;
                    return Some((vi, via_pos, total_len.round() as Nm, false, Some(layer)));
                }
                let nexts = connected_tracks_at(buckets, layer, pad.net, curr_pt, &visited);
                if nexts.len() != 1 {
                    break;
                }
                let (nj, end_j) = nexts[0];
                visited.insert(nj);
                let tj = &b.tracks[nj];
                total_len += track_len(tj);
                let (aj, ej) = tj.endpoints();
                curr_pt = if end_j == 0 { ej } else { aj };
            }
        }
    }
    None
}

fn fanout_style_ok(style: FanoutStyle, pad: &Pad, fp_center: Point, via_pos: Point, is_in_pad: bool) -> bool {
    if style == FanoutStyle::Any {
        return true;
    }
    if style == FanoutStyle::ViaInPad {
        return is_in_pad;
    }
    if is_in_pad {
        return false;
    }
    if matches!(style, FanoutStyle::DogBone | FanoutStyle::InOut) {
        return true;
    }
    let vx = (via_pos.x - pad.pos.x) as f64;
    let vy = (via_pos.y - pad.pos.y) as f64;
    let vlen = vx.hypot(vy);
    if vlen < 1.0 {
        return false;
    }
    let (ux, uy) = (vx / vlen, vy / vlen);
    let rx = (pad.pos.x - fp_center.x) as f64;
    let ry = (pad.pos.y - fp_center.y) as f64;
    let rlen = rx.hypot(ry);

    match style {
        FanoutStyle::In => rlen <= TOL_NM || (vx * rx + vy * ry) < 0.0,
        FanoutStyle::Out => rlen <= TOL_NM || (vx * rx + vy * ry) > 0.0,
        FanoutStyle::Left => ux < -0.707,
        FanoutStyle::Right => ux > 0.707,
        FanoutStyle::Up => uy < -0.707,
        FanoutStyle::Down => uy > 0.707,
        FanoutStyle::Orthogonal => ux.abs() > 0.996 || uy.abs() > 0.996,
        FanoutStyle::Diagonal => (ux.abs() - uy.abs()).abs() < 0.35,
        FanoutStyle::Any | FanoutStyle::ViaInPad | FanoutStyle::DogBone | FanoutStyle::InOut => true,
    }
}

fn smd_fanout_checks(b: &Board) -> Vec<Violation> {
    let res = Resolver::new(b);
    let style_kind = RuleKind::Other("fanout_style".into());
    let via_kind = RuleKind::Other("fanout_via".into());
    let len_kind = RuleKind::Other("fanout_length".into());

    let has_any = res.custom.iter().any(|r| {
        r.enabled && (r.kind == style_kind || r.kind == via_kind || r.kind == len_kind)
    });
    if !has_any {
        return Vec::new();
    }

    let mut vias_by_net: HashMap<NetId, Vec<usize>> = HashMap::new();
    for (i, v) in b.vias.iter().enumerate() {
        vias_by_net.entry(v.net).or_default().push(i);
    }
    let mut tracks_by_ln: HashMap<(LayerId, NetId), Vec<usize>> = HashMap::new();
    for (i, t) in b.tracks.iter().enumerate() {
        tracks_by_ln.entry((t.layer, t.net)).or_default().push(i);
    }
    let buckets = build_endpoint_buckets(b);
    let stack = b.copper_stack();
    let mut out = Vec::new();

    for (fp_idx, fp) in b.footprints.iter().enumerate() {
        let fp_center = footprint_center(fp);
        for (pad_idx, pad) in fp.pads.iter().enumerate() {
            if pad.kind != PadKind::Smd {
                continue;
            }
            let pad_ref = ItemRef::Pad { fp: fp_idx as u32, pad: pad_idx as u32 };
            let subj = Subject { item: pad_ref, net: pad.net, prims: &[] };

            let Some((vi, via_pos, fan_len, is_in_pad, fan_layer)) =
                find_pad_fanout(b, &stack, pad, &vias_by_net, &tracks_by_ln, &buckets)
            else {
                continue;
            };
            let rule_layer = fan_layer.or_else(|| pad.layers.iter().next());
            let items = vec![pad_ref, ItemRef::Via(vi as u32)];

            if let Some((words, rule_name, sev)) = res.item_choices_rule(b, &via_kind, subj, rule_layer)
                && sev != Severity::Ignore
            {
                let positions: Vec<ViaPosition> = words.iter().filter_map(|w| ViaPosition::parse(w)).collect();
                if !positions.is_empty()
                    && !positions.iter().any(|vp| match vp {
                        ViaPosition::InPad => is_in_pad,
                        ViaPosition::Outside => !is_in_pad,
                    })
                {
                    out.push(
                        Violation::new(b, "smd_fanout", rule_name, items, via_pos, fan_layer, None, None)
                            .with_severity(sev),
                    );
                    continue;
                }
            }

            if let Some((words, rule_name, sev)) = res.item_choices_rule(b, &style_kind, subj, rule_layer)
                && sev != Severity::Ignore
            {
                let styles: Vec<FanoutStyle> = words.iter().filter_map(|w| FanoutStyle::parse(w)).collect();
                if !styles.is_empty()
                    && !styles.iter().any(|&st| fanout_style_ok(st, pad, fp_center, via_pos, is_in_pad))
                {
                    out.push(
                        Violation::new(b, "smd_fanout", rule_name, items, via_pos, fan_layer, None, None)
                            .with_severity(sev),
                    );
                    continue;
                }
            }

            let (min_len, max_len, len_name, len_sev) =
                res.item_limits_rule(b, &len_kind, subj, rule_layer);
            if len_sev != Severity::Ignore && (min_len.is_some() || max_len.is_some()) {
                let bad_min = min_len.is_some_and(|m| (fan_len as f64) < m as f64 - DRC_EPSILON);
                let bad_max = max_len.is_some_and(|m| (fan_len as f64) > m as f64 + DRC_EPSILON);
                if bad_min || bad_max {
                    let req = if bad_min { min_len } else { max_len };
                    let rule_name = len_name.unwrap_or("fanout_length");
                    out.push(
                        Violation::new(
                            b,
                            "smd_fanout",
                            rule_name,
                            items,
                            via_pos,
                            fan_layer,
                            req,
                            Some(fan_len),
                        )
                        .with_severity(len_sev),
                    );
                }
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticad_model::read::board_from_tree;
    use ticad_rules::model::RuleSet;
    use ticad_sexpr::parse;

    fn board_with_rules(rules: &str) -> Board {
        let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "SIG")
  (footprint "Test:R" (layer "F.Cu") (at 0 0) (property "Reference" "R1")
    (pad "1" smd rect (at 0 0) (size 2 1) (layers "F.Cu") (net 1 "SIG")))
  (segment (start 0 0) (end 3 0) (width 0.2) (layer "F.Cu") (net 1))
)"#;
        let mut b = board_from_tree(&parse(src).unwrap(), None).unwrap();
        b.custom_rules = rules.to_owned();
        b
    }

    #[test]
    fn rules_survive_ruleset_roundtrip_and_respect_layer_and_disabled_meta() {
        let raw = r#"(version 1)
(rule "entry_fcu"
  (layer F.Cu)
  (constraint smd_entry_side (allowed long))
  (constraint smd_entry_angle (min 90deg) (max 90deg))
  (constraint smd_to_corner (min 0.5mm)))
(rule "entry_bcu_only"
  (layer B.Cu)
  (constraint smd_entry_side (allowed short)))
(rule "entry_disabled"
  # ticad: disabled
  (constraint smd_entry_side (allowed corner)))
"#;
        let parsed = RuleSet::parse(raw);
        let rewritten = ticad_rules::file::write_rules(&parsed);

        // Board has track on F.Cu entering short side -> should trigger entry_fcu only;
        // entry_bcu_only (wrong layer) and entry_disabled (# ticad: disabled) must not apply.
        let b = board_with_rules(&rewritten);
        let v = smd_entry_checks(&b);
        assert_eq!(v.len(), 1, "expected 1 violation after RuleSet roundtrip, got: {v:#?}");
        assert_eq!(v[0].rule, "entry_fcu");
        assert_eq!(v[0].layer, Some(LayerId::F_CU));
    }
}
