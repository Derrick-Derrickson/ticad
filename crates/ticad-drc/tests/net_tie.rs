//! T1.117: net-tie pad groups. Copper that joins the pads of a net-tie group of its footprint is
//! accepted by DRC as deliberate; the same copper without the group is a short between the nets,
//! and so is copper between pads that are not all members of one group.

use std::path::Path;

use ticad_drc::{DrcOptions, Violation};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::board::{Graphic, GraphicGeom, Shape};
use ticad_model::Board;

/// Corpus boards (read only); the board is changed in memory only.
const BOARDS: [&str; 3] = ["ecc83/ecc83-pp", "pic_programmer/pic_programmer", "cm5_minima/CM5_MINIMA_3"];

fn load(name: &str) -> Board {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards").join(format!("{name}.kicad_pcb"));
    ticad_model::load(&p).unwrap().0
}

/// The copper violations (clearance or short) that involve footprint `fp`'s graphic `gi`.
fn copper_hits_on_graphic(v: &[Violation], fp: usize, gi: usize) -> usize {
    let g = ItemRef::FpGraphic { fp: fp as u32, idx: gi as u32 };
    v.iter().filter(|x| matches!(x.kind, "shorting_items" | "clearance") && x.items.contains(&g)).count()
}

/// Adds to the first footprint (unrotated) a copper segment from its pad `pa` to its pad `pb`,
/// two pads of different nets on a common copper layer, and gives the segment the net of `pa`.
/// Returns the footprint index, the graphic index and the two pad numbers.
fn add_bridge(b: &mut Board) -> Option<(usize, usize, String, String)> {
    for fi in 0..b.footprints.len() {
        let fp = &b.footprints[fi];
        if fp.angle != 0.0 {
            continue;
        }
        for pa in &fp.pads {
            for pb in &fp.pads {
                if pa.number == pb.number || pa.net.is_none() || pb.net.is_none() || pa.net == pb.net {
                    continue;
                }
                let Some(layer) = pa.layers.intersect(pb.layers).iter().find(|l| l.is_copper()) else { continue };
                let (a, c, net) = (pa.pos, pb.pos, pa.net);
                let (na, nb) = (pa.number.clone(), pb.number.clone());
                let fp = &mut b.footprints[fi];
                fp.graphics.push(Graphic {
                    geom: GraphicGeom::Simple(Shape::Segment { a, b: c }),
                    layer,
                    width: 200_000,
                    filled: false,
                    net,
                    uuid: "t117-bridge".to_owned(),
                });
                return Some((fi, fp.graphics.len() - 1, na, nb));
            }
        }
    }
    None
}

// req: REQ_LIB_023
#[test]
fn req_lib_023_net_tie_group_not_reported_as_short() {
    let mut found = 0;
    for name in BOARDS {
        let mut b = load(name);
        let Some((fi, gi, pa, pb)) = add_bridge(&mut b) else { continue };
        found += 1;

        // Without the group the copper runs across two nets: a short.
        let idx = CopperIndex::build(&b);
        let without = ticad_drc::run(&b, &idx, &DrcOptions::default());
        assert!(copper_hits_on_graphic(&without, fi, gi) > 0, "{name}: copper across two nets is a short without the group");

        // With the net-tie group of the two pads it is deliberate.
        b.footprints[fi].net_tie_groups = vec![vec![pa.clone(), pb.clone()]];
        let idx = CopperIndex::build(&b);
        let with = ticad_drc::run(&b, &idx, &DrcOptions::default());
        assert_eq!(copper_hits_on_graphic(&with, fi, gi), 0, "{name}: copper joining a net-tie group is not a short");

        // A group that holds only one of the two bridged pads does not make the copper between
        // them deliberate: the footprint having a group is not enough.
        b.footprints[fi].net_tie_groups = vec![vec![pa.clone()]];
        let idx = CopperIndex::build(&b);
        let partial = ticad_drc::run(&b, &idx, &DrcOptions::default());
        assert!(copper_hits_on_graphic(&partial, fi, gi) > 0, "{name}: copper between pads outside one net-tie group is still a short");
    }
    assert!(found > 0, "no unrotated footprint with pads of two nets on the boards tried");
}
