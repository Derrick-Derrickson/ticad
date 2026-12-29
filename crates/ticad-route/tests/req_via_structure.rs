//! Acceptance tests for T3.192: via structures for single vias and differential via pairs
//! (REQ_RTE_115). A structure is drawn on the board from vias, short tracks and an anti-pad void,
//! defined with `via.structure_define`, removed from the board and then placed by
//! `route.via structure=NAME`. The result is checked by ticad's DRC and by KiCad's.

use std::path::PathBuf;
use std::process::Command;

use ticad_core::ops::ItemRef;
use ticad_core::{new_uuid, with_uuid_sequence, Op};
use ticad_edit::commands::registry;
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::board::{Keepout, Zone};
use ticad_model::units::{mm_f64, Nm, Point};
use ticad_model::{Board, ItemKind, LayerId, LayerSet, NetId, Track, TrackGeom, Via};
use ticad_testkit::boards::BoardBuilder;
use ticad_testkit::{parity_run, standard_registry};

/// Where the structures are drawn, away from every route.
const AT: (f64, f64) = (75.0, 15.0);

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(tag: &str) -> Scratch {
    let d = std::env::temp_dir().join(format!("ticad_req_via_structure_{}_{tag}", std::process::id()));
    std::fs::create_dir_all(&d).expect("temp dir");
    Scratch(d)
}

fn run(reg: &Registry, e: &mut Engine, id: &str, params: Params) -> Reply {
    reg.invoke(e, id, params)
}

fn ok(reg: &Registry, e: &mut Engine, id: &str, params: Params) -> String {
    let r = run(reg, e, id, params);
    assert!(!r.is_error, "{id}: {}", r.text);
    r.text
}

fn go(reg: &Registry, e: &mut Engine, x: f64, y: f64) {
    ok(reg, e, "route.to", Params::new().text("x", &x.to_string()).text("y", &y.to_string()));
}

fn into_pad(reg: &Registry, e: &mut Engine, pad: &str) {
    ok(reg, e, "route.to", Params::new().text("pad", pad));
}

fn via_with(reg: &Registry, e: &mut Engine, layer: &str, structure: &str) -> Reply {
    run(reg, e, "route.via", Params::new().text("layer", layer).text("structure", structure))
}

/// A 4-layer board with the pair D_P / D_N from J1 to J2, the net SIG from J4 to J5, and GND
/// planes on both inner layers.
fn board() -> (Registry, Engine) {
    let mut e = BoardBuilder::new()
        .layers(4)
        .header("J1", 2, 20.0, 40.0)
        .header("J2", 2, 55.0, 57.0)
        .header("J3", 1, 20.0, 70.0)
        .header("J4", 1, 20.0, 20.0)
        .header("J5", 1, 50.0, 20.0)
        .net("D_P", &[("J1", "1"), ("J2", "1")])
        .net("D_N", &[("J1", "2"), ("J2", "2")])
        .net("GND", &[("J3", "1")])
        .net("SIG", &[("J4", "1"), ("J5", "1")])
        .zone("GND", &["In1.Cu"], None)
        .zone("GND", &["In2.Cu"], None)
        .build();
    let reg = registry();
    let settings = "clearance=0.15 width=0.3 via=0.6/0.3 diffwidth=0.2 diffgap=0.25 viagap=0.3 nets=D_P,D_N";
    ok(&reg, &mut e, "netclass.set", Params::new().text("name", "DP").text("settings", settings));
    e.route_image.enabled = false;
    (reg, e)
}

fn net(b: &Board, name: &str) -> NetId {
    b.net(name).unwrap_or_else(|| panic!("net {name}"))
}

fn off(dx: f64, dy: f64) -> Point {
    Point::mm(AT.0 + dx, AT.1 + dy)
}

fn draw_via(b: &Board, name: &str, pos: Point, size: f64, drill: f64) -> Via {
    Via {
        pos,
        size: mm_f64(size),
        drill: mm_f64(drill),
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: net(b, name),
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: new_uuid(),
        drill_info: Default::default(),
    }
}

