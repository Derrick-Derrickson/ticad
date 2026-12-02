//! Thermal relief and pad-to-zone connection geometry (T2.457, ARCH_ZONE_001).
//!
//! Resolves each pad's connection style (`Full`, `Thermal`, `None`, `ThtThermal`) and spoke
//! geometry (width, count, angle, gap) from the rule resolver, builds candidate spokes, drops
//! spokes that would end in clearance, and records the remaining spoke count per pad.

use ticad_geom::poly::{self, End, Join, Polys, Rule};
use ticad_geom::prim::P;
use ticad_geom::CopperItem;
use ticad_model::board::{Board, Zone, ZoneConnection};
use ticad_model::layer::LayerId;
use ticad_rules::scope::Subject;
use ticad_rules::Resolver;

use crate::{prim_shape, shape_prims, zone_subject, KnockSet};

/// Candidate thermal spokes for one pad on one `(zone, layer)`.
pub(crate) struct PadSpokes {
    pub fp: u32,
    pub pad: u32,
    pub spokes: Vec<Polys>,
}

/// Remaining spoke counts per `(fp, pad)` on one `(zone, layer)`.
pub(crate) type SpokeCounts = Vec<((u32, u32), u32)>;

/// Apply the resolved connection style of same-net pad `(fp, pad)` to the unit's knockouts,
/// thermal gap rings, and candidate spokes.
#[allow(clippy::too_many_arguments)]
pub(crate) fn add_pad_connection(
    b: &Board,
    res: &Resolver,
    zi: usize,
    z: &Zone,
    l: LayerId,
    fp: u32,
    pad: u32,
    it: &CopperItem,
    them: Subject<'_>,
    knock: &mut KnockSet,
    gaps: &mut Polys,
    pad_spokes: &mut Vec<PadSpokes>,
) {
    let f = &b.footprints[fp as usize];
    let p = &f.pads[pad as usize];
    let t = res.resolve_thermal_subject(b, them, zi, l);
    match t.connection {
        ZoneConnection::Full => {}
        ZoneConnection::ThtThermal => {
            unreachable!("Resolver::resolve_thermal_subject maps ThtThermal to Thermal or Full")
        }
        ZoneConnection::None => {
            let zs = zone_subject(zi, z);
            let c = res.clearance(b, zs, them, Some(l)).max(z.clearance) as f64;
            for pr in &it.prims {
                knock.add_prim(pr, c);
            }
        }
        ZoneConnection::Thermal => {
            let gap = t.gap as f64;
            let spoke_w = t.bridge_width.max(z.min_thickness) as f64;
            let thermal = p.padstack.thermal_on(l);
            match thermal {
                // A thermal shape is the whole cut-out: no rule gap is added to it.
                Some(s) => {
                    for pr in &shape_prims(s, p.pos, p.angle) {
                        gaps.extend(prim_shape(pr, 0.0));
                    }
                }
                None => {
                    for pr in &it.prims {
                        gaps.extend(prim_shape(pr, gap));
                    }
                }
            }
            let n = t.spoke_count;
            let mut spokes = Vec::with_capacity(n as usize);
            if n > 0 {
                let mut reach = (p.size.0.max(p.size.1) as f64) / 2.0 + gap + z.min_thickness as f64 * 2.0;
                if let Some(s) = thermal {
                    // The spokes must end beyond the cut-out in every direction: its half diagonal, plus the margin.
                    let (w, h) = (s.size.0 as f64, s.size.1 as f64);
                    reach = reach.max((w * w + h * h).sqrt() / 2.0 + z.min_thickness as f64 * 2.0);
                }
                let step = 360.0 / n as f64;
                let c = P::from(p.pos);
                for k in 0..n {
                    let a = (p.angle + t.bridge_angle + step * k as f64).to_radians();
                    let (dx, dy) = (a.cos(), -a.sin());
                    let e = P::new(c.x + dx * reach, c.y + dy * reach);
                    spokes.push(poly::stroke(&[c, e], spoke_w / 2.0, Join::Square, End::Butt));
                }
            }
            pad_spokes.push(PadSpokes { fp, pad, spokes });
        }
    }
}

/// Ring list with precomputed axis-aligned bounding boxes `(min_x, max_x, min_y, max_y, pts)`.
struct IndexedRings {
    rings: Vec<(f64, f64, f64, f64, Vec<P>)>,
}

