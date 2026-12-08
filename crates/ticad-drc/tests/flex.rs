//! T2.513: Rigid-flex bend-area checks (REQ_BRD_027).

use ticad_drc::check::{Ctx, Registry};
use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::layer::LayerId;
use ticad_model::read::board_from_tree;
use ticad_model::region::{BendLine, BoardRegion, RegionKind};
use ticad_model::stack::{LayerStack, StackKind, StackLayer};
use ticad_model::units::{Nm, Point};
use ticad_model::{Board, Footprint, Track, TrackGeom, Via};
use ticad_sexpr::parse;

const BASE_BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal) (25 "Edge.Cuts" user))
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
	(net 1 "SIG")
)
"#;

fn pt_mm(x: f64, y: f64) -> Point {
    Point::new((x * 1_000_000.0).round() as Nm, (y * 1_000_000.0).round() as Nm)
}

fn rect_ring(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Point> {
    vec![pt_mm(x0, y0), pt_mm(x1, y0), pt_mm(x1, y1), pt_mm(x0, y1)]
}

fn base_board() -> Board {
    board_from_tree(&parse(BASE_BOARD).unwrap(), None).unwrap()
}

fn run_drc(b: &Board) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    ticad_drc::run(b, &idx, &DrcOptions::default())
}

fn basic_flex_stack(with_coverlay: bool, with_stiffener: bool) -> LayerStack {
    let mut st = LayerStack::default_for(&["F.Cu".to_owned(), "B.Cu".to_owned()], 200_000);
    if with_coverlay {
        st.layers.push(StackLayer::new("coverlay top", StackKind::Coverlay, 25_000));
    }
    if with_stiffener {
        st.layers.push(StackLayer::new("stiffener", StackKind::Stiffener, 100_000));
    }
    st.assign_uids();
    st
}

fn make_smd_fp(ref_des: &str, uuid: &str, pos: Point, mask_margin: Option<Nm>) -> Footprint {
    let x = pos.x as f64 / 1_000_000.0;
    let y = pos.y as f64 / 1_000_000.0;
    let margin_sexpr = mask_margin
        .map(|m| format!("(solder_mask_margin {})", m as f64 / 1_000_000.0))
        .unwrap_or_default();
    let src = format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
            (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
            (net 0 "")
            (footprint "R_0402" (layer "F.Cu") (at {x} {y}) (uuid "{uuid}")
                (property "Reference" "{ref_des}" (at 0 0 0) (layer "F.SilkS") (uuid "{uuid}-ref"))
                (pad "1" smd rect (at 0 0) (size 0.1 0.1) (layers "F.Cu") {margin_sexpr} (uuid "{uuid}-pad1"))
            )
        )"#
    );
    board_from_tree(&parse(&src).unwrap(), None).unwrap().footprints.into_iter().next().unwrap().clone()
}

fn make_via(uuid: &str, pos: Point) -> Via {
    let x = pos.x as f64 / 1_000_000.0;
    let y = pos.y as f64 / 1_000_000.0;
    let src = format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
            (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
            (net 0 "")
            (via (at {x} {y}) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 0) (uuid "{uuid}"))
        )"#
    );
    board_from_tree(&parse(&src).unwrap(), None).unwrap().vias.into_iter().next().unwrap().clone()
}

fn make_track(uuid: &str, a: Point, b: Point) -> Track {
    Track {
        geom: TrackGeom::Segment { a, b },
        width: 200_000,
        layer: LayerId::F_CU,
        net: ticad_model::NetId(1),
        locked: false,
        uuid: uuid.to_owned(),
    }
}

// req: REQ_BRD_027
#[test]
fn req_brd_027_via_and_component_in_bend_area_flagged() {
    let mut b = base_board();
    let rigid = BoardRegion {
        uuid: "r-rigid".into(),
        name: "core".into(),
        outline: rect_ring(0.0, 0.0, 10.0, 10.0),
        stack: LayerStack::default_for(&["F.Cu".to_owned(), "B.Cu".to_owned()], 1_600_000),
        kind: RegionKind::Rigid,
    };
    let flex = BoardRegion {
        uuid: "r-flex".into(),
        name: "tail".into(),
        outline: rect_ring(10.0, 0.0, 25.0, 10.0),
        stack: basic_flex_stack(false, false),
        kind: RegionKind::Flex,
    };
    b.regions = [rigid, flex].into_iter().collect();
    // Bend line at x = 15 mm, angle 90 deg, radius 1 mm -> bend area width ~1.57 mm (x ~14.21..15.79 mm).
    b.add_bend_line(BendLine {
        region: "r-flex".into(),
        line: (pt_mm(15.0, 0.0), pt_mm(15.0, 10.0)),
        angle: 90.0,
        radius: 1_000_000,
        sequence: 1,
    })
    .unwrap();

    b.vias = [
        make_via("via-in", pt_mm(15.0, 5.0)),
        make_via("via-out", pt_mm(20.0, 5.0)),
    ]
    .into_iter()
    .collect();
    b.footprints = [
        make_smd_fp("U1", "fp-in", pt_mm(15.2, 2.0), None),
        make_smd_fp("U2", "fp-out", pt_mm(22.0, 2.0), None),
    ]
    .into_iter()
    .collect();

    let v = run_drc(&b);
    let via_viols: Vec<&Violation> = v.iter().filter(|x| x.kind == "flex_bend_via").collect();
    assert_eq!(via_viols.len(), 1, "expected 1 via-in-bend violation, got {via_viols:?}");
    assert!(via_viols[0].item_uuids.contains(&"via-in".to_owned()));

    let fp_viols: Vec<&Violation> = v.iter().filter(|x| x.kind == "flex_bend_component").collect();
    assert_eq!(fp_viols.len(), 1, "expected 1 component-in-bend violation, got {fp_viols:?}");
    assert!(fp_viols[0].item_uuids.contains(&"fp-in".to_owned()));
}

