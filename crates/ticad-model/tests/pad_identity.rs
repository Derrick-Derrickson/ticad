//! T1.086: pad numbers that repeat within a footprint, and pad-to-die length on a net.

use ticad_model::*;
use ticad_sexpr::parse;

/// A footprint U1 with three pads: two numbered "A1" and one "B2". The first two pads are on net
/// 1 (N1) and carry pad-to-die lengths as footprint extension properties.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
  (net 0 "")
  (net 1 "N1")
  (footprint "L:X" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 0 0)
    (fp_text reference "U1" (at 0 0) (layer "F.SilkS"))
    (property "ticad:pad_to_die.21111111-1111-1111-1111-111111111112" "1500000")
    (property "ticad:pad_to_die.21111111-1111-1111-1111-111111111113" "500000")
    (pad "A1" smd rect (at 0 0 0) (size 1 1) (layers "F.Cu") (net 1 "N1") (uuid "21111111-1111-1111-1111-111111111112"))
    (pad "A1" smd rect (at 2 0 0) (size 1 1) (layers "F.Cu") (net 1 "N1") (uuid "21111111-1111-1111-1111-111111111113"))
    (pad "B2" smd rect (at 4 0 0) (size 1 1) (layers "F.Cu") (uuid "21111111-1111-1111-1111-111111111114"))))"#;

fn load() -> Board {
    read::from_sexpr(&parse(BOARD).unwrap()).unwrap()
}

// req: REQ_LIB_020
#[test]
fn req_lib_020_duplicate_alphanumeric_pad_numbers() {
    let b = load();
    let pads = &b.footprints[0].pads;
    assert_eq!(pads.iter().map(|p| p.number.as_str()).collect::<Vec<_>>(), ["A1", "A1", "B2"]);
    // Every pad with the number comes back, in footprint order.
    assert_eq!(b.find_pads("U1.A1"), vec![(0, 0), (0, 1)]);
    assert_eq!(b.find_pad("U1.A1"), Some((0, 0)));
    assert_eq!(b.find_pad("U1.A1/2"), Some((0, 1)));
    assert_eq!(b.find_pad("U1.A1/3"), None);
    assert_eq!(b.find_pads("U1.B2"), vec![(0, 2)]);
}

// req: REQ_LIB_021
#[test]
fn pad_to_die_length_added_to_net_length() {
    let b = load();
    let pads = &b.footprints[0].pads;
    assert_eq!(pads[0].pad_to_die, Some(1_500_000));
    assert_eq!(pads[1].pad_to_die, Some(500_000));
    assert_eq!(pads[2].pad_to_die, None);
    // The accessor sums the pads of the net: 1.5 mm + 0.5 mm; a net without pads with a length gives 0.
    assert_eq!(b.net_pad_to_die(pads[0].net), 2_000_000);
    assert_eq!(b.net_pad_to_die(NetId(0)), 0);
}
