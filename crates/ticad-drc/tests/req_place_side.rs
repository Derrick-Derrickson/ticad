//! T3.032: allowed component sides and orientations (REQ_BRD_157, REQ_RUL_091, REQ_RUL_092).

use std::path::Path;

use ticad_drc::check::{Check, Ctx};
use ticad_drc::checks::place_side::{ComponentRotationCheck, ComponentSideCheck};
use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::{Board, Keepout, LayerId, LayerSet, NetId, Point, Rect, Zone};
use ticad_rules::Severity;

fn load() -> Board {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().map(|a| a.join(rel)).find(|p| p.exists()).expect("corpus board");
    ticad_model::load(&p).expect("corpus board loads").0
}

fn run(b: &Board, check: &dyn Check, region: Option<Rect>) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    let opts = DrcOptions::default();
    check.run(&Ctx::new(b, &idx, &opts), region)
}

fn fp<'a>(b: &'a mut Board, r: &str) -> &'a mut ticad_model::Footprint {
    b.footprints.iter_mut().find(|f| f.reference == r).unwrap_or_else(|| panic!("no {r}"))
}

fn texts(v: &[Violation]) -> Vec<String> {
    v.iter().map(|v| v.rule.clone()).collect()
}

/// A named rule area: a rectangle `half` mm around `c`.
fn area(name: &str, c: Point, half: i64) -> Zone {
    let h = half * 1_000_000;
    Zone {
        net: NetId::NONE,
        layers: LayerSet::single(LayerId::F_CU).union(LayerSet::single(LayerId::B_CU)),
        name: name.into(),
        priority: 0,
        outline: vec![vec![
            Point::new(c.x - h, c.y - h),
            Point::new(c.x + h, c.y - h),
            Point::new(c.x + h, c.y + h),
            Point::new(c.x - h, c.y + h),
        ]],
        fills: Default::default(),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: Some(Keepout { tracks: false, vias: false, pads: false, copperpour: false, footprints: false, keep_in: None, height: None }),
        pad_connection: Default::default(),
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "area-west".into(),
    }
}

// req: REQ_BRD_157
#[test]
fn req_brd_157_component_on_forbidden_side() {
    let mut b = load();
    b.custom_rules = "(version 1)\n(rule \"r3_top\" (constraint allowed_side (allowed top)) (condition \"A.Reference == 'R3'\"))\n".into();
    assert!(run(&b, &ComponentSideCheck, None).is_empty(), "R3 is on top");

    fp(&mut b, "R3").layer = LayerId::B_CU;
    let v = run(&b, &ComponentSideCheck, None);
    assert_eq!(texts(&v), ["R3 is on the bottom side; rule 'r3_top' allows top"]);
    assert_eq!(v[0].kind, "component_side");
    assert_eq!(v[0].severity, Severity::Error);
    let r3 = b.footprints.iter().find(|f| f.reference == "R3").unwrap();
    assert_eq!(v[0].item_uuids, std::slice::from_ref(&r3.uuid), "names the component");
    assert_eq!(v[0].pos, r3.pos);

    // The component's own side restriction: the allowed_side field.
    fp(&mut b, "R3").layer = LayerId::F_CU;
    fp(&mut b, "C9").set_prop("allowed_side", "bottom");
    let v = run(&b, &ComponentSideCheck, None);
    assert_eq!(texts(&v), ["C9 is on the top side; its allowed_side field allows bottom"]);

    // The rule's severity is the violation's.
    b.custom_rules = "(version 1)\n(rule \"r3_top\" (severity warning) (constraint allowed_side (allowed top)) (condition \"A.Reference == 'R3'\"))\n".into();
    fp(&mut b, "C9").set_prop("allowed_side", "");
    fp(&mut b, "R3").layer = LayerId::B_CU;
    let v = run(&b, &ComponentSideCheck, None);
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].severity, Severity::Warning);
}

