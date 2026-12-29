//! Route quality grading (REQ_RUL_199, REQ_RUL_200, T3.113).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use ticad_core::jobs::Jobs;
use ticad_core::Snapshot;
use ticad_edit::Registry;
use ticad_engine::{Engine, Reply};
use ticad_geom::ItemRef;
use ticad_model::Board;
use ticad_signal::analysis::{spawn, Analyses, Analysis, AnalysisResult, Cell, ParamValue, Params};

/// The nets of every test board, by number.
const NETS: [&str; 10] = ["", "STRAIGHT", "DETOUR", "VIAS", "PIECES", "D_P", "D_N", "OPEN", "GND", "BEND"];
const STRAIGHT: usize = 1;
const DETOUR: usize = 2;
const VIAS: usize = 3;
const PIECES: usize = 4;
const D_P: usize = 5;
const D_N: usize = 6;
const OPEN: usize = 7;
const GND: usize = 8;
const BEND: usize = 9;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "ticad-an-quality-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A two-layer board (F.Cu, B.Cu) built from text. Items are numbered in the order added.
#[derive(Default)]
struct Pcb {
    text: String,
    parts: usize,
}

impl Pcb {
    /// A one-pad part at (x, y) on `layer`.
    fn pad_on(mut self, layer: &str, x: f64, y: f64, net: usize) -> Pcb {
        self.parts += 1;
        let n = self.parts;
        self.text += &format!(
            "(footprint \"t:P\" (layer \"{layer}\") (at {x} {y}) (property \"Reference\" \"P{n}\" (at 0 0) (layer \"F.SilkS\"))\n(pad \"1\" smd rect (at 0 0) (size 0.2 0.2) (layers \"{layer}\") (net {net} \"{}\")))\n",
            NETS[net]
        );
        self
    }

    fn pad(self, x: f64, y: f64, net: usize) -> Pcb {
        self.pad_on("F.Cu", x, y, net)
    }

    /// A polyline of tracks on `layer`.
    fn line(mut self, layer: &str, net: usize, points: &[(f64, f64)]) -> Pcb {
        for w in points.windows(2) {
            self.text += &format!(
                "(segment (start {} {}) (end {} {}) (width 0.15) (layer \"{layer}\") (net {net}))\n",
                w[0].0, w[0].1, w[1].0, w[1].1
            );
        }
        self
    }

    fn track(self, net: usize, points: &[(f64, f64)]) -> Pcb {
        self.line("F.Cu", net, points)
    }

    fn via(mut self, x: f64, y: f64, net: usize) -> Pcb {
        self.text += &format!("(via (at {x} {y}) (size 0.3) (drill 0.15) (layers \"F.Cu\" \"B.Cu\") (net {net}))\n");
        self
    }

    /// A filled zone of `net` on `layer` over the whole board.
    fn plane(mut self, layer: &str, net: usize) -> Pcb {
        let pts = "(pts (xy 0 0) (xy 60 0) (xy 60 60) (xy 0 60))";
        self.text += &format!(
            "(zone (net {net}) (net_name \"{}\") (layer \"{layer}\") (hatch edge 0.5) (connect_pads yes (clearance 0.2)) (min_thickness 0.2) (fill yes) (polygon {pts}) (filled_polygon (layer \"{layer}\") {pts}))\n",
            NETS[net]
        );
        self
    }

    fn write(&self, dir: &Path) -> PathBuf {
        let nets: String = NETS.iter().enumerate().map(|(i, n)| format!("  (net {i} \"{n}\")\n")).collect();
        let text = format!(
            "(kicad_pcb (version 20240108) (generator \"pcbnew\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (44 \"Edge.Cuts\" user))\n{nets}{})\n",
            self.text
        );
        let path = dir.join("quality.kicad_pcb");
        std::fs::write(&path, text).unwrap();
        path
    }

