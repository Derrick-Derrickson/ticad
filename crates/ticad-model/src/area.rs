//! Named area (rule area, room) and the rule areas of the board: keep-outs that forbid chosen
//! object types on chosen layers, and keep-in areas that restrict placement or routing.
//!
//! Keep-outs are zones flagged as keep-outs (`Zone::keepout`); [`RuleArea::from_zone`] reads
//! them as the general form. Keep-ins are stored on the board (`Board::keep_ins`).

use crate::board::Zone;
use crate::layer::{LayerId, LayerSet};
use crate::units::Point;

/// Named area (rule area, room). Empty for now; later tasks add the fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Area {
    pub uuid: String,
}

/// What an object is, for the purpose of a rule area's `forbids` and `keep_in`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ObjectKind {
    Track,
    Via,
    Pad,
    Zone,
    Footprint,
}

/// The object types a rule area forbids.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Forbids {
    pub track: bool,
    pub via: bool,
    pub pad: bool,
    pub zone: bool,
    pub footprint: bool,
}

impl Forbids {
    pub fn forbids(&self, kind: ObjectKind) -> bool {
        match kind {
            ObjectKind::Track => self.track,
            ObjectKind::Via => self.via,
            ObjectKind::Pad => self.pad,
            ObjectKind::Zone => self.zone,
            ObjectKind::Footprint => self.footprint,
        }
    }
}

/// A keep-in area: placement of footprints, or routing of tracks and vias, must stay inside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeepIn {
    Placement,
    Routing,
}

/// A rule area: an outline on some layers that forbids chosen object types and/or keeps
/// placement or routing inside it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RuleArea {
    pub name: String,
    /// Outline rings: the first is the boundary, the others are holes.
    pub outline: Vec<Vec<Point>>,
    pub layers: LayerSet,
    pub forbids: Forbids,
    pub keep_in: Option<KeepIn>,
}

impl RuleArea {
    /// The keep-out a zone flagged as keep-out stands for; `None` for a copper zone.
    pub fn from_zone(z: &Zone) -> Option<RuleArea> {
        let k = z.keepout.as_ref()?;
        Some(RuleArea {
            name: z.name.clone(),
            outline: z.outline.clone(),
            layers: z.layers,
            forbids: Forbids {
                track: k.tracks,
                via: k.vias,
                pad: k.pads,
                zone: k.copperpour,
                footprint: k.footprints,
            },
            keep_in: None,
        })
    }

    /// Whether an object of `kind` whose geometry is `shape` (a polygon, or a single point)
    /// may sit on `layer`. A keep-out forbids the object when it overlaps the outline; a
    /// keep-in requires the shape to lie inside it. Layers the area does not cover permit
    /// everything.
    pub fn permits(&self, kind: ObjectKind, shape: &[Point], layer: LayerId) -> bool {
        if !self.layers.contains(layer) {
            return true;
        }
        if self.forbids.forbids(kind) && overlaps(&self.outline, shape) {
            return false;
        }
        let restricted = matches!(
            (self.keep_in, kind),
            (Some(KeepIn::Placement), ObjectKind::Footprint)
                | (Some(KeepIn::Routing), ObjectKind::Track | ObjectKind::Via)
        );
        !restricted || within(&self.outline, shape)
    }
}

// Integer geometry in i128, so coordinates in nanometres cannot overflow the products.

type P = (i128, i128);

fn q(p: Point) -> P {
    (p.x as i128, p.y as i128)
}

fn cross(o: P, a: P, b: P) -> i128 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

/// `p` lies on the closed segment `a`-`b`.
fn on_segment(p: P, a: P, b: P) -> bool {
    cross(a, b, p) == 0
        && p.0 >= a.0.min(b.0)
        && p.0 <= a.0.max(b.0)
        && p.1 >= a.1.min(b.1)
        && p.1 <= a.1.max(b.1)
}

