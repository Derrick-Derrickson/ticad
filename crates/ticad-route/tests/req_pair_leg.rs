//! Acceptance tests for T3.129: routing and editing one leg of a differential pair
//! (REQ_RTE_049) and the uncoupled length readout (REQ_RTE_050). Two 2-pin headers joined by
//! the pair D_P / D_N, in a net class whose track width (0.3 mm) differs from its pair width
//! (0.2 mm).

use std::path::PathBuf;

use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::commands::registry;
use ticad_edit::tool::{Input, OverlayPrimitive, Tool};
use ticad_edit::tools::route::RouteTool;
use ticad_edit::tools::DragTool;
use ticad_edit::Registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::diffpair::pair_of;
use ticad_model::units::{fmt_mm, Nm, Point};
use ticad_model::{LayerId, Track};
use ticad_signal::{pair_profile, PairProfile};
use ticad_testkit::boards::BoardBuilder;
use ticad_testkit::{parity_run, standard_registry};

const MM: Nm = 1_000_000;
/// Pair width and class track width.
const W: Nm = 200_000;
const CLASS_W: Nm = 300_000;
/// The pins of J1 and J2: D_P on pin 1, D_N on pin 2.
const YP: f64 = 38.73;
/// Where D_N runs beside a D_P track laid straight from its pad: 0.25 mm gap.
const YN: f64 = 39.18;
const UNCOUPLED_RULE: &str = "(rule unc (condition \"A.DiffPair == 'D_P'\") (constraint diff_pair_uncoupled (max 2mm)))\n";

fn ok(reg: &Registry, e: &mut Engine, id: &str, params: Params) -> Reply {
    let r = reg.invoke(e, id, params);
    assert!(!r.is_error, "{id}: {}", r.text);
    r
}

fn engine_with(names: [&str; 2]) -> (Registry, Engine) {
    let mut e = BoardBuilder::new()
        .header("J1", 2, 20.0, 40.0)
        .header("J2", 2, 55.0, 40.0)
        .net(names[0], &[("J1", "1"), ("J2", "1")])
        .net(names[1], &[("J1", "2"), ("J2", "2")])
        .build();
    let reg = registry();
    let settings = format!("clearance=0.15 width=0.3 via=0.6/0.3 diffwidth=0.2 diffgap=0.25 viagap=0.3 nets={},{}", names[0], names[1]);
    ok(&reg, &mut e, "netclass.set", Params::new().text("name", "DP").text("settings", &settings));
    e.route_image.enabled = false;
    (reg, e)
}

fn engine() -> (Registry, Engine) {
    engine_with(["D_P", "D_N"])
}

struct Scratch(PathBuf);
impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad_req_pair_leg_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&d).expect("temp dir");
        Scratch(d)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ruled(tag: &str, rules: &str) -> (Registry, Engine) {
    let (reg, mut e) = engine();
    let dir = Scratch::new(tag);
    let file = dir.0.join("pair.kicad_dru");
    std::fs::write(&file, format!("(version 1)\n{rules}")).expect("write rules");
    ok(&reg, &mut e, "rules.import", Params::new().text("file", file.to_str().unwrap()));
    (reg, e)
}

fn xy(x: f64, y: f64) -> Params {
    Params::new().text("x", &x.to_string()).text("y", &y.to_string())
}

fn begin(reg: &Registry, e: &mut Engine, pad: &str, single: bool) -> Reply {
    let p = Params::new().text("from", pad);
    ok(reg, e, "route.begin", if single { p.with("single", Value::Bool(true)) } else { p })
}

fn go(reg: &Registry, e: &mut Engine, x: f64, y: f64) -> Reply {
    ok(reg, e, "route.to", xy(x, y))
}

fn into(reg: &Registry, e: &mut Engine, pad: &str) -> Reply {
    ok(reg, e, "route.to", Params::new().text("pad", pad))
}

fn commit(reg: &Registry, e: &mut Engine) {
    ok(reg, e, "route.commit", Params::new());
}

/// D_N alone, beside where D_P will run.
fn route_negative(reg: &Registry, e: &mut Engine) {
    begin(reg, e, "J1.2", true);
    go(reg, e, 22.09, YN);
    go(reg, e, 52.91, YN);
    into(reg, e, "J2.2");
    commit(reg, e);
}

