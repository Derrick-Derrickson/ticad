//! Padstack update from library and report (T3.148).

use std::collections::HashSet;
use std::path::PathBuf;
use ticad_lib::padstack_update::{update_padstacks, UpdateReport, UpdateScope};
use ticad_lib::{DrillDef, PadstackDef, PadstackLibs, PadstackScope, ViaLayers};
use ticad_model::board::{PadKind, PadShape};
use ticad_model::layer::LayerId;
use ticad_model::padstack::{Dependent, HoleSlot, LayerShape, PadstackMode, SideProtection, SlotShape};
use ticad_model::stack::{ViaKind, ViaSpan};
use ticad_model::{Board, Pad, Via};
use ticad_sexpr::Sexpr;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let dir = std::env::temp_dir().join(format!("ticad_padstack_update_{}_{tag}", std::process::id()));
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

/// A two-pad footprint on the front, a one-pad footprint on the back, and three vias.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal)
    (1 "F.Mask" user) (3 "B.Mask" user) (13 "F.Paste" user) (15 "B.Paste" user) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "A")
  (footprint "L:F" (layer "F.Cu") (at 5 5) (uuid "f1") (property "Reference" "R1" (at 0 0) (layer "F.SilkS"))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "A") (uuid "p1"))
    (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "p2")))
  (footprint "L:F" (layer "B.Cu") (at 15 5) (uuid "f2") (property "Reference" "R2" (at 0 0) (layer "B.SilkS"))
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "B.Cu" "B.Paste" "B.Mask") (uuid "p3")))
  (via (at 10 10) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "v1"))
  (via (at 12 10) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "v2"))
  (via (at 14 10) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "v3"))
)
"#;

struct Project {
    dir: TempDir,
    board: Board,
    orig: Board,
    tree: Sexpr,
    libs: PadstackLibs,
}

fn project(tag: &str) -> Project {
    let dir = TempDir::new(tag);
    let file = dir.0.join("board.kicad_pcb");
    std::fs::write(&file, BOARD).unwrap();
    let (board, tree) = ticad_model::load(&file).unwrap();
    let libs = PadstackLibs::new(Some(dir.0.join("project")), Some(dir.0.join("global")));
    Project { dir, orig: board.clone(), board, tree, libs }
}

impl Project {
    fn save(&self, scope: PadstackScope, def: &PadstackDef) {
        self.libs.library(scope).unwrap().save(def).unwrap();
    }

    fn pad(&self, uuid: &str) -> Pad {
        self.board.footprints.iter().flat_map(|f| f.pads.iter()).find(|p| p.uuid == uuid).unwrap().clone()
    }

    fn via(&self, uuid: &str) -> Via {
        self.board.vias.iter().find(|v| v.uuid == uuid).unwrap().clone()
    }

    fn edit_pad(&mut self, uuid: &str, f: impl FnOnce(&mut Pad)) {
        let mut pad = self.pad(uuid);
        f(&mut pad);
        ticad_core::ops::apply(&mut self.board, ticad_core::Op::Replace(ticad_model::Item::Pad(pad))).unwrap();
    }

    fn edit_via(&mut self, uuid: &str, f: impl FnOnce(&mut Via)) {
        let mut via = self.via(uuid);
        f(&mut via);
        ticad_core::ops::apply(&mut self.board, ticad_core::Op::Replace(ticad_model::Item::Via(via))).unwrap();
    }

    /// Put the library definition `name` on a pad or via, as `padstack.apply` does.
    fn place(&mut self, name: &str, uuid: &str) {
        let (_, def) = self.libs.resolve(name).unwrap();
        if self.board.vias.iter().any(|v| v.uuid == uuid) {
            let mut via = self.via(uuid);
            def.apply_to_via(&mut via, &self.board).unwrap();
            self.edit_via(uuid, |v| *v = via);
        } else {
            let fp = self.board.footprints.iter().find(|f| f.pads.iter().any(|p| p.uuid == uuid)).unwrap().clone();
            let pad = def.apply_to_footprint_pad(&fp, &self.pad(uuid), &self.board).unwrap();
            self.edit_pad(uuid, |p| *p = pad);
        }
    }

    /// Run the update and apply its commit.
    fn update(&mut self, scope: &UpdateScope, keep: bool) -> UpdateReport {
        let (ops, report) = update_padstacks(&self.board, &self.libs, scope, keep);
        for op in ops {
            ticad_core::ops::apply(&mut self.board, op).unwrap();
        }
        report
    }

