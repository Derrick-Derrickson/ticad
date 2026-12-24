//! Acceptance tests for T3.016: teardrop generation and removal (REQ_RTE_098, REQ_RTE_099).

use std::process::Command;
use std::sync::Arc;

use ticad_core::{new_uuid, Session, Snapshot};
use ticad_model::board::{
    Board, Footprint, Graphic, GraphicGeom, LayerDef, Pad, PadKind, PadShape, Shape, Track,
    TrackGeom, Via, Zone, ZoneConnection,
};
use ticad_model::geom::pad_bbox;
use ticad_model::{LayerId, LayerSet, NetId, Nm, Point, UnusedLayers};
use ticad_route::edit::teardrop::{
    teardrops_remove_with_report, teardrops_with_report, TeardropParams, TeardropScope,
};

const MM: Nm = 1_000_000;

fn snap_of(b: &Board) -> Snapshot {
    Snapshot::new(0, Arc::new(b.clone()))
}

fn clean_board() -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef {
            id,
            kind: "signal".into(),
            user_name: None,
            function: None,
        });
    }
    b.intern_net("SIG");
    b.intern_net("OTHER");
    {
        let r = Arc::make_mut(&mut b.rules);
        r.clearance = 200_000;
        r.track_width = 250_000;
        r.min_track_width = 100_000;
    }
    b
}

fn seg_track(a: Point, b: Point, width: Nm, layer: LayerId, net: NetId) -> Track {
    Track {
        geom: TrackGeom::Segment { a, b },
        width,
        layer,
        net,
        locked: false,
        uuid: new_uuid(),
    }
}

fn via_at(pos: Point, size: Nm, net: NetId) -> Via {
    Via {
        pos,
        size,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Default::default(),
        uuid: new_uuid(),
        drill_info: Default::default(),
    }
}

fn smd_footprint(
    reference: &str,
    pos: Point,
    pad_size: (Nm, Nm),
    layer: LayerId,
    net: NetId,
) -> Footprint {
    let pad = Pad {
        number: "1".into(),
        kind: PadKind::Smd,
        shape: PadShape::RoundRect { rratio: 0.25 },
        pos,
        angle: 0.0,
        size: pad_size,
        drill: None,
        layers: LayerSet::single(layer),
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
        uuid: new_uuid(),
    };
    Footprint {
        lib_id: "Resistor_SMD:R_0603".into(),
        reference: reference.into(),
        value: "R".into(),
        pos,
        angle: 0.0,
        layer,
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
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        embed_orientation: None,
        uuid: new_uuid(),
    }
}

fn apply_ops(board: Board, ops: Vec<ticad_core::Op>) -> Session {
    let mut sess = Session::from_board(board);
    if !ops.is_empty() {
        sess.apply(ops).expect("apply ops");
    }
    sess
}

