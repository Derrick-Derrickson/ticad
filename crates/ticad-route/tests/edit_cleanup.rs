//! Acceptance tests for T3.015: track and via cleanup with preview list (REQ_RTE_095, REQ_RTE_096).

use std::collections::HashSet;
use std::sync::Arc;

use ticad_core::{new_uuid, Op, Snapshot};
use ticad_model::board::{
    Board, Footprint, LayerDef, NetClass, Pad, PadKind, PadShape, Track, TrackGeom, Via, Zone,
    ZoneConnection,
};
use ticad_model::{LayerId, LayerSet, NetId, Nm, Point, UnusedLayers};
use ticad_route::edit::cleanup::{
    cleanup, cleanup_with_report, CleanupOptions, CleanupReason, CleanupScope,
};

const MM: Nm = 1_000_000;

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

fn seg_track(a: Point, b: Point, layer: LayerId, net: NetId, locked: bool) -> Track {
    Track {
        geom: TrackGeom::Segment { a, b },
        width: 250_000,
        layer,
        net,
        locked,
        uuid: new_uuid(),
    }
}

fn via_at(pos: Point, net: NetId, locked: bool) -> Via {
    Via {
        pos,
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net,
        locked,
        unused: UnusedLayers::default(),
        padstack: Default::default(),
        uuid: new_uuid(),
        drill_info: Default::default(),
    }
}

fn smd_footprint(reference: &str, pos: Point, pad_offsets: &[(Point, &str, NetId)]) -> Footprint {
    let pads = pad_offsets
        .iter()
        .map(|(off, num, net)| Pad {
            number: (*num).into(),
            kind: PadKind::Smd,
            shape: PadShape::Rect,
            pos: pos + *off,
            angle: 0.0,
            size: (1_000_000, 1_000_000),
            drill: None,
            layers: LayerSet::single(LayerId::F_CU),
            net: *net,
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
        })
        .collect();
    Footprint {
        lib_id: "Resistor_SMD:R_0603".into(),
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
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        embed_orientation: None,
        uuid: new_uuid(),
    }
}

fn apply_ops(board: &Board, ops: &[Op]) -> Board {
    let mut b = board.clone();
    for op in ops {
        match op {
            Op::RemoveTrack { uuid } => {
                b.tracks.retain(|t| t.uuid != *uuid);
            }
            Op::RemoveVia { uuid } => {
                b.vias.retain(|v| v.uuid != *uuid);
            }
            Op::AddTrack(t) => {
                b.tracks.push(t.clone());
            }
            _ => panic!("unexpected op in cleanup test: {op:?}"),
        }
    }
    b
}

// req: REQ_RTE_095
#[test]
fn req_rte_095_removes_single_layer_via_and_dangling_track() {
    let mut b = clean_board();
    let sig = b.net("SIG").unwrap();

    // Two pads connected by a valid route through a two-layer via.
    b.footprints.push(smd_footprint(
        "U1",
        Point::new(0, 0),
        &[(Point::new(0, 0), "1", sig)],
    ));
    b.footprints.push(smd_footprint(
        "U2",
        Point::new(20 * MM, 0),
        &[(Point::new(0, 0), "1", sig)],
    ));

    let t_keep_f = seg_track(Point::new(0, 0), Point::new(10 * MM, 0), LayerId::F_CU, sig, false);
    let v_keep = via_at(Point::new(10 * MM, 0), sig, false);
    let t_keep_b = seg_track(
        Point::new(10 * MM, 0),
        Point::new(20 * MM, 0),
        LayerId::B_CU,
        sig,
        false,
    );
    let v_back = via_at(Point::new(20 * MM, 0), sig, false);

    // Single-layer via: only touches copper on F.Cu (nothing on B.Cu).
    let v_single = via_at(Point::new(5 * MM, 0), sig, false);

    // Dangling 2-segment stub branching off (5*MM, 0) on F.Cu.
    let t_stub_1 = seg_track(
        Point::new(5 * MM, 0),
        Point::new(5 * MM, 5 * MM),
        LayerId::F_CU,
        sig,
        false,
    );
    let t_stub_2 = seg_track(
        Point::new(5 * MM, 5 * MM),
        Point::new(8 * MM, 5 * MM),
        LayerId::F_CU,
        sig,
        false,
    );

    let keep_ids = [
        t_keep_f.uuid.clone(),
        v_keep.uuid.clone(),
        t_keep_b.uuid.clone(),
        v_back.uuid.clone(),
    ];
    let remove_ids = [
        v_single.uuid.clone(),
        t_stub_1.uuid.clone(),
        t_stub_2.uuid.clone(),
    ];

    b.tracks.push(t_keep_f);
    b.tracks.push(t_keep_b);
    b.tracks.push(t_stub_1);
    b.tracks.push(t_stub_2);
    b.vias.push(v_keep);
    b.vias.push(v_back);
    b.vias.push(v_single);

    let snap = Snapshot::new(1, Arc::new(b.clone()));
    let ops = cleanup(&snap, &CleanupScope::Board, &CleanupOptions::default());
    let cleaned = apply_ops(&b, &ops);

    for id in &keep_ids {
        assert!(
            cleaned.tracks.iter().any(|t| t.uuid == *id)
                || cleaned.vias.iter().any(|v| v.uuid == *id),
            "valid copper {id} must be preserved"
        );
    }
    for id in &remove_ids {
        assert!(
            !cleaned.tracks.iter().any(|t| t.uuid == *id)
                && !cleaned.vias.iter().any(|v| v.uuid == *id),
            "redundant copper {id} must be removed"
        );
    }
}

