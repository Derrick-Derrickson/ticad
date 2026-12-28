//! Report framework and board statistics tests (REQ_RUL_181, REQ_RUL_182, ARCH_OUT_012).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use ticad_edit::commands::registry;
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_fab::framework::{OutputSink, Registry, Settings, Snapshot};
use ticad_fab::report::{statistics, Report};
use ticad_model::Board;

/// A 50 x 30 mm two-layer board with a 10 x 5 mm cut-out. R1 (SMD, top), R2 (SMD, bottom),
/// J1 (through-hole, top), H1 (non-plated hole) and one via. Net A is unrouted, net B is routed,
/// and a track without a net runs 0.235 mm from net B's.
const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "test")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "A") (net 2 "B") (net 3 "GND")
  (gr_rect (start 0 0) (end 50 30) (stroke (width 0.1)) (fill none) (layer "Edge.Cuts") (uuid "e1"))
  (gr_rect (start 30 3) (end 40 8) (stroke (width 0.1)) (fill none) (layer "Edge.Cuts") (uuid "e2"))
  (footprint "t:R" (layer "F.Cu") (uuid "r1") (at 10 10)
    (property "Reference" "R1") (property "Value" "1k") (attr smd)
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "F.Cu") (net 1 "A") (uuid "r1p1"))
    (pad "2" smd rect (at 1 0) (size 1 1) (layers "F.Cu") (net 2 "B") (uuid "r1p2")))
  (footprint "t:R" (layer "B.Cu") (uuid "r2") (at 20 25)
    (property "Reference" "R2") (property "Value" "2k2") (attr smd)
    (pad "1" smd rect (at -1 0) (size 1 1) (layers "B.Cu") (net 1 "A") (uuid "r2p1"))
    (pad "2" smd rect (at 1 0) (size 1 1) (layers "B.Cu") (net 3 "GND") (uuid "r2p2")))
  (footprint "t:J" (layer "F.Cu") (uuid "j1") (at 20 10)
    (property "Reference" "J1") (property "Value" "CONN, 2") (attr through_hole)
    (pad "1" thru_hole circle (at 0 0) (size 2 2) (drill 1) (layers "*.Cu") (net 1 "A") (uuid "j1p1"))
    (pad "2" thru_hole circle (at 0 2.54) (size 2 2) (drill 1) (layers "*.Cu") (net 2 "B") (uuid "j1p2")))
  (footprint "t:H" (layer "F.Cu") (uuid "h1") (at 40 20)
    (property "Reference" "H1") (property "Value" "hole")
    (pad "" np_thru_hole circle (at 0 0) (size 3 3) (drill 3) (layers "*.Cu") (uuid "h1p1")))
  (via (at 30 20) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "v1"))
  (segment (start 11 10) (end 11 12.54) (width 0.25) (layer "F.Cu") (net 2) (uuid "t1"))
  (segment (start 11 12.54) (end 20 12.54) (width 0.25) (layer "F.Cu") (net 2) (uuid "t2"))
  (segment (start 12 13) (end 18 13) (width 0.2) (layer "F.Cu") (net 0) (uuid "t3"))
)
"#;

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("ticad-report-stats-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn board(&self) -> PathBuf {
        let p = self.0.join("board.kicad_pcb");
        std::fs::write(&p, BOARD).unwrap();
        p
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A test that found no corpus board or no pcbnew: fails, unless `TICAD_NO_CORPUS=1` is set, in
/// which case the skip is printed.
fn skip_or_fail(why: &str) {
    if std::env::var_os("TICAD_NO_CORPUS").is_some() {
        eprintln!("{why}; skipped because TICAD_NO_CORPUS is set");
        return;
    }
    panic!("{why}; provide the corpus (or pcbnew) or set TICAD_NO_CORPUS=1 to skip");
}

fn assert_rows(r: &Report, section: &str, expected: &[(&str, &str)]) {
    for (item, value) in expected {
        assert_eq!(r.value(section, item), Some(*value), "{section} / {item}\n{}", r.text());
    }
}

fn assert_area(r: &Report, item: &str, expected: f64) {
    let got: f64 = r.value("Copper area", item).unwrap().parse().unwrap();
    assert!((got - expected).abs() < 0.02, "{item}: {got} != {expected}");
}

fn hand_counted_board() {
    let dir = Scratch::new("hand");
    let (board, _) = ticad_model::load(dir.board()).unwrap();
    let r = statistics(&board, None);
    assert_rows(&r, "Board", &[("Width", "50.0000"), ("Height", "30.0000"), ("Area", "1450.0000"), ("Stack thickness", "1.6000"), ("Copper layers", "2")]);
    assert_rows(&r, "Components", &[("THT, top", "1"), ("THT, bottom", "0"), ("SMD, top", "1"), ("SMD, bottom", "1"), ("Other, top", "1"), ("Total", "4")]);
    assert_rows(&r, "Pads", &[("Through-hole", "2"), ("SMD", "4"), ("Non-plated hole", "1"), ("Total", "7")]);
    assert_rows(&r, "Vias", &[("Through", "1"), ("Blind", "0"), ("Total", "1")]);
    assert_rows(&r, "Nets", &[("Total", "3")]);
    assert_rows(&r, "Holes", &[("Plated", "3"), ("Non-plated", "1"), ("Total", "4")]);
    assert_rows(
        &r,
        "Drill table",
        &[("PTH round 0.3000 mm, F.Cu to B.Cu", "1"), ("PTH round 1.0000 mm, F.Cu to B.Cu", "2"), ("NPTH round 3.0000 mm, F.Cu to B.Cu", "1")],
    );
    // B.Cu: two 1 mm² pads, two 2 mm pads with 1 mm holes, one 0.6 mm via with a 0.3 mm hole.
    let b_cu = 2.0 + 2.0 * std::f64::consts::PI * 0.75 + std::f64::consts::PI * (0.09 - 0.0225);
    assert_area(&r, "B.Cu", b_cu);
    // F.Cu has the same pads and via, 2.5073 mm² of net B's track outside its pads and the
    // 6 x 0.2 mm track with round ends.
    let f_cu = b_cu + 2.5073 + 1.2 + std::f64::consts::PI * 0.01;
    assert_area(&r, "F.Cu", f_cu);
    assert_area(&r, "Total", f_cu + b_cu);
    assert_rows(&r, "Minimum used", &[("Track width", "0.2000"), ("Clearance", "0.2350"), ("Drill", "0.3000")]);
    assert_rows(&r, "Routing", &[("Connections", "3"), ("Unrouted", "2"), ("Completion", "33.3")]);

    let selection: Vec<String> = ["r1", "t1", "t2", "v1"].map(String::from).to_vec();
    let s = statistics(&board, Some(&selection));
    assert_rows(&s, "Components", &[("SMD, top", "1"), ("SMD, bottom", "0"), ("Total", "1")]);
    assert_rows(&s, "Pads", &[("SMD", "2"), ("Total", "2")]);
    assert_rows(&s, "Vias", &[("Through", "1"), ("Total", "1")]);
    assert_rows(&s, "Nets", &[("Total", "2")]);
    assert_rows(&s, "Holes", &[("Plated", "1"), ("Non-plated", "0")]);
    // R1's pads from x 8.5, and the via to x 30.3, y 20.3.
    assert_rows(&s, "Board", &[("Width", "21.8000"), ("Height", "10.8000")]);
    assert_rows(&s, "Minimum used", &[("Track width", "0.2500"), ("Clearance", "0.2350"), ("Drill", "0.3000")]);
    assert_rows(&s, "Routing", &[("Connections", "3"), ("Unrouted", "2")]);

    // A selected pad counts without its footprint.
    let one_pad = statistics(&board, Some(&["j1p1".to_string()]));
    assert_rows(&one_pad, "Pads", &[("Through-hole", "1"), ("Total", "1")]);
    assert_rows(&one_pad, "Components", &[("Total", "0")]);
    assert_rows(&one_pad, "Holes", &[("Total", "1")]);
    assert_rows(&one_pad, "Minimum used", &[("Track width", "-"), ("Clearance", "-")]);

    // A selected group stands for its members, nested groups included.
    let grouped = format!(
        "{}  (group \"in\" (uuid \"g1\") (members \"t1\" \"t2\" \"v1\"))\n  (group \"out\" (uuid \"g2\") (members \"r1\" \"g1\"))\n)\n",
        BOARD.trim_end().strip_suffix(')').unwrap()
    );
    std::fs::write(dir.0.join("grouped.kicad_pcb"), grouped).unwrap();
    let (grouped, _) = ticad_model::load(dir.0.join("grouped.kicad_pcb")).unwrap();
    assert_eq!(statistics(&grouped, Some(&["g2".to_string()])), s);

    // The box of a selection takes in graphics, here an edge of the outline and its cut-out.
    let drawn = statistics(&board, Some(&["e2".to_string()]));
    assert_rows(&drawn, "Board", &[("Width", "10.1000"), ("Height", "5.1000")]);

    // A stored zone fill around the via: 8 x 8 mm with a 2 x 2 mm cut-out, the cut-out joined to
    // the outline by a slit as KiCad stores it. The cut-out is not copper.
    let zoned = format!(
        "{}  (zone (net 3) (net_name \"GND\") (layer \"B.Cu\") (uuid \"z1\")
    (polygon (pts (xy 26 16) (xy 34 16) (xy 34 24) (xy 26 24)))
    (filled_polygon (layer \"B.Cu\") (pts (xy 26 16) (xy 34 16) (xy 34 24) (xy 26 24)
      (xy 26 19) (xy 29 19) (xy 29 21) (xy 31 21) (xy 31 19) (xy 29 19) (xy 26 19))))\n)\n",
        BOARD.trim_end().strip_suffix(')').unwrap()
    );
    std::fs::write(dir.0.join("zoned.kicad_pcb"), zoned).unwrap();
    let (zoned, _) = ticad_model::load(dir.0.join("zoned.kicad_pcb")).unwrap();
    let filled = statistics(&zoned, None);
    assert_area(&filled, "F.Cu", f_cu);
    assert_area(&filled, "B.Cu", b_cu + 60.0);
    assert_area(&filled, "Total", f_cu + b_cu + 60.0);
    let zone_only = statistics(&zoned, Some(&["z1".to_string()]));
    assert_area(&zone_only, "F.Cu", 0.0);
    assert_area(&zone_only, "B.Cu", 60.0);
    assert_area(&zone_only, "Total", 60.0);
    assert_rows(&zone_only, "Nets", &[("Total", "1")]);
    assert_rows(&zone_only, "Board", &[("Width", "8.0000"), ("Height", "8.0000")]);

    // A counterbore is in the drill table, and is not a further hole.
    let bored = BOARD.replace("(drill 3)", "(drill 3) (front_post_machining counterbore (size 5) (depth 1))");
    std::fs::write(dir.0.join("bored.kicad_pcb"), bored).unwrap();
    let (bored, _) = ticad_model::load(dir.0.join("bored.kicad_pcb")).unwrap();
    let cbore = statistics(&bored, None);
    assert_rows(&cbore, "Holes", &[("Plated", "3"), ("Non-plated", "1"), ("Total", "4")]);
    assert_rows(&cbore, "Drill table", &[("NPTH round 3.0000 mm, F.Cu to B.Cu", "1"), ("counterbore 5.0000 mm, F.Cu", "1")]);

    // Identical at every thread count.
    for threads in [1, 8] {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
        assert_eq!(pool.install(|| statistics(&board, None)), r, "{threads} threads");
    }
}

