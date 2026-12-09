//! Acceptance tests for T2.491: area via stitching and stitching groups (REQ_RTE_118, REQ_RTE_121).

use std::collections::BTreeSet;
use ticad_core::{new_uuid, with_uuid_sequence, Op};
use ticad_drc::DrcOptions;
use ticad_engine::{Engine, Outline};
use ticad_geom::CopperIndex;
use ticad_model::units::{mm_f64, Point};
use ticad_model::{LayerId, NetId, Track, TrackGeom};
use ticad_route::stitch::{
    regenerate_stitch, remove_stitch, stitch, StitchEdit, StitchOptions, StitchTarget,
    GENERATED_KIND,
};

const SEED: u64 = 0x7469_6361_645f_5354;

fn make_board_with_gnd_zones_and_obstacle() -> Engine {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    with_uuid_sequence((SEED, 0), || {
        let id = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "ticad_stitch_test_{}_{}.kicad_pcb",
            std::process::id(),
            id
        ));
        let mut engine = Engine::new();
        engine
            .new_board(
                &path,
                2,
                &[],
                Some(Outline::Rect {
                    x0: 0.0,
                    y0: 0.0,
                    x1: 50.0,
                    y1: 40.0,
                    r: 0.0,
                }),
            )
            .expect("create board");
        let _ = std::fs::remove_file(&path);

        // Ensure GND net exists and has filled zones on both F.Cu and B.Cu.
        let gnd_uuid = new_uuid();
        let gnd_t = Track {
            geom: TrackGeom::Segment {
                a: Point::mm(2.0, 2.0),
                b: Point::mm(4.0, 2.0),
            },
            width: mm_f64(0.25),
            layer: LayerId::F_CU,
            net: NetId::NONE,
            locked: false,
            uuid: gnd_uuid.clone(),
        };
        engine
            .apply(vec![
                Op::AddTrack(gnd_t),
                Op::SetNet {
                    uuid: gnd_uuid,
                    net: "GND".into(),
                },
            ])
            .expect("add gnd track");

        engine
            .add_zone(Some("GND"), &["F.Cu".to_owned()], None, &Default::default())
            .expect("add f.cu gnd zone");
        engine
            .add_zone(Some("GND"), &["B.Cu".to_owned()], None, &Default::default())
            .expect("add b.cu gnd zone");

        // Obstacle route on net "SIG" between two vias at (16, 20) and (32, 20) on F.Cu and B.Cu
        // so both vias are connected on 2 layers (0 DRC violations) and block grid points at y=20mm.
        for x in [16.0, 32.0] {
            let v_uuid = new_uuid();
            let v = ticad_model::Via {
                pos: Point::mm(x, 20.0),
                size: mm_f64(0.8),
                drill: mm_f64(0.4),
                layers: (LayerId::F_CU, LayerId::B_CU),
                net: NetId::NONE,
                locked: false,
                unused: Default::default(),
                padstack: Default::default(),
                uuid: v_uuid.clone(),
                drill_info: Default::default(),
            };
            engine
                .apply(vec![
                    Op::AddVia(v),
                    Op::SetNet {
                        uuid: v_uuid,
                        net: "SIG".into(),
                    },
                ])
                .expect("add sig via");
        }
        for layer in [LayerId::F_CU, LayerId::B_CU] {
            let t_uuid = new_uuid();
            let t = Track {
                geom: TrackGeom::Segment {
                    a: Point::mm(16.0, 20.0),
                    b: Point::mm(32.0, 20.0),
                },
                width: mm_f64(0.5),
                layer,
                net: NetId::NONE,
                locked: false,
                uuid: t_uuid.clone(),
            };
            engine
                .apply(vec![
                    Op::AddTrack(t),
                    Op::SetNet {
                        uuid: t_uuid,
                        net: "SIG".into(),
                    },
                ])
                .expect("add sig track");
        }

        engine.fill_zones().expect("fill zones");
        engine
    })
}