// req: REQ_RTE_095
#[test]
fn req_rte_095_filter_by_net_class_and_layer() {
    let mut b = clean_board();
    let sig = b.net("SIG").unwrap();
    let other = b.net("OTHER").unwrap();

    // Assign SIG to net class "HS" and OTHER to default.
    {
        let nc = NetClass {
            name: "HS".into(),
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
            patterns: vec!["SIG".into()],
        };
        let rules = Arc::make_mut(&mut b.rules);
        let idx = rules.netclasses().len();
        rules.netclasses_mut().push(nc);
        rules.net_to_class_mut().insert("SIG".into(), vec![idx]);
    }

    // Dangling track on SIG / F.Cu
    let t_sig_f = seg_track(Point::new(0, 0), Point::new(5 * MM, 0), LayerId::F_CU, sig, false);
    // Dangling track on SIG / B.Cu
    let t_sig_b = seg_track(
        Point::new(0, 5 * MM),
        Point::new(5 * MM, 5 * MM),
        LayerId::B_CU,
        sig,
        false,
    );
    // Dangling track on OTHER / F.Cu
    let t_other_f = seg_track(
        Point::new(0, 10 * MM),
        Point::new(5 * MM, 10 * MM),
        LayerId::F_CU,
        other,
        false,
    );

    let id_sig_f = t_sig_f.uuid.clone();
    let id_sig_b = t_sig_b.uuid.clone();
    let id_other_f = t_other_f.uuid.clone();

    b.tracks.push(t_sig_f);
    b.tracks.push(t_sig_b);
    b.tracks.push(t_other_f);

    let snap = Snapshot::new(1, Arc::new(b));
    let opts = CleanupOptions::default();

    // Filter by NetClass("HS"): removes t_sig_f and t_sig_b, leaves t_other_f.
    let ops_nc = cleanup(&snap, &CleanupScope::NetClass("HS".into()), &opts);
    assert!(ops_nc.contains(&Op::RemoveTrack { uuid: id_sig_f.clone() }));
    assert!(ops_nc.contains(&Op::RemoveTrack { uuid: id_sig_b.clone() }));
    assert!(!ops_nc.contains(&Op::RemoveTrack { uuid: id_other_f.clone() }));

    // Filter by Layer(B.Cu): removes only t_sig_b.
    let ops_layer = cleanup(&snap, &CleanupScope::Layer(LayerId::B_CU), &opts);
    assert!(!ops_layer.contains(&Op::RemoveTrack { uuid: id_sig_f.clone() }));
    assert!(ops_layer.contains(&Op::RemoveTrack { uuid: id_sig_b.clone() }));
    assert!(!ops_layer.contains(&Op::RemoveTrack { uuid: id_other_f.clone() }));

    // Filter by Net(other): removes only t_other_f.
    let ops_net = cleanup(&snap, &CleanupScope::Net(other), &opts);
    assert!(!ops_net.contains(&Op::RemoveTrack { uuid: id_sig_f }));
    assert!(!ops_net.contains(&Op::RemoveTrack { uuid: id_sig_b }));
    assert!(ops_net.contains(&Op::RemoveTrack { uuid: id_other_f }));
}

