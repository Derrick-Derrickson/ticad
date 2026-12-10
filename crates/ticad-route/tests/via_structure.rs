//! Tests for T2.543: reusable via structures.

use ticad_core::ops::ItemRef;
use ticad_core::{new_uuid, with_uuid_sequence, Op};
use ticad_engine::{Engine, Outline};
use ticad_geom::CopperIndex;
use ticad_model::board::{Keepout, Zone};
use ticad_model::padstack::{LayerExtra, LayerShape, Padstack};
use ticad_model::units::{mm_f64, Point};
use ticad_model::via_structure::ViaStructureKind;
use ticad_model::{LayerId, LayerSet, NetId, PadShape, Track, TrackGeom, Via};
use ticad_route::via_structure::define_from_selection;
use ticad_route::{Outcome, Route, Start};

const SEED: u64 = 0x7669_615f_7374_7275;

fn make_board() -> (Engine, std::path::PathBuf) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    with_uuid_sequence((SEED, 0), || {
        let id = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "ticad_via_structure_test_{}_{}.kicad_pcb",
            std::process::id(),
            id
        ));
        let mut engine = Engine::new();
        engine
            .new_board(
                &path,
                4,
                &[],
                Some(Outline::Rect {
                    x0: 0.0,
                    y0: 0.0,
                    x1: 60.0,
                    y1: 60.0,
                    r: 0.0,
                }),
            )
            .expect("create board");
        let _ = std::fs::remove_file(&path);

        // Intern SIG, GND, and OTHER nets via dummy tracks, then remove them or keep them.
        for (net_name, y) in [("SIG", 2.0), ("GND", 4.0), ("OTHER", 6.0)] {
            let uuid = new_uuid();
            let t = Track {
                geom: TrackGeom::Segment {
                    a: Point::mm(2.0, y),
                    b: Point::mm(4.0, y),
                },
                width: mm_f64(0.25),
                layer: LayerId::F_CU,
                net: NetId::NONE,
                locked: false,
                uuid: uuid.clone(),
            };
            engine
                .apply(vec![
                    Op::AddTrack(t),
                    Op::SetNet {
                        uuid,
                        net: net_name.into(),
                    },
                ])
                .expect("intern net");
        }
        (engine, path)
    })
}

fn add_sample_structure_items(engine: &mut Engine) -> Vec<String> {
    with_uuid_sequence((SEED, 100), || {
        let b = engine.board().expect("board");
        let sig_net = b.net("SIG").expect("SIG net");
        let gnd_net = b.net("GND").expect("GND net");

        let sig_uuid = new_uuid();
        let ret1_uuid = new_uuid();
        let ret2_uuid = new_uuid();
        let trk_uuid = new_uuid();
        let void_uuid = new_uuid();

        let in1 = LayerId::from_name("In1.Cu").expect("In1.Cu");
        let mut sig_padstack = Padstack::default();
        sig_padstack.extra.push((
            in1,
            LayerExtra {
                anti_pad: Some(LayerShape {
                    shape: PadShape::Circle,
                    size: (mm_f64(1.4), mm_f64(1.4)),
                }),
                ..Default::default()
            },
        ));

        let sig_via = Via {
            pos: Point::mm(10.0, 10.0),
            size: mm_f64(0.6),
            drill: mm_f64(0.3),
            layers: (LayerId::F_CU, LayerId::B_CU),
            net: sig_net,
            locked: false,
            unused: Default::default(),
            padstack: sig_padstack,
            uuid: sig_uuid.clone(),
            drill_info: Default::default(),
        };

        let ret1 = Via {
            pos: Point::mm(11.5, 10.0),
            size: mm_f64(0.5),
            drill: mm_f64(0.25),
            layers: (LayerId::F_CU, LayerId::B_CU),
            net: gnd_net,
            locked: false,
            unused: Default::default(),
            padstack: Default::default(),
            uuid: ret1_uuid.clone(),
            drill_info: Default::default(),
        };

        let ret2 = Via {
            pos: Point::mm(8.5, 10.0),
            size: mm_f64(0.5),
            drill: mm_f64(0.25),
            layers: (LayerId::F_CU, LayerId::B_CU),
            net: gnd_net,
            locked: false,
            unused: Default::default(),
            padstack: Default::default(),
            uuid: ret2_uuid.clone(),
            drill_info: Default::default(),
        };

        let short_track = Track {
            geom: TrackGeom::Segment {
                a: Point::mm(11.5, 10.0),
                b: Point::mm(11.5, 11.0),
            },
            width: mm_f64(0.2),
            layer: LayerId::F_CU,
            net: gnd_net,
            locked: false,
            uuid: trk_uuid.clone(),
        };

        let void_zone = Zone {
            net: NetId::NONE,
            layers: LayerSet::single(in1),
            name: String::new(),
            priority: 0,
            outline: vec![vec![
                Point::mm(9.2, 9.2),
                Point::mm(10.8, 9.2),
                Point::mm(10.8, 10.8),
                Point::mm(9.2, 10.8),
            ]],
            fills: Default::default(),
            clearance: 0,
            min_thickness: 0,
            thermal_gap: 0,
            thermal_bridge_width: 0,
            keepout: Some(Keepout {
                copperpour: true,
                ..Default::default()
            }),
            pad_connection: Default::default(),
            island_removal: 0,
            min_island_area: 0.0,
            filled: false,
            teardrop: false,
            smoothing: None,
            uuid: void_uuid.clone(),
        };

        engine
            .apply(vec![
                Op::AddVia(sig_via),
                Op::AddVia(ret1),
                Op::AddVia(ret2),
                Op::AddTrack(short_track),
                Op::Add(ticad_model::item::Item::Zone(void_zone)),
            ])
            .expect("add sample items");

        vec![sig_uuid, ret1_uuid, ret2_uuid, trk_uuid, void_uuid]
    })
}

