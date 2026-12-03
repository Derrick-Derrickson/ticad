//! T2.421: move and swap layer content (`layer.move_content`, `layer.swap_content`).
//! Each test writes only into a fresh directory under the system temp dir and removes it on drop.

use std::path::PathBuf;
use ticad_core::ops::ItemRef;
use ticad_core::Op;
use ticad_engine::Engine;
use ticad_model::annot::{Barcode, BarcodeKind, Leader, Table, TextItem};
use ticad_model::layer::LayerId;
use ticad_model::{Item, ItemKind};

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (37 "F.SilkS" user "F.Silkscreen")
    (36 "B.SilkS" user "B.Silkscreen")
    (44 "Edge.Cuts" user)
    (50 "User.1" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "GND")
  (net 2 "VCC")
  (gr_rect (start 0 0) (end 100 80) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (gr_line (start 10 10) (end 30 10) (stroke (width 0.2) (type solid)) (layer "F.Cu") (uuid "10000000-0000-0000-0000-000000000001"))
  (gr_line (start 10 20) (end 30 20) (stroke (width 0.2) (type solid)) (layer "B.Cu") (uuid "10000000-0000-0000-0000-000000000002"))
  (gr_text "TOP" (at 15 15 0) (layer "F.Cu") (uuid "20000000-0000-0000-0000-000000000001")
    (effects (font (size 1 1) (thickness 0.15))))
  (gr_text "BOT" (at 15 25 0) (layer "B.Cu") (uuid "20000000-0000-0000-0000-000000000002")
    (effects (font (size 1 1) (thickness 0.15))))
  (footprint "R_0805" (layer "F.Cu") (at 50 40) (uuid "30000000-0000-0000-0000-000000000001")
    (property "Reference" "R1" (at 0 -1.5 0) (layer "F.SilkS") (uuid "30000000-0000-0000-0000-000000000002"))
    (pad "1" smd rect (at -1 0) (size 1 1.2) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "GND") (uuid "30000000-0000-0000-0000-000000000003"))
    (pad "2" thru_hole circle (at 1 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu" "*.Mask") (net 2 "VCC") (uuid "30000000-0000-0000-0000-000000000004")))
  (segment (start 10 40) (end 40 40) (width 0.25) (layer "F.Cu") (net 1) (uuid "40000000-0000-0000-0000-000000000001"))
  (segment (start 10 45) (end 40 45) (width 0.25) (layer "B.Cu") (net 2) (uuid "40000000-0000-0000-0000-000000000002"))
  (via (at 40 40) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "50000000-0000-0000-0000-000000000001"))
  (zone (net 1) (net_name "GND") (layer "F.Cu") (uuid "60000000-0000-0000-0000-000000000001")
    (connect_pads (clearance 0.2))
    (min_thickness 0.2)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3))
    (polygon (pts (xy 5 35) (xy 45 35) (xy 45 55) (xy 5 55))))
  (zone (net 2) (net_name "VCC") (layer "B.Cu") (uuid "60000000-0000-0000-0000-000000000002")
    (connect_pads (clearance 0.2))
    (min_thickness 0.2)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3))
    (polygon (pts (xy 5 35) (xy 45 35) (xy 45 55) (xy 5 55))))
  (dimension (type aligned) (layer "F.Cu") (uuid "70000000-0000-0000-0000-000000000001") (pts (xy 10 10) (xy 30 10)) (height 2))
)
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_layer_content_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open_board(tag: &str) -> (TempDir, PathBuf, Engine) {
    let dir = TempDir::new(tag);
    let path = dir.0.join("board.kicad_pcb");
    std::fs::write(&path, BOARD).unwrap();
    let mut e = Engine::new();
    e.open(&path).unwrap();
    e.apply(vec![Op::Add(Item::Barcode(Barcode {
        uuid: "80000000-0000-0000-0000-000000000001".into(),
        kind: BarcodeKind::QrCode,
        content: "SN-1".into(),
        layer: LayerId::F_CU,
        ..Default::default()
    }))])
    .unwrap();
    (dir, path, e)
}

