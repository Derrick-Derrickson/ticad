//! Altium keep-out tracks and arcs. Altium marks a track or arc as a keep-out with a flag; it
//! forbids copper rather than being copper. ticad imports one as a keep-out area (the stroked
//! shape) and remembers the primitive, so the export can write the same keep-out back.

use ticad_geom::poly::{islands, stroke, union_all, End, Join};
use ticad_geom::P;
use ticad_model::board::Keepout;
use ticad_model::{Board, LayerId, LayerSet, Nm, Point, Zone};

/// Board var naming the Altium keep-out primitive a keep-out zone was made from, keyed by the
/// zone's uuid.
pub const ALTIUM_KEEPOUT_PRIM_PREFIX: &str = "altium:keepout.";

/// Primitive flag bit Altium sets on keep-out tracks, arcs, fills and vias.
pub const KEEPOUT_FLAG: u16 = 0x0200;

/// KEEPOUTRESTRICTIONS bits: vias, tracks, copper (pours and fills), SMD pads, through-hole pads.
const R_VIA: u8 = 0x01;
const R_TRACK: u8 = 0x02;
pub const R_COPPER: u8 = 0x04;
const R_SMD_PAD: u8 = 0x08;
const R_TH_PAD: u8 = 0x10;
/// Everything: Altium's default.
pub const RESTRICT_ALL: u8 = R_VIA | R_TRACK | R_COPPER | R_SMD_PAD | R_TH_PAD;

/// ticad keep-out flags for Altium KEEPOUTRESTRICTIONS bits.
pub fn keepout_from_restrictions(r: u8) -> Keepout {
    Keepout {
        tracks: r & R_TRACK != 0,
        vias: r & R_VIA != 0,
        pads: r & (R_SMD_PAD | R_TH_PAD) != 0,
        copperpour: r & R_COPPER != 0,
        footprints: false,
        keep_in: None,
        height: None,
        stencil: None,
    }
}

/// Altium KEEPOUTRESTRICTIONS bits for ticad keep-out flags.
pub fn restrictions_from_keepout(k: &Keepout) -> u8 {
    let mut r = 0;
    if k.vias {
        r |= R_VIA;
    }
    if k.tracks {
        r |= R_TRACK;
    }
    if k.copperpour {
        r |= R_COPPER;
    }
    if k.pads {
        r |= R_SMD_PAD | R_TH_PAD;
    }
    r
}

/// An Altium keep-out track or arc, in board coordinates (nm, Y down). Arc angles are
/// Altium's: degrees, counter-clockwise with Y up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KeepoutPrim {
    Track { a: Point, b: Point, width: Nm, restrictions: u8 },
    Arc { center: Point, radius: Nm, start_deg: f64, end_deg: f64, width: Nm, restrictions: u8 },
}

impl KeepoutPrim {
    pub fn restrictions(&self) -> u8 {
        match *self {
            KeepoutPrim::Track { restrictions, .. } | KeepoutPrim::Arc { restrictions, .. } => restrictions,
        }
    }

    /// The board var value recording this primitive.
    pub fn encode(&self) -> String {
        match *self {
            KeepoutPrim::Track { a, b, width, restrictions } => {
                format!("track {} {} {} {} {width} {restrictions}", a.x, a.y, b.x, b.y)
            }
            KeepoutPrim::Arc { center, radius, start_deg, end_deg, width, restrictions } => format!(
                "arc {} {} {radius} {start_deg:?} {end_deg:?} {width} {restrictions}",
                center.x, center.y
            ),
        }
    }

    pub fn decode(s: &str) -> Option<KeepoutPrim> {
        let f: Vec<&str> = s.split_whitespace().collect();
        let n = |i: usize| f.get(i)?.parse::<Nm>().ok();
        let d = |i: usize| f.get(i)?.parse::<f64>().ok();
        let r = |i: usize| f.get(i)?.parse::<u8>().ok();
        match (f.first().copied(), f.len()) {
            (Some("track"), 7) => Some(KeepoutPrim::Track {
                a: Point::new(n(1)?, n(2)?),
                b: Point::new(n(3)?, n(4)?),
                width: n(5)?,
                restrictions: r(6)?,
            }),
            (Some("arc"), 8) => Some(KeepoutPrim::Arc {
                center: Point::new(n(1)?, n(2)?),
                radius: n(3)?,
                start_deg: d(4)?,
                end_deg: d(5)?,
                width: n(6)?,
                restrictions: r(7)?,
            }),
            _ => None,
        }
    }

