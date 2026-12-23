//! Autorouting scopes and routing selected connections (T3.018, REQ_RTE_027, REQ_RTE_153).

use std::sync::Arc;
use ticad_drc::{DrcMode, DrcOptions};
use ticad_model::*;
use ticad_route::finish::{finish, FinishOptions, Finished};
use ticad_route::scope::{resolve_selection_targets, selection_targets, RouteScope, SelectedTarget};

const MM: Nm = 1_000_000;

fn smd_pad(num: &str, pos: Point, net: NetId, uuid: &str) -> Pad {
    Pad {
        number: num.into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        angle: 0.0,
        size: (600_000, 600_000),
        drill: None,
        layers: LayerSet::single(LayerId::F_CU)
            .union(LayerSet::single(LayerId::F_MASK))
            .union(LayerSet::single(LayerId::F_PASTE)),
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

fn fp(reference: &str, pos: Point, pads: Vec<Pad>) -> Footprint {
    Footprint {
        lib_id: "Test:P".into(),
        reference: reference.into(),
        value: "P".into(),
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

fn base_board() -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    for id in [LayerId::F_MASK, LayerId::F_PASTE, LayerId::EDGE_CUTS] {
        b.layers.push(LayerDef { id, kind: "user".into(), user_name: None, function: None });
    }
    let r = Arc::make_mut(&mut b.rules);
    r.clearance = 200_000;
    r.track_width = 250_000;
    r.min_track_width = 100_000;
    r.min_via_diameter = 600_000;
    r.min_through_hole = 300_000;
    r.min_annular_ring = 150_000;
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Rect {
            a: Point::mm(0.0, 0.0),
            b: Point::mm(60.0, 60.0),
        }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: "outline".into(),
    });
    b
}

fn apply_finished(b: &mut Board, f: &Finished) {
    b.tracks.retain(|t| !f.removed_tracks.contains(&t.uuid));
    b.vias.retain(|v| !f.removed_vias.contains(&v.uuid));
    for t in &f.added_tracks {
        b.tracks.push(t.clone());
    }
    for v in &f.added_vias {
        b.vias.push(v.clone());
    }
}

fn unrouted_nets(b: &Board) -> Vec<String> {
    let mut nets: Vec<String> = ticad_conn::ratsnest(b)
        .into_iter()
        .map(|e| b.net_name(e.net).to_owned())
        .collect();
    nets.sort();
    nets.dedup();
    nets
}

// req: REQ_RTE_153
#[test]
fn req_rte_153_scope_net_class_routes_only_that_class() {
    let mut b = base_board();
    let n_hs1 = b.intern_net("HS1");
    let n_hs2 = b.intern_net("HS2");
    let n_pwr = b.intern_net("PWR");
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
            priority: None,
            patterns: vec!["HS*".into()],
        });
    }

    b.footprints.push(fp(
        "U1",
        Point::mm(10.0, 10.0),
        vec![
            smd_pad("1", Point::mm(10.0, 10.0), n_hs1, "u1-1"),
            smd_pad("2", Point::mm(10.0, 15.0), n_hs2, "u1-2"),
            smd_pad("3", Point::mm(10.0, 20.0), n_pwr, "u1-3"),
        ],
    ));
    b.footprints.push(fp(
        "U2",
        Point::mm(25.0, 10.0),
        vec![
            smd_pad("1", Point::mm(25.0, 10.0), n_hs1, "u2-1"),
            smd_pad("2", Point::mm(25.0, 15.0), n_hs2, "u2-2"),
            smd_pad("3", Point::mm(25.0, 20.0), n_pwr, "u2-3"),
        ],
    ));

    // Pre-existing track of PWR (outside HighSpeed scope) blocking HS1's direct path:
    // with rip_outside = false (default), finishing HighSpeed must not rip PWR's track.
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a: Point::mm(17.5, 8.0), b: Point::mm(17.5, 12.0) },
        width: 250_000,
        layer: LayerId::F_CU,
        net: n_pwr,
        locked: false,
        uuid: "pwr-blocker".into(),
    });

    let opts = FinishOptions {
        scope: RouteScope::NetClass("HighSpeed".into()),
        rip_outside: false,
        ..Default::default()
    };
    let f = finish(&b, &opts);
    assert_eq!(f.routed + f.routed_by_rip, 2, "expected both HighSpeed nets routed: {:?}", f.log);
    assert_eq!(f.failed, 0, "expected 0 failed in HighSpeed scope");
    assert!(
        !f.removed_tracks.iter().any(|u| u == "pwr-blocker"),
        "rip-up must not touch copper outside scope when rip_outside is false"
    );

    apply_finished(&mut b, &f);
    assert_eq!(unrouted_nets(&b), vec!["PWR".to_string()], "only PWR should remain unrouted");

    // Case 2: F.Cu only, with out-of-scope PWR tracks completely walling off HS1's pad so it can
    // only be routed by ripping out-of-scope copper.
    let mut b_wall = base_board();
    let w_hs1 = b_wall.intern_net("HS1");
    let w_pwr = b_wall.intern_net("PWR");
    {
        let r = Arc::make_mut(&mut b_wall.rules);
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
            priority: None,
            patterns: vec!["HS*".into()],
        });
    }
    b_wall.footprints.push(fp(
        "U1",
        Point::mm(10.0, 10.0),
        vec![smd_pad("1", Point::mm(10.0, 10.0), w_hs1, "w-u1-1")],
    ));
    b_wall.footprints.push(fp(
        "U2",
        Point::mm(20.0, 10.0),
        vec![smd_pad("1", Point::mm(20.0, 10.0), w_hs1, "w-u2-1")],
    ));
    let wall_pts = [
        (Point::mm(8.0, 8.0), Point::mm(12.0, 8.0), "wall-n"),
        (Point::mm(12.0, 8.0), Point::mm(12.0, 12.0), "wall-e"),
        (Point::mm(12.0, 12.0), Point::mm(8.0, 12.0), "wall-s"),
        (Point::mm(8.0, 12.0), Point::mm(8.0, 8.0), "wall-w"),
    ];
    for (a, b_pt, uid) in wall_pts {
        b_wall.tracks.push(Track {
            geom: TrackGeom::Segment { a, b: b_pt },
            width: 250_000,
            layer: LayerId::F_CU,
            net: w_pwr,
            locked: false,
            uuid: uid.into(),
        });
    }

    let f_no_rip = finish(
        &b_wall,
        &FinishOptions {
            layers: Some(vec![LayerId::F_CU]),
            rip: true,
            scope: RouteScope::NetClass("HighSpeed".into()),
            rip_outside: false,
            ..Default::default()
        },
    );
    assert_eq!(f_no_rip.routed + f_no_rip.routed_by_rip, 0, "must not route through out-of-scope wall when rip_outside=false");
    assert_eq!(f_no_rip.failed, 1, "blocked in-scope connection should report failed=1");
    assert!(f_no_rip.removed_tracks.is_empty(), "rip_outside=false must rip nothing outside scope");

    let f_rip = finish(
        &b_wall,
        &FinishOptions {
            layers: Some(vec![LayerId::F_CU]),
            rip: true,
            scope: RouteScope::NetClass("HighSpeed".into()),
            rip_outside: true,
            ..Default::default()
        },
    );
    assert_eq!(f_rip.routed + f_rip.routed_by_rip, 1, "rip_outside=true should rip wall and route HS1: {:?}", f_rip.log);
    assert_eq!(f_rip.failed, 0);
    assert!(!f_rip.removed_tracks.is_empty(), "rip_outside=true should rip out-of-scope wall track");
    apply_finished(&mut b_wall, &f_rip);
    let drc_wall = ticad_drc::run_board(
        &b_wall,
        &DrcOptions { skip_unconnected: true, region: None, mode: DrcMode::Batch },
    );
    assert!(drc_wall.is_empty(), "routed board after rip_outside=true should pass DRC: {drc_wall:?}");
}

