use ticad_fab::gerber_layer;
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
    b.fab.edge_bevel_deg = Some(30);
    let gbr = gerber_layer(&b, LayerId::EDGE_CUTS, "b");
    assert!(gbr.contains("G04 ticad fab edge_bevel_deg=30*"), "{gbr}");
    b.fab.edge_bevel_deg = None;
    let gbr = gerber_layer(&b, LayerId::EDGE_CUTS, "b");
    assert!(!gbr.contains("edge_bevel"), "{gbr}");
}