impl IndexedRings {
    fn from_polys(p: &Polys) -> Self {
        let rings = p
            .rings()
            .into_iter()
            .filter_map(|pts| {
                let (mut x0, mut x1, mut y0, mut y1) =
                    (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
                for pt in &pts {
                    x0 = x0.min(pt.x);
                    x1 = x1.max(pt.x);
                    y0 = y0.min(pt.y);
                    y1 = y1.max(pt.y);
                }
                x0.is_finite().then_some((x0, x1, y0, y1, pts))
            })
            .collect();
        Self { rings }
    }

    fn crop(&self, box_poly: &Polys, x0: f64, x1: f64, y0: f64, y1: f64) -> Polys {
        let near: Vec<Vec<P>> = self
            .rings
            .iter()
            .filter(|(lx, hx, ly, hy, _)| *hx >= x0 && *lx <= x1 && *hy >= y0 && *ly <= y1)
            .map(|(_, _, _, _, r)| r.clone())
            .collect();
        if near.is_empty() {
            return Polys::new();
        }
        poly::intersection(Polys::from(near), box_poly.clone(), Rule::NonZero)
    }
}

fn spokes_bbox(spokes: &[Polys]) -> Option<(f64, f64, f64, f64)> {
    let (mut x0, mut x1, mut y0, mut y1) =
        (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for sp in spokes {
        for r in sp.rings() {
            for pt in r {
                x0 = x0.min(pt.x);
                x1 = x1.max(pt.x);
                y0 = y0.min(pt.y);
                y1 = y1.max(pt.y);
            }
        }
    }
    x0.is_finite().then_some((x0 - 1.0, x1 + 1.0, y0 - 1.0, y1 + 1.0))
}

/// A ring of a same-net copper item: `(item, min_x, max_x, min_y, max_y, pts)`.
pub(crate) type SameCopperRing = (ticad_geom::ItemRef, f64, f64, f64, f64, Vec<P>);

/// Collect polygon rings of a same-net copper item into `out`.
pub(crate) fn collect_same_copper(it: &CopperItem, out: &mut Vec<SameCopperRing>) {
    for pr in &it.prims {
        for pts in prim_shape(pr, 0.0).rings() {
            let (mut x0, mut x1, mut y0, mut y1) =
                (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
            for pt in &pts {
                x0 = x0.min(pt.x);
                x1 = x1.max(pt.x);
                y0 = y0.min(pt.y);
                y1 = y1.max(pt.y);
            }
            if x0.is_finite() {
                out.push((it.item, x0, x1, y0, y1, pts));
            }
        }
    }
}

/// Clip each pad's candidate spokes to `region` outside `knock`, drop spokes that do not connect
/// to `fill` or to other same-net copper, union the surviving spokes into `fill`, and return the
/// updated fill along with the remaining spoke count for each `(fp, pad)`.
///
/// Drop rule ("touches fill or same-net copper"): a spoke is kept when its clipped geometry
/// (`region` minus `knock`) intersects `fill` or another same-net copper item — i.e., it reaches
/// and connects to zone copper or an adjacent same-net pad/track/via (e.g. across overlapping
/// thermal gaps), even if its outer tip extends into another net's clearance or outside the zone.
/// Spokes that never reach `fill` or same-net copper are dropped.
///
/// To avoid running polygon booleans against full-zone geometry per spoke, `fill`, `region`, and
/// `knock` are cropped once per pad to that pad's spoke bounding box, and all surviving spokes are
/// clipped and unioned in a single pass.
pub(crate) fn apply_spokes(
    pad_spokes: Vec<PadSpokes>,
    region: &Polys,
    knock: &Polys,
    same_copper: &[SameCopperRing],
    mut fill: Polys,
) -> (Polys, SpokeCounts) {
    if region.is_empty() || (fill.is_empty() && same_copper.is_empty()) {
        let counts = pad_spokes.into_iter().map(|ps| ((ps.fp, ps.pad), 0)).collect();
        return (fill, counts);
    }

    let fill_idx = IndexedRings::from_polys(&fill);
    let region_idx = IndexedRings::from_polys(region);
    let knock_idx = IndexedRings::from_polys(knock);

    let mut accepted = Polys::new();
    let mut counts = Vec::with_capacity(pad_spokes.len());
    for ps in pad_spokes {
        let Some((x0, x1, y0, y1)) = spokes_bbox(&ps.spokes) else {
            counts.push(((ps.fp, ps.pad), 0));
            continue;
        };
        let self_item = ticad_geom::ItemRef::Pad { fp: ps.fp, pad: ps.pad };
        let box_poly = Polys::ring(&[P::new(x0, y0), P::new(x1, y0), P::new(x1, y1), P::new(x0, y1)]);
        let local_fill = fill_idx.crop(&box_poly, x0, x1, y0, y1);
        let has_other_same = same_copper
            .iter()
            .any(|(it, lx, hx, ly, hy, _)| *it != self_item && *hx >= x0 && *lx <= x1 && *hy >= y0 && *ly <= y1);
        if local_fill.is_empty() && !has_other_same {
            counts.push(((ps.fp, ps.pad), 0));
            continue;
        }
        let local_region = region_idx.crop(&box_poly, x0, x1, y0, y1);
        if local_region.is_empty() {
            counts.push(((ps.fp, ps.pad), 0));
            continue;
        }
        let local_knock = knock_idx.crop(&box_poly, x0, x1, y0, y1);
        let mut local_other_same: Option<Polys> = None;

        let mut remaining = 0u32;
        for sp in ps.spokes {
            let s = poly::intersection(sp.clone(), local_region.clone(), Rule::NonZero);
            let s = if local_knock.is_empty() {
                s
            } else {
                poly::difference(s, local_knock.clone(), Rule::NonZero)
            };
            if s.is_empty() {
                continue;
            }
            let touches_fill = !local_fill.is_empty()
                && !poly::intersection(s.clone(), local_fill.clone(), Rule::NonZero).is_empty();
            let touches_other = !touches_fill && has_other_same && {
                let other = local_other_same.get_or_insert_with(|| {
                    let near: Vec<Vec<P>> = same_copper
                        .iter()
                        .filter(|(it, lx, hx, ly, hy, _)| {
                            *it != self_item && *hx >= x0 && *lx <= x1 && *hy >= y0 && *ly <= y1
                        })
                        .map(|(_, _, _, _, _, r)| r.clone())
                        .collect();
                    Polys::from(near)
                });
                !poly::intersection(s, other.clone(), Rule::NonZero).is_empty()
            };
            if touches_fill || touches_other {
                accepted.extend(sp);
                remaining += 1;
            }
        }
        counts.push(((ps.fp, ps.pad), remaining));
    }
    if !accepted.is_empty() {
        let s = poly::intersection(poly::union_all(accepted), region.clone(), Rule::NonZero);
        let s = poly::difference(s, knock.clone(), Rule::NonZero);
        fill = poly::union(fill, s, Rule::NonZero);
    }
    (fill, counts)
}
