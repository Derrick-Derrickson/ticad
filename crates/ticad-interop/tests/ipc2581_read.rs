//! T4.070: the IPC-2581 reader and `import.stack` (REQ_LIB_177).

use std::path::{Path, PathBuf};
use std::process::Command;
use ticad_engine::Engine;
use ticad_interop::import::ipc2581::{read, Shape};
use ticad_interop::loss::LossKind;
use ticad_model::stack::{LayerStack, StackKind, StackLayer};

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad-ipc2581-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ipc2581").join(name)
}

fn board(dir: &Path, copper: usize) -> Engine {
    let mut e = Engine::new();
    e.new_board(&dir.join(format!("b{copper}.kicad_pcb")), copper, &[], None).unwrap();
    e
}

/// (name, kind, thickness nm, material, Dk, Df, weight) of one stack layer.
type Row = (String, StackKind, i64, String, Option<f64>, Option<f64>, Option<f64>);

fn rows(s: &LayerStack) -> Vec<Row> {
    s.layers
        .iter()
        .map(|l| (l.name.clone(), l.kind, l.slab.thickness, l.slab.material.clone(), l.slab.epsilon_r, l.slab.loss_tangent, l.weight))
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn row(name: &str, kind: StackKind, t: i64, material: &str, dk: Option<f64>, df: Option<f64>, weight: Option<f64>) -> Row {
    (name.into(), kind, t, material.into(), dk, df, weight)
}

/// Import `file` into a new board with `copper` layers; check the one commit and undo it.
fn import_and_undo(file: &str, copper: usize) -> (LayerStack, String) {
    let dir = Scratch::new(&format!("{file}-{copper}"));
    let mut e = board(&dir.0, copper);
    let before = e.board().unwrap().clone();
    let report = e.import_stack(&fixture(file)).unwrap();
    let after = e.board().unwrap().clone();
    assert_eq!(after.copper_stack().len(), 4);
    assert_eq!(ticad_model::integrity::check_integrity(&after).len(), 0);

    e.undo().unwrap();
    assert_eq!(e.board().unwrap().stack, before.stack, "one undo step restores the stack");
    assert_eq!(e.board().unwrap().layers, before.layers, "and the layer table");
    assert_eq!(e.undo().unwrap(), "nothing to undo", "the import was a single commit");

    // The stack survives a save and reload.
    e.redo().unwrap();
    let path = dir.0.join("saved.kicad_pcb");
    e.save(Some(&path)).unwrap();
    let mut again = Engine::new();
    again.open(&path).unwrap();
    assert_eq!(rows(&again.board().unwrap().stack), rows(&after.stack));
    (after.stack, report)
}

// req: REQ_LIB_177
#[test]
fn req_lib_177_layer_stack_import_from_ipc2581() {
    use StackKind::{Copper, Dielectric, Silkscreen, SolderMask, SurfaceFinish};

    // Another tool's file: inches, its own layer names, weights and a surface finish, onto a
    // two-layer board that gains two inner layers.
    let (stack, report) = import_and_undo("other_tool_revb.xml", 2);
    let (cu, core, pp) = ("CU-HTE", "370HR", "370HR 2116");
    assert_eq!(
        rows(&stack),
        vec![
            row("F.SilkS", Silkscreen, 0, "", None, None, None),
            row("F.Mask", SolderMask, 20_320, "LPI", Some(3.5), None, None),
            row("FINISH_TOP", SurfaceFinish, 102, "", None, None, None),
            row("F.Cu", Copper, 35_560, cu, None, None, Some(1.0)),
            row("dielectric 1", Dielectric, 200_660, pp, Some(4.04), Some(0.021), None),
            row("In1.Cu", Copper, 17_780, cu, None, None, Some(0.5)),
            row("dielectric 2", Dielectric, 990_600, core, Some(4.34), Some(0.018), None),
            row("In2.Cu", Copper, 17_780, cu, None, None, Some(0.5)),
            row("dielectric 3", Dielectric, 200_660, pp, Some(4.04), Some(0.021), None),
            row("B.Cu", Copper, 35_560, cu, None, None, Some(1.0)),
            row("B.Mask", SolderMask, 20_320, "LPI", Some(3.5), None, None),
        ]
    );
    let subtypes: Vec<&str> = stack.layers.iter().filter(|l| l.kind == Dielectric).map(|l| l.sub_type.as_str()).collect();
    assert_eq!(subtypes, ["prepreg", "core", "prepreg"]);
    assert!(report.contains("unknown element") && report.contains("VendorWidget"), "{report}");
    assert!(report.contains("mapped by position to In1.Cu"), "{report}");

    // A file laid out as KiCad writes it, onto a four-layer board and onto a six-layer one.
    for copper in [4, 6] {
        let (stack, _) = import_and_undo("kicad_style_revc.xml", copper);
        let m = "FR408-HR";
        assert_eq!(
            rows(&stack),
            vec![
                row("F.SilkS", Silkscreen, 0, "", None, None, None),
                row("F.Paste", StackKind::Paste, 0, "", None, None, None),
                row("F.Mask", SolderMask, 10_000, "", Some(3.3), Some(0.0), None),
                row("F.Cu", Copper, 35_000, "", None, None, None),
                row("dielectric 1", Dielectric, 100_000, m, Some(3.69), Some(0.0091), None),
                row("In1.Cu", Copper, 15_200, "", None, None, None),
                row("dielectric 2", Dielectric, 1_200_000, m, Some(3.65), Some(0.0092), None),
                row("In2.Cu", Copper, 15_200, "", None, None, None),
                row("dielectric 3", Dielectric, 100_000, m, Some(3.69), Some(0.0091), None),
                row("B.Cu", Copper, 35_000, "", None, None, None),
                row("B.Mask", SolderMask, 10_000, "", Some(3.3), Some(0.0), None),
                row("B.Paste", StackKind::Paste, 0, "", None, None, None),
                row("B.SilkS", Silkscreen, 0, "", None, None, None),
            ]
        );
        // The repeated dielectric entry is a sublayer, as KiCad stores it.
        let third = stack.layer("dielectric 3").unwrap();
        assert_eq!((third.sublayers.len(), third.thickness()), (1, 170_800));
        assert_eq!(stack.total_thickness(), 1_591_200);
    }
}

/// The dielectric and copper layers of `s`, the values KiCad's export carries for them.
fn electrical(s: &LayerStack) -> Vec<StackLayer> {
    s.layers.iter().filter(|l| matches!(l.kind, StackKind::Copper | StackKind::Dielectric)).cloned().collect()
}

/// A missing tool or corpus file fails the test. TICAD_NO_CORPUS=1 makes it a visible skip.
fn skip_or_fail(why: &str) {
    assert!(std::env::var_os("TICAD_NO_CORPUS").is_some(), "{why}: provide kicad-cli and the corpus, or set TICAD_NO_CORPUS=1 to skip");
    eprintln!("skipped: {why}");
}

// req: REQ_LIB_177
#[test]
fn req_lib_177_stack_from_a_kicad_cli_export_matches_the_board() {
    if Command::new("kicad-cli").arg("--version").output().is_err() {
        return skip_or_fail("kicad-cli is not installed");
    }
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/kit-dev-coldfire-xilinx_5213/kit-dev-coldfire-xilinx_5213.kicad_pcb");
    if !source.is_file() {
        return skip_or_fail("the corpus board is missing");
    }
    let dir = Scratch::new("kicad-cli");
    let pcb = dir.0.join("source.kicad_pcb");
    std::fs::write(&pcb, std::fs::read(&source).unwrap()).unwrap();
    let xml = dir.0.join("source.xml");
    let out = Command::new("kicad-cli").args(["pcb", "export", "ipc2581", "--output"]).arg(&xml).arg(&pcb).output().unwrap();
    assert!(out.status.success(), "kicad-cli: {}", String::from_utf8_lossy(&out.stderr));

    let mut original = Engine::new();
    original.open(&pcb).unwrap();
    let want = original.board().unwrap().stack.clone();
    let mut e = board(&dir.0, 2);
    let report = e.import_stack(&xml).unwrap();
    let got = &e.board().unwrap().stack;
    let (want, got) = (electrical(&want), electrical(got));
    assert_eq!(got.len(), want.len(), "{report}");
    for (g, w) in got.iter().zip(&want) {
        assert_eq!((&g.name, g.kind, g.thickness()), (&w.name, w.kind, w.thickness()), "{report}");
        if w.kind == StackKind::Dielectric {
            assert_eq!((&g.slab.material, g.slab.epsilon_r, g.slab.loss_tangent), (&w.slab.material, w.slab.epsilon_r, w.slab.loss_tangent), "{report}");
        }
    }
}

#[test]
fn ipc2581_reader_models_features_drills_components_and_nets() {
    let (doc, report) = read(&std::fs::read(fixture("other_tool_revb.xml")).unwrap()).unwrap();
    assert_eq!((doc.revision.as_str(), doc.step.as_str(), doc.layers.len()), ("B", "pcb", 12));
    assert_eq!(doc.layers[11].span, Some(("TOP".into(), "BOTTOM".into())));
    assert_eq!(doc.stack.as_ref().unwrap().overall_thickness, Some(1_584_960));
    let c = &doc.components[0];
    assert_eq!((c.refdes.as_str(), c.at, c.rotation), ("R1", (6_350_000, 12_700_000), 90.0));
    assert_eq!(doc.nets[0].pins, [("R1".to_string(), "1".to_string())]);
    assert_eq!(doc.features.len(), 2);
    assert_eq!(doc.features[0].shape, Some(Shape::Standard("C_900".into())));
    assert_eq!((doc.features[0].pad, doc.features[0].net.as_str()), (true, "GND"));
    assert!(matches!(&doc.features[1].shape, Some(Shape::Polyline { path, width: Some(150_000) }) if path.len() == 2));
    assert_eq!(doc.primitives["C_900"].lengths["diameter"], 900_000);
    assert_eq!((doc.drills[0].diameter, doc.drills[0].at), (304_800, (7_620_000, 10_160_000)));
    assert!(matches!(&doc.profile[0], Shape::Contour { outline, .. } if outline.len() == 4 && outline[3].arc.is_some()));
    assert!(report.entries().iter().any(|l| l.kind == LossKind::DroppedObject && l.item.contains("VendorWidget")));
}

#[test]
fn ipc2581_import_reads_bond_ply_and_clears_a_replaced_thickness_lock() {
    let dir = Scratch::new("bond-ply");
    let mut e = board(&dir.0, 2);
    let mut locked = e.board().unwrap().stack.clone();
    for l in locked.layers.iter_mut().filter(|l| l.name == "F.Cu" || l.name == "B.Cu") {
        l.slab.thickness = 35_000;
        l.slab.thickness_locked = true;
    }
    e.apply(vec![ticad_core::Op::SetBoardPart(ticad_core::ops::BoardPart::Stack(Box::new(locked)))]).unwrap();
    let xml = dir.0.join("bond.xml");
    let layer = |n: &str, t: &str| format!(r#"<StackupLayer layerOrGroupRef="{n}" thickness="{t}"/>"#);
    let stack = [layer("F.Cu", "0.035"), layer("BOND", "0.05"), layer("B.Cu", "0.07")].concat();
    std::fs::write(
        &xml,
        format!(
            r#"<IPC-2581 revision="C"><Ecad><CadHeader units="MILLIMETER"/><CadData><Layer name="BOND" layerFunction="DIELBONDPLY"/><Stackup>{stack}</Stackup></CadData></Ecad></IPC-2581>"#
        ),
    )
    .unwrap();
    let report = e.import_stack(&xml).unwrap();
    assert!(report.starts_with("Import report (ipc2581,"), "{report}");
    let s = &e.board().unwrap().stack;
    assert_eq!(s.layer("dielectric 1").unwrap().sub_type, "prepreg");
    assert!(s.layer("F.Cu").unwrap().slab.thickness_locked, "an unchanged thickness stays locked");
    assert!(!s.layer("B.Cu").unwrap().slab.thickness_locked);
    assert!(report.contains("thickness lock is cleared"), "{report}");
}

#[test]
fn ipc2581_import_refuses_to_remove_a_copper_layer_that_holds_items() {
    let dir = Scratch::new("refuse");
    let mut e = board(&dir.0, 4);
    let xml = dir.0.join("two.xml");
    let layer = |n: &str| format!(r#"<StackupLayer layerOrGroupRef="{n}" thickness="0.035"/>"#);
    std::fs::write(
        &xml,
        format!(r#"<IPC-2581 revision="C"><Ecad><CadHeader units="MILLIMETER"/><CadData><Stackup>{}{}{}</Stackup></CadData></Ecad></IPC-2581>"#, layer("F.Cu"), layer("DIELECTRIC_1"), layer("B.Cu")),
    )
    .unwrap();
    let b = e.board().unwrap();
    let inner = b.copper_stack()[1];
    let geom = ticad_model::board::TrackGeom::Segment { a: ticad_model::Point::new(0, 0), b: ticad_model::Point::new(1_000_000, 0) };
    let track = ticad_model::board::Track { geom, width: 200_000, layer: inner, net: Default::default(), locked: false, uuid: "00000000-0000-4000-8000-000000000001".into() };
    e.apply(vec![ticad_core::Op::Add(ticad_model::Item::Track(track))]).unwrap();
    let before = e.board().unwrap().stack.clone();
    let refused = e.import_stack(&xml).unwrap_err().0;
    assert!(refused.contains("2 copper layers") && refused.contains("In1.Cu"), "{refused}");
    assert!(refused.contains("stack.set_copper_count") && !refused.contains("move_to="), "{refused}");
    assert_eq!(e.board().unwrap().stack, before);
    e.undo().unwrap();
    e.import_stack(&xml).unwrap();
    assert_eq!(e.board().unwrap().copper_stack().len(), 2);
}

// req: REQ_LIB_177
#[test]
fn req_lib_177_bottom_up_stack_maps_by_side_and_losses_are_reported() {
    let dir = Scratch::new("bottom-up");
    let mut e = board(&dir.0, 2);
    let xml = dir.0.join("up.xml");
    let layer = |n: &str, t: &str| format!(r#"<StackupLayer layerOrGroupRef="{n}" thickness="{t}"/>"#);
    let stack = [layer("BOT", "0.07"), layer("CORE", "1.0"), layer("PP", "0.1"), layer("TOP", "0.035")].concat();
    std::fs::write(
        &xml,
        format!(
            r#"<IPC-2581 revision="C"><Ecad><CadHeader units="MILLIMETER"/><CadData><Layer name="TOP" layerFunction="SIGNAL" side="TOP"/><Layer name="CORE" layerFunction="DIELCORE"/><Layer name="PP" layerFunction="DIELPREG"/><Layer name="BOT" layerFunction="SIGNAL" side="BOTTOM"/><Stackup>{stack}</Stackup></CadData></Ecad></IPC-2581>"#
        ),
    )
    .unwrap();
    let report = e.import_stack(&xml).unwrap();
    let s = &e.board().unwrap().stack;
    let got: Vec<(&str, i64)> = s.layers.iter().map(|l| (l.name.as_str(), l.thickness())).collect();
    assert_eq!(got, [("F.Cu", 35_000), ("dielectric 1", 1_100_000), ("B.Cu", 70_000)]);
    assert!(report.contains("listed from the bottom up"), "{report}");
    assert!(report.contains("a sublayer of dielectric 1, which is prepreg"), "{report}");
    assert!(report.contains("board stack layer F.Mask"), "{report}");
}

#[test]
fn ipc2581_reader_never_panics_on_malformed_xml() {
    let good = std::fs::read(fixture("other_tool_revb.xml")).unwrap();
    // Truncations and single-byte damage at every part of a real file.
    for end in (0..good.len()).step_by(7) {
        let _ = read(&good[..end]);
    }
    for at in (0..good.len()).step_by(11) {
        for b in [b'<', b'>', b'"', b'&', b'/', b'-', b'9', 0, 0xff] {
            let mut bad = good.clone();
            bad[at] = b;
            let _ = read(&bad);
        }
    }
    let wrap = |body: &str| format!(r#"<IPC-2581 revision="C"><Ecad><CadHeader units="MILLIMETER"/><CadData><Stackup>{body}</Stackup></CadData></Ecad></IPC-2581>"#);
    let deep = "<a>".repeat(100_000);
    for bad in [
        String::new(),
        "<IPC-2581".into(),
        "</IPC-2581>".into(),
        "<a/><b/>".into(),
        deep,
        r#"<IPC-2581 revision="A"/>"#.into(),
        r#"<IPC-2581 revision="C"/>"#.into(),
        wrap(r#"<StackupLayer thickness="1e999999"/>"#),
        wrap(r#"<StackupLayer thickness="-1"/>"#),
        wrap(r#"<StackupLayer thickness="nan"/>"#),
        wrap(&"<StackupLayer/>".repeat(1_000)),
        wrap(r#"<StackupLayer layerOrGroupRef="&undeclared;"/>"#),
    ] {
        assert!(read(bad.as_bytes()).is_err(), "{:.80}", bad);
    }
    // No entity is declared or expanded: a document type declaration is refused outright.
    let bomb = r#"<?xml version="1.0"?><!DOCTYPE x [<!ENTITY a "aaaaaaaaaa"><!ENTITY b "&a;&a;&a;&a;">]><IPC-2581 revision="C" x="&b;"/>"#;
    let refused = read(bomb.as_bytes()).unwrap_err().0;
    assert!(refused.contains("document type"), "{refused}");
}
