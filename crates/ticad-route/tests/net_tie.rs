//! Acceptance tests for T2.479: net-tie aware routing.

use std::sync::Arc;
use ticad_core::{snapshot::Part, Snapshot};
use ticad_drc::DrcOptions;
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::*;
use ticad_route::{ConflictMode, Outcome, Route, RouteSettings, Start};

fn commit_and_drc(b: &Board, ops: Vec<ticad_core::Op>) -> Vec<ticad_drc::Violation> {
    let mut after = b.clone();
    for op in ops {
        ticad_core::ops::apply(&mut after, op).unwrap();
    }
    let idx = CopperIndex::build(&after);
    ticad_drc::run(&after, &idx, &DrcOptions::default())
}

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
    let r = Arc::make_mut(&mut b.rules);
    r.clearance = 200_000;
    r.track_width = 250_000;
    r.min_track_width = 100_000;
    r.min_via_diameter = 600_000;
    r.min_through_hole = 300_000;
    r.min_annular_ring = 150_000;
    r.via_size = 600_000;
    r.via_drill = 300_000;
    b
}

fn smd_pad(number: &str, pos: Point, net: NetId, uuid: &str) -> Pad {
    Pad {
        number: number.into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        angle: 0.0,
        size: (1_000_000, 1_000_000),
        drill: None,
        layers: LayerSet::single(LayerId::F_CU),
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
        uuid: uuid.into(),
    }
}

fn single_pad_fp(reference: &str, pos: Point, net: NetId, uuid: &str) -> Footprint {
    Footprint {
        lib_id: "Test:R".into(),
        reference: reference.into(),
        value: "R".into(),
        pos,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![smd_pad("1", pos, net, &format!("{uuid}-p1"))],
        graphics: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: Default::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: Vec::new(),
        component_class: Vec::new(),
        heights: Default::default(),
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        embed_orientation: None,
        uuid: uuid.into(),
    }
}

fn net_tie_board(groups: Vec<Vec<String>>) -> (Board, NetId, NetId, NetId, NetId) {
    let mut b = base_board();
    let agnd = b.intern_net("AGND");
    let dgnd = b.intern_net("DGND");
    let vcc = b.intern_net("VCC");
    let gnd2 = b.intern_net("GND2");

    let nt = Footprint {
        lib_id: "Test:NT".into(),
        reference: "NT1".into(),
        value: "NetTie".into(),
        pos: Point::new(10 * MM, 10 * MM),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![
            smd_pad("1", Point::new(10 * MM, 10 * MM), agnd, "nt-p1"),
            smd_pad("2", Point::new(12 * MM, 10 * MM), dgnd, "nt-p2"),
            smd_pad("3", Point::new(10 * MM, 15 * MM), vcc, "nt-p3"),
            smd_pad("4", Point::new(12 * MM, 15 * MM), gnd2, "nt-p4"),
        ],
        graphics: vec![Graphic {
            geom: GraphicGeom::Simple(Shape::Segment {
                a: Point::new(0, 0),
                b: Point::new(2 * MM, 0),
            }),
            layer: LayerId::F_CU,
            width: 300_000,
            filled: false,
            net: agnd,
            uuid: "nt-bridge-12".into(),
        }],
        barcodes: Vec::new(),
        mask_paste: Default::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: groups,
        jumper_groups: Vec::new(),
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: Vec::new(),
        component_class: Vec::new(),
        heights: Default::default(),
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        embed_orientation: None,
        uuid: "fp-nt1".into(),
    };

    b.footprints.push(nt);
    b.footprints.push(single_pad_fp("R1", Point::new(4 * MM, 10 * MM), agnd, "fp-r1"));
    b.footprints.push(single_pad_fp("R2", Point::new(18 * MM, 10 * MM), dgnd, "fp-r2"));
    (b, agnd, dgnd, vcc, gnd2)
}

