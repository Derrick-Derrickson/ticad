//! Acceptance tests for T3.018: autorouting scopes and routing selected connections.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use ticad_drc::DrcOptions;
use ticad_geom::CopperIndex;
use ticad_model::*;
use ticad_route::finish::{finish, Cancel, FinishOptions, Finished};
use ticad_route::RouteScope;

const MM: Nm = 1_000_000;

fn base_board() -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    let r = Arc::make_mut(&mut b.rules);
    r.clearance = 200_000;
    r.track_width = 250_000;
    r.min_track_width = 100_000;
    r.min_via_diameter = 600_000;
    r.min_through_hole = 300_000;
    r.min_annular_ring = 150_000;
    r.via_size = 600_000;
    r.via_drill = 300_000;
    b
}

/// A footprint `reference` with one 1 mm SMD pad "1" at (x, y) mm on `net`.
fn part(b: &mut Board, reference: &str, x: Nm, y: Nm, net: &str) {
    let net = b.intern_net(net);
    let pos = Point { x: x * MM, y: y * MM };
    let pad = Pad {
        number: "1".into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        angle: 0.0,
        size: (MM, MM),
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
        pad_to_die_delay: None,
        fab_property: Default::default(),
        uuid: format!("{reference}-pad"),
    };
    b.footprints.push(Footprint {
        lib_id: "Test:R".into(),
        reference: reference.into(),
        value: "R".into(),
        pos,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![pad],
        graphics: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: Default::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: Vec::new(),
        component_class: Vec::new(),
        heights: Default::default(),
        embed_orientation: None,
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: format!("{reference}-fp"),
    });
}

/// Three two-pad nets on separate rows: A at y = 0, B at y = 5, C at y = 10.
fn rows() -> Board {
    let mut b = base_board();
    for (net, y, first) in [("A", 0, 1), ("B", 5, 3), ("C", 10, 5)] {
        part(&mut b, &format!("R{first}"), 0, y, net);
        part(&mut b, &format!("R{}", first + 1), 10, y, net);
    }
    b
}

fn run(b: &Board, scope: RouteScope) -> Finished {
    finish(b, &FinishOptions { scope, ..Default::default() })
}

fn routed_nets(b: &Board, f: &Finished) -> BTreeSet<String> {
    f.added_tracks.iter().map(|t| b.net_name(t.net).to_owned()).collect()
}

fn names(n: &[&str]) -> BTreeSet<String> {
    n.iter().map(|s| s.to_string()).collect()
}

fn applied(b: &Board, f: &Finished) -> Board {
    let mut a = b.clone();
    a.tracks.retain(|t| !f.removed_tracks.contains(&t.uuid));
    a.vias.retain(|v| !f.removed_vias.contains(&v.uuid));
    for t in &f.added_tracks {
        a.tracks.push(t.clone());
    }
    for v in &f.added_vias {
        a.vias.push(v.clone());
    }
    a
}

/// Violations other than missing connections.
fn violations(b: &Board) -> Vec<String> {
    ticad_drc::run(b, &CopperIndex::build(b), &DrcOptions::default())
        .into_iter()
        .map(|v| format!("{v:?}"))
        .filter(|v| !v.to_lowercase().contains("unconnected"))
        .collect()
}

// req: REQ_RTE_153
#[test]
fn req_rte_153_scope_net_class_routes_only_that_class() {
    let mut b = rows();
    Arc::make_mut(&mut b.rules).netclasses_mut().push(NetClass {
        name: "fast".into(),
        clearance: None,
        track_width: None,
        via_diameter: None,
        via_drill: None,
        diff_pair_gap: None,
        microvia_diameter: None,
        microvia_drill: None,
        diff_pair_width: None,
        diff_pair_via_gap: None,
        priority: Some(1),
        patterns: vec!["B".into()],
    });
    let f = run(&b, RouteScope::NetClass("fast".into()));
    assert_eq!(routed_nets(&b, &f), names(&["B"]));
    assert_eq!((f.routed, f.failed, f.before, f.after), (1, 0, 3, 2));
    assert_eq!(violations(&applied(&b, &f)), violations(&b));
    let rest = run(&b, RouteScope::NetClass("Default".into()));
    assert_eq!(routed_nets(&b, &rest), names(&["A", "C"]));
    let one = run(&b, RouteScope::Net("C".into()));
    assert_eq!(routed_nets(&b, &one), names(&["C"]));
}

