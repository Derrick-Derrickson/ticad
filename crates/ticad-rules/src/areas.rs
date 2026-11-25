//! Rule areas as scopes: the membership of an item in each named area, and the areas at a point.
//!
//! Membership follows KiCad's area functions. `intersectsArea` holds when any part of the item
//! touches or lies in the area. `insideArea` and `enclosedByArea` hold only when the whole item
//! lies inside the area and touches no edge of it, so an item straddling the boundary intersects
//! the area but is not inside it. Holes of an area (further rings of its outline) are outside.
//!
//! The resolver computes the membership of each subject once per run (`Resolver::prime_areas`)
//! before a parallel fan-out; a lookup that misses the table computes the same answer on the spot.

use crate::scope::wild_eq;
use ticad_geom::prim::{gap, P};
use ticad_geom::Prim;
use ticad_model::*;

/// How an item relates to the zones named as one area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Membership {
    /// Some part of the item touches or lies in the area (`intersectsArea`).
    pub intersects: bool,
    /// The whole item lies inside the area (`insideArea`, `enclosedByArea`).
    pub inside: bool,
}

/// Membership of an item with geometry `prims` in the zones named `area` (wildcards allowed).
/// An item without geometry is in no area.
pub fn membership(b: &Board, area: &str, prims: &[Prim]) -> Membership {
    let mut m = Membership::default();
    if prims.is_empty() {
        return m;
    }
    for z in b.zones.iter().filter(|z| wild_eq(area, &z.name)) {
        let rings = rings_of(z);
        let polys: Vec<Prim> = rings.iter().map(|r| Prim::Poly { pts: r.clone() }).collect();
        m.intersects |= polys.iter().any(|poly| prims.iter().any(|p| gap(p, poly) <= 0.0));
        m.inside |= prims.iter().all(|p| enclosed(p, &rings));
    }
    m
}

/// The areas (zones) covering `p` on `layer`: the zone's layer set holds `layer` and `p` lies
/// inside its outline, holes excluded. A linear scan: boards have few areas.
pub trait BoardAreas {
    fn areas_at(&self, p: Point, layer: LayerId) -> Vec<&Zone>;
}

impl BoardAreas for Board {
    fn areas_at(&self, p: Point, layer: LayerId) -> Vec<&Zone> {
        let q = P::from(p);
        self.zones.iter().filter(|z| z.layers.contains(layer)).filter(|z| inside_rings(q, &rings_of(z))).collect()
    }
}

fn rings_of(z: &Zone) -> Vec<Vec<P>> {
    z.outline.iter().map(|r| r.iter().map(|p| P::from(*p)).collect()).collect()
}

/// Whether `p` lies wholly inside the rings and touches none of their edges.
fn enclosed(p: &Prim, rings: &[Vec<P>]) -> bool {
    let Some(q) = representative(p) else { return false };
    if !inside_rings(q, rings) {
        return false;
    }
    rings.iter().all(|ring| {
        let n = ring.len();
        (0..n).all(|i| gap(p, &Prim::Cap { a: ring[i], b: ring[(i + 1) % n], r: 0.0 }) > 0.0)
    })
}

/// One point of the item, to tell which side of the boundary it lies on.
fn representative(p: &Prim) -> Option<P> {
    match p {
        Prim::Cap { a, .. } => Some(*a),
        Prim::Poly { pts } => pts.first().copied(),
        Prim::Arc { c, rad, a0, .. } => Some(P::new(c.x + rad * a0.cos(), c.y + rad * a0.sin())),
    }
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
