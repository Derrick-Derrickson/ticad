//! T1.038: the layer stack as a model.
//!
//! Saves go through the real path (`Session::save`) and a fresh load. Not here: the materials
//! library, impedance profiles and the stackup editor (later tasks and stages).

use std::path::{Path, PathBuf};
use ticad_core::session::Session;
use ticad_model::stack::{Roughness, RoughnessModel, StackKind};
use ticad_model::*;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user "Top Silk"))
	(setup
		(stackup
			(layer "F.SilkS" (type "Top Silk Screen") (color "White"))
			(layer "F.Paste" (type "Top Solder Paste"))
			(layer "F.Mask" (type "Top Solder Mask") (color "Green") (thickness 0.01) (material "Epoxy") (epsilon_r 3.3) (loss_tangent 0.025))
			(layer "F.Cu" (type "copper") (thickness 0.035))
			(layer "dielectric 1" (type "core") (thickness 0.5) (material "FR4") (epsilon_r 4.5) (loss_tangent 0.02) addsublayer (thickness 0.5) (material "PR1080") (epsilon_r 3.96) (loss_tangent 0))
			(layer "B.Cu" (type "copper") (thickness 0.035))
			(layer "B.Mask" (type "Bottom Solder Mask") (color "Blue") (thickness 0.01))
			(layer "B.Paste" (type "Bottom Solder Paste"))
			(layer "B.SilkS" (type "Bottom Silk Screen") (color "White"))
			(copper_finish "ENIG")
			(dielectric_constraints yes)
			(castellated_pads yes)
		)
		(pad_to_mask_clearance 0)
	)
	(net 0 "")
)
"#;

const PLAIN: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.2))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal))
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
)
"#;

