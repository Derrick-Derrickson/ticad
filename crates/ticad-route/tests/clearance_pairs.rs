//! The object-pair table in route mode (REQ_RUL_031): the router's check of a new via uses the
//! via-to-track cell.

use std::sync::Arc;

use ticad_geom::prim::P;
use ticad_geom::{CopperIndex, Prim};
use ticad_model::board::{Track, TrackGeom};
use ticad_model::*;
use ticad_route::{Route, Start};

const MM: Nm = 1_000_000;

/// A track of net B at y = 0.725 mm; the via pad (radius 0.3 mm) at the origin is 0.3 mm from it.
fn board(cell: Option<Nm>) -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    b.intern_net("A");
    let n = b.intern_net("B");
    Arc::make_mut(&mut b.rules).clearance = 200_000;
    if let Some(v) = cell {
        Arc::make_mut(&mut b.rules).clearance_pairs.push(("via".into(), "track".into(), v));
    }
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a: Point::new(-5 * MM, 725_000), b: Point::new(5 * MM, 725_000) },
        width: 250_000,
        layer: LayerId::F_CU,
        net: n,
        locked: false,
        uuid: "t".into(),
    });
    b
}

/// The blocker the router reports for a via pad at the origin on F.Cu, if any.
fn via_blocker(b: &Board) -> Option<Nm> {
    let idx = CopperIndex::build(b);
    let at = Point::new(0, 0);
    let start = Start::Point { at, layer: LayerId::F_CU, net: Some("A") };
    let route = Route::begin(b, &idx, start, Some(LayerId::F_CU), None).unwrap();
    let c = P::new(0.0, 0.0);
    let prim = Prim::Cap { a: c, b: c, r: 300_000.0 };
    route.check_item(b, &idx, &prim, &[LayerId::F_CU], true).map(|x| x.required)
}

// req: REQ_RUL_031
#[test]
fn req_rul_031_route_mode_via_uses_the_via_to_track_cell() {
    // Clean at the 0.2 mm default (the gap is 0.3 mm); a 0.4 mm cell makes the router refuse the via.
    assert_eq!(via_blocker(&board(None)), None);
    assert_eq!(via_blocker(&board(Some(400_000))), Some(400_000));
}
