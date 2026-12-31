//! T4.039 IPC-D-356A test netlist: records against KiCad's file, fixed columns and net aliases.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_fab::framework::{run_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_fab::ipcd356::{export, export_file};

/// Boards above this size take `kicad-cli` too long for a test.
const KICAD_LIMIT: u64 = 20_000_000;

/// A four-layer board with each kind of record.
const FIXTURE: &str = r#"(kicad_pcb (version 20260206) (generator "pcbnew") (generator_version "10.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (4 "In1.Cu" signal) (6 "In2.Cu" signal) (2 "B.Cu" signal)
    (1 "F.Mask" user) (3 "B.Mask" user) (13 "F.Paste" user) (25 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0) (tenting (front yes) (back yes)) (aux_axis_origin 100 100))
  (footprint "lib:fp" (layer "F.Cu") (at 120 90 22.5)
    (property "Reference" "LONGREF123" (at 0 0) (layer "F.Fab"))
    (pad "1" smd rect (at 1.001 0 22.5) (size 1.5 0.8) (layers "F.Cu" "F.Mask" "F.Paste") (net "GND"))
    (pad "PAD567" smd circle (at 3 0 22.5) (size 1.2 1.2) (layers "F.Cu") (net "/a long net name/EXACTLY"))
    (pad "3" thru_hole oval (at 5 0 300.7) (size 2 3) (drill oval 1.2 0.8) (layers "*.Cu" "*.Mask") (net "ABCDEFGHIJKLMN"))
    (pad "4" thru_hole rect (at 7 0 22.5) (size 2 2) (drill 1 (offset 0.3 0.1)) (layers "*.Cu" "F.Mask") (net "Sp ace"))
    (pad "" np_thru_hole circle (at 9 0 22.5) (size 3 3) (drill 3) (layers "*.Cu" "*.Mask"))
    (pad "" np_thru_hole circle (at 13 0 22.5) (size 3 3) (drill 3) (layers "*.Mask"))
    (pad "7" smd trapezoid (at 15 0 22.5) (size 2 1) (rect_delta 0 0.3) (layers "F.Cu" "F.Mask") (net "ABCDEFGHIJKLMNO"))
    (pad "8" smd custom (at 17 0 22.5) (size 0.5 0.5) (layers "F.Cu" "F.Mask") (net "N/C")
      (options (clearance outline) (anchor circle))
      (primitives (gr_poly (pts (xy 0 0) (xy 1 0) (xy 1 1)) (width 0) (fill yes))))
    (pad "9" smd roundrect (at 19 0 15) (size 1 2) (layers "F.Cu" "F.Mask") (roundrect_rratio 0.25))
    (pad "10" smd rect (at 21 0 22.5) (size 1 2) (layers "F.Paste"))
    (pad "" smd rect (at 23 0 22.5) (size 1 2) (layers "F.Cu" "F.Mask"))
    (pad "11" connect circle (at 25 0 22.5) (size 1 1) (layers "F.Cu" "F.Mask"))
    (pad "12" smd rect (at 27 0 22.5) (size 1 2) (layers "In1.Cu"))
    (pad "15" smd rect (at 33 0 22.5) (size 30 2) (layers "F.Cu" "B.Cu" "F.Mask"))
  )
  (footprint "lib:fp2" (layer "B.Cu") (at 80 130 -100)
    (property "Reference" "U2" (at 0 0) (layer "B.Fab"))
    (pad "1" smd rect (at 1 1 -100) (size 1.5 0.8) (layers "B.Cu" "B.Mask") (net "GND"))
    (pad "2" smd rect (at 2 1 260.5) (size 1.5 0.8) (layers "B.Cu") (net "GND"))
  )
  (via (at 130 80) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net "GND"))
  (via blind (at 131 80) (size 0.6) (drill 0.3) (layers "F.Cu" "In1.Cu") (net "GND"))
  (via blind (at 132 80) (size 0.6) (drill 0.3) (layers "In2.Cu" "B.Cu") (net "GND"))
  (via buried (at 133 80) (size 0.6) (drill 0.3) (layers "In1.Cu" "In2.Cu") (net "GND"))
  (via micro (at 134 80) (size 0.3) (drill 0.1) (layers "F.Cu" "In1.Cu") (net "GND"))
  (via (at 135 80) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (tenting (front no) (back no)) (net "GND"))
  (via (at 136 80) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (tenting (front yes) (back no)) (net "GND"))
  (via (at 137 80) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu"))
)
"#;

