use ticad_geom::poly::Polys;
use ticad_geom::ItemRef;
use ticad_model::read::from_sexpr;
use ticad_model::*;
use ticad_rules::openings::{mask_opening, paste_opening};
use ticad_rules::Side;
use ticad_sexpr::parse;

fn bbox(p: &Polys) -> (Nm, Nm) {
    let mut min_x = Nm::MAX;
    let mut max_x = Nm::MIN;
    let mut min_y = Nm::MAX;
    let mut max_y = Nm::MIN;
    for ring in p.rings() {
        for pt in ring {
            let x = pt.x.round() as Nm;
            let y = pt.y.round() as Nm;
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    (max_x - min_x, max_y - min_y)
}

const PCB_MASK: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (setup (pad_to_mask_clearance 0.05) (solder_paste_margin -0.02))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (37 "F.Mask" user) (38 "B.Mask" user) (39 "F.Paste" user))
  (net 0 "") (net 1 "HV")
  (footprint "lib:R" (layer "F.Cu") (at 0 0) (uuid "fp-u1")
    (property "Reference" "U1")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (net 0 ""))
    (pad "2" smd rect (at 3 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (net 1 "HV") (solder_mask_margin 0.1))
    (pad "3" smd rect (at 6 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (net 1 "HV"))
  )
  (via (at 9 0) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 0) (uuid "via-0"))
)"#;

// req: REQ_RUL_077
#[test]
fn req_rul_077_mask_expansion_per_scope_pad_and_via() {
    let mut b = from_sexpr(&parse(PCB_MASK).unwrap()).unwrap();
    b.vias[0].padstack.protection.top = Some(ticad_model::padstack::SideProtection { open: true, ..Default::default() });
    b.custom_rules = r#"
(rule hv_mask
  (condition "A.NetName == 'HV'")
  (constraint solder_mask_expansion (opt 0.2mm)))
(rule via_mask
  (condition "A.Type == 'Via'")
  (constraint solder_mask_expansion (opt 0.15mm)))
"#
    .to_owned();

    // Pad 0: board default (+0.05mm -> 1.10mm)
    assert_eq!(bbox(&mask_opening(&b, ItemRef::Pad { fp: 0, pad: 0 }, Side::Top)), (1_100_000, 1_100_000));
    // Pad 1: pad override (+0.10mm -> 1.20mm), beats HV custom rule
    assert_eq!(bbox(&mask_opening(&b, ItemRef::Pad { fp: 0, pad: 1 }, Side::Top)), (1_200_000, 1_200_000));
    // Pad 2: HV custom rule (+0.20mm -> 1.40mm)
    assert_eq!(bbox(&mask_opening(&b, ItemRef::Pad { fp: 0, pad: 2 }, Side::Top)), (1_400_000, 1_400_000));

    // Via 0: open on top, custom rule (+0.15mm -> 1.10mm dia)
    let via_open = mask_opening(&b, ItemRef::Via(0), Side::Top);
    assert!(!via_open.is_empty());
    let (vw, vh) = bbox(&via_open);
    assert!((vw - 1_100_000).abs() <= 2_000 && (vh - 1_100_000).abs() <= 2_000, "got ({vw}, {vh})");
    // Bottom side is tented
    assert!(mask_opening(&b, ItemRef::Via(0), Side::Bottom).is_empty());
}

const PCB_PASTE: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (setup (pad_to_mask_clearance 0.05) (solder_paste_margin -0.02))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (37 "F.Mask" user) (39 "F.Paste" user))
  (net 0 "")
  (footprint "lib:R" (layer "F.Cu") (at 0 0) (uuid "fp-u1")
    (property "Reference" "U1")
    (solder_paste_margin -0.04)
    (solder_paste_ratio -0.05)
    (pad "1" smd rect (at 0 0) (size 1 2) (layers "F.Cu" "F.Mask" "F.Paste"))
    (pad "2" smd rect (at 3 0) (size 1 2) (layers "F.Cu" "F.Mask" "F.Paste") (solder_paste_margin -0.01) (solder_paste_margin_ratio -0.15))
  )
  (footprint "lib:R" (layer "F.Cu") (at 6 0) (uuid "fp-u2")
    (property "Reference" "U2")
    (pad "1" smd rect (at 0 0) (size 1 2) (layers "F.Cu" "F.Mask" "F.Paste"))
  )
  (footprint "lib:R" (layer "F.Cu") (at 9 0) (uuid "fp-u3")
    (property "Reference" "U3")
    (pad "1" smd rect (at 0 0) (size 1 2) (layers "F.Cu" "F.Mask" "F.Paste"))
  )
)"#;

