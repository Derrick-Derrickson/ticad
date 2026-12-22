//! Acceptance tests for WireBond model, ops, persistence and KiCad compatibility (T3.193, REQ_RUL_220).

use std::path::PathBuf;
use std::process::Command;

use ticad_core::ops::{ItemRef, Op};
use ticad_core::Session;
use ticad_model::wire_bond::{LoopProfile, WireBond};
use ticad_model::{Item, ItemKind, NetId, Point};

const PCB: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (36 "B.SilkS" user "B.Silkscreen") (37 "F.SilkS" user "F.Silkscreen") (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "SIG1")
  (net 2 "SIG2")
  (footprint "Lib:Die" (layer "F.Cu") (uuid "fp-die") (at 50 50)
    (property "Reference" "U1" (at 0 0) (layer "F.SilkS"))
    (property "Value" "DIE" (at 0 1) (layer "F.Fab"))
    (pad "1" smd rect (at -1 0) (size 0.2 0.2) (layers "F.Cu") (net 1 "SIG1") (uuid "die-pad-1"))
    (pad "2" smd rect (at 1 0) (size 0.2 0.2) (layers "F.Cu") (net 2 "SIG2") (uuid "die-pad-2")))
  (footprint "Lib:Finger" (layer "F.Cu") (uuid "fp-finger") (at 60 50)
    (property "Reference" "J1" (at 0 0) (layer "F.SilkS"))
    (property "Value" "FINGER" (at 0 1) (layer "F.Fab"))
    (pad "1" smd rect (at -1 0) (size 0.5 0.5) (layers "F.Cu") (net 1 "SIG1") (uuid "finger-pad-1"))
    (pad "2" smd rect (at 1 0) (size 0.5 0.5) (layers "F.Cu") (net 2 "SIG2") (uuid "finger-pad-2")))
)
"#;

struct TempDir {
    dir: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_wire_bond_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }
    fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn wire_bond_between_different_nets_refused() {
    let tmp = TempDir::new("diff_net");
    let path = tmp.file("board.kicad_pcb");
    std::fs::write(&path, PCB).unwrap();
    let mut s = Session::open(&path).unwrap();

    let bond = WireBond {
        uuid: "wb-bad".into(),
        die_pad: "die-pad-1".into(),
        finger_pad: "finger-pad-2".into(),
        diameter: 25_000,
        material: "gold".into(),
        loop_profile: LoopProfile::default(),
        net: NetId(1),
    };
    let err = s.apply(vec![Op::Add(Item::WireBond(bond))]).unwrap_err();
    assert!(!err.0.is_empty(), "expected refusal for mismatched nets");
    assert!(s.board.wire_bonds.is_empty(), "no wire bond should be added");
}

#[test]
fn wire_bond_follows_moved_footprint_and_is_removed_with_its_pad() {
    let tmp = TempDir::new("follow_remove");
    let path = tmp.file("board.kicad_pcb");
    std::fs::write(&path, PCB).unwrap();
    let mut s = Session::open(&path).unwrap();

    let bond = WireBond {
        uuid: "wb-1".into(),
        die_pad: "die-pad-1".into(),
        finger_pad: "finger-pad-1".into(),
        diameter: 25_000,
        material: "gold".into(),
        loop_profile: LoopProfile::default(),
        net: NetId(1),
    };
    s.apply(vec![Op::Add(Item::WireBond(bond))]).unwrap();
    assert_eq!(s.board.wire_bonds.len(), 1);

    // Move die footprint U1: the bond endpoints follow the pad positions via UUID.
    let new_pos = Point::mm(70.0, 80.0);
    s.apply(vec![Op::PlaceFootprint { reference: "U1".into(), pos: new_pos, angle: 0.0 }]).unwrap();
    let wb = s.board.wire_bonds.by_uuid("wb-1").and_then(|id| s.board.wire_bonds.get(id)).unwrap();
    let (p1, p2) = wb.endpoints(&s.board).expect("endpoints resolve after footprint move");
    assert_eq!(p1, Point::mm(69.0, 80.0));
    assert_eq!(p2, Point::mm(59.0, 50.0));

    // Removing the finger pad removes the wire bond too, and undo restores both.
    s.apply(vec![Op::Remove(ItemRef::new(ItemKind::Pad, "finger-pad-1"))]).unwrap();
    assert!(s.board.wire_bonds.is_empty(), "wire bond should be removed with its pad");

    assert!(s.undo());
    assert_eq!(s.board.wire_bonds.len(), 1, "undo should restore the wire bond with its pad");

    // Removing the die footprint also removes the wire bond, and undo restores both.
    s.apply(vec![Op::Remove(ItemRef::new(ItemKind::Footprint, "fp-die"))]).unwrap();
    assert!(s.board.wire_bonds.is_empty(), "wire bond should be removed with its footprint");

    assert!(s.undo());
    assert_eq!(s.board.wire_bonds.len(), 1, "undo should restore the wire bond with its footprint");
}

#[test]
fn board_with_wire_bonds_still_opens_in_kicad() {
    let Ok(ver) = Command::new("kicad-cli").arg("--version").output() else {
        eprintln!("kicad-cli not installed; skipping board_with_wire_bonds_still_opens_in_kicad");
        return;
    };
    if !ver.status.success() {
        eprintln!("kicad-cli unavailable; skipping board_with_wire_bonds_still_opens_in_kicad");
        return;
    }

    let tmp = TempDir::new("kicad_open");
    let path = tmp.file("board.kicad_pcb");
    std::fs::write(&path, PCB).unwrap();
    let mut s = Session::open(&path).unwrap();

    let bond = WireBond {
        uuid: "wb-kicad-1".into(),
        die_pad: "die-pad-1".into(),
        finger_pad: "finger-pad-1".into(),
        diameter: 30_000,
        material: "copper".into(),
        loop_profile: LoopProfile { kind: "low".into(), height: 120_000, points: vec![Point::mm(54.0, 50.0)] },
        net: NetId(1),
    };
    s.apply(vec![Op::Add(Item::WireBond(bond))]).unwrap();
    s.save(Some(&path)).unwrap();

    let out_json = tmp.file("drc.json");
    let status = Command::new("kicad-cli")
        .args(["pcb", "drc", "--format", "json", "--output"])
        .arg(&out_json)
        .arg(&path)
        .status()
        .expect("run kicad-cli");
    assert!(status.success(), "kicad-cli failed to open board with wire bonds");
    assert!(out_json.exists(), "kicad-cli did not produce DRC output");
}