#[test]
fn via_structure_with_return_vias_tracks_and_antipads_placed_as_one_unit_on_layer_change() {
    let (mut engine, path) = make_board();
    let sel_uuids = add_sample_structure_items(&mut engine);
    let in1 = LayerId::from_name("In1.Cu").expect("In1.Cu");

    let msg = engine
        .define_via_structure("HS_VIA", &sel_uuids)
        .expect("define via structure");
    assert!(msg.contains("HS_VIA"), "unexpected reply: {msg}");

    // Verify stored on board.
    {
        let b = engine.board().expect("board");
        let st = b.via_structures.get("HS_VIA").expect("HS_VIA stored");
        assert_eq!(st.kind(), ViaStructureKind::Single);
        assert_eq!(st.signal_vias.len(), 1);
        assert_eq!(st.return_vias.len(), 2);
        assert_eq!(st.tracks.len(), 1);
        assert_eq!(st.voids.len(), 1);
        assert!(st.signal_vias[0].padstack.anti_pad_on(in1).is_some());
    }

    // Also verify a pair structure can be defined and stored (groundwork for stage 3).
    {
        let b = engine.board().expect("board");
        let sig_net = b.net("SIG").unwrap();
        let gnd_net = b.net("GND").unwrap();
        let p1 = Via {
            pos: Point::mm(30.0, 10.0),
            size: mm_f64(0.6),
            drill: mm_f64(0.3),
            layers: (LayerId::F_CU, LayerId::B_CU),
            net: sig_net,
            locked: false,
            unused: Default::default(),
            padstack: Default::default(),
            uuid: "pair-s1".into(),
            drill_info: Default::default(),
        };
        let p2 = Via {
            pos: Point::mm(31.0, 10.0),
            size: mm_f64(0.6),
            drill: mm_f64(0.3),
            layers: (LayerId::F_CU, LayerId::B_CU),
            net: sig_net,
            locked: false,
            unused: Default::default(),
            padstack: Default::default(),
            uuid: "pair-s2".into(),
            drill_info: Default::default(),
        };
        let pr = Via {
            pos: Point::mm(30.5, 11.5),
            size: mm_f64(0.5),
            drill: mm_f64(0.25),
            layers: (LayerId::F_CU, LayerId::B_CU),
            net: gnd_net,
            locked: false,
            unused: Default::default(),
            padstack: Default::default(),
            uuid: "pair-r1".into(),
            drill_info: Default::default(),
        };
        engine
            .apply(vec![Op::AddVia(p1), Op::AddVia(p2), Op::AddVia(pr)])
            .expect("add pair vias");
        let b = engine.board().expect("board");
        let pair_st = define_from_selection(
            b,
            "PAIR_VIA",
            &["pair-s1".into(), "pair-s2".into(), "pair-r1".into()],
        )
        .expect("define pair structure");
        assert_eq!(pair_st.kind(), ViaStructureKind::Pair);
        assert_eq!(pair_st.signal_vias.len(), 2);
        assert_eq!(pair_st.return_vias.len(), 1);
    }

    // Place the single-via structure during a route layer change via `route.via structure=HS_VIA`.
    let vias_before = engine.board().unwrap().vias.len();
    let tracks_before = engine.board().unwrap().tracks.len();
    let zones_before = engine.board().unwrap().zones.len();
    let groups_before = engine.board().unwrap().groups.len();

    engine
        .route_begin("25,25", Some("F.Cu"), None, Some("SIG"))
        .expect("route.begin");
    let r = engine.route_to(30.0, 30.0).expect("route.to");
    assert!(r.text.starts_with("ACCEPT"), "route.to failed: {}", r.text);
    let r = engine
        .route_via_with_structure(Some("B.Cu"), Some("HS_VIA"))
        .expect("route.via with structure");
    assert!(r.text.starts_with("ACCEPT"), "route.via structure failed: {}", r.text);
    engine.route_commit().expect("route.commit");

    let b = engine.board().expect("board");
    assert_eq!(b.vias.len(), vias_before + 3, "1 signal via + 2 return vias placed");
    assert_eq!(b.tracks.len(), tracks_before + 2, "1 routed track + 1 structure short track placed");
    assert_eq!(b.zones.len(), zones_before + 1, "1 anti-pad void zone placed");
    assert_eq!(b.groups.len(), groups_before + 1, "placed as one group");

    let group = b.groups.iter().last().expect("placed group").clone();
    assert_eq!(group.members.len(), 5, "group holds 3 vias + 1 track + 1 void zone");

    // Verify placed signal via at (30, 30) carries the anti-pad override.
    let placed_sig_via = b
        .vias
        .iter()
        .find(|v| v.pos == Point::mm(30.0, 30.0))
        .expect("signal via at route head");
    assert!(placed_sig_via.padstack.anti_pad_on(in1).is_some());
    assert!(group.members.contains(&placed_sig_via.uuid));

    // Save and reload to verify board persistence of via_structures.
    engine.save(Some(&path)).expect("save board");
    let mut reloaded = Engine::new();
    reloaded.open(&path).expect("reopen board");
    let rb = reloaded.board().expect("reloaded board");
    assert!(rb.via_structures.get("HS_VIA").is_some(), "via_structures persisted");
    let _ = std::fs::remove_file(&path);

    // Removing the group and its members removes the whole structure together.
    let b = engine.board().expect("board");
    let mut remove_ops = Vec::new();
    for m in &group.members {
        if b.vias.by_uuid(m).is_some() {
            remove_ops.push(Op::RemoveVia { uuid: m.clone() });
        } else if b.tracks.by_uuid(m).is_some() {
            remove_ops.push(Op::RemoveTrack { uuid: m.clone() });
        } else if b.zones.by_uuid(m).is_some() {
            remove_ops.push(Op::Remove(ItemRef::new(
                ticad_model::ItemKind::Zone,
                m.clone(),
            )));
        }
    }
    remove_ops.push(Op::Remove(ItemRef::new(
        ticad_model::ItemKind::Group,
        group.uuid.clone(),
    )));
    engine.apply(remove_ops).expect("remove group and all members");
    let b_after = engine.board().expect("board after group delete");
    assert_eq!(b_after.vias.len(), vias_before);
    assert_eq!(b_after.tracks.len(), tracks_before + 1, "only routed track remains");
    assert_eq!(b_after.zones.len(), zones_before);
    assert_eq!(b_after.groups.len(), groups_before);
}

