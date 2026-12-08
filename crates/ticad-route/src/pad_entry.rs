//! Pad entry optimisation (T2.482, REQ_RTE_029, ARCH_ROUTE_002).
//!
//! Reshapes the first and last segments of a route where it starts or ends on a pad so that
//! the entry follows user-defined pad entry rules (centre-line entry, side/corner entry, and
//! no acute entry angle) without introducing DRC violations (`line::verify`).

use std::cmp::Ordering;
use std::collections::HashSet;
use ticad_core::{Op, Snapshot};
use ticad_drc::ViolationKey;
use ticad_geom::prim::{gap, P};
use ticad_geom::Prim;
use ticad_model::{LayerId, Nm, Pad, PadShape, Point, Rect, TrackGeom};

use crate::line::{self, Line};
use crate::session::Route;

/// Tolerance in nanometres for geometric alignment checks.
const TOL_NM: f64 = 1_000.0;
/// Minimum cosine of the angle between a side-entry track and the side's outward normal (~5 deg).
const SIDE_NORMAL_MIN_COS: f64 = 0.996;

/// User-defined rules governing how a route enters or leaves a pad (REQ_RTE_029).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PadEntryRules {
    /// Require entry along a pad centre line (principal axis through the pad centre).
    pub centre_line: bool,
    /// Allow entry through a flat side of the pad.
    pub allow_side: bool,
    /// Allow entry through a corner of the pad.
    pub allow_corner: bool,
    /// Forbid acute angles between the entering track and the pad edge.
    pub no_acute_angle: bool,
}

impl Default for PadEntryRules {
    fn default() -> Self {
        Self {
            centre_line: true,
            allow_side: true,
            allow_corner: false,
            no_acute_angle: true,
        }
    }
}

/// Outcome status of a pad entry optimisation attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FixStatus {
    /// The existing entry already satisfies the rules.
    AlreadyCompliant,
    /// The entry was reshaped to satisfy the rules.
    Reshaped,
    /// No legal reshaping exists; the entry was left unchanged.
    LeftUnchanged,
}

/// Result of [`fix`] or [`fix_ops`].
#[derive(Clone, Debug, PartialEq)]
pub struct FixOutcome {
    pub status: FixStatus,
    /// Resulting line (equal to the input line unless `status == FixStatus::Reshaped`).
    pub line: Line,
    /// Human-readable explanation of the action taken or why the entry was left unchanged.
    pub reply: String,
}

/// Convert board point `p` into pad-local coordinates `(lx, ly)` in nanometres.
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

/// Convert pad-local `(lx, ly)` back into an integer board `Point`.
fn from_local(lx: f64, ly: f64, pad: &Pad) -> Point {
    let lp = Point::new(lx.round() as i64, ly.round() as i64);
    lp.rotated(pad.angle) + pad.pos
}

/// Returns `true` if `p` lies inside or on the boundary of `pad` on `layer`.
pub fn pad_contains(pad: &Pad, layer: LayerId, p: Point) -> bool {
    if !pad.layers.contains(layer) {
        return false;
    }
    let prims = ticad_geom::index::pad_prims(pad);
    let pp = P::from(p);
    prims.iter().any(|pr| gap(pr, &Prim::Cap { a: pp, b: pp, r: 0.0 }) <= TOL_NM)
}

