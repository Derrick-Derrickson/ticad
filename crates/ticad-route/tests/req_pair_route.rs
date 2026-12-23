//! Acceptance tests for T3.065: coupled differential pair routing (REQ_RTE_046, REQ_RTE_047,
//! REQ_RTE_016). Boards are built with the testkit's builder: two 2-pin headers joined by the
//! pair D_P / D_N, in a net class with its own pair width, gap, via gap and via size.

use std::path::PathBuf;

use ticad_edit::commands::registry;
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_geom::index::track_prims;
use ticad_geom::prim::gap;
use ticad_model::units::{Nm, Point};
use ticad_model::{Board, LayerId, NetId, Track, TrackGeom, Via};
use ticad_testkit::boards::{assert_drc_clean, BoardBuilder, FootprintShape};
use ticad_testkit::{parity_run, standard_registry};

const MM: Nm = 1_000_000;
/// Pair width, gap and via gap of the net class.
const W: Nm = 200_000;
const G: Nm = 250_000;
const VG: Nm = 300_000;
/// Centre line between the pins of J1 (at y = 38.73 and 41.27).
const Y: f64 = 40.0;

/// J1 at (20, 40) and J2 at (`x2`, `y2`), with D_P on the pins 1 and
/// D_N on the pins 2.
fn builder(x2: f64, y2: f64) -> BoardBuilder {
    BoardBuilder::new()
        .header("J1", 2, 20.0, 40.0)
        .header("J2", 2, x2, y2)
        .net("D_P", &[("J1", "1"), ("J2", "1")])
        .net("D_N", &[("J1", "2"), ("J2", "2")])
}

fn run(reg: &Registry, e: &mut Engine, id: &str, params: Params) -> Reply {
    reg.invoke(e, id, params)
}

fn ok(reg: &Registry, e: &mut Engine, id: &str, params: Params) -> String {
    let r = run(reg, e, id, params);
    assert!(!r.is_error, "{id}: {}", r.text);
    r.text
}

fn with_class(mut e: Engine) -> (Registry, Engine) {
    let reg = registry();
    let settings = "clearance=0.15 width=0.3 via=0.6/0.3 diffwidth=0.2 diffgap=0.25 viagap=0.3 nets=D_P,D_N";
    ok(&reg, &mut e, "netclass.set", Params::new().text("name", "DP").text("settings", settings));
    e.route_image.enabled = false;
    (reg, e)
}

fn pair_engine(x2: f64, y2: f64) -> (Registry, Engine) {
    with_class(builder(x2, y2).build())
}

fn begin(reg: &Registry, e: &mut Engine, pad: &str) -> String {
    ok(reg, e, "route.pair", Params::new().text("from", pad))
}

fn to(reg: &Registry, e: &mut Engine, x: f64, y: f64) -> Reply {
    run(reg, e, "route.to", Params::new().text("x", &x.to_string()).text("y", &y.to_string()))
}

fn go(reg: &Registry, e: &mut Engine, x: f64, y: f64) {
    let r = to(reg, e, x, y);
    assert!(!r.is_error, "to {x},{y}: {}", r.text);
}

fn into_pad(reg: &Registry, e: &mut Engine, pad: &str) -> Reply {
    run(reg, e, "route.to", Params::new().text("pad", pad))
}

fn commit(reg: &Registry, e: &mut Engine) {
    ok(reg, e, "route.commit", Params::new());
}

fn import_rules(reg: &Registry, e: &mut Engine, tag: &str, rules: &str) {
    let dir = Scratch(temp_dir(tag));
    let file = dir.0.join("pair.kicad_dru");
    std::fs::write(&file, format!("(version 1)\n{rules}")).expect("write rules");
    ok(reg, e, "rules.import", Params::new().text("file", file.to_str().unwrap()));
}

fn temp_dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ticad_req_pair_route_{}_{tag}", std::process::id()));
    std::fs::create_dir_all(&d).expect("temp dir");
    d
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn net(b: &Board, name: &str) -> NetId {
    b.net(name).unwrap_or_else(|| panic!("net {name}"))
}

fn tracks(b: &Board, name: &str) -> Vec<Track> {
    let id = net(b, name);
    b.tracks.iter().filter(|t| t.net == id).cloned().collect()
}