fn draw_track(b: &Board, name: &str, layer: LayerId, a: Point, c: Point) -> Track {
    Track { geom: TrackGeom::Segment { a, b: c }, width: mm_f64(0.2), layer, net: net(b, name), locked: false, uuid: new_uuid() }
}

/// An anti-pad void in both planes: `copperpour` only.
fn draw_void(x: f64, y: f64) -> Zone {
    let layer = |n: &str| LayerId::from_name(n).expect("layer");
    Zone {
        net: NetId::NONE,
        layers: LayerSet::single(layer("In1.Cu")).union(LayerSet::single(layer("In2.Cu"))),
        name: String::new(),
        priority: 0,
        outline: vec![vec![off(-x, -y), off(x, -y), off(x, y), off(-x, y)]],
        fills: Default::default(),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: Some(Keepout { copperpour: true, ..Default::default() }),
        pad_connection: Default::default(),
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: new_uuid(),
    }
}

/// Define `name` from the drawn items with `via.structure_define`, then take them off the board.
fn define(reg: &Registry, e: &mut Engine, name: &str, vias: Vec<Via>, tracks: Vec<Track>, void: Zone) {
    let uuids: Vec<String> = vias.iter().map(|v| v.uuid.clone()).chain(tracks.iter().map(|t| t.uuid.clone())).chain([void.uuid.clone()]).collect();
    let mut draw: Vec<Op> = vias.iter().cloned().map(Op::AddVia).collect();
    draw.extend(tracks.iter().cloned().map(Op::AddTrack));
    draw.push(Op::Add(ticad_model::item::Item::Zone(void.clone())));
    e.apply(draw).expect("draw the structure");
    ok(reg, e, "via.structure_define", Params::new().text("name", name).text("items", &uuids.join(" ")));
    let mut erase: Vec<Op> = vias.iter().map(|v| Op::RemoveVia { uuid: v.uuid.clone() }).collect();
    erase.extend(tracks.iter().map(|t| Op::RemoveTrack { uuid: t.uuid.clone() }));
    erase.push(Op::Remove(ItemRef::new(ItemKind::Zone, void.uuid)));
    e.apply(erase).expect("erase the drawing");
}

/// A signal via with a return via on each side and a short GND track from one to a third.
fn define_single(reg: &Registry, e: &mut Engine, name: &str) {
    with_uuid_sequence((0x7369_6e67, 0), || {
        let b = e.board().expect("board");
        let vias = vec![
            draw_via(b, "SIG", off(0.0, 0.0), 0.6, 0.3),
            draw_via(b, "GND", off(0.0, -1.2), 0.6, 0.3),
            draw_via(b, "GND", off(0.0, 1.2), 0.6, 0.3),
            draw_via(b, "GND", off(1.0, 1.2), 0.6, 0.3),
        ];
        let tracks = vec![draw_track(b, "GND", LayerId::F_CU, off(0.0, 1.2), off(1.0, 1.2))];
        define(reg, e, name, vias, tracks, draw_void(0.7, 0.7));
    });
}

/// A void of a structure from `lo` to `hi` in the drawn frame, forbidding what `keepout` says.
fn draw_rule_void(lo: (f64, f64), hi: (f64, f64), layers: &[&str], keepout: Keepout) -> Zone {
    let layers = layers.iter().fold(LayerSet::EMPTY, |s, n| s.union(LayerSet::single(LayerId::from_name(n).expect("layer"))));
    let outline = vec![vec![off(lo.0, lo.1), off(hi.0, lo.1), off(hi.0, hi.1), off(lo.0, hi.1)]];
    Zone { layers, outline, keepout: Some(keepout), ..draw_void(0.7, 0.7) }
}

/// A via pair drawn for a pair running to the right, D_P above: a return via on each side, a
/// third one ahead on the D_N side joined by a short track, a stub in each signal via and one
/// void round both.
fn define_pair(reg: &Registry, e: &mut Engine, name: &str) {
    define_pair_with(reg, e, name, || draw_void(0.7, 1.1));
}