// req: REQ_RUL_092
#[test]
fn req_rul_092_side_rule_scoped_by_class_and_area() {
    let mut b = load();
    for r in ["R3", "C9"] {
        fp(&mut b, r).component_class = vec!["Power".into()];
    }
    let r3 = b.footprints.iter().find(|f| f.reference == "R3").unwrap().pos;
    b.zones.push(area("west", r3, 3));
    b.custom_rules = "(version 1)\n(rule \"power_west_bottom\" (constraint allowed_side (allowed bottom)) (condition \"A.hasComponentClass('Power') && A.intersectsArea('west')\"))\n".into();
    // R3 is a Power part in the area, on top: flagged. C9 is Power but outside the area, U1 has
    // no class: not flagged.
    let v = run(&b, &ComponentSideCheck, None);
    assert_eq!(texts(&v), ["R3 is on the top side; rule 'power_west_bottom' allows bottom"]);

    // Out of the area, R3 is not limited.
    fp(&mut b, "R3").pos = Point::mm(10.0, 10.0);
    for p in fp(&mut b, "R3").pads.iter_mut() {
        p.pos = Point::mm(10.0, 10.0);
    }
    assert!(run(&b, &ComponentSideCheck, None).is_empty());

    // A scope by class alone.
    b.custom_rules = "(version 1)\n(rule \"power_bottom\" (constraint allowed_side (allowed bottom)) (condition \"A.ComponentClass == 'Power'\"))\n".into();
    let mut v = texts(&run(&b, &ComponentSideCheck, None));
    v.sort();
    assert_eq!(v, ["C9 is on the top side; rule 'power_bottom' allows bottom", "R3 is on the top side; rule 'power_bottom' allows bottom"]);
}

// req: REQ_RUL_091
#[test]
fn req_rul_091_orientation_not_in_allowed_set() {
    let mut b = load();
    b.custom_rules = "(version 1)\n(rule \"u1_rot\" (constraint allowed_rotation (allowed 0 90)) (condition \"A.Reference == 'U1'\"))\n".into();
    for (angle, ok) in [(0.0, true), (90.0, true), (450.0, true), (-270.0, true), (360.0, true), (180.0, false), (270.0, false), (-90.0, false), (45.0, false)] {
        fp(&mut b, "U1").angle = angle;
        let v = run(&b, &ComponentRotationCheck, None);
        if ok {
            assert!(v.is_empty(), "{angle} degrees is allowed: {:?}", texts(&v));
        } else {
            assert_eq!(v.len(), 1, "{angle} degrees is not allowed");
            assert_eq!(v[0].kind, "component_rotation");
            let shown = angle.rem_euclid(360.0);
            assert_eq!(v[0].rule, format!("U1 is rotated {shown} degrees; rule 'u1_rot' allows 0, 90"));
        }
    }
    // No symmetry is assumed: 180 is not 0 even for a two-pin part.
    b.custom_rules = "(version 1)\n(rule \"r3_rot\" (constraint allowed_rotation (allowed 0)) (condition \"A.Reference == 'R3'\"))\n".into();
    fp(&mut b, "R3").angle = 180.0;
    assert_eq!(texts(&run(&b, &ComponentRotationCheck, None)), ["R3 is rotated 180 degrees; rule 'r3_rot' allows 0"]);
}

#[test]
fn allowed_placements_give_no_violation() {
    let mut b = load();
    // No placement rules: nothing to check.
    assert!(run(&b, &ComponentSideCheck, None).is_empty());
    assert!(run(&b, &ComponentRotationCheck, None).is_empty());

    // Every component allowed where it is.
    b.custom_rules = "(version 1)\n(rule \"all\" (constraint allowed_side (allowed top bottom)) (constraint allowed_rotation (allowed 0 90 180 270)))\n".into();
    for f in b.footprints.iter() {
        assert!(f.angle.rem_euclid(90.0) < 1e-9, "the corpus board has right-angle parts only: {} at {}", f.reference, f.angle);
    }
    assert!(run(&b, &ComponentSideCheck, None).is_empty());
    assert!(run(&b, &ComponentRotationCheck, None).is_empty());

    // Severity ignore lifts the limit.
    b.custom_rules = "(version 1)\n(rule \"r3_top\" (severity ignore) (constraint allowed_side (allowed top)) (condition \"A.Reference == 'R3'\"))\n".into();
    fp(&mut b, "R3").layer = LayerId::B_CU;
    assert!(run(&b, &ComponentSideCheck, None).is_empty());

    // The incremental scope is the moved component: a region without it reports nothing.
    b.custom_rules = "(version 1)\n(rule \"r3_top\" (constraint allowed_side (allowed top)) (condition \"A.Reference == 'R3'\"))\n".into();
    let r3 = b.footprints.iter().find(|f| f.reference == "R3").unwrap().pos;
    let around = Rect::from_points(r3, r3).inflate(1_000_000);
    let elsewhere = Rect::from_points(Point::mm(0.0, 0.0), Point::mm(1.0, 1.0));
    assert_eq!(run(&b, &ComponentSideCheck, Some(around)).len(), 1);
    assert!(run(&b, &ComponentSideCheck, Some(elsewhere)).is_empty());
}
