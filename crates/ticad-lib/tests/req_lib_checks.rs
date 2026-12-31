//! Library-wide quality checks and the library report (T3.161, REQ_LIB_057, REQ_LIB_087).

use std::path::PathBuf;

use ticad_lib::check::{LibRules, check_footprint};
use ticad_lib::lib_check::{Uncached, check_library};
use ticad_lib::report::{Format, Report, document_library};
use ticad_model::par::NoCtx;

/// A temporary directory removed when dropped.
struct TmpDir(PathBuf);

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tmp_dir(tag: &str) -> TmpDir {
    let d = std::env::temp_dir().join(format!("ticad-lib-checks-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    TmpDir(d)
}

/// What differs between the test footprints.
struct Part {
    /// Height of the silkscreen line's centre; -0.8 keeps it 0.265 mm from the pads.
    silk_y: f64,
    silk_width: f64,
    text: f64,
    thickness: f64,
    description: &'static str,
    datasheet: &'static str,
}

const GOOD: Part = Part {
    silk_y: -0.8,
    silk_width: 0.12,
    text: 1.0,
    thickness: 0.15,
    description: "Resistor 0603",
    datasheet: "https://example.com/r.pdf",
};

/// A two-pad chip part: its pads are 0.255 mm inside the courtyard.
fn footprint(name: &str, p: &Part) -> String {
    let Part { silk_y, silk_width, text, thickness, description, datasheet } = p;
    format!(
        r#"(footprint "{name}" (version 20241229) (generator "pcbnew") (layer "F.Cu")
  (descr "{description}")
  (tags "resistor, chip")
  (property "Datasheet" "{datasheet}" (at 0 0) (layer "F.Fab") (hide yes) (effects (font (size 1 1) (thickness 0.15))))
  (attr smd)
  (fp_text user "R" (at 0 -2.5) (layer "F.SilkS") (effects (font (size {text} {text}) (thickness {thickness}))))
  (fp_line (start -0.8 {silk_y}) (end 0.8 {silk_y}) (stroke (width {silk_width}) (type solid)) (layer "F.SilkS"))
  (fp_rect (start -1.48 -0.73) (end 1.48 0.73) (stroke (width 0.05) (type solid)) (fill none) (layer "F.CrtYd"))
  (pad "1" smd rect (at -0.825 0) (size 0.8 0.95) (layers "F.Cu" "F.Paste" "F.Mask"))
  (pad "2" smd rect (at 0.825 0) (size 0.8 0.95) (layers "F.Cu" "F.Paste" "F.Mask"))
)
"#
    )
}

fn library(root: &TmpDir, parts: &[(&str, Part)]) -> PathBuf {
    let dir = root.0.join("Parts.pretty");
    std::fs::create_dir_all(&dir).unwrap();
    for (name, part) in parts {
        std::fs::write(dir.join(format!("{name}.kicad_mod")), footprint(name, part)).unwrap();
    }
    dir
}

const RULES: &str = r#"(version 1)
# Library rules of the test.
(rule "silk to pad" (constraint silk_clearance (min 0.15mm)))
(rule "silk lines" (layer F.SilkS) (constraint line_width (min 0.1mm) (max 0.2mm)))
(rule "silk text" (layer F.SilkS)
  (constraint text_height (min 0.8mm) (max 2mm))
  (constraint text_thickness (min 0.1mm)))
(rule "documented" (severity warning) (constraint required_field (allowed Description Datasheet)))
"#;

fn check(dir: &PathBuf, rules: &LibRules) -> Report {
    check_library(&Uncached::open(dir), rules, &NoCtx).unwrap()
}

/// `(check, severity, required nm, actual nm)` of one footprint.
fn issues(report: &Report, name: &str) -> Vec<(String, String, Option<i64>, Option<i64>)> {
    let f = report.footprints.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("no {name}"));
    f.issues.iter().map(|i| (i.check.clone(), i.severity_word().to_owned(), i.required, i.actual)).collect()
}

fn issue(check: &str, severity: &str, required: Option<i64>, actual: Option<i64>) -> (String, String, Option<i64>, Option<i64>) {
    (check.to_owned(), severity.to_owned(), required, actual)
}