/// What KiCad itself counts on a board, one `name value` per line.
const KICAD_DUMP: &str = r#"
import sys
try:
    import pcbnew
except ImportError:
    sys.exit(3)
b = pcbnew.LoadBoard(sys.argv[1])
fps = list(b.GetFootprints())
for name, mask in (("THT", pcbnew.FP_THROUGH_HOLE), ("SMD", pcbnew.FP_SMD), ("Other", 0)):
    for side, flipped in (("top", False), ("bottom", True)):
        n = 0
        for f in fps:
            a = f.GetAttributes() & (pcbnew.FP_THROUGH_HOLE | pcbnew.FP_SMD)
            n += bool(f.IsFlipped()) == flipped and (bool(a & mask) if mask else a == 0)
        print(f"Components|{name}, {side}|{n}")
pads = [p for f in fps for p in f.Pads()]
for name, attr in (("Through-hole", pcbnew.PAD_ATTRIB_PTH), ("SMD", pcbnew.PAD_ATTRIB_SMD),
                   ("Edge connector", pcbnew.PAD_ATTRIB_CONN), ("Non-plated hole", pcbnew.PAD_ATTRIB_NPTH)):
    # KiCad has no aperture attribute: an aperture pad is one without copper.
    print(f"Pads|{name}|{sum(p.GetAttribute() == attr and (p.IsOnCopperLayer() or p.HasHole()) for p in pads)}")