// req: REQ_RTE_034
#[test]
fn req_rte_034_route_into_net_tie_from_either_net_without_short() {
    let (b, _, _, _, _) = net_tie_board(vec![vec!["1".into(), "2".into()]]);
    let idx = Arc::new(CopperIndex::build(&b));
    let snap = Arc::new(Snapshot::new(1, Arc::new(b)).with_part(1, Part::Index(idx)));

    // Route on AGND from R1.1 directly onto NT1.2 (which belongs to DGND).
    let mut r_agnd = Route::begin_on(
        snap.clone(),
        Start::Pad("R1.1"),
        Some(LayerId::F_CU),
        None,
        RouteSettings::default(),
    )
    .unwrap();
    match r_agnd.step(Point::new(12 * MM, 10 * MM)) {
        Outcome::Accepted { head, reached_pad } => {
            assert_eq!(head, Point::new(12 * MM, 10 * MM));
            assert_eq!(reached_pad.as_deref(), Some("NT1.2"));
        }
        other => panic!("expected AGND route into NT1.2 to be accepted, got {other:?}"),
    }
    let viols_agnd = commit_and_drc(&snap.board, r_agnd.commit_ops());
    assert!(
        !viols_agnd.iter().any(|v| v.kind == "shorting_items" || v.kind == "clearance"),
        "AGND route committed onto NT1.2 must not report shorting_items or clearance: {viols_agnd:?}"
    );

    // Route on DGND from R2.1 directly onto NT1.1 (which belongs to AGND).
    let mut r_dgnd = Route::begin_on(
        snap.clone(),
        Start::Pad("R2.1"),
        Some(LayerId::F_CU),
        None,
        RouteSettings::default(),
    )
    .unwrap();
    match r_dgnd.step(Point::new(10 * MM, 10 * MM)) {
        Outcome::Accepted { head, reached_pad } => {
            assert_eq!(head, Point::new(10 * MM, 10 * MM));
            assert_eq!(reached_pad.as_deref(), Some("NT1.1"));
        }
        other => panic!("expected DGND route into NT1.1 to be accepted, got {other:?}"),
    }
    let viols_dgnd = commit_and_drc(&snap.board, r_dgnd.commit_ops());
    assert!(
        !viols_dgnd.iter().any(|v| v.kind == "shorting_items" || v.kind == "clearance"),
        "DGND route committed onto NT1.1 must not report shorting_items or clearance: {viols_dgnd:?}"
    );

    // Walkaround conflict mode should also route directly into the tied pad without detouring.
    let walk_settings = RouteSettings {
        conflict_mode: ConflictMode::Walkaround,
        ..Default::default()
    };
    let mut r_walk = Route::begin_on(
        snap,
        Start::Pad("R1.1"),
        Some(LayerId::F_CU),
        None,
        walk_settings,
    )
    .unwrap();
    match r_walk.step(Point::new(12 * MM, 10 * MM)) {
        Outcome::Accepted { head, reached_pad } => {
            assert_eq!(head, Point::new(12 * MM, 10 * MM));
            assert_eq!(reached_pad.as_deref(), Some("NT1.2"));
        }
        other => panic!("expected Walkaround AGND route into NT1.2 to be accepted, got {other:?}"),
    }
}

#[test]
fn pads_outside_tie_group_still_block() {
    // 1. Pad 3 (VCC) and Pad 4 (GND2) are in a separate tie group, not tied to AGND/DGND.
    let (b, _, _, _, _) = net_tie_board(vec![
        vec!["1".into(), "2".into()],
        vec!["3".into(), "4".into()],
    ]);
    let idx = Arc::new(CopperIndex::build(&b));
    let snap = Arc::new(Snapshot::new(1, Arc::new(b)).with_part(1, Part::Index(idx)));

    let mut r_agnd = Route::begin_on(
        snap.clone(),
        Start::Pad("R1.1"),
        Some(LayerId::F_CU),
        None,
        RouteSettings::default(),
    )
    .unwrap();
    match r_agnd.step(Point::new(10 * MM, 15 * MM)) {
        Outcome::Rejected { blocker, .. } => {
            assert_eq!(
                blocker.item,
                Some(ItemRef::Pad { fp: 0, pad: 2 }),
                "expected NT1.3 to block AGND route, got {blocker:?}"
            );
        }
        other => panic!("expected AGND route into NT1.3 to be rejected, got {other:?}"),
    }

    let mut r_dgnd = Route::begin_on(
        snap,
        Start::Pad("R2.1"),
        Some(LayerId::F_CU),
        None,
        RouteSettings::default(),
    )
    .unwrap();
    match r_dgnd.step(Point::new(12 * MM, 15 * MM)) {
        Outcome::Rejected { blocker, .. } => {
            assert_eq!(
                blocker.item,
                Some(ItemRef::Pad { fp: 0, pad: 3 }),
                "expected NT1.4 to block DGND route, got {blocker:?}"
            );
        }
        other => panic!("expected DGND route into NT1.4 to be rejected, got {other:?}"),
    }

    // 2. A partial group containing only pad "1" does not exempt pad "2".
    let (b_partial, _, _, _, _) = net_tie_board(vec![vec!["1".into()]]);
    let idx_partial = Arc::new(CopperIndex::build(&b_partial));
    let snap_partial = Arc::new(Snapshot::new(1, Arc::new(b_partial)).with_part(1, Part::Index(idx_partial)));
    let mut r_partial = Route::begin_on(
        snap_partial,
        Start::Pad("R1.1"),
        Some(LayerId::F_CU),
        None,
        RouteSettings::default(),
    )
    .unwrap();
    match r_partial.step(Point::new(12 * MM, 10 * MM)) {
        Outcome::Rejected { blocker, .. } => {
            assert_eq!(
                blocker.item,
                Some(ItemRef::Pad { fp: 0, pad: 1 }),
                "expected NT1.2 to block when not in tie group, got {blocker:?}"
            );
        }
        other => panic!("expected AGND route into NT1.2 to be rejected with partial group, got {other:?}"),
    }
}

