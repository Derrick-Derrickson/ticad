//! Rule areas as scopes: the membership of an item in each named area, and the areas at a point.
//!
//! Membership follows KiCad's area functions (pcbexpr_functions.cpp). `intersectsArea` holds when
//! some part of the item lies in the area; an item that only touches an edge from outside does not
//! count. `enclosedByArea` holds when the whole item lies in the area's closed outline, so an item
//! touching an edge from inside is enclosed. An item straddling the boundary intersects the area
//! but is not enclosed. `insideArea` is KiCad's deprecated alias of `intersectsArea` (see scope.rs).
//! Holes of an area (further rings of its outline) are outside.
//!
//! Layers: a zone answers only for the layers of its layer set. A test with a context layer asks
//! that layer alone (KiCad's commonLayers check); without a context layer, any layer of a matching
//! zone counts. The membership record keeps one bit set per answer, so one table serves every layer.
//!
//! Known limit: `ticad_geom` reports zero gap both for a polygon item that touches an edge and for
//! one that crosses it, so for polygon items only the vertices decide. Capsules and arcs are exact.
//!
//! The geometry of every zone is built once in an `AreaIndex`, a grid over the areas' bounding
//! boxes, shared by every subject; queries read only the cells they touch. `Resolver::prime_areas` fills the
//! membership table once per board version before a parallel fan-out.

use crate::scope::wild_eq;
use ticad_geom::prim::{gap, P};
use ticad_geom::Prim;
use ticad_model::*;

/// Gap, in nanometres, below which an item counts as penetrating an edge. Absorbs rounding only.
const TOL: f64 = 1.0;

/// How an item relates to the zones named as one area, per layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Membership {
    /// Layers on which some part of the item lies in the area (`intersectsArea`, `insideArea`).
    pub intersects: LayerSet,
    /// Layers on which the whole item lies in the area (`enclosedByArea`).
    pub enclosed: LayerSet,
}

impl Membership {
    /// Whether the item intersects the area on `layer`; any layer of the area when `None`.
    pub fn intersects_on(&self, layer: Option<LayerId>) -> bool {
        on_layer(self.intersects, layer)
    }

    /// Whether the whole item lies in the area on `layer`; any layer of the area when `None`.
    pub fn enclosed_on(&self, layer: Option<LayerId>) -> bool {
        on_layer(self.enclosed, layer)
    }
}

fn on_layer(s: LayerSet, layer: Option<LayerId>) -> bool {
    match layer {
        Some(l) => s.contains(l),
        None => !s.is_empty(),
    }
}

/// The geometry of one zone of a named area: its layers, its bounding box and its rings.
pub struct AreaShape {
    layers: LayerSet,
    lo: P,
    hi: P,
    rings: Vec<Vec<P>>,
}

fn shape_of(z: &Zone) -> AreaShape {
    let rings: Vec<Vec<P>> = z.outline.iter().map(|r| r.iter().map(|p| P::from(*p)).collect()).collect();
    let mut lo = P::new(f64::INFINITY, f64::INFINITY);
    let mut hi = P::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
    for p in rings.iter().flatten() {
        lo = P::new(lo.x.min(p.x), lo.y.min(p.y));
        hi = P::new(hi.x.max(p.x), hi.y.max(p.y));
    }
    AreaShape { layers: z.layers, lo, hi, rings }
}

/// The shapes of the zones named `area` (wildcards allowed). Build once per name and reuse.
pub fn shapes_named(b: &Board, area: &str) -> Vec<AreaShape> {
    b.zones.iter().filter(|z| wild_eq(area, &z.name)).map(shape_of).collect()
}

/// Membership of an item with geometry `prims` in the zones named `area` (wildcards allowed).
/// An item without geometry is in no area. Builds the shapes of the name on each call; a caller
/// asking about many items builds an [`AreaIndex`] once instead.
pub fn membership(b: &Board, area: &str, prims: &[Prim]) -> Membership {
    membership_in(&shapes_named(b, area), prims)
}

/// Membership of an item with geometry `prims` in the given area shapes.
pub fn membership_in(shapes: &[AreaShape], prims: &[Prim]) -> Membership {
    membership_of(shapes.iter(), prims)
}

fn membership_of<'a>(shapes: impl Iterator<Item = &'a AreaShape>, prims: &[Prim]) -> Membership {
    let mut m = Membership::default();
    if prims.is_empty() {
        return m;
    }
    let bounds: Vec<(P, P)> = prims.iter().map(bounds).collect();
    for s in shapes {
        let mut hit = false;
        let mut all = true;
        for (p, (lo, hi)) in prims.iter().zip(&bounds) {
            if !overlaps(*lo, *hi, s.lo, s.hi) {
                all = false;
                continue;
            }
            let (any, whole) = relate(p, &s.rings);
            hit |= any;
            all &= whole;
        }
        if hit {
            m.intersects.0 |= s.layers.0;
        }
        if all {
            m.enclosed.0 |= s.layers.0;
        }
    }
    m
}