// req: REQ_RTE_096
#[test]
fn req_rte_096_preview_lists_every_item_then_apply_matches() {
    let mut b = clean_board();
    let sig = b.net("SIG").unwrap();
    let other = b.net("OTHER").unwrap();

    b.footprints.push(smd_footprint(
        "U1",
        Point::new(0, 0),
        &[(Point::new(0, 0), "1", sig)],
    ));
    b.footprints.push(smd_footprint(
        "U2",
        Point::new(10 * MM, 0),
        &[(Point::new(0, 0), "1", other)],
    ));
    b.footprints.push(smd_footprint(
        "U3",
        Point::new(20 * MM, 10 * MM),
        &[(Point::new(0, 0), "1", sig)],
    ));
    b.footprints.push(smd_footprint(
        "U4",
        Point::new(30 * MM, 10 * MM),
        &[(Point::new(0, 0), "1", sig)],
    ));

    // 1. Dangling track
    let t_dangling = seg_track(
        Point::new(0, 0),
        Point::new(0, 4 * MM),
        LayerId::F_CU,
        sig,
        false,
    );
    // 2. Single-layer via
    let v_single = via_at(Point::new(0, 0), sig, false);
    // 3. Zero-length track
    let t_zero = seg_track(Point::new(0, 0), Point::new(0, 0), LayerId::F_CU, sig, false);
    // 4. Track wholly inside pad U1.1 (1mm x 1mm centered at (0,0), track width 0.25mm)
    let t_in_pad = seg_track(
        Point::new(-100_000, 0),
        Point::new(100_000, 0),
        LayerId::F_CU,
        sig,
        false,
    );
    // 5. Collinear pair between U3 and U4 (produces 2 RemoveTrack + 1 AddTrack)
    let t_col_1 = seg_track(
        Point::new(20 * MM, 10 * MM),
        Point::new(25 * MM, 10 * MM),
        LayerId::F_CU,
        sig,
        false,
    );
    let t_col_2 = seg_track(
        Point::new(25 * MM, 10 * MM),
        Point::new(30 * MM, 10 * MM),
        LayerId::F_CU,
        sig,
        false,
    );

    b.tracks.push(t_dangling.clone());
    b.tracks.push(t_zero.clone());
    b.tracks.push(t_in_pad.clone());
    b.tracks.push(t_col_1.clone());
    b.tracks.push(t_col_2.clone());
    b.vias.push(v_single.clone());

    let snap = Snapshot::new(1, Arc::new(b.clone()));
    let opts = CleanupOptions::default();

    let report = cleanup_with_report(&snap, &CleanupScope::Board, &opts);
    assert!(!report.items.is_empty());

    // Every preview item is unique and corresponds to a removal op.
    let mut item_uuids = HashSet::new();
    for item in &report.items {
        assert!(
            item_uuids.insert(item.uuid.clone()),
            "duplicate preview item {}",
            item.uuid
        );
        let has_op = report.ops.iter().any(|op| match op {
            Op::RemoveTrack { uuid } | Op::RemoveVia { uuid } => uuid == &item.uuid,
            _ => false,
        });
        assert!(has_op, "preview item {} must have matching op", item.uuid);
    }

    // Reverse check: every RemoveTrack/RemoveVia in ops appears in preview items.
    let mut op_rm_uuids = HashSet::new();
    let mut add_count = 0usize;
    for op in &report.ops {
        match op {
            Op::RemoveTrack { uuid } | Op::RemoveVia { uuid } => {
                assert!(op_rm_uuids.insert(uuid.clone()), "duplicate removal op {uuid}");
                assert!(
                    item_uuids.contains(uuid),
                    "removed uuid {uuid} missing from preview items"
                );
            }
            Op::AddTrack(_) => add_count += 1,
            other => panic!("unexpected op: {other:?}"),
        }
    }
    assert_eq!(item_uuids, op_rm_uuids);
    assert_eq!(add_count, 1, "collinear merge should produce 1 AddTrack");

    // Apply ops and verify removed set matches preview items.
    let cleaned = apply_ops(&b, &report.ops);
    for uuid in &item_uuids {
        assert!(
            !cleaned.tracks.iter().any(|t| t.uuid == *uuid)
                && !cleaned.vias.iter().any(|v| v.uuid == *uuid),
            "previewed item {uuid} must be absent after apply"
        );
    }

    assert!(report
        .items
        .iter()
        .any(|i| i.uuid == v_single.uuid && i.reason == CleanupReason::SingleLayerVia));
    assert!(report
        .items
        .iter()
        .any(|i| i.uuid == t_dangling.uuid && i.reason == CleanupReason::DanglingTrack));
    assert!(report
        .items
        .iter()
        .any(|i| i.uuid == t_zero.uuid && i.reason == CleanupReason::ZeroLengthSegment));
    assert!(report
        .items
        .iter()
        .any(|i| i.uuid == t_in_pad.uuid && i.reason == CleanupReason::TrackInsidePad));
    assert!(report
        .items
        .iter()
        .any(|i| i.uuid == t_col_1.uuid && i.reason == CleanupReason::CollinearMerge));
    assert!(report
        .items
        .iter()
        .any(|i| i.uuid == t_col_2.uuid && i.reason == CleanupReason::CollinearMerge));
}