/// [`define_pair`] with another void.
fn define_pair_with(reg: &Registry, e: &mut Engine, name: &str, void: impl FnOnce() -> Zone) {
    with_uuid_sequence((0x7061_6972, 0), || {
        let b = e.board().expect("board");
        let vias = vec![
            draw_via(b, "D_P", off(0.0, -0.5), 0.6, 0.3),
            draw_via(b, "D_N", off(0.0, 0.5), 0.6, 0.3),
            draw_via(b, "GND", off(0.0, -1.6), 0.6, 0.3),
            draw_via(b, "GND", off(0.0, 1.6), 0.6, 0.3),
            draw_via(b, "GND", off(1.0, 1.6), 0.6, 0.3),
        ];
        let tracks = vec![
            draw_track(b, "GND", LayerId::F_CU, off(0.0, 1.6), off(1.0, 1.6)),
            draw_track(b, "D_P", LayerId::B_CU, off(0.0, -0.5), off(0.15, -0.5)),
            draw_track(b, "D_N", LayerId::B_CU, off(0.0, 0.5), off(0.15, 0.5)),
        ];
        define(reg, e, name, vias, tracks, void());
    });
}

/// Start the pair and run it east, then south to (34, 50): the structure is turned a quarter.
fn pair_to_the_turn(reg: &Registry, e: &mut Engine) {
    ok(reg, e, "route.pair", Params::new().text("from", "J1.1"));
    go(reg, e, 30.0, 40.0);
    go(reg, e, 34.0, 44.0);
    go(reg, e, 34.0, 50.0);
}

fn finish_pair(reg: &Registry, e: &mut Engine) {
    go(reg, e, 34.0, 53.0);
    go(reg, e, 38.0, 57.0);
    go(reg, e, 45.0, 57.0);
    into_pad(reg, e, "J2.1");
}

/// ticad's DRC finds nothing, apart from the two planes against the void: the filler's corner
/// rounding leaves a few micrometres of fill inside the corners of any "no copper pour" rule area,
/// which ticad reports and KiCad does not (see `assert_kicad_clean`). No fill goes further than
/// that into a void.
fn assert_drc_clean_but_plane_corners(e: &mut Engine) {
    assert_fills_keep_out_of_voids(e.board().expect("board"));
    let keys = e.drc_keys(false).expect("run DRC");
    let bad: Vec<&String> = keys.iter().filter(|k| k.as_str() != "items_not_allowed|zone [GND] ").collect();
    assert!(bad.is_empty(), "{bad:?}");
}

/// No plane fill reaches more than `CORNER` into any "no copper pour" void.
fn assert_fills_keep_out_of_voids(b: &Board) {
    const CORNER: Nm = 10_000;
    let mut checked = 0;
    for void in b.zones.iter().filter(|z| z.keepout.as_ref().is_some_and(|k| k.copperpour)) {
        let ring = &void.outline[0];
        let (x0, x1) = (ring.iter().map(|p| p.x).min().unwrap(), ring.iter().map(|p| p.x).max().unwrap());
        let (y0, y1) = (ring.iter().map(|p| p.y).min().unwrap(), ring.iter().map(|p| p.y).max().unwrap());
        // The voids of these structures are rectangles, turned by quarters.
        assert!(ring.len() == 4 && ring.iter().all(|p| (p.x == x0 || p.x == x1) && (p.y == y0 || p.y == y1)), "{ring:?}");
        let inner = [(x0 + CORNER, y0 + CORNER), (x1 - CORNER, y0 + CORNER), (x1 - CORNER, y1 - CORNER), (x0 + CORNER, y1 - CORNER)];
        let inner = ticad_geom::Prim::Poly { pts: inner.iter().map(|&(x, y)| Point::new(x, y).into()).collect() };
        for fill in b.zones.iter().filter(|z| z.keepout.is_none()).flat_map(|z| z.fills.iter()).filter(|f| void.layers.contains(f.0)) {
            let fill_poly = ticad_geom::Prim::Poly { pts: fill.1.iter().map(|q| (*q).into()).collect() };
            assert!(ticad_geom::gap(&inner, &fill_poly) > 0.0, "a fill on {} goes into the void {ring:?}", b.layer_name(fill.0));
            checked += 1;
        }
    }
    assert!(checked > 0, "no filled plane was checked against a void");
}

