//! Acceptance tests for hug-and-push routing mode (`ticad_route::hug`, T2.539: REQ_RTE_006).

use std::sync::Arc;
use ticad_core::{snapshot::Part, Session, Snapshot};
use ticad_drc::{checks::clearance::copper_clearance, DrcOptions};
use ticad_geom::prim::gap;
use ticad_geom::{CopperIndex, Prim};
use ticad_model::*;
use ticad_route::{ConflictMode, CornerStyle, Outcome, Route, RouteSettings, Start};

const MM: Nm = 1_000_000;

fn make_pad(num: &str, pos: Point, net: NetId, size: Nm) -> Pad {
    Pad {
        number: num.into(),
        kind: PadKind::ThruHole,
        shape: PadShape::Circle,
        pos,
        angle: 0.0,
        size: (size, size),
        drill: Some(Drill {
            size: (size / 2, size / 2),
            offset: Point::new(0, 0),
            info: Default::default(),
        }),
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
        uuid: format!("p-{num}-{}-{}", pos.x, pos.y),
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

fn make_board(with_outline: bool) -> (Board, NetId, NetId) {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef {
            id,
            kind: "signal".into(),
            user_name: None,
            function: None,
        });
    }
    b.layers.push(LayerDef {
        id: LayerId::EDGE_CUTS,
        kind: "user".into(),
        user_name: None,
        function: None,
    });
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
    if with_outline {
        b.graphics.push(Graphic {
            geom: GraphicGeom::Simple(Shape::Rect {
                a: Point::new(-5 * MM, -5 * MM),
                b: Point::new(20 * MM, 5 * MM),
            }),
            width: 100_000,
            layer: LayerId::EDGE_CUTS,
            filled: false,
            net: NetId::NONE,
            uuid: "edge-rect".into(),
        });
    }
    (b, net_a, net_b)
}

fn seg(a: Point, b: Point, net: NetId, locked: bool, uuid: &str) -> Track {
    Track {
        geom: TrackGeom::Segment { a, b },
        width: 250_000,
        layer: LayerId::F_CU,
        net,
        locked,
        uuid: uuid.into(),
    }
}

fn snap_of(b: &Board) -> Arc<Snapshot> {
    let idx = Arc::new(CopperIndex::build(b));
    let mut snap = Snapshot::new(0, Arc::new(b.clone()));
    snap = snap.with_part(0, Part::Index(idx));
    Arc::new(snap)
}

fn assert_clean(b: &Board) {
    let idx = CopperIndex::build(b);
    let viols = copper_clearance(b, &idx, &DrcOptions::default());
    assert!(
        viols.is_empty(),
        "expected 0 copper clearance violations, got {}: {viols:?}",
        viols.len()
    );
}

