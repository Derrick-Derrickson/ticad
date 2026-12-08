//! T2.500: Same-net spacing (REQ_RUL_042) and net-agnostic physical clearance (REQ_RUL_043).

use std::sync::Arc;

use ticad_drc::check::{Ctx, Registry};
use ticad_drc::{run_board, DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::board::{Graphic, GraphicGeom, Shape, Track, TrackGeom, Via};
use ticad_model::*;

const MM: Nm = 1_000_000;

fn base_board() -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef {
            id,
            kind: "signal".into(),
            user_name: None,
            function: None,
        });
    }
    for id in [LayerId::F_SILKS, LayerId::F_FAB, LayerId::EDGE_CUTS] {
        b.layers.push(LayerDef {
            id,
            kind: "user".into(),
            user_name: None,
            function: None,
        });
    }
    b.intern_net("A");
    b.intern_net("B");
    let rules = Arc::make_mut(&mut b.rules);
    rules.clearance = 100_000; // 0.1 mm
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
        uuid: uuid.into(),
        net,
        layer,
        width,
        geom: TrackGeom::Segment { a, b: c },
        locked: false,
    });
}

fn add_via(b: &mut Board, uuid: &str, net: NetId, pos: Point, size: Nm, drill: Nm) {
    b.vias.push(Via {
        uuid: uuid.into(),
        net,
        pos,
        size,
        drill,
        layers: (LayerId::F_CU, LayerId::B_CU),
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        drill_info: Default::default(),
    });
}

fn add_line_graphic(
    b: &mut Board,
    uuid: &str,
    layer: LayerId,
    net: NetId,
    a: Point,
    c: Point,
    width: Nm,
) {
    b.graphics.push(Graphic {
        uuid: uuid.into(),
        layer,
        width,
        filled: false,
        geom: GraphicGeom::Simple(Shape::Segment { a, b: c }),
        net,
    });
}

fn kind_violations(b: &Board, kind: &str) -> Vec<Violation> {
    run_board(b, &DrcOptions::default())
        .into_iter()
        .filter(|v| v.kind == kind)
        .collect()
}

// req: REQ_RUL_042
#[test]
fn req_rul_042_same_net_objects_checked_against_same_net_rules_only() {
    let mut b = base_board();
    let net_a = b.intern_net("A");
    let net_b = b.intern_net("B");

    // Track 1 on net A, connected to Via 1 at (0, 0).
    // Track width = 0.2 mm (r = 0.1 mm), centred on y = 0.
    add_track(
        &mut b,
        "00000000-0000-0000-0000-000000000001",
        net_a,
        LayerId::F_CU,
        Point::new(0, 0),
        Point::new(5 * MM, 0),
        200_000,
    );
    add_via(
        &mut b,
        "00000000-0000-0000-0000-000000000002",
        net_a,
        Point::new(0, 0),
        400_000,
        200_000,
    );

    // Track 2 on net A, parallel to Track 1 at y = 0.35 mm -> edge-to-edge gap = 0.35 - 0.2 = 0.15 mm.
    add_track(
        &mut b,
        "00000000-0000-0000-0000-000000000003",
        net_a,
        LayerId::F_CU,
        Point::new(2 * MM, 350_000),
        Point::new(5 * MM, 350_000),
        200_000,
    );

    // Track 3 on net B, parallel to Track 1 at y = -0.35 mm -> edge-to-edge gap = 0.15 mm.
    add_track(
        &mut b,
        "00000000-0000-0000-0000-000000000004",
        net_b,
        LayerId::F_CU,
        Point::new(2 * MM, -350_000),
        Point::new(5 * MM, -350_000),
        200_000,
    );

    // 1. With only a regular clearance rule (0.5 mm), same_net_spacing must NOT fire.
    b.custom_rules = r#"(version 1)
(rule "normal_clearance"
  (constraint clearance (min 0.5mm)))
"#
    .to_owned();
    assert!(
        kind_violations(&b, "same_net_spacing").is_empty(),
        "regular clearance rules must not trigger same_net_spacing"
    );

    // 2. With a same_net_spacing rule (min 0.25 mm):
    //    - Track 1 <-> Track 2 (same net A, gap 0.15 mm) IS flagged.
    //    - Track 1 <-> Via 1 (connected/joined) is NEVER flagged.
    //    - Track 1 <-> Track 3 (different nets A vs B) is NOT flagged by same_net_spacing.
    b.custom_rules = r#"(version 1)
(rule "normal_clearance"
  (constraint clearance (min 0.5mm)))
(rule "same_net"
  (constraint same_net_spacing (min 0.25mm)))
"#
    .to_owned();

    let vs = kind_violations(&b, "same_net_spacing");
    assert_eq!(vs.len(), 1, "expected exactly 1 same_net_spacing violation, got: {vs:?}");
    let mut uuids = vs[0].item_uuids.clone();
    uuids.sort();
    assert_eq!(
        uuids,
        vec![
            "00000000-0000-0000-0000-000000000001".to_owned(),
            "00000000-0000-0000-0000-000000000003".to_owned(),
        ]
    );

    // 3. Moving Track 2 to y = 0.50 mm (gap = 0.30 mm >= 0.25 mm) clears the violation.
    b.tracks[1].geom = TrackGeom::Segment {
        a: Point::new(2 * MM, 500_000),
        b: Point::new(5 * MM, 500_000),
    };
    assert!(
        kind_violations(&b, "same_net_spacing").is_empty(),
        "moving same-net track beyond 0.25 mm must clear same_net_spacing"
    );
}