/// KiCad's DRC finds no violation on the board and nothing unconnected on `nets`.
fn assert_kicad_clean(e: &mut Engine, tag: &str) {
    if !Command::new("kicad-cli").arg("--version").output().is_ok_and(|o| o.status.success()) {
        eprintln!("kicad-cli not installed: KiCad check of {tag} skipped");
        return;
    }
    let dir = scratch(&format!("kicad_{tag}"));
    let pcb = dir.0.join("board.kicad_pcb");
    let report = dir.0.join("drc.json");
    e.save(Some(&pcb)).expect("save board");
    let out = Command::new("kicad-cli")
        .args(["pcb", "drc", "--severity-error", "--format", "json", "--output"])
        .arg(&report)
        .arg(&pcb)
        .output()
        .expect("run kicad-cli");
    assert!(out.status.success(), "kicad-cli: {}", String::from_utf8_lossy(&out.stderr));
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&report).expect("report")).expect("json");
    for part in ["violations", "unconnected_items"] {
        // Parts built by the testkit are in no library.
        let bad: Vec<&serde_json::Value> = v[part].as_array().into_iter().flatten().filter(|x| !x["type"].as_str().is_some_and(|t| t.starts_with("lib_footprint"))).collect();
        assert!(bad.is_empty(), "{tag}: KiCad {part}: {bad:#?}");
    }
}

fn via_at(b: &Board, x: f64, y: f64) -> &Via {
    let p = Point::mm(x, y);
    b.vias.iter().find(|v| v.pos.dist(p) < 100.0).unwrap_or_else(|| panic!("no via at {x},{y}"))
}

fn has_track(b: &Board, layer: LayerId, name: &str, a: (f64, f64), c: (f64, f64)) -> bool {
    let (a, c, id) = (Point::mm(a.0, a.1), Point::mm(c.0, c.1), net(b, name));
    b.tracks.iter().any(|t| {
        let (p, q) = t.endpoints();
        t.layer == layer && t.net == id && p.dist(a) < 100.0 && q.dist(c) < 100.0
    })
}

/// Whether a plane fill covers `p` on `layer`.
fn filled(b: &Board, layer: &str, p: Point) -> bool {
    let l = LayerId::from_name(layer).expect("layer");
    let at = ticad_geom::Prim::cap(p, p, 0);
    b.zones.iter().filter(|z| z.keepout.is_none()).flat_map(|z| z.fills.iter()).filter(|f| f.0 == l).any(|f| {
        let poly = ticad_geom::Prim::Poly { pts: f.1.iter().map(|q| (*q).into()).collect() };
        ticad_geom::gap(&at, &poly) <= 0.0
    })
}

fn counts(b: &Board) -> [usize; 4] {
    [b.vias.len(), b.tracks.len(), b.zones.len(), b.groups.len()]
}

