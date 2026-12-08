//! T1.114: solder mask and paste per pad, footprint and board, and independent paste apertures.

use ticad_geom::index::CopperIndex;
use ticad_model::pad::{resolve_mask_paste, SideSetting};
use ticad_model::read::board_from_tree;
use ticad_model::reflect::{Reflect, Value};
use ticad_model::*;
use ticad_sexpr::parse;

const MM: Nm = 1_000_000;

const HEAD: &str = r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (3 "B.Mask" user) (13 "F.Paste" user) (15 "B.Paste" user) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "A")
"#;

fn board(pads: &str) -> Board {
    board_src("", &format!("(footprint \"X\" (layer \"F.Cu\") (at 0 0) (uuid \"f\") {pads})"))
}

/// A board from `setup` nodes and footprint nodes, after the layer and net table.
fn board_src(setup: &str, footprints: &str) -> Board {
    let src = format!("{HEAD}{setup}\n{footprints}\n)\n");
    board_from_tree(&parse(&src).unwrap(), None).unwrap()
}

/// One 1 mm square SMD pad on the front copper, mask and paste.
const SQUARE: &str = r#"(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (net "A"))"#;

/// The G36 region count of a Gerber layer: one per filled pad outline.
fn regions(b: &Board, l: LayerId) -> usize {
    ticad_fab::gerber_layer(b, l, "t").matches("G36*").count()
}

