//! T2.503: Creepage distance check (REQ_RUL_050).

use std::sync::Arc;

use ticad_drc::{run, run_board, DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::board::{Graphic, GraphicGeom, NetClass, Shape, Via};
use ticad_model::*;

const MM: Nm = 1_000_000;

fn base_board() -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef {
            id,
            kind: "signal".into(),
            user_name: None,
            function: None,
        });
    }
    b.layers.push(LayerDef {
        id: LayerId::EDGE_CUTS,
        kind: "user".into(),
        user_name: None,
        function: None,
    });
    let rules = Arc::make_mut(&mut b.rules);
    rules.clearance = 100_000;
    rules.min_copper_edge_clearance = 0;
    rules.min_track_width = 50_000;
    rules.min_via_diameter = 100_000;
    rules.min_through_hole = 50_000;
    rules.min_annular_ring = 10_000;
    rules.min_hole_to_hole = 0;
    rules.min_resolved_spokes = 0;
    b
}

fn add_edge_rect(b: &mut Board, uuid: &str, a: Point, c: Point) {
    b.graphics.push(Graphic {
        uuid: uuid.into(),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        geom: GraphicGeom::Simple(Shape::Rect { a, b: c }),
        net: NetId::NONE,
    });
}

fn add_smd_circle(b: &mut Board, uuid: &str, net: NetId, pos: Point, diameter: Nm) {
    b.vias.push(Via {
        uuid: uuid.into(),
        net,
        pos,
        size: diameter,
        drill: diameter / 2,
        layers: (LayerId::F_CU, LayerId::F_CU),
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        drill_info: Default::default(),
    });
}

fn add_netclass(b: &mut Board, name: &str, nets: &[&str]) {
    let r = Arc::make_mut(&mut b.rules);
    let idx = r.netclasses().len();
    r.netclasses_mut().push(NetClass {
        name: name.to_owned(),
        clearance: None,
        track_width: None,
        via_diameter: None,
        via_drill: None,
        diff_pair_gap: None,
        microvia_diameter: None,
        microvia_drill: None,
        diff_pair_width: None,
        diff_pair_via_gap: None,
        priority: None,
        patterns: Vec::new(),
    });
    for &n in nets {
        r.net_to_class_mut().entry(n.to_owned()).or_default().push(idx);
    }
}

fn creepage_violations(v: &[Violation]) -> Vec<&Violation> {
    v.iter().filter(|x| x.kind == "creepage").collect()
}

// req: REQ_RUL_050
#[test]
fn req_rul_050_creepage_below_rule_flagged() {
    let mut b = base_board();
    add_edge_rect(
        &mut b,
        "edge-outer",
        Point::new(-20 * MM, -20 * MM),
        Point::new(20 * MM, 20 * MM),
    );
    let hv = b.intern_net("HV");
    let lv = b.intern_net("LV");

    // Copper edges at x = -1.0 mm and x = +1.0 mm -> straight-line gap = 2.0 mm.
    add_smd_circle(&mut b, "pad-hv", hv, Point::new(-1_500_000, 0), MM);
    add_smd_circle(&mut b, "pad-lv", lv, Point::new(1_500_000, 0), MM);

    b.custom_rules = r#"(version 1)
(rule "hv_creepage"
  (constraint creepage (min 5mm))
  (condition "A.NetName == 'HV' && B.NetName == 'LV'"))
"#
    .into();

    let all = run_board(&b, &DrcOptions::default());
    let hits = creepage_violations(&all);
    assert_eq!(hits.len(), 1, "expected 1 creepage violation, got {hits:?}");
    let v = hits[0];
    assert_eq!(v.required, Some(5 * MM));
    let actual = v.actual.expect("creepage actual distance");
    assert!(
        (actual - 2 * MM).abs() <= 5_000,
        "expected ~2.0 mm creepage, got {actual} nm"
    );
    assert_eq!(v.layer, Some(LayerId::F_CU));
    assert!(
        v.rule.contains("hv_creepage") && v.rule.contains("path:"),
        "violation rule should report rule name and path: {}",
        v.rule
    );
}

