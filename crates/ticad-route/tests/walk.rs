//! Acceptance and performance tests for walkaround routing mode (`ticad_route::walk`, REQ_RTE_003).

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
use ticad_core::{snapshot::Part, Op, Snapshot};
use ticad_drc::DrcOptions;
use ticad_geom::CopperIndex;
use ticad_model::*;
use ticad_route::walk::{self, Pending};
use ticad_route::{line, ConflictMode, Outcome, Route, RouteOptions, RouteSettings, Start};

const MM: Nm = 1_000_000;

fn make_pad(num: &str, pos: Point, net: NetId, size: Nm) -> Pad {
    Pad {
        number: num.into(),
        kind: PadKind::ThruHole,
        shape: PadShape::Circle,
        pos,
        angle: 0.0,
        size: (size, size),
        drill: Some(Drill { size: (size / 2, size / 2), offset: Point::new(0, 0), info: Default::default() }),
        layers: LayerSet::single(LayerId::F_CU).union(LayerSet::single(LayerId::B_CU)),
        net,
        clearance: None,
        mask_margin: None,
        mask_paste: Default::default(),
        unused: Default::default(),
        padstack: Default::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: Default::default(),
        uuid: format!("p-{num}-{}", pos.x),
    }
}

fn make_fp(reference: &str, pos: Point, pads: Vec<Pad>) -> Footprint {
    Footprint {
        lib_id: "Test:R".into(),
        reference: reference.into(),
        value: "R".into(),
        pos,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads,
        graphics: vec![],
        barcodes: vec![],
        mask_paste: Default::default(),
        zones: vec![],
        private_layers: vec![],
        net_tie_groups: vec![],
        jumper_groups: vec![],
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![],
        component_class: vec![],
        heights: Default::default(),
        embed_orientation: None,
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: format!("fp-{reference}"),
    }
}

fn obstacle_board() -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    b.layers.push(LayerDef { id: LayerId::EDGE_CUTS, kind: "user".into(), user_name: None, function: None });
    let net_a = b.intern_net("A");
    let net_b = b.intern_net("B");
    {
        let r = Arc::make_mut(&mut b.rules);
        r.clearance = 200_000;
        r.track_width = 250_000;
        r.min_track_width = 100_000;
        r.min_via_diameter = 600_000;
        r.min_through_hole = 300_000;
        r.min_annular_ring = 150_000;
    }

    // U1.1 at (0, 0) on net A, U1.2 at (12mm, 0) on net A.
    b.footprints.push(make_fp(
        "U1",
        Point::new(0, 0),
        vec![
            make_pad("1", Point::new(0, 0), net_a, 1_200_000),
            make_pad("2", Point::new(12 * MM, 0), net_a, 1_200_000),
        ],
    ));
    // U2.1 at (5mm, 0) on net B (symmetric obstacle directly on the line).
    b.footprints.push(make_fp(
        "U2",
        Point::new(5 * MM, 0),
        vec![make_pad("1", Point::new(5 * MM, 0), net_b, 1_400_000)],
    ));
    // A foreign track on net B blocking (8mm, -1.5mm) to (8mm, 1.5mm).
    b.tracks.push(Track {
        geom: TrackGeom::Segment {
            a: Point::new(8 * MM, -1_500_000),
            b: Point::new(8 * MM, 1_500_000),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: net_b,
        locked: false,
        uuid: "trk-b".into(),
    });
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Rect {
            a: Point::new(-50 * MM, -50 * MM),
            b: Point::new(150 * MM, 150 * MM),
        }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: "outline".into(),
    });

    b
}

fn make_snapshot(b: Board) -> Arc<Snapshot> {
    let idx = Arc::new(CopperIndex::build(&b));
    let conn = Arc::new(ticad_conn::compute(&b, &idx));
    let snap = Snapshot::new(1, Arc::new(b))
        .with_part(1, Part::Index(idx))
        .with_part(1, Part::Connectivity(conn));
    Arc::new(snap)
}