// req: REQ_LIB_016
#[test]
fn req_lib_016_mask_and_paste_settings_per_pad_with_defaults() {
    let mut b = board(SQUARE);
    // Board level: unset pad, unset footprint, so the board's values apply. They are not zero,
    // so a fall-through to zero would show.
    let rules = std::sync::Arc::make_mut(&mut b.rules);
    rules.pad_to_mask = MM / 100;
    rules.pad_to_paste = MM / 50;
    rules.pad_to_paste_ratio = 0.25;
    let fp = &b.footprints[0];
    let v = resolve_mask_paste(&b, fp, &fp.pads[0]);
    assert_eq!(v.mask_margin, MM / 100);
    assert_eq!((v.paste_margin, v.paste_ratio), (MM / 50, 0.25));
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
    assert_eq!(v.paste_margin, MM / 50, "unset absolute margin falls back to the board's");
    assert!((v.paste_ratio - 0.1).abs() < 1e-12, "the pad's ratio overrides the board's 0.25");

    // The pad-level mask switch reaches the Gerber output: the back mask is not drawn.
    let mut b3 = board(r#"(pad "1" smd rect (at 0 0) (size 1 1) (layers "B.Cu" "B.Mask") (net "A"))"#);
    assert_eq!(regions(&b3, LayerId::B_MASK), 1);
    b3.footprints[0].pads[0].mask_paste.mask_on = SideSetting { front: None, back: Some(false) };
    assert_eq!(regions(&b3, LayerId::B_MASK), 0);
}

// req: REQ_LIB_016
#[test]
fn req_lib_016_paste_ratio_reaches_the_gerber_output() {
    // A 1 mm pad: a ratio of 0.25 is a 0.25 mm expansion of its short side, the same as an
    // absolute margin of 0.25 mm, whether the ratio is the pad's or the board's.
    let plain = board(SQUARE);
    let mut by_pad = board(SQUARE);
    by_pad.footprints[0].pads[0].mask_paste.paste_ratio = Some(0.25);
    let mut by_board = board(SQUARE);
    std::sync::Arc::make_mut(&mut by_board.rules).pad_to_paste_ratio = 0.25;
    let mut by_margin = board(SQUARE);
    by_margin.footprints[0].pads[0].mask_paste.paste_margin = Some(MM / 4);
    let paste = |b: &Board| ticad_fab::gerber_layer(b, LayerId::F_PASTE, "p");
    assert_ne!(paste(&by_pad), paste(&plain), "the ratio enlarges the paste opening");
    assert_eq!(paste(&by_pad), paste(&by_margin));
    assert_eq!(paste(&by_board), paste(&by_margin));
}

// req: REQ_LIB_016
#[test]
fn req_lib_016_paste_and_side_settings_are_edit_properties() {
    let mut b = board(SQUARE);
    let p = &mut b.footprints[0].pads[0];
    p.set("Paste_Ratio", Value::OptFloat(Some(0.1))).unwrap();
    p.set("Paste_Margin", Value::OptLength(Some(MM / 20))).unwrap();
    p.set("Mask_Back", Value::Str("off".into())).unwrap();
    p.set("Paste_Front", Value::Str("on".into())).unwrap();
    assert_eq!(p.mask_paste.paste_ratio, Some(0.1));
    assert_eq!(p.mask_paste.paste_margin, Some(MM / 20));
    assert_eq!(p.get("Mask_Back").unwrap(), Value::Str("off".into()));
    assert_eq!(p.get("Mask_Front").unwrap(), Value::Str(String::new()), "empty is unset");
    assert_eq!(p.get("Paste_Front").unwrap(), Value::Str("on".into()));
    assert!(p.set("Mask_Back", Value::Str("maybe".into())).is_err());
    let f = &mut b.footprints[0];
    f.set("Mask_Margin", Value::OptLength(Some(MM / 5))).unwrap();
    f.set("Paste_Ratio", Value::OptFloat(Some(-0.125))).unwrap();
    f.set("Paste_Back", Value::Str("off".into())).unwrap();
    assert_eq!(f.overrides.mask_margin, Some(MM / 5));
    assert_eq!(f.mask_paste.paste_ratio, Some(-0.125));
    assert_eq!(f.mask_paste.paste_on.back, Some(false));
}

// req: REQ_BRD_078
#[test]
fn req_brd_078_kicad_footprint_and_board_margins_are_read() {
    // Footprint X sets its own mask and paste margins; its second pad overrides two of them. The
    // footprint Y sets nothing, so the board's values apply to it.
    let b = board_src(
        r#"(setup (pad_to_mask_clearance 0.01) (pad_to_paste_clearance 0.03) (pad_to_paste_clearance_ratio 0.1))"#,
        r#"(footprint "X" (layer "F.Cu") (at 0 0) (uuid "f") (solder_mask_margin 0.05) (solder_paste_margin -0.02) (solder_paste_margin_ratio -0.125)
             (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (net "A"))
             (pad "2" smd rect (at 2 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (net "A") (solder_mask_margin 0) (solder_paste_margin_ratio 0.2)))
           (footprint "Y" (layer "F.Cu") (at 5 0) (uuid "g")
             (pad "3" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (net "A")))"#,
    );
    let (x, y) = (&b.footprints[0], &b.footprints[1]);
    assert_eq!(x.overrides.mask_margin, Some(50_000));
    assert_eq!(x.overrides.paste_margin, Some(-20_000));
    assert_eq!(x.mask_paste.paste_ratio, Some(-0.125));
    let v = resolve_mask_paste(&b, x, &x.pads[0]);
    assert_eq!((v.mask_margin, v.paste_margin, v.paste_ratio), (50_000, -20_000, -0.125), "footprint level");
    let v = resolve_mask_paste(&b, x, &x.pads[1]);
    assert_eq!((v.mask_margin, v.paste_margin, v.paste_ratio), (0, -20_000, 0.2), "pad level over footprint");
    let v = resolve_mask_paste(&b, y, &y.pads[0]);
    assert_eq!((v.mask_margin, v.paste_margin, v.paste_ratio), (10_000, 30_000, 0.1), "board level");
    assert_eq!(b.rules.pad_to_paste, 30_000);
    assert_eq!(b.rules.pad_to_paste_ratio, 0.1);
}

// req: REQ_BRD_078
#[test]
fn req_brd_078_footprint_and_pad_override_board_mask_and_paste() {
    let mut b = board(
        r#"(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (net "A"))
           (pad "2" smd rect (at 2 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (net "A"))"#,
    );
    std::sync::Arc::make_mut(&mut b.rules).pad_to_mask = MM / 50;
    b.footprints[0].overrides.mask_margin = Some(MM / 5);
    b.footprints[0].overrides.paste_margin = Some(MM / 4);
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
    b.footprints[0].overrides.mask_margin = None;
    b.footprints[0].pads[0].mask_margin = None;
    let fp = &b.footprints[0];
    assert_eq!(resolve_mask_paste(&b, fp, &fp.pads[0]).mask_margin, MM / 50);
    // The Gerber mask opening follows the pad's resolved expansion: a larger pad on F.Mask.
    let plain = ticad_fab::gerber_layer(&b, LayerId::F_MASK, "m");
    b.footprints[0].pads[0].mask_margin = Some(MM);
    assert_ne!(ticad_fab::gerber_layer(&b, LayerId::F_MASK, "m"), plain);
}

/// Bounding boxes (x0, x1, y0, y1, nm) of the G36 regions in a Gerber layer file.
fn region_boxes(gerber: &str) -> Vec<(i64, i64, i64, i64)> {
    let mut out = Vec::new();
    let mut cur: Option<(i64, i64, i64, i64)> = None;
    for line in gerber.lines() {
        if line.starts_with("G36*") {
            cur = Some((i64::MAX, i64::MIN, i64::MAX, i64::MIN));
            continue;
        }
        if line.starts_with("G37*") {
            out.push(cur.take().expect("G37 without G36"));
            continue;
        }
        let Some(bx) = cur.as_mut() else { continue };
        // Coordinates are `X<nm>Y<nm>D0n*`.
        let (mut x, mut y) = (None, None);
        if let Some(i) = line.find('X') {
            let rest = &line[i + 1..];
            let end = rest.find(|c: char| !(c == '-' || c.is_ascii_digit())).unwrap_or(rest.len());
            x = rest[..end].parse::<i64>().ok();
        }
        if let Some(i) = line.find('Y') {
            let rest = &line[i + 1..];
            let end = rest.find(|c: char| !(c == '-' || c.is_ascii_digit())).unwrap_or(rest.len());
            y = rest[..end].parse::<i64>().ok();
        }
        if let Some(x) = x {
            bx.0 = bx.0.min(x);
            bx.1 = bx.1.max(x);
        }
        if let Some(y) = y {
            bx.2 = bx.2.min(y);
            bx.3 = bx.3.max(y);
        }
    }
    out
}

// req: REQ_LIB_017
#[test]
fn req_lib_017_window_pane_paste_apertures_without_connectivity() {
    // A thermal pad on net A with no paste of its own, and four aperture-only paste windows
    // grouped with it: they carry no net and no copper.
    let mut b = board(
        r#"(pad "1" smd rect (at 0 0) (size 3 3) (layers "F.Cu" "F.Mask") (net "A"))
           (pad "" smd rect (at -0.8 -0.8) (size 1 1) (layers "F.Paste"))
           (pad "" smd rect (at 0.8 -0.8) (size 1 1) (layers "F.Paste"))
           (pad "" smd rect (at -0.8 0.8) (size 1 1) (layers "F.Paste"))
           (pad "" smd rect (at 0.8 0.8) (size 1 1) (layers "F.Paste"))"#,
    );
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Rect {
            a: Point::new(-20 * MM, -20 * MM),
            b: Point::new(20 * MM, 20 * MM),
        }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: "outline".into(),
    });
    let pads = &b.footprints[0].pads;
    assert!(pads[1..].iter().all(|p| p.kind == PadKind::Aperture && p.net.is_none()));
    let idx = CopperIndex::build(&b);
    assert!(idx.items.iter().all(|c| match c.item {
        ticad_geom::ItemRef::Pad { pad, .. } => pad == 0,
        _ => true,
    }));
    assert_eq!(regions(&b, LayerId::F_CU), 1, "only the thermal pad is copper");

    // The paste Gerber carries four 1 mm openings at the window centres, and nothing else.
    let paste = region_boxes(&ticad_fab::gerber_layer(&b, LayerId::F_PASTE, "p"));
    assert_eq!(paste.len(), 4, "{paste:?}");
    let mut centres: Vec<(i64, i64)> = paste.iter().map(|r| ((r.0 + r.1) / 2, (r.2 + r.3) / 2)).collect();
    centres.sort();
    assert_eq!(centres, [(-800_000, -800_000), (-800_000, 800_000), (800_000, -800_000), (800_000, 800_000)]);
    for r in &paste {
        assert_eq!((r.1 - r.0, r.3 - r.2), (MM, MM), "window is 1 mm square");
    }
    // The copper Gerber is the 3 mm thermal pad only: no window is cut into copper.
    let cu = region_boxes(&ticad_fab::gerber_layer(&b, LayerId::F_CU, "c"));
    assert_eq!(cu.len(), 1, "{cu:?}");
    assert_eq!((cu[0].1 - cu[0].0, cu[0].3 - cu[0].2), (3 * MM, 3 * MM));

    // The mask Gerber has only the thermal pad's opening (its mask expansion around the 3 mm pad);
    // the paste-only windows add no mask region.
    let mask = region_boxes(&ticad_fab::gerber_layer(&b, LayerId::F_MASK, "m"));
    assert_eq!(mask.len(), 1, "{mask:?}");
    let fp = &b.footprints[0];
    let margin = resolve_mask_paste(&b, fp, &fp.pads[0]).mask_margin;
    let m = mask[0];
    assert_eq!((m.0, m.1, m.2, m.3), (-(3 * MM / 2 + margin), 3 * MM / 2 + margin, -(3 * MM / 2 + margin), 3 * MM / 2 + margin), "{mask:?}");

    // DRC: the windows are not copper, so they raise no clearance or connectivity error.
    let v = ticad_drc::run(&b, &idx, &ticad_drc::DrcOptions::default());
    assert!(v.is_empty(), "{:?}", v.iter().map(|x| format!("{x:?}")).collect::<Vec<_>>());
}