// req: REQ_RUL_043
#[test]
fn req_rul_043_physical_clearance_on_non_copper_layer_regardless_of_net() {
    let mut b = base_board();
    let net_a = b.intern_net("A");
    let net_b = b.intern_net("B");

    // Non-copper layer (F.SilkS): two lines 0.10 mm apart edge-to-edge (width 0.10 mm, y = 0 and y = 0.20 mm).
    add_line_graphic(
        &mut b,
        "10000000-0000-0000-0000-000000000001",
        LayerId::F_SILKS,
        NetId::NONE,
        Point::new(0, 0),
        Point::new(5 * MM, 0),
        100_000,
    );
    add_line_graphic(
        &mut b,
        "10000000-0000-0000-0000-000000000002",
        LayerId::F_SILKS,
        NetId::NONE,
        Point::new(0, 200_000),
        Point::new(5 * MM, 200_000),
        100_000,
    );

    // Non-copper layer (F.Fab): two lines 0.50 mm apart edge-to-edge (legal under 0.30 mm).
    add_line_graphic(
        &mut b,
        "10000000-0000-0000-0000-000000000003",
        LayerId::F_FAB,
        NetId::NONE,
        Point::new(0, 0),
        Point::new(5 * MM, 0),
        100_000,
    );
    add_line_graphic(
        &mut b,
        "10000000-0000-0000-0000-000000000004",
        LayerId::F_FAB,
        NetId::NONE,
        Point::new(0, 600_000),
        Point::new(5 * MM, 600_000),
        100_000,
    );

    // Copper layer (F.Cu):
    // - Track A1 (net A) connected to Via A (net A) at (0, 10 mm): joined, must NOT be flagged.
    // - Track A2 (net A) at y = 10.30 mm (gap = 0.10 mm to A1): same net, not joined -> FLAGGED.
    // - Track B1 (net B) at y = 9.70 mm (gap = 0.10 mm to A1): diff net -> FLAGGED.
    add_track(
        &mut b,
        "20000000-0000-0000-0000-000000000001",
        net_a,
        LayerId::F_CU,
        Point::new(0, 10 * MM),
        Point::new(5 * MM, 10 * MM),
        200_000,
    );
    add_via(
        &mut b,
        "20000000-0000-0000-0000-000000000002",
        net_a,
        Point::new(0, 10 * MM),
        400_000,
        200_000,
    );
    add_track(
        &mut b,
        "20000000-0000-0000-0000-000000000003",
        net_a,
        LayerId::F_CU,
        Point::new(2 * MM, 10_300_000),
        Point::new(5 * MM, 10_300_000),
        200_000,
    );
    add_track(
        &mut b,
        "20000000-0000-0000-0000-000000000004",
        net_b,
        LayerId::F_CU,
        Point::new(2 * MM, 9_700_000),
        Point::new(5 * MM, 9_700_000),
        200_000,
    );

    // Edge.Cuts outline corner (touching at (0, 20 mm)): must NOT be flagged.
    add_line_graphic(
        &mut b,
        "30000000-0000-0000-0000-000000000001",
        LayerId::EDGE_CUTS,
        NetId::NONE,
        Point::new(0, 20 * MM),
        Point::new(10 * MM, 20 * MM),
        100_000,
    );
    add_line_graphic(
        &mut b,
        "30000000-0000-0000-0000-000000000002",
        LayerId::EDGE_CUTS,
        NetId::NONE,
        Point::new(0, 20 * MM),
        Point::new(0, 30 * MM),
        100_000,
    );

    // Footprint with two silkscreen lines meeting at a corner: compound shape, must NOT be flagged.
    let fp_src = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (37 "F.SilkS" user))
  (net 0 "")
  (footprint "R" (layer "F.Cu") (at 20 20) (uuid "40000000-0000-0000-0000-000000000000")
    (fp_line (start 0 0) (end 5 0) (stroke (width 0.1) (type solid)) (layer "F.SilkS") (uuid "40000000-0000-0000-0000-000000000001"))
    (fp_line (start 0 0) (end 0 5) (stroke (width 0.1) (type solid)) (layer "F.SilkS") (uuid "40000000-0000-0000-0000-000000000002"))
    (pad "1" smd rect (at 2 2) (size 0.5 0.5) (layers "F.Cu") (uuid "40000000-0000-0000-0000-000000000003"))
  )
)"#;
    let tmp = ticad_model::read::from_sexpr(&ticad_sexpr::parse(fp_src).unwrap()).unwrap();
    let mut fp = tmp.footprints.into_iter().next().unwrap().clone();
    fp.reference = "U1".into();
    fp.pads[0].net = net_a;
    b.footprints.push(fp);

    b.custom_rules = r#"(version 1)
