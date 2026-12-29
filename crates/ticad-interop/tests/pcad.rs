//! Integration tests for the P-CAD ASCII PCB writer (T4.018, REQ_LIB_174).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use ticad_interop::export::pcad::{write_pcad_ascii, PcadExporter};
use ticad_interop::export::{ExportOptions, Exporter, ExporterRegistry};
use ticad_model::{
    Board, GraphicGeom, LayerDef, LayerId, LayerSet, Nm, PadKind, Point, Shape, Track,
    TrackGeom,
};

/// One node of the test's own reader: an atom, a quoted string or a list.
#[derive(Debug)]
enum Node {
    Atom(String),
    List(Vec<Node>),
}

impl Node {
    fn items(&self) -> &[Node] {
        match self {
            Node::List(v) => v,
            Node::Atom(_) => &[],
        }
    }
    fn text(&self) -> &str {
        match self {
            Node::Atom(s) => s,
            Node::List(_) => panic!("expected an atom, got {self:?}"),
        }
    }
    fn head(&self) -> &str {
        match self.items().first() {
            Some(Node::Atom(s)) => s,
            _ => "",
        }
    }
    fn all<'a>(&'a self, head: &'a str) -> impl Iterator<Item = &'a Node> {
        self.items().iter().filter(move |n| n.head() == head)
    }
    fn one<'a>(&'a self, head: &'a str) -> &'a Node {
        self.all(head).next().unwrap_or_else(|| panic!("no ({head}) in {}", self.head()))
    }
    fn arg(&self, i: usize) -> &str {
        self.items()[i + 1].text()
    }
}

/// Parse the whole file into a list of its top-level nodes.
fn read(bytes: &[u8]) -> Node {
    // The file is single-byte (Latin-1).
    let src: String = bytes.iter().map(|&b| b as char).collect();
    let mut stack: Vec<Vec<Node>> = vec![Vec::new()];
    let mut chars = src.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '(' => stack.push(Vec::new()),
            ')' => {
                let list = stack.pop().expect("open list");
                stack.last_mut().expect("unbalanced )").push(Node::List(list));
            }
            '"' => {
                let mut s = String::new();
                loop {
                    match chars.next().expect("unterminated string") {
                        '"' => break,
                        c => s.push(c),
                    }
                }
                stack.last_mut().expect("list").push(Node::Atom(s));
            }
            c if c.is_whitespace() => {}
            c => {
                let mut s = c.to_string();
                while let Some(&n) = chars.peek() {
                    if n.is_whitespace() || n == '(' || n == ')' || n == '"' {
                        break;
                    }
                    s.push(n);
                    chars.next();
                }
                stack.last_mut().expect("list").push(Node::Atom(s));
            }
        }
    }
    assert_eq!(stack.len(), 1, "unbalanced parentheses");
    Node::List(stack.pop().expect("root"))
}

/// A length written as `<decimal>mm`, in nm.
fn mm(s: &str) -> Nm {
    let v: f64 = s.strip_suffix("mm").unwrap_or_else(|| panic!("no unit on {s}")).parse().expect("number");
    (v * 1e6).round() as Nm
}

fn pt(n: &Node) -> (Nm, Nm) {
    let p = n.one("pt");
    (mm(p.arg(0)), mm(p.arg(1)))
}

fn corpus(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/boards")
        .join(name)
}

fn load(rel: &str) -> Board {
    ticad_model::load(corpus(rel)).expect("load corpus board").0
}

const BOARDS: &[&str] = &[
    "pic_programmer/pic_programmer.kicad_pcb",
    "stickhub/StickHub.kicad_pcb",
    "complex_hierarchy/complex_hierarchy.kicad_pcb",
];

/// The signal layer numbers of the design.
fn signal_layers(design: &Node) -> BTreeSet<String> {
    design
        .all("layerDef")
        .filter(|l| l.one("layerType").arg(0) == "Signal")
        .map(|l| l.one("layerNum").arg(0).to_owned())
        .collect()
}

/// Lines and arcs on the signal layers of the design, as routed by the file.
fn routed(design: &Node) -> Vec<&Node> {
    let signal = signal_layers(design);
    design
        .all("layerContents")
        .filter(|c| signal.contains(c.one("layerNumRef").arg(0)))
        .flat_map(|c| c.items())
        .filter(|n| matches!(n.head(), "line" | "triplePointArc"))
        .collect()
}