/// A temporary directory that is removed on drop.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("ticad_d356_{tag}_{}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }

    /// Writes a board file into the directory.
    fn board(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(format!("{name}.kicad_pcb"));
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn corpus_boards() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    let mut v = Vec::new();
    for d in std::fs::read_dir(&root).unwrap() {
        for f in std::fs::read_dir(d.unwrap().path()).unwrap() {
            let p = f.unwrap().path();
            if p.extension().is_some_and(|e| e == "kicad_pcb") {
                v.push(p);
            }
        }
    }
    v.sort();
    assert!(!v.is_empty(), "no corpus boards");
    v
}

fn load(path: &Path) -> Snapshot {
    let (b, _) = ticad_model::load(path).unwrap();
    Snapshot::new(Arc::new(b), path.file_stem().unwrap().to_string_lossy())
}

fn ours(snapshot: &Snapshot, pairs: &[(&str, &str)]) -> String {
    let mut settings = Settings::new();
    for (k, v) in pairs {
        settings.set(*k, toml::Value::String((*v).into()));
    }
    let mut out = Vec::new();
    export(snapshot, &settings, &mut out).unwrap();
    String::from_utf8(out).unwrap()
}

/// Exports a temporary copy of `board` with KiCad, so the corpus is not written to.
fn kicad_export(board: &Path, dir: &Path) -> String {
    let copy = dir.join(board.file_name().unwrap());
    if copy != board {
        std::fs::write(&copy, std::fs::read(board).unwrap()).unwrap();
        let project = board.with_extension("kicad_pro");
        if project.exists() {
            std::fs::write(copy.with_extension("kicad_pro"), std::fs::read(project).unwrap()).unwrap();
        }
    }
    let out = dir.join("kicad.d356");
    let run = Command::new("kicad-cli")
        .args(["pcb", "export", "ipcd356", "-o"])
        .arg(&out)
        .arg(&copy)
        .output()
        .expect("kicad-cli");
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    String::from_utf8_lossy(&std::fs::read(out).unwrap()).into_owned()
}

/// Returns the alias table: code to long net name.
fn aliases(file: &str) -> BTreeMap<String, String> {
    file.lines()
        .filter_map(|l| l.strip_prefix("P  NNAME"))
        .map(|l| (l[..5].to_string(), l[6..].trim_end().to_string()))
        .collect()
}

/// Returns the records in a fixed order, with each net alias replaced by the name it stands for.
fn records(file: &str) -> Vec<String> {
    let table = aliases(file);
    let mut out: Vec<String> = file
        .lines()
        .filter(|l| !l.starts_with("P ") && !l.starts_with("999"))
        .map(|l| {
            let net = l[3..17].trim_end();
            let name = table.get(net).map_or_else(|| net.to_string(), |n| format!("alias:{n}"));
            format!("{}|{name}|{}", &l[..3], &l[17..])
        })
        .collect();
    out.sort();
    out
}

/// Returns the lines of the header other than the alias table.
fn header(file: &str) -> Vec<&str> {
    file.lines()
        .filter(|l| l.starts_with("P ") && !l.starts_with("P  NNAME"))
        .map(str::trim_end)
        .collect()
}

/// Compares our file with KiCad's, record by record and without regard to order.
fn assert_matches_kicad(name: &str, ours: &str, theirs: &str) -> Vec<String> {
    assert_eq!(header(ours), header(theirs), "{name}: header");
    let names = |f: &str| {
        let mut v: Vec<String> = aliases(f).into_values().collect();
        v.sort();
        v
    };
    assert_eq!(names(ours), names(theirs), "{name}: alias table");
    let (a, b) = (records(ours), records(theirs));
    if a != b {
        let count = |v: &[String]| {
            let mut m = BTreeMap::new();
            for r in v {
                *m.entry(r.clone()).or_insert(0i64) += 1;
            }
            m
        };
        let mut diff = count(&a);
        for (r, n) in count(&b) {
            *diff.entry(r).or_insert(0) -= n;
        }
        let diff: Vec<_> = diff.into_iter().filter(|(_, n)| *n != 0).take(20).collect();
        panic!("{name}: {} records, KiCad has {}; +ours -KiCad: {diff:#?}", a.len(), b.len());
    }
    a
}

