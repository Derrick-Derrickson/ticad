//! Acceptance tests for T2.481: via count limits and parallel-length spacing while routing.

use std::sync::Arc;
use ticad_core::{snapshot::Part, Snapshot};
use ticad_geom::CopperIndex;
use ticad_model::*;
use ticad_route::{Outcome, Route, RouteSettings, Start};

const MM: Nm = 1_000_000;

fn base_two_layer_board() -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    let r = Arc::make_mut(&mut b.rules);
    r.clearance = 200_000;
    r.track_width = 200_000;
    r.min_track_width = 100_000;
    r.min_via_diameter = 600_000;
    r.min_through_hole = 300_000;
    r.min_annular_ring = 150_000;
    r.via_size = 600_000;
    r.via_drill = 300_000;
    b
}

// req: REQ_RTE_039
#[test]
fn req_rte_039_via_beyond_maximum_count_refused_with_count_and_limit() {
    let mut b = base_two_layer_board();
    let sig = b.intern_net("SIG");
    let hs = b.intern_net("HS");

    {
        let r = Arc::make_mut(&mut b.rules);
        r.netclasses_mut().push(NetClass {
            name: "HighSpeed".into(),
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
            patterns: vec![],
        });
        r.net_to_class_mut().insert("HS".into(), vec![0]);
    }

    b.custom_rules = r#"(version 1)
(rule "sig_via_limit"
    (condition "A.NetName == 'SIG'")
    (constraint via_count (max 2)))
(rule "hs_class_via_limit"
    (condition "A.NetClass == 'HighSpeed'")
    (constraint via_count (max 1)))
"#
    .into();

    // One committed via already exists on SIG.
    b.vias.push(Via {
        pos: Point::new(MM, MM),
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: sig,
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: "v-committed-1".into(),
        drill_info: Default::default(),
    });

    let idx = Arc::new(CopperIndex::build(&b));
    let snap = Arc::new(Snapshot::new(1, Arc::new(b)).with_part(1, Part::Index(idx)));

    // 1. Net limit (max 2, 1 committed): 1st pending via is accepted, 2nd pending via is refused.
    let mut route = Route::begin_on(
        snap.clone(),
        Start::Point { at: Point::new(5 * MM, 5 * MM), layer: LayerId::F_CU, net: Some("SIG") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();

    assert!(
        matches!(route.via_on_snapshot(LayerId::B_CU), Outcome::Accepted { .. }),
        "2nd total via (1 committed + 1 pending) should be accepted under limit 2"
    );
    route.step(Point::new(8 * MM, 5 * MM));

    let rejected = route.via_on_snapshot(LayerId::F_CU);
    match rejected {
        Outcome::Rejected { blocker, furthest } => {
            assert_eq!(furthest, route.head);
            assert!(
                blocker.what.contains('2') && blocker.what.contains('3'),
                "expected blocker to report current/proposed count and limit 2, got: {}",
                blocker.what
            );
        }
        other => panic!("expected 3rd via to be rejected, got {other:?}"),
    }

    // Undoing the track and the pending via restores the budget so a via can be placed again.
    route.undo(2);
    assert!(matches!(route.via_on_snapshot(LayerId::B_CU), Outcome::Accepted { .. }));

    // 2. Net class limit (max 1, 0 committed): 1st via accepted, 2nd refused.
    let mut hs_route = Route::begin_on(
        snap,
        Start::Point { at: Point::new(5 * MM, 15 * MM), layer: LayerId::F_CU, net: Some("HS") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    assert!(matches!(hs_route.via_on_snapshot(LayerId::B_CU), Outcome::Accepted { .. }));
    hs_route.step(Point::new(8 * MM, 15 * MM));
    match hs_route.via_on_snapshot(LayerId::F_CU) {
        Outcome::Rejected { blocker, .. } => {
            assert!(
                blocker.what.contains('1') && blocker.what.contains('2'),
                "expected blocker to report count and limit 1, got: {}",
                blocker.what
            );
        }
        other => panic!("expected 2nd HS via to be rejected, got {other:?}"),
    }
    let _ = hs;
}

// req: REQ_RTE_040
#[test]
fn req_rte_040_spacing_enforced_once_parallel_length_exceeds_threshold() {
    let mut b = base_two_layer_board();
    let n1 = b.intern_net("N1");
    let n2 = b.intern_net("N2");

    b.custom_rules = r#"(version 1)
(rule "parallel_n1_n2"
    (condition "A.NetName == 'N1' && B.NetName == 'N2'")
    (constraint parallel_length (max 5mm))
    (constraint parallel_clearance (min 0.5mm)))
"#
    .into();

    // N2 runs horizontally along y = 0 from x = 0 to x = 15 mm (width 0.2 mm -> half-width 0.1 mm).
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a: Point::new(0, 0), b: Point::new(15 * MM, 0) },
        width: 200_000,
        layer: LayerId::F_CU,
        net: n2,
        locked: false,
        uuid: "n2-1".into(),
    });

    // N1 already has 3 mm of committed copper parallel to N2 at y = 0.4 mm (gap = 0.2 mm).
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a: Point::new(0, 400_000), b: Point::new(3 * MM, 400_000) },
        width: 200_000,
        layer: LayerId::F_CU,
        net: n1,
        locked: false,
        uuid: "n1-committed".into(),
    });

    let idx = Arc::new(CopperIndex::build(&b));
    let snap = Arc::new(Snapshot::new(1, Arc::new(b)).with_part(1, Part::Index(idx)));

    let mut route = Route::begin_on(
        snap,
        Start::Point { at: Point::new(3 * MM, 400_000), layer: LayerId::F_CU, net: Some("N1") },
        None,
        Some(200_000),
        RouteSettings::default(),
    )
    .unwrap();

    // Routing 2 mm further at gap = 0.2 mm brings parallel length to 3 + 2 = 5 mm (<= threshold).
    assert!(
        matches!(route.step(Point::new(5 * MM, 400_000)), Outcome::Accepted { .. }),
        "parallel run up to 5 mm threshold should be allowed at normal 0.2 mm clearance"
    );

    // Continuing at gap = 0.2 mm past the 5 mm threshold must be rejected with required = 0.5 mm.
    match route.step(Point::new(8 * MM, 400_000)) {
        Outcome::Rejected { blocker, furthest } => {
            assert_eq!(blocker.required, 500_000, "expected larger parallel clearance 0.5 mm");
            assert!(
                furthest.x <= 5 * MM + 1_000,
                "expected furthest legal x near 5 mm, got {}",
                furthest.x
            );
        }
        other => panic!("expected step beyond parallel length threshold to be rejected, got {other:?}"),
    }

    // Stepping out to y = 0.7 mm gives edge-to-edge gap = 0.7 - 0.1 - 0.1 = 0.5 mm, so further parallel run is accepted.
    assert!(
        matches!(route.step(Point::new(5 * MM, 700_000)), Outcome::Accepted { .. }),
        "stepping out to 0.5 mm clearance should be accepted"
    );
    assert!(
        matches!(route.step(Point::new(12 * MM, 700_000)), Outcome::Accepted { .. }),
        "continuing parallel at >= 0.5 mm clearance should be accepted"
    );
}
