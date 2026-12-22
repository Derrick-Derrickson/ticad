//! Thermal relief and pad-to-zone connection geometry (T2.457, ARCH_ZONE_001).
//!
//! Resolves each pad's connection style (`Full`, `Thermal`, `None`, `ThtThermal`) and spoke
//! geometry (width, count, angle, gap) from the rule resolver, builds candidate spokes, drops
//! spokes that would end in clearance, and records the remaining spoke count per pad.

use ticad_geom::poly::{self, End, Join, Polys, Rule};
use ticad_geom::prim::P;
use ticad_geom::CopperItem;
use ticad_gpu::Dispatch;
use ticad_model::board::{Board, Zone, ZoneConnection};
use ticad_model::layer::LayerId;
use ticad_rules::scope::Subject;
use ticad_rules::Resolver;

use crate::gpu_stage::{RingBox, SpokeCrop, SpokeInput};
use crate::{prim_shape, shape_prims, zone_subject, KnockSet};

/// One candidate thermal spoke with its outer tip endpoint.
pub(crate) struct CandidateSpoke {
    pub poly: Polys,
    pub tip: P,
}

/// Candidate thermal spokes for one pad on one `(zone, layer)`.
pub(crate) struct PadSpokes {
    pub fp: u32,
    pub pad: u32,
    pub spokes: Vec<CandidateSpoke>,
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
    full_pads: Option<(&mut Polys, f64)>,
) {
    let f = &b.footprints[fp as usize];
    let p = &f.pads[pad as usize];
    let t = res.resolve_thermal_subject(b, them, zi, l);
    match t.connection {
        ZoneConnection::Full => {
            if let Some((pads, margin)) = full_pads {
                for pr in &it.prims {
                    pads.extend(prim_shape(pr, margin));
                }
            }
        }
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
                    spokes.push(CandidateSpoke {
                        poly: poly::stroke(&[c, e], spoke_w / 2.0, Join::Square, End::Butt),
                        tip: e,
                    });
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
        Self::clip(near, box_poly)
    }

    /// [`crop`](Self::crop) over the rings `ids` (ascending indices the spoke stage found for the
    /// box): the same rings in the same order, so the same boolean input.
    fn crop_ids(&self, box_poly: &Polys, ids: &[u32]) -> Polys {
        Self::clip(ids.iter().map(|&i| self.rings[i as usize].4.clone()).collect(), box_poly)
    }

    fn clip(near: Vec<Vec<P>>, box_poly: &Polys) -> Polys {
        if near.is_empty() {
            return Polys::new();
        }
        poly::intersection(Polys::from(near), box_poly.clone(), Rule::NonZero)
    }

    fn boxes(&self) -> impl Iterator<Item = RingBox> + '_ {
        self.rings.iter().map(|(lx, hx, ly, hy, _)| [*lx, *hx, *ly, *hy])
    }
}

/// The ring indices of the region, fill and knockout sets that the spoke stage found for one pad.
struct PadCrops {
    region: Vec<u32>,
    fill: Vec<u32>,
    knock: Vec<u32>,
}

/// Find, for every pad with spokes, the rings of the three sets that meet its spoke box, with the
/// [`SpokeCrop`] stage run through `gpu` (one run for the unit).
fn pad_crops(gpu: Option<&Dispatch>, boxes: &[Option<(f64, f64, f64, f64)>], region: &IndexedRings, fill: &IndexedRings, knock: &IndexedRings) -> Vec<Option<PadCrops>> {
    let mut input = SpokeInput::default();
    let live: Vec<usize> = (0..boxes.len()).filter(|&k| boxes[k].is_some()).collect();
    for &k in &live {
        let (x0, x1, y0, y1) = boxes[k].expect("live");
        input.pads.push([x0, x1, y0, y1]);
    }
    let (nr, nf) = (region.rings.len(), fill.rings.len());
    input.rings.extend(region.boxes());
    input.rings.extend(fill.boxes());
    input.rings.extend(knock.boxes());
    let found = SpokeCrop::rings(gpu, &input);
    let mut out: Vec<Option<PadCrops>> = (0..boxes.len()).map(|_| None).collect();
    for (k, ids) in live.into_iter().zip(found) {
        let mut c = PadCrops { region: Vec::new(), fill: Vec::new(), knock: Vec::new() };
        for i in ids {
            let i = i as usize;
            if i < nr {
                c.region.push(i as u32);
            } else if i < nr + nf {
                c.fill.push((i - nr) as u32);
            } else {
                c.knock.push((i - nr - nf) as u32);
            }
        }
        out[k] = Some(c);
    }
    out
}

