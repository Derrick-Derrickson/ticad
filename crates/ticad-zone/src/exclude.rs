//! Zone cut-outs and copper-excluding rule areas (T2.462, REQ_RTE_124, REQ_RTE_125).

use crate::KnockSet;
use ticad_geom::poly::{self, Polys, Rule};
use ticad_geom::prim::P;
use ticad_model::{Board, LayerId, Point, Zone};

fn poly_from_rings(rings: &[Vec<Point>]) -> Polys {
    let pts: Vec<Vec<P>> = rings
        .iter()
        .filter(|r| r.len() >= 3)
        .map(|r| r.iter().map(|p| P::from(*p)).collect())
        .collect();
    if pts.is_empty() {
        Polys::new()
    } else {
        poly::union(Polys::from(pts), Polys::new(), Rule::EvenOdd)
    }
}

/// Add per-layer cut-outs of `z` and rule areas that exclude copper fill on `l` to `knock`.
pub(crate) fn add_exclusions(b: &Board, z: &Zone, l: LayerId, knock: &mut KnockSet) {
    if let Some(cutouts) = b.zone_cutouts.get(&z.uuid) {
        for (cl, pts) in cutouts {
            if *cl == l && pts.len() >= 3 {
                knock.add_raw(&pts.iter().map(|p| P::from(*p)).collect::<Vec<_>>());
            }
        }
    }
    for kz in &b.zones {
        if let Some(k) = &kz.keepout
            && k.copperpour
            && kz.layers.contains(l)
        {
            let p = poly_from_rings(&kz.outline);
            if !p.is_empty() {
                knock.add(p);
            }
        }
    }
}