// req: REQ_RTE_115
#[test]
fn req_rte_115_single_via_structure_with_return_vias_tracks_and_antipads_placed_as_one_unit() {
    let (reg, mut e) = board();
    define_single(&reg, &mut e, "HS_VIA");
    // The pair is routed first, so that the whole board can be checked at the end.
    pair_to_the_turn(&reg, &mut e);
    finish_pair(&reg, &mut e);
    ok(&reg, &mut e, "route.commit", Params::new());
    let before = counts(e.board().unwrap());
    ok(&reg, &mut e, "route.begin", Params::new().text("from", "J4.1"));
    go(&reg, &mut e, 35.0, 20.0);
    let r = via_with(&reg, &mut e, "B.Cu", "HS_VIA");
    assert!(!r.is_error && r.text.starts_with("ACCEPT"), "{}", r.text);
    into_pad(&reg, &mut e, "J5.1");
    ok(&reg, &mut e, "route.commit", Params::new());
    ok(&reg, &mut e, "zone.fill_all", Params::new());

    let b = e.board().unwrap();
    let after = counts(b);
    assert_eq!(after[0], before[0] + 4, "one signal via and three return vias");
    assert_eq!(after[2], before[2] + 1, "one anti-pad void");
    assert_eq!(after[3], before[3] + 1, "one group");
    assert_eq!(via_at(b, 35.0, 20.0).net, net(b, "SIG"));
    for (x, y) in [(35.0, 18.8), (35.0, 21.2), (36.0, 21.2)] {
        assert_eq!(via_at(b, x, y).net, net(b, "GND"));
    }
    assert!(has_track(b, LayerId::F_CU, "GND", (35.0, 21.2), (36.0, 21.2)));
    let group = b.groups.iter().last().unwrap();
    assert_eq!(group.members.len(), 6, "4 vias, 1 track, 1 void: {:?}", group.members);
    assert!(!filled(b, "In1.Cu", Point::mm(35.6, 20.6)), "the void keeps the plane out");
    assert!(filled(b, "In1.Cu", Point::mm(36.0, 19.4)), "the plane goes on outside the void");
    assert_drc_clean_but_plane_corners(&mut e);
    assert_kicad_clean(&mut e, "single");
}

// req: REQ_RTE_115
#[test]
fn req_rte_115_via_pair_structure_placed_as_one_unit_on_pair_layer_change() {
    let (reg, mut e) = board();
    define_pair(&reg, &mut e, "HS_PAIR");
    // The single net is routed first, so that the whole board can be checked at the end.
    ok(&reg, &mut e, "route.begin", Params::new().text("from", "J4.1"));
    into_pad(&reg, &mut e, "J5.1");
    ok(&reg, &mut e, "route.commit", Params::new());
    let before = counts(e.board().unwrap());
    pair_to_the_turn(&reg, &mut e);
    let steps = e.pair_route.as_ref().unwrap().pending_len();
    let r = via_with(&reg, &mut e, "B.Cu", "HS_PAIR");
    assert!(!r.is_error && r.text.starts_with("ACCEPT"), "{}", r.text);
    let pair = e.pair_route.as_ref().unwrap();
    assert_eq!((pair.layer(), pair.pending_len()), (LayerId::B_CU, steps + 1), "one step");
    finish_pair(&reg, &mut e);
    ok(&reg, &mut e, "route.commit", Params::new());
    assert_eq!(ticad_engine::unrouted_count(e.board().unwrap()), 0, "both legs arrive");
    ok(&reg, &mut e, "zone.fill_all", Params::new());

    // Running south, the drawing is turned a quarter: D_P (drawn above) is on the +x side, and
    // the via drawn ahead on the D_N side is ahead on the -x side. The legs spread from their
    // lanes (0.225 mm) to the via lanes (0.5 mm), so the structure sits 0.275 mm further on.
    let b = e.board().unwrap();
    let after = counts(b);
    assert_eq!(after[0], before[0] + 5, "a via pair and three return vias");
    assert_eq!(after[2], before[2] + 1, "one anti-pad void");
    assert_eq!(after[3], before[3] + 1, "one group");
    let y = 50.275;
    assert_eq!(via_at(b, 34.5, y).net, net(b, "D_P"));
    assert_eq!(via_at(b, 33.5, y).net, net(b, "D_N"));
    for (x, at) in [(35.6, y), (32.4, y), (32.4, y + 1.0)] {
        assert_eq!(via_at(b, x, at).net, net(b, "GND"), "return via at {x},{at}");
    }
    assert!(has_track(b, LayerId::F_CU, "GND", (32.4, y), (32.4, y + 1.0)), "the GND track turned with it");
    assert!(has_track(b, LayerId::B_CU, "D_P", (34.5, y), (34.5, y + 0.15)), "D_P's stub is on D_P");
    assert!(has_track(b, LayerId::B_CU, "D_N", (33.5, y), (33.5, y + 0.15)), "D_N's stub is on D_N");
    let void = b.zones.iter().find(|z| z.keepout.is_some()).expect("void");
    for c in [(35.1, y - 0.7), (32.9, y - 0.7), (32.9, y + 0.7), (35.1, y + 0.7)] {
        assert!(void.outline[0].iter().any(|p| p.dist(Point::mm(c.0, c.1)) < 100.0), "void corner {c:?} in {:?}", void.outline);
    }
    let group = b.groups.iter().last().unwrap();
    assert_eq!(group.members.len(), 9, "5 vias, 3 tracks, 1 void: {:?}", group.members);
    for layer in ["In1.Cu", "In2.Cu"] {
        assert!(!filled(b, layer, Point::mm(34.0, y + 0.55)), "the void keeps {layer} out from between the vias");
        assert!(filled(b, layer, Point::mm(34.0, y + 2.0)), "the plane of {layer} goes on outside the void");
    }
    assert_drc_clean_but_plane_corners(&mut e);
    assert_kicad_clean(&mut e, "pair");

    // The commit was one undo step and takes the whole structure away (after the fill's step).
    e.undo().expect("undo the fill");
    e.undo().expect("undo the commit");
    assert_eq!(counts(e.board().unwrap()), before);

    // Registry, tl and MCP give the same board.
    let dir = scratch("parity");
    let path = dir.0.join("pair.kicad_pcb");
    let (reg, mut e) = board();
    define_pair(&reg, &mut e, "HS_PAIR");
    e.save(Some(&path)).expect("save board");
    let to = |x: &str, y: &str| Params::new().text("x", x).text("y", y);
    let steps: [(&str, Params, &str); 4] = [
        ("route.pair", Params::new().text("from", "J1.1"), "route.pair J1.1"),
        ("route.to", to("30", "40"), "> 30,40"),
        ("route.via", Params::new().text("layer", "B.Cu").text("structure", "HS_PAIR"), "route.via B.Cu structure=HS_PAIR"),
        ("route.commit", Params::new(), "."),
    ];
    let mut lines: Vec<&str> = Vec::new();
    for (id, params, line) in steps {
        let out = parity_run(&standard_registry, &path, &lines, id, params, |_, _| line.to_owned());
        assert_eq!(out.steps, i64::from(id == "route.commit"), "{id}: only the commit is an undo step");
        lines.push(line);
    }
}