// req: REQ_BRD_027
#[test]
fn req_brd_027_coverlay_to_pad_and_stiffener_to_bend_clearances_checked() {
    let mut b = base_board();
    let rigid = BoardRegion {
        uuid: "r-rigid".into(),
        name: "core".into(),
        outline: rect_ring(0.0, 0.0, 10.0, 10.0),
        stack: LayerStack::default_for(&["F.Cu".to_owned(), "B.Cu".to_owned()], 1_600_000),
        kind: RegionKind::Rigid,
    };
    let flex_cov = BoardRegion {
        uuid: "r-flex".into(),
        name: "tail".into(),
        outline: rect_ring(10.0, 0.0, 14.0, 10.0),
        stack: basic_flex_stack(true, false),
        kind: RegionKind::Flex,
    };
    let stiff_close = BoardRegion {
        uuid: "r-stiff-bad".into(),
        name: "stiff_bad".into(),
        outline: rect_ring(14.0, 0.0, 15.5, 10.0),
        stack: basic_flex_stack(false, true),
        kind: RegionKind::Flex,
    };
    let flex_mid = BoardRegion {
        uuid: "r-flex-mid".into(),
        name: "mid".into(),
        outline: rect_ring(15.5, 0.0, 16.0, 10.0),
        stack: basic_flex_stack(false, false),
        kind: RegionKind::Flex,
    };
    let stiff_far = BoardRegion {
        uuid: "r-stiff-ok".into(),
        name: "stiff_ok".into(),
        outline: rect_ring(16.0, 0.0, 20.0, 10.0),
        stack: basic_flex_stack(false, true),
        kind: RegionKind::Flex,
    };
    b.regions = [rigid, flex_cov, stiff_close, flex_mid, stiff_far].into_iter().collect();
    // Bend line at x = 13 mm, angle 90 deg, radius 1 mm -> bend area x ~12.215..13.785 mm.
    // stiff_bad starts at x = 14.0 mm (gap ~0.215 mm < 0.5 mm default) -> violation.
    // stiff_far starts at x = 16.0 mm (gap ~2.215 mm >= 0.5 mm default) -> compliant.
    b.add_bend_line(BendLine {
        region: "r-flex".into(),
        line: (pt_mm(13.0, 0.0), pt_mm(13.0, 10.0)),
        angle: 90.0,
        radius: 1_000_000,
        sequence: 1,
    })
    .unwrap();

    b.footprints = [
        // Outside coverlay (in rigid region), 0.05 mm from coverlay edge at x = 10.0 -> violation (< 0.25 mm).
        make_smd_fp("U_CLOSE", "fp-cov-close", pt_mm(9.9, 5.0), None),
        // Outside coverlay, 4.95 mm from coverlay edge -> compliant.
        make_smd_fp("U_FAR", "fp-cov-far", pt_mm(5.0, 5.0), None),
        // Inside coverlay with 0.30 mm mask expansion -> compliant.
        make_smd_fp("U_IN_OK", "fp-cov-in-ok", pt_mm(11.0, 3.0), Some(300_000)),
        // Inside coverlay with 0.05 mm mask expansion -> violation (< 0.25 mm).
        make_smd_fp("U_IN_BAD", "fp-cov-in-bad", pt_mm(11.0, 7.0), Some(50_000)),
    ]
    .into_iter()
    .collect();

    let v = run_drc(&b);
    let cov_viols: Vec<&Violation> = v.iter().filter(|x| x.kind == "flex_coverlay_to_pad").collect();
    assert_eq!(cov_viols.len(), 2, "expected 2 coverlay-to-pad violations, got {cov_viols:?}");
    let cov_uuids: Vec<&str> = cov_viols.iter().flat_map(|x| x.item_uuids.iter().map(String::as_str)).collect();
    assert!(cov_uuids.contains(&"fp-cov-close-pad1"));
    assert!(cov_uuids.contains(&"fp-cov-in-bad-pad1"));

    let stiff_viols: Vec<&Violation> = v.iter().filter(|x| x.kind == "flex_stiffener_to_bend").collect();
    assert_eq!(stiff_viols.len(), 1, "expected 1 stiffener-to-bend violation, got {stiff_viols:?}");
    assert!(stiff_viols[0].item_uuids.contains(&"r-stiff-bad".to_owned()));
}

