//! Acceptance tests for T3.130: coupled drag of differential pairs (REQ_RTE_051). Two 2-pin
//! headers joined by the pair D_P / D_N, routed as a pair with the router, then edited with
//! `route.drag` and the drag tool.

use std::path::PathBuf;

use ticad_edit::commands::registry;
use ticad_edit::tool::{Input, Modifiers, MouseButton, Tool, ToolCommand};
use ticad_edit::tools::DragTool;
use ticad_edit::Registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::diffpair::pair_of;
use ticad_model::units::{Nm, Point};
use ticad_model::{Board, LayerId, Track, Via};
use ticad_signal::{pair_profile, PairProfile};
use ticad_testkit::boards::{assert_drc_clean, BoardBuilder};
use ticad_testkit::{parity_run, standard_registry};

const MM: Nm = 1_000_000;
/// Pair gap of the net class.
const G: Nm = 250_000;

fn ok(reg: &Registry, e: &mut Engine, id: &str, params: Params) -> Reply {
    let r = reg.invoke(e, id, params);
    assert!(!r.is_error, "{id}: {}", r.text);
    r
}

struct Scratch(PathBuf);
impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad_req_pair_drag_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&d).expect("temp dir");
        Scratch(d)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// J1 at (20, 40) and J2 at (55, `y2`), with D_P on the pins 1 and D_N on the pins 2.
fn engine(y2: f64) -> (Registry, Engine) {
    engine_on(builder(y2))
}

fn builder(y2: f64) -> BoardBuilder {
    BoardBuilder::new()
        .header("J1", 2, 20.0, 40.0)
        .header("J2", 2, 55.0, y2)
        .net("D_P", &[("J1", "1"), ("J2", "1")])
        .net("D_N", &[("J1", "2"), ("J2", "2")])
}

fn engine_on(builder: BoardBuilder) -> (Registry, Engine) {
    let mut e = builder.build();
    let reg = registry();
    let settings = "clearance=0.15 width=0.3 via=0.6/0.3 diffwidth=0.2 diffgap=0.25 viagap=0.3 nets=D_P,D_N";
    ok(&reg, &mut e, "netclass.set", Params::new().text("name", "DP").text("settings", settings));
    e.route_image.enabled = false;
    (reg, e)
}

fn xy(x: f64, y: f64) -> Params {
    Params::new().text("x", &x.to_string()).text("y", &y.to_string())
}

fn finish(reg: &Registry, e: &mut Engine) {
    ok(reg, e, "route.to", Params::new().text("pad", "J2.1"));
    ok(reg, e, "route.commit", Params::new());
}

/// The pair routed straight from J1 to J2 in three steps, so each leg's level run is in pieces.
fn straight() -> (Registry, Engine) {
    straight_on(builder(40.0))
}

/// [`straight`] with the pads of another part just above the pair's level runs.
fn straight_with_obstacle() -> (Registry, Engine) {
    straight_on(builder(40.0).header("J3", 2, 32.0, 37.2))
}

fn straight_on(builder: BoardBuilder) -> (Registry, Engine) {
    let (reg, mut e) = engine_on(builder);
    ok(&reg, &mut e, "route.pair", Params::new().text("from", "J1.1"));
    ok(&reg, &mut e, "route.to", xy(35.0, 40.0));
    ok(&reg, &mut e, "route.to", xy(45.0, 40.0));
    finish(&reg, &mut e);
    (reg, e)
}

/// The pair routed level, up at 45 degrees and level again, with mitred corners.
fn turned() -> (Registry, Engine) {
    let (reg, mut e) = engine(32.0);
    ok(&reg, &mut e, "route.pair", Params::new().text("from", "J1.1"));
    ok(&reg, &mut e, "route.to", xy(30.0, 40.0));
    ok(&reg, &mut e, "route.to", xy(38.0, 32.0));
    finish(&reg, &mut e);
    (reg, e)
}

/// The pair with a via pair down at x = 32 and level runs on both layers.
fn with_vias() -> (Registry, Engine) {
    let (reg, mut e) = engine(40.0);
    ok(&reg, &mut e, "route.pair", Params::new().text("from", "J1.1"));
    ok(&reg, &mut e, "route.to", xy(32.0, 40.0));
    ok(&reg, &mut e, "route.via", Params::new().text("layer", "B.Cu"));
    ok(&reg, &mut e, "route.to", xy(44.0, 40.0));
    finish(&reg, &mut e);
    (reg, e)
}

fn tracks(e: &Engine, net: &str) -> Vec<Track> {
    let b = e.board().expect("board");
    let id = b.net(net).expect("net");
    let mut out: Vec<Track> = b.tracks.iter().filter(|t| t.net == id).cloned().collect();
    out.sort_by_key(|t| (t.endpoints(), t.layer));
    out
}

