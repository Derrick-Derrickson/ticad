//! Automatic loop removal (REQ_RTE_028).

use std::sync::Arc;
use ticad_core::{snapshot::Part, Session, Snapshot};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::*;
use ticad_route::{CornerStyle, Outcome, Route, RouteSettings, Start};

fn snap_of(b: Board) -> Arc<Snapshot> {
    let idx = Arc::new(CopperIndex::build(&b));
    Arc::new(Snapshot::new(0, Arc::new(b)).with_part(0, Part::Index(idx)))
}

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
    b.layers.push(LayerDef {
        id: LayerId::EDGE_CUTS,
        kind: "user".into(),
        user_name: None,
        function: None,
    });
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Rect {
            a: Point::mm(-10.0, -20.0),
            b: Point::mm(40.0, 40.0),
        }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: "outline".into(),
    });
    {
        let r = Arc::make_mut(&mut b.rules);
        r.track_width = 250_000;
        r.min_track_width = 100_000;
        r.clearance = 150_000;
        r.min_clearance = 150_000;
        r.via_size = 600_000;
        r.via_drill = 300_000;
        r.min_via_diameter = 400_000;
        r.min_through_hole = 200_000;
        r.min_annular_ring = 100_000;
        r.netclasses_mut().clear();
    }
    b
}

fn make_smd_pad(num: &str, pos: Point, net: NetId) -> Pad {
    Pad {
        number: num.into(),
        kind: PadKind::Smd,
        shape: PadShape::Circle,
        pos,
        angle: 0.0,
        size: (800_000, 800_000),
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
        uuid: format!("pad-{num}-{}-{}", pos.x, pos.y),
    }
}

fn add_pad_fp(b: &mut Board, ref_name: &str, pads: Vec<(&str, Point, NetId)>) {
    let pos = pads.first().map_or(Point::new(0, 0), |p| p.1);
    let pads = pads
        .into_iter()
        .map(|(num, p, net)| make_smd_pad(num, p, net))
        .collect();
    b.footprints.push(Footprint {
        lib_id: "Test:FP".into(),
        reference: ref_name.into(),
        value: "FP".into(),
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
        uuid: format!("fp-{ref_name}"),
    });
}

fn add_track(b: &mut Board, uuid: &str, a: Point, pt_b: Point, layer: LayerId, net: NetId, locked: bool) {
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a, b: pt_b },
        width: 250_000,
        layer,
        net,
        locked,
        uuid: uuid.into(),
    });
}

fn add_via(b: &mut Board, uuid: &str, pos: Point, net: NetId, locked: bool) {
    b.vias.push(Via {
        pos,
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net,
        locked,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: uuid.into(),
        drill_info: Default::default(),
    });
}

fn assert_net_connected_clean(b: &Board, net: NetId) {
    let idx = CopperIndex::build(b);
    let conn = ticad_conn::compute(b, &idx);
    let net_rats: Vec<_> = conn.ratsnest.iter().filter(|e| e.net == net).collect();
    assert!(net_rats.is_empty(), "expected 0 ratsnest edges for net, got {net_rats:?}");
    let net_dangling: Vec<_> = conn
        .dangling
        .iter()
        .filter(|&&i| idx.items[i as usize].net == net)
        .map(|&i| idx.items[i as usize].item)
        .collect();
    assert!(net_dangling.is_empty(), "expected 0 dangling items for net, got {net_dangling:?}");
}

fn pad_cluster(b: &Board, idx: &CopperIndex, conn: &ticad_conn::Connectivity, ref_name: &str, pad_num: &str) -> u32 {
    let (fi, pi) = b.find_pad(&format!("{ref_name}.{pad_num}")).unwrap();
    let target = ItemRef::Pad { fp: fi as u32, pad: pi as u32 };
    let idx_id = idx.items.iter().position(|it| it.item == target).unwrap();
    conn.cluster[idx_id]
}

fn settings_default() -> RouteSettings {
    RouteSettings {
        corner_style: CornerStyle::AnyAngle,
        ..RouteSettings::default()
    }
}