/// Number of grid cells along the longer side of the board's areas.
const GRID: f64 = 32.0;

/// The spatial index of the board's areas: every zone's shape is built once and listed in each
/// cell of a uniform grid its bounding box overlaps. Point and item queries read only the cells
/// they touch, so a query costs the zones near it, not every zone of the board. Immutable once
/// built, so one index serves a parallel fan-out.
pub struct AreaIndex {
    entries: Vec<(usize, AreaShape)>,
    origin: P,
    cell: P,
    nx: usize,
    ny: usize,
    cells: Vec<Vec<u32>>,
}

impl AreaIndex {
    /// Indexes every zone of `b` that has an outline.
    pub fn new(b: &Board) -> AreaIndex {
        let entries: Vec<(usize, AreaShape)> =
            b.zones.iter().enumerate().map(|(i, z)| (i, shape_of(z))).filter(|(_, s)| s.lo.x <= s.hi.x).collect();
        let mut lo = P::new(f64::INFINITY, f64::INFINITY);
        let mut hi = P::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
        for (_, s) in &entries {
            lo = P::new(lo.x.min(s.lo.x), lo.y.min(s.lo.y));
            hi = P::new(hi.x.max(s.hi.x), hi.y.max(s.hi.y));
        }
        if entries.is_empty() {
            return AreaIndex { entries, origin: P::new(0.0, 0.0), cell: P::new(1.0, 1.0), nx: 0, ny: 0, cells: Vec::new() };
        }
        let side = ((hi.x - lo.x).max(hi.y - lo.y) / GRID).max(1.0);
        let nx = (((hi.x - lo.x) / side).floor() as usize) + 1;
        let ny = (((hi.y - lo.y) / side).floor() as usize) + 1;
        let mut ix = AreaIndex { entries, origin: lo, cell: P::new(side, side), nx, ny, cells: vec![Vec::new(); nx * ny] };
        for i in 0..ix.entries.len() {
            let (x0, y0, x1, y1) = ix.span(ix.entries[i].1.lo, ix.entries[i].1.hi);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    ix.cells[y * nx + x].push(i as u32);
                }
            }
        }
        ix
    }

    /// The inclusive cell range a box covers, clamped to the grid.
    fn span(&self, lo: P, hi: P) -> (usize, usize, usize, usize) {
        let cx = |v: f64, o: f64, c: f64, n: usize| (((v - o) / c).floor().max(0.0) as usize).min(n - 1);
        (
            cx(lo.x, self.origin.x, self.cell.x, self.nx),
            cx(lo.y, self.origin.y, self.cell.y, self.ny),
            cx(hi.x, self.origin.x, self.cell.x, self.nx),
            cx(hi.y, self.origin.y, self.cell.y, self.ny),
        )
    }

    /// Entries whose cells the box overlaps, each once, in entry order.
    fn candidates(&self, lo: P, hi: P) -> Vec<usize> {
        if self.entries.is_empty() {
            return Vec::new();
        }
        let (x0, y0, x1, y1) = self.span(lo, hi);
        let mut out: Vec<usize> = Vec::new();
        for y in y0..=y1 {
            for x in x0..=x1 {
                out.extend(self.cells[y * self.nx + x].iter().map(|&i| i as usize));
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Membership of an item with geometry `prims` in the zones named `area` (wildcards allowed).
    pub fn membership(&self, b: &Board, area: &str, prims: &[Prim]) -> Membership {
        if prims.is_empty() {
            return Membership::default();
        }
        let (mut lo, mut hi) = (P::new(f64::INFINITY, f64::INFINITY), P::new(f64::NEG_INFINITY, f64::NEG_INFINITY));
        for (l, h) in prims.iter().map(bounds) {
            lo = P::new(lo.x.min(l.x), lo.y.min(l.y));
            hi = P::new(hi.x.max(h.x), hi.y.max(h.y));
        }
        let near = self.candidates(lo, hi);
        membership_of(near.into_iter().map(|i| &self.entries[i]).filter(|(z, _)| wild_eq(area, &b.zones[*z].name)).map(|(_, s)| s), prims)
    }

    /// The areas covering `p` on `layer`, in zone order: the zone's layer set holds `layer` and
    /// `p` lies inside its outline, holes excluded.
    pub fn areas_at<'b>(&self, b: &'b Board, p: Point, layer: LayerId) -> Vec<&'b Zone> {
        let q = P::from(p);
        self.candidates(q, q)
            .into_iter()
            .filter(|&i| {
                let s = &self.entries[i].1;
                s.layers.contains(layer) && contains(s.lo, s.hi, q) && inside_rings(q, &s.rings)
            })
            .map(|i| &b.zones[self.entries[i].0])
            .collect()
    }
}