    fn load(&self) -> Board {
        let dir = Scratch::new();
        ticad_model::load(self.write(&dir.0)).unwrap().0
    }
}

/// One net per fault, a differential pair with a bump in one leg, and nets that are not routed.
fn faults() -> Pcb {
    Pcb::default()
        // One straight track.
        .pad(10.0, 10.0, STRAIGHT)
        .pad(20.0, 10.0, STRAIGHT)
        .track(STRAIGHT, &[(10.0, 10.0), (20.0, 10.0)])
        // 20 mm of track for 10 mm: a U.
        .pad(10.0, 20.0, DETOUR)
        .pad(20.0, 20.0, DETOUR)
        .track(DETOUR, &[(10.0, 20.0), (10.0, 25.0), (20.0, 25.0), (20.0, 20.0)])
        // Straight, but over to B.Cu and back although both pads are on F.Cu.
        .pad(10.0, 30.0, VIAS)
        .pad(20.0, 30.0, VIAS)
        .track(VIAS, &[(10.0, 30.0), (13.0, 30.0)])
        .via(13.0, 30.0, VIAS)
        .line("B.Cu", VIAS, &[(13.0, 30.0), (17.0, 30.0)])
        .via(17.0, 30.0, VIAS)
        .track(VIAS, &[(17.0, 30.0), (20.0, 30.0)])
        // Straight, in five pieces.
        .pad(10.0, 40.0, PIECES)
        .pad(20.0, 40.0, PIECES)
        .track(PIECES, &[(10.0, 40.0), (12.0, 40.0), (14.0, 40.0), (16.0, 40.0), (18.0, 40.0), (20.0, 40.0)])
        // The negative leg is 0.6 mm longer than the positive one.
        .pad(30.0, 10.0, D_P)
        .pad(40.0, 10.0, D_P)
        .track(D_P, &[(30.0, 10.0), (40.0, 10.0)])
        .pad(30.0, 10.4, D_N)
        .pad(40.0, 10.4, D_N)
        .track(D_N, &[(30.0, 10.4), (34.0, 10.4), (34.0, 10.7), (36.0, 10.7), (36.0, 10.4), (40.0, 10.4)])
        // Unrouted, with a track that joins nothing.
        .pad(30.0, 30.0, OPEN)
        .pad(40.0, 30.0, OPEN)
        .track(OPEN, &[(30.0, 30.0), (33.0, 30.0)])
}

fn analysis() -> Arc<dyn Analysis> {
    Analyses::builtin().get("quality").expect("shipped")
}

fn run_with(board: Board, set: &[(&str, ParamValue)], threads: usize) -> AnalysisResult {
    let analysis = analysis();
    let mut params = Params::defaults(&analysis.params());
    for (name, value) in set {
        assert!(params.0.insert((*name).to_owned(), value.clone()).is_some(), "{name} is not in the schema");
    }
    let snapshot = Arc::new(Snapshot::new(1, Arc::new(board)));
    spawn(&Jobs::new(threads), analysis, snapshot, params)
        .recv()
        .expect("delivered")
        .expect("no panic")
        .expect("not cancelled")
}

fn run(pcb: &Pcb) -> AnalysisResult {
    run_with(pcb.load(), &[], 2)
}

fn column(r: &AnalysisResult, name: &str) -> usize {
    r.columns.iter().position(|c| c.name == name).unwrap_or_else(|| panic!("no column {name}: {:?}", r.columns))
}

/// The cell of column `name` in the row of net `net`.
fn cell<'a>(r: &'a AnalysisResult, net: usize, name: &str) -> &'a Cell {
    let row = r
        .rows
        .iter()
        .find(|row| row.cells[column(r, "net")] == Cell::Text(NETS[net].into()))
        .unwrap_or_else(|| panic!("no row {}: {}", NETS[net], r.to_csv()));
    &row.cells[column(r, name)]
}

