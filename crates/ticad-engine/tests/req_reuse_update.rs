//! Acceptance tests for updating replicated instances (T3.138, REQ_BRD_170).

use std::path::PathBuf;
use ticad_core::Op;
use ticad_engine::reuse::replicate::{replicate_placement, ReplicationRequest, ReplicationSource};
use ticad_engine::reuse::replicate_routing::RoutingRequest;
use ticad_engine::reuse::update::{status, update, Update, UpdateRequest};
use ticad_engine::Engine;
use ticad_model::board::{Board, TrackGeom};
use ticad_model::layer::LayerId;
use ticad_model::units::{mm_f64, Point};
use ticad_model::Item;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_req_reuse_update_{}_{tag}", std::process::id()));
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

fn board(e: &Engine) -> &Board {
    e.board().expect("board")
}

fn text_of(e: &Engine) -> String {
    e.s().expect("session").to_kicad_string()
}

fn segment(a: Point, b: Point, layer: LayerId) -> String {
    let ends = if (a.x, a.y) <= (b.x, b.y) { (a, b) } else { (b, a) };
    format!("track {} {},{} {},{}", layer.name(), ends.0.x, ends.0.y, ends.1.x, ends.1.y)
}

/// The tracks of net `name`, each as text that does not depend on its uuid.
fn tracks(b: &Board, name: &str) -> Vec<String> {
    let id = b.net(name).unwrap_or_else(|| panic!("no net {name}"));
    let mut out: Vec<String> = b
        .tracks
        .iter()
        .filter(|t| t.net == id)
        .map(|t| {
            let TrackGeom::Segment { a, b } = t.geom else { panic!("only segments here") };
            segment(a, b, t.layer)
        })
        .collect();
    out.sort();
    out
}

fn at(e: &Engine, reference: &str) -> Point {
    board(e).footprint(reference).expect("footprint").pos
}

fn pad_nets(b: &Board) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for f in b.footprints.iter() {
        for p in &f.pads {
            out.push((f.reference.clone(), p.number.clone(), b.net_name(p.net).to_owned()));
        }
    }
    out.sort();
    out
}

/// Sheet A is the routed reference channel; B is A moved 40 mm; C is A on the other side, 80 mm
/// away.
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
    }
    p.track("MID_A", (20.8, 20.0), (22.8, 22.0), "F.Cu");
    p.track("MID_A", (22.8, 22.0), (25.2, 20.0), "F.Cu");
    p
}

/// The point of channel A at (`x`, `y`) in channel B and in channel C.
fn in_b(x: f64, y: f64) -> Point {
    pt(x + 40.0, y)
}

fn in_c(x: f64, y: f64) -> Point {
    pt(x + 80.0, 40.0 - y)
}

fn channel_request(anchor: &str) -> ReplicationRequest<'_> {
    ReplicationRequest { source: ReplicationSource::Sheet("/A/"), anchor, targets: None, map: "" }
}

/// The channels with A's placement and routing replicated to B and C.
fn replicated(tag: &str) -> (TempDir, Engine) {
    let (dir, mut e) = channels().open(tag);
    let done = e.replicate_routing(&RoutingRequest { channels: channel_request("U1"), replace: false }).expect("replicate");
    assert!(done.partial.is_empty(), "{}", done.text);
    (dir, e)
}

/// Moves R1 of the source 2 mm down and reroutes it.
fn change_source(e: &mut Engine) {
    let b = board(e);
    let id = b.net("MID_A").expect("net");
    let mut ops: Vec<Op> =
        b.tracks.iter().filter(|t| t.net == id).map(|t| Op::RemoveTrack { uuid: t.uuid.clone() }).collect();
    let mut track = b.tracks.iter().find(|t| t.net == id).expect("track").clone();
    track.geom = TrackGeom::Segment { a: pt(20.8, 20.0), b: pt(25.2, 22.0) };
    track.uuid = "00000000-0000-4000-8000-0000000000aa".into();
    ops.push(Op::PlaceFootprint { reference: "R1".into(), pos: pt(26.0, 22.0), angle: 0.0 });
    ops.push(Op::Add(Item::Track(track)));
    e.apply(ops).expect("change the source");
}

fn run(e: &mut Engine, source: &str, force: bool) -> Update {
    let out = update(&e.snapshot().expect("snapshot"), &UpdateRequest { source, force }).expect("update");
    if !out.ops.is_empty() {
        e.apply(out.ops.clone()).expect("apply the update");
    }
    out
}