// req: REQ_RTE_098
#[test]
fn req_rte_098_teardrop_at_pad_via_and_width_change() {
    let mut b = clean_board();
    let sig = b.net("SIG").unwrap();

    // Pad at (0, 0), size 1.0mm
    b.footprints.push(smd_footprint(
        "U1",
        Point::new(0, 0),
        (MM, MM),
        LayerId::F_CU,
        sig,
    ));
    // Track from pad (0, 0) to width-change junction (10mm, 0), width 0.25mm
    b.tracks.push(seg_track(
        Point::new(0, 0),
        Point::new(10 * MM, 0),
        250_000,
        LayerId::F_CU,
        sig,
    ));
    // Wider track from (10mm, 0) to via at (20mm, 0), width 0.60mm
    b.tracks.push(seg_track(
        Point::new(10 * MM, 0),
        Point::new(20 * MM, 0),
        600_000,
        LayerId::F_CU,
        sig,
    ));
    // Via at (20mm, 0), size 1.0mm
    b.vias.push(via_at(Point::new(20 * MM, 0), MM, sig));
    // Track on B.Cu from via (20mm, 0) to (30mm, 0), width 0.25mm
    b.tracks.push(seg_track(
        Point::new(20 * MM, 0),
        Point::new(30 * MM, 0),
        250_000,
        LayerId::B_CU,
        sig,
    ));

    let snap = snap_of(&b);
    let params = TeardropParams::default();
    let (ops, report) = teardrops_with_report(&snap, &TeardropScope::Board, &params);

    // Expect 4 teardrops:
    // 1. Pad (0,0) -> track 0.25mm on F.Cu
    // 2. Width-change (10mm,0) -> narrow track 0.25mm to wide track 0.60mm on F.Cu
    // 3. Via (20mm,0) -> wide track 0.60mm on F.Cu
    // 4. Via (20mm,0) -> track 0.25mm on B.Cu
    assert_eq!(report.added, 4, "expected 4 teardrops, got {report:?}");
    assert!(report.skipped.is_empty());

    // Determinism check: compare op order, polygons, params, and zone/generated linkage
    // with newly allocated UUIDs stripped.
    let (ops2, report2) = teardrops_with_report(&snap, &TeardropScope::Board, &params);
    assert_eq!(report, report2);
    assert_eq!(normalize_teardrop_ops(&ops), normalize_teardrop_ops(&ops2));

    let sess = apply_ops(b.clone(), ops);
    assert_eq!(
        sess.board
            .generated
            .iter()
            .filter(|g| g.kind == "teardrop")
            .count(),
        4
    );
    assert_eq!(sess.board.zones.iter().filter(|z| z.teardrop).count(), 4);
    for z in sess.board.zones.iter().filter(|z| z.teardrop) {
        assert!(!z.outline.is_empty());
        assert_eq!(z.outline[0].len(), 4, "straight edges should have 4 vertices");
        assert!(!z.fills.is_empty());
    }

    // Re-running on the resulting board should be idempotent (0 new teardrops).
    let snap_after = sess.snapshot();
    let (ops_again, report_again) =
        teardrops_with_report(&snap_after, &TeardropScope::Board, &params);
    assert_eq!(report_again.added, 0);
    assert!(ops_again.is_empty());

    // Curved edges produce more vertices than straight edges.
    let curved_params = TeardropParams {
        curved_edges: true,
        ..Default::default()
    };
    let (curved_ops, curved_report) =
        teardrops_with_report(&snap, &TeardropScope::Board, &curved_params);
    assert_eq!(curved_report.added, 4);
    let curved_sess = apply_ops(b, curved_ops);
    for z in curved_sess.board.zones.iter().filter(|z| z.teardrop) {
        assert!(
            z.outline[0].len() > 4,
            "curved edges should have >4 vertices, got {}",
            z.outline[0].len()
        );
    }
}

// req: REQ_RTE_098
#[test]
fn req_rte_098_ratio_threshold_suppresses() {
    let mut b = clean_board();
    let sig = b.net("SIG").unwrap();

    // Small pad: 0.30mm vs 0.25mm track -> ratio 1.2
    b.footprints.push(smd_footprint(
        "U1",
        Point::new(0, 0),
        (300_000, 300_000),
        LayerId::F_CU,
        sig,
    ));
    b.tracks.push(seg_track(
        Point::new(0, 0),
        Point::new(10 * MM, 0),
        250_000,
        LayerId::F_CU,
        sig,
    ));

    // Large pad: 1.00mm vs 0.25mm track -> ratio 4.0
    b.footprints.push(smd_footprint(
        "U2",
        Point::new(10 * MM, 0),
        (MM, MM),
        LayerId::F_CU,
        sig,
    ));

    let snap = snap_of(&b);
    let params = TeardropParams {
        size_ratio_threshold: 1.5,
        ..Default::default()
    };
    let (ops, report) = teardrops_with_report(&snap, &TeardropScope::Board, &params);
    assert_eq!(
        report.added, 1,
        "only the 1.0mm pad (ratio 4.0 >= 1.5) should get a teardrop"
    );
    let sess = apply_ops(b, ops);
    assert_eq!(sess.board.zones.iter().filter(|z| z.teardrop).count(), 1);
}

