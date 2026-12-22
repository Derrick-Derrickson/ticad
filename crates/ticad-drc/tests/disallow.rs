//! T2.501: Disallow rules, keep-out rule areas, and keep-in areas (REQ_RUL_016).

use std::path::PathBuf;
use std::process::Command;

use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::Board;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let mut dir = std::env::temp_dir();
        let pid = std::process::id();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        dir.push(format!("ticad_disallow_{prefix}_{pid}_{nanos}"));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn load_board_str(pcb: &str, dru: &str) -> Board {
    let guard = TempDirGuard::new("board");
    let pcb_path = guard.0.join("fixture.kicad_pcb");
    std::fs::write(&pcb_path, pcb).unwrap();
    if !dru.is_empty() {
        let dru_path = guard.0.join("fixture.kicad_dru");
        std::fs::write(&dru_path, dru).unwrap();
    }
    ticad_model::load(&pcb_path).unwrap().0
}

fn run_drc(b: &Board) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    ticad_drc::run(b, &idx, &DrcOptions::default())
}

/// What KiCad reports as `items_not_allowed`: ticad's own check, plus the footprint keep-out and
/// placement keep-in findings of the placement checks (REQ_BRD_209), which report them once.
fn disallow_viols(b: &Board) -> Vec<Violation> {
    run_drc(b)
        .into_iter()
        .filter(|v| matches!(v.kind, "items_not_allowed" | "component_in_keepout" | "component_outside_keepin"))
        .collect()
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
                if depth == 1 {
                    if let Some(s) = obj_start.take() {
                        let obj = &body[s..=i];
                        let kind = extract_json_str(obj, "\"type\"").unwrap_or_default();
                        let mut uuids = extract_item_uuids(obj);
                        uuids.sort();
                        out.push((kind, uuids));
                    }
                } else if depth == 0 {
                    break;
                }
            }
            ']' if depth == 1 => break,
            _ => {}
        }
    }
    out
}

fn extract_json_str(s: &str, key: &str) -> Option<String> {
    let k = s.find(key)?;
    let rest = &s[k + key.len()..];
    let colon = rest.find(':')?;
    let after = rest[colon + 1..].trim_start();
    let after = after.strip_prefix('"')?;
    let end = after.find('"')?;
    Some(after[..end].to_owned())
}

fn extract_item_uuids(obj: &str) -> Vec<String> {
    let Some(k) = obj.find("\"items\"") else {
        return Vec::new();
    };
    let rest = &obj[k + "\"items\"".len()..];
    let Some(open) = rest.find('[') else {
        return Vec::new();
    };
    let mut uuids = Vec::new();
    let mut scan = &rest[open + 1..];
    let mut depth = 1i32;
    let mut pos = 0usize;
    for (i, ch) in scan.char_indices() {
        match ch {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    pos = i;
                    break;
                }
            }
            _ => {}
        }
    }
    scan = &scan[..pos];
    while let Some(u) = extract_json_str(scan, "\"uuid\"") {
        uuids.push(u);
        let idx = scan.find("\"uuid\"").unwrap() + "\"uuid\"".len();
        scan = &scan[idx..];
    }
    uuids
}

