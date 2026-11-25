//! Per-layer anti-pad, thermal relief and route keep-out shapes of a padstack.

use ticad_model::ext::Value;
use ticad_model::padstack::{LayerExtra, LayerShape, Padstack};
use ticad_model::{LayerId, PadShape};

const MM: i64 = 1_000_000;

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

    // Round-tripped: the canonical text of the value decodes back to the same shapes.
    let v = ps.extra_to_value().expect("shapes are set");
    let text = v.encode();
    let back = Value::decode(&text).expect("canonical text");
    assert_eq!(back, v);
    let read = Padstack::extra_from_value(&back);
    assert_eq!(read, ps.extra);
    let restored = Padstack { extra: read, ..Default::default() };
    assert_eq!(restored.keepout_on(LayerId::F_CU), Some(&ko));
    assert_eq!(restored.anti_pad_on(LayerId::B_CU), Some(&ap));

    // An unknown layer name or a malformed entry is skipped, not fatal.
    let junk = Value::decode(r#"[{"layer":"Nope.Cu"},{"keepout":"x","layer":"F.Cu"}]"#).unwrap();
    assert!(Padstack::extra_from_value(&junk).iter().all(|(_, e)| *e == LayerExtra::default()));
}
