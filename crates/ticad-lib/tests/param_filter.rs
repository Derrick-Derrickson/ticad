//! Component parameter filtering of library records (T4.033, REQ_LIB_102).

use std::collections::BTreeSet;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ticad_lib::param_filter::{matching, parse_filters, scan, LibrarySource, PartRecord};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        let p = std::env::temp_dir().join(format!("ticad-param-filter-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        TempDir(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Part `i`: capacitance cycles through four values written in different units, package through two.
const CAPACITANCE: [&str; 4] = ["10nF", "100 nF", "0.1uF", "1u"];

fn write_parts(dir: &Path, count: usize) {
    for i in 0..count {
        let package = if i % 2 == 0 { "0603" } else { "0402" };
        let src = format!(
            "(footprint \"C{i:04}\" (version 20241229) (generator \"test\") (layer \"F.Cu\")\n  (property \"Value\" \"C{i:04}\" (at 0 0 0) (layer \"F.Fab\"))\n  (property \"Capacitance\" \"{}\" (at 0 0 0) (layer \"F.Fab\") (hide yes))\n  (property \"Package\" \"{package}\" (at 0 0 0) (layer \"F.Fab\") (hide yes)))\n",
            CAPACITANCE[i % 4]
        );
        std::fs::write(dir.join(format!("C{i:04}.kicad_mod")), src).unwrap();
    }
}

fn load_all(dir: &Path) -> Vec<PartRecord> {
    let mut out = Vec::new();
    let problems = scan(&[LibrarySource { nickname: "Caps".into(), dir: dir.to_path_buf() }], 64, |batch| {
        out.extend(batch);
        ControlFlow::Continue(())
    });
    assert!(problems.is_empty(), "{problems:?}");
    out
}

fn set(records: &[PartRecord], filter: &str) -> BTreeSet<String> {
    let filters = parse_filters(filter).unwrap();
    matching(records, &filters).map(|r| r.name.clone()).collect()
}

fn expected(pred: impl Fn(usize) -> bool) -> BTreeSet<String> {
    (0..200).filter(|&i| pred(i)).map(|i| format!("C{i:04}")).collect()
}

// req: REQ_LIB_102
#[test]
fn req_lib_102_filter_browser_by_parameter() {
    let tmp = TempDir::new("req");
    write_parts(&tmp.0, 200);
    let records = load_all(&tmp.0);
    assert_eq!(records.len(), 200);

    // Numeric ranges, with units written differently in the filter and the part.
    assert_eq!(set(&records, "capacitance >= 100 nF"), expected(|i| i % 4 != 0));
    assert_eq!(set(&records, "capacitance > 100nF"), expected(|i| i % 4 == 3));
    assert_eq!(set(&records, "capacitance >= 100 nF and capacitance < 1 uF"), expected(|i| i % 4 == 1 || i % 4 == 2));
    assert_eq!(set(&records, "capacitance = 100 nF"), expected(|i| i % 4 == 1 || i % 4 == 2));
    // Text equality: a bare number is text, so 0603 is not 603.
    assert_eq!(set(&records, "package = 0603"), expected(|i| i % 2 == 0));
    assert_eq!(set(&records, "package = 603"), BTreeSet::new());
    assert_eq!(set(&records, "package != 0603"), expected(|i| i % 2 == 1));
    // Combined filters.
    assert_eq!(set(&records, "capacitance <= 10 nF; package = 0603"), expected(|i| i % 4 == 0));
    assert_eq!(set(&records, "capacitance >= 100 nF && package = \"0402\""), expected(|i| i % 4 != 0 && i % 2 == 1));
    // Name, contains, and a parameter no part has.
    assert_eq!(set(&records, "name ~ c019"), expected(|i| (190..200).contains(&i)));
    assert_eq!(set(&records, "voltage >= 1 V"), BTreeSet::new());
    assert_eq!(set(&records, "").len(), 200);
}

// req: REQ_LIB_102
#[test]
fn lib_filter_first_results_within_budget() {
    let tmp = TempDir::new("budget");
    write_parts(&tmp.0, 3000);
    let filters = parse_filters("capacitance >= 100 nF; package = 0603").unwrap();
    let start = Instant::now();
    let mut first = None;
    let mut loaded = 0;
    scan(&[LibrarySource { nickname: "Caps".into(), dir: tmp.0.clone() }], 64, |batch| {
        loaded += batch.len();
        if matching(&batch, &filters).next().is_some() {
            first = Some(start.elapsed());
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    });
    let first = first.expect("a match");
    assert!(loaded < 3000, "results must arrive before the whole library is read ({loaded} read)");
    assert!(first < Duration::from_millis(500), "first results took {first:?}");
}

#[test]
fn param_filter_reads_engineering_notation_and_reports_bad_filters() {
    let rec = |name: &str, params: &[(&str, &str)]| PartRecord {
        library: "L".into(),
        name: name.into(),
        params: params.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
    };
    let r = [rec("R1", &[("Resistance", "4k7"), ("Tolerance", "±1%")]), rec("R2", &[("Resistance", "4R7"), ("Tolerance", "5 %")])];
    assert_eq!(set(&r, "resistance = 4.7 kohm"), BTreeSet::from(["R1".to_owned()]));
    assert_eq!(set(&r, "resistance < 10"), BTreeSet::from(["R2".to_owned()]));
    assert_eq!(set(&r, "tolerance <= 1 %"), BTreeSet::from(["R1".to_owned()]));
    assert_eq!(set(&r, "tolerance >= 1 F"), BTreeSet::new(), "units of different quantities never compare");
    assert!(parse_filters("resistance").unwrap_err().contains("operator"));
    assert!(parse_filters("resistance >= lots").unwrap_err().contains("number"));
    assert!(parse_filters(">= 5").is_err());
    assert!(parse_filters("resistance =").is_err());
}

#[test]
fn param_filter_reads_component_notation_and_typed_units() {
    let part = |fields: &[(&str, &str)]| {
        let props: String =
            fields.iter().map(|(n, v)| format!(" (property \"{n}\" \"{v}\" (at 0 0 0) (layer \"F.Fab\"))")).collect();
        let src = format!("(footprint \"X\" (layer \"F.Cu\"){props})");
        let (fp, _) = ticad_model::read::read_footprint_file(&src).unwrap();
        PartRecord::from_footprint("L", "X", &fp)
    };
    let passes = |r: &PartRecord, f: &str| matching(std::slice::from_ref(r), &parse_filters(f).unwrap()).count() == 1;

    let r = part(&[("Supply", "3V3"), ("Resistance", "10m"), ("Tolerance", "5")]);
    assert!(passes(&r, "supply > 3 V") && passes(&r, "supply = 3.3V") && !passes(&r, "supply >= 5 V"));
    assert!(passes(&r, "resistance < 1 ohm") && passes(&r, "resistance = 10 mohm"));
    assert!(passes(&r, "tolerance <= 5 %") && !passes(&r, "tolerance <= 5 F"));

    // A typed parameter takes its unit only where a filter can read it back.
    let typed = part(&[("Temp", "25"), ("Temp:type", "number:K"), ("Drift", "50"), ("Drift:type", "number:ppm")]);
    assert!(passes(&typed, "temp < 100"), "25 K is not 25000");
    assert!(passes(&typed, "drift <= 50 ppm") && !passes(&typed, "drift < 50 ppm"));
}
