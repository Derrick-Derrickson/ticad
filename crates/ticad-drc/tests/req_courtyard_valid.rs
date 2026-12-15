//! Missing and malformed courtyard checks (T3.055, REQ_RUL_052, REQ_RUL_053, REQ_BRD_204).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use ticad_drc::checks::courtyard_valid::{courtyard_issues, ring_self_intersection, Problem, MALFORMED, MISSING};
use ticad_drc::{DrcOptions, Severity, Violation};
use ticad_geom::CopperIndex;
use ticad_model::read::board_from_tree;
use ticad_model::{Board, LayerId, Point};
use ticad_sexpr::parse;

const MM: i64 = 1_000_000;

fn line(a: &str, b: &str, n: u32, k: u32) -> String {
    format!("(fp_line (start {a}) (end {b}) (stroke (width 0.05) (type solid)) (layer \"F.CrtYd\") (uuid \"00000000-0000-0000-0000-00000000{n:02}{k:02}\"))")
}

fn fp(reference: &str, n: u32, x: i32, body: &str, attr: &str) -> String {
    format!(
        r#"  (footprint "T:{reference}" (layer "F.Cu") (uuid "00000000-0000-0000-0000-0000000{n:02}001") (at {x} 0) {attr}
    (property "Reference" "{reference}" (at 0 0) (layer "F.Fab") (uuid "00000000-0000-0000-0000-0000000{n:02}004"))
    {body}
    (pad "1" smd rect (at 0 0) (size 0.5 0.5) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-0000000{n:02}003")))
"#
    )
}

/// NONE has no courtyard; EXEMPT has none but allows it; OPEN is three sides of a square; BOW is
/// a polygon that crosses itself; BOWL is the same bow tie drawn with lines; GOOD is a rectangle;
/// GAP is a square with a 0.5 mm gap in its left side.
fn board_text() -> String {
    let mut s = String::from(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew") (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (39 "F.Mask" user) (35 "F.Paste" user) (44 "Edge.Cuts" user) (46 "B.CrtYd" user) (47 "F.CrtYd" user) (49 "F.Fab" user))
  (setup (pad_to_mask_clearance 0)) (net 0 "")
  (gr_rect (start -10 -10) (end 70 10) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))
"#,
    );
    s += &fp("NONE", 1, 0, "", "");
    s += &fp("EXEMPT", 2, 10, "", "(attr smd allow_missing_courtyard)");
    s += &fp("OPEN", 3, 20, &[line("-1 -1", "1 -1", 3, 1), line("1 -1", "1 1", 3, 2), line("1 1", "-1 1", 3, 3)].join(" "), "");
    s += &fp(
        "BOW",
        4,
        30,
        r#"(fp_poly (pts (xy -1 -1) (xy 1 1) (xy 1 -1) (xy -1 1)) (stroke (width 0.05) (type solid)) (fill none) (layer "F.CrtYd") (uuid "00000000-0000-0000-0000-000000004a01"))"#,
        "",
    );
    s += &fp("BOWL", 5, 40, &[line("-1 -1", "1 1", 5, 1), line("1 1", "1 -1", 5, 2), line("1 -1", "-1 1", 5, 3), line("-1 1", "-1 -1", 5, 4)].join(" "), "");
    s += &fp(
        "GOOD",
        6,
        50,
        r#"(fp_rect (start -1 -1) (end 1 1) (stroke (width 0.05) (type solid)) (fill none) (layer "F.CrtYd") (uuid "00000000-0000-0000-0000-000000006a01"))"#,
        "",
    );
    s += &fp("GAP", 7, 60, &[line("-1 -1", "1 -1", 7, 1), line("1 -1", "1 1", 7, 2), line("1 1", "-1 1", 7, 3), line("-1 1", "-1 -0.5", 7, 4)].join(" "), "");
    s += ")\n";
    s
}

fn board() -> Board {
    board_from_tree(&parse(&board_text()).unwrap(), None).unwrap()
}

fn drc(b: &Board, kind: &str) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    ticad_drc::run(b, &idx, &DrcOptions::default()).into_iter().filter(|v| v.kind == kind).collect()
}

fn refs(b: &Board, v: &[Violation]) -> Vec<String> {
    v.iter().map(|v| b.footprints.iter().find(|f| f.uuid == v.item_uuids[0]).unwrap().reference.clone()).collect()
}

// req: REQ_RUL_052
#[test]
fn req_rul_052_footprint_without_courtyard() {
    // Off by default, as in KiCad.
    let mut b = board();
    assert!(drc(&b, MISSING).is_empty());

    // With a severity set, only NONE: EXEMPT allows it, and an open outline is malformed rather
    // than missing.
    std::sync::Arc::make_mut(&mut b.rules).rule_severities.insert(MISSING.into(), "warning".into());
    let v = drc(&b, MISSING);
    assert_eq!(refs(&b, &v), vec!["NONE"]);
    assert_eq!(v[0].severity, Severity::Warning);
    assert_eq!(v[0].pos, Point::new(0, 0), "the marker is on the footprint");
    assert_eq!(v[0].layer, None);
    std::sync::Arc::make_mut(&mut b.rules).rule_severities.insert(MISSING.into(), "error".into());
    assert_eq!(drc(&b, MISSING)[0].severity, Severity::Error);
}