/// Closed segments `a`-`b` and `c`-`d` share a point.
fn segments_touch(a: P, b: P, c: P, d: P) -> bool {
    let (o1, o2) = (cross(a, b, c).signum(), cross(a, b, d).signum());
    let (o3, o4) = (cross(c, d, a).signum(), cross(c, d, b).signum());
    if o1 * o2 < 0 && o3 * o4 < 0 {
        return true;
    }
    on_segment(c, a, b) || on_segment(d, a, b) || on_segment(a, c, d) || on_segment(b, c, d)
}

/// Segments cross at a point interior to both (no touching at the ends).
fn segments_cross(a: P, b: P, c: P, d: P) -> bool {
    let (o1, o2) = (cross(a, b, c).signum(), cross(a, b, d).signum());
    let (o3, o4) = (cross(c, d, a).signum(), cross(c, d, b).signum());
    o1 * o2 < 0 && o3 * o4 < 0
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Side {
    Outside,
    Boundary,
    Inside,
}

/// Position of `p` against one closed ring (even-odd rule).
fn ring_side(p: P, ring: &[P]) -> Side {
    let n = ring.len();
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        if on_segment(p, a, b) {
            return Side::Boundary;
        }
        if (a.1 > p.1) != (b.1 > p.1) {
            // p.x < x of the edge at p.y, written without division.
            let lhs = (p.0 - a.0) * (b.1 - a.1);
            let rhs = (p.1 - a.1) * (b.0 - a.0);
            if (b.1 > a.1 && lhs < rhs) || (b.1 < a.1 && lhs > rhs) {
                inside = !inside;
            }
        }
    }
    if inside {
        Side::Inside
    } else {
        Side::Outside
    }
}

/// The region bounded by the first ring, minus the holes; boundary points count as inside.
fn region_side(p: P, rings: &[Vec<P>]) -> Side {
    let Some((outer, holes)) = rings.split_first() else { return Side::Outside };
    match ring_side(p, outer) {
        Side::Outside => Side::Outside,
        Side::Boundary => Side::Boundary,
        Side::Inside => {
            for h in holes {
                match ring_side(p, h) {
                    Side::Inside => return Side::Outside,
                    Side::Boundary => return Side::Boundary,
                    Side::Outside => {}
                }
            }
            Side::Inside
        }
    }
}

fn to_rings(outline: &[Vec<Point>]) -> Vec<Vec<P>> {
    outline.iter().map(|r| r.iter().map(|&p| q(p)).collect()).collect()
}

/// Every edge (a closed loop; a single point gives one degenerate edge).
fn edges(ring: &[P]) -> impl Iterator<Item = (P, P)> + '_ {
    (0..ring.len()).map(move |i| (ring[i], ring[(i + 1) % ring.len()]))
}

/// A shape overlaps the region: one of its points is inside, or an edge touches the outline.
fn overlaps(outline: &[Vec<Point>], shape: &[Point]) -> bool {
    let rings = to_rings(outline);
    let s: Vec<P> = shape.iter().map(|&p| q(p)).collect();
    if s.is_empty() || rings.is_empty() {
        return false;
    }
    if s.iter().any(|&p| region_side(p, &rings) != Side::Outside) {
        return true;
    }
    // Every ring vertex inside the shape (a shape with a hole-like cut-out, or an outline
    // wholly inside a shape), or any edge pair touching.
    let outer = &rings[0];
    if outer.iter().any(|&p| ring_side(p, &s) != Side::Outside) {
        return true;
    }
    edges(&s).any(|(a, b)| rings.iter().any(|r| edges(r).any(|(c, d)| segments_touch(a, b, c, d))))
}

/// A shape lies inside the region: every point is inside and no edge crosses the outline.
fn within(outline: &[Vec<Point>], shape: &[Point]) -> bool {
    let rings = to_rings(outline);
    let s: Vec<P> = shape.iter().map(|&p| q(p)).collect();
    if s.is_empty() || rings.is_empty() {
        return false;
    }
    if !s.iter().all(|&p| region_side(p, &rings) != Side::Outside) {
        return false;
    }
    !edges(&s).any(|(a, b)| rings.iter().any(|r| edges(r).any(|(c, d)| segments_cross(a, b, c, d))))
}
