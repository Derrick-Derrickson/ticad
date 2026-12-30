//! T5.081: text review of the engine, DRC and routing messages.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ticad_drc::report::{report, DrcResults, ReportFormat, ReportViolation};
use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::read::board_from_tree;
use ticad_model::{Board, Point};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(rel: &str) -> String {
    let path = root().join(rel);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// Records of a CSV file as Python's `csv` module writes it (quoted fields may span lines).
fn csv_records(src: &str) -> Vec<Vec<String>> {
    let (mut records, mut record, mut field, mut quoted) = (Vec::new(), Vec::new(), String::new(), false);
    let mut chars = src.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => record.push(std::mem::take(&mut field)),
            '\n' if !quoted => {
                record.push(std::mem::take(&mut field));
                records.push(std::mem::take(&mut record));
            }
            _ => field.push(c),
        }
    }
    records
}

#[test]
fn engine_messages_reviewed_column_complete() {
    let records = csv_records(&read("docs/release/text/engine.csv"));
    assert_eq!(records[0], ["kind", "id", "file", "line", "text", "bypasses_tr", "review"]);
    let findings: BTreeSet<String> = csv_records(&read("docs/release/findings.csv"))
        .into_iter()
        .skip(1)
        .map(|r| r[0].clone())
        .collect();

    let mut crates = BTreeSet::new();
    for row in &records[1..] {
        assert_eq!(row.len(), 7, "{row:?}");
        crates.insert(row[2].split('/').nth(1).unwrap_or_default().to_owned());
        let review = row[6].as_str();
        if let Some(id) = review.strip_prefix("finding ") {
            assert!(findings.contains(id), "{}:{}: {id} is not in findings.csv", row[2], row[3]);
        } else {
            assert!(
                matches!(review, "ok" | "fixed" | "not user text"),
                "{}:{}: not reviewed: {review:?} for {:?}",
                row[2],
                row[3],
                row[4]
            );
        }
    }
    for name in ["core", "drc", "rules", "route", "zone"] {
        assert!(crates.contains(&format!("ticad-{name}")), "no reviewed string of ticad-{name}");
    }
}

fn board(src: &str) -> Board {
    board_from_tree(&ticad_sexpr::parse(src).unwrap(), None).unwrap()
}

