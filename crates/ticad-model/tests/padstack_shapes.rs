//! Per-layer anti-pad, thermal relief and route keep-out shapes of a padstack.

use ticad_model::ext::Value;
use ticad_model::padstack::{LayerExtra, LayerShape, Padstack};
use ticad_model::read::board_from_tree;
use ticad_model::{LayerId, PadShape};
use ticad_sexpr::parse;

const MM: i64 = 1_000_000;

const HEAD: &str = r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (2 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "GND") (net 2 "A")
"#;

// A thru-hole pad at (5, 5) mm and a via of net A at the same place.
const BODY: &str = r#"(footprint "F" (layer "F.Cu") (at 5 5) (uuid "f1")
  (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu") (uuid "p1")))
  (via (at 5 5) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 2) (uuid "v1"))"#;

// req: REQ_LIB_008
#[test]
fn req_lib_008_route_keepout_per_layer() {
    // No shape set: no extension value and no keep-out on any layer.
    let empty = Padstack::default();
    assert!(empty.extra_to_value().is_none());
    assert!(empty.keepout_on(LayerId::F_CU).is_none());

    // A keep-out on F.Cu only, a 2 x 1 mm rectangle, and an anti-pad on B.Cu that must not
    // leak into the keep-out.
    let ko = LayerShape { shape: PadShape::Rect, size: (2 * MM, MM) };
    let ap = LayerShape { shape: PadShape::RoundRect { rratio: 0.3 }, size: (3 * MM, 3 * MM) };
    let ps = Padstack {
        extra: vec![
            (LayerId::F_CU, LayerExtra { keepout: Some(ko.clone()), ..Default::default() }),
            (LayerId::B_CU, LayerExtra { anti_pad: Some(ap.clone()), ..Default::default() }),
        ],
        ..Default::default()
    };

    // Returned per layer.
    assert_eq!(ps.keepout_on(LayerId::F_CU), Some(&ko));
    assert!(ps.keepout_on(LayerId::B_CU).is_none());
    assert!(ps.keepout_on(LayerId::inner(1)).is_none());
    assert_eq!(ps.anti_pad_on(LayerId::B_CU), Some(&ap));
    assert!(ps.anti_pad_on(LayerId::F_CU).is_none());
    assert!(ps.thermal_on(LayerId::F_CU).is_none());

    // A chamfered rectangle keeps its chamfered corners through the value.
    let cr = LayerShape { shape: PadShape::ChamferedRect { rratio: 0.1, chamfer_ratio: 0.25, corners: 0b0101 }, size: (2 * MM, 2 * MM) };
    let chamfered = Padstack { extra: vec![(LayerId::F_CU, LayerExtra { keepout: Some(cr.clone()), ..Default::default() })], ..Default::default() };
    let cv = chamfered.extra_to_value().unwrap();
    assert_eq!(Padstack::extra_from_value(&Value::decode(&cv.encode()).unwrap())[0].1.keepout, Some(cr));

    // The canonical text of the value decodes back to the same shapes.
    let v = ps.extra_to_value().expect("shapes are set");
    let text = v.encode();
    let back = Value::decode(&text).expect("canonical text");
    assert_eq!(back, v);
    assert_eq!(Padstack::extra_from_value(&back), ps.extra);

    // An unknown layer name or a malformed entry is skipped, not fatal.
    let junk = Value::decode(r#"[{"layer":"Nope.Cu"},{"keepout":"x","layer":"F.Cu"}]"#).unwrap();
    assert!(Padstack::extra_from_value(&junk).iter().all(|(_, e)| *e == LayerExtra::default()));

    // Round-tripped through board text: the shapes of a pad (footprint property) and of a via
    // (board property keyed by uuid) survive write and reload.
    let src = format!("{HEAD}{BODY})\n");
    let orig = board_from_tree(&parse(&src).unwrap(), None).unwrap();
    let mut b = orig.clone();
    b.footprints[0].pads[0].padstack.extra = ps.extra.clone();
    b.vias[0].padstack.extra = chamfered.extra.clone();
    let tree = ticad_core::save::update_tree(&parse(&src).unwrap(), &orig, &b);
    let text = ticad_sexpr::to_kicad_string(&tree, ticad_sexpr::FormatMode::Normal);
    let reread = board_from_tree(&parse(&text).unwrap(), None).unwrap();
    assert_eq!(reread.footprints[0].pads[0].padstack.extra, ps.extra);
    assert_eq!(reread.vias[0].padstack.extra, chamfered.extra);
    assert!(reread.vias[0].padstack.anti_pad_on(LayerId::F_CU).is_none());
    assert_eq!(reread.footprints[0].pads[0].padstack.keepout_on(LayerId::F_CU), Some(&ko));
}
