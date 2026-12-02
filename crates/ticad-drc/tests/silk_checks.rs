//! T2.516: Silkscreen over exposed copper / mask opening (REQ_RUL_086) and
//! silk-to-silk clearance (REQ_RUL_087).

use std::path::PathBuf;
use std::process::Command;

use ticad_drc::check::Registry;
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
        let dir = std::env::temp_dir().join(format!("ticad_t2_516_{tag}_{}", std::process::id()));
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

fn parse_kicad_violations(json_text: &str) -> Vec<(String, Vec<String>)> {
    let mut out = Vec::new();
    let Some(pos) = json_text.find("\"violations\"") else { return out };
    let rest = &json_text[pos..];
    let Some(arr) = rest.find('[') else { return out };
    let body = &rest[arr + 1..];
    let mut depth = 0usize;
    let mut in_str = false;
    let mut esc = false;
    let mut obj_start: Option<usize> = None;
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

#[test]
fn silk_checks_are_registered_in_default_registry() {
    let reg = Registry::default_checks();
    let ids = reg.ids();
    assert!(ids.contains(&"silk_over_copper"), "missing silk_over_copper in {ids:?}");
    assert!(ids.contains(&"silk_overlap"), "missing silk_overlap in {ids:?}");
}

// req: REQ_RUL_086
#[test]
fn req_rul_086_silkscreen_over_mask_opening_or_exposed_copper_flagged() {
    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (36 "B.SilkS" user "B.Silkscreen")
    (37 "F.SilkS" user "F.Silkscreen")
    (38 "B.Mask" user)
    (39 "F.Mask" user)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "A")
  (gr_rect (start -30 -30) (end 30 30) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))

  (footprint "P_F" (layer "F.Cu") (at 0 0) (uuid "00000000-0000-0000-0000-000000000100")
    (pad "1" smd rect (at 0 0) (size 2.0 2.0) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000101"))
  )
  (gr_line (start -2 0) (end 2 0) (stroke (width 0.15) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000102"))
  (gr_line (start -2 0) (end 2 0) (stroke (width 0.15) (type solid)) (layer "B.SilkS") (uuid "00000000-0000-0000-0000-000000000103"))

  (footprint "P_B" (layer "B.Cu") (at 10 0) (uuid "00000000-0000-0000-0000-000000000200")
    (pad "1" smd rect (at 0 0) (size 2.0 2.0) (layers "B.Cu" "B.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000201"))
  )
  (gr_line (start 8 0) (end 12 0) (stroke (width 0.15) (type solid)) (layer "B.SilkS") (uuid "00000000-0000-0000-0000-000000000202"))

  (gr_rect (start -12 -2) (end -10 2) (stroke (width 0.1) (type solid)) (fill solid) (layer "F.Mask") (uuid "00000000-0000-0000-0000-000000000301"))
  (gr_line (start -13 0) (end -9 0) (stroke (width 0.15) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000302"))

  (footprint "P_T" (layer "F.Cu") (at 0 10) (uuid "00000000-0000-0000-0000-000000000400")
    (pad "1" smd rect (at 1.15 -1.15) (size 0.5 0.5) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000401"))
    (pad "2" smd rect (at 0 1.5) (size 2.0 0.5) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000402"))
  )
  (gr_text "L" (at 0 10 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000403")
    (effects (font (size 3.0 3.0) (thickness 0.15))))
)
"#;
    let b = board_from_sexpr(src);
    let viols: Vec<Violation> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "silk_over_copper")
        .collect();

    let mut pairs: Vec<(Vec<String>, Option<LayerId>)> = viols
        .iter()
        .map(|v| {
            let mut u = v.item_uuids.clone();
            u.sort();
            (u, v.layer)
        })
        .collect();
    pairs.sort();

    assert_eq!(
        pairs,
        vec![
            (
                vec![
                    "00000000-0000-0000-0000-000000000101".into(),
                    "00000000-0000-0000-0000-000000000102".into(),
                ],
                Some(LayerId::F_SILKS),
            ),
            (
                vec![
                    "00000000-0000-0000-0000-000000000201".into(),
                    "00000000-0000-0000-0000-000000000202".into(),
                ],
                Some(LayerId::B_SILKS),
            ),
            (
                vec![
                    "00000000-0000-0000-0000-000000000301".into(),
                    "00000000-0000-0000-0000-000000000302".into(),
                ],
                Some(LayerId::F_SILKS),
            ),
            (
                vec![
                    "00000000-0000-0000-0000-000000000402".into(),
                    "00000000-0000-0000-0000-000000000403".into(),
                ],
                Some(LayerId::F_SILKS),
            ),
        ],
        "expected silk_over_copper on F.Mask/B.Mask pads, mask graphic, and text stroke (402), not opposite side (103) or empty bbox corner of 'L' (401)"
    );
}

// req: REQ_RUL_087
#[test]
fn req_rul_087_silkscreen_objects_closer_than_clearance_flagged() {
    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (36 "B.SilkS" user "B.Silkscreen")
    (37 "F.SilkS" user "F.Silkscreen")
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (gr_rect (start -40 -40) (end 40 40) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))

  (footprint "A" (layer "F.Cu") (at 0 0) (uuid "00000000-0000-0000-0000-000000000100")
    (property "Reference" "R1" (at 0 0 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000101")
      (effects (font (size 1.0 1.0) (thickness 0.15))))
    (fp_line (start -2 2) (end 2 2) (stroke (width 0.15) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000102"))
    (fp_line (start -2 2) (end -2 0) (stroke (width 0.15) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000103"))
  )
  (footprint "B" (layer "F.Cu") (at 0.5 0) (uuid "00000000-0000-0000-0000-000000000200")
    (property "Reference" "R2" (at 0 0 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000201")
      (effects (font (size 1.0 1.0) (thickness 0.15))))
    (fp_line (start 0 2.25) (end 2 2.25) (stroke (width 0.15) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000202"))
  )

  (gr_text "L" (at 20 0 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000301")
    (effects (font (size 3.0 3.0) (thickness 0.15))))
  (gr_line (start 21.0 -0.8) (end 21.2 -0.8) (stroke (width 0.15) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000302"))
  (gr_line (start 19.0 0.0) (end 21.0 0.0) (stroke (width 0.15) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000303"))

  (gr_line (start -20 0) (end -18 0) (stroke (width 0.15) (type solid)) (layer "B.SilkS") (uuid "00000000-0000-0000-0000-000000000401"))
  (gr_text "B1" (at -19 0 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000402")
    (effects (font (size 1.0 1.0) (thickness 0.15))))
)
"#;
    let mut b = board_from_sexpr(src);
    std::sync::Arc::make_mut(&mut b.rules).min_silk_clearance = 200_000;

    let viols: Vec<Violation> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "silk_overlap")
        .collect();

    let mut pairs: Vec<Vec<String>> = viols
        .iter()
        .map(|v| {
            let mut u = v.item_uuids.clone();
            u.sort();
            u
        })
        .collect();
    pairs.sort();

    assert_eq!(
        pairs,
        vec![
            vec![
                "00000000-0000-0000-0000-000000000101".to_owned(),
                "00000000-0000-0000-0000-000000000201".to_owned(),
            ],
            vec![
                "00000000-0000-0000-0000-000000000102".to_owned(),
                "00000000-0000-0000-0000-000000000202".to_owned(),
            ],
            vec![
                "00000000-0000-0000-0000-000000000301".to_owned(),
                "00000000-0000-0000-0000-000000000303".to_owned(),
            ],
        ],
        "expected silk_overlap for close ref designators (101/201), different-footprint graphics (102/202), and text stroke vs line (301/303), but NOT same-footprint corner (102/103), empty bbox corner of 'L' (301/302), or opposite sides (401/402)"
    );
}

#[test]
fn kicad_agrees() {
    let pcb = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (36 "B.SilkS" user "B.Silkscreen")
    (37 "F.SilkS" user "F.Silkscreen")
    (38 "B.Mask" user)
    (39 "F.Mask" user)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "A")
  (gr_rect (start -40 -40) (end 40 40) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))

  (footprint "A" (layer "F.Cu") (at 0 0) (uuid "00000000-0000-0000-0000-000000000100")
    (property "Reference" "R1" (at 0 0 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000101")
      (effects (font (size 1.0 1.0) (thickness 0.15))))
    (fp_line (start -2 2) (end 2 2) (stroke (width 0.15) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000102"))
    (fp_line (start -2 2) (end -2 0) (stroke (width 0.15) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000103"))
  )
  (footprint "B" (layer "F.Cu") (at 0.5 0) (uuid "00000000-0000-0000-0000-000000000200")
    (property "Reference" "R2" (at 0 0 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000201")
      (effects (font (size 1.0 1.0) (thickness 0.15))))
    (fp_line (start 0 2.25) (end 2 2.25) (stroke (width 0.15) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000202"))
  )

  (gr_text "HELLO" (at -10 10 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000301")
    (effects (font (size 1.0 1.0) (thickness 0.15))))
  (gr_line (start -12 10) (end -8 10) (stroke (width 0.15) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000302"))

  (footprint "P" (layer "F.Cu") (at 15 15) (uuid "00000000-0000-0000-0000-000000000400")
    (pad "1" smd rect (at 0 0) (size 2.0 2.0) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000401"))
  )
  (gr_line (start 13 15) (end 17 15) (stroke (width 0.15) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000402"))

  (gr_text "1V8" (at -15 -15 0) (layer "F.SilkS" knockout) (uuid "00000000-0000-0000-0000-000000000501")
    (effects (font (size 1.0 1.0) (thickness 0.15))))
  (gr_line (start -15 -15.65) (end -13 -15.65) (stroke (width 0.15) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000502"))

  (footprint "TINY" (layer "F.Cu") (at 20 -15) (uuid "00000000-0000-0000-0000-000000000600")
    (property "Reference" "POLY" (at 0 0 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000601")
      (effects (font (size 0.0762 0.0762) (thickness 0.2032))))
    (property "Value" "VAL**" (at 0 0.25 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000602")
      (effects (font (size 0.0762 0.0762) (thickness 0.2032))))
  )
)
"#;
    let pro = r#"{"board":{"design_settings":{"rules":{"min_silk_clearance":0.2}}}}"#;

    let guard = TempDirGuard::new("kicad");
    let pcb_path = guard.0.join("fixture.kicad_pcb");
    let pro_path = guard.0.join("fixture.kicad_pro");
    let json_path = guard.0.join("drc.json");
    std::fs::write(&pcb_path, pcb).unwrap();
    std::fs::write(&pro_path, pro).unwrap();

    let status = Command::new("kicad-cli")
        .args(["pcb", "drc", "--format", "json", "-o"])
        .arg(&json_path)
        .arg(&pcb_path)
        .status()
        .unwrap();
    assert!(status.success(), "kicad-cli pcb drc failed");
    let kicad_out = std::fs::read_to_string(&json_path).unwrap();
    let (board, _) = ticad_model::load(&pcb_path).unwrap();

    let ours = run_drc(&board);
    let kicad_viols = parse_kicad_violations(&kicad_out);

    for kind in ["silk_over_copper", "silk_overlap"] {
        let mut our_pairs: Vec<Vec<String>> = ours
            .iter()
            .filter(|v| v.kind == kind)
            .map(|v| {
                let mut u = v.item_uuids.clone();
                u.sort();
                u
            })
            .collect();
        our_pairs.sort();

        let mut kicad_pairs: Vec<Vec<String>> = kicad_viols
            .iter()
            .filter(|(k, _)| k == kind)
            .map(|(_, u)| u.clone())
            .collect();
        kicad_pairs.sort();

        assert_eq!(our_pairs, kicad_pairs, "ticad and KiCad disagree on {kind}");
    }
}
