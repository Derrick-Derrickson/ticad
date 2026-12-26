//! T2.502: Overlapping zone outlines (REQ_RUL_048) and inter-layer clearance (REQ_RUL_049).

use std::sync::Arc;

use ticad_drc::check::{Check, Ctx, Registry};
use ticad_drc::checks::interlayer::InterLayerCheck;
use ticad_drc::{run_board, DrcConfig, DrcMode, DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::board::{Keepout, Track, TrackGeom, Via, Zone, ZoneConnection};
use ticad_model::stack::{LayerStack, StackKind};
use ticad_model::*;

const MM: Nm = 1_000_000;

fn in1_cu() -> LayerId {
    LayerId::from_name("In1.Cu").expect("In1.Cu")
}

fn base_board_2layer() -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef {
            id,
            kind: "signal".into(),
            user_name: None,
            function: None,
        });
    }
    let rules = Arc::make_mut(&mut b.rules);
    rules.clearance = 100_000;
    rules.min_copper_edge_clearance = 0;
    rules.min_track_width = 50_000;
    rules.min_via_diameter = 100_000;
    rules.min_through_hole = 50_000;
    rules.min_annular_ring = 10_000;
    rules.min_hole_to_hole = 0;
    rules.min_resolved_spokes = 0;
    b
}

fn rect_ring(x0: Nm, y0: Nm, x1: Nm, y1: Nm) -> Vec<Point> {
    vec![
        Point::new(x0, y0),
        Point::new(x1, y0),
        Point::new(x1, y1),
        Point::new(x0, y1),
    ]
}

fn make_zone(uuid: &str, net: NetId, layers: LayerSet, outline: Vec<Vec<Point>>) -> Zone {
    Zone {
        net,
        layers,
        name: uuid.into(),
        priority: 0,
        outline,
        fills: Arc::new(Vec::new()),
        clearance: 200_000,
        min_thickness: 100_000,
        thermal_gap: 200_000,
        thermal_bridge_width: 200_000,
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: uuid.into(),
    }
}

fn zone_overlap_violations(v: &[Violation]) -> Vec<&Violation> {
    v.iter().filter(|x| x.kind == "zones_intersect").collect()
}

fn interlayer_violations(v: &[Violation]) -> Vec<&Violation> {
    v.iter()
        .filter(|x| x.kind == "inter_layer_clearance")
        .collect()
}