// req: REQ_RTE_153
#[test]
fn req_rte_153_scope_area_component_and_connection() {
    // 1. Area scope: only connections inside the rectangle are routed.
    let mut b_area = base_board();
    let n1 = b_area.intern_net("N1");
    let n2 = b_area.intern_net("N2");
    b_area.footprints.push(fp(
        "R1",
        Point::mm(10.0, 10.0),
        vec![smd_pad("1", Point::mm(10.0, 10.0), n1, "r1-1")],
    ));
    b_area.footprints.push(fp(
        "R2",
        Point::mm(20.0, 10.0),
        vec![smd_pad("1", Point::mm(20.0, 10.0), n1, "r2-1")],
    ));
    b_area.footprints.push(fp(
        "R3",
        Point::mm(10.0, 40.0),
        vec![smd_pad("1", Point::mm(10.0, 40.0), n2, "r3-1")],
    ));
    b_area.footprints.push(fp(
        "R4",
        Point::mm(20.0, 40.0),
        vec![smd_pad("1", Point::mm(20.0, 40.0), n2, "r4-1")],
    ));

    let f_area = finish(
        &b_area,
        &FinishOptions {
            scope: RouteScope::Area(Rect::from_points(Point::mm(5.0, 5.0), Point::mm(25.0, 15.0))),
            ..Default::default()
        },
    );
    assert_eq!(f_area.routed, 1);
    apply_finished(&mut b_area, &f_area);
    assert_eq!(unrouted_nets(&b_area), vec!["N2".to_string()]);

    // 2. Component scope: only connections touching U1 are routed.
    let mut b_comp = base_board();
    let c1 = b_comp.intern_net("C1");
    let c2 = b_comp.intern_net("C2");
    b_comp.footprints.push(fp(
        "U1",
        Point::mm(10.0, 10.0),
        vec![smd_pad("1", Point::mm(10.0, 10.0), c1, "u1-1")],
    ));
    b_comp.footprints.push(fp(
        "U2",
        Point::mm(20.0, 10.0),
        vec![smd_pad("1", Point::mm(20.0, 10.0), c1, "u2-1")],
    ));
    b_comp.footprints.push(fp(
        "U3",
        Point::mm(10.0, 20.0),
        vec![smd_pad("1", Point::mm(10.0, 20.0), c2, "u3-1")],
    ));
    b_comp.footprints.push(fp(
        "U4",
        Point::mm(20.0, 20.0),
        vec![smd_pad("1", Point::mm(20.0, 20.0), c2, "u4-1")],
    ));

    let f_comp = finish(
        &b_comp,
        &FinishOptions {
            scope: RouteScope::Component("U1".into()),
            ..Default::default()
        },
    );
    assert_eq!(f_comp.routed, 1);
    apply_finished(&mut b_comp, &f_comp);
    assert_eq!(unrouted_nets(&b_comp), vec!["C2".to_string()]);

    // 3. Connection scope: on a 3-pad net (two ratsnest edges), only the named connection is routed.
    let mut b_conn = base_board();
    let bus = b_conn.intern_net("BUS");
    b_conn.footprints.push(fp(
        "J1",
        Point::mm(10.0, 10.0),
        vec![smd_pad("1", Point::mm(10.0, 10.0), bus, "j1-1")],
    ));
    b_conn.footprints.push(fp(
        "J2",
        Point::mm(20.0, 10.0),
        vec![smd_pad("1", Point::mm(20.0, 10.0), bus, "j2-1")],
    ));
    b_conn.footprints.push(fp(
        "J3",
        Point::mm(35.0, 10.0),
        vec![smd_pad("1", Point::mm(35.0, 10.0), bus, "j3-1")],
    ));

    let f_conn = finish(
        &b_conn,
        &FinishOptions {
            scope: RouteScope::Connection { from: "J1.1".into(), to: "J2.1".into() },
            ..Default::default()
        },
    );
    assert_eq!(f_conn.routed, 1);
    apply_finished(&mut b_conn, &f_conn);
    assert_eq!(ticad_conn::ratsnest(&b_conn).len(), 1, "J2.1 -> J3.1 should remain unrouted");
}