// req: REQ_RTE_003
#[test]
fn req_rte_003_route_goes_round_obstacles_without_moving_them() {
    let b = obstacle_board();
    let orig_fps = b.footprints.clone();
    let orig_tracks = b.tracks.clone();
    let orig_vias = b.vias.clone();

    let snap = make_snapshot(b);
    let net_a = snap.board.net("A").unwrap();
    let settings = RouteSettings {
        conflict_mode: ConflictMode::Walkaround,
        ..RouteSettings::default()
    };
    let opts = RouteOptions { zones_are_obstacles: true, check_edges: true };
    let pending = Pending {
        net: net_a,
        layer: LayerId::F_CU,
        width: 250_000,
        tracks: &[],
        vias: &[],
        opts: &opts,
    };

    let head = Point::new(0, 0);
    let target = Point::new(12 * MM, 0);
    let walked = walk::around(&snap, &pending, head, target, &settings);
    assert!(walked.reached, "walkaround should reach target around obstacles: {:?}", walked.blocker);
    assert_eq!(walked.head, target);
    assert!(walked.blocker.is_none());
    assert!(walked.tracks.len() >= 2, "expected multi-segment walkaround path, got {}", walked.tracks.len());

    // Deterministic tie-breaking on a symmetric obstacle.
    let walked2 = walk::around(&snap, &pending, head, target, &settings);
    let geoms1: Vec<_> = walked.tracks.iter().map(|t| t.geom.clone()).collect();
    let geoms2: Vec<_> = walked2.tracks.iter().map(|t| t.geom.clone()).collect();
    assert_eq!(geoms1, geoms2, "walkaround must choose side deterministically");

    // Verify with line::verify: 0 DRC violations.
    let ops: Vec<Op> = walked.tracks.iter().cloned().map(Op::AddTrack).collect();
    let region = Rect::from_points(Point::new(-5 * MM, -10 * MM), Point::new(17 * MM, 10 * MM));
    let viols = line::verify(&snap, &ops, region).expect("line::verify should succeed");
    assert!(viols.is_empty(), "walkaround produced DRC violations: {viols:?}");

    // Drive through Route session in Walkaround mode as well.
    let mut r = Route::begin_on(snap.clone(), Start::Pad("U1.1"), None, None, settings).unwrap();
    let out = r.step(target);
    assert!(matches!(out, Outcome::Accepted { head, .. } if head == target), "session step failed: {out:?}");
    assert!(!r.tracks.is_empty());

    // Apply commit ops to a copy and verify obstacles are byte-identical and full DRC is clean.
    let mut after = (*snap.board).clone();
    for op in r.commit_ops() {
        ticad_core::ops::apply(&mut after, op).unwrap();
    }
    assert_eq!(after.footprints, orig_fps, "footprints must not move");
    assert_eq!(after.vias, orig_vias, "vias must not move");
    for orig_t in orig_tracks.iter() {
        assert!(after.tracks.iter().any(|t| t == orig_t), "original track {orig_t:?} was altered or removed");
    }
    let idx = CopperIndex::build(&after);
    let full_viols = ticad_drc::run(&after, &idx, &DrcOptions { region: None, skip_unconnected: true, ..Default::default() });
    assert!(full_viols.is_empty(), "full DRC after walkaround commit: {full_viols:?}");
}

