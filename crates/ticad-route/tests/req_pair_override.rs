//! Acceptance tests for T3.128: the dimension override of a differential pair while routing
//! (REQ_RTE_048). Two 2-pin headers joined by the pair D_P / D_N, in a net class with its own
//! pair width, gap and via gap.

use std::path::PathBuf;

use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::commands::registry;
use ticad_edit::tool::Tool;
use ticad_edit::tools::route::RouteTool;
use ticad_edit::Registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::units::{Nm, Point};
use ticad_model::{LayerId, TrackGeom};
use ticad_testkit::boards::{assert_drc_clean, BoardBuilder};
use ticad_testkit::{parity_run, standard_registry};

const MM: Nm = 1_000_000;
/// Pair width, gap and via gap of the net class.
const W: Nm = 200_000;
const G: Nm = 250_000;
const VG: Nm = 300_000;
/// Centre line between the pins of J1.
const Y: f64 = 40.0;
/// The pair rule's ranges: width 0.15 to 0.3 mm, gap 0.2 to 0.5 mm.
const RULES: &str = concat!(
    "(rule pairwidth (condition \"A.DiffPair == 'D_P'\") (constraint diff_pair_width (min 0.15mm) (opt 0.2mm) (max 0.3mm)))\n",
    "(rule pairgap (condition \"A.DiffPair == 'D_P'\") (constraint diff_pair_gap (min 0.2mm) (opt 0.25mm) (max 0.5mm)))\n",
);

fn ok(reg: &Registry, e: &mut Engine, id: &str, params: Params) -> String {
    let r = reg.invoke(e, id, params);
    assert!(!r.is_error, "{id}: {}", r.text);
    r.text
}

fn pair_engine() -> (Registry, Engine) {
    let mut e = BoardBuilder::new()
        .header("J1", 2, 20.0, 40.0)
        .header("J2", 2, 55.0, 40.0)
        .net("D_P", &[("J1", "1"), ("J2", "1")])
        .net("D_N", &[("J1", "2"), ("J2", "2")])
        .build();
    let reg = registry();
    let settings = "clearance=0.15 width=0.3 via=0.6/0.3 diffwidth=0.2 diffgap=0.25 viagap=0.3 nets=D_P,D_N";
    ok(&reg, &mut e, "netclass.set", Params::new().text("name", "DP").text("settings", settings));
    e.route_image.enabled = false;
    (reg, e)
}

fn ruled_engine(tag: &str, rules: &str) -> (Registry, Engine) {
    let (reg, mut e) = pair_engine();
    let dir = Scratch::new(tag);
    let file = dir.0.join("pair.kicad_dru");
    std::fs::write(&file, format!("(version 1)\n{rules}")).expect("write rules");
    ok(&reg, &mut e, "rules.import", Params::new().text("file", file.to_str().unwrap()));
    (reg, e)
}