fn status_of(e: &Engine) -> ticad_engine::reuse::update::Status {
    status(&e.snapshot().expect("snapshot"))
}

fn new_route(to: fn(f64, f64) -> Point, layer: LayerId) -> [String; 1] {
    [segment(to(20.8, 20.0), to(25.2, 22.0), layer)]
}

// req: REQ_BRD_170
#[test]
fn req_brd_170_instances_follow_source_change() {
    let (dir, mut e) = replicated("follow");
    change_source(&mut e);
    let before = text_of(&e);

    let done = run(&mut e, "", false);
    assert_eq!(done.updated.len(), 2, "{}", done.text);
    assert!(done.local_edits.is_empty(), "{}", done.text);
    let check = |e: &Engine| {
        assert_eq!(at(e, "R11"), in_b(26.0, 22.0));
        assert_eq!(at(e, "R21"), in_c(26.0, 22.0));
        assert_eq!(at(e, "U11"), pt(60.0, 20.0), "the anchor stays");
        assert_eq!(tracks(board(e), "MID_B"), new_route(in_b, LayerId::F_CU));
        assert_eq!(tracks(board(e), "MID_C"), new_route(in_c, LayerId::B_CU));
        assert_eq!(tracks(board(e), "MID_A").len(), 1);
        assert!(status_of(e).out_of_date.is_empty(), "{}", status_of(e).text);
    };
    check(&e);
    assert!(run(&mut e, "", false).ops.is_empty(), "a second update changes nothing");

    // The record is in the file and reads back.
    let path = dir.0.join("saved.kicad_pcb");
    std::fs::write(&path, text_of(&e)).expect("write");
    let mut reloaded = Engine::new();
    reloaded.open(&path).expect("reload");
    assert_eq!(status_of(&reloaded).instances, 2);
    check(&reloaded);
    assert!(run(&mut reloaded, "", false).ops.is_empty());

    // All instances are one undo step.
    e.undo().expect("undo");
    assert_eq!(text_of(&e), before);
}

// req: REQ_BRD_170
#[test]
fn req_brd_170_each_instance_keeps_its_nets() {
    let (_dir, mut e) = replicated("nets");
    let nets = pad_nets(board(&e));
    change_source(&mut e);
    let done = run(&mut e, "/A/", false);
    assert_eq!(done.updated.len(), 2, "{}", done.text);

    assert_eq!(pad_nets(board(&e)), nets);
    assert_eq!(tracks(board(&e), "MID_B"), new_route(in_b, LayerId::F_CU));
    assert_eq!(tracks(board(&e), "MID_C"), new_route(in_c, LayerId::B_CU));
    assert_eq!(board(&e).tracks.len(), 3, "no copper is left on another net");
}

// req: REQ_BRD_170
#[test]
fn req_brd_170_out_of_date_instances_listed() {
    let (_dir, mut e) = replicated("status");
    let fresh = status_of(&e);
    assert_eq!((fresh.instances, fresh.out_of_date.len()), (2, 0), "{}", fresh.text);

    // Each instance is a group that holds its components and copper.
    let b = board(&e);
    assert_eq!(b.groups.len(), 2);
    for reference in ["U11", "R11"] {
        let uuid = &b.footprint(reference).expect("footprint").uuid;
        assert!(b.group_of_uuid(uuid).is_some(), "{reference}");
    }

    change_source(&mut e);
    let stale = status_of(&e);
    assert_eq!(stale.out_of_date.len(), 2, "{}", stale.text);
    for name in &stale.out_of_date {
        assert!(stale.text.contains(name.as_str()), "{}", stale.text);
    }
    assert!(stale.text.contains("U11") && stale.text.contains("U21"), "{}", stale.text);

    // A source that no instance follows is refused.
    let unknown = update(&e.snapshot().expect("snapshot"), &UpdateRequest { source: "/Z/", force: false });
    assert!(unknown.is_err());

    run(&mut e, "U1", false);
    assert!(status_of(&e).out_of_date.is_empty(), "{}", status_of(&e).text);

    // Without its group, a set of components is no longer an instance.
    let group = board(&e).groups.iter().next().expect("group").uuid.clone();
    let gone = ticad_core::ops::ItemRef::new(ticad_model::item::ItemKind::Group, group);
    e.apply(vec![Op::Remove(gone)]).expect("dissolve");
    assert_eq!(status_of(&e).instances, 1);
}

