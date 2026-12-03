//! Acceptance tests for T2.492: via fencing along routes (REQ_RTE_119).

use ticad_core::{new_uuid, with_uuid_sequence, Op};
use ticad_drc::DrcOptions;
use ticad_engine::{Engine, Outline};
use ticad_geom::prim::{pt_arc, pt_seg, ArcC, P};
use ticad_geom::CopperIndex;
use ticad_model::units::{mm_f64, Point};
use ticad_model::{LayerId, NetId, Track, TrackGeom};
use ticad_route::fence::{fence, FenceOptions, FenceTarget};

const SEED: u64 = 0x7469_6361_645f_4645;

fn make_board_with_route_and_obstacle() -> (Engine, Vec<String>) {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    with_uuid_sequence((SEED, 0), || {
        let id = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("ticad_fence_test_{}_{}.kicad_pcb", std::process::id(), id));
        let mut engine = Engine::new();
        engine
            .new_board(
                &path,
                2,
                &[],
                Some(Outline::Rect { x0: 0.0, y0: 0.0, x1: 60.0, y1: 50.0, r: 0.0 }),
            )
            .expect("create board");
        let _ = std::fs::remove_file(&path);

        // Route on net "SIG" with:
        // 1) Horizontal segment: (10, 20) -> (25, 20)
        // 2) 90-degree corner to vertical segment: (25, 20) -> (25, 30)
        // 3) Arc turning right: (25, 30) -> mid (27.9289, 37.0711) -> (35, 40) (R = 10mm, center (35, 30))
        // 4) Horizontal segment: (35, 40) -> (50, 40)
        let segs = [
            TrackGeom::Segment { a: Point::mm(10.0, 20.0), b: Point::mm(25.0, 20.0) },
            TrackGeom::Segment { a: Point::mm(25.0, 20.0), b: Point::mm(25.0, 30.0) },
            TrackGeom::Arc {
                start: Point::mm(25.0, 30.0),
                mid: Point::mm(27.928932, 37.071068),
                end: Point::mm(35.0, 40.0),
            },
            TrackGeom::Segment { a: Point::mm(35.0, 40.0), b: Point::mm(50.0, 40.0) },
        ];

        let mut track_uuids = Vec::new();
        for geom in segs {
            let uuid = new_uuid();
            track_uuids.push(uuid.clone());
            let t = Track {
                geom,
                width: mm_f64(0.25),
                layer: LayerId::F_CU,
                net: NetId::NONE,
                locked: false,
                uuid: uuid.clone(),
            };
            engine
                .apply(vec![Op::AddTrack(t), Op::SetNet { uuid, net: "SIG".into() }])
                .expect("add route track");
        }

        // Obstacle on net "CLK" along the bottom side of the first segment around (17.5, 18.0)
        // so the step check must skip fence vias near that obstacle.
        let obs_uuid = new_uuid();
        let obs = Track {
            geom: TrackGeom::Segment { a: Point::mm(15.0, 18.0), b: Point::mm(20.0, 18.0) },
            width: mm_f64(0.5),
            layer: LayerId::F_CU,
            net: NetId::NONE,
            locked: false,
            uuid: obs_uuid.clone(),
        };
        engine
            .apply(vec![Op::AddTrack(obs), Op::SetNet { uuid: obs_uuid, net: "CLK".into() }])
            .expect("add obstacle track");

        // Ensure ground net "GND" exists on the board via a track and a B.Cu ground zone.
        let gnd_uuid = new_uuid();
        let gnd_t = Track {
            geom: TrackGeom::Segment { a: Point::mm(5.0, 5.0), b: Point::mm(7.0, 5.0) },
            width: mm_f64(0.25),
            layer: LayerId::B_CU,
            net: NetId::NONE,
            locked: false,
            uuid: gnd_uuid.clone(),
        };
        engine
            .apply(vec![Op::AddTrack(gnd_t), Op::SetNet { uuid: gnd_uuid, net: "GND".into() }])
            .expect("add gnd track");
        engine
            .add_zone(Some("GND"), &["B.Cu".to_owned()], None, &Default::default())
            .expect("add gnd zone");
        engine.fill_zones().expect("fill gnd zone");

        (engine, track_uuids)
    })
}