fn vias(e: &Engine, net: &str) -> Vec<Via> {
    let b = e.board().expect("board");
    let id = b.net(net).expect("net");
    b.vias.iter().filter(|v| v.net == id).cloned().collect()
}

fn delta_of(t: &Track) -> (Nm, Nm) {
    let (a, b) = t.endpoints();
    (b.x - a.x, b.y - a.y)
}

fn length(t: &Track) -> Nm {
    let (a, b) = t.endpoints();
    a.dist(b) as Nm
}

/// The longest track of `net` on `layer` that `keep` accepts.
fn longest(e: &Engine, net: &str, layer: LayerId, keep: impl Fn(Nm, Nm) -> bool) -> Track {
    tracks(e, net)
        .into_iter()
        .filter(|t| t.layer == layer && keep(delta_of(t).0, delta_of(t).1))
        .max_by_key(length)
        .unwrap_or_else(|| panic!("no such track of {net}"))
}

fn level(e: &Engine, net: &str) -> Track {
    longest(e, net, LayerId::F_CU, |_, dy| dy == 0)
}

fn diagonal(e: &Engine, net: &str) -> Track {
    longest(e, net, LayerId::F_CU, |dx, dy| dx != 0 && dx.abs() == dy.abs())
}

/// Every segment runs at a multiple of 45 degrees.
fn octilinear(e: &Engine) -> bool {
    e.board().unwrap().tracks.iter().all(|t| {
        let (dx, dy) = delta_of(t);
        dx.abs() <= 2 || dy.abs() <= 2 || (dx.abs() - dy.abs()).abs() <= 2
    })
}

fn profile_of(e: &Engine) -> PairProfile {
    let b: &Board = e.board().expect("board");
    let pair = pair_of(b, "D_P").expect("pair");
    pair_profile(&e.snapshot().expect("snapshot"), &pair)
}

/// The pair gap check of the pair profile: no parallel run outside the range, and every coupled
/// run at `gap`. Returns the coupled length of the two legs together.
fn assert_gap(e: &Engine, gap: Nm, what: &str) -> Nm {
    let p = profile_of(e);
    for r in &p.runs {
        if let Some(g) = r.gap {
            assert!(r.coupled, "{what}: a parallel run out of range: {r:?}");
            assert!((g - gap).abs() <= 10, "{what}: gap {g}, not {gap}: {r:?}");
        }
    }
    p.coupled[0] + p.coupled[1]
}

fn assert_legal(e: &mut Engine, what: &str) {
    assert_eq!(ticad_engine::unrouted_count(e.board().unwrap()), 0, "{what}: a leg was broken");
    assert_drc_clean(e);
}

fn drag_params(item: &str, dx: f64, dy: f64) -> Params {
    Params::new().text("item", item).text("delta", &format!("{dx},{dy}"))
}

fn drag(reg: &Registry, e: &mut Engine, item: &str, dx: f64, dy: f64) -> Reply {
    ok(reg, e, "route.drag", drag_params(item, dx, dy))
}

fn partner(net: &str) -> &'static str {
    if net == "D_P" {
        "D_N"
    } else {
        "D_P"
    }
}

/// Press at `from`, move to `to` and release, all with `modifiers`; the command the tool emits.
fn tool_drag(tool: &mut DragTool, e: &Engine, from: Point, to: Point, modifiers: Modifiers) -> ToolCommand {
    let snapshot = e.snapshot().expect("snapshot");
    tool.on_input(&Input::PointerDown { point: from, button: MouseButton::Left, modifiers }, &snapshot);
    tool.on_input(&Input::PointerMove { point: to, modifiers }, &snapshot);
    while tool.has_pending_work() {
        tool.poll();
        std::thread::yield_now();
    }
    let step = tool.on_input(&Input::PointerUp { point: to, button: MouseButton::Left, modifiers }, &snapshot);
    step.commands.into_iter().next().expect("route.drag command")
}

fn middle(t: &Track) -> Point {
    let (a, b) = t.endpoints();
    Point::new((a.x + b.x) / 2, (a.y + b.y) / 2)
}

