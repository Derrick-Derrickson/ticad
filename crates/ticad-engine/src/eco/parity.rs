//! Netlist parity computation (`plan_update` with neutral options -> `NetlistParity` for `ticad-drc`).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;

use ticad_core::Snapshot;
use ticad_drc::checks::parity::{
    AttributeMismatch, BoardComponentRef, DuplicateComponent, MissingComponent, NetlistDiff,
    NetlistParity, PadNetMismatch,
};
use ticad_project::Project;

use crate::eco::plan::{plan_update, ChangeKind, PlanOptions};
use crate::structure::{parse_netlist, NetComp, Netlist};
use crate::R;

/// Compute netlist parity differences between `snapshot` and `netlist` using `plan_update` with
/// neutral options (`PlanOptions::default()`).
///
/// Returns [`NetlistParity::NoNetlist`] when `netlist` is `None`.
pub fn compute_parity(snapshot: &Snapshot, netlist: Option<&Netlist>) -> R<NetlistParity> {
    let Some(nl) = netlist else {
        return Ok(NetlistParity::NoNetlist);
    };
    let eco = plan_update(snapshot, nl, &PlanOptions::default())?;
    let b = &snapshot.board;

    let mut fp_by_uuid: HashMap<&str, usize> = HashMap::new();
    let mut fp_by_ref: HashMap<&str, usize> = HashMap::new();
    let mut board_ref_indices: HashMap<&str, Vec<usize>> = HashMap::new();
    for (fi, f) in b.footprints.iter().enumerate() {
        fp_by_uuid.insert(f.uuid.as_str(), fi);
        if !f.reference.is_empty() {
            fp_by_ref.entry(f.reference.as_str()).or_insert(fi);
        }
        if !f.is_board_only() && !f.reference.is_empty() && !f.reference.starts_with('#') {
            board_ref_indices.entry(f.reference.as_str()).or_default().push(fi);
        }
    }

    let mut diff = NetlistDiff::default();

    for entry in &eco.dup_refs {
        let reference = entry.split(" (").next().unwrap_or(entry).to_owned();
        diff.duplicate_components.push(DuplicateComponent {
            reference,
            fp_idx: None,
            detail: format!("duplicate in netlist: {entry}"),
        });
    }

    let mut dup_board_refs: HashSet<&str> = HashSet::new();
    for (r, indices) in &board_ref_indices {
        if indices.len() > 1 {
            dup_board_refs.insert(*r);
            for &fi in &indices[1..] {
                diff.duplicate_components.push(DuplicateComponent {
                    reference: (*r).to_owned(),
                    fp_idx: Some(fi),
                    detail: format!("duplicate reference on board ({}x)", indices.len()),
                });
            }
        }
    }

    let nl_refs: HashSet<&str> = nl.comps.iter().map(|c| c.reference.as_str()).collect();
    for reference in &eco.extra {
        if dup_board_refs.contains(reference.as_str()) && nl_refs.contains(reference.as_str()) {
            continue;
        }
        if let Some(&fp_idx) = fp_by_ref.get(reference.as_str()) {
            diff.extra_components.push(BoardComponentRef {
                fp_idx,
                reference: reference.clone(),
            });
        }
    }

    for entry in &eco.not_found {
        if let Some(reference) = entry.strip_suffix(" (the netlist gives no footprint)") {
            diff.missing_components.push(MissingComponent {
                reference: reference.to_owned(),
                lib_id: String::new(),
                detail: "not on board".into(),
            });
        } else if let Some((head, _why)) = entry.split_once(": ")
            && let Some((lib_id, refs_str)) = head.split_once(" for ")
        {
            for r in refs_str.split_whitespace() {
                diff.missing_components.push(MissingComponent {
                    reference: r.to_owned(),
                    lib_id: lib_id.to_owned(),
                    detail: "not on board".into(),
                });
            }
        } else {
            diff.missing_components.push(MissingComponent {
                reference: entry.clone(),
                lib_id: String::new(),
                detail: "not on board".into(),
            });
        }
    }

    for change in &eco.changes {
        match &change.kind {
            ChangeKind::AddFootprint { reference, lib_id, .. } => {
                diff.missing_components.push(MissingComponent {
                    reference: reference.clone(),
                    lib_id: lib_id.clone(),
                    detail: "not on board".into(),
                });
            }
            ChangeKind::ChangeNet {
                uuid,
                reference,
                pad,
                old_net,
                new_net,
            } => {
                let Some(&fp_idx) = fp_by_uuid.get(uuid.as_str()) else {
                    continue;
                };
                let pad_idx = b.footprints[fp_idx].pads.iter().position(|p| p.number == *pad);
                diff.pad_net_mismatches.push(PadNetMismatch {
                    fp_idx,
                    pad_idx,
                    reference: reference.clone(),
                    pad: pad.clone(),
                    board_net: old_net.clone(),
                    netlist_net: new_net.clone(),
                });
            }
            ChangeKind::ChangeValue {
                uuid,
                reference,
                old_value,
                new_value,
            } => {
                if let Some(&fp_idx) = fp_by_uuid.get(uuid.as_str()) {
                    diff.attribute_mismatches.push(AttributeMismatch {
                        fp_idx,
                        reference: reference.clone(),
                        attribute: "Value".into(),
                        board_value: old_value.clone(),
                        netlist_value: new_value.clone(),
                    });
                }
            }
            ChangeKind::ChangeReference {
                uuid,
                old_ref,
                new_ref,
            } => {
                if let Some(&fp_idx) = fp_by_uuid.get(uuid.as_str()) {
                    diff.attribute_mismatches.push(AttributeMismatch {
                        fp_idx,
                        reference: old_ref.clone(),
                        attribute: "Reference".into(),
                        board_value: old_ref.clone(),
                        netlist_value: new_ref.clone(),
                    });
                }
            }
            ChangeKind::ChangeField {
                uuid,
                reference,
                name,
                old_value,
                new_value,
            } => {
                if let Some(&fp_idx) = fp_by_uuid.get(uuid.as_str()) {
                    diff.attribute_mismatches.push(AttributeMismatch {
                        fp_idx,
                        reference: reference.clone(),
                        attribute: name.clone(),
                        board_value: old_value.clone().unwrap_or_default(),
                        netlist_value: new_value.clone(),
                    });
                }
            }
            _ => {}
        }
    }

    for entry in &eco.pins_without_pad {
        if let Some((reference, pad)) = entry.split_once('.')
            && let Some(&fp_idx) = fp_by_ref.get(reference)
        {
            diff.pad_net_mismatches.push(PadNetMismatch {
                fp_idx,
                pad_idx: None,
                reference: reference.to_owned(),
                pad: pad.to_owned(),
                board_net: String::new(),
                netlist_net: "(pin missing on footprint)".into(),
            });
        }
    }

    for entry in &eco.fp_mismatch {
        if let Some((reference, rest)) = entry.split_once(" (netlist ")
            && let Some((nl_fp, board_part)) = rest.split_once(", board ")
            && let Some(board_fp) = board_part.strip_suffix(')')
            && let Some(&fp_idx) = fp_by_ref.get(reference)
        {
            diff.attribute_mismatches.push(AttributeMismatch {
                fp_idx,
                reference: reference.to_owned(),
                attribute: "Footprint".into(),
                board_value: board_fp.to_owned(),
                netlist_value: nl_fp.to_owned(),
            });
        }
    }

    diff.no_connect_pads = collect_no_connect_pads(b, nl);

    Ok(NetlistParity::Compared(diff))
}

