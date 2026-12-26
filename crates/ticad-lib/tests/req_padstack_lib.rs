//! Padstack libraries (T3.094).

use std::path::{Path, PathBuf};
use ticad_fab::drill::{DrillTable, HoleShape};
use ticad_lib::{Disposal, DrillDef, Library, PadstackDef, PadstackError, PadstackKind, PadstackLib, PadstackLibs, PadstackScope, PrettyLibrary, ViaLayers};
use ticad_model::board::{PadKind, PadShape};
use ticad_model::layer::LayerId;
use ticad_model::padstack::{Face, HoleSlot, LayerExtra, LayerShape, PadstackMode, PostMachining, PostMachiningMode, SideProtection, SlotShape};
use ticad_model::stack::{ViaKind, ViaSpan};
use ticad_model::{Board, Point};
use ticad_sexpr::Sexpr;

const MM: i64 = 1_000_000;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_padstack_lib_{}_{tag}", std::process::id()));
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

/// A six-layer board with a two-pad footprint on the front, one on the back, and four vias.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (6 "In2.Cu" signal) (8 "In3.Cu" signal) (10 "In4.Cu" signal) (2 "B.Cu" signal)
    (1 "F.Mask" user) (3 "B.Mask" user) (13 "F.Paste" user) (15 "B.Paste" user) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "A")
  (footprint "L:F" (layer "F.Cu") (at 5 5) (uuid "f1")
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "A") (uuid "p1"))
    (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "p2")))
  (footprint "L:F" (layer "B.Cu") (at 15 5) (uuid "f2")
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "B.Cu" "B.Paste" "B.Mask") (uuid "p3")))
  (via (at 10 10) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "v1"))
  (via (at 12 10) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "v2"))
  (via (at 14 10) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "v3"))
  (via (at 16 10) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "v4"))
)
"#;

struct Loaded {
    board: Board,
    orig: Board,
    tree: Sexpr,
}

fn load(dir: &Path, text: &str) -> Loaded {
    let file = dir.join("board.kicad_pcb");
    std::fs::write(&file, text).unwrap();
    let (board, tree) = ticad_model::load(&file).unwrap();
    Loaded { orig: board.clone(), board, tree }
}

/// Save the edited board and read it again.
fn reload(dir: &Path, l: &Loaded) -> Loaded {
    let tree = ticad_core::save::update_tree(&l.tree, &l.orig, &l.board);
    load(dir, &ticad_sexpr::to_kicad_string(&tree, ticad_sexpr::FormatMode::Normal))
}

/// The via spans of an HDI build: through, a blind, a buried and two micro spans.
fn add_spans(b: &mut Board) {
    let uid = |b: &Board, n: &str| b.stack.layer(n).unwrap().uid;
    for (name, kind, from, to) in [
        ("thru", ViaKind::Through, "F.Cu", "B.Cu"),
        ("blind13", ViaKind::Blind, "F.Cu", "In2.Cu"),
        ("core", ViaKind::Buried, "In1.Cu", "In4.Cu"),
        ("laser_top", ViaKind::Micro, "F.Cu", "In1.Cu"),
        ("laser_bottom", ViaKind::Micro, "B.Cu", "In4.Cu"),
    ] {
        let span = ViaSpan { name: name.to_owned(), kind, from: uid(b, from), to: uid(b, to) };
        b.stack.add_span(span).unwrap();
    }
}

fn layers(kind: ViaKind, start: &str, end: &str) -> ViaLayers {
    ViaLayers { kind, start: LayerId::from_name(start).unwrap(), end: LayerId::from_name(end).unwrap() }
}

fn smd(name: &str) -> PadstackDef {
    let mut def = PadstackDef::pad(name, PadKind::Smd, PadShape::RoundRect { rratio: 0.25 }, (1_600_000, 900_000), None);
    def.mask_margin = Some(50_000);
    def.paste_margin = Some(-30_000);
    def
}