// req: REQ_RTE_051
#[test]
fn req_rte_051_dragging_one_leg_moves_both_at_rule_gap() {
    for leg in ["D_P", "D_N"] {
        for dy in [-1.0, 0.8] {
            let what = format!("{leg} by {dy}");
            let (reg, mut e) = straight();
            let before = [level(&e, leg).endpoints().0.y, level(&e, partner(leg)).endpoints().0.y];
            let coupled = assert_gap(&e, G, &what);
            let bytes = ticad_testkit::saved_bytes(&mut e);
            let item = level(&e, leg).uuid;
            drag(&reg, &mut e, &item, 0.0, dy);
            let after = [level(&e, leg).endpoints().0.y, level(&e, partner(leg)).endpoints().0.y];
            let moved = (dy * MM as f64) as Nm;
            assert_eq!(after, before.map(|y| y + moved), "{what}: both legs move by the drag");
            assert!(assert_gap(&e, G, &what) >= coupled - 4 * MM, "{what}: the run stayed coupled");
            assert!(octilinear(&e), "{what}");
            assert_legal(&mut e, &what);
            // One undo step brings both legs back.
            ticad_testkit::boards::assert_undo_restores(&mut e, &bytes);
        }
    }

    // Mitred corners: a level run and the diagonal between two corners.
    for (name, pick, dx, dy) in [("level", level as fn(&Engine, &str) -> Track, 0.0, 0.6), ("diagonal", diagonal, 0.5, 0.5)] {
        let (reg, mut e) = turned();
        assert_gap(&e, G, name);
        let other = tracks(&e, "D_N");
        let item = pick(&e, "D_P").uuid;
        drag(&reg, &mut e, &item, dx, dy);
        assert_ne!(tracks(&e, "D_N"), other, "{name}: the partner moved");
        assert_gap(&e, G, name);
        assert!(octilinear(&e), "{name}: {:?}", e.board().unwrap().tracks);
        assert_legal(&mut e, name);
    }

    // The gap of the pair rule, not only of the net class.
    let (reg, mut e) = engine(40.0);
    let dir = Scratch::new("rule");
    let file = dir.0.join("pair.kicad_dru");
    let rule = "(rule pairgap (condition \"A.DiffPair == 'D_P'\") (constraint diff_pair_gap (opt 0.4mm)))\n";
    std::fs::write(&file, format!("(version 1)\n{rule}")).expect("write rules");
    ok(&reg, &mut e, "rules.import", Params::new().text("file", file.to_str().unwrap()));
    ok(&reg, &mut e, "route.pair", Params::new().text("from", "J1.1"));
    ok(&reg, &mut e, "route.to", xy(35.0, 40.0));
    finish(&reg, &mut e);
    let item = level(&e, "D_P").uuid;
    drag(&reg, &mut e, &item, 0.0, -0.5);
    assert_gap(&e, 400_000, "rule gap");
    assert_legal(&mut e, "rule gap");

    // The drag tool does the same, and its release is the command.
    let (reg, mut e) = straight();
    let run = level(&e, "D_N");
    let y = level(&e, "D_P").endpoints().0.y;
    let on = middle(&run);
    let cmd = tool_drag(&mut DragTool::default(), &e, on, Point::new(on.x, on.y + MM), Modifiers::default());
    ok(&reg, &mut e, "route.drag", cmd.params);
    assert_eq!(level(&e, "D_P").endpoints().0.y, y + MM);
    assert_gap(&e, G, "tool");

    // Registry, tl and MCP give the same board and one undo entry.
    let dir = Scratch::new("parity");
    let path = dir.0.join("pair.kicad_pcb");
    let (_, mut e) = straight();
    e.save(Some(&path)).expect("save board");
    let item = level(&e, "D_P").uuid;
    let out = parity_run(&standard_registry, &path, &[], "route.drag", drag_params(&item, 0.0, -1.0), |_, _| format!("route.drag {item} 0,-1"));
    assert_eq!(out.steps, 1);
}

// req: REQ_RTE_051
#[test]
fn req_rte_051_via_pair_dragged_together() {
    for leg in ["D_P", "D_N"] {
        let (reg, mut e) = with_vias();
        let before = [vias(&e, leg)[0].pos, vias(&e, partner(leg))[0].pos];
        let item = vias(&e, leg)[0].uuid.clone();
        drag(&reg, &mut e, &item, 0.5, -0.4);
        let (near, far) = (vias(&e, leg), vias(&e, partner(leg)));
        assert_eq!((near.len(), far.len()), (1, 1));
        assert_eq!([near[0].pos, far[0].pos], before.map(|p| Point::new(p.x + MM / 2, p.y - 2 * MM / 5)), "{leg}: both vias move by the drag");
        assert_gap(&e, G, leg);
        assert!(octilinear(&e), "{leg}");
        assert_legal(&mut e, leg);
    }

    // With coupled=false only the dragged via moves.
    let (reg, mut e) = with_vias();
    let upper = if vias(&e, "D_P")[0].pos.y < vias(&e, "D_N")[0].pos.y { "D_P" } else { "D_N" };
    let other = vias(&e, partner(upper))[0].pos;
    let start = vias(&e, upper)[0].pos;
    let item = vias(&e, upper)[0].uuid.clone();
    ok(&reg, &mut e, "route.drag", drag_params(&item, 0.0, -0.5).with("coupled", Value::Bool(false)));
    assert_eq!(vias(&e, upper)[0].pos, Point::new(start.x, start.y - MM / 2));
    assert_eq!(vias(&e, partner(upper))[0].pos, other);
}

