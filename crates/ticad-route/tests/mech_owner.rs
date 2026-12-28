//! Routing edits leave mechanically owned copper where it is (T4.026, REQ_LIB_152), as they do
//! locked copper.

use std::collections::HashSet;
use std::sync::Arc;

use ticad_core::{Op, Snapshot};
use ticad_geom::{CopperIndex, Prim};
use ticad_model::item::Item;
use ticad_model::{
    Board, Footprint, LayerDef, LayerId, LayerSet, Pad, PadKind, PadShape, Point, Track, TrackGeom, Via,
};
use ticad_route::drag::{drag, DragItem, DragMode};
use ticad_route::drag_component::{drag_component, TrackMoveMode};
use ticad_route::edit::fillet::{arcs_to_segments_with_report, fillet_with_report};
use ticad_route::line::Line;
use ticad_route::optimise::optimise;
use ticad_route::{ConflictMode, OptimiserEffort, Route, Start};

fn pt(x: f64, y: f64) -> Point {
    Point::mm(x, y)
}

fn board() -> Board {
    let mut b = Board::new();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    b.intern_net("A");
    b.intern_net("B");
    let r = Arc::make_mut(&mut b.rules);
    r.clearance = 200_000;
    r.track_width = 250_000;
    r.min_track_width = 100_000;
    b
}

fn track(b: &mut Board, uuid: &str, a: (f64, f64), end: (f64, f64), layer: LayerId) {
    let geom = TrackGeom::Segment { a: pt(a.0, a.1), b: pt(end.0, end.1) };
    let net = b.net("A").expect("net");
    b.tracks.push(Track { geom, width: 250_000, layer, net, locked: false, uuid: uuid.into() });
}

fn via(b: &mut Board, uuid: &str, at: (f64, f64)) {
    let net = b.net("A").expect("net");
    b.vias.push(Via {
        pos: pt(at.0, at.1),
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net,
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: uuid.into(),
        drill_info: Default::default(),
    });
}

/// Three segments: a 45 degree lead, a horizontal middle and a 45 degree tail.
fn hat() -> Board {
    let mut b = board();
    track(&mut b, "left", (0.0, 0.0), (5.0, 5.0), LayerId::F_CU);
    track(&mut b, "mid", (5.0, 5.0), (15.0, 5.0), LayerId::F_CU);
    track(&mut b, "right", (15.0, 5.0), (20.0, 0.0), LayerId::F_CU);
    b
}

fn owned(mut b: Board, uuid: &str) -> Board {
    b.mechanical_owner.insert(uuid.into());
    b
}

fn snap(b: Board) -> Snapshot {
    Snapshot::new(0, Arc::new(b))
}

fn removes(ops: &[Op], uuid: &str) -> bool {
    ops.iter().any(|op| match op {
        Op::RemoveTrack { uuid: u } | Op::RemoveVia { uuid: u } => u == uuid,
        Op::Replace(Item::Track(t)) => t.uuid == uuid,
        Op::Replace(Item::Via(v)) => v.uuid == uuid,
        _ => false,
    })
}

fn refused(b: Board, items: &[DragItem]) {
    let result = drag(&snap(b), items, pt(0.0, 1.0), DragMode::shove());
    let why = result.err().map(|e| format!("{e:?}")).unwrap_or_default();
    assert!(why.contains("mechanically owned"), "{items:?}: {why:?}");
}

// req: REQ_LIB_152
#[test]
fn req_lib_152_drag_leaves_owned_copper() {
    refused(owned(hat(), "mid"), &[DragItem::segment("mid")]);
    refused(owned(hat(), "left"), &[DragItem::corner(pt(5.0, 5.0))]);
    let ops = drag(&snap(owned(hat(), "left")), &[DragItem::segment("mid")], pt(0.0, 1.0), DragMode::shove())
        .expect("an owned neighbour stays put");
    assert!(!removes(&ops, "left"), "{ops:?}");

    let mut b = board();
    track(&mut b, "in", (0.0, 0.0), (10.0, 0.0), LayerId::F_CU);
    track(&mut b, "out", (10.0, 0.0), (20.0, 0.0), LayerId::B_CU);
    via(&mut b, "v", (10.0, 0.0));
    refused(owned(b.clone(), "v"), &[DragItem::via("v")]);
    refused(owned(b, "in"), &[DragItem::via("v")]);
}