// req: REQ_BRD_170
#[test]
fn req_brd_170_local_edits_listed_before_replacement() {
    let (_dir, mut e) = replicated("edits");
    // Local edits in B: a part moved, a copied track removed and one added.
    let b = board(&e);
    let id = b.net("MID_B").expect("net");
    let copied = b.tracks.iter().find(|t| t.net == id).expect("track").clone();
    let mut own = copied.clone();
    own.geom = TrackGeom::Segment { a: pt(60.8, 20.0), b: pt(60.8, 18.0) };
    own.uuid = "00000000-0000-4000-8000-0000000000bb".into();
    let ops = vec![
        Op::PlaceFootprint { reference: "R11".into(), pos: pt(66.0, 17.0), angle: 90.0 },
        Op::RemoveTrack { uuid: copied.uuid.clone() },
        Op::Add(Item::Track(own.clone())),
    ];
    e.apply(ops).expect("edit B");
    assert!(status_of(&e).out_of_date.is_empty(), "local edits do not make an instance out of date");
    change_source(&mut e);
    let before = text_of(&e);

    let listed = run(&mut e, "", false);
    assert!(listed.ops.is_empty() && listed.updated.is_empty(), "{}", listed.text);
    assert_eq!(text_of(&e), before, "nothing is replaced before it is listed");
    let edits = listed.local_edits.join("\n");
    assert!(edits.contains("R11"), "{edits}");
    assert!(edits.contains("removed") && edits.contains("added"), "{edits}");
    assert!(!edits.contains("R21"), "C has no local edits: {edits}");
    assert!(listed.text.contains("force=true") && listed.text.contains("R11"), "{}", listed.text);

    let forced = run(&mut e, "", true);
    assert_eq!(forced.updated.len(), 2, "{}", forced.text);
    assert_eq!(at(&e, "R11"), in_b(26.0, 22.0));
    assert_eq!(tracks(board(&e), "MID_B"), new_route(in_b, LayerId::F_CU));
    assert!(status_of(&e).out_of_date.is_empty());
}

/// An instance moved as a whole is neither edited nor out of date; a locked component is left
/// and the instance stays listed. Infrastructure.
#[test]
fn reuse_update_moved_instance_and_locked_component() {
    let (_dir, mut e) = replicated("moved");
    let b = board(&e);
    let id = b.net("MID_B").expect("net");
    let shift = Point::new(mm_f64(0.0), mm_f64(10.0));
    let mut ops: Vec<Op> = ["U11", "R11"]
        .iter()
        .map(|r| {
            let f = b.footprint(r).expect("footprint");
            Op::PlaceFootprint { reference: (*r).into(), pos: f.pos + shift, angle: f.angle }
        })
        .collect();
    for t in b.tracks.iter().filter(|t| t.net == id) {
        let mut moved = t.clone();
        let TrackGeom::Segment { a, b } = t.geom else { panic!("only segments here") };
        moved.geom = TrackGeom::Segment { a: a + shift, b: b + shift };
        ops.push(Op::Replace(Item::Track(moved)));
    }
    let mut locked = b.footprint("R21").expect("footprint").clone();
    locked.locked = true;
    ops.push(Op::Replace(Item::Footprint(locked)));
    e.apply(ops).expect("move B and lock R21");
    change_source(&mut e);

    let done = run(&mut e, "", false);
    assert!(done.local_edits.is_empty(), "{}", done.text);
    assert_eq!(at(&e, "R11"), in_b(26.0, 32.0));
    assert_eq!(at(&e, "R21"), in_c(26.0, 20.0), "locked");
    assert!(done.text.contains("R21"), "{}", done.text);
    assert_eq!(status_of(&e).out_of_date.len(), 1, "{}", status_of(&e).text);
}

/// Placement replication alone records the instances, and their routing is left alone.
/// Infrastructure.
#[test]
fn reuse_update_placement_only_instances() {
    let (_dir, mut e) = channels().open("placement");
    let placed = replicate_placement(&e.snapshot().expect("snapshot"), &channel_request("U1")).expect("place");
    e.apply(placed.ops).expect("apply");
    assert_eq!(status_of(&e).instances, 2);
    change_source(&mut e);
    let done = run(&mut e, "", false);
    assert_eq!(done.updated.len(), 2, "{}", done.text);
    assert_eq!(at(&e, "R11"), in_b(26.0, 22.0));
    assert!(tracks(board(&e), "MID_B").is_empty());
}
