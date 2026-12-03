//! T2.506: Track angle (REQ_RUL_060), segment length (REQ_RUL_061), and off-centre via entry (REQ_RUL_062).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::read::board_from_tree;
use ticad_model::Board;
use ticad_sexpr::parse;

fn board_from_sexpr(src: &str) -> Board {
    board_from_tree(&parse(src).unwrap(), None).unwrap()
}

fn run_drc(b: &Board) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    ticad_drc::run(b, &idx, &DrcOptions::default())
}

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_t2_506_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// req: REQ_RUL_060
#[test]
fn req_rul_060_angle_between_connected_segments_outside_limits_flagged() {
    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "SIG")
  (net 2 "OTHER")
  (gr_rect (start -30 -30) (end 30 30) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  (segment (start 0 0) (end 5 0) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000101"))
  (segment (start 5 0) (end 4 2) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000102"))

  (segment (start 0 5) (end 5 5) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000201"))
  (segment (start 5 5) (end 9.9 5.5) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000202"))

  (segment (start 0 10) (end 5 10) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000301"))
  (segment (start 5 10) (end 8 13) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000302"))

  (segment (start 0 15) (end 5 15) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000401"))
  (segment (start 5.01 15) (end 4 17) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000402"))

  (segment (start 0 -5) (end 5 -5) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000501"))
  (segment (start 5 -5) (end 4 -3) (width 0.25) (layer "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000502"))

  (segment (start 0 -10) (end 5 -10) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000601"))
  (segment (start 5 -10) (end 4 -8) (width 0.25) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000602"))
)
"#;
    let mut b = board_from_sexpr(src);
    b.custom_rules = r#"(version 1)
(rule "angle_limits"
  (constraint track_angle (min 90deg) (max 150deg)))
"#
    .to_owned();

    let got: BTreeSet<Vec<String>> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "track_angle")
        .map(|mut v| {
            v.item_uuids.sort();
            v.item_uuids
        })
        .collect();

    let expected: BTreeSet<Vec<String>> = [
        vec![
            "00000000-0000-0000-0000-000000000101".to_owned(),
            "00000000-0000-0000-0000-000000000102".to_owned(),
        ],
        vec![
            "00000000-0000-0000-0000-000000000201".to_owned(),
            "00000000-0000-0000-0000-000000000202".to_owned(),
        ],
    ]
    .into_iter()
    .collect();

    assert_eq!(got, expected);
}

// req: REQ_RUL_061
#[test]
fn req_rul_061_segment_length_outside_limits_flagged() {
    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "SIG")
  (gr_rect (start -30 -30) (end 30 30) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  (segment (start 0 0) (end 0.2 0) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000101"))
  (segment (start 0 2) (end 12 2) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000102"))
  (arc (start 0 4) (mid 0.1 4.1) (end 0.2 4) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000103"))
  (segment (start 0 6) (end 3 6) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000104"))
)
"#;
    let mut b = board_from_sexpr(src);
    b.custom_rules = r#"(version 1)
(rule "length_limits"
  (constraint track_segment_length (min 0.5mm) (max 10mm)))
"#
    .to_owned();

    let mut got: Vec<String> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "track_segment_length")
        .map(|v| v.item_uuids[0].clone())
        .collect();
    got.sort();

    assert_eq!(
        got,
        vec![
            "00000000-0000-0000-0000-000000000101".to_owned(),
            "00000000-0000-0000-0000-000000000102".to_owned(),
            "00000000-0000-0000-0000-000000000103".to_owned(),
        ]
    );
}

// req: REQ_RUL_062
#[test]
fn req_rul_062_track_end_off_via_centre_flagged() {
    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (1 "In1.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "SIG")
  (net 2 "OTHER")
  (gr_rect (start -30 -30) (end 30 30) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  (via (at 0 0) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000301"))
  (segment (start -5 0) (end 0.15 0) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000302"))
  (segment (start 0.6 0) (end 5 2) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000304"))
  (segment (start 0.15 5) (end 0.15 0.1) (width 0.25) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000305"))

  (via (at 20 0) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000306"))
  (segment (start 20 0) (end 25 0) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000303"))

  (via (at 10 0) (size 0.8) (drill 0.4) (layers "F.Cu" "In1.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000401"))
  (segment (start 5 0) (end 10.15 0) (width 0.25) (layer "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000402"))
)
"#;
    let mut b = board_from_sexpr(src);
    // KiCad 10 defaults `track_not_centered_on_via` to ignore unless .kicad_pro enables it.
    let default_got: Vec<_> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "track_not_centered_on_via")
        .collect();
    assert!(default_got.is_empty(), "expected no violations by default, got: {default_got:?}");

    std::sync::Arc::make_mut(&mut b.rules)
        .rule_severities
        .insert("track_not_centered_on_via".to_owned(), "warning".to_owned());

    let got: Vec<(String, ticad_drc::Severity, Vec<String>)> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "track_not_centered_on_via")
        .map(|mut v| {
            v.item_uuids.sort();
            (v.kind.to_owned(), v.severity, v.item_uuids)
        })
        .collect();

    assert_eq!(
        got,
        vec![(
            "track_not_centered_on_via".to_owned(),
            ticad_drc::Severity::Warning,
            vec![
                "00000000-0000-0000-0000-000000000301".to_owned(),
                "00000000-0000-0000-0000-000000000302".to_owned(),
            ]
        )]
    );
}

#[test]
fn kicad_agrees_for_track_not_centered_on_via() {
    if Command::new("kicad-cli").arg("--version").output().is_err() {
        panic!("kicad-cli not found in PATH");
    }
    let pcb = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "A")
  (gr_rect (start -10 -10) (end 50 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))

  (via (at 0 0) (size 1.0) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000100"))
  (segment (start 0 0) (end -5 0) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000101"))

  (via (at 10 0) (size 1.0) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000200"))
  (segment (start 10.0001 0) (end 10 5) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000201"))

  (via (at 20 0) (size 1.0) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000300"))
  (segment (start 20.5 0) (end 25 0) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000301"))

  (via (at 30 0) (size 1.0) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000400"))
  (segment (start 30.499 0) (end 35 0) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000401"))

  (via (at 40 0) (size 1.0) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000500"))
  (segment (start 40.1 0) (end 40.2 0) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000501"))

  (via (at 50 0) (size 1.0) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000600"))
  (segment (start 50 0) (end 55 0) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000601"))
  (segment (start 50.2 0) (end 50.2 5) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000602"))
  (segment (start 50.2 0) (end 50.2 -5) (width 0.25) (layer "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000603"))
)
"#;
    let pro = r#"{"board":{"design_settings":{"rule_severities":{"track_not_centered_on_via":"warning"}}}}"#;

    let guard = TempDirGuard::new("kicad_via_center");
    let pcb_path = guard.0.join("fixture.kicad_pcb");
    let pro_path = guard.0.join("fixture.kicad_pro");
    let json_path = guard.0.join("drc.json");
    std::fs::write(&pcb_path, pcb).unwrap();
    std::fs::write(&pro_path, pro).unwrap();

    let status = Command::new("kicad-cli")
        .args(["pcb", "drc", "--severity-all", "--format", "json", "-o"])
        .arg(&json_path)
        .arg(&pcb_path)
        .status()
        .unwrap();
    assert!(status.success(), "kicad-cli pcb drc failed");
    let kicad_out = std::fs::read_to_string(&json_path).unwrap();
    let (board, _) = ticad_model::load(&pcb_path).unwrap();

    let ours: Vec<(String, Vec<String>)> = {
        let mut v: Vec<(String, Vec<String>)> = run_drc(&board)
            .into_iter()
            .filter(|v| v.kind == "track_not_centered_on_via")
            .map(|mut v| {
                v.item_uuids.sort();
                (v.kind.to_owned(), v.item_uuids)
            })
            .collect();
        v.sort();
        v
    };

    let kicad_viols: Vec<(String, Vec<String>)> = {
        let mut v: Vec<(String, Vec<String>)> = parse_kicad_violations(&kicad_out)
            .into_iter()
            .filter(|(k, _)| k == "track_not_centered_on_via")
            .collect();
        v.sort();
        v
    };

    assert_eq!(kicad_viols.len(), 5);
    assert_eq!(kicad_viols, ours, "kicad-cli violations disagree with ticad: {kicad_out}");
}

#[test]
fn kicad_agrees_for_angle_and_length() {
    if Command::new("kicad-cli").arg("--version").output().is_err() {
        panic!("kicad-cli not found in PATH");
    }
    let pcb = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "SIG")
  (gr_rect (start -30 -30) (end 30 30) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  (segment (start 0 0) (end 5 0) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000101"))
  (segment (start 5 0) (end 4 2) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000102"))

  (segment (start 0 5) (end 5 5) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000201"))
  (segment (start 5 5) (end 9.9 5.5) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000202"))

  (segment (start 0 10) (end 5 10) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000301"))
  (segment (start 5 10) (end 8 13) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000302"))

  (segment (start 0 -5) (end 0.2 -5) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000401"))
  (segment (start 0 -10) (end 12 -10) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000402"))
  (arc (start 0 -15) (mid 0.1 -14.9) (end 0.2 -15) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000403"))
)
"#;
    let dru = r#"(version 1)
(rule "angle_limits"
  (constraint track_angle (min 90) (max 150)))
(rule "length_limits"
  (constraint track_segment_length (min 0.5mm) (max 10mm)))
"#;

    let guard = TempDirGuard::new("kicad");
    let pcb_path = guard.0.join("fixture.kicad_pcb");
    let dru_path = guard.0.join("fixture.kicad_dru");
    let json_path = guard.0.join("drc.json");
    std::fs::write(&pcb_path, pcb).unwrap();
    std::fs::write(&dru_path, dru).unwrap();

    let status = Command::new("kicad-cli")
        .args(["pcb", "drc", "--severity-all", "--format", "json", "-o"])
        .arg(&json_path)
        .arg(&pcb_path)
        .status()
        .unwrap();
    assert!(status.success(), "kicad-cli pcb drc failed");
    let kicad_out = std::fs::read_to_string(&json_path).unwrap();
    let (board, _) = ticad_model::load(&pcb_path).unwrap();

    let ours: BTreeSet<(String, Vec<String>)> = run_drc(&board)
        .into_iter()
        .filter(|v| v.kind == "track_angle" || v.kind == "track_segment_length")
        .map(|mut v| {
            v.item_uuids.sort();
            (v.kind.to_owned(), v.item_uuids)
        })
        .collect();

    let kicad_viols: BTreeSet<(String, Vec<String>)> = parse_kicad_violations(&kicad_out)
        .into_iter()
        .filter(|(k, _)| k == "track_angle" || k == "track_segment_length")
        .collect();

    assert_eq!(kicad_viols, ours, "kicad-cli violations disagree with ticad: {kicad_out}");
}

fn parse_kicad_violations(json: &str) -> Vec<(String, Vec<String>)> {
    let key = "\"violations\"";
    let start = json.find(key).expect("missing violations key");
    let rest = &json[start + key.len()..];
    let arr_open = rest.find('[').expect("missing violations array");
    let body = &rest[arr_open + 1..];

    let mut out = Vec::new();
    let mut depth = 1i32;
    let mut obj_start = None;
    let mut in_str = false;
    let mut esc = false;
    for (i, ch) in body.char_indices() {
        if in_str {
            if esc {
                esc = false;
            } else if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '{' => {
                if depth == 1 {
                    obj_start = Some(i);
                }
                depth += 1;
            }
            '}' => {
                depth -= 1;
                if depth == 1
                    && let Some(s) = obj_start.take()
                {
                    let obj = &body[s..=i];
                    if let Some(kind) = extract_str(obj, "\"type\"") {
                        let mut uuids = extract_uuids(obj);
                        uuids.sort();
                        out.push((kind, uuids));
                    }
                }
            }
            ']' if depth == 1 => break,
            _ => {}
        }
    }
    out
}

fn extract_str(obj: &str, key: &str) -> Option<String> {
    let p = obj.find(key)?;
    let rest = &obj[p + key.len()..];
    let q1 = rest.find('"')? + 1;
    let q2 = rest[q1..].find('"')?;
    Some(rest[q1..q1 + q2].to_owned())
}

fn extract_uuids(obj: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = obj;
    while let Some(p) = rest.find("\"uuid\"") {
        rest = &rest[p + 6..];
        let Some(q1) = rest.find('"') else { break };
        let after = &rest[q1 + 1..];
        let Some(q2) = after.find('"') else { break };
        out.push(after[..q2].to_owned());
        rest = &after[q2 + 1..];
    }
    out
}