// req: REQ_BRD_057
#[test]
fn req_brd_057_all_content_moved_in_one_undo_step() {
    let (_dir, path, mut e) = open_board("move_one_undo");
    e.fill_zones().unwrap();
    assert!(e.stale_zones().unwrap().is_empty(), "zones should be fresh after fill");
    e.save(Some(&path)).unwrap();
    let before = std::fs::read(&path).unwrap();

    let msg = e.layer_move_content("F.Cu", "B.Cu").unwrap();
    assert!(msg.contains("6"), "expected 6 items moved, got: {msg}");

    let b = e.board().unwrap();
    // Tracks, zones, graphics, texts, dimensions, barcodes on F.Cu moved to B.Cu.
    assert!(b.tracks.iter().all(|t| t.layer == LayerId::B_CU));
    assert!(b.graphics.iter().filter(|g| g.layer != LayerId::EDGE_CUTS).all(|g| g.layer == LayerId::B_CU));
    assert!(b.texts.iter().all(|t| t.layer == LayerId::B_CU));
    assert!(b.zones.iter().all(|z| !z.layers.contains(LayerId::F_CU) && z.layers.contains(LayerId::B_CU)));
    assert!(b.dimensions.iter().all(|d| d.layer == LayerId::B_CU));
    assert!(b.barcodes.iter().all(|bc| bc.layer == LayerId::B_CU));

    // Vias and pads keep their spans.
    let via = b.vias.iter().next().unwrap();
    assert_eq!(via.layers, (LayerId::F_CU, LayerId::B_CU));
    let fp = b.footprint("R1").unwrap();
    assert!(fp.pads[0].layers.contains(LayerId::F_CU));
    assert!(!fp.pads[0].layers.contains(LayerId::B_CU));
    assert!(fp.pads[1].layers.contains(LayerId::F_CU) && fp.pads[1].layers.contains(LayerId::B_CU));

    // Zone fills on the layers involved become out of date.
    let stale = e.stale_zones().unwrap();
    assert!(stale.contains("60000000-0000-0000-0000-000000000001"));
    assert!(stale.contains("60000000-0000-0000-0000-000000000002"));

    // One undo step restores everything.
    e.undo().unwrap();
    e.save(Some(&path)).unwrap();
    let after_undo = std::fs::read(&path).unwrap();
    assert_eq!(before, after_undo);
}

// req: REQ_BRD_058
#[test]
fn req_brd_058_content_swapped_between_two_layers() {
    let (_dir, _path, mut e) = open_board("swap");
    e.fill_zones().unwrap();
    assert!(e.stale_zones().unwrap().is_empty());

    let msg = e.layer_swap_content("F.Cu", "B.Cu").unwrap();
    assert!(msg.contains("10"), "expected 10 items swapped, got: {msg}");

    let b = e.board().unwrap();
    let t1 = b.tracks.iter().find(|t| t.uuid == "40000000-0000-0000-0000-000000000001").unwrap();
    let t2 = b.tracks.iter().find(|t| t.uuid == "40000000-0000-0000-0000-000000000002").unwrap();
    assert_eq!(t1.layer, LayerId::B_CU);
    assert_eq!(t2.layer, LayerId::F_CU);

    let g1 = b.graphics.iter().find(|g| g.uuid == "10000000-0000-0000-0000-000000000001").unwrap();
    let g2 = b.graphics.iter().find(|g| g.uuid == "10000000-0000-0000-0000-000000000002").unwrap();
    assert_eq!(g1.layer, LayerId::B_CU);
    assert_eq!(g2.layer, LayerId::F_CU);

    let txt1 = b.texts.iter().find(|t| t.uuid == "20000000-0000-0000-0000-000000000001").unwrap();
    let txt2 = b.texts.iter().find(|t| t.uuid == "20000000-0000-0000-0000-000000000002").unwrap();
    assert_eq!(txt1.layer, LayerId::B_CU);
    assert_eq!(txt2.layer, LayerId::F_CU);

    let z1 = b.zones.iter().find(|z| z.uuid == "60000000-0000-0000-0000-000000000001").unwrap();
    let z2 = b.zones.iter().find(|z| z.uuid == "60000000-0000-0000-0000-000000000002").unwrap();
    assert!(z1.layers.contains(LayerId::B_CU) && !z1.layers.contains(LayerId::F_CU));
    assert!(z2.layers.contains(LayerId::F_CU) && !z2.layers.contains(LayerId::B_CU));

    let d1 = b.dimensions.iter().find(|d| d.uuid == "70000000-0000-0000-0000-000000000001").unwrap();
    assert_eq!(d1.layer, LayerId::B_CU);
    let bc1 = b.barcodes.iter().find(|bc| bc.uuid == "80000000-0000-0000-0000-000000000001").unwrap();
    assert_eq!(bc1.layer, LayerId::B_CU);

    // Vias and pads keep their spans.
    let via = b.vias.iter().next().unwrap();
    assert_eq!(via.layers, (LayerId::F_CU, LayerId::B_CU));
    let fp = b.footprint("R1").unwrap();
    assert!(fp.pads[0].layers.contains(LayerId::F_CU));

    // Zone fills on the layers involved become out of date.
    let stale = e.stale_zones().unwrap();
    assert!(stale.contains("60000000-0000-0000-0000-000000000001"));
    assert!(stale.contains("60000000-0000-0000-0000-000000000002"));
}

