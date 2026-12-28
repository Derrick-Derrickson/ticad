//! Acceptance tests for multi-channel routing replication (T3.082, REQ_BRD_168, REQ_RTE_094).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use ticad_core::lock::describe_item;
use ticad_core::mech_owner::set_owned_op;
use ticad_core::ops::ItemRef;
use ticad_core::Op;
use ticad_engine::reuse::replicate::{replicate_placement, ReplicationRequest, ReplicationSource};
use ticad_engine::reuse::replicate_routing::{replicate_routing, RoutingReplication, RoutingRequest};
use ticad_engine::{ratsnest_nets, Engine};
use ticad_model::board::{Board, NetId, TrackGeom, Zone};
use ticad_model::item::ItemKind;
use ticad_model::layer::LayerId;
use ticad_model::units::{mm_f64, Point};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_req_replicate_routing_{}_{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Builds a synthetic board: two-pad parts, tracks, vias and zones, with nets by name.
#[derive(Default)]
struct Pcb {
    nets: Vec<String>,
    body: String,
    items: usize,
}

impl Pcb {
    fn net(&mut self, name: &str) -> usize {
        if name.is_empty() {
            return 0;
        }
        match self.nets.iter().position(|n| n == name) {
            Some(at) => at + 1,
            None => {
                self.nets.push(name.to_owned());
                self.nets.len()
            }
        }
    }

    fn uuid(&mut self) -> String {
        self.items += 1;
        format!("00000000-0000-0000-0000-{:012}", self.items)
    }

    /// A part with pads 1 and 2 at -0.8 and +0.8 mm. `sheet` is empty on a flat board.
    fn part(&mut self, reference: &str, lib: &str, sheet: &str, at: (f64, f64), back: bool, nets: [&str; 2]) {
        let (cu, silk) = if back { ("B.Cu", "B.SilkS") } else { ("F.Cu", "F.SilkS") };
        let uuid = self.uuid();
        let mut s = format!(
            "(footprint \"l:{lib}\" (layer \"{cu}\") (uuid \"{uuid}\") (at {} {})\n\
             (property \"Reference\" \"{reference}\" (at 0 -2) (layer \"{silk}\") (effects (font (size 1 1) (thickness 0.15))))\n",
            at.0, at.1
        );
        if !sheet.is_empty() {
            s += &format!("(path \"/sheet-{sheet}/sym-{lib}\") (sheetname \"/{sheet}/\")\n");
        }
        for (n, net) in nets.iter().enumerate() {
            let id = self.net(net);
            let x = if n == 0 { -0.8 } else { 0.8 };
            let pad = self.uuid();
            s += &format!(
                "(pad \"{}\" smd rect (at {x} 0) (size 0.8 0.9) (layers \"{cu}\") (net {id} \"{net}\") (uuid \"{pad}\"))\n",
                n + 1
            );
        }
        self.body += &s;
        self.body += ")\n";
    }

    fn track(&mut self, net: &str, a: (f64, f64), b: (f64, f64), layer: &str) {
        let (id, uuid) = (self.net(net), self.uuid());
        self.body += &format!(
            "(segment (start {} {}) (end {} {}) (width 0.25) (layer \"{layer}\") (net {id}) (uuid \"{uuid}\"))\n",
            a.0, a.1, b.0, b.1
        );
    }

    fn via(&mut self, net: &str, at: (f64, f64)) {
        let (id, uuid) = (self.net(net), self.uuid());
        self.body += &format!(
            "(via (at {} {}) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net {id}) (uuid \"{uuid}\"))\n",
            at.0, at.1
        );
    }

    /// A rectangular zone from corner to corner; one without a net is a rule area, not copper.
    fn zone(&mut self, net: &str, name: &str, priority: u32, layer: &str, [min, max]: [(f64, f64); 2]) {
        let (id, uuid) = (self.net(net), self.uuid());
        let keepout = if net.is_empty() {
            "(keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed))"
        } else {
            ""
        };
        let name = if name.is_empty() { String::new() } else { format!("(name \"{name}\")") };
        self.body += &format!(
            "(zone (net {id}) (net_name \"{net}\") (layer \"{layer}\") (uuid \"{uuid}\") {name} (hatch edge 0.5) (priority {priority})\n\
             (connect_pads (clearance 0.2)) (min_thickness 0.2) {keepout} (fill (thermal_gap 0.3) (thermal_bridge_width 0.3))\n\
             (polygon (pts (xy {0} {1}) (xy {2} {1}) (xy {2} {3}) (xy {0} {3}))))\n",
            min.0, min.1, max.0, max.1
        );
    }

    fn open(self, tag: &str) -> (TempDir, Engine) {
        let decl: String = self.nets.iter().enumerate().map(|(i, n)| format!("(net {} \"{n}\")\n", i + 1)).collect();
        let text = format!(
            "(kicad_pcb (version 20241229) (generator \"ticad\")\n\
             (layers (0 \"F.Cu\" signal) (31 \"B.Cu\" signal) (36 \"B.SilkS\" user) (37 \"F.SilkS\" user))\n\
             (net 0 \"\")\n{decl}{})\n",
            self.body
        );
        let dir = TempDir::new(tag);
        let path = dir.0.join("board.kicad_pcb");
        std::fs::write(&path, text).expect("write board");
        let mut e = Engine::new();
        e.open(&path).expect("open board");
        (dir, e)
    }
}

fn pt(x: f64, y: f64) -> Point {
    Point::new(mm_f64(x), mm_f64(y))
}

fn request<'a>(source: ReplicationSource<'a>, anchor: &'a str, targets: Option<&'a str>, replace: bool) -> RoutingRequest<'a> {
    RoutingRequest { channels: ReplicationRequest { source, anchor, targets, map: "" }, replace }
}

