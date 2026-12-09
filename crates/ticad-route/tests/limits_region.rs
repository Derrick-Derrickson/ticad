//! Acceptance tests for T2.480: region-dependent rules and layer restrictions while routing.

use std::sync::Arc;
use ticad_core::{snapshot::Part, Snapshot};
use ticad_geom::CopperIndex;
use ticad_model::*;
use ticad_route::{Outcome, Route, RouteSettings, Start};

const MM: Nm = 1_000_000;

fn board_with_layers(layers: &[LayerId]) -> Board {
    let mut b = Board::new();
    for &id in layers {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    let r = Arc::make_mut(&mut b.rules);
    r.clearance = 300_000;
    r.track_width = 300_000;
    r.min_track_width = 100_000;
    r.min_clearance = 100_000;
    r.min_via_diameter = 600_000;
    r.min_through_hole = 300_000;
    r.min_annular_ring = 150_000;
    r.via_size = 600_000;
    r.via_drill = 300_000;
    b
}

fn rect_zone(name: &str, layers: LayerSet, x0: Nm, y0: Nm, x1: Nm, y1: Nm) -> Zone {
    Zone {
        net: NetId::NONE,
        layers,
        name: name.into(),
        priority: 0,
        outline: vec![vec![
            Point::new(x0, y0),
            Point::new(x1, y0),
            Point::new(x1, y1),
            Point::new(x0, y1),
        ]],
        fills: Default::default(),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: format!("zone-{name}"),
    }
}

// req: REQ_RTE_037
#[test]
fn req_rte_037_width_and_clearance_change_as_route_crosses_rule_area() {
    let mut b = board_with_layers(&[LayerId::F_CU, LayerId::B_CU]);
    let _sig = b.intern_net("SIG");
    let obs = b.intern_net("OBS");

    // Rule area BGA_AREA: x in [5mm, 15mm], y in [-5mm, 5mm] on F.Cu.
    b.zones.push(rect_zone("BGA_AREA", LayerSet::single(LayerId::F_CU), 5 * MM, -5 * MM, 15 * MM, 5 * MM));

    // Inside BGA_AREA: narrower width (0.15mm) and tighter clearance (0.10mm).
    // Outside BGA_AREA: board defaults (0.30mm width, 0.30mm clearance).
    b.custom_rules = r#"(version 1)
(rule "bga_width"
    (condition "A.insideArea('BGA_AREA')")
    (constraint track_width (min 0.10mm) (opt 0.15mm) (max 0.20mm)))
(rule "bga_clearance"
    (condition "A.insideArea('BGA_AREA')")
    (constraint clearance (min 0.10mm)))
"#
    .into();

    // Obstacle inside BGA_AREA at y = 0.25mm, width = 0.10mm (bottom edge y = 0.20mm).
    // Route inside BGA_AREA at y = 0, width = 0.15mm (top edge y = 0.075mm) -> gap = 0.125mm.
    // Legal under BGA_AREA's 0.10mm clearance, would be illegal under outside 0.30mm clearance.
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a: Point::new(7 * MM, 250_000), b: Point::new(13 * MM, 250_000) },
        width: 100_000,
        layer: LayerId::F_CU,
        net: obs,
        locked: false,
        uuid: "obs-inside".into(),
    });

    let idx = Arc::new(CopperIndex::build(&b));
    let snap = Arc::new(Snapshot::new(1, Arc::new(b)).with_part(1, Part::Index(idx)));

    // 1. Cross from outside (0, 0) into BGA_AREA to (10mm, 0): must split at x = 5mm.
    let mut route = Route::begin_on(
        snap.clone(),
        Start::Point { at: Point::new(0, 0), layer: LayerId::F_CU, net: Some("SIG") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    assert_eq!(route.width, 300_000);
    assert_eq!(route.clearance, 300_000);

    let out1 = route.step(Point::new(10 * MM, 0));
    assert!(matches!(out1, Outcome::Accepted { head, .. } if head == Point::new(10 * MM, 0)), "unexpected outcome: {out1:?}");
    assert_eq!(route.tracks.len(), 2, "segment crossing boundary must split into 2");
    assert_eq!(route.tracks[0].geom, TrackGeom::Segment { a: Point::new(0, 0), b: Point::new(5 * MM, 0) });
    assert_eq!(route.tracks[0].width, 300_000, "outside part must use outside width 0.30mm");
    assert_eq!(route.tracks[1].geom, TrackGeom::Segment { a: Point::new(5 * MM, 0), b: Point::new(10 * MM, 0) });
    assert_eq!(route.tracks[1].width, 150_000, "inside part must use BGA_AREA width 0.15mm");
    assert_eq!(route.width, 150_000);
    assert_eq!(route.clearance, 100_000);

    // 2. Cross out of BGA_AREA from (10mm, 0) to (20mm, 0): must split at x = 15mm.
    let out2 = route.step(Point::new(20 * MM, 0));
    assert!(matches!(out2, Outcome::Accepted { head, .. } if head == Point::new(20 * MM, 0)), "unexpected outcome: {out2:?}");
    assert_eq!(route.tracks.len(), 4, "segment exiting boundary must split into 2");
    assert_eq!(route.tracks[2].geom, TrackGeom::Segment { a: Point::new(10 * MM, 0), b: Point::new(15 * MM, 0) });
    assert_eq!(route.tracks[2].width, 150_000, "inside part must use BGA_AREA width 0.15mm");
    assert_eq!(route.tracks[3].geom, TrackGeom::Segment { a: Point::new(15 * MM, 0), b: Point::new(20 * MM, 0) });
    assert_eq!(route.tracks[3].width, 300_000, "outside part must restore outside width 0.30mm");
    assert_eq!(route.width, 300_000);
    assert_eq!(route.clearance, 300_000);

    // 3. Outside BGA_AREA, an obstacle at y = 0.30mm (gap <= 0.20mm even at min width)
    // must still be rejected with 0.30mm required.
    let mut b2 = (*snap.board).clone();
    b2.tracks.push(Track {
        geom: TrackGeom::Segment { a: Point::new(MM, 300_000), b: Point::new(3 * MM, 300_000) },
        width: 100_000,
        layer: LayerId::F_CU,
        net: obs,
        locked: false,
        uuid: "obs-outside".into(),
    });
    let idx2 = Arc::new(CopperIndex::build(&b2));
    let snap2 = Arc::new(Snapshot::new(1, Arc::new(b2)).with_part(1, Part::Index(idx2)));
    let mut r2 = Route::begin_on(
        snap2,
        Start::Point { at: Point::new(0, 0), layer: LayerId::F_CU, net: Some("SIG") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    let rej = r2.step(Point::new(10 * MM, 0));
    match rej {
        Outcome::Rejected { blocker, .. } => {
            assert_eq!(blocker.required, 300_000, "outside part must enforce outside clearance 0.30mm");
        }
        other => panic!("expected rejection on outside clearance violation, got {other:?}"),
    }
}

// req: REQ_RTE_038
#[test]
fn req_rte_038_routing_restricted_to_layers_permitted_for_net_class() {
    let in1 = LayerId::from_name("In1.Cu").unwrap();
    let in2 = LayerId::from_name("In2.Cu").unwrap();
    let mut b = board_with_layers(&[LayerId::F_CU, in1, in2, LayerId::B_CU]);
    let _rf = b.intern_net("RF_1");
    let _sig = b.intern_net("SIG");

    {
        let r = Arc::make_mut(&mut b.rules);
        r.netclasses_mut().push(NetClass {
            name: "RF".into(),
            clearance: None,
            track_width: None,
            via_diameter: None,
            via_drill: None,
            diff_pair_gap: None,
            microvia_diameter: None,
            microvia_drill: None,
            diff_pair_width: None,
            diff_pair_via_gap: None,
            priority: Some(1),
            patterns: vec!["RF_*".into()],
        });
        r.net_to_class_mut().insert("RF_1".into(), vec![0]);
    }

    b.zones.push(rect_zone("NO_BCU_AREA", LayerSet::single(LayerId::B_CU), 5 * MM, -5 * MM, 15 * MM, 5 * MM));

    b.custom_rules = r#"(version 1)
(rule "rf_outer_only"
    (condition "A.NetClass == 'RF'")
    (constraint routing_layers (allowed F.Cu B.Cu)))
(rule "sig_no_bcu_in_area"
    (layer B.Cu)
    (condition "A.NetName == 'SIG' && A.insideArea('NO_BCU_AREA')")
    (constraint disallow track))
"#
    .into();

    let idx = Arc::new(CopperIndex::build(&b));
    let snap = Arc::new(Snapshot::new(1, Arc::new(b)).with_part(1, Part::Index(idx)));

    // 1. Refuse start on unpermitted inner layer, naming permitted layers F.Cu and B.Cu.
    let err = Route::begin_on(
        snap.clone(),
        Start::Point { at: Point::new(0, 0), layer: in1, net: Some("RF_1") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap_err();
    assert!(
        err.0.contains("F.Cu") && err.0.contains("B.Cu"),
        "start error must name permitted layers F.Cu, B.Cu; got: {}",
        err.0
    );

    // 2. Start on permitted F.Cu succeeds; layer change (via) to In1.Cu is refused naming F.Cu, B.Cu.
    let mut rf_route = Route::begin_on(
        snap.clone(),
        Start::Point { at: Point::new(0, 0), layer: LayerId::F_CU, net: Some("RF_1") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    match rf_route.via_on_snapshot(in1) {
        Outcome::Rejected { blocker, furthest } => {
            assert_eq!(furthest, Point::new(0, 0));
            assert!(
                blocker.what.contains("F.Cu") && blocker.what.contains("B.Cu"),
                "via rejection must name permitted layers F.Cu, B.Cu; got: {}",
                blocker.what
            );
        }
        other => panic!("expected via to In1.Cu to be rejected, got {other:?}"),
    }

    // Layer change to permitted B.Cu succeeds.
    assert!(matches!(rf_route.via_on_snapshot(LayerId::B_CU), Outcome::Accepted { .. }));

    // 3. Step into an area where B.Cu is forbidden for SIG is refused, naming permitted layers.
    let mut sig_route = Route::begin_on(
        snap.clone(),
        Start::Point { at: Point::new(0, 0), layer: LayerId::B_CU, net: Some("SIG") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    match sig_route.step(Point::new(10 * MM, 0)) {
        Outcome::Rejected { blocker, furthest } => {
            assert_eq!(furthest, Point::new(0, 0));
            assert!(
                blocker.what.contains("F.Cu")
                    && blocker.what.contains("In1.Cu")
                    && blocker.what.contains("In2.Cu"),
                "step rejection must name permitted layers F.Cu, In1.Cu, In2.Cu; got: {}",
                blocker.what
            );
        }
        other => panic!("expected step into NO_BCU_AREA on B.Cu to be rejected, got {other:?}"),
    }

    // 4. SIG is still permitted on In1.Cu outside NO_BCU_AREA.
    let mut sig_inner = Route::begin_on(
        snap,
        Start::Point { at: Point::new(0, 0), layer: in1, net: Some("SIG") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    assert!(matches!(sig_inner.step(Point::new(4 * MM, 0)), Outcome::Accepted { .. }));
}

#[test]
fn explicit_width_preserved_on_board_with_unrelated_copper_zone() {
    let mut b = board_with_layers(&[LayerId::F_CU, LayerId::B_CU]);
    let gnd = b.intern_net("GND");
    let _sig = b.intern_net("SIG");

    let mut pour = rect_zone("GND", LayerSet::single(LayerId::F_CU), 5 * MM, -5 * MM, 15 * MM, 5 * MM);
    pour.net = gnd;
    b.zones.push(pour);

    let idx = Arc::new(CopperIndex::build(&b));
    let snap = Arc::new(Snapshot::new(1, Arc::new(b)).with_part(1, Part::Index(idx)));

    let explicit_w = 500_000;
    let mut route = Route::begin_on(
        snap.clone(),
        Start::Point { at: Point::new(0, 0), layer: LayerId::F_CU, net: Some("SIG") },
        None,
        Some(explicit_w),
        RouteSettings::default(),
    )
    .unwrap();
    assert_eq!(route.width, explicit_w);

    let out1 = route.step(Point::new(2 * MM, 0));
    assert!(matches!(out1, Outcome::Accepted { head, .. } if head == Point::new(2 * MM, 0)), "unexpected outcome: {out1:?}");
    let out2 = route.step(Point::new(4 * MM, 0));
    assert!(matches!(out2, Outcome::Accepted { head, .. } if head == Point::new(4 * MM, 0)), "unexpected outcome: {out2:?}");
    assert_eq!(route.tracks.len(), 2);
    assert_eq!(route.tracks[0].width, explicit_w);
    assert_eq!(route.tracks[1].width, explicit_w);

    let mut route_to = Route::begin_on(
        snap.clone(),
        Start::Point { at: Point::new(0, 0), layer: LayerId::F_CU, net: Some("SIG") },
        None,
        Some(explicit_w),
        RouteSettings::default(),
    )
    .unwrap();
    let idx = snap.index().unwrap();
    let to1 = route_to.to(&snap.board, idx, Point::new(2 * MM, 0));
    assert!(matches!(to1, Outcome::Accepted { head, .. } if head == Point::new(2 * MM, 0)), "unexpected outcome: {to1:?}");
    let to2 = route_to.to(&snap.board, idx, Point::new(4 * MM, 0));
    assert!(matches!(to2, Outcome::Accepted { head, .. } if head == Point::new(4 * MM, 0)), "unexpected outcome: {to2:?}");
    assert_eq!(route_to.tracks.len(), 2);
    assert_eq!(route_to.tracks[0].width, explicit_w);
    assert_eq!(route_to.tracks[1].width, explicit_w);
}

#[test]
fn head_region_width_preserved_when_crossing_rule_area() {
    let mut b = board_with_layers(&[LayerId::F_CU, LayerId::B_CU]);
    let _sig = b.intern_net("SIG");

    // CLR_AREA: x in [5mm, 10mm] changes only clearance.
    // WID_AREA: x in [10mm, 15mm] changes track width to 0.45mm.
    b.zones.push(rect_zone("CLR_AREA", LayerSet::single(LayerId::F_CU), 5 * MM, -5 * MM, 10 * MM, 5 * MM));
    b.zones.push(rect_zone("WID_AREA", LayerSet::single(LayerId::F_CU), 10 * MM, -5 * MM, 15 * MM, 5 * MM));
    b.custom_rules = r#"(version 1)
(rule "clr_only"
    (condition "A.insideArea('CLR_AREA')")
    (constraint clearance (min 0.50mm)))
(rule "wid_only"
    (condition "A.insideArea('WID_AREA')")
    (constraint track_width (min 0.40mm) (opt 0.45mm) (max 0.50mm)))
"#
    .into();

    let idx = Arc::new(CopperIndex::build(&b));
    let snap = Arc::new(Snapshot::new(1, Arc::new(b)).with_part(1, Part::Index(idx)));

    let mut route = Route::begin_on(
        snap.clone(),
        Start::Point { at: Point::new(0, 0), layer: LayerId::F_CU, net: Some("SIG") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    // Simulate a user/active width different from the head's rule width (300_000) while width_choice is Rule.
    route.width = 400_000;

    let idx = snap.index().unwrap();
    let out = route.to(&snap.board, idx, Point::new(14 * MM, 0));
    assert!(matches!(out, Outcome::Accepted { head, .. } if head == Point::new(14 * MM, 0)), "unexpected outcome: {out:?}");
    assert_eq!(route.tracks.len(), 3, "expected 3 split segments across CLR_AREA and WID_AREA");
    assert_eq!(route.tracks[0].width, 400_000, "head region must keep route.width");
    assert_eq!(route.tracks[1].width, 400_000, "clearance-only rule area must keep route.width");
    assert_eq!(route.tracks[2].width, 450_000, "width-overriding rule area must use its own rule width");
}
