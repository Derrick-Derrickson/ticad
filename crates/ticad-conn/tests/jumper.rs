//! T1.117: jumper pad groups. The pads of a jumper group are connected inside the part: the
//! connectivity puts same-net members in one cluster, so the ratsnest shows no missing connection
//! between them. Pads of different nets are not joined by the group.

use std::path::Path;

use ticad_conn::Connectivity;
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::Board;

/// Corpus boards (read only); each test changes its own in-memory copy.
const BOARDS: [&str; 3] = ["ecc83/ecc83-pp.kicad_pcb", "pic_programmer/pic_programmer.kicad_pcb", "cm5_minima/CM5_MINIMA_3.kicad_pcb"];

fn load(name: &str) -> Board {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    ticad_model::load(&root.join(name)).unwrap().0
}

/// The index id of the copper item of pad `pad` of footprint `fp` (not its drill).
fn pad_item(idx: &CopperIndex, fp: usize, pad: usize) -> Option<usize> {
    idx.items.iter().position(|it| !it.hole_only && it.item == ItemRef::Pad { fp: fp as u32, pad: pad as u32 })
}

fn connectivity(b: &Board) -> (CopperIndex, Connectivity) {
    let idx = CopperIndex::build(b);
    let c = ticad_conn::compute(b, &idx);
    (idx, c)
}

// req: REQ_LIB_024
#[test]
fn req_lib_024_jumper_group_pads_connected_internally() {
    let mut same_net_checked = false;
    let mut cross_net_checked = false;
    for name in BOARDS {
        let board = load(name);
        for (fi, fp) in board.footprints.iter().enumerate() {
            for (pa, x) in fp.pads.iter().enumerate() {
                for (pb, y) in fp.pads.iter().enumerate().skip(pa + 1) {
                    if x.number.is_empty() || x.number == y.number || x.net.is_none() || y.net.is_none() {
                        continue;
                    }
                    let same = x.net == y.net;
                    if (same && same_net_checked) || (!same && cross_net_checked) {
                        continue;
                    }
                    // Same net: strip the net's own copper so that its pads are apart to begin with.
                    let mut base_b = board.clone();
                    if same {
                        base_b.tracks.retain(|t| t.net != x.net);
                        base_b.vias.retain(|v| v.net != x.net);
                    }
                    let (base_idx, base) = connectivity(&base_b);
                    let (Some(i), Some(j)) = (pad_item(&base_idx, fi, pa), pad_item(&base_idx, fi, pb)) else { continue };
                    if base.cluster[i] == base.cluster[j] {
                        continue;
                    }
                    let mut b = base_b.clone();
                    b.footprints[fi].jumper_groups = vec![vec![x.number.clone(), y.number.clone()]];
                    let (idx, c) = connectivity(&b);
                    let (i, j) = (pad_item(&idx, fi, pa).unwrap(), pad_item(&idx, fi, pb).unwrap());
                    if same {
                        same_net_checked = true;
                        assert_eq!(c.cluster[i], c.cluster[j], "{name}: jumper members share a cluster");
                        let lines = |c: &Connectivity| c.ratsnest.iter().filter(|e| e.net == x.net).count();
                        assert!(lines(&c) < lines(&base), "{name}: no ratsnest line is left between the jumper members");
                    } else {
                        cross_net_checked = true;
                        assert_ne!(c.cluster[i], c.cluster[j], "{name}: a jumper group does not join pads of different nets");
                    }
                }
            }
        }
    }
    assert!(same_net_checked, "no two pads of one net in different clusters on the boards tried");
    assert!(cross_net_checked, "no two pads of different nets on the boards tried");
}