fn text(r: &AnalysisResult, net: usize, name: &str) -> String {
    match cell(r, net, name) {
        Cell::Text(t) => t.clone(),
        Cell::Empty => String::new(),
        other => panic!("{} {name}: {other:?}", NETS[net]),
    }
}

fn int(r: &AnalysisResult, net: usize, name: &str) -> i64 {
    match cell(r, net, name) {
        Cell::Int(v) => *v,
        other => panic!("{} {name}: {other:?}\n{}", NETS[net], r.to_csv()),
    }
}

fn num(r: &AnalysisResult, net: usize, name: &str) -> f64 {
    match cell(r, net, name) {
        Cell::Num(v) => *v,
        other => panic!("{} {name}: {other:?}\n{}", NETS[net], r.to_csv()),
    }
}

/// The overall, detour, via, segment and phase grades of `net`.
fn grades(r: &AnalysisResult, net: usize) -> [String; 5] {
    ["grade", "detour grade", "via grade", "segment grade", "phase grade"].map(|c| text(r, net, c))
}

fn nets(r: &AnalysisResult) -> Vec<String> {
    r.rows.iter().map(|row| match &row.cells[0] {
        Cell::Text(t) => t.clone(),
        other => panic!("{other:?}"),
    }).collect()
}

// req: REQ_RUL_199
#[test]
fn req_rul_199_detour_vias_segments_and_phase_graded() {
    let r = run(&faults());
    assert_eq!(nets(&r), ["STRAIGHT", "DETOUR", "VIAS", "PIECES", "D_P", "D_N"], "routed nets only: {}", r.to_csv());

    assert_eq!(grades(&r, STRAIGHT), ["A", "A", "A", "A", ""], "{}", r.to_csv());
    assert_eq!(num(&r, STRAIGHT, "detour"), 1.0);
    assert_eq!((int(&r, STRAIGHT, "segments"), int(&r, STRAIGHT, "segments needed")), (1, 1));

    assert_eq!(num(&r, DETOUR, "detour"), 2.0);
    assert_eq!((int(&r, DETOUR, "segments"), int(&r, DETOUR, "segments needed")), (3, 1));
    assert_eq!(grades(&r, DETOUR), ["D", "D", "A", "D", ""], "{}", r.to_csv());

    // A via splits a run, so it is charged to the vias and not to the segments as well.
    assert_eq!((int(&r, VIAS, "vias"), int(&r, VIAS, "vias needed")), (2, 0));
    assert_eq!(grades(&r, VIAS), ["B", "A", "B", "A", ""], "{}", r.to_csv());

    assert_eq!((int(&r, PIECES, "segments"), int(&r, PIECES, "segments needed")), (5, 1));
    assert_eq!(grades(&r, PIECES), ["E", "A", "A", "E", ""], "the net gets the worst: {}", r.to_csv());

    for net in [D_P, D_N] {
        assert_eq!(num(&r, net, "phase mismatch"), 0.6, "{}", r.to_csv());
        assert_eq!(text(&r, net, "phase grade"), "C");
    }
    assert_eq!(text(&r, D_P, "grade"), "C", "the phase mismatch is its worst measure");
    assert_eq!(cell(&r, STRAIGHT, "phase mismatch"), &Cell::Empty);

    // The thresholds are parameters.
    let lenient = run_with(
        faults().load(),
        &[("via_a", ParamValue::Int(2)), ("detour_a", ParamValue::Num(2.0)), ("phase_a", ParamValue::Length(600_000))],
        2,
    );
    assert_eq!(text(&lenient, VIAS, "grade"), "A");
    assert_eq!(text(&lenient, DETOUR, "detour grade"), "A");
    assert_eq!(text(&lenient, D_P, "grade"), "A");

    let schema = analysis().params();
    assert!(schema.iter().all(|p| !p.doc.is_empty()), "every parameter is documented");
    for name in ["detour_a", "detour_d", "via_a", "via_d", "segment_a", "segment_d", "phase_a", "phase_d", "manhattan"] {
        assert!(schema.iter().any(|p| p.name == name), "{name}");
    }
}

