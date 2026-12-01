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

/// Union of `a` (inside `ra`) and `b` (inside `rb`) where `ra` and `rb` are adjacent rectangles
/// sharing a single axis-aligned seam. Cancels opposite collinear edges on the seam directly
/// instead of running a full Clipper2 sweep over thousands of off-seam vertices (T1.158).
pub fn union_seam(a: Polys, b: Polys, ra: &Rect, rb: &Rect) -> Polys {
    #[derive(Clone, Copy)]
    enum Seam {
        Horiz(i64),
        Vert(i64),
    }
    let seam = if ra.max.y == rb.min.y || rb.max.y == ra.min.y {
        Some(Seam::Horiz(if ra.max.y == rb.min.y { ra.max.y } else { rb.max.y }))
    } else if ra.max.x == rb.min.x || rb.max.x == ra.min.x {
        Some(Seam::Vert(if ra.max.x == rb.min.x { ra.max.x } else { rb.max.x }))
    } else {
        None
    };
    let (hit_a, miss_a) = partition_by_rect(a, &rb.inflate(1));
    let (hit_b, miss_b) = partition_by_rect(b, &ra.inflate(1));
    let total_verts: usize = hit_a.0.iter().chain(hit_b.0.iter()).map(|p| p.len()).sum();
    let Some(seam) = seam.filter(|_| total_verts > 2000 && !hit_a.is_empty() && !hit_b.is_empty()) else {
        let mut touching = hit_a;
        touching.extend(hit_b);
        let mut res = union_all(touching);
        res.extend(miss_a);
        res.extend(miss_b);
        return res;
    };
    let mut res = match seam {
        Seam::Horiz(y) => seam_stitch(hit_a, hit_b, y, false),
        Seam::Vert(x) => seam_stitch(hit_a, hit_b, x, true),
    };
    res.extend(miss_a);
    res.extend(miss_b);
    res
}