// req: REQ_RTE_028
#[test]
fn req_rte_028_old_copper_removed_when_new_route_duplicates_connection() {
    let mut b = base_board();
    let net_a = b.intern_net("A");
    add_pad_fp(&mut b, "U1", vec![("1", Point::mm(0.0, 0.0), net_a), ("2", Point::mm(10.0, 0.0), net_a)]);

    // Existing detour path connecting U1.1 and U1.2.
    add_track(&mut b, "old-1", Point::mm(0.0, 0.0), Point::mm(0.0, 5.0), LayerId::F_CU, net_a, false);
    add_track(&mut b, "old-2", Point::mm(0.0, 5.0), Point::mm(10.0, 5.0), LayerId::F_CU, net_a, false);
    add_track(&mut b, "old-3", Point::mm(10.0, 5.0), Point::mm(10.0, 0.0), LayerId::F_CU, net_a, false);
    assert_net_connected_clean(&b, net_a);

    let snap = snap_of(b);
    let mut sess = Session::from_snapshot(&snap, None);
    let mut r = Route::begin_on(snap, Start::Pad("U1.1"), None, None, settings_default()).unwrap();
    assert!(r.settings.loop_removal);
    let out = r.step(Point::mm(10.0, 0.0));
    assert!(matches!(out, Outcome::Accepted { .. }), "expected acceptance, got {out:?}");

    sess.apply(r.commit_ops()).unwrap();
    let after = &sess.board;
    assert_eq!(after.tracks.len(), 1, "expected only the new direct track, got {:?}", after.tracks);
    assert!(!after.tracks.iter().any(|t| t.uuid.starts_with("old-")));
    assert_net_connected_clean(after, net_a);

    // Undo in one step restores the old path.
    assert!(sess.undo());
    let undone = &sess.board;
    assert_eq!(undone.tracks.len(), 3);
    assert_net_connected_clean(undone, net_a);
}

// req: REQ_RTE_028
#[test]
fn req_rte_028_setting_per_net_class_keeps_both_paths() {
    let mut b = base_board();
    let net_keep = b.intern_net("KEEP");
    let net_clean = b.intern_net("CLEAN");
    {
        let r = Arc::make_mut(&mut b.rules);
        r.netclasses_mut().push(NetClass {
            name: "KeepLoops".into(),
            clearance: None,
            track_width: None,
            via_diameter: None,
            via_drill: None,
            diff_pair_gap: None,
            microvia_diameter: None,
            microvia_drill: None,
            diff_pair_width: None,
            diff_pair_via_gap: None,
            priority: Some(0),
            patterns: vec!["KEEP".into()],
        });
    }

    add_pad_fp(&mut b, "U1", vec![("1", Point::mm(0.0, 0.0), net_keep), ("2", Point::mm(10.0, 0.0), net_keep)]);
    add_track(&mut b, "keep-1", Point::mm(0.0, 0.0), Point::mm(0.0, 5.0), LayerId::F_CU, net_keep, false);
    add_track(&mut b, "keep-2", Point::mm(0.0, 5.0), Point::mm(10.0, 5.0), LayerId::F_CU, net_keep, false);
    add_track(&mut b, "keep-3", Point::mm(10.0, 5.0), Point::mm(10.0, 0.0), LayerId::F_CU, net_keep, false);

    add_pad_fp(&mut b, "U2", vec![("1", Point::mm(0.0, 12.0), net_clean), ("2", Point::mm(10.0, 12.0), net_clean)]);
    add_track(&mut b, "clean-1", Point::mm(0.0, 12.0), Point::mm(0.0, 17.0), LayerId::F_CU, net_clean, false);
    add_track(&mut b, "clean-2", Point::mm(0.0, 17.0), Point::mm(10.0, 17.0), LayerId::F_CU, net_clean, false);
    add_track(&mut b, "clean-3", Point::mm(10.0, 17.0), Point::mm(10.0, 12.0), LayerId::F_CU, net_clean, false);

    let mut settings = settings_default();
    settings.loop_removal = true;
    settings.net_class_loop_removal.insert("KeepLoops".into(), false);

    let snap = snap_of(b);
    let mut sess = Session::from_snapshot(&snap, None);

    // Route net KEEP: net-class override keeps both paths.
    let mut r_keep = Route::begin_on(snap, Start::Pad("U1.1"), None, None, settings.clone()).unwrap();
    assert!(matches!(r_keep.step(Point::mm(10.0, 0.0)), Outcome::Accepted { .. }));
    sess.apply(r_keep.commit_ops()).unwrap();
    let keep_tracks: Vec<_> = sess.board.tracks.iter().filter(|t| t.net == net_keep).collect();
    assert_eq!(keep_tracks.len(), 4, "KeepLoops net class must retain both paths");

    // Route net CLEAN: falls back to session setting (true), removes old detour.
    let snap2 = snap_of(sess.board.clone());
    let mut r_clean = Route::begin_on(snap2, Start::Pad("U2.1"), None, None, settings).unwrap();
    assert!(matches!(r_clean.step(Point::mm(10.0, 12.0)), Outcome::Accepted { .. }));
    sess.apply(r_clean.commit_ops()).unwrap();
    let clean_tracks: Vec<_> = sess.board.tracks.iter().filter(|t| t.net == net_clean).collect();
    assert_eq!(clean_tracks.len(), 1, "Default net should remove redundant old path");
    assert_net_connected_clean(&sess.board, net_keep);
    assert_net_connected_clean(&sess.board, net_clean);
}