fn copper_graphic_segments(b: &Board) -> usize {
    b.graphics
        .iter()
        .filter(|g| g.layer.is_copper())
        .map(|g| match &g.geom {
            GraphicGeom::Simple(Shape::Segment { .. } | Shape::Arc { .. }) => 1,
            GraphicGeom::Simple(Shape::Rect { .. }) if !g.filled => 4,
            GraphicGeom::Poly(p) if !g.filled || g.width > 0 => p.len(),
            _ => 0,
        })
        .sum()
}

/// Where the file places every pad of every component, from its pattern and placement.
fn placed_pads(root: &Node) -> BTreeMap<String, Vec<(Nm, Nm)>> {
    let library = root.one("library");
    let patterns: BTreeMap<&str, Vec<(Nm, Nm)>> = library
        .all("patternDefExtended")
        .map(|p| {
            let pads = p.one("patternGraphicsDef").one("multiLayer").all("pad").map(pt).collect();
            (p.arg(0), pads)
        })
        .collect();
    let design = root.one("pcbDesign");
    design
        .one("multiLayer")
        .all("pattern")
        .map(|c| {
            let (x, y) = pt(c);
            let angle: f64 = c.all("rotation").next().map_or(0.0, |r| r.arg(0).parse().expect("angle"));
            let flipped = c.all("isFlipped").next().is_some_and(|f| f.arg(0) == "True");
            // P-CAD rotates, then mirrors: the same as mirroring, then rotating the other way.
            let angle = if flipped { -angle } else { angle };
            let (s, co) = angle.to_radians().sin_cos();
            let pads = patterns[c.one("patternRef").arg(0)]
                .iter()
                .map(|&(px, py)| {
                    let px = if flipped { -px } else { px } as f64;
                    let py = py as f64;
                    (x + (px * co - py * s).round() as Nm, y + (px * s + py * co).round() as Nm)
                })
                .collect();
            (c.one("refDesRef").arg(0).to_owned(), pads)
        })
        .collect()
}

