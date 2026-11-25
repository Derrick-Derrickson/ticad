//! T1.114: solder mask and paste per pad, footprint and board, and independent paste apertures.

use ticad_geom::index::CopperIndex;
use ticad_model::pad::{resolve_mask_paste, SideSetting};
use ticad_model::read::board_from_tree;
use ticad_model::*;
use ticad_sexpr::parse;

const MM: Nm = 1_000_000;

const HEAD: &str = r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (3 "B.Mask" user) (13 "F.Paste" user) (15 "B.Paste" user) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "A")
"#;

fn board(pads: &str) -> Board {
    let src = format!("{HEAD}(footprint \"X\" (layer \"F.Cu\") (at 0 0) (uuid \"f\") {pads}))\n");
    board_from_tree(&parse(&src).unwrap(), None).unwrap()
}

/// The G36 region count of a Gerber layer: one per filled pad outline.
fn regions(b: &Board, l: LayerId) -> usize {
    ticad_fab::gerber_layer(b, l, "t").matches("G36*").count()
}

// req: REQ_LIB_016
#[test]
fn req_lib_016_mask_and_paste_settings_per_pad_with_defaults() {
    let mut b = board(r#"(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (net "A"))"#);
    // Board level: unset pad, unset footprint, so the board's values apply.
    std::sync::Arc::make_mut(&mut b.rules).pad_to_mask = 0;
    let fp = &b.footprints[0];
    let v = resolve_mask_paste(&b, fp, &fp.pads[0]);
    assert_eq!(v.mask_margin, 0);
    assert_eq!((v.paste_margin, v.paste_ratio), (0, 0.0));
    assert_eq!(v.mask_on, [true, true]);
    assert_eq!(v.paste_on, [true, true]);

    // Pad level: absolute paste margin, ratio paste, mask margin and a side switched off.
    let pad = &mut b.footprints[0].pads[0];
    pad.mask_margin = Some(MM / 10);
    pad.mask_paste.paste_margin = Some(MM / 20);
    pad.mask_paste.mask_on = SideSetting { front: None, back: Some(false) };
    let fp = &b.footprints[0];
    let v = resolve_mask_paste(&b, fp, &fp.pads[0]);
    assert_eq!(v.mask_margin, MM / 10);
    assert_eq!(v.paste_margin, MM / 20);
    assert_eq!(v.mask_on, [true, false], "front stays on (unset); the back is switched off by the pad");
    let mut b2 = b.clone();
    b2.footprints[0].pads[0].mask_paste.paste_margin = None;
    b2.footprints[0].pads[0].mask_paste.paste_ratio = Some(0.1);
    let fp = &b2.footprints[0];
    let v = resolve_mask_paste(&b2, fp, &fp.pads[0]);
    assert_eq!(v.paste_margin, 0);
    assert!((v.paste_ratio - 0.1).abs() < 1e-12, "ratio paste is kept");

    // The pad-level mask switch reaches the Gerber output: the back mask is not drawn.
    let mut b3 = board(r#"(pad "1" smd rect (at 0 0) (size 1 1) (layers "B.Cu" "B.Mask") (net "A"))"#);
    assert_eq!(regions(&b3, LayerId::B_MASK), 1);
    b3.footprints[0].pads[0].mask_paste.mask_on = SideSetting { front: None, back: Some(false) };
    assert_eq!(regions(&b3, LayerId::B_MASK), 0);
}

// req: REQ_BRD_078
#[test]
fn req_brd_078_footprint_and_pad_override_board_mask_and_paste() {
    let mut b = board(
        r#"(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (net "A"))
           (pad "2" smd rect (at 2 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (net "A"))"#,
    );
    std::sync::Arc::make_mut(&mut b.rules).pad_to_mask = MM / 50;
    b.footprints[0].mask_margin = Some(MM / 5);
    b.footprints[0].mask_paste.paste_margin = Some(MM / 4);
    b.footprints[0].mask_paste.paste_ratio = Some(0.5);
    b.footprints[0].mask_paste.paste_on = SideSetting { front: Some(false), back: None };
    // Pad 1 inherits everything from the footprint.
    let fp = &b.footprints[0];
    let inherit = resolve_mask_paste(&b, fp, &fp.pads[0]);
    assert_eq!(inherit.mask_margin, MM / 5, "footprint overrides board");
    assert_eq!(inherit.paste_margin, MM / 4);
    assert_eq!(inherit.paste_ratio, 0.5);
    assert_eq!(inherit.paste_on, [false, true]);
    // Pad 2 overrides the footprint's mask margin and paste switch.
    b.footprints[0].pads[1].mask_margin = Some(0);
    b.footprints[0].pads[1].mask_paste.paste_on = SideSetting { front: Some(true), back: None };
    let fp = &b.footprints[0];
    let own = resolve_mask_paste(&b, fp, &fp.pads[1]);
    assert_eq!(own.mask_margin, 0, "pad overrides footprint");
    assert_eq!(own.paste_on, [true, true], "pad overrides footprint's paste switch");
    assert_eq!(own.paste_margin, MM / 4, "unset pad field still inherits");
    // Without any override the board's mask margin applies (the footprint cleared).
    b.footprints[0].mask_margin = None;
    b.footprints[0].pads[0].mask_margin = None;
    let fp = &b.footprints[0];
    assert_eq!(resolve_mask_paste(&b, fp, &fp.pads[0]).mask_margin, MM / 50);
    // The Gerber mask opening follows the pad's resolved expansion: a larger pad on F.Mask.
    let plain = ticad_fab::gerber_layer(&b, LayerId::F_MASK, "m");
    b.footprints[0].pads[0].mask_margin = Some(MM);
    assert_ne!(ticad_fab::gerber_layer(&b, LayerId::F_MASK, "m"), plain);
}

// req: REQ_LIB_017
#[test]
fn req_lib_017_window_pane_paste_apertures_without_connectivity() {
    // A thermal pad on net A with no paste of its own, and four aperture-only paste windows
    // grouped with it: they carry no net and no copper.
    let b = board(
        r#"(pad "1" smd rect (at 0 0) (size 3 3) (layers "F.Cu" "F.Mask") (net "A"))
           (pad "" smd rect (at -0.8 -0.8) (size 1 1) (layers "F.Paste"))
           (pad "" smd rect (at 0.8 -0.8) (size 1 1) (layers "F.Paste"))
           (pad "" smd rect (at -0.8 0.8) (size 1 1) (layers "F.Paste"))
           (pad "" smd rect (at 0.8 0.8) (size 1 1) (layers "F.Paste"))"#,
    );
    let pads = &b.footprints[0].pads;
    assert!(pads[1..].iter().all(|p| p.kind == PadKind::Aperture && p.net.is_none()));
    let idx = CopperIndex::build(&b);
    assert!(idx.items.iter().all(|c| match c.item {
        ticad_geom::ItemRef::Pad { pad, .. } => pad == 0,
        _ => true,
    }));
    assert_eq!(regions(&b, LayerId::F_PASTE), 4, "one paste opening per window");
    assert_eq!(regions(&b, LayerId::F_CU), 1, "only the thermal pad is copper");
}