/// A directory for one test's board, removed when the guard drops (also on panic).
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("ticad-stack-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Tmp(d)
    }
    fn board(&self) -> PathBuf {
        self.0.join("b.kicad_pcb")
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn open(name: &str, text: &str) -> (Session, PathBuf, Tmp) {
    let dir = Tmp::new(name);
    let p = dir.board();
    std::fs::write(&p, text).unwrap();
    (Session::open(&p).unwrap(), p, dir)
}

fn reload(s: &mut Session, p: &Path) -> Board {
    s.save(Some(p)).unwrap();
    Session::open(p).unwrap().board
}

/// A corpus board with a stackup; the corpus is not in git, so a worktree finds it in the
/// checkout that holds it.
fn corpus_board() -> PathBuf {
    let rel = "corpus/boards/jetson-agx-thor-baseboard/jetson-agx-thor-baseboard.kicad_pcb";
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors().map(|a| a.join(rel)).find(|p| p.exists()).expect("corpus board missing: run scripts/make-corpus.sh")
}

// req: REQ_BRD_032
#[test]
fn req_brd_032_stack_layers_with_material_properties() {
    let (mut s, p, _dir) = open("032", BOARD);
    {
        let st = &s.board.stack;
        let kinds: Vec<_> = st.layers.iter().map(|l| l.kind).collect();
        assert_eq!(
            kinds,
            [StackKind::Silkscreen, StackKind::Paste, StackKind::SolderMask, StackKind::Copper, StackKind::Dielectric, StackKind::Copper, StackKind::SolderMask, StackKind::Paste, StackKind::Silkscreen]
        );
        let m = st.layer("F.Mask").unwrap();
        assert_eq!((m.slab.thickness, m.slab.material.as_str(), m.slab.color.as_str()), (10_000, "Epoxy", "Green"));
        assert_eq!((m.slab.epsilon_r, m.slab.loss_tangent), (Some(3.3), Some(0.025)));
        let d = st.layer("dielectric 1").unwrap();
        assert_eq!((d.sub_type.as_str(), d.slab.thickness, d.slab.material.as_str()), ("core", 500_000, "FR4"));
        assert_eq!((d.slab.epsilon_r, d.slab.loss_tangent), (Some(4.5), Some(0.02)));
        assert_eq!((d.sublayers.len(), d.sublayers[0].material.as_str(), d.sublayers[0].epsilon_r, d.sublayers[0].loss_tangent), (1, "PR1080", Some(3.96), Some(0.0)));
        assert_eq!(st.layer("B.Mask").unwrap().slab.color, "Blue");
        assert_eq!(st.copper_finish, "ENIG");
        assert!(st.dielectric_constraints);
    }
    {
        let st = &mut s.board.stack;
        let d = st.layer_mut("dielectric 1").unwrap();
        d.slab.material = "Rogers 4350B".into();
        d.slab.epsilon_r = Some(3.66);
        d.slab.loss_tangent = Some(0.0037);
        d.slab.thickness = 300_000;
        d.sublayers.clear();
        st.layer_mut("F.Mask").unwrap().slab.color = "Red".into();
        st.layer_mut("F.Mask").unwrap().slab.thickness = 20_000;
        st.copper_finish = "HASL".into();
    }
    let b = reload(&mut s, &p);
    let d = b.stack.layer("dielectric 1").unwrap();
    assert_eq!((d.slab.material.as_str(), d.slab.epsilon_r, d.slab.loss_tangent, d.slab.thickness), ("Rogers 4350B", Some(3.66), Some(0.0037), 300_000));
    assert!(d.sublayers.is_empty());
    let m = b.stack.layer("F.Mask").unwrap();
    assert_eq!((m.slab.color.as_str(), m.slab.thickness), ("Red", 20_000));
    assert_eq!(b.stack.copper_finish, "HASL");
    assert_eq!(b.stack, s.board.stack);
    // What this task does not model survives the rewrite.
    assert!(std::fs::read_to_string(&p).unwrap().contains("(castellated_pads yes)"));

    // A finish layer has no KiCad node and lives in the extension property.
    let st = &mut s.board.stack;
    let mut f = ticad_model::stack::StackLayer::new("ENIG gold", StackKind::SurfaceFinish, 80);
    f.slab.material = "Au".into();
    f.slab.color = "Gold".into();
    f.slab.epsilon_r = Some(5.5);
    f.slab.loss_tangent = Some(0.001);
    f.slab.thickness_locked = true;
    st.layers.insert(4, f);
    // Silkscreen and paste layers carry material properties too.
    let silk = st.layer_mut("F.SilkS").unwrap();
    silk.slab.material = "Epoxy ink".into();
    silk.slab.epsilon_r = Some(3.7);
    silk.slab.loss_tangent = Some(0.03);
    silk.slab.thickness = 15_000;
    let paste = st.layer_mut("B.Paste").unwrap();
    paste.slab.material = "SAC305".into();
    paste.slab.epsilon_r = Some(1.0);
    paste.slab.loss_tangent = Some(0.0);
    let b = reload(&mut s, &p);
    assert_eq!(b.stack, s.board.stack);
    assert_eq!(b.stack.layers[4].kind, StackKind::SurfaceFinish);
    let f = &b.stack.layers[4].slab;
    assert_eq!((f.epsilon_r, f.loss_tangent, f.thickness_locked), (Some(5.5), Some(0.001), true));
    let silk = &b.stack.layer("F.SilkS").unwrap().slab;
    assert_eq!((silk.material.as_str(), silk.epsilon_r, silk.loss_tangent, silk.thickness), ("Epoxy ink", Some(3.7), Some(0.03), 15_000));
    let paste = &b.stack.layer("B.Paste").unwrap().slab;
    assert_eq!((paste.material.as_str(), paste.epsilon_r, paste.loss_tangent), ("SAC305", Some(1.0), Some(0.0)));
}

// req: REQ_BRD_032
#[test]
fn req_brd_032_corpus_stackup_edit_and_reload() {
    let src = corpus_board();
    let dir = Tmp::new("032c");
    let p = dir.board();
    std::fs::copy(src, &p).unwrap();
    let mut s = Session::open(&p).unwrap();
    let before = s.board.stack.clone();
    assert!(before.layers.iter().filter(|l| l.kind == StackKind::Dielectric).count() >= 3);
    for l in before.layers.iter().filter(|l| l.kind == StackKind::Dielectric) {
        assert!(!l.slab.material.is_empty() && l.slab.epsilon_r.is_some() && l.slab.loss_tangent.is_some() && l.slab.thickness > 0, "{}", l.name);
    }
    assert!(before.layers.iter().any(|l| l.kind == StackKind::SolderMask && !l.slab.color.is_empty()));
    let d = s.board.stack.layers.iter_mut().find(|l| l.kind == StackKind::Dielectric).unwrap();
    d.slab.epsilon_r = Some(3.5);
    d.slab.loss_tangent = Some(0.004);
    d.slab.color = "Yellow".into();
    let b = reload(&mut s, &p);
    assert_eq!(b.stack, s.board.stack);
    assert_ne!(b.stack, before);
}

// req: REQ_BRD_048
#[test]
fn req_brd_048_copper_weight_roughness_and_plating() {
    let (mut s, p, _dir) = open("048", BOARD);
    // Weight is derived from the thickness until set: 35 um is 1 oz.
    let w = s.board.stack.layer("F.Cu").unwrap().weight_oz();
    assert!((w - 1.0).abs() < 0.01, "{w}");
    assert_eq!(s.board.stack.via_plating, 25_000);
    {
        let st = &mut s.board.stack;
        let f = st.layer_mut("F.Cu").unwrap();
        f.weight = Some(2.0);
        f.roughness = Roughness { model: RoughnessModel::Huray, factor: 2.9 };
        let b = st.layer_mut("B.Cu").unwrap();
        b.roughness = Roughness { model: RoughnessModel::Hammerstad, factor: 0.0003 };
        st.via_plating = 20_000;
    }
    let b = reload(&mut s, &p);
    let f = b.stack.layer("F.Cu").unwrap();
    assert_eq!(f.weight, Some(2.0));
    assert_eq!(f.weight_oz(), 2.0);
    assert_eq!(f.roughness, Roughness { model: RoughnessModel::Huray, factor: 2.9 });
    assert_eq!(b.stack.layer("B.Cu").unwrap().roughness, Roughness { model: RoughnessModel::Hammerstad, factor: 0.0003 });
    assert_eq!(b.stack.layer("B.Cu").unwrap().weight, None);
    assert_eq!(b.stack.via_plating, 20_000);
    // The plating and roughness are not KiCad nodes: they sit in one extension property.
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains("ticad:stack"));
    assert!(!text.contains("roughness\n"));
}

