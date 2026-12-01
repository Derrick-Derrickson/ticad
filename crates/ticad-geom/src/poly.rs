//! Polygon booleans, offsetting and fracturing (Clipper2, integer nanometres).
//!
//! A [`Polys`] is a set of rings in nanometres. Clipper2 runs at scale one, so every vertex it
//! returns is an integer; operations are deterministic (same inputs, same vertex order).
//! Outer rings have positive area and holes negative, as Clipper produces them.

use crate::prim::{pt_in_poly, P};
use clipper2::{EndType, JoinType, One, Path, Paths};
use ticad_model::{Point, Rect};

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

/// Partition `polys` into `(intersecting, disjoint)` with respect to `r`, moving `Path`s directly.
pub fn partition_by_rect(polys: Polys, r: &Rect) -> (Polys, Polys) {
    let mut hit = Vec::new();
    let mut miss = Vec::new();
    for p in polys.0.into_iter() {
        let mut bb = Rect::EMPTY;
        for pt in p.iter() {
            bb.add_point(Point::new(pt.x() as i64, pt.y() as i64));
        }
        if bb.intersects(r) {
            hit.push(p);
        } else {
            miss.push(p);
        }
    }
    (Polys(hit), Polys(miss))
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
    struct Outer {
        pts: Vec<P>,
        area: f64,
        min_x: f64,
        max_x: f64,
        min_y: f64,
        max_y: f64,
        holes: Vec<Vec<P>>,
    }
    let mut outers: Vec<Outer> = Vec::new();
    let mut holes: Vec<&Path<One>> = Vec::new();
    for p in polys.0.iter() {
        let a = ring_area_path(p);
        if a >= 0.0 {
            let pts = to_pts(p);
            let (mut min_x, mut max_x, mut min_y, mut max_y) = (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
            for pt in &pts {
                min_x = min_x.min(pt.x);
                max_x = max_x.max(pt.x);
                min_y = min_y.min(pt.y);
                max_y = max_y.max(pt.y);
            }
            outers.push(Outer { pts, area: a.abs(), min_x, max_x, min_y, max_y, holes: Vec::new() });
        } else {
            holes.push(p);
        }
    }
    for h in holes {
        let hp = to_pts(h);
        let probe = hp[0];
        // Smallest outer containing the hole.
        let mut best: Option<(usize, f64)> = None;
        for (i, o) in outers.iter().enumerate() {
            if probe.x >= o.min_x && probe.x <= o.max_x && probe.y >= o.min_y && probe.y <= o.max_y && pt_in_poly(probe, &o.pts) {
                if best.is_none_or(|b| o.area < b.1) {
                    best = Some((i, o.area));
                }
            }
        }
        if let Some((i, _)) = best {
            outers[i].holes.push(hp);
        }
    }
    outers.into_iter().map(|o| (o.pts, o.holes)).collect()
}

/// Bridge one outer ring's holes into it (zero-width cuts), KiCad's "fractured" form.
pub fn fracture_island(outer: Vec<P>, mut hs: Vec<Vec<P>>) -> Option<Vec<P>> {
    if outer.len() < 3 {
        return None;
    }
    if hs.is_empty() {
        return Some(outer);
    }
    // Leftmost holes first so bridges never cross later holes.
    hs.sort_by(|a, b| {
        let ma = a.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
        let mb = b.iter().map(|p| p.x).fold(f64::INFINITY, f64::min);
        ma.total_cmp(&mb)
    });
    // Arena of ring vertices: `verts[i]` and `next[i]` form the current outer ring.
    let total_verts = outer.len() + hs.iter().map(|h| h.len() + 3).sum::<usize>();
    let mut verts: Vec<P> = Vec::with_capacity(total_verts);
    let mut next: Vec<usize> = Vec::with_capacity(total_verts);
    let (mut y_min, mut y_max) = (f64::INFINITY, f64::NEG_INFINITY);
    for &p in &outer {
        y_min = y_min.min(p.y);
        y_max = y_max.max(p.y);
        verts.push(p);
    }
    for h in &hs {
        for &p in h {
            y_min = y_min.min(p.y);
            y_max = y_max.max(p.y);
        }
    }
    let n0 = outer.len();
    for i in 0..n0 {
        next.push((i + 1) % n0);
    }
    const BUCKETS: usize = 1024;
    let span = (y_max - y_min).max(1.0);
    let bucket_of = |y: f64| -> usize { (((y - y_min) / span) * (BUCKETS - 1) as f64).clamp(0.0, (BUCKETS - 1) as f64) as usize };
    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); BUCKETS];
    let add_edge = |buckets: &mut [Vec<usize>], u: usize, a: P, c: P| {
        let b0 = bucket_of(a.y.min(c.y));
        let b1 = bucket_of(a.y.max(c.y));
        for b in &mut buckets[b0..=b1] {
            b.push(u);
        }
    };
    for i in 0..n0 {
        add_edge(&mut buckets, i, verts[i], verts[next[i]]);
    }

    for h in hs {
        let (hi, hp) = h.iter().copied().enumerate().min_by(|a, b| a.1.x.total_cmp(&b.1.x)).unwrap();
        // Nearest ring edge hit by a ray going left from hp.
        let mut best: Option<(usize, f64)> = None;
        for &u in &buckets[bucket_of(hp.y)] {
            let (a, c) = (verts[u], verts[next[u]]);
            if (a.y > hp.y) == (c.y > hp.y) {
                continue;
            }
            let x = a.x + (hp.y - a.y) * (c.x - a.x) / (c.y - a.y);
            if x <= hp.x && best.is_none_or(|b| x > b.1) {
                best = Some((u, x));
            }
        }
        let Some((ei, x)) = best else { continue };
        let bridge = P::new(x, hp.y);
        let after_ei = next[ei];
        let first_new = verts.len();
        verts.push(bridge);
        for k in 0..=h.len() {
            verts.push(h[(hi + k) % h.len()]);
        }
        verts.push(bridge);
        let last_new = verts.len() - 1;
        for idx in first_new..last_new {
            next.push(idx + 1);
        }
        next.push(after_ei);
        next[ei] = first_new;
        for idx in first_new..=last_new {
            add_edge(&mut buckets, idx, verts[idx], verts[next[idx]]);
        }
    }

    let mut ring = Vec::with_capacity(verts.len());
    let mut cur = 0;
    for _ in 0..verts.len() {
        ring.push(verts[cur]);
        cur = next[cur];
        if cur == 0 {
            break;
        }
    }
    (ring.len() >= 3).then_some(ring)
}

/// Bridge each outline's holes into it (zero-width cuts), KiCad's "fractured" form.
pub fn fracture(polys: &Polys) -> Vec<Vec<P>> {
    islands(polys).into_iter().filter_map(|(outer, holes)| fracture_island(outer, holes)).collect()
}

/// Build a set from rings.
impl From<Vec<Vec<P>>> for Polys {
    fn from(v: Vec<Vec<P>>) -> Polys {
        Polys(v.iter().map(|r| path(r)).collect())
    }
}