// req: REQ_RTE_099
#[test]
fn req_rte_099_remove_selected_and_all() {
    let mut b = clean_board();
    let sig = b.net("SIG").unwrap();

    b.footprints.push(smd_footprint(
        "U1",
        Point::new(0, 0),
        (MM, MM),
        LayerId::F_CU,
        sig,
    ));
    let t1 = seg_track(
        Point::new(0, 0),
        Point::new(10 * MM, 0),
        250_000,
        LayerId::F_CU,
        sig,
    );
    let t1_uuid = t1.uuid.clone();
    b.tracks.push(t1);

    b.footprints.push(smd_footprint(
        "U2",
        Point::new(20 * MM, 0),
        (MM, MM),
        LayerId::F_CU,
        sig,
    ));
    let t2 = seg_track(
        Point::new(20 * MM, 0),
        Point::new(30 * MM, 0),
        250_000,
        LayerId::F_CU,
        sig,
    );
    b.tracks.push(t2);

    let snap = snap_of(&b);
    let (add_ops, add_report) =
        teardrops_with_report(&snap, &TeardropScope::Board, &TeardropParams::default());
    assert_eq!(add_report.added, 2);

    let mut sess = apply_ops(b, add_ops);
    assert_eq!(sess.board.zones.iter().filter(|z| z.teardrop).count(), 2);

    // Remove only the teardrop attached to t1.
    let (rm_sel_ops, rm_sel_count) =
        teardrops_remove_with_report(&sess.snapshot(), &TeardropScope::Selection(vec![t1_uuid]));
    assert_eq!(rm_sel_count, 1);
    sess.apply(rm_sel_ops).expect("apply remove selection");
    assert_eq!(sess.board.zones.iter().filter(|z| z.teardrop).count(), 1);
    assert_eq!(
        sess.board
            .generated
            .iter()
            .filter(|g| g.kind == "teardrop")
            .count(),
        1
    );

    // Remove all remaining teardrops on the board.
    let (rm_all_ops, rm_all_count) =
        teardrops_remove_with_report(&sess.snapshot(), &TeardropScope::Board);
    assert_eq!(rm_all_count, 1);
    sess.apply(rm_all_ops).expect("apply remove all");
    assert_eq!(sess.board.zones.iter().filter(|z| z.teardrop).count(), 0);
    assert_eq!(
        sess.board
            .generated
            .iter()
            .filter(|g| g.kind == "teardrop")
            .count(),
        0
    );
}

#[test]
fn teardrop_blocked_by_clearance_is_skipped_and_counted() {
    let mut b = clean_board();
    let sig = b.net("SIG").unwrap();
    let other = b.net("OTHER").unwrap();

    // Pad at (0, 0), size 1.0mm, track to (10mm, 0), width 0.25mm.
    b.footprints.push(smd_footprint(
        "U1",
        Point::new(0, 0),
        (MM, MM),
        LayerId::F_CU,
        sig,
    ));
    b.tracks.push(seg_track(
        Point::new(0, 0),
        Point::new(10 * MM, 0),
        250_000,
        LayerId::F_CU,
        sig,
    ));

    // Place an OTHER-net track parallel to the pad/track right outside pad clearance,
    // blocking a 1.0mm-wide teardrop.
    b.tracks.push(seg_track(
        Point::new(850_000, 480_000),
        Point::new(5 * MM, 480_000),
        250_000,
        LayerId::F_CU,
        other,
    ));

    let snap = snap_of(&b);
    let (ops, report) =
        teardrops_with_report(&snap, &TeardropScope::Board, &TeardropParams::default());
    assert_eq!(report.added, 0);
    assert_eq!(report.skipped.len(), 1);
    assert!(ops.is_empty());
}