fn dist_to_sig_route(p: P) -> f64 {
    let d1 = pt_seg(p, P::from(Point::mm(10.0, 20.0)), P::from(Point::mm(25.0, 20.0)));
    let d2 = pt_seg(p, P::from(Point::mm(25.0, 20.0)), P::from(Point::mm(25.0, 30.0)));
    let arc = ArcC::from_3pts(
        P::from(Point::mm(25.0, 30.0)),
        P::from(Point::mm(27.928932, 37.071068)),
        P::from(Point::mm(35.0, 40.0)),
    )
    .unwrap();
    let d3 = pt_arc(p, &arc);
    let d4 = pt_seg(p, P::from(Point::mm(35.0, 40.0)), P::from(Point::mm(50.0, 40.0)));
    d1.min(d2).min(d3).min(d4)
}

// req: REQ_RTE_119
#[test]
fn req_rte_119_rows_of_ground_vias_placed_alongside_route_at_offset_and_pitch() {
    let (mut engine, _track_uuids) = make_board_with_route_and_obstacle();
    let snap = engine.snapshot().expect("snapshot");
    let offset = mm_f64(1.5);
    let pitch = mm_f64(2.5);

    let res = with_uuid_sequence((SEED, 100), || {
        fence(
            &snap,
            FenceTarget::Net("SIG"),
            &FenceOptions {
                ground_net: "GND".into(),
                offset,
                pitch,
                via_size: None,
                via_drill: None,
                layers: None,
            },
        )
        .expect("fence succeeds")
    });

    assert!(res.placed >= 10, "expected rows of vias on both sides, got {}", res.placed);
    assert!(res.skipped >= 1, "expected obstacle to cause at least one skipped position");
    assert_eq!(res.group.members.len(), res.placed);

    engine.apply(res.ops).expect("apply fence ops");
    engine.fill_zones().expect("refill gnd zone");

    let board = engine.board().expect("board");
    let gnd_id = board.net("GND").expect("GND net");
    let group = board
        .groups
        .iter()
        .find(|g| g.uuid == res.group.uuid)
        .expect("fence group exists on board");
    assert_eq!(group.members.len(), res.placed);

    // Every fence via is on GND, belongs to the group, and sits at ~offset from the route.
    let mut upper_first_seg_xs = Vec::new();
    let mut below_first_seg = 0usize;
    let mut along_arc = 0usize;
    let mut outer_arc_angles = Vec::new();
    let mut near_corner = 0usize;

    for uuid in &group.members {
        let via = board.vias.iter().find(|v| &v.uuid == uuid).expect("via in board");
        assert_eq!(via.net, gnd_id);
        let p = P::from(via.pos);
        let d = dist_to_sig_route(p);
        assert!(
            (d - offset as f64).abs() <= 0.15 * 1_000_000.0,
            "via at ({:.2}, {:.2}) mm is {:.3} mm from route, expected {:.3} mm",
            p.x / 1e6,
            p.y / 1e6,
            d / 1e6,
            offset as f64 / 1e6
        );

        // Check both sides of the first segment (y = 20 ± 1.5 mm)
        if p.x >= 10.0e6 && p.x <= 23.0e6 {
            if (p.y - 21.5e6).abs() < 0.2e6 {
                upper_first_seg_xs.push(p.x);
            } else if (p.y - 18.5e6).abs() < 0.2e6 {
                below_first_seg += 1;
            }
        }
        // Check corner around (25, 20): outer corner is at x > 25, y < 20
        if p.x > 25.0e6 && p.x < 27.5e6 && p.y > 17.5e6 && p.y < 20.5e6 {
            near_corner += 1;
        }
        // Check arc region (x in [23, 35], y in [30, 42])
        if p.x >= 23.0e6 && p.x <= 35.0e6 && p.y >= 30.0e6 && p.y <= 42.0e6 {
            along_arc += 1;
            let dx = p.x - 35.0e6;
            let dy = p.y - 30.0e6;
            let r = (dx * dx + dy * dy).sqrt();
            if (r - 11.5e6).abs() < 0.2e6 && dx <= 0.0 && dy >= 0.0 {
                outer_arc_angles.push(dy.atan2(dx));
            }
        }
    }

    let above_first_seg = upper_first_seg_xs.len();
    assert!(above_first_seg >= 3, "expected vias on upper side of segment, got {above_first_seg}");
    assert!(below_first_seg >= 1, "expected vias on lower side away from obstacle, got {below_first_seg}");
    assert!(near_corner >= 1, "expected vias following the 90-degree corner, got {near_corner}");
    assert!(along_arc >= 3, "expected vias following the arc, got {along_arc}");

    // Verify consecutive spacing equals pitch (2.5 mm) on the unobstructed upper row.
    upper_first_seg_xs.sort_by(|a, b| a.total_cmp(b));
    for w in upper_first_seg_xs.windows(2) {
        let gap = w[1] - w[0];
        assert!(
            (gap - pitch as f64).abs() <= 0.05 * 1_000_000.0,
            "expected consecutive upper-row via spacing ~{:.3} mm, got {:.3} mm",
            pitch as f64 / 1e6,
            gap / 1e6
        );
    }

    // Verify consecutive arc-length spacing equals pitch along the outer arc row (R = 11.5 mm).
    assert!(
        outer_arc_angles.len() >= 3,
        "expected at least 3 vias on outer arc row, got {}",
        outer_arc_angles.len()
    );
    outer_arc_angles.sort_by(|a, b| a.total_cmp(b));
    let arc_offset_r = 11.5e6;
    for w in outer_arc_angles.windows(2) {
        let arc_gap = arc_offset_r * (w[1] - w[0]);
        assert!(
            (arc_gap - pitch as f64).abs() <= 0.15 * 1_000_000.0,
            "expected consecutive outer-arc via spacing ~{:.3} mm, got {:.3} mm",
            pitch as f64 / 1e6,
            arc_gap / 1e6
        );
    }

    // Zero DRC violations on the resulting board (with skip_unconnected, or after refilling GND zone).
    let idx = CopperIndex::build(board);
    let viols = ticad_drc::run(board, &idx, &DrcOptions { region: None, skip_unconnected: true, ..Default::default() });
    assert!(viols.is_empty(), "expected 0 DRC violations, got: {viols:#?}");

    // Group operations (e.g. undoing the fence commit) restore the board in one step.
    let via_count_before_undo = board.vias.len();
    engine.undo().expect("undo fill_zones");
    engine.undo().expect("undo fence");
    let board_after_undo = engine.board().expect("board after undo");
    assert_eq!(board_after_undo.vias.len(), via_count_before_undo - res.placed);
    assert!(board_after_undo.groups.iter().all(|g| g.uuid != res.group.uuid));
}

