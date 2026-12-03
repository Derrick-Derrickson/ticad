//! Zone outline corner smoothing (T2.465, REQ_RTE_132).
//!
//! Applies KiCad-compatible corner smoothing (none, chamfer, or fillet by a set
//! amount) to a zone's outline rings immediately before filling, leaving the
//! stored `Zone::outline` vertices untouched.

use crate::circle_segments;
use ticad_geom::prim::P;
use ticad_model::units::Nm;

/// Corner smoothing mode applied to a zone outline before filling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CornerSmoothing {
    /// Leave corners sharp.
    None,
    /// Chamfer each corner by `distance` nm along each adjacent edge (clamped to half the edge).
    Chamfer(Nm),
    /// Fillet each corner with a tangent arc of `radius` nm (clamped to half the adjacent edges).
    Fillet(Nm),
}

impl CornerSmoothing {
    /// Convert a `Zone::smoothing` setting (`Option<(kind, radius)>`) into a `CornerSmoothing`.
    pub fn from_zone(s: Option<&(String, Nm)>) -> Self {
        let Some((kind, r)) = s else {
            return Self::None;
        };
        if *r <= 0 || kind == "none" {
            return Self::None;
        }
        match kind.as_str() {
            "chamfer" => Self::Chamfer(*r),
            "fillet" => Self::Fillet(*r),
            _ => Self::None,
        }
    }
}

/// KiCad zone corner smoothing (`ZONE::GetSmoothedPoly`): chamfer or fillet every corner.
///
/// The smoothing distance/radius is clamped to half the length of each adjacent
/// edge so adjacent corners never overlap or invert.
pub fn smooth(pts: &[P], s: Option<&(String, Nm)>) -> Vec<P> {
    smooth_ring(pts, CornerSmoothing::from_zone(s))
}

/// Apply `CornerSmoothing` to a single closed polygon ring.
pub fn smooth_ring(pts: &[P], mode: CornerSmoothing) -> Vec<P> {
    let r = match mode {
        CornerSmoothing::None => return pts.to_vec(),
        CornerSmoothing::Chamfer(r) | CornerSmoothing::Fillet(r) => {
            if r <= 0 {
                return pts.to_vec();
            }
            r as f64
        }
    };
    let n = pts.len();
    if n < 3 {
        return pts.to_vec();
    }
    let mut out = Vec::new();
    for i in 0..n {
        let (prev, cur, next) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
        let (a, b) = (prev.sub(cur), next.sub(cur));
        let (la, lb) = (a.len(), b.len());
        if la == 0.0 || lb == 0.0 {
            out.push(cur);
            continue;
        }
        let (ua, ub) = (a.mul(1.0 / la), b.mul(1.0 / lb));
        if matches!(mode, CornerSmoothing::Chamfer(_)) {
            let d = r.min(la / 2.0).min(lb / 2.0);
            out.push(cur.add(ua.mul(d)));
            out.push(cur.add(ub.mul(d)));
            continue;
        }
        // Fillet: arc tangent to both edges.
        let cos = ua.dot(ub).clamp(-1.0, 1.0);
        let half = cos.acos() / 2.0;
        if half <= 1e-6 {
            out.push(cur);
            continue;
        }
        let t = (r / half.tan()).min(la / 2.0).min(lb / 2.0);
        let rr = t * half.tan();
        let bis = ua.add(ub);
        let bl = bis.len();
        if bl == 0.0 {
            out.push(cur);
            continue;
        }
        let c = cur.add(bis.mul(1.0 / bl).mul(rr / half.sin()));
        let (p0, p1) = (cur.add(ua.mul(t)), cur.add(ub.mul(t)));
        let (a0, mut a1) = ((p0.y - c.y).atan2(p0.x - c.x), (p1.y - c.y).atan2(p1.x - c.x));
        let mut sweep = a1 - a0;
        while sweep > std::f64::consts::PI {
            sweep -= std::f64::consts::TAU;
        }
        while sweep < -std::f64::consts::PI {
            sweep += std::f64::consts::TAU;
        }
        a1 = a0 + sweep;
        let k = ((circle_segments(rr) as f64 * sweep.abs() / std::f64::consts::TAU).ceil() as usize)
            .max(2);
        for j in 0..=k {
            let ang = a0 + (a1 - a0) * j as f64 / k as f64;
            out.push(P::new(c.x + rr * ang.cos(), c.y + rr * ang.sin()));
        }
    }
    out
}
