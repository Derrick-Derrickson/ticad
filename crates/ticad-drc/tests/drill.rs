//! T2.507: Annular ring (REQ_RUL_063), drill/slot size limits (REQ_RUL_064), and aspect ratio (REQ_RUL_065).

use std::path::PathBuf;
use std::process::Command;

use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::read::board_from_tree;
use ticad_model::stack::{ViaKind, ViaSpan};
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
        let dir = std::env::temp_dir().join(format!("ticad_t2_507_{tag}_{}", std::process::id()));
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

// req: REQ_RUL_063
#[test]
fn req_rul_063_annular_ring_checked_per_layer_with_padstack() {
    // 4-layer board with per-layer padstack on a via and a plated thru_hole pad:
    // - v_ok: 0.8mm everywhere on 0.3mm drill -> ring 0.25mm in [0.10mm, 0.30mm] -> clean
    // - v_small_inner: 0.8mm outer, 0.4mm on In1.Cu (ring 0.05mm < 0.10mm) -> flagged on In1.Cu
    // - v_large_outer: 1.1mm on F.Cu (ring 0.40mm > 0.30mm), 0.7mm elsewhere -> flagged on F.Cu
    // - v_removed_inner: 0.8mm outer, 0.4mm on In1.Cu, remove_unused_layers yes (keep_end_layers yes),
    //   no track on In1.Cu -> annulus removed on In1.Cu -> clean!
    // - pad "1": thru_hole with custom padstack: 1.4mm on F.Cu/B.Cu, 0.95mm on In2.Cu, drill 0.8mm
    //   -> ring 0.075mm < 0.10mm on In2.Cu -> flagged on In2.Cu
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
  (net 1 "SIG")
  (gr_rect (start -20 -20) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  (via (at -10 0) (size 0.8) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000101"))

  (via (at -5 0) (size 0.8) (drill 0.3) (layers "F.Cu" "B.Cu")
    (padstack (mode custom)
      (layer "F.Cu" (shape circle) (size 0.8 0.8))
      (layer "In1.Cu" (shape circle) (size 0.4 0.4))
      (layer "In2.Cu" (shape circle) (size 0.8 0.8))
      (layer "B.Cu" (shape circle) (size 0.8 0.8))
    )
    (net 1) (uuid "00000000-0000-0000-0000-000000000102"))

  (via (at 0 0) (size 0.7) (drill 0.3) (layers "F.Cu" "B.Cu")
    (padstack (mode custom)
      (layer "F.Cu" (shape circle) (size 1.1 1.1))
      (layer "In1.Cu" (shape circle) (size 0.7 0.7))
      (layer "In2.Cu" (shape circle) (size 0.7 0.7))
      (layer "B.Cu" (shape circle) (size 0.7 0.7))
    )
    (net 1) (uuid "00000000-0000-0000-0000-000000000103"))

  (via (at 5 0) (size 0.8) (drill 0.3) (layers "F.Cu" "B.Cu")
    (remove_unused_layers yes) (keep_end_layers yes)
    (padstack (mode custom)
      (layer "F.Cu" (shape circle) (size 0.8 0.8))
      (layer "In1.Cu" (shape circle) (size 0.4 0.4))
      (layer "In2.Cu" (shape circle) (size 0.4 0.4))
      (layer "B.Cu" (shape circle) (size 0.8 0.8))
    )
    (net 1) (uuid "00000000-0000-0000-0000-000000000104"))

  (footprint "L:X" (layer "F.Cu") (at 10 0) (uuid "00000000-0000-0000-0000-000000000200")
    (pad "1" thru_hole circle (at 0 0) (size 1.4 1.4) (drill 0.8) (layers "*.Cu")
      (padstack (mode custom)
        (layer "F.Cu" (shape circle) (size 1.4 1.4))
        (layer "In1.Cu" (shape circle) (size 1.4 1.4))
        (layer "In2.Cu" (shape circle) (size 0.95 0.95))
        (layer "B.Cu" (shape circle) (size 1.4 1.4))
      )
      (net 1 "SIG") (uuid "00000000-0000-0000-0000-000000000201"))
    ;; Non-plated hole must never be checked for annular ring
    (pad "2" np_thru_hole circle (at 3 0) (size 0.8 0.8) (drill 0.8) (layers "*.Cu")
      (uuid "00000000-0000-0000-0000-000000000202"))
  )
)"#;
    let mut b = board_from_sexpr(src);
    b.custom_rules = r#"(version 1)
(rule "ring_limits"
  (constraint annular_width (min 0.10mm) (max 0.30mm)))
"#
    .to_owned();

    let mut got: Vec<(String, Option<LayerId>, Option<i64>)> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "annular_width")
        .map(|v| (v.item_uuids[0].clone(), v.layer, v.actual))
        .collect();
    got.sort();

    assert_eq!(
        got,
        vec![
            ("00000000-0000-0000-0000-000000000102".to_owned(), Some(LayerId::inner(1)), Some(50_000)),
            ("00000000-0000-0000-0000-000000000103".to_owned(), Some(LayerId::F_CU), Some(400_000)),
            ("00000000-0000-0000-0000-000000000201".to_owned(), Some(LayerId::inner(2)), Some(75_000)),
        ]
    );
}