#[test]
fn optimise_and_drc_agree_on_net_tie_tracks_and_vias() {
    let (mut b, agnd, _dgnd, vcc, _) = net_tie_board(vec![vec!["1".into(), "2".into()]]);
    // Dogleg AGND track from NT1.1 (10, 10) -> (11, 12) -> NT1.2 (12, 10) on F.Cu.
    let seg1 = Track {
        geom: TrackGeom::Segment {
            a: Point::new(10 * MM, 10 * MM),
            b: Point::new(11 * MM, 12 * MM),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: agnd,
        uuid: "trk-dogleg-1".into(),
        locked: false,
    };
    let seg2 = Track {
        geom: TrackGeom::Segment {
            a: Point::new(11 * MM, 12 * MM),
            b: Point::new(12 * MM, 10 * MM),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: agnd,
        uuid: "trk-dogleg-2".into(),
        locked: false,
    };
    b.tracks.push(seg1);
    b.tracks.push(seg2);

    let idx = Arc::new(CopperIndex::build(&b));
    let snap = Arc::new(Snapshot::new(1, Arc::new(b.clone())).with_part(1, Part::Index(idx)));
    let line = ticad_route::line::Line::assemble(&b, 0);
    let ops = ticad_route::optimise::optimise(
        &snap,
        &[line],
        ticad_route::OptimiserEffort::High,
    );
    let mut optimised = b.clone();
    for op in ops {
        ticad_core::ops::apply(&mut optimised, op).unwrap();
    }
    // Optimiser should shortcut the dogleg straight into NT1.2 without treating NT1.2 as an obstacle.
    assert_eq!(
        optimised.tracks.len(),
        1,
        "expected optimiser to collapse dogleg into a single straight track into NT1.2, got {:?}",
        optimised.tracks
    );

    // A via on AGND at NT1.2 should also be exempt from DRC shorting_items.
    optimised.vias.push(Via {
        pos: Point::new(12 * MM, 10 * MM),
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: agnd,
        locked: false,
        uuid: "via-agnd-nt2".into(),
        unused: Default::default(),
        padstack: Default::default(),
        drill_info: Default::default(),
    });
    let viols_tied = ticad_drc::run(&optimised, &CopperIndex::build(&optimised), &DrcOptions::default());
    assert!(
        !viols_tied.iter().any(|v| v.kind == "shorting_items" || v.kind == "clearance"),
        "AGND track and via on NT1.2 must not report shorting_items or clearance: {viols_tied:?}"
    );

    // A track on an untied net (VCC) touching NT1.2 must still report a DRC short.
    optimised.tracks.push(Track {
        geom: TrackGeom::Segment {
            a: Point::new(10 * MM, 15 * MM),
            b: Point::new(12 * MM, 10 * MM),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: vcc,
        uuid: "trk-vcc-short".into(),
        locked: false,
    });
    let viols_untied = ticad_drc::run(&optimised, &CopperIndex::build(&optimised), &DrcOptions::default());
    assert!(
        viols_untied.iter().any(|v| v.kind == "shorting_items"),
        "untied VCC track touching NT1.2 must still report shorting_items: {viols_untied:?}"
    );
}