    /// The number of operations an update would make.
    fn pending(&self, keep: bool) -> usize {
        update_padstacks(&self.board, &self.libs, &UpdateScope::Board, keep).0.len()
    }

    /// Save the board and read it again.
    fn reload(&mut self) {
        let tree = ticad_core::save::update_tree(&self.tree, &self.orig, &self.board);
        let file = self.dir.0.join("board.kicad_pcb");
        std::fs::write(&file, ticad_sexpr::to_kicad_string(&tree, ticad_sexpr::FormatMode::Normal)).unwrap();
        let (board, tree) = ticad_model::load(&file).unwrap();
        (self.orig, self.board, self.tree) = (board.clone(), board, tree);
    }
}

fn smd(name: &str, w: i64, h: i64) -> PadstackDef {
    PadstackDef::pad(name, PadKind::Smd, PadShape::Rect, (w, h), None)
}

fn via_def(name: &str, size: i64, drill: i64) -> PadstackDef {
    PadstackDef::via(name, ViaLayers { kind: ViaKind::Through, start: LayerId::F_CU, end: LayerId::B_CU }, size, drill)
}

fn items(report: &UpdateReport, name: &str) -> Vec<String> {
    report.changed.iter().find(|c| c.name == name).map_or_else(Vec::new, |c| c.items.iter().map(|i| i.item.clone()).collect())
}

// req: REQ_LIB_033
#[test]
fn req_lib_033_pads_and_vias_follow_library_definition() {
    let mut p = project("follow");
    p.save(PadstackScope::Project, &smd("P", 1_200_000, 800_000));
    p.save(PadstackScope::Global, &via_def("V", 600_000, 300_000));
    for uuid in ["p1", "p3"] {
        p.place("P", uuid);
    }
    for uuid in ["v1", "v2"] {
        p.place("V", uuid);
    }
    assert_eq!((p.pending(true), p.pending(false)), (0, 0), "a freshly applied padstack needs no update");
    p.reload();
    assert_eq!((p.pending(true), p.pending(false)), (0, 0), "nor does one read back from the file");
    // The record of what was given travels with the operations too.
    let op = ticad_core::Op::Replace(ticad_model::Item::Pad(p.pad("p1")));
    assert!(!p.pad("p1").padstack.applied.is_empty());
    assert_eq!(ticad_core::ops_codec::decode_op(&ticad_core::ops_codec::encode_op(&op).unwrap()).unwrap(), op);

    let mut pad = smd("P", 1_600_000, 900_000);
    pad.shape = PadShape::RoundRect { rratio: 0.25 };
    p.save(PadstackScope::Project, &pad);
    p.save(PadstackScope::Global, &via_def("V", 800_000, 400_000));
    let untouched = (p.pad("p2"), p.via("v3"));
    let old = (p.pad("p1"), p.pad("p3"), [p.via("v1"), p.via("v2")]);

    // Only the items in scope are updated; a footprint stands for its pads.
    let mut some = p.board.clone();
    let (ops, _) = update_padstacks(&p.board, &p.libs, &UpdateScope::Items(HashSet::from(["f2".to_owned(), "v2".to_owned()])), true);
    assert_eq!(ops.len(), 2);
    for op in ops {
        ticad_core::ops::apply(&mut some, op).unwrap();
    }
    assert_eq!(some.footprints[0].pads[0], old.0);
    assert_eq!(some.footprints[1].pads[0].size, (1_600_000, 900_000));

    p.update(&UpdateScope::Board, true);
    for (uuid, before) in [("p1", &old.0), ("p3", &old.1)] {
        let now = p.pad(uuid);
        assert_eq!((now.shape.clone(), now.size), (pad.shape.clone(), pad.size), "{uuid}");
        assert_eq!((now.pos, now.angle, now.layers, now.net), (before.pos, before.angle, before.layers, before.net), "{uuid}");
        assert_eq!(now.padstack.library, "P");
    }
    for before in &old.2 {
        let now = p.via(&before.uuid);
        assert_eq!((now.size, now.drill, now.padstack.library.as_str()), (800_000, 400_000, "V"), "{}", before.uuid);
        assert_eq!((now.pos, now.net, now.layers), (before.pos, before.net, before.layers), "{}", before.uuid);
    }
    assert_eq!((p.pad("p2"), p.via("v3")), untouched, "items that record no padstack are left alone");
    assert_eq!(p.pending(true), 0, "the update is complete");
    p.reload();
    assert_eq!(p.pending(true), 0);
}

