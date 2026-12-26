//! T2.508: Via style (REQ_RUL_066), via type/span (REQ_RUL_068), and microvia stack rules (REQ_RTE_103).

use ticad_drc::{DrcOptions, Violation};
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::board::NetClass;
use ticad_model::stack::{LayerStack, ViaKind, ViaSpan};
use ticad_model::{
    Board, Keepout, LayerDef, LayerId, LayerSet, NetId, Nm, Point, Via, Zone, ZoneConnection,
};
use ticad_rules::{Resolver, Subject};

const MM: Nm = 1_000_000;

fn four_layer_board_with_spans() -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::inner(1), LayerId::inner(2), LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    b.stack = LayerStack::default_for(
        &["F.Cu".to_owned(), "In1.Cu".to_owned(), "In2.Cu".to_owned(), "B.Cu".to_owned()],
        1_600_000,
    );
    let uid = |name: &str| b.stack.layer(name).unwrap().uid;
    let (f, i1, i2, bcu) = (uid("F.Cu"), uid("In1.Cu"), uid("In2.Cu"), uid("B.Cu"));
    b.stack.add_span(ViaSpan { name: "through".into(), kind: ViaKind::Through, from: f, to: bcu }).unwrap();
    b.stack.add_span(ViaSpan { name: "blind".into(), kind: ViaKind::Blind, from: f, to: i2 }).unwrap();
    b.stack.add_span(ViaSpan { name: "buried".into(), kind: ViaKind::Buried, from: i1, to: i2 }).unwrap();
    b.stack.add_span(ViaSpan { name: "micro".into(), kind: ViaKind::Micro, from: f, to: i1 }).unwrap();
    b
}

fn six_layer_hdi_board() -> Board {
    let mut b = Board::new();
    for id in [
        LayerId::F_CU,
        LayerId::inner(1),
        LayerId::inner(2),
        LayerId::inner(3),
        LayerId::inner(4),
        LayerId::B_CU,
    ] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    b.stack = LayerStack::default_for(
        &[
            "F.Cu".to_owned(),
            "In1.Cu".to_owned(),
            "In2.Cu".to_owned(),
            "In3.Cu".to_owned(),
            "In4.Cu".to_owned(),
            "B.Cu".to_owned(),
        ],
        1_600_000,
    );
    let uid = |name: &str| b.stack.layer(name).unwrap().uid;
    let (f, i1, i2, i3, i4, bcu) = (
        uid("F.Cu"),
        uid("In1.Cu"),
        uid("In2.Cu"),
        uid("In3.Cu"),
        uid("In4.Cu"),
        uid("B.Cu"),
    );
    b.stack.add_span(ViaSpan { name: "through".into(), kind: ViaKind::Through, from: f, to: bcu }).unwrap();
    b.stack.add_span(ViaSpan { name: "micro_1".into(), kind: ViaKind::Micro, from: f, to: i1 }).unwrap();
    b.stack.add_span(ViaSpan { name: "buried_12".into(), kind: ViaKind::Buried, from: i1, to: i2 }).unwrap();
    b.stack.add_span(ViaSpan { name: "buried_23".into(), kind: ViaKind::Buried, from: i2, to: i3 }).unwrap();
    b.stack.add_span(ViaSpan { name: "buried_14".into(), kind: ViaKind::Buried, from: i1, to: i4 }).unwrap();
    b
}

fn make_via(pos: Point, size: Nm, drill: Nm, layers: (LayerId, LayerId), net: NetId, uuid: &str) -> Via {
    Via {
        pos,
        size,
        drill,
        layers,
        net,
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: uuid.to_owned(),
        drill_info: Default::default(),
    }
}

fn run_drc(b: &Board) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    ticad_drc::run(b, &idx, &DrcOptions::default())
}