// req: REQ_RUL_064
#[test]
fn req_rul_064_drill_and_slot_limits_per_hole_class() {
    // 4-layer board with:
    // - Through via (F.Cu..B.Cu): rule [0.30mm, 0.60mm]
    //   - v_thru_ok (0.40mm) -> clean
    //   - v_thru_small (0.25mm) -> flagged
    //   - v_thru_big (0.70mm) -> flagged
    // - Blind/buried via (In1.Cu..In2.Cu buried, F.Cu..In2.Cu blind): rule [0.20mm, 0.50mm]
    //   - v_buried_ok (0.25mm) -> clean
    //   - v_buried_small (0.15mm) -> flagged
    // - Microvia (F.Cu..In1.Cu, marked ViaKind::Micro in stack spans): rule [0.10mm, 0.20mm]
    //   - v_micro_ok (0.12mm) -> clean
    //   - v_micro_small (0.08mm) -> flagged
    // - Pad holes (thru_hole round, thru_hole oval slot, np_thru_hole): rule [0.40mm, 1.50mm]
    //   - p_ok (0.80mm) -> clean
    //   - p_slot_narrow (oval 0.30 x 1.00mm) -> flagged (width 0.30 < 0.40)
    //   - p_slot_long (oval 0.50 x 1.80mm) -> flagged (length 1.80 > 1.50)
    //   - p_npth_small (0.35mm) -> flagged (0.35 < 0.40)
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
  (net 1 "SIG")
  (gr_rect (start -20 -20) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  (via (at -12 0) (size 0.8) (drill 0.40) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000101"))
  (via (at -10 0) (size 0.8) (drill 0.25) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000102"))
  (via (at -8 0)  (size 1.0) (drill 0.70) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000103"))

  (via (at -4 0) (size 0.6) (drill 0.25) (layers "In1.Cu" "In2.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000201"))
  (via (at -2 0) (size 0.6) (drill 0.15) (layers "In1.Cu" "In2.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000202"))

  (via (at 2 0) (size 0.35) (drill 0.12) (layers "F.Cu" "In1.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000301"))
  (via (at 4 0) (size 0.35) (drill 0.08) (layers "F.Cu" "In1.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000302"))

  (footprint "L:X" (layer "F.Cu") (at 10 0) (uuid "00000000-0000-0000-0000-000000000400")
    (pad "1" thru_hole circle (at 0 0) (size 1.4 1.4) (drill 0.80) (layers "*.Cu") (net 1 "SIG") (uuid "00000000-0000-0000-0000-000000000401"))
    (pad "2" thru_hole oval (at 0 3) (size 1.0 1.6) (drill oval 0.30 1.00) (layers "*.Cu") (net 1 "SIG") (uuid "00000000-0000-0000-0000-000000000402"))
    (pad "3" thru_hole oval (at 0 6) (size 1.0 2.2) (drill oval 0.50 1.80) (layers "*.Cu") (net 1 "SIG") (uuid "00000000-0000-0000-0000-000000000403"))
    (pad "4" np_thru_hole circle (at 0 9) (size 0.35 0.35) (drill 0.35) (layers "*.Cu") (uuid "00000000-0000-0000-0000-000000000404"))
  )
)"#;
    let mut b = board_from_sexpr(src);
    let f_uid = b.stack.layer("F.Cu").unwrap().uid;
    let in1_uid = b.stack.layer("In1.Cu").unwrap().uid;
    b.stack
        .add_span(ViaSpan {
            name: "uVia".into(),
            kind: ViaKind::Micro,
            from: f_uid,
            to: in1_uid,
        })
        .unwrap();
    b.custom_rules = r#"(version 1)
(rule "through_via_hole"
  (condition "A.Type == 'Via' && A.Via_Type == 'Through'")
  (constraint hole_size (min 0.30mm) (max 0.60mm)))
(rule "blind_buried_hole"
  (condition "A.Type == 'Via' && (A.Via_Type == 'Blind' || A.Via_Type == 'Buried')")
  (constraint hole_size (min 0.20mm) (max 0.50mm)))
(rule "microvia_hole"
  (constraint microvia_hole_size (min 0.10mm) (max 0.20mm)))
(rule "pad_hole"
  (condition "A.Type == 'Pad'")
  (constraint hole_size (min 0.40mm) (max 1.50mm)))
"#
    .to_owned();

    let mut got: Vec<(String, Option<i64>)> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "drill_out_of_range")
        .map(|v| (v.item_uuids[0].clone(), v.actual))
        .collect();
    got.sort();

    assert_eq!(
        got,
        vec![
            ("00000000-0000-0000-0000-000000000102".to_owned(), Some(250_000)),
            ("00000000-0000-0000-0000-000000000103".to_owned(), Some(700_000)),
            ("00000000-0000-0000-0000-000000000202".to_owned(), Some(150_000)),
            ("00000000-0000-0000-0000-000000000302".to_owned(), Some(80_000)),
            ("00000000-0000-0000-0000-000000000402".to_owned(), Some(300_000)),
            ("00000000-0000-0000-0000-000000000403".to_owned(), Some(1_800_000)),
            ("00000000-0000-0000-0000-000000000404".to_owned(), Some(350_000)),
        ]
    );
}

// req: REQ_RUL_065
#[test]
fn req_rul_065_aspect_ratio_from_span_thickness_over_diameter() {
    // 4-layer board with explicit stackup:
    // F.Cu (0.035) + dielectric 1 (0.200) + In1.Cu (0.035) + dielectric 2 (1.060) + In2.Cu (0.035) + dielectric 3 (0.200) + B.Cu (0.035) = 1.600 mm copper-to-copper
    // Microvia span F.Cu..In1.Cu thickness = 0.035 + 0.200 + 0.035 = 0.270 mm.
    // Fabricator limit: max aspect_ratio = 8.0 (stored as 0.008mm in profile encoding).
    // - Through via 0.25mm drill: 1.600 / 0.25 = 6.4 <= 8.0 -> clean
    // - Through via 0.15mm drill: 1.600 / 0.15 = 10.667 > 8.0 -> flagged
    // - Through-hole pad 0.16mm drill: 1.600 / 0.16 = 10.0 > 8.0 -> flagged
    // - Microvia F.Cu..In1.Cu 0.05mm drill: 0.270 / 0.05 = 5.4 <= 8.0 -> clean
    // - Microvia F.Cu..In1.Cu 0.03mm drill: 0.270 / 0.03 = 9.0 > 8.0 -> flagged
    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (1 "In1.Cu" signal)
    (2 "In2.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup
    (stackup
      (layer "F.Cu" (type "copper") (thickness 0.035))
      (layer "dielectric 1" (type "core") (thickness 0.200))
      (layer "In1.Cu" (type "copper") (thickness 0.035))
      (layer "dielectric 2" (type "prepreg") (thickness 1.060))
      (layer "In2.Cu" (type "copper") (thickness 0.035))
      (layer "dielectric 3" (type "core") (thickness 0.200))
      (layer "B.Cu" (type "copper") (thickness 0.035))
    )
    (pad_to_mask_clearance 0)
  )
  (net 0 "")
  (net 1 "SIG")
  (gr_rect (start -20 -20) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  (via (at -10 0) (size 0.6) (drill 0.25) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000101"))
  (via (at -5 0)  (size 0.5) (drill 0.15) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000102"))
  (via (at 0 0)   (size 0.2) (drill 0.05) (layers "F.Cu" "In1.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000201"))
  (via (at 5 0)   (size 0.2) (drill 0.03) (layers "F.Cu" "In1.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000202"))

  (footprint "L:X" (layer "F.Cu") (at 10 0) (uuid "00000000-0000-0000-0000-000000000300")
    (pad "1" thru_hole circle (at 0 0) (size 0.6 0.6) (drill 0.16) (layers "*.Cu") (net 1 "SIG") (uuid "00000000-0000-0000-0000-000000000301"))
  )
)"#;
    let mut b = board_from_sexpr(src);
    let f_uid = b.stack.layer("F.Cu").unwrap().uid;
    let in1_uid = b.stack.layer("In1.Cu").unwrap().uid;
    b.stack
        .add_span(ViaSpan {
            name: "uVia".into(),
            kind: ViaKind::Micro,
            from: f_uid,
            to: in1_uid,
        })
        .unwrap();
    b.custom_rules = r#"(version 1)
(rule "max_aspect"
  (constraint aspect_ratio (max 0.008mm)))
"#
    .to_owned();

    let mut got: Vec<String> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "aspect_ratio")
        .map(|v| v.item_uuids[0].clone())
        .collect();
    got.sort();

    assert_eq!(
        got,
        vec![
            "00000000-0000-0000-0000-000000000102".to_owned(),
            "00000000-0000-0000-0000-000000000202".to_owned(),
            "00000000-0000-0000-0000-000000000301".to_owned(),
        ]
    );
}

#[test]
fn kicad_agrees_for_annular_ring_and_drill_size() {
    if Command::new("kicad-cli").arg("--version").output().is_err() {
        return;
    }

    let pcb_src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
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
  (net 1 "SIG")
  (gr_rect (start -20 -20) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  (via (at -10 0) (size 0.5) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000101"))
  (via (at -5 0) (size 0.6) (drill 0.2) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000102"))
  (via (at 0 0) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000103"))

  (footprint "L:X" (layer "F.Cu") (at 10 0) (uuid "00000000-0000-0000-0000-000000000200")
    (pad "1" thru_hole oval (at 0 0) (size 1.0 1.6) (drill oval 0.25 1.0) (layers "*.Cu") (net 1 "SIG") (uuid "00000000-0000-0000-0000-000000000201"))
    (pad "2" np_thru_hole circle (at 0 4) (size 0.25 0.25) (drill 0.25) (layers "*.Cu") (uuid "00000000-0000-0000-0000-000000000202"))
  )
)
"#;
    let dru_src = r#"(version 1)
(rule "ring" (constraint annular_width (min 0.10mm)))
(rule "hole" (constraint hole_size (min 0.30mm) (max 1.20mm)))
"#;

    let tmp = TempDirGuard::new("kicad");
    let pcb_path = tmp.0.join("board.kicad_pcb");
    let dru_path = tmp.0.join("board.kicad_dru");
    let out_path = tmp.0.join("drc.json");
    std::fs::write(&pcb_path, pcb_src).unwrap();
    std::fs::write(&dru_path, dru_src).unwrap();

    let status = Command::new("kicad-cli")
        .args(["pcb", "drc", "--format", "json", "--output"])
        .arg(&out_path)
        .arg(&pcb_path)
        .status()
        .unwrap();
    assert!(status.success(), "kicad-cli failed");
    let kicad_out = std::fs::read_to_string(&out_path).unwrap();

    let mut b = board_from_sexpr(pcb_src);
    b.custom_rules = dru_src.to_owned();

    let mut ours: Vec<(String, Vec<String>)> = run_drc(&b)
        .into_iter()
        .filter(|v| matches!(v.kind, "annular_width" | "drill_out_of_range"))
        .map(|v| {
            let mut uuids = v.item_uuids;
            uuids.sort();
            (v.kind.to_owned(), uuids)
        })
        .collect();
    ours.sort();

    let mut kicad_viols: Vec<(String, Vec<String>)> = parse_kicad_violations(&kicad_out)
        .into_iter()
        .filter(|(k, _)| matches!(k.as_str(), "annular_width" | "drill_out_of_range"))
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

#[test]
fn annular_ring_reports_both_min_and_max_across_layers() {
    let mut b = board_from_sexpr(
        r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "N1")
  (via (at 10 10) (size 0.8) (drill 0.3) (layers "F.Cu" "B.Cu")
    (padstack (mode custom)
      (layer "F.Cu" (shape circle) (size 1.1 1.1))
      (layer "B.Cu" (shape circle) (size 0.4 0.4))
    )
    (net 1) (uuid "00000000-0000-0000-0000-000000000301"))
  (gr_rect (start 0 0) (end 20 20) (layer "Edge.Cuts") (stroke (width 0.1) (type solid)) (uuid "00000000-0000-0000-0000-000000000302"))
)"#,
    );
    b.custom_rules = "(version 1)\n(rule \"ann\" (constraint annular_width (min 0.10mm) (max 0.30mm)))".into();

    let v = run_drc(&b);
    let ann: Vec<_> = v.iter().filter(|x| x.kind == "annular_width").collect();
    assert_eq!(ann.len(), 2, "expected both max on F.Cu and min on B.Cu: {ann:?}");
    assert!(ann.iter().any(|x| x.layer == Some(LayerId::F_CU) && x.actual == Some(400_000)), "{ann:?}");
    assert!(ann.iter().any(|x| x.layer == Some(LayerId::B_CU) && x.actual == Some(50_000)), "{ann:?}");
}
