//! T1.115: back-drill and counterbore/countersink post-machining on a padstack.

use ticad_model::padstack::{BackDrill, BackDrillSide, BackDrillStop, Face, Padstack, PostMachining, PostMachiningMode};
use ticad_model::read::board_from_tree;
use ticad_model::Board;
use ticad_sexpr::parse;

const MM: i64 = 1_000_000;

const HEAD: &str = r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "A")
"#;

// A thru-hole pad at (5, 5) mm and a via of net A at the same place.
const BODY: &str = r#"(footprint "F" (layer "F.Cu") (at 5 5) (uuid "f1")
  (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu") (uuid "p1")))
  (via (at 5 5) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "v1"))"#;

fn board() -> Board {
    board_from_tree(&parse(&format!("{HEAD}{BODY})\n")).unwrap(), None).unwrap()
}

/// `b` written over the original text of the board, then read again.
fn saved(orig: &Board, b: &Board) -> Board {
    let src = format!("{HEAD}{BODY})\n");
    let tree = ticad_core::save::update_tree(&parse(&src).unwrap(), orig, b);
    let text = ticad_sexpr::to_kicad_string(&tree, ticad_sexpr::FormatMode::Normal);
    board_from_tree(&parse(&text).unwrap(), None).unwrap()
}

/// The copper layers that keep the barrel of `ps` on `b`, by name, top to bottom.
fn span(ps: &Padstack, b: &Board) -> Vec<String> {
    ps.copper_span_after_backdrill(&b.stack).iter().map(|l| l.name()).collect()
}

// req: REQ_LIB_013
#[test]
fn req_lib_013_back_drill_from_either_side_to_layer_or_stub() {
    let orig = board();
    let stop = orig.stack.layer("In1.Cu").unwrap().uid;
    let all = ["F.Cu", "In1.Cu", "B.Cu"];
    let ps = orig.footprints[0].pads[0].padstack.clone();
    assert_eq!(span(&ps, &orig), all, "no back-drill keeps the whole barrel");

    let drill = |side, stop| Some(BackDrill { side, stop, size: 500_000 });
    let with = |bd: Option<BackDrill>| Padstack { back_drill: bd, ..ps.clone() };

    // From the top to the inner layer: the top half of the barrel goes, the stop layer keeps its copper.
    assert_eq!(span(&with(drill(BackDrillSide::Top, BackDrillStop::Layer(stop))), &orig), ["In1.Cu", "B.Cu"]);
    // From the bottom to the same layer.
    assert_eq!(span(&with(drill(BackDrillSide::Bottom, BackDrillStop::Layer(stop))), &orig), ["F.Cu", "In1.Cu"]);
    // From both sides: only the stop layer remains.
    assert_eq!(span(&with(drill(BackDrillSide::Both, BackDrillStop::Layer(stop))), &orig), ["In1.Cu"]);
    // A stub of 0.1 mm from the bottom face: the top 0.1 mm is kept, and the rest goes.
    assert_eq!(span(&with(drill(BackDrillSide::Bottom, BackDrillStop::Stub(100_000))), &orig), ["F.Cu"]);
    // A stub of 0.1 mm from the top: only the bottom copper, 0.1 mm from its face, remains.
    assert_eq!(span(&with(drill(BackDrillSide::Top, BackDrillStop::Stub(100_000))), &orig), ["B.Cu"]);

    // Definitions round-trip on a pad and on a via, with the stop layer found by identity.
    let mut b = orig.clone();
    b.footprints[0].pads[0].padstack.back_drill = drill(BackDrillSide::Top, BackDrillStop::Layer(stop));
    b.vias[0].padstack.back_drill = drill(BackDrillSide::Bottom, BackDrillStop::Stub(100_000));
    let back = saved(&orig, &b);
    assert_eq!(back.footprints[0].pads[0].padstack.back_drill, b.footprints[0].pads[0].padstack.back_drill);
    assert_eq!(back.vias[0].padstack.back_drill, b.vias[0].padstack.back_drill);
    assert_eq!(span(&back.footprints[0].pads[0].padstack, &back), ["In1.Cu", "B.Cu"]);
    assert_eq!(span(&back.vias[0].padstack, &back), ["F.Cu"]);
}

// req: REQ_LIB_014
#[test]
fn req_lib_014_counterbore_and_countersink_definition() {
    let orig = board();
    let mut b = orig.clone();
    let cb = PostMachining { face: Face::Top, mode: PostMachiningMode::Counterbore, size: 2 * MM, depth: MM, angle: 0.0 };
    let cs = PostMachining { face: Face::Bottom, mode: PostMachiningMode::Countersink, size: 1_200_000, depth: 500_000, angle: 90.0 };
    b.footprints[0].pads[0].padstack.post_machining = vec![cb.clone(), cs.clone()];
    b.vias[0].padstack.post_machining = vec![cs.clone()];

    let back = saved(&orig, &b);
    assert_eq!(back.footprints[0].pads[0].padstack.post_machining, vec![cb, cs.clone()]);
    assert_eq!(back.vias[0].padstack.post_machining, vec![cs]);
    // Post-machining is not a back-drill: the barrel is unchanged.
    assert!(back.footprints[0].pads[0].padstack.back_drill.is_none());
    assert_eq!(span(&back.footprints[0].pads[0].padstack, &back), ["F.Cu", "In1.Cu", "B.Cu"]);
}