// req: REQ_RUL_066
#[test]
fn req_rul_066_via_differing_from_allowed_style_flagged() {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    b.stack = LayerStack::default_for(&["F.Cu".to_owned(), "B.Cu".to_owned()], 1_600_000);
    let sig = b.intern_net("SIG1");
    let pwr = b.intern_net("PWR1");

    {
        let r = std::sync::Arc::make_mut(&mut b.rules);
        r.min_via_diameter = 400_000;
        r.min_through_hole = 200_000;
        r.min_annular_ring = 100_000;
        r.via_size = 600_000;
        r.via_drill = 300_000;
        r.netclasses_mut().push(NetClass {
            name: "Signal".into(),
            clearance: None,
            track_width: None,
            via_diameter: Some(650_000),
            via_drill: Some(300_000),
            diff_pair_gap: None,
            microvia_diameter: None,
            microvia_drill: None,
            diff_pair_width: None,
            diff_pair_via_gap: None,
            priority: None,
            patterns: vec!["SIG*".into()],
        });
        r.netclasses_mut().push(NetClass {
            name: "Power".into(),
            clearance: None,
            track_width: None,
            via_diameter: Some(1_100_000),
            via_drill: Some(550_000),
            diff_pair_gap: None,
            microvia_diameter: None,
            microvia_drill: None,
            diff_pair_width: None,
            diff_pair_via_gap: None,
            priority: None,
            patterns: vec!["PWR*".into()],
        });
    }

    // Rule area "BGA" at x in [15mm, 25mm], y in [-5mm, 5mm]
    b.zones.push(Zone {
        name: "BGA".into(),
        net: NetId(0),
        layers: LayerSet::single(LayerId::F_CU).union(LayerSet::single(LayerId::B_CU)),
        priority: 0,
        outline: vec![vec![
            Point::new(15 * MM, -5 * MM),
            Point::new(25 * MM, -5 * MM),
            Point::new(25 * MM, 5 * MM),
            Point::new(15 * MM, 5 * MM),
        ]],
        fills: Default::default(),
        clearance: 0,
        min_thickness: 100_000,
        thermal_gap: 200_000,
        thermal_bridge_width: 200_000,
        keepout: Some(Keepout {
            tracks: false,
            vias: false,
            pads: false,
            copperpour: false,
            footprints: false,
            height: None,
            keep_in: None,
            stencil: None,
        }),
        pad_connection: ZoneConnection::Thermal,
        island_removal: 1,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "bga-area".into(),
    });
    b.custom_rules = concat!(
        "(version 1)\n",
        "(rule \"bga_via\" (condition \"A.intersectsArea('BGA')\") ",
        "(constraint via_diameter (min 0.45mm) (opt 0.45mm) (max 0.45mm)) ",
        "(constraint hole_size (min 0.22mm) (opt 0.22mm) (max 0.22mm)))\n",
        "(rule \"pwr_via\" (condition \"A.NetClass == 'Power'\") ",
        "(constraint via_diameter (min 0.90mm) (max 1.30mm)) ",
        "(constraint hole_size (min 0.45mm) (max 0.65mm)))\n",
    )
    .to_owned();

    // Clean vias:
    // - Netclass opt (650k, 300k) and another size within min..max (800k, 300k) are both allowed.
    b.vias.push(make_via(Point::new(5 * MM, 0), 650_000, 300_000, (LayerId::F_CU, LayerId::B_CU), sig, "v-sig-opt-ok"));
    b.vias.push(make_via(Point::new(5 * MM, 2 * MM), 800_000, 300_000, (LayerId::F_CU, LayerId::B_CU), sig, "v-sig-range-ok"));
    b.vias.push(make_via(Point::new(5 * MM, 5 * MM), 1_100_000, 550_000, (LayerId::F_CU, LayerId::B_CU), pwr, "v-pwr-ok"));
    b.vias.push(make_via(Point::new(20 * MM, 0), 450_000, 220_000, (LayerId::F_CU, LayerId::B_CU), sig, "v-bga-ok"));

    // Router's via_style matches DRC with 0 violations:
    let res = Resolver::new(&b);
    let bga_pos = Point::new(20 * MM, -2 * MM);
    let probe = [Prim::cap(bga_pos, bga_pos, 1)];
    let resolved = res.via_style(&b, Subject { item: ItemRef::Via(u32::MAX), net: sig, prims: &probe });
    assert_eq!((resolved.size, resolved.drill), (450_000, 220_000));
    b.vias.push(make_via(bga_pos, resolved.size, resolved.drill, (LayerId::F_CU, LayerId::B_CU), sig, "v-router-ok"));

    // Below board min_via_diameter (0.40mm):
    b.vias.push(make_via(Point::new(5 * MM, -5 * MM), 350_000, 200_000, (LayerId::F_CU, LayerId::B_CU), sig, "v-sig-bad-size"));
    // Below Power min hole_size (0.45mm):
    b.vias.push(make_via(Point::new(5 * MM, -10 * MM), 1_100_000, 400_000, (LayerId::F_CU, LayerId::B_CU), pwr, "v-pwr-bad-drill"));
    // SIG1 inside BGA differing from explicit exact style (0.45mm / 0.22mm):
    b.vias.push(make_via(Point::new(20 * MM, 2 * MM), 650_000, 300_000, (LayerId::F_CU, LayerId::B_CU), sig, "v-bga-bad"));

    let mut flagged: Vec<String> = run_drc(&b)
        .into_iter()
        .filter(|v| matches!(v.kind, "via_style" | "via_diameter" | "drill_out_of_range"))
        .map(|v| v.item_uuids[0].clone())
        .collect();
    flagged.sort();
    flagged.dedup();

    assert_eq!(
        flagged,
        vec![
            "v-bga-bad".to_owned(),
            "v-pwr-bad-drill".to_owned(),
            "v-sig-bad-size".to_owned(),
        ]
    );
}