// req: REQ_LIB_152
#[test]
fn req_lib_152_multi_drag_leaves_owned_copper() {
    let both = [DragItem::segment("mid"), DragItem::segment("other")];
    let two = || {
        let mut b = hat();
        track(&mut b, "other", (5.0, 15.0), (15.0, 15.0), LayerId::F_CU);
        b
    };
    refused(owned(two(), "mid"), &both);
    let ops = drag(&snap(owned(two(), "left")), &both, pt(0.0, 1.0), DragMode::shove())
        .expect("an owned neighbour stays put");
    assert!(!removes(&ops, "left"), "{ops:?}");

    let mut b = two();
    via(&mut b, "v", (5.0, 15.0));
    let with_via = [DragItem::segment("mid"), DragItem::via("v")];
    refused(owned(b.clone(), "v"), &with_via);
    refused(owned(b, "other"), &with_via);
}

// req: REQ_LIB_152
#[test]
fn req_lib_152_component_drag_leaves_owned_tracks() {
    let mut b = board();
    let net = b.net("A").expect("net");
    let pad = Pad {
        number: "1".into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos: pt(10.0, 10.0),
        angle: 0.0,
        size: (1_000_000, 1_000_000),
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
        uuid: "p".into(),
    };
    b.footprints.push(Footprint {
        lib_id: "Test:U".into(),
        reference: "U1".into(),
        value: "U".into(),
        pos: pt(10.0, 10.0),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![pad],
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
        uuid: "fp".into(),
    });
    track(&mut b, "t", (10.0, 10.0), (20.0, 10.0), LayerId::F_CU);
    let snap = snap(owned(b, "t"));
    for mode in [TrackMoveMode::Stretch, TrackMoveMode::Reroute] {
        let moves = [("fp".to_string(), pt(0.0, 5.0))];
        let res = drag_component(&snap, &moves, &HashSet::new(), mode, ConflictMode::Shove).expect("drag");
        assert!(!removes(&res.ops, "t"), "{mode:?}: {:?}", res.ops);
        assert!(res.warnings.iter().any(|w| w.contains("mechanically owned")), "{mode:?}: {:?}", res.warnings);
    }
}

// req: REQ_LIB_152
#[test]
fn req_lib_152_optimiser_leaves_owned_copper() {
    // A detour between two points, and a collinear joint with a needless via on it.
    let mut b = board();
    track(&mut b, "a", (0.0, 0.0), (3.0, 0.0), LayerId::F_CU);
    track(&mut b, "b", (3.0, 0.0), (6.0, 0.0), LayerId::F_CU);
    track(&mut b, "c", (6.0, 0.0), (6.0, 4.0), LayerId::F_CU);
    track(&mut b, "d", (6.0, 4.0), (12.0, 4.0), LayerId::F_CU);
    track(&mut b, "e", (12.0, 4.0), (12.0, 0.0), LayerId::F_CU);
    track(&mut b, "f", (12.0, 0.0), (16.0, 0.0), LayerId::F_CU);
    via(&mut b, "v", (3.0, 0.0));
    // A needless hop to the back and up again.
    track(&mut b, "g", (0.0, 10.0), (2.0, 10.0), LayerId::F_CU);
    track(&mut b, "hop", (2.0, 10.0), (4.0, 10.0), LayerId::B_CU);
    track(&mut b, "h", (4.0, 10.0), (8.0, 10.0), LayerId::F_CU);
    via(&mut b, "v1", (2.0, 10.0));
    via(&mut b, "v2", (4.0, 10.0));

    let run = |b: &Board| {
        let lines: Vec<Line> =
            (0..b.tracks.len()).map(|i| Line::assemble(b, i)).filter(|l| !l.tracks.is_empty()).collect();
        optimise(&snap(b.clone()), &lines, OptimiserEffort::High)
    };
    let free = run(&b);
    let uuids = ["a", "b", "c", "d", "e", "f", "g", "hop", "h", "v", "v1", "v2"];
    let changed: Vec<&str> = uuids.into_iter().filter(|u| removes(&free, u)).collect();
    assert!(changed.contains(&"v") && changed.contains(&"c"), "{changed:?}");
    for uuid in changed {
        let ops = run(&owned(b.clone(), uuid));
        assert!(!removes(&ops, uuid), "{uuid} is owned: {ops:?}");
    }
    assert!(Line::assemble(&owned(hat(), "mid"), 1).tracks.is_empty());
    assert_eq!(Line::assemble(&owned(hat(), "mid"), 0).tracks, [0]);
}

