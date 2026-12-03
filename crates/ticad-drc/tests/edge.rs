//! T2.499: Board edge, cut-out and slot clearance (REQ_RUL_047, REQ_BRD_021).

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;

use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::read::board_from_tree;
use ticad_model::{Board, Nm};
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
        let dir = std::env::temp_dir().join(format!("ticad_t2_499_{tag}_{}", std::process::id()));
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

// req: REQ_RUL_047
#[test]
fn req_rul_047_copper_holes_and_silkscreen_too_close_to_outline_cutout_or_slot() {
    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (37 "F.SilkS" user "F.Silkscreen")
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "A")

  (gr_rect (start -20 -20) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (gr_rect (start -3 -3) (end 3 3) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000002"))
  (gr_line (start 8 -1) (end 12 -1) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000003"))
  (gr_line (start 8 1) (end 12 1) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000004"))
  (gr_arc (start 8 1) (mid 7 0) (end 8 -1) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000005"))
  (gr_arc (start 12 -1) (mid 13 0) (end 12 1) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000006"))

  (gr_rect (start 30 -10) (end 50 10) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000007"))

  (segment (start -3.3 -2) (end -3.3 2) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000101"))

  (segment (start 13.595 -1) (end 13.595 1) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000102"))
  (segment (start 6.395 -1) (end 6.395 1) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000103"))

  (segment (start 30.3 -2) (end 30.3 2) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000104"))

  (footprint "NPTH_CIRCLE" (layer "F.Cu") (at -19.3 0) (uuid "00000000-0000-0000-0000-000000000201")
    (pad "" np_thru_hole circle (at 0 0) (size 1.0 1.0) (drill 1.0) (layers "*.Mask") (uuid "00000000-0000-0000-0000-000000000202")))

  (footprint "NPTH_SLOT" (layer "F.Cu") (at 35 9.4) (uuid "00000000-0000-0000-0000-000000000211")
    (pad "" np_thru_hole oval (at 0 0) (size 2.0 0.8) (drill oval 2.0 0.8) (layers "*.Mask") (uuid "00000000-0000-0000-0000-000000000212")))

  (gr_line (start -3.0 -2) (end -3.0 2) (stroke (width 0.15) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000301"))
  (gr_line (start 30.0 -2) (end 30.0 2) (stroke (width 0.15) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000302"))
)
"#;
    let b = board_from_sexpr(src);
    let viols = run_drc(&b);

    let mut copper_uuids: Vec<String> = viols
        .iter()
        .filter(|v| v.kind == "copper_edge_clearance")
        .flat_map(|v| v.item_uuids.iter().cloned())
        .collect();
    copper_uuids.sort();

    assert_eq!(
        copper_uuids,
        vec![
            "00000000-0000-0000-0000-000000000101",
            "00000000-0000-0000-0000-000000000102",
            "00000000-0000-0000-0000-000000000104",
            "00000000-0000-0000-0000-000000000202",
            "00000000-0000-0000-0000-000000000212",
        ],
        "expected copper_edge_clearance for tracks near cutout/slot-arc/body2 and NPTH circle/slot, and NO false positive on 0.505mm track 103"
    );

    let slot_arc_track = viols
        .iter()
        .find(|v| v.kind == "copper_edge_clearance" && v.item_uuids.iter().any(|u| u == "00000000-0000-0000-0000-000000000102"))
        .unwrap();
    assert_eq!(slot_arc_track.actual, Some(495_000), "arc distance must be measured exactly (495 um)");

    let mut silk_uuids: Vec<String> = viols
        .iter()
        .filter(|v| v.kind == "silk_edge_clearance")
        .map(|v| v.item_uuids.last().unwrap().clone())
        .collect();
    silk_uuids.sort();
    assert_eq!(
        silk_uuids,
        vec![
            "00000000-0000-0000-0000-000000000301",
            "00000000-0000-0000-0000-000000000302",
        ],
        "expected silk_edge_clearance on cutout and body 2"
    );
}

// req: REQ_BRD_021
#[test]
fn req_brd_021_user_minimum_copper_to_edge_clearance_checked_against_outline_cutouts_and_slots() {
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

  (gr_rect (start -20 -20) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (gr_rect (start -3 -3) (end 3 3) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000002"))
  (gr_line (start 8 -1) (end 12 -1) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000003"))
  (gr_line (start 8 1) (end 12 1) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000004"))
  (gr_arc (start 8 1) (mid 7 0) (end 8 -1) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000005"))
  (gr_arc (start 12 -1) (mid 13 0) (end 12 1) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000006"))

  (segment (start -19.5 -2) (end -19.5 2) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000101"))
  (segment (start -3.5 -2) (end -3.5 2) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000102"))
  (segment (start 13.5 -1) (end 13.5 1) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000103"))
)
"#;
    let mut b = board_from_sexpr(src);
    let check = |b: &Board, min_edge: Nm| -> Vec<(String, Option<Nm>, Option<Nm>)> {
        let mut b = b.clone();
        Arc::make_mut(&mut b.rules).min_copper_edge_clearance = min_edge;
        let mut v: Vec<_> = run_drc(&b)
            .into_iter()
            .filter(|v| v.kind == "copper_edge_clearance")
            .map(|v| (v.item_uuids[0].clone(), v.required, v.actual))
            .collect();
        v.sort();
        v
    };

    assert!(check(&b, 300_000).is_empty(), "0.4 mm gap must be clean when user minimum is 0.3 mm");

    let viols = check(&b, 600_000);
    assert_eq!(
        viols,
        vec![
            ("00000000-0000-0000-0000-000000000101".into(), Some(600_000), Some(400_000)),
            ("00000000-0000-0000-0000-000000000102".into(), Some(600_000), Some(400_000)),
            ("00000000-0000-0000-0000-000000000103".into(), Some(600_000), Some(400_000)),
        ],
        "0.4 mm gap against outline, cutout, and slot must be flagged when user minimum is 0.6 mm"
    );

    Arc::make_mut(&mut b.rules).min_copper_edge_clearance = 300_000;
    Arc::make_mut(&mut b.rules).clearance_pairs.push(("track".into(), "board_outline".into(), 500_000));
    let pair_viols: Vec<_> = run_drc(&b).into_iter().filter(|v| v.kind == "copper_edge_clearance").collect();
    assert_eq!(pair_viols.len(), 3, "resolver board_outline pair rule must apply to outline, cutout, and slot");
}

#[test]
fn kicad_agrees_on_edge_clearance_fixtures() {
    let pcb = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (37 "F.SilkS" user "F.Silkscreen")
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "A")

  (gr_rect (start -20 -20) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (gr_rect (start -3 -3) (end 3 3) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000002"))
  (gr_line (start 8 -1) (end 12 -1) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000003"))
  (gr_line (start 8 1) (end 12 1) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000004"))
  (gr_arc (start 8 1) (mid 7 0) (end 8 -1) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000005"))
  (gr_arc (start 12 -1) (mid 13 0) (end 12 1) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000006"))
  (gr_rect (start 30 -10) (end 50 10) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000007"))

  (segment (start -3.3 -2) (end -3.3 2) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000101"))
  (segment (start 13.4 -1) (end 13.4 1) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000102"))
  (segment (start 30.3 -2) (end 30.3 2) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000104"))
  (via (at -19.3 -5) (size 0.8) (drill 0.6) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000105"))

  (gr_line (start -3.0 -2) (end -3.0 2) (stroke (width 0.15) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000301"))
  (gr_line (start 30.0 -2) (end 30.0 2) (stroke (width 0.15) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000302"))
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

    let mut ours_copper: Vec<String> = run_drc(&board)
        .into_iter()
        .filter(|v| v.kind == "copper_edge_clearance")
        .map(|v| v.item_uuids[0].clone())
        .collect();
    ours_copper.sort();

    let mut ours_silk: Vec<Vec<String>> = run_drc(&board)
        .into_iter()
        .filter(|v| v.kind == "silk_edge_clearance")
        .map(|v| {
            let mut u = v.item_uuids.clone();
            u.sort();
            u
        })
        .collect();
    ours_silk.sort();

    let kicad_viols = parse_kicad_violations(&kicad_out);
    let mut kicad_copper: Vec<String> = kicad_viols
        .iter()
        .filter(|(k, _)| k == "copper_edge_clearance")
        .flat_map(|(_, u)| u.iter().filter(|id| id.starts_with("00000000-0000-0000-0000-0000000001")).cloned())
        .collect();
    kicad_copper.sort();

    let mut kicad_silk: Vec<Vec<String>> = kicad_viols
        .iter()
        .filter(|(k, _)| k == "silk_edge_clearance")
        .map(|(_, u)| u.clone())
        .collect();
    kicad_silk.sort();

    assert_eq!(kicad_copper, ours_copper, "copper_edge_clearance mismatch with kicad-cli: {kicad_out}");
    assert_eq!(kicad_silk, ours_silk, "silk_edge_clearance mismatch with kicad-cli: {kicad_out}");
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
