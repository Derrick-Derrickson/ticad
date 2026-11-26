//! Rule areas as scopes: area membership of items, and rules of every kind limited to an area,
//! on all layers or one (REQ_BRD_144, REQ_RUL_033).

use std::path::PathBuf;
use ticad_core::session::Session;
use ticad_geom::prim::P;
use ticad_geom::{ItemRef, Prim};
use ticad_model::*;
use ticad_rules::{courtyard_prims, AreaIndex, BoardAreas, Resolver, RuleKind, Subject};

const MM: f64 = 1_000_000.0;

fn pt(x: f64, y: f64) -> Point {
    Point { x: (x * MM) as i64, y: (y * MM) as i64 }
}

/// A round-capped segment of 0.2 mm width from (x0, y0) to (x1, y1), in millimetres.
fn seg(x0: f64, y0: f64, x1: f64, y1: f64) -> Prim {
    Prim::Cap { a: P::new(x0 * MM, y0 * MM), b: P::new(x1 * MM, y1 * MM), r: 0.1 * MM }
}

fn subj(item: ItemRef, prims: &[Prim]) -> Subject<'_> {
    Subject { item, net: NetId::NONE, prims }
}

/// The rule area `room`: a 2 mm square from (2, 2) to (4, 4) on F.Cu.
fn room() -> Zone {
    Zone {
        net: NetId::NONE,
        layers: LayerSet::single(LayerId::F_CU),
        name: "room".into(),
        priority: 0,
        outline: vec![vec![pt(2.0, 2.0), pt(4.0, 2.0), pt(4.0, 4.0), pt(2.0, 4.0)]],
        fills: Default::default(),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "z-room".into(),
    }
}

/// A square rule area named `name` on `layers`, from (x0, y0) to (x1, y1) in millimetres.
fn square(name: &str, layers: LayerSet, x0: f64, y0: f64, x1: f64, y1: f64) -> Zone {
    Zone {
        layers,
        name: name.into(),
        outline: vec![vec![pt(x0, y0), pt(x1, y0), pt(x1, y1), pt(x0, y1)]],
        uuid: format!("z-{name}"),
        ..room()
    }
}

fn board(rules: &str) -> Board {
    configured(Board::new(), rules)
}

fn configured(mut b: Board, rules: &str) -> Board {
    b.layers.clear();
    for id in [LayerId::F_CU, LayerId::inner(1), LayerId::inner(2), LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    let r = std::sync::Arc::make_mut(&mut b.rules);
    r.clearance = 200_000;
    r.min_clearance = 100_000;
    r.track_width = 250_000;
    r.min_track_width = 100_000;
    r.via_size = 600_000;
    r.min_via_diameter = 400_000;
    b.custom_rules = rules.to_owned();
    b.zones.push(room());
    b
}

/// Deletes its directory when dropped, so a failing test leaves nothing in /tmp.
struct TmpDir(PathBuf);

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Footprints U1 at (3, 3), U2 at (8, 8) and U3 at (1.5, 3), each with a 1 x 1 mm courtyard
/// centred on its origin and one pad.
const FOOTPRINTS: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
	(general (thickness 1.6))
	(layers (0 "F.Cu" signal) (2 "B.Cu" signal) (31 "F.CrtYd" user))
	(setup (pad_to_mask_clearance 0))
	(net 0 "")
	FPS
)
"#;

