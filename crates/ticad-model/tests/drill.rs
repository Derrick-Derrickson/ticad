//! T1.084: pad and via drills. A hole is round or slotted with an offset from the pad centre and
//! a plating state; its drill tolerance and drill-chart symbol live in extension properties.

use std::path::PathBuf;
use ticad_core::session::Session;
use ticad_model::board::{Board, DrillInfo, PadKind};
use ticad_model::read::board_from_tree;
use ticad_model::units::Point;
use ticad_sexpr::parse;

const HEAD: &str = r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "A")
"#;

// A slotted plated hole whose copper is offset by 0.2 mm, so the hole centre is the footprint
// origin; and a round non-plated hole 2 mm away.
const PAD_HOLES: &str = r#"  (footprint "L:X" (layer "F.Cu") (uuid "aaaaaaaa-0000-4000-8000-000000000001") (at 0 0)
    (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill oval 1 0.5 (offset 0.2 0)) (layers "*.Cu") (net 1 "A") (uuid "aaaaaaaa-0000-4000-8000-000000000002"))
    (pad "2" np_thru_hole circle (at 2 0) (size 0.5 0.5) (drill 0.5) (layers "*.Cu" "*.Mask") (uuid "aaaaaaaa-0000-4000-8000-000000000003")))
"#;

const VIA_UUID: &str = "aaaaaaaa-0000-4000-8000-000000000010";

fn board(body: &str) -> Board {
    let src = format!("{HEAD}{body})\n");
    board_from_tree(&parse(&src).unwrap(), None).unwrap()
}

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ticad-drill-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.join("b.kicad_pcb")
}

// req: REQ_LIB_011
#[test]
fn req_lib_011_round_and_slotted_holes_with_offset_and_plating() {
    let mut b = board(PAD_HOLES);
    let fp = &b.footprints[0];
    let slot = fp.pads[0].drill.as_ref().expect("slotted hole");
    assert_eq!(slot.size, (1_000_000, 500_000), "independent X and Y sizes");
    assert_eq!(fp.pads[0].pos, Point::mm(0.2, 0.0), "copper centre moved by the offset");
    assert_eq!(slot.offset, Point::mm(-0.2, 0.0), "hole centre is offset from the copper centre");
    assert!(slot.info.plated, "a thru_hole pad is plated");
    let round = fp.pads[1].drill.as_ref().expect("round hole");
    assert_eq!(round.size, (500_000, 500_000), "round hole has equal sizes");
    assert_eq!(fp.pads[1].kind, PadKind::NpThruHole);
    assert!(!round.info.plated, "a np_thru_hole pad is not plated");

    // The slot's centre-line ends 0.25 mm from the hole centre, so the gap to the round hole at
    // 2 mm is 2 - 0.25 - 0.25 - 0.25 = 1.25 mm. A round hole at the centre would give 1.5 mm.
    b.rules.min_hole_to_hole = 2_000_000;
    let v = ticad_drc::hole_to_hole(&b);
    assert_eq!(v.len(), 1, "one hole pair is too close");
    assert_eq!(v[0].actual, Some(1_250_000), "hole-to-hole distance uses the slot shape and offset");
}

// req: REQ_LIB_012
#[test]
fn req_lib_012_drill_tolerance_and_symbol_stored() {
    let p = tmp("tol");
    let src = format!("{HEAD}{PAD_HOLES}  (via (at 5 5) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 1) (uuid \"{VIA_UUID}\"))\n)\n");
    std::fs::write(&p, src).unwrap();
    let mut s = Session::open(&p).unwrap();
    s.board.footprints[0].pads[0].drill.as_mut().expect("drill").info =
        DrillInfo { plated: true, tolerance: Some((50_000, 30_000)), symbol: "B".into() };
    s.board.via_drill_info.insert(VIA_UUID.into(), DrillInfo { plated: true, tolerance: Some((25_000, 25_000)), symbol: "A".into() });
    s.save(Some(p.as_path())).unwrap();

    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains(r#"(property "ticad:drill_info""#), "one board-level property holds the drill data");
    let back = Session::open(&p).unwrap().board;
    let info = &back.footprints[0].pads[0].drill.as_ref().expect("drill").info;
    assert_eq!(info.tolerance, Some((50_000, 30_000)), "plus and minus tolerance survive a reload");
    assert_eq!(info.symbol, "B", "drill-chart symbol survives a reload");
    assert!(info.plated);
    let via = back.via_drill_info.get(VIA_UUID).expect("via entry survives a reload");
    assert_eq!(via.tolerance, Some((25_000, 25_000)));
    assert_eq!(via.symbol, "A");
    assert!(!back.footprints[0].pads[1].drill.as_ref().expect("drill").info.plated, "plating still comes from the pad kind");
}