struct Scratch(PathBuf);
impl Scratch {
    fn new(tag: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("ticad_req_pair_override_{}_{tag}", std::process::id()));
        std::fs::create_dir_all(&d).expect("temp dir");
        Scratch(d)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn begin(reg: &Registry, e: &mut Engine) {
    ok(reg, e, "route.pair", Params::new().text("from", "J1.1"));
}

fn go(reg: &Registry, e: &mut Engine, x: f64) {
    ok(reg, e, "route.to", Params::new().text("x", &x.to_string()).text("y", &Y.to_string()));
}

fn lengths(values: &[(&str, Nm)]) -> Params {
    values.iter().fold(Params::new(), |p, &(name, v)| p.with(name, Value::Length(v)))
}

fn set(reg: &Registry, e: &mut Engine, values: &[(&str, Nm)]) -> Reply {
    reg.invoke(e, "route.pair_set", lengths(values))
}

fn must_set(reg: &Registry, e: &mut Engine, values: &[(&str, Nm)]) {
    let r = set(reg, e, values);
    assert!(!r.is_error, "{}", r.text);
}

/// The edge-to-edge gap between the legs, and the width of each, where they run level past `x`.
fn section(e: &Engine, layer: LayerId, x: f64) -> (Nm, Nm, Nm) {
    let b = e.board().expect("board");
    let x = Point::mm(x, Y).x;
    let [p, n] = ["D_P", "D_N"].map(|name| {
        let net = b.net(name).expect("net");
        let found = b.tracks.iter().filter(|t| t.net == net && t.layer == layer).find_map(|t| {
            let (a, c) = t.endpoints();
            (a.y == c.y && a.x.min(c.x) < x && x < a.x.max(c.x)).then_some((a.y, t.width))
        });
        found.unwrap_or_else(|| panic!("no level run of {name} on {layer} at {x}: {:?}", b.tracks))
    });
    ((p.0 - n.0).abs() - (p.1 + n.1) / 2, p.1, n.1)
}

/// Edge-to-edge distance of the two vias of the via pair nearest `x`.
fn via_gap_at(e: &Engine, x: f64) -> Nm {
    let b = e.board().expect("board");
    let at = Point::mm(x, Y);
    let [p, n] = ["D_P", "D_N"].map(|name| {
        let net = b.net(name).expect("net");
        b.vias.iter().filter(|v| v.net == net).min_by_key(|v| v.pos.dist(at) as i64).expect("via")
    });
    p.pos.dist(n.pos).round() as Nm - (p.size + n.size) / 2
}

fn near(a: Nm, b: Nm) -> bool {
    (a - b).abs() <= 10
}

fn assert_section(e: &Engine, x: f64, gap: Nm, width: Nm) {
    let got = section(e, LayerId::F_CU, x);
    assert!(near(got.0, gap) && got.1 == width && got.2 == width, "at x={x}: gap and widths {got:?}, want {gap} and {width}");
}

// req: REQ_RTE_048
#[test]
fn req_rte_048_gap_changed_mid_route_within_limits() {
    let (reg, mut e) = ruled_engine("gap", RULES);
    begin(&reg, &mut e);
    go(&reg, &mut e, 30.0);
    let laid: Vec<_> = e.pair_route.as_ref().unwrap().routes().iter().map(|r| r.tracks.clone()).collect();
    let before = e.pair_route.as_ref().unwrap().rev();
    must_set(&reg, &mut e, &[("gap", 400_000)]);
    let pair = e.pair_route.as_ref().unwrap();
    assert!(pair.rev() > before, "front ends see the change");
    assert_eq!(pair.next_dims().gap, 400_000);
    assert_eq!(pair.routes().iter().map(|r| r.tracks.clone()).collect::<Vec<_>>(), laid, "nothing moves until the next step");

    go(&reg, &mut e, 35.0);
    assert_eq!(e.pair_route.as_ref().unwrap().dims().gap, 400_000);
    // Undo keeps the override: the step is laid again with it.
    ok(&reg, &mut e, "route.undo", Params::new());
    assert_eq!(e.pair_route.as_ref().unwrap().head(), Point::mm(30.0, Y));
    assert_eq!(e.pair_route.as_ref().unwrap().next_dims().gap, 400_000);
    go(&reg, &mut e, 35.0);
    must_set(&reg, &mut e, &[("width", 250_000)]);
    go(&reg, &mut e, 40.0);
    // Back to a narrower pair than the class: the legs close in again.
    must_set(&reg, &mut e, &[("width", 150_000), ("gap", 200_000)]);
    go(&reg, &mut e, 45.0);
    let r = reg.invoke(&mut e, "route.to", Params::new().text("pad", "J2.1"));
    assert!(!r.is_error, "{}", r.text);
    ok(&reg, &mut e, "route.commit", Params::new());
    assert_section(&e, 28.0, G, W);
    assert_section(&e, 33.0, 400_000, W);
    assert_section(&e, 38.0, 400_000, 250_000);
    assert_section(&e, 43.0, 200_000, 150_000);
    assert_drc_clean(&mut e);

    // The override ends with the route session.
    let (reg, mut e) = ruled_engine("session", RULES);
    begin(&reg, &mut e);
    must_set(&reg, &mut e, &[("width", 250_000), ("gap", 400_000)]);
    ok(&reg, &mut e, "route.abort", Params::new());
    begin(&reg, &mut e);
    let d = e.pair_route.as_ref().unwrap().next_dims();
    assert_eq!((d.width, d.gap, d.via_gap), (W, G, VG));

    // Registry, tl and MCP give the same board, reply and undo entries.
    let dir = Scratch::new("parity");
    let path = dir.0.join("pair.kicad_pcb");
    let (_, mut e) = pair_engine();
    e.save(Some(&path)).expect("save board");
    let to = |x: &str| Params::new().text("x", x).text("y", "40");
    let steps: [(&str, Params, &str); 5] = [
        ("route.pair", Params::new().text("from", "J1.1"), "route.pair J1.1"),
        ("route.to", to("30"), "> 30,40"),
        ("route.pair_set", lengths(&[("width", 250_000), ("gap", 400_000)]), "route.pair.set width=0.25 gap=0.4"),
        ("route.to", to("40"), "> 40,40"),
        ("route.commit", Params::new(), "."),
    ];
    let mut lines: Vec<&str> = Vec::new();
    for (id, params, line) in steps {
        let out = parity_run(&standard_registry, &path, &lines, id, params, |_, _| line.to_owned());
        assert_eq!(out.steps, i64::from(id == "route.commit"), "{id}: only the commit is an undo step");
        lines.push(line);
    }
}

// req: REQ_RTE_048
#[test]
fn req_rte_048_value_outside_rule_range_refused_with_limits() {
    let bottom = "(rule bottomgap (layer B.Cu) (condition \"A.DiffPair == 'D_P'\") (constraint diff_pair_gap (min 0.2mm) (opt 0.25mm) (max 0.35mm)))\n";
    let (reg, mut e) = ruled_engine("limits", &format!("{RULES}{bottom}"));
    let none = set(&reg, &mut e, &[("gap", 300_000)]);
    assert!(none.is_error && none.text.contains("no active differential pair route"), "{}", none.text);

    begin(&reg, &mut e);
    let rev = e.pair_route.as_ref().unwrap().rev();
    let width = "0.150 to 0.300 mm";
    let gap = "0.200 to 0.500 mm";
    // There is no via gap rule: the clearance between the two nets is its limit.
    let via_gap = "at least 0.150 mm";
    for (values, name, limits) in [
        (vec![("width", 400_000)], "width", width),
        (vec![("width", 100_000)], "width", width),
        (vec![("gap", 600_000)], "gap", gap),
        (vec![("gap", 190_000)], "gap", gap),
        (vec![("via_gap", 100_000)], "via gap", via_gap),
        // One bad value refuses the whole change.
        (vec![("width", 250_000), ("gap", 900_000)], "gap", gap),
    ] {
        let r = set(&reg, &mut e, &values);
        assert!(r.is_error, "{values:?} accepted: {}", r.text);
        assert!(r.text.contains(&format!("pair {name} ")) && r.text.contains(limits), "{values:?}: {}", r.text);
        let pair = e.pair_route.as_ref().unwrap();
        let d = pair.next_dims();
        assert_eq!((d.width, d.gap, d.via_gap, pair.rev()), (W, G, VG, rev), "{values:?}");
    }
    // Without values the command reports the dimensions and their ranges.
    let report = set(&reg, &mut e, &[]);
    assert!(!report.is_error && [width, gap, via_gap].iter().all(|l| report.text.contains(l)), "{}", report.text);

    // The limits themselves are inside the range.
    must_set(&reg, &mut e, &[("width", 300_000), ("gap", 500_000)]);
    go(&reg, &mut e, 30.0);
    // The other layer's rule is narrower: the via pair is refused, naming its limits.
    let r = reg.invoke(&mut e, "route.via", Params::new().text("layer", "B.Cu"));
    assert!(r.is_error && r.text.contains("0.200 to 0.350 mm") && r.text.contains("B.Cu"), "{}", r.text);
    let pair = e.pair_route.as_ref().unwrap();
    assert_eq!((pair.layer(), pair.head()), (LayerId::F_CU, Point::mm(30.0, Y)));
    assert!(pair.routes().iter().all(|r| r.vias.is_empty()));
    must_set(&reg, &mut e, &[("gap", 300_000)]);
    ok(&reg, &mut e, "route.via", Params::new().text("layer", "B.Cu"));
    assert_eq!(e.pair_route.as_ref().unwrap().dims().gap, 300_000);
}

// req: REQ_RTE_048
#[test]
fn req_rte_048_via_gap_override_used_by_next_via_pair() {
    let (reg, mut e) = pair_engine();
    begin(&reg, &mut e);
    go(&reg, &mut e, 28.0);
    must_set(&reg, &mut e, &[("via_gap", 600_000)]);
    ok(&reg, &mut e, "route.via", Params::new().text("layer", "B.Cu"));
    go(&reg, &mut e, 38.0);
    must_set(&reg, &mut e, &[("via_gap", 450_000)]);
    ok(&reg, &mut e, "route.via", Params::new().text("layer", "F.Cu"));
    go(&reg, &mut e, 48.0);
    let r = reg.invoke(&mut e, "route.to", Params::new().text("pad", "J2.1"));
    assert!(!r.is_error, "{}", r.text);
    ok(&reg, &mut e, "route.commit", Params::new());
    let b = e.board().unwrap();
    assert_eq!(b.vias.len(), 4, "two coupled via pairs");
    assert!(near(via_gap_at(&e, 29.0), 600_000), "first pair {}", via_gap_at(&e, 29.0));
    assert!(near(via_gap_at(&e, 39.0), 450_000), "second pair {}", via_gap_at(&e, 39.0));
    // Only the vias changed: the tracks keep the rule width.
    assert!(b.tracks.iter().all(|t| t.width == W && matches!(t.geom, TrackGeom::Segment { .. })));
    assert_eq!(ticad_engine::unrouted_count(b), 0);
    assert_drc_clean(&mut e);
}

// req: REQ_RTE_048
#[test]
fn req_rte_048_options_bar_shows_pair_fields_with_rule_range() {
    let (reg, mut e) = ruled_engine("bar", RULES);
    let mut tool = RouteTool::new(AppearanceHandle::default());
    let names = |t: &RouteTool| t.options().options.into_iter().map(|s| s.name).filter(|n| n.starts_with("pair_")).collect::<Vec<_>>();
    assert!(names(&tool).is_empty() && tool.option_ranges().is_empty(), "no pair is being routed");

    begin(&reg, &mut e);
    must_set(&reg, &mut e, &[("gap", 400_000)]);
    let snapshot = e.snapshot().expect("snapshot");
    tool.sync_pair_route(e.pair_route.as_ref(), Some(&snapshot));
    assert_eq!(names(&tool), ["pair_width", "pair_gap", "pair_via_gap"]);
    let shown: Vec<_> = tool.options().options.iter().filter(|s| s.name.starts_with("pair_")).map(|s| s.default.clone()).collect();
    assert_eq!(shown, [W, 400_000, VG].map(|v| Some(Value::Length(v))));
    let found = tool.option_ranges();
    let ranges: Vec<_> = found.iter().map(|r| (r.name.as_str(), r.min, r.max)).collect();
    assert_eq!(
        ranges,
        [("pair_width", 150_000, Some(300_000)), ("pair_gap", 200_000, Some(500_000)), ("pair_via_gap", 150_000, None)]
    );

    // Editing a field sends the command.
    let step = tool.on_input(&ticad_edit::tool::Input::Value { name: "pair_gap".into(), value: Value::Length(MM / 2) }, &snapshot);
    let sent: Vec<_> = step.commands.iter().map(|c| (c.id.as_str(), c.params.length("gap"))).collect();
    assert_eq!(sent, [("route.pair_set", Some(MM / 2))]);

    // The fields leave with the session.
    tool.sync_pair_route(None, Some(&snapshot));
    assert!(names(&tool).is_empty() && tool.option_ranges().is_empty());
}