// req: REQ_LIB_057
#[test]
fn req_lib_057_library_checked_against_user_rules() {
    let tmp = tmp_dir("user-rules");
    let dir = library(
        &tmp,
        &[
            ("Good", GOOD),
            ("CloseSilk", Part { silk_y: -0.6, ..GOOD }),
            ("ThickSilk", Part { silk_width: 0.3, ..GOOD }),
            ("SmallText", Part { text: 0.5, thickness: 0.08, ..GOOD }),
            ("Undocumented", Part { description: "", datasheet: "~", ..GOOD }),
        ],
    );
    let rules = LibRules::parse(RULES).unwrap();
    let report = check(&dir, &rules);
    let names: Vec<&str> = report.footprints.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["CloseSilk", "Good", "SmallText", "ThickSilk", "Undocumented"]);

    assert_eq!(issues(&report, "Good"), []);
    assert_eq!(issues(&report, "CloseSilk"), [issue("library_silk_clearance", "error", Some(150_000), Some(65_000))]);
    assert_eq!(issues(&report, "ThickSilk"), [issue("library_line_width", "error", Some(200_000), Some(300_000))]);
    assert_eq!(
        issues(&report, "SmallText"),
        [
            issue("library_text_height", "error", Some(800_000), Some(500_000)),
            issue("library_text_thickness", "error", Some(100_000), Some(80_000)),
        ]
    );
    assert_eq!(
        issues(&report, "Undocumented"),
        [
            issue("library_required_field", "warning", None, None),
            issue("library_required_field", "warning", None, None),
        ]
    );
    let text = report.to_text(None);
    for part in ["silk to pad", "documented", "field \"Description\" is missing", "field \"Datasheet\" is missing"] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert_eq!((report.errors(), report.warnings()), (4, 2));

    // The footprint checker's own defects are part of the library check, and the rule file can
    // set their severity.
    let bare = "(footprint \"Bare\" (version 20241229) (layer \"F.Cu\") (descr \"d\") (property \"Datasheet\" \"x\" (at 0 0) (layer \"F.Fab\") (hide yes)) (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\")))";
    std::fs::write(dir.join("Bare.kicad_mod"), bare).unwrap();
    let defect = "footprint_missing_courtyard";
    assert_eq!(issues(&check(&dir, &rules), "Bare"), [issue(defect, "warning", None, None)]);
    let stricter = LibRules::parse(&format!("{RULES}(rule \"courtyards\" (severity error) (constraint {defect}))")).unwrap();
    assert_eq!(issues(&check(&dir, &stricter), "Bare"), [issue(defect, "error", None, None)]);
    let quiet = LibRules::parse(&format!("{RULES}(rule \"courtyards\" (severity ignore) (constraint {defect}))")).unwrap();
    assert_eq!(issues(&check(&dir, &quiet), "Bare"), []);
}

// req: REQ_LIB_057
#[test]
fn req_lib_057_naming_and_courtyard_margin_rules() {
    let tmp = tmp_dir("naming");
    let dir = library(&tmp, &[("R_0603", GOOD), ("resistor", GOOD), ("R_0603_old", GOOD)]);
    let names = r#"(rule "names" (constraint footprint_name (allowed "R_\\d{4}" "C_\\d{4}")))"#;
    let report = check(&dir, &LibRules::parse(names).unwrap());
    assert_eq!(issues(&report, "R_0603"), []);
    let bad = issue("library_footprint_name", "error", None, None);
    assert_eq!(issues(&report, "resistor"), std::slice::from_ref(&bad));
    assert_eq!(issues(&report, "R_0603_old"), [bad], "the pattern covers the whole name");

    let margin = |mm: &str| {
        let rules = format!("(rule \"margin\" (constraint courtyard_margin (min {mm})))");
        issues(&check(&dir, &LibRules::parse(&rules).unwrap()), "R_0603")
    };
    assert_eq!(margin("0.25mm"), []);
    let short = issue("library_courtyard_margin", "error", Some(300_000), Some(255_000));
    assert_eq!(margin("0.3mm"), [short.clone(), short], "one for each pad");

    // A pad outside the courtyard has no margin at all.
    let outside = footprint("Out", &GOOD).replace("(at 0.825 0)", "(at 3 0)");
    let fp = ticad_model::read::read_footprint_file(&outside).unwrap().0;
    let rules = LibRules::parse("(rule \"margin\" (constraint courtyard_margin (min 0.1mm)))").unwrap();
    let found = check_footprint(&fp, &rules);
    let margins: Vec<_> = found.iter().filter(|v| v.kind == "library_courtyard_margin").map(|v| v.actual).collect();
    assert_eq!(margins, [Some(0)]);
}