// req: REQ_RUL_048
#[test]
fn req_rul_048_overlapping_outlines_of_different_net_zones_flagged() {
    let mut b = base_board_2layer();
    let gnd = b.intern_net("GND");
    let vcc = b.intern_net("VCC");
    let sig = b.intern_net("SIG");

    // 1. Overlapping zones of different nets on F.Cu -> MUST flag.
    b.zones.push(make_zone(
        "z-gnd-1",
        gnd,
        LayerSet::single(LayerId::F_CU),
        vec![rect_ring(0, 0, 10 * MM, 10 * MM)],
    ));
    b.zones.push(make_zone(
        "z-vcc-1",
        vcc,
        LayerSet::single(LayerId::F_CU),
        vec![rect_ring(5 * MM, 5 * MM, 15 * MM, 15 * MM)],
    ));

    // 2. Overlapping zones of the SAME net on F.Cu -> must NOT flag.
    b.zones.push(make_zone(
        "z-gnd-2",
        gnd,
        LayerSet::single(LayerId::F_CU),
        vec![rect_ring(MM, MM, 4 * MM, 4 * MM)],
    ));

    // 3. Overlapping XY outlines on DIFFERENT layers (B.Cu vs F.Cu) -> must NOT flag.
    b.zones.push(make_zone(
        "z-sig-bcu",
        sig,
        LayerSet::single(LayerId::B_CU),
        vec![rect_ring(0, 0, 10 * MM, 10 * MM)],
    ));

    // 4. Touching at edge only (x = 10mm) with different net on F.Cu -> must NOT flag.
    b.zones.push(make_zone(
        "z-sig-touch",
        sig,
        LayerSet::single(LayerId::F_CU),
        vec![rect_ring(10 * MM, 0, 14 * MM, 4 * MM)],
    ));

    // 5. Keepout zone overlapping z-gnd-1 -> must NOT flag as zone outline overlap.
    let mut keepout_zone = make_zone(
        "z-keepout",
        NetId::NONE,
        LayerSet::single(LayerId::F_CU),
        vec![rect_ring(0, 0, 3 * MM, 3 * MM)],
    );
    keepout_zone.keepout = Some(Keepout {
        tracks: true,
        vias: true,
        pads: true,
        copperpour: true,
        footprints: false,
        height: None,
        keep_in: None,
        stencil: None,
    });
    b.zones.push(keepout_zone);

    // 6. Zone with a hole: z-sig-in-hole sits wholly inside the hole of z-gnd-holed -> must NOT flag.
    b.zones.push(make_zone(
        "z-gnd-holed",
        gnd,
        LayerSet::single(LayerId::F_CU),
        vec![
            rect_ring(30 * MM, 0, 50 * MM, 20 * MM),
            rect_ring(34 * MM, 4 * MM, 46 * MM, 16 * MM),
        ],
    ));
    b.zones.push(make_zone(
        "z-sig-in-hole",
        sig,
        LayerSet::single(LayerId::F_CU),
        vec![rect_ring(36 * MM, 6 * MM, 44 * MM, 14 * MM)],
    ));

    let all = run_board(&b, &DrcOptions::default());
    let hits = zone_overlap_violations(&all);
    assert_eq!(hits.len(), 1, "expected exactly 1 zone overlap violation, got {hits:?}");
    let v = hits[0];
    assert_eq!(v.layer, Some(LayerId::F_CU));
    assert!(
        v.item_uuids.contains(&"z-gnd-1".to_owned())
            && v.item_uuids.contains(&"z-vcc-1".to_owned()),
        "expected z-gnd-1 and z-vcc-1 in violation, got {:?}",
        v.item_uuids
    );
}

fn board_3layer_with_dielectric(d1_nm: Nm, d2_nm: Nm) -> Board {
    let mut b = Board::new();
    for (id, name) in [
        (LayerId::F_CU, "F.Cu"),
        (in1_cu(), "In1.Cu"),
        (LayerId::B_CU, "B.Cu"),
    ] {
        b.layers.push(LayerDef {
            id,
            kind: "signal".into(),
            user_name: Some(name.into()),
            function: None,
        });
    }
    let mut stack = LayerStack::default_for(
        &["F.Cu".into(), "In1.Cu".into(), "B.Cu".into()],
        1_000_000,
    );
    // Set explicit dielectric thicknesses between F.Cu / In1.Cu and In1.Cu / B.Cu.
    let mut dielectrics = stack
        .layers
        .iter_mut()
        .filter(|l| l.kind == StackKind::Dielectric);
    if let Some(d1) = dielectrics.next() {
        d1.slab.thickness = d1_nm;
    }
    if let Some(d2) = dielectrics.next() {
        d2.slab.thickness = d2_nm;
    }
    b.stack = stack;

    let rules = Arc::make_mut(&mut b.rules);
    rules.clearance = 50_000;
    rules.min_copper_edge_clearance = 0;
    rules.min_track_width = 50_000;
    rules.min_via_diameter = 100_000;
    rules.min_through_hole = 50_000;
    rules.min_annular_ring = 10_000;
    rules.min_hole_to_hole = 0;
    rules.min_resolved_spokes = 0;
    b
}

fn add_track(b: &mut Board, uuid: &str, net: NetId, layer: LayerId, a: Point, c: Point, width: Nm) {
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a, b: c },
        width,
        layer,
        net,
        uuid: uuid.into(),
        locked: false,
    });
}

