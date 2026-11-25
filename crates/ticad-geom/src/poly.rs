//! Polygon booleans, offsetting and fracturing (Clipper2, integer nanometres).
//!
//! A [`Polys`] is a set of rings in nanometres. Clipper2 runs at scale one, so every vertex it
//! returns is an integer; operations are deterministic (same inputs, same vertex order).
//! Outer rings have positive area and holes negative, as Clipper produces them.

use crate::prim::{pt_in_poly, P};
use clipper2::{EndType, JoinType, One, Path, Paths};

/// Fill rule used when a ring set is interpreted by a boolean.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    NonZero,
    EvenOdd,
}

/// Corner treatment of an offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    Round,
    Square,
    /// Sharp corners (Clipper's mitre join, limit 2): right angles stay square.
    Miter,
}

/// Line-end treatment when stroking an open polyline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Round,
    Butt,
}

/// A set of rings (outer rings and holes) in nanometres.
#[derive(Clone, Default)]
pub struct Polys(Vec<Path<One>>);

fn path(pts: &[P]) -> Path<One> {
    pts.iter().map(|p| clipper2::Point::<One>::from((p.x, p.y))).collect()
}

fn to_pts(p: &Path<One>) -> Vec<P> {
    p.iter().map(|q| P::new(q.x(), q.y())).collect()
}

fn ring_area_path(p: &Path<One>) -> f64 {
    let v: Vec<(f64, f64)> = p.iter().map(|q| (q.x(), q.y())).collect();
    let n = v.len();
    (0..n).map(|i| v[i].0 * v[(i + 1) % n].1 - v[(i + 1) % n].0 * v[i].1).sum::<f64>() / 2.0
}

fn rule(r: Rule) -> clipper2::FillRule {
    match r {
        Rule::NonZero => clipper2::FillRule::NonZero,
        Rule::EvenOdd => clipper2::FillRule::EvenOdd,
    }
}

impl Polys {
    pub fn new() -> Polys {
        Polys(Vec::new())
    }

    /// One ring (as given: orientation decides outer or hole).
    pub fn ring(pts: &[P]) -> Polys {
        Polys(vec![path(pts)])
    }

    pub fn push_ring(&mut self, pts: &[P]) {
        self.0.push(path(pts));
    }