// req: REQ_RUL_199
#[test]
fn req_rul_199_grades_available_as_overlay_values() {
    let board = faults().load();
    let r = run_with(board.clone(), &[], 2);
    let overlay = r.overlay.as_ref().expect("overlay");
    // The unit names the column that holds the letter written on the board.
    assert_eq!(overlay.unit, "grade");
    assert_eq!((overlay.min, overlay.max), (1.0, 5.0));

    let value_of = |item: ItemRef| overlay.values.iter().find(|v| v.0 == item).map(|v| v.1);
    for (net, value) in [(STRAIGHT, 1.0), (DETOUR, 4.0), (VIAS, 2.0), (PIECES, 5.0), (D_P, 3.0)] {
        let id = board.net(NETS[net]).unwrap();
        let tracks = board.tracks.iter().enumerate().filter(|(_, t)| t.net == id).map(|(i, _)| ItemRef::Track(i as u32));
        let vias = board.vias.iter().enumerate().filter(|(_, v)| v.net == id).map(|(i, _)| ItemRef::Via(i as u32));
        let items: Vec<ItemRef> = tracks.chain(vias).collect();
        assert!(items.iter().all(|&i| value_of(i) == Some(value)), "{}: {:?}", NETS[net], overlay.values);
        let row = r.rows.iter().find(|row| row.cells[0] == Cell::Text(NETS[net].into())).unwrap();
        assert_eq!(row.items, items, "a row selects the net's copper");
    }
    let open = board.net(NETS[OPEN]).unwrap();
    let stub = board.tracks.iter().position(|t| t.net == open).unwrap();
    assert_eq!(value_of(ItemRef::Track(stub as u32)), None, "an unrouted net has no grade");
    assert_eq!(overlay.values.len(), r.rows.iter().map(|row| row.items.len()).sum::<usize>());
}

fn line(reg: &Registry, e: &mut Engine, text: &str) -> Reply {
    let (id, params) = ticad_edit::tl::parse_line(reg, text).expect("parses").expect("a command");
    reg.invoke(e, &id, params)
}

// req: REQ_RUL_200
#[test]
fn req_rul_200_export_writes_findings_file_csv_and_json() {
    let dir = Scratch::new();
    let board = faults().write(&dir.0);
    let reg = ticad_edit::commands::registry();
    let mut e = Engine::new();
    e.open(&board).unwrap();
    let r = line(&reg, &mut e, "analysis.run quality");
    assert!(!r.is_error, "{}", r.text);

    let csv = dir.0.join("quality.csv");
    let r = line(&reg, &mut e, &format!("analysis.export quality {}", csv.display()));
    assert!(!r.is_error, "{}", r.text);
    let csv = std::fs::read_to_string(&csv).unwrap();
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(
        lines[0],
        "net,grade,detour,detour grade,vias,vias needed,via grade,segments,segments needed,segment grade,phase mismatch (mm),phase grade"
    );
    assert_eq!(lines.len(), 7, "{csv}");
    assert_eq!(lines[1], "STRAIGHT,A,1,A,0,0,A,1,1,A,,");
    assert_eq!(lines[2], "DETOUR,D,2,D,0,0,A,3,1,D,,");

    let json = dir.0.join("quality.json");
    let r = line(&reg, &mut e, &format!("analysis.export quality {}", json.display()));
    assert!(!r.is_error, "{}", r.text);
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&json).unwrap()).unwrap();
    assert_eq!(v["analysis"], "quality");
    let columns: Vec<&str> = v["columns"].as_array().unwrap().iter().map(|c| c["name"].as_str().unwrap()).collect();
    assert_eq!(columns.join(","), lines[0].replace(" (mm)", ""));
    assert_eq!(v["rows"].as_array().unwrap().len(), 6);
    assert_eq!(v["rows"][0], serde_json::json!(["STRAIGHT", "A", 1.0, "A", 0, 0, "A", 1, 1, "A", null, null]));
}