// req: REQ_RUL_068
#[test]
fn req_rul_068_via_type_or_span_not_allowed_for_layer_pair_flagged() {
    let mut b = four_layer_board_with_spans();
    let net = b.intern_net("SIG");

    // Permitted spans in four_layer_board_with_spans():
    // - through: F.Cu..B.Cu
    // - blind:   F.Cu..In2.Cu
    // - buried:  In1.Cu..In2.Cu
    // - micro:   F.Cu..In1.Cu

    // Clean vias:
    b.vias.push(make_via(Point::new(0, 0), 600_000, 300_000, (LayerId::F_CU, LayerId::B_CU), net, "v-through-ok"));
    b.vias.push(make_via(Point::new(5 * MM, 0), 600_000, 300_000, (LayerId::F_CU, LayerId::inner(2)), net, "v-blind-ok"));
    b.vias.push(make_via(Point::new(10 * MM, 0), 600_000, 300_000, (LayerId::inner(1), LayerId::inner(2)), net, "v-buried-ok"));
    b.vias.push(make_via(Point::new(15 * MM, 0), 600_000, 300_000, (LayerId::F_CU, LayerId::inner(1)), net, "v-micro-ok"));

    // Disallowed spans:
    // - In2.Cu..B.Cu (no micro/blind span defined on bottom side)
    b.vias.push(make_via(Point::new(20 * MM, 0), 600_000, 300_000, (LayerId::inner(2), LayerId::B_CU), net, "v-bot-micro-bad"));
    // - In1.Cu..B.Cu (no blind span defined from B.Cu to In1.Cu)
    b.vias.push(make_via(Point::new(25 * MM, 0), 600_000, 300_000, (LayerId::inner(1), LayerId::B_CU), net, "v-bot-blind-bad"));
    // - Same layer F.Cu..F.Cu
    b.vias.push(make_via(Point::new(30 * MM, 0), 600_000, 300_000, (LayerId::F_CU, LayerId::F_CU), net, "v-same-layer-bad"));

    let mut flagged: Vec<String> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "via_span")
        .map(|v| v.item_uuids[0].clone())
        .collect();
    flagged.sort();

    assert_eq!(
        flagged,
        vec![
            "v-bot-blind-bad".to_owned(),
            "v-bot-micro-bad".to_owned(),
            "v-same-layer-bad".to_owned(),
        ]
    );
}

