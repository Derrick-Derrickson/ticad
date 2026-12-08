//! T2.523: Unresolved text variables DRC check (REQ_RUL_117).

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use ticad_drc::check::{Ctx, Registry};
use ticad_drc::{DrcOptions, Severity, Violation};
use ticad_geom::CopperIndex;
use ticad_model::{read, Board, Point, Rect};
use ticad_sexpr::parse;

static SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("ticad_drc_text_vars_{prefix}_{}_{id}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run_drc(b: &Board) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    let opts = DrcOptions::default();
    Registry::default_checks().run(&Ctx::new(b, &idx, &opts), None)
}

fn unresolved_violations(b: &Board) -> Vec<Violation> {
    run_drc(b)
        .into_iter()
        .filter(|v| v.kind == "unresolved_variable")
        .collect()
}

fn parse_board(src: &str) -> Board {
    read::from_sexpr(&parse(src).unwrap()).unwrap()
}

// req: REQ_RUL_117
#[test]
fn req_rul_117_text_with_unresolved_variable_or_field_flagged() {
    let mut b = parse_board(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (title_block (title "MainBoard") (rev "B"))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (37 "F.SilkS" user)
    (44 "Edge.Cuts" user)
    (49 "F.Fab" user)
  )
  (net 0 "")
  (gr_rect (start -40 -40) (end 40 40) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (gr_text "${MISSING_VAR}" (at -10 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000010"))
  (gr_text_box "${BOX_MISSING}" (start -10 5) (end 10 15) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000011"))
  (gr_text "${R1:MISSING_FIELD}" (at -10 20) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000012"))
  (gr_text "${R99:VALUE}" (at -10 25) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000013"))
  (gr_text "${PART}" (at 20 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000014"))
  (gr_text "${LOOP}" (at 20 5) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000015"))
  (footprint "R_0603" (layer "F.Cu") (at 10 10) (uuid "00000000-0000-0000-0000-000000000100")
    (property "Reference" "R1" (at 0 -1.5) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000101"))
    (property "Value" "10k" (at 0 1.5) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000102"))
    (property "Note" "${HIDDEN_UNRESOLVED}" (at 0 3) (layer "F.Fab") (hide yes) (uuid "00000000-0000-0000-0000-000000000103"))
    (fp_text user "${FP_UNRESOLVED}" (at 0 4.5) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000104"))
  )
)"#,
    );
    b.vars.user.insert("PART".into(), "${NO_SUCH_SUB}-100".into());
    b.vars.user.insert("LOOP".into(), "x${LOOP}".into());

    let reg = Registry::default_checks();
    assert!(reg.ids().contains(&"unresolved_variable"));

    let viols = unresolved_violations(&b);
    assert_eq!(viols.len(), 8, "expected 8 unresolved_variable violations, got: {viols:#?}");
    assert!(viols.iter().all(|v| v.severity == Severity::Error));

    let by_uuid = |u: &str| viols.iter().find(|v| v.item_uuids.iter().any(|x| x == u));
    assert!(by_uuid("00000000-0000-0000-0000-000000000010").unwrap().rule.contains("MISSING_VAR"));
    assert!(by_uuid("00000000-0000-0000-0000-000000000011").unwrap().rule.contains("BOX_MISSING"));
    assert!(by_uuid("00000000-0000-0000-0000-000000000012").unwrap().rule.contains("R1:MISSING_FIELD"));
    assert!(by_uuid("00000000-0000-0000-0000-000000000013").unwrap().rule.contains("R99:VALUE"));
    assert!(by_uuid("00000000-0000-0000-0000-000000000014").unwrap().rule.contains("NO_SUCH_SUB"));
    assert!(by_uuid("00000000-0000-0000-0000-000000000015").unwrap().rule.contains("LOOP"));
    assert!(by_uuid("00000000-0000-0000-0000-000000000104").unwrap().rule.contains("FP_UNRESOLVED"));
    assert!(viols.iter().any(|v| v.rule.contains("HIDDEN_UNRESOLVED")));

    // Region scoping returns only violations whose position lies inside the region.
    let idx = CopperIndex::build(&b);
    let opts = DrcOptions::default();
    let region = Rect::from_points(Point::new(-15_000_000, -5_000_000), Point::new(0, 3_000_000));
    let scoped: Vec<_> = reg
        .run(&Ctx::new(&b, &idx, &opts), Some(region))
        .into_iter()
        .filter(|v| v.kind == "unresolved_variable")
        .collect();
    assert_eq!(scoped.len(), 1);
    assert_eq!(scoped[0].item_uuids, vec!["00000000-0000-0000-0000-000000000010"]);
}

#[test]
fn resolved_and_escaped_text_not_flagged() {
    let mut b = parse_board(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (title_block
    (title "MainBoard")
    (date "2026-11-01")
    (rev "B")
    (company "ACME")
    (comment 1 "Rev note")
  )
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (37 "F.SilkS" user)
    (44 "Edge.Cuts" user)
    (49 "F.Fab" user)
  )
  (net 0 "")
  (gr_rect (start -40 -40) (end 40 40) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (gr_text "${TITLE} ${REVISION} ${DATE} ${ISSUE_DATE} ${COMPANY} ${COMMENT1} ${THICKNESS} ${LAYER}" (at 0 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000010"))
  (gr_text "${customer} ${PART} ${R1:VALUE} ${R2:MPN}" (at 0 5) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000011"))
  (gr_text "$100 $$ ${} plain text ${UNCLOSED" (at 0 10) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000012"))
  (footprint "R_0603" (layer "F.Cu") (at 10 10) (uuid "00000000-0000-0000-0000-000000000100")
    (property "Reference" "R1" (at 0 -1.5) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000101"))
    (property "Value" "10k" (at 0 1.5) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000102"))
    (fp_text user "${REFERENCE} ${VALUE} ${R2:VALUE}" (at 0 3) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000103"))
  )
  (footprint "R_0603" (layer "F.Cu") (at 20 10) (uuid "00000000-0000-0000-0000-000000000200")
    (property "Reference" "R2" (at 0 -1.5) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000201"))
    (property "Value" "4k7" (at 0 1.5) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000202"))
    (property "MPN" "ACME-4K7" (at 0 3) (layer "F.Fab") (hide yes) (uuid "00000000-0000-0000-0000-000000000203"))
  )
)"#,
    );
    b.vars.user.insert("CUSTOMER".into(), "ACME".into());
    b.vars.user.insert("PART".into(), "${CUSTOMER}-100".into());

    let viols = unresolved_violations(&b);
    assert!(viols.is_empty(), "expected no unresolved_variable violations, got: {viols:#?}");
}

#[test]
fn kicad_agrees_on_the_fixture() {
    if Command::new("kicad-cli").arg("--version").output().is_err() {
        panic!("kicad-cli not found in PATH");
    }

    let pcb = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (title_block (title "MyBoard") (rev "A") (company "ACME"))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (37 "F.SilkS" user)
    (44 "Edge.Cuts" user)
    (49 "F.Fab" user)
  )
  (net 0 "")
  (gr_rect (start -40 -40) (end 40 40) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (gr_text "${TITLE}" (at -20 -20) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000010"))
  (gr_text "${NOPE}" (at -20 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000011"))
  (gr_text "$100" (at -20 20) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000012"))
  (gr_text_box "${BOX_NOPE}" (start 0 -20) (end 20 -10) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000013"))
  (footprint "R_0603" (layer "F.Cu") (at 10 10) (uuid "00000000-0000-0000-0000-000000000100")
    (property "Reference" "R1" (at 0 -1.5) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000101"))
    (property "Value" "10k" (at 0 1.5) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000102"))
    (fp_text user "${VALUE}" (at 0 3.5) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000103"))
    (fp_text user "${FP_BAD}" (at 0 5.5) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000104"))
  )
)
"#;

    let guard = TempDirGuard::new("kicad");
    let pcb_path = guard.0.join("fixture.kicad_pcb");
    let json_path = guard.0.join("drc.json");
    std::fs::write(&pcb_path, pcb).unwrap();

    let status = Command::new("kicad-cli")
        .args(["pcb", "drc", "--severity-all", "--format", "json", "-o"])
        .arg(&json_path)
        .arg(&pcb_path)
        .status()
        .unwrap();
    assert!(status.success(), "kicad-cli pcb drc failed");
    let kicad_out = std::fs::read_to_string(&json_path).unwrap();
    let kicad_json: serde_json::Value = serde_json::from_str(&kicad_out).unwrap();

    let mut kicad_uuids: Vec<Vec<String>> = kicad_json["violations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["type"].as_str() == Some("unresolved_variable"))
        .map(|v| {
            let mut uuids: Vec<String> = v["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|it| it["uuid"].as_str().map(str::to_owned))
                .collect();
            uuids.sort();
            uuids
        })
        .collect();
    kicad_uuids.sort();

    let (board, _) = ticad_model::load(&pcb_path).unwrap();
    let mut our_uuids: Vec<Vec<String>> = unresolved_violations(&board)
        .into_iter()
        .map(|v| {
            let mut uuids = v.item_uuids;
            uuids.sort();
            uuids
        })
        .collect();
    our_uuids.sort();

    assert_eq!(kicad_uuids, our_uuids, "ticad and KiCad disagree on unresolved_variable: {kicad_out}");
}
