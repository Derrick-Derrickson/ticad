//! T3.029: mounting holes and tooling holes (REQ_BRD_213; groundwork for REQ_BRD_216).

use std::path::{Path, PathBuf};

use ticad_engine::mech::holes::{build, mech_kind, MechKind, MechParams};
use ticad_engine::Engine;
use ticad_model::PadKind;
use ticad_model::{LayerId, Point};

struct BoardCopy {
    dir: PathBuf,
    board: PathBuf,
}

impl BoardCopy {
    fn new(tag: &str) -> Option<BoardCopy> {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/pic_programmer");
        if !src.join("pic_programmer.kicad_pcb").exists() {
            eprintln!("corpus board not available, skipping");
            return None;
        }
        let dir = std::env::temp_dir().join(format!("ticad-mech-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for ext in ["kicad_pcb", "kicad_pro"] {
            let f = src.join(format!("pic_programmer.{ext}"));
            if f.exists() {
                std::fs::copy(&f, dir.join(format!("pic_programmer.{ext}"))).unwrap();
            }
        }
        let board = dir.join("pic_programmer.kicad_pcb");
        Some(BoardCopy { dir, board })
    }

    fn open(&self) -> Engine {
        let mut e = Engine::new();
        e.open(&self.board).unwrap();
        e
    }
}

impl Drop for BoardCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn mounting(diameter: f64) -> MechParams {
    MechParams { diameter, plated: true, ring: None, keepout: None, net: None }
}

// req: REQ_BRD_213
#[test]
fn req_brd_213_plated_hole_with_ring_net_and_rule_area() {
    let Some(t) = BoardCopy::new("plated") else { return };
    let mut e = t.open();
    let h = e.s().unwrap().history().len();
    let p = MechParams { ring: Some(1.6), keepout: Some(4.0), net: Some("GND".into()), ..mounting(3.2) };
    let msg = e.place_mechanical(MechKind::Mounting, &p, Point::mm(105.0, 95.0)).unwrap();
    assert!(msg.starts_with("placed H1: 3.2 mm plated mounting hole, ring 1.6 mm on [GND], keep-out radius 4 mm"), "{msg}");
    assert_eq!(e.s().unwrap().history().len(), h + 1, "one undo step");

    let b = e.board().unwrap();
    let f = b.footprint("H1").expect("the hole is placed");
    assert!(f.is_board_only() && f.attrs.exclude_from_bom && f.attrs.exclude_from_pos_files);
    assert_eq!(mech_kind(f), Some(MechKind::Mounting));
    assert_eq!(f.pos, Point::mm(105.0, 95.0));
    let [pad] = f.pads.as_slice() else { panic!("one pad: {:?}", f.pads) };
    let pad = pad.clone();
    assert_eq!(pad.kind, PadKind::ThruHole);
    assert_eq!(pad.size, (6_400_000, 6_400_000), "the ring: 3.2 + 2 x 1.6 mm");
    assert_eq!(pad.drill.as_ref().map(|d| d.size.0), Some(3_200_000));
    assert_eq!(b.net_name(pad.net), "GND");
    assert!(pad.layers.copper().contains(LayerId::F_CU) && pad.layers.copper().contains(LayerId::B_CU));
    // The rule area: a keep-out of tracks, vias and pours, 4 mm around the centre.
    let zones = b.footprint_zones();
    let z = zones.iter().find(|z| z.name == "mounting keep-out").expect("the keep-out rule area");
    let k = z.keepout.as_ref().expect("a keep-out");
    assert!(k.tracks && k.vias && k.copperpour && !k.pads, "{k:?}");
    let r = z.outline.iter().flatten().map(|q| q.dist(Point::mm(105.0, 95.0))).fold(0.0_f64, f64::max);
    assert!((r - 4_000_000.0).abs() < 2_000.0, "radius {r}");

    // Round-trips as an ordinary KiCad footprint.
    e.save(None).unwrap();
    let e2 = t.open();
    let g = e2.board().unwrap().footprint("H1").unwrap();
    assert_eq!(mech_kind(g), Some(MechKind::Mounting));
    assert_eq!(g.pads[0].size, pad.size);
    assert_eq!(e2.board().unwrap().net_name(g.pads[0].net), "GND");
    assert_eq!(g.zones.len(), 1);
    assert!(g.zones[0].net.is_none(), "the rule area has no net after a reload");
    assert!(g == e.board().unwrap().footprint("H1").unwrap(), "the reloaded part is the placed part");

    // A second hole takes the next reference; bad parameters are refused.
    let msg = e.place_mechanical(MechKind::Mounting, &mounting(2.2), Point::mm(150.0, 95.0)).unwrap();
    assert!(msg.starts_with("placed H2: 2.2 mm plated mounting hole, ring 1.1 mm at"), "{msg}");
    for (bad, why) in [
        (MechParams { keepout: Some(2.0), ..mounting(3.2) }, "keep-out radius must exceed"),
        (mounting(0.0), "diameter must be positive"),
        (MechParams { plated: false, net: Some("GND".into()), ..mounting(3.2) }, "unplated hole has no copper"),
    ] {
        let err = e.place_mechanical(MechKind::Mounting, &bad, Point::mm(1.0, 1.0)).unwrap_err();
        assert!(err.0.contains(why), "{}", err.0);
    }
}

// req: REQ_BRD_213
#[test]
fn req_brd_213_unplated_hole_has_no_copper() {
    let p = MechParams { plated: false, keepout: Some(3.0), ..mounting(3.2) };
    let f = build(&ticad_model::Board::new(), MechKind::Mounting, &p, "H9", Point::mm(10.0, 10.0)).unwrap();
    let [pad] = f.pads.as_slice() else { panic!("one pad") };
    assert_eq!(pad.kind, PadKind::NpThruHole);
    assert!(pad.number.is_empty());
    assert!(pad.net.is_none());
    assert_eq!(pad.size, (3_200_000, 3_200_000), "no ring");

    let Some(t) = BoardCopy::new("unplated") else { return };
    let mut e = t.open();
    e.place_mechanical(MechKind::Mounting, &p, Point::mm(105.0, 95.0)).unwrap();
    let ix = e.item_index().unwrap();
    let b = e.board().unwrap();
    let (fi, _) = b.footprints.iter().enumerate().find(|(_, f)| f.reference == "H1").unwrap();
    // In the copper index the hole is a drill only: no copper on any layer.
    let items: Vec<_> = ix
        .copper()
        .items
        .iter()
        .filter(|c| matches!(c.item, ticad_geom::ItemRef::Pad { fp, .. } if fp as usize == fi))
        .collect();
    assert!(items.iter().all(|c| c.hole_only), "an unplated hole has no copper: {:?}", items.iter().map(|c| c.hole_only).collect::<Vec<_>>());
}

#[test]
fn tooling_hole_in_npth_drill_file() {
    let Some(t) = BoardCopy::new("tooling") else { return };
    let mut e = t.open();
    let msg = e.place_mechanical(MechKind::Tooling, &MechParams::tooling(1.152), Point::mm(102.0, 92.0)).unwrap();
    assert!(msg.starts_with("placed TH1: 1.152 mm tooling hole"), "{msg}");
    let b = e.board().unwrap();
    let f = b.footprint("TH1").unwrap();
    assert_eq!(mech_kind(f), Some(MechKind::Tooling), "the attribute the panel writer reads");
    assert!(f.is_board_only());
    assert_eq!(f.pads[0].kind, PadKind::NpThruHole);
    let err = e.place_mechanical(MechKind::Tooling, &MechParams { plated: true, ..MechParams::tooling(1.0) }, Point::mm(1.0, 1.0)).unwrap_err();
    assert!(err.0.contains("tooling hole is not plated"), "{}", err.0);

    let b = e.board().unwrap();
    let files = ticad_fab::drill::spans::generate_drill_files(b, "brd", Point::mm(0.0, 0.0), &ticad_fab::drill::ExcellonSettings::default()).unwrap();
    let npth = &files.iter().find(|(n, _)| n == "brd-NPTH.drl").expect("an NPTH file").1;
    let pth = &files.iter().find(|(n, _)| n == "brd-PTH.drl").expect("a PTH file").1;
    assert!(npth.contains("C1.152"), "the tooling hole's tool is in the NPTH file:\n{npth}");
    assert!(npth.contains("X102.0Y-92.0") || npth.contains("X102Y-92") || npth.contains("X102.Y-92."), "its hit is in the NPTH file:\n{npth}");
    assert!(!pth.contains("C1.152"), "and not in the PTH file");
}

#[test]
fn mechanical_items_survive_netlist_update() {
    let Some(t) = BoardCopy::new("netlist") else { return };
    let mut e = t.open();
    let p = MechParams { ring: Some(1.0), keepout: Some(5.0), net: Some("GND".into()), ..mounting(3.2) };
    e.place_mechanical(MechKind::Mounting, &p, Point::mm(105.0, 95.0)).unwrap();
    e.place_mechanical(MechKind::Tooling, &MechParams::tooling(1.152), Point::mm(102.0, 92.0)).unwrap();
    let before: Vec<_> = ["H1", "TH1"].iter().map(|r| e.board().unwrap().footprint(r).unwrap().clone()).collect();

    // The board's own netlist, which lists neither part, imported back.
    let net = t.dir.join("board.net");
    e.export_netlist(&net).unwrap();
    let text = std::fs::read_to_string(&net).unwrap();
    assert!(!text.contains("\"H1\"") && !text.contains("\"TH1\""), "board-only parts are not in the netlist");
    e.import_netlist_with(&net, &[]).unwrap();

    let b = e.board().unwrap();
    for f in &before {
        let g = b.footprint(&f.reference).unwrap_or_else(|| panic!("{} survives the netlist update", f.reference));
        assert_eq!((g.pos, &g.pads.len(), g.zones.len()), (f.pos, &f.pads.len(), f.zones.len()));
        assert_eq!(mech_kind(g), mech_kind(f));
    }
    let h1 = b.footprint("H1").unwrap();
    assert_eq!(b.net_name(h1.pads[0].net), "GND", "the hole keeps its net");
}