fn plan(e: &Engine, request: &RoutingRequest) -> RoutingReplication {
    replicate_routing(&e.snapshot().expect("snapshot"), request).expect("plan")
}

fn run(e: &mut Engine, request: &RoutingRequest) -> RoutingReplication {
    e.replicate_routing(request).expect("replicate routing")
}

fn text_of(e: &Engine) -> String {
    e.s().expect("session").to_kicad_string()
}

fn board(e: &Engine) -> &Board {
    e.board().expect("board")
}

/// The tracks and vias of net `name`, each as text that does not depend on its uuid or on the
/// direction of a segment.
fn copper(b: &Board, name: &str) -> Vec<String> {
    let id = b.net(name).unwrap_or_else(|| panic!("no net {name}"));
    let mut out = Vec::new();
    for t in b.tracks.iter().filter(|t| t.net == id) {
        let TrackGeom::Segment { a, b: end } = t.geom else { panic!("only segments here") };
        out.push(segment(a, end, t.layer));
    }
    for v in b.vias.iter().filter(|v| v.net == id) {
        out.push(via(v.pos));
    }
    out.sort();
    out
}

fn segment(a: Point, b: Point, layer: LayerId) -> String {
    let ends = if (a.x, a.y) <= (b.x, b.y) { (a, b) } else { (b, a) };
    format!("track {} {},{} {},{}", layer.name(), ends.0.x, ends.0.y, ends.1.x, ends.1.y)
}

fn via(at: Point) -> String {
    format!("via {},{}", at.x, at.y)
}

fn zones<'a>(b: &'a Board, name: &str) -> Vec<&'a Zone> {
    let id = b.net(name).unwrap_or_else(|| panic!("no net {name}"));
    b.zones.iter().filter(|z| z.net == id && z.keepout.is_none()).collect()
}

fn corners(z: &Zone) -> BTreeSet<(i64, i64)> {
    z.outline[0].iter().map(|p| (p.x, p.y)).collect()
}