// req: REQ_RTE_118
#[test]
fn req_rte_118_area_filled_with_stitching_vias_at_pitch_honouring_clearances() {
    let mut engine = make_board_with_gnd_zones_and_obstacle();
    let snap = engine.snapshot().expect("snapshot");
    let pitch = mm_f64(4.0);
    let area = vec![vec![
        Point::mm(10.0, 10.0),
        Point::mm(40.0, 10.0),
        Point::mm(40.0, 30.0),
        Point::mm(10.0, 30.0),
    ]];

    let res = with_uuid_sequence((SEED, 100), || {
        stitch(
            &snap,
            &StitchTarget::Area(area.clone()),
            &StitchOptions {
                net: "GND".into(),
                pitch,
                via_size: None,
                via_drill: None,
                layers: None,
            },
        )
        .expect("stitch succeeds")
    });

    // Deterministic check: a second call with the same seed produces the exact same via positions.
    let res2 = with_uuid_sequence((SEED, 100), || {
        stitch(
            &snap,
            &StitchTarget::Area(area),
            &StitchOptions {
                net: "GND".into(),
                pitch,
                via_size: None,
                via_drill: None,
                layers: None,
            },
        )
        .expect("stitch second call succeeds")
    });
    assert_eq!(res.placed, res2.placed);
    assert_eq!(res.skipped, res2.skipped);

    assert!(res.placed >= 10, "expected grid of stitching vias, got {}", res.placed);
    assert!(
        res.skipped >= 1,
        "expected obstacle at y=20mm to skip at least one grid point"
    );
    assert_eq!(res.group.members.len(), res.placed);
    assert_eq!(res.generated.kind, GENERATED_KIND);
    assert_eq!(res.generated.members.len(), res.placed);

    engine.apply(res.ops).expect("apply stitch ops");
    engine.fill_zones().expect("refill zones around stitching vias");

    let board = engine.board().expect("board");
    let gnd_id = board.net("GND").expect("GND net");

    // Every via is on GND, inside the stitched area, and aligned to the pitch grid.
    let mut xs = BTreeSet::new();
    let mut ys = BTreeSet::new();
    for uuid in &res.group.members {
        let via = board
            .vias
            .iter()
            .find(|v| &v.uuid == uuid)
            .expect("via present on board");
        assert_eq!(via.net, gnd_id);
        assert!(
            via.pos.x >= mm_f64(10.0) && via.pos.x <= mm_f64(40.0),
            "via x={} out of area",
            via.pos.x
        );
        assert!(
            via.pos.y >= mm_f64(10.0) && via.pos.y <= mm_f64(30.0),
            "via y={} out of area",
            via.pos.y
        );
        xs.insert(via.pos.x);
        ys.insert(via.pos.y);
    }

    let xs_vec: Vec<i64> = xs.into_iter().collect();
    assert!(xs_vec.len() >= 4, "expected multiple columns, got {}", xs_vec.len());
    for w in xs_vec.windows(2) {
        let step = w[1] - w[0];
        assert_eq!(
            step % pitch,
            0,
            "column spacing {} is not a multiple of pitch {}",
            step,
            pitch
        );
    }

    // Zero DRC violations on the resulting board.
    let idx = CopperIndex::build(board);
    let viols = ticad_drc::run(board, &idx, &DrcOptions::default());
    assert!(viols.is_empty(), "expected 0 DRC violations, got: {viols:#?}");
}