#[test]
fn path_through_zone_or_pad_not_treated_as_redundant() {
    let mut b = base_board();
    let net_a = b.intern_net("A");
    let net_z = b.intern_net("ZNET");

    // Part 1: Path through an intermediate pad (U1.1 -> T1 -> U2.1 -> T2 -> U1.2).
    add_pad_fp(&mut b, "U1", vec![("1", Point::mm(0.0, 0.0), net_a), ("2", Point::mm(10.0, 0.0), net_a)]);
    add_pad_fp(&mut b, "U2", vec![("1", Point::mm(5.0, 0.0), net_a)]);
    add_track(&mut b, "pad-t1", Point::mm(0.0, 0.0), Point::mm(5.0, 0.0), LayerId::F_CU, net_a, false);
    add_track(&mut b, "pad-t2", Point::mm(5.0, 0.0), Point::mm(10.0, 0.0), LayerId::F_CU, net_a, false);

    // Part 2: Path through a zone fill (U3.1 -> T3 -> Zone -> T4 -> U3.2).
    add_pad_fp(&mut b, "U3", vec![("1", Point::mm(0.0, 20.0), net_z), ("2", Point::mm(10.0, 20.0), net_z)]);
    add_track(&mut b, "zone-t1", Point::mm(0.0, 20.0), Point::mm(3.0, 20.0), LayerId::F_CU, net_z, false);
    add_track(&mut b, "zone-t2", Point::mm(7.0, 20.0), Point::mm(10.0, 20.0), LayerId::F_CU, net_z, false);
    let poly = vec![
        Point::mm(2.0, 18.0),
        Point::mm(8.0, 18.0),
        Point::mm(8.0, 22.0),
        Point::mm(2.0, 22.0),
    ];
    b.zones.push(Zone {
        net: net_z,
        layers: LayerSet::single(LayerId::F_CU),
        name: String::new(),
        priority: 0,
        outline: vec![poly.clone()],
        fills: Arc::new(vec![(LayerId::F_CU, poly)]),
        clearance: 150_000,
        min_thickness: 100_000,
        thermal_gap: 200_000,
        thermal_bridge_width: 200_000,
        keepout: None,
        pad_connection: ZoneConnection::Full,
        island_removal: 1,
        min_island_area: 0.0,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: "zone-1".into(),
    });

    let snap = snap_of(b);
    let mut sess = Session::from_snapshot(&snap, None);

    // Route around U2.1 from U1.1 to U1.2.
    let mut r_pad = Route::begin_on(snap, Start::Pad("U1.1"), None, None, settings_default()).unwrap();
    assert!(matches!(r_pad.step(Point::mm(0.0, -5.0)), Outcome::Accepted { .. }));
    assert!(matches!(r_pad.step(Point::mm(10.0, -5.0)), Outcome::Accepted { .. }));
    assert!(matches!(r_pad.step(Point::mm(10.0, 0.0)), Outcome::Accepted { .. }));
    sess.apply(r_pad.commit_ops()).unwrap();
    assert!(sess.board.tracks.iter().any(|t| t.uuid == "pad-t1"), "track through pad must be kept");
    assert!(sess.board.tracks.iter().any(|t| t.uuid == "pad-t2"), "track through pad must be kept");
    assert_net_connected_clean(&sess.board, net_a);

    // Route around Zone from U3.1 to U3.2.
    let snap2 = snap_of(sess.board.clone());
    let mut r_zone = Route::begin_on(snap2, Start::Pad("U3.1"), None, None, settings_default()).unwrap();
    assert!(matches!(r_zone.step(Point::mm(0.0, 15.0)), Outcome::Accepted { .. }));
    assert!(matches!(r_zone.step(Point::mm(10.0, 15.0)), Outcome::Accepted { .. }));
    assert!(matches!(r_zone.step(Point::mm(10.0, 20.0)), Outcome::Accepted { .. }));
    sess.apply(r_zone.commit_ops()).unwrap();
    assert!(sess.board.tracks.iter().any(|t| t.uuid == "zone-t1"), "track through zone must be kept");
    assert!(sess.board.tracks.iter().any(|t| t.uuid == "zone-t2"), "track through zone must be kept");
    assert_net_connected_clean(&sess.board, net_z);
}