/// Compute netlist parity against the project's last imported netlist (if any).
pub fn for_board_path(snapshot: &Snapshot, board_path: Option<&Path>) -> R<NetlistParity> {
    let last_nl = board_path
        .and_then(|bp| Project::open_lenient(bp).ok())
        .and_then(|proj| proj.last_netlist().ok().flatten());
    match last_nl {
        Some(text) => {
            let nl = parse_netlist(&text)?;
            compute_parity(snapshot, Some(&nl))
        }
        None => Ok(NetlistParity::NoNetlist),
    }
}

fn collect_no_connect_pads(b: &ticad_model::Board, nl: &Netlist) -> BTreeSet<(usize, usize)> {
    let by_ref: HashMap<&str, &NetComp> = nl.comps.iter().map(|c| (c.reference.as_str(), c)).collect();
    let by_path: HashMap<&str, &NetComp> = nl
        .comps
        .iter()
        .filter(|c| !c.symbol_path.is_empty())
        .map(|c| (c.symbol_path.as_str(), c))
        .collect();
    let mut out = BTreeSet::new();
    for (fi, f) in b.footprints.iter().enumerate() {
        let comp = (!f.symbol_path().is_empty())
            .then(|| by_path.get(f.symbol_path()).copied())
            .flatten()
            .or_else(|| by_ref.get(f.reference.as_str()).copied());
        let Some(c) = comp else {
            continue;
        };
        let Some(nc_pins) = nl.no_connect.get(&(c.lib.clone(), c.part.clone())) else {
            continue;
        };
        for (pi, p) in f.pads.iter().enumerate() {
            if nc_pins.contains(&p.number) {
                out.insert((fi, pi));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::structure::parse_netlist;
    use crate::Engine;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use ticad_drc::check::{Ctx, Registry};
    use ticad_drc::{DrcMode, DrcOptions, Severity};
    use ticad_geom::CopperIndex;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(prefix: &str) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("{prefix}-{}-{id}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    // REQ_RUL_150: batch DRC runs `invalid_outline` and `item_on_disabled_layer`, so the fixture
    // declares the layers its footprints use and includes a closed Edge.Cuts outline.
    const BOARD_PCB: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (34 "B.Paste" user)
    (35 "F.Paste" user)
    (37 "F.SilkS" user)
    (38 "B.Mask" user)
    (39 "F.Mask" user)
    (44 "Edge.Cuts" user)
    (49 "F.Fab" user)
  )
  (net 0 "")
  (net 1 "VCC")
  (net 2 "GND")
  (gr_rect (start 0 0) (end 60 50) (stroke (width 0.1)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (footprint "TestLib:R_0603"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000101")
    (at 10 10)
    (property "Reference" "R1" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000102"))
    (property "Value" "10k" (at 0 1.5 0) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000103"))
    (pad "1" smd rect (at -0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "VCC") (uuid "00000000-0000-0000-0000-000000000104"))
    (pad "2" smd rect (at 0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (net 2 "GND") (uuid "00000000-0000-0000-0000-000000000105"))
  )
  (footprint "MountingHole:MountingHole_3.2mm"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000201")
    (at 30 30)
    (attr board_only exclude_from_pos_files exclude_from_bom)
    (property "Reference" "H1" (at 0 -4 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000202"))
    (property "Value" "MountingHole" (at 0 2 0) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000203"))
    (pad "1" np_thru_hole circle (at 0 0) (size 3.2 3.2) (drill 3.2) (layers "*.Cu" "*.Mask") (uuid "00000000-0000-0000-0000-000000000204"))
  )
)
"#;

    const MATCHING_NETLIST: &str = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "10k") (footprint "TestLib:R_0603"))
  )
  (nets
    (net (code "1") (name "VCC") (node (ref "R1") (pin "1")))
    (net (code "2") (name "GND") (node (ref "R1") (pin "2")))
  )
)
"#;

    #[test]
    fn board_only_component_is_not_extra_and_matching_netlist_is_clean() {
        let dir = TempDir::new("ticad-parity-match");
        let pcb = dir.0.join("board.kicad_pcb");
        std::fs::write(&pcb, BOARD_PCB).unwrap();
        let mut eng = Engine::new();
        eng.open(&pcb).unwrap();
        let snap = eng.snapshot().unwrap();
        let nl = parse_netlist(MATCHING_NETLIST).unwrap();

        let parity = compute_parity(&snap, Some(&nl)).unwrap();
        assert_eq!(parity, NetlistParity::Compared(NetlistDiff::default()));
    }

    #[test]
    fn no_netlist_returns_no_netlist_and_reports_once_as_info() {
        let dir = TempDir::new("ticad-parity-none");
        let pcb = dir.0.join("board.kicad_pcb");
        std::fs::write(&pcb, BOARD_PCB).unwrap();
        let mut eng = Engine::new();
        eng.open(&pcb).unwrap();
        let snap = eng.snapshot().unwrap();

        let parity = for_board_path(&snap, Some(&pcb)).unwrap();
        assert_eq!(parity, NetlistParity::NoNetlist);

        let idx = CopperIndex::build(&snap.board);
        let opts = DrcOptions { mode: DrcMode::Batch, ..Default::default() };
        let v = Registry::default_checks().run(&Ctx::new(&snap.board, &idx, &opts).with_parity(Some(&parity)), None);
        let info: Vec<_> = v.iter().filter(|x| x.kind == "schematic_parity").collect();
        assert_eq!(info.len(), 1);
        assert_eq!(info[0].severity, Severity::Warning);
    }

    // req: REQ_RUL_112
    #[test]
    fn compute_parity_detects_missing_extra_duplicate_net_and_attribute_mismatches() {
        let dir = TempDir::new("ticad-parity-diff");
        let pcb = dir.0.join("board.kicad_pcb");
        let pcb_text = BOARD_PCB.replace(
            "</kicad_pcb>",
            "",
        );
        let pcb_with_extra_and_dup = format!(
            "{}\n{}\n",
            pcb_text.trim_end().trim_end_matches(')'),
            r#"  (footprint "TestLib:R_0603"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000301")
    (at 40 10)
    (property "Reference" "R1" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000302"))
    (property "Value" "10k" (at 0 1.5 0) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000303"))
    (pad "1" smd rect (at -0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "VCC") (uuid "00000000-0000-0000-0000-000000000304"))
    (pad "2" smd rect (at 0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (net 2 "GND") (uuid "00000000-0000-0000-0000-000000000305"))
  )
  (footprint "TestLib:C_0603"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000401")
    (at 50 10)
    (property "Reference" "C9" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000402"))
    (property "Value" "100n" (at 0 1.5 0) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000403"))
    (pad "1" smd rect (at -0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000404"))
  )
)"#
        );
        std::fs::write(&pcb, pcb_with_extra_and_dup).unwrap();
        let mut eng = Engine::new();
        eng.open(&pcb).unwrap();
        let snap = eng.snapshot().unwrap();

        let nl_text = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "4k7") (footprint "TestLib:R_0603"))
    (comp (ref "U1") (value "LM358") (footprint "Package_SO:SOIC-8"))
  )
  (nets
    (net (code "1") (name "GND") (node (ref "R1") (pin "1")))
    (net (code "2") (name "VCC") (node (ref "R1") (pin "2")))
  )
)
"#;
        let nl = parse_netlist(nl_text).unwrap();
        let NetlistParity::Compared(diff) = compute_parity(&snap, Some(&nl)).unwrap() else {
            panic!("expected Compared");
        };

        assert!(diff.missing_components.iter().any(|m| m.reference == "U1"), "{diff:?}");
        assert!(diff.extra_components.iter().any(|e| e.reference == "C9"), "{diff:?}");
        assert!(diff.duplicate_components.iter().any(|d| d.reference == "R1"), "{diff:?}");
        assert!(diff.pad_net_mismatches.iter().any(|p| p.reference == "R1" && p.pad == "1"), "{diff:?}");
        assert!(diff.attribute_mismatches.iter().any(|a| a.reference == "R1" && a.attribute == "Value"), "{diff:?}");
    }

    #[test]
    fn engine_drc_surfaces_no_netlist_notice_and_corrupt_netlist_error() {
        let dir = TempDir::new("ticad-parity-engine-notice");
        let pcb = dir.0.join("board.kicad_pcb");
        std::fs::write(&pcb, BOARD_PCB).unwrap();
        let mut eng = Engine::new();
        eng.open(&pcb).unwrap();

        let report = eng.drc(None, 50).unwrap();
        assert!(report.starts_with("DRC 0 violations"), "unexpected report: {report}");
        assert_eq!(report.matches("no netlist imported").count(), 1, "expected once-only notice in report: {report}");

        let reply = eng.drc_reply(None, 50);
        assert!(!reply.is_error, "{}", reply.text);
        assert!(reply.text.starts_with("DRC 0 violations"), "{}", reply.text);
        assert!(
            reply.warning.as_deref().unwrap_or("").contains("no netlist imported"),
            "expected no-netlist notice in reply.warning: {:?}",
            reply.warning
        );

        let proj = Project::open_lenient(&pcb).unwrap();
        proj.save_last_netlist("(not a valid netlist").unwrap();
        let err_report = eng.drc(None, 50).unwrap();
        assert!(
            err_report.contains("failed to check stored netlist"),
            "expected stored netlist error in report: {err_report}"
        );
        assert!(
            !err_report.contains("no netlist imported"),
            "corrupt netlist must not look like no netlist: {err_report}"
        );
        let err_reply = eng.drc_reply(None, 50);
        assert!(
            err_reply.warning.as_deref().unwrap_or("").contains("failed to check stored netlist"),
            "expected stored netlist error in reply.warning: {:?}",
            err_reply.warning
        );
    }

    // req: REQ_RUL_112, REQ_BRD_212
    #[test]
    fn req_rul_112_req_brd_212_engine_drc_with_stored_netlist_reports_mismatches_and_clean_when_matching() {
        let dir = TempDir::new("ticad-parity-engine-e2e");
        let pcb = dir.0.join("board.kicad_pcb");
        let pcb_with_extra = format!(
            "{}\n{}\n",
            BOARD_PCB.trim_end().trim_end_matches(')'),
            r#"  (footprint "TestLib:C_0603"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000401")
    (at 50 10)
    (property "Reference" "C9" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000402"))
    (property "Value" "100n" (at 0 1.5 0) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000403"))
    (pad "1" smd rect (at -0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000404"))
  )
)"#
        );
        std::fs::write(&pcb, pcb_with_extra).unwrap();
        let proj = Project::open_lenient(&pcb).unwrap();
        let nl_mismatch = r#"(export (version "E")
  (components
    (comp (ref "R1") (value "4k7") (footprint "TestLib:R_0603"))
    (comp (ref "U1") (value "LM358") (footprint "Package_SO:SOIC-8"))
  )
  (nets
    (net (code "1") (name "GND") (node (ref "R1") (pin "1")))
    (net (code "2") (name "VCC") (node (ref "R1") (pin "2")))
  )
)
"#;
        proj.save_last_netlist(nl_mismatch).unwrap();

        let mut eng = Engine::new();
        eng.open(&pcb).unwrap();
        let report = eng.drc(None, 100).unwrap();
        for kind in [
            "missing_footprint",
            "extra_footprint",
            "net_conflict",
            "schematic_parity",
            "footprint_net",
        ] {
            assert!(report.contains(kind), "expected {kind} in engine DRC report:\n{report}");
        }

        // Clean matching board (with an MP1 shield pad that has no net, which must be exempted).
        let dir_clean = TempDir::new("ticad-parity-engine-clean");
        let pcb_clean = dir_clean.0.join("board.kicad_pcb");
        let board_with_mp = BOARD_PCB.replace(
            r#"(pad "2" smd rect (at 0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (net 2 "GND") (uuid "00000000-0000-0000-0000-000000000105"))"#,
            "(pad \"2\" smd rect (at 0.8 0) (size 0.9 0.95) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\") (net 2 \"GND\") (uuid \"00000000-0000-0000-0000-000000000105\"))\n    (pad \"MP1\" smd rect (at 0 1.2) (size 0.5 0.5) (layers \"F.Cu\" \"F.Paste\" \"F.Mask\") (uuid \"00000000-0000-0000-0000-000000000106\"))",
        );
        std::fs::write(&pcb_clean, board_with_mp).unwrap();
        let proj_clean = Project::open_lenient(&pcb_clean).unwrap();
        proj_clean.save_last_netlist(MATCHING_NETLIST).unwrap();

        let mut eng_clean = Engine::new();
        eng_clean.open(&pcb_clean).unwrap();
        let clean_report = eng_clean.drc(None, 100).unwrap();
        assert!(clean_report.starts_with("DRC 0 violations"), "expected clean DRC:\n{clean_report}");
        assert!(!clean_report.contains("no netlist imported"), "{clean_report}");
        for kind in [
            "missing_footprint",
            "extra_footprint",
            "duplicate_footprint",
            "net_conflict",
            "schematic_parity",
            "footprint_net",
        ] {
            assert!(!clean_report.contains(kind), "unexpected {kind} in clean DRC:\n{clean_report}");
        }
        let clean_reply = eng_clean.drc_reply(None, 100);
        assert_eq!(clean_reply.warning, None, "expected no warning on clean matching board");
    }
}