// req: REQ_LIB_033
#[test]
fn req_lib_033_keep_or_replace_local_overrides() {
    let mut p = project("overrides");
    let mut pad = smd("P", 1_200_000, 800_000);
    pad.mask_margin = Some(50_000);
    p.save(PadstackScope::Project, &pad);
    p.save(PadstackScope::Project, &via_def("V", 600_000, 300_000));
    p.place("P", "p1");
    p.place("P", "p2");
    p.place("V", "v1");
    let tented = Some(SideProtection { covered: true, ..Default::default() });
    p.edit_pad("p1", |x| {
        x.mask_margin = Some(200_000);
        x.thermal_bridge_width = Some(450_000);
    });
    p.edit_via("v1", |v| {
        v.drill_info.tolerance = Some((50_000, 20_000));
        v.padstack.protection.top = tented;
    });
    pad.size = (1_500_000, 800_000);
    pad.paste_margin = Some(-20_000);
    p.save(PadstackScope::Project, &pad);
    p.save(PadstackScope::Project, &via_def("V", 700_000, 300_000));

    let mut keep = project("overrides_keep");
    keep.board = p.board.clone();
    keep.libs = p.libs.clone();
    let report = keep.update(&UpdateScope::Board, true);
    let p1 = keep.pad("p1");
    assert_eq!((p1.size, p1.mask_margin, p1.thermal_bridge_width), ((1_500_000, 800_000), Some(200_000), Some(450_000)));
    assert_eq!(p1.mask_paste.paste_margin, Some(-20_000), "what was not overridden follows the library");
    assert_eq!(keep.pad("p2").mask_margin, Some(50_000));
    let v1 = keep.via("v1");
    assert_eq!((v1.size, v1.drill_info.tolerance, v1.padstack.protection.top), (700_000, Some((50_000, 20_000)), tented));
    let kept: Vec<(&str, Vec<&str>)> = report.kept.iter().map(|k| (k.item.as_str(), k.properties.clone())).collect();
    assert_eq!(kept, [("R1.1", vec!["Mask_Margin", "Thermal_Width"]), ("via v1", vec!["Drill_Tolerance", "Protection"])]);
    assert_eq!(keep.pending(true), 0);

    let report = p.update(&UpdateScope::Board, false);
    let p1 = p.pad("p1");
    assert_eq!((p1.size, p1.mask_margin, p1.thermal_bridge_width), ((1_500_000, 800_000), Some(50_000), None));
    let v1 = p.via("v1");
    assert_eq!((v1.size, v1.drill_info.tolerance, v1.padstack.protection.top), (700_000, None, None));
    assert!(report.kept.is_empty());
    assert_eq!(p.pending(false), 0);

    // A dimension that follows the library's expression is not an override; a number typed over
    // it is one, and an expression typed over it is kept and computed from the new size.
    pad.padstack.sizing.insert(Dependent::Mask, "size*0.1".to_owned());
    pad.resolve_sizing().unwrap();
    p.save(PadstackScope::Project, &pad);
    for uuid in ["p1", "p2", "p3"] {
        p.place("P", uuid);
    }
    p.edit_pad("p2", |x| {
        x.padstack.sizing.remove(&Dependent::Mask);
        x.mask_margin = Some(10_000);
    });
    p.edit_pad("p3", |x| {
        x.padstack.sizing.insert(Dependent::Mask, "size*0.5".to_owned());
        x.mask_margin = Some(400_000);
    });
    pad.size = (2_000_000, 1_000_000);
    pad.resolve_sizing().unwrap();
    p.save(PadstackScope::Project, &pad);
    p.update(&UpdateScope::Board, true);
    let margins: Vec<Option<i64>> = ["p1", "p2", "p3"].iter().map(|u| p.pad(u).mask_margin).collect();
    assert_eq!(margins, [Some(100_000), Some(10_000), Some(500_000)]);
    assert_eq!(p.pending(true), 0);
    p.update(&UpdateScope::Board, false);
    for uuid in ["p1", "p2", "p3"] {
        let now = p.pad(uuid);
        assert_eq!((now.mask_margin, now.padstack.sizing.get(&Dependent::Mask).map(String::as_str)), (Some(100_000), Some("size*0.1")), "{uuid}");
    }
}