fn unrouted(b: &Board, name: &str) -> usize {
    let id = b.net(name).unwrap_or_else(|| panic!("no net {name}"));
    ratsnest_nets(b).into_iter().filter(|n| *n == id).count()
}

/// Sheet A is the routed reference channel; B is A moved 40 mm; C is A on the other side, 80 mm
/// away. `IN_x` and `GND` also reach a connector outside the channels.
fn channels() -> Pcb {
    let mut p = Pcb::default();
    for (sheet, x, back) in [("A", 20.0, false), ("B", 60.0, false), ("C", 100.0, true)] {
        let n = |base: &str| format!("{base}_{sheet}");
        let number = match sheet {
            "A" => "1",
            "B" => "11",
            _ => "21",
        };
        p.part(&format!("U{number}"), "U", sheet, (x, 20.0), back, [&n("IN"), &n("MID")]);
        p.part(&format!("R{number}"), "R", sheet, (x + 6.0, 20.0), back, [&n("MID"), "GND"]);
        p.part(&format!("J{number}"), "J", "", (x, 50.0), false, [&n("IN"), "GND"]);
    }
    // Internal to A.
    p.track("MID_A", (20.8, 20.0), (20.8, 22.0), "F.Cu");
    p.via("MID_A", (20.8, 22.0));
    p.track("MID_A", (20.8, 22.0), (25.2, 22.0), "B.Cu");
    p.via("MID_A", (25.2, 22.0));
    p.track("MID_A", (25.2, 22.0), (25.2, 20.0), "F.Cu");
    p.zone("MID_A", "mid_pour", 1, "F.Cu", [(20.0, 21.0), (26.0, 23.5)]);
    // Boundary nets, inside the region of A.
    p.track("GND", (26.8, 20.0), (27.8, 20.0), "F.Cu");
    p.via("GND", (27.8, 20.0));
    p.track("IN_A", (19.2, 20.0), (18.0, 20.0), "F.Cu");
    p.zone("GND", "gnd_local", 2, "F.Cu", [(26.4, 19.0), (28.4, 21.0)]);
    // Boundary nets that leave the region, a board-wide pour and a rule area: not the channel's.
    p.track("GND", (27.8, 20.0), (45.0, 45.0), "F.Cu");
    p.track("IN_A", (18.0, 20.0), (5.0, 20.0), "F.Cu");
    p.zone("GND", "", 0, "B.Cu", [(0.0, 0.0), (160.0, 60.0)]);
    p.zone("", "keep", 0, "F.Cu", [(19.0, 19.0), (27.0, 21.0)]);
    p
}

/// The point of channel A at (`x`, `y`) in channel B and in channel C.
fn in_b(x: f64, y: f64) -> Point {
    pt(x + 40.0, y)
}

fn in_c(x: f64, y: f64) -> Point {
    pt(x + 80.0, 40.0 - y)
}