#[test]
fn swap_twice_restores_board_bytes() {
    let (_dir, path, mut e) = open_board("swap_twice");
    e.fill_zones().unwrap();
    e.save(Some(&path)).unwrap();
    let before = std::fs::read(&path).unwrap();

    e.layer_swap_content("F.Cu", "B.Cu").unwrap();
    e.layer_swap_content("F.Cu", "B.Cu").unwrap();
    e.save(Some(&path)).unwrap();
    let after = std::fs::read(&path).unwrap();
    assert_eq!(before, after);
}

#[test]
fn locked_items_are_left_and_reported() {
    let (_dir, _path, mut e) = open_board("locked");
    e.apply(vec![Op::SetLocked {
        items: vec![
            ItemRef::new(ItemKind::Track, "40000000-0000-0000-0000-000000000001"),
            ItemRef::new(ItemKind::Graphic, "10000000-0000-0000-0000-000000000001"),
        ],
        locked: true,
    }])
    .unwrap();

    let msg = e.layer_move_content("F.Cu", "B.Cu").unwrap();
    assert!(msg.contains("locked"), "expected locked items reported, got: {msg}");

    let b = e.board().unwrap();
    // Locked items stay on F.Cu.
    let t1 = b.tracks.iter().find(|t| t.uuid == "40000000-0000-0000-0000-000000000001").unwrap();
    let g1 = b.graphics.iter().find(|g| g.uuid == "10000000-0000-0000-0000-000000000001").unwrap();
    assert_eq!(t1.layer, LayerId::F_CU);
    assert_eq!(g1.layer, LayerId::F_CU);

    // Unlocked items on F.Cu moved to B.Cu.
    let txt1 = b.texts.iter().find(|t| t.uuid == "20000000-0000-0000-0000-000000000001").unwrap();
    let z1 = b.zones.iter().find(|z| z.uuid == "60000000-0000-0000-0000-000000000001").unwrap();
    assert_eq!(txt1.layer, LayerId::B_CU);
    assert!(z1.layers.contains(LayerId::B_CU) && !z1.layers.contains(LayerId::F_CU));
}

#[test]
fn different_layer_types_lose_nothing() {
    let (_dir, path, mut e) = open_board("diff_types");
    e.save(Some(&path)).unwrap();
    let before = std::fs::read(&path).unwrap();

    // Swap copper F.Cu with non-copper User.1 and back.
    e.layer_swap_content("F.Cu", "User.1").unwrap();
    let b = e.board().unwrap();
    let user1 = b.layer_by_name("User.1").unwrap();
    let t1 = b.tracks.iter().find(|t| t.uuid == "40000000-0000-0000-0000-000000000001").unwrap();
    assert_eq!(t1.layer, user1);
    let z1 = b.zones.iter().find(|z| z.uuid == "60000000-0000-0000-0000-000000000001").unwrap();
    assert!(z1.layers.contains(user1) && !z1.layers.contains(LayerId::F_CU));

    e.layer_swap_content("F.Cu", "User.1").unwrap();
    e.save(Some(&path)).unwrap();
    let after = std::fs::read(&path).unwrap();
    assert_eq!(before, after);
}

#[test]
fn disallowed_target_layer_items_are_left_and_reported() {
    let (_dir, _path, mut e) = open_board("disallowed");
    let user1 = e.board().unwrap().layer_by_name("User.1").unwrap();
    e.apply(vec![
        Op::Add(Item::Table(Table {
            uuid: "90000000-0000-0000-0000-000000000001".into(),
            layer: user1,
            ..Default::default()
        })),
        Op::Add(Item::Leader(Leader {
            uuid: "a0000000-0000-0000-0000-000000000001".into(),
            target: None,
            callout: TextItem {
                layer: LayerId::F_CU,
                ..Default::default()
            },
            last: ticad_model::units::Point::ZERO,
        })),
    ])
    .unwrap();

    // Table on User.1 cannot move to copper F.Cu; left on User.1 and reported.
    let msg = e.layer_move_content("User.1", "F.Cu").unwrap();
    assert!(msg.contains("not allowed on target layer"), "expected disallowed report, got: {msg}");
    let b = e.board().unwrap();
    let tbl = b.tables.iter().find(|t| t.uuid == "90000000-0000-0000-0000-000000000001").unwrap();
    assert_eq!(tbl.layer, user1);

    // Barcode on F.Cu cannot move to User.1; Leader on F.Cu moves to User.1.
    let msg2 = e.layer_move_content("F.Cu", "User.1").unwrap();
    assert!(msg2.contains("not allowed on target layer"), "expected disallowed report, got: {msg2}");
    let b = e.board().unwrap();
    let bc = b.barcodes.iter().find(|bc| bc.uuid == "80000000-0000-0000-0000-000000000001").unwrap();
    assert_eq!(bc.layer, LayerId::F_CU);
    let ldr = b.leaders.iter().find(|l| l.uuid == "a0000000-0000-0000-0000-000000000001").unwrap();
    assert_eq!(ldr.callout.layer, user1);
}