// req: REQ_RUL_049
#[test]
fn req_rul_049_adjacent_layer_copper_below_interlayer_clearance_flagged() {
    // F.Cu <-> In1.Cu dielectric = 100 um (100_000 nm).
    // In1.Cu <-> B.Cu dielectric = 400 um (400_000 nm).
    let mut b = board_3layer_with_dielectric(100_000, 400_000);
    let net_a = b.intern_net("HV");
    let net_b = b.intern_net("LV");

    // Overlapping XY tracks on F.Cu and In1.Cu (different nets) -> d_3d = 100 um.
    add_track(
        &mut b,
        "t-fcu-overlap",
        net_a,
        LayerId::F_CU,
        Point::new(0, 0),
        Point::new(5 * MM, 0),
        100_000,
    );
    add_track(
        &mut b,
        "t-in1-overlap",
        net_b,
        in1_cu(),
        Point::new(0, 0),
        Point::new(5 * MM, 0),
        100_000,
    );

    // Offset XY tracks on F.Cu and In1.Cu: edge-to-edge XY gap = 200 um, d_z = 100 um
    // -> d_3d = sqrt(200^2 + 100^2) ~= 223.6 um < 250 um -> MUST flag.
    // Track width = 100 um (radius 50 um): centers at y = 10mm and y = 10.3mm => XY gap = 200 um.
    add_track(
        &mut b,
        "t-fcu-diag",
        net_a,
        LayerId::F_CU,
        Point::new(0, 10 * MM),
        Point::new(5 * MM, 10 * MM),
        100_000,
    );
    add_track(
        &mut b,
        "t-in1-diag",
        net_b,
        in1_cu(),
        Point::new(0, 10 * MM + 300_000),
        Point::new(5 * MM, 10 * MM + 300_000),
        100_000,
    );

    // Offset XY tracks on F.Cu and In1.Cu with XY gap = 300 um, d_z = 100 um
    // -> d_3d = sqrt(300^2 + 100^2) ~= 316.2 um >= 250 um -> must NOT flag.
    add_track(
        &mut b,
        "t-fcu-far",
        net_a,
        LayerId::F_CU,
        Point::new(0, 20 * MM),
        Point::new(5 * MM, 20 * MM),
        100_000,
    );
    add_track(
        &mut b,
        "t-in1-far",
        net_b,
        in1_cu(),
        Point::new(0, 20 * MM + 400_000),
        Point::new(5 * MM, 20 * MM + 400_000),
        100_000,
    );

    // Same-net overlapping tracks on F.Cu and In1.Cu -> must NOT flag.
    add_track(
        &mut b,
        "t-fcu-same",
        net_a,
        LayerId::F_CU,
        Point::new(0, 30 * MM),
        Point::new(5 * MM, 30 * MM),
        100_000,
    );
    add_track(
        &mut b,
        "t-in1-same",
        net_a,
        in1_cu(),
        Point::new(0, 30 * MM),
        Point::new(5 * MM, 30 * MM),
        100_000,
    );

    // Overlapping XY tracks on In1.Cu and B.Cu where dielectric = 400 um >= 250 um -> must NOT flag.
    add_track(
        &mut b,
        "t-in1-thick",
        net_a,
        in1_cu(),
        Point::new(0, 40 * MM),
        Point::new(5 * MM, 40 * MM),
        100_000,
    );
    add_track(
        &mut b,
        "t-bcu-thick",
        net_b,
        LayerId::B_CU,
        Point::new(0, 40 * MM),
        Point::new(5 * MM, 40 * MM),
        100_000,
    );

    // Non-adjacent layers (F.Cu and B.Cu) -> must NOT flag.
    add_track(
        &mut b,
        "t-fcu-nonadj",
        net_a,
        LayerId::F_CU,
        Point::new(0, 50 * MM),
        Point::new(5 * MM, 50 * MM),
        100_000,
    );
    add_track(
        &mut b,
        "t-bcu-nonadj",
        net_b,
        LayerId::B_CU,
        Point::new(0, 50 * MM),
        Point::new(5 * MM, 50 * MM),
        100_000,
    );

    // First: without any inter_layer_clearance rule, check is disabled and returns 0 violations.
    let idx = CopperIndex::build(&b);
    let opts = DrcOptions::default();
    assert!(
        !InterLayerCheck.enabled(&Ctx::new(&b, &idx, &opts)),
        "InterLayerCheck must be disabled (zero cost) when no inter_layer_clearance rule exists"
    );
    assert!(interlayer_violations(&run_board(&b, &opts)).is_empty());

    // Now add the inter_layer_clearance rule (0.25 mm = 250_000 nm).
    b.custom_rules = r#"(version 1)
(rule "z_clear"
  (constraint inter_layer_clearance (min 0.25mm)))
"#
    .into();

    let idx = CopperIndex::build(&b);
    assert!(InterLayerCheck.enabled(&Ctx::new(&b, &idx, &opts)));
    let all = run_board(&b, &opts);
    let hits = interlayer_violations(&all);
    assert_eq!(hits.len(), 2, "expected 2 inter_layer_clearance violations, got {hits:?}");

    // First violation: overlapping tracks (actual = 100_000 nm).
    let v0 = hits
        .iter()
        .find(|v| v.item_uuids.contains(&"t-fcu-overlap".to_owned()))
        .expect("overlap violation");
    assert_eq!(v0.required, Some(250_000));
    assert_eq!(v0.actual, Some(100_000));

    // Second violation: diagonal tracks (actual ~= 223_607 nm).
    let v1 = hits
        .iter()
        .find(|v| v.item_uuids.contains(&"t-fcu-diag".to_owned()))
        .expect("diagonal violation");
    assert_eq!(v1.required, Some(250_000));
    let actual_diag = v1.actual.expect("actual 3D distance");
    assert!(
        (actual_diag - 223_607).abs() <= 2_000,
        "expected ~223607 nm, got {actual_diag}"
    );
}