fn vias(b: &Board, name: &str) -> Vec<Via> {
    let id = net(b, name);
    b.vias.iter().filter(|v| v.net == id).cloned().collect()
}

fn ends(t: &Track) -> (Point, Point) {
    t.endpoints()
}

/// The smallest edge-to-edge distance between the tracks of the two legs on each layer.
fn closest(b: &Board) -> f64 {
    let (p, n) = (tracks(b, "D_P"), tracks(b, "D_N"));
    p.iter()
        .flat_map(|a| n.iter().filter(|c| c.layer == a.layer).map(move |c| (a, c)))
        .flat_map(|(a, c)| track_prims(a).into_iter().flat_map(|x| track_prims(c).into_iter().map(move |y| gap(&x, &y)).collect::<Vec<_>>()))
        .fold(f64::INFINITY, f64::min)
}

/// The edge-to-edge distances of the side-by-side runs: for each D_P segment on `layer`, the
/// distance to every parallel D_N segment that overlaps it for at least 1 mm.
fn coupled_gaps(b: &Board, layer: LayerId) -> Vec<(Nm, Nm)> {
    let mut out = Vec::new();
    for a in tracks(b, "D_P").iter().filter(|t| t.layer == layer) {
        let (p, q) = ends(a);
        let len = p.dist(q);
        let (ux, uy) = ((q.x - p.x) as f64 / len, (q.y - p.y) as f64 / len);
        let along = |r: Point| (r.x - p.x) as f64 * ux + (r.y - p.y) as f64 * uy;
        let across = |r: Point| ((r.x - p.x) as f64 * -uy + (r.y - p.y) as f64 * ux).abs();
        for c in tracks(b, "D_N").iter().filter(|t| t.layer == layer) {
            let (r, s) = ends(c);
            let parallel = (across(r) - across(s)).abs() < 100.0;
            let overlap = along(r).max(along(s)).min(len) - along(r).min(along(s)).max(0.0);
            if parallel && overlap >= MM as f64 && across(r) < 2.0 * MM as f64 {
                out.push(((len as Nm), across(r).round() as Nm - (a.width + c.width) / 2));
            }
        }
    }
    out
}

fn near(a: Nm, b: Nm) -> bool {
    (a - b).abs() <= 10
}

fn unrouted(e: &Engine) -> usize {
    ticad_engine::unrouted_count(e.board().expect("board"))
}

