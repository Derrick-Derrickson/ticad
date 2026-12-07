//! T2.511: SMD pad entry (REQ_RUL_072) and fanout (REQ_RUL_073) checks.

use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::read::board_from_tree;
use ticad_model::Board;
use ticad_sexpr::parse;

fn board_from_sexpr(src: &str) -> Board {
    board_from_tree(&parse(src).unwrap(), None).unwrap()
}

fn run_drc(b: &Board) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    ticad_drc::run(b, &idx, &DrcOptions::default())
}

// req: REQ_RUL_072
#[test]
fn req_rul_072_entry_side_angle_and_first_corner_distance_checked() {
    // 1. Entry side check: 2mm x 1mm SMD pads (long sides are top/bottom, short sides are left/right).
    //    Pad 1: track enters from top (long side) -> compliant.
    //    Pad 2: track enters from right (short side) -> violation (wrong side).
    //    Pad 3: rotated 90 deg (now 1mm x 2mm in board coords, long sides are left/right),
    //           track enters from right (long side) -> compliant.
    //    Pad 4: track enters at 45 deg angle -> violation (entry angle).
    //    Pad 5: track enters top (long side, 90 deg), then bends at 0.2 mm from pad edge -> violation (corner dist < 0.5 mm).
    //    Pad 6: track enters top (long side, 90 deg), then bends at 0.8 mm from pad edge -> compliant.
    //    Pad 7 (ThruHole): track enters from right -> NOT flagged (SMD only).
    //    Pad 8 (net OTHER, rule scoped to SIG): track enters from right -> NOT flagged.
    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "SIG")
  (net 2 "OTHER")
  (gr_rect (start -40 -40) (end 80 40) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  (footprint "Test:Pads"
    (layer "F.Cu")
    (at 0 0)
    (property "Reference" "U1")
    (pad "1" smd rect (at 0 0) (size 2 1) (layers "F.Cu") (net 1 "SIG") (uuid "00000000-0000-0000-0000-000000000001"))
    (pad "2" smd rect (at 10 0) (size 2 1) (layers "F.Cu") (net 1 "SIG") (uuid "00000000-0000-0000-0000-000000000002"))
    (pad "3" smd rect (at 20 0 90) (size 2 1) (layers "F.Cu") (net 1 "SIG") (uuid "00000000-0000-0000-0000-000000000003"))
    (pad "4" smd rect (at 30 0) (size 2 1) (layers "F.Cu") (net 1 "SIG") (uuid "00000000-0000-0000-0000-000000000004"))
    (pad "5" smd rect (at 40 0) (size 2 1) (layers "F.Cu") (net 1 "SIG") (uuid "00000000-0000-0000-0000-000000000005"))
    (pad "6" smd rect (at 50 0) (size 2 1) (layers "F.Cu") (net 1 "SIG") (uuid "00000000-0000-0000-0000-000000000006"))
    (pad "7" thru_hole circle (at 60 0) (size 2 2) (drill 1) (layers "*.Cu") (net 1 "SIG") (uuid "00000000-0000-0000-0000-000000000007"))
    (pad "8" smd rect (at 70 0) (size 2 1) (layers "F.Cu") (net 2 "OTHER") (uuid "00000000-0000-0000-0000-000000000008"))
  )

  ; Pad 1: enters from top (y = -0.5 is top edge), runs 2 mm straight -> compliant
  (segment (start 0 0) (end 0 -2.5) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000101"))

  ; Pad 2: enters from right (short side) -> side violation
  (segment (start 10 0) (end 13 0) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000102"))

  ; Pad 3 (rotated 90 deg): enters from right (long side) -> compliant
  (segment (start 20 0) (end 23 0) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000103"))

  ; Pad 4: enters from top edge at 45 deg angle -> angle violation
  (segment (start 30 0) (end 32 -2) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000104"))

  ; Pad 5: enters from top (y = -0.5 edge), bends at y = -0.7 (0.2 mm from pad edge < 0.5 mm) -> corner distance violation
  (segment (start 40 0) (end 40 -0.7) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000105"))
  (segment (start 40 -0.7) (end 42 -2.7) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000106"))

  ; Pad 6: enters from top (y = -0.5 edge), bends at y = -1.3 (0.8 mm from pad edge >= 0.5 mm) -> compliant
  (segment (start 50 0) (end 50 -1.3) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000107"))
  (segment (start 50 -1.3) (end 52 -3.3) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000108"))

  ; Pad 7 (thru_hole): enters from right -> not SMD, no violation
  (segment (start 60 0) (end 63 0) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000109"))

  ; Pad 8 (net OTHER): enters from right -> outside rule condition, no violation
  (segment (start 70 0) (end 73 0) (width 0.2) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000110"))
)
"#;
    let mut b = board_from_sexpr(src);
    b.custom_rules = r#"(version 1)
(rule "smd_entry_sig"
  (condition "A.NetName == 'SIG'")
  (constraint smd_entry
    (side long)
    (angle 90deg)
    (corner_dist 0.5mm)))
"#
    .to_owned();

    let v = run_drc(&b);
    let entry_v: Vec<&Violation> = v.iter().filter(|x| x.kind == "smd_entry").collect();
    assert_eq!(entry_v.len(), 3, "expected 3 smd_entry violations (side, angle, corner_dist), got: {entry_v:#?}");

    // Pad 2 track (00000000-0000-0000-0000-000000000102): side violation
    assert!(
        entry_v.iter().any(|x| x.item_uuids.iter().any(|u| u.ends_with("0102"))),
        "expected pad 2 track (side violation) to be flagged: {entry_v:#?}"
    );
    // Pad 4 track (00000000-0000-0000-0000-000000000104): angle violation
    assert!(
        entry_v.iter().any(|x| x.item_uuids.iter().any(|u| u.ends_with("0104"))),
        "expected pad 4 track (angle violation) to be flagged: {entry_v:#?}"
    );
    // Pad 5 track (00000000-0000-0000-0000-000000000105): first-corner distance violation
    assert!(
        entry_v.iter().any(|x| x.item_uuids.iter().any(|u| u.ends_with("0105"))),
        "expected pad 5 track (first-corner distance violation) to be flagged: {entry_v:#?}"
    );
}

// req: REQ_RUL_073
#[test]
fn req_rul_073_fanout_not_matching_rule_style_flagged() {
    // Footprint U1 centered around (0, 0) with 4 SMD pads at (-5, 0), (5, 0), (0, -5), (0, 5),
    // plus pad 5 at (-5, -5) with NO fanout yet.
    // Rule on U1: outward dog-bone fanout, via outside pad, length 0.5mm .. 2.0mm.
    //   Pad 1 at (-5, 0): fanout outward to (-6.0, 0) (length 1.0mm, outside pad) -> compliant.
    //   Pad 2 at (5, 0): fanout inward to (4.0, 0) (toward center) -> violation (wrong direction/style).
    //   Pad 3 at (0, -5): via-in-pad at (0, -5) -> violation (via_position outside required).
    //   Pad 4 at (0, 5): fanout outward to (0, 8.0) (length 3.0mm > max 2.0mm) -> violation (length).
    //   Pad 5 at (-5, -5): no fanout yet -> NOT a violation.
    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "N1")
  (net 2 "N2")
  (net 3 "N3")
  (net 4 "N4")
  (net 5 "N5")
  (gr_rect (start -20 -20) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  (footprint "Test:QFP"
    (layer "F.Cu")
    (at 0 0)
    (property "Reference" "U1")
    (pad "1" smd rect (at -5 0) (size 1 1) (layers "F.Cu") (net 1 "N1") (uuid "00000000-0000-0000-0000-000000000011"))
    (pad "2" smd rect (at 5 0) (size 1 1) (layers "F.Cu") (net 2 "N2") (uuid "00000000-0000-0000-0000-000000000012"))
    (pad "3" smd rect (at 0 -5) (size 1 1) (layers "F.Cu") (net 3 "N3") (uuid "00000000-0000-0000-0000-000000000013"))
    (pad "4" smd rect (at 0 5) (size 1 1) (layers "F.Cu") (net 4 "N4") (uuid "00000000-0000-0000-0000-000000000014"))
    (pad "5" smd rect (at -5 -5) (size 1 1) (layers "F.Cu") (net 5 "N5") (uuid "00000000-0000-0000-0000-000000000015"))
  )

  ; Pad 1: outward dog-bone, length 1.0mm -> compliant
  (segment (start -5 0) (end -6 0) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000201"))
  (via (at -6 0) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000301"))

  ; Pad 2: inward dog-bone, length 1.0mm -> direction violation
  (segment (start 5 0) (end 4 0) (width 0.2) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000202"))
  (via (at 4 0) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000302"))

  ; Pad 3: via-in-pad -> via_position violation
  (via (at 0 -5) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 3) (uuid "00000000-0000-0000-0000-000000000303"))

  ; Pad 4: outward dog-bone, length 3.0mm -> max length violation
  (segment (start 0 5) (end 0 8) (width 0.2) (layer "F.Cu") (net 4) (uuid "00000000-0000-0000-0000-000000000204"))
  (via (at 0 8) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 4) (uuid "00000000-0000-0000-0000-000000000304"))
)
"#;
    let mut b = board_from_sexpr(src);
    b.custom_rules = r#"(version 1)
(rule "u1_fanout"
  (condition "A.Reference == 'U1'")
  (constraint fanout
    (style out)
    (via_position outside)
    (min_length 0.5mm)
    (max_length 2.0mm)))
"#
    .to_owned();

    let v = run_drc(&b);
    let fanout_v: Vec<&Violation> = v.iter().filter(|x| x.kind == "smd_fanout").collect();
    assert_eq!(fanout_v.len(), 3, "expected 3 smd_fanout violations, got: {fanout_v:#?}");

    // Pad 2 (uuid ...0012): wrong direction (inward instead of outward)
    assert!(
        fanout_v.iter().any(|x| x.item_uuids.iter().any(|u| u.ends_with("0012"))),
        "expected pad 2 (inward fanout) to be flagged: {fanout_v:#?}"
    );
    // Pad 3 (uuid ...0013): via-in-pad instead of outside
    assert!(
        fanout_v.iter().any(|x| x.item_uuids.iter().any(|u| u.ends_with("0013"))),
        "expected pad 3 (via-in-pad) to be flagged: {fanout_v:#?}"
    );
    // Pad 4 (uuid ...0014): length > 2.0mm
    assert!(
        fanout_v.iter().any(|x| x.item_uuids.iter().any(|u| u.ends_with("0014"))),
        "expected pad 4 (too long fanout) to be flagged: {fanout_v:#?}"
    );
    // Pad 5 (uuid ...0015): no fanout yet -> must NOT be flagged
    assert!(
        !fanout_v.iter().any(|x| x.item_uuids.iter().any(|u| u.ends_with("0015"))),
        "pad 5 with no fanout yet must not be flagged: {fanout_v:#?}"
    );
}
