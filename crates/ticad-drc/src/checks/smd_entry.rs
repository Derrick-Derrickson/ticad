//! SMD pad entry (REQ_RUL_072) and fanout (REQ_RUL_073) checks.

use std::collections::{HashMap, HashSet};

use ticad_conn::CONNECTIVITY_EPS_NM;
use ticad_geom::index::{pad_prims, via_layers};
use ticad_geom::par::{one_task, Cancelled};
use ticad_geom::prim::{gap, ArcC, P};
use ticad_geom::{ItemRef, Prim};
use ticad_model::{Board, Footprint, LayerId, NetId, Nm, Pad, PadKind, PadShape, Point, Track, TrackGeom};
use ticad_rules::scope::{Ctx as RuleCtx, Expr, Subject};
use ticad_rules::Severity;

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
            "side" | "flat" => Self::Side,
            "long" | "long_side" => Self::Long,
            "short" | "short_side" => Self::Short,
            "left" => Self::Left,
            "right" => Self::Right,
            "top" => Self::Top,
            "bottom" => Self::Bottom,
            "corner" => Self::Corner,
            "center" | "centre" => Self::Center,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug)]
struct SmdEntryRule {
    name: String,
    condition: Option<Expr>,
    severity: Severity,
    allowed_sides: Vec<EntrySide>,
    min_angle_mdeg: Option<Nm>,
    max_angle_mdeg: Option<Nm>,
    allowed_angles_mdeg: Vec<Nm>,
    no_acute_angle: bool,
    min_corner_dist: Option<Nm>,
    max_corner_dist: Option<Nm>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FanoutStyle {
    In,
    Out,
    InOut,
    ViaInPad,
    DogBone,
    Diagonal,
    Orthogonal,
    Any,
}

impl FanoutStyle {
    fn parse(s: &str) -> Option<Self> {
        Some(match s.to_ascii_lowercase().as_str() {
            "in" | "inward" => Self::In,
            "out" | "outward" => Self::Out,
            "in_out" | "inout" | "alternating" => Self::InOut,
            "via_in_pad" | "in_pad" => Self::ViaInPad,
            "dog_bone" | "dogbone" => Self::DogBone,
            "diagonal" | "bga" | "quadrant" => Self::Diagonal,
            "orthogonal" | "ortho" => Self::Orthogonal,
            "any" | "auto" => Self::Any,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FanoutDir {
    In,
    Out,
    Left,
    Right,
    Up,
    Down,
    Diagonal,
    Orthogonal,
    Any,
}

impl FanoutDir {
    fn parse(s: &str) -> Option<Self> {
        Some(match s.to_ascii_lowercase().as_str() {
            "in" | "inward" => Self::In,
            "out" | "outward" => Self::Out,
            "left" | "west" => Self::Left,
            "right" | "east" => Self::Right,
            "up" | "north" => Self::Up,
            "down" | "south" => Self::Down,
            "diagonal" | "45" => Self::Diagonal,
            "orthogonal" | "ortho" => Self::Orthogonal,
            "any" => Self::Any,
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
            "in_pad" | "via_in_pad" | "center" | "centre" => Self::InPad,
            "outside" | "dog_bone" | "dogbone" => Self::Outside,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug)]
struct FanoutRule {
    name: String,
    condition: Option<Expr>,
    severity: Severity,
    style: Option<FanoutStyle>,
    direction: Option<FanoutDir>,
    via_position: Option<ViaPosition>,
    min_length: Option<Nm>,
    max_length: Option<Nm>,
}

fn parse_len(s: &str) -> Option<Nm> {
    let s = s.trim();
    let (num, mul) = if let Some(n) = s.strip_suffix("mm") {
        (n, 1_000_000.0)
    } else if let Some(n) = s.strip_suffix("mil") {
        (n, 25_400.0)
    } else if let Some(n) = s.strip_suffix("um") {
        (n, 1_000.0)
    } else if let Some(n) = s.strip_suffix("nm") {
        (n, 1.0)
    } else if let Some(n) = s.strip_suffix("in") {
        (n, 25_400_000.0)
    } else {
        (s, 1_000_000.0)
    };
    num.trim().parse::<f64>().ok().map(|v| (v * mul).round() as Nm)
}

fn parse_angle_mdeg(s: &str) -> Option<Nm> {
    let s = s.trim();
    let (num, mul) = if let Some(n) = s.strip_suffix("mdeg") {
        (n, 1.0)
    } else if let Some(n) = s.strip_suffix("deg") {
        (n, 1_000.0)
    } else {
        (s, 1_000.0)
    };
    num.trim().parse::<f64>().ok().map(|v| (v * mul).round() as Nm)
}

fn parse_rules_from_board(b: &Board) -> (Vec<SmdEntryRule>, Vec<FanoutRule>) {
    let mut entry_rules = Vec::new();
    let mut fanout_rules = Vec::new();
    if b.custom_rules.is_empty() {
        return (entry_rules, fanout_rules);
    }
    let Ok(root) = ticad_sexpr::parse(&format!("(rules {})", b.custom_rules)) else {
        return (entry_rules, fanout_rules);
    };

    for r in root.children("rule") {
        if r.child_str("enabled") == Some("no") {
            continue;
        }
        let name = r.arg(0).and_then(|a| a.as_str()).unwrap_or("").to_owned();
        let condition = match r.child_str("condition") {
            None => None,
            Some(c) => match Expr::parse(c) {
                Ok(e) => Some(e),
                Err(_) => continue,
            },
        };
        let severity = match r.child_str("severity") {
            Some("ignore") => Severity::Ignore,
            Some("warning") => Severity::Warning,
            _ => Severity::Error,
        };

        for c in r.children("constraint") {
            let Some(kind) = c.arg(0).and_then(|a| a.as_str()) else { continue };
            match kind {
                "smd_entry" | "smd_entry_side" | "smd_entry_angle" | "smd_to_corner" | "first_corner_distance" => {
                    let mut rule = SmdEntryRule {
                        name: name.clone(),
                        condition: condition.clone(),
                        severity,
                        allowed_sides: Vec::new(),
                        min_angle_mdeg: None,
                        max_angle_mdeg: None,
                        allowed_angles_mdeg: Vec::new(),
                        no_acute_angle: false,
                        min_corner_dist: None,
                        max_corner_dist: None,
                    };
                    for x in c.args().iter().skip(1) {
                        match x.head() {
                            Some("side") | Some("allowed") => {
                                for w in x.args() {
                                    if let Some(s) = w.as_str() {
                                        if let Some(side) = EntrySide::parse(s) {
                                            rule.allowed_sides.push(side);
                                        } else if kind == "smd_entry_angle"
                                            && let Some(ang) = parse_angle_mdeg(s)
                                        {
                                            rule.allowed_angles_mdeg.push(ang);
                                        }
                                    }
                                }
                            }
                            Some("value") => {
                                if let Some(v) = x.arg(0).and_then(|a| a.as_str()) {
                                    if kind == "smd_entry_angle" {
                                        if let Some(ang) = parse_angle_mdeg(v) {
                                            rule.min_angle_mdeg = Some(ang);
                                            rule.max_angle_mdeg = Some(ang);
                                        }
                                    } else if let Some(side) = EntrySide::parse(v) {
                                        rule.allowed_sides.push(side);
                                    }
                                }
                            }
                            Some("angle") => {
                                if let Some(v) = x.arg(0).and_then(|a| a.as_str())
                                    && let Some(ang) = parse_angle_mdeg(v)
                                {
                                    rule.min_angle_mdeg = Some(ang);
                                    rule.max_angle_mdeg = Some(ang);
                                }
                            }
                            Some("min_angle") => {
                                rule.min_angle_mdeg = x.arg(0).and_then(|a| a.as_str()).and_then(parse_angle_mdeg);
                            }
                            Some("max_angle") => {
                                rule.max_angle_mdeg = x.arg(0).and_then(|a| a.as_str()).and_then(parse_angle_mdeg);
                            }
                            Some("no_acute_angle") => {
                                rule.no_acute_angle = x.arg(0).and_then(|a| a.as_str()) != Some("no");
                            }
                            Some("corner_dist") | Some("min_corner_dist") | Some("first_corner") => {
                                rule.min_corner_dist = x.arg(0).and_then(|a| a.as_str()).and_then(parse_len);
                            }
                            Some("max_corner_dist") => {
                                rule.max_corner_dist = x.arg(0).and_then(|a| a.as_str()).and_then(parse_len);
                            }
                            Some("min") => {
                                let v = x.arg(0).and_then(|a| a.as_str());
                                if kind == "smd_entry_angle" {
                                    rule.min_angle_mdeg = v.and_then(parse_angle_mdeg);
                                } else {
                                    rule.min_corner_dist = v.and_then(parse_len);
                                }
                            }
                            Some("max") => {
                                let v = x.arg(0).and_then(|a| a.as_str());
                                if kind == "smd_entry_angle" {
                                    rule.max_angle_mdeg = v.and_then(parse_angle_mdeg);
                                } else {
                                    rule.max_corner_dist = v.and_then(parse_len);
                                }
                            }
                            _ => {}
                        }
                    }
                    entry_rules.push(rule);
                }
                "fanout" | "fanout_style" => {
                    let mut rule = FanoutRule {
                        name: name.clone(),
                        condition: condition.clone(),
                        severity,
                        style: None,
                        direction: None,
                        via_position: None,
                        min_length: None,
                        max_length: None,
                    };
                    for x in c.args().iter().skip(1) {
                        match x.head() {
                            Some("style") | Some("value") => {
                                rule.style = x.arg(0).and_then(|a| a.as_str()).and_then(FanoutStyle::parse);
                            }
                            Some("direction") => {
                                rule.direction = x.arg(0).and_then(|a| a.as_str()).and_then(FanoutDir::parse);
                            }
                            Some("via_position") | Some("via_placement") => {
                                rule.via_position = x.arg(0).and_then(|a| a.as_str()).and_then(ViaPosition::parse);
                            }
                            Some("min_length") | Some("min") => {
                                rule.min_length = x.arg(0).and_then(|a| a.as_str()).and_then(parse_len);
                            }
                            Some("max_length") | Some("max") => {
                                rule.max_length = x.arg(0).and_then(|a| a.as_str()).and_then(parse_len);
                            }
                            Some("length") => {
                                if let Some(v) = x.arg(0).and_then(|a| a.as_str()).and_then(parse_len) {
                                    rule.min_length = Some(v);
                                    rule.max_length = Some(v);
                                } else {
                                    for sub in x.args() {
                                        match sub.head() {
                                            Some("min") => rule.min_length = sub.arg(0).and_then(|a| a.as_str()).and_then(parse_len),
                                            Some("max") => rule.max_length = sub.arg(0).and_then(|a| a.as_str()).and_then(parse_len),
                                            _ => {}
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    fanout_rules.push(rule);
                }
                _ => {}
            }
        }
    }

    (entry_rules, fanout_rules)
}

fn match_entry_rule<'a>(
    rules: &'a [SmdEntryRule],
    b: &Board,
    subj: Subject<'_>,
    layer: LayerId,
) -> Option<&'a SmdEntryRule> {
    let ctx = RuleCtx { b, a: subj, bb: None, layer: Some(layer), cache: None, maybe: None };
    rules.iter().rev().find(|r| r.condition.as_ref().is_none_or(|e| ctx.matches(e)))
}

fn match_fanout_rule<'a>(rules: &'a [FanoutRule], b: &Board, subj: Subject<'_>) -> Option<&'a FanoutRule> {
    let ctx = RuleCtx { b, a: subj, bb: None, layer: None, cache: None, maybe: None };
    rules.iter().rev().find(|r| r.condition.as_ref().is_none_or(|e| ctx.matches(e)))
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
    let deg = (-pad.angle).rem_euclid(360.0);
    if deg == 0.0 {
        return (d.x as f64, d.y as f64);
    }
    if deg == 90.0 {
        return (d.y as f64, -d.x as f64);
    }
    if deg == 180.0 {
        return (-d.x as f64, -d.y as f64);
    }
    if deg == 270.0 {
        return (-d.y as f64, d.x as f64);
    }
    let (s, c) = deg.to_radians().sin_cos();
    let (x, y) = (d.x as f64, d.y as f64);
    (x * c + y * s, -x * s + y * c)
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

fn analyze_entry(pad: &Pad, p_in: Point, p_out: Point) -> Option<EntryGeom> {
    let (lx0, ly0) = to_local(p_in, pad);
    let (lx1, ly1) = to_local(p_out, pad);
    let (dx, dy) = (lx1 - lx0, ly1 - ly0);
    let len = dx.hypot(dy);
    if len < 1.0 {
        return None;
    }
    let (ux, uy) = (dx / len, dy / len);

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
        ly0.abs() <= TOL_NM && ly1.abs() <= TOL_NM
    } else {
        lx0.abs() <= TOL_NM && lx1.abs() <= TOL_NM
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
    let (entry_rules, _) = parse_rules_from_board(b);
    if entry_rules.is_empty() {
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
                let Some(rule) = match_entry_rule(&entry_rules, b, subj, layer) else { continue };
                if rule.severity == Severity::Ignore {
                    continue;
                }

                for &ti in tracks {
                    let tr = &b.tracks[ti];
                    let (a, e) = tr.endpoints();
                    let a_in = pad_contains(pad, layer, a);
                    let e_in = pad_contains(pad, layer, e);
                    let (p_in, p_out, out_end_idx) = match (a_in, e_in) {
                        (true, false) => (a, e, 1u8),
                        (false, true) => (e, a, 0u8),
                        _ => continue,
                    };
                    let Some(geom) = analyze_entry(pad, p_in, p_out) else { continue };
                    let exit_pos = from_local(geom.bx, geom.by, pad);
                    let items = vec![ItemRef::Track(ti as u32), pad_ref];

                    if !side_matches(&rule.allowed_sides, pad, &geom) {
                        out.push(
                            Violation::new(b, "smd_entry", &rule.name, items, exit_pos, Some(layer), None, None)
                                .with_severity(rule.severity),
                        );
                        continue;
                    }

                    let cos_n = (geom.ux * geom.nx + geom.uy * geom.ny).clamp(-1.0, 1.0);
                    let edge_angle_mdeg = ((90.0 - cos_n.acos().to_degrees()) * 1000.0).round() as Nm;
                    let bad_min_ang = rule.min_angle_mdeg.is_some_and(|m| edge_angle_mdeg < m - ANGLE_EPS_MDEG);
                    let bad_max_ang = rule.max_angle_mdeg.is_some_and(|m| edge_angle_mdeg > m + ANGLE_EPS_MDEG);
                    let bad_allowed_ang = !rule.allowed_angles_mdeg.is_empty()
                        && !rule.allowed_angles_mdeg.iter().any(|&m| (edge_angle_mdeg - m).abs() <= ANGLE_EPS_MDEG);
                    let bad_acute = rule.no_acute_angle && edge_angle_mdeg < 90_000 - ANGLE_EPS_MDEG;
                    if bad_min_ang || bad_max_ang || bad_allowed_ang || bad_acute {
                        let req = rule.min_angle_mdeg.or(rule.max_angle_mdeg).or_else(|| rule.allowed_angles_mdeg.first().copied());
                        out.push(
                            Violation::new(b, "smd_entry", &rule.name, items, exit_pos, Some(layer), req, Some(edge_angle_mdeg))
                                .with_severity(rule.severity),
                        );
                        continue;
                    }

                    if rule.min_corner_dist.is_some() || rule.max_corner_dist.is_some() {
                        let seg_dist_outside = (track_len(tr) - geom.t_exit).max(0.0);
                        if let Some(corner_dist) = dist_to_first_corner(b, &buckets, ti, out_end_idx, seg_dist_outside) {
                            let bad_min = rule.min_corner_dist.is_some_and(|m| (corner_dist as f64) < m as f64 - DRC_EPSILON);
                            let bad_max = rule.max_corner_dist.is_some_and(|m| (corner_dist as f64) > m as f64 + DRC_EPSILON);
                            if bad_min || bad_max {
                                let req = if bad_min { rule.min_corner_dist } else { rule.max_corner_dist };
                                out.push(
                                    Violation::new(
                                        b,
                                        "smd_entry",
                                        &rule.name,
                                        items,
                                        exit_pos,
                                        Some(layer),
                                        req,
                                        Some(corner_dist),
                                    )
                                    .with_severity(rule.severity),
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
) -> Option<(usize, Point, Nm, bool)> {
    // 1. Check via-in-pad first.
    if let Some(vias) = vias_by_net.get(&pad.net) {
        for &vi in vias {
            let via = &b.vias[vi];
            let vlayers = via_layers(stack, via);
            if pad.layers.iter().any(|l| vlayers.contains(l) && pad_contains(pad, l, via.pos)) {
                return Some((vi, via.pos, 0, true));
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
            let mut visited = HashSet::new();
            visited.insert(ti);

            for _step in 0..4 {
                if let Some(&vi) = vias.iter().find(|&&vi| {
                    let via = &b.vias[vi];
                    via_layers(stack, via).contains(layer) && curr_pt.dist(via.pos) <= CONNECTIVITY_EPS_NM
                }) {
                    let via_pos = b.vias[vi].pos;
                    let len = pad.pos.dist(via_pos).round() as Nm;
                    return Some((vi, via_pos, len, false));
                }
                let nexts = connected_tracks_at(buckets, layer, pad.net, curr_pt, &visited);
                if nexts.len() != 1 {
                    break;
                }
                let (nj, end_j) = nexts[0];
                visited.insert(nj);
                let (aj, ej) = b.tracks[nj].endpoints();
                curr_pt = if end_j == 0 { ej } else { aj };
            }
        }
    }
    None
}

fn fanout_dir_ok(dir: FanoutDir, pad: &Pad, fp_center: Point, via_pos: Point, is_in_pad: bool) -> bool {
    if is_in_pad {
        return false;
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

    match dir {
        FanoutDir::Any => true,
        FanoutDir::In => rlen <= TOL_NM || (vx * rx + vy * ry) < 0.0,
        FanoutDir::Out => rlen <= TOL_NM || (vx * rx + vy * ry) > 0.0,
        FanoutDir::Left => ux < -0.707,
        FanoutDir::Right => ux > 0.707,
        FanoutDir::Up => uy < -0.707,
        FanoutDir::Down => uy > 0.707,
        FanoutDir::Orthogonal => ux.abs() > 0.996 || uy.abs() > 0.996,
        FanoutDir::Diagonal => (ux.abs() - uy.abs()).abs() < 0.35,
    }
}

fn fanout_style_ok(style: FanoutStyle, pad: &Pad, fp_center: Point, via_pos: Point, is_in_pad: bool) -> bool {
    match style {
        FanoutStyle::Any => true,
        FanoutStyle::ViaInPad => is_in_pad,
        FanoutStyle::DogBone => !is_in_pad,
        FanoutStyle::InOut => !is_in_pad,
        FanoutStyle::In => fanout_dir_ok(FanoutDir::In, pad, fp_center, via_pos, is_in_pad),
        FanoutStyle::Out => fanout_dir_ok(FanoutDir::Out, pad, fp_center, via_pos, is_in_pad),
        FanoutStyle::Diagonal => fanout_dir_ok(FanoutDir::Diagonal, pad, fp_center, via_pos, is_in_pad),
        FanoutStyle::Orthogonal => fanout_dir_ok(FanoutDir::Orthogonal, pad, fp_center, via_pos, is_in_pad),
    }
}

fn smd_fanout_checks(b: &Board) -> Vec<Violation> {
    let (_, fanout_rules) = parse_rules_from_board(b);
    if fanout_rules.is_empty() {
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
            let Some(rule) = match_fanout_rule(&fanout_rules, b, subj) else { continue };
            if rule.severity == Severity::Ignore {
                continue;
            }

            let Some((vi, via_pos, fan_len, is_in_pad)) =
                find_pad_fanout(b, &stack, pad, &vias_by_net, &tracks_by_ln, &buckets)
            else {
                continue;
            };

            let items = vec![pad_ref, ItemRef::Via(vi as u32)];
            let bad_via_pos = rule.via_position.is_some_and(|vp| match vp {
                ViaPosition::InPad => !is_in_pad,
                ViaPosition::Outside => is_in_pad,
            });
            let bad_style = rule
                .style
                .is_some_and(|st| !fanout_style_ok(st, pad, fp_center, via_pos, is_in_pad));
            let bad_dir = rule
                .direction
                .is_some_and(|d| !fanout_dir_ok(d, pad, fp_center, via_pos, is_in_pad));
            if bad_via_pos || bad_style || bad_dir {
                out.push(
                    Violation::new(b, "smd_fanout", &rule.name, items, via_pos, None, None, None)
                        .with_severity(rule.severity),
                );
                continue;
            }

            let bad_min_len = rule.min_length.is_some_and(|m| (fan_len as f64) < m as f64 - DRC_EPSILON);
            let bad_max_len = rule.max_length.is_some_and(|m| (fan_len as f64) > m as f64 + DRC_EPSILON);
            if bad_min_len || bad_max_len {
                let req = if bad_min_len { rule.min_length } else { rule.max_length };
                out.push(
                    Violation::new(b, "smd_fanout", &rule.name, items, via_pos, None, req, Some(fan_len))
                        .with_severity(rule.severity),
                );
            }
        }
    }

    out
}