#[test]
fn quality_needed_vias_layer_changes_and_own_pour() {
    // Pads on opposite sides need one via.
    let across = Pcb::default()
        .pad(10.0, 10.0, STRAIGHT)
        .pad_on("B.Cu", 20.0, 10.0, STRAIGHT)
        .track(STRAIGHT, &[(10.0, 10.0), (15.0, 10.0)])
        .via(15.0, 10.0, STRAIGHT)
        .line("B.Cu", STRAIGHT, &[(15.0, 10.0), (20.0, 10.0)]);
    let r = run(&across);
    assert_eq!((int(&r, STRAIGHT, "vias"), int(&r, STRAIGHT, "vias needed")), (1, 1));
    assert_eq!(grades(&r, STRAIGHT), ["A", "A", "A", "A", ""], "{}", r.to_csv());

    // A via into the net's own pour is a connection to the plane, not an excess via.
    let gnd = || {
        Pcb::default()
            .pad(10.0, 10.0, GND)
            .pad(14.0, 10.0, GND)
            .track(GND, &[(10.0, 10.0), (12.0, 10.0), (14.0, 10.0)])
            .track(GND, &[(12.0, 10.0), (12.0, 11.0)])
            .via(12.0, 11.0, GND)
    };
    let without = run(&gnd());
    assert_eq!((int(&without, GND, "vias"), int(&without, GND, "vias needed")), (1, 0));
    let with = run(&gnd().plane("B.Cu", GND));
    assert_eq!((int(&with, GND, "vias"), int(&with, GND, "vias needed")), (1, 1), "{}", with.to_csv());

    // Pads joined by the pour alone are not routed.
    let poured = Pcb::default().pad(10.0, 10.0, GND).pad(14.0, 10.0, GND).plane("F.Cu", GND);
    assert!(run(&poured).rows.is_empty());
}

#[test]
fn quality_reference_distance_octilinear_or_manhattan() {
    // A 45 degree run and a straight one: the shortest octilinear route.
    let pcb = Pcb::default()
        .pad(10.0, 10.0, BEND)
        .pad(16.0, 14.0, BEND)
        .track(BEND, &[(10.0, 10.0), (14.0, 14.0), (16.0, 14.0)]);
    let r = run(&pcb);
    assert_eq!(num(&r, BEND, "detour"), 1.0);
    assert_eq!(grades(&r, BEND), ["A", "A", "A", "A", ""], "{}", r.to_csv());
    let manhattan = run_with(pcb.load(), &[("manhattan", ParamValue::Bool(true))], 2);
    assert_eq!(num(&manhattan, BEND, "detour"), 0.766, "7.657 mm over 10 mm");

    // A branch to a third pad is measured against the tree, not against each pair from the end.
    let tree = Pcb::default()
        .pad(10.0, 10.0, STRAIGHT)
        .pad(20.0, 10.0, STRAIGHT)
        .pad(30.0, 10.0, STRAIGHT)
        .track(STRAIGHT, &[(10.0, 10.0), (20.0, 10.0), (30.0, 10.0)]);
    let r = run(&tree);
    assert_eq!(num(&r, STRAIGHT, "detour"), 1.0);
    assert_eq!(grades(&r, STRAIGHT), ["A", "A", "A", "A", ""], "{}", r.to_csv());
}

#[test]
fn quality_identical_at_1_and_8_threads() {
    let one = run_with(faults().load(), &[], 1);
    let eight = run_with(faults().load(), &[], 8);
    assert_eq!(one.to_csv(), eight.to_csv());
    assert_eq!(one.rows, eight.rows);
    assert_eq!(one.overlay, eight.overlay);
}
