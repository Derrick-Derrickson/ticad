//! Acceptance and unit tests for pad entry optimisation (T2.482, REQ_RTE_029).

use std::sync::Arc;
use ticad_core::{snapshot::Part, Snapshot};
use ticad_geom::CopperIndex;
use ticad_model::{
    Board, Footprint, LayerDef, LayerId, LayerSet, NetId, Nm, Pad, PadKind, PadShape, Point,
    Track, TrackGeom,
};
use ticad_route::line::{self, Line};
use ticad_route::pad_entry::{self, FixStatus, PadEntryRules};
use ticad_route::{Route, RouteSettings, Start};

const MM: Nm = 1_000_000;

fn pt(x_mm: f64, y_mm: f64) -> Point {
    Point::new((x_mm * 1_000_000.0).round() as i64, (y_mm * 1_000_000.0).round() as i64)
}

fn smd_layers(cu: LayerId) -> LayerSet {
    let mut s = LayerSet::single(cu);
    if cu == LayerId::F_CU {
        s.insert(LayerId::F_MASK);
        s.insert(LayerId::F_PASTE);
    } else if cu == LayerId::B_CU {
        s.insert(LayerId::B_MASK);
        s.insert(LayerId::B_PASTE);
    }
    s
}

fn make_pad(num: &str, pos: Point, size: (Nm, Nm), angle: f64, net: NetId, shape: PadShape) -> Pad {
    Pad {
        number: num.to_string(),
        kind: PadKind::Smd,
        shape,
        pos,
        angle,
        size,
        drill: None,
        layers: smd_layers(LayerId::F_CU),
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
        uuid: format!("pad-{num}"),
    }
}

fn make_board_with_pads(pads: Vec<(Pad, &str)>) -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    for id in [LayerId::F_MASK, LayerId::B_MASK, LayerId::F_PASTE, LayerId::B_PASTE] {
        b.layers.push(LayerDef { id, kind: "user".into(), user_name: None, function: None });
    }
    b.nets = Arc::new(vec![String::new(), "SIG1".to_string(), "SIG2".to_string()]);
    {
        let r = Arc::make_mut(&mut b.rules);
        r.clearance = 200_000;
        r.track_width = 250_000;
        r.min_track_width = 100_000;
    }
    for (i, (pad, ref_des)) in pads.into_iter().enumerate() {
        b.footprints.push(Footprint {
            lib_id: "Test:R".into(),
            reference: ref_des.into(),
            value: "R".into(),
            pos: pad.pos,
            angle: pad.angle,
            layer: LayerId::F_CU,
            locked: false,
            pads: vec![pad],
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
            uuid: format!("fp-{i}"),
        });
    }
    b
}

fn make_snapshot(b: Board) -> Arc<Snapshot> {
    let idx = Arc::new(CopperIndex::build(&b));
    Arc::new(Snapshot::new(0, Arc::new(b)).with_part(0, Part::Index(idx)))
}

fn make_line(pts: Vec<Point>, net: NetId, width: Nm) -> Line {
    let geoms = pts
        .windows(2)
        .map(|w| TrackGeom::Segment { a: w[0], b: w[1] })
        .collect();
    Line {
        tracks: vec![0],
        pts,
        geoms,
        net,
        layer: LayerId::F_CU,
        width,
    }
}

fn proto_track(net: NetId, width: Nm) -> Track {
    Track {
        geom: TrackGeom::Segment { a: Point::ZERO, b: Point::ZERO },
        width,
        layer: LayerId::F_CU,
        net,
        locked: false,
        uuid: "proto".to_string(),
    }
}