// req: REQ_RTE_153
#[test]
fn req_rte_153_scope_area_component_and_connection() {
    let b = rows();
    let area = run(&b, RouteScope::Area(Rect::from_points(Point { x: -MM, y: 3 * MM }, Point { x: 11 * MM, y: 7 * MM })));
    assert_eq!(routed_nets(&b, &area), names(&["B"]));
    // A line with only one end inside is left alone.
    let half = run(&b, RouteScope::Area(Rect::from_points(Point { x: -MM, y: -MM }, Point { x: 5 * MM, y: 11 * MM })));
    assert!(half.added_tracks.is_empty());
    let component = run(&b, RouteScope::Component("R6".into()));
    assert_eq!(routed_nets(&b, &component), names(&["C"]));
    let connection = run(&b, RouteScope::Connection("R1.1-R2.1".into()));
    assert_eq!(routed_nets(&b, &connection), names(&["A"]));
    for f in [&area, &component, &connection] {
        assert_eq!((f.routed, f.failed), (1, 0));
        assert_eq!(violations(&applied(&b, f)), violations(&b));
    }
    for (bad, why) in [
        (RouteScope::Net("Z".into()), "no net 'Z'"),
        (RouteScope::NetClass("Z".into()), "no net class 'Z'"),
        (RouteScope::Component("Z1".into()), "no component 'Z1'"),
        (RouteScope::Connection("R1.1-R3.1".into()), "not on one net"),
        (RouteScope::Selection(vec!["Z1.1".into()]), "no pad or ratsnest line 'Z1.1'"),
        (RouteScope::Selection(Vec::new()), "nothing is selected"),
    ] {
        let err = bad.check(&b).unwrap_err();
        assert!(err.contains(why), "{err}");
        assert!(run(&b, bad).added_tracks.is_empty());
    }
}

// req: REQ_RTE_027
#[test]
fn req_rte_027_selected_ratsnest_lines_routed_in_order() {
    let b = rows();
    // A ratsnest line, then a pad by name, then a pad by UUID: not the order of the nets.
    let items = vec!["R5.1-R6.1".to_string(), "R1.1".into(), "R3-pad".into()];
    let o = FinishOptions { scope: RouteScope::Selection(items), rip: false, ..Default::default() };
    let f = finish(&b, &o);
    let order: Vec<&str> = f.added_tracks.iter().map(|t| b.net_name(t.net)).collect();
    let mut runs = order.clone();
    runs.dedup();
    assert_eq!(runs, ["C", "A", "B"], "{order:?}");
    assert_eq!((f.routed, f.failed, f.after), (3, 0, 0), "{:?}", f.log);
    assert!(f.log[0].starts_with("[C]") && f.log[1].starts_with("[A]") && f.log[2].starts_with("[B]"), "{:?}", f.log);
    assert_eq!(violations(&applied(&b, &f)), violations(&b));
    // The same run gives the same geometry.
    let again = finish(&b, &o);
    let geom = |f: &Finished| f.added_tracks.iter().map(|t| format!("{:?}", t.geom)).collect::<Vec<_>>();
    assert_eq!(geom(&f), geom(&again));
}

/// Net A from (0,0) to (10,0); net B joins two pads above it by a track that dips far below, so
/// that on F.Cu net A has a path only through net B's track.
fn walled() -> Board {
    let mut b = base_board();
    part(&mut b, "R1", 0, 0, "A");
    part(&mut b, "R2", 10, 0, "A");
    part(&mut b, "R3", 4, 60, "B");
    part(&mut b, "R4", 6, 60, "B");
    let net = b.intern_net("B");
    let at = |x: Nm, y: Nm| Point { x: x * MM, y: y * MM };
    for (i, (a, z)) in [(at(4, 60), at(4, -60)), (at(4, -60), at(6, -60)), (at(6, -60), at(6, 60))].into_iter().enumerate() {
        b.tracks.push(Track { geom: TrackGeom::Segment { a, b: z }, width: 250_000, layer: LayerId::F_CU, net, locked: false, uuid: format!("wall-{i}") });
    }
    b
}