// req: REQ_RUL_085
#[test]
fn req_rul_085_paste_margin_absolute_and_ratio_per_scope_footprint_and_pad() {
    let mut b = from_sexpr(&parse(PCB_PASTE).unwrap()).unwrap();
    std::sync::Arc::make_mut(&mut b.rules).pad_to_paste = -20_000;
    b.custom_rules = r#"
(rule u2_paste
  (condition "A.Component == 'U2'")
  (constraint solder_paste_abs_margin (opt -0.05mm))
  (constraint solder_paste_rel_margin (opt -10%)))
"#
    .to_owned();

    // U1 pad 0 (footprint override): -0.04 - 0.05 = -0.09mm -> 0.82 x 1.82
    assert_eq!(bbox(&paste_opening(&b, ItemRef::Pad { fp: 0, pad: 0 }, Side::Top)), (820_000, 1_820_000));
    // U1 pad 1 (pad override): -0.01 - 0.15 = -0.16mm -> 0.68 x 1.68
    assert_eq!(bbox(&paste_opening(&b, ItemRef::Pad { fp: 0, pad: 1 }, Side::Top)), (680_000, 1_680_000));
    // U2 pad 0 (rule scope): -0.05 - 0.10 = -0.15mm -> 0.70 x 1.70
    assert_eq!(bbox(&paste_opening(&b, ItemRef::Pad { fp: 1, pad: 0 }, Side::Top)), (700_000, 1_700_000));
    // U3 pad 0 (board default): -0.02 -> 0.96 x 1.96
    assert_eq!(bbox(&paste_opening(&b, ItemRef::Pad { fp: 2, pad: 0 }, Side::Top)), (960_000, 1_960_000));
}

#[test]
fn negative_margin_removing_opening_gives_empty_polygon_no_panic() {
    let mut b = from_sexpr(&parse(PCB_MASK).unwrap()).unwrap();
    b.vias[0].padstack.protection.top = Some(ticad_model::padstack::SideProtection { open: true, ..Default::default() });
    b.footprints[0].pads[0].mask_margin = Some(-600_000);
    b.footprints[0].pads[0].mask_paste.paste_ratio = Some(-0.6);
    b.custom_rules = r#"
(rule via_shrink
  (condition "A.Type == 'Via'")
  (constraint solder_mask_expansion (opt -0.5mm)))
"#
    .to_owned();

    assert!(mask_opening(&b, ItemRef::Pad { fp: 0, pad: 0 }, Side::Top).is_empty());
    assert!(paste_opening(&b, ItemRef::Pad { fp: 0, pad: 0 }, Side::Top).is_empty());
    assert!(mask_opening(&b, ItemRef::Via(0), Side::Top).is_empty());
}

#[test]
fn precedence_and_disabled_sides_respected() {
    let mut b = from_sexpr(&parse(PCB_MASK).unwrap()).unwrap();
    b.footprints[0].pads[0].mask_paste.mask_on.front = Some(false);
    b.custom_rules = r#"
(rule first
  (constraint solder_mask_expansion (opt 0.08mm)))
(rule second
  (constraint solder_mask_expansion (opt 0.12mm)))
"#
    .to_owned();

    // Disabled mask_on -> empty
    assert!(mask_opening(&b, ItemRef::Pad { fp: 0, pad: 0 }, Side::Top).is_empty());
    // Bottom side of F.Cu-only SMD pad -> empty
    assert!(mask_opening(&b, ItemRef::Pad { fp: 0, pad: 2 }, Side::Bottom).is_empty());
    // Later custom rule (0.12mm) beats earlier (0.08mm)
    assert_eq!(bbox(&mask_opening(&b, ItemRef::Pad { fp: 0, pad: 2 }, Side::Top)), (1_240_000, 1_240_000));
}