#[test]
fn library_rule_file_problems_are_reported() {
    let problems = |text: &str| LibRules::parse(text).unwrap_err().join("; ");
    for (text, says) in [
        ("(rule \"a\" (constraint silk_clearance (min 1mm))", "syntax"),
        ("(rul \"a\")", "unknown form"),
        ("(rule \"a\")", "no constraint"),
        ("(rule \"a\" (constraint silk_clearence (min 1mm)))", "silk_clearence"),
        ("(rule \"a\" (constraint silk_clearance (min 1)))", "unit"),
        ("(rule \"a\" (constraint silk_clearance (max 1mm)))", "min"),
        ("(rule \"a\" (constraint line_width))", "min or max"),
        ("(rule \"a\" (constraint line_width (min 2mm) (max 1mm)))", "greater"),
        ("(rule \"a\" (constraint required_field))", "allowed"),
        ("(rule \"a\" (constraint footprint_name (allowed \"(\")))", "pattern"),
        ("(rule \"a\" (layer F.Silk) (constraint line_width (min 1mm)))", "layer"),
        ("(rule \"a\" (layer F.SilkS) (constraint required_field (allowed Datasheet)))", "takes no layer"),
        ("(rule \"a\" (layer outer) (constraint footprint_name (allowed \".*\")))", "takes no layer"),
        ("(rule \"a\" (layer F.Cu) (constraint silk_clearance (min 1mm)))", "silkscreen layer"),
        ("(rule \"a\" (layer outer) (constraint silk_clearance (min 1mm)))", "silkscreen layer"),
        ("(rule \"a\" (severity errr) (constraint line_width (min 1mm)))", "severity"),
        ("(rule \"a\" (condition \"A.Type == 'Pad'\") (constraint line_width (min 1mm)))", "condition"),
    ] {
        let found = problems(text);
        assert!(found.contains(says), "{text}: {found}");
    }
    assert_eq!(LibRules::parse("(version 1)\n").unwrap(), LibRules::default());
    for layer in ["F.SilkS", "B.Silkscreen"] {
        LibRules::parse(&format!("(rule \"a\" (layer {layer}) (constraint silk_clearance (min 1mm)))")).unwrap();
    }
}