// req: REQ_BRD_168
#[test]
fn req_brd_168_tracks_vias_zones_copied_with_remapped_nets() {
    let (dir, mut e) = channels().open("copied");
    let before = text_of(&e);
    let (tracks, vias, all_zones) = (board(&e).tracks.len(), board(&e).vias.len(), board(&e).zones.len());
    let request = request(ReplicationSource::Sheet("/A/"), "U1", None, false);

    let done = run(&mut e, &request);
    assert!(done.partial.is_empty(), "{}", done.text);
    assert_eq!(done.channels, 2, "{}", done.text);
    // The stubs end nowhere, as the source's do; nothing is too close or shorted.
    for kind in ["[clearance", "[shorting_items", "[tracks_crossing"] {
        assert!(!done.text.contains(kind), "{}", done.text);
    }

    let check = |b: &Board| {
        type At = fn(f64, f64) -> Point;
        for (sheet, at, top, bottom) in [
            ("B", in_b as At, LayerId::F_CU, LayerId::B_CU),
            ("C", in_c as At, LayerId::B_CU, LayerId::F_CU),
        ] {
            let mut mid = vec![
                segment(at(20.8, 20.0), at(20.8, 22.0), top),
                via(at(20.8, 22.0)),
                segment(at(20.8, 22.0), at(25.2, 22.0), bottom),
                via(at(25.2, 22.0)),
                segment(at(25.2, 22.0), at(25.2, 20.0), top),
            ];
            mid.sort();
            assert_eq!(copper(b, &format!("MID_{sheet}")), mid, "channel {sheet}");
            assert_eq!(copper(b, &format!("IN_{sheet}")), [segment(at(19.2, 20.0), at(18.0, 20.0), top)]);
            for wanted in [segment(at(26.8, 20.0), at(27.8, 20.0), top), via(at(27.8, 20.0))] {
                assert!(copper(b, "GND").contains(&wanted), "channel {sheet}: GND has no {wanted}");
            }

            let pour = zones(b, &format!("MID_{sheet}"));
            assert_eq!(pour.len(), 1, "channel {sheet}");
            assert!(pour[0].layers.contains(top) && !pour[0].layers.contains(bottom), "channel {sheet}");
            let want: BTreeSet<(i64, i64)> = [(20.0, 21.0), (26.0, 21.0), (26.0, 23.5), (20.0, 23.5)]
                .iter()
                .map(|&(x, y)| (at(x, y).x, at(x, y).y))
                .collect();
            assert_eq!(corners(pour[0]), want, "channel {sheet}");
        }
        // The reference channel and what is outside its region stay; nothing else is added.
        assert_eq!(copper(b, "MID_A").len(), 5);
        assert_eq!(copper(b, "IN_A").len(), 2);
        assert_eq!(copper(b, "GND").len(), 3 + 2 * 2);
        assert_eq!(b.tracks.len(), tracks + 2 * 5);
        assert_eq!(b.vias.len(), vias + 2 * 3);
        assert_eq!(b.zones.len(), all_zones + 2 * 2);

        // Zone names and priorities stay unique.
        let copper_zones: Vec<&Zone> = b.zones.iter().filter(|z| z.keepout.is_none()).collect();
        let names: Vec<&str> = copper_zones.iter().map(|z| z.name.as_str()).filter(|n| !n.is_empty()).collect();
        assert_eq!(names.iter().collect::<BTreeSet<_>>().len(), names.len(), "{names:?}");
        let priorities: Vec<u32> = copper_zones.iter().map(|z| z.priority).collect();
        assert_eq!(priorities.iter().collect::<BTreeSet<_>>().len(), priorities.len(), "{priorities:?}");
        // The copies keep the order of their sources.
        for sheet in ["B", "C"] {
            let pour = zones(b, &format!("MID_{sheet}"))[0].priority;
            let gnd = copper_zones.iter().find(|z| z.name.starts_with("gnd_local") && z.priority > pour);
            assert!(gnd.is_some(), "channel {sheet}: {priorities:?}");
        }
    };
    check(board(&e));

    // What is saved reads back the same.
    let path = dir.0.join("saved.kicad_pcb");
    std::fs::write(&path, text_of(&e)).expect("write");
    check(&ticad_model::read::load(&path).expect("reload").0);

    // Replicating again changes nothing, with or without replace.
    for replace in [false, true] {
        let again = plan(&e, &RoutingRequest { replace, ..request });
        assert!(again.ops.is_empty(), "replace={replace}: {:?}", again.ops);
    }

    // One undo step, and the copies' uuids are the same every time.
    let uuids = |b: &Board| -> BTreeSet<String> {
        let tracks = b.tracks.iter().map(|t| t.uuid.clone());
        tracks.chain(b.vias.iter().map(|v| v.uuid.clone())).chain(b.zones.iter().map(|z| z.uuid.clone())).collect()
    };
    let first = uuids(board(&e));
    assert_eq!(first.len(), board(&e).tracks.len() + board(&e).vias.len() + board(&e).zones.len());
    e.undo().expect("undo");
    assert_eq!(text_of(&e), before);
    run(&mut e, &request);
    assert_eq!(uuids(board(&e)), first);
}