fn tracks(e: &Engine, net: &str) -> Vec<Track> {
    let b = e.board().expect("board");
    let id = b.net(net).expect("net");
    let mut out: Vec<Track> = b.tracks.iter().filter(|t| t.net == id).cloned().collect();
    out.sort_by_key(|t| (t.endpoints(), t.layer));
    out
}

fn profile(e: &Engine) -> PairProfile {
    let b = e.board().expect("board");
    let pair = pair_of(b, "D_P").expect("pair");
    pair_profile(&e.snapshot().expect("snapshot"), &pair)
}

fn note(r: &Reply) -> &str {
    r.warning.as_deref().unwrap_or("")
}

fn readout_of(p: &PairProfile) -> String {
    format!("uncoupled D_P {} mm, D_N {} mm", fmt_mm(p.uncoupled[0]), fmt_mm(p.uncoupled[1]))
}

fn overlay_texts(tool: &dyn Tool) -> Vec<String> {
    tool.preview()
        .primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

// req: REQ_RTE_049
#[test]
fn req_rte_049_one_leg_routed_independently() {
    // A single leg takes the pair's width; without `single` the net class's track width applies.
    for (single, width) in [(true, W), (false, CLASS_W)] {
        let (reg, mut e) = engine();
        begin(&reg, &mut e, "J1.1", single);
        go(&reg, &mut e, 30.0, YP);
        into(&reg, &mut e, "J2.1");
        commit(&reg, &mut e);
        let p = tracks(&e, "D_P");
        assert!(!p.is_empty() && p.iter().all(|t| t.width == width), "single={single}: {p:?}");
        assert!(tracks(&e, "D_N").is_empty(), "single={single}: the partner is not routed");
    }

    // The pair width follows the layer; an explicit width wins over it.
    let rules = "(rule bottom (layer B.Cu) (condition \"A.DiffPair == 'D_P'\") (constraint diff_pair_width (opt 0.25mm)))\n";
    let (reg, mut e) = ruled("layers", rules);
    begin(&reg, &mut e, "J1.1", true);
    go(&reg, &mut e, 30.0, YP);
    ok(&reg, &mut e, "route.via", Params::new().text("layer", "B.Cu"));
    go(&reg, &mut e, 40.0, YP);
    assert_eq!(e.route.as_ref().unwrap().width, 250_000);
    ok(&reg, &mut e, "route.undo", Params::new().with("steps", Value::Int(2)));
    assert_eq!((e.route.as_ref().unwrap().layer, e.route.as_ref().unwrap().width), (LayerId::F_CU, W));
    ok(&reg, &mut e, "route.abort", Params::new());
    ok(&reg, &mut e, "route.begin", Params::new().text("from", "J1.1").text("width", "0.4").with("single", Value::Bool(true)));
    assert_eq!(e.route.as_ref().unwrap().width, 400_000);
    ok(&reg, &mut e, "route.abort", Params::new());

    // `single` needs a pair net.
    let (reg, mut e) = engine_with(["SIG", "RET"]);
    let r = reg.invoke(&mut e, "route.begin", Params::new().text("from", "J1.1").with("single", Value::Bool(true)));
    assert!(r.is_error && r.text.contains("not in a differential pair"), "{}", r.text);
    assert!(e.route.is_none());

    // Registry, tl and MCP give the same board and one undo entry. The route is opened by the
    // same lines on each, `single=true` among them.
    let dir = Scratch::new("parity");
    let path = dir.0.join("pair.kicad_pcb");
    let (_, mut e) = engine();
    e.save(Some(&path)).expect("save board");
    let lines = ["route.begin J1.1 single=true", "> 30,38.73", "> @J2.1"];
    let out = parity_run(&standard_registry, &path, &lines, "route.commit", Params::new(), |_, _| ".".to_owned());
    assert_eq!(out.steps, 1);
}

// req: REQ_RTE_049
#[test]
fn req_rte_049_leg_edit_leaves_partner_unchanged() {
    // Routing towards the partner in shove mode: the partner is held for a single leg, while the
    // plain single-track router pushes it.
    for single in [true, false] {
        let (reg, mut e) = engine();
        route_negative(&reg, &mut e);
        let partner = tracks(&e, "D_N");
        begin(&reg, &mut e, "J1.1", single);
        ok(&reg, &mut e, "route.options", Params::new().text("mode", "shove").text("width", "0.2"));
        go(&reg, &mut e, 30.0, YP);
        // 0.2 mm from the partner's centre line: 0.15 mm too close.
        let r = reg.invoke(&mut e, "route.to", xy(30.25, 38.98));
        assert_eq!(r.is_error, single, "single={single}: {}", r.text);
        if !single {
            go(&reg, &mut e, 45.0, 38.98);
        }
        commit(&reg, &mut e);
        assert_eq!(tracks(&e, "D_N") == partner, single, "single={single}: only the control pushes the partner");
    }

    // Nor does the explicit push command, which edits the board itself.
    for single in [true, false] {
        let (reg, mut e) = engine();
        route_negative(&reg, &mut e);
        let partner = tracks(&e, "D_N");
        begin(&reg, &mut e, "J1.1", single);
        ok(&reg, &mut e, "route.options", Params::new().text("width", "0.2"));
        go(&reg, &mut e, 30.0, YP);
        let r = reg.invoke(&mut e, "route.shove", xy(30.25, 38.98));
        assert_eq!(r.is_error, single, "single={single}: {}", r.text);
        assert_eq!(tracks(&e, "D_N") == partner, single, "single={single}: only the control pushes the partner");
    }

    // Dragging one leg alone towards its partner does not move the partner; the same drag between
    // two nets that are no pair does.
    for names in [["D_P", "D_N"], ["SIG", "RET"]] {
        let (reg, mut e) = engine_with(names);
        for (pad, y) in [("J1.1", YP), ("J1.2", YN)] {
            ok(&reg, &mut e, "route.begin", Params::new().text("from", pad).text("width", "0.2"));
            go(&reg, &mut e, if y == YP { 21.0 } else { 22.09 }, y);
            go(&reg, &mut e, if y == YP { 54.0 } else { 52.91 }, y);
            into(&reg, &mut e, if y == YP { "J2.1" } else { "J2.2" });
            commit(&reg, &mut e);
        }
        let partner = tracks(&e, names[1]);
        let level = tracks(&e, names[0])
            .into_iter()
            .max_by_key(|t| (t.endpoints().1.x - t.endpoints().0.x).abs())
            .expect("level run");
        let delta = Params::new().text("item", &level.uuid).text("delta", "0,0.25").text("mode", "shove").with("coupled", Value::Bool(false));
        let r = reg.invoke(&mut e, "route.drag", delta);
        if names[0] == "D_P" {
            assert_eq!(tracks(&e, names[1]), partner, "{}", r.text);
        } else {
            assert!(!r.is_error, "{}", r.text);
            assert_ne!(tracks(&e, names[1]), partner, "the control pushes the other net");
        }
    }
}

// req: REQ_RTE_050
#[test]
fn req_rte_050_uncoupled_length_shown_while_routing_leg() {
    let (reg, mut e) = ruled("shown", UNCOUPLED_RULE);
    route_negative(&reg, &mut e);
    // The reply of every step of the leg carries both lengths and the rule's maximum, whether
    // or not the leg was started with `single`.
    for single in [true, false] {
        let r = begin(&reg, &mut e, "J1.1", single);
        assert!(note(&r).contains("uncoupled D_P 0 mm, D_N ") && note(&r).contains("(max 2 mm)"), "{}", note(&r));
        let first = note(&go(&reg, &mut e, 30.0, YP)).to_owned();
        let second = note(&go(&reg, &mut e, 45.0, YP)).to_owned();
        assert!(first.contains("uncoupled D_P ") && first.contains("(max 2 mm)"), "{first}");
        assert_ne!(first, second, "the partner's uncoupled length falls as the leg runs beside it");
        let back = ok(&reg, &mut e, "route.undo", Params::new());
        assert_eq!(note(&back), first);
        ok(&reg, &mut e, "route.abort", Params::new());
    }
    // Terse replies keep their empty text.
    e.route_image.terse = true;
    begin(&reg, &mut e, "J1.1", true);
    let r = go(&reg, &mut e, 30.0, YP);
    assert!(r.text.is_empty() && note(&r).contains("uncoupled D_P "), "{:?}", (&r.text, note(&r)));
    ok(&reg, &mut e, "route.abort", Params::new());

    // Without a rule there is no maximum.
    let (reg, mut e) = engine();
    let r = begin(&reg, &mut e, "J1.1", true);
    assert!(note(&r).contains("(no maximum)"), "{}", note(&r));

    // A net that is in no pair has no readout.
    let (reg, mut e) = engine_with(["SIG", "RET"]);
    let r = begin(&reg, &mut e, "J1.1", false);
    assert!(!note(&r).contains("uncoupled"), "{}", note(&r));

    // The route tool shows the lengths of the previewed leg.
    let (reg, mut e) = ruled("tool", UNCOUPLED_RULE);
    route_negative(&reg, &mut e);
    let snapshot = e.snapshot().expect("snapshot");
    let mut tool = RouteTool::new(AppearanceHandle::default());
    tool.on_input(&Input::Value { name: "single_leg".into(), value: Value::Bool(true) }, &snapshot);
    assert!(tool.options().options.iter().any(|o| o.name == "single_leg"));
    let pad = Point::mm(20.0, YP);
    let step = tool.on_input(&Input::Point(pad), &snapshot);
    let sent: Vec<_> = step.commands.iter().map(|c| (c.id.as_str(), c.params.bool("single"))).collect();
    assert_eq!(sent, [("route.begin", Some(true))]);
    ok(&reg, &mut e, "route.begin", step.commands[0].params.clone());
    tool.on_command_result("route.begin", true, Some(&snapshot));
    tool.wait_for_preview();
    let at_start = overlay_texts(&tool);
    assert!(at_start.iter().any(|t| t.starts_with("Uncoupled D_P 0.0000 mm, D_N ") && t.ends_with("max 2.0000 mm")), "{at_start:?}");
    tool.on_input(&Input::PointerMove { point: Point::mm(40.0, YP), modifiers: Default::default() }, &snapshot);
    tool.wait_for_preview();
    let moved = overlay_texts(&tool);
    assert!(moved.iter().any(|t| t.starts_with("Uncoupled D_P ")), "{moved:?}");
    assert_ne!(moved, at_start, "the readout follows the preview");

    // The drag tool shows them while a leg is dragged, and the drag's reply returns them.
    ok(&reg, &mut e, "route.abort", Params::new());
    let level = tracks(&e, "D_N").into_iter().max_by_key(|t| (t.endpoints().1.x - t.endpoints().0.x).abs()).unwrap();
    let snapshot = e.snapshot().expect("snapshot");
    let mut drag = DragTool::default();
    let on = Point::mm(40.0, YN);
    let down = |point| Input::PointerDown { point, button: ticad_edit::tool::MouseButton::Left, modifiers: Default::default() };
    drag.on_input(&down(on), &snapshot);
    drag.on_input(&Input::PointerMove { point: Point::new(on.x, on.y + MM), modifiers: Default::default() }, &snapshot);
    while drag.has_pending_work() {
        drag.poll();
        std::thread::yield_now();
    }
    let dragged = overlay_texts(&drag);
    assert!(dragged.iter().any(|t| t.contains("\nUncoupled D_P ") && t.ends_with("max 2.0000 mm")), "{dragged:?}");
    let r = ok(&reg, &mut e, "route.drag", Params::new().text("item", &level.uuid).text("delta", "0,1"));
    assert_eq!(note(&r), format!("{} (max 2 mm)", readout_of(&profile(&e))));
}

// req: REQ_RTE_050
#[test]
fn req_rte_050_readout_matches_pair_check_value() {
    let (reg, mut e) = ruled("matches", UNCOUPLED_RULE);
    route_negative(&reg, &mut e);
    begin(&reg, &mut e, "J1.1", true);
    go(&reg, &mut e, 30.0, YP);
    // Away from the partner and back: an uncoupled stretch in the middle of the leg.
    go(&reg, &mut e, 32.0, 36.73);
    go(&reg, &mut e, 38.0, 36.73);
    go(&reg, &mut e, 40.0, YP);
    let last = note(&into(&reg, &mut e, "J2.1")).to_owned();
    commit(&reg, &mut e);
    let p = profile(&e);
    assert!(p.uncoupled[0] > 2 * MM && p.coupled[0] > 10 * MM, "{p:?}");
    assert_eq!(last, format!("{} (max 2 mm)", readout_of(&p)));

    // The same value from a snapshot of the finished board alone.
    let b = e.board().unwrap();
    let snapshot = e.snapshot().unwrap();
    let readout = ticad_route::LegReadout::of(&snapshot, b.net("D_P").unwrap(), LayerId::F_CU, Point::mm(40.0, YP)).expect("readout");
    assert_eq!((readout.uncoupled, readout.max), (p.uncoupled, Some(2 * MM)));
    assert_eq!(readout.nets, ["D_P".to_owned(), "D_N".to_owned()]);
}