tracks = list(b.GetTracks())
vias = [t for t in tracks if t.Type() == pcbnew.PCB_VIA_T]
print(f"Vias|Total|{len(vias)}")
print(f"Holes|Total|{len(vias) + sum(p.HasHole() for p in pads)}")
widths = [t.GetWidth() for t in tracks if t.Type() != pcbnew.PCB_VIA_T]
if widths:
    print(f"Minimum used|Track width|{min(widths) / 1e6:.4f}")
# The box of the board edges, line widths included, in nm.
edges = b.GetBoardEdgesBoundingBox()
print(f"Edges|Width|{edges.GetWidth()}")
print(f"Edges|Height|{edges.GetHeight()}")
"#;

fn corpus_boards() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    for rel in ["pic_programmer/pic_programmer.kicad_pcb", "ecc83/ecc83-pp.kicad_pcb", "video/video.kicad_pcb", "interf_u/interf_u.kicad_pcb"] {
        let path = root.join(rel);
        if !path.exists() {
            skip_or_fail(&format!("corpus board {rel} is missing"));
            continue;
        }
        // KiCad may write beside the board it loads, so it gets a copy.
        let dir = Scratch::new("corpus");
        let copy = dir.0.join("board.kicad_pcb");
        std::fs::copy(&path, &copy).unwrap();
        let project = path.with_extension("kicad_pro");
        if project.exists() {
            std::fs::write(copy.with_extension("kicad_pro"), std::fs::read(project).unwrap()).unwrap();
        }
        let (board, _) = ticad_model::load(&copy).unwrap();
        let r = statistics(&board, None);
        check_against_file(&board, &std::fs::read_to_string(&path).unwrap(), &r, rel);
        for threads in [1, 8] {
            let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
            assert_eq!(pool.install(|| statistics(&board, None)), r, "{rel}: {threads} threads");
        }

        let out = Command::new("python3").args(["-I", "-c", KICAD_DUMP]).arg(&copy).output();
        // The script exits with 3 without pcbnew; any other failure is a fault in it.
        let Some(out) = out.ok().filter(|o| o.status.code() != Some(3)) else {
            skip_or_fail("pcbnew is not available to count the corpus boards");
            continue;
        };
        assert!(out.status.success(), "{rel}: pcbnew failed: {}", String::from_utf8_lossy(&out.stderr));
        for line in String::from_utf8(out.stdout).unwrap().lines().filter(|l| l.contains('|')) {
            let mut f = line.split('|');
            let (section, item, value) = (f.next().unwrap(), f.next().unwrap(), f.next().unwrap());
            if section == "Edges" {
                assert_outline_size(&r, item, value.parse().unwrap(), rel);
                continue;
            }
            assert_eq!(r.value(section, item), Some(value), "{rel}: {section} / {item} differs from KiCad");
        }
    }
}