#[test]
fn cleanup_is_idempotent() {
    let mut b = clean_board();
    let sig = b.net("SIG").unwrap();

    b.footprints.push(smd_footprint(
        "U1",
        Point::new(0, 0),
        &[(Point::new(0, 0), "1", sig)],
    ));
    b.footprints.push(smd_footprint(
        "U2",
        Point::new(20 * MM, 0),
        &[(Point::new(0, 0), "1", sig)],
    ));

    // Collinear chain from (0,0) -> (5,0) -> (10,0) -> (20,0)
    b.tracks.push(seg_track(
        Point::new(0, 0),
        Point::new(5 * MM, 0),
        LayerId::F_CU,
        sig,
        false,
    ));
    b.tracks.push(seg_track(
        Point::new(5 * MM, 0),
        Point::new(10 * MM, 0),
        LayerId::F_CU,
        sig,
        false,
    ));
    b.tracks.push(seg_track(
        Point::new(10 * MM, 0),
        Point::new(20 * MM, 0),
        LayerId::F_CU,
        sig,
        false,
    ));
    // Duplicate of first segment
    b.tracks.push(seg_track(
        Point::new(0, 0),
        Point::new(5 * MM, 0),
        LayerId::F_CU,
        sig,
        false,
    ));
    // Dangling stub
    b.tracks.push(seg_track(
        Point::new(5 * MM, 0),
        Point::new(5 * MM, 5 * MM),
        LayerId::F_CU,
        sig,
        false,
    ));
    // Single-layer via at end of stub
    b.vias.push(via_at(Point::new(5 * MM, 5 * MM), sig, false));

    let snap1 = Snapshot::new(1, Arc::new(b.clone()));
    let ops1 = cleanup(&snap1, &CleanupScope::Board, &CleanupOptions::default());
    assert!(!ops1.is_empty());

    let b2 = apply_ops(&b, &ops1);
    assert_eq!(b2.tracks.len(), 1, "collinear segments should merge into 1 track");
    assert_eq!(b2.vias.len(), 0);

    let snap2 = Snapshot::new(2, Arc::new(b2));
    let ops2 = cleanup(&snap2, &CleanupScope::Board, &CleanupOptions::default());
    assert!(ops2.is_empty(), "second cleanup pass must be a no-op, got: {ops2:?}");
}

