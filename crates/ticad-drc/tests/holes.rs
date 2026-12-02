//! T2.498: hole-to-copper (REQ_RUL_044) and hole-to-hole / co-located hole (REQ_RUL_045) checks.

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use ticad_drc::{DrcOptions, Severity, Violation};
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
        let dir = std::env::temp_dir().join(format!("ticad_t2_498_{tag}_{}", std::process::id()));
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

// req: REQ_RUL_044
#[test]
fn req_rul_044_hole_and_slot_too_close_to_other_net_copper_on_any_layer() {
    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (1 "In1.Cu" signal)
    (2 "In2.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "A")
  (net 2 "B")
  (gr_rect (start -30 -30) (end 30 30) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  (footprint "PTH_UNUSED" (layer "F.Cu") (at -15 0) (uuid "00000000-0000-0000-0000-000000000101")
    (pad "1" thru_hole circle (at 0 0) (size 1.0 1.0) (drill 0.6) (layers "*.Cu") (remove_unused_layers yes) (net 1 "A") (uuid "00000000-0000-0000-0000-000000000102")))
  (segment (start -14.5 -2) (end -14.5 2) (width 0.2) (layer "In1.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000103"))
  (segment (start -15.5 -2) (end -15.5 2) (width 0.2) (layer "In1.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000104"))

  (footprint "NPTH_CIRCLE" (layer "F.Cu") (at -5 0) (uuid "00000000-0000-0000-0000-000000000201")
    (pad "" np_thru_hole circle (at 0 0) (size 1.0 1.0) (drill 1.0) (layers "*.Mask") (uuid "00000000-0000-0000-0000-000000000202")))
  (segment (start -4.3 -2) (end -4.3 2) (width 0.2) (layer "In2.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000203"))

  (footprint "NPTH_SLOT" (layer "F.Cu") (at 5 0) (uuid "00000000-0000-0000-0000-000000000301")
    (pad "" np_thru_hole oval (at 0 0) (size 2.0 0.6) (drill oval 2.0 0.6) (layers "*.Cu" "*.Mask") (uuid "00000000-0000-0000-0000-000000000302")))
  (segment (start 6.2 -2) (end 6.2 2) (width 0.2) (layer "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000303"))
  (segment (start 4 -0.7) (end 6 -0.7) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000304"))
)
"#;
    let b = board_from_sexpr(src);
    let viols: Vec<Violation> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "hole_clearance")
        .collect();

    let mut got: Vec<(Vec<String>, Option<LayerId>, Option<i64>)> = viols
        .iter()
        .map(|v| {
            let mut u = v.item_uuids.clone();
            u.sort();
            (u, v.layer, v.actual)
        })
        .collect();
    got.sort();

    assert_eq!(
        got,
        vec![
            (
                vec![
                    "00000000-0000-0000-0000-000000000102".into(),
                    "00000000-0000-0000-0000-000000000103".into(),
                ],
                Some(LayerId::inner(1)),
                Some(100_000),
            ),
            (
                vec![
                    "00000000-0000-0000-0000-000000000202".into(),
                    "00000000-0000-0000-0000-000000000203".into(),
                ],
                Some(LayerId::inner(2)),
                Some(100_000),
            ),
            (
                vec![
                    "00000000-0000-0000-0000-000000000302".into(),
                    "00000000-0000-0000-0000-000000000303".into(),
                ],
                Some(LayerId::B_CU),
                Some(100_000),
            ),
        ],
        "expected hole_clearance on In1.Cu (PTH unused), In2.Cu (NPTH circle), and B.Cu (NPTH slot end), and no false positive on F.Cu slot side"
    );

    // Also verify a flashed PTH pad triggers hole_clearance when min_hole_clearance > min_clearance + annular ring.
    let flash_src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "A")
  (net 2 "B")
  (gr_rect (start -20 -20) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))
  (footprint "PTH" (layer "F.Cu") (at 0 0) (uuid "00000000-0000-0000-0000-000000000401")
    (pad "1" thru_hole circle (at 0 0) (size 0.8 0.8) (drill 0.6) (layers "*.Cu") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000402")))
  (segment (start 0.72 -2) (end 0.72 2) (width 0.2) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000403"))
)
"#;
    let mut fb = board_from_sexpr(flash_src);
    Arc::make_mut(&mut fb.rules).min_clearance = 200_000;
    Arc::make_mut(&mut fb.rules).min_hole_clearance = 500_000;
    let f_viols: Vec<Violation> = run_drc(&fb)
        .into_iter()
        .filter(|v| v.kind == "hole_clearance")
        .collect();
    assert_eq!(f_viols.len(), 1, "flashed PTH on F.Cu should flag hole_clearance when copper clearance passes");
    assert_eq!(f_viols[0].layer, Some(LayerId::F_CU));
    assert_eq!(f_viols[0].actual, Some(320_000));
}

// req: REQ_RUL_045
#[test]
fn req_rul_045_holes_below_minimum_spacing_and_coincident_holes_flagged() {
    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "A")
  (gr_rect (start -30 -30) (end 30 30) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  (via (at -10 0) (size 0.6) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000101"))
  (via (at -10 0.55) (size 0.6) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000102"))

  (footprint "SLOT" (layer "F.Cu") (at 0 0) (uuid "00000000-0000-0000-0000-000000000201")
    (pad "" np_thru_hole oval (at 0 0) (size 2.0 0.6) (drill oval 2.0 0.6) (layers "*.Cu" "*.Mask") (uuid "00000000-0000-0000-0000-000000000202")))
  (via (at 0 0.8) (size 0.6) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000203"))
  (via (at 1.35 0) (size 0.6) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000204"))

  (via (at 10 0) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000301"))
  (via (at 10 0) (size 0.8) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000302"))
)
"#;
    let b = board_from_sexpr(src);
    let viols = run_drc(&b);

    let mut h2h: Vec<(Vec<String>, Option<i64>)> = viols
        .iter()
        .filter(|v| v.kind == "hole_to_hole")
        .map(|v| {
            let mut u = v.item_uuids.clone();
            u.sort();
            (u, v.actual)
        })
        .collect();
    h2h.sort();

    assert_eq!(
        h2h,
        vec![
            (
                vec![
                    "00000000-0000-0000-0000-000000000101".into(),
                    "00000000-0000-0000-0000-000000000102".into(),
                ],
                Some(150_000),
            ),
            (
                vec![
                    "00000000-0000-0000-0000-000000000202".into(),
                    "00000000-0000-0000-0000-000000000204".into(),
                ],
                Some(150_000),
            ),
        ],
        "expected hole_to_hole for close vias and slot-end via, and not for slot-side via"
    );

    let coloc: Vec<&Violation> = viols.iter().filter(|v| v.kind == "holes_co_located").collect();
    assert_eq!(coloc.len(), 1);
    assert_eq!(coloc[0].severity, Severity::Warning);
    let mut coloc_uuids = coloc[0].item_uuids.clone();
    coloc_uuids.sort();
    assert_eq!(
        coloc_uuids,
        vec![
            "00000000-0000-0000-0000-000000000301",
            "00000000-0000-0000-0000-000000000302",
        ]
    );

    // Co-located holes are still flagged even when min_hole_to_hole is 0.
    let mut b0 = b;
    Arc::make_mut(&mut b0.rules).min_hole_to_hole = 0;
    let viols0 = run_drc(&b0);
    assert_eq!(viols0.iter().filter(|v| v.kind == "hole_to_hole").count(), 0);
    assert_eq!(viols0.iter().filter(|v| v.kind == "holes_co_located").count(), 1);
}

#[test]
fn kicad_agrees_on_the_fixtures() {
    if Command::new("kicad-cli").arg("--version").output().is_err() {
        panic!("kicad-cli not found in PATH");
    }
    let pcb = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (1 "In1.Cu" signal)
    (2 "In2.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "A")
  (gr_rect (start -20 -20) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  (footprint "H1" (layer "F.Cu") (at -10 0) (uuid "00000000-0000-0000-0000-000000000101")
    (pad "" np_thru_hole circle (at 0 0) (size 1.0 1.0) (drill 1.0) (layers "*.Cu" "*.Mask") (uuid "00000000-0000-0000-0000-000000000102")))
  (segment (start -9.3 -2) (end -9.3 2) (width 0.2) (layer "In1.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000103"))

  (footprint "H2" (layer "F.Cu") (at 0 0) (uuid "00000000-0000-0000-0000-000000000201")
    (pad "" np_thru_hole oval (at 0 0) (size 2.0 0.6) (drill oval 2.0 0.6) (layers "*.Cu" "*.Mask") (uuid "00000000-0000-0000-0000-000000000202")))
  (segment (start 1.2 -2) (end 1.2 2) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000203"))
  (segment (start -1 -0.7) (end 1 -0.7) (width 0.2) (layer "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000204"))

  (via (at 10 0) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000301"))
  (via (at 10 0) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000302"))

  (via (at 10 5) (size 0.6) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000401"))
  (via (at 10 5.55) (size 0.6) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000402"))
)
"#;

    let guard = TempDirGuard::new("kicad");
    let pcb_path = guard.0.join("fixture.kicad_pcb");
    let json_path = guard.0.join("drc.json");
    std::fs::write(&pcb_path, pcb).unwrap();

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
        .filter(|v| matches!(v.kind, "hole_clearance" | "hole_to_hole" | "holes_co_located"))
        .map(|v| {
            let mut u = v.item_uuids.clone();
            u.sort();
            (v.kind.to_owned(), u)
        })
        .collect();
    ours.sort();

    let mut kicad_viols: Vec<(String, Vec<String>)> = parse_kicad_violations(&kicad_out)
        .into_iter()
        .filter(|(k, _)| matches!(k.as_str(), "hole_clearance" | "hole_to_hole" | "holes_co_located"))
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
    let mut depth = 0i32;
    let mut in_str = false;
    let mut esc = false;
    let mut obj_start = None;
    for (idx, ch) in body.char_indices() {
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
                if depth == 0 {
                    obj_start = Some(idx);
                }
                depth += 1;
            }
            '}' => {
                depth -= 1;
                if depth == 0
                    && let Some(s) = obj_start.take()
                {
                    let obj = &body[s..=idx];
                    let kind = extract_str(obj, "\"type\"").unwrap_or_default();
                    let mut uuids = extract_all_strs(obj, "\"uuid\"");
                    uuids.sort();
                    out.push((kind, uuids));
                }
            }
            ']' if depth == 0 => break,
            _ => {}
        }
    }
    out
}

fn extract_str(s: &str, key: &str) -> Option<String> {
    let i = s.find(key)?;
    let rest = &s[i + key.len()..];
    let colon = rest.find(':')?;
    let q1 = rest[colon..].find('"')?;
    let tail = &rest[colon + q1 + 1..];
    let q2 = tail.find('"')?;
    Some(tail[..q2].to_owned())
}

fn extract_all_strs(mut s: &str, key: &str) -> Vec<String> {
    let mut out = Vec::new();
    while let Some(i) = s.find(key) {
        let rest = &s[i + key.len()..];
        if let Some(val) = extract_str(s, key) {
            out.push(val);
        }
        s = rest;
    }
    out
}
