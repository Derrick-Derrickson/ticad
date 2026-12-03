//! Integration tests for `edit.flip` and `component.swap` (T2.439, REQ_BRD_093, REQ_BRD_094).

use std::path::{Path, PathBuf};
use std::process::Command;
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_engine::flip::{flip_items, parse_flip_axis, swap_components, FlipAxis};
use ticad_engine::Engine;
use ticad_model::annot::TextItem;
use ticad_model::board::{Graphic, GraphicGeom, NetId, Shape, Track, TrackGeom, Via, Zone};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::units::Point;
use ticad_model::Item;

struct TmpDir(PathBuf);

impl TmpDir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("ticad_engine_flip_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_pic(tag: &str) -> (TmpDir, Engine, PathBuf) {
    let dir = TmpDir::new(tag);
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards/pic_programmer/pic_programmer.kicad_pcb"))
        .find(|p| p.is_file())
        .expect("pic_programmer corpus board not found");
    let dst = dir.0.join("pic_programmer.kicad_pcb");
    std::fs::copy(&src, &dst).unwrap();
    let mut e = Engine::new();
    e.open(&dst).unwrap();
    (dir, e, dst)
}

// req: REQ_BRD_093
#[test]
fn req_brd_093_flip_mirrors_geometry_and_swaps_paired_layers_about_each_axis() {
    let (dir, mut e, board_path) = open_pic("req_brd_093");

    let u1_before = e.board().unwrap().footprint("U1").unwrap().clone();
    assert_eq!(u1_before.layer, LayerId::F_CU);
    let pad0_pos = u1_before.pads[0].pos;
    let trk_end_b = pad0_pos + Point::mm(4.0, 2.0);
    let gfx_end_b = trk_end_b + Point::mm(6.0, 4.0);
    let txt_at_before = u1_before.pos + Point::mm(2.0, 5.0);

    // Add free items: a track connected to U1 pad 0 on F.Cu, a graphic segment connected to
    // the track's other end on F.SilkS, a zone on F.Cu, a graphic on Dwgs.User (unpaired),
    // and a free TextItem on F.SilkS.
    let trk_uuid = "11111111-1111-4111-8111-111111111101".to_string();
    let gfx_uuid = "11111111-1111-4111-8111-111111111102".to_string();
    let zone_uuid = "11111111-1111-4111-8111-111111111103".to_string();
    let dwg_uuid = "11111111-1111-4111-8111-111111111104".to_string();
    let txt_uuid = "11111111-1111-4111-8111-111111111105".to_string();

    let trk = Track {
        geom: TrackGeom::Segment {
            a: pad0_pos,
            b: trk_end_b,
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(0),
        locked: false,
        uuid: trk_uuid.clone(),
    };
    let gfx = Graphic {
        geom: GraphicGeom::Simple(Shape::Segment {
            a: trk_end_b,
            b: gfx_end_b,
        }),
        layer: LayerId::F_SILKS,
        width: 150_000,
        filled: false,
        net: NetId(0),
        uuid: gfx_uuid.clone(),
    };
    let mut zlayers = LayerSet::EMPTY;
    zlayers.insert(LayerId::F_CU);
    let zone_pts = vec![
        Point::mm(50.0, 50.0),
        Point::mm(54.0, 50.0),
        Point::mm(52.0, 53.0),
    ];
    let zone = Zone {
        net: NetId(0),
        layers: zlayers,
        name: "ZFLIP".into(),
        priority: 0,
        outline: vec![zone_pts.clone()],
        fills: Default::default(),
        clearance: 200_000,
        min_thickness: 200_000,
        thermal_gap: 200_000,
        thermal_bridge_width: 300_000,
        keepout: None,
        pad_connection: Default::default(),
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: zone_uuid.clone(),
    };
    let dwg = Graphic {
        geom: GraphicGeom::Simple(Shape::Segment {
            a: Point::mm(60.0, 60.0),
            b: Point::mm(64.0, 62.0),
        }),
        layer: LayerId::DWGS_USER,
        width: 150_000,
        filled: false,
        net: NetId(0),
        uuid: dwg_uuid.clone(),
    };
    let txt = TextItem {
        uuid: txt_uuid.clone(),
        text: "FLIPME".into(),
        at: txt_at_before,
        angle: 0.0,
        layer: LayerId::F_SILKS,
        ..Default::default()
    };

    e.apply(vec![
        Op::Insert {
            item: Item::Track(trk),
            parent: None,
            after: None,
            skip_unnamed: 0,
            slot: None,
            group: None,
        },
        Op::Insert {
            item: Item::Graphic(gfx),
            parent: None,
            after: None,
            skip_unnamed: 0,
            slot: None,
            group: None,
        },
        Op::Insert {
            item: Item::Zone(zone),
            parent: None,
            after: None,
            skip_unnamed: 0,
            slot: None,
            group: None,
        },
        Op::Insert {
            item: Item::Graphic(dwg),
            parent: None,
            after: None,
            skip_unnamed: 0,
            slot: None,
            group: None,
        },
        Op::Insert {
            item: Item::Text(txt),
            parent: None,
            after: None,
            skip_unnamed: 0,
            slot: None,
            group: None,
        },
    ])
    .unwrap();

    // Flip U1 and free items together about X axis (top-bottom: mirror y about the shared
    // selection bounding box).
    let sel = vec![
        u1_before.uuid.clone(),
        trk_uuid.clone(),
        gfx_uuid.clone(),
        zone_uuid.clone(),
        dwg_uuid.clone(),
        txt_uuid.clone(),
    ];
    let ops = flip_items(&e.snapshot().unwrap(), &sel, parse_flip_axis("x").unwrap()).unwrap();
    e.apply(ops).unwrap();

    let b = e.board().unwrap();
    let u1_after_x = b.footprint("U1").unwrap();
    assert_eq!(u1_after_x.layer, LayerId::B_CU);
    assert_eq!(u1_after_x.pos.x, u1_before.pos.x);
    let shared_sum_y = u1_before.pos.y + u1_after_x.pos.y;
    for (pb, pa) in u1_before.pads.iter().zip(&u1_after_x.pads) {
        assert_eq!(pa.pos.x, pb.pos.x);
        assert_eq!(pa.pos.y, shared_sum_y - pb.pos.y);
    }

    // Connected footprint-plus-track stays connected at pad 0.
    let t_after = b.tracks.iter().find(|t| t.uuid == trk_uuid).unwrap();
    assert_eq!(t_after.layer, LayerId::B_CU);
    assert_eq!(
        t_after.geom,
        TrackGeom::Segment {
            a: u1_after_x.pads[0].pos,
            b: Point::new(trk_end_b.x, shared_sum_y - trk_end_b.y),
        }
    );

    // Connected track-plus-graphic stays connected at trk_end_b.
    let g_after = b.graphics.iter().find(|g| g.uuid == gfx_uuid).unwrap();
    assert_eq!(g_after.layer, LayerId::B_SILKS);
    assert_eq!(
        g_after.geom,
        GraphicGeom::Simple(Shape::Segment {
            a: Point::new(trk_end_b.x, shared_sum_y - trk_end_b.y),
            b: Point::new(gfx_end_b.x, shared_sum_y - gfx_end_b.y),
        })
    );

    // Free zone moved F.Cu -> B.Cu and mirrored y about the same shared sum_y.
    let z_after = b.zones.iter().find(|z| z.uuid == zone_uuid).unwrap();
    assert!(z_after.layers.contains(LayerId::B_CU));
    assert!(!z_after.layers.contains(LayerId::F_CU));
    assert_eq!(
        z_after.outline[0],
        zone_pts
            .iter()
            .map(|p| Point::new(p.x, shared_sum_y - p.y))
            .collect::<Vec<_>>()
    );

    // Unpaired layer Dwgs.User stays on Dwgs.User.
    let d_after = b.graphics.iter().find(|g| g.uuid == dwg_uuid).unwrap();
    assert_eq!(d_after.layer, LayerId::DWGS_USER);

    // Free Text moved F.SilkS -> B.SilkS, toggled mirrored, and mirrored its `at` about sum_y.
    let txt_after = b.texts.iter().find(|t| t.uuid == txt_uuid).unwrap();
    assert_eq!(txt_after.layer, LayerId::B_SILKS);
    assert!(txt_after.style.mirrored);
    assert_eq!(
        txt_after.at,
        Point::new(txt_at_before.x, shared_sum_y - txt_at_before.y)
    );

    // Now flip lone U1 about Y axis (left-right: mirror x) from its original state by undoing first.
    e.undo().unwrap();
    let ops_y = flip_items(
        &e.snapshot().unwrap(),
        std::slice::from_ref(&u1_before.uuid),
        parse_flip_axis("y").unwrap(),
    )
    .unwrap();
    e.apply(ops_y).unwrap();
    let u1_after_y = e.board().unwrap().footprint("U1").unwrap().clone();
    assert_eq!(u1_after_y.layer, LayerId::B_CU);
    for (pb, pa) in u1_before.pads.iter().zip(&u1_after_y.pads) {
        assert_eq!(pa.pos.x, 2 * u1_before.pos.x - pb.pos.x);
        assert_eq!(pa.pos.y, pb.pos.y);
    }

    // Compare U1 pad positions against KiCad's flip when pcbnew / kicad-cli are available.
    if let Some(kicad_pads) = kicad_flip_pad_positions(&board_path, &dir.0, "U1", true) {
        assert_eq!(kicad_pads.len(), u1_after_y.pads.len());
        for (pad, &(kx, ky)) in u1_after_y.pads.iter().zip(&kicad_pads) {
            assert!(
                (pad.pos.x - kx).abs() <= 2 && (pad.pos.y - ky).abs() <= 2,
                "pad {} mismatch: ticad=({}, {}), kicad=({kx}, {ky})",
                pad.number,
                pad.pos.x,
                pad.pos.y
            );
        }
    }
}

fn kicad_flip_pad_positions(
    board_path: &Path,
    scratch: &Path,
    reference: &str,
    flip_left_right: bool,
) -> Option<Vec<(i64, i64)>> {
    let flipped_board = scratch.join("kicad_flipped.kicad_pcb");
    let script = r#"
import sys
try:
    import pcbnew
except Exception:
    sys.exit(3)
b = pcbnew.LoadBoard(sys.argv[1])
fp = b.FindFootprintByReference(sys.argv[2])
direction = pcbnew.FLIP_DIRECTION_LEFT_RIGHT if sys.argv[3] == "1" else pcbnew.FLIP_DIRECTION_TOP_BOTTOM
fp.Flip(fp.GetPosition(), direction)
b.Save(sys.argv[4])
for p in fp.Pads():
    pos = p.GetPosition()
    print(f"{pos.x} {pos.y}")
"#;
    let out = Command::new("python3")
        .args(["-I", "-c", script])
        .arg(board_path)
        .arg(reference)
        .arg(if flip_left_right { "1" } else { "0" })
        .arg(&flipped_board)
        .output()
        .ok()?;
    if out.status.code() == Some(3) {
        return None;
    }
    assert!(
        out.status.success(),
        "pcbnew flip failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    // Also verify kicad-cli can open the flipped board.
    let drc_out = scratch.join("kicad_drc.json");
    if let Ok(cli) = Command::new("kicad-cli")
        .args(["pcb", "drc", "--format", "json", "--output"])
        .arg(&drc_out)
        .arg(&flipped_board)
        .output()
    {
        assert!(
            cli.status.success(),
            "kicad-cli failed on flipped board: {}",
            String::from_utf8_lossy(&cli.stderr)
        );
    }
    let pads = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| {
            let mut it = l.split_whitespace();
            let x: i64 = it.next().unwrap().parse().unwrap();
            let y: i64 = it.next().unwrap().parse().unwrap();
            (x, y)
        })
        .collect();
    Some(pads)
}

#[test]
fn flip_twice_restores_bytes() {
    let (_dir, mut e, _) = open_pic("flip_twice");
    // Use an odd-coordinate free track, a via, and a text to exercise exact shared-bbox invariance.
    let odd_trk_uuid = "22222222-2222-4222-8222-222222222201".to_string();
    let via_uuid = "22222222-2222-4222-8222-222222222202".to_string();
    let txt_uuid = "22222222-2222-4222-8222-222222222203".to_string();

    let odd_trk = Track {
        geom: TrackGeom::Segment {
            a: Point::new(10_000_000, 20_000_000),
            b: Point::new(14_000_003, 22_000_005),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(0),
        locked: false,
        uuid: odd_trk_uuid.clone(),
    };
    let via = Via {
        pos: Point::new(14_000_003, 22_000_005),
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId(0),
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: via_uuid.clone(),
        drill_info: Default::default(),
    };
    let txt = TextItem {
        uuid: txt_uuid.clone(),
        text: "TWICE".into(),
        at: Point::new(12_000_001, 21_000_003),
        angle: 0.0,
        layer: LayerId::F_SILKS,
        ..Default::default()
    };
    e.apply(vec![
        Op::Insert {
            item: Item::Track(odd_trk),
            parent: None,
            after: None,
            skip_unnamed: 0,
            slot: None,
            group: None,
        },
        Op::Insert {
            item: Item::Via(via),
            parent: None,
            after: None,
            skip_unnamed: 0,
            slot: None,
            group: None,
        },
        Op::Insert {
            item: Item::Text(txt),
            parent: None,
            after: None,
            skip_unnamed: 0,
            slot: None,
            group: None,
        },
    ])
    .unwrap();

    let u1_uuid = e.board().unwrap().footprint("U1").unwrap().uuid.clone();
    let sel = vec![u1_uuid, odd_trk_uuid, via_uuid, txt_uuid];

    for axis in [FlipAxis::TopBottom, FlipAxis::LeftRight] {
        let before = e.s().unwrap().to_kicad_string();
        let ops1 = flip_items(&e.snapshot().unwrap(), &sel, axis).unwrap();
        e.apply(ops1).unwrap();
        let mid = e.s().unwrap().to_kicad_string();
        assert_ne!(before, mid, "flip must change board bytes");
        let ops2 = flip_items(&e.snapshot().unwrap(), &sel, axis).unwrap();
        e.apply(ops2).unwrap();
        let after = e.s().unwrap().to_kicad_string();
        assert_eq!(before, after, "flipping twice about {axis:?} must restore exact bytes");
    }
}

#[test]
fn flip_via_preserves_top_bottom_layer_order_and_mirrors_position() {
    let (_dir, mut e, _) = open_pic("flip_via");

    let through_uuid = "33333333-3333-4333-8333-333333333301".to_string();
    let blind_uuid = "33333333-3333-4333-8333-333333333302".to_string();
    let trk_uuid = "33333333-3333-4333-8333-333333333303".to_string();

    let in1 = LayerId::from_name("In1.Cu").unwrap();
    let in2 = LayerId::from_name("In2.Cu").unwrap();
    let mut pairs = e.board().unwrap().layer_pairs.clone();
    pairs.0.push((in1, in2));

    let through_via = Via {
        pos: Point::mm(20.0, 30.0),
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId(0),
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: through_uuid.clone(),
        drill_info: Default::default(),
    };
    let blind_via = Via {
        pos: Point::mm(40.0, 30.0),
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, in1),
        net: NetId(0),
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: blind_uuid.clone(),
        drill_info: Default::default(),
    };
    let trk = Track {
        geom: TrackGeom::Segment {
            a: Point::mm(20.0, 30.0),
            b: Point::mm(25.0, 34.0),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(0),
        locked: false,
        uuid: trk_uuid.clone(),
    };

    e.apply(vec![
        Op::SetBoardPart(BoardPart::LayerPairs(pairs)),
        Op::Insert {
            item: Item::Via(through_via),
            parent: None,
            after: None,
            skip_unnamed: 0,
            slot: None,
            group: None,
        },
        Op::Insert {
            item: Item::Via(blind_via),
            parent: None,
            after: None,
            skip_unnamed: 0,
            slot: None,
            group: None,
        },
        Op::Insert {
            item: Item::Track(trk),
            parent: None,
            after: None,
            skip_unnamed: 0,
            slot: None,
            group: None,
        },
    ])
    .unwrap();

    // Flipping a lone through via keeps (F.Cu, B.Cu) in (top, bottom) order.
    let ops = flip_items(
        &e.snapshot().unwrap(),
        std::slice::from_ref(&through_uuid),
        FlipAxis::TopBottom,
    )
    .unwrap();
    e.apply(ops).unwrap();
    let v_through = e
        .board()
        .unwrap()
        .vias
        .iter()
        .find(|v| v.uuid == through_uuid)
        .unwrap();
    assert_eq!(v_through.layers, (LayerId::F_CU, LayerId::B_CU));

    // Flipping a blind via (F.Cu, In1.Cu) maps it to (In2.Cu, B.Cu) in (top, bottom) order.
    let ops = flip_items(
        &e.snapshot().unwrap(),
        std::slice::from_ref(&blind_uuid),
        FlipAxis::TopBottom,
    )
    .unwrap();
    e.apply(ops).unwrap();
    let v_blind = e
        .board()
        .unwrap()
        .vias
        .iter()
        .find(|v| v.uuid == blind_uuid)
        .unwrap();
    assert_eq!(v_blind.layers, (in2, LayerId::B_CU));

    // Flipping a via together with a connected track keeps the via at the track endpoint.
    let ops = flip_items(
        &e.snapshot().unwrap(),
        &[through_uuid.clone(), trk_uuid.clone()],
        FlipAxis::TopBottom,
    )
    .unwrap();
    e.apply(ops).unwrap();
    let b = e.board().unwrap();
    let v_through = b.vias.iter().find(|v| v.uuid == through_uuid).unwrap();
    let t_after = b.tracks.iter().find(|t| t.uuid == trk_uuid).unwrap();
    assert_eq!(t_after.endpoints().0, v_through.pos);
    assert_ne!(v_through.pos, Point::mm(20.0, 30.0));
}

// req: REQ_BRD_094
#[test]
fn req_brd_094_swap_exchanges_position_orientation_and_side() {
    let (_dir, mut e, _) = open_pic("req_brd_094");

    // Rotate U1 to 90 degrees and put U3 on B.Cu so the two components start with distinct
    // positions, orientations, and sides.
    let u1_init = e.board().unwrap().footprint("U1").unwrap().clone();
    let u1_uuid = u1_init.uuid.clone();
    let u3_uuid = e.board().unwrap().footprint("U3").unwrap().uuid.clone();

    e.apply(vec![Op::PlaceFootprint {
        reference: "U1".into(),
        pos: u1_init.pos,
        angle: 90.0,
    }])
    .unwrap();

    let flip_u3 = flip_items(
        &e.snapshot().unwrap(),
        std::slice::from_ref(&u3_uuid),
        FlipAxis::TopBottom,
    )
    .unwrap();
    e.apply(flip_u3).unwrap();

    let b0 = e.board().unwrap();
    let u1_0 = b0.footprint("U1").unwrap().clone();
    let u3_0 = b0.footprint("U3").unwrap().clone();
    assert_ne!(u1_0.pos, u3_0.pos);
    assert!((u1_0.angle - u3_0.angle).abs() > 1.0);
    assert_ne!(u1_0.layer, u3_0.layer);

    // Reject swapping fewer or more than 2 components, or non-components.
    assert!(swap_components(&e.snapshot().unwrap(), std::slice::from_ref(&u1_uuid)).is_err());

    let ops = swap_components(&e.snapshot().unwrap(), &[u1_uuid, u3_uuid]).unwrap();
    e.apply(ops).unwrap();

    let b1 = e.board().unwrap();
    let u1_1 = b1.footprint("U1").unwrap();
    let u3_1 = b1.footprint("U3").unwrap();

    assert_eq!(u1_1.pos, u3_0.pos);
    assert!((u1_1.angle - u3_0.angle).abs() < 1e-9);
    assert_eq!(u1_1.layer, u3_0.layer);

    assert_eq!(u3_1.pos, u1_0.pos);
    assert!((u3_1.angle - u1_0.angle).abs() < 1e-9);
    assert_eq!(u3_1.layer, u1_0.layer);
}

#[test]
fn move_with_rotation_then_flip_matches_fresh_engine() {
    let (_dir, mut e, board_path) = open_pic("move_then_flip");
    let u1_uuid = e.board().unwrap().footprint("U1").unwrap().uuid.clone();

    e.apply(vec![Op::PlaceFootprint {
        reference: "U1".into(),
        pos: Point::mm(12.5, 30.0),
        angle: 90.0,
    }])
    .unwrap();

    let ops = flip_items(&e.snapshot().unwrap(), &[u1_uuid], FlipAxis::TopBottom).unwrap();
    e.apply(ops).unwrap();

    e.save(None).unwrap();
    let mut fresh = Engine::new();
    fresh.open(&board_path).unwrap();

    let live_b = e.board().unwrap();
    let fresh_b = fresh.board().unwrap();
    let live_u1 = live_b.footprint("U1").unwrap();
    let fresh_u1 = fresh_b.footprint("U1").unwrap();
    assert_eq!(live_u1.fields, fresh_u1.fields, "fields differ after save/reload");
    assert_eq!(live_u1.graphics, fresh_u1.graphics, "graphics differ after save/reload");

    let live_idx = e.item_index().unwrap();
    let fresh_idx = fresh.item_index().unwrap();
    let live_extra: Vec<_> = live_idx.extra().iter().map(|i| (i.kind, i.bbox)).collect();
    let fresh_extra: Vec<_> = fresh_idx.extra().iter().map(|i| (i.kind, i.bbox)).collect();
    assert_eq!(live_extra, fresh_extra, "extra item bboxes differ after save/reload");
}