fn footprint(reference: &str, x: f64, y: f64, n: u32) -> String {
    format!(
        "(footprint \"t:c\" (layer \"F.Cu\") (uuid \"22222222-aaaa-4bbb-8ccc-00000000000{n}\") (at {x} {y})
		(property \"Reference\" \"{reference}\" (at 0 0 0) (layer \"F.SilkS\"))
		(property \"Value\" \"C\" (at 0 0 0) (layer \"F.Fab\"))
		(attr smd)
		(fp_rect (start -0.5 -0.5) (end 0.5 0.5) (stroke (width 0.05) (type solid)) (fill none) (layer \"F.CrtYd\") (uuid \"33333333-aaaa-4bbb-8ccc-00000000000{n}\"))
		(pad \"1\" smd rect (at 0 0) (size 0.4 0.4) (layers \"F.Cu\"))
	)"
    )
}

// req: REQ_BRD_144
#[test]
fn req_brd_144_component_height_scoped_by_courtyard() {
    let dir = TmpDir(std::env::temp_dir().join(format!("ticad-areas-height-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("b.kicad_pcb");
    let fps = [footprint("U1", 3.0, 3.0, 1), footprint("U2", 8.0, 8.0, 2), footprint("U3", 1.5, 3.0, 3)].join("\n");
    std::fs::write(&path, FOOTPRINTS.replace("FPS", &fps)).unwrap();
    let loaded = Session::open(&path).unwrap().board;
    let rules = "(rule room_height (condition \"A.enclosedByArea('room')\") (constraint height (max 3mm)))";
    let b = configured(loaded, rules);
    let res = Resolver::new(&b);

    // A component's subject is its courtyard outline, so membership follows the courtyard.
    let height = |i: usize| {
        let prims = courtyard_prims(&b.footprints[i], LayerId::F_CRTYD);
        assert!(!prims.is_empty(), "footprint {i} has a courtyard");
        res.value(&b, &RuleKind::Height, subj(ItemRef::Pad { fp: i as u32, pad: 0 }, &prims), Some(LayerId::F_CU)).max
    };
    assert_eq!(height(0), Some(3_000_000), "courtyard wholly in the room");
    assert_eq!(height(1), None, "courtyard outside the room");
    assert_eq!(height(2), None, "courtyard straddling the room edge is not enclosed");

    // The same through the index the resolver primes: straddling intersects, outside does not.
    let index = AreaIndex::new(&b);
    let m = |i: usize| index.membership(&b, "room", &courtyard_prims(&b.footprints[i], LayerId::F_CRTYD));
    assert!(m(0).enclosed_on(Some(LayerId::F_CU)));
    assert!(m(2).intersects_on(Some(LayerId::F_CU)) && !m(2).enclosed_on(Some(LayerId::F_CU)));
    assert!(!m(1).intersects_on(None));
}

// Not an acceptance test: the index answers like the linear point scan.
#[test]
fn area_index_agrees_with_point_scan() {
    let mut b = board("");
    b.zones.push(square("block", LayerSet::all_copper(), 10.0, 10.0, 12.0, 12.0));
    let index = AreaIndex::new(&b);
    for (x, y) in [(3.0, 3.0), (5.0, 5.0), (11.0, 11.0), (-5.0, 40.0), (12.0, 12.0)] {
        for l in [LayerId::F_CU, LayerId::inner(1)] {
            let a: Vec<_> = b.areas_at(pt(x, y), l).iter().map(|z| z.uuid.clone()).collect();
            let c: Vec<_> = index.areas_at(&b, pt(x, y), l).iter().map(|z| z.uuid.clone()).collect();
            assert_eq!(a, c, "at ({x}, {y}) on {l:?}");
        }
    }
}

// req: REQ_BRD_144
#[test]
fn req_brd_144_rules_scoped_to_rule_area() {
    let rules = "(rule room_width (condition \"A.enclosedByArea('room')\") (constraint track_width (min 0.4mm) (opt 0.5mm)))\n\
                 (rule room_clear (condition \"A.enclosedByArea('room')\") (constraint clearance (min 0.6mm)))\n\
                 (rule room_via (condition \"A.insideArea('room')\") (constraint via_diameter (min 0.8mm) (opt 0.9mm)))";
    let b = board(rules);
    let res = Resolver::new(&b);
    let l = Some(LayerId::F_CU);
    let inside = [seg(2.5, 3.0, 3.5, 3.0)];
    let outside = [seg(6.0, 6.0, 7.0, 6.0)];
    let other = [seg(6.0, 8.0, 7.0, 8.0)];

    let width = |p: &[Prim]| res.value(&b, &RuleKind::TrackWidth, subj(ItemRef::Track(0), p), l);
    assert_eq!((width(&inside).min, width(&inside).opt), (Some(400_000), Some(500_000)));
    assert_eq!((width(&outside).min, width(&outside).opt), (Some(100_000), Some(250_000)));

    let clearance = |a: &[Prim], c: &[Prim]| res.clearance(&b, subj(ItemRef::Track(0), a), subj(ItemRef::Track(1), c), l);
    assert_eq!(clearance(&inside, &outside), 600_000);
    assert_eq!(clearance(&outside, &other), 200_000);

    // (Component height is scoped in req_brd_144_component_height_scoped_by_courtyard.)
    // `insideArea` is KiCad's alias of `intersectsArea`; the via lies wholly inside, so both agree.
    let via = |p: &[Prim]| res.value(&b, &RuleKind::ViaDiameter, subj(ItemRef::Via(0), p), l);
    assert_eq!((via(&inside).min, via(&inside).opt), (Some(800_000), Some(900_000)));
    assert_eq!((via(&outside).min, via(&outside).opt), (Some(400_000), Some(600_000)));
}

// req: REQ_RUL_033
#[test]
fn req_rul_033_region_rules_on_all_layers_or_one() {
    // `room` is one layer (F.Cu); `block` is a region on every copper layer.
    let rules = "(rule room_f (layer \"F.Cu\") (condition \"A.intersectsArea('block')\") (constraint track_width (min 0.4mm)))\n\
                 (rule block_clear (condition \"A.enclosedByArea('block')\") (constraint clearance (min 0.6mm)))\n\
                 (rule room_clear (condition \"A.enclosedByArea('room')\") (constraint clearance (min 0.6mm)))";
    let mut b = board(rules);
    b.zones.push(square("block", LayerSet::all_copper(), 10.0, 10.0, 12.0, 12.0));
    let res = Resolver::new(&b);
    let in_block = [seg(10.5, 11.0, 11.5, 11.0)];
    let in_room = [seg(2.5, 3.0, 3.5, 3.0)];
    let far = [seg(7.0, 7.0, 8.0, 7.0)];

    // A one-layer rule limited to F.Cu applies on F.Cu only.
    let width_min = |l: LayerId| res.value(&b, &RuleKind::TrackWidth, subj(ItemRef::Track(0), &in_block), Some(l)).min;
    assert_eq!(width_min(LayerId::F_CU), Some(400_000));
    assert_eq!(width_min(LayerId::inner(1)), Some(100_000));

    // A region on all copper layers scopes the rule on every one of them.
    let clearance = |a: &[Prim], l: LayerId| res.clearance(&b, subj(ItemRef::Track(0), a), subj(ItemRef::Track(1), &far), Some(l));
    assert_eq!(clearance(&in_block, LayerId::F_CU), 600_000);
    assert_eq!(clearance(&in_block, LayerId::inner(1)), 600_000);

    // A rule area on one layer scopes only that layer: the F.Cu-only room does not reach In1.
    assert_eq!(clearance(&in_room, LayerId::F_CU), 600_000);
    assert_eq!(clearance(&in_room, LayerId::inner(1)), 200_000);
}

// Boundary: an edge touched from inside is enclosed; from outside is not hit.
// req: REQ_BRD_144
#[test]
fn touching_an_edge_from_inside_encloses_and_from_outside_does_not_intersect() {
    let min_for = |rules: &str, prims: &[Prim]| {
        let b = board(rules);
        let res = Resolver::new(&b);
        res.value(&b, &RuleKind::TrackWidth, subj(ItemRef::Track(0), prims), Some(LayerId::F_CU)).min
    };
    // The room's bottom edge is at y = 2. Centre at y = 2.1 with radius 0.1 touches it from inside.
    let from_inside = [seg(2.5, 2.1, 3.5, 2.1)];
    assert_eq!(min_for("(rule r (condition \"A.enclosedByArea('room')\") (constraint track_width (min 0.4mm)))", &from_inside), Some(400_000));
    // Centre at y = 1.9 touches the same edge from outside: no part of it lies in the room.
    let from_outside = [seg(2.5, 1.9, 3.5, 1.9)];
    assert_eq!(min_for("(rule r (condition \"A.intersectsArea('room')\") (constraint track_width (min 0.4mm)))", &from_outside), Some(100_000));
}

// Not an acceptance test: a straddling item intersects the area but is not enclosed by it.
#[test]
fn straddling_item_intersects_but_is_not_enclosed() {
    let straddle = [seg(1.5, 3.0, 2.5, 3.0)];
    let min_for = |rules: &str| {
        let b = board(rules);
        let res = Resolver::new(&b);
        res.value(&b, &RuleKind::TrackWidth, subj(ItemRef::Track(0), &straddle), Some(LayerId::F_CU)).min
    };
    assert_eq!(min_for("(rule r (condition \"A.intersectsArea('room')\") (constraint track_width (min 0.4mm)))"), Some(400_000));
    assert_eq!(min_for("(rule r (condition \"A.insideArea('room')\") (constraint track_width (min 0.4mm)))"), Some(400_000));
    assert_eq!(min_for("(rule r (condition \"A.enclosedByArea('room')\") (constraint track_width (min 0.4mm)))"), Some(100_000));
}

// Not an acceptance test: the point query and the zone's layer set.
#[test]
fn areas_at_answers_by_point_and_layer() {
    let b = board("");
    let names = |p: Point, l: LayerId| b.areas_at(p, l).iter().map(|z| z.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(pt(3.0, 3.0), LayerId::F_CU), vec!["room".to_string()]);
    assert!(names(pt(3.0, 3.0), LayerId::inner(1)).is_empty());
    assert!(names(pt(5.0, 5.0), LayerId::F_CU).is_empty());
}
