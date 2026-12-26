//! SPECCTRA DSN export (T4.017, REQ_RTE_151, REQ_LIB_174).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use ticad_fab::framework::{parse_outputs, Registry, Settings, Snapshot};
use ticad_interop::export::dsn::{write_dsn, DsnExporter};
use ticad_interop::export::{register_generators, ExportOptions, Exporter, ExporterRegistry};
use ticad_model::{Board, LayerId, PadKind, PadShape, Point};

/// Boards with unique, non-empty references, which KiCad's DSN export insists on.
const BOARDS: &[&str] = &[
    "ecc83/ecc83-pp.kicad_pcb",
    "complex_hierarchy/complex_hierarchy.kicad_pcb",
    "interf_u/interf_u.kicad_pcb",
    "pic_programmer/pic_programmer.kicad_pcb",
    "sonde_xilinx/sonde xilinx.kicad_pcb",
    "video/video.kicad_pcb",
    "stickhub/StickHub.kicad_pcb",
];

/// A test that found no corpus board or no pcbnew: fails, unless `TICAD_NO_CORPUS=1` is set.
fn unavailable(test: &str, why: &str) {
    if std::env::var_os("TICAD_NO_CORPUS").is_some() {
        eprintln!("{test}: {why}; skipped because TICAD_NO_CORPUS is set");
        return;
    }
    panic!("{test}: {why}; provide the corpus (or pcbnew) or set TICAD_NO_CORPUS=1 to skip");
}

fn corpus(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards").join(rel)
}

fn load(rel: &str) -> Board {
    ticad_model::read::load(corpus(rel)).expect("load corpus board").0
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("ticad_dsn_{}_{name}", std::process::id()));
        std::fs::create_dir_all(&p).expect("create temporary directory");
        Self(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A DSN expression, read independently of the writer.
#[derive(Debug)]
enum Node {
    Atom(String),
    List(Vec<Node>),
}

impl Node {
    fn text(&self) -> &str {
        match self {
            Node::Atom(a) => a,
            Node::List(_) => "",
        }
    }
    fn items(&self) -> &[Node] {
        match self {
            Node::List(v) => v,
            Node::Atom(_) => &[],
        }
    }
    fn head(&self) -> &str {
        self.items().first().map_or("", Node::text)
    }
    fn children<'a>(&'a self, head: &'a str) -> impl Iterator<Item = &'a Node> {
        self.items().iter().filter(move |c| c.head() == head)
    }
    fn child(&self, head: &str) -> &Node {
        self.items().iter().find(|c| c.head() == head).unwrap_or_else(|| panic!("no ({head})"))
    }
    fn arg(&self, i: usize) -> &str {
        self.items()[i].text()
    }
    fn num(&self, i: usize) -> f64 {
        self.arg(i).parse().unwrap_or_else(|_| panic!("number: {}", self.arg(i)))
    }
}

/// Parse DSN text. Quoted parts join the token around them, as in `"R 1"-2`.
fn parse(text: &str) -> Node {
    let mut stack: Vec<Vec<Node>> = vec![Vec::new()];
    let mut token: Option<String> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '(' | ')' | ' ' | '\t' | '\r' | '\n' => {
                if let Some(t) = token.take() {
                    stack.last_mut().unwrap().push(Node::Atom(t));
                }
                if c == '(' {
                    stack.push(Vec::new());
                } else if c == ')' {
                    let l = stack.pop().unwrap();
                    stack.last_mut().expect("balanced").push(Node::List(l));
                }
            }
            '"' => {
                let t = token.get_or_insert_with(String::new);
                // `(string_quote ")` declares the character itself.
                if chars.peek() == Some(&')') {
                    t.push('"');
                    continue;
                }
                loop {
                    match chars.next().expect("closed string") {
                        '"' => break,
                        c => t.push(c),
                    }
                }
            }
            c => token.get_or_insert_with(String::new).push(c),
        }
    }
    assert_eq!(stack.len(), 1, "unbalanced");
    stack.pop().unwrap().pop().expect("one expression")
}

#[derive(Debug, Default)]
struct Summary {
    components: usize,
    pins: usize,
    nets: usize,
    net_pins: usize,
    padstacks: usize,
    /// Corner points of the boundary in nanometres.
    boundary: Vec<(i64, i64)>,
}

