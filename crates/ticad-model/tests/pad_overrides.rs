//! T1.113: per-pad zone connection and thermal spoke overrides, and footprint-level overrides of
//! clearance, mask and paste margins and zone connection that apply to every pad unless the pad
//! sets its own value.

use ticad_core::save::update_tree;
use ticad_model::board::{Board, ZoneConnection};
use ticad_model::layer::LayerId;
use ticad_model::read::{board_from_tree, parse_parallel};
use ticad_model::units::Point;

const MM: i64 = 1_000_000;

/// A 40 x 30 mm copper pour on net 1 (thermal gap and bridge width 0.5 mm) and footprint U1 with
/// two SMD pads of net 1 on it, at (10, 15) and (30, 15). `extra_a` is written into pad 1 only.
fn board_src(extra_a: &str) -> String {
    format!(
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal))
	(setup (pad_to_mask_clearance 0))
	(net 0 "") (net 1 "GND")
	(zone (net 1) (net_name "GND") (layer "F.Cu") (uuid "33333333-aaaa-4bbb-8ccc-000000000001") (name "pour") (hatch edge 0.5) (connect_pads (clearance 0)) (min_thickness 0.25) (fill yes (thermal_gap 0.5) (thermal_bridge_width 0.5))
		(polygon (pts (xy 0 0) (xy 40 0) (xy 40 30) (xy 0 30)))
	)
	(footprint "test:two" (layer "F.Cu") (uuid "33333333-aaaa-4bbb-8ccc-000000000002") (at 0 0)
		(property "Reference" "U1" (at 0 0 0) (layer "F.SilkS"))
		(property "Value" "T" (at 0 0 0) (layer "F.Fab"))
		(attr smd)
		(pad "1" smd rect (at 10 15) (size 2 2) (layers "F.Cu" "F.Mask" "F.Paste") (net 1 "GND") {extra_a} (uuid "33333333-aaaa-4bbb-8ccc-000000000003"))
		(pad "2" smd rect (at 30 15) (size 2 2) (layers "F.Cu" "F.Mask" "F.Paste") (net 1 "GND") (uuid "33333333-aaaa-4bbb-8ccc-000000000004"))
	)
)
"#
    )
}

fn board(src: &str) -> Board {
    board_from_tree(&parse_parallel(src).expect("parse"), None).expect("read")
}

/// The fill of the board's only zone.
fn fills(b: &Board) -> Vec<(LayerId, Vec<Point>)> {
    ticad_zone::fill_all(b).0.swap_remove(0)
}

/// The sorted fill vertices within `r` of `c`: what the fill looks like around one pad.
fn vertices_near(fill: &[(LayerId, Vec<Point>)], c: Point, r: i64) -> Vec<(i64, i64)> {
    let mut v: Vec<(i64, i64)> = fill
        .iter()
        .flat_map(|(_, ring)| ring.iter())
        .filter(|p| {
            let (dx, dy) = (p.x - c.x, p.y - c.y);
            dx * dx + dy * dy <= r * r
        })
        .map(|p| (p.x, p.y))
        .collect();
    v.sort();
    v
}

fn at(x: i64, y: i64) -> Point {
    Point { x: x * MM, y: y * MM }
}

// req: REQ_LIB_009
#[test]
fn req_lib_009_pad_zone_connection_and_spoke_overrides() {
    let base = fills(&board(&board_src("")));
    let (pad1, pad2) = (at(10, 15), at(30, 15));
    let near1 = vertices_near(&base, pad1, 4 * MM);
    let near2 = vertices_near(&base, pad2, 4 * MM);
    assert!(!near1.is_empty(), "the pour must reach pad 1");
    for extra in ["(zone_connect 2)", "(zone_connect 0)", "(thermal_gap 1.0)", "(thermal_bridge_width 1.0)", "(thermal_bridge_angle 45)"] {
        let b = board(&board_src(extra));
        let changed = fills(&b);
        assert_ne!(vertices_near(&changed, pad1, 4 * MM), near1, "{extra} must change the fill at pad 1");
        assert_eq!(vertices_near(&changed, pad2, 4 * MM), near2, "{extra} must not change the fill at pad 2");
    }
}

// req: REQ_LIB_053
#[test]
fn req_lib_053_footprint_overrides_apply_unless_pad_overrides() {
    let src = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (31 "B.Cu" signal))
	(net 0 "")
	(footprint "test:two" (layer "F.Cu") (uuid "44444444-aaaa-4bbb-8ccc-000000000002") (at 0 0)
		(clearance 0.4) (zone_connect 2) (solder_mask_margin 0.1) (solder_paste_margin 0.05)
		(property "Reference" "U1" (at 0 0 0) (layer "F.SilkS"))
		(property "Value" "T" (at 0 0 0) (layer "F.Fab"))
		(pad "1" smd rect (at 10 15) (size 2 2) (layers "F.Cu") (uuid "44444444-aaaa-4bbb-8ccc-000000000003"))
		(pad "2" smd rect (at 30 15) (size 2 2) (layers "F.Cu") (clearance 0.2) (zone_connect 0) (solder_mask_margin 0.3) (uuid "44444444-aaaa-4bbb-8ccc-000000000004"))
	)
)
"#;
    let b = board(src);
    let fp = &b.footprints[0];
    // The footprint keeps its overrides; they are not copied onto the pads at load.
    assert_eq!(fp.overrides.clearance, Some(400_000));
    assert_eq!(fp.pads[0].clearance, None);
    assert_eq!(fp.pads[0].zone_connect, None);
    let (e1, e2) = (fp.pads[0].effective(fp), fp.pads[1].effective(fp));
    // Pad 1 takes every value from the footprint; pad 2 keeps its own clearance, zone connection
    // and mask margin and takes the footprint's paste margin.
    assert_eq!(e1.clearance, Some(400_000));
    assert_eq!(e1.zone_connect, Some(ZoneConnection::Full));
    assert_eq!(e1.mask_margin, Some(100_000));
    assert_eq!(e2.clearance, Some(200_000));
    assert_eq!(e2.zone_connect, Some(ZoneConnection::None));
    assert_eq!(e2.mask_margin, Some(300_000));
    assert_eq!(e1.paste_margin, Some(50_000));
    assert_eq!(e2.paste_margin, Some(50_000));

    // Saving a footprint override writes it on the footprint, and no pad gains a copy of it.
    let tree = parse_parallel(src).unwrap();
    let orig = board_from_tree(&tree, None).unwrap();
    let mut edited = orig.clone();
    edited.footprints[0].overrides.clearance = Some(500_000);
    let out = update_tree(&tree, &orig, &edited);
    let reread = board_from_tree(&out, None).unwrap();
    let fp_node = out.children("footprint").next().unwrap();
    assert_eq!(fp_node.child("clearance").and_then(|c| c.arg(0)).and_then(|a| a.as_f64()), Some(0.5));
    assert!(fp_node.children("pad").next().unwrap().child("clearance").is_none());
    assert_eq!(reread.footprints[0].overrides.clearance, Some(500_000));
    assert_eq!(reread.footprints[0].pads[0].clearance, None);
    assert_eq!(reread.footprints[0].pads[1].clearance, Some(200_000));
}