/// One data record, cut at its fixed columns (numbered from 1 in the format).
struct Record<'a>(&'a str);

impl<'a> Record<'a> {
    fn cols(&self, from: usize, to: usize) -> &'a str {
        &self.0[from - 1..to]
    }
    fn refdes(&self) -> &'a str {
        self.cols(21, 26).trim_end()
    }
    fn pin(&self) -> &'a str {
        self.cols(28, 31).trim_end()
    }
    fn midpoint(&self) -> bool {
        self.cols(32, 32) == "M"
    }
    fn hole(&self) -> &'a str {
        self.cols(33, 38)
    }
    fn access(&self) -> &'a str {
        self.cols(39, 41)
    }
    fn size(&self) -> &'a str {
        self.cols(58, 71)
    }
}

fn find<'a>(file: &'a str, op: &str, refdes: &str, pin: &str) -> Vec<Record<'a>> {
    file.lines()
        .filter(|l| l.starts_with(op))
        .map(Record)
        .filter(|r| r.refdes() == refdes && r.pin() == pin)
        .collect()
}

// req: REQ_OUT_039
#[test]
fn req_out_039_ipcd356_has_access_side_pad_sizes_vias_and_midpoints() {
    let temp = Temp::new("kicad");

    // The fixture holds the cases that the corpus may lack: blind, buried and micro vias, untented
    // vias, back-side pads, an inner-layer pad and an offset drill.
    let path = temp.board("fixture", FIXTURE);
    let file = ours(&load(&path), &[]);
    assert_matches_kicad("fixture", &file, &kicad_export(&path, &temp.0));

    // Access side: both, top, bottom (the fourth layer) and an inner layer.
    assert_eq!(find(&file, "317", "LONGRE", "3")[0].access(), "A00");
    assert_eq!(find(&file, "327", "LONGRE", "1")[0].access(), "A01");
    assert_eq!(find(&file, "327", "U2", "1")[0].access(), "A04");
    assert_eq!(find(&file, "327", "LONGRE", "12")[0].access(), "A02");
    // Pad sizes: a round pad has no height.
    assert_eq!(find(&file, "327", "LONGRE", "1")[0].size(), "X0591Y0315R338");
    assert_eq!(find(&file, "327", "LONGRE", "PAD5")[0].size(), "X0472Y0000R338");
    // Hole size and plating: a slot gives its width; a mounting hole is not plated.
    assert_eq!(find(&file, "317", "LONGRE", "3")[0].hole(), "D0315P");
    let npth = find(&file, "367", "LONGRE", "");
    assert_eq!((npth.len(), npth[0].hole()), (1, "D1181U"));
    // Vias: three through vias, one without a net, plus blind, buried and micro spans.
    let through = find(&file, "317", "VIA", "");
    assert_eq!(through.len(), 4);
    assert!(through.iter().all(Record::midpoint));
    let mut spans: Vec<(&str, &str)> = find(&file, "307", "VIA", "")
        .iter()
        .map(|r| (r.access(), r.cols(75, 80)))
        .collect();
    spans.sort();
    assert_eq!(spans, [("A01", "L01L02"), ("A01", "L01L02"), ("A02", "L02L03"), ("A04", "L03L04")]);
    // A buried via has no outer pad to probe.
    assert_eq!(find(&file, "027", "VIA", "").len(), 3);
    // Mid-point flags: a pad without a number has one, a numbered pad has none.
    assert!(find(&file, "327", "LONGRE", "")[0].midpoint());
    assert!(!find(&file, "327", "LONGRE", "1")[0].midpoint());

    // Each corpus board gives the same records as KiCad.
    let mut all = Vec::new();
    let mut compared = 0;
    for board in corpus_boards() {
        if std::fs::metadata(&board).unwrap().len() > KICAD_LIMIT {
            continue;
        }
        let name = board.display().to_string();
        let dir = Temp::new(&format!("board{compared}"));
        let file = ours(&load(&board), &[]);
        all.extend(assert_matches_kicad(&name, &file, &kicad_export(&board, &dir.0)));
        compared += 1;
    }
    assert!(compared >= 5, "only {compared} corpus boards were compared");
    for op in ["317", "327", "367"] {
        assert!(all.iter().any(|r| r.starts_with(op)), "the corpus has no {op} record");
    }
    assert!(all.iter().any(|r| r.contains("|   VIA        MD")), "the corpus has no via");
}