#[test]
fn kicad10_nested_setup_tenting_controls_via_mask_openings() {
    let via = r#"(via (at 5 5) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "v1"))"#;
    let flashes = |gerber: &str| gerber.lines().filter(|l| l.ends_with("D03*")).count();

    // Tented on both sides in KiCad 10 nested form -> no mask openings on either side.
    let tented_both = board_src("(setup (tenting (front yes) (back yes)))", via);
    assert!(tented_both.rules.tent_vias_front);
    assert!(tented_both.rules.tent_vias_back);
    assert_eq!(flashes(&ticad_fab::gerber_layer(&tented_both, LayerId::F_MASK, "f")), 0);
    assert_eq!(flashes(&ticad_fab::gerber_layer(&tented_both, LayerId::B_MASK, "b")), 0);

    // Front tented, back untented -> back mask opening only.
    let front_only = board_src("(setup (tenting (front yes) (back no)))", via);
    assert!(front_only.rules.tent_vias_front);
    assert!(!front_only.rules.tent_vias_back);
    assert_eq!(flashes(&ticad_fab::gerber_layer(&front_only, LayerId::F_MASK, "f")), 0);
    assert_eq!(flashes(&ticad_fab::gerber_layer(&front_only, LayerId::B_MASK, "b")), 1);

    // Untented on both sides -> mask openings on both sides.
    let untented_both = board_src("(setup (tenting (front no) (back no)))", via);
    assert!(!untented_both.rules.tent_vias_front);
    assert!(!untented_both.rules.tent_vias_back);
    assert_eq!(flashes(&ticad_fab::gerber_layer(&untented_both, LayerId::F_MASK, "f")), 1);
    assert_eq!(flashes(&ticad_fab::gerber_layer(&untented_both, LayerId::B_MASK, "b")), 1);
}
