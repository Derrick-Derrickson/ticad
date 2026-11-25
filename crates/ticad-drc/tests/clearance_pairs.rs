//! The object-pair table in DRC (REQ_RUL_031): a via-to-track cell and a board-outline cell
//! change what DRC reports.

use std::sync::Arc;

use ticad_drc::{edge_clearance, run, DrcOptions};
use ticad_geom::CopperIndex;
use ticad_model::board::{Graphic, GraphicGeom, Shape, TrackGeom, Track, Via};
use ticad_model::*;

const MM: Nm = 1_000_000;

/// A through via (net A) at the origin, 0.6 mm pad, and a 0.25 mm track of net B on F.Cu whose
/// edge is 0.3 mm from the pad edge.
fn via_and_track(cells: &[(&str, &str, Nm)]) -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    let a = b.intern_net("A");
    let n = b.intern_net("B");
    Arc::make_mut(&mut b.rules).clearance = 200_000;
    for (x, y, v) in cells {
        Arc::make_mut(&mut b.rules).clearance_pairs.push((x.to_string(), y.to_string(), *v));
    }
    b.vias.push(Via {
        pos: Point::new(0, 0),
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: a,
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: "v".into(),
        drill_info: Default::default(),
    });
    let y = 725_000;
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a: Point::new(-5 * MM, y), b: Point::new(5 * MM, y) },
        width: 250_000,
        layer: LayerId::F_CU,
        net: n,
        locked: false,
        uuid: "t".into(),
    });
    b
}

fn clearance_violations(b: &Board) -> usize {
    let idx = CopperIndex::build(b);
    run(b, &idx, &DrcOptions::default()).iter().filter(|v| v.kind == "clearance").count()
}

// req: REQ_RUL_031
#[test]
fn req_rul_031_via_to_track_cell_is_checked_by_drc() {
    // 0.3 mm gap: clean at the 0.2 mm board default, a violation once the via-to-track cell is 0.4 mm.
    assert_eq!(clearance_violations(&via_and_track(&[])), 0);
    assert_eq!(clearance_violations(&via_and_track(&[("via", "track", 400_000)])), 1);
    // A cell at or below the gap is clean.
    assert_eq!(clearance_violations(&via_and_track(&[("via", "track", 300_000)])), 0);
}

// req: REQ_RUL_031
#[test]
fn req_rul_031_board_outline_cell_is_checked_by_drc() {
    // A vertical board edge at x = 0 and a 0.25 mm track starting at x = 1 mm: 0.875 mm to the edge.
    let mut b = Board::new();
    b.layers.push(LayerDef { id: LayerId::F_CU, kind: "signal".into(), user_name: None, function: None });
    let n = b.intern_net("B");
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Segment { a: Point::new(0, -10 * MM), b: Point::new(0, 10 * MM) }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId::NONE,
        uuid: "e".into(),
    });
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a: Point::new(MM, 0), b: Point::new(5 * MM, 0) },
        width: 250_000,
        layer: LayerId::F_CU,
        net: n,
        locked: false,
        uuid: "t".into(),
    });
    let idx = CopperIndex::build(&b);
    let opts = DrcOptions::default();
    // Default board minimum (0.5 mm): clean.
    assert!(edge_clearance(&b, &idx, &opts).iter().all(|v| v.kind != "copper_edge_clearance"));
    // The track-to-outline cell of 1.0 mm is larger than the 0.875 mm gap: a violation.
    Arc::make_mut(&mut b.rules).clearance_pairs.push(("track".into(), "board_outline".into(), MM));
    let idx = CopperIndex::build(&b);
    let v = edge_clearance(&b, &idx, &opts);
    assert_eq!(v.iter().filter(|v| v.kind == "copper_edge_clearance").count(), 1);
    assert_eq!(v[0].required, Some(MM));
}