/// Check whether the start segment `(pts[0], pts[1])` satisfies `rules` on `pad`.
fn start_is_compliant(pts: &[Point], pad: &Pad, rules: &PadEntryRules) -> bool {
    if pts.len() < 2 {
        return false;
    }
    if !rules.allow_side && !rules.allow_corner {
        return false;
    }
    let (lx0, ly0) = to_local(pts[0], pad);
    let (lx1, ly1) = to_local(pts[1], pad);
    let (dx, dy) = (lx1 - lx0, ly1 - ly0);
    let len = dx.hypot(dy);
    if len < 1.0 {
        return false;
    }
    let (ux, uy) = (dx / len, dy / len);

    if matches!(pad.shape, PadShape::Circle) {
        // For a circle, radial through pad.pos is both centre-line and perpendicular (no acute angle).
        if rules.centre_line || rules.no_acute_angle {
            let perp = (lx0 * uy - ly0 * ux).abs();
            return lx0.hypot(ly0) <= TOL_NM || perp <= TOL_NM;
        }
        return true;
    }

    let hw = (pad.size.0 as f64) / 2.0;
    let hh = (pad.size.1 as f64) / 2.0;
    if hw <= 0.0 || hh <= 0.0 {
        return false;
    }

    // Find where the ray from (lx0, ly0) in direction (ux, uy) exits [-hw, hw] x [-hh, hh].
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
        return false;
    }
    let bx = lx0 + t_exit * ux;
    let by = ly0 + t_exit * uy;

    let corner_tol = match &pad.shape {
        PadShape::RoundRect { .. } | PadShape::RoundRectAbs { .. } => {
            (pad.shape.corner_radius(pad.size) as f64).max(TOL_NM)
        }
        _ => TOL_NM,
    };
    let near_x_edge = (bx.abs() - hw).abs() <= corner_tol;
    let near_y_edge = (by.abs() - hh).abs() <= corner_tol;
    let is_corner = near_x_edge && near_y_edge;

    if is_corner && !rules.allow_corner {
        return false;
    }
    if !is_corner && !rules.allow_side {
        return false;
    }

    if is_corner {
        if rules.centre_line && lx0.hypot(ly0) > TOL_NM {
            // Line from (lx0, ly0) along (ux, uy) must pass through pad centre (0, 0).
            if (lx0 * uy - ly0 * ux).abs() > TOL_NM {
                return false;
            }
        }
        if rules.no_acute_angle {
            let sx = if bx >= 0.0 { 1.0 } else { -1.0 };
            let sy = if by >= 0.0 { 1.0 } else { -1.0 };
            if ux * sx < -1e-6 || uy * sy < -1e-6 {
                return false;
            }
        }
        return true;
    }

    // Side exit: determine outward normal of the crossed edge.
    let (nx, ny) = if (bx.abs() - hw).abs() <= (by.abs() - hh).abs() {
        (if bx >= 0.0 { 1.0 } else { -1.0 }, 0.0)
    } else {
        (0.0, if by >= 0.0 { 1.0 } else { -1.0 })
    };

    if rules.centre_line {
        // Must lie on the corresponding principal axis through (0, 0).
        let on_axis = if nx != 0.0 {
            ly0.abs() <= TOL_NM && ly1.abs() <= TOL_NM && ux * nx > SIDE_NORMAL_MIN_COS
        } else {
            lx0.abs() <= TOL_NM && lx1.abs() <= TOL_NM && uy * ny > SIDE_NORMAL_MIN_COS
        };
        if !on_axis {
            return false;
        }
    }

    !(rules.no_acute_angle && (ux * nx + uy * ny) < SIDE_NORMAL_MIN_COS)
}

/// Returns `true` if every end of `line` that touches `pad` satisfies `rules`.
pub fn is_entry_compliant(line: &Line, pad: &Pad, rules: &PadEntryRules) -> bool {
    if line.net != pad.net || !pad.layers.contains(line.layer) || line.pts.len() < 2 {
        return true;
    }
    let start_on = pad_contains(pad, line.layer, line.pts[0]);
    let end_on = pad_contains(pad, line.layer, *line.pts.last().unwrap());
    if start_on && !start_is_compliant(&line.pts, pad, rules) {
        return false;
    }
    if end_on {
        let rev: Vec<Point> = line.pts.iter().copied().rev().collect();
        if !start_is_compliant(&rev, pad, rules) {
            return false;
        }
    }
    true
}