// req: REQ_RTE_029
#[test]
fn req_rte_029_centre_line_corner_and_side_entry_rules_followed_and_no_acute_entry_angle() {
    let net = NetId(1);
    let pad = make_pad("1", pt(0.0, 0.0), (1_000_000, 1_000_000), 0.0, net, PadShape::Rect);

    // 1. Centre-line + side entry, no acute angle: diagonal exit from pad centre must be
    // reshaped to exit along a centre-line perpendicular to a pad side before turning.
    let line_diag = make_line(vec![pt(0.0, 0.0), pt(3.0, 1.0)], net, 250_000);
    let side_rules = PadEntryRules {
        centre_line: true,
        allow_side: true,
        allow_corner: false,
        no_acute_angle: true,
    };
    let res = pad_entry::fix(&line_diag, &pad, &side_rules);
    assert_eq!(res.status, FixStatus::Reshaped, "diagonal entry should be reshaped: {}", res.reply);
    assert_eq!(res.line.pts.first(), Some(&pt(0.0, 0.0)));
    assert_eq!(res.line.pts.last(), Some(&pt(3.0, 1.0)));
    assert!(res.line.pts.len() >= 3, "expected intermediate exit point, got {:?}", res.line.pts);
    // First segment must be along a pad centre-line (dx == 0 or dy == 0) and exit outside the pad.
    let p0 = res.line.pts[0];
    let p1 = res.line.pts[1];
    assert!(
        p0.x == p1.x || p0.y == p1.y,
        "first segment must be on centre line (axis-aligned), got {p0:?} -> {p1:?}"
    );
    assert!(
        p1.x.abs() > 500_000 || p1.y.abs() > 500_000,
        "bend point must be outside the pad, got {p1:?}"
    );
    assert!(
        pad_entry::is_entry_compliant(&res.line, &pad, &side_rules),
        "reshaped line must satisfy side + centre-line + no-acute rules"
    );

    // 2. Corner-only entry: axis-aligned exit must be reshaped to exit through a pad corner.
    let line_side = make_line(vec![pt(0.0, 0.0), pt(3.0, 0.5)], net, 250_000);
    let corner_rules = PadEntryRules {
        centre_line: true,
        allow_side: false,
        allow_corner: true,
        no_acute_angle: true,
    };
    let res_corner = pad_entry::fix(&line_side, &pad, &corner_rules);
    assert_eq!(res_corner.status, FixStatus::Reshaped, "side entry should be reshaped for corner rule: {}", res_corner.reply);
    assert_eq!(res_corner.line.pts.first(), Some(&pt(0.0, 0.0)));
    assert_eq!(res_corner.line.pts.last(), Some(&pt(3.0, 0.5)));
    let c1 = res_corner.line.pts[1];
    assert_eq!(c1.x.abs(), c1.y.abs(), "square pad corner entry must exit along 45-deg corner ray, got {c1:?}");
    assert!(c1.x > 500_000 && c1.y > 500_000, "corner exit must clear the pad, got {c1:?}");
    assert!(
        pad_entry::is_entry_compliant(&res_corner.line, &pad, &corner_rules),
        "reshaped line must satisfy corner entry rules"
    );

    // 3. Off-centre entry when centre_line is required must be moved to the pad centre.
    let line_off = make_line(vec![pt(0.0, 0.2), pt(3.0, 0.2)], net, 250_000);
    let res_off = pad_entry::fix(&line_off, &pad, &side_rules);
    assert_eq!(res_off.status, FixStatus::Reshaped, "off-centre entry should be centred: {}", res_off.reply);
    assert_eq!(res_off.line.pts[0], pt(0.0, 0.0));
    assert!(
        pad_entry::is_entry_compliant(&res_off.line, &pad, &side_rules),
        "reshaped off-centre entry must be compliant"
    );

    // 4. Acute angle forbidden even when centre_line is false: oblique exit from pad edge
    // must be reshaped to perpendicular side exit.
    let no_acute_only = PadEntryRules {
        centre_line: false,
        allow_side: true,
        allow_corner: false,
        no_acute_angle: true,
    };
    let line_oblique = make_line(vec![pt(0.0, 0.0), pt(3.0, 1.2)], net, 250_000);
    let res_acute = pad_entry::fix(&line_oblique, &pad, &no_acute_only);
    assert_eq!(res_acute.status, FixStatus::Reshaped, "acute entry angle must be fixed: {}", res_acute.reply);
    assert!(
        pad_entry::is_entry_compliant(&res_acute.line, &pad, &no_acute_only),
        "reshaped line must have no acute entry angle"
    );
}

