//! T1.039: the annular ring check covers every rounded-rectangle form.

use ticad_model::*;
use ticad_sexpr::parse;

fn board() -> Board {
    let src = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "")
  (footprint "L:X" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 0 0)
    (pad "1" thru_hole roundrect (at 0 0 0) (size 2 1) (drill 0.9) (layers "*.Cu") (roundrect_rratio 0.25) (uuid "11111111-1111-1111-1111-111111111112"))))"#;
    let mut b = read::from_sexpr(&parse(src).unwrap()).unwrap();
    std::sync::Arc::make_mut(&mut b.rules).min_annular_ring = 130_000;
    b
}

fn ring_violations(b: &Board) -> Vec<Nm> {
    ticad_drc::sizes(b).iter().filter(|v| v.kind == "annular_width").map(|v| v.actual.unwrap()).collect()
}

// req: REQ_LIB_001
#[test]
fn annular_ring_checked_for_ratio_and_absolute_radius() {
    let mut b = board();
    let ratio = ring_violations(&b);
    assert_eq!(ratio, vec![50_000], "ratio form is checked: (1 - 0.9) / 2");
    b.footprints[0].pads[0].shape = PadShape::round_rect_abs(250_000);
    assert_eq!(ring_violations(&b), ratio, "absolute radius is checked the same way");
}