#[test]
fn zone_overlap_and_interlayer_region_scope_and_determinism() {
    let mut b = board_3layer_with_dielectric(100_000, 400_000);
    let net_a = b.intern_net("A");
    let net_b = b.intern_net("B");

    b.zones.push(make_zone(
        "za",
        net_a,
        LayerSet::single(LayerId::F_CU),
        vec![rect_ring(0, 0, 4 * MM, 4 * MM)],
    ));
    b.zones.push(make_zone(
        "zb",
        net_b,
        LayerSet::single(LayerId::F_CU),
        vec![rect_ring(2 * MM, 2 * MM, 6 * MM, 6 * MM)],
    ));
    add_track(
        &mut b,
        "ta",
        net_a,
        LayerId::F_CU,
        Point::new(20 * MM, 20 * MM),
        Point::new(25 * MM, 20 * MM),
        100_000,
    );
    add_track(
        &mut b,
        "tb",
        net_b,
        in1_cu(),
        Point::new(20 * MM, 20 * MM),
        Point::new(25 * MM, 20 * MM),
        100_000,
    );
    b.custom_rules = r#"(version 1)
(rule "z_clear"
  (constraint inter_layer_clearance (min 0.25mm)))
"#
    .into();

    let reg = Registry::default_checks();
    let idx = CopperIndex::build(&b);
    let opts = DrcOptions::default();
    let full = reg.run(&Ctx::new(&b, &idx, &opts), None);
    assert_eq!(zone_overlap_violations(&full).len(), 1);
    assert_eq!(interlayer_violations(&full).len(), 1);

    let region = Rect::from_points(Point::new(0, 0), Point::new(10 * MM, 10 * MM));
    let expected: Vec<Violation> = full
        .into_iter()
        .filter(|v| region.contains(v.pos))
        .collect();
    let scoped = reg.run(&Ctx::new(&b, &idx, &opts), Some(region));
    assert_eq!(scoped, expected);
}