// req: REQ_RTE_046
#[test]
fn req_rte_046_width_gap_and_uncoupled_limit_from_pair_rule() {
    // Started at the pad of the negative net: the partner is found and the pair is the same.
    let (reg, mut e) = pair_engine(50.0, 40.0);
    let reply = begin(&reg, &mut e, "J1.2");
    assert!(reply.contains("J1.1 and J1.2") && reply.contains("width 0.2") && reply.contains("gap 0.25"), "{reply}");
    assert!(e.route.is_none());
    go(&reg, &mut e, 35.0, Y);
    let pair = e.pair_route.as_ref().expect("pair route");
    assert_eq!(pair.head(), Point::mm(35.0, Y));
    for r in pair.routes() {
        assert!(r.tracks.iter().all(|t| t.width == W), "both legs have the pair width");
    }
    let uncoupled = pair.uncoupled();
    assert!(uncoupled[0] > MM && uncoupled[0] < 2 * MM, "breakout length {uncoupled:?}");
    // Undo takes the whole step back to the pads.
    ok(&reg, &mut e, "route.undo", Params::new());
    let pair = e.pair_route.as_ref().unwrap();
    assert_eq!(pair.pending_len(), 0);
    assert_eq!(pair.uncoupled(), [0, 0]);
    assert!(pair.routes().iter().all(|r| r.tracks.is_empty()));
    assert!(run(&reg, &mut e, "route.commit", Params::new()).is_error, "nothing to commit");
    go(&reg, &mut e, 35.0, Y);
    commit(&reg, &mut e);
    let gaps = coupled_gaps(e.board().unwrap(), LayerId::F_CU);
    assert!(!gaps.is_empty() && gaps.iter().all(|&(_, g)| near(g, G)), "{gaps:?}");

    // The rule's width and gap replace the class values.
    let (reg, mut e) = pair_engine(50.0, 40.0);
    import_rules(
        &reg,
        &mut e,
        "values",
        concat!(
            "(rule pairwidth (condition \"A.DiffPair == 'D_P'\") (constraint diff_pair_width (opt 0.16mm)))\n",
            "(rule pairgap (condition \"A.DiffPair == 'D_P'\") (constraint diff_pair_gap (opt 0.4mm)))\n",
        ),
    );
    begin(&reg, &mut e, "J1.1");
    go(&reg, &mut e, 35.0, Y);
    commit(&reg, &mut e);
    let b = e.board().unwrap();
    assert!(b.tracks.iter().all(|t| t.width == 160_000));
    let gaps = coupled_gaps(b, LayerId::F_CU);
    assert!(!gaps.is_empty() && gaps.iter().all(|&(_, g)| near(g, 400_000)), "{gaps:?}");

    // A breakout longer than the rule's uncoupled length is rejected, stating both values.
    let (reg, mut e) = pair_engine(50.0, 40.0);
    import_rules(&reg, &mut e, "short", "(rule short (condition \"A.DiffPair == 'D_P'\") (constraint diff_pair_uncoupled (max 0.5mm)))\n");
    begin(&reg, &mut e, "J1.1");
    let r = to(&reg, &mut e, 35.0, Y);
    assert!(r.is_error, "{}", r.text);
    assert!(r.text.contains("uncoupled length") && r.text.contains("limit of 0.500 mm"), "{}", r.text);
    assert_eq!(e.pair_route.as_ref().unwrap().pending_len(), 0);
    // A limit the breakout keeps is accepted.
    let (reg, mut e) = pair_engine(50.0, 40.0);
    import_rules(&reg, &mut e, "long", "(rule long (condition \"A.DiffPair == 'D_P'\") (constraint diff_pair_uncoupled (max 2mm)))\n");
    begin(&reg, &mut e, "J1.1");
    go(&reg, &mut e, 35.0, Y);
    assert!(e.pair_route.as_ref().unwrap().uncoupled().iter().all(|&l| l <= 2 * MM));
    // The fan-in into the target pads counts too.
    let r = into_pad(&reg, &mut e, "J2.1");
    assert!(r.is_error && r.text.contains("uncoupled length"), "{}", r.text);

    // A net outside any pair is refused.
    let mut e2 = builder(50.0, 40.0).header("J3", 1, 20.0, 60.0).net("LONE", &[("J3", "1")]).build();
    let err = run(&reg, &mut e2, "route.pair", Params::new().text("from", "J3.1"));
    assert!(err.is_error && err.text.contains("not in a differential pair"), "{}", err.text);
}

// req: REQ_RTE_047
#[test]
fn req_rte_047_both_legs_at_rule_gap_through_corners() {
    let (reg, mut e) = pair_engine(55.0, 55.0);
    begin(&reg, &mut e, "J1.1");
    go(&reg, &mut e, 30.0, Y);
    // A 45 degree corner, a second one back, and a 90 degree corner.
    go(&reg, &mut e, 36.0, Y + 6.0);
    go(&reg, &mut e, 45.0, Y + 6.0);
    go(&reg, &mut e, 45.0, Y + 12.0);
    let r = into_pad(&reg, &mut e, "J2.1");
    assert!(!r.is_error, "{}", r.text);
    assert!(r.text.is_empty() || r.text.contains("reached pads J2.1 and J2.2"), "{}", r.text);
    commit(&reg, &mut e);
    let b = e.board().unwrap();
    assert_eq!(unrouted(&e), 0, "both nets are connected");
    let gaps = coupled_gaps(b, LayerId::F_CU);
    let long: Nm = gaps.iter().map(|g| g.0).sum();
    assert!(gaps.len() >= 5 && long > 25 * MM, "the legs run side by side: {gaps:?}");
    assert!(gaps.iter().all(|&(_, g)| near(g, G)), "{gaps:?}");
    assert!(closest(b) >= G as f64 - 500.0, "nowhere closer than the gap: {}", closest(b));
    assert_drc_clean(&mut e);
}

