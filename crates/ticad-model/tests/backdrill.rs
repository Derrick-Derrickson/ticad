//! T1.115: back-drill and counterbore/countersink post-machining on a padstack.

use ticad_model::integrity::{check_integrity, Finding, Kind};
use ticad_model::padstack::{BackDrill, BackDrillCut, BackDrillStop, Face, Padstack, PostMachining, PostMachiningMode};
use ticad_model::read::board_from_tree;
use ticad_model::stack::StackKind;
use ticad_model::Board;
use ticad_sexpr::parse;

const MM: i64 = 1_000_000;

const HEAD: &str = r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "A")
"#;

// The same board with two inner layers, for stops that differ per side.
const HEAD_2_INNER: &str = r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (6 "In2.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "A")
"#;

// A thru-hole pad at (5, 5) mm (drill 0.8 mm) and a via of net A at the same place (drill 0.3 mm).
const BODY: &str = r#"(footprint "F" (layer "F.Cu") (at 5 5) (uuid "f1")
  (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu") (uuid "p1")))
  (via (at 5 5) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "v1"))"#;

fn board_of(head: &str, body: &str) -> Board {
    board_from_tree(&parse(&format!("{head}{body})\n")).unwrap(), None).unwrap()
}

fn board() -> Board {
    board_of(HEAD, BODY)
}

/// `b` written over the text `src` of its board, then read again.
fn saved_from(src: &str, orig: &Board, b: &Board) -> (String, Board) {
    let tree = ticad_core::save::update_tree(&parse(src).unwrap(), orig, b);
    let text = ticad_sexpr::to_kicad_string(&tree, ticad_sexpr::FormatMode::Normal);
    let back = board_from_tree(&parse(&text).unwrap(), None).unwrap();
    (text, back)
}

/// `b` written over the original text of the board, then read again.
fn saved(orig: &Board, b: &Board) -> Board {
    saved_from(&format!("{HEAD}{BODY})\n"), orig, b).1
}

/// The copper layers that keep the barrel of `ps` on `b`, by name, top to bottom.
fn span(ps: &Padstack, b: &Board) -> Vec<String> {
    ps.copper_span_after_backdrill(&b.stack).iter().map(|l| l.name()).collect()
}

fn cut(stop: BackDrillStop, size: i64) -> Option<BackDrillCut> {
    Some(BackDrillCut { stop, size })
}

fn layer_uid(b: &Board, name: &str) -> ticad_model::stack::LayerUid {
    b.stack.layer(name).unwrap().uid
}

/// The findings of `b` of the given kinds.
fn findings(b: &Board, kinds: &[Kind]) -> Vec<Finding> {
    check_integrity(b).into_iter().filter(|f| kinds.contains(&f.kind)).collect()
}

const DRILL_KINDS: [Kind; 2] = [Kind::BackDrillImpossible, Kind::PostMachiningImpossible];

// req: REQ_LIB_013
#[test]
fn req_lib_013_back_drill_from_either_side_to_layer_or_stub() {
    let orig = board();
    let stop = layer_uid(&orig, "In1.Cu");
    let all = ["F.Cu", "In1.Cu", "B.Cu"];
    let ps = orig.footprints[0].pads[0].padstack.clone();
    assert_eq!(span(&ps, &orig), all, "no back-drill keeps the whole barrel");

    // A 1.0 mm back-drill of the 0.8 mm pad hole (larger than the drill, as integrity requires).
    let with = |bd: BackDrill| Padstack { back_drill: bd, ..ps.clone() };
    let top = |stop| BackDrill { top: cut(stop, MM), bottom: None };
    let bottom = |stop| BackDrill { top: None, bottom: cut(stop, MM) };

    // From the top to the inner layer: the top half of the barrel goes, the stop layer keeps its copper.
    assert_eq!(span(&with(top(BackDrillStop::Layer(stop))), &orig), ["In1.Cu", "B.Cu"]);
    // From the bottom to the same layer.
    assert_eq!(span(&with(bottom(BackDrillStop::Layer(stop))), &orig), ["F.Cu", "In1.Cu"]);
    // From both faces to the same layer: only the stop layer remains.
    let both = BackDrill { top: cut(BackDrillStop::Layer(stop), MM), bottom: cut(BackDrillStop::Layer(stop), MM) };
    assert_eq!(span(&with(both), &orig), ["In1.Cu"]);
    // A stub of 0.1 mm from the bottom face (the copper beyond the drill end, at the top): the
    // top 0.1 mm is kept, and the rest goes.
    assert_eq!(span(&with(bottom(BackDrillStop::Stub(100_000))), &orig), ["F.Cu"]);
    // A stub of 0.1 mm from the top: only the bottom copper, 0.1 mm from its face, remains.
    assert_eq!(span(&with(top(BackDrillStop::Stub(100_000))), &orig), ["B.Cu"]);
    // Measured from the outer copper: the mask above F.Cu does not lengthen the stub.
    assert_eq!(span(&with(bottom(BackDrillStop::Stub(100_000))), &orig), ["F.Cu"]);

    // Definitions round-trip on a pad and on a via, with the stop layer found by identity. The
    // layer stop is a KiCad node; the stub is kept in the board extension.
    let mut b = orig.clone();
    b.footprints[0].pads[0].padstack.back_drill = top(BackDrillStop::Layer(stop));
    b.vias[0].padstack.back_drill = bottom(BackDrillStop::Stub(100_000));
    let (text, back) = saved_from(&format!("{HEAD}{BODY})\n"), &orig, &b);
    assert!(text.contains("(backdrill"), "a layer stop is written as a KiCad node");
    assert!(text.contains("padstack_drill"), "a stub is written in the extension");
    assert_eq!(back.footprints[0].pads[0].padstack.back_drill, b.footprints[0].pads[0].padstack.back_drill);
    assert_eq!(back.vias[0].padstack.back_drill, b.vias[0].padstack.back_drill);
    assert_eq!(span(&back.footprints[0].pads[0].padstack, &back), ["In1.Cu", "B.Cu"]);
    assert_eq!(span(&back.vias[0].padstack, &back), ["F.Cu"]);
    assert!(findings(&back, &DRILL_KINDS).is_empty(), "a valid back-drill has no finding");
}

// The KiCad 10 nodes are read as the padstack's back-drill and post-machining, and written back
// as nodes when the definition changes. KiCad names the last layer a back-drill cuts; ticad's
// stop is the layer next to it that keeps its copper.
#[test]
fn kicad_nodes_read_and_write_back_as_nodes() {
    let body = r#"(footprint "F" (layer "F.Cu") (at 5 5) (uuid "f1")
  (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu") (uuid "p1")
    (backdrill (size 1) (layers "F.Cu" "In1.Cu"))
    (front_post_machining counterbore (size 2) (depth 1))
    (back_post_machining countersink (size 1.2) (depth 0.5) (angle 90))))
  (via (at 5 5) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "v1")
    (backdrill (size 0.5) (layers "B.Cu" "In2.Cu")))"#;
    let src = format!("{HEAD_2_INNER}{body})\n");
    let orig = board_from_tree(&parse(&src).unwrap(), None).unwrap();
    let in1 = layer_uid(&orig, "In1.Cu");
    let in2 = layer_uid(&orig, "In2.Cu");

    let pad = &orig.footprints[0].pads[0].padstack;
    // The cut ends after In1, so In2 is the first layer kept.
    assert_eq!(pad.back_drill.top, cut(BackDrillStop::Layer(in2), MM));
    assert_eq!(pad.back_drill.bottom, None);
    let cb = PostMachining { face: Face::Top, mode: PostMachiningMode::Counterbore, size: 2 * MM, depth: MM, angle: 0.0 };
    let cs = PostMachining { face: Face::Bottom, mode: PostMachiningMode::Countersink, size: 1_200_000, depth: 500_000, angle: 90.0 };
    assert_eq!(pad.post_machining, vec![cb.clone(), cs.clone()]);
    assert_eq!(orig.vias[0].padstack.back_drill.bottom, cut(BackDrillStop::Layer(in1), 500_000));
    assert_eq!(span(pad, &orig), ["In2.Cu", "B.Cu"]);
    assert!(findings(&orig, &DRILL_KINDS).is_empty(), "the KiCad board's drills are valid");

    // Change the pad's top back-drill diameter: the nodes are written again in KiCad's shape.
    let mut b = orig.clone();
    b.footprints[0].pads[0].padstack.back_drill.top = cut(BackDrillStop::Layer(in2), 1_200_000);
    let (text, back) = saved_from(&src, &orig, &b);
    assert!(text.contains("(backdrill") && text.contains("(size 1.2)"), "the pad back-drill is a node: {text}");
    assert!(text.contains("(layers \"F.Cu\" \"In1.Cu\")"), "the named layer is the last one cut: {text}");
    assert!(text.contains("(front_post_machining counterbore"), "{text}");
    assert!(text.contains("(back_post_machining countersink"), "{text}");
    assert!(!text.contains("(mode"), "no made-up mode child: {text}");
    assert!(!text.contains("padstack_drill"), "no extension is written for layer stops");
    assert_eq!(back.footprints[0].pads[0].padstack.back_drill.top, cut(BackDrillStop::Layer(in2), 1_200_000));
    assert_eq!(back.footprints[0].pads[0].padstack.post_machining, vec![cb, cs]);
}