/// The counts again, from the file's own nodes, so that they are checked where KiCad is missing.
fn check_against_file(board: &Board, file: &str, r: &Report, rel: &str) {
    let root = ticad_sexpr::parse(file).unwrap();
    let count = |section: &str, item: &str| r.value(section, item).unwrap().parse::<usize>().unwrap();
    let footprints = root.children("footprint").count();
    let pads: usize = root.children("footprint").map(|f| f.children("pad").count()).sum();
    let holes: usize = root.children("footprint").flat_map(|f| f.children("pad")).filter(|p| p.child("drill").is_some()).count();
    let vias = root.children("via").count();
    assert_eq!(count("Components", "Total"), footprints, "{rel}: footprints");
    assert_eq!(count("Pads", "Total"), pads, "{rel}: pads");
    assert_eq!(count("Vias", "Total"), vias, "{rel}: vias");
    assert_eq!(count("Holes", "Total"), vias + holes, "{rel}: holes");
    let bb = board.bbox();
    assert_outline_size(r, "Width", bb.width(), rel);
    assert_outline_size(r, "Height", bb.height(), rel);
}

/// The report's outline width or height against that of the stroked outline's box, in nm. The
/// outline's centre line lies inside that box, by one line width.
fn assert_outline_size(r: &Report, item: &str, stroked: i64, rel: &str) {
    let got = r.value("Board", item).unwrap();
    let diff = stroked as f64 / 1e6 - got.parse::<f64>().unwrap();
    assert!((-0.001..=0.5).contains(&diff), "{rel}: outline {item} {got} against {stroked}");
}