// req: REQ_RTE_047
#[test]
fn req_rte_047_coupled_via_pair_at_via_gap() {
    let (reg, mut e) = pair_engine(55.0, 40.0);
    // The other layer has its own width and gap.
    import_rules(
        &reg,
        &mut e,
        "bottom",
        concat!(
            "(rule bottomwidth (layer B.Cu) (condition \"A.DiffPair == 'D_P'\") (constraint diff_pair_width (opt 0.18mm)))\n",
            "(rule bottomgap (layer B.Cu) (condition \"A.DiffPair == 'D_P'\") (constraint diff_pair_gap (opt 0.3mm)))\n",
        ),
    );
    begin(&reg, &mut e, "J1.1");
    let early = run(&reg, &mut e, "route.via", Params::new().text("layer", "B.Cu"));
    assert!(early.is_error, "no via before the pair is coupled: {}", early.text);
    go(&reg, &mut e, 30.0, Y);
    ok(&reg, &mut e, "route.via", Params::new().text("layer", "B.Cu"));
    assert_eq!(e.pair_route.as_ref().unwrap().layer(), LayerId::B_CU);
    go(&reg, &mut e, 45.0, Y);
    let r = into_pad(&reg, &mut e, "J2.1");
    assert!(!r.is_error, "{}", r.text);
    commit(&reg, &mut e);
    let b = e.board().unwrap();
    let (vp, vn) = (vias(b, "D_P"), vias(b, "D_N"));
    assert_eq!((vp.len(), vn.len()), (1, 1), "one coupled via pair");
    assert_eq!((vp[0].size, vp[0].drill), (600_000, 300_000));
    let apart = vp[0].pos.dist(vn[0].pos).round() as Nm - (vp[0].size + vn[0].size) / 2;
    assert!(near(apart, VG), "via gap {apart}");
    assert_eq!(vp[0].pos.x, vn[0].pos.x, "the vias are side by side");
    for (layer, width, want) in [(LayerId::F_CU, W, G), (LayerId::B_CU, 180_000, 300_000)] {
        assert!(b.tracks.iter().filter(|t| t.layer == layer).all(|t| t.width == width), "{layer}");
        let gaps = coupled_gaps(b, layer);
        assert!(!gaps.is_empty() && gaps.iter().all(|&(_, g)| near(g, want)), "{layer}: {gaps:?}");
    }
    assert_eq!(unrouted(&e), 0);
    assert_drc_clean(&mut e);
}

/// Put a track of net OTHER across the pair's way at `x`, as an edit made while routing.
fn add_crossing(e: &mut Engine, layer: LayerId, x: f64) {
    let net = net(e.board().unwrap(), "OTHER");
    let geom = TrackGeom::Segment { a: Point::mm(x, Y - 3.0), b: Point::mm(x, Y + 3.0) };
    let track = Track { geom, width: 250_000, layer, net, locked: false, uuid: ticad_core::new_uuid() };
    e.apply(vec![ticad_core::Op::AddTrack(track)]).expect("add track");
}

// req: REQ_RTE_047
#[test]
fn req_rte_047_items_added_after_the_pair_start_block_each_step() {
    let start = || {
        let board = builder(55.0, 40.0).header("J3", 1, 26.0, 60.0).header("J4", 1, 42.0, 60.0).net("OTHER", &[("J3", "1"), ("J4", "1")]);
        let (reg, mut e) = with_class(board.build());
        mode(&reg, &mut e, "reject");
        begin(&reg, &mut e, "J1.1");
        (reg, e)
    };
    let refused = |r: Reply, e: &Engine, steps: usize| {
        assert!(r.is_error && r.text.starts_with("REJECT"), "{}", r.text);
        assert_eq!(e.pair_route.as_ref().unwrap().pending_len(), steps, "{}", r.text);
    };

    // `to`, from the start pads and again once the legs are coupled.
    let (reg, mut e) = start();
    add_crossing(&mut e, LayerId::F_CU, 35.0);
    refused(to(&reg, &mut e, 45.0, Y), &e, 0);
    go(&reg, &mut e, 30.0, Y);
    refused(to(&reg, &mut e, 45.0, Y), &e, 1);
    // Undo restores the earlier legs, not the earlier board.
    ok(&reg, &mut e, "route.undo", Params::new());
    refused(to(&reg, &mut e, 45.0, Y), &e, 0);

    // `via`: the track is on the other layer, where only the vias reach it.
    let (reg, mut e) = start();
    go(&reg, &mut e, 30.0, Y);
    add_crossing(&mut e, LayerId::B_CU, 30.25);
    refused(run(&reg, &mut e, "route.via", Params::new().text("layer", "B.Cu")), &e, 1);

    // `to_pads`: the track crosses the run into the target pads.
    let (reg, mut e) = start();
    go(&reg, &mut e, 35.0, Y);
    add_crossing(&mut e, LayerId::F_CU, 50.0);
    refused(into_pad(&reg, &mut e, "J2.1"), &e, 1);
    // What was laid before the edit commits, and nothing of it touches the added track.
    commit(&reg, &mut e);
    let keys = e.drc_keys(false).expect("run DRC");
    let loose = ["track_dangling|", "unconnected_pin|", "unconnected_items|"];
    let bad: Vec<&String> = keys.iter().filter(|k| !loose.iter().any(|l| k.starts_with(l))).collect();
    assert!(bad.is_empty(), "{bad:?}");
}

