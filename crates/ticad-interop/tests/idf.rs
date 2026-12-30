//! IDF 3.0 export and import (T4.025).
//!
//! `kicad-cli` cannot export IDF. Therefore the export is compared with files that the exporter of
//! the KiCad GUI wrote (`fixtures/idf`), and with the raw records of each KiCad board file.
//!
//! A round drill is a drilled hole at the pad position, and a slot is a cut-out. Every
//! `Edge.Cuts` shape belongs to an outline loop. Y points up from the drill and placement origin.

use std::collections::HashMap;
use std::path::PathBuf;

use ticad_engine::Engine;
use ticad_interop::idf::{self, Hole, IdfBoard, KeepoutKind, Side, Units};
use ticad_model::area::{HeightLimit, HeightRange};
use ticad_model::board::PadShape;
use ticad_model::footprint::Height;
use ticad_model::{LayerId, Point};
use ticad_sexpr::Sexpr;

/// This function returns the path of a corpus board. It returns `None` for a missing board if
/// `TICAD_NO_CORPUS` is set.
fn corpus(rel: &str) -> Option<PathBuf> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards").join(rel);
    if p.exists() {
        return Some(p);
    }
    assert!(std::env::var_os("TICAD_NO_CORPUS").is_some(), "corpus board {rel} not found; set TICAD_NO_CORPUS=1 to skip");
    None
}