// req: REQ_OUT_039
#[test]
fn ipcd356_fixed_columns_are_exact() {
    let temp = Temp::new("columns");
    let file = ours(&load(&temp.board("fixture", FIXTURE)), &[]);

    assert!(file.is_ascii() && file.ends_with('\n') && !file.contains('\r'));
    for line in file.lines() {
        assert_eq!(line.len(), 80, "{line:?}");
    }
    let lines: Vec<&str> = file.lines().map(str::trim_end).collect();
    assert_eq!(
        lines[..9],
        [
            "P  JOB   fixture",
            "P  CODE  00",
            "P  UNITS CUST 0",
            "P  arrayDim   N",
            "P  VER   IPC-D-356A",
            "P  IMAGE PRIMARY",
            "P  NNAMEM0000 /a?long?net?name/EXACTLY",
            "P  NNAMEM0001 ABCDEFGHIJKLMNO",
            "P  NNAMEM0002 N/C",
        ]
    );
    assert_eq!(lines.last(), Some(&"999"));
    // KiCad wrote these lines for the same board. Units are 0.0001 inch from the auxiliary
    // origin with Y up: the first via is 30 mm right and 20 mm up.
    for want in [
        "317GND              VIA        MD0118PA00X+011811Y+007874X0236Y0000R000 S3",
        "307GND              VIA        MD0118PA01X+012205Y+007874               S3L01L02",
        "027GND              VIA               A01X+012205Y+007874X0236Y0000R000 S3",
        "307GND              VIA        MD0118PA02X+012992Y+007874               S3L02L03",
        "317GND              VIA        MD0118PA00X+013780Y+007874X0236Y0000R000 S0",
        "317GND              VIA        MD0118PA00X+014173Y+007874X0236Y0000R000 S1",
        "317N/C              VIA        MD0118PA00X+014567Y+007874X0236Y0000R000 S3",
        "317ABCDEFGHIJKLMN   LONGRE-3    D0315PA00X+009693Y+004690X0787Y1181R060 S0",
        "317SP?ACE           LONGRE-4    D0394PA00X+010420Y+004992X0787Y0787R338 S2",
        "327GND              LONGRE-1          A01X+008238Y+004088X0591Y0315R338 S2",
        "327GND              U2    -1          A04X-008330Y-012130X0591Y0315R100 S1",
        "327M0000            LONGRE-PAD5       A01X+008965Y+004389X0472Y0000R338 S3",
        "327N/C              LONGRE     M      A01X+016240Y+007402X0394Y0787R338 S2",
        "367N/C              LONGRE     MD1181UA00X+011148Y+005293X1181Y0000R338 S0",
        "327N/C              LONGRE-15         A00X+019877Y+008909X9999Y0787R338 S2",
    ] {
        assert!(lines.contains(&want), "no line {want:?} in:\n{file}");
    }
}

