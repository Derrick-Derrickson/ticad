//! T2.521: Overlapping pad nets in a footprint (REQ_RUL_110) and
//! footprint type consistency (REQ_RUL_116).

use std::path::PathBuf;
use std::process::Command;

use ticad_drc::check::Registry;
use ticad_drc::{DrcOptions, Severity, Violation};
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
        let dir = std::env::temp_dir().join(format!("ticad_t2_521_{tag}_{}", std::process::id()));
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

// req: REQ_RUL_110
#[test]
fn req_rul_110_overlapping_pads_of_different_nets_in_one_footprint_flagged() {
    let reg = Registry::default_checks();
    assert!(reg.ids().contains(&"overlapping_pads"));

    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (38 "B.Mask" user)
    (39 "F.Mask" user)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "A")
  (net 2 "B")
  (gr_rect (start -40 -40) (end 40 40) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))

  (footprint "FP_OVERLAP" (layer "F.Cu") (at -20 0) (uuid "00000000-0000-0000-0000-000000000100")
    (attr smd)
    (pad "1" smd rect (at 0 0) (size 2 2) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000101"))
    (pad "2" smd rect (at 0.5 0) (size 2 2) (layers "F.Cu" "F.Mask") (net 2 "B") (uuid "00000000-0000-0000-0000-000000000102"))
  )

  (footprint "FP_NETTIE" (layer "F.Cu") (at -20 10) (uuid "00000000-0000-0000-0000-000000000200")
    (attr smd)
    (net_tie_pad_groups "1,2")
    (pad "1" smd rect (at 0 0) (size 2 2) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000201"))
    (pad "2" smd rect (at 0.5 0) (size 2 2) (layers "F.Cu" "F.Mask") (net 2 "B") (uuid "00000000-0000-0000-0000-000000000202"))
  )

  (footprint "FP_SAME_NET" (layer "F.Cu") (at 0 0) (uuid "00000000-0000-0000-0000-000000000300")
    (attr smd)
    (pad "1" smd rect (at 0 0) (size 2 2) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000301"))
    (pad "2" smd rect (at 0.5 0) (size 2 2) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000302"))
  )

  (footprint "FP_DIFF_LAYER" (layer "F.Cu") (at 0 10) (uuid "00000000-0000-0000-0000-000000000400")
    (attr smd)
    (pad "1" smd rect (at 0 0) (size 2 2) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000401"))
    (pad "2" smd rect (at 0.5 0) (size 2 2) (layers "B.Cu" "B.Mask") (net 2 "B") (uuid "00000000-0000-0000-0000-000000000402"))
  )

  (footprint "FP_SEPARATE" (layer "F.Cu") (at 20 0) (uuid "00000000-0000-0000-0000-000000000500")
    (attr smd)
    (pad "1" smd rect (at -2 0) (size 1 1) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000501"))
    (pad "2" smd rect (at 2 0) (size 1 1) (layers "F.Cu" "F.Mask") (net 2 "B") (uuid "00000000-0000-0000-0000-000000000502"))
  )
)
"#;

    let b = board_from_sexpr(src);
    let viols = run_drc(&b);
    let overlap: Vec<Vec<String>> = viols
        .iter()
        .filter(|v| v.kind == "overlapping_pads")
        .map(|v| {
            let mut u = v.item_uuids.clone();
            u.sort();
            u
        })
        .collect();

    assert_eq!(
        overlap,
        vec![vec![
            "00000000-0000-0000-0000-000000000101".to_owned(),
            "00000000-0000-0000-0000-000000000102".to_owned(),
        ]],
        "only overlapping pads of different nets (non-net-tie) on a shared copper layer must be flagged: {viols:?}"
    );
}

// req: REQ_RUL_116
#[test]
fn req_rul_116_footprint_attribute_not_matching_its_pads_flagged() {
    let reg = Registry::default_checks();
    assert!(reg.ids().contains(&"footprint_type_mismatch"));

    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (38 "B.Mask" user)
    (39 "F.Mask" user)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "A")
  (net 2 "B")
  (gr_rect (start -40 -40) (end 40 40) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))

  (footprint "FP_SMD_WITH_TH" (layer "F.Cu") (at -20 0) (uuid "00000000-0000-0000-0000-000000000100")
    (attr smd)
    (pad "1" thru_hole circle (at 0 0) (size 1.5 1.5) (drill 0.8) (layers "*.Cu" "*.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000101"))
  )

  (footprint "FP_TH_WITH_SMD" (layer "F.Cu") (at -10 0) (uuid "00000000-0000-0000-0000-000000000200")
    (attr through_hole)
    (pad "1" smd rect (at 0 0) (size 1.5 1.5) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000201"))
  )

  (footprint "FP_MIXED_SMD" (layer "F.Cu") (at 0 0) (uuid "00000000-0000-0000-0000-000000000300")
    (attr smd)
    (pad "1" smd rect (at -2 0) (size 1.5 1.5) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000301"))
    (pad "2" thru_hole circle (at 2 0) (size 1.5 1.5) (drill 0.8) (layers "*.Cu" "*.Mask") (net 2 "B") (uuid "00000000-0000-0000-0000-000000000302"))
  )

  (footprint "FP_MIXED_TH" (layer "F.Cu") (at 10 0) (uuid "00000000-0000-0000-0000-000000000400")
    (attr through_hole)
    (pad "1" smd rect (at -2 0) (size 1.5 1.5) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000401"))
    (pad "2" thru_hole circle (at 2 0) (size 1.5 1.5) (drill 0.8) (layers "*.Cu" "*.Mask") (net 2 "B") (uuid "00000000-0000-0000-0000-000000000402"))
  )

  (footprint "FP_SMD_WITH_NPTH" (layer "F.Cu") (at 20 0) (uuid "00000000-0000-0000-0000-000000000500")
    (attr smd)
    (pad "1" smd rect (at -2 0) (size 1.5 1.5) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000501"))
    (pad "" np_thru_hole circle (at 2 0) (size 1.5 1.5) (drill 1.0) (layers "*.Cu" "*.Mask") (uuid "00000000-0000-0000-0000-000000000502"))
  )

  (footprint "FP_OTHER_WITH_SMD" (layer "F.Cu") (at -20 10) (uuid "00000000-0000-0000-0000-000000000600")
    (pad "1" smd rect (at 0 0) (size 1.5 1.5) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000601"))
  )

  (footprint "FP_SMD_NPTH_ONLY" (layer "F.Cu") (at -10 10) (uuid "00000000-0000-0000-0000-000000000700")
    (attr smd)
    (pad "" np_thru_hole circle (at 0 0) (size 1.5 1.5) (drill 1.0) (layers "*.Cu" "*.Mask") (uuid "00000000-0000-0000-0000-000000000701"))
  )

  (footprint "FP_TH_CONNECT_ONLY" (layer "F.Cu") (at 0 10) (uuid "00000000-0000-0000-0000-000000000800")
    (attr through_hole)
    (pad "1" connect rect (at 0 0) (size 1.5 1.5) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000801"))
  )

  (footprint "FP_SMD_CASTELLATED_TH" (layer "F.Cu") (at -20 20) (uuid "00000000-0000-0000-0000-000000000900")
    (attr smd)
    (pad "1" smd rect (at -2 0) (size 1.5 1.5) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000901"))
    (pad "2" thru_hole circle (at 2 0) (size 1.5 1.5) (drill 0.8) (layers "*.Cu" "*.Mask") (net 2 "B") (property pad_prop_castellated) (uuid "00000000-0000-0000-0000-000000000902"))
  )

  (footprint "FP_TH_LOCAL_FIDUCIAL" (layer "F.Cu") (at -10 20) (uuid "00000000-0000-0000-0000-000000000a00")
    (attr through_hole)
    (pad "1" smd circle (at 0 0) (size 1.0 1.0) (layers "F.Cu" "F.Mask") (property pad_prop_fiducial_loc) (uuid "00000000-0000-0000-0000-000000000a01"))
  )

  (footprint "FP_TH_GLOBAL_FIDUCIAL" (layer "F.Cu") (at 0 20) (uuid "00000000-0000-0000-0000-000000000b00")
    (attr through_hole)
    (pad "1" smd circle (at 0 0) (size 1.0 1.0) (layers "F.Cu" "F.Mask") (property pad_prop_fiducial_glob) (uuid "00000000-0000-0000-0000-000000000b01"))
  )

  (footprint "FP_SMD_HEATSINK_TH" (layer "F.Cu") (at 10 20) (uuid "00000000-0000-0000-0000-000000000c00")
    (attr smd)
    (pad "1" smd rect (at -2 0) (size 1.5 1.5) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000c01"))
    (pad "2" thru_hole circle (at 2 0) (size 1.5 1.5) (drill 0.8) (layers "*.Cu" "*.Mask") (net 2 "B") (property pad_prop_heatsink) (uuid "00000000-0000-0000-0000-000000000c02"))
  )

  (footprint "FP_SMD_MECHANICAL_TH" (layer "F.Cu") (at 20 20) (uuid "00000000-0000-0000-0000-000000000d00")
    (attr smd)
    (pad "1" smd rect (at -2 0) (size 1.5 1.5) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000d01"))
    (pad "2" thru_hole circle (at 2 0) (size 1.5 1.5) (drill 0.8) (layers "*.Cu" "*.Mask") (net 2 "B") (property pad_prop_mechanical) (uuid "00000000-0000-0000-0000-000000000d02"))
  )
)
"#;

    let b = board_from_sexpr(src);
    let viols = run_drc(&b);
    let mut mismatched: Vec<String> = viols
        .iter()
        .filter(|v| v.kind == "footprint_type_mismatch")
        .map(|v| {
            assert_eq!(v.severity, Severity::Warning);
            assert_eq!(v.item_uuids.len(), 1);
            v.item_uuids[0].clone()
        })
        .collect();
    mismatched.sort();

    assert_eq!(
        mismatched,
        vec![
            "00000000-0000-0000-0000-000000000100",
            "00000000-0000-0000-0000-000000000200",
            "00000000-0000-0000-0000-000000000300",
        ],
        "expected exactly the three mismatched footprints: {viols:?}"
    );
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
    (31 "B.Cu" signal)
    (38 "B.Mask" user)
    (39 "F.Mask" user)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "A")
  (net 2 "B")
  (gr_rect (start -40 -40) (end 40 40) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))

  (footprint "FP_OVERLAP" (layer "F.Cu") (at -20 -10) (uuid "00000000-0000-0000-0000-000000000100")
    (attr smd)
    (pad "1" smd rect (at 0 0) (size 2 2) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000101"))
    (pad "2" smd rect (at 0.5 0) (size 2 2) (layers "F.Cu" "F.Mask") (net 2 "B") (uuid "00000000-0000-0000-0000-000000000102"))
  )

  (footprint "FP_NETTIE" (layer "F.Cu") (at -20 10) (uuid "00000000-0000-0000-0000-000000000200")
    (attr smd)
    (net_tie_pad_groups "1,2")
    (pad "1" smd rect (at 0 0) (size 2 2) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000201"))
    (pad "2" smd rect (at 0.5 0) (size 2 2) (layers "F.Cu" "F.Mask") (net 2 "B") (uuid "00000000-0000-0000-0000-000000000202"))
  )

  (footprint "FP_SMD_WITH_TH" (layer "F.Cu") (at 0 0) (uuid "00000000-0000-0000-0000-000000000300")
    (attr smd)
    (pad "1" thru_hole circle (at 0 0) (size 1.5 1.5) (drill 0.8) (layers "*.Cu" "*.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000301"))
  )

  (footprint "FP_TH_WITH_SMD" (layer "F.Cu") (at 10 0) (uuid "00000000-0000-0000-0000-000000000400")
    (attr through_hole)
    (pad "1" smd rect (at 0 0) (size 1.5 1.5) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000401"))
  )

  (footprint "FP_SMD_WITH_NPTH" (layer "F.Cu") (at 20 0) (uuid "00000000-0000-0000-0000-000000000500")
    (attr smd)
    (pad "1" smd rect (at -2 0) (size 1.5 1.5) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000501"))
    (pad "" np_thru_hole circle (at 2 0) (size 1.5 1.5) (drill 1.0) (layers "*.Cu" "*.Mask") (uuid "00000000-0000-0000-0000-000000000502"))
  )

  (footprint "FP_MIXED_SMD" (layer "F.Cu") (at 10 10) (uuid "00000000-0000-0000-0000-000000000700")
    (attr smd)
    (pad "1" smd rect (at -2 0) (size 1.5 1.5) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000701"))
    (pad "2" thru_hole circle (at 2 0) (size 1.5 1.5) (drill 0.8) (layers "*.Cu" "*.Mask") (net 2 "B") (uuid "00000000-0000-0000-0000-000000000702"))
  )

  (footprint "FP_MIXED_TH" (layer "F.Cu") (at 20 10) (uuid "00000000-0000-0000-0000-000000000800")
    (attr through_hole)
    (pad "1" smd rect (at -2 0) (size 1.5 1.5) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000801"))
    (pad "2" thru_hole circle (at 2 0) (size 1.5 1.5) (drill 0.8) (layers "*.Cu" "*.Mask") (net 2 "B") (uuid "00000000-0000-0000-0000-000000000802"))
  )

  (footprint "FP_SMD_CASTELLATED_TH" (layer "F.Cu") (at -20 20) (uuid "00000000-0000-0000-0000-000000000900")
    (attr smd)
    (pad "1" smd rect (at -2 0) (size 1.5 1.5) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000901"))
    (pad "2" thru_hole circle (at 2 0) (size 1.5 1.5) (drill 0.8) (layers "*.Cu" "*.Mask") (net 2 "B") (property pad_prop_castellated) (uuid "00000000-0000-0000-0000-000000000902"))
  )

  (footprint "FP_TH_LOCAL_FIDUCIAL" (layer "F.Cu") (at -10 20) (uuid "00000000-0000-0000-0000-000000000a00")
    (attr through_hole)
    (pad "1" smd circle (at 0 0) (size 1.0 1.0) (layers "F.Cu" "F.Mask") (property pad_prop_fiducial_loc) (uuid "00000000-0000-0000-0000-000000000a01"))
  )

  (footprint "FP_TH_GLOBAL_FIDUCIAL" (layer "F.Cu") (at 0 20) (uuid "00000000-0000-0000-0000-000000000b00")
    (attr through_hole)
    (pad "1" smd circle (at 0 0) (size 1.0 1.0) (layers "F.Cu" "F.Mask") (property pad_prop_fiducial_glob) (uuid "00000000-0000-0000-0000-000000000b01"))
  )

  (footprint "FP_SMD_HEATSINK_TH" (layer "F.Cu") (at 10 20) (uuid "00000000-0000-0000-0000-000000000c00")
    (attr smd)
    (pad "1" smd rect (at -2 0) (size 1.5 1.5) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000c01"))
    (pad "2" thru_hole circle (at 2 0) (size 1.5 1.5) (drill 0.8) (layers "*.Cu" "*.Mask") (net 2 "B") (property pad_prop_heatsink) (uuid "00000000-0000-0000-0000-000000000c02"))
  )

  (footprint "FP_SMD_MECHANICAL_TH" (layer "F.Cu") (at 20 20) (uuid "00000000-0000-0000-0000-000000000d00")
    (attr smd)
    (pad "1" smd rect (at -2 0) (size 1.5 1.5) (layers "F.Cu" "F.Mask") (net 1 "A") (uuid "00000000-0000-0000-0000-000000000d01"))
    (pad "2" thru_hole circle (at 2 0) (size 1.5 1.5) (drill 0.8) (layers "*.Cu" "*.Mask") (net 2 "B") (property pad_prop_mechanical) (uuid "00000000-0000-0000-0000-000000000d02"))
  )
)
"#;

    let pro = r#"{"board":{"design_settings":{"rule_severities":{"footprint_type_mismatch":"warning","overlapping_pads":"warning"}}}}"#;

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

    let mut our_mismatch: Vec<Vec<String>> = ours
        .iter()
        .filter(|v| v.kind == "footprint_type_mismatch")
        .map(|v| {
            let mut u = v.item_uuids.clone();
            u.sort();
            u
        })
        .collect();
    our_mismatch.sort();

    let mut kicad_mismatch: Vec<Vec<String>> = kicad_viols
        .iter()
        .filter(|(k, _)| k == "footprint_type_mismatch")
        .map(|(_, u)| u.clone())
        .collect();
    kicad_mismatch.sort();

    assert_eq!(
        our_mismatch, kicad_mismatch,
        "ticad and KiCad disagree on footprint_type_mismatch: {kicad_out}"
    );

    let mut our_overlap: Vec<Vec<String>> = ours
        .iter()
        .filter(|v| v.kind == "overlapping_pads")
        .map(|v| {
            let mut u = v.item_uuids.clone();
            u.sort();
            u
        })
        .collect();
    our_overlap.sort();

    let mut kicad_shorts: Vec<Vec<String>> = kicad_viols
        .iter()
        .filter(|(k, _)| k == "shorting_items")
        .map(|(_, u)| u.clone())
        .collect();
    kicad_shorts.sort();

    assert_eq!(
        our_overlap, kicad_shorts,
        "overlapping_pads and KiCad shorting_items disagree on overlapping pads: {kicad_out}"
    );
}
