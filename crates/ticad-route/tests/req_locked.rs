//! Acceptance tests for T3.070: locked track and via protection (REQ_RTE_041). Every lock is set
//! with the `edit.lock` command, as the user sets it.

use std::sync::Arc;
use ticad_core::{Session, Snapshot};
use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::*;
use ticad_route::shove;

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

/// A point given in tenths of a millimetre.
fn at(x: Nm, y: Nm) -> Point {
    Point { x: x * MM / 10, y: y * MM / 10 }
}

fn seg(b: &mut Board, uuid: &str, net: &str, a: Point, e: Point) {
    let net = b.intern_net(net);
    b.tracks.push(Track { geom: TrackGeom::Segment { a, b: e }, width: 250_000, layer: LayerId::F_CU, net, locked: false, uuid: uuid.into() });
}

fn via(b: &mut Board, uuid: &str, net: &str, pos: Point) {
    let net = b.intern_net(net);
    b.vias.push(Via {
        pos,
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

/// A footprint `reference` with one 1 mm SMD pad "1" at `pos` on `net`.
fn part(b: &mut Board, reference: &str, pos: Point, net: &str) {
    let net = b.intern_net(net);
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
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        embed_orientation: None,
        uuid: format!("fp-{reference}"),
    });
}

fn engine_with(b: Board) -> Engine {
    let mut e = Engine::new();
    e.session = Some(Session::from_snapshot(&Arc::new(Snapshot::new(0, Arc::new(b))), None));
    e
}

fn run(e: &mut Engine, command: &str, params: Params) -> Reply {
    let r = registry().invoke(e, command, params);
    assert!(!r.is_error, "{command}: {}", r.text);
    r
}

fn lock(e: &mut Engine, items: &str) {
    run(e, "edit.lock", Params::new().text("items", items));
}

fn track<'a>(b: &'a Board, uuid: &str) -> Option<&'a Track> {
    b.tracks.iter().find(|t| t.uuid == uuid)
}

fn has_via(b: &Board, uuid: &str) -> bool {
    b.vias.iter().any(|v| v.uuid == uuid)
}

// req: REQ_RTE_041
#[test]
fn req_rte_041_shove_does_not_move_locked_track_or_via() {
    // A track and a via of net V, each under where a track of net N is to run.
    let mut b = base_board();
    seg(&mut b, "t-v", "V", at(0, 0), at(100, 0));
    via(&mut b, "v-v", "V", at(300, 0));
    let n = b.intern_net("N");
    let pushing = |x0: Nm, x1: Nm| Track { geom: TrackGeom::Segment { a: at(x0, 3), b: at(x1, 3) }, width: 250_000, layer: LayerId::F_CU, net: n, locked: false, uuid: "new".into() };
    let at_track = pushing(20, 80);
    let at_via = pushing(280, 320);
    let mut e = engine_with(b);

    // Unlocked, both give way.
    let free = e.board().unwrap().clone();
    let moved = shove::push(&free, &[], &[], &at_track, 12).expect("an unlocked track is pushed");
    assert!(moved.removed.iter().any(|u| u == "t-v"));
    let moved = shove::push(&free, &[], &[], &at_via, 12).expect("an unlocked via is pushed");
    assert!(moved.removed_vias.iter().any(|u| u == "v-v"));

    lock(&mut e, "t-v v-v");
    let held = e.board().unwrap().clone();
    for pusher in [&at_track, &at_via] {
        let Err(why) = shove::push(&held, &[], &[], pusher, 12) else { panic!("locked copper was pushed") };
        assert!(why.contains("blocked by locked"), "{why}");
    }
}

/// Net A joins two pads 10 mm apart; net B's track runs between them from far above to far below.
/// On one layer, A only routes if B's track moves.
fn wall_board() -> Board {
    let mut b = base_board();
    part(&mut b, "R1", at(0, 0), "A");
    part(&mut b, "R2", at(100, 0), "A");
    part(&mut b, "R3", at(50, -300), "B");
    part(&mut b, "R4", at(50, 300), "B");
    seg(&mut b, "wall", "B", at(50, -300), at(50, 300));
    b
}