// req: REQ_OUT_039
#[test]
fn ipcd356_net_aliases_never_collide() {
    let tail = "x".repeat(70);
    let long_a = format!("A{tail}");
    let long_b = format!("B{tail}");
    // Cases that differ in letter case, in a replaced character, or only before the kept tail;
    // names that look like an alias or like the no-net name.
    let nets = [
        "abc", "ABC", "a b", "a?b", "n/c", "M0000", "0123456789abcde", "0123456789abcdf", &long_a,
        &long_b, "plain",
    ];
    let pads: String = nets
        .iter()
        .enumerate()
        .map(|(i, n)| {
            format!(
                "(pad \"{i}\" smd rect (at {} 0) (size 1 1) (layers \"F.Cu\") (net \"{n}\"))\n",
                i * 2
            )
        })
        .collect();
    let board = format!(
        "(kicad_pcb (version 20260206) (generator \"pcbnew\")\n\
         (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))\n\
         (footprint \"lib:fp\" (layer \"F.Cu\") (at 10 10)\n\
         (property \"Reference\" \"R\u{b5}1\" (at 0 0) (layer \"F.Fab\"))\n{pads}))\n"
    );
    let temp = Temp::new("alias");
    let file = ours(&load(&temp.board("alias", &board)), &[]);

    assert!(file.is_ascii());
    assert!(file.lines().all(|l| l.len() == 80));
    let table = aliases(&file);
    // Every net has its own record field and, when aliased, its own entry in the table.
    let fields: Vec<&str> = find_all(&file).iter().map(|l| l[3..17].trim_end()).collect();
    assert_eq!(fields.len(), nets.len());
    let distinct: std::collections::BTreeSet<&str> = fields.iter().copied().collect();
    assert_eq!(distinct.len(), nets.len(), "{fields:?}");
    let names: std::collections::BTreeSet<&String> = table.values().collect();
    assert_eq!(names.len(), table.len(), "{table:?}");
    // "M0000" is a real net, so no alias takes that code.
    assert!(!table.contains_key("M0000") && fields.contains(&"M0000"), "{table:?}");
    assert!(fields.contains(&"PLAIN"));
    for name in ["abc", "ABC", "n/c", "0123456789abcde", "0123456789abcdf"] {
        assert!(table.values().any(|v| v == name), "{name} is not in {table:?}");
    }
    assert!(table.values().all(|v| v.len() <= 66));
    // A non-ASCII reference keeps the columns.
    assert!(find_all(&file).iter().all(|l| Record(l).refdes() == "R?1"));
}

fn find_all(file: &str) -> Vec<&str> {
    file.lines().filter(|l| l.starts_with("327")).collect()
}

// req: REQ_OUT_039
#[test]
fn ipcd356_command_and_output_write_the_same_bytes() {
    let temp = Temp::new("command");
    let path = temp.board("fixture", FIXTURE);
    let snapshot = load(&path);
    let want = ours(&snapshot, &[]);

    let registry = ticad_edit::commands::registry();
    let mut engine = Engine::new();
    engine.open(&path).unwrap();
    let file = temp.0.join("board.d356");
    let target = file.to_string_lossy().into_owned();
    let reply = registry.invoke(&mut engine, "export.ipcd356", Params::new().text("file", &target));
    assert!(!reply.is_error, "{}", reply.text);
    // The job is named after the output file.
    let got = std::fs::read_to_string(&file).unwrap();
    assert_eq!(got.replace("P  JOB   board  ", "P  JOB   fixture"), want);

    let absolute = Params::new().text("file", &target).text("origin", "absolute");
    let reply = registry.invoke(&mut engine, "export.ipcd356", absolute);
    assert!(!reply.is_error, "{}", reply.text);
    let got = std::fs::read_to_string(&file).unwrap();
    // The first via is at (130, 80) mm on the page.
    assert!(got.contains("A00X+051181Y-031496"), "{got}");

    for bad in [
        Params::new().text("file", ""),
        Params::new().text("file", &target).text("origin", "grid"),
    ] {
        assert!(registry.invoke(&mut engine, "export.ipcd356", bad).is_error);
    }
    // A failed export leaves the file as it was and no temporary file.
    assert_eq!(std::fs::read_to_string(&file).unwrap(), got);
    let mut settings = Settings::new();
    settings.set("origin", toml::Value::String("grid".into()));
    assert!(export_file(&snapshot, &settings, &file).is_err());
    assert_eq!(std::fs::read_dir(&temp.0).unwrap().count(), 2);

    // The output framework has a generator for the same file.
    let def = OutputDef { generator: "ipcd356".into(), settings: Settings::new(), name: None };
    let files = run_outputs(&snapshot, &Registry::with_defaults(), &[def], None).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, "fixture.d356");
    assert_eq!(String::from_utf8(files[0].bytes.clone()).unwrap(), want);
}
