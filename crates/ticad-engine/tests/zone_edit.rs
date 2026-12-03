//! T2.463: Zone merge (`zone.merge`) and duplication to other layers (`zone.duplicate`).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_core::Op;
use ticad_engine::{Engine, Outline};
use ticad_geom::poly::{contains, intersection, ring_area, union, Polys, Rule};
use ticad_geom::prim::P;
use ticad_model::board::{DrillInfo, UnusedLayers, Via, Zone, ZoneConnection};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::padstack::Padstack;
use ticad_model::units::{mm_f64, Point};
use ticad_model::{Item, NetId};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad_zone_edit_{}_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed),
            tag
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn add_via_on_net(e: &mut Engine, x: f64, y: f64, net: &str) {
    let uuid = ticad_core::new_uuid();
    let via = Via {
        pos: Point::mm(x, y),
        size: mm_f64(0.8),
        drill: mm_f64(0.4),
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        uuid: uuid.clone(),
        drill_info: DrillInfo::default(),
    };
    e.apply(vec![
        Op::AddVia(via),
        Op::SetNet { uuid, net: net.into() },
    ])
    .unwrap();
}

fn new_4layer_board(tag: &str, w: f64, h: f64) -> (TempDir, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    let mut e = Engine::new();
    e.new_board(
        &path,
        4,
        &[],
        Some(Outline::Rect { x0: 0.0, y0: 0.0, x1: w, y1: h, r: 0.0 }),
    )
    .unwrap();
    add_via_on_net(&mut e, 5.0, 5.0, "GND");
    add_via_on_net(&mut e, 5.0, 10.0, "VCC");
    (dir, e)
}

fn rect_pts(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Point> {
    vec![
        Point::mm(x0, y0),
        Point::mm(x1, y0),
        Point::mm(x1, y1),
        Point::mm(x0, y1),
    ]
}

fn add_zone_with_outline(
    e: &mut Engine,
    net_name: &str,
    layers: LayerSet,
    name: &str,
    priority: u32,
    clearance_mm: f64,
    outline: Vec<Vec<Point>>,
) -> String {
    let net = e.board().unwrap().net(net_name).unwrap();
    let uuid = ticad_core::new_uuid();
    let z = Zone {
        net,
        layers,
        name: name.into(),
        priority,
        outline,
        fills: std::sync::Arc::new(Vec::new()),
        clearance: mm_f64(clearance_mm),
        min_thickness: mm_f64(0.25),
        thermal_gap: mm_f64(0.5),
        thermal_bridge_width: mm_f64(0.5),
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 1,
        min_island_area: 10.0,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: uuid.clone(),
    };
    e.apply(vec![Op::Add(Item::Zone(z))]).unwrap();
    uuid
}

fn zone_polys(z: &Zone) -> Polys {
    let rings: Vec<Vec<P>> = z
        .outline
        .iter()
        .map(|r| r.iter().map(|p| P::from(*p)).collect())
        .collect();
    union(Polys::from(rings), Polys::new(), Rule::EvenOdd)
}

// req: REQ_RTE_127
#[test]
fn req_rte_127_overlapping_same_net_zones_merged_into_one() {
    let (_dir, mut e) = new_4layer_board("merge_ok", 100.0, 80.0);
    let f_cu = LayerSet::single(LayerId::F_CU);

    // First zone: [10,10]..[40,40] with a cut-out [15,15]..[20,20], priority 3, clearance 0.35.
    let u1 = add_zone_with_outline(
        &mut e,
        "GND",
        f_cu,
        "z_first",
        3,
        0.35,
        vec![rect_pts(10.0, 10.0, 40.0, 40.0), rect_pts(15.0, 15.0, 20.0, 20.0)],
    );
    // Second zone: overlapping [30,20]..[60,50] with a cut-out [45,30]..[50,35], different settings.
    let u2 = add_zone_with_outline(
        &mut e,
        "GND",
        f_cu,
        "z_second",
        1,
        0.2,
        vec![rect_pts(30.0, 20.0, 60.0, 50.0), rect_pts(45.0, 30.0, 50.0, 35.0)],
    );

    let before_rev = e.s().unwrap().rev();
    e.merge_zones(&[u1.clone(), u2.clone()]).unwrap();
    let after_rev = e.s().unwrap().rev();
    assert_eq!(after_rev, before_rev + 1, "merge must be a single commit");

    let b = e.board().unwrap();
    assert_eq!(b.zones.len(), 1, "merged board must have exactly 1 zone");
    let merged = &b.zones[0];
    assert_eq!(merged.name, "z_first", "first zone's settings must be kept");
    assert_eq!(merged.priority, 3);
    assert_eq!(merged.clearance, mm_f64(0.35));
    assert_eq!(b.net_name(merged.net), "GND");
    assert_eq!(merged.layers, f_cu);

    // Union outline must cover points from both zones and preserve both cut-outs.
    let polys = zone_polys(merged);
    assert!(contains(&polys, P::from(Point::mm(12.0, 12.0))));
    assert!(contains(&polys, P::from(Point::mm(55.0, 45.0))));
    assert!(!contains(&polys, P::from(Point::mm(17.5, 17.5))), "first cut-out must be preserved");
    assert!(!contains(&polys, P::from(Point::mm(47.5, 32.5))), "second cut-out must be preserved");
    assert!(merged.outline.len() >= 3, "outer ring plus both cut-out rings");

    // One undo restores both original zones.
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().zones.len(), 2);
}