// req: REQ_LIB_033
#[test]
fn req_lib_033_item_saved_back_to_the_library_keeps_following_it() {
    for keep in [true, false] {
        let mut p = project(if keep { "saved_back_keep" } else { "saved_back_replace" });
        p.save(PadstackScope::Project, &smd("P", 1_200_000, 800_000));
        p.save(PadstackScope::Project, &via_def("V", 600_000, 300_000));
        for uuid in ["p1", "p2"] {
            p.place("P", uuid);
        }
        for uuid in ["v1", "v2"] {
            p.place("V", uuid);
        }
        // One pad and one via are edited and their padstacks saved from them.
        p.edit_pad("p1", |x| x.size = (1_500_000, 800_000));
        p.edit_via("v1", |v| v.size = 700_000);
        p.save(PadstackScope::Project, &smd("P", 1_500_000, 800_000));
        p.save(PadstackScope::Project, &via_def("V", 700_000, 300_000));

        let (_, preview) = update_padstacks(&p.board, &p.libs, &UpdateScope::Board, keep);
        let report = p.update(&UpdateScope::Board, keep);
        assert_eq!(report, preview);
        assert_eq!((items(&report, "P"), items(&report, "V")), (vec!["R1.2".to_owned()], vec!["via v2".to_owned()]));
        let refreshed: Vec<&str> = report.refreshed.iter().map(|r| r.item.as_str()).collect();
        assert_eq!(refreshed, ["R1.1", "via v1"]);
        assert!(report.kept.is_empty(), "{report}");
        assert!(report.to_string().contains("library record updated, no property changes:\n\tR1.1 (P)\n\tvia v1 (V)"), "{report}");
        assert_eq!((p.pending(true), p.pending(false)), (0, 0));
        p.reload();
        assert_eq!((p.pending(true), p.pending(false)), (0, 0), "the new record is saved with the board");

        p.save(PadstackScope::Project, &smd("P", 1_800_000, 800_000));
        p.save(PadstackScope::Project, &via_def("V", 800_000, 300_000));
        let report = p.update(&UpdateScope::Board, true);
        assert!(report.kept.is_empty() && report.refreshed.is_empty(), "{report}");
        for uuid in ["p1", "p2"] {
            assert_eq!(p.pad(uuid).size, (1_800_000, 800_000), "{uuid}");
        }
        for uuid in ["v1", "v2"] {
            assert_eq!(p.via(uuid).size, 800_000, "{uuid}");
        }
    }
}

// req: REQ_LIB_033
#[test]
fn req_lib_033_record_only_change_is_reported_apart_from_kept_overrides() {
    let mut p = project("record_only");
    p.save(PadstackScope::Project, &smd("P", 1_200_000, 800_000));
    p.place("P", "p1");
    p.edit_pad("p1", |x| x.size = (1_500_000, 800_000));
    // The library changes only what the pad overrides.
    p.save(PadstackScope::Project, &smd("P", 1_800_000, 800_000));
    let report = p.update(&UpdateScope::Board, true);
    assert!(report.changed.is_empty());
    assert_eq!(report.to_string(), "kept local overrides:\n\tR1.1 (P): Size\nlibrary record updated, no property changes:\n\tR1.1 (P)");
    let report = p.update(&UpdateScope::Board, true);
    assert_eq!(report.to_string(), "nothing to update\nkept local overrides:\n\tR1.1 (P): Size");
    assert_eq!((p.pending(true), p.pad("p1").size), (0, (1_500_000, 800_000)));
}

