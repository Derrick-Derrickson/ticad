//! Via protection per side (tenting, covering, plugging, filling, capping), its solder mask
//! output, and the fabrication and assembly test point marks of pads and vias.

use ticad_core::save::update_tree;
use ticad_fab::gerber_layer;
use ticad_model::padstack::{IpcType, Protection, SideProtection, TestPoint, TestPointKind};
use ticad_model::read::board_from_tree;
use ticad_model::{Board, LayerId};
use ticad_sexpr::{parse, to_kicad_string, FormatMode};

const HEAD: &str = r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "A") (net 2 "B")
"#;

const VIA: &str = r#"(via (at 5 5) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "v1"))"#;

fn board(body: &str) -> Board {
    let src = format!("{HEAD}{body})\n");
    board_from_tree(&parse(&src).unwrap(), None).unwrap()
}

fn via_board() -> Board {
    board(VIA)
}

/// Flashes in a Gerber file (each flash is one `D03*` line).
fn flashes(gerber: &str) -> usize {
    gerber.lines().filter(|l| l.ends_with("D03*")).count()
}

fn open() -> SideProtection {
    SideProtection { open: true, ..Default::default() }
}

fn tented() -> SideProtection {
    SideProtection::default()
}

fn set_via_protection(b: &mut Board, p: Protection) {
    b.vias.iter_mut().next().unwrap().padstack.protection = p;
}

#[test]
fn via_protection_per_side_and_in_mask_output() {
    let mut b = via_board();
    // Unset and no rule: tented on both sides, so no mask opening.
    assert_eq!(flashes(&gerber_layer(&b, LayerId::F_MASK, "f")), 0);
    assert_eq!(flashes(&gerber_layer(&b, LayerId::B_MASK, "b")), 0);

    // Tented on top and open on the bottom: an opening on the bottom mask only.
    set_via_protection(&mut b, Protection { top: Some(tented()), bottom: Some(open()) });
    assert_eq!(flashes(&gerber_layer(&b, LayerId::F_MASK, "f")), 0);
    assert_eq!(flashes(&gerber_layer(&b, LayerId::B_MASK, "b")), 1);
    assert_eq!(flashes(&gerber_layer(&b, LayerId::F_CU, "f")), 1, "copper is unchanged");

    // The reverse: open on top only.
    set_via_protection(&mut b, Protection { top: Some(open()), bottom: Some(tented()) });
    assert_eq!(flashes(&gerber_layer(&b, LayerId::F_MASK, "f")), 1);
    assert_eq!(flashes(&gerber_layer(&b, LayerId::B_MASK, "b")), 0);

    // A buried via that does not reach the bottom copper has no bottom opening.
    b.vias.iter_mut().next().unwrap().layers = (LayerId::F_CU, LayerId::inner(1));
    set_via_protection(&mut b, Protection { top: Some(tented()), bottom: Some(open()) });
    assert_eq!(flashes(&gerber_layer(&b, LayerId::B_MASK, "b")), 0);
}

#[test]
fn via_mask_follows_rule_when_unset_and_padstack_wins_when_set() {
    let mut b = via_board();
    b.custom_rules = r#"(rule "via open" (condition "A.NetName == 'A'") (constraint via_tenting (value open)))"#.to_owned();
    assert_eq!(flashes(&gerber_layer(&b, LayerId::F_MASK, "f")), 1, "the rule opens an unset via");
    assert_eq!(flashes(&gerber_layer(&b, LayerId::B_MASK, "b")), 1);

    // A padstack value on the bottom decides that side, whatever the rule says.
    set_via_protection(&mut b, Protection { top: None, bottom: Some(tented()) });
    assert_eq!(flashes(&gerber_layer(&b, LayerId::B_MASK, "b")), 0);
    assert_eq!(flashes(&gerber_layer(&b, LayerId::F_MASK, "f")), 1, "an unset top side follows the rule");
}

#[test]
fn every_ipc_4761_type_round_trips() {
    let protections: Vec<Protection> = IpcType::ALL.iter().map(|t| t.protection()).collect();
    for (i, p) in protections.iter().enumerate() {
        assert!(!protections[..i].contains(p), "IPC-4761 types have distinct protections");
    }
    let orig = via_board();
    let src = format!("{HEAD}{VIA})\n");
    for t in IpcType::ALL {
        let mut b = orig.clone();
        set_via_protection(&mut b, t.protection());
        let tree = update_tree(&parse(&src).unwrap(), &orig, &b);
        let text = to_kicad_string(&tree, FormatMode::Normal);
        let reread = board_from_tree(&parse(&text).unwrap(), None).unwrap();
        assert_eq!(reread.vias[0].padstack.protection, t.protection(), "{t:?} survives write and reload");
    }
}

// req: REQ_LIB_019
#[test]
fn req_lib_019_fabrication_and_assembly_test_point_on_a_side() {
    const PAD_FP: &str = r#"(footprint "F" (layer "F.Cu") (at 0 0) (uuid "f1")
  (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu") (uuid "p1")))"#;
    let orig = board(&format!("{PAD_FP}{VIA}"));
    let src = format!("{HEAD}{PAD_FP}{VIA})\n");
    let mut b = orig.clone();
    b.footprints[0].pads[0].padstack.test_point = Some(TestPoint { kind: TestPointKind::Fabrication, layer: LayerId::F_CU });
    b.vias[0].padstack.test_point = Some(TestPoint { kind: TestPointKind::Assembly, layer: LayerId::B_CU });
    b.footprints[0].pads[0].padstack.protection = Protection { top: Some(open()), bottom: None };
    let tree = update_tree(&parse(&src).unwrap(), &orig, &b);
    let text = to_kicad_string(&tree, FormatMode::Normal);
    let re = board_from_tree(&parse(&text).unwrap(), None).unwrap();

    let pad = &re.footprints[0].pads[0];
    assert_eq!(pad.test_point(), Some(TestPoint { kind: TestPointKind::Fabrication, layer: LayerId::F_CU }));
    assert_eq!(re.vias[0].padstack.test_point, Some(TestPoint { kind: TestPointKind::Assembly, layer: LayerId::B_CU }));
    assert_eq!(pad.padstack.protection, Protection { top: Some(open()), bottom: None }, "an unset side stays unset");
    assert!(orig.footprints[0].pads[0].test_point().is_none(), "a pad is not a test point until marked");
}