// req: REQ_RUL_053
#[test]
fn req_rul_053_open_and_self_intersecting_courtyard() {
    let b = board();
    let v = drc(&b, MALFORMED);
    let mut r = refs(&b, &v);
    r.sort();
    assert_eq!(r, vec!["BOW", "BOWL", "GAP", "OPEN"], "{v:#?}");
    assert!(v.iter().all(|v| v.severity == Severity::Error && v.layer == Some(LayerId::F_CRTYD)));
    let at = |name: &str| v.iter().find(|x| x.rule.starts_with(&format!("{name} "))).unwrap();
    // The marker is in the middle of the gap, between (-1, -1) and (-1, -0.5) mm of GAP at x 60.
    assert_eq!(at("GAP").pos, Point::new(59 * MM, -3 * MM / 4));
    assert!(at("GAP").rule.ends_with("courtyard not closed"));
    // OPEN's open ends are (-1, -1) and (-1, 1) mm: the marker is between them.
    assert_eq!(at("OPEN").pos, Point::new(19 * MM, 0));
    // The bow ties cross at their centre.
    assert_eq!(at("BOW").pos, Point::new(30 * MM, 0));
    assert_eq!(at("BOWL").pos, Point::new(40 * MM, 0));
    assert!(at("BOW").rule.ends_with("courtyard self-intersecting"));

    // A project severity of ignore turns it off.
    let mut b = board();
    std::sync::Arc::make_mut(&mut b.rules).rule_severities.insert(MALFORMED.into(), "ignore".into());
    assert!(drc(&b, MALFORMED).is_empty());

    // Rings that only share corners with their neighbours, or touch an edge, are told apart.
    let p = |x: i64, y: i64| Point::new(x * MM, y * MM);
    assert_eq!(ring_self_intersection(&[p(0, 0), p(2, 0), p(2, 2), p(0, 2)]), None);
    assert_eq!(ring_self_intersection(&[p(0, 0), p(2, 0), p(2, 2), p(0, 2), p(0, 0)]), None, "a closing point");
    assert_eq!(ring_self_intersection(&[p(0, 0), p(4, 0), p(4, 4), p(2, 0), p(0, 4)]), Some(p(2, 0)), "a vertex on an edge");
}

// req: REQ_BRD_204
#[test]
fn req_brd_204_report_lists_missing_and_malformed() {
    let b = board();
    let issues = courtyard_issues(&b);
    let list: Vec<(String, &str)> = issues.iter().map(|i| (b.footprints[i.footprint].reference.clone(), i.kind())).collect();
    assert_eq!(
        list,
        vec![
            ("NONE".to_owned(), MISSING),
            ("OPEN".to_owned(), MALFORMED),
            ("BOW".to_owned(), MALFORMED),
            ("BOWL".to_owned(), MALFORMED),
            ("GAP".to_owned(), MALFORMED)
        ]
    );
    assert!(matches!(issues[1].problem, Problem::Open { side: LayerId::F_CRTYD, .. }));
    assert!(matches!(issues[2].problem, Problem::SelfIntersecting { side: LayerId::F_CRTYD, .. }));

    // The command lists them whatever the checks' severities.
    let dir = TempDir(std::env::temp_dir().join(format!("ticad_t3_055_report_{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let path = dir.0.join("b.kicad_pcb");
    std::fs::write(&path, board_text()).unwrap();
    let reg = Arc::new(ticad_edit::commands::registry());
    let mut e = ticad_engine::Engine::new();
    e.open(&path).unwrap();
    e.set_dispatch(reg);
    let reply = e.invoke("inspect.courtyards", ticad_engine::command::Params::new());
    let text = reply.text.clone();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "courtyards: 1 missing, 4 malformed", "{text}");
    assert_eq!(lines[1], "NONE\tmissing_courtyard\t-\tno courtyard\tat (0.0000 mm, 0.0000 mm)");
    assert_eq!(lines[5], "GAP\tmalformed_courtyard\tF.CrtYd\tcourtyard not closed\tat (59.0000 mm, -0.7500 mm)");
    assert_eq!(lines.len(), 6);
}

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The footprint uuids of KiCad's violations of `kind`.
fn kicad_footprints(json: &str, kind: &str) -> BTreeSet<String> {
    let v: serde_json::Value = serde_json::from_str(json).expect("kicad-cli JSON");
    v["violations"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|x| x["type"] == kind)
        .flat_map(|x| x["items"].as_array().into_iter().flatten().filter_map(|i| i["uuid"].as_str().map(str::to_owned)).collect::<Vec<_>>())
        .collect()
}

#[test]
fn courtyard_validity_parity_with_kicad_cli() {
    assert!(Command::new("kicad-cli").arg("--version").output().is_ok(), "kicad-cli not found in PATH");
    let dir = TempDir(std::env::temp_dir().join(format!("ticad_t3_055_{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let pcb = dir.0.join("fixture.kicad_pcb");
    let json = dir.0.join("drc.json");
    std::fs::write(&pcb, board_text()).unwrap();
    // Missing courtyards are reported once the project sets a severity, in KiCad as in ticad.
    std::fs::write(dir.0.join("fixture.kicad_pro"), r#"{"board":{"design_settings":{"rule_severities":{"missing_courtyard":"error"}}}}"#).unwrap();
    let status = Command::new("kicad-cli").args(["pcb", "drc", "--format", "json", "-o"]).arg(&json).arg(&pcb).status().unwrap();
    assert!(status.success(), "kicad-cli pcb drc failed");
    let report = std::fs::read_to_string(&json).unwrap();
    let (b, _) = ticad_model::load(&pcb).unwrap();
    for kind in [MISSING, MALFORMED] {
        let theirs = kicad_footprints(&report, kind);
        let ours: BTreeSet<String> = drc(&b, kind).iter().flat_map(|v| v.item_uuids.clone()).collect();
        assert!(!theirs.is_empty(), "{kind}: KiCad reports the fixture");
        // KiCad puts a marker at each open end; ticad one in each gap: compare the footprints.
        assert_eq!(ours, theirs, "{kind}");
    }
}