#[test]
fn fence_by_track_uuid_only_fences_that_route() {
    let (mut engine, track_uuids) = make_board_with_route_and_obstacle();
    // Add a second disconnected SIG track elsewhere on the board.
    let extra_uuid = with_uuid_sequence((SEED, 50), new_uuid);
    let extra = Track {
        geom: TrackGeom::Segment { a: Point::mm(5.0, 45.0), b: Point::mm(15.0, 45.0) },
        width: mm_f64(0.25),
        layer: LayerId::F_CU,
        net: NetId::NONE,
        locked: false,
        uuid: extra_uuid.clone(),
    };
    engine
        .apply(vec![Op::AddTrack(extra), Op::SetNet { uuid: extra_uuid, net: "SIG".into() }])
        .expect("add extra track");

    let snap = engine.snapshot().expect("snapshot");
    let res = with_uuid_sequence((SEED, 200), || {
        fence(
            &snap,
            FenceTarget::Tracks(&[track_uuids[0].clone()]),
            &FenceOptions {
                ground_net: "GND".into(),
                offset: mm_f64(1.5),
                pitch: mm_f64(2.5),
                via_size: None,
                via_drill: None,
                layers: None,
            },
        )
        .expect("fence by track uuid succeeds")
    });

    engine.apply(res.ops).expect("apply");
    let board = engine.board().expect("board");
    // None of the fence vias should be near y = 45 mm.
    for uuid in &res.group.members {
        let via = board.vias.iter().find(|v| &v.uuid == uuid).unwrap();
        assert!(via.pos.y < mm_f64(43.0), "unexpected via near unrelated track at y={}", via.pos.y);
    }
}