/// Generate candidate replacement point sequences for `(p0, p1)` at the start of a line on `pad`,
/// ordered by shortest path length.
fn start_candidates(p0: Point, p1: Point, width: Nm, pad: &Pad, rules: &PadEntryRules) -> Vec<Vec<Point>> {
    if !rules.allow_side && !rules.allow_corner {
        return Vec::new();
    }

    if matches!(pad.shape, PadShape::Circle) {
        if p0 == pad.pos || start_is_compliant(&[p0, p1], pad, rules) {
            return vec![vec![p0, p1]];
        }
        return vec![vec![pad.pos, p1]];
    }

    let hw = (pad.size.0 as f64) / 2.0;
    let hh = (pad.size.1 as f64) / 2.0;
    if hw <= 0.0 || hh <= 0.0 {
        return Vec::new();
    }

    let (lx1, ly1) = to_local(p1, pad);
    // If p1 itself is inside the pad, no external entry reshaping is possible.
    if lx1.abs() <= hw && ly1.abs() <= hh {
        return Vec::new();
    }

    let margin = ((width as f64) / 2.0).max(100_000.0);
    let mut out: Vec<(f64, Vec<Point>)> = Vec::new();

    let push_if_valid = |pts: Vec<Point>, out: &mut Vec<(f64, Vec<Point>)>| {
        // Deduplicate consecutive identical points.
        let mut clean: Vec<Point> = Vec::with_capacity(pts.len());
        for q in pts {
            if clean.last() != Some(&q) {
                clean.push(q);
            }
        }
        if clean.len() < 2 || !start_is_compliant(&clean, pad, rules) {
            return;
        }
        let len: f64 = clean
            .windows(2)
            .map(|w| w[0].dist(w[1]))
            .sum();
        out.push((len, clean));
    };

    // 1. Side entry candidates along the 4 cardinal pad-local axes.
    if rules.allow_side {
        // Horizontal sides: (+1, 0) and (-1, 0)
        for sx in [1.0_f64, -1.0_f64] {
            let x_min = hw + margin;
            let sx_x1 = sx * lx1;
            if sx_x1 > hw {
                let x_45 = sx_x1 - ly1.abs();
                if x_45 >= x_min {
                    let q = from_local(sx * x_45, 0.0, pad);
                    push_if_valid(vec![pad.pos, q, p1], &mut out);
                } else if sx_x1 >= x_min {
                    let q1 = from_local(sx * x_min, 0.0, pad);
                    push_if_valid(vec![pad.pos, q1, p1], &mut out);
                } else {
                    // sx_x1 is in (hw, x_min): exit past hw to lx1 on the centre line, then
                    // turn orthogonally to p1 so the path does not double back.
                    let q1 = from_local(lx1, 0.0, pad);
                    push_if_valid(vec![pad.pos, q1, p1], &mut out);
                }
            } else {
                // Target is behind or beside this face: step clear along x, then clear y, then p1.
                let q1 = from_local(sx * x_min, 0.0, pad);
                let y_clear = if ly1.abs() > hh + margin {
                    ly1
                } else if ly1 < 0.0 {
                    -(hh + margin)
                } else {
                    hh + margin
                };
                let q2 = from_local(sx * x_min, y_clear, pad);
                if sx_x1 < -hw && ly1.abs() <= hh + margin {
                    let q3 = from_local(lx1, y_clear, pad);
                    push_if_valid(vec![pad.pos, q1, q2, q3, p1], &mut out);
                } else {
                    push_if_valid(vec![pad.pos, q1, q2, p1], &mut out);
                }
            }
        }

        // Vertical sides: (0, +1) and (0, -1)
        for sy in [1.0_f64, -1.0_f64] {
            let y_min = hh + margin;
            let sy_y1 = sy * ly1;
            if sy_y1 > hh {
                let y_45 = sy_y1 - lx1.abs();
                if y_45 >= y_min {
                    let q = from_local(0.0, sy * y_45, pad);
                    push_if_valid(vec![pad.pos, q, p1], &mut out);
                } else if sy_y1 >= y_min {
                    let q1 = from_local(0.0, sy * y_min, pad);
                    push_if_valid(vec![pad.pos, q1, p1], &mut out);
                } else {
                    // sy_y1 is in (hh, y_min): exit past hh to ly1 on the centre line, then
                    // turn orthogonally to p1 so the path does not double back.
                    let q1 = from_local(0.0, ly1, pad);
                    push_if_valid(vec![pad.pos, q1, p1], &mut out);
                }
            } else {
                let q1 = from_local(0.0, sy * y_min, pad);
                let x_clear = if lx1.abs() > hw + margin {
                    lx1
                } else if lx1 < 0.0 {
                    -(hw + margin)
                } else {
                    hw + margin
                };
                let q2 = from_local(x_clear, sy * y_min, pad);
                if sy_y1 < -hh && lx1.abs() <= hw + margin {
                    let q3 = from_local(x_clear, ly1, pad);
                    push_if_valid(vec![pad.pos, q1, q2, q3, p1], &mut out);
                } else {
                    push_if_valid(vec![pad.pos, q1, q2, p1], &mut out);
                }
            }
        }
    }

    // 2. Corner entry candidates through the 4 corners (sx * hw, sy * hh).
    if rules.allow_corner {
        for (sx, sy) in [(1.0_f64, 1.0_f64), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
            // Scale the corner vector (sx*hw, sy*hh) so it clears the pad by `margin`.
            let diag = hw.hypot(hh);
            let scale = (diag + margin) / diag;
            let tx = (lx1 / hw) * sx;
            let ty = (ly1 / hh) * sy;
            let t = tx.min(ty).max(scale);
            let q = from_local(sx * hw * t, sy * hh * t, pad);
            push_if_valid(vec![pad.pos, q, p1], &mut out);
        }
    }

    out.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(Ordering::Equal));
    out.into_iter().map(|(_, pts)| pts).collect()
}

