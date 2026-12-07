//! Copper primitives and distance kernels (f64 on integer-nm inputs).
//!
//! Every copper object is either a *capsule* (segment swept by a radius: tracks, vias, round and
//! oval pads, arc chords) or a *polygon* (rect/roundrect/custom pads, zone fills). All kernels
//! return the **gap** between shapes in nm: `<= 0` means touching/overlapping.

use ticad_model::{Point, Rect};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct P {
    pub x: f64,
    pub y: f64,
}

impl P {
    pub fn new(x: f64, y: f64) -> P {
        P { x, y }
    }
    #[allow(clippy::should_implement_trait)] // P uses method syntax across crates
    pub fn sub(self, o: P) -> P {
        P::new(self.x - o.x, self.y - o.y)
    }
    #[allow(clippy::should_implement_trait)] // P uses method syntax across crates
    pub fn add(self, o: P) -> P {
        P::new(self.x + o.x, self.y + o.y)
    }
    #[allow(clippy::should_implement_trait)] // P uses method syntax across crates
    pub fn mul(self, k: f64) -> P {
        P::new(self.x * k, self.y * k)
    }
    pub fn dot(self, o: P) -> f64 {
        self.x * o.x + self.y * o.y
    }
    pub fn cross(self, o: P) -> f64 {
        self.x * o.y - self.y * o.x
    }
    pub fn len(self) -> f64 {
        self.dot(self).sqrt()
    }
}