fn boundary_points(pcb: &Node) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    for shape in pcb.child("structure").child("boundary").items().iter().skip(1) {
        let first = match shape.head() {
            "path" | "polygon" => 3,
            "rect" => 2,
            other => panic!("boundary shape {other}"),
        };
        for i in (first..shape.items().len()).step_by(2) {
            out.push((
                (shape.num(i) * 1000.0).round() as i64,
                (shape.num(i + 1) * 1000.0).round() as i64,
            ));
        }
    }
    out
}

fn summary(pcb: &Node) -> Summary {
    let images: BTreeMap<&str, usize> = pcb
        .child("library")
        .children("image")
        .map(|i| (i.arg(1), i.children("pin").count()))
        .collect();
    let mut s = Summary {
        padstacks: pcb.child("library").children("padstack").count(),
        boundary: boundary_points(pcb),
        ..Summary::default()
    };
    for c in pcb.child("placement").children("component") {
        let places = c.children("place").count();
        s.components += places;
        s.pins += places * images[c.arg(1)];
    }
    for n in pcb.child("network").children("net") {
        s.nets += 1;
        s.net_pins += n.child("pins").items().len() - 1;
    }
    s
}

/// Every length and coordinate under `structure`, `library`, `placement`, `network` and `wiring`
/// lies on the grid that `(resolution um N)` declares. Angles and part values are not lengths.
fn assert_on_declared_grid(pcb: &Node, context: &str) {
    let resolution = pcb.child("resolution");
    assert_eq!(resolution.arg(1), "um", "{context}");
    let per_um: i128 = resolution.arg(2).parse().expect("resolution");
    let mut stack: Vec<&Node> = ["structure", "library", "placement", "network", "wiring"]
        .iter()
        .map(|head| pcb.child(head))
        .collect();
    let mut checked = 0;
    while let Some(node) = stack.pop() {
        match node {
            Node::Atom(a) => {
                let digits = a.strip_prefix('-').unwrap_or(a);
                let (int, frac) = digits.split_once('.').unwrap_or((digits, ""));
                // Names that are not numbers are left out.
                let Ok(n) = format!("{int}{frac}").parse::<i128>() else {
                    continue;
                };
                let scale = 10_i128.pow(u32::try_from(frac.len()).expect("short number"));
                assert_eq!(n * per_um % scale, 0, "{context}: {a} is off the um/{per_um} grid");
                checked += 1;
            }
            Node::List(items) => match node.head() {
                "PN" | "rotate" => {}
                // `(place ref x y side angle ...)`
                "place" => stack.extend([&items[2], &items[3]]),
                _ => stack.extend(items),
            },
        }
    }
    assert!(checked > 0, "{context}: no number checked");
}

fn bounds(points: &[(i64, i64)]) -> [i64; 4] {
    let xs = points.iter().map(|p| p.0);
    let ys = points.iter().map(|p| p.1);
    [
        xs.clone().min().unwrap(),
        ys.clone().min().unwrap(),
        xs.max().unwrap(),
        ys.max().unwrap(),
    ]
}