fn spokes_bbox(spokes: &[CandidateSpoke]) -> Option<(f64, f64, f64, f64)> {
    let (mut x0, mut x1, mut y0, mut y1) =
        (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for sp in spokes {
        for r in sp.poly.rings() {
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

struct ClippedSpoke {
    raw: Polys,
    clipped: Polys,
    tip: P,
    touches_fill: bool,
}

struct ClippedPad {
    fp: u32,
    pad: u32,
    bbox: Option<(f64, f64, f64, f64)>,
    spokes: Vec<ClippedSpoke>,
}

fn mutual_spoke_bridge(
    pads: &[ClippedPad],
    i: usize,
    sp: &ClippedSpoke,
    (ax0, ax1, ay0, ay1): (f64, f64, f64, f64),
) -> bool {
    pads.iter().enumerate().any(|(j, other)| {
        if j == i {
            return false;
        }
        let Some((bx0, bx1, by0, by1)) = other.bbox else {
            return false;
        };
        if bx1 < ax0 || bx0 > ax1 || by1 < ay0 || by0 > ay1 {
            return false;
        }
        other.spokes.iter().any(|osp| {
            poly::contains(&osp.clipped, sp.tip) && poly::contains(&sp.clipped, osp.tip)
        })
    })
}

/// Clip each pad's candidate spokes to `region` outside `knock`, drop spokes that neither reach
/// `fill` nor form a mutual spoke-to-spoke bridge with another same-net pad in the same unit,
/// union the surviving spokes into `fill`, and return the updated fill along with the remaining
/// spoke count for each `(fp, pad)`.
///
/// Drop rule (KiCad `ZONE_FILLER::fillCopperZone` / issue 13316): a spoke survives when its
/// clipped geometry (`region` minus `knock`) either (a) intersects `fill` (even if its outer tip
/// extends into another net's clearance or outside the zone), or (b) its outer tip lies inside
/// another pad's clipped candidate spoke whose outer tip also lies inside this spoke (mutual
/// pad-to-pad thermal bridge across overlapping thermal gaps).
///
/// To avoid running polygon booleans against full-zone geometry per spoke, `fill`, `region`, and
/// `knock` are cropped once per pad to that pad's spoke bounding box, and all surviving spokes are
/// clipped and unioned in a single pass.
pub(crate) fn apply_spokes(
    pad_spokes: Vec<PadSpokes>,
    region: &Polys,
    knock: &Polys,
    mut fill: Polys,
    gpu: Option<&Dispatch>,
) -> (Polys, SpokeCounts) {
    if pad_spokes.is_empty() || region.is_empty() {
        let counts = pad_spokes.into_iter().map(|ps| ((ps.fp, ps.pad), 0)).collect();
        return (fill, counts);
    }

    let fill_idx = IndexedRings::from_polys(&fill);
    let region_idx = IndexedRings::from_polys(region);
    let knock_idx = IndexedRings::from_polys(knock);

    // With a dispatch, the rings near each pad come from the spoke stage (one run for the unit).
    let spoke_boxes: Vec<Option<(f64, f64, f64, f64)>> = pad_spokes.iter().map(|ps| spokes_bbox(&ps.spokes)).collect();
    let mut crops = gpu.map(|_| pad_crops(gpu, &spoke_boxes, &region_idx, &fill_idx, &knock_idx));
    let mut clipped_pads = Vec::with_capacity(pad_spokes.len());
    for (pi, ps) in pad_spokes.into_iter().enumerate() {
        let crop = crops.as_mut().and_then(|c| c[pi].take());
        let Some((x0, x1, y0, y1)) = spoke_boxes[pi] else {
            clipped_pads.push(ClippedPad { fp: ps.fp, pad: ps.pad, bbox: None, spokes: Vec::new() });
            continue;
        };
        let box_poly = Polys::ring(&[P::new(x0, y0), P::new(x1, y0), P::new(x1, y1), P::new(x0, y1)]);
        let local_region = match &crop {
            Some(c) => region_idx.crop_ids(&box_poly, &c.region),
            None => region_idx.crop(&box_poly, x0, x1, y0, y1),
        };
        if local_region.is_empty() {
            clipped_pads.push(ClippedPad { fp: ps.fp, pad: ps.pad, bbox: None, spokes: Vec::new() });
            continue;
        }
        let (local_fill, local_knock) = match &crop {
            Some(c) => (fill_idx.crop_ids(&box_poly, &c.fill), knock_idx.crop_ids(&box_poly, &c.knock)),
            None => (fill_idx.crop(&box_poly, x0, x1, y0, y1), knock_idx.crop(&box_poly, x0, x1, y0, y1)),
        };

        let mut spokes = Vec::with_capacity(ps.spokes.len());
        for sp in ps.spokes {
            let s = poly::intersection(sp.poly.clone(), local_region.clone(), Rule::NonZero);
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
            spokes.push(ClippedSpoke { raw: sp.poly, clipped: s, tip: sp.tip, touches_fill });
        }
        let bbox = (!spokes.is_empty()).then_some((x0, x1, y0, y1));
        clipped_pads.push(ClippedPad { fp: ps.fp, pad: ps.pad, bbox, spokes });
    }

    let mut accepted = Polys::new();
    let mut counts = Vec::with_capacity(clipped_pads.len());
    for (i, pad) in clipped_pads.iter().enumerate() {
        let Some(bbox) = pad.bbox else {
            counts.push(((pad.fp, pad.pad), 0));
            continue;
        };
        let mut remaining = 0u32;
        for sp in &pad.spokes {
            if sp.touches_fill || mutual_spoke_bridge(&clipped_pads, i, sp, bbox) {
                accepted.extend(sp.raw.clone());
                remaining += 1;
            }
        }
        counts.push(((pad.fp, pad.pad), remaining));
    }
    if !accepted.is_empty() {
        let s = poly::intersection(poly::union_all(accepted), region.clone(), Rule::NonZero);
        let s = poly::difference(s, knock.clone(), Rule::NonZero);
        fill = poly::union(fill, s, Rule::NonZero);
    }
    (fill, counts)
}