// req: REQ_LIB_152
#[test]
fn req_lib_152_loop_removal_keeps_mechanically_owned_tracks() {
    let mut b = base_board();
    let net_a = b.intern_net("A");
    add_pad_fp(&mut b, "U1", vec![("1", Point::mm(0.0, 0.0), net_a), ("2", Point::mm(10.0, 0.0), net_a)]);
    add_track(&mut b, "old-1", Point::mm(0.0, 0.0), Point::mm(0.0, 5.0), LayerId::F_CU, net_a, false);
    add_track(&mut b, "old-owned", Point::mm(0.0, 5.0), Point::mm(10.0, 5.0), LayerId::F_CU, net_a, false);
    add_track(&mut b, "old-3", Point::mm(10.0, 5.0), Point::mm(10.0, 0.0), LayerId::F_CU, net_a, false);
    b.mechanical_owner.insert("old-owned".into());

    let snap = snap_of(b);
    let mut sess = Session::from_snapshot(&snap, None);
    let mut r = Route::begin_on(snap, Start::Pad("U1.1"), None, None, settings_default()).unwrap();
    r.step(Point::mm(10.0, 0.0));
    sess.apply(r.commit_ops()).expect("the route commits");

    let after = &sess.board;
    assert!(after.tracks.iter().any(|t| t.uuid == "old-owned"), "owned track must be kept");
    assert_net_connected_clean(after, net_a);
}

#[test]
fn locked_tracks_are_kept_when_loop_is_removed() {
    let mut b = base_board();
    let net_a = b.intern_net("A");
    add_pad_fp(&mut b, "U1", vec![("1", Point::mm(0.0, 0.0), net_a), ("2", Point::mm(10.0, 0.0), net_a)]);
    add_track(&mut b, "old-1", Point::mm(0.0, 0.0), Point::mm(0.0, 5.0), LayerId::F_CU, net_a, false);
    add_track(&mut b, "old-locked", Point::mm(0.0, 5.0), Point::mm(10.0, 5.0), LayerId::F_CU, net_a, true);
    add_track(&mut b, "old-3", Point::mm(10.0, 5.0), Point::mm(10.0, 0.0), LayerId::F_CU, net_a, false);

    let snap = snap_of(b);
    let mut sess = Session::from_snapshot(&snap, None);
    let mut r = Route::begin_on(snap, Start::Pad("U1.1"), None, None, settings_default()).unwrap();
    assert!(matches!(r.step(Point::mm(10.0, 0.0)), Outcome::Accepted { .. }));
    sess.apply(r.commit_ops()).unwrap();

    let after = &sess.board;
    assert!(after.tracks.iter().any(|t| t.uuid == "old-locked"), "locked track must be kept");
    assert_net_connected_clean(after, net_a);
}