// req: REQ_RTE_151
#[test]
fn req_rte_151_dsn_export_matches_kicad() {
    const TEST: &str = "req_rte_151_dsn_export_matches_kicad";
    let pcbnew = Command::new("python3").args(["-c", "import pcbnew"]).output();
    if !pcbnew.is_ok_and(|o| o.status.success()) {
        return unavailable(TEST, "pcbnew is not available");
    }
    let tmp = TempDir::new("kicad");
    for rel in BOARDS {
        let src = corpus(rel);
        if !src.exists() {
            return unavailable(TEST, "no corpus board");
        }
        let copy = tmp.0.join(src.file_name().unwrap());
        std::fs::copy(&src, &copy).expect("copy board");
        let _ = std::fs::copy(src.with_extension("kicad_pro"), copy.with_extension("kicad_pro"));
        let theirs = copy.with_extension("kicad.dsn");
        let out = Command::new("python3")
            .args([
                "-c",
                "import pcbnew, sys\n\
                 b = pcbnew.LoadBoard(sys.argv[1])\n\
                 sys.exit(0 if pcbnew.ExportSpecctraDSN(b, sys.argv[2]) else 1)",
            ])
            .arg(&copy)
            .arg(&theirs)
            .output()
            .expect("run pcbnew");
        assert!(out.status.success(), "{rel}: KiCad DSN export failed: {out:?}");

        let ours = copy.with_extension("dsn");
        DsnExporter
            .export(&ticad_model::read::load(&copy).unwrap().0, &ours, &ExportOptions::default())
            .expect("export");
        let k = summary(&parse(&std::fs::read_to_string(&theirs).unwrap()));
        let t = summary(&parse(&std::fs::read_to_string(&ours).unwrap()));
        assert_eq!(t.components, k.components, "{rel}: components");
        assert_eq!(t.pins, k.pins, "{rel}: pins");
        assert_eq!(t.nets, k.nets, "{rel}: nets");
        assert_eq!(t.net_pins, k.net_pins, "{rel}: net pins");
        assert_eq!(t.padstacks, k.padstacks, "{rel}: padstacks");
        // Arcs are sampled differently, so compare the extent to the chord error.
        for (a, b) in bounds(&t.boundary).iter().zip(bounds(&k.boundary)) {
            assert!((a - b).abs() <= 10_000, "{rel}: boundary {a} {b}");
        }
    }
}

/// Every count against the board itself, and every pin placed back onto its pad the way a router
/// reads the file: a back-side image is mirrored in x, then rotated counter-clockwise.
// req: REQ_RTE_151
#[test]
fn req_rte_151_dsn_export_describes_the_board() {
    const TEST: &str = "req_rte_151_dsn_export_describes_the_board";
    for rel in BOARDS {
        if !corpus(rel).exists() {
            return unavailable(TEST, "no corpus board");
        }
        let board = load(rel);
        let (text, _) = write_dsn(&board, "board.dsn").expect("export");
        let pcb = parse(&text);
        assert_eq!(pcb.head(), "pcb");
        assert_eq!(pcb.children("resolution").count(), 1);
        assert_eq!(pcb.children("unit").count(), 1);
        assert_on_declared_grid(&pcb, rel);
        let s = summary(&pcb);
        assert_eq!(s.components, board.footprints.len(), "{rel}");

        let library = pcb.child("library");
        let stacks: BTreeSet<&str> = library.children("padstack").map(|p| p.arg(1)).collect();
        let images: BTreeMap<&str, &Node> = library.children("image").map(|i| (i.arg(1), i)).collect();
        let mut placed = BTreeMap::new();
        for c in pcb.child("placement").children("component") {
            for p in c.children("place") {
                placed.insert(p.arg(1), (images[c.arg(1)], p));
            }
        }
        let mut pins = 0;
        for fp in &board.footprints {
            let (image, place) = placed[fp.reference.as_str()];
            let (px, py, angle) = (place.num(2), place.num(3), place.num(5));
            assert_eq!(place.arg(4) == "back", fp.layer == LayerId::B_CU);
            let mut at: Vec<(f64, f64)> = Vec::new();
            for pin in image.children("pin") {
                assert!(stacks.contains(pin.arg(1)), "{rel}: padstack {}", pin.arg(1));
                let n = pin.items().len();
                let (mut x, y) = (pin.num(n - 2), pin.num(n - 1));
                if place.arg(4) == "back" {
                    x = -x;
                }
                let (sin, cos) = angle.to_radians().sin_cos();
                at.push((px + x * cos - y * sin, py + x * sin + y * cos));
            }
            pins += at.len();
            for pad in &fp.pads {
                if pad.net.is_none() || pad.kind == PadKind::Aperture {
                    continue;
                }
                let offset = pad.drill.as_ref().map_or(Point::ZERO, |d| d.offset);
                let hole = pad.pos + offset.rotated(pad.angle);
                let (x, y) = (hole.x as f64 / 1000.0, -hole.y as f64 / 1000.0);
                if matches!(pad.shape, PadShape::Circle)
                    && pad.drill.as_ref().is_some_and(|d| d.size.0 >= pad.size.0)
                {
                    continue;
                }
                assert!(
                    at.iter().any(|p| (p.0 - x).abs() < 0.1 && (p.1 - y).abs() < 0.1),
                    "{rel}: {}.{} at {x},{y}",
                    fp.reference,
                    pad.number
                );
            }
        }
        assert_eq!(s.pins, pins, "{rel}");

        let used: BTreeSet<_> = board
            .footprints
            .iter()
            .flat_map(|f| f.pads.iter())
            .filter(|p| !p.net.is_none() && p.kind != PadKind::Aperture)
            .map(|p| p.net)
            .collect();
        assert_eq!(s.nets, used.len(), "{rel}: nets");

        let wiring = pcb.child("wiring");
        assert_eq!(wiring.children("wire").count(), board.tracks.len(), "{rel}: wires");
        assert_eq!(wiring.children("via").count(), board.vias.len(), "{rel}: vias");
        for v in wiring.children("via") {
            assert!(stacks.contains(v.arg(1)), "{rel}: via padstack {}", v.arg(1));
        }

        // Edge.Cuts of the board and of its footprints.
        let outline = board
            .graphics
            .iter()
            .chain(board.footprints.iter().flat_map(|f| f.graphics.iter()))
            .filter(|g| g.layer == LayerId::EDGE_CUTS)
            .fold(ticad_model::Rect::EMPTY, |r, g| r.union(&ticad_model::geom::graphic_bbox(g)));
        let got = bounds(&s.boundary);
        let want = [outline.min.x, -outline.max.y, outline.max.x, -outline.min.y];
        for (a, b) in got.iter().zip(want) {
            // The graphics' bounding boxes include the line width.
            assert!((a - b).abs() <= 200_000, "{rel}: boundary {got:?} {want:?}");
        }
    }
}