// Renaming a stack layer rewrites the stop names of back-drills that did not change.
#[test]
fn renaming_a_stack_layer_follows_into_backdrill_nodes() {
    let body = r#"(footprint "F" (layer "F.Cu") (at 5 5) (uuid "f1")
  (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu") (uuid "p1")
    (backdrill (size 1) (layers "F.Cu" "In1.Cu"))))
  (via (at 5 5) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "v1")
    (backdrill (size 0.5) (layers "B.Cu" "In1.Cu")))"#;
    let src = format!("{HEAD_2_INNER}{body})\n");
    let orig = board_from_tree(&parse(&src).unwrap(), None).unwrap();
    let mut b = orig.clone();
    b.stack.layers.iter_mut().find(|l| l.name == "In1.Cu").unwrap().name = "In3.Cu".to_owned();
    let (text, _) = saved_from(&src, &orig, &b);
    assert!(text.contains("\"In3.Cu\""), "the renamed layer is written: {text}");
    assert!(!text.contains("(layers \"F.Cu\" \"In1.Cu\")") && !text.contains("(layers \"B.Cu\" \"In1.Cu\")"), "{text}");
}

// req: REQ_LIB_013
#[test]
fn two_sided_back_drill_with_different_stops_and_sizes() {
    let orig = board_of(HEAD_2_INNER, BODY);
    let in1 = layer_uid(&orig, "In1.Cu");
    let in2 = layer_uid(&orig, "In2.Cu");
    let mut ps = orig.footprints[0].pads[0].padstack.clone();
    // From the top to In1 with 1.0 mm, from the bottom to In2 with 1.2 mm.
    ps.back_drill = BackDrill { top: cut(BackDrillStop::Layer(in1), MM), bottom: cut(BackDrillStop::Layer(in2), 1_200_000) };
    assert_eq!(span(&ps, &orig), ["In1.Cu", "In2.Cu"], "the top cut ends at In1 and the bottom cut at In2");
    assert!(findings(&with_drill(&orig, &ps), &DRILL_KINDS).is_empty());

    let mut b = orig.clone();
    b.footprints[0].pads[0].padstack = ps.clone();
    let (_, back) = saved_from(&format!("{HEAD_2_INNER}{BODY})\n"), &orig, &b);
    let got = &back.footprints[0].pads[0].padstack;
    assert_eq!(got.back_drill, ps.back_drill, "each face keeps its own stop and size");
    assert_eq!(span(got, &back), ["In1.Cu", "In2.Cu"]);
}