// infrastructure, no requirement (T1.038)
#[test]
fn stack_node_unchanged_saves_byte_identical() {
    for (name, text) in [("same-a", BOARD), ("same-b", PLAIN)] {
        let (mut s, p, _dir) = open(name, text);
        s.save(Some(&p)).unwrap();
        let first = std::fs::read_to_string(&p).unwrap();
        let (mut s2, _, _dir) = open(&format!("{name}2"), &first);
        assert_eq!(s2.to_kicad_string(), first, "{name}");
        s2.save(Some(&p)).unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), first);
        if name == "same-b" {
            // No stackup node: the default stack is derived, never written.
            assert!(!first.contains("(stackup"));
            assert!(!first.contains("ticad:stack"));
        }
    }
    let src = corpus_board();
    let (s, p, _dir) = open("same-c", &std::fs::read_to_string(src).unwrap());
    let text = std::fs::read_to_string(&p).unwrap();
    assert_eq!(s.to_kicad_string(), text);
}

// infrastructure, no requirement (T1.038)
#[test]
fn stack_total_thickness_is_derived() {
    let (mut s, p, _dir) = open("total", BOARD);
    // Copper 2 x 0.035, dielectric 0.5 + 0.5 sublayer, mask 2 x 0.01; silk and paste excluded.
    assert_eq!(s.board.thickness(), 70_000 + 1_000_000 + 20_000);
    s.board.stack.layer_mut("dielectric 1").unwrap().slab.thickness = 400_000;
    assert_eq!(s.board.thickness(), 70_000 + 900_000 + 20_000);
    let b = reload(&mut s, &p);
    assert_eq!(b.thickness(), 990_000);
    assert!(std::fs::read_to_string(&p).unwrap().contains("(thickness 0.99)"));

    // A board without a stackup gets a default stack that makes up its general thickness.
    let (s, _, _dir) = open("total-plain", PLAIN);
    assert_eq!(s.board.thickness(), 1_200_000);
    assert_eq!(s.board.stack.layers.iter().filter(|l| l.kind == StackKind::Copper).count(), 2);

    // The setting resizes the first dielectric, and undo restores it.
    let (mut s, _, _dir) = open("total-set", PLAIN);
    let n = s.board.stack.layers.len();
    let set = ticad_core::ops::Op::SetSetting { path: "board.thickness".into(), value: ticad_model::reflect::Value::Length(1_600_000) };
    s.apply(vec![set]).unwrap();
    assert_eq!(s.board.thickness(), 1_600_000);
    assert_eq!(s.board.stack.layers.len(), n);
    assert!(s.undo());
    assert_eq!(s.board.thickness(), 1_200_000);
}