#[test]
fn oblong_pad_teardrop_extends_beyond_pad_outline() {
    let mut b = clean_board();
    let sig = b.net("SIG").unwrap();

    // 1.55 x 0.60 mm oblong pad at (0, 0), track leaving along its long (+X) axis.
    b.footprints.push(smd_footprint(
        "U1",
        Point::new(0, 0),
        (1_550_000, 600_000),
        LayerId::F_CU,
        sig,
    ));
    b.tracks.push(seg_track(
        Point::new(0, 0),
        Point::new(10 * MM, 0),
        250_000,
        LayerId::F_CU,
        sig,
    ));

    let pad_box = pad_bbox(&b.footprints[0].pads[0]);
    let snap = snap_of(&b);
    let (ops, report) =
        teardrops_with_report(&snap, &TeardropScope::Board, &TeardropParams::default());
    assert_eq!(report.added, 1, "expected 1 teardrop, got {report:?}");

    let sess = apply_ops(b, ops);
    let td_zone = sess
        .board
        .zones
        .iter()
        .find(|z| z.teardrop)
        .expect("teardrop zone");
    let pts = &td_zone.outline[0];
    let max_x = pts.iter().map(|p| p.x).max().unwrap();
    let min_y = pts.iter().map(|p| p.y).min().unwrap();
    let max_y = pts.iter().map(|p| p.y).max().unwrap();
    assert!(
        max_x > pad_box.max.x,
        "teardrop tip ({max_x}) must extend beyond pad outline ({})",
        pad_box.max.x
    );
    assert!(
        max_y - min_y <= 600_000,
        "teardrop width ({}) must not exceed pad extent across track (600000)",
        max_y - min_y
    );
}

#[test]
fn ownerless_kicad_teardrop_zone_is_skipped() {
    let mut b = clean_board();
    let sig = b.net("SIG").unwrap();

    b.footprints.push(smd_footprint(
        "U1",
        Point::new(0, 0),
        (MM, MM),
        LayerId::F_CU,
        sig,
    ));
    // Track going right: already has a native KiCad teardrop zone (no Generated owner).
    b.tracks.push(seg_track(
        Point::new(0, 0),
        Point::new(10 * MM, 0),
        250_000,
        LayerId::F_CU,
        sig,
    ));
    b.zones.push(Zone {
        net: sig,
        layers: LayerSet::single(LayerId::F_CU),
        name: String::new(),
        priority: 0,
        outline: vec![vec![
            Point::new(0, -500_000),
            Point::new(0, 500_000),
            Point::new(1_000_000, 125_000),
            Point::new(1_000_000, -125_000),
        ]],
        fills: Arc::new(vec![]),
        clearance: 0,
        min_thickness: 100_000,
        thermal_gap: 500_000,
        thermal_bridge_width: 500_000,
        keepout: None,
        pad_connection: ZoneConnection::Full,
        island_removal: 0,
        min_island_area: 0.0,
        filled: true,
        teardrop: true,
        smoothing: None,
        uuid: new_uuid(),
    });

    // Only the covered junction exists -> 0 added, no ops.
    let (ops_only_covered, rep_only_covered) = teardrops_with_report(
        &snap_of(&b),
        &TeardropScope::Board,
        &TeardropParams::default(),
    );
    assert_eq!(rep_only_covered.added, 0);
    assert!(ops_only_covered.is_empty());

    // Add a second track leaving the same pad to the left (uncovered) -> only that 1 gets a teardrop.
    b.tracks.push(seg_track(
        Point::new(0, 0),
        Point::new(-10 * MM, 0),
        250_000,
        LayerId::F_CU,
        sig,
    ));
    let (ops, rep) = teardrops_with_report(
        &snap_of(&b),
        &TeardropScope::Board,
        &TeardropParams::default(),
    );
    assert_eq!(rep.added, 1, "only the uncovered left track should get a teardrop");
    let sess = apply_ops(b, ops);
    assert_eq!(sess.board.zones.iter().filter(|z| z.teardrop).count(), 2);
}