    /// Append all rings of `other`.
    pub fn extend(&mut self, other: Polys) {
        self.0.extend(other.0);
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// The rings as vertex lists.
    pub fn rings(&self) -> Vec<Vec<P>> {
        self.0.iter().map(to_pts).collect()
    }

    fn paths(self) -> Paths<One> {
        Paths::new(self.0)
    }

    fn from_paths(p: Paths<One>) -> Polys {
        Polys(p.into_iter().collect())
    }
}

/// Union of all rings of `a` and `b`.
pub fn union(a: Polys, b: Polys, r: Rule) -> Polys {
    Polys::from_paths(clipper2::union::<One>(a.paths(), b.paths(), rule(r)).unwrap_or_else(|_| Paths::new(vec![])))
}

/// Self-union of one ring set (non-zero rule); an empty set stays empty.
pub fn union_all(a: Polys) -> Polys {
    if a.is_empty() {
        return a;
    }
    union(a, Polys::new(), Rule::NonZero)
}

/// `a` minus `b`.
pub fn difference(a: Polys, b: Polys, r: Rule) -> Polys {
    Polys::from_paths(clipper2::difference::<One>(a.paths(), b.paths(), rule(r)).unwrap_or_else(|_| Paths::new(vec![])))
}

/// `a` intersected with `b`.
pub fn intersection(a: Polys, b: Polys, r: Rule) -> Polys {
    Polys::from_paths(clipper2::intersect::<One>(a.paths(), b.paths(), rule(r)).unwrap_or_else(|_| Paths::new(vec![])))
}

/// Grow (`delta` > 0) or shrink (`delta` < 0) polygons by `delta` nm.
pub fn offset(a: Polys, delta: f64, join: Join) -> Polys {
    let j = match join {
        Join::Round => JoinType::Round,
        Join::Square => JoinType::Square,
        Join::Miter => JoinType::Miter,
    };
    Polys::from_paths(clipper2::inflate::<One>(a.paths(), delta, j, EndType::Polygon, 2.0))
}

/// Offset one ring whatever its orientation (Clipper grows positive rings and shrinks negative
/// ones; the ring is normalised first), with round corners.
pub fn offset_ring(pts: &[P], delta: f64) -> Polys {
    let n = pts.len();
    let a: f64 = (0..n).map(|i| pts[i].cross(pts[(i + 1) % n])).sum();
    let ring: Vec<P> = if a < 0.0 { pts.iter().rev().copied().collect() } else { pts.to_vec() };
    offset(Polys::ring(&ring), delta, Join::Round)
}

/// The area within `half_width` of an open polyline.
pub fn stroke(pts: &[P], half_width: f64, join: Join, end: End) -> Polys {
    let j = match join {
        Join::Round => JoinType::Round,
        Join::Square => JoinType::Square,
        Join::Miter => JoinType::Miter,
    };
    let e = match end {
        End::Round => EndType::Round,
        End::Butt => EndType::Butt,
    };
    Polys::from_paths(clipper2::inflate::<One>(Paths::new(vec![path(pts)]), half_width, j, e, 2.0))
}

/// Is `p` inside the set (even-odd over its rings, so holes count as outside)?
pub fn contains(a: &Polys, p: P) -> bool {
    a.0.iter().filter(|r| pt_in_poly(p, &to_pts(r))).count() % 2 == 1
}

/// Signed area of one ring (nm squared, positive for an outer ring).
pub fn ring_area(pts: &[P]) -> f64 {
    let n = pts.len();
    (0..n).map(|i| pts[i].x * pts[(i + 1) % n].y - pts[(i + 1) % n].x * pts[i].y).sum::<f64>() / 2.0
}

/// An outer ring with the holes inside it.
pub type Island = (Vec<P>, Vec<Vec<P>>);

/// Group outer rings with their holes (Clipper: outers positive area, holes negative).
pub fn islands(polys: &Polys) -> Vec<Island> {
    let mut outers: Vec<(&Path<One>, Vec<Vec<P>>)> = Vec::new();
    let mut holes: Vec<&Path<One>> = Vec::new();
    for p in polys.0.iter() {
        if ring_area_path(p) >= 0.0 {
            outers.push((p, Vec::new()));
        } else {
            holes.push(p);
        }
    }
    for h in holes {
        let hp = to_pts(h);
        let probe = hp[0];
        // Smallest outer containing the hole.
        let mut best: Option<(usize, f64)> = None;
        for (i, (o, _)) in outers.iter().enumerate() {
            if pt_in_poly(probe, &to_pts(o)) {
                let a = ring_area_path(o).abs();
                if best.is_none_or(|b| a < b.1) {
                    best = Some((i, a));
                }
            }
        }
        if let Some((i, _)) = best {
            outers[i].1.push(hp);
        }
    }
    outers.into_iter().map(|(o, h)| (to_pts(o), h)).collect()
}

/// Bridge each outline's holes into it (zero-width cuts), KiCad's "fractured" form.
pub fn fracture(polys: &Polys) -> Vec<Vec<P>> {
    let mut out = Vec::new();
    for (outer, holes) in islands(polys) {
        let mut ring = outer;
        let mut hs: Vec<Vec<P>> = holes;
        // Leftmost holes first so bridges never cross later holes.
        hs.sort_by(|a, b| {
            let ma = a.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
            let mb = b.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
            ma.total_cmp(&mb)
        });
        for h in hs {
            let (hi, hp) = h.iter().copied().enumerate().min_by(|a, b| a.1.x.total_cmp(&b.1.x)).unwrap();
            // Nearest ring edge hit by a ray going left from hp.
            let mut best: Option<(usize, f64)> = None;
            let n = ring.len();
            for i in 0..n {
                let (a, c) = (ring[i], ring[(i + 1) % n]);
                if (a.y > hp.y) == (c.y > hp.y) {
                    continue;
                }
                let x = a.x + (hp.y - a.y) * (c.x - a.x) / (c.y - a.y);
                if x <= hp.x && best.is_none_or(|b| x > b.1) {
                    best = Some((i, x));
                }
            }
            let Some((ei, x)) = best else { continue };
            let bridge = P::new(x, hp.y);
            let mut new = Vec::with_capacity(ring.len() + h.len() + 3);
            new.extend_from_slice(&ring[..=ei]);
            new.push(bridge);
            for k in 0..=h.len() {
                new.push(h[(hi + k) % h.len()]);
            }
            new.push(bridge);
            new.extend_from_slice(&ring[ei + 1..]);
            ring = new;
        }
        if ring.len() >= 3 {
            out.push(ring);
        }
    }
    out
}

/// Build a set from rings.
impl From<Vec<Vec<P>>> for Polys {
    fn from(v: Vec<Vec<P>>) -> Polys {
        Polys(v.iter().map(|r| path(r)).collect())
    }
}
