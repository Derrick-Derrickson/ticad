use ticad_fab::gerber_layer;
use ticad_geom::ItemRef;
use ticad_model::read::from_sexpr;
use ticad_model::*;
use ticad_rules::openings::mask_opening;
use ticad_rules::Side;
use ticad_sexpr::parse;

const PCB_MASK: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (setup (pad_to_mask_clearance 0.05) (solder_paste_margin -0.02))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (37 "F.Mask" user) (38 "B.Mask" user) (39 "F.Paste" user))
  (net 0 "") (net 1 "HV")
  (footprint "lib:R" (layer "F.Cu") (at 0 0) (uuid "fp-u1")
    (property "Reference" "U1")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (net 1 "HV") (solder_mask_margin 0.1))
    (pad "2" smd rect (at 5 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (net 1 "HV"))
  )
  (via (at 10 0) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 0) (uuid "via-0"))
)"#;

// req: REQ_RUL_077
#[test]
fn req_rul_077_mask_expansion_per_scope_pad_and_via_applied_in_gerber() {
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

    let mask = gerber_layer(&b, LayerId::F_MASK, "test");
    // Pad 1 (pad override +0.10mm -> 1.20mm x 1.20mm at x=0)
    assert!(mask.contains("X-600000Y-600000") && mask.contains("X600000Y600000"), "pad override missing:\n{mask}");
    // Pad 2 (rule scope +0.20mm -> 1.40mm x 1.40mm at x=5mm)
    assert!(mask.contains("X4300000Y-700000") && mask.contains("X5700000Y700000"), "rule scope missing:\n{mask}");
    // Via (rule scope +0.15mm -> 1.10mm diameter)
    assert!(mask.contains("C,1.1*%"), "via rule scope aperture missing:\n{mask}");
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
    (pad "2" smd rect (at 5 0) (size 1 2) (layers "F.Cu" "F.Mask" "F.Paste") (solder_paste_margin -0.01) (solder_paste_margin_ratio -0.15))
  )
  (footprint "lib:R" (layer "F.Cu") (at 10 0) (uuid "fp-u2")
    (property "Reference" "U2")
    (pad "1" smd rect (at 0 0) (size 1 2) (layers "F.Cu" "F.Mask" "F.Paste"))
  )
)"#;

// req: REQ_RUL_085
#[test]
fn req_rul_085_paste_margin_absolute_and_ratio_per_scope_footprint_and_pad_applied_in_gerber() {
    let mut b = from_sexpr(&parse(PCB_PASTE).unwrap()).unwrap();
    b.custom_rules = r#"
(rule u2_paste
  (condition "A.Component == 'U2'")
  (constraint solder_paste_abs_margin (opt -0.05mm))
  (constraint solder_paste_rel_margin (opt -10%)))
"#
    .to_owned();

    let paste = gerber_layer(&b, LayerId::F_PASTE, "test");
    // U1 pad 1 (footprint override: -0.04 - 0.05 = -0.09mm -> 0.82 x 1.82 at x=0)
    assert!(paste.contains("X-410000Y-910000") && paste.contains("X410000Y910000"), "footprint override missing:\n{paste}");
    // U1 pad 2 (pad override: -0.01 - 0.15 = -0.16mm -> 0.68 x 1.68 at x=5mm)
    assert!(paste.contains("X4660000Y-840000") && paste.contains("X5340000Y840000"), "pad override missing:\n{paste}");
    // U2 pad 1 (rule scope: -0.05 - 0.10 = -0.15mm -> 0.70 x 1.70 at x=10mm)
    assert!(paste.contains("X9650000Y-850000") && paste.contains("X10350000Y850000"), "rule scope missing:\n{paste}");
}

#[test]
fn negative_margin_omits_aperture_in_gerber_no_panic() {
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

    let mask = gerber_layer(&b, LayerId::F_MASK, "test");
    assert!(!mask.contains("X0Y0D03"), "shrunk via should not flash:\n{mask}");
    assert!(!mask.contains("X-600000"), "shrunk pad should not draw:\n{mask}");
    let paste = gerber_layer(&b, LayerId::F_PASTE, "test");
    assert!(!paste.contains("X-480000"), "shrunk paste should not draw:\n{paste}");
}

#[test]
fn custom_pad_line_primitive_mask_opening_matches_gerber_extent() {
    let pcb = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (setup (pad_to_mask_clearance 0.1))
  (layers (0 "F.Cu" signal) (37 "F.Mask" user))
  (net 0 "")
  (footprint "lib:Custom" (layer "F.Cu") (at 0 0) (uuid "fp-c1")
    (property "Reference" "J1")
    (pad "1" smd custom (at 0 0) (size 0.5 0.5) (layers "F.Cu" "F.Mask")
      (options (clearance outline) (anchor rect))
      (primitives
        (gr_line (start 0 0) (end 2 0) (width 0.4))
      )
    )
  )
)"#;
    let b = from_sexpr(&parse(pcb).unwrap()).unwrap();
    let poly = mask_opening(&b, ItemRef::Pad { fp: 0, pad: 0 }, Side::Top);
    let mut min_x = Nm::MAX;
    let mut max_x = Nm::MIN;
    let mut min_y = Nm::MAX;
    let mut max_y = Nm::MIN;
    for ring in poly.rings() {
        for pt in ring {
            min_x = min_x.min(pt.x.round() as Nm);
            max_x = max_x.max(pt.x.round() as Nm);
            min_y = min_y.min(pt.y.round() as Nm);
            max_y = max_y.max(pt.y.round() as Nm);
        }
    }
    // Anchor rect 0.5x0.5 grown by 0.1 -> [-0.35, 0.35]; line (0,0)-(2,0) width 0.4 grown by 0.1 -> width 0.6 -> x up to 2.30mm
    assert_eq!(min_x, -350_000);
    assert!((max_x - 2_300_000).abs() <= 2_000, "max_x={max_x}");
    assert_eq!(min_y, -350_000);
    assert_eq!(max_y, 350_000);

    let mask = gerber_layer(&b, LayerId::F_MASK, "test");
    // With aperture_macros = true by default, the custom pad on F.Mask is written as a %AM macro flash
    // at X0Y0D03* containing the 0.7x0.7mm grown anchor outline and the 0.6mm grown line primitive (0,0)-(2,0) (extent X = 2.0 + 0.3 = 2.3mm).
    assert!(mask.contains("%AMM"), "custom pad macro missing:\n{mask}");
    assert!(mask.contains("X0Y0D03*"), "custom pad flash missing:\n{mask}");
    assert!(mask.contains("20,1,0.6,0,0,2,0,0*"), "grown line primitive missing:\n{mask}");
    assert!(mask.contains("1,1,0.6,2,0*"), "grown line end cap missing:\n{mask}");
    assert!(
        mask.contains("-0.35,0.35,0.35,0.35,0.35,-0.35,-0.35,-0.35"),
        "grown anchor outline missing:\n{mask}"
    );
}