#[test]
fn structure_refused_whole_when_one_part_violates() {
    let (mut engine, _path) = make_board();
    let sel_uuids = add_sample_structure_items(&mut engine);

    engine
        .define_via_structure("HS_VIA", &sel_uuids)
        .expect("define via structure");

    // Place an obstacle on net OTHER right where return via ret1 (offset +1.5, 0) will land
    // when placing the structure at (30.0, 30.0): (31.5, 30.0).
    let other_net = engine.board().unwrap().net("OTHER").unwrap();
    let obstacle = Track {
        geom: TrackGeom::Segment {
            a: Point::mm(31.5, 28.0),
            b: Point::mm(31.5, 32.0),
        },
        width: mm_f64(0.3),
        layer: LayerId::F_CU,
        net: other_net,
        locked: false,
        uuid: "obstacle-track".into(),
    };
    engine.apply(vec![Op::AddTrack(obstacle)]).expect("add obstacle");

    let b = engine.board().unwrap();
    let idx = CopperIndex::build(b);
    let mut route = Route::begin(
        b,
        &idx,
        Start::Point {
            at: Point::mm(30.0, 30.0),
            layer: LayerId::F_CU,
            net: Some("SIG"),
        },
        None,
        None,
    )
    .expect("begin route");

    let out = route.via_structure(b, &idx, LayerId::B_CU, "HS_VIA");
    assert!(
        matches!(out, Outcome::Rejected { .. }),
        "expected whole structure to be rejected when return via hits obstacle, got {out:?}"
    );
    assert!(route.vias.is_empty(), "no via should be placed on rejection");
    assert!(route.tracks.is_empty(), "no short track should be placed on rejection");
    assert!(route.zones.is_empty(), "no void zone should be placed on rejection");
    assert!(route.groups.is_empty(), "no group should be created on rejection");
    assert_eq!(route.layer, LayerId::F_CU, "layer should remain unchanged on rejection");
}