// req: REQ_LIB_033
#[test]
fn req_lib_033_library_value_set_before_still_follows_when_keeping() {
    let mut p = project("unedited");
    let mut pad = smd("P", 1_200_000, 800_000);
    pad.mask_margin = Some(50_000);
    pad.paste_margin = Some(-10_000);
    pad.paste_ratio = Some(-0.05);
    pad.thermal_gap = Some(200_000);
    pad.thermal_bridge_width = Some(250_000);
    p.save(PadstackScope::Project, &pad);
    let mut via = via_def("V", 600_000, 300_000);
    via.drill.as_mut().unwrap().tolerance = Some((10_000, 10_000));
    via.padstack.protection.top = Some(SideProtection { covered: true, ..Default::default() });
    p.save(PadstackScope::Project, &via);
    p.place("P", "p1");
    p.place("P", "p3");
    p.place("V", "v1");
    p.reload();

    pad.mask_margin = Some(70_000);
    pad.paste_margin = None;
    pad.paste_ratio = Some(-0.1);
    pad.thermal_gap = Some(300_000);
    pad.thermal_bridge_width = Some(350_000);
    p.save(PadstackScope::Project, &pad);
    via.drill.as_mut().unwrap().tolerance = Some((20_000, 20_000));
    via.padstack.protection.top = Some(SideProtection { plugged: true, ..Default::default() });
    p.save(PadstackScope::Project, &via);

    let report = p.update(&UpdateScope::Board, true);
    assert!(report.kept.is_empty(), "{report}");
    for uuid in ["p1", "p3"] {
        let now = p.pad(uuid);
        assert_eq!((now.mask_margin, now.mask_paste.paste_margin, now.mask_paste.paste_ratio), (Some(70_000), None, Some(-0.1)), "{uuid}");
        assert_eq!((now.thermal_gap, now.thermal_bridge_width), (Some(300_000), Some(350_000)), "{uuid}");
    }
    let now = p.via("v1");
    assert_eq!((now.drill_info.tolerance, now.padstack.protection.top), (Some((20_000, 20_000)), via.padstack.protection.top));
}

// req: REQ_LIB_033
#[test]
fn req_lib_033_locally_changed_sizes_and_drills_are_kept() {
    let mut p = project("geometry");
    let mut pad = PadstackDef::pad("T", PadKind::ThruHole, PadShape::Circle, (1_600_000, 1_600_000), Some(DrillDef::round(800_000)));
    pad.padstack.mode = PadstackMode::FrontInnerBack;
    let inner = |size| LayerShape { shape: PadShape::Circle, size: (size, size) };
    pad.padstack.layers = vec![(LayerId::F_CU, inner(1_600_000)), (LayerId::inner(1), inner(1_400_000)), (LayerId::B_CU, inner(1_600_000))];
    p.save(PadstackScope::Project, &pad);
    p.save(PadstackScope::Project, &via_def("V", 600_000, 300_000));
    p.place("T", "p1");
    p.place("T", "p2");
    for uuid in ["v1", "v2", "v3"] {
        p.place("V", uuid);
    }
    p.edit_pad("p1", |x| {
        x.drill.as_mut().unwrap().size = (1_000_000, 1_000_000);
        x.padstack.layers.iter_mut().find(|l| l.0 == LayerId::B_CU).unwrap().1.size = (1_800_000, 1_800_000);
    });
    p.edit_via("v1", |v| v.size = 700_000);
    p.edit_via("v2", |v| v.drill = 400_000);
    p.edit_via("v3", |v| v.drill = 500_000);
    p.reload();

    pad.size = (1_700_000, 1_700_000);
    pad.drill = Some(DrillDef::round(900_000));
    pad.padstack.layers = vec![(LayerId::F_CU, inner(1_700_000)), (LayerId::inner(1), inner(1_500_000)), (LayerId::B_CU, inner(1_700_000))];
    p.save(PadstackScope::Project, &pad);
    p.save(PadstackScope::Project, &via_def("V", 500_000, 250_000));
    let report = p.update(&UpdateScope::Board, true);

    let now = p.pad("p1");
    assert_eq!((now.size.0, now.drill.unwrap().size.0), (1_700_000, 1_000_000));
    let layer = |x: &Pad, l| x.padstack.layer_shape(l).unwrap().size.0;
    let now = p.pad("p1");
    assert_eq!((layer(&now, LayerId::F_CU), layer(&now, LayerId::inner(1)), layer(&now, LayerId::B_CU)), (1_700_000, 1_500_000, 1_800_000));
    let now = p.pad("p2");
    assert_eq!((now.drill.clone().unwrap().size.0, layer(&now, LayerId::B_CU)), (900_000, 1_700_000));
    assert_eq!((p.via("v1").size, p.via("v1").drill), (700_000, 250_000));
    assert_eq!((p.via("v2").size, p.via("v2").drill), (500_000, 400_000));
    let kept: Vec<(&str, Vec<&str>)> = report.kept.iter().map(|k| (k.item.as_str(), k.properties.clone())).collect();
    assert_eq!(kept, [("R1.1", vec!["Drill", "Layer_Size"]), ("via v1", vec!["Size"]), ("via v2", vec!["Drill"])]);
    // A kept drill that no longer fits the library's pad is reported, and the via left alone.
    let skipped: Vec<&str> = report.skipped.iter().map(|s| s.item.as_str()).collect();
    assert_eq!(skipped, ["via v3"]);
    assert_eq!((p.via("v3").size, p.via("v3").drill), (600_000, 500_000));

    p.update(&UpdateScope::Board, false);
    assert_eq!(p.pad("p1").drill.unwrap().size.0, 900_000);
    assert_eq!(layer(&p.pad("p1"), LayerId::B_CU), 1_700_000);
    for uuid in ["v1", "v2", "v3"] {
        assert_eq!((p.via(uuid).size, p.via(uuid).drill), (500_000, 250_000), "{uuid}");
    }
}