// req: REQ_RTE_016
#[test]
fn req_rte_016_pair_via_gap_is_the_larger_class_value_of_the_two_nets() {
    let (reg, mut e) = pair_engine(55.0, 40.0);
    let settings = "clearance=0.15 width=0.3 via=0.6/0.3 diffwidth=0.2 diffgap=0.25 viagap=0.45 nets=D_N";
    ok(&reg, &mut e, "netclass.set", Params::new().text("name", "DN").text("settings", settings));
    begin(&reg, &mut e, "J1.1");
    assert_eq!(e.pair_route.as_ref().unwrap().dims().via_gap, 450_000);
}

/// The pair's way along y = 41.27 is blocked by another net's part at x = 35.
fn blocked_by_pad() -> (Registry, Engine) {
    with_class(
        builder(55.0, 40.0)
            .footprint("R1", FootprintShape::Smd2, 35.0, Y)
            .net("A", &[("R1", "1")])
            .net("B", &[("R1", "2")])
            .build(),
    )
}

/// Another net's track rises into the lower leg's way between x = 28 and x = 40.
fn blocked_by_track() -> (Registry, Engine) {
    let mut b = builder(55.0, 40.0).header("J3", 1, 26.0, 43.0).header("J4", 1, 42.0, 43.0).net("OTHER", &[("J3", "1"), ("J4", "1")]);
    for (x0, y0, x1, y1) in [(26.0, 43.0, 26.0, 42.0), (26.0, 42.0, 27.55, 40.45), (27.55, 40.45, 40.45, 40.45), (40.45, 40.45, 42.0, 42.0), (42.0, 42.0, 42.0, 43.0)] {
        b = b.track("OTHER", "F.Cu", x0, y0, x1, y1, 0.25);
    }
    with_class(b.build())
}

fn mode(reg: &Registry, e: &mut Engine, m: &str) {
    ok(reg, e, "route.mode", Params::new().text("mode", m));
}