// req: REQ_RUL_181
#[test]
fn req_rul_181_board_statistics_whole_board_and_selection() {
    hand_counted_board();
    corpus_boards();
}

/// Fields of one CSV line.
fn csv_fields(line: &str) -> Vec<String> {
    let mut fields = vec![String::new()];
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => fields.last_mut().unwrap().push(chars.next().unwrap()),
            '"' => quoted = !quoted,
            ',' if !quoted => fields.push(String::new()),
            c => fields.last_mut().unwrap().push(c),
        }
    }
    fields
}

// req: REQ_RUL_182
#[test]
fn req_rul_182_statistics_export_to_file() {
    let dir = Scratch::new("export");
    let reg = registry();
    let mut eng = Engine::new();
    eng.open(&dir.board()).unwrap();
    let run = |eng: &mut Engine, pairs: &[(&str, &str)]| {
        let mut p = Params::new();
        for (k, v) in pairs {
            p.0.insert((*k).into(), Value::Text((*v).into()));
        }
        reg.invoke(eng, "report.run", p)
    };
    let (board, _) = ticad_model::load(dir.board()).unwrap();
    let expected = statistics(&board, None);

    let txt = dir.0.join("stats.txt");
    let r = run(&mut eng, &[("kind", "statistics"), ("file", txt.to_str().unwrap())]);
    assert!(!r.is_error, "{}", r.text);
    let text = std::fs::read_to_string(&txt).unwrap();
    assert_eq!(text, expected.text());
    assert!(text.contains("Width"), "{text}");
    assert!(text.contains("50.0000 mm"), "{text}");

    let csv = dir.0.join("stats.csv");
    let r = run(&mut eng, &[("kind", "statistics"), ("file", csv.to_str().unwrap())]);
    assert!(!r.is_error, "{}", r.text);
    let body = std::fs::read_to_string(&csv).unwrap();
    let mut lines = body.lines().map(csv_fields);
    assert_eq!(lines.next().unwrap(), expected.columns);
    assert_eq!(lines.collect::<Vec<_>>(), expected.rows);

    let r = run(&mut eng, &[("kind", "statistics"), ("format", "json")]);
    let json: serde_json::Value = serde_json::from_str(&r.text).unwrap();
    assert_eq!(json["rows"], serde_json::json!(expected.rows));

    // The table object holds the same cells.
    let table = expected.table();
    assert_eq!(table.columns(), 4);
    assert_eq!(table.rows(), expected.rows.len() + 1);
    assert_eq!(table.cell(1, 2).unwrap().text, expected.rows[0][2]);

    // The output generator writes the same file, and a quoted value survives CSV.
    let mut settings = Settings::new();
    settings.set("format", toml::Value::String("csv".into()));
    let mut sink = OutputSink::new();
    let snapshot = Snapshot::new(Arc::new(board), "board");
    let registry = Registry::with_defaults();
    registry.get("report_statistics").unwrap().generate(&snapshot, &settings, &mut sink).unwrap();
    assert_eq!(sink.files()[0].name, "board-statistics.csv");
    assert_eq!(sink.files()[0].bytes, body.as_bytes());
    let footprints = run(&mut eng, &[("kind", "footprints"), ("format", "csv")]);
    assert!(footprints.text.lines().map(csv_fields).any(|f| f[1] == "CONN, 2"), "{}", footprints.text);

    // Unrouted lengths have four decimals in the rows; the text keeps the reply's two.
    let unrouted = run(&mut eng, &[("kind", "unrouted"), ("format", "csv")]);
    assert!(unrouted.text.lines().map(csv_fields).any(|f| f == ["A", "J1.1@20,10", "R1.1@9,10", "11.0000"]), "{}", unrouted.text);
    let unrouted = run(&mut eng, &[("kind", "unrouted"), ("format", "json")]);
    let json: serde_json::Value = serde_json::from_str(&unrouted.text).unwrap();
    assert!(json["rows"].as_array().unwrap().contains(&serde_json::json!(["A", "J1.1@20,10", "R1.1@9,10", "11.0000"])), "{}", unrouted.text);
    let unrouted = run(&mut eng, &[("kind", "unrouted")]);
    assert!(unrouted.text.contains("(11.00 mm)"), "{}", unrouted.text);

    // The selection scope needs a selection.
    let r = run(&mut eng, &[("kind", "statistics"), ("scope", "selection")]);
    assert!(r.is_error, "{}", r.text);
    reg.selection().replace(["r1".to_string()]);
    let r = run(&mut eng, &[("kind", "statistics"), ("scope", "selection"), ("format", "csv")]);
    assert!(r.text.contains("Components,\"SMD, top\",1,"), "{}", r.text);
    let r = run(&mut eng, &[("kind", "nonsense")]);
    assert!(r.is_error);
}