// req: REQ_RTE_027
#[test]
fn req_rte_027_selected_ratsnest_lines_routed_in_order() {
    // Two crossing connections on F.Cu only (no B.Cu in allowed layers):
    // N1 is longer (16,15)->(24,15), N2 is shorter (20,12)->(20,18).
    // If sorted by length, N2 would route first; in selection order [N1, N2], N1 is routed first
    // (taking the straight horizontal line) and N2 must route around N1 (never ripping N1 since
    // rip = false).
    let mut b = base_board();
    let n1 = b.intern_net("N1");
    let n2 = b.intern_net("N2");
    b.footprints.push(fp(
        "A1",
        Point::mm(16.0, 15.0),
        vec![smd_pad("1", Point::mm(16.0, 15.0), n1, "a1-1")],
    ));
    b.footprints.push(fp(
        "A2",
        Point::mm(24.0, 15.0),
        vec![smd_pad("1", Point::mm(24.0, 15.0), n1, "a2-1")],
    ));
    b.footprints.push(fp(
        "B1",
        Point::mm(20.0, 12.0),
        vec![smd_pad("1", Point::mm(20.0, 12.0), n2, "b1-1")],
    ));
    b.footprints.push(fp(
        "B2",
        Point::mm(20.0, 18.0),
        vec![smd_pad("1", Point::mm(20.0, 18.0), n2, "b2-1")],
    ));

    let sel = vec![
        SelectedTarget::Ratsnest { net: n1, a: Point::mm(16.0, 15.0), b: Point::mm(24.0, 15.0) },
        SelectedTarget::Ratsnest { net: n2, a: Point::mm(20.0, 12.0), b: Point::mm(20.0, 18.0) },
    ];
    let f = finish(
        &b,
        &FinishOptions {
            rip: false,
            layers: Some(vec![LayerId::F_CU]),
            scope: RouteScope::Selection(sel),
            ..Default::default()
        },
    );
    assert_eq!(f.routed, 2, "both connections should route on F.Cu: {:?}", f.log);
    assert_eq!(f.routed_by_rip, 0, "route.selected has rip-up off");
    // N1 was routed first, so its track goes straight along y = 15mm.
    let n1_straight = f.added_tracks.iter().any(|t| {
        t.net == n1 && {
            let (p, q) = t.endpoints();
            p.y == 15 * MM && q.y == 15 * MM
        }
    });
    assert!(n1_straight, "first-selected N1 should get the straight path along y=15mm");
    // N2 was routed second, so it must detour around N1's pads/track (not a single straight x=20mm line).
    let n2_tracks: Vec<&Track> = f.added_tracks.iter().filter(|t| t.net == n2).collect();
    assert!(n2_tracks.len() > 1, "second-selected N2 should detour around N1, got {} segment(s)", n2_tracks.len());

    // Replayed through the DRC checker: no clearance, crossing, or unconnected violations.
    apply_finished(&mut b, &f);
    let violations = ticad_drc::run_board(
        &b,
        &DrcOptions { skip_unconnected: false, region: None, mode: DrcMode::Batch },
    );
    assert!(violations.is_empty(), "routed board must obey interactive router rules (DRC): {violations:?}");
}