#[test]
fn pad_entry_never_creates_drc_violation_and_leaves_entry_with_reply_when_blocked() {
    let net1 = NetId(1);
    let net2 = NetId(2);
    let pad1 = make_pad("1", pt(0.0, 0.0), (1_000_000, 1_000_000), 0.0, net1, PadShape::Rect);
    // Place an obstacle pad on net2 blocking the +x side exit at (1.1, 0.0), leaving +y free.
    let blocker_x = make_pad("1", pt(1.1, 0.0), (600_000, 1_200_000), 0.0, net2, PadShape::Rect);

    let mut b = make_board_with_pads(vec![(pad1.clone(), "U1"), (blocker_x, "U2")]);
    // Add the original diagonal track (index 0) on net1 going to (2.0, 2.0) via y-side? Wait:
    // put target at (1.5, 2.0) so +x is blocked by U2 at (1.1, 0) if it goes right, whereas +y is free.
    let orig = Track {
        geom: TrackGeom::Segment { a: pt(0.0, 0.0), b: pt(1.5, 2.0) },
        width: 250_000,
        layer: LayerId::F_CU,
        net: net1,
        locked: false,
        uuid: "orig-track".to_string(),
    };
    b.tracks.push(orig.clone());
    let snap = make_snapshot(b);
    let line = Line::assemble(&snap.board, 0);
    let rules = PadEntryRules::default();

    let (outcome, ops) = pad_entry::fix_ops(&snap, &line, &pad1, &rules);
    assert_eq!(outcome.status, FixStatus::Reshaped, "expected +y side to succeed: {}", outcome.reply);
    assert!(!ops.is_empty());
    // Verify with line::verify over the full region that 0 violations are introduced.
    let region = ticad_model::Rect { min: pt(-2.0, -2.0), max: pt(4.0, 4.0) };
    let violations: Vec<_> = line::verify(&snap, &ops, region)
        .expect("verify succeeds")
        .into_iter()
        .filter(|v| v.kind != "invalid_outline")
        .collect();
    assert!(violations.is_empty(), "expected 0 DRC violations, got {violations:?}");

    // Now block ALL 4 sides around pad1 so no legal reshaping exists.
    let mut b_blocked = make_board_with_pads(vec![
        (pad1.clone(), "U1"),
        (make_pad("1", pt(1.1, 0.0), (600_000, 1_200_000), 0.0, net2, PadShape::Rect), "U2"),
        (make_pad("1", pt(-1.1, 0.0), (600_000, 1_200_000), 0.0, net2, PadShape::Rect), "U3"),
        (make_pad("1", pt(0.0, 1.1), (1_200_000, 600_000), 0.0, net2, PadShape::Rect), "U4"),
        (make_pad("1", pt(0.0, -1.1), (1_200_000, 600_000), 0.0, net2, PadShape::Rect), "U5"),
    ]);
    b_blocked.tracks.push(orig);
    let snap_blocked = make_snapshot(b_blocked);
    let line_blocked = Line::assemble(&snap_blocked.board, 0);

    let (blocked_out, blocked_ops) = pad_entry::fix_ops(&snap_blocked, &line_blocked, &pad1, &rules);
    assert_eq!(blocked_out.status, FixStatus::LeftUnchanged);
    assert!(blocked_ops.is_empty());
    assert_eq!(blocked_out.line.pts, line_blocked.pts);
    assert!(
        !blocked_out.reply.is_empty() && blocked_out.reply.to_lowercase().contains("no legal"),
        "reply must explain why entry was left unchanged, got: {}",
        blocked_out.reply
    );
}