/// Stitches `a` and `b` along a shared horizontal seam `y = coord` (or vertical `x = coord` when
/// `rotate` is true, using the orientation-preserving 90-degree rotation `(x, y) -> (-y, x)`).
fn seam_stitch(a: Polys, b: Polys, coord: i64, rotate: bool) -> Polys {
    use std::collections::{BTreeMap, HashMap};
    let to_pt = |q: &clipper2::Point<One>| -> (i64, i64) {
        let (x, y) = (q.x() as i64, q.y() as i64);
        if rotate { (-y, x) } else { (x, y) }
    };
    let from_pt = |(x, y): (i64, i64)| -> P {
        if rotate { P::new(y as f64, (-x) as f64) } else { P::new(x as f64, y as f64) }
    };

    let mut seam_edges: Vec<((i64, i64), (i64, i64))> = Vec::new();
    let mut other_edges: Vec<((i64, i64), (i64, i64))> = Vec::new();
    let mut xs: Vec<i64> = Vec::new();

    for path in a.0.iter().chain(b.0.iter()) {
        let n = path.len();
        if n < 3 {
            continue;
        }
        let pts: Vec<(i64, i64)> = path.iter().map(to_pt).collect();
        for i in 0..n {
            let p0 = pts[i];
            let p1 = pts[(i + 1) % n];
            if p0 == p1 {
                continue;
            }
            if p0.1 == coord && p1.1 == coord {
                seam_edges.push((p0, p1));
                xs.push(p0.0);
                xs.push(p1.0);
            } else {
                if p0.1 == coord {
                    xs.push(p0.0);
                }
                if p1.1 == coord {
                    xs.push(p1.0);
                }
                other_edges.push((p0, p1));
            }
        }
    }

    xs.sort_unstable();
    xs.dedup();

    // Ordered: the seam edges are pushed in x order, so the ring walk below (whose ties go to the
    // first candidate edge) does not depend on hash order (ARCH_CORE_009).
    let mut counts: BTreeMap<(i64, i64), i32> = BTreeMap::new();
    for (p0, p1) in seam_edges {
        let (x_lo, x_hi, dir) = if p0.0 < p1.0 { (p0.0, p1.0, 1) } else { (p1.0, p0.0, -1) };
        let i0 = xs.binary_search(&x_lo).expect("seam endpoint in xs");
        let i1 = xs.binary_search(&x_hi).expect("seam endpoint in xs");
        for k in i0..i1 {
            *counts.entry((xs[k], xs[k + 1])).or_insert(0) += dir;
        }
    }

    let mut edges: Vec<((i64, i64), (i64, i64))> = other_edges;
    for ((x0, x1), c) in counts {
        if c > 0 {
            for _ in 0..c {
                edges.push(((x0, coord), (x1, coord)));
            }
        } else if c < 0 {
            for _ in 0..-c {
                edges.push(((x1, coord), (x0, coord)));
            }
        }
    }

    // Lookups only: each vertex's candidate list is in edge order.
    let mut adj: HashMap<(i64, i64), Vec<usize>> = HashMap::with_capacity(edges.len());
    for (idx, &(p0, _)) in edges.iter().enumerate() {
        adj.entry(p0).or_default().push(idx);
    }
    let mut used = vec![false; edges.len()];
    let mut rings: Vec<Path<One>> = Vec::new();

    let cw_rank = |rx: i128, ry: i128, dx: i128, dy: i128| -> (u8, i128, i128) {
        let cross = rx * dy - ry * dx;
        let dot = rx * dx + ry * dy;
        let bucket = if cross < 0 {
            0
        } else if cross == 0 && dot < 0 {
            1
        } else if cross > 0 {
            2
        } else {
            3
        };
        (bucket, dx, dy)
    };

    for start_idx in 0..edges.len() {
        if used[start_idx] {
            continue;
        }
        let mut ring: Vec<(i64, i64)> = Vec::new();
        let mut cur_idx = start_idx;
        loop {
            used[cur_idx] = true;
            let (p0, p1) = edges[cur_idx];
            ring.push(p0);
            if p1 == edges[start_idx].0 {
                break;
            }
            let Some(cands) = adj.get(&p1) else { break };
            let rx = (p0.0 - p1.0) as i128;
            let ry = (p0.1 - p1.1) as i128;
            let mut best: Option<usize> = None;
            let mut best_rank: Option<(u8, i128, i128)> = None;
            for &ni in cands {
                if used[ni] {
                    continue;
                }
                let q = edges[ni].1;
                let dx = (q.0 - p1.0) as i128;
                let dy = (q.1 - p1.1) as i128;
                let r = cw_rank(rx, ry, dx, dy);
                let better = match best_rank {
                    None => true,
                    Some(br) => {
                        if r.0 != br.0 {
                            r.0 < br.0
                        } else {
                            // Within the same half-plane, `r` is more CW than `br` when `r x br < 0`.
                            r.1 * br.2 - r.2 * br.1 < 0
                        }
                    }
                };
                if better {
                    best = Some(ni);
                    best_rank = Some(r);
                }
            }
            let Some(next_idx) = best else { break };
            cur_idx = next_idx;
        }
        // Collapse collinear intermediate vertices on the seam.
        let mut cleaned: Vec<(i64, i64)> = Vec::with_capacity(ring.len());
        let m = ring.len();
        for i in 0..m {
            let prev = ring[(i + m - 1) % m];
            let curr = ring[i];
            let next = ring[(i + 1) % m];
            if prev.1 == coord && curr.1 == coord && next.1 == coord && (curr.0 - prev.0).signum() == (next.0 - curr.0).signum() {
                continue;
            }
            cleaned.push(curr);
        }
        if cleaned.len() >= 3 {
            let pts: Vec<P> = cleaned.into_iter().map(from_pt).collect();
            rings.push(path(&pts));
        }
    }
    Polys(rings)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn rect_poly(x0: i64, y0: i64, x1: i64, y1: i64) -> Polys {
        Polys::ring(&[P::new(x0 as f64, y0 as f64), P::new(x1 as f64, y0 as f64), P::new(x1 as f64, y1 as f64), P::new(x0 as f64, y1 as f64)])
    }

    fn total_area(p: &Polys) -> f64 {
        p.0.iter().map(ring_area_path).sum()
    }

    #[test]
    fn seam_stitch_matches_union_all() {
        // Horizontal seam at y = 100 with a hole straddling the seam and a pinch corner.
        let a = difference(
            rect_poly(0, 0, 200, 100),
            rect_poly(50, 80, 100, 100),
            Rule::NonZero,
        );
        let b = difference(
            rect_poly(0, 100, 200, 200),
            rect_poly(50, 100, 100, 120),
            Rule::NonZero,
        );
        let mut both = a.clone();
        both.extend(b.clone());
        let expected = union_all(both);
        let got = seam_stitch(a, b, 100, false);
        assert!((total_area(&got) - total_area(&expected)).abs() < 1e-6, "horiz area mismatch");
        assert_eq!(got.0.len(), expected.0.len(), "horiz ring count mismatch");

        // Vertical seam at x = 100 with partial overlap and corner touch.
        let va = rect_poly(0, 0, 100, 150);
        let vb = union(rect_poly(100, 50, 200, 200), rect_poly(100, 0, 150, 50), Rule::NonZero);
        let vb_diff = difference(vb, rect_poly(100, 20, 120, 40), Rule::NonZero);
        let mut vboth = va.clone();
        vboth.extend(vb_diff.clone());
        let vexpected = union_all(vboth);
        let vgot = seam_stitch(va, vb_diff, 100, true);
        assert!((total_area(&vgot) - total_area(&vexpected)).abs() < 1e-6, "vert area mismatch");
        assert_eq!(vgot.0.len(), vexpected.0.len(), "vert ring count mismatch");
    }

    // T1.158 review: the seam edges came from a HashMap in hash order (a new random seed per
    // map), and the ring walk takes the first of tied candidates. The edges are now in x order;
    // this guards that repeated stitches give the same rings.
    #[test]
    fn seam_stitch_output_does_not_depend_on_hash_order() {
        // Twenty separate bars crossing the seam at y = 100: twenty seam spans, many rings.
        let (mut a, mut b) = (Polys::new(), Polys::new());
        for i in 0..20 {
            let x = i * 30;
            a.extend(rect_poly(x, 0, x + 20, 100));
            b.extend(rect_poly(x, 100, x + 20, 200));
            b.extend(rect_poly(x + 5, 150, x + 15, 160));
        }
        let rings = |p: Polys| p.rings();
        let first = rings(seam_stitch(a.clone(), b.clone(), 100, false));
        assert_eq!(first.len(), 40);
        for _ in 0..20 {
            assert_eq!(rings(seam_stitch(a.clone(), b.clone(), 100, false)), first);
        }
    }

    /// Each ring without repeated or collinear vertices, starting at its least vertex; the rings
    /// sorted. Two sets with the same normal form are the same rings.
    fn normal_rings(p: &Polys) -> Vec<Vec<(i64, i64)>> {
        let mut out: Vec<Vec<(i64, i64)>> = Vec::new();
        for r in p.rings() {
            let mut v: Vec<(i64, i64)> = r.iter().map(|q| (q.x as i64, q.y as i64)).collect();
            v.dedup();
            while v.len() > 1 && v.first() == v.last() {
                v.pop();
            }
            loop {
                let n = v.len();
                let drop = (0..n).find(|&i| {
                    let (a, b, c) = (v[(i + n - 1) % n], v[i], v[(i + 1) % n]);
                    (b.0 - a.0) as i128 * (c.1 - b.1) as i128 - (b.1 - a.1) as i128 * (c.0 - b.0) as i128 == 0
                });
                match drop {
                    Some(i) if n > 3 => {
                        v.remove(i);
                    }
                    _ => break,
                }
            }
            let start = (0..v.len()).min_by_key(|&i| v[i]).unwrap_or(0);
            v.rotate_left(start);
            out.push(v);
        }
        out.sort();
        out
    }

    // T1.158 review: above 2000 seam vertices `union_seam` stitches along the seam instead of
    // calling Clipper. A fill-like region (a plate less 120 circles across the seam, some with a
    // vertex on it, and 120 away from it) cut at the seam must stitch back to the same rings and
    // area as `union_all`, for a horizontal and a vertical seam.
    #[test]
    fn union_seam_matches_union_all_above_2000_seam_vertices() {
        let circle = |cx: i64, cy: i64, r: f64| -> Vec<P> {
            (0..32).map(|k| {
                let a = k as f64 * std::f64::consts::TAU / 32.0;
                P::new((cx as f64 + r * a.cos()).round(), (cy as f64 + r * a.sin()).round())
            }).collect()
        };
        let seam = 5_000_000;
        let mut holes = Polys::new();
        for i in 0..120 {
            let x = 100_000 + i * 160_000;
            // Centres on the seam (vertices at angle 0 and 180 lie on it) and a little off it.
            let dy = [0, 20_000, -30_000][(i % 3) as usize];
            holes.push_ring(&circle(x, seam + dy, 60_000.0));
            holes.push_ring(&circle(x + 80_000, seam + 600_000, 50_000.0));
        }
        let plate = rect_poly(0, 0, 19_400_000, 2 * seam);
        let region = difference(plate, union_all(holes), Rule::NonZero);
        let swap = |p: &Polys| Polys::from(p.rings().into_iter().map(|r| r.into_iter().rev().map(|q| P::new(q.y, q.x)).collect()).collect::<Vec<_>>());
        for vertical in [false, true] {
            let region = if vertical { swap(&region) } else { region.clone() };
            let (ra, rb) = if vertical {
                (Rect { min: Point::new(0, 0), max: Point::new(seam, 19_400_000) }, Rect { min: Point::new(seam, 0), max: Point::new(2 * seam, 19_400_000) })
            } else {
                (Rect { min: Point::new(0, 0), max: Point::new(19_400_000, seam) }, Rect { min: Point::new(0, seam), max: Point::new(19_400_000, 2 * seam) })
            };
            let clip = |r: &Rect| intersection(region.clone(), rect_poly(r.min.x, r.min.y, r.max.x, r.max.y), Rule::NonZero);
            let (a, b) = (clip(&ra), clip(&rb));
            let seam_verts: usize = a.0.iter().chain(b.0.iter()).map(|p| p.len()).sum();
            assert!(seam_verts > 2000, "the stitch must be used: {seam_verts} vertices");
            let mut both = a.clone();
            both.extend(b.clone());
            let expected = union_all(both);
            let got = union_seam(a, b, &ra, &rb);
            assert!((total_area(&got) - total_area(&expected)).abs() < 1e-6, "vertical {vertical}: area {} vs {}", total_area(&got), total_area(&expected));
            assert_eq!(normal_rings(&got), normal_rings(&expected), "vertical {vertical}");
        }
    }
}