fn autoroute(e: &mut Engine) -> Reply {
    run(e, "route.auto", Params::new().text("scope", "all").text("on", "F.Cu"))
}

// req: REQ_RTE_041
#[test]
fn req_rte_041_autorouter_rip_up_skips_locked() {
    // Unlocked, the wall is ripped up and routed again.
    let mut e = engine_with(wall_board());
    let r = autoroute(&mut e);
    assert!(track(e.board().unwrap(), "wall").is_none(), "the rip-up never reached the wall: {}", r.text);

    let mut e = engine_with(wall_board());
    lock(&mut e, "wall");
    let before = track(e.board().unwrap(), "wall").cloned().unwrap();
    autoroute(&mut e);
    assert_eq!(track(e.board().unwrap(), "wall"), Some(&before));

    // A locked via that the finished route leaves joined on one layer is not tidied away.
    let mut b = base_board();
    part(&mut b, "R1", at(0, 0), "A");
    part(&mut b, "R2", at(100, 0), "A");
    via(&mut b, "keep", "A", at(50, 0));
    let mut e = engine_with(b);
    lock(&mut e, "keep");
    let r = autoroute(&mut e);
    assert!(!e.board().unwrap().tracks.is_empty(), "nothing was routed: {}", r.text);
    assert!(has_via(e.board().unwrap(), "keep"), "{}", r.text);
}

// req: REQ_RTE_041
#[test]
fn req_rte_041_cleanup_keeps_locked_dangling_track() {
    let mut b = base_board();
    part(&mut b, "R1", at(0, 0), "A");
    part(&mut b, "R2", at(100, 0), "A");
    seg(&mut b, "main", "A", at(0, 0), at(100, 0));
    seg(&mut b, "kept", "A", at(30, 0), at(30, 50));
    seg(&mut b, "loose", "A", at(70, 0), at(70, 50));
    let mut e = engine_with(b);
    lock(&mut e, "kept");
    let before = track(e.board().unwrap(), "kept").cloned().unwrap();

    let preview = run(&mut e, "route.cleanup", Params::new().with("preview", ticad_engine::command::Value::Bool(true)));
    assert!(preview.text.lines().next().unwrap().contains("skipped 1 locked item(s): kept"), "{}", preview.text);

    let r = run(&mut e, "route.cleanup", Params::new());
    assert!(r.text.contains("skipped 1 locked item(s): kept"), "{}", r.text);
    assert_eq!(track(e.board().unwrap(), "kept"), Some(&before));
    assert!(track(e.board().unwrap(), "loose").is_none(), "the unlocked stub goes: {}", r.text);
}

// req: REQ_RTE_041
#[test]
fn req_rte_041_unroute_net_keeps_locked_and_counts_them() {
    let mut b = base_board();
    seg(&mut b, "t1", "A", at(0, 0), at(50, 0));
    seg(&mut b, "t2", "A", at(50, 0), at(100, 0));
    seg(&mut b, "t3", "A", at(100, 0), at(150, 0));
    via(&mut b, "v1", "A", at(50, 0));
    via(&mut b, "v2", "A", at(100, 0));
    let mut e = engine_with(b);
    lock(&mut e, "t2 v1");

    let params = || Params::new().text("scope", "net").text("target", "A");
    let r = run(&mut e, "route.unroute", params());
    assert!(r.text.starts_with("unrouted 2 track(s) and 1 via(s)"), "{}", r.text);
    assert!(r.text.contains("skipped 2 locked item(s)"), "{}", r.text);
    let after = e.board().unwrap();
    assert_eq!(after.tracks.iter().map(|t| t.uuid.as_str()).collect::<Vec<_>>(), ["t2"]);
    assert_eq!(after.vias.iter().map(|v| v.uuid.as_str()).collect::<Vec<_>>(), ["v1"]);

    // Unlocked again, they go.
    run(&mut e, "edit.unlock", Params::new().text("items", "t2 v1"));
    run(&mut e, "route.unroute", params());
    assert!(e.board().unwrap().tracks.is_empty() && e.board().unwrap().vias.is_empty());
}
