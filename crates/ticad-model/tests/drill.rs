//! T1.084: pad and via drills. A hole is round or slotted with an offset from the pad centre and
//! a plating state (the pad's kind); its drill tolerance and drill-chart symbol live in extension
//! properties.

use std::path::PathBuf;
use std::sync::Arc;
use ticad_core::session::Session;
use ticad_geom::CopperIndex;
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

const SLOT_UUID: &str = "aaaaaaaa-0000-4000-8000-000000000002";
const VIA_UUID: &str = "aaaaaaaa-0000-4000-8000-000000000010";

fn board(body: &str) -> Board {
    let src = format!("{HEAD}{body})\n");
    board_from_tree(&parse(&src).unwrap(), None).unwrap()
}

/// A directory for one test's board, removed when the guard drops (also on panic).
struct Tmp(PathBuf);

impl Tmp {
    fn new(name: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("ticad-drill-{}-{name}", std::process::id()));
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

// req: REQ_LIB_011
#[test]
fn req_lib_011_round_and_slotted_holes_with_offset_and_plating() {
    let mut b = board(PAD_HOLES);
    let fp = &b.footprints[0];
    let slot = fp.pads[0].drill.as_ref().expect("slotted hole");
    assert_eq!(slot.size, (1_000_000, 500_000), "independent X and Y sizes");
    assert_eq!(fp.pads[0].pos, Point::mm(0.2, 0.0), "copper centre moved by the offset");
    assert_eq!(slot.offset, Point::mm(-0.2, 0.0), "hole centre is offset from the copper centre");
    assert!(fp.pads[0].is_plated(), "a thru_hole pad is plated");
    let round = fp.pads[1].drill.as_ref().expect("round hole");
    assert_eq!(round.size, (500_000, 500_000), "round hole has equal sizes");
    assert_eq!(fp.pads[1].kind, PadKind::NpThruHole);
    assert!(!fp.pads[1].is_plated(), "a np_thru_hole pad is not plated");

    // The slot's centre-line ends 0.25 mm from the hole centre, so the gap to the round hole at
    // 2 mm is 2 - 0.25 - 0.25 - 0.25 = 1.25 mm. A round hole at the centre would give 1.5 mm.
    Arc::make_mut(&mut b.rules).min_hole_to_hole = 2_000_000;
    let v = ticad_drc::hole_to_hole(&b);
    assert_eq!(v.len(), 1, "one hole pair is too close");
    assert_eq!(v[0].actual, Some(1_250_000), "hole-to-hole distance uses the slot shape and offset");

    // Hole to copper. The copper index holds a plated hole's drill only where the pad's unused
    // layers are removed, so the slot pad is given `remove_unused_layers`: its copper is then
    // gone and its drill is the hole item. A track whose centreline is 1.2 mm from the hole
    // centre, along the slot's long axis (on the side away from pad 2 at x = 2 mm), has its near
    // edge 1.1 mm from the hole centre (track half-width 0.1 mm). The slot's hole reaches 0.5 mm
    // from the centre (0.25 mm of slot end cap beyond the 0.25 mm centre-line end), so the gap is
    // 1.2 - 0.1 - 0.5 = 0.6 mm.
    // A round hole at the copper centre (radius 0.25 at x = 0.2) would give 1.05 mm; one at the
    // hole centre would give 0.85 mm.
    let unused = PAD_HOLES.replace("(layers \"*.Cu\") (net 1", "(layers \"*.Cu\") (remove_unused_layers yes) (net 1");
    assert_ne!(unused, PAD_HOLES, "the slot pad is the one edited");
    let body = format!(
        "{unused}  (segment (start -1.2 -5) (end -1.2 5) (width 0.2) (layer \"F.Cu\") (net 0) (uuid \"aaaaaaaa-0000-4000-8000-000000000020\"))\n"
    );
    let mut c = board(&body);
    Arc::make_mut(&mut c.rules).min_hole_clearance = 1_000_000;
    let idx = CopperIndex::build(&c);
    let hc: Vec<_> = ticad_drc::run(&c, &idx, &ticad_drc::DrcOptions::default())
        .into_iter()
        .filter(|v| v.kind == "hole_clearance")
        .collect();
    assert_eq!(hc.len(), 1, "the track is inside the hole clearance of the slot only: {hc:?}");
    assert_eq!(hc[0].required, Some(1_000_000));
    assert_eq!(hc[0].actual, Some(600_000), "hole-to-copper distance uses the slot shape and offset");
}

// req: REQ_LIB_012
#[test]
fn req_lib_012_drill_tolerance_and_symbol_stored() {
    let dir = Tmp::new("tol");
    let p = dir.board();
    let src = format!("{HEAD}{PAD_HOLES}  (via (at 5 5) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 1) (uuid \"{VIA_UUID}\"))\n)\n");
    std::fs::write(&p, src).unwrap();
    let mut s = Session::open(&p).unwrap();
    s.board.footprints[0].pads[0].drill.as_mut().expect("drill").info =
        DrillInfo { tolerance: Some((50_000, 30_000)), symbol: "B".into() };
    s.board.vias[0].drill_info = DrillInfo { tolerance: Some((25_000, 25_000)), symbol: "A".into() };
    s.save(Some(p.as_path())).unwrap();

    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains(r#"(property "ticad:drill_info""#), "one board-level property holds the drill data");
    assert!(!text.contains("plated"), "plating is not stored separately from the pad kind");
    let back = Session::open(&p).unwrap().board;
    let info = &back.footprints[0].pads[0].drill.as_ref().expect("drill").info;
    assert_eq!(info.tolerance, Some((50_000, 30_000)), "plus and minus tolerance survive a reload");
    assert_eq!(info.symbol, "B", "drill-chart symbol survives a reload");
    assert!(back.footprints[0].pads[0].is_plated());
    let via = &back.vias[0];
    assert_eq!(via.drill_info.tolerance, Some((25_000, 25_000)));
    assert_eq!(via.drill_info.symbol, "A");
    assert!(!back.footprints[0].pads[1].is_plated(), "plating still comes from the pad kind");
}

// req: REQ_LIB_012
#[test]
fn req_lib_012_negative_tolerance_is_not_read() {
    // The entry keeps its symbol but its tolerance has a negative half, which reads as none.
    let entry = format!(
        r#"(property "ticad:drill_info" "{{\"{SLOT_UUID}\":{{\"symbol\":\"X\",\"tol_minus\":30000nm,\"tol_plus\":-50000nm}}}}")"#
    );
    let b = board(&format!("{PAD_HOLES}  {entry}\n"));
    let info = &b.footprints[0].pads[0].drill.as_ref().expect("drill").info;
    assert_eq!(info.tolerance, None, "a negative tolerance is not kept");
    assert_eq!(info.symbol, "X", "the rest of the entry is still read");
}

// req: REQ_LIB_012
#[test]
fn req_lib_012_tolerance_and_symbol_are_not_stored_for_default_holes() {
    let dir = Tmp::new("default");
    let p = dir.board();
    let src = format!("{HEAD}{PAD_HOLES})\n");
    std::fs::write(&p, src).unwrap();
    let mut s = Session::open(&p).unwrap();
    s.save(Some(p.as_path())).unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(!text.contains("ticad:drill_info"), "default drill data writes no property");
}