/// Rebuild `geoms` from `pts` assuming straight segments for reshaped ends while preserving any
/// untouched interior geometries of `orig`.
fn replace_start_pts(orig: &Line, new_start: &[Point]) -> Line {
    let mut pts = new_start.to_vec();
    pts.extend_from_slice(&orig.pts[2..]);
    let mut geoms: Vec<TrackGeom> = new_start
        .windows(2)
        .map(|w| TrackGeom::Segment { a: w[0], b: w[1] })
        .collect();
    geoms.extend_from_slice(&orig.geoms[1..]);
    Line {
        tracks: orig.tracks.clone(),
        pts,
        geoms,
        net: orig.net,
        layer: orig.layer,
        width: orig.width,
    }
}

fn replace_end_pts(orig: &Line, new_end_rev: &[Point]) -> Line {
    let n = orig.pts.len();
    let g_len = orig.geoms.len();
    let mut pts = orig.pts[..n - 2].to_vec();
    pts.extend(new_end_rev.iter().copied().rev());
    let mut geoms = orig.geoms[..g_len - 1].to_vec();
    let end_fwd: Vec<Point> = new_end_rev.iter().copied().rev().collect();
    geoms.extend(end_fwd.windows(2).map(|w| TrackGeom::Segment { a: w[0], b: w[1] }));
    Line {
        tracks: orig.tracks.clone(),
        pts,
        geoms,
        net: orig.net,
        layer: orig.layer,
        width: orig.width,
    }
}

/// Generate all candidate `Line`s that fix the requested ends (`check_start` / `check_end`) of
/// `line` on `pad`.
fn generate_candidates_for_ends(
    line: &Line,
    pad: &Pad,
    rules: &PadEntryRules,
    check_start: bool,
    check_end: bool,
) -> Result<Vec<Line>, String> {
    if line.pts.len() < 2 || line.geoms.is_empty() {
        return Err("no legal pad entry reshaping exists: line has fewer than 2 points".into());
    }
    if line.net != pad.net || !pad.layers.contains(line.layer) {
        return Err("route net or layer does not match pad".into());
    }
    let start_on = check_start && pad_contains(pad, line.layer, line.pts[0]);
    let end_on = check_end && pad_contains(pad, line.layer, *line.pts.last().unwrap());
    if !start_on && !end_on {
        return Err("route does not start or end on the pad".into());
    }
    if !rules.allow_side && !rules.allow_corner {
        return Err("no legal pad entry reshaping exists: neither side nor corner entry is permitted".into());
    }

    let need_start = start_on && !start_is_compliant(&line.pts, pad, rules);
    let need_end = end_on && !start_is_compliant(&line.pts.iter().copied().rev().collect::<Vec<_>>(), pad, rules);

    if !need_start && !need_end {
        return Ok(Vec::new()); // Already compliant.
    }

    let mut stage1: Vec<Line> = Vec::new();
    if need_start {
        if !matches!(line.geoms[0], TrackGeom::Segment { .. }) {
            return Err("no legal pad entry reshaping exists: entry geometry is an arc".into());
        }
        let cands = start_candidates(line.pts[0], line.pts[1], line.width, pad, rules);
        if cands.is_empty() {
            return Err("no legal pad entry reshaping exists for start pad".into());
        }
        for c in cands {
            stage1.push(replace_start_pts(line, &c));
        }
    } else {
        stage1.push(line.clone());
    }

    if !need_end {
        return Ok(stage1);
    }

    let mut stage2: Vec<Line> = Vec::new();
    for l in &stage1 {
        if !matches!(l.geoms.last(), Some(TrackGeom::Segment { .. })) {
            continue;
        }
        let n = l.pts.len();
        let cands = start_candidates(l.pts[n - 1], l.pts[n - 2], l.width, pad, rules);
        for c in cands {
            stage2.push(replace_end_pts(l, &c));
        }
    }

    if stage2.is_empty() {
        return Err("no legal pad entry reshaping exists for end pad".into());
    }
    Ok(stage2)
}