// req: REQ_RTE_047
#[test]
fn req_rte_047_shove_and_walkaround_modes() {
    // A pad in the way: reject says so, shove cannot move it, walkaround goes round it.
    for blocked in ["reject", "shove"] {
        let (reg, mut e) = blocked_by_pad();
        mode(&reg, &mut e, blocked);
        begin(&reg, &mut e, "J1.1");
        let r = to(&reg, &mut e, 45.0, Y);
        assert!(r.is_error && r.text.starts_with("REJECT"), "{blocked}: {}", r.text);
        assert_eq!(e.pair_route.as_ref().unwrap().pending_len(), 0);
    }
    let (reg, mut e) = blocked_by_pad();
    begin(&reg, &mut e, "J1.1");
    // The mode may change while routing.
    mode(&reg, &mut e, "walkaround");
    go(&reg, &mut e, 45.0, Y);
    let r = into_pad(&reg, &mut e, "J2.1");
    assert!(!r.is_error, "{}", r.text);
    commit(&reg, &mut e);
    assert_eq!(unrouted_of(&e, &["D_P", "D_N"]), 0);
    let b = e.board().unwrap();
    assert!(closest(b) >= G as f64 - 500.0);
    let detour = b.tracks.iter().flat_map(|t| [ends(t).0, ends(t).1]).any(|p| (p.y - (Y * MM as f64) as Nm).abs() > MM && p.x > 30 * MM && p.x < 40 * MM);
    assert!(detour, "the pair went round the part");
    assert_drc_clean_but_unrouted(&mut e);

    // A track in the way: reject says so, walkaround leaves it, shove pushes it aside.
    let (reg, mut e) = blocked_by_track();
    begin(&reg, &mut e, "J1.1");
    assert!(to(&reg, &mut e, 45.0, Y).is_error);
    let before: Vec<Track> = tracks(e.board().unwrap(), "OTHER");

    mode(&reg, &mut e, "walkaround");
    go(&reg, &mut e, 45.0, Y);
    let r = into_pad(&reg, &mut e, "J2.1");
    assert!(!r.is_error, "{}", r.text);
    commit(&reg, &mut e);
    assert_eq!(tracks(e.board().unwrap(), "OTHER"), before, "walkaround moves nothing");
    assert!(closest(e.board().unwrap()) >= G as f64 - 500.0);
    assert_drc_clean(&mut e);

    // Pushing clears copper only: the board edge still stops the pair.
    let (reg, mut e) = pair_engine(55.0, 40.0);
    mode(&reg, &mut e, "shove");
    begin(&reg, &mut e, "J1.1");
    let outside = to(&reg, &mut e, 105.0, Y);
    assert!(outside.is_error && outside.text.contains("edge"), "{}", outside.text);
    go(&reg, &mut e, 40.0, Y);
    assert!(to(&reg, &mut e, 105.0, Y).is_error);
    assert_eq!(e.pair_route.as_ref().unwrap().head(), Point::mm(40.0, Y));

    let (reg, mut e) = blocked_by_track();
    mode(&reg, &mut e, "shove");
    begin(&reg, &mut e, "J1.1");
    go(&reg, &mut e, 45.0, Y);
    let r = into_pad(&reg, &mut e, "J2.1");
    assert!(!r.is_error, "{}", r.text);
    commit(&reg, &mut e);
    let b = e.board().unwrap();
    assert_ne!(tracks(b, "OTHER"), before, "the track was pushed aside");
    // The pair itself runs straight: the other copper made room.
    let gaps = coupled_gaps(b, LayerId::F_CU);
    assert!(gaps.iter().any(|g| g.0 > 20 * MM) && gaps.iter().all(|&(_, g)| near(g, G)), "{gaps:?}");
    assert_eq!(unrouted(&e), 0, "every net stays connected");
    assert_drc_clean(&mut e);
}

fn unrouted_of(e: &Engine, nets: &[&str]) -> usize {
    let b = e.board().unwrap();
    let ids: Vec<NetId> = nets.iter().map(|n| net(b, n)).collect();
    ticad_conn::ratsnest(b).iter().filter(|x| ids.contains(&x.net)).count()
}

/// No DRC violation of any kind other than unrouted connections (of nets the test does not
/// route). A key is `check|layer|items`.
fn assert_drc_clean_but_unrouted(e: &mut Engine) {
    let keys = e.drc_keys(false).expect("run DRC");
    let bad: Vec<&String> = keys.iter().filter(|k| !k.starts_with("unconnected_items|")).collect();
    assert!(bad.is_empty(), "{bad:?}");
}

// req: REQ_RTE_047
#[test]
fn req_rte_047_same_board_by_registry_tl_mcp() {
    let dir = Scratch(temp_dir("parity"));
    let path = dir.0.join("pair.kicad_pcb");
    let (_, mut e) = pair_engine(55.0, 40.0);
    e.save(Some(&path)).expect("save board");

    let to = |x: &str, y: &str| Params::new().text("x", x).text("y", y);
    let steps: [(&str, Params, &str); 6] = [
        ("route.pair", Params::new().text("from", "J1.1"), "route.pair J1.1"),
        ("route.to", to("30", "40"), "> 30,40"),
        ("route.via", Params::new().text("layer", "B.Cu"), "v B.Cu"),
        ("route.to", to("45", "40"), "> 45,40"),
        ("route.to", Params::new().text("pad", "J2.1"), "> @J2.1"),
        ("route.commit", Params::new(), "."),
    ];
    let mut lines: Vec<&str> = Vec::new();
    for (id, params, line) in steps {
        // Registry, tl and MCP give the same board, the same reply and the same undo entries.
        let out = parity_run(&standard_registry, &path, &lines, id, params, |_, _| line.to_owned());
        assert_eq!(out.steps, i64::from(id == "route.commit"), "{id}: only the commit is an undo step");
        lines.push(line);
    }
}