// req: REQ_RTE_153
#[test]
fn req_rte_153_rip_up_stays_inside_the_scope() {
    let b = walled();
    let mut o = FinishOptions { scope: RouteScope::Net("A".into()), layers: Some(vec![LayerId::F_CU]), ..Default::default() };
    let kept = finish(&b, &o);
    assert!(kept.removed_tracks.is_empty() && kept.added_tracks.is_empty(), "{:?}", kept.log);
    assert_eq!(kept.failed, 1);
    o.rip_outside = true;
    let ripped = finish(&b, &o);
    assert!(!ripped.removed_tracks.is_empty(), "{:?}", ripped.log);
    assert_eq!((ripped.routed_by_rip, ripped.failed, ripped.after), (1, 0, 0), "{:?}", ripped.log);
    assert_eq!(violations(&applied(&b, &ripped)), violations(&b));
}

// req: REQ_RTE_153
#[test]
fn req_rte_153_stray_copper_does_not_hide_a_scoped_connection() {
    // An unconnected via of net A between its pads: both ratsnest lines of the net end on it.
    let mut b = rows();
    let net = b.intern_net("A");
    b.vias.push(Via { pos: Point { x: 5 * MM, y: 0 }, size: 600_000, drill: 300_000, layers: (LayerId::F_CU, LayerId::B_CU), net, locked: false, unused: Default::default(), padstack: Default::default(), uuid: "stray".into(), drill_info: Default::default() });
    let scopes = [
        RouteScope::Component("R1".into()),
        RouteScope::Area(Rect::from_points(Point { x: -MM, y: -MM }, Point { x: 11 * MM, y: MM })),
        RouteScope::Selection(vec!["R1.1".into()]),
    ];
    for scope in scopes {
        let f = run(&b, scope.clone());
        let c = applied(&b, &f);
        assert_eq!(routed_nets(&b, &f), names(&["A"]), "{scope:?}: {:?}", f.log);
        assert_eq!((f.routed, f.failed), (1, 0), "{scope:?}: {:?}", f.log);
        assert!(ticad_conn::ratsnest(&c).iter().all(|e| e.net != net || [e.a, e.b].contains(&Point { x: 5 * MM, y: 0 })), "{scope:?}");
    }
}

/// A stop at any poll of a run that has to rip up: the attempt lands whole (the ripped net routed
/// again) or not at all.
// req: REQ_RTE_157
#[test]
fn req_rte_157_a_stop_during_rip_up_gives_the_whole_attempt_up() {
    let b = walled();
    let missing = ticad_conn::ratsnest(&b).len();
    let mut outcomes = BTreeSet::new();
    for polls in 0.. {
        let asked = AtomicUsize::new(0);
        let cancel = Cancel::new(move || asked.fetch_add(1, Ordering::SeqCst) >= polls);
        let f = finish(&b, &FinishOptions { scope: RouteScope::Net("A".into()), layers: Some(vec![LayerId::F_CU]), rip_outside: true, cancel, ..Default::default() });
        let after = ticad_conn::ratsnest(&applied(&b, &f)).len();
        if f.routed_by_rip == 0 {
            assert!(f.added_tracks.is_empty() && f.removed_tracks.is_empty(), "after {polls} polls: {:?}", f.log);
            assert_eq!(after, missing);
        } else {
            assert_eq!(after, 0, "after {polls} polls: {:?}", f.log);
        }
        outcomes.insert((f.cancelled, f.routed_by_rip));
        if !f.cancelled {
            break;
        }
    }
    assert!(outcomes.contains(&(true, 0)) && outcomes.contains(&(false, 1)), "{outcomes:?}");
}
