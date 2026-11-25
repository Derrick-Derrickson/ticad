//! Incremental connectivity (ARCH_CONN_001, REQ_RTE_135): `Connectivity::update` recomputes only
//! the nets a change touched and gives what a full rebuild gives.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use ticad_geom::CopperIndex;
use ticad_model::board::{TrackGeom, ZoneConnection};
use ticad_model::*;

const MM: Nm = 1_000_000;

/// Everything `compute` returns, as a partition (clusters are compared by membership only).
fn partition(cluster: &[u32]) -> Vec<u32> {
    let mut first: HashMap<u32, u32> = HashMap::new();
    cluster.iter().enumerate().map(|(i, &c)| *first.entry(c).or_insert(i as u32)).collect()
}

fn zone(net: NetId, layer: LayerId, uuid: &str) -> Zone {
    Zone {
        net,
        layers: LayerSet::single(layer),
        name: uuid.into(),
        priority: 0,
        outline: vec![vec![Point::new(-5 * MM, -5 * MM), Point::new(10 * MM, -5 * MM), Point::new(10 * MM, 5 * MM), Point::new(-5 * MM, 5 * MM)]],
        fills: Default::default(),
        clearance: 0,
        min_thickness: 100_000,
        thermal_gap: 200_000,
        thermal_bridge_width: 200_000,
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 1,
        min_island_area: 0.0,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: uuid.into(),
    }
}

fn rect(x0: Nm, y0: Nm, x1: Nm, y1: Nm) -> Vec<Point> {
    vec![Point::new(x0, y0), Point::new(x1, y0), Point::new(x1, y1), Point::new(x0, y1)]
}

// req: REQ_RTE_135
#[test]
fn req_rte_135_overlapping_same_net_copper_is_connected() {
    // A pad (net A) and a track (net A) that do not touch; a zone fill of net A spans both, and a
    // second zone of net A overlaps the first. The pad, track and both fills are one cluster.
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    let a = b.intern_net("A");
    let pad_at = Point::new(0, 0);
    let track_end = Point::new(3 * MM, 0);
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a: track_end, b: Point::new(6 * MM, 0) },
        width: 250_000,
        layer: LayerId::F_CU,
        net: a,
        locked: false,
        uuid: "t".into(),
    });
    let mut z1 = zone(a, LayerId::F_CU, "z1");
    z1.fills = Arc::new(vec![(LayerId::F_CU, rect(-MM / 2, -MM / 2, 35 * MM / 10, MM / 2))]);
    b.zones.push(z1);
    let mut z2 = zone(a, LayerId::F_CU, "z2");
    z2.fills = Arc::new(vec![(LayerId::F_CU, rect(32 * MM / 10, -MM / 4, 7 * MM, MM / 4))]);
    b.zones.push(z2);
    // The pad is a footprint pad built from a copy of a corpus footprint's pad.
    let (corpus, _) = ticad_model::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb")).unwrap();
    let mut fp = corpus.footprints.iter().find(|f| !f.pads.is_empty()).expect("a footprint with pads").clone();
    let mut pad = fp.pads[0].clone();
    pad.kind = PadKind::Smd;
    pad.drill = None;
    pad.layers = LayerSet::single(LayerId::F_CU);
    pad.net = a;
    pad.pos = pad_at;
    pad.size = (MM, MM);
    fp.pads = vec![pad];
    fp.zones.clear();
    fp.graphics.clear();
    fp.pos = Point::new(0, 0);
    fp.angle = 0.0;
    b.footprints.clear();
    b.footprints.push(fp);

    let idx = CopperIndex::build(&b);
    let c = ticad_conn::compute(&b, &idx);
    let cluster = |item: ticad_geom::ItemRef| {
        let i = idx.items.iter().position(|it| it.item == item).expect("item in index");
        c.cluster[i]
    };
    let pad_c = cluster(ticad_geom::ItemRef::Pad { fp: 0, pad: 0 });
    let track_c = cluster(ticad_geom::ItemRef::Track(0));
    assert_eq!(pad_c, track_c, "the pad joins the track through the zone fill");
    let fills: Vec<u32> = idx.items.iter().enumerate().filter(|(_, it)| it.fill.is_some()).map(|(i, _)| c.cluster[i]).collect();
    assert_eq!(fills.len(), 2, "two zone fills");
    assert!(fills.iter().all(|&f| f == pad_c), "both overlapping same-net fills are in the pad's cluster");
    // No unconnected item: DRC reports exactly the ratsnest.
    assert!(c.ratsnest.is_empty(), "no missing connection: {:?}", c.ratsnest);
    assert!(c.dangling.is_empty(), "no dangling copper: {:?}", c.dangling);
}

fn corpus_board(name: &str) -> Board {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards").join(name);
    ticad_model::load(&p).unwrap().0
}

/// A small deterministic generator (no external crate).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % n.max(1)
    }
}

/// One random edit of a track: remove it, move one end, or move it to another net (a merge or a
/// split of nets). Returns the nets of the item before and after, which the caller touches.
fn random_edit(b: &mut Board, rng: &mut Lcg) -> Vec<NetId> {
    let ids: Vec<ticad_model::store::ItemId> = b.tracks.iter_ids().map(|(id, _)| id).collect();
    if ids.is_empty() {
        return Vec::new();
    }
    let id = ids[rng.next(ids.len())];
    let old = b.tracks.get(id).unwrap().net;
    let net_count = b.nets.len().max(2);
    match rng.next(3) {
        0 => {
            b.tracks.remove(id);
            vec![old]
        }
        1 => {
            let new = NetId(1 + rng.next(net_count - 1) as u32);
            b.tracks.get_mut(id).unwrap().net = new;
            vec![old, new]
        }
        _ => {
            let dx = (rng.next(9) as i64 - 4) * MM / 10;
            let dy = (rng.next(9) as i64 - 4) * MM / 10;
            if let TrackGeom::Segment { a, b: end } = &mut b.tracks.get_mut(id).unwrap().geom {
                if rng.next(2) == 0 {
                    a.x += dx;
                    a.y += dy;
                } else {
                    end.x += dx;
                    end.y += dy;
                }
            }
            vec![old]
        }
    }
}

// req: REQ_RTE_135
#[test]
fn conn_update_equals_full_rebuild_after_random_edits() {
    let mut b = corpus_board("pic_programmer/pic_programmer.kicad_pcb");
    let mut rng = Lcg(0x5eed);
    let mut idx = CopperIndex::build(&b);
    let mut prev = ticad_conn::compute(&b, &idx);
    for step in 0..40 {
        let touched: Vec<NetId> = random_edit(&mut b, &mut rng);
        let new_idx = idx.rebuild(&b);
        let updated = prev.update(&b, &new_idx, &touched);
        let full = ticad_conn::compute(&b, &new_idx);
        assert_eq!(partition(&updated.cluster), partition(&full.cluster), "step {step}: clusters differ");
        assert_eq!(updated.ratsnest, full.ratsnest, "step {step}: ratsnest differs");
        assert_eq!(updated.dangling, full.dangling, "step {step}: dangling differs");
        idx = new_idx;
        prev = updated;
    }
}
