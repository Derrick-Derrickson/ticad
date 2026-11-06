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
    pub fn sub(self, o: P) -> P {
        P::new(self.x - o.x, self.y - o.y)
    }
    pub fn add(self, o: P) -> P {
        P::new(self.x + o.x, self.y + o.y)
    }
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
}

impl Prim {
    pub fn cap(a: Point, b: Point, r: i64) -> Prim {
        Prim::Cap { a: a.into(), b: b.into(), r: r as f64 }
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

/// Gap between two primitives (negative = overlap depth for capsules).
pub fn gap(x: &Prim, y: &Prim) -> f64 {
    match (x, y) {
        (Prim::Cap { a, b, r }, Prim::Cap { a: c, b: d, r: s }) => seg_seg(*a, *b, *c, *d) - r - s,
        (Prim::Cap { a, b, r }, Prim::Poly { pts }) | (Prim::Poly { pts }, Prim::Cap { a, b, r }) => seg_poly(*a, *b, pts) - r,
        (Prim::Poly { pts: p }, Prim::Poly { pts: q }) => poly_poly(p, q),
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
}