// req: REQ_LIB_174
#[test]
fn req_lib_174_pcad_ascii_export_contains_all_components_nets_and_tracks() {
    let mut flipped_seen = 0;
    for &name in BOARDS {
        let board = load(name);
        let (bytes, report) = write_pcad_ascii(&board, &ExportOptions::default()).expect("export");
        assert!(bytes.starts_with(b"ACCEL_ASCII "), "{name}");
        let root = read(&bytes);
        assert_eq!(root.one("asciiHeader").one("fileUnits").arg(0), "mm");
        let netlist = root.one("netlist");
        let design = root.one("pcbDesign");
        let library = root.one("library");

        // Components.
        let insts: BTreeSet<&str> = netlist.all("compInst").map(|c| c.arg(0)).collect();
        assert_eq!(insts.len(), board.footprints.len(), "{name}: compInst");
        assert_eq!(netlist.all("compInst").count(), board.footprints.len());
        let placed: Vec<&Node> = design.one("multiLayer").all("pattern").collect();
        assert_eq!(placed.len(), board.footprints.len(), "{name}: placements");
        flipped_seen += placed.iter().filter(|p| p.all("isFlipped").next().is_some()).count();

        // Nets, and one node per connected pad.
        let nets = board.nets.iter().filter(|n| !n.is_empty()).count();
        assert_eq!(netlist.all("net").count(), nets, "{name}: nets");
        let connected = board
            .footprints
            .iter()
            .flat_map(|f| &f.pads)
            .filter(|p| !p.net.is_none() && p.kind != PadKind::Aperture)
            .count();
        let nodes: Vec<&Node> = netlist.all("net").flat_map(|n| n.all("node")).collect();
        assert_eq!(nodes.len(), connected, "{name}: net nodes");
        assert!(nodes.iter().all(|n| insts.contains(n.arg(0))), "{name}: node component");

        // Every node names a pin of the component's definition.
        let pins: BTreeMap<&str, BTreeSet<&str>> = library
            .all("compDef")
            .map(|d| (d.arg(0), d.all("compPin").map(|p| p.arg(0)).collect()))
            .collect();
        let comp_ref: BTreeMap<&str, &str> =
            netlist.all("compInst").map(|c| (c.arg(0), c.one("compRef").arg(0))).collect();
        for n in &nodes {
            assert!(pins[comp_ref[n.arg(0)]].contains(n.arg(1)), "{name}: pin {n:?}");
        }

        // Each net connects the components that the board connects it to, once for each pad.
        let mut in_file: Vec<(&str, &str)> = netlist
            .all("net")
            .flat_map(|net| net.all("node").map(move |n| (net.arg(0), n.arg(0))))
            .collect();
        let mut on_board: Vec<(&str, &str)> = board
            .footprints
            .iter()
            .flat_map(|f| f.pads.iter().map(move |p| (f, p)))
            .filter(|(_, p)| !p.net.is_none() && p.kind != PadKind::Aperture)
            .map(|(f, p)| (board.nets[p.net.0 as usize].as_str(), f.reference.as_str()))
            .collect();
        in_file.sort_unstable();
        on_board.sort_unstable();
        assert_eq!(in_file, on_board, "{name}: net membership");

        // Every visible reference designator is on the board as text.
        let texts: BTreeSet<&str> = design
            .all("layerContents")
            .flat_map(|c| c.all("text"))
            .map(|t| t.arg(1))
            .collect();
        for fp in board.footprints.iter() {
            if fp.field("Reference").is_some_and(|f| f.visible) {
                assert!(texts.contains(fp.reference.as_str()), "{name}: {} text", fp.reference);
            }
        }

        // Tracks and vias.
        let lines = routed(design);
        assert_eq!(lines.len(), board.tracks.len() + copper_graphic_segments(&board), "{name}: tracks");
        let with_net = lines.iter().filter(|l| l.all("netNameRef").next().is_some()).count();
        assert!(with_net >= board.tracks.iter().filter(|t| !t.net.is_none()).count());
        assert_eq!(design.one("multiLayer").all("via").count(), board.vias.len(), "{name}: vias");

        // Every style and pattern a placement or pad names is defined.
        let styles: BTreeSet<&str> = library.all("padStyleDef").map(|s| s.arg(0)).collect();
        for p in library.all("patternDefExtended") {
            for pad in p.one("patternGraphicsDef").one("multiLayer").all("pad") {
                assert!(styles.contains(pad.one("padStyleRef").arg(0)), "{name}");
            }
        }
        let via_styles: BTreeSet<&str> = library.all("viaStyleDef").map(|s| s.arg(0)).collect();
        assert!(design.one("multiLayer").all("via").all(|v| via_styles.contains(v.one("viaStyleRef").arg(0))));
        let text_styles: BTreeSet<&str> = library.all("textStyleDef").map(|s| s.arg(0)).collect();
        for c in design.all("layerContents") {
            for t in c.all("text") {
                assert!(text_styles.contains(t.one("textStyleRef").arg(0)), "{name}");
            }
        }

        // The pattern and its placement put each pad where it is on the board. The file's
        // coordinates are y-up and shifted by one offset for the whole board.
        let pads = placed_pads(&root);
        let mut offset = None;
        for fp in board.footprints.iter().filter(|f| !f.reference.is_empty()) {
            let here: Vec<Point> = fp.pads.iter().filter(|p| p.kind != PadKind::Aperture).map(|p| p.pos).collect();
            if board.footprints.iter().filter(|f| f.reference == fp.reference).count() > 1 {
                continue;
            }
            let there = &pads[&fp.reference];
            assert_eq!(there.len(), here.len(), "{name}: {}", fp.reference);
            for (h, t) in here.iter().zip(there) {
                let o = *offset.get_or_insert((t.0 - h.x, t.1 + h.y));
                let err = (t.0 - h.x - o.0).abs().max((t.1 + h.y - o.1).abs());
                assert!(err <= 200, "{name}: {} pad off by {err} nm", fp.reference);
            }
        }
        assert!(report.exported_objects >= board.footprints.len() + board.tracks.len());
    }
    assert!(flipped_seen > 0, "no back-side component in the test boards");
}

#[test]
fn pcad_export_is_deterministic() {
    for &name in BOARDS {
        let options = ExportOptions::default();
        let (a, ra) = write_pcad_ascii(&load(name), &options).expect("export");
        let (b, rb) = write_pcad_ascii(&load(name), &options).expect("export");
        assert_eq!(a, b, "{name}");
        assert_eq!(ra.to_text(), rb.to_text(), "{name}");
    }
}