/// One resistor with a space in its reference, a net with parentheses and two tracks, the
/// first locked.
fn small_board() -> Board {
    const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "Net (A)")
  (footprint "Lib:R (small)" (layer "F.Cu") (at 100 100)
    (property "Reference" "R 1" (at 0 0) (layer "F.SilkS"))
    (property "Value" "10k" (at 0 1) (layer "F.Fab"))
    (pad "1" smd rect (at -1 0) (size 1 1.2) (layers "F.Cu") (net 1 "Net (A)")))
  (gr_rect (start 90 90) (end 110 110) (stroke (width 0.1) (type default)) (fill none)
    (layer "Edge.Cuts"))
  (segment (start 99 100) (end 95 100) (width 0.25) (locked yes) (layer "F.Cu") (net 1))
  (segment (start 95 100) (end 95 105) (width 0.25) (layer "F.Cu") (net 1)))"#;
    let tmp = TempDir::new(&format!("small_{:?}", std::thread::current().id()));
    let path = tmp.0.join("small.kicad_pcb");
    std::fs::write(&path, BOARD).expect("write board");
    ticad_model::read::load(&path).expect("load board").0
}

// req: REQ_LIB_174
#[test]
fn req_lib_174_dsn_is_registered_generator() {
    let board = small_board();
    let mut registry = Registry::with_defaults();
    register_generators(&mut registry).expect("unique ids");
    let generator = registry.get("dsn").expect("dsn generator");
    assert!(ExporterRegistry::with_builtins().get("dsn").is_some());

    let defs = parse_outputs(None, "[[output]]\ngenerator = \"dsn\"\n", &registry)
        .expect("an output job may name it");
    assert_eq!(defs[0].generator, "dsn");

    let mut sink = Default::default();
    let snapshot = Snapshot::new(Arc::new(board.clone()), "small");
    generator.generate(&snapshot, &Settings::new(), &mut sink).expect("generate");
    let file = &sink.files()[0];
    assert_eq!(file.name, "small.dsn");
    assert_eq!(file.bytes, write_dsn(&board, "small.dsn").unwrap().0.into_bytes());
}

#[test]
fn dsn_export_is_deterministic() {
    let board = small_board();
    let first = write_dsn(&board, "small.dsn").unwrap().0;
    assert_eq!(first, write_dsn(&board.clone(), "small.dsn").unwrap().0);
    for rel in BOARDS {
        if !corpus(rel).exists() {
            return unavailable("dsn_export_is_deterministic", "no corpus board");
        }
        let a = write_dsn(&load(rel), "board.dsn").unwrap().0;
        let b = write_dsn(&load(rel), "board.dsn").unwrap().0;
        assert_eq!(a, b, "{rel}");
    }
}