// req: REQ_LIB_032
#[test]
fn req_lib_032_padstack_shared_by_footprint_and_board() {
    let dir = TempDir::new("shared");
    let lib = PadstackLib::open(dir.0.join("padstacks"));
    lib.create(&smd("RR16x09")).unwrap();
    assert!(dir.0.join("padstacks/RR16x09.tpadstack").is_file(), "one text file per definition");
    assert_eq!(lib.list().unwrap(), ["RR16x09"]);
    assert!(matches!(lib.create(&smd("RR16x09")), Err(PadstackError::Exists(_))));
    let def = lib.load("RR16x09").unwrap();

    // A board pad takes the definition and records its name.
    let mut l = load(&dir.0, BOARD);
    let fp = l.board.footprints[0].clone();
    let pad = def.apply_to_footprint_pad(&fp, &fp.pads[0], &l.board).unwrap();
    let mut next = fp.clone();
    next.pads[0] = pad.clone();
    l.board.footprints[0] = next.clone();
    let back = reload(&dir.0, &l);
    let saved = &back.board.footprints[0].pads[0];
    assert_eq!(saved.padstack.library, "RR16x09");
    assert_eq!((saved.shape.clone(), saved.size), (def.shape.clone(), def.size));
    assert_eq!((saved.mask_margin, saved.mask_paste.paste_margin), (Some(50_000), Some(-30_000)));
    assert_eq!(saved.pos, fp.pads[0].pos);
    assert_eq!(back.board.footprints[0].pads[1].padstack.library, "", "the other pad is untouched");

    // The same definition in a footprint of a footprint library.
    let pretty = PrettyLibrary::open(dir.0.join("parts.pretty"));
    pretty.save("F", &next).unwrap();
    let footprint = PrettyLibrary::open(dir.0.join("parts.pretty")).load("F").unwrap();
    assert_eq!(footprint.pads[0].padstack.library, "RR16x09");
    assert_eq!(footprint.pads[0].size, def.size);

    // A pad on a back-side footprint stays on the back.
    let under = l.board.footprints[1].clone();
    let p = def.apply_to_footprint_pad(&under, &under.pads[0], &l.board).unwrap();
    assert_eq!((p.pos, p.angle, p.layers), (under.pads[0].pos, under.pads[0].angle, under.pads[0].layers));
    assert_eq!(p.padstack.library, "RR16x09");

    // A definition taken from the pad is the one that was applied.
    let taken = PadstackDef::from_pad("RR16x09", &next, &next.pads[0], &l.board).unwrap();
    assert_eq!(taken, def);
}

// req: REQ_LIB_032
#[test]
fn req_lib_032_project_overrides_global() {
    let dir = TempDir::new("scopes");
    let libs = PadstackLibs::new(Some(dir.0.join("project")), Some(dir.0.join("global")));
    let via = |d: i64| PadstackDef::via("V", layers(ViaKind::Through, "F.Cu", "B.Cu"), d, 200_000);
    libs.library(PadstackScope::Global).unwrap().save(&via(600_000)).unwrap();
    assert_eq!(libs.resolve("V").unwrap(), (PadstackScope::Global, via(600_000)));

    libs.library(PadstackScope::Project).unwrap().save(&via(500_000)).unwrap();
    assert_eq!(libs.resolve("V").unwrap(), (PadstackScope::Project, via(500_000)));
    assert_eq!(libs.list().unwrap(), [(PadstackScope::Project, "V".to_owned(), false), (PadstackScope::Global, "V".to_owned(), true)]);

    libs.library(PadstackScope::Project).unwrap().delete("V", Disposal::Permanent).unwrap();
    assert_eq!(libs.resolve("V").unwrap(), (PadstackScope::Global, via(600_000)));
    assert!(matches!(libs.resolve("W"), Err(PadstackError::NotFound(_))));
    assert!(matches!(libs.resolve("../V"), Err(PadstackError::InvalidName(_))));
    assert!(PadstackLibs::new(None, None).library(PadstackScope::Project).is_err());
}