#[test]
fn imported_board_without_span_table_allows_blind_buried_micro_vias() {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::inner(1), LayerId::inner(2), LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    b.stack = LayerStack::default_for(
        &["F.Cu".to_owned(), "In1.Cu".to_owned(), "In2.Cu".to_owned(), "B.Cu".to_owned()],
        1_600_000,
    );
    assert!(b.stack.spans.is_empty());
    let net = b.intern_net("SIG");

    b.vias.push(make_via(Point::new(0, 0), 600_000, 300_000, (LayerId::F_CU, LayerId::B_CU), net, "v-through"));
    b.vias.push(make_via(Point::new(5 * MM, 0), 600_000, 300_000, (LayerId::F_CU, LayerId::inner(2)), net, "v-blind"));
    b.vias.push(make_via(Point::new(10 * MM, 0), 600_000, 300_000, (LayerId::inner(1), LayerId::inner(2)), net, "v-buried"));
    b.vias.push(make_via(Point::new(15 * MM, 0), 300_000, 150_000, (LayerId::F_CU, LayerId::inner(1)), net, "v-micro"));
    b.vias.push(make_via(Point::new(20 * MM, 0), 600_000, 300_000, (LayerId::F_CU, LayerId::F_CU), net, "v-same-bad"));

    let flagged: Vec<String> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "via_span")
        .map(|v| v.item_uuids[0].clone())
        .collect();
    assert_eq!(flagged, vec!["v-same-bad".to_owned()]);
}

fn three_layer_micro_board() -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::inner(1), LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    b.stack = LayerStack::default_for(
        &["F.Cu".to_owned(), "In1.Cu".to_owned(), "B.Cu".to_owned()],
        1_600_000,
    );
    let uid = |name: &str| b.stack.layer(name).unwrap().uid;
    let (f, i1, bcu) = (uid("F.Cu"), uid("In1.Cu"), uid("B.Cu"));
    b.stack.add_span(ViaSpan { name: "micro_top".into(), kind: ViaKind::Micro, from: f, to: i1 }).unwrap();
    b.stack.add_span(ViaSpan { name: "micro_bot".into(), kind: ViaKind::Micro, from: i1, to: bcu }).unwrap();
    b
}