// req: REQ_LIB_057
#[test]
fn req_lib_057_report_written_per_footprint() {
    let tmp = tmp_dir("report");
    let dir = library(&tmp, &[("Good", GOOD), ("Close,Silk", Part { silk_y: -0.6, ..GOOD })]);
    std::fs::write(dir.join("Broken.kicad_mod"), "(footprint \"Broken\"").unwrap();
    let mut report = check(&dir, &LibRules::parse(RULES).unwrap());
    report.library = "Parts".to_owned();

    let text = report.to_text(None);
    assert!(text.starts_with("library check of Parts: 3 footprints, 1 with violations, 1 unreadable; 1 errors, 0 warnings\n"), "{text}");
    for line in ["Broken: cannot be read: ", "Close,Silk: 1 errors, 0 warnings", "Good: ok", "required 0.15 mm, actual 0.065 mm"] {
        assert!(text.contains(line), "{line}: {text}");
    }

    let csv = report.render(Format::Csv);
    let rows: Vec<&str> = csv.lines().collect();
    assert_eq!(rows[0], "footprint,severity,check,message,layer,x_mm,y_mm,required_mm,actual_mm");
    assert_eq!(rows.len(), 4, "{csv}");
    assert!(rows[1].starts_with("Broken,unreadable,,"), "{csv}");
    assert!(rows[2].starts_with("\"Close,Silk\",error,library_silk_clearance,"), "{csv}");
    assert!(rows[2].ends_with(",F.SilkS,-0.825,0,0.15,0.065"), "{csv}");
    assert!(rows[3].starts_with("Good,ok,,"), "{csv}");

    let json: serde_json::Value = serde_json::from_str(&report.render(Format::Json)).unwrap();
    assert_eq!(json["library"], "Parts");
    let names: Vec<&str> = json["footprints"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Broken", "Close,Silk", "Good"]);
    assert_eq!(json["footprints"][0]["status"], "unreadable");
    assert_eq!(json["footprints"][1]["violations"][0]["check"], "library_silk_clearance");
    assert_eq!(json["footprints"][2]["status"], "ok");

    assert_eq!(Format::from_path("a/b.CSV".as_ref()), Some(Format::Csv));
    assert_eq!(Format::from_path("b.json".as_ref()), Some(Format::Json));
    assert_eq!(Format::from_path("b.txt".as_ref()), Some(Format::Text));
    assert_eq!(Format::from_path("b.kicad_mod".as_ref()), None);
}

// req: REQ_LIB_087
#[test]
fn req_lib_087_library_report_exported_with_metadata() {
    let tmp = tmp_dir("document");
    let dir = library(&tmp, &[("R_0603", GOOD), ("Silk", Part { silk_y: -0.4, ..GOOD })]);
    let mut doc = document_library(&Uncached::open(&dir), &LibRules::default(), &NoCtx).unwrap();
    doc.library = "Parts".to_owned();

    let first = &doc.entries[0];
    assert_eq!(first.name, "R_0603");
    assert_eq!(first.description, "Resistor 0603");
    assert_eq!(first.keywords, "resistor, chip");
    assert_eq!(first.pads, 2);
    assert_eq!(first.size, Some((2_960_000, 1_460_000)), "the courtyard's extent");
    assert_eq!(first.attributes, ["smd"]);
    assert_eq!(first.status, "ok");
    assert_eq!(doc.entries[1].status, "0 errors, 1 warnings");

    let text = doc.render(Format::Text);
    for line in ["library report of Parts: 2 footprints", "R_0603\n", "  description: Resistor 0603", "  size: 2.96 x 1.46 mm", "  check: ok"] {
        assert!(text.contains(line), "{line}: {text}");
    }
    let csv = doc.render(Format::Csv);
    assert_eq!(csv.lines().next(), Some("name,description,keywords,pads,width_mm,height_mm,attributes,check"));
    assert_eq!(csv.lines().nth(1), Some("R_0603,Resistor 0603,\"resistor, chip\",2,2.96,1.46,smd,ok"));
    let json: serde_json::Value = serde_json::from_str(&doc.render(Format::Json)).unwrap();
    assert_eq!(json["footprints"][0]["pads"], 2);
    assert_eq!(json["footprints"][0]["width_mm"], "2.96");
    assert_eq!(json["footprints"][1]["check"], "0 errors, 1 warnings");
}

#[test]
fn lib_check_identical_at_1_and_8_threads() {
    let tmp = tmp_dir("threads");
    let dir = library(&tmp, &[]);
    for n in 0..60 {
        let name = format!("P{n:02}");
        let part = Part {
            silk_y: if n % 3 == 0 { -0.6 } else { -0.8 },
            silk_width: if n % 4 == 0 { 0.3 } else { 0.12 },
            description: if n % 5 == 0 { "" } else { "part" },
            ..GOOD
        };
        std::fs::write(dir.join(format!("{name}.kicad_mod")), footprint(&name, &part)).unwrap();
    }
    let rules = LibRules::parse(RULES).unwrap();
    let run = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
        pool.install(|| {
            let report = check(&dir, &rules);
            let doc = document_library(&Uncached::open(&dir), &rules, &NoCtx).unwrap();
            [report.render(Format::Text), report.render(Format::Csv), report.render(Format::Json), doc.render(Format::Json)]
        })
    };
    let one = run(1);
    assert!(one[0].contains("60 footprints"), "{}", one[0]);
    assert_eq!(one, run(8));
}