// req: REQ_RTE_121
#[test]
fn req_rte_121_stitching_vias_selected_edited_and_removed_together() {
    let mut engine = make_board_with_gnd_zones_and_obstacle();
    let initial_board_vias = engine.board().expect("board").vias.len();
    let snap = engine.snapshot().expect("snapshot");
    let area = vec![vec![
        Point::mm(10.0, 10.0),
        Point::mm(40.0, 10.0),
        Point::mm(40.0, 30.0),
        Point::mm(10.0, 30.0),
    ]];

    let res = with_uuid_sequence((SEED, 200), || {
        stitch(
            &snap,
            &StitchTarget::Area(area),
            &StitchOptions {
                net: "GND".into(),
                pitch: mm_f64(5.0),
                via_size: Some(mm_f64(0.6)),
                via_drill: Some(mm_f64(0.3)),
                layers: None,
            },
        )
        .expect("stitch succeeds")
    });
    let initial_placed = res.placed;
    let group_name = res.group.name.clone();
    let group_uuid = res.group.uuid.clone();
    engine.apply(res.ops).expect("apply stitch");

    // 1. Group exists and owns all placed vias.
    {
        let b = engine.board().expect("board");
        let g = b
            .groups
            .iter()
            .find(|g| g.uuid == group_uuid)
            .expect("group exists");
        assert_eq!(g.members.len(), initial_placed);
        let gen_obj = b
            .generated
            .iter()
            .find(|g| g.name == group_name && g.kind == GENERATED_KIND)
            .expect("generated object exists");
        assert_eq!(gen_obj.members.len(), initial_placed);
    }

    // 2. Edit (change pitch and via size, regenerate) in one commit.
    let snap2 = engine.snapshot().expect("snapshot after stitch");
    let edited = with_uuid_sequence((SEED, 300), || {
        regenerate_stitch(
            &snap2,
            &group_name,
            &StitchEdit {
                pitch: Some(mm_f64(3.0)),
                via_size: Some(mm_f64(0.8)),
                via_drill: Some(mm_f64(0.4)),
                net: None,
            },
        )
        .expect("regenerate stitch succeeds")
    });
    assert!(
        edited.placed > initial_placed,
        "finer pitch 3mm should place more vias than 5mm ({} vs {})",
        edited.placed,
        initial_placed
    );
    engine.apply(edited.ops).expect("apply regenerate");

    {
        let b = engine.board().expect("board after edit");
        assert_eq!(b.vias.len(), initial_board_vias + edited.placed);
        let g = b
            .groups
            .iter()
            .find(|g| g.uuid == group_uuid)
            .expect("group still exists after regenerate");
        assert_eq!(g.members.len(), edited.placed);
        for uuid in &g.members {
            let v = b.vias.iter().find(|v| &v.uuid == uuid).expect("via present");
            assert_eq!(v.size, mm_f64(0.8));
            assert_eq!(v.drill, mm_f64(0.4));
        }
    }

    // 3. Remove as a whole in one commit, and verify undo restores all vias + group + generated.
    let remove_ops = remove_stitch(engine.board().expect("board"), &group_name)
        .expect("remove stitch ops");
    engine.apply(remove_ops).expect("apply remove");
    {
        let b = engine.board().expect("board after remove");
        assert_eq!(b.vias.len(), initial_board_vias, "all stitching vias should be removed");
        assert!(
            b.groups.iter().all(|g| g.uuid != group_uuid),
            "stitching group should be removed"
        );
        assert!(
            b.generated.iter().all(|g| g.name != group_name),
            "generated record should be removed"
        );
    }

    engine.undo().expect("undo remove");
    {
        let b = engine.board().expect("board after undo remove");
        assert_eq!(b.vias.len(), initial_board_vias + edited.placed);
        assert!(b.groups.iter().any(|g| g.uuid == group_uuid));
        assert!(b.generated.iter().any(|g| g.name == group_name));
    }
}

#[test]
fn stitching_vias_exempted_from_dangling_via_rule() {
    let mut engine = Engine::new();
    let path = std::env::temp_dir().join(format!(
        "ticad_stitch_rule_test_{}.kicad_pcb",
        std::process::id()
    ));
    engine
        .new_board(
            &path,
            2,
            &[],
            Some(Outline::Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 30.0,
                y1: 30.0,
                r: 0.0,
            }),
        )
        .expect("create board");
    let _ = std::fs::remove_file(&path);

    // Add GND net without 2-layer zones so stitching vias would otherwise be dangling.
    let gnd_uuid = with_uuid_sequence((SEED, 400), new_uuid);
    let gnd_t = Track {
        geom: TrackGeom::Segment {
            a: Point::mm(2.0, 2.0),
            b: Point::mm(4.0, 2.0),
        },
        width: mm_f64(0.25),
        layer: LayerId::F_CU,
        net: NetId::NONE,
        locked: false,
        uuid: gnd_uuid.clone(),
    };
    engine
        .apply(vec![
            Op::AddTrack(gnd_t),
            Op::SetNet {
                uuid: gnd_uuid,
                net: "GND".into(),
            },
        ])
        .expect("add gnd track");

    let snap = engine.snapshot().expect("snapshot");
    let area = vec![vec![
        Point::mm(8.0, 8.0),
        Point::mm(22.0, 8.0),
        Point::mm(22.0, 22.0),
        Point::mm(8.0, 22.0),
    ]];
    let res = with_uuid_sequence((SEED, 401), || {
        stitch(
            &snap,
            &StitchTarget::Area(area),
            &StitchOptions {
                net: "GND".into(),
                pitch: mm_f64(5.0),
                via_size: None,
                via_drill: None,
                layers: None,
            },
        )
        .expect("stitch succeeds")
    });
    engine.apply(res.ops).expect("apply stitch");

    // Without the exemption rule, via_dangling flags the stitching vias.
    {
        let b = engine.board().expect("board");
        let idx = CopperIndex::build(b);
        let viols = ticad_drc::run(b, &idx, &DrcOptions::default());
        assert!(
            viols.iter().any(|v| v.kind == "via_dangling"),
            "expected via_dangling without exemption rule"
        );
    }

    // With a rule matching the stitching group, via_dangling is exempted.
    engine
        .apply(vec![Op::SetSetting {
            path: "rules.custom_text".into(),
            value: ticad_model::reflect::Value::Str(
                r#"(rule "stitching_vias" (condition "A.memberOfGroup('stitch_*')") (constraint via_dangling) (severity ignore))"#
                    .to_owned(),
            ),
        }])
        .expect("set custom rules");
    {
        let b = engine.board().expect("board");
        let idx = CopperIndex::build(b);
        let viols = ticad_drc::run(b, &idx, &DrcOptions::default());
        assert!(
            viols.iter().all(|v| v.kind != "via_dangling"),
            "expected stitching vias to be exempted from via_dangling, got: {viols:#?}"
        );
    }
}

