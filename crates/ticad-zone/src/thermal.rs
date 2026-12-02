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
        ZoneConnection::Full | ZoneConnection::ThtThermal => {}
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

/// Clip each pad's candidate spokes to `region` outside `knock`, drop any spoke that would end
/// in clearance (does not reach `fill`), union the surviving spokes into `fill`, and return the
/// updated fill along with the remaining spoke count for each `(fp, pad)`.
pub(crate) fn apply_spokes(
    pad_spokes: Vec<PadSpokes>,
    region: &Polys,
    knock: &Polys,
    mut fill: Polys,
) -> (Polys, SpokeCounts) {
    let mut accepted = Polys::new();
    let mut counts = Vec::with_capacity(pad_spokes.len());
    for ps in pad_spokes {
        let mut remaining = 0u32;
        for sp in ps.spokes {
            let s = poly::intersection(sp.clone(), region.clone(), Rule::NonZero);
            let s = poly::difference(s, knock.clone(), Rule::NonZero);
            if !s.is_empty() && !poly::intersection(s, fill.clone(), Rule::NonZero).is_empty() {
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