// req: REQ_RTE_003
#[test]
fn req_rte_003_stops_where_no_legal_path_exists() {
    let mut b = obstacle_board();
    // Add a keepout box enclosing (20mm, 0) so no legal path can enter it.
    let net_a = b.net("A").unwrap();
    b.zones.push(Zone {
        name: "NO_TRACKS".into(),
        net: NetId::NONE,
        layers: LayerSet::single(LayerId::F_CU),
        outline: vec![vec![
            Point::new(18 * MM, -4 * MM),
            Point::new(24 * MM, -4 * MM),
            Point::new(24 * MM, 4 * MM),
            Point::new(18 * MM, 4 * MM),
        ]],
        fills: Default::default(),
        keepout: Some(Keepout {
            tracks: true,
            vias: false,
            pads: false,
            copperpour: false,
            footprints: false,
            keep_in: None,
            height: None,
            stencil: None,
        }),
        priority: 0,
        clearance: 0,
        min_thickness: 0,
        pad_connection: ZoneConnection::Full,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "ko-1".into(),
    });

    let snap = make_snapshot(b);
    let settings = RouteSettings {
        conflict_mode: ConflictMode::Walkaround,
        ..RouteSettings::default()
    };
    let opts = RouteOptions { zones_are_obstacles: true, check_edges: true };
    let pending = Pending {
        net: net_a,
        layer: LayerId::F_CU,
        width: 250_000,
        tracks: &[],
        vias: &[],
        opts: &opts,
    };

    // Case 1: Target is directly inside foreign pad U2.1 at (5mm, 0).
    let walked_pad = walk::around(&snap, &pending, Point::new(0, 0), Point::new(5 * MM, 0), &settings);
    assert!(!walked_pad.reached, "cannot reach inside foreign pad U2.1");
    assert!(walked_pad.head.x > 0 && walked_pad.head.x < 5 * MM, "stopped at furthest legal point: {}", walked_pad.head);
    let blk = walked_pad.blocker.as_ref().expect("blocker must name what blocks");
    assert!(blk.what.contains("U2"), "expected blocker to name U2, got '{}'", blk.what);

    let ops1: Vec<Op> = walked_pad.tracks.iter().cloned().map(Op::AddTrack).collect();
    let region = Rect::from_points(Point::new(-5 * MM, -10 * MM), Point::new(26 * MM, 10 * MM));
    let viols1 = line::verify(&snap, &ops1, region).expect("line::verify");
    assert!(viols1.is_empty(), "partial walkaround tracks must be DRC-clean: {viols1:?}");

    // Case 2: Target is inside the keepout zone at (20mm, 0).
    let walked_ko = walk::around(&snap, &pending, Point::new(12 * MM, 0), Point::new(20 * MM, 0), &settings);
    assert!(!walked_ko.reached, "cannot reach inside keepout");
    assert!(walked_ko.head.x >= 12 * MM && walked_ko.head.x <= 18 * MM, "stopped before keepout: {}", walked_ko.head);
    let blk_ko = walked_ko.blocker.as_ref().expect("blocker must name keepout");
    assert!(blk_ko.what.contains("NO_TRACKS") || blk_ko.what.contains("rule area"), "unexpected blocker: '{}'", blk_ko.what);

    let ops2: Vec<Op> = walked_ko.tracks.iter().cloned().map(Op::AddTrack).collect();
    let viols2 = line::verify(&snap, &ops2, region).expect("line::verify");
    assert!(viols2.is_empty(), "partial walkaround before keepout must be DRC-clean: {viols2:?}");

    // Case 3: Session returns Rejected with blocker and furthest legal point.
    let mut r = Route::begin_on(snap.clone(), Start::Pad("U1.1"), None, None, settings).unwrap();
    match r.step(Point::new(5 * MM, 0)) {
        Outcome::Rejected { blocker, furthest } => {
            assert!(blocker.what.contains("U2"), "unexpected blocker: {}", blocker.what);
            assert_eq!(furthest, walked_pad.head);
        }
        other => panic!("expected Rejected when target is inside pad, got {other:?}"),
    }
}

#[test]
fn walk_step_bounded_on_reference_scale_board() {
    let board_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/multichannel/multichannel_mixer.kicad_pcb");
    let (b, _) = ticad_model::load(&board_path).expect("load reference-scale corpus board");
    let snap = make_snapshot(b);
    let board = &snap.board;

    // Pick a routed signal net and an existing track on F.Cu to walk near.
    let tr = board
        .tracks
        .iter()
        .find(|t| t.layer == LayerId::F_CU && !t.net.is_none())
        .expect("corpus board has F.Cu tracks");
    let (a, _c) = tr.endpoints();
    let target = Point::new(a.x + 8 * MM, a.y + 4 * MM);

    let settings = RouteSettings {
        conflict_mode: ConflictMode::Walkaround,
        ..RouteSettings::default()
    };
    let opts = RouteOptions { zones_are_obstacles: true, check_edges: true };
    let pending = Pending {
        net: tr.net,
        layer: LayerId::F_CU,
        width: tr.width,
        tracks: &[],
        vias: &[],
        opts: &opts,
    };

    let t0 = Instant::now();
    let walked = walk::around(&snap, &pending, a, target, &settings);
    let elapsed = t0.elapsed();
    assert!(
        elapsed.as_millis() < 250,
        "walkaround step took {:?} on reference-scale board (must stay interactive)",
        elapsed
    );
    assert!(walked.tracks.len() <= 64, "walkaround path too fragmented: {} segments", walked.tracks.len());

    if !walked.tracks.is_empty() {
        let idx = snap.index().unwrap();
        let ops: Vec<Op> = walked.tracks.iter().cloned().map(Op::AddTrack).collect();
        let region = Rect::from_points(a, target).inflate(10 * MM);
        let base_viols = ticad_drc::run(board, idx, &DrcOptions { region: Some(region), skip_unconnected: true, ..Default::default() }).len();
        let after_viols = line::verify(&snap, &ops, region).expect("line::verify").len();
        assert!(
            after_viols <= base_viols,
            "walkaround introduced new violations on corpus board: {after_viols} > {base_viols}"
        );
    }
}
