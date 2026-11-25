//! Keep-out zones in the router: a rule area that forbids tracks blocks them, and a keep-in mark
//! on the same zone gives the same blocker (one object, several variants).

use ticad_geom::{CopperIndex, Prim};
use ticad_model::area::KeepIn;
use ticad_model::board::{Board, Keepout, LayerDef, NetId, Zone, ZoneConnection};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::units::Point;
use ticad_route::{Route, Start};

const MM: i64 = 1_000_000;

fn zone(keepout: Keepout) -> Zone {
    let p = |x: i64, y: i64| Point { x: x * MM, y: y * MM };
    Zone {
        net: NetId::NONE,
        layers: LayerSet::single(LayerId::F_CU),
        name: "ko".into(),
        priority: 0,
        outline: vec![vec![p(0, 0), p(10, 0), p(10, 10), p(0, 10)]],
        fills: Default::default(),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: Some(keepout),
        pad_connection: ZoneConnection::Full,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "ko".into(),
    }
}

/// A board with one keep-out zone on F.Cu, and a net to start the route from.
fn board_with(keepout: Keepout) -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    b.intern_net("N");
    b.zones.push(zone(keepout));
    b
}

/// Blocker text for a track (or via) centred in the keep-out, or None.
fn blocker(b: &Board, is_via: bool) -> Option<String> {
    let idx = CopperIndex::build(b);
    let at = Point { x: 5 * MM, y: 5 * MM };
    let start = Start::Point { at, layer: LayerId::F_CU, net: Some("N") };
    let route = Route::begin(b, &idx, start, Some(LayerId::F_CU), None).unwrap();
    let c = ticad_geom::prim::P::new(at.x as f64, at.y as f64);
    let prim = Prim::Cap { a: c, b: c, r: 100_000.0 };
    route.check_item(b, &idx, &prim, &[LayerId::F_CU], is_via).map(|x| x.what)
}

#[test]
fn keepout_forbidding_tracks_blocks_tracks_only() {
    let b = board_with(Keepout { tracks: true, ..Default::default() });
    let what = blocker(&b, false).expect("a track inside a no-tracks rule area is blocked");
    assert!(what.contains("rule area") && what.contains("no tracks"), "{what}");
    assert_eq!(blocker(&b, true), None, "'no tracks' lets a via through");
}

#[test]
fn keep_in_mark_gives_the_same_blocker() {
    let plain = blocker(&board_with(Keepout { tracks: true, ..Default::default() }), false);
    assert!(plain.is_some());
    for mark in [KeepIn::Placement, KeepIn::Routing] {
        let b = board_with(Keepout { tracks: true, keep_in: Some(mark), ..Default::default() });
        assert_eq!(blocker(&b, false), plain, "{mark:?}");
        assert_eq!(blocker(&b, true), None, "{mark:?}");
    }
}
