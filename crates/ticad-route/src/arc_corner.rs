//! Tangent arc corners for `CornerStyle::Arc45` and `CornerStyle::Arc90` (T2.473, REQ_RTE_014, REQ_RTE_015).

use ticad_geom::prim::ArcC;
use ticad_model::numeric::{parse_length, LengthUnit};
use ticad_model::{Nm, Point, TrackGeom};

/// Default corner arc radius when `RouteSettings::arc_radius` is `None` (1.0 mm).
pub const DEFAULT_ARC_RADIUS: Nm = 1_000_000;

/// Step size for `route.arc_radius +` / `-` adjustments (0.25 mm).
pub const ARC_RADIUS_STEP: Nm = 250_000;

/// Minimum arc radius allowed by `+` / `-` stepping (0.1 mm).
pub const MIN_ARC_RADIUS: Nm = 100_000;

/// Step the arc radius up (`increase = true`) or down (`increase = false`) by [`ARC_RADIUS_STEP`].
pub fn step_arc_radius(current: Option<Nm>, increase: bool) -> Nm {
    let base = current.unwrap_or(DEFAULT_ARC_RADIUS);
    if increase {
        base.saturating_add(ARC_RADIUS_STEP)
    } else {
        (base - ARC_RADIUS_STEP).max(MIN_ARC_RADIUS)
    }
}

/// Parse an `arc_radius` argument: `"auto"`/`"none"`/`"rule"`, `"+"`, `"-"`, or a positive length in mm.
pub fn parse_arc_radius_arg(s: &str, current: Option<Nm>) -> Result<Option<Nm>, String> {
    let t = s.trim();
    if t.eq_ignore_ascii_case("auto") || t.eq_ignore_ascii_case("none") || t.eq_ignore_ascii_case("rule") {
        return Ok(None);
    }
    if t == "+" {
        return Ok(Some(step_arc_radius(current, true)));
    }
    if t == "-" {
        return Ok(Some(step_arc_radius(current, false)));
    }
    let nm = parse_length(t, LengthUnit::Mm).map_err(|e| format!("invalid arc_radius '{s}': {e}"))?;
    if nm <= 0 {
        return Err(format!("arc_radius must be positive, got '{s}'"));
    }
    Ok(Some(nm))
}

/// Replace a single bend `a -> corner -> b` with a tangent arc of `desired_radius`
/// (clamped to what the two segments allow), returning the resulting track geometries.
pub fn fillet_bend(a: Point, corner: Point, b: Point, desired_radius: Option<Nm>) -> Vec<TrackGeom> {
    fillet_bend_limited(a, corner, b, desired_radius, 1.0, 1.0)
}

fn fillet_bend_limited(
    a: Point,
    corner: Point,
    b: Point,
    desired_radius: Option<Nm>,
    in_frac: f64,
    out_frac: f64,
) -> Vec<TrackGeom> {
    let fallback = || {
        let mut v = Vec::new();
        if a != corner {
            v.push(TrackGeom::Segment { a, b: corner });
        }
        if corner != b {
            v.push(TrackGeom::Segment { a: corner, b });
        }
        v
    };

    let fx = (corner.x - a.x) as f64;
    let fy = (corner.y - a.y) as f64;
    let gx = (b.x - corner.x) as f64;
    let gy = (b.y - corner.y) as f64;
    let len_in = fx.hypot(fy);
    let len_out = gx.hypot(gy);
    if len_in < 1.0 || len_out < 1.0 {
        return fallback();
    }

    let (ux, uy) = (fx / len_in, fy / len_in);
    let (vx, vy) = (gx / len_out, gy / len_out);
    let cross = ux * vy - uy * vx;
    let dot = ux * vx + uy * vy;
    // Collinear forward: no bend.
    if cross.abs() < 1e-9 && dot > 0.0 {
        return fallback();
    }
    let theta = cross.atan2(dot).abs();
    let tan_half = (theta / 2.0).tan();
    if !tan_half.is_finite() || tan_half < 1e-9 {
        return fallback();
    }

    let radius = desired_radius.unwrap_or(DEFAULT_ARC_RADIUS).max(1) as f64;
    let d = (radius * tan_half).min(len_in * in_frac).min(len_out * out_frac);
    if d < 1_000.0 {
        return fallback();
    }
    let r = d / tan_half;

    let p1f = (corner.x as f64 - ux * d, corner.y as f64 - uy * d);
    let p2f = (corner.x as f64 + vx * d, corner.y as f64 + vy * d);
    let (nx, ny) = if cross > 0.0 { (-uy, ux) } else { (uy, -ux) };
    let cf = (p1f.0 + nx * r, p1f.1 + ny * r);

    let (dx, dy) = (corner.x as f64 - cf.0, corner.y as f64 - cf.1);
    let dc = dx.hypot(dy);
    if dc < 1e-6 {
        return fallback();
    }
    let mf = (cf.0 + dx / dc * r, cf.1 + dy / dc * r);

    let to_pt = |xy: (f64, f64)| Point::new(xy.0.round() as Nm, xy.1.round() as Nm);
    let (p1, mid, p2) = (to_pt(p1f), to_pt(mf), to_pt(p2f));

    if p1 == mid || mid == p2 || p1 == p2 || ArcC::from_3pts(p1.into(), mid.into(), p2.into()).is_none() {
        return fallback();
    }

    let mut out = Vec::with_capacity(3);
    if a != p1 {
        out.push(TrackGeom::Segment { a, b: p1 });
    }
    out.push(TrackGeom::Arc { start: p1, mid, end: p2 });
    if p2 != b {
        out.push(TrackGeom::Segment { a: p2, b });
    }
    out
}

/// Convert a polyline `pts` into segments with tangent arc corners at every bend.
pub fn fillet_polyline(pts: &[Point], desired_radius: Option<Nm>) -> Vec<TrackGeom> {
    if pts.len() < 2 {
        return Vec::new();
    }
    if pts.len() == 2 {
        return if pts[0] == pts[1] {
            Vec::new()
        } else {
            vec![TrackGeom::Segment { a: pts[0], b: pts[1] }]
        };
    }
    if pts.len() == 3 {
        return fillet_bend(pts[0], pts[1], pts[2], desired_radius);
    }

    let mut out = Vec::new();
    let mut cur = pts[0];
    let n = pts.len();
    for i in 1..n - 1 {
        let out_frac = if i + 2 < n { 0.5 } else { 1.0 };
        let piece = fillet_bend_limited(cur, pts[i], pts[i + 1], desired_radius, 1.0, out_frac);
        if i + 2 < n {
            // Keep all but the trailing segment to pts[i + 1], which the next bend will consume.
            for g in &piece {
                match g {
                    TrackGeom::Segment { a, b } if *b == pts[i + 1] => {
                        cur = *a;
                    }
                    TrackGeom::Arc { end, .. } => {
                        cur = *end;
                        out.push(g.clone());
                    }
                    _ => {
                        out.push(g.clone());
                    }
                }
            }
        } else {
            out.extend(piece);
        }
    }
    out
}