#[test]
fn existing_info_reply_unchanged() {
    let dir = Scratch::new("info");
    let path = dir.board();
    let mut eng = Engine::new();
    eng.open(&path).unwrap();
    let info = format!("board: {}\n{INFO}", path.display());
    assert_eq!(eng.info().unwrap(), info);
    assert_eq!(eng.footprints(Some("R"), 1).unwrap(), FOOTPRINTS);
    assert_eq!(eng.footprints(Some("R2"), 1).unwrap(), "R2 2k2 @20,25 r0 bottom pads:2 t:R\n");
    assert_eq!(eng.unrouted(1).unwrap(), UNROUTED);

    let reg = registry();
    for (id, expected) in [("board.info", info.as_str()), ("report.run", info.as_str())] {
        let mut p = Params::new();
        if id == "report.run" {
            p.0.insert("kind".into(), Value::Text("info".into()));
        }
        assert_eq!(reg.invoke(&mut eng, id, p).text, expected, "{id}");
    }
}

// The replies as they were before they became reports.
const INFO: &str = "outline: x -0.05..50.05 y -0.05..30.05 mm (50.1 x 30.1 mm); +x right, +y DOWN
copper: L1=F.Cu L2=B.Cu
counts: 4 footprints, 7 pads, 3 nets, 3 tracks, 1 vias, 0 zones
rules: clearance 0.2 track 0.25 via 0.6/0.3 | min: track 0 edge-clearance 0.5 hole-to-hole 0.25
unrouted connections: 3
";
const FOOTPRINTS: &str = "R1 1k @10,10 r0 top pads:2 t:R
... 1 more (raise limit or filter)
";
const UNROUTED: &str = "3 unrouted connections
[A] J1.1@20,10 -> R1.1@9,10 (11.00 mm)
... 2 more
";
