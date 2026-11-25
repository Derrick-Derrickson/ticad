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

/// The kinds of random edit, by number: track removal, track net change, track end move, track
/// added, via added, via net change, via removal, pad removal, pad added, pad net change, zone
/// fill change.
const EDIT_KINDS: usize = 11;

/// A random coordinate between -5 mm and 10 mm, in 0.1 mm steps.
fn coord(rng: &mut Lcg) -> Nm {
    (rng.next(150) as i64 - 50) * MM / 10
}

/// A random item of a store, or None when there is none.
fn pick(ids: Vec<ticad_model::store::ItemId>, rng: &mut Lcg) -> Option<ticad_model::store::ItemId> {
    if ids.is_empty() {
        None
    } else {
        Some(ids[rng.next(ids.len())])
    }
}

/// One random edit of kind `kind` (see [`EDIT_KINDS`]). Returns the nets the edit may have
/// altered, before and after, which the caller touches. Empty when the board has no such item.
fn random_edit(b: &mut Board, rng: &mut Lcg, kind: usize, step: usize) -> Vec<NetId> {
    let net_count = b.nets.len().max(2);
    let rand_net = |rng: &mut Lcg| NetId(1 + rng.next(net_count - 1) as u32);
    let track_ids: Vec<_> = b.tracks.iter_ids().map(|(id, _)| id).collect();
    let via_ids: Vec<_> = b.vias.iter_ids().map(|(id, _)| id).collect();
    let zone_ids: Vec<_> = b.zones.iter_ids().map(|(id, _)| id).collect();
    let fps_with_pads: Vec<_> = b.footprints.iter_ids().filter(|(_, f)| !f.pads.is_empty()).map(|(id, _)| id).collect();
    match kind {
        0 => match pick(track_ids, rng) {
            Some(id) => vec![b.tracks.remove(id).expect("picked track").net],
            None => Vec::new(),
        },
        1 => match pick(track_ids, rng) {
            Some(id) => {
                let old = b.tracks.get(id).unwrap().net;
                let new = rand_net(rng);
                b.tracks.get_mut(id).unwrap().net = new;
                vec![old, new]
            }
            None => Vec::new(),
        },
        2 => match pick(track_ids, rng) {
            Some(id) => {
                let (dx, dy) = ((rng.next(9) as i64 - 4) * MM / 10, (rng.next(9) as i64 - 4) * MM / 10);
                let at_a = rng.next(2) == 0;
                if let TrackGeom::Segment { a, b: end } = &mut b.tracks.get_mut(id).unwrap().geom {
                    let p = if at_a { a } else { end };
                    p.x += dx;
                    p.y += dy;
                }
                vec![b.tracks.get(id).unwrap().net]
            }
            None => Vec::new(),
        },
        3 => {
            let net = rand_net(rng);
            let a = Point::new(coord(rng), coord(rng));
            let end = Point::new(a.x + 2 * MM, a.y);
            let layer = if rng.next(2) == 0 { LayerId::F_CU } else { LayerId::B_CU };
            b.tracks.push(Track { geom: TrackGeom::Segment { a, b: end }, width: 250_000, layer, net, locked: false, uuid: format!("added-track-{step}") });
            vec![net]
        }
        4 => match via_ids.first() {
            // A copy of an existing via, moved to a random place on a random net.
            Some(&tpl) => {
                let mut v = b.vias.get(tpl).unwrap().clone();
                let net = rand_net(rng);
                v.pos = Point::new(coord(rng), coord(rng));
                v.net = net;
                v.uuid = format!("added-via-{step}");
                b.vias.push(v);
                vec![net]
            }
            None => Vec::new(),
        },
        5 => match pick(via_ids, rng) {
            Some(id) => {
                let old = b.vias.get(id).unwrap().net;
                let new = rand_net(rng);
                b.vias.get_mut(id).unwrap().net = new;
                vec![old, new]
            }
            None => Vec::new(),
        },
        6 => match pick(via_ids, rng) {
            Some(id) => vec![b.vias.remove(id).expect("picked via").net],
            None => Vec::new(),
        },
        7 => match pick(fps_with_pads, rng) {
            // Removing a pad shifts the index of every later pad of the footprint.
            Some(fid) => {
                let f = b.footprints.get_mut(fid).unwrap();
                let k = rng.next(f.pads.len());
                vec![f.pads.remove(k).net]
            }
            None => Vec::new(),
        },
        8 => match pick(fps_with_pads, rng) {
            Some(fid) => {
                let net = rand_net(rng);
                let f = b.footprints.get_mut(fid).unwrap();
                let k = rng.next(f.pads.len());
                let mut p = f.pads[k].clone();
                p.uuid = format!("added-pad-{step}");
                p.net = net;
                p.pos = Point::new(p.pos.x + MM / 2, p.pos.y);
                f.pads.push(p);
                vec![net]
            }
            None => Vec::new(),
        },
        9 => match pick(fps_with_pads, rng) {
            Some(fid) => {
                let new = rand_net(rng);
                let f = b.footprints.get_mut(fid).unwrap();
                let k = rng.next(f.pads.len());
                let old = std::mem::replace(&mut f.pads[k].net, new);
                vec![old, new]
            }
            None => Vec::new(),
        },
        _ => match pick(zone_ids, rng) {
            // A refill: the fills are replaced by a rectangle at a random place, or removed.
            Some(zid) => {
                let z = b.zones.get_mut(zid).unwrap();
                let layer = z.fills.first().map_or(LayerId::F_CU, |f| f.0);
                let fills = if rng.next(3) == 0 {
                    Vec::new()
                } else {
                    let (x, y) = (coord(rng), coord(rng));
                    vec![(layer, rect(x, y, x + 2 * MM, y + MM))]
                };
                z.fills = Arc::new(fills);
                vec![z.net]
            }
            None => Vec::new(),
        },
    }
}

// req: REQ_RTE_135
#[test]
fn conn_update_equals_full_rebuild_after_random_edits() {
    let mut b = corpus_board("pic_programmer/pic_programmer.kicad_pcb");
    let mut rng = Lcg(0x5eed);
    let mut idx = CopperIndex::build(&b);
    let mut prev = ticad_conn::compute(&b, &idx);
    let mut kinds = [0usize; EDIT_KINDS];
    for step in 0..120 {
        let kind = rng.next(EDIT_KINDS);
        kinds[kind] += 1;
        let touched: Vec<NetId> = random_edit(&mut b, &mut rng, kind, step);
        let new_idx = idx.rebuild(&b);
        let updated = prev.update(&b, &new_idx, &touched);
        let full = ticad_conn::compute(&b, &new_idx);
        assert_eq!(partition(&updated.cluster), partition(&full.cluster), "step {step} (kind {kind}): clusters differ");
        assert_eq!(updated.ratsnest, full.ratsnest, "step {step} (kind {kind}): ratsnest differs");
        assert_eq!(updated.dangling, full.dangling, "step {step} (kind {kind}): dangling differs");
        idx = new_idx;
        prev = updated;
    }
    assert!(kinds.iter().all(|&k| k > 0), "every kind of edit ran: {kinds:?}");
}