#[test]
fn old_path_with_via_removes_unused_via_and_tracks() {
    let mut b = base_board();
    let net_a = b.intern_net("A");
    add_pad_fp(&mut b, "U1", vec![("1", Point::mm(0.0, 0.0), net_a), ("2", Point::mm(10.0, 0.0), net_a)]);
    add_track(&mut b, "old-1", Point::mm(0.0, 0.0), Point::mm(0.0, 5.0), LayerId::F_CU, net_a, false);
    add_via(&mut b, "old-v1", Point::mm(0.0, 5.0), net_a, false);
    add_track(&mut b, "old-2", Point::mm(0.0, 5.0), Point::mm(10.0, 5.0), LayerId::B_CU, net_a, false);
    add_via(&mut b, "old-v2", Point::mm(10.0, 5.0), net_a, false);
    add_track(&mut b, "old-3", Point::mm(10.0, 5.0), Point::mm(10.0, 0.0), LayerId::F_CU, net_a, false);

    let snap = snap_of(b);
    let mut sess = Session::from_snapshot(&snap, None);
    let mut r = Route::begin_on(snap, Start::Pad("U1.1"), None, None, settings_default()).unwrap();
    assert!(matches!(r.step(Point::mm(10.0, 0.0)), Outcome::Accepted { .. }));
    sess.apply(r.commit_ops()).unwrap();

    let after = &sess.board;
    assert_eq!(after.tracks.len(), 1);
    assert!(after.vias.is_empty(), "unused vias on old path should be removed, got {:?}", after.vias);
    assert_net_connected_clean(after, net_a);
}

#[test]
fn branch_from_old_path_keeps_needed_segment() {
    let mut b = base_board();
    let net_a = b.intern_net("A");
    add_pad_fp(&mut b, "U1", vec![("1", Point::mm(0.0, 0.0), net_a), ("2", Point::mm(10.0, 0.0), net_a)]);
    add_pad_fp(&mut b, "U2", vec![("1", Point::mm(5.0, 5.0), net_a)]);
    add_track(&mut b, "old-1", Point::mm(0.0, 0.0), Point::mm(5.0, 0.0), LayerId::F_CU, net_a, false);
    add_track(&mut b, "old-2", Point::mm(5.0, 0.0), Point::mm(10.0, 0.0), LayerId::F_CU, net_a, false);
    add_track(&mut b, "branch", Point::mm(5.0, 0.0), Point::mm(5.0, 5.0), LayerId::F_CU, net_a, false);

    let snap = snap_of(b);
    let mut sess = Session::from_snapshot(&snap, None);
    let mut r = Route::begin_on(snap, Start::Pad("U1.1"), None, None, settings_default()).unwrap();
    assert!(matches!(r.step(Point::mm(0.0, -5.0)), Outcome::Accepted { .. }));
    assert!(matches!(r.step(Point::mm(10.0, -5.0)), Outcome::Accepted { .. }));
    assert!(matches!(r.step(Point::mm(10.0, 0.0)), Outcome::Accepted { .. }));
    sess.apply(r.commit_ops()).unwrap();

    let after = &sess.board;
    let idx = CopperIndex::build(after);
    let conn = ticad_conn::compute(after, &idx);
    let c1 = pad_cluster(after, &idx, &conn, "U1", "1");
    let c2 = pad_cluster(after, &idx, &conn, "U1", "2");
    let c3 = pad_cluster(after, &idx, &conn, "U2", "1");
    assert_eq!(c1, c2);
    assert_eq!(c1, c3);
    assert_net_connected_clean(after, net_a);
    assert!(
        !(after.tracks.iter().any(|t| t.uuid == "old-1") && after.tracks.iter().any(|t| t.uuid == "old-2")),
        "at least one of old-1 / old-2 should be removed to break the loop"
    );
}