#[test]
fn cleanup_removes_shorting_track_and_skips_locked() {
    let mut b = clean_board();
    let sig = b.net("SIG").unwrap();
    let other = b.net("OTHER").unwrap();

    b.footprints.push(smd_footprint(
        "U1",
        Point::new(0, 0),
        &[(Point::new(0, 0), "1", sig)],
    ));
    b.footprints.push(smd_footprint(
        "U2",
        Point::new(10 * MM, 0),
        &[(Point::new(0, 0), "1", other)],
    ));

    // Track on SIG that reaches into U2.1 (OTHER), shorting SIG and OTHER.
    let t_short = seg_track(
        Point::new(0, 0),
        Point::new(10 * MM, 0),
        LayerId::F_CU,
        sig,
        false,
    );
    // Locked dangling track must be skipped.
    let t_locked = seg_track(
        Point::new(0, 0),
        Point::new(0, 5 * MM),
        LayerId::F_CU,
        sig,
        true,
    );

    let short_id = t_short.uuid.clone();
    let locked_id = t_locked.uuid.clone();
    b.tracks.push(t_short);
    b.tracks.push(t_locked);

    let snap = Snapshot::new(1, Arc::new(b.clone()));
    let report = cleanup_with_report(&snap, &CleanupScope::Board, &CleanupOptions::default());
    assert!(report
        .items
        .iter()
        .any(|i| i.uuid == short_id && i.reason == CleanupReason::ShortingNets));
    assert!(report.skipped_locked.contains(&locked_id));

    let cleaned = apply_ops(&b, &report.ops);
    assert!(!cleaned.tracks.iter().any(|t| t.uuid == short_id));
    assert!(cleaned.tracks.iter().any(|t| t.uuid == locked_id));
}

#[test]
fn cleanup_preserves_unfilled_zone_stitching_via_and_track() {
    let mut b = clean_board();
    let sig = b.net("SIG").unwrap();

    // Unfilled SIG zones on F.Cu and B.Cu covering (0..20mm, 0..20mm).
    let rect_outline = vec![vec![
        Point::new(0, 0),
        Point::new(20 * MM, 0),
        Point::new(20 * MM, 20 * MM),
        Point::new(0, 20 * MM),
    ]];
    for layer in [LayerId::F_CU, LayerId::B_CU] {
        b.zones.push(Zone {
            net: sig,
            layers: LayerSet::single(layer),
            name: String::new(),
            priority: 0,
            outline: rect_outline.clone(),
            fills: Arc::new(Vec::new()),
            clearance: 200_000,
            min_thickness: 100_000,
            thermal_gap: 200_000,
            thermal_bridge_width: 200_000,
            keepout: None,
            pad_connection: ZoneConnection::Thermal,
            island_removal: 0,
            min_island_area: 0.0,
            filled: false,
            teardrop: false,
            smoothing: None,
            uuid: new_uuid(),
        });
    }

    // Stitching via inside both unfilled zone outlines.
    let v_stitch = via_at(Point::new(10 * MM, 10 * MM), sig, false);
    // Track starting at a pad outside the zone and ending inside the F.Cu zone outline.
    b.footprints.push(smd_footprint(
        "U1",
        Point::new(-5 * MM, 10 * MM),
        &[(Point::new(0, 0), "1", sig)],
    ));
    let t_into_zone = seg_track(
        Point::new(-5 * MM, 10 * MM),
        Point::new(5 * MM, 10 * MM),
        LayerId::F_CU,
        sig,
        false,
    );
    // Standalone via completely outside both zones must still be removed.
    let v_outside = via_at(Point::new(30 * MM, 30 * MM), sig, false);

    let stitch_id = v_stitch.uuid.clone();
    let track_id = t_into_zone.uuid.clone();
    let outside_id = v_outside.uuid.clone();
    b.vias.push(v_stitch);
    b.vias.push(v_outside);
    b.tracks.push(t_into_zone);

    let snap = Snapshot::new(1, Arc::new(b.clone()));
    let ops = cleanup(&snap, &CleanupScope::Board, &CleanupOptions::default());
    let cleaned = apply_ops(&b, &ops);

    assert!(
        cleaned.vias.iter().any(|v| v.uuid == stitch_id),
        "stitching via between unfilled same-net zones must be preserved"
    );
    assert!(
        cleaned.tracks.iter().any(|t| t.uuid == track_id),
        "track ending inside unfilled same-net zone must be preserved"
    );
    assert!(
        !cleaned.vias.iter().any(|v| v.uuid == outside_id),
        "via outside all copper must still be removed"
    );
}