// req: REQ_LIB_033
#[test]
fn req_lib_033_kept_diameter_too_small_for_library_slot_is_skipped() {
    let mut p = project("slot_reach");
    // A micro via needs an inner layer to end on.
    let layers = BOARD.replace(r#"(2 "B.Cu" signal)"#, r#"(4 "In1.Cu" signal) (6 "In2.Cu" signal) (2 "B.Cu" signal)"#);
    let file = p.dir.0.join("board.kicad_pcb");
    std::fs::write(&file, layers).unwrap();
    (p.board, p.tree) = ticad_model::load(&file).unwrap();
    let uid = |n: &str| p.board.stack.layer(n).unwrap().uid;
    let span = ViaSpan { name: "laser".to_owned(), kind: ViaKind::Micro, from: uid("F.Cu"), to: uid("In1.Cu") };
    p.board.stack.add_span(span).unwrap();

    let micro = ViaLayers { kind: ViaKind::Micro, start: LayerId::F_CU, end: LayerId::inner(1) };
    let slotted = |name: &str, shape, length| {
        let mut def = PadstackDef::via(name, micro, 600_000, 100_000);
        def.set_slot(HoleSlot { shape, length, width: 100_000, rotation: 0.0 });
        def
    };
    // The rectangle's length stays below the diameter; its corners do not.
    let cases = [("v1", "Oval", SlotShape::Oval, 500_000), ("v2", "Rect", SlotShape::Rect, 390_000)];
    for (uuid, name, shape, _) in cases {
        p.save(PadstackScope::Project, &slotted(name, shape, 300_000));
        p.place(name, uuid);
        p.edit_via(uuid, |v| v.size = 400_000);
    }
    for (_, name, shape, length) in cases {
        p.save(PadstackScope::Project, &slotted(name, shape, length));
    }
    let before = [p.via("v1"), p.via("v2")];

    let report = p.update(&UpdateScope::Board, true);
    let skipped: Vec<(&str, &str)> = report.skipped.iter().map(|s| (s.item.as_str(), s.reason.as_str())).collect();
    let reason = "the slot would not be inside the pad with the local overrides kept";
    assert_eq!(skipped, [("via v1", reason), ("via v2", reason)]);
    assert!(report.changed.is_empty() && report.kept.is_empty(), "{report}");
    assert_eq!([p.via("v1"), p.via("v2")], before);

    // Without the override the library's diameter holds the longer slot.
    p.update(&UpdateScope::Board, false);
    for (uuid, _, _, length) in cases {
        let now = p.via(uuid);
        assert_eq!((now.size, now.padstack.slot.map(|s| s.length)), (600_000, Some(length)), "{uuid}");
    }
}

// req: REQ_LIB_034
#[test]
fn req_lib_034_report_lists_each_changed_padstack_and_items() {
    let mut p = project("report");
    p.save(PadstackScope::Project, &smd("A", 1_200_000, 800_000));
    p.save(PadstackScope::Project, &smd("Same", 900_000, 900_000));
    p.save(PadstackScope::Global, &via_def("V", 600_000, 300_000));
    p.place("A", "p1");
    p.place("A", "p3");
    p.place("Same", "p2");
    p.place("V", "v1");
    p.place("V", "v2");
    let mut a = smd("A", 1_400_000, 800_000);
    a.mask_margin = Some(30_000);
    p.save(PadstackScope::Project, &a);
    p.save(PadstackScope::Global, &via_def("V", 600_000, 250_000));

    let (ops, report) = update_padstacks(&p.board, &p.libs, &UpdateScope::Board, true);
    assert_eq!(ops.len(), 4);
    let names: Vec<(&str, PadstackScope)> = report.changed.iter().map(|c| (c.name.as_str(), c.library)).collect();
    assert_eq!(names, [("A", PadstackScope::Project), ("V", PadstackScope::Global)], "an unchanged padstack is not listed");
    assert_eq!(items(&report, "A"), ["R1.1", "R2.1"]);
    assert_eq!(items(&report, "V"), ["via v1", "via v2"]);
    assert_eq!(report.changed[0].properties(), ["Size", "Mask_Margin"]);
    assert_eq!(report.changed[1].properties(), ["Drill"]);
    assert_eq!(report.changed[0].items[0].uuid, "p1");
    assert!(report.missing.is_empty() && report.skipped.is_empty());

    let text = report.to_string();
    for part in ["padstack A (project library): Size, Mask_Margin", "R1.1: Size, Mask_Margin", "R2.1: Size, Mask_Margin", "padstack V (global library): Drill", "via v2: Drill"] {
        assert!(text.contains(part), "{part} not in\n{text}");
    }
    assert!(!text.contains("Same") && !text.contains("R1.2"), "{text}");

    // Making the commit and asking again gives an empty report.
    p.update(&UpdateScope::Board, true);
    let report = p.update(&UpdateScope::Board, true);
    assert_eq!(report, UpdateReport::default());
    assert_eq!(report.to_string(), "no padstack differs from its library definition");
}

// req: REQ_LIB_034
#[test]
fn req_lib_034_missing_padstack_reported() {
    let mut p = project("missing");
    p.save(PadstackScope::Project, &smd("P", 1_200_000, 800_000));
    p.save(PadstackScope::Project, &via_def("V", 600_000, 300_000));
    p.save(PadstackScope::Global, &smd("G", 700_000, 700_000));
    p.place("P", "p1");
    p.place("G", "p2");
    p.place("V", "v1");
    p.edit_pad("p3", |x| x.padstack.library = "GONE".to_owned());
    p.edit_via("v2", |v| v.padstack.library = "GONE".to_owned());
    p.edit_via("v3", |v| v.padstack.library = "P".to_owned());
    p.libs.library(PadstackScope::Project).unwrap().delete("P", ticad_lib::Disposal::Permanent).unwrap();
    std::fs::write(p.dir.0.join("project/V.tpadstack"), "(padstack (version 9))").unwrap();
    let before = (p.pad("p1"), p.pad("p3"), p.via("v1"), p.via("v2"));

    let report = p.update(&UpdateScope::Board, false);
    let missing: Vec<(&str, Vec<String>)> = report.missing.iter().map(|m| (m.name.as_str(), m.items.clone())).collect();
    let expect = [("GONE", vec!["R2.1".to_owned(), "via v2".to_owned()]), ("P", vec!["R1.1".to_owned(), "via v3".to_owned()])];
    assert_eq!(missing, expect, "a name in the global library is found");
    assert_eq!((p.pad("p1"), p.pad("p3"), p.via("v1"), p.via("v2")), before);
    // A definition that cannot be read is reported with the reason, not passed over.
    let skipped: Vec<(&str, &str)> = report.skipped.iter().map(|s| (s.name.as_str(), s.item.as_str())).collect();
    assert_eq!(skipped, [("V", "via v1")]);
    assert!(report.skipped[0].reason.contains("version"), "{}", report.skipped[0].reason);
    assert!(report.changed.is_empty());
    let text = report.to_string();
    for part in ["not found in any padstack library:", "GONE: R2.1, via v2", "P: R1.1, via v3", "not updated:", "via v1 (V):"] {
        assert!(text.contains(part), "{part} not in\n{text}");
    }

    // A definition of the other kind is reported too.
    p.save(PadstackScope::Project, &smd("V", 500_000, 500_000));
    let report = p.update(&UpdateScope::Board, false);
    assert!(report.skipped[0].reason.contains("is for pads, not vias"), "{}", report.skipped[0].reason);
}