#[test]
fn stitch_zone_excludes_cutout() {
    let mut engine = make_board_with_gnd_zones_and_obstacle();
    let gnd_net = engine.board().expect("board").net("GND").expect("GND net");
    let zone_uuid = new_uuid();
    let zone = ticad_model::Zone {
        net: gnd_net,
        layers: ticad_model::LayerSet::single(LayerId::F_CU),
        name: "GND_CUTOUT_ZONE".into(),
        priority: 0,
        outline: vec![
            // Outer boundary: (4, 4) to (46, 36)
            vec![
                Point::mm(4.0, 4.0),
                Point::mm(46.0, 4.0),
                Point::mm(46.0, 36.0),
                Point::mm(4.0, 36.0),
            ],
            // Cutout hole: (14, 8) to (36, 32)
            vec![
                Point::mm(14.0, 8.0),
                Point::mm(36.0, 8.0),
                Point::mm(36.0, 32.0),
                Point::mm(14.0, 32.0),
            ],
        ],
        fills: Default::default(),
        clearance: mm_f64(0.25),
        min_thickness: mm_f64(0.2),
        thermal_gap: mm_f64(0.3),
        thermal_bridge_width: mm_f64(0.4),
        keepout: None,
        pad_connection: ticad_model::ZoneConnection::Full,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: zone_uuid.clone(),
    };
    engine
        .apply(vec![Op::Add(ticad_model::Item::Zone(zone))])
        .expect("add zone with cutout");

    let snap = engine.snapshot().expect("snapshot");
    let res = stitch(
        &snap,
        &StitchTarget::Zone(zone_uuid),
        &StitchOptions {
            net: "GND".into(),
            pitch: mm_f64(3.0),
            via_size: None,
            via_drill: None,
            layers: None,
        },
    )
    .expect("stitch zone with cutout");

    assert!(res.placed > 0, "expected vias placed in outer ring");
    let added_vias: Vec<&ticad_model::Via> = res
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::AddVia(v) => Some(v),
            _ => None,
        })
        .collect();
    assert_eq!(added_vias.len(), res.placed);

    for v in added_vias {
        let in_cutout = v.pos.x >= mm_f64(14.0)
            && v.pos.x <= mm_f64(36.0)
            && v.pos.y >= mm_f64(8.0)
            && v.pos.y <= mm_f64(32.0);
        assert!(
            !in_cutout,
            "via placed inside zone cutout at ({:.2}mm, {:.2}mm)",
            v.pos.x as f64 / 1_000_000.0,
            v.pos.y as f64 / 1_000_000.0
        );
    }
}

