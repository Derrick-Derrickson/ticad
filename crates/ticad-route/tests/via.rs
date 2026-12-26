//! Acceptance tests for T2.410: via types, spans and rule-driven via choice.

use std::sync::Arc;
use ticad_core::{snapshot::Part, Snapshot};
use ticad_geom::CopperIndex;
use ticad_model::stack::{LayerStack, ViaKind, ViaSpan};
use ticad_model::*;
use ticad_route::auto::{autoroute, AutoOptions};
use ticad_route::{via_for, Outcome, Route, RouteSettings, Start};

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
    b.intern_net("SIG");
    b
}

// req: REQ_RTE_101
#[test]
fn req_rte_101_all_four_via_types_created_against_stack_spans() {
    let b = four_layer_board_with_spans();
    let net = b.net("SIG").unwrap();
    let idx = Arc::new(CopperIndex::build(&b));
    let snap = Snapshot::new(1, Arc::new(b)).with_part(1, Part::Index(idx));
    let pos = Point::new(5 * MM, 5 * MM);

    let through = via_for(&snap, net, LayerId::F_CU, LayerId::B_CU, pos).unwrap();
    assert_eq!(through.kind, ViaKind::Through);
    assert_eq!(through.layers, (LayerId::F_CU, LayerId::B_CU));

    let blind = via_for(&snap, net, LayerId::F_CU, LayerId::inner(2), pos).unwrap();
    assert_eq!(blind.kind, ViaKind::Blind);
    assert_eq!(blind.layers, (LayerId::F_CU, LayerId::inner(2)));

    let buried = via_for(&snap, net, LayerId::inner(2), LayerId::inner(1), pos).unwrap();
    assert_eq!(buried.kind, ViaKind::Buried);
    assert_eq!(buried.layers, (LayerId::inner(1), LayerId::inner(2)));

    let micro = via_for(&snap, net, LayerId::inner(1), LayerId::F_CU, pos).unwrap();
    assert_eq!(micro.kind, ViaKind::Micro);
    assert_eq!(micro.layers, (LayerId::F_CU, LayerId::inner(1)));

    // Route session creates vias with the resolved span.
    let mut r = Route::begin_on(
        Arc::new(snap),
        Start::Point { at: pos, layer: LayerId::F_CU, net: Some("SIG") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    assert!(matches!(r.via_on_snapshot(LayerId::inner(1)), Outcome::Accepted { .. }));
    assert_eq!(r.vias.len(), 1);
    assert_eq!(r.vias[0].layers, (LayerId::F_CU, LayerId::inner(1)));
}

// req: REQ_BRD_041
#[test]
fn req_brd_041_via_on_unpermitted_span_refused() {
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
    b.stack.add_span(ViaSpan { name: "micro_top".into(), kind: ViaKind::Micro, from: f, to: i1 }).unwrap();
    b.stack.add_span(ViaSpan { name: "micro_bot".into(), kind: ViaKind::Micro, from: i2, to: bcu }).unwrap();
    let net = b.intern_net("SIG");

    let idx = Arc::new(CopperIndex::build(&b));
    let snap = Snapshot::new(1, Arc::new(b)).with_part(1, Part::Index(idx));
    let pos = Point::new(5 * MM, 5 * MM);

    // Buried In1.Cu..In2.Cu is not covered by any permitted span.
    let err = via_for(&snap, net, LayerId::inner(1), LayerId::inner(2), pos).unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("micro_top") && msg.contains("micro_bot"), "expected permitted spans in message, got: {msg}");
    assert!(msg.contains("F.Cu") && msg.contains("B.Cu") && msg.contains("In1.Cu") && msg.contains("In2.Cu"), "expected layer names in message, got: {msg}");

    // Route session also refuses the unpermitted span with the permitted spans in the blocker message.
    let mut r = Route::begin_on(
        Arc::new(snap),
        Start::Point { at: pos, layer: LayerId::inner(1), net: Some("SIG") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    match r.via_on_snapshot(LayerId::inner(2)) {
        Outcome::Rejected { blocker, .. } => {
            assert!(blocker.what.contains("micro_top") && blocker.what.contains("micro_bot"), "got: {}", blocker.what);
        }
        other => panic!("expected rejection, got {other:?}"),
    }
}

// req: REQ_RUL_067
#[test]
fn req_rul_067_router_via_uses_style_of_net_and_region() {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    b.stack = LayerStack::default_for(&["F.Cu".to_owned(), "B.Cu".to_owned()], 1_600_000);
    {
        let r = Arc::make_mut(&mut b.rules);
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
    let sig = b.intern_net("SIG1");
    let pwr = b.intern_net("PWR1");

    // Rule area "BGA" covering [15mm..25mm, -5mm..5mm].
    b.zones.push(Zone {
        net: NetId(0),
        layers: LayerSet::single(LayerId::F_CU).union(LayerSet::single(LayerId::B_CU)),
        name: "BGA".into(),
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
        keepout: Some(Keepout { tracks: false, vias: false, pads: false, copperpour: false, footprints: false, height: None, keep_in: None, stencil: None }),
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
        "(constraint via_diameter (opt 0.45mm)) ",
        "(constraint hole_size (opt 0.22mm)))\n",
    )
    .to_owned();

    let idx = Arc::new(CopperIndex::build(&b));
    let snap = Arc::new(Snapshot::new(1, Arc::new(b)).with_part(1, Part::Index(idx.clone())));

    let outside = Point::new(5 * MM, 0);
    let inside = Point::new(20 * MM, 0);

    // 1. Signal net outside rule area.
    let v_sig = via_for(&snap, sig, LayerId::F_CU, LayerId::B_CU, outside).unwrap();
    assert_eq!((v_sig.size, v_sig.drill), (650_000, 300_000));

    // 2. Power net outside rule area.
    let v_pwr = via_for(&snap, pwr, LayerId::F_CU, LayerId::B_CU, outside).unwrap();
    assert_eq!((v_pwr.size, v_pwr.drill), (1_100_000, 550_000));

    // 3. Inside the "BGA" rule area.
    let v_bga = via_for(&snap, sig, LayerId::F_CU, LayerId::B_CU, inside).unwrap();
    assert_eq!((v_bga.size, v_bga.drill), (450_000, 220_000));

    assert_ne!((v_sig.size, v_sig.drill), (v_pwr.size, v_pwr.drill));
    assert_ne!((v_sig.size, v_sig.drill), (v_bga.size, v_bga.drill));
    assert_ne!((v_pwr.size, v_pwr.drill), (v_bga.size, v_bga.drill));

    // Autorouter also places vias using the resolved style of the net and region.
    let mut r_pwr = Route::begin_on(
        snap.clone(),
        Start::Point { at: Point::new(0, 0), layer: LayerId::F_CU, net: Some("PWR1") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    autoroute(&snap.board, &idx, &mut r_pwr, Point::new(5 * MM, 0), LayerSet::single(LayerId::B_CU), &AutoOptions::default()).unwrap();
    assert!(!r_pwr.vias.is_empty());
    assert_eq!((r_pwr.vias[0].size, r_pwr.vias[0].drill), (1_100_000, 550_000));

    let mut r_bga = Route::begin_on(
        snap.clone(),
        Start::Point { at: Point::new(18 * MM, 0), layer: LayerId::F_CU, net: Some("SIG1") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    autoroute(&snap.board, &idx, &mut r_bga, Point::new(22 * MM, 0), LayerSet::single(LayerId::B_CU), &AutoOptions::default()).unwrap();
    assert!(!r_bga.vias.is_empty());
    assert_eq!((r_bga.vias[0].size, r_bga.vias[0].drill), (450_000, 220_000));
}

#[test]
fn through_via_on_four_layer_board_without_span_table() {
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

    let idx = Arc::new(CopperIndex::build(&b));
    let snap = Arc::new(Snapshot::new(1, Arc::new(b)).with_part(1, Part::Index(idx)));
    let pos = Point::new(5 * MM, 5 * MM);

    let pad = via_for(&snap, net, LayerId::F_CU, LayerId::inner(1), pos).unwrap();
    assert_eq!(pad.kind, ViaKind::Through);
    assert_eq!(pad.layers, (LayerId::F_CU, LayerId::B_CU));

    let mut r = Route::begin_on(
        snap,
        Start::Point { at: pos, layer: LayerId::F_CU, net: Some("SIG") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    assert!(matches!(r.via_on_snapshot(LayerId::inner(1)), Outcome::Accepted { .. }));
    assert_eq!(r.vias.len(), 1);
    assert_eq!(r.vias[0].layers, (LayerId::F_CU, LayerId::B_CU));
}

#[test]
fn explicit_spans_fall_back_to_smallest_covering_span() {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::inner(1), LayerId::inner(2), LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    b.stack = LayerStack::default_for(
        &["F.Cu".to_owned(), "In1.Cu".to_owned(), "In2.Cu".to_owned(), "B.Cu".to_owned()],
        1_600_000,
    );
    let uid = |name: &str| b.stack.layer(name).unwrap().uid;
    let (f, i2, bcu) = (uid("F.Cu"), uid("In2.Cu"), uid("B.Cu"));
    b.stack.add_span(ViaSpan { name: "through".into(), kind: ViaKind::Through, from: f, to: bcu }).unwrap();
    b.stack.add_span(ViaSpan { name: "blind".into(), kind: ViaKind::Blind, from: f, to: i2 }).unwrap();
    let net = b.intern_net("SIG");

    let idx = Arc::new(CopperIndex::build(&b));
    let snap = Snapshot::new(1, Arc::new(b)).with_part(1, Part::Index(idx));
    let pos = Point::new(5 * MM, 5 * MM);

    // In1.Cu..In2.Cu is covered by both blind (F.Cu..In2.Cu) and through (F.Cu..B.Cu);
    // the smaller blind span is preferred.
    let inner = via_for(&snap, net, LayerId::inner(1), LayerId::inner(2), pos).unwrap();
    assert_eq!(inner.kind, ViaKind::Blind);
    assert_eq!(inner.layers, (LayerId::F_CU, LayerId::inner(2)));

    // In2.Cu..B.Cu is only covered by through (F.Cu..B.Cu).
    let bot = via_for(&snap, net, LayerId::inner(2), LayerId::B_CU, pos).unwrap();
    assert_eq!(bot.kind, ViaKind::Through);
    assert_eq!(bot.layers, (LayerId::F_CU, LayerId::B_CU));
}