(rule "phys"
  (constraint physical_clearance (min 0.30mm)))
"#
    .to_owned();

    let vs = kind_violations(&b, "physical_clearance");
    let mut pairs: Vec<Vec<String>> = vs
        .into_iter()
        .map(|mut v| {
            v.item_uuids.sort();
            v.item_uuids
        })
        .collect();
    pairs.sort();

    let expected = vec![
        // Non-copper F.SilkS pair
        vec![
            "10000000-0000-0000-0000-000000000001".to_owned(),
            "10000000-0000-0000-0000-000000000002".to_owned(),
        ],
        // Same-net F.Cu pair (A1 vs A2)
        vec![
            "20000000-0000-0000-0000-000000000001".to_owned(),
            "20000000-0000-0000-0000-000000000003".to_owned(),
        ],
        // Diff-net F.Cu pair (A1 vs B1)
        vec![
            "20000000-0000-0000-0000-000000000001".to_owned(),
            "20000000-0000-0000-0000-000000000004".to_owned(),
        ],
    ];
    assert_eq!(pairs, expected);
}

#[test]
fn spacing_checks_are_deterministic_and_respect_region_scope() {
    let mut b = base_board();
    let net_a = b.intern_net("A");
    add_track(
        &mut b,
        "a0000000-0000-0000-0000-000000000001",
        net_a,
        LayerId::F_CU,
        Point::new(0, 0),
        Point::new(2 * MM, 0),
        200_000,
    );
    add_track(
        &mut b,
        "a0000000-0000-0000-0000-000000000002",
        net_a,
        LayerId::F_CU,
        Point::new(0, 300_000),
        Point::new(2 * MM, 300_000),
        200_000,
    );
    add_line_graphic(
        &mut b,
        "b0000000-0000-0000-0000-000000000001",
        LayerId::F_SILKS,
        NetId::NONE,
        Point::new(30 * MM, 30 * MM),
        Point::new(32 * MM, 30 * MM),
        100_000,
    );
    add_line_graphic(
        &mut b,
        "b0000000-0000-0000-0000-000000000002",
        LayerId::F_SILKS,
        NetId::NONE,
        Point::new(30 * MM, 30_200_000),
        Point::new(32 * MM, 30_200_000),
        100_000,
    );
    b.custom_rules = r#"(version 1)
(rule "sn" (constraint same_net_spacing (min 0.25mm)))
(rule "phys" (constraint physical_clearance (min 0.25mm)))
"#
    .to_owned();

    let reg = Registry::default_checks();
    let idx = CopperIndex::build(&b);
    let opts = DrcOptions::default();

    let run_threads = |n: usize| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(n)
            .build()
            .unwrap()
            .install(|| reg.run(&Ctx::new(&b, &idx, &opts), None))
    };
    assert_eq!(run_threads(1), run_threads(4));

    let region = Rect::from_points(Point::new(-MM, -MM), Point::new(5 * MM, 5 * MM));
    let full = reg.run(&Ctx::new(&b, &idx, &opts), None);
    let expected: Vec<Violation> = full.into_iter().filter(|v| region.contains(v.pos)).collect();
    let scoped = reg.run(&Ctx::new(&b, &idx, &opts), Some(region));
    assert_eq!(scoped, expected);
}