/// Two identical blocks on a flat board, the first routed: a resistor feeding a capacitor.
fn blocks() -> Pcb {
    let mut p = Pcb::default();
    p.part("R1", "R", "", (20.0, 20.0), false, ["", "N1"]);
    p.part("C1", "C", "", (26.0, 20.0), false, ["N1", ""]);
    p.part("R2", "R", "", (60.0, 40.0), false, ["", "N2"]);
    p.part("C2", "C", "", (66.0, 40.0), false, ["N2", ""]);
    p.track("N1", (20.8, 20.0), (22.8, 22.0), "F.Cu");
    p.track("N1", (22.8, 22.0), (23.2, 22.0), "F.Cu");
    p.track("N1", (23.2, 22.0), (25.2, 20.0), "F.Cu");
    p
}

// req: REQ_RTE_094
#[test]
fn req_rte_094_block_routing_reused_on_identical_block() {
    let (_dir, mut e) = blocks().open("block");
    let uuid = |e: &Engine, r: &str| board(e).footprint(r).expect("footprint").uuid.clone();
    let selected = [uuid(&e, "R1"), uuid(&e, "C1")];
    let request = request(ReplicationSource::Items(&selected), "R1", Some("R2,C2"), false);

    // A target that is not placed like the source is refused, and nothing changes.
    let moved = Op::PlaceFootprint { reference: "C2".into(), pos: pt(66.0, 45.0), angle: 0.0 };
    e.apply(vec![moved]).expect("move C2");
    let before = text_of(&e);
    let refused = e.replicate_routing(&request).expect_err("refused").0;
    assert!(refused.contains("C2") && refused.contains("reuse.replicate_placement"), "{refused}");
    assert_eq!(text_of(&e), before);

    // Placement replication puts it right, and then the routing is reused.
    let placement = replicate_placement(&e.snapshot().expect("snapshot"), &request.channels).expect("place");
    e.apply(placement.ops).expect("apply placement");
    assert_eq!(unrouted(board(&e), "N2"), 1);
    let done = run(&mut e, &request);
    assert!(done.partial.is_empty(), "{}", done.text);
    let shifted = |x: f64, y: f64| pt(x + 40.0, y + 20.0);
    let mut want = vec![
        segment(shifted(20.8, 20.0), shifted(22.8, 22.0), LayerId::F_CU),
        segment(shifted(22.8, 22.0), shifted(23.2, 22.0), LayerId::F_CU),
        segment(shifted(23.2, 22.0), shifted(25.2, 20.0), LayerId::F_CU),
    ];
    want.sort();
    assert_eq!(copper(board(&e), "N2"), want);
    assert_eq!(copper(board(&e), "N1").len(), 3);
    assert_eq!(unrouted(board(&e), "N2"), 0);
    assert!(done.text.contains("region DRC: no violations"), "{}", done.text);
}

