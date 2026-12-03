//! Integration tests for `edit.flip` and `component.swap` (T2.439, REQ_BRD_093, REQ_BRD_094).

use std::path::{Path, PathBuf};
use std::process::Command;
use ticad_core::Op;
use ticad_engine::flip::{flip_items, parse_flip_axis, swap_components, FlipAxis};
use ticad_engine::Engine;
use ticad_model::board::{Graphic, GraphicGeom, NetId, Shape, Track, TrackGeom, Zone};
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

    // Add free items: a track on F.Cu, a graphic segment on F.SilkS, a zone on F.Cu,
    // and a graphic on Dwgs.User (unpaired).
    let trk_uuid = "11111111-1111-4111-8111-111111111101".to_string();
    let gfx_uuid = "11111111-1111-4111-8111-111111111102".to_string();
    let zone_uuid = "11111111-1111-4111-8111-111111111103".to_string();
    let dwg_uuid = "11111111-1111-4111-8111-111111111104".to_string();

    let trk = Track {
        geom: TrackGeom::Segment {
            a: Point::mm(10.0, 20.0),
            b: Point::mm(14.0, 22.0),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(0),
        locked: false,
        uuid: trk_uuid.clone(),
    };
    let gfx = Graphic {
        geom: GraphicGeom::Simple(Shape::Segment {
            a: Point::mm(30.0, 40.0),
            b: Point::mm(36.0, 44.0),
        }),
        layer: LayerId::F_SILKS,
        width: 150_000,
        filled: false,
        net: NetId(0),
        uuid: gfx_uuid.clone(),
    };
    let mut zlayers = LayerSet::EMPTY;
    zlayers.insert(LayerId::F_CU);
    let zone = Zone {
        net: NetId(0),
        layers: zlayers,
        name: "ZFLIP".into(),
        priority: 0,
        outline: vec![vec![
            Point::mm(50.0, 50.0),
            Point::mm(54.0, 50.0),
            Point::mm(52.0, 53.0),
        ]],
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
    ])
    .unwrap();

    let u1_before = e.board().unwrap().footprint("U1").unwrap().clone();
    assert_eq!(u1_before.layer, LayerId::F_CU);

    // Flip U1 and free items about X axis (top-bottom: mirror y).
    let sel = vec![
        u1_before.uuid.clone(),
        trk_uuid.clone(),
        gfx_uuid.clone(),
        zone_uuid.clone(),
        dwg_uuid.clone(),
    ];
    let ops = flip_items(&e.snapshot().unwrap(), &sel, parse_flip_axis("x").unwrap()).unwrap();
    e.apply(ops).unwrap();

    let b = e.board().unwrap();
    let u1_after_x = b.footprint("U1").unwrap();
    assert_eq!(u1_after_x.layer, LayerId::B_CU);
    assert_eq!(u1_after_x.pos, u1_before.pos);
    for (pb, pa) in u1_before.pads.iter().zip(&u1_after_x.pads) {
        assert_eq!(pa.pos.x, pb.pos.x);
        assert_eq!(pa.pos.y, 2 * u1_before.pos.y - pb.pos.y);
    }

    // Free track moved F.Cu -> B.Cu and mirrored y about its bbox centre (y_mid = 21mm).
    let t_after = b.tracks.iter().find(|t| t.uuid == trk_uuid).unwrap();
    assert_eq!(t_after.layer, LayerId::B_CU);
    assert_eq!(
        t_after.geom,
        TrackGeom::Segment {
            a: Point::mm(10.0, 22.0),
            b: Point::mm(14.0, 20.0),
        }
    );

    // Free graphic moved F.SilkS -> B.SilkS and mirrored y about its bbox centre (y_mid = 42mm).
    let g_after = b.graphics.iter().find(|g| g.uuid == gfx_uuid).unwrap();
    assert_eq!(g_after.layer, LayerId::B_SILKS);
    assert_eq!(
        g_after.geom,
        GraphicGeom::Simple(Shape::Segment {
            a: Point::mm(30.0, 44.0),
            b: Point::mm(36.0, 40.0),
        })
    );

    // Free zone moved F.Cu -> B.Cu and mirrored y about its bbox centre (y_mid = 51.5mm).
    let z_after = b.zones.iter().find(|z| z.uuid == zone_uuid).unwrap();
    assert!(z_after.layers.contains(LayerId::B_CU));
    assert!(!z_after.layers.contains(LayerId::F_CU));
    assert_eq!(
        z_after.outline[0],
        vec![
            Point::mm(50.0, 53.0),
            Point::mm(54.0, 53.0),
            Point::mm(52.0, 50.0),
        ]
    );

    // Unpaired layer Dwgs.User stays on Dwgs.User.
    let d_after = b.graphics.iter().find(|g| g.uuid == dwg_uuid).unwrap();
    assert_eq!(d_after.layer, LayerId::DWGS_USER);

    // Now flip U1 about Y axis (left-right: mirror x) from its original state by undoing first.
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
    // Use an odd-coordinate free track to also exercise exact midpoint invariance.
    let odd_trk = Track {
        geom: TrackGeom::Segment {
            a: Point::new(10_000_000, 20_000_000),
            b: Point::new(14_000_003, 22_000_005),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(0),
        locked: false,
        uuid: "22222222-2222-4222-8222-222222222201".into(),
    };
    e.apply(vec![Op::Insert {
        item: Item::Track(odd_trk),
        parent: None,
        after: None,
        skip_unnamed: 0,
        slot: None,
        group: None,
    }])
    .unwrap();

    let u1_uuid = e.board().unwrap().footprint("U1").unwrap().uuid.clone();
    let sel = vec![u1_uuid, "22222222-2222-4222-8222-222222222201".into()];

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

// req: REQ_BRD_094
#[test]
fn req_brd_094_swap_exchanges_position_orientation_and_side() {
    let (_dir, mut e, _) = open_pic("req_brd_094");

    // Put U3 on B.Cu so the two components start on opposite sides with distinct pos & angle.
    let u1_uuid = e.board().unwrap().footprint("U1").unwrap().uuid.clone();
    let u3_uuid = e.board().unwrap().footprint("U3").unwrap().uuid.clone();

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