// req: REQ_RTE_016
#[test]
fn req_rte_016_width_clearance_via_size_and_pair_values_from_net_class_and_rules() {
    let single = |reg: &Registry, e: &mut Engine| {
        ok(reg, e, "route.begin", Params::new().text("from", "J1.1"));
        let r = e.route.as_ref().expect("route");
        (r.width, r.clearance, r.via_size, r.via_drill)
    };
    // A single net: width, clearance and via size come from the net class.
    let (reg, mut e) = pair_engine(50.0, 40.0);
    assert_eq!(single(&reg, &mut e), (300_000, 150_000, 600_000, 300_000));
    // A rule that applies at the head overrides the class.
    import_rules(
        &reg,
        &mut e,
        "single",
        concat!(
            "(rule wide (condition \"A.NetName == 'D_P'\") (constraint track_width (opt 0.35mm)))\n",
            "(rule apart (condition \"A.NetName == 'D_P'\") (constraint clearance (min 0.22mm)))\n",
            "(rule bigvia (condition \"A.NetName == 'D_P'\") (constraint via_diameter (opt 0.7mm)))\n",
        ),
    );
    assert_eq!(single(&reg, &mut e), (350_000, 220_000, 700_000, 300_000));

    // A pair: the pair's own width, gap and via gap, the class via size, on each layer from the
    // pair rule that applies there.
    let (reg, mut e) = pair_engine(50.0, 40.0);
    begin(&reg, &mut e, "J1.1");
    let pair = e.pair_route.as_ref().unwrap();
    let d = pair.dims();
    assert_eq!((d.width, d.gap, d.via_gap, d.uncoupled), (W, G, VG, None));
    assert!(pair.routes().iter().all(|r| (r.width, r.clearance, r.via_size, r.via_drill) == (W, 150_000, 600_000, 300_000)));

    import_rules(
        &reg,
        &mut e,
        "pair",
        concat!(
            "(rule topwidth (layer F.Cu) (condition \"A.DiffPair == 'D_P'\") (constraint diff_pair_width (opt 0.22mm)))\n",
            "(rule topgap (layer F.Cu) (condition \"A.DiffPair == 'D_P'\") (constraint diff_pair_gap (opt 0.21mm)))\n",
            "(rule bottomwidth (layer B.Cu) (condition \"A.DiffPair == 'D_P'\") (constraint diff_pair_width (opt 0.17mm)))\n",
            "(rule bottomgap (layer B.Cu) (condition \"A.DiffPair == 'D_P'\") (constraint diff_pair_gap (opt 0.33mm)))\n",
            "(rule small (condition \"A.DiffPair == 'D_P'\") (constraint via_diameter (opt 0.5mm)))\n",
        ),
    );
    begin(&reg, &mut e, "J1.1");
    let d = e.pair_route.as_ref().unwrap().dims();
    assert_eq!((d.width, d.gap), (220_000, 210_000));
    assert!(e.pair_route.as_ref().unwrap().routes().iter().all(|r| r.via_size == 500_000));
    go(&reg, &mut e, 30.0, Y);
    ok(&reg, &mut e, "route.via", Params::new().text("layer", "B.Cu"));
    let d = e.pair_route.as_ref().unwrap().dims();
    assert_eq!((d.width, d.gap, d.via_gap), (170_000, 330_000, VG));
    go(&reg, &mut e, 40.0, Y);
    commit(&reg, &mut e);
    let b = e.board().unwrap();
    for (layer, width, want) in [(LayerId::F_CU, 220_000, 210_000), (LayerId::B_CU, 170_000, 330_000)] {
        assert!(b.tracks.iter().filter(|t| t.layer == layer).all(|t| t.width == width), "{layer}");
        let gaps = coupled_gaps(b, layer);
        assert!(!gaps.is_empty() && gaps.iter().all(|&(_, g)| near(g, want)), "{layer}: {gaps:?}");
    }
    assert!(b.vias.iter().all(|v| v.size == 500_000) && b.vias.len() == 2);
    assert!(matches!(b.tracks.iter().next().map(|t| &t.geom), Some(TrackGeom::Segment { .. })));
}