#[test]
fn route_continuing_into_own_return_via_is_rejected() {
    let (mut engine, _path) = make_board();
    let sel_uuids = add_sample_structure_items(&mut engine);

    engine
        .define_via_structure("HS_VIA", &sel_uuids)
        .expect("define via structure");

    let b = engine.board().unwrap();
    let idx = CopperIndex::build(b);
    let mut route = Route::begin(
        b,
        &idx,
        Start::Point {
            at: Point::mm(30.0, 30.0),
            layer: LayerId::F_CU,
            net: Some("SIG"),
        },
        None,
        None,
    )
    .expect("begin route");

    // Place HS_VIA at (30, 30): GND return via ret1 is at (31.5, 30.0).
    let out = route.via_structure(b, &idx, LayerId::B_CU, "HS_VIA");
    assert!(matches!(out, Outcome::Accepted { .. }), "expected structure placement: {out:?}");

    // Continuing straight into the pending GND return via at (31.5, 30.0) must be rejected.
    let step = route.to(b, &idx, Point::mm(35.0, 30.0));
    assert!(
        matches!(step, Outcome::Rejected { .. }),
        "route.to through pending return via must be rejected, got {step:?}"
    );

    // Walkaround mode must not produce a straight-through segment over (31.5, 30.0),
    // whether it finds a detour (`Accepted`) or stops short of the return via (`Rejected`).
    route.set_conflict_mode(ticad_route::ConflictMode::Walkaround);
    let walked = route.to(b, &idx, Point::mm(35.0, 30.0));
    let gnd = b.net("GND").unwrap();
    let ret_pos = Point::mm(31.5, 30.0);
    let b_cu_tracks: Vec<_> = route
        .tracks
        .iter()
        .filter(|t| t.net != gnd && t.layer == LayerId::B_CU)
        .collect();
    match walked {
        Outcome::Accepted { .. } => {
            assert!(
                !b_cu_tracks.is_empty(),
                "expected walkaround tracks on B.Cu"
            );
        }
        Outcome::Rejected { furthest, .. } => {
            assert!(
                furthest.x < ret_pos.x,
                "rejected walkaround must stop before return via at {ret_pos}, got furthest={furthest}"
            );
        }
    }
    for t in b_cu_tracks {
        let (a, tb) = t.endpoints();
        let g = ticad_geom::gap(
            &ticad_geom::Prim::cap(a, tb, t.width / 2),
            &ticad_geom::Prim::cap(ret_pos, ret_pos, mm_f64(0.25)),
        );
        assert!(
            g >= b.rules.clearance as f64 - 1.0,
            "walkaround track violated pending return via clearance: gap={g}"
        );
    }
}

