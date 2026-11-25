//! T1.085: pad types, fabrication property and castellation.

use ticad_geom::index::CopperIndex;
use ticad_geom::ItemRef;
use ticad_model::read::board_from_tree;
use ticad_model::*;
use ticad_sexpr::parse;

const HEAD: &str = r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (1 "F.Mask" user) (13 "F.Paste" user) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "A")
"#;

fn board(pads: &str) -> Board {
    let src = format!("{HEAD}(footprint \"X\" (layer \"F.Cu\") (at 0 0) (uuid \"f\") {pads}))\n");
    board_from_tree(&parse(&src).unwrap(), None).unwrap()
}

// req: REQ_LIB_010
#[test]
fn req_lib_010_pad_types_including_aperture_only() {
    let b = board(
        r#"(pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu" "*.Mask") (net "A"))
           (pad "2" smd rect (at 2 0) (size 1 1) (layers "F.Cu" "F.Mask" "F.Paste") (net "A"))
           (pad "" np_thru_hole circle (at 4 0) (size 1 1) (drill 1) (layers "*.Cu" "*.Mask"))
           (pad "3" smd rect (at 6 0) (size 1 1) (layers "F.Mask" "F.Paste") (net "A"))
           (pad "4" connect rect (at 8 0) (size 1 1) (layers "F.Cu") (net "A"))"#,
    );
    let kinds: Vec<PadKind> = b.footprints[0].pads.iter().map(|p| p.kind).collect();
    assert_eq!(kinds, [PadKind::ThruHole, PadKind::Smd, PadKind::NpThruHole, PadKind::Aperture, PadKind::Connect]);
    // The aperture-only pad (index 3) has no copper item in the index; the others do.
    let idx = CopperIndex::build(&b);
    assert!(!idx.items.iter().any(|c| matches!(c.item, ItemRef::Pad { fp: 0, pad: 3 })));
    assert!(idx.items.iter().any(|c| matches!(c.item, ItemRef::Pad { fp: 0, pad: 1 })));
    // Even when its layer set names copper, an aperture-only pad contributes no copper.
    let mut b2 = b.clone();
    b2.footprints[0].pads[3].layers = LayerSet::single(LayerId::F_CU).union(LayerSet::single(LayerId::F_PASTE));
    let idx2 = CopperIndex::build(&b2);
    assert!(!idx2.items.iter().any(|c| matches!(c.item, ItemRef::Pad { fp: 0, pad: 3 })));
    assert_eq!(PadKind::Aperture.label(), "Aperture only");
}

// req: REQ_LIB_018
#[test]
fn req_lib_018_one_fabrication_property_per_pad() {
    let b = board(
        r#"(pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (property pad_prop_bga))
           (pad "2" smd rect (at 2 0) (size 1 1) (layers "F.Cu") (property pad_prop_fiducial_glob))
           (pad "3" smd rect (at 4 0) (size 1 1) (layers "F.Cu") (property pad_prop_fiducial_loc))
           (pad "4" smd rect (at 6 0) (size 1 1) (layers "F.Cu") (property pad_prop_testpoint))
           (pad "5" smd rect (at 8 0) (size 1 1) (layers "F.Cu") (property pad_prop_heatsink))
           (pad "6" smd rect (at 10 0) (size 1 1) (layers "F.Cu") (property pad_prop_castellated))
           (pad "7" smd rect (at 12 0) (size 1 1) (layers "F.Cu") (property pad_prop_mechanical))
           (pad "8" smd rect (at 14 0) (size 1 1) (layers "F.Cu") (property pad_prop_pressfit))
           (pad "9" smd rect (at 16 0) (size 1 1) (layers "F.Cu"))"#,
    );
    let props: Vec<FabProperty> = b.footprints[0].pads.iter().map(|p| p.fab_property).collect();
    assert_eq!(
        props,
        [
            FabProperty::Bga,
            FabProperty::GlobalFiducial,
            FabProperty::LocalFiducial,
            FabProperty::TestPoint,
            FabProperty::Heatsink,
            FabProperty::Castellated,
            FabProperty::Mechanical,
            FabProperty::PressFit,
            FabProperty::None,
        ]
    );
    assert_eq!(FabProperty::ALL.len(), 9);
    for p in FabProperty::ALL {
        assert_eq!(FabProperty::from_label(p.label()), Some(p));
    }
}

// req: REQ_LIB_018
#[test]
fn castellated_pad_attribute_in_fab_output() {
    let b = board(
        r#"(pad "1" smd rect (at 0 0) (size 1 2) (layers "F.Cu" "F.Mask") (property pad_prop_castellated))
           (pad "2" smd rect (at 2 0) (size 1 2) (layers "F.Cu" "F.Mask"))"#,
    );
    let gbr = ticad_fab::gerber_layer(&b, LayerId::F_CU, "t");
    assert_eq!(gbr.matches("%TO.AperFunction,CastellatedPad*%").count(), 1);
    assert_eq!(gbr.matches("%TD.AperFunction*%").count(), 1);
    // A pad with no property adds no attribute, so the output of an unmarked board is unchanged.
    let plain = board(r#"(pad "2" smd rect (at 2 0) (size 1 2) (layers "F.Cu" "F.Mask"))"#);
    assert!(!ticad_fab::gerber_layer(&plain, LayerId::F_CU, "t").contains("AperFunction"));
}
