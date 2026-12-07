//! Acceptance tests for T2.475: layer change with automatic via, via type choice and layer pairs.

use std::sync::Arc;
use ticad_core::{snapshot::Part, Snapshot};
use ticad_geom::CopperIndex;
use ticad_model::stack::{LayerStack, ViaKind, ViaSpan};
use ticad_model::*;
use ticad_route::layer_change::{change_layer, permitted_via_types, select_via_type, toggle_layer_pair};
use ticad_route::{Outcome, Route, RouteSettings, Start};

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
    b.intern_net("OTHER");
    b
}

fn two_layer_through_only_board() -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    b.stack = LayerStack::default_for(&["F.Cu".to_owned(), "B.Cu".to_owned()], 1_600_000);
    b.intern_net("SIG");
    b
}

// req: REQ_RTE_020
#[test]
fn req_rte_020_layer_change_inserts_compliant_via_and_route_continues_on_target_layer() {
    let mut b = four_layer_board_with_spans();
    // Place an obstacle track on OTHER net near (10, 5) so a via at (10, 5) violates clearance,
    // while (10, 6) or nearby is legal.
    let other = b.net("OTHER").unwrap();
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a: Point::new(8 * MM, 5 * MM), b: Point::new(12 * MM, 5 * MM) },
        width: 250_000,
        layer: LayerId::F_CU,
        net: other,
        locked: false,
        uuid: "obs-1".into(),
    });

    let idx = Arc::new(CopperIndex::build(&b));
    let snap = Arc::new(Snapshot::new(1, Arc::new(b)).with_part(1, Part::Index(idx)));

    let mut r = Route::begin_on(
        snap.clone(),
        Start::Point { at: Point::new(5 * MM, 7 * MM), layer: LayerId::F_CU, net: Some("SIG") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();

    // Route to a clear spot (10, 7) and change layer to In1.Cu (uses micro via F.Cu..In1.Cu).
    assert!(matches!(r.to(&snap.board, snap.index().unwrap(), Point::new(10 * MM, 7 * MM)), Outcome::Accepted { .. }));
    let out = change_layer(&mut r, &snap.board, snap.index().unwrap(), LayerId::inner(1));
    assert!(matches!(out, Outcome::Accepted { .. }), "expected accepted layer change, got {out:?}");
    assert_eq!(r.layer, LayerId::inner(1));
    assert_eq!(r.vias.len(), 1);
    assert_eq!(r.vias[0].layers, (LayerId::F_CU, LayerId::inner(1)));

    // Route continues on the target layer In1.Cu.
    assert!(matches!(r.to(&snap.board, snap.index().unwrap(), Point::new(14 * MM, 7 * MM)), Outcome::Accepted { .. }));
    assert_eq!(r.tracks.last().unwrap().layer, LayerId::inner(1));

    // Move to a spot too close to OTHER's track at y=5mm and verify clearance rejection
    // reports a nearest legal point that differs from the colliding head.
    let mut r2 = Route::begin_on(
        snap.clone(),
        Start::Point { at: Point::new(10 * MM, 5 * MM + 350_000), layer: LayerId::F_CU, net: Some("SIG") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    let rej = change_layer(&mut r2, &snap.board, snap.index().unwrap(), LayerId::B_CU);
    let furthest = match rej {
        Outcome::Rejected { furthest, .. } => {
            assert_ne!(furthest, r2.head, "expected nearest legal point distinct from colliding head");
            furthest
        }
        Outcome::Accepted { .. } => panic!("expected clearance rejection for via too close to OTHER track"),
    };
    let mut r3 = Route::begin_on(
        snap.clone(),
        Start::Point { at: furthest, layer: LayerId::F_CU, net: Some("SIG") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();
    assert!(
        matches!(change_layer(&mut r3, &snap.board, snap.index().unwrap(), LayerId::B_CU), Outcome::Accepted { .. }),
        "expected layer change at reported nearest legal point {furthest:?} to be accepted"
    );
    assert_eq!(r3.layer, LayerId::B_CU);
}

// req: REQ_RTE_019
#[test]
fn req_rte_019_via_type_chosen_from_permitted_types_only() {
    let b_two = two_layer_through_only_board();
    assert_eq!(permitted_via_types(&b_two), vec![ViaKind::Through]);
    assert_eq!(select_via_type(&b_two, None, "through"), Ok(Some(ViaKind::Through)));
    assert_eq!(select_via_type(&b_two, None, "next"), Ok(Some(ViaKind::Through)));
    assert!(select_via_type(&b_two, None, "micro").is_err(), "micro must be refused when not permitted");
    assert!(select_via_type(&b_two, None, "blind").is_err(), "blind must be refused when not permitted");
    assert!(select_via_type(&b_two, None, "buried").is_err(), "buried must be refused when not permitted");

    let b_four = four_layer_board_with_spans();
    let permitted = permitted_via_types(&b_four);
    assert_eq!(permitted, vec![ViaKind::Through, ViaKind::Blind, ViaKind::Buried, ViaKind::Micro]);

    let k1 = select_via_type(&b_four, None, "next").unwrap();
    assert_eq!(k1, Some(ViaKind::Through));
    let k2 = select_via_type(&b_four, k1, "next").unwrap();
    assert_eq!(k2, Some(ViaKind::Blind));
    let k3 = select_via_type(&b_four, k2, "next").unwrap();
    assert_eq!(k3, Some(ViaKind::Buried));
    let k4 = select_via_type(&b_four, k3, "next").unwrap();
    assert_eq!(k4, Some(ViaKind::Micro));
    let k5 = select_via_type(&b_four, k4, "next").unwrap();
    assert_eq!(k5, Some(ViaKind::Through));

    // Selecting Through forces a through via even when going F.Cu -> In1.Cu.
    let idx = Arc::new(CopperIndex::build(&b_four));
    let snap = Arc::new(Snapshot::new(1, Arc::new(b_four)).with_part(1, Part::Index(idx)));
    let settings = RouteSettings { via_kind: Some(ViaKind::Through), ..Default::default() };
    let mut r = Route::begin_on(
        snap.clone(),
        Start::Point { at: Point::new(5 * MM, 5 * MM), layer: LayerId::F_CU, net: Some("SIG") },
        None,
        None,
        settings,
    )
    .unwrap();
    assert!(matches!(change_layer(&mut r, &snap.board, snap.index().unwrap(), LayerId::inner(1)), Outcome::Accepted { .. }));
    assert_eq!(r.vias[0].layers, (LayerId::F_CU, LayerId::B_CU));
}

// req: REQ_RTE_021
#[test]
fn req_rte_021_via_command_toggles_between_layers_of_active_pair() {
    let mut b = four_layer_board_with_spans();
    b.route_layer_pairs.define("top_mid", LayerId::F_CU, LayerId::inner(2)).unwrap();
    b.route_layer_pairs.use_pair("top_mid").unwrap();
    let pair = b.route_layer_pairs.active_pair().unwrap();
    let pair_layers = (pair.a, pair.b);

    let idx = Arc::new(CopperIndex::build(&b));
    let snap = Arc::new(Snapshot::new(1, Arc::new(b)).with_part(1, Part::Index(idx)));

    let mut r = Route::begin_on(
        snap.clone(),
        Start::Point { at: Point::new(5 * MM, 5 * MM), layer: LayerId::F_CU, net: Some("SIG") },
        None,
        None,
        RouteSettings::default(),
    )
    .unwrap();

    // First toggle: F.Cu -> In2.Cu
    assert!(matches!(toggle_layer_pair(&mut r, &snap.board, snap.index().unwrap(), pair_layers), Outcome::Accepted { .. }));
    assert_eq!(r.layer, LayerId::inner(2));
    assert_eq!(r.vias.len(), 1);
    assert_eq!(r.vias[0].layers, (LayerId::F_CU, LayerId::inner(2)));

    // Move a bit on In2.Cu then toggle back: In2.Cu -> F.Cu
    assert!(matches!(r.to(&snap.board, snap.index().unwrap(), Point::new(10 * MM, 5 * MM)), Outcome::Accepted { .. }));
    assert!(matches!(toggle_layer_pair(&mut r, &snap.board, snap.index().unwrap(), pair_layers), Outcome::Accepted { .. }));
    assert_eq!(r.layer, LayerId::F_CU);
    assert_eq!(r.vias.len(), 2);
}