/// Generate all candidate `Line`s that fix every non-compliant end of `line` on `pad`.
fn generate_candidates(line: &Line, pad: &Pad, rules: &PadEntryRules) -> Result<Vec<Line>, String> {
    generate_candidates_for_ends(line, pad, rules, true, true)
}

/// Reshape the first and/or last segments of `line` where it starts or ends on `pad` so they
/// follow `rules` (centre-line entry, side/corner entry, and no acute entry angle).
///
/// Note: `fix` is purely geometric and does **not** run [`line::verify`]. Callers that have a
/// [`Snapshot`] should use [`fix_ops`] (or [`fix_route`] for a pending [`Route`]) to guarantee
/// DRC safety.
///
/// If no legal reshaping exists, the line is returned unchanged with an explanatory `reply`.
pub fn fix(line: &Line, pad: &Pad, rules: &PadEntryRules) -> FixOutcome {
    match generate_candidates(line, pad, rules) {
        Ok(cands) if cands.is_empty() => FixOutcome {
            status: FixStatus::AlreadyCompliant,
            line: line.clone(),
            reply: "pad entry already satisfies rules".into(),
        },
        Ok(mut cands) => FixOutcome {
            status: FixStatus::Reshaped,
            line: cands.swap_remove(0),
            reply: "reshaped pad entry to follow pad entry rules".into(),
        },
        Err(reason) => FixOutcome {
            status: FixStatus::LeftUnchanged,
            line: line.clone(),
            reply: reason,
        },
    }
}

/// Build `Op`s replacing `orig.tracks` on `snapshot.board` with `reshaped.split(proto)`.
fn build_replace_ops(snapshot: &Snapshot, orig: &Line, reshaped: &Line) -> Vec<Op> {
    let Some(&first_idx) = orig.tracks.first() else {
        return Vec::new();
    };
    let proto = &snapshot.board.tracks[first_idx];
    let mut ops_list: Vec<Op> = orig
        .tracks
        .iter()
        .map(|&idx| Op::RemoveTrack { uuid: snapshot.board.tracks[idx].uuid.clone() })
        .collect();
    for tr in reshaped.split(proto) {
        ops_list.push(Op::AddTrack(tr));
    }
    ops_list
}

