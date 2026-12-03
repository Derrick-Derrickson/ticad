//! T2.509: Padstack validity (REQ_RUL_069) and items on disabled layers (REQ_RUL_074).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

use ticad_drc::check::Registry;
use ticad_drc::{DrcOptions, Violation};
use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::read::board_from_tree;
use ticad_model::{Board, Drill, LayerId, LayerSet, PadKind, Point};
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
        let dir = std::env::temp_dir().join(format!("ticad_t2_509_{tag}_{}", std::process::id()));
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

// req: REQ_RUL_069
#[test]
fn req_rul_069_each_invalid_padstack_form_flagged() {
    let reg = Registry::default_checks();
    assert!(reg.ids().contains(&"padstack"));

    let pcb = r#"(kicad_pcb (version 20241229) (generator "ticad")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (4 "In1.Cu" signal)
    (2 "B.Cu" signal)
    (1 "F.Mask" user)
    (3 "B.Mask" user)
    (13 "F.Paste" user)
    (15 "B.Paste" user)
    (25 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "A")
  (gr_rect (start -20 -20) (end 60 30) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))

  (footprint "FP_PADSTACKS" (layer "F.Cu") (at 0 0) (uuid "00000000-0000-0000-0000-000000000100")
    (pad "ok_smd" smd rect (at 0 0) (size 1.5 1.5) (layers "F.Cu" "F.Mask" "F.Paste") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000101"))
    (pad "ok_pth" thru_hole circle (at 5 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu" "*.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000102"))
    (pad "ok_npth" np_thru_hole circle (at 10 0) (size 1.5 1.5) (drill 1.0) (layers "*.Cu" "*.Mask") (uuid "00000000-0000-0000-0000-000000000103"))
    (pad "ok_ap" smd rect (at 15 0) (size 1.0 1.0) (layers "F.Paste") (uuid "00000000-0000-0000-0000-000000000104"))

    (pad "pth_no_cu_layers" thru_hole circle (at 0 5) (size 1.5 1.5) (drill 0.8) (layers "F.Mask" "B.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000201"))
    (pad "pth_hole_ge_pad" thru_hole circle (at 5 5) (size 0.5 0.5) (drill 0.8) (layers "*.Cu" "*.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000202"))
    (pad "pth_zero_size" thru_hole circle (at 10 5) (size 0 0) (drill 0.8) (layers "*.Cu" "*.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000203"))
    (pad "pth_no_drill" thru_hole circle (at 15 5) (size 1.5 1.5) (layers "*.Cu" "*.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000204"))
    (pad "pth_zero_drill" thru_hole circle (at 20 5) (size 1.5 1.5) (drill 0) (layers "*.Cu" "*.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000205"))
    (pad "npth_no_drill" np_thru_hole circle (at 25 5) (size 1.5 1.5) (layers "*.Cu" "*.Mask") (uuid "00000000-0000-0000-0000-000000000206"))

    (pad "smd_both_cu" smd rect (at 0 10) (size 1.5 1.5) (layers "F.Cu" "B.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000301"))
    (pad "smd_opp_mask" smd rect (at 5 10) (size 1.5 1.5) (layers "F.Cu" "B.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000302"))
    (pad "smd_opp_paste" smd rect (at 10 10) (size 1.5 1.5) (layers "F.Cu" "B.Paste") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000303"))
    (pad "smd_inner_only" smd rect (at 15 10) (size 1.5 1.5) (layers "In1.Cu") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000304"))
    (pad "smd_inner_plus_outer" smd rect (at 20 10) (size 1.5 1.5) (layers "F.Cu" "In1.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000305"))
    (pad "conn_inner_only" connect rect (at 25 10) (size 1.5 1.5) (layers "In1.Cu") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000306"))
  )
)
"#;

    let mut b = board_from_sexpr(pcb);
    // Also add an SMD pad with a drill directly in the model (since KiCad's parser ignores drill on SMD).
    let fp = b.footprints.iter_mut().next().unwrap();
    let mut smd_with_drill = fp.pads[0].clone();
    smd_with_drill.number = "smd_with_drill".into();
    smd_with_drill.kind = PadKind::Smd;
    smd_with_drill.drill = Some(Drill {
        size: (400_000, 400_000),
        offset: Point::ZERO,
        info: Default::default(),
    });
    smd_with_drill.uuid = "00000000-0000-0000-0000-000000000307".into();
    fp.pads.push(smd_with_drill);

    let viols: Vec<Violation> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "padstack")
        .collect();

    let flagged: Vec<String> = viols
        .iter()
        .flat_map(|v| v.item_uuids.iter().cloned())
        .collect();

    let expected: Vec<&str> = vec![
        "00000000-0000-0000-0000-000000000201",
        "00000000-0000-0000-0000-000000000202",
        "00000000-0000-0000-0000-000000000203",
        "00000000-0000-0000-0000-000000000204",
        "00000000-0000-0000-0000-000000000205",
        "00000000-0000-0000-0000-000000000206",
        "00000000-0000-0000-0000-000000000301",
        "00000000-0000-0000-0000-000000000302",
        "00000000-0000-0000-0000-000000000303",
        "00000000-0000-0000-0000-000000000304",
        "00000000-0000-0000-0000-000000000305",
        "00000000-0000-0000-0000-000000000306",
        "00000000-0000-0000-0000-000000000307",
    ];

    // Exactly one violation per invalid pad, none on valid pads.
    assert_eq!(viols.len(), expected.len(), "violations: {viols:#?}");
    let flagged_set: BTreeSet<&str> = flagged.iter().map(|s| s.as_str()).collect();
    let expected_set: BTreeSet<&str> = expected.into_iter().collect();
    assert_eq!(flagged_set, expected_set);

    // Every violation names the defect.
    for v in &viols {
        assert!(!v.rule.is_empty(), "violation should name the defect: {v:?}");
        assert_eq!(v.items.len(), 1);
    }
}

// req: REQ_RUL_074
#[test]
fn req_rul_074_object_on_disabled_layer_flagged() {
    let reg = Registry::default_checks();
    assert!(reg.ids().contains(&"item_on_disabled_layer"));

    let pcb = r#"(kicad_pcb (version 20241229) (generator "ticad")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (2 "B.Cu" signal)
    (5 "F.SilkS" user)
    (7 "B.SilkS" user)
    (1 "F.Mask" user)
    (3 "B.Mask" user)
    (13 "F.Paste" user)
    (15 "B.Paste" user)
    (25 "Edge.Cuts" user)
    (31 "F.CrtYd" user)
    (29 "B.CrtYd" user)
    (35 "F.Fab" user)
    (33 "B.Fab" user)
  )
  (net 0 "")
  (net 1 "A")
  (gr_rect (start -30 -20) (end 40 30) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))

  (segment (start 0 0) (end 5 0) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000002"))
  (segment (start 0 2) (end 5 2) (width 0.25) (layer "In1.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000010"))
  (gr_line (start 0 4) (end 5 4) (stroke (width 0.15) (type solid)) (layer "Eco1.User") (uuid "00000000-0000-0000-0000-000000000011"))
  (gr_text "bad" (at 0 6) (layer "In2.Cu") (uuid "00000000-0000-0000-0000-000000000012") (effects (font (size 1 1) (thickness 0.15))))
  (via (at -5 0) (size 0.8) (drill 0.4) (layers "F.Cu" "In1.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000013"))
  (zone (net 1) (net_name "A") (layer "In1.Cu") (uuid "00000000-0000-0000-0000-000000000014") (hatch edge 0.5) (connect_pads (clearance 0.2)) (min_thickness 0.25) (polygon (pts (xy -5 -5) (xy -3 -5) (xy -3 -3) (xy -5 -3))))
  (dimension (type aligned) (layer "In1.Cu") (uuid "00000000-0000-0000-0000-000000000015") (pts (xy 0 0) (xy 5 0)) (height 2) (format (units 3) (units_format 1) (precision 4)) (style (thickness 0.15) (arrow_length 1.27) (text_position_mode 0) (extension_height 0.58) (extension_offset 0.5)) (gr_text "5.0000 mm" (at 2.5 -2) (layer "In1.Cu") (effects (font (size 1 1) (thickness 0.15)))))

  (footprint "FP" (layer "F.Cu") (at 10 10) (uuid "00000000-0000-0000-0000-000000000100")
    (fp_line (start 0 0) (end 2 0) (stroke (width 0.15) (type solid)) (layer "In1.Cu") (uuid "00000000-0000-0000-0000-000000000101"))
    (pad "1" smd rect (at 0 0) (size 1.0 1.0) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000102"))
  )
)
"#;

    let mut b = board_from_sexpr(pcb);
    // Add a pad whose LayerSet includes a disabled layer directly in the model.
    let fp = b.footprints.iter_mut().next().unwrap();
    let mut pad_bad_layer = fp.pads[0].clone();
    pad_bad_layer.number = "2".into();
    pad_bad_layer.layers = LayerSet::single(LayerId::inner(1));
    pad_bad_layer.uuid = "00000000-0000-0000-0000-000000000103".into();
    fp.pads.push(pad_bad_layer);

    let viols: Vec<Violation> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "item_on_disabled_layer")
        .collect();

    let flagged_uuids: BTreeSet<&str> = viols
        .iter()
        .flat_map(|v| v.item_uuids.iter().map(|s| s.as_str()))
        .collect();

    // All 7 ItemRef-backed disabled-layer items plus 1 dimension (empty item_uuids).
    assert_eq!(viols.len(), 8, "violations: {viols:#?}");
    let expected_uuids: BTreeSet<&str> = [
        "00000000-0000-0000-0000-000000000010",
        "00000000-0000-0000-0000-000000000011",
        "00000000-0000-0000-0000-000000000012",
        "00000000-0000-0000-0000-000000000013",
        "00000000-0000-0000-0000-000000000014",
        "00000000-0000-0000-0000-000000000101",
        "00000000-0000-0000-0000-000000000103",
    ]
    .into_iter()
    .collect();
    assert_eq!(flagged_uuids, expected_uuids);

    // Enabled-layer items are not flagged.
    assert!(!flagged_uuids.contains("00000000-0000-0000-0000-000000000001"));
    assert!(!flagged_uuids.contains("00000000-0000-0000-0000-000000000002"));
    assert!(!flagged_uuids.contains("00000000-0000-0000-0000-000000000102"));

    // Dimension violation has layer In1.Cu and names the defect.
    assert!(viols.iter().any(|v| v.items.is_empty() && v.layer == Some(LayerId::inner(1))));
    for v in &viols {
        assert!(v.layer.is_some(), "disabled-layer violation should record layer: {v:?}");
        assert!(!v.rule.is_empty(), "disabled-layer violation should name the defect: {v:?}");
    }
    let _ = ItemRef::Track(0);
}

#[test]
fn kicad_agrees() {
    let pcb = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers
    (0 "F.Cu" signal)
    (2 "B.Cu" signal)
    (5 "F.SilkS" user "F.Silkscreen")
    (7 "B.SilkS" user "B.Silkscreen")
    (1 "F.Mask" user)
    (3 "B.Mask" user)
    (13 "F.Paste" user)
    (15 "B.Paste" user)
    (25 "Edge.Cuts" user)
    (31 "F.CrtYd" user)
    (29 "B.CrtYd" user)
    (35 "F.Fab" user)
    (33 "B.Fab" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "A")
  (gr_rect (start -30 -20) (end 40 30) (stroke (width 0.1) (type solid)) (fill none) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))

  (segment (start 0 -10) (end 5 -10) (width 0.25) (layer "In1.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000010"))
  (gr_line (start 0 -12) (end 5 -12) (stroke (width 0.15) (type solid)) (layer "In1.Cu") (uuid "00000000-0000-0000-0000-000000000011"))
  (gr_text "bad" (at 0 -14) (layer "In2.Cu") (uuid "00000000-0000-0000-0000-000000000012") (effects (font (size 1 1) (thickness 0.15))))

  (footprint "FP_TEST" (layer "F.Cu") (at 0 0) (uuid "00000000-0000-0000-0000-000000000100")
    (fp_line (start 0 15) (end 5 15) (stroke (width 0.15) (type solid)) (layer "In1.Cu") (uuid "00000000-0000-0000-0000-000000000101"))
    (pad "1" smd rect (at -20 0) (size 1.5 1.5) (layers "F.Cu" "F.Mask" "F.Paste") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000102"))
    (pad "2" thru_hole circle (at -15 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu" "*.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000103"))
    (pad "3" np_thru_hole circle (at -10 0) (size 1.5 1.5) (drill 1.0) (layers "*.Cu" "*.Mask") (uuid "00000000-0000-0000-0000-000000000104"))

    (pad "4" thru_hole circle (at -5 0) (size 0.5 0.5) (drill 0.8) (layers "*.Cu" "*.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000201"))
    (pad "5" thru_hole circle (at 0 0) (size 1.5 1.5) (layers "*.Cu" "*.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000202"))
    (pad "6" thru_hole circle (at 5 0) (size 1.5 1.5) (drill 0) (layers "*.Cu" "*.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000203"))
    (pad "7" smd rect (at 10 0) (size 1.5 1.5) (layers "*.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000204"))
    (pad "8" smd rect (at 15 0) (size 1.5 1.5) (layers "F.Cu" "B.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000205"))
    (pad "9" smd rect (at 20 0) (size 1.5 1.5) (layers "F.Cu" "B.Paste") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000206"))
  )
)
"#;

    let pro = r#"{"board":{"design_settings":{"rule_severities":{"padstack":"warning","padstack_invalid":"error","through_hole_pad_without_hole":"warning","item_on_disabled_layer":"warning"}}}}"#;

    let guard = TempDirGuard::new("kicad");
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

    let ours = run_drc(&board);
    let kicad_viols = parse_kicad_violations(&kicad_out);

    let our_padstack: BTreeSet<String> = ours
        .iter()
        .filter(|v| v.kind == "padstack")
        .flat_map(|v| v.item_uuids.iter().cloned())
        .collect();
    let kicad_padstack: BTreeSet<String> = kicad_viols
        .iter()
        .filter(|(k, _)| {
            matches!(
                k.as_str(),
                "padstack" | "padstack_invalid" | "through_hole_pad_without_hole"
            )
        })
        .flat_map(|(_, u)| u.iter().cloned())
        .collect();
    assert_eq!(
        our_padstack, kicad_padstack,
        "ticad and KiCad disagree on padstack validity: {kicad_out}"
    );

    let our_disabled: BTreeSet<String> = ours
        .iter()
        .filter(|v| v.kind == "item_on_disabled_layer")
        .flat_map(|v| v.item_uuids.iter().cloned())
        .collect();
    let kicad_disabled: BTreeSet<String> = kicad_viols
        .iter()
        .filter(|(k, _)| k == "item_on_disabled_layer")
        .flat_map(|(_, u)| u.iter().cloned())
        .collect();
    assert_eq!(
        our_disabled, kicad_disabled,
        "ticad and KiCad disagree on item_on_disabled_layer: {kicad_out}"
    );
}
