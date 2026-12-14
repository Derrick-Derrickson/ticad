//! T3.007: free-space queries over the clearance map.

use std::sync::Arc;

use ticad_geom::CopperIndex;
use ticad_model::*;
use ticad_route::freespace::{free_corridor, nearest_obstacles, FreeSpace, Side, DEFAULT_PITCH};

const MM: Nm = 1_000_000;
const CLEARANCE: Nm = 200_000;
const WIDTH: Nm = 250_000;
const PAD: Nm = 1_000_000;

fn pad(num: &str, pos: Point, net: NetId) -> Pad {
    Pad {
        number: num.into(),
        kind: PadKind::Smd,
        shape: PadShape::Circle,
        pos,
        angle: 0.0,
        size: (PAD, PAD),
        drill: None,
        layers: LayerSet::single(LayerId::F_CU),
        net,
        clearance: None,
        mask_margin: None,
        mask_paste: Default::default(),
        unused: Default::default(),
        padstack: Default::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        fab_property: Default::default(),
        uuid: format!("p-{num}"),
    }
}

fn footprint(reference: &str, pads: Vec<Pad>) -> Footprint {
    Footprint {
        lib_id: "Test:P".into(),
        reference: reference.into(),
        value: "P".into(),
        pos: pads[0].pos,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads,
        graphics: vec![],
        barcodes: vec![],
        mask_paste: Default::default(),
        zones: vec![],
        private_layers: vec![],
        net_tie_groups: vec![],
        jumper_groups: vec![],
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![],
        component_class: vec![],
        heights: Default::default(),
        embed_orientation: None,
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: format!("fp-{reference}"),
    }
}

/// A two-layer board with nets A and B, clearance 0.2 mm, and one 1 mm round pad per entry of
/// `pads` (centre, net), each in its own footprint. No outline: only the pads are obstacles.
fn board(pads: &[(Point, &str)]) -> (Board, NetId, NetId) {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    let a = b.intern_net("A");
    let n = b.intern_net("B");
    {
        let r = Arc::make_mut(&mut b.rules);
        r.clearance = CLEARANCE;
        r.track_width = WIDTH;
    }
    for (i, (p, net)) in pads.iter().enumerate() {
        let net = if *net == "A" { a } else { n };
        b.footprints.push(footprint(&format!("P{i}"), vec![pad("1", *p, net)]));
    }
    (b, a, n)
}

/// A segment of net A along x through the origin; its left (y down) is towards negative y.
const SEG: (Point, Point) = (Point::new(-3 * MM, 0), Point::new(3 * MM, 0));

#[test]
fn free_corridor_stops_at_obstacle_minus_clearance() {
    // A pad of net B whose edge is 1.5 mm to the left of the segment.
    let (b, a, _) = board(&[(Point::new(0, -2 * MM), "B")]);
    let idx = CopperIndex::build(&b);
    let depth = free_corridor(&b, &idx, LayerId::F_CU, SEG, Side::Left, 3 * MM, a, WIDTH);
    // The track may come to the pad edge less the clearance and its own half width, on the grid.
    let limit = 2 * MM - PAD / 2 - CLEARANCE - WIDTH / 2;
    assert!(depth <= limit, "depth {depth} beyond the legal {limit}");
    assert!(depth >= limit - 2 * DEFAULT_PITCH, "depth {depth} stops short of {limit}");
    assert_eq!(depth % DEFAULT_PITCH, 0, "depth in whole steps");

    // Nothing on the right: the corridor reaches the depth asked for.
    assert_eq!(free_corridor(&b, &idx, LayerId::F_CU, SEG, Side::Right, 3 * MM, a, WIDTH), 3 * MM);
    // A wider track has less room.
    let wide = free_corridor(&b, &idx, LayerId::F_CU, SEG, Side::Left, 3 * MM, a, 3 * WIDTH);
    assert!(wide < depth && wide <= limit - WIDTH, "wide {wide}");
    // The pad is on F.Cu only.
    assert_eq!(free_corridor(&b, &idx, LayerId::B_CU, SEG, Side::Left, 3 * MM, a, WIDTH), 3 * MM);
}

#[test]
fn nearest_obstacles_between_two_pads() {
    // Pad edges 1.5 mm to the left and 2.5 mm to the right of a track along x at the origin.
    let (b, a, _) = board(&[(Point::new(0, -2 * MM), "B"), (Point::new(0, 3 * MM), "B")]);
    let idx = CopperIndex::build(&b);
    let across = nearest_obstacles(&b, &idx, LayerId::F_CU, Point::ZERO, Point::new(MM, 0), 4 * MM, a, WIDTH);
    let left_limit = 2 * MM - PAD / 2 - CLEARANCE - WIDTH / 2;
    let right_limit = 3 * MM - PAD / 2 - CLEARANCE - WIDTH / 2;
    let left = across.left.expect("left pad found");
    let right = across.right.expect("right pad found");
    // The first blocked position is just past the legal limit, within the grid's margin.
    assert!(left > left_limit - DEFAULT_PITCH && left <= left_limit + DEFAULT_PITCH, "left {left}, limit {left_limit}");
    assert!(right > right_limit - DEFAULT_PITCH && right <= right_limit + DEFAULT_PITCH, "right {right}, limit {right_limit}");
    // Centring moves the track by half the difference, towards the roomier side.
    assert_eq!((right - left) / 2, (right_limit - left_limit) / 2);

    // Reversing the direction swaps the sides.
    let back = nearest_obstacles(&b, &idx, LayerId::F_CU, Point::ZERO, Point::new(-MM, 0), 4 * MM, a, WIDTH);
    assert_eq!((back.left, back.right), (Some(right), Some(left)));
    // Nothing within reach: None, not a phantom obstacle at the window edge.
    let short = nearest_obstacles(&b, &idx, LayerId::F_CU, Point::ZERO, Point::new(MM, 0), MM, a, WIDTH);
    assert_eq!((short.left, short.right), (None, None));
}

#[test]
fn freespace_ignores_own_net() {
    // The same pad as above, but of the segment's own net: no obstacle.
    let (mut b, a, n) = board(&[(Point::new(0, -2 * MM), "A")]);
    let idx = CopperIndex::build(&b);
    assert_eq!(free_corridor(&b, &idx, LayerId::F_CU, SEG, Side::Left, 3 * MM, a, WIDTH), 3 * MM);
    // For a track of net B, the same pad is an obstacle.
    assert!(free_corridor(&b, &idx, LayerId::F_CU, SEG, Side::Left, 3 * MM, n, WIDTH) < 2 * MM);

    // Re-netting the pad patches the map under its dirty rectangle: the result equals a fresh
    // build, and the corridor is now limited.
    let area = Rect::from_points(Point::new(-5 * MM, -5 * MM), Point::new(5 * MM, 5 * MM));
    let mut map = FreeSpace::build(&b, &idx, LayerId::F_CU, a, WIDTH, area, DEFAULT_PITCH, true);
    let before = map.free_corridor(SEG, Side::Left, 3 * MM);
    assert_eq!(before, 3 * MM);
    b.footprints.iter_mut().next().unwrap().pads[0].net = n;
    let idx = CopperIndex::build(&b);
    let dirty = Rect::from_points(Point::new(-PAD / 2, -2 * MM - PAD / 2), Point::new(PAD / 2, -2 * MM + PAD / 2));
    map.patch(&b, &idx, dirty);
    assert_eq!(map, FreeSpace::build(&b, &idx, LayerId::F_CU, a, WIDTH, area, DEFAULT_PITCH, true));
    assert!(map.free_corridor(SEG, Side::Left, 3 * MM) < 2 * MM);
}
