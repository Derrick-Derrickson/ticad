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

// Pad form (KiCad 10): shape and size per layer, "Inner" for the shared inner entry.
const FRONT_INNER_BACK: &str = r#"(padstack (mode front_inner_back)
  (layer "F.Cu" (shape circle) (size 0.8 0.8))
  (layer "Inner" (shape circle) (size 0.4 0.4))
  (layer "B.Cu" (shape roundrect) (size 0.9 0.9) (roundrect_rratio 0.25)))"#;

// Via form as KiCad saves it: one size value, no shape, no F.Cu entry (falls back to the via).
const VIA_STACK: &str = r#"(padstack (mode front_inner_back)
  (layer "Inner" (size 0.4))
  (layer "B.Cu" (size 0.9)))"#;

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
    let again = ticad_model::padstack::Padstack::from_node(&p.padstack.to_node().unwrap(), &p.shape);
    assert_eq!(again, p.padstack);
    let written = ticad_sexpr::to_compact(&p.padstack.to_node().unwrap());
    assert!(written.contains(r#"(layer "Inner" (shape circle) (size 0.4 0.4))"#), "{written}");

    // custom: every layer on its own
    let b = pad_board(CUSTOM);
    let p = &b.footprints[0].pads[0];
    assert_eq!(p.padstack.mode, PadstackMode::Custom);
    assert_eq!(p.shape_on(LayerId::F_CU), &PadShape::Rect);
    assert_eq!(p.shape_on(LayerId::inner(1)), &PadShape::Circle);
    assert_eq!(p.shape_on(LayerId::B_CU), &PadShape::Oval);
    assert_eq!(p.size_on(LayerId::B_CU), (1_200_000, 800_000));
    let again = ticad_model::padstack::Padstack::from_node(&p.padstack.to_node().unwrap(), &p.shape);
    assert_eq!(again, p.padstack);

    // the via form: single size, no shape, Inner kept, F.Cu falls back to the via
    let b = board(&format!(r#"(via (at 1 1) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") {VIA_STACK} (net 1) (uuid "v1"))"#));
    let v = &b.vias[0];
    assert_eq!(v.padstack.mode, PadstackMode::FrontInnerBack);
    assert_eq!(v.size_on(LayerId::F_CU), 800_000);
    assert_eq!(v.size_on(LayerId::inner(1)), 400_000);
    assert_eq!(v.size_on(LayerId::inner(3)), 400_000);
    assert_eq!(v.size_on(LayerId::B_CU), 900_000);
    assert_eq!(v.shape_on(LayerId::B_CU), PadShape::Circle);
    assert_eq!(v.size(), 800_000);
    let written = ticad_sexpr::to_compact(&v.padstack.to_via_node().unwrap());
    assert_eq!(written, r#"(padstack (mode front_inner_back) (layer "Inner" (size 0.4)) (layer "B.Cu" (size 0.9)))"#);
    let again = ticad_model::padstack::Padstack::from_node(&parse(&written).unwrap(), &PadShape::Circle);
    assert_eq!(again, v.padstack);

    // a layer entry without a size falls back to the via's own size
    let b = board(r#"(via (at 1 1) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (padstack (mode front_inner_back) (layer "Inner")) (net 1) (uuid "v1"))"#);
    assert_eq!(b.vias[0].size_on(LayerId::inner(1)), 800_000);
}

// req: REQ_LIB_005
#[test]
fn req_lib_005_mode_without_layers_round_trips() {
    // A non-normal mode with no layer entries is still written, so the mode survives a save and reload.
    let b = pad_board("(padstack (mode front_inner_back))");
    let p = &b.footprints[0].pads[0];
    assert_eq!(p.padstack.mode, PadstackMode::FrontInnerBack);
    assert!(p.padstack.layers.is_empty());
    let node = p.padstack.to_node().expect("a non-normal mode is written");
    assert_eq!(ticad_sexpr::to_compact(&node), "(padstack (mode front_inner_back))");
    let again = ticad_model::padstack::Padstack::from_node(&node, &p.shape);
    assert_eq!(again, p.padstack);

    let b = board(r#"(via (at 1 1) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (padstack (mode custom)) (net 1) (uuid "v1"))"#);
    let v = &b.vias[0];
    assert_eq!(v.padstack.mode, PadstackMode::Custom);
    assert!(v.padstack.layers.is_empty());
    let node = v.padstack.to_via_node().expect("a non-normal mode is written");
    assert_eq!(ticad_sexpr::to_compact(&node), "(padstack (mode custom))");
    let again = ticad_model::padstack::Padstack::from_node(&node, &PadShape::Circle);
    assert_eq!(again, v.padstack);
}

const VIA_TEXT: &str =r#"(via (at 0 0) (size 0.8) (drill 0.3) (layers "F.Cu" "B.Cu") PADSTACK (net 1) (uuid "v1"))
  (segment (start -2 0.6) (end 2 0.6) (width 0.2) (layer "In1.Cu") (net 2) (uuid "t1"))"#;

fn inner_clearance_violations(stack: &str) -> usize {
    let mut b = board(&VIA_TEXT.replace("PADSTACK", stack));
    std::sync::Arc::make_mut(&mut b.rules).clearance = 200_000;
    let idx = ticad_geom::CopperIndex::build(&b);
    ticad_drc::copper_clearance(&b, &idx, &Default::default()).iter().filter(|v| v.kind == "clearance" && v.layer == Some(LayerId::inner(1))).count()
}

// req: REQ_RTE_104
#[test]
fn req_rte_104_via_pad_size_per_layer() {
    // Track edge at y = 0.5. A 0.8 inner pad (radius 0.4) leaves 0.1 < 0.2: violation.
    assert_eq!(inner_clearance_violations(""), 1);
    // A 0.4 inner pad (radius 0.2) leaves 0.3 >= 0.2: measured from the inner size, clean.
    assert_eq!(inner_clearance_violations(VIA_STACK), 0);
}

fn annular_violations(stack: &str) -> usize {
    let b = board(&format!(r#"(via (at 0 0) (size 0.8) (drill 0.3) (layers "F.Cu" "B.Cu") {stack} (net 1) (uuid "v1"))"#));
    let mut b = b;
    std::sync::Arc::make_mut(&mut b.rules).min_annular_ring = 150_000;
    ticad_drc::sizes(&b).iter().filter(|v| v.kind == "annular_width").count()
}

// req: REQ_RTE_104
#[test]
fn annular_ring_uses_smallest_layer() {
    // 0.8 on a 0.3 drill: ring 0.25. Inner 0.4: ring 0.05 < 0.15.
    assert_eq!(annular_violations(""), 0);
    assert_eq!(annular_violations(VIA_STACK), 1);
}

// req: REQ_RTE_104
#[test]
fn unused_layer_uses_layer_size() {
    // Under KiCad 10's hole-contact rule (T2.487), a conditionally flashed inner layer connects
    // only when a track overlaps the drill hole (r = 0.15 mm), not merely the outer annulus.
    // 1. Track ending 0.35 mm from centre (width 0.2 -> reaches 0.25 mm > 0.15 mm): not flashed.
    // 2. Track ending 0.20 mm from centre (width 0.2 -> reaches 0.10 mm < 0.15 mm): flashed, and
    //    its CopperIndex item uses the layer's padstack size (0.4 mm -> bbox half-width 0.2 mm)
    //    rather than the via's default size (0.8 mm -> bbox half-width 0.4 mm).
    let text = |start_x: &str, stack: &str| {
        format!(
            r#"(via (at 0 0) (size 0.8) (drill 0.3) (layers "F.Cu" "B.Cu") (remove_unused_layers yes) {stack} (net 1) (uuid "v1"))
  (segment (start {start_x} 0) (end 3 0) (width 0.2) (layer "In1.Cu") (net 1) (uuid "t1"))"#
        )
    };
    let in1_items = |start_x: &str, stack: &str| {
        let b = board(&text(start_x, stack));
        ticad_geom::CopperIndex::build(&b)
            .items
            .into_iter()
            .filter(|i| matches!(i.item, ticad_geom::ItemRef::Via(0)) && !i.hole_only && i.layers.contains(LayerId::inner(1)))
            .collect::<Vec<_>>()
    };
    assert_eq!(in1_items("0.35", "").len(), 0);
    assert_eq!(in1_items("0.35", VIA_STACK).len(), 0);

    let default_flashed = in1_items("0.2", "");
    assert_eq!(default_flashed.len(), 1);
    assert_eq!(default_flashed[0].bbox.max.x, 400_000);

    let stack_flashed = in1_items("0.2", VIA_STACK);
    assert_eq!(stack_flashed.len(), 1);
    assert_eq!(stack_flashed[0].bbox.max.x, 200_000);
}