/// A two-layer board with one inner layer, a back-side part and the objects P-CAD lacks.
fn small_board() -> Board {
    let mut b = Board::default();
    for id in [LayerId::F_CU, LayerId::inner(1), LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    b.nets = std::sync::Arc::new(vec![String::new(), "A \"q\" (1)".into()]);
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a: Point::new(1_000_001, 2_000_000), b: Point::new(3_000_000, 2_000_000) },
        width: 250_000,
        layer: LayerId::inner(1),
        net: ticad_model::NetId(1),
        locked: false,
        uuid: "t1".into(),
    });
    let mut fp = load(BOARDS[0]).footprints.iter().next().expect("footprint").clone();
    fp.lib_id = "Lib:Part".into();
    fp.reference = "R1".into();
    fp.layer = LayerId::F_CU;
    fp.pads.clear();
    fp.graphics.clear();
    fp.zones.clear();
    b.footprints.push(fp.clone());
    fp.set_prop("MPN", "X-1");
    fp.attrs.dnp = true;
    b.footprints.push(fp);
    b.dimensions.push(ticad_model::annot::Dimension::radial(
        "d1",
        ticad_model::annot::DimKind::Radius,
        ticad_model::annot::Anchor::RefPoint { name: "p".into() },
        None,
        1_000_000,
    ));
    let mut zone = ticad_model::Zone {
        net: ticad_model::NetId(1),
        layers: LayerSet::single(LayerId::F_CU),
        name: String::new(),
        priority: 0,
        outline: vec![vec![Point::new(0, 0), Point::new(5_000_000, 0), Point::new(5_000_000, 5_000_000)]],
        fills: Default::default(),
        clearance: 200_000,
        min_thickness: 250_000,
        thermal_gap: 500_000,
        thermal_bridge_width: 500_000,
        keepout: None,
        pad_connection: Default::default(),
        island_removal: 0,
        min_island_area: 0.0,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: "z1".into(),
    };
    b.zones.push(zone.clone());
    zone.uuid = "z2".into();
    zone.keepout = Some(ticad_model::Keepout { tracks: true, ..Default::default() });
    b.zones.push(zone);
    b
}

#[test]
fn pcad_export_numbers_layers_and_reports_what_it_cannot_write() {
    let board = small_board();
    let (bytes, report) = write_pcad_ascii(&board, &ExportOptions::default()).expect("export");
    let root = read(&bytes);
    let design = root.one("pcbDesign");
    let layers: BTreeMap<&str, &str> =
        design.all("layerDef").map(|l| (l.arg(0), l.one("layerNum").arg(0))).collect();
    for (name, num) in [("Top", "1"), ("Bottom", "2"), ("Board", "3"), ("Top Silk", "6"), ("In1.Cu", "12")] {
        assert_eq!(layers[name], num, "{name}");
    }
    let inner = design
        .all("layerContents")
        .find(|c| c.one("layerNumRef").arg(0) == "12")
        .expect("inner layer contents");
    let line = inner.one("line");
    // Exact to the nanometre, and the quote in the net name is replaced.
    let ends: Vec<(Nm, Nm)> = line.all("pt").map(|p| (mm(p.arg(0)), mm(p.arg(1)))).collect();
    assert_eq!(ends[1].0 - ends[0].0, 1_999_999);
    assert_eq!(line.one("width").arg(0), "0.25mm");
    assert_eq!(line.one("netNameRef").arg(0), "A 'q' (1)");
    let top = design.all("layerContents").find(|c| c.one("layerNumRef").arg(0) == "1").expect("top");
    assert_eq!(top.all("copperPour95").count(), 1);
    assert_eq!(top.all("polyKeepOut").count(), 1);
    // The duplicated designator is made unique.
    let insts: Vec<&str> = root.one("netlist").all("compInst").map(|c| c.arg(0)).collect();
    assert_eq!(insts, ["R1", "R1_2"]);
    let text = report.to_text();
    for what in ["dimension:d1", "zone:z1", "component:R1_2", "component fields (", "do-not-populate components (1)"] {
        assert!(text.contains(what), "{what} not reported:\n{text}");
    }
}

#[test]
fn pcad_export_writes_back_side_rotation_for_rotate_then_mirror() {
    let board = back_side_board();
    let (bytes, _) = write_pcad_ascii(&board, &ExportOptions::default()).expect("export");
    let root = read(&bytes);
    let placed: Vec<&Node> = root.one("pcbDesign").one("multiLayer").all("pattern").collect();
    let pads = placed_pads(&root);
    for fp in board.footprints.iter() {
        let c = placed
            .iter()
            .find(|c| c.one("refDesRef").arg(0) == fp.reference)
            .expect("placement");
        assert_eq!(c.one("isFlipped").arg(0), "True");
        // KiCad 90 is P-CAD 180 - 90, and KiCad 30 is 180 - 30.
        let rotation = if fp.reference == "R1" { "90.0000" } else { "150.0000" };
        assert_eq!(c.one("rotation").arg(0), rotation, "{}", fp.reference);
        let at = pt(c);
        for (pad, there) in fp.pads.iter().zip(&pads[&fp.reference]) {
            let (dx, dy) = (there.0 - at.0, there.1 - at.1);
            let (ex, ey) = (pad.pos.x - fp.pos.x, fp.pos.y - pad.pos.y);
            assert!(
                (dx - ex).abs() <= 200 && (dy - ey).abs() <= 200,
                "{}: pad at ({dx}, {dy}), board has ({ex}, {ey})",
                fp.reference
            );
        }
        assert_eq!(pads[&fp.reference].len(), fp.pads.len());
    }
}