#[test]
fn repeated_teardrop_runs_produce_unique_generated_names() {
    let mut b = clean_board();
    let sig = b.net("SIG").unwrap();

    b.footprints.push(smd_footprint(
        "U1",
        Point::new(0, 0),
        (MM, MM),
        LayerId::F_CU,
        sig,
    ));
    b.tracks.push(seg_track(
        Point::new(0, 0),
        Point::new(10 * MM, 0),
        250_000,
        LayerId::F_CU,
        sig,
    ));

    let (ops1, rep1) = teardrops_with_report(
        &snap_of(&b),
        &TeardropScope::Board,
        &TeardropParams::default(),
    );
    assert_eq!(rep1.added, 1);
    let mut sess = apply_ops(b, ops1);

    // Add a second pad + track and run again.
    let fp2 = smd_footprint("U2", Point::new(20 * MM, 0), (MM, MM), LayerId::F_CU, sig);
    let t2 = seg_track(
        Point::new(20 * MM, 0),
        Point::new(30 * MM, 0),
        250_000,
        LayerId::F_CU,
        sig,
    );
    sess.apply(vec![
        ticad_core::Op::Add(ticad_model::Item::Footprint(fp2)),
        ticad_core::Op::Add(ticad_model::Item::Track(t2)),
    ])
    .expect("add second pad+track");

    let (ops2, rep2) = teardrops_with_report(
        &sess.snapshot(),
        &TeardropScope::Board,
        &TeardropParams::default(),
    );
    assert_eq!(rep2.added, 1);
    sess.apply(ops2).expect("apply second teardrop");

    let mut names: Vec<&str> = sess
        .board
        .generated
        .iter()
        .filter(|g| g.kind == "teardrop")
        .map(|g| g.name.as_str())
        .collect();
    names.sort();
    assert_eq!(names, vec!["teardrop_1", "teardrop_2"]);
}