// req: REQ_RUL_016
#[test]
fn req_rul_016_each_of_eight_object_kinds_flagged_in_forbidding_area_on_its_layer_only() {
    // Keepout area on F.Cu forbidding tracks, vias, pads, copperpour, footprints,
    // plus disallow rules on F.Cu insideArea('KO_FCU') for text, graphic, hole.
    // Every kind has an F.Cu item inside KO_FCU (must be flagged) and a B.Cu
    // item at the same XY (must NOT be flagged).
    let pcb = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (1 "In1.Cu" signal)
    (2 "In2.Cu" signal)
    (31 "B.Cu" signal)
    (37 "F.SilkS" user "F.Silkscreen")
    (39 "F.CrtYd" user "F.Courtyard")
    (38 "B.CrtYd" user "B.Courtyard")
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "SIG")
  (gr_rect (start -50 -50) (end 50 50) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  (zone (net 0) (net_name "") (layer "F.Cu") (name "KO_FCU") (uuid "00000000-0000-0000-0000-000000000010")
    (keepout (tracks not_allowed) (vias not_allowed) (pads not_allowed) (copperpour not_allowed) (footprints not_allowed))
    (polygon (pts (xy -20 -20) (xy 20 -20) (xy 20 20) (xy -20 20)))
  )
  ;; Area that allows pads/vias so only the `disallow hole` rule can flag holes inside it.
  (zone (net 0) (net_name "") (layer "F.Cu") (name "KO_HOLE") (uuid "00000000-0000-0000-0000-000000000015")
    (keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed))
    (polygon (pts (xy 25 -5) (xy 35 -5) (xy 35 15) (xy 25 15)))
  )

  ;; 1. Track on F.Cu (flagged) and B.Cu (not flagged)
  (segment (start -5 -10) (end 5 -10) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000101"))
  (segment (start -5 -10) (end 5 -10) (width 0.25) (layer "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000102"))

  ;; 2. Via on F.Cu..In1.Cu (flagged) and In2.Cu..B.Cu (not flagged)
  (via (at 0 -5) (size 0.6) (drill 0.3) (layers "F.Cu" "In1.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000201"))
  (via (at 2 -5) (size 0.6) (drill 0.3) (layers "In2.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000202"))

  ;; 3 & 8. Footprint + Pad on F.Cu (both flagged) and B.Cu (neither flagged)
  (footprint "R_0603" (layer "F.Cu") (at -5 0) (uuid "00000000-0000-0000-0000-000000000301")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "SIG") (uuid "00000000-0000-0000-0000-000000000302"))
    (fp_rect (start -1 -1) (end 1 1) (stroke (width 0.05) (type solid)) (layer "F.CrtYd") (uuid "00000000-0000-0000-0000-000000000303"))
  )
  (footprint "R_0603" (layer "B.Cu") (at 5 0) (uuid "00000000-0000-0000-0000-000000000304")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "B.Cu") (net 1 "SIG") (uuid "00000000-0000-0000-0000-000000000305"))
    (fp_rect (start -1 -1) (end 1 1) (stroke (width 0.05) (type solid)) (layer "B.CrtYd") (uuid "00000000-0000-0000-0000-000000000306"))
  )

  ;; 4. Zone on F.Cu (flagged) and B.Cu (not flagged)
  (zone (net 1) (net_name "SIG") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000401")
    (polygon (pts (xy -2 4) (xy 2 4) (xy 2 8) (xy -2 8)))
    (filled_polygon (layer "F.Cu") (pts (xy -2 4) (xy 2 4) (xy 2 8) (xy -2 8)))
  )
  (zone (net 1) (net_name "SIG") (layer "B.Cu") (uuid "00000000-0000-0000-0000-000000000402")
    (polygon (pts (xy -2 4) (xy 2 4) (xy 2 8) (xy -2 8)))
    (filled_polygon (layer "B.Cu") (pts (xy -2 4) (xy 2 4) (xy 2 8) (xy -2 8)))
  )

  ;; 5. Text on F.Cu (flagged) and B.Cu (not flagged)
  (gr_text "NOPE" (at 0 10) (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000501"))
  (gr_text "OK" (at 0 10) (layer "B.Cu") (uuid "00000000-0000-0000-0000-000000000502"))

  ;; 6. Graphic on F.Cu (flagged) and B.Cu (not flagged)
  (gr_line (start -5 12) (end 5 12) (stroke (width 0.2) (type solid)) (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000601"))
  (gr_line (start -5 12) (end 5 12) (stroke (width 0.2) (type solid)) (layer "B.Cu") (uuid "00000000-0000-0000-0000-000000000602"))

  ;; 7. Hole: NPTH pad and via drill inside KO_HOLE (allows pads/vias, only `disallow hole` flags them)
  ;;    vs NPTH pad outside KO_HOLE on F.Cu.
  (footprint "MH" (layer "F.Cu") (at 30 5) (uuid "00000000-0000-0000-0000-000000000701")
    (pad "" np_thru_hole circle (at 0 0) (size 2 2) (drill 1.5) (layers "*.Cu" "*.Mask") (uuid "00000000-0000-0000-0000-000000000702"))
  )
  (via (at 28 5) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000705"))
  (footprint "MH_OUT" (layer "F.Cu") (at 35 35) (uuid "00000000-0000-0000-0000-000000000703")
    (pad "" np_thru_hole circle (at 0 0) (size 2 2) (drill 1.5) (layers "*.Cu" "*.Mask") (uuid "00000000-0000-0000-0000-000000000704"))
  )
)
"#;

    let dru = r#"(version 1)
(rule "no_text_in_ko"
  (layer F.Cu)
  (condition "A.insideArea('KO_FCU')")
  (constraint disallow text))
(rule "no_graphic_in_ko"
  (layer F.Cu)
  (condition "A.insideArea('KO_FCU')")
  (constraint disallow graphic))
(rule "no_hole_in_ko"
  (layer F.Cu)
  (condition "A.insideArea('KO_HOLE')")
  (constraint disallow hole))
"#;

    let board = load_board_str(pcb, dru);
    let viols = disallow_viols(&board);
    let flagged_uuids: Vec<&str> = viols
        .iter()
        .flat_map(|v| v.item_uuids.iter().map(String::as_str))
        .collect();

    // All 8 F.Cu items inside KO_FCU must be flagged:
    for (kind, uuid) in [
        ("track", "00000000-0000-0000-0000-000000000101"),
        ("via", "00000000-0000-0000-0000-000000000201"),
        ("footprint", "00000000-0000-0000-0000-000000000301"),
        ("pad", "00000000-0000-0000-0000-000000000302"),
        ("zone", "00000000-0000-0000-0000-000000000401"),
        ("text", "00000000-0000-0000-0000-000000000501"),
        ("graphic", "00000000-0000-0000-0000-000000000601"),
        ("hole (npth pad)", "00000000-0000-0000-0000-000000000702"),
        ("hole (via drill)", "00000000-0000-0000-0000-000000000705"),
    ] {
        assert!(
            flagged_uuids.contains(&uuid),
            "expected {kind} ({uuid}) on F.Cu to be flagged; got {flagged_uuids:?}"
        );
    }

    for (kind, uuid) in [
        ("hole (npth pad)", "00000000-0000-0000-0000-000000000702"),
        ("hole (via drill)", "00000000-0000-0000-0000-000000000705"),
    ] {
        assert!(
            viols.iter().any(|v| v.rule == "no_hole_in_ko" && v.item_uuids.iter().any(|u| u == uuid)),
            "expected {kind} ({uuid}) to be flagged specifically by rule 'no_hole_in_ko'; got {viols:?}"
        );
    }

    // None of the B.Cu / outside items may be flagged:
    for (kind, uuid) in [
        ("track on B.Cu", "00000000-0000-0000-0000-000000000102"),
        ("via on In2.Cu..B.Cu", "00000000-0000-0000-0000-000000000202"),
        ("footprint on B.Cu", "00000000-0000-0000-0000-000000000304"),
        ("pad on B.Cu", "00000000-0000-0000-0000-000000000305"),
        ("zone on B.Cu", "00000000-0000-0000-0000-000000000402"),
        ("text on B.Cu", "00000000-0000-0000-0000-000000000502"),
        ("graphic on B.Cu", "00000000-0000-0000-0000-000000000602"),
        ("hole outside KO_FCU", "00000000-0000-0000-0000-000000000704"),
    ] {
        assert!(
            !flagged_uuids.contains(&uuid),
            "unexpected violation for {kind} ({uuid}); got {flagged_uuids:?}"
        );
    }
}

#[test]
fn kicad_agrees_on_disallow_and_keepout_fixtures() {
    if Command::new("kicad-cli").arg("--version").output().is_err() {
        panic!("kicad-cli not found in PATH");
    }

    let pcb = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (39 "F.CrtYd" user "F.Courtyard")
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "SIG")
  (gr_rect (start -50 -50) (end 50 50) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  (zone (net 0) (net_name "") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000010")
    (keepout (tracks not_allowed) (vias not_allowed) (pads not_allowed) (copperpour allowed) (footprints not_allowed))
    (polygon (pts (xy -10 -10) (xy 10 -10) (xy 10 10) (xy -10 10)))
  )

  (segment (start -5 0) (end 5 0) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000101"))
  (via (at 0 3) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000102"))
  (gr_text "HELLO" (at 0 -5) (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000103"))
  (gr_line (start -5 5) (end 5 5) (stroke (width 0.2) (type solid)) (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000104"))

  (footprint "R_0603" (layer "F.Cu") (at 2 2) (uuid "00000000-0000-0000-0000-000000000200")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "SIG") (uuid "00000000-0000-0000-0000-000000000201"))
    (fp_rect (start -1 -1) (end 1 1) (stroke (width 0.05) (type solid)) (layer "F.CrtYd") (uuid "00000000-0000-0000-0000-000000000202"))
  )

  (zone (net 1) (net_name "SIG") (layer "B.Cu") (uuid "00000000-0000-0000-0000-000000000301")
    (polygon (pts (xy 20 20) (xy 30 20) (xy 30 30) (xy 20 30)))
    (filled_polygon (layer "B.Cu") (pts (xy 20 20) (xy 30 20) (xy 30 30) (xy 20 30)))
  )
)
"#;

    let dru = r#"(version 1)
(rule "disallow_text_fcu"
  (layer F.Cu)
  (constraint disallow text))
(rule "disallow_graphic_fcu"
  (layer F.Cu)
  (constraint disallow graphic))
(rule "disallow_zone_bcu"
  (layer B.Cu)
  (constraint disallow zone))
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

    let mut ours: Vec<(String, Vec<String>)> = disallow_viols(&board)
        .iter()
        .map(|v| {
            let mut u = v.item_uuids.clone();
            u.sort();
            ("items_not_allowed".to_owned(), u)
        })
        .collect();
    ours.sort();

    let mut kicad_viols: Vec<(String, Vec<String>)> = parse_kicad_violations(&kicad_out)
        .into_iter()
        .filter(|(k, _)| k == "items_not_allowed")
        .collect();
    kicad_viols.sort();

    assert_eq!(kicad_viols, ours, "kicad-cli violations disagree with ticad: {kicad_out}");
}

// req: REQ_RUL_016
#[test]
fn track_outside_routing_keep_in_and_footprint_outside_placement_keep_in_flagged() {
    let pcb = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (39 "F.CrtYd" user "F.Courtyard")
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "SIG")
  (gr_rect (start -50 -50) (end 50 50) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  ;; Routing keep-in on F.Cu: [0, 0] to [20, 20]
  (zone (net 0) (net_name "") (layer "F.Cu") (name "ROUTE_IN") (uuid "00000000-0000-0000-0000-000000000011")
    (keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed))
    (polygon (pts (xy 0 0) (xy 20 0) (xy 20 20) (xy 0 20)))
  )

  ;; Placement keep-in on F.Cu: [0, 0] to [20, 20]
  (zone (net 0) (net_name "") (layer "F.Cu") (name "PLACE_IN") (uuid "00000000-0000-0000-0000-000000000012")
    (keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed))
    (polygon (pts (xy 0 0) (xy 20 0) (xy 20 20) (xy 0 20)))
  )

  ;; Track inside F.Cu routing keep-in (allowed)
  (segment (start 2 2) (end 10 2) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000101"))
  ;; Track outside F.Cu routing keep-in (flagged)
  (segment (start 25 2) (end 30 2) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000102"))
  ;; Track on B.Cu outside F.Cu routing keep-in (allowed - keep-in is F.Cu only)
  (segment (start 25 2) (end 30 2) (width 0.25) (layer "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000103"))

  ;; Via outside F.Cu routing keep-in (flagged)
  (via (at 25 5) (size 0.6) (drill 0.3) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000104"))

  ;; Footprint WITH courtyard inside placement keep-in (allowed)
  (footprint "R1" (layer "F.Cu") (at 5 5) (uuid "00000000-0000-0000-0000-000000000201")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "SIG") (uuid "00000000-0000-0000-0000-000000000202"))
    (fp_rect (start -1 -1) (end 1 1) (stroke (width 0.05) (type solid)) (layer "F.CrtYd") (uuid "00000000-0000-0000-0000-000000000203"))
  )

  ;; Footprint WITH courtyard straddling/outside placement keep-in (flagged, says courtyard)
  (footprint "R2" (layer "F.Cu") (at 20 10) (uuid "00000000-0000-0000-0000-000000000204")
    (pad "1" smd rect (at -2 0) (size 1 1) (layers "F.Cu") (net 1 "SIG") (uuid "00000000-0000-0000-0000-000000000205"))
    (fp_rect (start -3 -1) (end 1 1) (stroke (width 0.05) (type solid)) (layer "F.CrtYd") (uuid "00000000-0000-0000-0000-000000000206"))
  )

  ;; Footprint WITHOUT courtyard outside placement keep-in (flagged, says pads' bounds)
  (footprint "R3" (layer "F.Cu") (at 25 15) (uuid "00000000-0000-0000-0000-000000000207")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "SIG") (uuid "00000000-0000-0000-0000-000000000208"))
  )
)
"#;

    let mut board = load_board_str(pcb, "");
    // Mark the two zones as Routing and Placement keep-in areas:
    for z in board.zones.iter_mut() {
        if z.uuid == "00000000-0000-0000-0000-000000000011" {
            z.keepout.as_mut().unwrap().keep_in = Some(ticad_model::area::KeepIn::Routing);
        } else if z.uuid == "00000000-0000-0000-0000-000000000012" {
            z.keepout.as_mut().unwrap().keep_in = Some(ticad_model::area::KeepIn::Placement);
        }
    }

    let viols = disallow_viols(&board);
    let has_uuid = |u: &str| viols.iter().any(|v| v.item_uuids.iter().any(|x| x == u));

    assert!(!has_uuid("00000000-0000-0000-0000-000000000101"), "inside F.Cu track should pass");
    assert!(has_uuid("00000000-0000-0000-0000-000000000102"), "outside F.Cu track should be flagged");
    assert!(!has_uuid("00000000-0000-0000-0000-000000000103"), "B.Cu track should not be affected by F.Cu keep-in");
    assert!(has_uuid("00000000-0000-0000-0000-000000000104"), "outside via on F.Cu should be flagged");
    assert!(!has_uuid("00000000-0000-0000-0000-000000000201"), "inside footprint should pass");

    let r2_viol = viols
        .iter()
        .find(|v| v.item_uuids.iter().any(|x| x == "00000000-0000-0000-0000-000000000204"))
        .expect("R2 (courtyard straddling keep-in) must be flagged");
    assert!(
        r2_viol.rule.contains("courtyard"),
        "expected courtyard in rule message, got: {}",
        r2_viol.rule
    );

    let r3_viol = viols
        .iter()
        .find(|v| v.item_uuids.iter().any(|x| x == "00000000-0000-0000-0000-000000000207"))
        .expect("R3 (no courtyard, pad outside keep-in) must be flagged");
    assert!(
        r3_viol.rule.contains("pads' bounds") || r3_viol.rule.contains("pad bounds"),
        "expected pads' bounds in rule message, got: {}",
        r3_viol.rule
    );
}

#[test]
fn footprint_own_keepout_ignored_and_footprint_subject_matches_type() {
    let pcb = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (39 "F.CrtYd" user "F.Courtyard")
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "SIG")
  (gr_rect (start -50 -50) (end 50 50) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  ;; Footprint with its own keep-out forbidding footprints and pads: must NOT flag itself or its pads.
  (footprint "ANTENNA_MOD" (layer "F.Cu") (at 0 0) (uuid "00000000-0000-0000-0000-000000000801")
    (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "SIG") (uuid "00000000-0000-0000-0000-000000000802"))
    (fp_rect (start -2 -2) (end 2 2) (stroke (width 0.05) (type solid)) (layer "F.CrtYd") (uuid "00000000-0000-0000-0000-000000000803"))
    (zone (net 0) (net_name "") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000804")
      (keepout (tracks allowed) (vias allowed) (pads not_allowed) (copperpour allowed) (footprints not_allowed))
      (polygon (pts (xy -3 -3) (xy 3 -3) (xy 3 3) (xy -3 3)))
    )
  )

  ;; Empty footprint (no pads, no graphics) targeted by A.Type == 'Footprint' && A.Footprint == 'FIDUCIAL'
  (footprint "FIDUCIAL" (layer "F.Cu") (at 20 20) (uuid "00000000-0000-0000-0000-000000000810"))

  ;; Unnamed keep-out area on F.Cu: violation message must include its UUID.
  (zone (net 0) (net_name "") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000820")
    (keepout (tracks not_allowed) (vias allowed) (pads allowed) (copperpour allowed) (footprints allowed))
    (polygon (pts (xy 30 30) (xy 40 30) (xy 40 40) (xy 30 40)))
  )
  (segment (start 32 35) (end 38 35) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000821"))
)
"#;

    let dru = r#"(version 1)
(rule "no_fiducial"
  (condition "A.Type == 'Footprint' && A.Footprint == 'FIDUCIAL'")
  (constraint disallow footprint))
"#;

    let board = load_board_str(pcb, dru);
    let viols = disallow_viols(&board);

    assert!(
        !viols.iter().any(|v| v.item_uuids.iter().any(|u| u == "00000000-0000-0000-0000-000000000801" || u == "00000000-0000-0000-0000-000000000802")),
        "footprint's own keep-out must not flag itself or its pads: {viols:?}"
    );
    assert!(
        viols.iter().any(|v| v.rule.starts_with("no_fiducial") && v.item_uuids.iter().any(|u| u == "00000000-0000-0000-0000-000000000810")),
        "expected A.Type == 'Footprint' rule to match FIDUCIAL: {viols:?}"
    );
    assert!(
        viols.iter().any(|v| v.rule.contains("00000000-0000-0000-0000-000000000820") && v.item_uuids.iter().any(|u| u == "00000000-0000-0000-0000-000000000821")),
        "expected unnamed keep-out area uuid in violation message: {viols:?}"
    );
}