#[test]
fn cleanup_preserves_overshooting_track_joining_two_pads() {
    let mut b = clean_board();
    let sig = b.net("SIG").unwrap();

    // U1.1 at (0, 0) and U2.1 at (10mm, 0), both on SIG.
    b.footprints.push(smd_footprint(
        "U1",
        Point::new(0, 0),
        &[(Point::new(0, 0), "1", sig)],
    ));
    b.footprints.push(smd_footprint(
        "U2",
        Point::new(10 * MM, 0),
        &[(Point::new(0, 0), "1", sig)],
    ));

    // Track joins U1.1 and U2.1 but overshoots U2.1 to (13mm, 0).
    let t_overshoot = seg_track(
        Point::new(0, 0),
        Point::new(13 * MM, 0),
        LayerId::F_CU,
        sig,
        false,
    );
    // Genuine dead-end stub from U1.1 to (0, 5mm) that touches nothing else.
    let t_stub = seg_track(
        Point::new(0, 0),
        Point::new(0, 5 * MM),
        LayerId::F_CU,
        sig,
        false,
    );

    let overshoot_id = t_overshoot.uuid.clone();
    let stub_id = t_stub.uuid.clone();
    b.tracks.push(t_overshoot);
    b.tracks.push(t_stub);

    let snap = Snapshot::new(1, Arc::new(b.clone()));
    let ops = cleanup(&snap, &CleanupScope::Board, &CleanupOptions::default());
    let cleaned = apply_ops(&b, &ops);

    assert!(
        cleaned.tracks.iter().any(|t| t.uuid == overshoot_id),
        "overshooting track that connects two pads must be preserved"
    );
    assert!(
        !cleaned.tracks.iter().any(|t| t.uuid == stub_id),
        "genuine dead-end stub must still be removed"
    );
}

// req: REQ_RTE_095
#[test]
fn cleanup_keeps_via_that_alone_joins_off_centre_track_ends() {
    let mut b = clean_board();
    let sig = b.net("SIG").unwrap();

    b.footprints.push(smd_footprint(
        "U1",
        Point::new(0, 0),
        &[(Point::new(0, 0), "1", sig)],
    ));
    b.footprints.push(smd_footprint(
        "U2",
        Point::new(20 * MM, 0),
        &[(Point::new(0, 0), "1", sig)],
    ));
    // Both tracks end inside the ring of the via, 0.15 mm apart edge to edge.
    b.tracks.push(seg_track(
        Point::new(0, 0),
        Point::new(10 * MM - 200_000, 0),
        LayerId::F_CU,
        sig,
        false,
    ));
    b.tracks.push(seg_track(
        Point::new(10 * MM + 200_000, 0),
        Point::new(20 * MM, 0),
        LayerId::F_CU,
        sig,
        false,
    ));
    b.vias.push(via_at(Point::new(10 * MM, 0), sig, false));

    let snap = Snapshot::new(1, Arc::new(b));
    let ops = cleanup(&snap, &CleanupScope::Board, &CleanupOptions::default());
    assert!(ops.is_empty(), "the route between the pads must be kept, got: {ops:?}");
}