/// Two back-side parts, at 90 and 30 degrees, with pads that no half turn maps onto themselves.
fn back_side_board() -> Board {
    let mut b = Board::default();
    for id in [LayerId::F_CU, LayerId::B_CU] {
        b.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
    }
    let corpus_board = load(BOARDS[0]);
    let mut fp = corpus_board
        .footprints
        .iter()
        .find(|f| f.pads.len() >= 2 && f.pads.iter().all(|p| p.kind != PadKind::Aperture))
        .expect("footprint with pads")
        .clone();
    fp.lib_id = "Lib:Part".into();
    fp.layer = LayerId::B_CU;
    fp.pos = Point::new(20_000_000, 30_000_000);
    fp.graphics.clear();
    fp.zones.clear();
    fp.pads.truncate(2);
    for (reference, angle, offsets) in [
        ("R1", 90.0, [(1_000_000, 0), (0, 2_000_000)]),
        ("R2", 30.0, [(3_000_000, 500_000), (-1_000_000, -2_000_000)]),
    ] {
        fp.reference = reference.into();
        fp.angle = angle;
        for (pad, (x, y)) in fp.pads.iter_mut().zip(offsets) {
            pad.pos = Point::new(fp.pos.x + x, fp.pos.y + y);
        }
        b.footprints.push(fp.clone());
    }
    b
}

/// Prints `PAD <reference> <x> <y>`, relative to the footprint, for a P-CAD file that KiCad's
/// importer reads. Exit status 3 means pcbnew is not importable.
const KICAD_PADS: &str = r#"
import sys
try:
    import pcbnew
except ImportError:
    sys.exit(3)
b = pcbnew.PCB_IO_MGR.Load(pcbnew.PCB_IO_MGR.PCAD, sys.argv[1])
for f in b.GetFootprints():
    o = f.GetPosition()
    for p in f.Pads():
        q = p.GetPosition()
        print("PAD", f.GetReference(), q.x - o.x, q.y - o.y)
"#;

#[test]
fn pcad_export_back_side_pads_match_kicad_importer() {
    let board = back_side_board();
    let path = std::env::temp_dir().join(format!("ticad-pcad-{}.pcb", std::process::id()));
    PcadExporter.export(&board, &path, &ExportOptions::default()).expect("export");
    let out = std::process::Command::new("python3")
        .args(["-I", "-c", KICAD_PADS])
        .arg(&path)
        .output();
    let _ = std::fs::remove_file(&path);
    let Some(out) = out.ok().filter(|o| o.status.code() != Some(3)) else {
        assert!(
            std::env::var_os("TICAD_NO_CORPUS").is_some(),
            "pcbnew not importable; install KiCad or set TICAD_NO_CORPUS=1 to skip"
        );
        eprintln!("pcbnew not importable; skipped because TICAD_NO_CORPUS is set");
        return;
    };
    assert!(out.status.success(), "pcbnew failed: {}", String::from_utf8_lossy(&out.stderr));
    let stdout = String::from_utf8_lossy(&out.stdout);
    for fp in board.footprints.iter() {
        let theirs: Vec<(Nm, Nm)> = stdout
            .lines()
            .filter_map(|l| {
                let mut w = l.split_whitespace();
                (w.next() == Some("PAD") && w.next() == Some(fp.reference.as_str())).then(|| {
                    let mut n = || w.next().expect("number").parse::<Nm>().expect("number");
                    (n(), n())
                })
            })
            .collect();
        assert_eq!(theirs.len(), fp.pads.len(), "{}: {stdout}", fp.reference);
        for pad in &fp.pads {
            let (x, y) = (pad.pos.x - fp.pos.x, pad.pos.y - fp.pos.y);
            assert!(
                theirs.iter().any(|t| (t.0 - x).abs() <= 1_000 && (t.1 - y).abs() <= 1_000),
                "{}: no KiCad pad at ({x}, {y}): {theirs:?}",
                fp.reference
            );
        }
    }
}

#[test]
fn pcad_exporter_is_registered() {
    let reg = ExporterRegistry::with_builtins();
    assert_eq!(reg.get("PCAD").map(|e| e.id()), Some(PcadExporter.id()));
}