/// Existing routing on a target's nets is replaced only on request. Infrastructure.
#[test]
fn replicate_routing_replaces_only_on_request() {
    let mut p = channels();
    // Other routing of B: a detour, a locked track, and a track of GND that leaves its region.
    p.track("MID_B", (60.8, 20.0), (60.8, 18.0), "F.Cu");
    p.track("MID_B", (60.8, 18.0), (65.2, 18.0), "F.Cu");
    p.track("GND", (67.8, 20.0), (80.0, 45.0), "F.Cu");
    let (_dir, mut e) = p.open("replace");
    let detour = |e: &Engine| copper(board(e), "MID_B");
    let top = segment(in_b(20.8, 18.0), in_b(25.2, 18.0), LayerId::F_CU);
    let side = segment(in_b(20.8, 20.0), in_b(20.8, 18.0), LayerId::F_CU);
    let gnd_out = segment(pt(67.8, 20.0), pt(80.0, 45.0), LayerId::F_CU);
    let locked = {
        let b = board(&e);
        let id = b.net("MID_B").expect("net");
        let mut t = b.tracks.iter().filter(|t| t.net == id).nth(1).expect("track").clone();
        t.locked = true;
        t
    };
    e.apply(vec![Op::Replace(ticad_model::Item::Track(locked))]).expect("lock");
    let request = request(ReplicationSource::Sheet("A"), "U1", None, false);

    let kept = run(&mut e, &request);
    assert!(kept.text.contains("replace=true"), "{}", kept.text);
    assert_eq!(detour(&e).len(), 5 + 2);
    e.undo().expect("undo");

    let replaced = run(&mut e, &RoutingRequest { replace: true, ..request });
    assert!(replaced.text.contains("; 1 replaced"), "{}", replaced.text);
    assert!(replaced.text.contains("locked"), "{}", replaced.text);
    assert!(!detour(&e).contains(&side), "the unlocked detour is replaced");
    assert!(detour(&e).contains(&top), "the locked track stays");
    assert_eq!(detour(&e).len(), 5 + 1);
    assert!(copper(board(&e), "GND").contains(&gnd_out), "routing outside the region stays");
    assert_eq!(copper(board(&e), "MID_A").len(), 5, "the source is never replaced");
    assert_eq!(copper(board(&e), "IN_A").len(), 2);
}

// req: REQ_LIB_152
#[test]
fn req_lib_152_routing_replication_leaves_mechanically_owned_copper() {
    let mut p = channels();
    // Other routing of B: a detour of two tracks.
    p.track("MID_B", (60.8, 20.0), (60.8, 18.0), "F.Cu");
    p.track("MID_B", (60.8, 18.0), (65.2, 18.0), "F.Cu");
    let (_dir, mut e) = p.open("owned");
    let side = segment(in_b(20.8, 20.0), in_b(20.8, 18.0), LayerId::F_CU);
    let top = segment(in_b(20.8, 18.0), in_b(25.2, 18.0), LayerId::F_CU);
    let owned = {
        let b = board(&e);
        let id = b.net("MID_B").expect("net");
        b.tracks.iter().filter(|t| t.net == id).nth(1).expect("track").clone()
    };
    let item = ItemRef::new(ItemKind::Track, owned.uuid.clone());
    let flag = set_owned_op(board(&e), &[item], true).expect("flag").expect("a change");
    e.apply(vec![flag]).expect("flag");

    let request = request(ReplicationSource::Sheet("A"), "U1", None, true);
    let out = run(&mut e, &request);
    let name = describe_item(board(&e), Some(ItemKind::Track), &owned.uuid);
    assert!(out.text.contains("; 1 replaced"), "{}", out.text);
    assert!(out.text.contains(&format!("mechanically owned and left: {name}")), "{}", out.text);
    assert_eq!(board(&e).tracks.iter().find(|t| t.uuid == owned.uuid), Some(&owned));
    let detour = copper(board(&e), "MID_B");
    assert!(detour.contains(&top) && !detour.contains(&side), "only the other old track is replaced");
    assert_eq!(detour.len(), 5 + 1);
}

/// The multichannel corpus board, copied with its project files.
fn mixer(tag: &str) -> (TempDir, Engine) {
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/multichannel");
    let dir = TempDir::new(tag);
    for name in ["multichannel_mixer.kicad_pcb", "multichannel_mixer.kicad_pro"] {
        let to = dir.0.join(name);
        std::fs::write(&to, std::fs::read(source.join(name)).expect("corpus file")).expect("copy");
    }
    let mut e = Engine::new();
    e.open(&dir.0.join("multichannel_mixer.kicad_pcb")).expect("open");
    (dir, e)
}