#[test]
fn dsn_marks_locked_wiring_and_quotes_names() {
    let mut board = small_board();
    let pcb = parse(&write_dsn(&board, "my board (1).dsn").unwrap().0);
    assert_eq!(pcb.arg(1), "my board (1).dsn");
    let types: Vec<&str> =
        pcb.child("wiring").children("wire").map(|w| w.child("type").arg(1)).collect();
    assert_eq!(types, ["protect", "route"]);
    let net = pcb.child("network").child("net");
    assert_eq!(net.arg(1), "Net (A)");
    assert_eq!(net.child("pins").arg(1), "R 1-1");

    // Text a DSN string cannot hold is replaced and reported.
    Arc::make_mut(&mut board.nets)[1] = "a\"b".into();
    let (text, report) = write_dsn(&board, "x.dsn").unwrap();
    assert!(text.contains("a'b"));
    assert!(report.losses.iter().any(|l| l.item.contains("a\"b")));
}

#[test]
fn dsn_keeps_names_apart_after_replacing_characters() {
    let mut board = small_board();
    Arc::make_mut(&mut board.nets)[1] = "a\"b".into();
    Arc::make_mut(&mut board.nets).push("a'b".into());
    let mut pad = board.footprints[0].pads[0].clone();
    pad.number = "2".into();
    pad.net = ticad_model::NetId(2);
    board.footprints[0].pads.push(pad);
    let pcb = parse(&write_dsn(&board, "x.dsn").unwrap().0);
    let names: BTreeSet<&str> = pcb.child("network").children("net").map(|n| n.arg(1)).collect();
    assert_eq!(names.len(), 2, "{names:?}");
}

/// The pad corners of `ref_des.1` in board coordinates (y up, nanometres), rebuilt from the file.
fn read_pad(pcb: &Node, ref_des: &str) -> Vec<(f64, f64)> {
    let library = pcb.child("library");
    let (component, place) = pcb
        .child("placement")
        .children("component")
        .flat_map(|c| c.children("place").map(move |p| (c, p)))
        .find(|(_, p)| p.arg(1) == ref_des)
        .unwrap_or_else(|| panic!("no component {ref_des}"));
    let image = library.children("image").find(|i| i.arg(1) == component.arg(1)).unwrap();
    let pin = image.child("pin");
    let n = pin.items().len();
    let turn = |(x, y): (f64, f64), a: f64| {
        let (sin, cos) = a.to_radians().sin_cos();
        (x * cos - y * sin, x * sin + y * cos)
    };
    let rotate = pin.children("rotate").next().map_or(0.0, |r| r.num(1));
    let stack = library.children("padstack").find(|p| p.arg(1) == pin.arg(1)).unwrap();
    let shape = &stack.child("shape").items()[1];
    assert_eq!(shape.head(), "polygon");
    (3..shape.items().len())
        .step_by(2)
        .map(|i| {
            let (x, y) = turn((shape.num(i), shape.num(i + 1)), rotate);
            let (mut x, y) = (x + pin.num(n - 2), y + pin.num(n - 1));
            if place.arg(4) == "back" {
                x = -x;
            }
            let (x, y) = turn((x, y), place.num(5));
            ((x + place.num(2)) * 1000.0, (y + place.num(3)) * 1000.0)
        })
        .collect()
}