// req: REQ_RTE_103
#[test]
fn req_rte_103_stacked_and_staggered_microvia_rules_checked() {
    // Part A: 3-layer board with ViaKind::Micro on both outer-to-inner pairs.
    let mut b = three_layer_micro_board();
    let net = b.intern_net("SIG");

    // 1. Stacked microvia pair (F.Cu..In1.Cu + In1.Cu..B.Cu at (0, 0)):
    b.vias.push(make_via(Point::new(0, 0), 250_000, 100_000, (LayerId::F_CU, LayerId::inner(1)), net, "s2-a"));
    b.vias.push(make_via(Point::new(0, 0), 250_000, 100_000, (LayerId::inner(1), LayerId::B_CU), net, "s2-b"));

    // 2. Staggered microvia pair below min stagger 0.30mm (0.20mm apart):
    b.vias.push(make_via(Point::new(15 * MM, 0), 250_000, 100_000, (LayerId::F_CU, LayerId::inner(1)), net, "stag-bad-a"));
    b.vias.push(make_via(Point::new(15 * MM + 200_000, 0), 250_000, 100_000, (LayerId::inner(1), LayerId::B_CU), net, "stag-bad-b"));

    // 3. Staggered microvia pair >= 0.30mm (0.35mm apart):
    b.vias.push(make_via(Point::new(20 * MM, 0), 250_000, 100_000, (LayerId::F_CU, LayerId::inner(1)), net, "stag-ok-a"));
    b.vias.push(make_via(Point::new(20 * MM + 350_000, 0), 250_000, 100_000, (LayerId::inner(1), LayerId::B_CU), net, "stag-ok-b"));

    // With NO microvia_stack_height rule set, the 2-high stack is not flagged for stack height.
    b.custom_rules = "(version 1)\n(rule \"hdi_stagger\" (constraint microvia_stagger (min 0.30mm)))\n".to_owned();
    let viols_no_limit: Vec<Violation> = run_drc(&b).into_iter().filter(|v| v.kind == "microvia_stack").collect();
    let uuids_no_limit: Vec<&str> = viols_no_limit.iter().flat_map(|v| v.item_uuids.iter().map(String::as_str)).collect();
    assert!(!uuids_no_limit.contains(&"s2-a"), "no stack-height rule should not flag 2-high stack");
    assert!(!uuids_no_limit.contains(&"stag-ok-a"), "0.35mm stagger should be allowed");
    assert!(uuids_no_limit.iter().any(|u| *u == "stag-bad-a" || *u == "stag-bad-b"), "0.20mm stagger should be flagged");

    // With max 2, 2-high stack is allowed; with max 1, 2-high stack is flagged as count 2 > 1.
    b.custom_rules = "(version 1)\n(rule \"hdi_stack\" (constraint microvia_stack_height (max 2)))\n".to_owned();
    let viols_max2: Vec<Violation> = run_drc(&b).into_iter().filter(|v| v.kind == "microvia_stack").collect();
    assert!(viols_max2.iter().all(|v| !v.item_uuids.iter().any(|u| u == "s2-a")), "max 2 should allow 2-high stack");

    b.custom_rules = "(version 1)\n(rule \"hdi_stack\" (constraint microvia_stack_height (max 1)))\n".to_owned();
    let viols_max1: Vec<Violation> = run_drc(&b).into_iter().filter(|v| v.kind == "microvia_stack").collect();
    let stack_viol = viols_max1.iter().find(|v| v.item_uuids.iter().any(|u| u == "s2-a")).expect("max 1 should flag 2-high stack");
    assert_eq!(stack_viol.required, Some(1));
    assert_eq!(stack_viol.actual, Some(2));

    // Part B: 6-layer board with microvia + buried vias.
    let mut b6 = six_layer_hdi_board();
    let net6 = b6.intern_net("SIG");
    b6.custom_rules = concat!(
        "(version 1)\n",
        "(rule \"hdi_stack\" (constraint microvia_stack_height (max 1)))\n",
        "(rule \"hdi_stagger\" (constraint microvia_stagger (min 0.30mm)))\n",
    )
    .to_owned();

    // Microvia (F.Cu..In1.Cu) stacked on a buried via (In1.Cu..In4.Cu) -> flagged!
    b6.vias.push(make_via(Point::new(10 * MM, 0), 250_000, 100_000, (LayerId::F_CU, LayerId::inner(1)), net6, "sb-micro"));
    b6.vias.push(make_via(Point::new(10 * MM, 0), 400_000, 200_000, (LayerId::inner(1), LayerId::inner(4)), net6, "sb-buried"));

    // Adjacent buried vias (In1.Cu..In2.Cu + In2.Cu..In3.Cu, ViaKind::Buried) -> NOT microvias, so NOT flagged by microvia_stack!
    b6.vias.push(make_via(Point::new(20 * MM, 0), 400_000, 200_000, (LayerId::inner(1), LayerId::inner(2)), net6, "buried-12"));
    b6.vias.push(make_via(Point::new(20 * MM, 0), 400_000, 200_000, (LayerId::inner(2), LayerId::inner(3)), net6, "buried-23"));

    let flagged6: Vec<String> = run_drc(&b6)
        .into_iter()
        .filter(|v| v.kind == "microvia_stack")
        .flat_map(|v| v.item_uuids)
        .collect();
    assert!(
        flagged6.iter().any(|s| s == "sb-micro") && flagged6.iter().any(|s| s == "sb-buried"),
        "microvia on buried via should be flagged, got {flagged6:?}"
    );
    assert!(
        !flagged6.iter().any(|s| s == "buried-12" || s == "buried-23"),
        "buried vias should not trigger microvia_stack, got {flagged6:?}"
    );
}