    /// The area the primitive covers, as zone rings (outline first, then holes); empty for a
    /// primitive with no area.
    pub fn outline(&self) -> Vec<Vec<Point>> {
        let (path, width): (Vec<P>, Nm) = match *self {
            KeepoutPrim::Track { a, b, width, .. } => {
                (vec![P::new(a.x as f64, a.y as f64), P::new(b.x as f64, b.y as f64)], width)
            }
            KeepoutPrim::Arc { center, radius, start_deg, end_deg, width, .. } => {
                let mut sweep = (end_deg - start_deg).rem_euclid(360.0);
                if sweep < 1e-9 {
                    sweep = 360.0;
                }
                let n = ((sweep / 5.0).ceil() as usize).max(2);
                let pts = (0..=n)
                    .map(|i| {
                        let t = (start_deg + sweep * i as f64 / n as f64).to_radians();
                        P::new(
                            center.x as f64 + radius as f64 * t.cos(),
                            center.y as f64 - radius as f64 * t.sin(),
                        )
                    })
                    .collect();
                (pts, width)
            }
        };
        if width <= 0 {
            return Vec::new();
        }
        let area = union_all(stroke(&path, width as f64 / 2.0, Join::Round, End::Round));
        let Some((outer, holes)) = islands(&area).into_iter().next() else {
            return Vec::new();
        };
        let ring = |r: Vec<P>| -> Vec<Point> {
            r.into_iter().map(|p| Point::new(p.x.round() as Nm, p.y.round() as Nm)).collect()
        };
        std::iter::once(ring(outer)).chain(holes.into_iter().map(ring)).collect()
    }
}

/// The Altium keep-out track or arc a zone was imported from, and its layer, if the zone is
/// still that primitive's area on one copper layer. `zone` is in board coordinates (a footprint
/// zone through `Footprint::zone_on_board`). The restrictions follow the zone's current
/// keep-out flags.
pub fn keepout_prim_for_zone(board: &Board, zone: &Zone) -> Option<(KeepoutPrim, LayerId)> {
    let ko = zone.keepout.as_ref()?;
    if ko.keep_in.is_some() || ko.footprints || ko.height.is_some() {
        return None;
    }
    let mut prim = KeepoutPrim::decode(board.vars.user.get(&format!("{ALTIUM_KEEPOUT_PRIM_PREFIX}{}", zone.uuid))?)?;
    let layer = zone.layers.iter().next().filter(|l| l.is_copper())?;
    if zone.layers != LayerSet::single(layer) || !same_rings(&prim.outline(), &zone.outline) {
        return None;
    }
    let r = if keepout_from_restrictions(prim.restrictions()) == *ko {
        prim.restrictions()
    } else {
        restrictions_from_keepout(ko)
    };
    if r == 0 {
        return None;
    }
    match &mut prim {
        KeepoutPrim::Track { restrictions, .. } | KeepoutPrim::Arc { restrictions, .. } => *restrictions = r,
    }
    Some((prim, layer))
}

/// Rings equal to within rounding: a footprint zone goes to the footprint frame and back.
fn same_rings(a: &[Vec<Point>], b: &[Vec<Point>]) -> bool {
    const TOL: Nm = 4;
    a.len() == b.len()
        && a.iter().zip(b).all(|(ra, rb)| {
            ra.len() == rb.len()
                && ra.iter().zip(rb).all(|(p, q)| (p.x - q.x).abs() <= TOL && (p.y - q.y).abs() <= TOL)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keepout_prims_round_trip_through_vars() {
        let prims = [
            KeepoutPrim::Track { a: Point::new(1, -2), b: Point::new(3_000_000, 4), width: 250_000, restrictions: 31 },
            KeepoutPrim::Arc {
                center: Point::new(-5, 6),
                radius: 900_000,
                start_deg: 0.1 + 0.2,
                end_deg: 360.0,
                width: 400_000,
                restrictions: 6,
            },
        ];
        for p in prims {
            assert_eq!(KeepoutPrim::decode(&p.encode()), Some(p));
        }
        assert_eq!(KeepoutPrim::decode("arc 1 2"), None);
    }

    #[test]
    fn full_circle_keepout_is_a_ring() {
        let ring = KeepoutPrim::Arc {
            center: Point::new(0, 0),
            radius: 1_000_000,
            start_deg: 0.0,
            end_deg: 360.0,
            width: 400_000,
            restrictions: RESTRICT_ALL,
        }
        .outline();
        assert_eq!(ring.len(), 2, "outline and the hole inside the ring");
        let max_r = |r: &[Point]| r.iter().map(|p| (p.x as f64).hypot(p.y as f64)).fold(0.0, f64::max);
        assert!((max_r(&ring[0]) - 1_200_000.0).abs() < 2_000.0);
        assert!(max_r(&ring[1]) < 800_001.0);
    }

    #[test]
    fn restrictions_map_both_ways() {
        for r in [RESTRICT_ALL, R_VIA | R_TRACK, R_COPPER, R_SMD_PAD | R_TH_PAD] {
            assert_eq!(restrictions_from_keepout(&keepout_from_restrictions(r)), r);
        }
    }
}