#[test]
fn structure_refused_when_antipad_void_forbids_existing_or_own_copper() {
    let in1 = LayerId::from_name("In1.Cu").expect("In1.Cu");

    // Case 1: Void forbids tracks on In1.Cu and an existing track on OTHER net runs under it.
    {
        let (mut engine, _path) = make_board();
        let mut sel = add_sample_structure_items(&mut engine);
        let void_uuid = sel.pop().unwrap();
        let mut b_edit = engine.board().unwrap().clone();
        let z_id = b_edit.zones.by_uuid(&void_uuid).unwrap();
        b_edit.zones.get_mut(z_id).unwrap().keepout = Some(Keepout {
            tracks: true,
            copperpour: true,
            ..Default::default()
        });
        let other_net = b_edit.net("OTHER").unwrap();
        let existing_in1 = Track {
            geom: TrackGeom::Segment {
                a: Point::mm(28.0, 30.0),
                b: Point::mm(32.0, 30.0),
            },
            width: mm_f64(0.25),
            layer: in1,
            net: other_net,
            locked: false,
            uuid: "other-in1-track".into(),
        };
        let void_zone_updated = b_edit.zones.get(z_id).unwrap().clone();
        engine
            .apply(vec![
                Op::Remove(ItemRef::new(ticad_model::ItemKind::Zone, void_uuid.clone())),
                Op::Add(ticad_model::item::Item::Zone(void_zone_updated)),
                Op::AddTrack(existing_in1),
            ])
            .expect("update void and add In1.Cu track");
        sel.push(void_uuid);
        engine
            .define_via_structure("HS_VOID_TRK", &sel)
            .expect("define structure");

        let b = engine.board().unwrap();
        let idx = CopperIndex::build(b);
        let mut route = Route::begin(
            b,
            &idx,
            Start::Point {
                at: Point::mm(30.0, 30.0),
                layer: LayerId::F_CU,
                net: Some("SIG"),
            },
            None,
            None,
        )
        .unwrap();
        let out = route.via_structure(b, &idx, LayerId::B_CU, "HS_VOID_TRK");
        assert!(
            matches!(out, Outcome::Rejected { .. }),
            "expected rejection when void forbids existing track under it, got {out:?}"
        );
    }

    // Case 2: Void forbids vias on In1.Cu and covers the structure's own signal via.
    {
        let (mut engine, _path) = make_board();
        let mut sel = add_sample_structure_items(&mut engine);
        let void_uuid = sel.pop().unwrap();
        let mut void_zone = {
            let b = engine.board().unwrap();
            let z_id = b.zones.by_uuid(&void_uuid).unwrap();
            b.zones.get(z_id).unwrap().clone()
        };
        void_zone.keepout = Some(Keepout {
            vias: true,
            copperpour: true,
            ..Default::default()
        });
        engine
            .apply(vec![
                Op::Remove(ItemRef::new(ticad_model::ItemKind::Zone, void_uuid.clone())),
                Op::Add(ticad_model::item::Item::Zone(void_zone)),
            ])
            .expect("update void keepout");
        sel.push(void_uuid);
        engine
            .define_via_structure("HS_VOID_VIA", &sel)
            .expect("define structure");

        let b = engine.board().unwrap();
        let idx = CopperIndex::build(b);
        let mut route = Route::begin(
            b,
            &idx,
            Start::Point {
                at: Point::mm(30.0, 30.0),
                layer: LayerId::F_CU,
                net: Some("SIG"),
            },
            None,
            None,
        )
        .unwrap();
        let out = route.via_structure(b, &idx, LayerId::B_CU, "HS_VOID_VIA");
        assert!(
            matches!(out, Outcome::Rejected { .. }),
            "expected rejection when void forbids structure's own via, got {out:?}"
        );
    }
}

#[test]
fn structure_uses_resolver_netclass_clearance_between_signal_and_return() {
    let (mut engine, _path) = make_board();
    let sel_uuids = add_sample_structure_items(&mut engine);
    engine
        .define_via_structure("HS_VIA", &sel_uuids)
        .expect("define via structure");

    // Set a netclass requiring 2.0 mm clearance for SIG (ret1 is 1.5 mm away).
    // Global b.rules.clearance remains small (0.2 mm).
    let hs_class = ticad_model::NetClass {
        name: "HS".into(),
        clearance: Some(mm_f64(2.0)),
        track_width: None,
        via_diameter: None,
        via_drill: None,
        diff_pair_gap: None,
        microvia_diameter: None,
        microvia_drill: None,
        diff_pair_width: None,
        diff_pair_via_gap: None,
        priority: None,
        patterns: Vec::new(),
    };
    let mut net_to_class = std::collections::HashMap::new();
    net_to_class.insert("SIG".to_owned(), vec![0]);
    engine
        .apply(vec![Op::SetNetclasses {
            classes: vec![hs_class],
            net_to_class,
        }])
        .expect("set netclass");

    let b = engine.board().unwrap();
    let idx = CopperIndex::build(b);
    let mut route = Route::begin(
        b,
        &idx,
        Start::Point {
            at: Point::mm(30.0, 30.0),
            layer: LayerId::F_CU,
            net: Some("SIG"),
        },
        None,
        None,
    )
    .unwrap();

    let out = route.via_structure(b, &idx, LayerId::B_CU, "HS_VIA");
    assert!(
        matches!(out, Outcome::Rejected { .. }),
        "expected Resolver custom-rule clearance (2.0mm > 1.5mm) to reject structure, got {out:?}"
    );
}