/// An asymmetric pad with a drill offset, on rotated footprints on both sides: every corner the
/// router reads must be a corner of the pad on the board.
// req: REQ_RTE_151
#[test]
fn req_rte_151_dsn_places_pad_shapes_on_both_sides() {
    let mut text = String::from(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "A")"#,
    );
    for (name, side, at) in [("U1", "F", "100 100 30"), ("U2", "B", "120 100 75")] {
        text.push_str(&format!(
            r#"(footprint "Lib:T" (layer "{side}.Cu") (at {at})
    (property "Reference" "{name}" (at 0 0) (layer "{side}.SilkS"))
    (pad "1" thru_hole trapezoid (at 3 1 110) (size 2 1) (rect_delta 0 0.4)
      (drill 0.5 (offset 0.3 0.2)) (layers "*.Cu") (net 1 "A")))"#
        ));
    }
    text.push(')');
    let tmp = TempDir::new("pads");
    let path = tmp.0.join("pads.kicad_pcb");
    std::fs::write(&path, text).expect("write board");
    let board = ticad_model::read::load(&path).expect("load board").0;
    let pcb = parse(&write_dsn(&board, "pads.dsn").expect("export").0);
    assert_on_declared_grid(&pcb, "rotated pads");
    for fp in &board.footprints {
        let want = ticad_model::geom::pad_polygon(&fp.pads[0], 5_000.0);
        let got = read_pad(&pcb, &fp.reference);
        assert_eq!(got.len(), want.len());
        for (x, y) in got {
            assert!(
                want.iter().any(|p| (p.x as f64 - x).abs() < 10.0 && (-p.y as f64 - y).abs() < 10.0),
                "{}: corner {x},{y} of {want:?}",
                fp.reference
            );
        }
    }
}

// req: REQ_RTE_151
#[test]
fn req_rte_151_dsn_export_writes_classes_vias_and_areas() {
    let mut board = small_board();
    let zone = |extra: &str| {
        format!(
            r#"(zone (net 1) (net_name "Net (A)") (layer "F.Cu") (hatch edge 0.5) {extra}
    (connect_pads (clearance 0.5)) (min_thickness 0.25) (fill (thermal_gap 0.5))
    (polygon (pts (xy 101 101) (xy 105 101) (xy 105 105))))"#
        )
    };
    let text = format!(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "") (net 1 "Net (A)")
  {}
  {}
  (zone (net 0) (net_name "") (layer "B.Cu") (hatch edge 0.5) (connect_pads (clearance 0))
    (min_thickness 0.25)
    (keepout (tracks not_allowed) (vias allowed) (pads allowed) (copperpour allowed)
      (footprints allowed))
    (fill (thermal_gap 0.5)) (polygon (pts (xy 92 92) (xy 94 92) (xy 94 94))))
  (via (at 95 105) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1))
  (via (at 96 105) (size 0.8) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1)))"#,
        zone(""),
        zone("(attr (teardrop (type padvia)))"),
    );
    let tmp = TempDir::new("areas");
    let path = tmp.0.join("areas.kicad_pcb");
    std::fs::write(&path, text).expect("write board");
    let extra = ticad_model::read::load(&path).expect("load board").0;
    board.zones = extra.zones.clone();
    board.vias = extra.vias.clone();
    Arc::make_mut(&mut board.rules).netclasses_mut().push(ticad_model::NetClass {
        name: "Power rails".into(),
        clearance: Some(300_000),
        track_width: Some(500_000),
        via_diameter: Some(900_000),
        via_drill: Some(500_000),
        diff_pair_gap: None,
        microvia_diameter: None,
        microvia_drill: None,
        diff_pair_width: None,
        diff_pair_via_gap: None,
        priority: None,
        patterns: vec!["Net*".into()],
    });

    let pcb = parse(&write_dsn(&board, "areas.dsn").expect("export").0);
    let structure = pcb.child("structure");
    // The teardrop is not a plane.
    assert_eq!(structure.children("plane").count(), 1);
    assert_eq!(structure.children("wire_keepout").count(), 1);
    let class = pcb.child("network").child("class");
    assert_eq!(class.arg(1), "Power rails");
    assert_eq!(class.child("rule").child("width").arg(1), "500");
    assert_eq!(class.child("rule").child("clearance").arg(1), "300");
    let via = class.child("circuit").child("use_via").arg(1);
    let declared: Vec<&str> = structure.child("via").items()[1..].iter().map(Node::text).collect();
    assert!(declared.contains(&via), "{via} not in {declared:?}");
    // Same pad size, different drill: the drill is only in the name, so both are kept.
    let used: BTreeSet<&str> = pcb.child("wiring").children("via").map(|v| v.arg(1)).collect();
    assert_eq!(used.len(), 2, "{used:?}");
}
