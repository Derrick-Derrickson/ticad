//! REQ_RUL_001: the interactive tools, the router, the zone filler and DRC read one rule model
//! (`ticad_rules::Resolver`). Changing one clearance rule changes all of them together.

use std::path::Path;
use ticad_geom::prim::{pt_in_poly, P};
use ticad_geom::{CopperIndex, Prim};
use ticad_model::*;
use ticad_route::{Route, Start};

const MM: i64 = 1_000_000;

/// A corpus board's stack-up, net classes and settings, emptied of copper and given a
/// two-track scene: net A at y = 0 and net B at y = 0.5 mm (0.3 mm apart edge to edge, 0.2 mm
/// wide), and a net C zone around them.
fn scene(clearance_mm: f64) -> Board {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/multichannel/multichannel_mixer-unrouted.kicad_pcb");
    let mut b = ticad_core::Session::open(&p).unwrap().board;
    b.footprints.clear();
    b.tracks = Default::default();
    b.vias = Default::default();
    b.zones.clear();
    b.graphics.clear();
    std::sync::Arc::make_mut(&mut b.rules).netclasses_mut().clear();
    std::sync::Arc::make_mut(&mut b.rules).net_to_class_mut().clear();
    std::sync::Arc::make_mut(&mut b.rules).clearance = 100_000;
    std::sync::Arc::make_mut(&mut b.rules).min_clearance = 0;
    std::sync::Arc::make_mut(&mut b.rules).min_hole_clearance = 0;
    let (a, bn, c) = (b.intern_net("A"), b.intern_net("B"), b.intern_net("C"));
    for (net, y) in [(a, 0), (bn, MM / 2)] {
        b.tracks.push(Track {
            geom: TrackGeom::Segment { a: Point::new(0, y), b: Point::new(10 * MM, y) },
            width: 200_000,
            layer: LayerId::F_CU,
            net,
            locked: false,
            uuid: format!("t-{y}"),
        });
    }
    b.zones.push(Zone {
        net: c,
        layers: LayerSet::single(LayerId::F_CU),
        name: "fill".into(),
        priority: 0,
        outline: vec![vec![Point::new(-2 * MM, -3 * MM), Point::new(12 * MM, -3 * MM), Point::new(12 * MM, 4 * MM), Point::new(-2 * MM, 4 * MM)]],
        fills: Default::default(),
        clearance: 0,
        min_thickness: 100_000,
        thermal_gap: 200_000,
        thermal_bridge_width: 200_000,
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 1,
        min_island_area: 0.0,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: "z".into(),
    });
    // The one rule that changes: every copper pair keeps this clearance.
    b.custom_rules = format!("(version 1)\n(rule \"all\" (constraint clearance (min {clearance_mm}mm)))\n");
    b
}

/// What each consumer of the rules says about the scene.
struct Reading {
    drc: Vec<Nm>,
    route_required: Option<Nm>,
    fill_edge_below_b: f64,
}

fn read(b: &Board) -> Reading {
    let idx = CopperIndex::build(b);
    let drc = ticad_drc::copper_clearance(b, &idx, &Default::default()).iter().filter_map(|v| v.required).collect();

    // Route mode: a 0.2 mm track for net C, 0.3 mm below track B's lower edge.
    let r = Route::begin(b, &idx, Start::Point { at: Point::new(5 * MM, MM), layer: LayerId::F_CU, net: Some("C") }, None, None).unwrap();
    let probe = Prim::Cap { a: P::from(Point::new(2 * MM, MM)), b: P::from(Point::new(8 * MM, MM)), r: 100_000.0 };
    let route_required = r.check(b, &idx, &probe, &[LayerId::F_CU]).map(|k| k.required);

    // Zone fill: walk down from B's lower edge (y = 0.6 mm) in 10 um steps to where copper starts.
    let (fills, _) = ticad_zone::fill_all(b);
    let polys: Vec<Vec<P>> = fills[0].iter().filter(|(l, _)| *l == LayerId::F_CU).map(|(_, pts)| pts.iter().map(|p| P::from(*p)).collect()).collect();
    let filled = |y_nm: f64| polys.iter().filter(|p| pt_in_poly(P { x: 5.0 * MM as f64, y: y_nm }, p)).count() % 2 == 1;
    let mut y = 0.6 * MM as f64;
    while !filled(y) && y < 3.0 * MM as f64 {
        y += 10_000.0;
    }
    Reading { drc, route_required, fill_edge_below_b: y - 0.6 * MM as f64 }
}

// req: REQ_RUL_001
#[test]
fn req_rul_001_one_model_for_tools_router_and_drc() {
    // 0.2 mm required, 0.3 mm available: everything is happy.
    let lo = read(&scene(0.2));
    assert!(lo.drc.is_empty(), "DRC at 0.2 mm: {:?}", lo.drc);
    assert_eq!(lo.route_required, None, "route-mode accepts a 0.3 mm gap when 0.2 mm is required");
    let lo_edge = lo.fill_edge_below_b / MM as f64;
    assert!((0.2..0.26).contains(&lo_edge), "zone fill keeps 0.2 mm from track B, got {lo_edge}");

    // Change that one rule to 0.4 mm: the same copper now violates it, everywhere.
    let hi = read(&scene(0.4));
    assert!(hi.drc.contains(&(4 * MM / 10)), "DRC limit follows the rule: {:?}", hi.drc);
    assert_eq!(hi.route_required, Some(4 * MM / 10), "route-mode rejection distance follows the rule");
    let hi_edge = hi.fill_edge_below_b / MM as f64;
    assert!((0.4..0.46).contains(&hi_edge), "zone fill clearance follows the rule, got {hi_edge}");
}