// req: REQ_BRD_027
#[test]
fn req_brd_027_track_direction_across_bend_checked() {
    let mut b = base_board();
    let flex = BoardRegion {
        uuid: "r-flex".into(),
        name: "tail".into(),
        outline: rect_ring(10.0, 0.0, 25.0, 10.0),
        stack: basic_flex_stack(false, false),
        kind: RegionKind::Flex,
    };
    b.regions = [flex].into_iter().collect();
    b.add_bend_line(BendLine {
        region: "r-flex".into(),
        line: (pt_mm(15.0, 0.0), pt_mm(15.0, 10.0)),
        angle: 90.0,
        radius: 1_000_000,
        sequence: 1,
    })
    .unwrap();

    b.tracks = [
        // Perpendicular (90 deg to vertical bend line) -> compliant.
        make_track("trk-perp", pt_mm(12.0, 2.0), pt_mm(18.0, 2.0)),
        // Diagonal (45 deg to vertical bend line) -> violation.
        make_track("trk-diag", pt_mm(13.0, 4.0), pt_mm(17.0, 8.0)),
        // Parallel inside bend area (0 deg to vertical bend line) -> violation.
        make_track("trk-para", pt_mm(15.0, 1.0), pt_mm(15.0, 3.0)),
        // Diagonal outside bend area -> compliant.
        make_track("trk-outside", pt_mm(20.0, 2.0), pt_mm(22.0, 4.0)),
    ]
    .into_iter()
    .collect();

    let v = run_drc(&b);
    let ang_viols: Vec<&Violation> = v.iter().filter(|x| x.kind == "flex_bend_track_angle").collect();
    assert_eq!(ang_viols.len(), 2, "expected 2 bend track angle violations, got {ang_viols:?}");
    let uuids: Vec<&str> = ang_viols.iter().flat_map(|x| x.item_uuids.iter().map(String::as_str)).collect();
    assert!(uuids.contains(&"trk-diag"));
    assert!(uuids.contains(&"trk-para"));
}

// req: REQ_BRD_027
#[test]
fn req_brd_027_bend_track_angle_custom_rule_override() {
    let mut b = base_board();
    let flex = BoardRegion {
        uuid: "r-flex".into(),
        name: "tail".into(),
        outline: rect_ring(10.0, 0.0, 25.0, 10.0),
        stack: basic_flex_stack(false, false),
        kind: RegionKind::Flex,
    };
    b.regions = [flex].into_iter().collect();
    b.add_bend_line(BendLine {
        region: "r-flex".into(),
        line: (pt_mm(15.0, 0.0), pt_mm(15.0, 10.0)),
        angle: 90.0,
        radius: 1_000_000,
        sequence: 1,
    })
    .unwrap();
    b.custom_rules = r#"(version 1)
(rule "flex_bend_angle"
    (constraint bend_track_angle (min 40deg))
)
"#
    .to_owned();

    b.tracks = [
        // Diagonal (45 deg to vertical bend line) -> compliant under min 40deg rule.
        make_track("trk-diag", pt_mm(13.0, 4.0), pt_mm(17.0, 8.0)),
        // Parallel inside bend area (0 deg to vertical bend line) -> still flagged.
        make_track("trk-para", pt_mm(15.0, 1.0), pt_mm(15.0, 3.0)),
    ]
    .into_iter()
    .collect();

    let v = run_drc(&b);
    let ang_viols: Vec<&Violation> = v.iter().filter(|x| x.kind == "flex_bend_track_angle").collect();
    assert_eq!(ang_viols.len(), 1, "expected 1 bend track angle violation, got {ang_viols:?}");
    assert!(ang_viols[0].item_uuids.contains(&"trk-para".to_owned()));
}

#[test]
fn board_without_flex_regions_pays_nothing() {
    let mut b = base_board();
    let rigid = BoardRegion {
        uuid: "r-rigid".into(),
        name: "core".into(),
        outline: rect_ring(0.0, 0.0, 20.0, 20.0),
        stack: LayerStack::default_for(&["F.Cu".to_owned(), "B.Cu".to_owned()], 1_600_000),
        kind: RegionKind::Rigid,
    };
    b.regions = [rigid].into_iter().collect();
    b.vias = [make_via("via-1", pt_mm(5.0, 5.0))].into_iter().collect();
    b.footprints = [make_smd_fp("U1", "fp-1", pt_mm(10.0, 10.0), None)].into_iter().collect();
    b.tracks = [make_track("trk-1", pt_mm(2.0, 2.0), pt_mm(8.0, 8.0))].into_iter().collect();

    let idx = CopperIndex::build(&b);
    let opts = DrcOptions::default();
    let ctx = Ctx::new(&b, &idx, &opts);
    let reg = Registry::default_checks();
    for c in reg.checks() {
        if c.id().starts_with("flex_") {
            assert!(!c.enabled(&ctx), "flex check {} should be disabled when no flex regions exist", c.id());
        }
    }
    let v = reg.run(&ctx, None);
    assert!(v.iter().all(|x| !x.kind.starts_with("flex_")));
}
