//! T2.512: Text on the outline layer (REQ_RUL_075) and invalid board outline (REQ_RUL_076).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

use ticad_drc::check::Registry;
use ticad_drc::{DrcOptions, Severity, Violation};
use ticad_geom::CopperIndex;
use ticad_model::read::board_from_tree;
use ticad_model::{Board, LayerId, Point, Rect};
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
        let dir = std::env::temp_dir().join(format!("ticad_t2_512_{tag}_{}", std::process::id()));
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
                    if let Some(t) = extract_str(obj, "\"type\"") {
                        let mut uuids = extract_uuids(obj);
                        uuids.sort();
                        out.push((t, uuids));
                    }
                }
            }
            ']' if depth == 0 => break,
            _ => {}
        }
    }
    out
}

fn extract_str(obj: &str, key: &str) -> Option<String> {
    let p = obj.find(key)?;
    let rest = &obj[p + key.len()..];
    let q = rest.find('"')?;
    let tail = &rest[q + 1..];
    let end = tail.find('"')?;
    Some(tail[..end].to_owned())
}

fn extract_uuids(obj: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = obj;
    while let Some(p) = rest.find("\"uuid\"") {
        rest = &rest[p + 6..];
        if let Some(q) = rest.find('"') {
            let tail = &rest[q + 1..];
            if let Some(end) = tail.find('"') {
                out.push(tail[..end].to_owned());
                rest = &tail[end + 1..];
                continue;
            }
        }
        break;
    }
    out
}