// req: REQ_LIB_037
#[test]
fn req_lib_037_blind_buried_micro_with_start_end_layers() {
    let dir = TempDir::new("spans");
    let lib = PadstackLib::open(dir.0.join("padstacks"));
    let mut l = load(&dir.0, BOARD);
    add_spans(&mut l.board);

    let wanted = [
        ("blind", ViaKind::Blind, "F.Cu", "In2.Cu"),
        ("buried", ViaKind::Buried, "In1.Cu", "In4.Cu"),
        ("micro", ViaKind::Micro, "F.Cu", "In1.Cu"),
        ("micro_bottom", ViaKind::Micro, "B.Cu", "In4.Cu"),
    ];
    for (i, (name, kind, start, end)) in wanted.iter().enumerate() {
        lib.create(&PadstackDef::via(name, layers(*kind, start, end), 450_000, 150_000)).unwrap();
        let def = lib.load(name).unwrap();
        assert_eq!(def.kind, PadstackKind::Via(layers(*kind, start, end)));
        let mut via = l.board.vias[i].clone();
        def.apply_to_via(&mut via, &l.board).unwrap();
        l.board.vias[i] = via;
    }
    let back = reload(&dir.0, &l);
    let got: Vec<(String, String, String)> = back.board.vias.iter().map(|v| (v.padstack.library.clone(), v.layers.0.name(), v.layers.1.name())).collect();
    let expect = [("blind", "F.Cu", "In2.Cu"), ("buried", "In1.Cu", "In4.Cu"), ("micro", "F.Cu", "In1.Cu"), ("micro_bottom", "In4.Cu", "B.Cu")];
    assert_eq!(got, expect.map(|(a, b, c)| (a.to_owned(), b.to_owned(), c.to_owned())), "layers are kept top to bottom");
    assert!(back.board.vias.iter().all(|v| (v.size, v.drill) == (450_000, 150_000)));
    assert_eq!(PadstackDef::from_via("blind", &back.board.vias[0], &back.board).unwrap(), lib.load("blind").unwrap());

    // A span the stack does not allow is refused, naming those it does, and changes nothing.
    let refused = [layers(ViaKind::Blind, "F.Cu", "In3.Cu"), layers(ViaKind::Blind, "F.Cu", "In1.Cu"), layers(ViaKind::Buried, "In2.Cu", "In3.Cu")];
    for span in refused {
        let mut via = l.orig.vias[0].clone();
        let err = PadstackDef::via("no", span, 450_000, 150_000).apply_to_via(&mut via, &l.board).unwrap_err().to_string();
        assert!(err.contains("not allowed by the layer stack"), "{err}");
        for name in ["thru (F.Cu..B.Cu, through)", "blind13 (F.Cu..In2.Cu, blind)", "laser_bottom (B.Cu..In4.Cu, micro)"] {
            assert!(err.contains(name), "{err}");
        }
        assert_eq!(via, l.orig.vias[0]);
    }

    // Without a span list a stack allows through vias only.
    let plain = load(&dir.0, BOARD);
    let mut via = plain.board.vias[0].clone();
    let err = lib.load("blind").unwrap().apply_to_via(&mut via, &plain.board).unwrap_err().to_string();
    assert!(err.ends_with("allowed spans: through (F.Cu..B.Cu, through)"), "{err}");
    PadstackDef::via("t", layers(ViaKind::Through, "F.Cu", "B.Cu"), 450_000, 150_000).apply_to_via(&mut via, &plain.board).unwrap();

    // Layers that no stack could join with that type are refused when the definition is made.
    for bad in [layers(ViaKind::Buried, "F.Cu", "In2.Cu"), layers(ViaKind::Through, "F.Cu", "In2.Cu"), layers(ViaKind::Micro, "In1.Cu", "In2.Cu"), layers(ViaKind::Blind, "F.Cu", "F.Cu")] {
        assert!(lib.save(&PadstackDef::via("bad", bad, 450_000, 150_000)).is_err(), "{bad:?}");
    }
}

// req: REQ_LIB_038
#[test]
fn req_lib_038_slotted_micro_via_hole_oval_and_rectangular() {
    let dir = TempDir::new("slots");
    let lib = PadstackLib::open(dir.0.join("padstacks"));
    let mut l = load(&dir.0, BOARD);
    add_spans(&mut l.board);
    let micro = layers(ViaKind::Micro, "F.Cu", "In1.Cu");
    let oval = HoleSlot { shape: SlotShape::Oval, length: 300_000, width: 100_000, rotation: 0.0 };
    let rect = HoleSlot { shape: SlotShape::Rect, length: 250_000, width: 120_000, rotation: 90.0 };
    for (i, (name, slot)) in [("oval", oval), ("rect", rect)].into_iter().enumerate() {
        let mut def = PadstackDef::via(name, micro, 500_000, 100_000);
        def.set_slot(slot);
        lib.create(&def).unwrap();
        let mut via = l.board.vias[i].clone();
        lib.load(name).unwrap().apply_to_via(&mut via, &l.board).unwrap();
        l.board.vias[i] = via;
    }
    // A commit carrying them keeps the name and the slot on the wire and in the journal.
    let op = ticad_core::Op::Replace(ticad_model::Item::Via(l.board.vias[1].clone()));
    let bytes = ticad_core::ops_codec::encode_op(&op).unwrap();
    assert_eq!(ticad_core::ops_codec::decode_op(&bytes).unwrap(), op);

    let back = reload(&dir.0, &l);
    assert_eq!(back.board.vias[0].padstack.slot, Some(oval));
    assert_eq!(back.board.vias[1].padstack.slot, Some(rect));
    assert_eq!((back.board.vias[0].drill, back.board.vias[1].drill), (100_000, 120_000), "the drill is the slot's width");

    // The drill output has them as slots, cut by a tool of the slot's width along its length.
    let table = DrillTable::from_board(&back.board, 0);
    let slot_of = |shape| {
        let tool = table.tools.iter().find(|t| t.shape == shape).unwrap_or_else(|| panic!("no {shape:?} tool"));
        assert_eq!(tool.hits.len(), 1);
        (tool.finished_size, tool.hits[0].slot.unwrap())
    };
    let (v1, v2) = (back.board.vias[0].pos, back.board.vias[1].pos);
    assert_eq!(slot_of(HoleShape::Slot), (100_000, (v1 - Point::new(100_000, 0), v1 + Point::new(100_000, 0))));
    let half = Point::new(65_000, 0).rotated(90.0);
    assert_eq!(slot_of(HoleShape::RectSlot), (120_000, (v2 - half, v2 + half)));

    // Only a micro via may have a slot, and the slot must lie inside the pad.
    let refused = |layers, slot| {
        let mut def = PadstackDef::via("bad", layers, 500_000, 100_000);
        def.set_slot(slot);
        lib.save(&def).unwrap_err().to_string()
    };
    assert!(refused(layers(ViaKind::Blind, "F.Cu", "In2.Cu"), oval).contains("only a micro via"));
    assert!(refused(micro, HoleSlot { length: MM / 2, ..oval }).contains("inside the pad"));
    assert!(refused(micro, HoleSlot { length: 90_000, ..oval }).contains("at least the width"));
    // 0.45 x 0.3 fits a 0.5 pad with round ends but its corners do not.
    assert!(refused(micro, HoleSlot { shape: SlotShape::Rect, length: 450_000, width: 300_000, rotation: 0.0 }).contains("inside the pad"));
    assert!(!lib.contains("bad"));
}