fn with_drill(b: &Board, ps: &Padstack) -> Board {
    let mut out = b.clone();
    out.footprints[0].pads[0].padstack = ps.clone();
    out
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
    assert!(back.footprints[0].pads[0].padstack.back_drill.is_empty());
    assert_eq!(span(&back.footprints[0].pads[0].padstack, &back), ["F.Cu", "In1.Cu", "B.Cu"]);
    assert!(findings(&back, &DRILL_KINDS).is_empty());
}

// req: REQ_LIB_013 and REQ_LIB_014: impossible combinations are integrity findings.
#[test]
fn impossible_back_drills_and_post_machining_are_findings() {
    let orig = board();
    let ps = orig.footprints[0].pads[0].padstack.clone();
    let in1 = layer_uid(&orig, "In1.Cu");
    let b_cu = layer_uid(&orig, "B.Cu");
    let mask = orig.stack.layers.iter().find(|l| l.kind == StackKind::SolderMask).unwrap().uid;
    let pad_object = "pad 1";
    let kinds = |bd: BackDrill| -> Vec<Kind> { findings(&with_drill(&orig, &Padstack { back_drill: bd, ..ps.clone() }), &DRILL_KINDS).into_iter().map(|f| f.kind).collect() };
    let finding_on_pad = |bd: BackDrill| -> Vec<Finding> {
        findings(&with_drill(&orig, &Padstack { back_drill: bd, ..ps.clone() }), &DRILL_KINDS).into_iter().filter(|f| f.object.contains(pad_object)).collect()
    };

    // A stub of 2.0 mm is longer than the 1.6 mm board.
    let deep = finding_on_pad(BackDrill { top: cut(BackDrillStop::Stub(2 * MM), MM), bottom: None });
    assert_eq!(deep.len(), 1, "{deep:?}");
    assert_eq!(deep[0].kind, Kind::BackDrillImpossible);
    assert!(deep[0].message.contains("longer than the board"), "{}", deep[0].message);

    // Top to B.Cu and bottom to In1 cross: no copper keeps the barrel.
    let crossed = finding_on_pad(BackDrill { top: cut(BackDrillStop::Layer(b_cu), MM), bottom: cut(BackDrillStop::Layer(in1), MM) });
    assert!(crossed.iter().any(|f| f.message.contains("leave no copper")), "{crossed:?}");

    // A stop identity the stack does not have.
    let gone = finding_on_pad(BackDrill { top: cut(BackDrillStop::Layer(ticad_model::stack::LayerUid(9999)), MM), bottom: None });
    assert!(gone.iter().any(|f| f.message.contains("does not have")), "{gone:?}");

    // A stop that is not copper.
    let not_copper = finding_on_pad(BackDrill { top: cut(BackDrillStop::Layer(mask), MM), bottom: None });
    assert!(not_copper.iter().any(|f| f.message.contains("not a copper layer")), "{not_copper:?}");

    // A diameter not larger than the 0.8 mm finished drill.
    let small = finding_on_pad(BackDrill { top: cut(BackDrillStop::Layer(in1), 800_000), bottom: None });
    assert!(small.iter().any(|f| f.message.contains("not larger than the finished drill")), "{small:?}");

    // A stub that is not positive.
    assert!(kinds(BackDrill { top: cut(BackDrillStop::Stub(0), MM), bottom: None }).contains(&Kind::BackDrillImpossible));

    // A counterbore deeper than the board.
    let mut deep_cb = ps.clone();
    deep_cb.post_machining = vec![PostMachining { face: Face::Top, mode: PostMachiningMode::Counterbore, size: 2 * MM, depth: 5 * MM, angle: 0.0 }];
    let found = findings(&with_drill(&orig, &deep_cb), &DRILL_KINDS);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, Kind::PostMachiningImpossible);

    // A valid definition on the same pad gives no finding.
    assert!(finding_on_pad(BackDrill { top: cut(BackDrillStop::Layer(in1), MM), bottom: None }).is_empty());
}