impl From<Point> for P {
    fn from(p: Point) -> P {
        P::new(p.x as f64, p.y as f64)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Prim {
    Cap { a: P, b: P, r: f64 },
    /// Simple polygon (may be non-convex). Closed implicitly.
    Poly { pts: Vec<P> },
    /// Exact circular arc centreline (centre, radius, start angle, signed sweep; radians, y-down
    /// atan2 convention) swept by half-width `w`.
    Arc { c: P, rad: f64, a0: f64, sweep: f64, w: f64 },
}

/// A circular arc centreline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArcC {
    pub c: P,
    pub r: f64,
    pub a0: f64,
    pub sweep: f64,
}

impl ArcC {
    /// Through three points; None if collinear.
    pub fn from_3pts(s: P, m: P, e: P) -> Option<ArcC> {
        let d = 2.0 * (s.x * (m.y - e.y) + m.x * (e.y - s.y) + e.x * (s.y - m.y));
        if d.abs() < 1e-6 {
            return None;
        }
        let s2 = s.dot(s);
        let m2 = m.dot(m);
        let e2 = e.dot(e);
        let c = P::new((s2 * (m.y - e.y) + m2 * (e.y - s.y) + e2 * (s.y - m.y)) / d, (s2 * (e.x - m.x) + m2 * (s.x - e.x) + e2 * (m.x - s.x)) / d);
        let r = s.sub(c).len();
        let ang = |p: P| (p.y - c.y).atan2(p.x - c.x);
        let (a0, am, a1) = (ang(s), ang(m), ang(e));
        let tau = std::f64::consts::TAU;
        let ccw_end = (a1 - a0).rem_euclid(tau);
        let ccw_mid = (am - a0).rem_euclid(tau);
        let sweep = if ccw_mid <= ccw_end { ccw_end } else { ccw_end - tau };
        Some(ArcC { c, r, a0, sweep })
    }
    pub fn point(&self, t: f64) -> P {
        let a = self.a0 + self.sweep * t;
        P::new(self.c.x + self.r * a.cos(), self.c.y + self.r * a.sin())
    }
    pub fn start(&self) -> P {
        self.point(0.0)
    }
    pub fn end(&self) -> P {
        self.point(1.0)
    }
    /// Is angle `a` within the sweep?
    pub fn contains_angle(&self, a: f64) -> bool {
        let tau = std::f64::consts::TAU;
        if self.sweep >= 0.0 {
            (a - self.a0).rem_euclid(tau) <= self.sweep + 1e-12
        } else {
            (self.a0 - a).rem_euclid(tau) <= -self.sweep + 1e-12
        }
    }
    fn angle_of(&self, p: P) -> f64 {
        (p.y - self.c.y).atan2(p.x - self.c.x)
    }
}

/// Distance from a point to an arc centreline.
pub fn pt_arc(p: P, a: &ArcC) -> f64 {
    let d = p.sub(a.c).len();
    if d > 0.0 && a.contains_angle(a.angle_of(p)) {
        return (d - a.r).abs();
    }
    p.sub(a.start()).len().min(p.sub(a.end()).len())
}

/// Distance from segment pq to an arc centreline (exact up to f64).
pub fn seg_arc(p: P, q: P, a: &ArcC) -> f64 {
    let mut best = pt_arc(p, a).min(pt_arc(q, a)).min(pt_seg(a.start(), p, q)).min(pt_seg(a.end(), p, q));
    // Closest point of the segment to the centre.
    let t = closest_t(a.c, p, q);
    let f = p.add(q.sub(p).mul(t));
    let df = f.sub(a.c).len();
    if df >= a.r {
        if a.contains_angle(a.angle_of(f)) {
            best = best.min(df - a.r);
        }
    } else {
        // Segment enters the disc: intersections with the circle within the sweep touch the arc.
        let dir = q.sub(p);
        let l = dir.len();
        if l > 0.0 {
            let u = dir.mul(1.0 / l);
            let h = (a.r * a.r - df * df).max(0.0).sqrt();
            let tf = t * l;
            for s in [tf - h, tf + h] {
                if (0.0..=l).contains(&s) {
                    let x = p.add(u.mul(s));
                    if a.contains_angle(a.angle_of(x)) {
                        return 0.0;
                    }
                }
            }
        }
    }
    best
}

/// Distance between two arc centrelines.
pub fn arc_arc(a: &ArcC, b: &ArcC) -> f64 {
    let mut best = pt_arc(a.start(), b).min(pt_arc(a.end(), b)).min(pt_arc(b.start(), a)).min(pt_arc(b.end(), a));
    let d = b.c.sub(a.c);
    let dl = d.len();
    if dl > 0.0 {
        // Points on each circle along the centre line (both directions).
        let u = d.mul(1.0 / dl);
        for sa in [1.0, -1.0] {
            let pa = a.c.add(u.mul(a.r * sa));
            if !a.contains_angle(a.angle_of(pa)) {
                continue;
            }
            for sb in [1.0, -1.0] {
                let pb = b.c.add(u.mul(b.r * sb));
                if b.contains_angle(b.angle_of(pb)) {
                    best = best.min(pa.sub(pb).len());
                }
            }
        }
        // Circle intersections inside both sweeps -> touching.
        if dl <= a.r + b.r && dl >= (a.r - b.r).abs() {
            let x = (dl * dl + a.r * a.r - b.r * b.r) / (2.0 * dl);
            let h = (a.r * a.r - x * x).max(0.0).sqrt();
            let base = a.c.add(u.mul(x));
            let n = P::new(-u.y, u.x);
            for s in [h, -h] {
                let ip = base.add(n.mul(s));
                if a.contains_angle(a.angle_of(ip)) && b.contains_angle(b.angle_of(ip)) {
                    return 0.0;
                }
            }
        }
    }
    best
}

impl Prim {
    pub fn cap(a: Point, b: Point, r: i64) -> Prim {
        Prim::Cap { a: a.into(), b: b.into(), r: r as f64 }
    }
    /// Exact arc through three points with half-width `w` (a capsule if collinear).
    pub fn arc(s: Point, m: Point, e: Point, w: i64) -> Prim {
        match ArcC::from_3pts(s.into(), m.into(), e.into()) {
            Some(a) => Prim::Arc { c: a.c, rad: a.r, a0: a.a0, sweep: a.sweep, w: w as f64 },
            None => Prim::cap(s, e, w),
        }
    }
    pub fn arc_c(&self) -> Option<ArcC> {
        match *self {
            Prim::Arc { c, rad, a0, sweep, .. } => Some(ArcC { c, r: rad, a0, sweep }),
            _ => None,
        }
    }
    /// A representative point on the primitive.
    pub fn anchor(&self) -> P {
        match self {
            Prim::Cap { a, .. } => *a,
            Prim::Poly { pts } => pts[0],
            Prim::Arc { .. } => self.arc_c().unwrap().start(),
        }
    }
    /// Centreline end points (polygons: first vertex twice).
    pub fn ends(&self) -> (P, P) {
        match self {
            Prim::Cap { a, b, .. } => (*a, *b),
            Prim::Poly { pts } => (pts[0], pts[0]),
            Prim::Arc { .. } => {
                let a = self.arc_c().unwrap();
                (a.start(), a.end())
            }
        }
    }
    pub fn bbox(&self) -> Rect {
        match self {
            Prim::Cap { a, b, r } => {
                let lo = Point::new((a.x.min(b.x) - r).floor() as i64, (a.y.min(b.y) - r).floor() as i64);
                let hi = Point::new((a.x.max(b.x) + r).ceil() as i64, (a.y.max(b.y) + r).ceil() as i64);
                Rect { min: lo, max: hi }
            }
            Prim::Poly { pts } => {
                let mut r = Rect::EMPTY;
                for p in pts {
                    r.add_point(Point::new(p.x.floor() as i64, p.y.floor() as i64));
                    r.add_point(Point::new(p.x.ceil() as i64, p.y.ceil() as i64));
                }
                r
            }
            Prim::Arc { w, .. } => {
                let a = self.arc_c().unwrap();
                let mut pts = vec![a.start(), a.end()];
                for k in 0..4 {
                    let ang = k as f64 * std::f64::consts::FRAC_PI_2;
                    if a.contains_angle(ang) || a.contains_angle(ang - std::f64::consts::TAU) {
                        pts.push(P::new(a.c.x + a.r * ang.cos(), a.c.y + a.r * ang.sin()));
                    }
                }
                let mut r = Rect::EMPTY;
                for p in pts {
                    r.add_point(Point::new((p.x - w).floor() as i64, (p.y - w).floor() as i64));
                    r.add_point(Point::new((p.x + w).ceil() as i64, (p.y + w).ceil() as i64));
                }
                r
            }
        }
    }
}

/// Distance from point p to segment ab.
pub fn pt_seg(p: P, a: P, b: P) -> f64 {
    let ab = b.sub(a);
    let l2 = ab.dot(ab);
    if l2 == 0.0 {
        return p.sub(a).len();
    }
    let t = (p.sub(a).dot(ab) / l2).clamp(0.0, 1.0);
    p.sub(a.add(ab.mul(t))).len()
}

fn orient(a: P, b: P, c: P) -> f64 {
    b.sub(a).cross(c.sub(a))
}

/// Do closed segments ab and cd intersect?
pub fn seg_intersect(a: P, b: P, c: P, d: P) -> bool {
    let d1 = orient(c, d, a);
    let d2 = orient(c, d, b);
    let d3 = orient(a, b, c);
    let d4 = orient(a, b, d);
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0)) && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0)) {
        return true;
    }
    let on = |p: P, q: P, r: P, o: f64| o == 0.0 && r.x >= p.x.min(q.x) && r.x <= p.x.max(q.x) && r.y >= p.y.min(q.y) && r.y <= p.y.max(q.y);
    on(c, d, a, d1) || on(c, d, b, d2) || on(a, b, c, d3) || on(a, b, d, d4)
}