#[test]
fn teardrop_board_has_no_new_violations_in_kicad_cli() {
    let Ok(ver) = Command::new("kicad-cli").arg("--version").output() else {
        eprintln!("kicad-cli not installed; skipping teardrop_board_has_no_new_violations_in_kicad_cli");
        return;
    };
    if !ver.status.success() {
        eprintln!("kicad-cli unavailable; skipping");
        return;
    }

    let mut b = clean_board();
    let sig = b.net("SIG").unwrap();
    b.footprints.push(smd_footprint(
        "U1",
        Point::new(0, 0),
        (MM, MM),
        LayerId::F_CU,
        sig,
    ));
    b.tracks.push(seg_track(
        Point::new(0, 0),
        Point::new(10 * MM, 0),
        250_000,
        LayerId::F_CU,
        sig,
    ));
    b.tracks.push(seg_track(
        Point::new(10 * MM, 0),
        Point::new(20 * MM, 0),
        600_000,
        LayerId::F_CU,
        sig,
    ));
    b.vias.push(via_at(Point::new(20 * MM, 0), MM, sig));
    b.footprints.push(smd_footprint(
        "U2",
        Point::new(30 * MM, 0),
        (MM, MM),
        LayerId::B_CU,
        sig,
    ));
    b.tracks.push(seg_track(
        Point::new(20 * MM, 0),
        Point::new(30 * MM, 0),
        250_000,
        LayerId::B_CU,
        sig,
    ));
    // Add an Edge.Cuts outline so kicad-cli DRC doesn't complain about missing outline.
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Rect {
            a: Point::new(-5 * MM, -5 * MM),
            b: Point::new(35 * MM, 5 * MM),
        }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: new_uuid(),
    });

    let snap = snap_of(&b);
    let (ops, report) =
        teardrops_with_report(&snap, &TeardropScope::Board, &TeardropParams::default());
    assert_eq!(report.added, 5);

    let tmp_dir = std::env::temp_dir().join(format!("ticad_teardrop_parity_{}", new_uuid()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let before_pcb = tmp_dir.join("before.kicad_pcb");
    let before_json = tmp_dir.join("before.json");
    let pcb_path = tmp_dir.join("board.kicad_pcb");
    let json_path = tmp_dir.join("drc.json");

    let mut sess_before = Session::from_board(b.clone());
    sess_before
        .save(Some(&before_pcb))
        .expect("save before board");
    let out_before = Command::new("kicad-cli")
        .args(["pcb", "drc", "--format", "json", "--output"])
        .arg(&before_json)
        .arg(&before_pcb)
        .output()
        .expect("run kicad-cli before");
    assert!(
        out_before.status.success(),
        "kicad-cli before failed: {}",
        String::from_utf8_lossy(&out_before.stderr)
    );
    let before_str = std::fs::read_to_string(&before_json).expect("read before json");
    let before_viols = extract_violations_section(&before_str);

    let mut sess = apply_ops(b, ops);
    sess.save(Some(&pcb_path)).expect("save teardrop board");

    // Verify saved .kicad_pcb attr text distinguishes padvia vs track_end teardrops.
    let pcb_text = std::fs::read_to_string(&pcb_path).expect("read saved teardrop board");
    let tree = ticad_sexpr::parse(&pcb_text).expect("parse saved teardrop board");
    let mut padvia_count = 0usize;
    let mut track_end_count = 0usize;
    for node in tree.children("zone") {
        if let Some(td) = node.child("attr").and_then(|a| a.child("teardrop")) {
            match td.child("type").and_then(|t| t.arg(0)).and_then(|a| a.as_str()) {
                Some("padvia") => padvia_count += 1,
                Some("track_end") => track_end_count += 1,
                other => panic!("unexpected teardrop type in saved .kicad_pcb: {other:?}"),
            }
        }
    }
    assert_eq!(padvia_count, 4, "expected 4 padvia teardrops in saved .kicad_pcb");
    assert_eq!(track_end_count, 1, "expected 1 track_end teardrop in saved .kicad_pcb");

    // Verify round-trip reload in ticad preserves Generated + Zone(teardrop).
    let reloaded = Session::open(&pcb_path).expect("reopen teardrop board");
    assert_eq!(
        reloaded
            .board
            .generated
            .iter()
            .filter(|g| g.kind == "teardrop")
            .count(),
        5
    );
    assert_eq!(
        reloaded.board.zones.iter().filter(|z| z.teardrop).count(),
        5
    );

    let out = Command::new("kicad-cli")
        .args(["pcb", "drc", "--format", "json", "--output"])
        .arg(&json_path)
        .arg(&pcb_path)
        .output()
        .expect("run kicad-cli");
    assert!(
        out.status.success(),
        "kicad-cli failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let report_str = std::fs::read_to_string(&json_path).expect("read kicad drc json");
    let after_viols = extract_violations_section(&report_str);
    let compact: String = report_str.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(
        compact.contains("\"unconnected_items\":[]"),
        "expected 0 unconnected items, got: {report_str}"
    );
    assert_eq!(
        after_viols, before_viols,
        "teardrops introduced new kicad-cli DRC violations:\nbefore:\n{before_viols}\nafter:\n{after_viols}"
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

fn normalize_teardrop_ops(ops: &[ticad_core::Op]) -> Vec<ticad_core::Op> {
    use std::collections::HashMap;
    use ticad_core::Op;
    use ticad_model::Item;

    let mut uuid_map: HashMap<String, String> = HashMap::new();
    let mut next_id = 0usize;
    let mut map_uuid = |u: &str| -> String {
        uuid_map
            .entry(u.to_owned())
            .or_insert_with(|| {
                let id = format!("gen_{next_id}");
                next_id += 1;
                id
            })
            .clone()
    };

    ops.iter()
        .map(|op| match op {
            Op::Add(Item::Zone(z)) => {
                let mut z = z.clone();
                z.uuid = map_uuid(&z.uuid);
                Op::Add(Item::Zone(z))
            }
            Op::Add(Item::Generated(g)) => {
                let mut g = g.clone();
                g.uuid = map_uuid(&g.uuid);
                g.members = g.members.iter().map(|m| map_uuid(m)).collect();
                Op::Add(Item::Generated(g))
            }
            other => other.clone(),
        })
        .collect()
}

fn extract_violations_section(json: &str) -> String {
    let start = json.find("\"violations\":").unwrap_or(0);
    let rest = &json[start..];
    let end = rest.find("\n}").unwrap_or(rest.len());
    rest[..end].to_owned()
}