// req: REQ_RTE_051
#[test]
fn req_rte_051_uncoupled_modifier_drags_single_leg() {
    // The command parameter. D_P is the upper leg, so it moves away from its partner.
    let (reg, mut e) = straight();
    assert!(level(&e, "D_P").endpoints().0.y < level(&e, "D_N").endpoints().0.y);
    let other = tracks(&e, "D_N");
    let y = level(&e, "D_P").endpoints().0.y;
    let item = level(&e, "D_P").uuid;
    ok(&reg, &mut e, "route.drag", drag_params(&item, 0.0, -1.0).with("coupled", Value::Bool(false)));
    assert_eq!(tracks(&e, "D_N"), other);
    assert_eq!(level(&e, "D_P").endpoints().0.y, y - MM);
    assert_eq!(ticad_engine::unrouted_count(e.board().unwrap()), 0);

    // The tool: Shift while dragging, or its option.
    let shift = Modifiers { shift: true, ..Default::default() };
    for (option, modifiers) in [(true, shift), (false, Modifiers::default())] {
        let (reg, mut e) = straight();
        let other = tracks(&e, "D_N");
        let on = middle(&level(&e, "D_P"));
        let mut tool = DragTool::default();
        assert!(tool.options().options.iter().any(|o| o.name == "coupled"));
        let snapshot = e.snapshot().unwrap();
        tool.on_input(&Input::Value { name: "coupled".into(), value: Value::Bool(option) }, &snapshot);
        let cmd = tool_drag(&mut tool, &e, on, Point::new(on.x, on.y - MM), modifiers);
        assert_eq!(cmd.params.bool("coupled"), Some(false), "option {option}");
        ok(&reg, &mut e, "route.drag", cmd.params);
        assert_eq!(tracks(&e, "D_N"), other, "option {option}");
    }

    // An uncoupled stretch, here a breakout from the pads, is dragged singly.
    let (reg, mut e) = straight();
    let run_y = level(&e, "D_P").endpoints().0.y;
    let breakout = tracks(&e, "D_P")
        .into_iter()
        .filter(|t| delta_of(t).1 != 0)
        .max_by_key(length)
        .expect("breakout");
    let (other, mine) = (tracks(&e, "D_N"), tracks(&e, "D_P"));
    drag(&reg, &mut e, &breakout.uuid, -0.2, -0.2);
    assert_ne!(tracks(&e, "D_P"), mine, "the dragged leg moved");
    assert_eq!(tracks(&e, "D_N"), other, "the partner did not");
    assert_eq!(level(&e, "D_P").endpoints().0.y, run_y);
}

// req: REQ_RTE_051
#[test]
fn req_rte_051_result_passes_pair_gap_check() {
    type Make = fn() -> (Registry, Engine);
    type Pick = fn(&Engine, &str) -> Track;
    let drags: [(Make, Pick, f64, f64); 6] = [
        // Along and across the run at once.
        (straight, level, 1.5, -1.2),
        (straight, level, -0.7, 1.0),
        (turned, level, 0.0, -0.5),
        (turned, level, 0.3, 0.4),
        (turned, diagonal, -0.4, -0.4),
        (turned, diagonal, 0.7, 0.7),
    ];
    for (i, (board, pick, dx, dy)) in drags.into_iter().enumerate() {
        for leg in ["D_P", "D_N"] {
            let what = format!("drag {i} of {leg}");
            let (reg, mut e) = board();
            let coupled = assert_gap(&e, G, &what);
            let other = tracks(&e, partner(leg));
            let item = pick(&e, leg).uuid;
            drag(&reg, &mut e, &item, dx, dy);
            assert_ne!(tracks(&e, partner(leg)), other, "{what}: the partner moved");
            let now = assert_gap(&e, G, &what);
            assert!(now >= coupled / 2, "{what}: coupled {now} of {coupled}");
            assert_legal(&mut e, &what);
        }
    }

    // Another net's track in the way: the pair stops short of it, still coupled, in every mode
    // that keeps clearance; walking round would have split the legs.
    for mode in ["walkaround", "shove", "stop"] {
        let (reg, mut e) = straight_with_obstacle();
        let y = level(&e, "D_P").endpoints().0.y;
        let item = level(&e, "D_P").uuid;
        let reply = drag_params(&item, 0.0, -1.0).text("mode", mode);
        ok(&reg, &mut e, "route.drag", reply);
        let moved = y - level(&e, "D_P").endpoints().0.y;
        assert!(moved > 0 && moved <= MM, "{mode}: moved {moved}");
        assert_gap(&e, G, mode);
        assert_legal(&mut e, mode);
    }
}