/// Thin track, small via, close holes, close tracks, copper at the edge and a sharp corner.
fn violating_board() -> Board {
    let mut b = board(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "") (net 1 "N1") (net 2 "N2")
  (gr_rect (start 0 0) (end 50 50) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (segment (start 10 10) (end 15 10) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000010"))
  (segment (start 10 10.3) (end 15 10.3) (width 0.25) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000011"))
  (segment (start 0.1 20) (end 0.1 25) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000014"))
  (segment (start 10 20) (end 15 20) (width 0.05) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000015"))
  (segment (start 15 20) (end 14 22) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000016"))
  (via (at 30 10) (size 0.2) (drill 0.18) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000020"))
  (via (at 30 20) (size 0.5) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000021"))
  (via (at 30.6 20) (size 0.5) (drill 0.4) (layers "F.Cu" "B.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000022"))
)"#,
    );
    let rules = std::sync::Arc::make_mut(&mut b.rules);
    rules.min_clearance = 200_000;
    rules.min_copper_edge_clearance = 300_000;
    rules.min_track_width = 150_000;
    rules.min_via_diameter = 400_000;
    rules.min_annular_ring = 100_000;
    rules.min_hole_to_hole = 250_000;
    b.custom_rules = "(version 1)\n(rule \"angles\" (constraint track_angle (min 90deg)))\n".to_owned();
    b
}

/// The value as the violation text must show it.
fn shown(kind: &str, v: i64) -> String {
    match kind {
        "track_angle" => format!("{:.1}°", v as f64 / 1000.0),
        _ => ticad_drc::violation::fmt_mm_readout(v),
    }
}

/// Violation types that lack a required or an actual value. Add a type only if it has nothing to
/// measure, or with a row in findings.csv.
const WITHOUT_BOTH_VALUES: &[&str] = &[
    "track_dangling",    // a free end: no limit and nothing measured
    "via_dangling",      // likewise
    "unconnected_items", // the length of the missing connection only: no limit
    "copper_sliver",     // no measured width: ENG-08
    "connection_width",  // no measured width: ENG-08
];

#[test]
fn violation_texts_include_required_and_actual() {
    let b = violating_board();
    let violations = ticad_drc::run(&b, &CopperIndex::build(&b), &DrcOptions::default());
    let mut kinds = BTreeSet::new();
    for v in &violations {
        let (Some(required), Some(actual)) = (v.required, v.actual) else {
            assert!(WITHOUT_BOTH_VALUES.contains(&v.kind), "{} gives no required or actual value: {}", v.kind, v.describe());
            continue;
        };
        kinds.insert(v.kind);
        let (req, act) = (shown(v.kind, required), shown(v.kind, actual));
        let text = v.describe();
        assert!(text.contains(&format!("required {req}, actual {act}")), "{}: {text}", v.kind);

        let records = [ReportViolation::from_violation(&b, v)];
        let results = DrcResults::new(&b, &records);
        let full = report(&results, ReportFormat::Text);
        assert!(full.contains(&format!("required={req} actual={act}")), "{}: {full}", v.kind);
        let first = full.lines().nth(1).unwrap_or_default();
        assert!(first.contains(" need ") && first.contains(" have "), "{}: {first}", v.kind);
        if v.kind == "track_angle" {
            assert!(first.contains(&format!("need {req} have {act}")), "{first}");
        }
    }
    for kind in ["clearance", "track_width", "via_diameter", "annular_width", "hole_to_hole", "copper_edge_clearance", "track_angle"] {
        assert!(kinds.contains(kind), "no {kind} violation with both values; got {kinds:?}");
    }
}

#[test]
fn violation_values_that_are_not_lengths_have_their_own_unit() {
    let b = violating_board();
    let text = |kind: &'static str, required: i64, actual: i64| {
        Violation::new(&b, kind, "r", Vec::new(), Point::ZERO, None, Some(required), Some(actual)).describe()
    };
    assert!(text("aspect_ratio", 8_000, 10_500).contains("required 8.00:1, actual 10.50:1"));
    assert!(text("flex_bend_track_angle", 0, 45_000).contains("required 0.0°, actual 45.0°"));
    assert!(text("starved_thermal", 2, 1).contains("required 2 spokes, actual 1 spokes"));
}

/// The four rule names that the review reworded keep their identifier; only the shown text differs.
#[test]
fn reworded_rule_names_change_only_the_shown_text() {
    let b = violating_board();
    for (kind, rule, shown) in [
        ("track_not_centered_on_via", "track not centered on via", "track not centred on via"),
        ("mask_web", "Minimum solder mask web", "minimum solder mask web"),
        ("solder_mask_bridge", "Solder mask bridge", "solder mask bridge"),
    ] {
        let v = Violation::new(&b, kind, rule, Vec::new(), Point::ZERO, None, None, None);
        assert_eq!(v.rule, rule);
        assert!(v.describe().contains(shown), "{}", v.describe());
        assert_eq!(ReportViolation::from_violation(&b, &v).rule, rule);
    }
}

/// Every identifier of the pre-review list still exists: agents, waivers and reports use them.
#[test]
fn message_ids_unchanged() {
    let checks: BTreeSet<&str> = ticad_drc::check::Registry::default_checks().ids().into_iter().collect();
    let sources = |dir: &str| {
        let mut all = String::new();
        let mut stack = vec![root().join(dir)];
        while let Some(path) = stack.pop() {
            if path.is_dir() {
                stack.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
            } else if path.extension().is_some_and(|x| x == "rs") {
                all.push_str(&std::fs::read_to_string(&path).unwrap());
            }
        }
        all
    };
    let drc = sources("crates/ticad-drc/src");
    // Where rule names are made: no test modules, and not violation.rs, which maps names to the
    // shown text and so would still hold a name that no check uses.
    let mut rule_sources = String::new();
    let mut stack = vec![root().join("crates/ticad-drc/src")];
    while let Some(path) = stack.pop() {
        if path.is_dir() {
            stack.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
        } else if path.extension().is_some_and(|x| x == "rs") && !path.ends_with("violation.rs") {
            let src = std::fs::read_to_string(&path).unwrap();
            rule_sources.push_str(src.split("#[cfg(test)]").next().unwrap_or_default());
        }
    }

    let mut counted = 0;
    let list = read("crates/ticad-drc/tests/fixtures/message_ids.txt");
    for line in list.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
        // A built-in rule name: check settings, waivers, reports and scripts compare it exactly.
        if let Some(rule) = line.strip_prefix("rule ") {
            assert!(rule_sources.contains(&format!("\"{rule}\"")), "built-in rule name {rule:?} is gone");
            counted += 1;
            continue;
        }
        let words: Vec<&str> = line.split(' ').collect();
        match words.as_slice() {
            ["check", id] => assert!(checks.contains(id), "check {id} is gone"),
            ["kind", id] => assert!(drc.contains(&format!("\"{id}\"")), "violation type {id} is gone"),
            ["error", file, id] => {
                let (name, variant) = id.split_once("::").expect("Enum::Variant");
                let src = read(file);
                let body = src.split_once(&format!("enum {name} ")).map(|(_, rest)| rest);
                let body = body.and_then(|rest| rest.split_once("\n}")).map(|(body, _)| body);
                let found = body.is_some_and(|body| {
                    body.lines().any(|l| {
                        l.trim_start().strip_prefix(variant).is_some_and(|r| !r.starts_with(char::is_alphanumeric))
                    })
                });
                assert!(found, "{file}: error {id} is gone");
            }
            _ => panic!("bad line: {line}"),
        }
        counted += 1;
    }
    assert!(counted > 150, "the pre-review list is truncated: {counted}");
}