// req: REQ_RTE_095
#[test]
fn cleanup_keeps_route_over_stale_other_net_fill() {
    let mut b = clean_board();
    let sig = b.net("SIG").unwrap();
    let other = b.net("OTHER").unwrap();

    b.footprints.push(smd_footprint(
        "U1",
        Point::new(0, 0),
        &[(Point::new(0, 0), "1", sig)],
    ));
    b.footprints.push(smd_footprint(
        "U2",
        Point::new(10 * MM, 5 * MM),
        &[(Point::new(0, 0), "1", sig)],
    ));
    // The route was drawn after the OTHER zone was filled, so the fill has no gap for it and
    // the bend lies inside the fill.
    let outline = vec![
        Point::new(5 * MM, -5 * MM),
        Point::new(15 * MM, -5 * MM),
        Point::new(15 * MM, 2 * MM),
        Point::new(5 * MM, 2 * MM),
    ];
    b.zones.push(Zone {
        net: other,
        layers: LayerSet::single(LayerId::F_CU),
        name: String::new(),
        priority: 0,
        outline: vec![outline.clone()],
        fills: Arc::new(vec![(LayerId::F_CU, outline)]),
        clearance: 200_000,
        min_thickness: 100_000,
        thermal_gap: 200_000,
        thermal_bridge_width: 200_000,
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 0,
        min_island_area: 0.0,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: new_uuid(),
    });
    let bend = Point::new(10 * MM, 0);
    b.tracks
        .push(seg_track(Point::new(0, 0), bend, LayerId::F_CU, sig, false));
    b.tracks.push(seg_track(
        bend,
        Point::new(10 * MM, 5 * MM),
        LayerId::F_CU,
        sig,
        false,
    ));

    let snap = Snapshot::new(1, Arc::new(b));
    for remove_dangling_tracks in [false, true] {
        let opts = CleanupOptions {
            remove_dangling_tracks,
            ..CleanupOptions::default()
        };
        let report = cleanup_with_report(&snap, &CleanupScope::Board, &opts);
        assert!(report.items.is_empty(), "got: {:?}", report.items);
        assert!(report.ops.is_empty(), "got: {:?}", report.ops);
    }
}

// req: REQ_RTE_095
#[test]
fn cleanup_removes_single_layer_via_in_filled_zone_on_a_pad() {
    let mut b = clean_board();
    let sig = b.net("SIG").unwrap();

    b.footprints.push(smd_footprint(
        "U1",
        Point::new(0, 0),
        &[(Point::new(0, 0), "1", sig)],
    ));
    // The fill and the pad overlap, so the via between them joins nothing.
    let outline = vec![
        Point::new(-5 * MM, -5 * MM),
        Point::new(5 * MM, -5 * MM),
        Point::new(5 * MM, 5 * MM),
        Point::new(-5 * MM, 5 * MM),
    ];
    b.zones.push(Zone {
        net: sig,
        layers: LayerSet::single(LayerId::F_CU),
        name: String::new(),
        priority: 0,
        outline: vec![outline.clone()],
        fills: Arc::new(vec![(LayerId::F_CU, outline)]),
        clearance: 200_000,
        min_thickness: 100_000,
        thermal_gap: 200_000,
        thermal_bridge_width: 200_000,
        keepout: None,
        pad_connection: ZoneConnection::Full,
        island_removal: 0,
        min_island_area: 0.0,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: new_uuid(),
    });
    let via = via_at(Point::new(0, 0), sig, false);
    let via_id = via.uuid.clone();
    b.vias.push(via);

    let snap = Snapshot::new(1, Arc::new(b));
    let ops = cleanup(&snap, &CleanupScope::Board, &CleanupOptions::default());
    assert_eq!(ops, vec![Op::RemoveVia { uuid: via_id }]);
}

// req: REQ_RTE_095
#[test]
fn req_rte_095_filter_by_selection() {
    let mut b = clean_board();
    let sig = b.net("SIG").unwrap();

    // Two dangling tracks and two unconnected vias, one of each selected.
    let t_selected = seg_track(Point::new(0, 0), Point::new(5 * MM, 0), LayerId::F_CU, sig, false);
    let t_other = seg_track(
        Point::new(0, 5 * MM),
        Point::new(5 * MM, 5 * MM),
        LayerId::F_CU,
        sig,
        false,
    );
    let v_selected = via_at(Point::new(10 * MM, 0), sig, false);
    let v_other = via_at(Point::new(10 * MM, 5 * MM), sig, false);

    let track_id = t_selected.uuid.clone();
    let via_id = v_selected.uuid.clone();
    b.tracks.push(t_selected);
    b.tracks.push(t_other);
    b.vias.push(v_selected);
    b.vias.push(v_other);

    let snap = Snapshot::new(1, Arc::new(b));
    let scope = CleanupScope::Selection(vec![track_id.clone(), via_id.clone()]);
    let ops = cleanup(&snap, &scope, &CleanupOptions::default());

    assert_eq!(
        ops,
        vec![
            Op::RemoveTrack { uuid: track_id },
            Op::RemoveVia { uuid: via_id },
        ]
    );
}