// req: REQ_RTE_006
#[test]
fn req_rte_006_route_hugs_copper_at_minimum_clearance_and_pushes_only_where_hugging_fails() {
    // Case 1: Obstacle can be walked around -> route hugs it at minimum clearance, obstacle unmoved.
    let (mut b1, net_a, net_b) = make_board(true);
    b1.footprints.push(make_fp(
        "U1",
        Point::new(0, 0),
        vec![
            make_pad("1", Point::new(0, 0), net_a, 1_000_000),
            make_pad("2", Point::new(12 * MM, 0), net_a, 1_000_000),
        ],
    ));
    let hug_obs = seg(
        Point::new(5 * MM, -1_500_000),
        Point::new(5 * MM, 1_500_000),
        net_b,
        false,
        "trk-hug",
    );
    b1.tracks.push(hug_obs.clone());

    let mut sess1 = Session::from_board(b1.clone());
    let settings = RouteSettings {
        conflict_mode: ConflictMode::HugAndPush,
        corner_style: CornerStyle::AnyAngle,
        ..RouteSettings::default()
    };
    let mut r1 = Route::begin_on(sess1.snapshot(), Start::Pad("U1.1"), None, None, settings.clone()).unwrap();
    let out1 = r1.step(Point::new(12 * MM, 0));
    assert!(
        matches!(out1, Outcome::Accepted { head, .. } if head == Point::new(12 * MM, 0)),
        "expected route to reach U1.2 by hugging, got {out1:?}"
    );
    let ops1 = r1.commit_ops();
    sess1.apply_named("hug route", ops1).unwrap();
    let res1 = &sess1.board;
    assert_clean(res1);
    assert!(
        res1.tracks.iter().any(|t| t == &hug_obs),
        "obstacle must remain completely unmoved when walking succeeds"
    );
    let obs_prim = Prim::cap(Point::new(5 * MM, -1_500_000), Point::new(5 * MM, 1_500_000), hug_obs.width / 2);
    let min_gap = res1
        .tracks
        .iter()
        .filter(|t| t.net == net_a)
        .map(|t| match t.geom {
            TrackGeom::Segment { a, b } => gap(&Prim::cap(a, b, t.width / 2), &obs_prim),
            TrackGeom::Arc { start, mid, end } => gap(&Prim::arc(start, mid, end, t.width / 2), &obs_prim),
        })
        .fold(f64::INFINITY, f64::min);
    assert!(
        (200_000.0 - 1.0..=300_000.0).contains(&min_gap),
        "expected route to hug obstacle near minimum 200_000 nm clearance, got {min_gap}"
    );

    // Case 2: First obstacle can be hugged, second obstacle spans the board so hugging fails ->
    // first obstacle stays unmoved, only the blocking obstacle is pushed, 0 violations.
    let (mut b2, net_a2, net_b2) = make_board(true);
    b2.footprints.push(make_fp(
        "U1",
        Point::new(0, 0),
        vec![
            make_pad("1", Point::new(0, 0), net_a2, 1_000_000),
            make_pad("2", Point::new(15 * MM, 0), net_a2, 250_000),
        ],
    ));
    let hug_obs2 = seg(
        Point::new(4 * MM, -1_500_000),
        Point::new(4 * MM, 1_500_000),
        net_b2,
        false,
        "trk-hug-2",
    );
    let push_obs = seg(
        Point::new(11 * MM, -4_200_000),
        Point::new(11 * MM, 4_200_000),
        net_b2,
        false,
        "trk-push",
    );
    b2.tracks.push(hug_obs2.clone());
    b2.tracks.push(push_obs.clone());

    let mut sess2 = Session::from_board(b2);
    let mut r2 = Route::begin_on(sess2.snapshot(), Start::Pad("U1.1"), None, None, settings).unwrap();
    let out2 = r2.step(Point::new(15 * MM, 0));
    assert!(
        matches!(out2, Outcome::Accepted { head, .. } if head == Point::new(15 * MM, 0)),
        "expected route to complete by hugging then pushing, got {out2:?}"
    );
    let ops2 = r2.commit_ops();
    sess2.apply_named("hug and push route", ops2).unwrap();
    let res2 = &sess2.board;
    assert_clean(res2);
    assert!(
        res2.tracks.iter().any(|t| t == &hug_obs2),
        "first obstacle must stay unmoved where hugging succeeded"
    );
    assert!(
        !res2.tracks.iter().any(|t| t == &push_obs),
        "blocking obstacle must be pushed where hugging failed"
    );
    assert!(
        res2.tracks.iter().any(|t| t.net == net_b2 && t.uuid != hug_obs2.uuid),
        "pushed obstacle net must still have its reshaped tracks"
    );
}

#[test]
fn hug_rejects_cleanly_when_both_walk_and_push_fail() {
    let (mut b, net_a, net_b) = make_board(true);
    b.footprints.push(make_fp(
        "U1",
        Point::new(0, 0),
        vec![
            make_pad("1", Point::new(0, 0), net_a, 1_000_000),
            make_pad("2", Point::new(15 * MM, 0), net_a, 1_000_000),
        ],
    ));
    // Locked full-height track cannot be walked around and cannot be pushed.
    let locked_obs = seg(
        Point::new(8 * MM, -4_500_000),
        Point::new(8 * MM, 4_500_000),
        net_b,
        true,
        "trk-locked",
    );
    b.tracks.push(locked_obs);

    let snap = snap_of(&b);
    let settings = RouteSettings {
        conflict_mode: ConflictMode::HugAndPush,
        corner_style: CornerStyle::AnyAngle,
        ..RouteSettings::default()
    };
    let mut r = Route::begin_on(snap, Start::Pad("U1.1"), None, None, settings).unwrap();
    let out = r.step(Point::new(15 * MM, 0));
    assert!(
        matches!(out, Outcome::Rejected { .. }),
        "expected rejection when both walk and push fail, got {out:?}"
    );
    assert!(r.tracks.is_empty(), "rejected step must not leave pending tracks");
}