/// The nets whose pads are all on the components of one sheet, per sheet.
fn internal_nets(b: &Board) -> BTreeMap<String, BTreeSet<NetId>> {
    let mut sheets: BTreeMap<NetId, BTreeSet<String>> = BTreeMap::new();
    let mut pads: BTreeMap<NetId, usize> = BTreeMap::new();
    for f in b.footprints.iter() {
        for p in f.pads.iter().filter(|p| !p.net.is_none()) {
            sheets.entry(p.net).or_default().insert(f.sheet_path.clone());
            *pads.entry(p.net).or_default() += 1;
        }
    }
    let mut out: BTreeMap<String, BTreeSet<NetId>> = BTreeMap::new();
    for (net, on) in sheets {
        if on.len() == 1 && pads[&net] > 1 {
            out.entry(on.into_iter().next().expect("sheet")).or_default().insert(net);
        }
    }
    out
}

// req: REQ_BRD_168
#[test]
fn req_brd_168_target_connectivity_complete_after_copy() {
    let (_dir, mut e) = mixer("connectivity");
    let internal = internal_nets(board(&e));
    let targets = ["/CH2/", "/CH3/", "/CH4/"];
    let open = |b: &Board, sheet: &str| ratsnest_nets(b).into_iter().filter(|n| internal[sheet].contains(n)).count();
    assert!(internal["/CH1/"].len() > 5, "the reference channel has internal nets");
    assert_eq!(open(board(&e), "/CH1/"), 0, "the reference channel is routed");

    // Unroute every other channel.
    let ripped: BTreeSet<NetId> = targets.iter().flat_map(|s| internal[*s].iter().copied()).collect();
    let b = board(&e);
    let mut ops: Vec<Op> =
        b.tracks.iter().filter(|t| ripped.contains(&t.net)).map(|t| Op::RemoveTrack { uuid: t.uuid.clone() }).collect();
    ops.extend(b.vias.iter().filter(|v| ripped.contains(&v.net)).map(|v| Op::RemoveVia { uuid: v.uuid.clone() }));
    assert!(!ops.is_empty());
    e.apply(ops).expect("rip");
    for sheet in targets {
        assert!(open(board(&e), sheet) > 0, "{sheet} is unrouted");
    }

    let done = run(&mut e, &request(ReplicationSource::Sheet("/CH1/"), "IC2", None, false));
    assert!(done.partial.is_empty(), "{}", done.text);
    assert_eq!(done.channels, 3, "{}", done.text);
    for sheet in targets {
        assert_eq!(open(board(&e), sheet), 0, "{sheet}: {}", done.text);
    }
}

// req: REQ_BRD_168
#[test]
fn req_brd_168_conflicts_reported_by_region_drc() {
    let mut p = channels();
    // A foreign track where the copy of MID's back-side segment goes in channel B.
    p.track("OTHER", (63.0, 21.0), (63.0, 23.0), "B.Cu");
    let (_dir, mut e) = p.open("conflict");
    let request = request(ReplicationSource::Sheet("A"), "U1", None, false);
    let done = run(&mut e, &request);

    // The copper is placed all the same.
    let under = segment(in_b(20.8, 22.0), in_b(25.2, 22.0), LayerId::B_CU);
    assert!(copper(board(&e), "MID_B").contains(&under), "{}", done.text);
    assert_eq!(copper(board(&e), "OTHER").len(), 1);
    assert!(done.text.contains("region DRC: ") && !done.text.contains("no violations"), "{}", done.text);
    assert!(done.text.contains("OTHER") || done.text.contains("tracks_crossing"), "{}", done.text);
    // The violation is in the violation browser's markers too.
    let markers = e.markers().expect("markers");
    let near = ticad_model::units::Rect::from_points(pt(62.0, 21.0), pt(64.0, 23.0));
    assert!(markers.iter().any(|m| m.in_region(&near)), "no marker at the crossing");
}