#[test]
fn selection_ratsnest_matches_partly_routed_net_and_rejects_unknown() {
    let mut b = base_board();
    let n1 = b.intern_net("N1");
    b.footprints.push(fp(
        "A",
        Point::mm(10.0, 10.0),
        vec![smd_pad("1", Point::mm(10.0, 10.0), n1, "a-1")],
    ));
    b.footprints.push(fp(
        "B",
        Point::mm(20.0, 10.0),
        vec![smd_pad("1", Point::mm(20.0, 10.0), n1, "b-1")],
    ));
    // Partial stub from A.1 to (13, 10), so the ratsnest edge runs from track-end (13, 10) to B.1 (20, 10).
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a: Point::mm(10.0, 10.0), b: Point::mm(13.0, 10.0) },
        width: 250_000,
        layer: LayerId::F_CU,
        net: n1,
        locked: false,
        uuid: "stub-1".into(),
    });

    let err = selection_targets(&b, &["A.1".into(), "not_a_pad".into()]).unwrap_err();
    assert!(err.contains("not_a_pad"), "unknown selection item should be rejected, got: {err}");

    let resolved = resolve_selection_targets(&b, &["stub-1".into(), "A.1->B.1".into()])
        .expect("mixed selection with known non-routable track should succeed");
    assert_eq!(resolved.ignored, vec![("stub-1".to_owned(), "track")]);
    assert_eq!(resolved.targets.len(), 1);

    let targets = resolved.targets;
    let f = finish(
        &b,
        &FinishOptions {
            rip: false,
            layers: Some(vec![LayerId::F_CU]),
            scope: RouteScope::Selection(targets),
            ..Default::default()
        },
    );
    assert_eq!(f.routed, 1, "partly routed A.1->B.1 should still match and route: {:?}", f.log);
    assert_eq!(f.failed, 0);
}
