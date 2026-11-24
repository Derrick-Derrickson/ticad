use ticad_fab::gerber_layer;
use ticad_model::fab::EdgeConnector;
use ticad_model::*;

// req: REQ_OUT_181
#[test]
fn plated_edge_attribute_in_fab_output() {
    let mut b = Board::new();
    b.fab.plated_edge = Some(true);
    let gbr = gerber_layer(&b, LayerId::EDGE_CUTS, "b");
    assert!(gbr.contains("G04 ticad fab plated_edge=yes*"), "{gbr}");
    b.fab.plated_edge = None;
    let gbr = gerber_layer(&b, LayerId::EDGE_CUTS, "b");
    assert!(!gbr.contains("plated_edge"), "{gbr}");
}

// req: REQ_OUT_181
#[test]
fn edge_bevel_attribute_in_fab_output() {
    let mut b = Board::new();
    b.fab.edge_connector = Some(EdgeConnector::Bevelled { angle_deg: Some(30) });
    let gbr = gerber_layer(&b, LayerId::EDGE_CUTS, "b");
    assert!(gbr.contains("G04 ticad fab edge_connector=bevelled*"), "{gbr}");
    assert!(gbr.contains("G04 ticad fab edge_bevel_deg=30*"), "{gbr}");
    b.fab.edge_connector = Some(EdgeConnector::Plain);
    let gbr = gerber_layer(&b, LayerId::EDGE_CUTS, "b");
    assert!(gbr.contains("G04 ticad fab edge_connector=yes*"), "{gbr}");
    assert!(!gbr.contains("edge_bevel"), "{gbr}");
    b.fab.edge_connector = None;
    let gbr = gerber_layer(&b, LayerId::EDGE_CUTS, "b");
    assert!(!gbr.contains("edge_connector"), "{gbr}");
}

// req: REQ_OUT_181
#[test]
fn stack_finish_and_colours_in_fab_output() {
    let mut b = Board::new();
    // The stack's finish and colours show without any fab parameter being set.
    b.stack.copper_finish = "ENIG".into();
    let gbr = gerber_layer(&b, LayerId::EDGE_CUTS, "b");
    assert!(gbr.contains("G04 ticad fab surface_finish=ENIG*"), "{gbr}");
    assert!(gbr.contains("G04 ticad fab mask_colour=Green*"), "{gbr}");
    assert!(gbr.contains("G04 ticad fab legend_colour=White*"), "{gbr}");
    // A stack edit and a fab edit together both appear.
    b.stack.copper_finish = "HASL".into();
    b.stack.layer_mut("F.Mask").unwrap().slab.color = "Black".into();
    b.fab.plated_edge = Some(false);
    let gbr = gerber_layer(&b, LayerId::EDGE_CUTS, "b");
    assert!(gbr.contains("G04 ticad fab surface_finish=HASL*"), "{gbr}");
    assert!(gbr.contains("G04 ticad fab mask_colour=Black*"), "{gbr}");
    assert!(gbr.contains("G04 ticad fab plated_edge=no*"), "{gbr}");
}