/// The reply refuses, and the pair is as it was before the step.
fn assert_refused(e: &Engine, r: &Reply, steps: usize, pending: [(usize, usize); 2]) {
    assert!(r.is_error && r.text.starts_with("REJECT"), "{}", r.text);
    let pair = e.pair_route.as_ref().unwrap();
    assert_eq!((pair.layer(), pair.pending_len()), (LayerId::F_CU, steps), "{}", r.text);
    for (leg, want) in pair.routes().iter().zip(pending) {
        assert_eq!((leg.tracks.len(), leg.vias.len()), want, "{}", r.text);
        assert!(leg.zones.is_empty() && leg.groups.is_empty(), "{}", r.text);
    }
}

// req: REQ_RTE_115
#[test]
fn req_rte_115_structure_refused_whole_when_one_part_violates() {
    // Another net's track where only the return via drawn ahead would land (32.4, 51.275).
    let blocked = |layer: LayerId| {
        let (reg, mut e) = board();
        define_pair(&reg, &mut e, "HS_PAIR");
        define_single(&reg, &mut e, "HS_VIA");
        pair_to_the_turn(&reg, &mut e);
        let b = e.board().unwrap();
        let obstacle = draw_track(b, "SIG", layer, Point::mm(31.5, 51.6), Point::mm(32.5, 51.6));
        e.apply(vec![Op::AddTrack(obstacle)]).expect("add obstacle");
        let pair = e.pair_route.as_ref().unwrap();
        let steps = pair.pending_len();
        let pending = [0, 1].map(|i| (pair.routes()[i].tracks.len(), pair.routes()[i].vias.len()));
        (reg, e, steps, pending)
    };
    let (reg, mut e, steps, pending) = blocked(LayerId::F_CU);
    let r = via_with(&reg, &mut e, "B.Cu", "HS_PAIR");
    assert_refused(&e, &r, steps, pending);
    assert!(r.text.contains("via structure 'HS_PAIR'") && r.text.contains("SIG"), "{}", r.text);
    // The same place takes a plain via pair: only the structure's part was in the way.
    ok(&reg, &mut e, "route.via", Params::new().text("layer", "B.Cu"));

    // A single-via structure is not a pair structure, and an unknown name places nothing.
    let (reg, mut e, steps, pending) = blocked(LayerId::F_CU);
    let r = via_with(&reg, &mut e, "B.Cu", "HS_VIA");
    assert_refused(&e, &r, steps, pending);
    assert!(r.text.contains("single-via structure"), "{}", r.text);
    let r = via_with(&reg, &mut e, "B.Cu", "NOPE");
    assert_refused(&e, &r, steps, pending);
    assert!(r.text.contains("unknown via structure 'NOPE'"), "{}", r.text);

    // And a pair structure is not placed on one net.
    let (reg, mut e) = board();
    define_pair(&reg, &mut e, "HS_PAIR");
    ok(&reg, &mut e, "route.begin", Params::new().text("from", "J4.1"));
    go(&reg, &mut e, 35.0, 20.0);
    let r = via_with(&reg, &mut e, "B.Cu", "HS_PAIR");
    assert!(r.is_error && r.text.contains("via-pair structure"), "{}", r.text);
    assert!(e.route.as_ref().unwrap().vias.is_empty());
}