// infrastructure, no requirement (T1.038)
#[test]
fn board_thickness_undo_keeps_sublayers() {
    let (mut s, _, _dir) = open("undo-sub", BOARD);
    let orig = s.board.stack.clone();
    let set = ticad_core::ops::Op::SetSetting { path: "board.thickness".into(), value: ticad_model::reflect::Value::Length(1_600_000) };
    s.apply(vec![set]).unwrap();
    assert_eq!(s.board.thickness(), 1_600_000);
    assert_eq!(s.board.stack.layer("dielectric 1").unwrap().sublayers.len(), 1);
    assert!(s.undo());
    assert_eq!(s.board.stack, orig);
    // Below the rest of the stack, and with a locked dielectric: refused, nothing changes.
    let low = ticad_core::ops::Op::SetSetting { path: "board.thickness".into(), value: ticad_model::reflect::Value::Length(100_000) };
    assert!(s.apply(vec![low]).is_err());
    s.board.stack.layer_mut("dielectric 1").unwrap().slab.thickness_locked = true;
    let locked = ticad_core::ops::Op::SetSetting { path: "board.thickness".into(), value: ticad_model::reflect::Value::Length(1_600_000) };
    assert!(s.apply(vec![locked]).is_err());
}

// infrastructure, no requirement (T1.038)
#[test]
fn default_stack_thin_board_keeps_general_thickness() {
    let text = PLAIN.replace("(thickness 1.2)", "(thickness 0.05)");
    let (s, _, _dir) = open("thin", &text);
    assert_eq!(s.board.thickness(), 50_000);
}

// req: REQ_BRD_046
#[test]
fn req_brd_046_cavity_height_round_trips_in_board_stack() {
    let four = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (1 "In1.Cu" signal) (2 "In2.Cu" signal) (31 "B.Cu" signal))
	(setup
		(stackup
			(layer "F.Cu" (type "copper") (thickness 0.035))
			(layer "dielectric 1" (type "core") (thickness 0.5))
			(layer "In1.Cu" (type "copper") (thickness 0.035))
			(layer "dielectric 2" (type "prepreg") (thickness 0.5))
			(layer "In2.Cu" (type "copper") (thickness 0.035))
			(layer "dielectric 3" (type "core") (thickness 0.5))
			(layer "B.Cu" (type "copper") (thickness 0.035))
		)
	)
	(net 0 "")
)"#;
    let (mut s, p, _dir) = open("cavity-rt", four);
    s.board.stack.layer_mut("In1.Cu").unwrap().cavity_height = Some(1_250_000);
    s.board.stack.layer_mut("In2.Cu").unwrap().cavity_height = Some(750_000);
    let b = reload(&mut s, &p);
    assert_eq!(b.stack.layer("In1.Cu").unwrap().cavity_height, Some(1_250_000));
    assert_eq!(b.stack.layer("In2.Cu").unwrap().cavity_height, Some(750_000));
    assert_eq!(b.stack.layer("F.Cu").unwrap().cavity_height, None);
}