#[test]
fn pad_entry_fixes_end_pad_and_rotated_pad_and_route_session() {
    let net = NetId(1);
    // Pad rotated 45 degrees at (10mm, 0).
    let pad_end = make_pad("2", pt(10.0, 0.0), (1_200_000, 800_000), 45.0, net, PadShape::Rect);
    let pad_start = make_pad("1", pt(0.0, 0.0), (1_000_000, 1_000_000), 0.0, net, PadShape::Rect);
    let rules = PadEntryRules::default();

    // Route ending on rotated pad_end.
    let line_end = make_line(vec![pt(6.0, 0.0), pt(10.0, 0.0)], net, 250_000);
    let res = pad_entry::fix(&line_end, &pad_end, &rules);
    assert_eq!(res.status, FixStatus::Reshaped, "rotated end pad should be reshaped: {}", res.reply);
    assert_eq!(res.line.pts.first(), Some(&pt(6.0, 0.0)));
    assert_eq!(res.line.pts.last(), Some(&pt(10.0, 0.0)));
    assert!(pad_entry::is_entry_compliant(&res.line, &pad_end, &rules));

    // Route session starting on U1.1 and ending on U2.2.
    let b = make_board_with_pads(vec![(pad_start, "U1"), (pad_end, "U2")]);
    let snap = make_snapshot(b);
    let mut route = Route::begin_on(snap.clone(), Start::Pad("U1.1"), None, None, RouteSettings::default()).unwrap();
    let out = route.to(&snap.board, snap.index().unwrap(), pt(10.0, 0.0));
    assert!(matches!(out, ticad_route::Outcome::Accepted { .. }));
    let outcomes = pad_entry::fix_route(&mut route, &rules);
    assert!(!outcomes.is_empty());
    // Both start and end pads should now be compliant.
    let b_ref = &route.snapshot().unwrap().board;
    let pad1_ref = &b_ref.footprints[0].pads[0];
    let pad2_ref = &b_ref.footprints[1].pads[0];
    let final_line = Line {
        tracks: vec![],
        pts: std::iter::once(route.tracks[0].endpoints().0)
            .chain(route.tracks.iter().map(|t| t.endpoints().1))
            .collect(),
        geoms: route.tracks.iter().map(|t| t.geom.clone()).collect(),
        net: route.net,
        layer: route.layer,
        width: route.width,
    };
    assert!(pad_entry::is_entry_compliant(&final_line, pad1_ref, &rules));
    assert!(pad_entry::is_entry_compliant(&final_line, pad2_ref, &rules));
    let _ = proto_track(net, 250_000);
    let _ = MM;
}

