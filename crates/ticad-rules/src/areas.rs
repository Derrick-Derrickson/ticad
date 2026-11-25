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
//! The geometry of each named area is built once (`shapes_named`) and shared by every subject.
//! A bounding-box reject skips the zones an item cannot reach. `Resolver::prime_areas` fills the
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
/// An item without geometry is in no area.
pub fn membership(b: &Board, area: &str, prims: &[Prim]) -> Membership {
    membership_in(&shapes_named(b, area), prims)
}

/// Membership of an item with geometry `prims` in the given area shapes.
pub fn membership_in(shapes: &[AreaShape], prims: &[Prim]) -> Membership {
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

/// The areas (zones) covering `p` on `layer`: the zone's layer set holds `layer` and `p` lies
/// inside its outline, holes excluded. A linear scan with a bounding-box reject: boards have few
/// areas.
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
                let s = shape_of(z);
                q.x >= s.lo.x && q.x <= s.hi.x && q.y >= s.lo.y && q.y <= s.hi.y && inside_rings(q, &s.rings)
            })
            .collect()
    }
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