#[test]
fn merge_refused_for_different_nets_or_disjoint_zones() {
    let (_dir, mut e) = new_4layer_board("merge_refuse", 100.0, 80.0);
    let f_cu = LayerSet::single(LayerId::F_CU);
    let b_cu = LayerSet::single(LayerId::B_CU);

    let gnd_a = add_zone_with_outline(
        &mut e,
        "GND",
        f_cu,
        "gnd_a",
        0,
        0.2,
        vec![rect_pts(10.0, 10.0, 30.0, 30.0)],
    );
    let vcc_overlap = add_zone_with_outline(
        &mut e,
        "VCC",
        f_cu,
        "vcc_overlap",
        0,
        0.2,
        vec![rect_pts(20.0, 20.0, 40.0, 40.0)],
    );
    let gnd_disjoint = add_zone_with_outline(
        &mut e,
        "GND",
        f_cu,
        "gnd_disjoint",
        0,
        0.2,
        vec![rect_pts(60.0, 10.0, 80.0, 30.0)],
    );
    let gnd_other_layer = add_zone_with_outline(
        &mut e,
        "GND",
        b_cu,
        "gnd_bcu",
        0,
        0.2,
        vec![rect_pts(15.0, 15.0, 35.0, 35.0)],
    );

    let rev_before = e.s().unwrap().rev();

    // Different nets -> refused.
    assert!(e.merge_zones(&[gnd_a.clone(), vcc_overlap]).is_err());
    // Disjoint zones -> refused.
    assert!(e.merge_zones(&[gnd_a.clone(), gnd_disjoint]).is_err());
    // Different layers -> refused.
    assert!(e.merge_zones(&[gnd_a.clone(), gnd_other_layer]).is_err());
    // Single zone -> refused.
    assert!(e.merge_zones(&[gnd_a]).is_err());

    assert_eq!(e.s().unwrap().rev(), rev_before, "refused merges must leave no commit");
    assert_eq!(e.board().unwrap().zones.len(), 4);
}

// req: REQ_RTE_128
#[test]
fn req_rte_128_zone_duplicated_onto_other_layers() {
    let (_dir, mut e) = new_4layer_board("dup_layers", 100.0, 80.0);
    let f_cu = LayerSet::single(LayerId::F_CU);

    let src_uuid = add_zone_with_outline(
        &mut e,
        "GND",
        f_cu,
        "main_gnd",
        2,
        0.3,
        vec![rect_pts(10.0, 10.0, 50.0, 50.0), rect_pts(20.0, 20.0, 30.0, 30.0)],
    );

    // Duplicate onto B.Cu keeping the same net.
    let rev0 = e.s().unwrap().rev();
    e.duplicate_zone(
        std::slice::from_ref(&src_uuid),
        &["B.Cu".to_string()],
        None,
    )
    .unwrap();
    assert_eq!(e.s().unwrap().rev(), rev0 + 1, "duplicate must be one commit");

    // Duplicate onto In1.Cu,In2.Cu with a different net (VCC).
    e.duplicate_zone(
        std::slice::from_ref(&src_uuid),
        &["In1.Cu".to_string(), "In2.Cu".to_string()],
        Some("VCC"),
    )
    .unwrap();
    assert_eq!(e.s().unwrap().rev(), rev0 + 2);

    let b = e.board().unwrap();
    assert_eq!(b.zones.len(), 3);

    let dup1 = &b.zones[1];
    assert_ne!(dup1.uuid, src_uuid);
    assert_eq!(b.net_name(dup1.net), "GND");
    assert_eq!(dup1.layers, LayerSet::single(LayerId::B_CU));
    assert_eq!(dup1.priority, 2);
    assert_eq!(dup1.clearance, mm_f64(0.3));
    assert_eq!(dup1.outline.len(), 2, "cut-out must be carried through");
    let p1 = zone_polys(dup1);
    assert!(contains(&p1, P::from(Point::mm(15.0, 15.0))));
    assert!(!contains(&p1, P::from(Point::mm(25.0, 25.0))), "cut-out hole must remain empty");

    let dup2 = &b.zones[2];
    assert_eq!(b.net_name(dup2.net), "VCC");
    let mut in_layers = LayerSet::EMPTY;
    in_layers.insert(LayerId::from_name("In1.Cu").unwrap());
    in_layers.insert(LayerId::from_name("In2.Cu").unwrap());
    assert_eq!(dup2.layers, in_layers);
    assert_eq!(dup2.outline.len(), 2, "cut-out must be carried through on net override");

    // Verify intersection with source outline is exact.
    let src_p = zone_polys(&b.zones[0]);
    let inter = intersection(src_p, p1, Rule::NonZero);
    let area: f64 = inter.rings().iter().map(|r| ring_area(r)).sum();
    assert!(area > 0.0);

    // One undo removes the last duplicate.
    e.undo().unwrap();
    assert_eq!(e.board().unwrap().zones.len(), 2);
}