#[test]
fn two_layer_parallel_route_between_vias_leaves_no_dangling_tracks() {
    let mut b = base_board();
    let net_clk = b.intern_net("CLK");
    let p0 = Point::mm(15.0, 3.0);
    let p1 = Point::mm(15.0, 8.0);
    add_via(&mut b, "v0", p0, net_clk, false);
    add_via(&mut b, "v1", p1, net_clk, false);
    add_track(&mut b, "old-f", p0, p1, LayerId::F_CU, net_clk, false);
    add_track(&mut b, "old-b", p0, p1, LayerId::B_CU, net_clk, false);

    let snap = snap_of(b);
    let mut sess = Session::from_snapshot(&snap, None);
    let mut r = Route::begin_on(
        snap,
        Start::Point {
            at: p0,
            layer: LayerId::F_CU,
            net: Some("CLK"),
        },
        None,
        None,
        settings_default(),
    )
    .unwrap();
    assert!(matches!(r.step(Point::mm(15.5, 5.5)), Outcome::Accepted { .. }));
    assert!(matches!(r.step(p1), Outcome::Accepted { .. }));
    sess.apply(r.commit_ops()).unwrap();

    let after = &sess.board;
    let idx = CopperIndex::build(after);
    let drc = ticad_drc::run(after, &idx, &ticad_drc::DrcOptions::default());
    let dangling: Vec<_> = drc
        .iter()
        .filter(|v| v.kind == "track_dangling" || v.kind == "via_dangling")
        .map(|v| (&v.kind, &v.rule))
        .collect();
    assert!(dangling.is_empty(), "expected no dangling violations after commit, got {dangling:?}");

    let conn = ticad_conn::compute(after, &idx);
    let net_rats: Vec<_> = conn.ratsnest.iter().filter(|e| e.net == net_clk).collect();
    assert!(net_rats.is_empty(), "expected net CLK to remain fully connected, got {net_rats:?}");
    assert!(after.vias.iter().any(|v| v.uuid == "v0") && after.vias.iter().any(|v| v.uuid == "v1"), "vias must be kept");
    assert!(after.tracks.iter().any(|t| t.uuid == "old-b"), "B.Cu track must be kept");
    assert!(!after.tracks.iter().any(|t| t.uuid == "old-f"), "redundant F.Cu track should be removed");
}

/// Two old tracks that already overlap at a corner, joined again by a short new track (as when
/// a board's original routing is redrawn): the second track is entered and left at the same
/// end, so it is not part of the loop and must stay, with the rest of it leading on.
#[test]
fn track_touched_only_at_its_tip_is_kept() {
    let mut b = base_board();
    let net_a = b.intern_net("A");
    add_pad_fp(&mut b, "U1", vec![("1", Point::mm(0.0, 0.0), net_a)]);
    add_pad_fp(&mut b, "U2", vec![("1", Point::mm(0.15, 10.0), net_a)]);
    add_track(&mut b, "c", Point::mm(0.0, 0.0), Point::mm(0.0, 4.0), LayerId::F_CU, net_a, false);
    add_track(&mut b, "a", Point::mm(0.15, 4.15), Point::mm(0.15, 7.0), LayerId::F_CU, net_a, false);

    let snap = snap_of(b);
    let mut sess = Session::from_snapshot(&snap, None);
    let mut r = Route::begin_on(snap, Start::TrackEnd { index: 0, at_b: true }, None, None, settings_default()).unwrap();
    assert!(matches!(r.step(Point::mm(0.15, 4.15)), Outcome::Accepted { .. }));
    sess.apply(r.commit_ops()).unwrap();

    let after = &sess.board;
    assert!(after.tracks.iter().any(|t| t.uuid == "a"), "track a was removed: {:?}", after.tracks);
    assert!(after.tracks.iter().any(|t| t.uuid == "c"), "track c was removed: {:?}", after.tracks);
}
