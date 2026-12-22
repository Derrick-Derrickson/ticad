//! Acceptance tests for T3.015: track and via cleanup with preview list (REQ_RTE_095, REQ_RTE_096).

use std::sync::Arc;

use ticad_core::{new_uuid, Op, Snapshot};
use ticad_model::board::{
    Board, Footprint, LayerDef, NetClass, Pad, PadKind, PadShape, Track, TrackGeom, Via,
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
    let t_keep_end = seg_track(
        Point::new(20 * MM, 0),
        Point::new(20 * MM, 0), // dummy? no, pad is at (20*MM, 0) on F.Cu, so v_back connects B.Cu to F.Cu pad!
        LayerId::F_CU,
        sig,
        false,
    );
    // Use a real short segment on F.Cu? Wait: v_back is at (20*MM, 0) touching the pad on F.Cu and t_keep_b on B.Cu!
    // So we don't need t_keep_end (which would be zero-length).
    drop(t_keep_end);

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

    b.tracks.push(t_dangling.clone());
    b.tracks.push(t_zero.clone());
    b.tracks.push(t_in_pad.clone());
    b.vias.push(v_single.clone());

    let snap = Snapshot::new(1, Arc::new(b));
    let opts = CleanupOptions::default();

    let report = cleanup_with_report(&snap, &CleanupScope::Board, &opts);
    let direct_ops = cleanup(&snap, &CleanupScope::Board, &opts);

    // Preview ops and apply ops are identical.
    assert_eq!(report.ops, direct_ops);
    // Every preview item corresponds to an operation in ops.
    assert!(!report.items.is_empty());
    for item in &report.items {
        let has_op = report.ops.iter().any(|op| match op {
            Op::RemoveTrack { uuid } | Op::RemoveVia { uuid } => uuid == &item.uuid,
            _ => false,
        });
        assert!(has_op, "preview item {} must have matching op", item.uuid);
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