#[test]
fn padstack_file_round_trips() {
    let dir = TempDir::new("file");
    let lib = PadstackLib::open(dir.0.join("padstacks"));
    let drill = DrillDef { size: (800_000, 1_200_000), offset: Point::new(100_000, -50_000), tolerance: Some((50_000, 30_000)) };
    let mut pad = PadstackDef::pad("All fields", PadKind::ThruHole, PadShape::ChamferedRect { rratio: 0.1, chamfer_ratio: 0.2, corners: 5 }, (2 * MM, 3 * MM), Some(drill));
    let circle = |d| LayerShape { shape: PadShape::Circle, size: (d, d) };
    pad.padstack.mode = PadstackMode::Custom;
    pad.padstack.layers = vec![
        (LayerId::F_CU, LayerShape { shape: PadShape::RoundRect { rratio: 0.15 }, size: (2 * MM, 2 * MM) }),
        (LayerId::inner(1), LayerShape { shape: PadShape::Trapezoid { delta: Point::new(100_000, 0) }, size: (MM, MM) }),
        (LayerId::B_CU, LayerShape { shape: PadShape::RoundRectAbs { radius: 100_000 }, size: (2 * MM, MM) }),
    ];
    pad.padstack.extra = vec![(LayerId::inner(1), LayerExtra { anti_pad: Some(circle(3 * MM)), thermal: Some(circle(2 * MM)), keepout: Some(circle(4 * MM)) })];
    pad.padstack.post_machining = vec![PostMachining { face: Face::Top, mode: PostMachiningMode::Countersink, size: 2 * MM, depth: 300_000, angle: 90.0 }];
    pad.padstack.back_drill.bottom = Some(ticad_model::padstack::BackDrillCut { stop: ticad_model::padstack::BackDrillStop::Stub(200_000), size: 1_500_000 });
    pad.padstack.protection.top = Some(SideProtection { covered: true, plugged: true, ..Default::default() });
    pad.padstack.protection.bottom = Some(SideProtection::default());
    pad.backdrill_to = vec![(Face::Top, 1_400_000, LayerId::inner(2))];
    pad.mask_margin = Some(50_000);
    pad.paste_margin = Some(-25_000);
    pad.paste_ratio = Some(-0.1);
    pad.thermal_gap = Some(250_000);
    pad.thermal_bridge_width = Some(300_000);

    let mut via = PadstackDef::via("uv", layers(ViaKind::Micro, "B.Cu", "In4.Cu"), 500_000, 100_000);
    via.set_slot(HoleSlot { shape: SlotShape::Rect, length: 200_000, width: 100_000, rotation: 22.5 });

    for def in [&pad, &via] {
        assert_eq!(&PadstackDef::from_text(&def.to_text()).unwrap(), def, "{}", def.to_text());
        lib.save(def).unwrap();
        assert_eq!(&lib.load(&def.name).unwrap(), def);
        assert_eq!(PadstackDef::from_text(&def.to_text()).unwrap().to_text(), def.to_text());
    }
    assert_eq!(lib.list().unwrap(), ["All fields", "uv"]);

    // A file that cannot be read in full is an error, not a definition with a part missing.
    let unknown = via.to_text().replace("(slot", "(sloth");
    assert!(PadstackDef::from_text(&unknown).unwrap_err().to_string().contains("sloth"));
    assert!(PadstackDef::from_text(&via.to_text().replace("(version 1)", "(version 2)")).is_err());
    assert!(PadstackDef::from_text("(footprint)").is_err());
}