// req: REQ_RTE_115
#[test]
fn placed_structure_is_one_group_and_removed_together() {
    let (reg, mut e) = board();
    define_pair(&reg, &mut e, "HS_PAIR");
    let before = counts(e.board().unwrap());
    pair_to_the_turn(&reg, &mut e);

    // Undoing the pending step takes the whole structure back.
    assert!(!via_with(&reg, &mut e, "B.Cu", "HS_PAIR").is_error);
    ok(&reg, &mut e, "route.undo", Params::new());
    let pair = e.pair_route.as_ref().unwrap();
    assert_eq!(pair.layer(), LayerId::F_CU);
    assert!(pair.routes().iter().all(|r| r.vias.is_empty() && r.zones.is_empty() && r.groups.is_empty()));
    assert!(pair.routes().iter().all(|r| r.tracks.iter().all(|t| t.layer == LayerId::F_CU && t.net == r.net)));

    // Two structures in one route, down and up again, are two groups.
    assert!(!via_with(&reg, &mut e, "B.Cu", "HS_PAIR").is_error);
    go(&reg, &mut e, 34.0, 55.0);
    let r = via_with(&reg, &mut e, "F.Cu", "HS_PAIR");
    assert!(!r.is_error, "{}", r.text);
    ok(&reg, &mut e, "route.commit", Params::new());
    let b = e.board().unwrap();
    let both = counts(b);
    assert_eq!((both[0], both[2], both[3]), (before[0] + 10, before[2] + 2, before[3] + 2));
    let first = b.groups[before[3]].clone();
    let second = b.groups[before[3] + 1].clone();
    assert_ne!(first.name, second.name);
    assert_eq!((first.members.len(), second.members.len()), (9, 9));

    // Deleting one return via of the first removes all of it and none of the second.
    let ret = via_at(b, 35.6, 50.275).pos;
    let mm = |v: Nm| (v as f64 / 1e6).to_string();
    ok(&reg, &mut e, "edit.delete_at", Params::new().text("x", &mm(ret.x)).text("y", &mm(ret.y)));
    let b = e.board().unwrap();
    let left = counts(b);
    assert_eq!((left[0], left[2], left[3]), (before[0] + 5, before[2] + 1, before[3] + 1));
    assert_eq!(both[1] - left[1], 3, "the structure's three tracks went, the routed legs stayed");
    let gone = |m: &String| b.vias.by_uuid(m).is_none() && b.tracks.by_uuid(m).is_none() && b.zones.by_uuid(m).is_none();
    assert!(first.members.iter().all(gone));
    assert!(!second.members.iter().any(gone));
    assert!(b.groups.iter().any(|g| g.uuid == second.uuid) && b.groups.iter().all(|g| g.uuid != first.uuid));
}