/// Minimum distance between segments ab and cd.
pub fn seg_seg(a: P, b: P, c: P, d: P) -> f64 {
    if seg_intersect(a, b, c, d) {
        return 0.0;
    }
    pt_seg(a, c, d).min(pt_seg(b, c, d)).min(pt_seg(c, a, b)).min(pt_seg(d, a, b))
}

/// Even-odd point-in-polygon.
pub fn pt_in_poly(p: P, pts: &[P]) -> bool {
    let mut inside = false;
    let n = pts.len();
    let mut j = n.wrapping_sub(1);
    for i in 0..n {
        let (a, b) = (pts[i], pts[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn edges(pts: &[P]) -> impl Iterator<Item = (P, P)> + '_ {
    let n = pts.len();
    (0..n).map(move |i| (pts[i], pts[(i + 1) % n]))
}

/// Distance from segment ab to polygon (0 if touching/inside).
pub fn seg_poly(a: P, b: P, pts: &[P]) -> f64 {
    if pts.is_empty() {
        return f64::INFINITY;
    }
    if pt_in_poly(a, pts) || pt_in_poly(b, pts) {
        return 0.0;
    }
    edges(pts).map(|(c, d)| seg_seg(a, b, c, d)).fold(f64::INFINITY, f64::min)
}

pub fn poly_poly(p: &[P], q: &[P]) -> f64 {
    if p.is_empty() || q.is_empty() {
        return f64::INFINITY;
    }
    if pt_in_poly(p[0], q) || pt_in_poly(q[0], p) {
        return 0.0;
    }
    let mut best = f64::INFINITY;
    for (a, b) in edges(p) {
        for (c, d) in edges(q) {
            best = best.min(seg_seg(a, b, c, d));
            if best == 0.0 {
                return 0.0;
            }
        }
    }
    best
}

fn poly_arc(pts: &[P], a: &ArcC) -> f64 {
    if pts.is_empty() {
        return f64::INFINITY;
    }
    if pt_in_poly(a.start(), pts) {
        return 0.0;
    }
    edges(pts).map(|(c, d)| seg_arc(c, d, a)).fold(f64::INFINITY, f64::min)
}

/// Gap between two primitives (negative = overlap depth for capsules).
pub fn gap(x: &Prim, y: &Prim) -> f64 {
    match (x, y) {
        (Prim::Cap { a, b, r }, Prim::Cap { a: c, b: d, r: s }) => seg_seg(*a, *b, *c, *d) - r - s,
        (Prim::Cap { a, b, r }, Prim::Poly { pts }) | (Prim::Poly { pts }, Prim::Cap { a, b, r }) => seg_poly(*a, *b, pts) - r,
        (Prim::Poly { pts: p }, Prim::Poly { pts: q }) => poly_poly(p, q),
        (Prim::Cap { a, b, r }, arc @ Prim::Arc { w, .. }) | (arc @ Prim::Arc { w, .. }, Prim::Cap { a, b, r }) => {
            seg_arc(*a, *b, &arc.arc_c().unwrap()) - r - w
        }
        (Prim::Poly { pts }, arc @ Prim::Arc { w, .. }) | (arc @ Prim::Arc { w, .. }, Prim::Poly { pts }) => poly_arc(pts, &arc.arc_c().unwrap()) - w,
        (x @ Prim::Arc { w: w1, .. }, y @ Prim::Arc { w: w2, .. }) => arc_arc(&x.arc_c().unwrap(), &y.arc_c().unwrap()) - w1 - w2,
    }
}

/// Minimum signed-gap overlap depth (nm) required to treat two primitives as strictly overlapping
/// (matching KiCad's `Collide` behaviour: touching at 0 nm does not count, 1 nm overlap does).
pub const STRICT_OVERLAP_GAP_NM: f64 = -1e-3;

fn pt_strictly_in_poly(p: P, pts: &[P]) -> bool {
    pt_in_poly(p, pts) && edges(pts).map(|(c, d)| pt_seg(p, c, d)).fold(f64::INFINITY, f64::min) > 1e-3
}

fn poly_poly_strictly_overlap(p: &[P], q: &[P]) -> bool {
    if poly_poly(p, q) > 0.0 {
        return false;
    }
    for (a, b) in edges(p) {
        for (c, d) in edges(q) {
            let d1 = orient(c, d, a);
            let d2 = orient(c, d, b);
            let d3 = orient(a, b, c);
            let d4 = orient(a, b, d);
            if d1 * d2 < -1e-6 && d3 * d4 < -1e-6 {
                return true;
            }
        }
    }
    for (a, b) in edges(p) {
        if pt_strictly_in_poly(a, q) || pt_strictly_in_poly(P::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5), q) {
            return true;
        }
    }
    for (c, d) in edges(q) {
        if pt_strictly_in_poly(c, p) || pt_strictly_in_poly(P::new((c.x + d.x) * 0.5, (c.y + d.y) * 0.5), p) {
            return true;
        }
    }
    // Identical or boundary-aligned polygons: probe an interior point of p against q.
    for (a, b) in edges(p) {
        let d = b.sub(a);
        let len = d.len();
        if len <= 1e-3 {
            continue;
        }
        let mid = P::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
        let n = P::new(-d.y / len * 1e-2, d.x / len * 1e-2);
        for probe in [mid.add(n), mid.sub(n)] {
            if pt_strictly_in_poly(probe, p) {
                return pt_strictly_in_poly(probe, q);
            }
        }
    }
    false
}

/// Returns `true` when `x` and `y` strictly overlap (interiors intersect by more than ~1 pm),
/// rejecting shapes that merely touch at a boundary point or edge.
pub fn strictly_overlap(x: &Prim, y: &Prim) -> bool {
    match (x, y) {
        (Prim::Poly { pts: p }, Prim::Poly { pts: q }) => poly_poly_strictly_overlap(p, q),
        _ => gap(x, y) < STRICT_OVERLAP_GAP_NM,
    }
}

/// Closest point on segment ab to p (parameter t in [0,1]).
pub fn closest_t(p: P, a: P, b: P) -> f64 {
    let ab = b.sub(a);
    let l2 = ab.dot(ab);
    if l2 == 0.0 { 0.0 } else { (p.sub(a).dot(ab) / l2).clamp(0.0, 1.0) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kernels() {
        let a = P::new(0.0, 0.0);
        let b = P::new(10.0, 0.0);
        assert_eq!(seg_seg(a, b, P::new(0.0, 5.0), P::new(10.0, 5.0)), 5.0);
        assert_eq!(seg_seg(a, b, P::new(5.0, -5.0), P::new(5.0, 5.0)), 0.0);
        let sq = [P::new(0.0, 0.0), P::new(4.0, 0.0), P::new(4.0, 4.0), P::new(0.0, 4.0)];
        assert!(pt_in_poly(P::new(2.0, 2.0), &sq));
        assert_eq!(seg_poly(P::new(6.0, 0.0), P::new(6.0, 4.0), &sq), 2.0);
        let c1 = Prim::Cap { a, b: a, r: 1.0 };
        let c2 = Prim::Cap { a: P::new(3.0, 0.0), b: P::new(3.0, 0.0), r: 1.0 };
        assert_eq!(gap(&c1, &c2), 1.0);
    }
    #[test]
    fn arcs_exact() {
        // Quarter circle r=10 centred at origin from (10,0) through (7.07,7.07) to (0,10).
        let s = P::new(10.0, 0.0);
        let m = P::new(10.0 / 2f64.sqrt(), 10.0 / 2f64.sqrt());
        let e = P::new(0.0, 10.0);
        let a = ArcC::from_3pts(s, m, e).unwrap();
        assert!((a.r - 10.0).abs() < 1e-9);
        assert!((pt_arc(P::new(20.0, 20.0), &a) - (800f64.sqrt() - 10.0)).abs() < 1e-9);
        assert!((pt_arc(P::new(-5.0, -5.0), &a) - P::new(-5.0, -5.0).sub(s).len().min(P::new(-5.0, -5.0).sub(e).len())).abs() < 1e-9);
        // Segment tangent-ish outside.
        assert!((seg_arc(P::new(15.0, -5.0), P::new(15.0, 30.0), &a) - 5.0).abs() < 1e-9);
        // Segment crossing the arc.
        assert_eq!(seg_arc(P::new(0.0, 0.0), P::new(20.0, 20.0), &a), 0.0);
        // Concentric arcs.
        let b = ArcC { c: P::new(0.0, 0.0), r: 12.0, a0: 0.0, sweep: 1.0 };
        assert!((arc_arc(&a, &b) - 2.0).abs() < 1e-9);
    }
    #[test]
    fn strict_overlap_rejects_touching() {
        let c1 = Prim::Cap { a: P::new(0.0, 0.0), b: P::new(0.0, 0.0), r: 300_000.0 };
        let c_touch = Prim::Cap { a: P::new(600_000.0, 0.0), b: P::new(600_000.0, 0.0), r: 300_000.0 };
        let c_overlap = Prim::Cap { a: P::new(599_999.0, 0.0), b: P::new(599_999.0, 0.0), r: 300_000.0 };
        assert!(!strictly_overlap(&c1, &c_touch));
        assert!(strictly_overlap(&c1, &c_overlap));

        let p1 = Prim::Poly {
            pts: vec![P::new(0.0, 0.0), P::new(100.0, 0.0), P::new(100.0, 100.0), P::new(0.0, 100.0)],
        };
        let p_touch = Prim::Poly {
            pts: vec![P::new(100.0, 0.0), P::new(200.0, 0.0), P::new(200.0, 100.0), P::new(100.0, 100.0)],
        };
        let p_overlap = Prim::Poly {
            pts: vec![P::new(99.0, 0.0), P::new(200.0, 0.0), P::new(200.0, 100.0), P::new(99.0, 100.0)],
        };
        assert!(!strictly_overlap(&p1, &p_touch));
        assert!(strictly_overlap(&p1, &p_overlap));
        assert!(strictly_overlap(&p1, &p1));
    }
}