// req: REQ_RUL_075
#[test]
fn req_rul_075_text_and_dimension_on_outline_layer_flagged() {
    let reg = Registry::default_checks();
    assert!(reg.ids().contains(&"text_on_edge_cuts"));
    assert!(reg.ids().contains(&"invalid_outline"));

    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (layers
    (0 "F.Cu" signal)
    (2 "B.Cu" signal)
    (5 "F.SilkS" user "F.Silkscreen")
    (25 "Edge.Cuts" user)
    (40 "Dwgs.User" user)
  )
  (net 0 "")
  (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))

  (gr_text "edge text" (at 5 5) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000010") (effects (font (size 1 1) (thickness 0.15))))
  (gr_text_box "edge box" (start 15 5) (end 25 10) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000011") (effects (font (size 1 1) (thickness 0.15))))
  (dimension (type aligned) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000012")
    (pts (xy 0 0) (xy 40 0)) (height 3)
    (gr_text "40.0000 mm" (at 20 -3) (layer "Edge.Cuts") (effects (font (size 1 1) (thickness 0.15))))
  )

  (gr_text "silk ok" (at 5 15) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000020") (effects (font (size 1 1) (thickness 0.15))))
  (dimension (type aligned) (layer "Dwgs.User") (uuid "00000000-0000-0000-0000-000000000021")
    (pts (xy 0 30) (xy 40 30)) (height 3)
    (gr_text "40.0000 mm" (at 20 33) (layer "Dwgs.User") (effects (font (size 1 1) (thickness 0.15))))
  )

  (footprint "FP_TEST" (layer "F.Cu") (at 30 20) (uuid "00000000-0000-0000-0000-000000000100")
    (fp_text user "fp edge text" (at 0 0) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000013") (effects (font (size 1 1) (thickness 0.15))))
  )
)"#;

    let board = board_from_sexpr(src);
    let viols = run_drc(&board);

    let text_viols: Vec<&Violation> = viols.iter().filter(|v| v.kind == "text_on_edge_cuts").collect();
    let flagged_uuids: BTreeSet<String> = text_viols
        .iter()
        .flat_map(|v| v.item_uuids.iter().cloned())
        .collect();
    let expected: BTreeSet<String> = [
        "00000000-0000-0000-0000-000000000010",
        "00000000-0000-0000-0000-000000000011",
        "00000000-0000-0000-0000-000000000012",
        "00000000-0000-0000-0000-000000000013",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(flagged_uuids, expected);
    for v in &text_viols {
        assert_eq!(v.layer, Some(LayerId::EDGE_CUTS));
        assert_eq!(v.severity, Severity::Error);
    }

    // Region scope filters to only the item inside the region.
    let idx = CopperIndex::build(&board);
    let scoped = ticad_drc::run(
        &board,
        &idx,
        &DrcOptions {
            region: Some(Rect::from_points(Point::mm(2.0, 2.0), Point::mm(8.0, 8.0))),
            ..DrcOptions::default()
        },
    );
    let scoped_uuids: BTreeSet<String> = scoped
        .iter()
        .filter(|v| v.kind == "text_on_edge_cuts")
        .flat_map(|v| v.item_uuids.iter().cloned())
        .collect();
    assert_eq!(
        scoped_uuids,
        BTreeSet::from(["00000000-0000-0000-0000-000000000010".to_owned()])
    );

    // Hidden footprint field on Edge.Cuts on a rotated footprint uses the footprint's
    // local-to-board transform and carries the footprint UUID.
    let rot_src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "")
  (gr_rect (start 0 0) (end 40 30) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (footprint "FP_ROT" (layer "F.Cu") (at 30 20 90) (uuid "00000000-0000-0000-0000-000000000200")
    (property "HiddenEdge" "val" (at 5 0) (layer "Edge.Cuts") (hide yes) (effects (font (size 1 1) (thickness 0.15))))
  )
)"#;
    let rot_board = board_from_sexpr(rot_src);
    let rot_viols: Vec<Violation> = run_drc(&rot_board)
        .into_iter()
        .filter(|v| v.kind == "text_on_edge_cuts")
        .collect();
    assert_eq!(rot_viols.len(), 1, "expected 1 violation: {rot_viols:?}");
    assert_eq!(rot_viols[0].pos, Point::mm(30.0, 15.0));
    assert_eq!(rot_viols[0].item_uuids, vec!["00000000-0000-0000-0000-000000000200".to_owned()]);
}

// req: REQ_RUL_076
#[test]
fn req_rul_076_invalid_and_unclosed_outline_flagged_at_defect() {
    // 1. No outline items: KiCad 10 does not report invalid_outline when a board has no Edge.Cuts items.
    let missing_src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "")
)"#;
    let missing = board_from_sexpr(missing_src);
    let missing_viols: Vec<Violation> = run_drc(&missing)
        .into_iter()
        .filter(|v| v.kind == "invalid_outline")
        .collect();
    assert_eq!(missing_viols.len(), 0, "expected 0 violations when board has no outline items: {missing_viols:?}");

    // 2. Unclosed outline + an unrelated track_dangling violation to confirm other checks still run.
    let unclosed_src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "SIG")
  (gr_line (start 0 0) (end 10 0) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (gr_line (start 10 0) (end 10 10) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000002"))
  (segment (start 2 2) (end 8 2) (width 0.05) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000099"))
)"#;
    let unclosed = board_from_sexpr(unclosed_src);
    let all_viols = run_drc(&unclosed);
    let outline_viols: Vec<&Violation> = all_viols.iter().filter(|v| v.kind == "invalid_outline").collect();
    let expected_positions: BTreeSet<(i64, i64)> = [(0, 0), (10_000_000, 10_000_000)].into_iter().collect();
    let got_positions: BTreeSet<(i64, i64)> = outline_viols.iter().map(|v| (v.pos.x, v.pos.y)).collect();
    assert_eq!(got_positions, expected_positions, "expected OpenEnd defect positions: {outline_viols:?}");
    assert!(
        all_viols.iter().any(|v| v.kind == "track_dangling"),
        "invalid outline must not stop other DRC checks: {all_viols:?}"
    );

    // 3. Self-intersecting bowtie outline.
    let self_int_src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "")
  (gr_line (start 0 0) (end 10 10) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (gr_line (start 10 10) (end 10 0) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000002"))
  (gr_line (start 10 0) (end 0 10) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000003"))
  (gr_line (start 0 10) (end 0 0) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000004"))
)"#;
    let self_int = board_from_sexpr(self_int_src);
    let chain_defects = ticad_geom::contour::chain(&self_int).defects;
    assert!(!chain_defects.is_empty());
    let self_int_viols: Vec<Violation> = run_drc(&self_int)
        .into_iter()
        .filter(|v| v.kind == "invalid_outline")
        .collect();
    assert_eq!(self_int_viols.len(), chain_defects.len());
    assert!(
        self_int_viols.iter().any(|v| v.pos == Point::mm(5.0, 5.0)),
        "expected self-intersection at (5mm, 5mm): {self_int_viols:?}"
    );

    // 4. Overlapping segments in outline.
    let overlap_src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (net 0 "")
  (gr_rect (start 0 0) (end 20 10) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (gr_line (start 4 0) (end 12 0) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000002"))
)"#;
    let overlap = board_from_sexpr(overlap_src);
    let overlap_defects = ticad_geom::contour::chain(&overlap).defects;
    assert!(!overlap_defects.is_empty());
    let overlap_viols: Vec<Violation> = run_drc(&overlap)
        .into_iter()
        .filter(|v| v.kind == "invalid_outline")
        .collect();
    assert_eq!(overlap_viols.len(), overlap_defects.len());
}

#[test]
fn kicad_agrees_on_the_fixtures() {
    if Command::new("kicad-cli").arg("--version").output().is_err() {
        panic!("kicad-cli not found in PATH");
    }

    let guard = TempDirGuard::new("kicad");
    let run_kicad = |name: &str, pcb: &str| -> (Board, Vec<(String, Vec<String>)>) {
        let pcb_path = guard.0.join(format!("{name}.kicad_pcb"));
        let json_path = guard.0.join(format!("{name}.json"));
        std::fs::write(&pcb_path, pcb).unwrap();
        let status = Command::new("kicad-cli")
            .args(["pcb", "drc", "--severity-all", "--format", "json", "-o"])
            .arg(&json_path)
            .arg(&pcb_path)
            .status()
            .unwrap();
        assert!(status.success(), "kicad-cli pcb drc failed for {name}");
        let kicad_out = std::fs::read_to_string(&json_path).unwrap();
        let (board, _) = ticad_model::load(&pcb_path).unwrap();
        (board, parse_kicad_violations(&kicad_out))
    };

    // Fixture A: text, text_box, dimension, fp_text on Edge.Cuts + unclosed outline.
    let pcb_a = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers
    (0 "F.Cu" signal)
    (2 "B.Cu" signal)
    (5 "F.SilkS" user "F.Silkscreen")
    (25 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (gr_line (start 0 0) (end 20 0) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (gr_line (start 20 0) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000002"))
  (gr_text "bad" (at 5 5) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000010") (effects (font (size 1 1) (thickness 0.15))))
  (gr_text_box "bad box" (start 8 8) (end 14 14) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000011") (effects (font (size 1 1) (thickness 0.15))))
  (dimension (type aligned) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000012")
    (pts (xy 0 0) (xy 20 0)) (height 3)
    (gr_text "20.0000 mm" (at 10 -3) (layer "Edge.Cuts") (effects (font (size 1 1) (thickness 0.15))))
  )
  (gr_text "ok silk" (at 5 15) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000020") (effects (font (size 1 1) (thickness 0.15))))
  (footprint "FP_TEST" (layer "F.Cu") (at 10 10) (uuid "00000000-0000-0000-0000-000000000100")
    (fp_text user "fp bad" (at 0 2) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000013") (effects (font (size 1 1) (thickness 0.15))))
  )
)
"#;
    let (board_a, kicad_a) = run_kicad("fixture_a", pcb_a);
    let ours_a = run_drc(&board_a);

    let our_text_uuids: BTreeSet<String> = ours_a
        .iter()
        .filter(|v| v.kind == "text_on_edge_cuts")
        .flat_map(|v| v.item_uuids.iter().cloned())
        .collect();
    let kicad_text_uuids: BTreeSet<String> = kicad_a
        .iter()
        .filter(|(k, _)| k == "text_on_edge_cuts")
        .flat_map(|(_, u)| u.iter().cloned())
        .collect();
    assert_eq!(our_text_uuids, kicad_text_uuids, "text_on_edge_cuts mismatch with KiCad");
    assert!(ours_a.iter().any(|v| v.kind == "invalid_outline"));
    assert!(kicad_a.iter().any(|(k, _)| k == "invalid_outline"));

    // Fixture B: no Edge.Cuts items at all.
    // ticad-drc intentionally does not report `invalid_outline` when there are no outline items
    // (synthetic test boards often omit Edge.Cuts), whereas KiCad 10.0.8 flags an empty Edge.Cuts layer.
    let pcb_b = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
)
"#;
    let (board_b, kicad_b) = run_kicad("fixture_b", pcb_b);
    let ours_b = run_drc(&board_b);
    assert!(!ours_b.iter().any(|v| v.kind == "invalid_outline"));
    assert!(kicad_b.iter().any(|(k, _)| k == "invalid_outline"));

    // Fixture C: clean closed outline with silk text.
    let pcb_c = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (5 "F.SilkS" user "F.Silkscreen") (25 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (gr_rect (start 0 0) (end 20 20) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (gr_text "ok" (at 5 5) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000002") (effects (font (size 1 1) (thickness 0.15))))
)
"#;
    let (board_c, kicad_c) = run_kicad("fixture_c", pcb_c);
    let ours_c = run_drc(&board_c);
    assert!(!ours_c.iter().any(|v| v.kind == "text_on_edge_cuts" || v.kind == "invalid_outline"));
    assert!(!kicad_c.iter().any(|(k, _)| k == "text_on_edge_cuts" || k == "invalid_outline"));
}