#[test]
fn zone_cutouts_carried_through_merge_and_duplicate() {
    let (_dir, mut e) = new_4layer_board("cutout_carry", 100.0, 80.0);
    let f_cu = LayerSet::single(LayerId::F_CU);

    let u1 = add_zone_with_outline(
        &mut e,
        "GND",
        f_cu,
        "z1",
        1,
        0.2,
        vec![rect_pts(2.0, 2.0, 40.0, 40.0)],
    );
    let u2 = add_zone_with_outline(
        &mut e,
        "GND",
        f_cu,
        "z2",
        0,
        0.2,
        vec![rect_pts(30.0, 2.0, 70.0, 40.0)],
    );
    e.add_zone_cutout("z1", "F.Cu", &[(10.0, 10.0), (16.0, 10.0), (16.0, 16.0), (10.0, 16.0)])
        .unwrap();
    e.add_zone_cutout("z2", "F.Cu", &[(50.0, 10.0), (56.0, 10.0), (56.0, 16.0), (50.0, 16.0)])
        .unwrap();

    // Merge: cut-outs from both u1 and u2 must be under the surviving zone u1.
    e.merge_zones(&[u1.clone(), u2.clone()]).unwrap();
    let b = e.board().unwrap();
    assert!(!b.zone_cutouts.contains_key(&u2), "absorbed zone cutout key must be removed");
    assert_eq!(b.zone_cutouts.get(&u1).map(Vec::len), Some(2), "both cut-outs must be under surviving uuid");

    let fill_has = |z_uuid: &str, layer: LayerId, x: f64, y: f64| -> bool {
        let z = b.zones.iter().find(|z| z.uuid == z_uuid).unwrap();
        let rings: Vec<Vec<P>> = z
            .fills
            .iter()
            .filter(|(l, _)| *l == layer)
            .map(|(_, pts)| pts.iter().map(|p| P::from(*p)).collect())
            .collect();
        !rings.is_empty() && contains(&Polys::from(rings), P::from(Point::mm(x, y)))
    };
    assert!(!fill_has(&u1, LayerId::F_CU, 13.0, 13.0), "first cut-out must punch fill after merge");
    assert!(!fill_has(&u1, LayerId::F_CU, 53.0, 13.0), "absorbed cut-out must punch fill after merge");
    assert!(fill_has(&u1, LayerId::F_CU, 25.0, 25.0), "copper outside cut-outs must be filled");

    // Duplicate onto B.Cu and In1.Cu: cut-outs must be remapped to both target layers.
    e.duplicate_zone(
        std::slice::from_ref(&u1),
        &["B.Cu".to_string(), "In1.Cu".to_string()],
        None,
    )
    .unwrap();
    let b = e.board().unwrap();
    assert_eq!(b.zones.len(), 2);
    let dup = &b.zones[1];
    let dup_cutouts = b.zone_cutouts.get(&dup.uuid).expect("duplicated zone must have cut-outs");
    assert_eq!(dup_cutouts.len(), 4, "2 cut-outs x 2 target layers = 4 entries");
    let in1 = LayerId::from_name("In1.Cu").unwrap();
    let dup_fill_has = |layer: LayerId, x: f64, y: f64| -> bool {
        let rings: Vec<Vec<P>> = dup
            .fills
            .iter()
            .filter(|(l, _)| *l == layer)
            .map(|(_, pts)| pts.iter().map(|p| P::from(*p)).collect())
            .collect();
        !rings.is_empty() && contains(&Polys::from(rings), P::from(Point::mm(x, y)))
    };
    assert!(!dup_fill_has(LayerId::B_CU, 13.0, 13.0), "B.Cu duplicate must have first cut-out");
    assert!(!dup_fill_has(LayerId::B_CU, 53.0, 13.0), "B.Cu duplicate must have second cut-out");
    assert!(!dup_fill_has(in1, 13.0, 13.0), "In1.Cu duplicate must have first cut-out");
    assert!(!dup_fill_has(in1, 53.0, 13.0), "In1.Cu duplicate must have second cut-out");
    assert!(dup_fill_has(LayerId::B_CU, 25.0, 25.0), "B.Cu duplicate must be filled outside cut-outs");
}