#[test]
fn pad_entry_fix_route_preserves_via_and_layers_and_supports_route_undo() {
    let net = NetId(1);
    let pad_start = make_pad("1", pt(0.0, 0.0), (1_000_000, 1_000_000), 0.0, net, PadShape::Rect);
    let mut pad_end = make_pad("2", pt(10.0, 4.0), (1_000_000, 1_000_000), 0.0, net, PadShape::Rect);
    pad_end.layers = smd_layers(LayerId::B_CU);

    let b = make_board_with_pads(vec![(pad_start, "U1"), (pad_end, "U2")]);
    let snap = make_snapshot(b);
    let mut route = Route::begin_on(snap.clone(), Start::Pad("U1.1"), None, None, RouteSettings::default()).unwrap();

    // Diagonal segment on F.Cu to (5, 2), then via to B.Cu, then diagonal segment on B.Cu to pad_end.
    assert!(matches!(
        route.to(&snap.board, snap.index().unwrap(), pt(5.0, 2.0)),
        ticad_route::Outcome::Accepted { .. }
    ));
    assert!(matches!(
        route.via(&snap.board, snap.index().unwrap(), LayerId::B_CU),
        ticad_route::Outcome::Accepted { .. }
    ));
    assert!(matches!(
        route.to(&snap.board, snap.index().unwrap(), pt(10.0, 4.0)),
        ticad_route::Outcome::Accepted { .. }
    ));

    let rules = PadEntryRules::default();
    let outcomes = pad_entry::fix_route(&mut route, &rules);
    assert_eq!(outcomes.len(), 2, "expected outcomes for both start and end pads");
    assert!(
        outcomes.iter().all(|o| o.status == FixStatus::Reshaped),
        "both F.Cu start and B.Cu end should be reshaped: {outcomes:?}"
    );

    // Check via and layer integrity.
    assert_eq!(route.vias.len(), 1);
    let via_pos = route.vias[0].pos;
    assert_eq!(via_pos, pt(5.0, 2.0));
    let f_tracks: Vec<_> = route.tracks.iter().filter(|t| t.layer == LayerId::F_CU).collect();
    let b_tracks: Vec<_> = route.tracks.iter().filter(|t| t.layer == LayerId::B_CU).collect();
    assert!(!f_tracks.is_empty(), "F.Cu tracks must remain on F.Cu");
    assert!(!b_tracks.is_empty(), "B.Cu tracks must remain on B.Cu");
    assert_eq!(f_tracks.last().unwrap().endpoints().1, via_pos, "F.Cu run must still end at via");
    assert_eq!(b_tracks.first().unwrap().endpoints().0, via_pos, "B.Cu run must still start at via");
    assert_eq!(route.head, pt(10.0, 4.0));
    assert_eq!(route.pending_len(), route.tracks.len() + route.vias.len());

    // Check compliance of each run on its own layer.
    let b_ref = &route.snapshot().unwrap().board;
    let pad1_ref = &b_ref.footprints[0].pads[0];
    let pad2_ref = &b_ref.footprints[1].pads[0];
    let f_line = Line {
        tracks: vec![],
        pts: std::iter::once(f_tracks[0].endpoints().0)
            .chain(f_tracks.iter().map(|t| t.endpoints().1))
            .collect(),
        geoms: f_tracks.iter().map(|t| t.geom.clone()).collect(),
        net: route.net,
        layer: LayerId::F_CU,
        width: route.width,
    };
    let b_line = Line {
        tracks: vec![],
        pts: std::iter::once(b_tracks[0].endpoints().0)
            .chain(b_tracks.iter().map(|t| t.endpoints().1))
            .collect(),
        geoms: b_tracks.iter().map(|t| t.geom.clone()).collect(),
        net: route.net,
        layer: LayerId::B_CU,
        width: route.width,
    };
    assert!(pad_entry::is_entry_compliant(&f_line, pad1_ref, &rules));
    assert!(pad_entry::is_entry_compliant(&b_line, pad2_ref, &rules));

    // Verify route.undo(1) and full undo work cleanly after fix_route.
    let expected_prev_head = route.tracks.last().unwrap().endpoints().0;
    let undone = route.undo(1);
    assert_eq!(undone, 1);
    assert_eq!(route.head, expected_prev_head, "route.head must match the new last track's start");
    assert_eq!(route.layer, LayerId::B_CU);
    assert_eq!(route.pending_len(), route.tracks.len() + route.vias.len());

    let total_left = route.pending_len();
    assert_eq!(route.undo(total_left), total_left);
    assert!(route.tracks.is_empty());
    assert!(route.vias.is_empty());
    assert_eq!(route.head, route.start);
    assert_eq!(route.layer, LayerId::F_CU);
}