// req: REQ_LIB_152
#[test]
fn req_lib_152_fillet_leaves_owned_tracks() {
    let mut b = board();
    track(&mut b, "x", (0.0, 0.0), (10.0, 0.0), LayerId::F_CU);
    track(&mut b, "y", (10.0, 0.0), (10.0, 10.0), LayerId::F_CU);
    let sel = ["x".to_string(), "y".to_string()];
    let (ops, report) = fillet_with_report(&snap(owned(b, "x")), &sel, 2_000_000);
    assert!(ops.is_empty(), "{ops:?}");
    assert!(report.skipped.iter().any(|s| s.reason == "track is mechanically owned"), "{:?}", report.skipped);

    let mut b = board();
    let net = b.net("A").expect("net");
    let geom = TrackGeom::Arc { start: pt(0.0, 2.0), mid: pt(0.6, 1.4), end: pt(2.0, 0.0) };
    b.tracks.push(Track { geom, width: 250_000, layer: LayerId::F_CU, net, locked: false, uuid: "arc".into() });
    let (ops, report) = arcs_to_segments_with_report(&snap(owned(b, "arc")), &["arc".to_string()]);
    assert!(ops.is_empty(), "{ops:?}");
    assert!(report.skipped.iter().any(|s| s.reason == "track is mechanically owned"), "{:?}", report.skipped);
}

// req: REQ_LIB_152
#[test]
fn req_lib_152_route_does_not_split_an_owned_track() {
    let mut b = board();
    track(&mut b, "t", (0.0, 0.0), (6.0, 0.0), LayerId::F_CU);
    let b = owned(b, "t");
    let idx = CopperIndex::build(&b);
    let result = Route::begin(&b, &idx, Start::Track { index: 0, at: pt(3.0, 0.0) }, None, None);
    let why = result.err().map(|e| e.to_string()).unwrap_or_default();
    assert!(why.contains("mechanically owned"), "{why:?}");
}

// req: REQ_LIB_152
#[test]
fn req_lib_152_rip_up_does_not_take_owned_tracks() {
    let mut b = board();
    let other = b.net("B").expect("net");
    let geom = TrackGeom::Segment { a: pt(5.0, -5.0), b: pt(5.0, 5.0) };
    b.tracks.push(Track { geom, width: 250_000, layer: LayerId::F_CU, net: other, locked: false, uuid: "t".into() });
    let blockers = |b: &Board| {
        let idx = CopperIndex::build(b);
        let start = Start::Point { at: pt(0.0, 0.0), layer: LayerId::F_CU, net: Some("A") };
        let route = Route::begin(b, &idx, start, Some(LayerId::F_CU), None).expect("route");
        route.movable_blockers(b, &idx, &Prim::cap(pt(0.0, 0.0), pt(10.0, 0.0), 125_000))
    };
    assert_eq!(blockers(&b), Some(vec![0]));
    assert_eq!(blockers(&owned(b, "t")), None);
}