// req: REQ_RUL_050
#[test]
fn req_rul_050_slot_between_conductors_lengthens_path_and_clears_violation() {
    let mut b = base_board();
    add_edge_rect(
        &mut b,
        "edge-outer",
        Point::new(-20 * MM, -20 * MM),
        Point::new(20 * MM, 20 * MM),
    );
    let hv = b.intern_net("HV");
    let lv = b.intern_net("LV");

    add_netclass(&mut b, "HV_CLASS", &["HV"]);
    add_netclass(&mut b, "LV_CLASS", &["LV"]);

    // Straight-line gap = 2.0 mm (< 5.0 mm rule).
    add_smd_circle(&mut b, "pad-hv", hv, Point::new(-1_500_000, 0), MM);
    add_smd_circle(&mut b, "pad-lv", lv, Point::new(1_500_000, 0), MM);

    // Long slot from y = -4 mm to y = +4 mm between the conductors:
    // shortest surface path goes around (-0.2, ±4) and (0.2, ±4) => ~8.56 mm (> 5.0 mm).
    add_edge_rect(
        &mut b,
        "slot-long",
        Point::new(-200_000, -4 * MM),
        Point::new(200_000, 4 * MM),
    );

    b.custom_rules = r#"(version 1)
(rule "class_creepage"
  (constraint creepage (min 5mm))
  (condition "A.NetClass == 'HV_CLASS' && B.NetClass == 'LV_CLASS'"))
"#
    .into();

    let all = run_board(&b, &DrcOptions::default());
    let hits = creepage_violations(&all);
    assert!(
        hits.is_empty(),
        "slot should lengthen creepage path above 5 mm and clear violation, got {hits:?}"
    );

    // Replace with a short slot (y = -1 mm to +1 mm): path around slot is ~2.96 mm (< 5.0 mm).
    let mut b2 = base_board();
    add_edge_rect(
        &mut b2,
        "edge-outer",
        Point::new(-20 * MM, -20 * MM),
        Point::new(20 * MM, 20 * MM),
    );
    let hv2 = b2.intern_net("HV");
    let lv2 = b2.intern_net("LV");
    add_netclass(&mut b2, "HV_CLASS", &["HV"]);
    add_netclass(&mut b2, "LV_CLASS", &["LV"]);
    add_smd_circle(&mut b2, "pad-hv", hv2, Point::new(-1_500_000, 0), MM);
    add_smd_circle(&mut b2, "pad-lv", lv2, Point::new(1_500_000, 0), MM);
    add_edge_rect(
        &mut b2,
        "slot-short",
        Point::new(-200_000, -MM),
        Point::new(200_000, MM),
    );
    b2.custom_rules = b.custom_rules.clone();

    let all2 = run_board(&b2, &DrcOptions::default());
    let hits2 = creepage_violations(&all2);
    assert_eq!(hits2.len(), 1, "short slot should still violate 5 mm rule: {hits2:?}");
    let actual = hits2[0].actual.expect("actual creepage");
    assert!(
        actual > 2_500_000 && actual < 3_500_000,
        "expected path around short slot (~2.96 mm), got {actual} nm"
    );
}

#[test]
fn creepage_notch_in_outline_lengthens_path() {
    let mut b = base_board();
    // U-shaped board outline: two arms extending to y = +10 mm separated by a notch
    // from x = -1 mm to x = +1 mm down to y = -4 mm.
    let pts = vec![
        Point::new(-10 * MM, -10 * MM),
        Point::new(10 * MM, -10 * MM),
        Point::new(10 * MM, 10 * MM),
        Point::new(MM, 10 * MM),
        Point::new(MM, -4 * MM),
        Point::new(-MM, -4 * MM),
        Point::new(-MM, 10 * MM),
        Point::new(-10 * MM, 10 * MM),
    ];
    b.graphics.push(Graphic {
        uuid: "u-outline".into(),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        geom: GraphicGeom::Poly(pts),
        net: NetId::NONE,
    });

    let hv = b.intern_net("HV");
    let lv = b.intern_net("LV");
    // Conductors on opposite arms at y = 0, x = -2.5 mm and x = +2.5 mm (straight line 4 mm across air).
    // Around the notch at y = -4 mm, path is > 10 mm.
    add_smd_circle(&mut b, "pad-hv", hv, Point::new(-2_500_000, 0), MM);
    add_smd_circle(&mut b, "pad-lv", lv, Point::new(2_500_000, 0), MM);

    b.custom_rules = r#"(version 1)
(rule "notch_creepage"
  (constraint creepage (min 6mm))
  (condition "A.NetName == 'HV' && B.NetName == 'LV'"))
"#
    .into();

    let hits = run_board(&b, &DrcOptions::default());
    assert!(
        creepage_violations(&hits).is_empty(),
        "path around outline notch (> 10 mm) should satisfy 6 mm creepage: {hits:?}"
    );
}

#[test]
fn creepage_deterministic_across_threads() {
    let mut b = base_board();
    add_edge_rect(
        &mut b,
        "edge-outer",
        Point::new(-20 * MM, -20 * MM),
        Point::new(20 * MM, 20 * MM),
    );
    let hv = b.intern_net("HV");
    let lv = b.intern_net("LV");
    add_smd_circle(&mut b, "pad-hv", hv, Point::new(-1_500_000, 0), MM);
    add_smd_circle(&mut b, "pad-lv", lv, Point::new(1_500_000, 0), MM);
    add_edge_rect(
        &mut b,
        "slot-short",
        Point::new(-200_000, -MM),
        Point::new(200_000, MM),
    );
    b.custom_rules = r#"(version 1)
(rule "det_creepage"
  (constraint creepage (min 5mm))
  (condition "A.NetName == 'HV' && B.NetName == 'LV'"))
"#
    .into();

    let idx = CopperIndex::build(&b);
    let opts = DrcOptions::default();
    let run_threads = |n: usize| {
        rayon::ThreadPoolBuilder::new()
            .num_threads(n)
            .build()
            .unwrap()
            .install(|| run(&b, &idx, &opts))
    };
    let v1 = run_threads(1);
    let v8 = run_threads(8);
    assert_eq!(v1, v8);
}