#[test]
fn regenerate_stitch_net_change_respects_nearby_obstacles() {
    let mut engine = make_board_with_gnd_zones_and_obstacle();

    // Ensure net "OTHER" exists on the board.
    let other_uuid = new_uuid();
    let other_t = Track {
        geom: TrackGeom::Segment {
            a: Point::mm(2.0, 4.0),
            b: Point::mm(4.0, 4.0),
        },
        width: mm_f64(0.25),
        layer: LayerId::F_CU,
        net: NetId::NONE,
        locked: false,
        uuid: other_uuid.clone(),
    };
    engine
        .apply(vec![
            Op::AddTrack(other_t),
            Op::SetNet {
                uuid: other_uuid,
                net: "OTHER".into(),
            },
        ])
        .expect("add OTHER track");

    // Stitch an area on GND with pitch 10mm: candidates land at (25, 15) and (35, 15).
    let area = StitchTarget::Area(vec![vec![
        Point::mm(20.0, 10.0),
        Point::mm(40.0, 10.0),
        Point::mm(40.0, 20.0),
        Point::mm(20.0, 20.0),
    ]]);
    let snap = engine.snapshot().expect("snapshot");
    let res = stitch(
        &snap,
        &area,
        &StitchOptions {
            net: "GND".into(),
            pitch: mm_f64(10.0),
            via_size: None,
            via_drill: None,
            layers: None,
        },
    )
    .expect("initial stitch");
    assert_eq!(res.placed, 2);
    let group_name = res.group.name.clone();
    engine.apply(res.ops).expect("apply initial stitch");

    // Add a SIG track 0.6mm from the placed via at (25, 15) — closer than clearance,
    // so changing the stitching net to OTHER must reject (25, 15) instead of letting
    // the old GND via hide the SIG track, while still placing (35, 15).
    let sig_t_uuid = new_uuid();
    let sig_t = Track {
        geom: TrackGeom::Segment {
            a: Point::mm(22.0, 15.6),
            b: Point::mm(28.0, 15.6),
        },
        width: mm_f64(0.3),
        layer: LayerId::F_CU,
        net: NetId::NONE,
        locked: false,
        uuid: sig_t_uuid.clone(),
    };
    engine
        .apply(vec![
            Op::AddTrack(sig_t),
            Op::SetNet {
                uuid: sig_t_uuid,
                net: "SIG".into(),
            },
        ])
        .expect("add nearby SIG track");
    engine.fill_zones().expect("refill zones before edit");

    // Edit net to OTHER at the same 10mm pitch: (25, 15) must be rejected, (35, 15) placed.
    let snap2 = engine.snapshot().expect("snapshot 2");
    let edit_res = regenerate_stitch(
        &snap2,
        &group_name,
        &StitchEdit {
            pitch: None,
            via_size: None,
            via_drill: None,
            net: Some("OTHER".into()),
        },
    )
    .expect("regenerate stitch with net change");
    assert_eq!(edit_res.placed, 1, "only (35, 15) should be placed");
    engine.apply(edit_res.ops).expect("apply edit");
    engine.fill_zones().expect("refill zones after edit");

    let b = engine.board().expect("board");
    let idx = CopperIndex::build(b);
    let viols = ticad_drc::run(b, &idx, &DrcOptions::default());
    let clearance_viols: Vec<_> = viols.iter().filter(|v| v.kind == "clearance").collect();
    assert!(
        clearance_viols.is_empty(),
        "expected 0 clearance violations after net change, got: {clearance_viols:#?}"
    );
}

#[test]
fn regenerate_stitch_refuses_when_zero_vias_placed() {
    let mut engine = make_board_with_gnd_zones_and_obstacle();
    let area = StitchTarget::Area(vec![vec![
        Point::mm(5.0, 5.0),
        Point::mm(12.0, 5.0),
        Point::mm(12.0, 12.0),
        Point::mm(5.0, 12.0),
    ]]);
    let snap = engine.snapshot().expect("snapshot");
    let res = stitch(
        &snap,
        &area,
        &StitchOptions {
            net: "GND".into(),
            pitch: mm_f64(4.0),
            via_size: None,
            via_drill: None,
            layers: None,
        },
    )
    .expect("initial stitch");
    assert!(res.placed > 0);
    let group_name = res.group.name.clone();
    let initial_members = res.generated.members.clone();
    engine.apply(res.ops).expect("apply initial stitch");

    // Editing with an oversized via (100mm) places 0 vias and must be refused,
    // leaving the existing group, generated record, and vias intact.
    let snap2 = engine.snapshot().expect("snapshot 2");
    let err = regenerate_stitch(
        &snap2,
        &group_name,
        &StitchEdit {
            pitch: None,
            via_size: Some(mm_f64(100.0)),
            via_drill: None,
            net: None,
        },
    )
    .expect_err("expected edit placing 0 vias to be refused");
    assert!(
        err.0.contains("0 vias"),
        "unexpected error message: {}",
        err.0
    );

    let b = engine.board().expect("board");
    let gen_obj = b
        .generated
        .iter()
        .find(|g| g.kind == GENERATED_KIND && g.name == group_name)
        .expect("generated record still present");
    assert_eq!(gen_obj.members, initial_members);
    let grp = b
        .groups
        .iter()
        .find(|g| g.name == group_name)
        .expect("group still present");
    assert_eq!(grp.members, initial_members);
}