/// The areas (zones) covering `p` on `layer`: the zone's layer set holds `layer` and `p` lies
/// inside its outline, holes excluded. For one-off queries: each zone is rejected by its bounding
/// box, computed without building rings. A caller with many queries builds an [`AreaIndex`].
pub trait BoardAreas {
    fn areas_at(&self, p: Point, layer: LayerId) -> Vec<&Zone>;
}

impl BoardAreas for Board {
    fn areas_at(&self, p: Point, layer: LayerId) -> Vec<&Zone> {
        let q = P::from(p);
        self.zones
            .iter()
            .filter(|z| z.layers.contains(layer))
            .filter(|z| {
                let pts = || z.outline.iter().flatten();
                let (x0, x1) = pts().fold((i64::MAX, i64::MIN), |(a, b), v| (a.min(v.x), b.max(v.x)));
                let (y0, y1) = pts().fold((i64::MAX, i64::MIN), |(a, b), v| (a.min(v.y), b.max(v.y)));
                if q.x < x0 as f64 || q.x > x1 as f64 || q.y < y0 as f64 || q.y > y1 as f64 {
                    return false;
                }
                let rings: Vec<Vec<P>> = z.outline.iter().map(|r| r.iter().map(|v| P::from(*v)).collect()).collect();
                inside_rings(q, &rings)
            })
            .collect()
    }
}

fn contains(lo: P, hi: P, q: P) -> bool {
    q.x >= lo.x && q.x <= hi.x && q.y >= lo.y && q.y <= hi.y
}

/// The outline of footprint `fp`'s courtyard on `side` (graphics are held in board coordinates), as one polygon item
/// per ring: the geometry of the footprint as a component subject. Membership of a polygon item
/// is decided by its vertices. Empty when the footprint has no closed courtyard on `side`.
pub fn courtyard_prims(fp: &Footprint, side: LayerId) -> Vec<Prim> {
    let Some(poly) = fp.courtyard(side) else { return Vec::new() };
    poly.rings
        .iter()
        .map(|r| Prim::Poly { pts: r.iter().map(|p| P::from(*p)).collect() })
        .collect()
}

/// Whether an item with bounds (`lo`, `hi`) can reach a shape with bounds (`slo`, `shi`).
fn overlaps(lo: P, hi: P, slo: P, shi: P) -> bool {
    lo.x <= shi.x && hi.x >= slo.x && lo.y <= shi.y && hi.y >= slo.y
}

/// The bounding box of an item, conservative for arcs.
fn bounds(p: &Prim) -> (P, P) {
    match p {
        Prim::Cap { a, b, r } => (P::new(a.x.min(b.x) - r, a.y.min(b.y) - r), P::new(a.x.max(b.x) + r, a.y.max(b.y) + r)),
        Prim::Poly { pts } => {
            let mut lo = P::new(f64::INFINITY, f64::INFINITY);
            let mut hi = P::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
            for q in pts {
                lo = P::new(lo.x.min(q.x), lo.y.min(q.y));
                hi = P::new(hi.x.max(q.x), hi.y.max(q.y));
            }
            (lo, hi)
        }
        Prim::Arc { c, rad, w, .. } => {
            let e = rad + w;
            (P::new(c.x - e, c.y - e), P::new(c.x + e, c.y + e))
        }
    }
}

/// The points of an item that decide which side of the boundary it lies on.
fn points(p: &Prim) -> Vec<P> {
    match p {
        Prim::Cap { a, b, .. } => vec![*a, *b],
        Prim::Poly { pts } => pts.clone(),
        Prim::Arc { c, rad, a0, .. } => vec![P::new(c.x + rad * a0.cos(), c.y + rad * a0.sin())],
    }
}

/// For one item against the rings of one zone: (some part of it lies in the zone, all of it does).
/// Penetration: the item's body crosses an edge of a ring, so it lies on both sides of that edge.
/// Touching an edge from either side is not penetration.
fn relate(p: &Prim, rings: &[Vec<P>]) -> (bool, bool) {
    let pts = points(p);
    if pts.is_empty() {
        return (false, false);
    }
    let any_in = pts.iter().any(|q| inside_rings(*q, rings));
    let all_in = pts.iter().all(|q| inside_rings(*q, rings));
    let penetrates = rings.iter().any(|ring| {
        let n = ring.len();
        (0..n).any(|i| gap(p, &Prim::Cap { a: ring[i], b: ring[(i + 1) % n], r: 0.0 }) < -TOL)
    });
    (any_in || penetrates, all_in && !penetrates)
}

/// Even-odd test over all rings: inside the outline and outside its holes.
fn inside_rings(q: P, rings: &[Vec<P>]) -> bool {
    let mut inside = false;
    for ring in rings {
        let n = ring.len();
        for i in 0..n {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            if (a.y > q.y) != (b.y > q.y) && q.x < a.x + (q.y - a.y) * (b.x - a.x) / (b.y - a.y) {
                inside = !inside;
            }
        }
    }
    inside
}
