//! Acceptance tests for T3.014: unroute by segment, connection, net, component, room or board (REQ_RTE_090).

use std::sync::Arc;

use ticad_core::{new_uuid, Op, Snapshot};
use ticad_model::area::RoomBinding;
use ticad_model::board::{
    Board, Footprint, Keepout, LayerDef, Pad, PadKind, PadShape, Track, TrackGeom, Via, Zone,
    ZoneConnection,
};
use ticad_model::{LayerId, LayerSet, NetId, Nm, Point, UnusedLayers};
use ticad_route::edit::unroute::{
    unroute, unroute_including_locked, unroute_with_report, UnrouteScope,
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

fn make_zone(name: &str, net: NetId, outline: Vec<Point>, keepout: Option<Keepout>) -> Zone {
    Zone {
        net,
        layers: LayerSet::single(LayerId::F_CU),
        name: name.into(),
        priority: 0,
        outline: vec![outline],
        fills: Default::default(),
        clearance: 200_000,
        min_thickness: 100_000,
        thermal_gap: 200_000,
        thermal_bridge_width: 200_000,
        keepout,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 1,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: new_uuid(),
    }
}

fn make_snapshot(b: Board) -> Arc<Snapshot> {
    Arc::new(Snapshot::new(0, Arc::new(b)))
}

fn apply_ops(b: &mut Board, ops: Vec<Op>) {
    for op in ops {
        match op {
            Op::RemoveTrack { uuid } => {
                b.tracks.retain(|t| t.uuid != uuid);
            }
            Op::RemoveVia { uuid } => {
                b.vias.retain(|v| v.uuid != uuid);
            }
            _ => panic!("unexpected op in unroute: {op:?}"),
        }
    }
}

// req: REQ_RTE_090
#[test]
fn req_rte_090_unroute_connection_stops_at_junction() {
    let mut b = clean_board();
    let net = b.net("SIG").unwrap();

    // U1 pad at (0, 0), U2 pad at (20, 0), U3 pad at (10, 10)
    b.footprints.push(smd_footprint(
        "U1",
        Point::new(0, 0),
        &[(Point::new(0, 0), "1", net)],
    ));
    b.footprints.push(smd_footprint(
        "U2",
        Point::new(20 * MM, 0),
        &[(Point::new(0, 0), "1", net)],
    ));
    b.footprints.push(smd_footprint(
        "U3",
        Point::new(10 * MM, 10 * MM),
        &[(Point::new(0, 0), "1", net)],
    ));

    // Branch 1: U1 (0,0) -> (5,0) -> junction (10,0)
    let t_u1_a = seg_track(Point::new(0, 0), Point::new(5 * MM, 0), LayerId::F_CU, net, false);
    let t_u1_b = seg_track(Point::new(5 * MM, 0), Point::new(10 * MM, 0), LayerId::F_CU, net, false);
    // Branch 2: junction (10,0) -> U2 (20,0)
    let t_u2 = seg_track(Point::new(10 * MM, 0), Point::new(20 * MM, 0), LayerId::F_CU, net, false);
    // Branch 3: junction (10,0) -> via (10,5) -> B.Cu -> U3 (10,10)
    let t_u3_a = seg_track(Point::new(10 * MM, 0), Point::new(10 * MM, 5 * MM), LayerId::F_CU, net, false);
    let v_u3 = via_at(Point::new(10 * MM, 5 * MM), net, false);
    let t_u3_b = seg_track(Point::new(10 * MM, 5 * MM), Point::new(10 * MM, 10 * MM), LayerId::B_CU, net, false);

    let id_u1_a = t_u1_a.uuid.clone();
    let id_u1_b = t_u1_b.uuid.clone();
    let id_u2 = t_u2.uuid.clone();
    let id_u3_a = t_u3_a.uuid.clone();
    let id_v_u3 = v_u3.uuid.clone();
    let id_u3_b = t_u3_b.uuid.clone();

    for t in [t_u1_a, t_u1_b, t_u2, t_u3_a, t_u3_b] {
        b.tracks.push(t);
    }
    b.vias.push(v_u3);

    // Unroute connection starting on t_u1_a: should remove t_u1_a and t_u1_b, stopping at junction (10,0).
    let snap = make_snapshot(b.clone());
    let ops = unroute(&snap, &UnrouteScope::Connection(vec![id_u1_a.clone()]));
    let mut b1 = b.clone();
    apply_ops(&mut b1, ops);

    let remaining_tracks: Vec<&str> = b1.tracks.iter().map(|t| t.uuid.as_str()).collect();
    assert!(!remaining_tracks.contains(&id_u1_a.as_str()));
    assert!(!remaining_tracks.contains(&id_u1_b.as_str()));
    assert!(remaining_tracks.contains(&id_u2.as_str()), "other branch at junction must remain");
    assert!(remaining_tracks.contains(&id_u3_a.as_str()), "third branch at junction must remain");
    assert!(remaining_tracks.contains(&id_u3_b.as_str()));
    assert_eq!(b1.vias.len(), 1);

    // Unroute connection starting on t_u3_a: should traverse through via v_u3 to t_u3_b and stop at junction (10,0).
    let ops2 = unroute(&snap, &UnrouteScope::Connection(vec![id_u3_a.clone()]));
    let mut b2 = b.clone();
    apply_ops(&mut b2, ops2);

    let remaining2: Vec<&str> = b2.tracks.iter().map(|t| t.uuid.as_str()).collect();
    assert!(!remaining2.contains(&id_u3_a.as_str()));
    assert!(!remaining2.contains(&id_u3_b.as_str()));
    assert!(b2.vias.iter().all(|v| v.uuid != id_v_u3), "pass-through via on connection must be removed");
    assert!(remaining2.contains(&id_u1_a.as_str()));
    assert!(remaining2.contains(&id_u1_b.as_str()));
    assert!(remaining2.contains(&id_u2.as_str()));
}

// req: REQ_RTE_090
#[test]
fn req_rte_090_unroute_component_and_room() {
    let mut b = clean_board();
    let net = b.net("SIG").unwrap();
    let other = b.net("OTHER").unwrap();

    // U1 at (0,0), U2 at (20,0), U3 at (10,10)
    b.footprints.push(smd_footprint(
        "U1",
        Point::new(0, 0),
        &[(Point::new(0, 0), "1", net)],
    ));
    b.footprints.push(smd_footprint(
        "U2",
        Point::new(20 * MM, 0),
        &[(Point::new(0, 0), "1", net)],
    ));
    b.footprints.push(smd_footprint(
        "U3",
        Point::new(10 * MM, 10 * MM),
        &[(Point::new(0, 0), "1", net)],
    ));

    // U1 -> (5,0) -> junction (10,0) -> U2 (20,0) and junction (10,0) -> U3 (10,10)
    let t_u1_a = seg_track(Point::new(0, 0), Point::new(5 * MM, 0), LayerId::F_CU, net, false);
    let t_u1_b = seg_track(Point::new(5 * MM, 0), Point::new(10 * MM, 0), LayerId::F_CU, net, false);
    let t_u2 = seg_track(Point::new(10 * MM, 0), Point::new(20 * MM, 0), LayerId::F_CU, net, false);
    let t_u3 = seg_track(Point::new(10 * MM, 0), Point::new(10 * MM, 10 * MM), LayerId::F_CU, net, false);

    // A track and via inside a room at (50..70, 50..70)
    let t_in_room = seg_track(
        Point::new(55 * MM, 55 * MM),
        Point::new(65 * MM, 65 * MM),
        LayerId::F_CU,
        other,
        false,
    );
    let v_in_room = via_at(Point::new(60 * MM, 60 * MM), other, false);
    // A track outside the room
    let t_out_room = seg_track(
        Point::new(80 * MM, 80 * MM),
        Point::new(90 * MM, 90 * MM),
        LayerId::F_CU,
        other,
        false,
    );

    let id_u1_a = t_u1_a.uuid.clone();
    let id_u1_b = t_u1_b.uuid.clone();
    let id_u2 = t_u2.uuid.clone();
    let id_u3 = t_u3.uuid.clone();
    let id_in_room = t_in_room.uuid.clone();
    let id_v_room = v_in_room.uuid.clone();
    let id_out_room = t_out_room.uuid.clone();

    for t in [t_u1_a, t_u1_b, t_u2, t_u3, t_in_room, t_out_room] {
        b.tracks.push(t);
    }
    b.vias.push(v_in_room);

    // Define room "RF_BLOCK"
    let room_zone = make_zone(
        "RF_BLOCK",
        NetId::NONE,
        vec![
            Point::new(50 * MM, 50 * MM),
            Point::new(70 * MM, 50 * MM),
            Point::new(70 * MM, 70 * MM),
            Point::new(50 * MM, 70 * MM),
        ],
        Some(Keepout {
            tracks: false,
            vias: false,
            pads: false,
            copperpour: false,
            footprints: false,
            keep_in: None,
            height: None,
            stencil: None,
        }),
    );
    let room_uuid = room_zone.uuid.clone();
    b.zones.push(room_zone);
    b.rooms.insert(room_uuid.clone(), RoomBinding::Class("RF".into()));

    // 1. Unroute component U1: removes t_u1_a and t_u1_b up to junction (10,0), leaves t_u2, t_u3, room tracks.
    let snap = make_snapshot(b.clone());
    let ops_comp = unroute(&snap, &UnrouteScope::Component("U1".into()));
    let mut b_comp = b.clone();
    apply_ops(&mut b_comp, ops_comp);

    let rem_comp: Vec<&str> = b_comp.tracks.iter().map(|t| t.uuid.as_str()).collect();
    assert!(!rem_comp.contains(&id_u1_a.as_str()));
    assert!(!rem_comp.contains(&id_u1_b.as_str()));
    assert!(rem_comp.contains(&id_u2.as_str()));
    assert!(rem_comp.contains(&id_u3.as_str()));
    assert!(rem_comp.contains(&id_in_room.as_str()));
    assert!(rem_comp.contains(&id_out_room.as_str()));

    // 2. Unroute room RF_BLOCK: removes t_in_room and v_in_room, leaves t_out_room and SIG tracks.
    let ops_room = unroute(&snap, &UnrouteScope::Room(room_uuid));
    let mut b_room = b.clone();
    apply_ops(&mut b_room, ops_room);

    let rem_room: Vec<&str> = b_room.tracks.iter().map(|t| t.uuid.as_str()).collect();
    assert!(!rem_room.contains(&id_in_room.as_str()));
    assert!(b_room.vias.iter().all(|v| v.uuid != id_v_room));
    assert!(rem_room.contains(&id_out_room.as_str()));
    assert!(rem_room.contains(&id_u1_a.as_str()));
}

// req: REQ_RTE_090
#[test]
fn req_rte_090_unroute_board_leaves_zones() {
    let mut b = clean_board();
    let net = b.net("SIG").unwrap();
    let other = b.net("OTHER").unwrap();

    b.tracks.push(seg_track(Point::new(0, 0), Point::new(10 * MM, 0), LayerId::F_CU, net, false));
    b.tracks.push(seg_track(Point::new(0, 5 * MM), Point::new(10 * MM, 5 * MM), LayerId::B_CU, other, false));
    b.vias.push(via_at(Point::new(10 * MM, 0), net, false));
    // Locked track must be skipped
    let locked_t = seg_track(Point::new(0, 10 * MM), Point::new(10 * MM, 10 * MM), LayerId::F_CU, net, true);
    let locked_id = locked_t.uuid.clone();
    b.tracks.push(locked_t);

    b.zones.push(make_zone(
        "GND_ZONE",
        net,
        vec![
            Point::new(0, 0),
            Point::new(20 * MM, 0),
            Point::new(20 * MM, 20 * MM),
            Point::new(0, 20 * MM),
        ],
        None,
    ));

    let snap = make_snapshot(b.clone());
    let ops = unroute(&snap, &UnrouteScope::Board);
    apply_ops(&mut b, ops);

    assert_eq!(b.tracks.len(), 1, "only the locked track should remain");
    assert_eq!(b.tracks[0].uuid, locked_id);
    assert!(b.vias.is_empty(), "all unlocked vias must be removed");
    assert_eq!(b.zones.len(), 1, "zones must be left untouched");
}

#[test]
fn unroute_with_report_and_including_locked() {
    let mut b = clean_board();
    let net = b.net("SIG").unwrap();
    let unlocked = seg_track(Point::new(0, 0), Point::new(10 * MM, 0), LayerId::F_CU, net, false);
    let locked = seg_track(
        Point::new(10 * MM, 0),
        Point::new(20 * MM, 0),
        LayerId::F_CU,
        net,
        true,
    );
    let unlocked_id = unlocked.uuid.clone();
    let locked_id = locked.uuid.clone();
    b.tracks.push(unlocked);
    b.tracks.push(locked);

    let snap = make_snapshot(b);

    let report = unroute_with_report(&snap, &UnrouteScope::Connection(vec![unlocked_id.clone()]));
    assert_eq!(report.ops.len(), 1);
    assert_eq!(report.skipped_locked, vec![locked_id.clone()]);

    let all_ops = unroute_including_locked(&snap, &UnrouteScope::Net(net));
    assert_eq!(all_ops.len(), 2);
}
