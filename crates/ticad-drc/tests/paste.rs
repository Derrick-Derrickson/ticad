//! T2.515: Missing solder mask opening (REQ_RUL_082), missing solder paste opening
//! (REQ_RUL_083), and unintended through-hole paste (REQ_RUL_084).

use ticad_drc::check::Registry;
use ticad_drc::{DrcOptions, Severity, Violation};
use ticad_geom::CopperIndex;
use ticad_model::read::board_from_tree;
use ticad_model::{Board, LayerId};
use ticad_sexpr::parse;

fn board_from_sexpr(src: &str) -> Board {
    board_from_tree(&parse(src).unwrap(), None).unwrap()
}

fn run_drc(b: &Board) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    ticad_drc::run(b, &idx, &DrcOptions::default())
}

const HEAD: &str = r#"(kicad_pcb (version 20240108) (generator "test")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (37 "F.Mask" user)
    (38 "B.Mask" user)
    (39 "F.Paste" user)
    (40 "B.Paste" user)
    (44 "Edge.Cuts" user))
  (net 0 "")
"#;

// req: REQ_RUL_082
#[test]
fn req_rul_082_smd_pad_without_mask_opening_flagged() {
    // Pad 1: normal SMD pad with F.Mask -> clean.
    // Pad 2: SMD pad missing F.Mask from its layer set -> flagged.
    // Pad 3: SMD pad with F.Mask, but mask_on.front = false -> flagged.
    // Pad 4: SMD pad (1x1 mm) with F.Mask, but negative mask expansion (-0.5 mm) shrinks opening to 0 -> flagged.
    // Pad 5: back-side SMD pad missing B.Mask -> flagged on B.Mask.
    let src = format!(
        r#"{HEAD}
  (footprint "lib:R" (layer "F.Cu") (at 0 0) (uuid "fp-1")
    (property "Reference" "U1")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (uuid "pad-ok"))
    (pad "2" smd rect (at 2 0) (size 1 1) (layers "F.Cu" "F.Paste") (uuid "pad-no-layer"))
    (pad "3" smd rect (at 4 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (uuid "pad-disabled"))
    (pad "4" smd rect (at 6 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (solder_mask_margin -0.5) (uuid "pad-neg-exp"))
    (pad "5" smd rect (at 8 0) (size 1 1) (layers "B.Cu" "B.Paste") (uuid "pad-back-no-mask"))
  )
)"#
    );
    let mut b = board_from_sexpr(&src);
    b.footprints[0].pads[2].mask_paste.mask_on.front = Some(false);

    let v = run_drc(&b);
    let mask_v: Vec<&Violation> = v.iter().filter(|x| x.kind == "missing_mask_opening").collect();
    assert_eq!(mask_v.len(), 4, "expected 4 missing_mask_opening violations, got: {mask_v:#?}");

    let uuids: Vec<&str> = mask_v.iter().map(|x| x.item_uuids[0].as_str()).collect();
    assert!(uuids.contains(&"pad-no-layer"));
    assert!(uuids.contains(&"pad-disabled"));
    assert!(uuids.contains(&"pad-neg-exp"));
    assert!(uuids.contains(&"pad-back-no-mask"));
    assert!(!uuids.contains(&"pad-ok"));

    let back_v = mask_v.iter().find(|x| x.item_uuids[0] == "pad-back-no-mask").unwrap();
    assert_eq!(back_v.layer, Some(LayerId::B_MASK));
}

