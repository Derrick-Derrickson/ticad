//! T2.504: Track width (REQ_RUL_056) and neck-down allowance (REQ_RUL_057) checks.

use std::path::PathBuf;
use std::process::Command;

use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::read::board_from_tree;
use ticad_model::{Board, LayerId};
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
        let dir = std::env::temp_dir().join(format!("ticad_t2_504_{tag}_{}", std::process::id()));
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

// req: REQ_RUL_056
#[test]
fn req_rul_056_track_and_arc_outside_min_and_max_width_flagged() {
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
  (gr_rect (start -20 -20) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  ;; Valid track and arc on F.Cu (0.3mm in [0.2mm, 0.5mm])
  (segment (start -10 0) (end -5 0) (width 0.3) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000101"))
  (arc (start -5 0) (mid -3 1) (end -1 0) (width 0.3) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000102"))

  ;; Too narrow track and arc on F.Cu (0.15mm < 0.2mm)
  (segment (start -10 4) (end -5 4) (width 0.15) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000201"))
  (arc (start -5 4) (mid -3 5) (end -1 4) (width 0.15) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000202"))

  ;; Too wide track and arc on F.Cu (0.6mm > 0.5mm)
  (segment (start -10 8) (end -5 8) (width 0.6) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000301"))
  (arc (start -5 8) (mid -3 9) (end -1 8) (width 0.6) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000302"))

  ;; On B.Cu, 0.6mm is allowed because max 0.5mm is scoped to F.Cu
  (segment (start -10 -4) (end -5 -4) (width 0.6) (layer "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000401"))
)
"#;
    let mut b = board_from_sexpr(src);
    b.custom_rules = r#"(version 1)
(rule "fcu_width"
  (layer "F.Cu")
  (constraint track_width (min 0.2mm) (max 0.5mm)))
(rule "bcu_width"
  (layer "B.Cu")
  (constraint track_width (min 0.2mm) (max 1.0mm)))
"#
    .to_owned();

    let mut got: Vec<(Option<LayerId>, String)> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "track_width")
        .map(|v| (v.layer, v.item_uuids[0].clone()))
        .collect();
    got.sort();

    assert_eq!(
        got,
        vec![
            (Some(LayerId::F_CU), "00000000-0000-0000-0000-000000000201".to_owned()),
            (Some(LayerId::F_CU), "00000000-0000-0000-0000-000000000202".to_owned()),
            (Some(LayerId::F_CU), "00000000-0000-0000-0000-000000000301".to_owned()),
            (Some(LayerId::F_CU), "00000000-0000-0000-0000-000000000302".to_owned()),
        ]
    );
}

// req: REQ_RUL_057
#[test]
fn req_rul_057_neck_within_maximum_length_allowed_and_longer_neck_flagged() {
    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "SIG")
  (gr_rect (start -20 -20) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  ;; 1. Single narrow segment (0.12mm, len 1.5mm <= 2.0mm): legal
  (segment (start 0 0) (end 1.5 0) (width 0.12) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000101"))

  ;; 2. Two connected narrow segments (0.12mm, 1.0mm + 0.8mm = 1.8mm <= 2.0mm): legal
  (segment (start 0 2) (end 1.0 2) (width 0.12) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000201"))
  (segment (start 1.0 2) (end 1.8 2) (width 0.12) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000202"))

  ;; 3. Two separate narrow stretches separated by normal-width (0.25mm) segment: each 1.5mm <= 2.0mm, legal
  (segment (start 0 4) (end 1.5 4) (width 0.12) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000301"))
  (segment (start 1.5 4) (end 3.0 4) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000302"))
  (segment (start 3.0 4) (end 4.5 4) (width 0.12) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000303"))

  ;; 4. Two connected narrow segments (0.12mm, 1.2mm + 1.2mm = 2.4mm > 2.0mm): flagged
  (segment (start 0 6) (end 1.2 6) (width 0.12) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000401"))
  (segment (start 1.2 6) (end 2.4 6) (width 0.12) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000402"))

  ;; 5. Segment narrower than neck_width (0.08mm < 0.12mm) even if short (0.5mm): flagged
  (segment (start 0 8) (end 0.5 8) (width 0.08) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000501"))
)
"#;
    let mut b = board_from_sexpr(src);
    b.custom_rules = r#"(version 1)
(rule "neck"
  (constraint track_width (min 0.25mm))
  (constraint neck_width (min 0.12mm))
  (constraint neck_length (max 2.0mm)))
"#
    .to_owned();

    let mut got: Vec<String> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "track_width")
        .map(|v| v.item_uuids[0].clone())
        .collect();
    got.sort();

    assert_eq!(
        got,
        vec![
            "00000000-0000-0000-0000-000000000401".to_owned(),
            "00000000-0000-0000-0000-000000000402".to_owned(),
            "00000000-0000-0000-0000-000000000501".to_owned(),
        ]
    );
}

#[test]
fn neck_width_without_neck_length_flagged() {
    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "SIG")
  (gr_rect (start -20 -20) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  ;; Narrow segment (0.12mm < track_width min 0.25mm) with neck_width set but no neck_length: must be flagged
  (segment (start 0 0) (end 1.0 0) (width 0.12) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000101"))
  ;; Normal segment (0.25mm): legal
  (segment (start 1.0 0) (end 3.0 0) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000102"))
)
"#;
    let mut b = board_from_sexpr(src);
    b.custom_rules = r#"(version 1)
(rule "neck_without_length"
  (constraint track_width (min 0.25mm))
  (constraint neck_width (min 0.12mm)))
"#
    .to_owned();

    let got: Vec<String> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "track_width")
        .map(|v| v.item_uuids[0].clone())
        .collect();

    assert_eq!(got, vec!["00000000-0000-0000-0000-000000000101".to_owned()]);
}

#[test]
fn kicad_agrees_on_the_width_fixtures() {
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
  (gr_rect (start -20 -20) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  (segment (start -10 0) (end -5 0) (width 0.3) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000101"))
  (arc (start -5 0) (mid -3 1) (end -1 0) (width 0.3) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000102"))

  (segment (start -10 4) (end -5 4) (width 0.15) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000201"))
  (arc (start -5 4) (mid -3 5) (end -1 4) (width 0.15) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000202"))

  (segment (start -10 8) (end -5 8) (width 0.6) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000301"))
  (arc (start -5 8) (mid -3 9) (end -1 8) (width 0.6) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000302"))
)
"#;
    let dru = r#"(version 1)
(rule "width_bounds"
  (constraint track_width (min 0.2mm) (max 0.5mm)))
"#;

    let guard = TempDirGuard::new("kicad");
    let pcb_path = guard.0.join("fixture.kicad_pcb");
    let dru_path = guard.0.join("fixture.kicad_dru");
    let json_path = guard.0.join("drc.json");
    std::fs::write(&pcb_path, pcb).unwrap();
    std::fs::write(&dru_path, dru).unwrap();

    let status = Command::new("kicad-cli")
        .args(["pcb", "drc", "--format", "json", "-o"])
        .arg(&json_path)
        .arg(&pcb_path)
        .status()
        .unwrap();
    assert!(status.success(), "kicad-cli pcb drc failed");
    let kicad_out = std::fs::read_to_string(&json_path).unwrap();
    let (board, _) = ticad_model::load(&pcb_path).unwrap();

    let mut ours: Vec<(String, Vec<String>)> = run_drc(&board)
        .iter()
        .filter(|v| v.kind == "track_width")
        .map(|v| {
            let mut u = v.item_uuids.clone();
            u.sort();
            (v.kind.to_owned(), u)
        })
        .collect();
    ours.sort();

    let mut kicad_viols: Vec<(String, Vec<String>)> = parse_kicad_violations(&kicad_out)
        .into_iter()
        .filter(|(k, _)| k == "track_width")
        .collect();
    kicad_viols.sort();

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
                    let kind = extract_str(obj, "\"type\"").unwrap_or_default();
                    let mut uuids = extract_uuids(obj);
                    uuids.sort();
                    out.push((kind, uuids));
                }
            }
            ']' if depth == 1 => break,
            _ => {}
        }
    }
    out
}

fn extract_str(obj: &str, key: &str) -> Option<String> {
    let i = obj.find(key)?;
    let rest = &obj[i + key.len()..];
    let q1 = rest.find('"')? + 1;
    let q2 = rest[q1..].find('"')?;
    Some(rest[q1..q1 + q2].to_owned())
}

fn extract_uuids(obj: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = obj;
    while let Some(i) = rest.find("\"uuid\"") {
        rest = &rest[i + 6..];
        if let Some(q1) = rest.find('"') {
            let after = &rest[q1 + 1..];
            if let Some(q2) = after.find('"') {
                out.push(after[..q2].to_owned());
                rest = &after[q2 + 1..];
            } else {
                break;
            }
        } else {
            break;
        }
    }
    out
}