/// The step is refused for the pending void, and the pair stays on `B.Cu` as it was.
fn assert_void_refused(e: &Engine, r: &Reply, steps: usize, what: &str) {
    assert!(r.is_error && r.text.starts_with("REJECT"), "{}", r.text);
    assert!(r.text.contains("pending rule area") && r.text.contains(what), "{}", r.text);
    let pair = e.pair_route.as_ref().unwrap();
    assert_eq!((pair.layer(), pair.pending_len()), (LayerId::B_CU, steps), "{}", r.text);
}

// req: REQ_RTE_115
#[test]
fn req_rte_115_structure_voids_hold_for_the_next_via_pair_on_either_leg() {
    let vias = Keepout { vias: true, ..Default::default() };
    let tracks = Keepout { tracks: true, ..Default::default() };
    // Beside the next via pair, on D_P's side (drawn above, negative y) and on D_N's. The first
    // void is where that leg's via lands; the second is outside the coupled lanes, where only the
    // spread to the vias goes.
    for side in [-1.0, 1.0] {
        for (near, layers, keepout, what) in
            [(0.25, &["In1.Cu", "In2.Cu"][..], vias.clone(), "no vias allowed"), (0.4, &["B.Cu"][..], tracks.clone(), "no tracks allowed")]
        {
            let (reg, mut e) = board();
            define_pair_with(&reg, &mut e, "HS_PAIR", || {
                let (a, c): (f64, f64) = (side * near, side * 0.8);
                draw_rule_void((2.7, a.min(c)), (3.3, a.max(c)), layers, keepout)
            });
            pair_to_the_turn(&reg, &mut e);
            let r = via_with(&reg, &mut e, "B.Cu", "HS_PAIR");
            assert!(!r.is_error, "{}", r.text);
            go(&reg, &mut e, 34.0, 53.0);
            let steps = e.pair_route.as_ref().unwrap().pending_len();
            let r = run(&reg, &mut e, "route.via", Params::new().text("layer", "F.Cu"));
            assert_void_refused(&e, &r, steps, what);
        }
    }
}

// req: REQ_RTE_115
#[test]
fn req_rte_115_structure_voids_hold_for_the_fan_in_of_either_leg() {
    for pad in ["J2.1", "J2.2"] {
        let (reg, mut e) = board();
        let b = e.board().unwrap();
        let (f, p) = b.find_pad(pad).expect("pad");
        let at = b.footprints[f].pads[p].pos;
        // The structure lands at (34, 50.275) turned a quarter: the drawn point that falls on the pad.
        let (x, y) = (at.y as f64 / 1e6 - 50.275, 34.0 - at.x as f64 / 1e6);
        define_pair_with(&reg, &mut e, "HS_PAIR", || {
            draw_rule_void((x - 0.6, y - 0.6), (x + 0.6, y + 0.6), &["B.Cu"], Keepout { tracks: true, ..Default::default() })
        });
        pair_to_the_turn(&reg, &mut e);
        let r = via_with(&reg, &mut e, "B.Cu", "HS_PAIR");
        assert!(!r.is_error, "{}", r.text);
        go(&reg, &mut e, 34.0, 53.0);
        go(&reg, &mut e, 38.0, 57.0);
        go(&reg, &mut e, 45.0, 57.0);
        let steps = e.pair_route.as_ref().unwrap().pending_len();
        let r = run(&reg, &mut e, "route.to", Params::new().text("pad", "J2.1"));
        assert_void_refused(&e, &r, steps, "no tracks allowed");
    }
}