#[test]
fn pad_entry_behind_face_and_short_exit_avoid_hairpins_and_pad_crossings() {
    let net1 = NetId(1);
    let net2 = NetId(2);
    let pad1 = make_pad("1", pt(0.0, 0.0), (1_000_000, 1_000_000), 0.0, net1, PadShape::Rect);

    // 1. Target behind/beside face with negative y: block +x, +y, -x so only -y is open,
    // and place target at (-0.8, -0.7) -> behind +x/+y, negative ly1.
    // Even simpler: block +x, +y, -y so -x must be used when target is at (0.65, -0.8) (sx_x1 < hw for -x, ly1 < 0),
    // and also test sx_x1 in (hw, x_min) = (0.5, 0.625) with target at (0.55, 1.5).
    let line_short_x = make_line(vec![pt(0.0, 0.0), pt(0.55, 1.5)], net1, 250_000);
    let rules = PadEntryRules::default();
    let res_short = pad_entry::fix(&line_short_x, &pad1, &rules);
    assert_eq!(res_short.status, FixStatus::Reshaped);
    // Must not double back: x coordinates along the path must be monotonic (0 -> 0.55 -> 0.55).
    for w in res_short.line.pts.windows(3) {
        let d1x = w[1].x - w[0].x;
        let d1y = w[1].y - w[0].y;
        let d2x = w[2].x - w[1].x;
        let d2y = w[2].y - w[1].y;
        let dot = (d1x as f64) * (d2x as f64) + (d1y as f64) * (d2y as f64);
        assert!(dot >= -1.0, "reshaped path must not double back (hairpin): {:?}", res_short.line.pts);
    }

    // 2. Block +x, +y, and -x so only -y is free, with target at (-0.4, -0.6) (sy_y1 in (hh, y_min)).
    let mut b = make_board_with_pads(vec![
        (pad1.clone(), "U1"),
        (make_pad("1", pt(1.1, 0.0), (600_000, 1_200_000), 0.0, net2, PadShape::Rect), "U2"),
        (make_pad("1", pt(0.0, 1.1), (1_200_000, 600_000), 0.0, net2, PadShape::Rect), "U3"),
        (make_pad("1", pt(-1.1, 0.0), (600_000, 1_200_000), 0.0, net2, PadShape::Rect), "U4"),
    ]);
    let orig = Track {
        geom: TrackGeom::Segment { a: pt(0.0, 0.0), b: pt(-0.4, -0.6) },
        width: 250_000,
        layer: LayerId::F_CU,
        net: net1,
        locked: false,
        uuid: "orig-neg-y".to_string(),
    };
    b.tracks.push(orig);
    let snap = make_snapshot(b);
    let line = Line::assemble(&snap.board, 0);
    let (out, ops) = pad_entry::fix_ops(&snap, &line, &pad1, &rules);
    assert_eq!(out.status, FixStatus::Reshaped, "expected -y exit to succeed: {}", out.reply);
    assert!(!ops.is_empty());
    for w in out.line.pts.windows(3) {
        let d1x = (w[1].x - w[0].x) as f64;
        let d1y = (w[1].y - w[0].y) as f64;
        let d2x = (w[2].x - w[1].x) as f64;
        let d2y = (w[2].y - w[1].y) as f64;
        assert!(d1x * d2x + d1y * d2y >= -1.0, "must not double back: {:?}", out.line.pts);
    }
}

#[test]
fn pre_existing_unrelated_violation_does_not_block_pad_entry_reshape() {
    let net1 = NetId(1);
    let net2 = NetId(2);
    let pad1 = make_pad("1", pt(0.0, 0.0), (1_000_000, 600_000), 0.0, net1, PadShape::Rect);
    let mut b = make_board_with_pads(vec![(pad1.clone(), "U1")]);
    // Track to reshape (index 0): diagonal entry out of pad1.
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a: pt(0.0, 0.0), b: pt(2.0, 1.0) },
        width: 250_000,
        layer: LayerId::F_CU,
        net: net1,
        locked: false,
        uuid: "target-track".to_string(),
    });
    // Pre-existing unrelated clearance violation on the board in the same area (two tracks too close).
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a: pt(-3.0, 2.0), b: pt(-1.0, 2.0) },
        width: 250_000,
        layer: LayerId::F_CU,
        net: net1,
        locked: false,
        uuid: "unrelated-a".to_string(),
    });
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a: pt(-3.0, 2.3), b: pt(-1.0, 2.3) },
        width: 250_000,
        layer: LayerId::F_CU,
        net: net2,
        locked: false,
        uuid: "unrelated-b".to_string(),
    });

    let snap = make_snapshot(b);
    let line = Line::assemble(&snap.board, 0);
    let rules = PadEntryRules::default();
    let (out, ops) = pad_entry::fix_ops(&snap, &line, &pad1, &rules);
    assert_eq!(out.status, FixStatus::Reshaped, "unrelated violation must not block reshape: {}", out.reply);
    assert!(!ops.is_empty());
    assert!(pad_entry::is_entry_compliant(&out.line, &pad1, &rules));
}
