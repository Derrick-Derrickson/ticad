use ticad_model::padstack::PadstackMode;
use ticad_model::read::board_from_tree;
use ticad_model::{LayerId, PadShape};
use ticad_sexpr::parse;

const HEAD: &str = r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "A") (net 2 "B")
"#;

fn board(body: &str) -> ticad_model::Board {
    let src = format!("{HEAD}{body})\n");
    board_from_tree(&parse(&src).unwrap(), None).unwrap()
}

const FRONT_INNER_BACK: &str = r#"(padstack (mode front_inner_back)
  (layer "F.Cu" (shape circle) (size 0.8 0.8))
  (layer "In1.Cu" (shape circle) (size 0.4 0.4))
  (layer "B.Cu" (shape roundrect) (size 0.9 0.9) (roundrect_rratio 0.25)))"#;

const CUSTOM: &str = r#"(padstack (mode custom)
  (layer "F.Cu" (shape rect) (size 1 1))
  (layer "In1.Cu" (shape circle) (size 0.5 0.5))
  (layer "B.Cu" (shape oval) (size 1.2 0.8)))"#;

fn pad_board(stack: &str) -> ticad_model::Board {
    board(&format!(
        r#"(footprint "F" (layer "F.Cu") (at 0 0) (uuid "f1")
  (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu") {stack} (uuid "p1")))"#
    ))
}

// req: REQ_LIB_005
#[test]
fn req_lib_005_padstack_three_modes() {
    // normal: no node, own shape on every layer
    let b = pad_board("");
    let p = &b.footprints[0].pads[0];
    assert_eq!(p.padstack.mode, PadstackMode::Normal);
    for l in [LayerId::F_CU, LayerId::inner(1), LayerId::B_CU] {
        assert_eq!(p.size_on(l), (1_600_000, 1_600_000));
        assert_eq!(p.shape_on(l), &PadShape::Circle);
    }
    assert_eq!(p.size(), (1_600_000, 1_600_000));
    assert!(p.padstack.to_node().is_none());

    // front_inner_back: inner layers share one entry
    let b = pad_board(FRONT_INNER_BACK);
    let p = &b.footprints[0].pads[0];
    assert_eq!(p.padstack.mode, PadstackMode::FrontInnerBack);
    assert_eq!(p.size_on(LayerId::F_CU), (800_000, 800_000));
    assert_eq!(p.size_on(LayerId::inner(1)), (400_000, 400_000));
    assert_eq!(p.size_on(LayerId::inner(3)), (400_000, 400_000));
    assert_eq!(p.size_on(LayerId::B_CU), (900_000, 900_000));
    assert_eq!(p.shape_on(LayerId::B_CU), &PadShape::RoundRect { rratio: 0.25 });
    assert_eq!(p.shape_on(LayerId::F_CU), &PadShape::Circle);
    let again = ticad_model::padstack::Padstack::from_node(&p.padstack.to_node().unwrap());
    assert_eq!(again, p.padstack);

    // custom: every layer on its own
    let b = pad_board(CUSTOM);
    let p = &b.footprints[0].pads[0];
    assert_eq!(p.padstack.mode, PadstackMode::Custom);
    assert_eq!(p.shape_on(LayerId::F_CU), &PadShape::Rect);
    assert_eq!(p.shape_on(LayerId::inner(1)), &PadShape::Circle);
    assert_eq!(p.shape_on(LayerId::B_CU), &PadShape::Oval);
    assert_eq!(p.size_on(LayerId::B_CU), (1_200_000, 800_000));
    let again = ticad_model::padstack::Padstack::from_node(&p.padstack.to_node().unwrap());
    assert_eq!(again, p.padstack);

    // the same definition on a via
    let b = board(&format!(r#"(via (at 1 1) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") {FRONT_INNER_BACK} (net 1) (uuid "v1"))"#));
    let v = &b.vias[0];
    assert_eq!(v.size_on(LayerId::inner(1)), 400_000);
    assert_eq!(v.size_on(LayerId::B_CU), 900_000);
    assert_eq!(v.shape_on(LayerId::B_CU), PadShape::RoundRect { rratio: 0.25 });
    assert_eq!(v.size(), 800_000);
}

const VIA_TEXT: &str = r#"(via (at 0 0) (size 0.8) (drill 0.3) (layers "F.Cu" "B.Cu") PADSTACK (net 1) (uuid "v1"))
  (segment (start -2 0.6) (end 2 0.6) (width 0.2) (layer "In1.Cu") (net 2) (uuid "t1"))"#;

fn inner_clearance_violations(stack: &str) -> usize {
    let mut b = board(&VIA_TEXT.replace("PADSTACK", stack));
    b.rules.clearance = 200_000;
    let idx = ticad_geom::CopperIndex::build(&b);
    ticad_drc::copper_clearance(&b, &idx, &Default::default()).iter().filter(|v| v.kind == "clearance" && v.layer == Some(LayerId::inner(1))).count()
}

// req: REQ_RTE_104
#[test]
fn req_rte_104_via_pad_size_per_layer() {
    // Track edge at y = 0.5. A 0.8 inner pad (radius 0.4) leaves 0.1 < 0.2: violation.
    assert_eq!(inner_clearance_violations(""), 1);
    // A 0.4 inner pad (radius 0.2) leaves 0.3 >= 0.2: measured from the inner size, clean.
    assert_eq!(inner_clearance_violations(FRONT_INNER_BACK), 0);
}