/// Compute a conservative region `Rect` covering `line` and `pad` with clearance margin.
fn verify_region(snapshot: &Snapshot, orig: &Line, cand: &Line, pad: &Pad) -> Rect {
    let mut min_x = pad.pos.x - pad.size.0;
    let mut max_x = pad.pos.x + pad.size.0;
    let mut min_y = pad.pos.y - pad.size.1;
    let mut max_y = pad.pos.y + pad.size.1;
    for p in orig.pts.iter().chain(cand.pts.iter()) {
        min_x = min_x.min(p.x);
        max_x = max_x.max(p.x);
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    let margin = snapshot.board.rules.clearance + orig.width + 1_000_000;
    Rect {
        min: Point::new(min_x - margin, min_y - margin),
        max: Point::new(max_x + margin, max_y + margin),
    }
}

/// Returns `true` if `line::verify(snap, cand_ops, region)` succeeds and introduces no
/// violations whose identity key (`Violation::key`) was absent from `baseline_ops` in the
/// same `region` (so pre-existing unrelated violations such as missing outlines do not block
/// reshaping).
fn introduces_no_new_violations(
    snap: &Snapshot,
    baseline_ops: &[Op],
    cand_ops: &[Op],
    region: Rect,
) -> bool {
    let Ok(after) = line::verify(snap, cand_ops, region) else {
        return false;
    };
    if after.is_empty() {
        return true;
    }
    let Ok(before) = line::verify(snap, baseline_ops, region) else {
        return false;
    };
    let baseline_keys: HashSet<ViolationKey> = before.into_iter().map(|v| v.key()).collect();
    after.into_iter().all(|v| baseline_keys.contains(&v.key()))
}

/// Reshape the first and/or last segments of `line` on `pad` according to `rules`, verifying each
/// candidate with [`line::verify`] against `snapshot` so no new DRC violation is created.
///
/// Returns the [`FixOutcome`] and the corresponding `Op`s (empty if unchanged).
pub fn fix_ops(snapshot: &Snapshot, line: &Line, pad: &Pad, rules: &PadEntryRules) -> (FixOutcome, Vec<Op>) {
    let cands = match generate_candidates(line, pad, rules) {
        Ok(c) if c.is_empty() => {
            return (
                FixOutcome {
                    status: FixStatus::AlreadyCompliant,
                    line: line.clone(),
                    reply: "pad entry already satisfies rules".into(),
                },
                Vec::new(),
            );
        }
        Ok(c) => c,
        Err(reason) => {
            return (
                FixOutcome {
                    status: FixStatus::LeftUnchanged,
                    line: line.clone(),
                    reply: reason,
                },
                Vec::new(),
            );
        }
    };

    for cand in cands {
        let ops_list = build_replace_ops(snapshot, line, &cand);
        if ops_list.is_empty() {
            continue;
        }
        let region = verify_region(snapshot, line, &cand, pad);
        if introduces_no_new_violations(snapshot, &[], &ops_list, region) {
            return (
                FixOutcome {
                    status: FixStatus::Reshaped,
                    line: cand,
                    reply: "reshaped pad entry to follow pad entry rules".into(),
                },
                ops_list,
            );
        }
    }

    (
        FixOutcome {
            status: FixStatus::LeftUnchanged,
            line: line.clone(),
            reply: "no legal pad entry reshaping exists without DRC violation; entry left unchanged".into(),
        },
        Vec::new(),
    )
}

/// Build a `Line` from a contiguous same-layer slice of `Route::tracks`.
fn line_from_run(route: &Route, range: std::ops::Range<usize>) -> Line {
    let slice = &route.tracks[range];
    let mut pts = vec![slice[0].endpoints().0];
    for t in slice {
        pts.push(t.endpoints().1);
    }
    Line {
        tracks: Vec::new(),
        pts,
        geoms: slice.iter().map(|t| t.geom.clone()).collect(),
        net: route.net,
        layer: slice[0].layer,
        width: slice[0].width,
    }
}

/// Fix pad entries on a single contiguous track run `range` of `route` for `pad`.
fn fix_route_run_pad(
    route: &mut Route,
    snap: &Snapshot,
    range: std::ops::Range<usize>,
    pad: &Pad,
    rules: &PadEntryRules,
    check_start: bool,
    check_end: bool,
) -> FixOutcome {
    let cur_line = line_from_run(route, range.clone());
    let cands = match generate_candidates_for_ends(&cur_line, pad, rules, check_start, check_end) {
        Ok(c) if c.is_empty() => {
            return FixOutcome {
                status: FixStatus::AlreadyCompliant,
                line: cur_line,
                reply: "pad entry already satisfies rules".into(),
            };
        }
        Ok(c) => c,
        Err(reason) => {
            return FixOutcome {
                status: FixStatus::LeftUnchanged,
                line: cur_line,
                reply: reason,
            };
        }
    };

    let proto = route.tracks[range.start].clone();
    let baseline_ops: Vec<Op> = route.tracks[range.clone()].iter().cloned().map(Op::AddTrack).collect();
    for cand in cands {
        let new_tracks = cand.split(&proto);
        let ops_list: Vec<Op> = new_tracks.iter().cloned().map(Op::AddTrack).collect();
        let region = verify_region(snap, &cur_line, &cand, pad);
        if introduces_no_new_violations(snap, &baseline_ops, &ops_list, region) {
            route.replace_track_run(range, new_tracks);
            return FixOutcome {
                status: FixStatus::Reshaped,
                line: cand,
                reply: "reshaped pad entry to follow pad entry rules".into(),
            };
        }
    }

    FixOutcome {
        status: FixStatus::LeftUnchanged,
        line: cur_line,
        reply: "no legal pad entry reshaping exists without DRC violation; entry left unchanged".into(),
    }
}

/// Collect pads on `snap.board` matching `route.net` and `layer` that contain `pt`.
fn pads_at_endpoint(snap: &Snapshot, net: ticad_model::NetId, layer: LayerId, pt: Point) -> Vec<Pad> {
    let mut out = Vec::new();
    for fp in &snap.board.footprints {
        for pad in &fp.pads {
            if pad.net == net && pad.layers.contains(layer) && pad_contains(pad, layer, pt) {
                out.push(pad.clone());
            }
        }
    }
    out
}

/// Optimise pad entries on a pending [`Route`] whenever it starts or ends on a pad.
///
/// Works only on the contiguous run of tracks on each pad's layer next to that pad (stopping at
/// any via or layer change), preserves each track's own layer, and updates `Route`'s internal
/// undo stack and endpoints via [`Route::replace_track_run`].
///
/// Uses the attached [`Snapshot`] (if present) and [`line::verify`] to ensure no DRC violation
/// is introduced. Returns one [`FixOutcome`] per pad touched at the start or end of the route.
pub fn fix_route(route: &mut Route, rules: &PadEntryRules) -> Vec<FixOutcome> {
    if route.tracks.is_empty() {
        return Vec::new();
    }
    let Some(snap) = route.snapshot().cloned() else {
        return Vec::new();
    };

    let Some(first_run) = route.first_track_run() else {
        // Route starts with a via; still check if the end run ends on a pad.
        let Some(end_run) = route.last_track_run() else {
            return Vec::new();
        };
        let end_layer = route.tracks[end_run.start].layer;
        let last_pt = route.tracks[end_run.end - 1].endpoints().1;
        return pads_at_endpoint(&snap, route.net, end_layer, last_pt)
            .iter()
            .map(|pad| {
                let r = route.last_track_run().unwrap();
                fix_route_run_pad(route, &snap, r, pad, rules, false, true)
            })
            .collect();
    };
    let last_run = route.last_track_run();

    // Single contiguous same-layer run with no vias: start and end pads share the same run.
    if last_run.as_ref() == Some(&first_run) {
        let run_layer = route.tracks[first_run.start].layer;
        let first_pt = route.tracks[first_run.start].endpoints().0;
        let last_pt = route.tracks[first_run.end - 1].endpoints().1;
        let mut pads = pads_at_endpoint(&snap, route.net, run_layer, first_pt);
        for p in pads_at_endpoint(&snap, route.net, run_layer, last_pt) {
            if !pads.iter().any(|existing| existing.uuid == p.uuid && existing.pos == p.pos) {
                pads.push(p);
            }
        }
        let mut outcomes = Vec::new();
        for _pass in 0..2 {
            let mut any_reshaped = false;
            for pad in &pads {
                let r = 0..route.tracks.len();
                let out = fix_route_run_pad(route, &snap, r, pad, rules, true, true);
                if out.status == FixStatus::Reshaped {
                    any_reshaped = true;
                }
                outcomes.push(out);
            }
            if !any_reshaped {
                break;
            }
        }
        return outcomes;
    }

    // Separate start and end runs (route contains a via or layer change).
    let mut outcomes = Vec::new();
    let start_layer = route.tracks[first_run.start].layer;
    let first_pt = route.tracks[first_run.start].endpoints().0;
    for pad in pads_at_endpoint(&snap, route.net, start_layer, first_pt) {
        let r = route.first_track_run().unwrap();
        outcomes.push(fix_route_run_pad(route, &snap, r, &pad, rules, true, false));
    }

    if let Some(end_run) = route.last_track_run() {
        let end_layer = route.tracks[end_run.start].layer;
        let last_pt = route.tracks[end_run.end - 1].endpoints().1;
        for pad in pads_at_endpoint(&snap, route.net, end_layer, last_pt) {
            let r = route.last_track_run().unwrap();
            outcomes.push(fix_route_run_pad(route, &snap, r, &pad, rules, false, true));
        }
    }

    outcomes
}