#[test]
fn different_priority_overlapping_zones_not_flagged() {
    let mut b = base_board_2layer();
    let gnd = b.intern_net("GND");
    let vcc = b.intern_net("VCC");

    let mut z_low = make_zone(
        "z-gnd-low",
        gnd,
        LayerSet::single(LayerId::F_CU),
        vec![rect_ring(0, 0, 10 * MM, 10 * MM)],
    );
    z_low.priority = 0;

    let mut z_high = make_zone(
        "z-vcc-high",
        vcc,
        LayerSet::single(LayerId::F_CU),
        vec![rect_ring(2 * MM, 2 * MM, 8 * MM, 8 * MM)],
    );
    z_high.priority = 1;

    b.zones.push(z_low);
    b.zones.push(z_high);

    let all = run_board(&b, &DrcOptions::default());
    let hits = zone_overlap_violations(&all);
    assert!(
        hits.is_empty(),
        "overlapping different-net zones with different priorities must not be flagged, got {hits:?}"
    );
}

#[test]
fn close_different_net_vias_not_duplicated_by_interlayer() {
    let mut b = board_3layer_with_dielectric(100_000, 400_000);
    let net_a = b.intern_net("HV");
    let net_b = b.intern_net("LV");

    for (uuid, net, x) in [("via-a", net_a, 0), ("via-b", net_b, 400_000)] {
        b.vias.push(Via {
            uuid: uuid.into(),
            net,
            pos: Point::new(x, 0),
            size: 300_000,
            drill: 150_000,
            layers: (LayerId::F_CU, LayerId::B_CU),
            locked: false,
            unused: Default::default(),
            padstack: Default::default(),
            drill_info: Default::default(),
        });
    }

    b.custom_rules = r#"(version 1)
(rule "z_clear"
  (constraint inter_layer_clearance (min 0.25mm)))
"#
    .into();

    let all = run_board(&b, &DrcOptions::default());
    let hits = interlayer_violations(&all);
    assert!(
        hits.is_empty(),
        "through-vias sharing adjacent layers must not be reported by inter_layer_clearance, got {hits:?}"
    );
}

#[test]
fn interlayer_honours_drc_config_mode() {
    let mut b = board_3layer_with_dielectric(100_000, 400_000);
    let net_a = b.intern_net("HV");
    let net_b = b.intern_net("LV");

    add_track(
        &mut b,
        "ta",
        net_a,
        LayerId::F_CU,
        Point::new(0, 0),
        Point::new(5 * MM, 0),
        100_000,
    );
    add_track(
        &mut b,
        "tb",
        net_b,
        in1_cu(),
        Point::new(0, 0),
        Point::new(5 * MM, 0),
        100_000,
    );
    b.custom_rules = r#"(version 1)
(rule "z_clear"
  (constraint inter_layer_clearance (min 0.25mm)))
"#
    .into();

    let mut cfg = DrcConfig::from_board(&b);
    cfg.set_enabled("z_clear", DrcMode::Online, false);
    b.drc_config = cfg.to_json();

    let idx = CopperIndex::build(&b);
    let batch_opts = DrcOptions {
        mode: DrcMode::Batch,
        ..Default::default()
    };
    let online_opts = DrcOptions {
        mode: DrcMode::Online,
        ..Default::default()
    };

    assert!(InterLayerCheck.enabled(&Ctx::new(&b, &idx, &batch_opts)));
    assert!(!InterLayerCheck.enabled(&Ctx::new(&b, &idx, &online_opts)));

    assert_eq!(interlayer_violations(&run_board(&b, &batch_opts)).len(), 1);
    assert!(interlayer_violations(&run_board(&b, &online_opts)).is_empty());
}