// req: REQ_RUL_083
#[test]
fn req_rul_083_smd_pad_without_paste_opening_flagged() {
    // Pad 1: normal SMD pad with F.Paste -> clean.
    // Pad 2: SMD pad missing F.Paste from its layer set -> flagged.
    // Pad 3: SMD pad with F.Paste, but paste_on.front = false -> flagged.
    // Pad 4: SMD pad (1x1 mm) with F.Paste, but negative paste margin (-0.5 mm) shrinks opening to 0 -> flagged.
    // Pad 5: SMD pad (1x1 mm) with F.Paste, but negative paste ratio (-0.5) shrinks opening to 0 -> flagged.
    // Pad 6: back-side SMD pad missing B.Paste -> flagged on B.Paste.
    let src = format!(
        r#"{HEAD}
  (footprint "lib:R" (layer "F.Cu") (at 0 0) (uuid "fp-1")
    (property "Reference" "U1")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (uuid "pad-ok"))
    (pad "2" smd rect (at 2 0) (size 1 1) (layers "F.Cu" "F.Mask") (uuid "pad-no-layer"))
    (pad "3" smd rect (at 4 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (uuid "pad-disabled"))
    (pad "4" smd rect (at 6 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (solder_paste_margin -0.5) (uuid "pad-neg-margin"))
    (pad "5" smd rect (at 8 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (solder_paste_margin_ratio -0.5) (uuid "pad-neg-ratio"))
    (pad "6" smd rect (at 10 0) (size 1 1) (layers "B.Cu" "B.Mask") (uuid "pad-back-no-paste"))
  )
)"#
    );
    let mut b = board_from_sexpr(&src);
    b.footprints[0].pads[2].mask_paste.paste_on.front = Some(false);

    let v = run_drc(&b);
    let paste_v: Vec<&Violation> = v.iter().filter(|x| x.kind == "missing_paste_opening").collect();
    assert_eq!(paste_v.len(), 5, "expected 5 missing_paste_opening violations, got: {paste_v:#?}");

    let uuids: Vec<&str> = paste_v.iter().map(|x| x.item_uuids[0].as_str()).collect();
    assert!(uuids.contains(&"pad-no-layer"));
    assert!(uuids.contains(&"pad-disabled"));
    assert!(uuids.contains(&"pad-neg-margin"));
    assert!(uuids.contains(&"pad-neg-ratio"));
    assert!(uuids.contains(&"pad-back-no-paste"));
    assert!(!uuids.contains(&"pad-ok"));

    let back_v = paste_v.iter().find(|x| x.item_uuids[0] == "pad-back-no-paste").unwrap();
    assert_eq!(back_v.layer, Some(LayerId::B_PASTE));
    assert!(paste_v.iter().all(|x| x.severity == Severity::Warning));
}

// req: REQ_RUL_084
#[test]
fn req_rul_084_paste_on_unmarked_through_hole_pad_flagged() {
    // Pad 1: normal TH pad without paste layers -> clean.
    // Pad 2: TH pad with F.Paste, not marked to receive paste -> flagged on F.Paste.
    // Pad 3: TH pad with F.Paste and explicitly marked (paste_on.front = Some(true)) -> clean.
    // Pad 4: TH pad with *.Paste, not marked -> flagged on F.Paste and B.Paste.
    // Pad 5: TH pad with F.Paste, not marked, but negative paste margin removes opening -> clean.
    let src = format!(
        r#"{HEAD}
  (footprint "lib:J" (layer "F.Cu") (at 0 0) (uuid "fp-1")
    (property "Reference" "J1")
    (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu" "*.Mask") (uuid "th-ok"))
    (pad "2" thru_hole circle (at 3 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu" "*.Mask" "F.Paste") (uuid "th-unmarked"))
    (pad "3" thru_hole circle (at 6 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu" "*.Mask" "F.Paste") (uuid "th-marked"))
    (pad "4" thru_hole circle (at 9 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu" "*.Mask" "*.Paste") (uuid "th-both-unmarked"))
    (pad "5" thru_hole circle (at 12 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu" "*.Mask" "F.Paste") (solder_paste_margin -0.8) (uuid "th-neg-removed"))
  )
)"#
    );
    let mut b = board_from_sexpr(&src);
    b.footprints[0].pads[2].mask_paste.paste_on.front = Some(true);

    let v = run_drc(&b);
    let th_v: Vec<&Violation> = v.iter().filter(|x| x.kind == "through_hole_paste").collect();
    assert_eq!(th_v.len(), 3, "expected 3 through_hole_paste violations, got: {th_v:#?}");

    assert!(th_v.iter().any(|x| x.item_uuids[0] == "th-unmarked" && x.layer == Some(LayerId::F_PASTE)));
    assert!(th_v.iter().any(|x| x.item_uuids[0] == "th-both-unmarked" && x.layer == Some(LayerId::F_PASTE)));
    assert!(th_v.iter().any(|x| x.item_uuids[0] == "th-both-unmarked" && x.layer == Some(LayerId::B_PASTE)));
    assert!(!th_v.iter().any(|x| x.item_uuids[0] == "th-ok"));
    assert!(!th_v.iter().any(|x| x.item_uuids[0] == "th-marked"));
    assert!(!th_v.iter().any(|x| x.item_uuids[0] == "th-neg-removed"));
}

#[test]
fn checks_are_registered_in_default_registry() {
    let reg = Registry::default_checks();
    let ids = reg.ids();
    assert!(ids.contains(&"missing_mask_opening"));
    assert!(ids.contains(&"missing_paste_opening"));
    assert!(ids.contains(&"through_hole_paste"));
}