const CORPUS: &[&str] = &[
    "kit-dev-coldfire-xilinx_5213/kit-dev-coldfire-xilinx_5213.kicad_pcb",
    "video/video.kicad_pcb",
    "stickhub/StickHub.kicad_pcb",
    "royalblue54L_feather/RoyalBlue54L-Feather.kicad_pcb",
    "tiny_tapeout/tinytapeout-demo.kicad_pcb",
];

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("ticad_idf_{}_{name}", std::process::id()));
        std::fs::create_dir_all(&p).expect("temporary directory");
        Self(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// ----- the oracle: raw KiCad records ----------------------------------------------------------

fn xy(e: &Sexpr, head: &str) -> (f64, f64, f64) {
    let c = e.child(head).unwrap_or_else(|| panic!("no {head}"));
    let n = |i| c.arg(i).and_then(Sexpr::as_f64).unwrap_or(0.0);
    (n(0), n(1), n(2))
}

/// This is the KiCad rotation, with Y down and positive angles counter-clockwise on screen.
fn rot((x, y): (f64, f64), deg: f64) -> (f64, f64) {
    let (s, c) = deg.to_radians().sin_cos();
    (x * c + y * s, -x * s + y * c)
}

#[derive(Default)]
struct Raw {
    /// (diameter, x, y, plated), in IDF millimetres.
    holes: Vec<(f64, f64, f64, bool)>,
    slots: usize,
    /// reference -> (x, y, angle, bottom)
    parts: Vec<(String, f64, f64, f64, bool)>,
    /// End points of every `Edge.Cuts` line and arc.
    ends: Vec<(f64, f64)>,
    edges: usize,
    arcs: usize,
    track_areas: usize,
    via_areas: usize,
    place_areas: usize,
}

fn on_edge_cuts(e: &Sexpr) -> bool {
    e.child_str("layer") == Some("Edge.Cuts")
}

fn raw(path: &PathBuf) -> Raw {
    let text = std::fs::read_to_string(path).expect("board file");
    let root = ticad_sexpr::parse(&text).expect("parse");
    let origin = root.child("setup").and_then(|s| s.child("aux_axis_origin")).map_or((0.0, 0.0), |a| {
        (a.arg(0).and_then(Sexpr::as_f64).unwrap(), a.arg(1).and_then(Sexpr::as_f64).unwrap())
    });
    let idf = |(x, y): (f64, f64)| (x - origin.0, origin.1 - y);
    let mut out = Raw::default();
    let area = |z: &Sexpr, out: &mut Raw| {
        if let Some(k) = z.child("keepout") {
            out.track_areas += usize::from(k.child_str("tracks") == Some("not_allowed"));
            out.via_areas += usize::from(k.child_str("vias") == Some("not_allowed"));
            out.place_areas += usize::from(k.child_str("footprints") == Some("not_allowed"));
        }
    };
    let shape = |g: &Sexpr, kind: &str, at: &dyn Fn((f64, f64)) -> (f64, f64), out: &mut Raw| {
        if !on_edge_cuts(g) {
            return;
        }
        let p = |head| {
            let (x, y, _) = xy(g, head);
            at((x, y))
        };
        match kind {
            "line" | "arc" => {
                out.ends.push(p("start"));
                out.ends.push(p("end"));
                out.edges += 1;
                out.arcs += usize::from(kind == "arc");
            }
            "circle" => out.edges += 1,
            "rect" => out.edges += 4,
            "poly" => out.edges += g.child("pts").map_or(0, |p| p.children("xy").count()),
            _ => {}
        }
    };
    for e in root.args() {
        match e.head() {
            Some("zone") => area(e, &mut out),
            Some(h) if h.starts_with("gr_") => shape(e, &h[3..], &idf, &mut out),
            Some("footprint") => {
                let (fx, fy, fa) = xy(e, "at");
                let place = |p: (f64, f64)| {
                    let r = rot(p, fa);
                    idf((fx + r.0, fy + r.1))
                };
                let reference = e
                    .children("property")
                    .find(|p| p.arg(0).and_then(Sexpr::as_str) == Some("Reference"))
                    .and_then(|p| p.arg(1))
                    .and_then(Sexpr::as_str)
                    .unwrap_or_default();
                let bottom = e.child_str("layer") == Some("B.Cu");
                let (x, y) = idf((fx, fy));
                out.parts.push((reference.to_owned(), x, y, if bottom { 180.0 - fa } else { fa }, bottom));
                for c in e.args() {
                    match c.head() {
                        Some("zone") => area(c, &mut out),
                        Some(h) if h.starts_with("fp_") => shape(c, &h[3..], &place, &mut out),
                        Some("pad") => {
                            let Some(d) = c.child("drill") else { continue };
                            let kind = c.arg(1).and_then(Sexpr::as_str).unwrap_or_default();
                            let oval = d.arg(0).and_then(Sexpr::as_str) == Some("oval");
                            let n = |i| d.arg(i).and_then(Sexpr::as_f64);
                            let (w, h) = if oval { (n(1).unwrap(), n(2).or(n(1)).unwrap()) } else { (n(0).unwrap_or(0.0), n(0).unwrap_or(0.0)) };
                            if w <= 0.0 {
                                continue;
                            }
                            if w != h {
                                out.slots += 1;
                                continue;
                            }
                            let (px, py, _) = xy(c, "at");
                            let (x, y) = place((px, py));
                            out.holes.push((w, x, y, kind != "np_thru_hole"));
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn mm(p: Point) -> (f64, f64) {
    (p.x as f64 / 1e6, p.y as f64 / 1e6)
}

/// This function returns true for points at most 1 micrometre apart.
fn near(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).hypot(a.1 - b.1) <= 0.001_001
}

fn angle_eq(a: f64, b: f64) -> bool {
    ((a - b + 180.0).rem_euclid(360.0) - 180.0).abs() < 0.001
}

fn assert_matches_kicad(name: &str, raw: &Raw, idf: &IdfBoard) {
    assert_eq!(idf.holes.len(), raw.holes.len(), "{name}: hole count");
    let mut unused: Vec<&Hole> = idf.holes.iter().collect();
    for &(d, x, y, plated) in &raw.holes {
        let i = unused
            .iter()
            .position(|h| h.plated == plated && near(mm(h.pos), (x, y)) && (h.diameter as f64 / 1e6 - d).abs() < 0.001)
            .unwrap_or_else(|| panic!("{name}: no hole {d} at ({x}, {y})"));
        unused.swap_remove(i);
    }

    let records: Vec<(f64, f64)> = idf.outline.iter().flatten().map(|v| mm(v.pos)).collect();
    for &p in &raw.ends {
        assert!(records.iter().any(|&r| near(r, p)), "{name}: outline point {p:?} is missing");
    }
    let edges: usize = idf.outline.iter().map(|l| l.len() - 1).sum();
    assert_eq!(edges, raw.edges + 4 * raw.slots, "{name}: outline and cut-out edges");
    let arcs = idf.outline.iter().flatten().filter(|v| v.angle != 0.0 && v.angle != 360.0).count();
    assert_eq!(arcs, raw.arcs + 2 * raw.slots, "{name}: arcs");

    assert_eq!(idf.placements.len(), raw.parts.len(), "{name}: placement count");
    let mut unused: Vec<_> = idf.placements.iter().collect();
    for (reference, x, y, angle, bottom) in &raw.parts {
        let side = if *bottom { Side::Bottom } else { Side::Top };
        let i = unused
            .iter()
            .position(|p| p.refdes == *reference && p.side == side && near(mm(p.pos), (*x, *y)) && angle_eq(p.angle, *angle))
            .unwrap_or_else(|| panic!("{name}: no placement {reference} at ({x}, {y}) r{angle}"));
        unused.swap_remove(i);
    }

    let count = |f: &dyn Fn(&KeepoutKind) -> bool| idf.keepouts.iter().filter(|k| f(&k.kind)).count();
    assert_eq!(count(&|k| *k == KeepoutKind::Via), raw.via_areas, "{name}: via keep-outs");
    assert_eq!(count(&|k| matches!(k, KeepoutKind::Place { .. })), raw.place_areas, "{name}: place keep-outs");
    let routes = count(&|k| matches!(k, KeepoutKind::Route(_)));
    assert!(routes >= raw.track_areas && routes <= 2 * raw.track_areas, "{name}: {routes} route keep-outs for {} areas", raw.track_areas);
}

// ----- the KiCad exporter ---------------------------------------------------------------------

const KICAD_MIN_DRILL: i64 = 300_000;

/// This function compares `ours` with the file that the IDF exporter of KiCad 10.0.9 wrote for the
/// same board (`fixtures/idf`, see its `README.md`). Positions are equal within 1 micrometre.
///
/// That exporter writes no keep-outs, and it places only footprints with an IDF model. Each
/// footprint with a unique reference got a model for the stored files. KiCad also writes a drill smaller than
/// 0.3 mm as 0.3 mm. ticad writes the true diameter.
fn assert_matches_kicad_export(stem: &str, ours: &IdfBoard) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/idf").join(format!("{stem}.emn"));
    let kicad = idf::read(&std::fs::read_to_string(path).expect("fixture"), "").unwrap_or_else(|e| panic!("{stem}: {e}"));
    assert!((ours.thickness - kicad.thickness).abs() <= 1_000, "{stem}: thickness {} and {}", ours.thickness, kicad.thickness);
    assert!(kicad.keepouts.is_empty(), "{stem}: KiCad wrote keep-outs");

    assert_eq!(ours.holes.len(), kicad.holes.len(), "{stem}: hole count");
    let mut unused: Vec<&Hole> = ours.holes.iter().collect();
    for k in &kicad.holes {
        let i = unused
            .iter()
            .position(|h| {
                (h.plated, &h.part, &h.kind) == (k.plated, &k.part, &k.kind) && near(mm(h.pos), mm(k.pos)) && (h.diameter.max(KICAD_MIN_DRILL) - k.diameter).abs() <= 1_000
            })
            .unwrap_or_else(|| panic!("{stem}: no hole like {k:?}"));
        unused.swap_remove(i);
    }

    // A footprint of this board (J15) has a notch in `Edge.Cuts`. The exporter of KiCad leaves it
    // out and writes two loops that do not follow the board edge. The raw records check it instead.
    if stem != "tinytapeout-demo" {
        assert_same_outline(stem, ours, &kicad);
    }

    let mut uses: HashMap<&str, usize> = HashMap::new();
    for p in &ours.placements {
        *uses.entry(p.refdes.as_str()).or_default() += 1;
    }
    let ours: Vec<_> = ours.placements.iter().filter(|p| uses[p.refdes.as_str()] == 1).collect();
    assert_eq!(ours.len(), kicad.placements.len(), "{stem}: placement count");
    for k in &kicad.placements {
        let p = ours.iter().find(|p| p.refdes == k.refdes).unwrap_or_else(|| panic!("{stem}: {} is not placed", k.refdes));
        assert!(
            p.side == k.side && near(mm(p.pos), mm(k.pos)) && angle_eq(p.angle, k.angle),
            "{stem}: {}: ticad {:?} r{} {:?}, KiCad {:?} r{} {:?}",
            k.refdes, p.pos, p.angle, p.side, k.pos, k.angle, k.side
        );
    }
}

/// The loops of the two exporters can start at other points. This function compares the loop
/// sizes, the points and the arcs.
fn assert_same_outline(stem: &str, ours: &IdfBoard, kicad: &IdfBoard) {
    let sizes = |b: &IdfBoard| {
        let mut v: Vec<(usize, usize)> = b.outline.iter().map(|l| (l.len(), l.iter().filter(|v| v.angle != 0.0).count())).collect();
        v.sort_unstable();
        v
    };
    assert_eq!(sizes(ours), sizes(kicad), "{stem}: points and arcs of each outline loop");
    // A circle is its centre and one point on it, and the two exporters choose different points.
    let points = |b: &IdfBoard| {
        let mut out: Vec<(f64, f64, f64)> = Vec::new();
        for l in &b.outline {
            if l.len() == 2 && l[1].angle.abs() == 360.0 {
                let (x, y) = mm(l[0].pos);
                out.push((x, y, l[0].pos.dist(l[1].pos) / 1e6));
            } else {
                out.extend(l.iter().map(|v| (mm(v.pos).0, mm(v.pos).1, 0.0)));
            }
        }
        out
    };
    for (a, b, from) in [(ours, kicad, "ticad"), (kicad, ours, "KiCad")] {
        let other = points(b);
        for (x, y, r) in points(a) {
            assert!(other.iter().any(|o| near((x, y), (o.0, o.1)) && (r - o.2).abs() < 0.001), "{stem}: outline point ({x}, {y}) r{r} is only in {from}");
        }
    }
}

// ----- a board with one of everything ---------------------------------------------------------

/// This is a 40 x 30 mm board with a rounded corner and a round cut-out. A plated hole, a
/// mounting hole, and a slot belong to the top connector.
///
/// The board also has a bottom part and a rule area. The drill origin is at (100, 130).
fn sample_board() -> String {
    let edge = |shape: &str, n: u32| format!("({shape} (stroke (width 0.1) (type solid)) (layer \"Edge.Cuts\") (uuid \"00000000-0000-0000-0000-0000000000{n:02}\"))");
    let line = |a: &str, b: &str, n| edge(&format!("gr_line (start {a}) (end {b})"), n);
    let crtyd = |layer: &str, n: u32| {
        format!("(fp_rect (start -2 -1) (end 3 1) (stroke (width 0.05) (type solid)) (fill no) (layer \"{layer}\") (uuid \"00000000-0000-0000-0001-0000000000{n:02}\"))")
    };
    format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (general (thickness 1.6))\n\
         (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user) (31 \"F.CrtYd\" user) (29 \"B.CrtYd\" user))\n\
         (setup (aux_axis_origin 100 130))\n\
         (net 0 \"\")\n\
         {} {} {} {} {} {}\n\
         (footprint \"Lib:Conn\" (layer \"F.Cu\") (uuid \"00000000-0000-0000-0002-000000000001\") (at 110 110 90)\n\
           (property \"Reference\" \"J1\" (at 0 0) (layer \"F.SilkS\") (uuid \"00000000-0000-0000-0002-000000000002\"))\n\
           (property \"Value\" \"CONN\" (at 0 0) (layer \"F.Fab\") (uuid \"00000000-0000-0000-0002-000000000003\"))\n\
           {}\n\
           (pad \"1\" thru_hole circle (at 1 0 90) (size 2 2) (drill 1) (layers \"*.Cu\") (uuid \"00000000-0000-0000-0002-000000000004\"))\n\
           (pad \"\" np_thru_hole circle (at -1 0 90) (size 3 3) (drill 3) (layers \"*.Cu\") (uuid \"00000000-0000-0000-0002-000000000005\"))\n\
           (pad \"2\" thru_hole oval (at 3 2 90) (size 3 2) (drill oval 2 1) (layers \"*.Cu\") (uuid \"00000000-0000-0000-0002-000000000006\")))\n\
         (footprint \"Lib:R\" (layer \"B.Cu\") (uuid \"00000000-0000-0000-0003-000000000001\") (at 125 115 30)\n\
           (property \"Reference\" \"R1\" (at 0 0) (layer \"B.SilkS\") (uuid \"00000000-0000-0000-0003-000000000002\"))\n\
           (property \"Value\" \"10k\" (at 0 0) (layer \"B.Fab\") (uuid \"00000000-0000-0000-0003-000000000003\"))\n\
           {})\n\
         (zone (net 0) (net_name \"\") (layers \"F.Cu\") (uuid \"00000000-0000-0000-0004-000000000001\") (name \"KO\") (hatch edge 0.5)\n\
           (connect_pads (clearance 0)) (min_thickness 0.25)\n\
           (keepout (tracks not_allowed) (vias not_allowed) (pads allowed) (copperpour allowed) (footprints not_allowed))\n\
           (fill (thermal_gap 0.5) (thermal_bridge_width 0.5))\n\
           (polygon (pts (xy 130 105) (xy 135 105) (xy 135 110) (xy 130 110)))))\n",
        line("100 100", "135 100", 1),
        edge("gr_arc (start 135 100) (mid 138.535534 101.464466) (end 140 105)", 2),
        line("140 105", "140 130", 3),
        line("140 130", "100 130", 4),
        line("100 130", "100 100", 5),
        edge("gr_circle (center 120 120) (end 123 120)", 6),
        crtyd("F.CrtYd", 1),
        crtyd("B.CrtYd", 2),
    )
}

/// This function returns an engine with the sample board open from `dir`. J1 is 4 mm high.
fn sample_engine(dir: &TempDir) -> Engine {
    let path = dir.0.join("sample.kicad_pcb");
    std::fs::write(&path, sample_board()).expect("write board");
    let mut e = Engine::new();
    e.open(&path).unwrap_or_else(|err| panic!("{}", err.0));
    let mut j1 = e.board().unwrap().footprint("J1").unwrap().clone();
    j1.heights.footprint = Some(Height { min: 0, max: 4_000_000 });
    e.apply(vec![ticad_core::Op::Replace(ticad_model::Item::Footprint(j1))]).unwrap();
    e.save(None).unwrap_or_else(|err| panic!("{}", err.0));
    e
}

#[test]
fn sample_board_values() {
    let dir = TempDir::new("values");
    let e = sample_engine(&dir);
    let (emn, emp) = idf::write(e.board().unwrap()).unwrap();
    let got = idf::read(&emn, &emp).unwrap();
    assert_eq!(got.thickness, 1_600_000);
    // We expect three loops: the outline, the round cut-out, and the slot.
    assert_eq!(got.outline.len(), 3, "{emn}");
    // Counter-clockwise from (0, 0); the corner arc turns a quarter circle.
    assert!(got.outline[0].iter().any(|v| (v.angle - 90.0).abs() < 0.01), "{emn}");
    assert_eq!(got.outline[0][0].pos, Point::new(0, 0));
    assert_eq!(got.outline[0][1].pos, Point::new(40_000_000, 0));
    assert_eq!(got.outline[1][1].angle, 360.0);
    // The J1 rotation is 90 degrees. Therefore pad 1 is 1 mm above the J1 origin.
    let pin = got.holes.iter().find(|h| h.plated).unwrap();
    assert_eq!((pin.pos, pin.diameter, pin.part.as_str(), pin.kind.as_str()), (Point::new(10_000_000, 21_000_000), 1_000_000, "J1", "PIN"));
    let mount = got.holes.iter().find(|h| !h.plated).unwrap();
    assert_eq!((mount.pos, mount.kind.as_str()), (Point::new(10_000_000, 19_000_000), "MTG"));
    assert_eq!(got.holes.len(), 2);
    let kinds: Vec<&KeepoutKind> = got.keepouts.iter().map(|k| &k.kind).collect();
    assert_eq!(kinds, [&KeepoutKind::Route("TOP".into()), &KeepoutKind::Via, &KeepoutKind::Place { side: "TOP".into(), height: 0 }]);
    let r1 = got.placements.iter().find(|p| p.refdes == "R1").unwrap();
    assert_eq!((r1.side, r1.angle, r1.pos), (Side::Bottom, 150.0, Point::new(25_000_000, 15_000_000)));
    let j1 = got.packages.iter().find(|p| p.name == "Conn").unwrap();
    assert_eq!((j1.part.as_str(), j1.height), ("CONN", 4_000_000));
    // The library outline of R1 is the un-mirrored stored outline, with x from -2 to 3.
    let r = got.packages.iter().find(|p| p.name == "R").unwrap();
    let xs: Vec<i64> = r.outline[0].iter().map(|v| v.pos.x).collect();
    assert_eq!((xs.iter().min(), xs.iter().max()), (Some(&-2_000_000), Some(&3_000_000)));
}

// req: REQ_LIB_141
#[test]
fn req_lib_141_idf_export_has_outline_cutouts_holes_keepouts_placements_heights() {
    let dir = TempDir::new("export");
    let e = sample_engine(&dir);
    let file = dir.0.join("out.emn");
    let reply = e.export_idf(&file, "mm").unwrap();
    assert!(reply.contains("no component height, written as 0: R1"), "{reply}");
    let emn = std::fs::read_to_string(&file).unwrap();
    let emp = std::fs::read_to_string(file.with_extension("emp")).unwrap();
    for section in [".BOARD_OUTLINE", ".DRILLED_HOLES", ".ROUTE_KEEPOUT", ".VIA_KEEPOUT", ".PLACE_KEEPOUT", ".PLACEMENT"] {
        assert!(emn.contains(section), "{section} in {emn}");
    }
    assert!(emp.contains("\"Conn\" \"CONN\" MM 4.000000"), "{emp}");
    let sample = idf::read(&emn, &emp).unwrap();
    assert_matches_kicad("sample", &raw(&dir.0.join("sample.kicad_pcb")), &sample);
    assert_matches_kicad_export("sample", &sample);

    for rel in CORPUS {
        let Some(path) = corpus(rel) else { continue };
        let (board, _) = ticad_model::read::load(&path).expect("corpus board");
        let (emn, emp) = idf::write(&board).unwrap_or_else(|err| panic!("{rel}: {err}"));
        let got = idf::read(&emn, &emp).unwrap();
        assert_matches_kicad(rel, &raw(&path), &got);
        assert_matches_kicad_export(path.file_stem().and_then(|s| s.to_str()).expect("file name"), &got);
        for p in &got.placements {
            assert!(got.packages.iter().any(|k| k.name == p.package && k.part == p.part), "{rel}: {} has no package", p.refdes);
        }
    }
}

// req: REQ_LIB_142
#[test]
fn req_lib_142_idf_import_updates_outline_and_placements() {
    let dir = TempDir::new("import");
    let mut e = sample_engine(&dir);
    let file = dir.0.join("out.emn");
    e.export_idf(&file, "mm").unwrap();
    let original = e.board().unwrap().clone();
    let mut data = idf::read(&std::fs::read_to_string(&file).unwrap(), &std::fs::read_to_string(file.with_extension("emp")).unwrap()).unwrap();

    // The mechanical engineer widens the board, moves the round cut-out, moves J1, puts R1 on
    // top, and adds a part the board does not have.
    for v in &mut data.outline[0] {
        if v.pos.x == 40_000_000 {
            v.pos.x = 45_000_000;
        }
    }
    for v in &mut data.outline[1] {
        v.pos.x += 2_000_000;
    }
    for p in &mut data.placements {
        match p.refdes.as_str() {
            "J1" => p.pos.x += 5_000_000,
            "R1" => {
                p.side = Side::Top;
                p.angle = 45.0;
            }
            _ => {}
        }
    }
    let mut extra = data.placements[0].clone();
    extra.refdes = "X9".into();
    data.placements.push(extra);
    std::fs::write(&file, idf::format(&data).0).unwrap();

    let reply = e.import_idf(&file).unwrap();
    assert!(reply.contains("2 component(s) moved, outline updated"), "{reply}");
    assert!(reply.contains("not on the board: X9"), "{reply}");
    let b = e.board().unwrap();
    let j1 = b.footprint("J1").unwrap();
    assert_eq!((j1.pos, j1.angle), (Point::mm(115.0, 110.0), 90.0));
    let r1 = b.footprint("R1").unwrap();
    assert_eq!((r1.layer, r1.angle, r1.pos), (LayerId::F_CU, 45.0, Point::mm(125.0, 115.0)));
    let after = idf::from_board(b, "out", Units::Mm).unwrap().0;
    assert!(after.outline[0].iter().any(|v| v.pos.x == 45_000_000));
    assert_eq!(after.outline[1][0].pos, data.outline[1][0].pos);
    // We expect three loops (outline, moved circle, and moved slot) and no duplicate.
    assert_eq!(after.outline.len(), 3);
    assert_eq!(b.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS).count(), 6);

    // One undo step brings the whole import back.
    e.undo().unwrap();
    let back = e.board().unwrap();
    assert_eq!(idf::write(back).unwrap(), idf::write(&original).unwrap());

    // A bottom part that is turned 10 degrees in the file turns by -10 degrees on the board.
    let mut turned = idf::from_board(back, "out", Units::Mm).unwrap().0;
    turned.placements.iter_mut().filter(|p| p.refdes == "R1").for_each(|p| p.angle += 10.0);
    let bottom = dir.0.join("turned.emn");
    std::fs::write(&bottom, idf::format(&turned).0).unwrap();
    e.import_idf(&bottom).unwrap();
    assert_eq!(e.board().unwrap().footprint("R1").unwrap().angle, 20.0);
    e.undo().unwrap();
    let back = e.board().unwrap();

    // A locked part stays where it is, and the reply says so.
    let mut locked = back.footprint("J1").unwrap().clone();
    locked.locked = true;
    e.apply(vec![ticad_core::Op::Replace(ticad_model::Item::Footprint(locked))]).unwrap();
    let reply = e.import_idf(&file).unwrap();
    assert!(reply.contains("locked, not moved: J1"), "{reply}");
    assert_eq!(e.board().unwrap().footprint("J1").unwrap().pos, Point::mm(110.0, 110.0));
}

// An IDF import is a mechanical exchange: it moves what mechanical CAD owns (REQ_LIB_152).
#[test]
fn idf_import_moves_mechanically_owned_objects() {
    use ticad_core::ops::ItemRef;
    let dir = TempDir::new("owned");
    let mut e = sample_engine(&dir);
    let board = e.board().unwrap();
    let mut owned: Vec<ItemRef> = board.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS).map(|g| ItemRef::new(ticad_model::ItemKind::Graphic, g.uuid.clone())).collect();
    owned.push(ItemRef::new(ticad_model::ItemKind::Footprint, board.footprint("J1").unwrap().uuid.clone()));
    let op = ticad_core::mech_owner::set_owned_op(board, &owned, true).unwrap().expect("a change");
    e.apply(vec![op]).unwrap();
    let original = e.board().unwrap().clone();

    let mut data = idf::from_board(&original, "out", Units::Mm).unwrap().0;
    data.outline[0].iter_mut().filter(|v| v.pos.x == 40_000_000).for_each(|v| v.pos.x = 45_000_000);
    data.placements.iter_mut().filter(|p| p.refdes == "J1").for_each(|p| p.pos.x += 5_000_000);
    let file = dir.0.join("owned.emn");
    std::fs::write(&file, idf::format(&data).0).unwrap();

    let reply = e.import_idf(&file).unwrap();
    assert!(reply.contains("1 component(s) moved, outline updated"), "{reply}");
    let b = e.board().unwrap();
    assert_eq!(b.footprint("J1").unwrap().pos, Point::mm(115.0, 110.0));
    let after = idf::from_board(b, "out", Units::Mm).unwrap().0;
    assert!(after.outline[0].iter().any(|v| v.pos.x == 45_000_000));
    // The new outline is owned as the old one was, and no removed graphic is left in the set.
    let edges: Vec<&String> = b.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS).map(|g| &g.uuid).collect();
    assert!(edges.iter().all(|u| b.mechanical_owner.contains(*u)), "{:?}", b.mechanical_owner);
    assert_eq!(b.mechanical_owner.len(), edges.len() + 1, "{:?}", b.mechanical_owner);

    e.undo().unwrap();
    assert_eq!(idf::write(e.board().unwrap()).unwrap(), idf::write(&original).unwrap());
    assert_eq!(e.board().unwrap().mechanical_owner, original.mechanical_owner);

    // A lock still holds an owned part where it is.
    let mut locked = e.board().unwrap().footprint("J1").unwrap().clone();
    locked.locked = true;
    e.apply(vec![ticad_core::Op::Replace(ticad_model::Item::Footprint(locked))]).unwrap();
    let reply = e.import_idf(&file).unwrap();
    assert!(reply.contains("locked, not moved: J1"), "{reply}");
    assert_eq!(e.board().unwrap().footprint("J1").unwrap().pos, Point::mm(110.0, 110.0));
}

#[test]
fn idf_round_trip_is_stable() {
    let dir = TempDir::new("round");
    let e = sample_engine(&dir);
    let board = e.board().unwrap().clone();
    for units in [Units::Mm, Units::Thou] {
        let text = idf::format(&idf::from_board(&board, "b", units).unwrap().0);
        assert_eq!(idf::format(&idf::read(&text.0, &text.1).unwrap()), text, "{units:?}");
    }

    // We import each fresh export and expect no change, in both units.
    let mut paths = vec![dir.0.join("sample.kicad_pcb")];
    paths.extend(CORPUS.iter().filter_map(|rel| {
        let src = corpus(rel)?;
        let dst = dir.0.join(src.file_name()?);
        std::fs::copy(&src, &dst).expect("copy corpus board");
        Some(dst)
    }));
    for path in paths {
        let mut e = Engine::new();
        e.open(&path).unwrap_or_else(|err| panic!("{}", err.0));
        let text = idf::write(e.board().unwrap()).unwrap();
        for units in ["mm", "thou"] {
            let file = dir.0.join(format!("{units}.emn"));
            e.export_idf(&file, units).unwrap();
            let reply = e.import_idf(&file).unwrap();
            assert!(reply.contains("0 component(s) moved, outline unchanged"), "{}: {reply}", path.display());
        }
        assert_eq!(idf::write(e.board().unwrap()).unwrap(), text);
    }
}

/// This function exports the board of `e` and imports the file again, in both units.
fn assert_reimport_changes_nothing(e: &mut Engine, dir: &TempDir) {
    for units in ["mm", "thou"] {
        let file = dir.0.join(format!("again_{units}.emn"));
        e.export_idf(&file, units).unwrap();
        let reply = e.import_idf(&file).unwrap();
        assert!(reply.contains("0 component(s) moved, outline unchanged"), "{units}: {reply}");
        assert!(!reply.contains("thickness"), "{units}: {reply}");
    }
}

#[test]
fn reimport_keeps_an_arc_with_an_off_centre_mid_point() {
    let dir = TempDir::new("midpoint");
    let path = dir.0.join("sample.kicad_pcb");
    // The same corner arc as the sample, with the mid point at 30 degrees from the start.
    let board = sample_board().replace("(mid 138.535534 101.464466)", "(mid 137.5 100.669873)");
    std::fs::write(&path, board).expect("write board");
    let mut e = Engine::new();
    e.open(&path).unwrap_or_else(|err| panic!("{}", err.0));
    assert_reimport_changes_nothing(&mut e, &dir);
}

#[test]
fn import_into_a_board_without_outline_does_not_copy_a_slot() {
    let dir = TempDir::new("nooutline");
    let mut e = sample_engine(&dir);
    let file = dir.0.join("out.emn");
    e.export_idf(&file, "mm").unwrap();
    let edges: Vec<String> = e.board().unwrap().graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS).map(|g| g.uuid.clone()).collect();
    let remove = edges.iter().map(|u| ticad_core::Op::Remove(ticad_core::ops::ItemRef::new(ticad_model::ItemKind::Graphic, u.clone())));
    e.apply(remove.collect()).unwrap();
    e.import_idf(&file).unwrap();
    // Four lines, one arc, and one circle. The slot stays a property of its pad.
    assert_eq!(e.board().unwrap().graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS).count(), 6);
}

#[test]
fn height_area_and_missing_courtyard_are_exported() {
    let dir = TempDir::new("height");
    let e = sample_engine(&dir);
    let mut board = e.board().unwrap().clone();
    let id = board.zones.iter().next().unwrap().uuid.clone();
    let id = board.zones.by_uuid(&id).unwrap();
    let keepout = board.zones.get_mut(id).unwrap().keepout.as_mut().unwrap();
    keepout.height = Some(HeightLimit { top: HeightRange { min: None, max: Some(2_500_000) }, ..HeightLimit::default() });
    // R1 has no courtyard and one 4 x 1 mm pad, turned with the footprint.
    let id = board.footprints.by_key("R1").unwrap();
    let r1 = board.footprints.get_mut(id).unwrap();
    r1.graphics.clear();
    let mut pad = board.footprints.iter().find(|f| f.reference == "J1").unwrap().pads[0].clone();
    let r1 = board.footprints.get_mut(id).unwrap();
    pad.pos = r1.pos;
    pad.angle = r1.angle;
    pad.drill = None;
    pad.size = (4_000_000, 1_000_000);
    pad.shape = PadShape::Rect;
    r1.pads = vec![pad];

    let (emn, emp) = idf::write(&board).unwrap();
    assert!(emn.contains("TOP 2.500000"), "{emn}");
    let got = idf::read(&emn, &emp).unwrap();
    let r = got.packages.iter().find(|p| p.name == "R").unwrap();
    let xs: Vec<i64> = r.outline[0].iter().map(|v| v.pos.x).collect();
    let ys: Vec<i64> = r.outline[0].iter().map(|v| v.pos.y).collect();
    let span = |v: &[i64]| v.iter().max().unwrap() - v.iter().min().unwrap();
    assert!((span(&xs) - 4_000_000).abs() < 10 && (span(&ys) - 1_000_000).abs() < 10, "{:?}", r.outline);
}

#[test]
fn bad_input_is_an_error() {
    let board = |outline: &str| format!(".HEADER\nBOARD_FILE 3.0 \"x\" d 1\nb MM\n.END_HEADER\n.BOARD_OUTLINE ECAD\n1.6\n{outline}\n.END_BOARD_OUTLINE\n");
    let ok = board("0 0 0 0\n0 10 0 0\n0 10 10 0\n0 0 0 0");
    assert!(idf::read(&ok, "").is_ok());
    assert!(idf::read(&format!("\u{feff}{ok}"), "").is_ok(), "a byte order mark is accepted");
    for bad in [
        board("0 0 0 0\n0 900000000 0 0"),
        board("0 0 0 0\n0 10 0 720\n0 0 0 0"),
        board("0 0 0 0\n0 nan 0 0"),
        ".HEADER\n.END_HEADER\n".to_owned(),
        ".PLACEMENT\n.END_PLACEMENT\n".to_owned(),
        ".HEADER\nBOARD_FILE 3.0\n".to_owned(),
    ] {
        assert!(idf::read(&bad, "").is_err(), "{bad}");
    }
}

#[test]
fn an_output_entry_runs_the_idf_generator() {
    let dir = TempDir::new("output");
    let mut e = sample_engine(&dir);
    std::fs::write(dir.0.join("ticad.toml"), "[[output]]\ngenerator = \"idf\"\nunits = \"thou\"\n").expect("write config");
    let out = dir.0.join("fab");
    e.fab_export(&out).unwrap_or_else(|err| panic!("{}", err.0));
    let emn = std::fs::read_to_string(out.join("sample.emn")).expect("board file");
    assert!(emn.contains("\"sample\" THOU"), "{emn}");
    assert!(out.join("sample.emp").exists());
}

#[test]
fn import_reports_a_changed_footprint_cutout_and_does_not_copy_it() {
    let dir = TempDir::new("fpcutout");
    let mut e = sample_engine(&dir);
    let file = dir.0.join("out.emn");
    e.export_idf(&file, "mm").unwrap();
    let data = idf::read(&std::fs::read_to_string(&file).unwrap(), "").unwrap();
    let before = idf::write(e.board().unwrap()).unwrap();

    // The last loop is the slot of J1. The file moves it, or leaves it out.
    let mut moved = data.clone();
    moved.outline[2].iter_mut().for_each(|v| v.pos.x += 3_000_000);
    let mut removed = data.clone();
    removed.outline.pop();
    for changed in [moved, removed] {
        std::fs::write(&file, idf::format(&changed).0).unwrap();
        let reply = e.import_idf(&file).unwrap();
        assert!(reply.contains("outline unchanged"), "{reply}");
        assert!(reply.contains("cut-out of J1 differs"), "{reply}");
        assert_eq!(idf::write(e.board().unwrap()).unwrap(), before);
    }

    // J1 and its slot move together, so there is nothing to report.
    let mut both = data;
    both.outline[2].iter_mut().for_each(|v| v.pos.x += 3_000_000);
    both.placements.iter_mut().filter(|p| p.refdes == "J1").for_each(|p| p.pos.x += 3_000_000);
    std::fs::write(&file, idf::format(&both).0).unwrap();
    let reply = e.import_idf(&file).unwrap();
    assert!(reply.contains("1 component(s) moved, outline unchanged"), "{reply}");
    assert!(!reply.contains("differs"), "{reply}");
}
