//! T2.522: End-to-end library footprint mismatch (REQ_RUL_113) and missing library footprint
//! (REQ_RUL_114) checks through `Engine::drc` and real `.pretty` library directories.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ticad_core::ops::{flip_footprint_in_place, place_footprint_in_place, FlipAxis};
use ticad_drc::checks::library::LibraryFootprintStatus;
use ticad_engine::library_compare::compare_board;
use ticad_engine::structure::FootprintLibs;
use ticad_engine::Engine;
use ticad_model::{Board, LayerId, Point};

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

const LIB_R_0603: &str = r#"(footprint "R_0603"
  (layer "F.Cu")
  (uuid "00000000-0000-0000-0000-000000000001")
  (attr smd)
  (property "Reference" "R**" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000002"))
  (property "Value" "R_0603" (at 0 1.5 0) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000003"))
  (fp_line (start -1.5 -0.7) (end 1.5 -0.7) (stroke (width 0.12) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000004"))
  (pad "1" smd rect (at -0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000005"))
  (pad "2" smd rect (at 0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000006"))
)
"#;

// req: REQ_RUL_113
#[test]
fn req_rul_113_footprint_differing_from_library_source_flagged_with_first_difference() {
    let dir = TempDir::new("ticad-req-rul-113");
    let pretty = dir.0.join("TestLib.pretty");
    std::fs::create_dir_all(&pretty).unwrap();
    std::fs::write(pretty.join("R_0603.kicad_mod"), LIB_R_0603).unwrap();

    let pcb = dir.0.join("board.kicad_pcb");
    std::fs::write(
        &pcb,
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (33 "F.Paste" user) (37 "F.SilkS" user) (39 "F.Mask" user) (44 "Edge.Cuts" user))
  (net 0 "")
  (gr_rect (start 0 0) (end 100 100) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (net 1 "VCC")
  (footprint "TestLib:R_0603"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000101")
    (at 20 20 90)
    (attr smd)
    (property "Reference" "R1" (at 0 -1.5 90) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000102"))
    (property "Value" "10k" (at 0 1.5 90) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000103"))
    (fp_line (start -1.5 -0.7) (end 1.5 -0.7) (stroke (width 0.12) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000104"))
    (pad "1" smd rect (at -0.8 0 90) (size 1.4 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "VCC") (uuid "00000000-0000-0000-0000-000000000105"))
    (pad "2" smd rect (at 0.8 0 90) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000106"))
  )
  (footprint "TestLib:R_0603"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000201")
    (at 40 20)
    (attr smd)
    (property "Reference" "R2" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000202"))
    (property "Value" "10k" (at 0 1.5 0) (layer "F.Fab") (uuid "00000000-0000-0000-0000-000000000203"))
    (fp_line (start -1.5 -0.7) (end 1.5 -0.7) (stroke (width 0.12) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000204"))
    (pad "1" smd rect (at -0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000205"))
    (pad "2" smd rect (at 0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000206"))
  )
)"#,
    )
    .unwrap();

    let mut eng = Engine::new();
    eng.open(&pcb).unwrap();
    let report = eng.drc(None, 50).unwrap();
    assert!(
        report.contains("\"lib_footprint_mismatch\": 1"),
        "expected 1 lib_footprint_mismatch in batch DRC report:\n{report}"
    );
    assert!(report.contains("R1"), "expected R1 flagged:\n{report}");
    assert!(
        !report.contains("lib_footprint_issues"),
        "did not expect missing-library issues:\n{report}"
    );
}

// req: REQ_RUL_114
#[test]
fn req_rul_114_footprint_whose_library_source_is_missing_flagged() {
    let dir = TempDir::new("ticad-req-rul-114");
    let pretty = dir.0.join("TestLib.pretty");
    std::fs::create_dir_all(&pretty).unwrap();
    std::fs::write(pretty.join("R_0603.kicad_mod"), LIB_R_0603).unwrap();

    let pcb = dir.0.join("board.kicad_pcb");
    std::fs::write(
        &pcb,
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (33 "F.Paste" user) (37 "F.SilkS" user) (39 "F.Mask" user) (44 "Edge.Cuts" user))
  (net 0 "")
  (gr_rect (start 0 0) (end 100 100) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (footprint "TestLib:R_0603"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000101")
    (at 20 20)
    (attr smd)
    (fp_line (start -1.5 -0.7) (end 1.5 -0.7) (stroke (width 0.12) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000104"))
    (pad "1" smd rect (at -0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000105"))
    (pad "2" smd rect (at 0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000106"))
  )
  (footprint "TestLib:MissingPart"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000201")
    (at 40 20)
    (property "Reference" "U1" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000202"))
  )
)"#,
    )
    .unwrap();

    let mut eng = Engine::new();
    eng.open(&pcb).unwrap();
    let report = eng.drc(None, 50).unwrap();
    assert!(
        report.starts_with("DRC 0 violations"),
        "missing library footprint must stay out of violation count:\n{report}"
    );
    assert!(
        report.contains("lib_footprint_issues: 1 footprint(s) whose library footprint is not found"),
        "expected grouped lib_footprint_issues summary in batch DRC report:\n{report}"
    );
    assert!(report.contains("TestLib:MissingPart: U1"), "expected U1 flagged:\n{report}");
}

fn serialize_footprint(
    orig_tree: &ticad_sexpr::Sexpr,
    orig_board: &Board,
    fp_idx: usize,
    lib_fp: &ticad_model::footprint::Footprint,
) -> String {
    let mut b = orig_board.clone();
    b.footprints[fp_idx] = lib_fp.clone();
    let root = ticad_core::save::update_tree(orig_tree, orig_board, &b);
    let mut fp_node = root
        .as_list()
        .unwrap()
        .iter()
        .filter(|c| c.is("footprint"))
        .nth(fp_idx)
        .expect("serialized footprint node")
        .clone();
    if let Some(children) = fp_node.as_list_mut() {
        let mut pad_idx = 0usize;
        for child in children.iter_mut() {
            if !child.is("pad") {
                continue;
            }
            if let Some(p) = lib_fp.pads.get(pad_idx)
                && matches!(p.shape, ticad_model::PadShape::Custom { .. })
                && let Some(prims_node) = ticad_model::padshape::shape_nodes(p)
                    .into_iter()
                    .find(|n| n.is("primitives"))
                && let Some(pad_list) = child.as_list_mut()
            {
                if let Some(existing) = pad_list.iter_mut().find(|n| n.is("primitives")) {
                    *existing = prims_node;
                } else {
                    pad_list.push(prims_node);
                }
            }
            pad_idx += 1;
        }
    }
    ticad_sexpr::to_compact(&fp_node)
}

#[test]
fn unmodified_corpus_footprints_not_flagged() {
    let corpus_boards = [
        "corpus/boards/interf_u/interf_u.kicad_pcb",
        "corpus/boards/pic_programmer/pic_programmer.kicad_pcb",
    ];

    for rel in corpus_boards {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(rel);
        let raw = std::fs::read_to_string(&src).unwrap();
        let orig_tree = ticad_sexpr::parse(&raw).unwrap();
        let (orig_board, _) = ticad_model::load(&src).unwrap();
        let mut board = orig_board.clone();
        let dir = TempDir::new("ticad-corpus-lib-check");
        let pretty = dir.0.join("CorpusLib.pretty");
        std::fs::create_dir_all(&pretty).unwrap();
        let mut written = HashSet::new();

        for (idx, fp) in board.footprints.iter_mut().enumerate() {
            if fp.lib_id.is_empty() {
                continue;
            }
            let unique_name = format!("fp_{idx}");
            let lib_id = format!("CorpusLib:{unique_name}");
            fp.lib_id = lib_id;

            let mut lib_fp = fp.clone();
            place_footprint_in_place(&mut lib_fp, Point::ZERO, 0.0);
            if lib_fp.layer == LayerId::B_CU {
                flip_footprint_in_place(&mut lib_fp, FlipAxis::TopBottom, &board.layer_pairs);
            }
            if written.insert(unique_name.clone()) {
                let mod_text = serialize_footprint(&orig_tree, &orig_board, idx, &lib_fp);
                std::fs::write(pretty.join(format!("{unique_name}.kicad_mod")), mod_text).unwrap();
            }
        }

        let updated_tree = ticad_core::save::update_tree(&orig_tree, &orig_board, &board);
        let pcb_copy = dir.0.join("board.kicad_pcb");
        std::fs::write(&pcb_copy, ticad_sexpr::to_compact(&updated_tree)).unwrap();

        let libs = FootprintLibs::new(&[], Some(&pcb_copy));
        let cmp = compare_board(&board, &libs);
        for (idx, status) in cmp.statuses.iter().enumerate() {
            assert_eq!(
                status,
                &LibraryFootprintStatus::Match,
                "{rel} footprint {idx} ({}) was flagged: {status:?}",
                board.footprints[idx].reference
            );
        }

        let mut eng = Engine::new();
        eng.open(&pcb_copy).unwrap();
        let report = eng.drc(None, 50).unwrap();
        assert!(
            !report.contains("lib_footprint_mismatch") && !report.contains("lib_footprint_issues"),
            "{rel} unexpected library violations in batch DRC:\n{report}"
        );
    }
}

#[test]
fn pre_existing_lib_footprint_mismatch_reported_as_pre_existing_not_new() {
    let dir = TempDir::new("ticad-lib-mismatch-baseline");
    let pretty = dir.0.join("TestLib.pretty");
    std::fs::create_dir_all(&pretty).unwrap();
    std::fs::write(pretty.join("R_0603.kicad_mod"), LIB_R_0603).unwrap();

    let pcb = dir.0.join("board.kicad_pcb");
    std::fs::write(
        &pcb,
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (33 "F.Paste" user) (37 "F.SilkS" user) (39 "F.Mask" user) (44 "Edge.Cuts" user))
  (net 0 "")
  (gr_rect (start 0 0) (end 100 100) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (footprint "TestLib:R_0603"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000101")
    (at 20 20)
    (attr smd)
    (property "Reference" "R1" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000102"))
    (fp_line (start -1.5 -0.7) (end 1.5 -0.7) (stroke (width 0.12) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000104"))
    (pad "1" smd rect (at -0.8 0) (size 1.4 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000105"))
    (pad "2" smd rect (at 0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000106"))
  )
)"#,
    )
    .unwrap();

    let mut eng = Engine::new();
    eng.open(&pcb).unwrap();
    let report = eng.drc(None, 50).unwrap();
    assert!(
        report.contains("\"lib_footprint_mismatch\": 1"),
        "expected 1 lib_footprint_mismatch:\n{report}"
    );
    assert!(
        report.contains("0 new since the board was opened, 1 pre-existing"),
        "pre-existing mismatch must not be counted as new:\n{report}"
    );
    assert!(
        report.contains("[pre-existing] lib_footprint_mismatch"),
        "expected [pre-existing] marker:\n{report}"
    );
}

#[test]
fn unreadable_library_footprint_reported_with_reason_in_summary() {
    let dir = TempDir::new("ticad-lib-unreadable");
    let pretty = dir.0.join("TestLib.pretty");
    std::fs::create_dir_all(&pretty).unwrap();
    std::fs::write(pretty.join("Broken.kicad_mod"), "(footprint \"Broken\" (unclosed").unwrap();

    let pcb = dir.0.join("board.kicad_pcb");
    std::fs::write(
        &pcb,
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (33 "F.Paste" user) (37 "F.SilkS" user) (39 "F.Mask" user) (44 "Edge.Cuts" user))
  (net 0 "")
  (gr_rect (start 0 0) (end 100 100) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (footprint "TestLib:Broken"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000201")
    (at 40 20)
    (property "Reference" "U1" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000202"))
  )
)"#,
    )
    .unwrap();

    let mut eng = Engine::new();
    eng.open(&pcb).unwrap();
    let report = eng.drc(None, 50).unwrap();
    assert!(
        report.starts_with("DRC 0 violations"),
        "unreadable library footprint must stay out of violation count:\n{report}"
    );
    assert!(
        report.contains("lib_footprint_issues: 1 footprint(s) whose library footprint could not be parsed:"),
        "expected unreadable summary header:\n{report}"
    );
    assert!(
        report.contains("TestLib:Broken (") && report.contains("): U1"),
        "expected library id, parse error reason, and reference:\n{report}"
    );
}

#[test]
fn lib_footprint_issues_disabled_in_batch_hides_summary() {
    let dir = TempDir::new("ticad-lib-disabled");
    let pcb = dir.0.join("board.kicad_pcb");
    std::fs::write(
        &pcb,
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (33 "F.Paste" user) (37 "F.SilkS" user) (39 "F.Mask" user) (44 "Edge.Cuts" user))
  (net 0 "")
  (gr_rect (start 0 0) (end 100 100) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (footprint "TestLib:MissingPart"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000201")
    (at 40 20)
    (property "Reference" "U1" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000202"))
  )
)"#,
    )
    .unwrap();

    let mut eng = Engine::new();
    eng.open(&pcb).unwrap();
    eng.apply(vec![ticad_core::ops::Op::SetSetting {
        path: "drc.config".into(),
        value: ticad_model::Value::Str(
            r#"{"enables":{"lib_footprint_issues":{"online":false,"batch":false}}}"#.into(),
        ),
    }])
    .unwrap();
    let report = eng.drc(None, 50).unwrap();
    assert!(
        !report.contains("lib_footprint_issues"),
        "disabled lib_footprint_issues must hide summary:\n{report}"
    );
}

#[test]
fn lib_footprint_issues_ignored_by_severity_or_ignored_list_hides_summary() {
    let dir = TempDir::new("ticad-lib-ignored");
    let pcb = dir.0.join("board.kicad_pcb");
    std::fs::write(
        &pcb,
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (33 "F.Paste" user) (37 "F.SilkS" user) (39 "F.Mask" user) (44 "Edge.Cuts" user))
  (net 0 "")
  (gr_rect (start 0 0) (end 100 100) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (footprint "TestLib:MissingPart"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000201")
    (at 40 20)
    (property "Reference" "U1" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000202"))
  )
)"#,
    )
    .unwrap();

    // 1. rule_severities["lib_footprint_issues"] = "ignore"
    let mut eng = Engine::new();
    eng.open(&pcb).unwrap();
    eng.apply(vec![ticad_core::ops::Op::SetSetting {
        path: "rules.severities".into(),
        value: ticad_model::Value::Str(r#"{"lib_footprint_issues":"ignore"}"#.into()),
    }])
    .unwrap();
    let report = eng.drc(None, 50).unwrap();
    assert!(
        !report.contains("lib_footprint_issues"),
        "ignored lib_footprint_issues via rule_severities must hide summary:\n{report}"
    );

    // 2. .kicad_pro board.design_settings.rule_severities["lib_footprint_issues"] = "ignore"
    //    (populates both b.rules.ignored and b.rules.rule_severities on open)
    let pro = dir.0.join("board.kicad_pro");
    std::fs::write(
        &pro,
        r#"{"board":{"design_settings":{"rule_severities":{"lib_footprint_issues":"ignore"}}}}"#,
    )
    .unwrap();
    let mut eng2 = Engine::new();
    eng2.open(&pcb).unwrap();
    let report2 = eng2.drc(None, 50).unwrap();
    assert!(
        !report2.contains("lib_footprint_issues"),
        "ignored lib_footprint_issues via ignored_checks must hide summary:\n{report2}"
    );
}

#[test]
fn lib_footprint_issues_ignored_by_rules_ignored_alone_hides_summary() {
    let dir = TempDir::new("ticad-lib-ignored-only");
    let pcb = dir.0.join("board.kicad_pcb");
    std::fs::write(
        &pcb,
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (33 "F.Paste" user) (37 "F.SilkS" user) (39 "F.Mask" user) (44 "Edge.Cuts" user))
  (net 0 "")
  (gr_rect (start 0 0) (end 100 100) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (footprint "TestLib:MissingPart"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000201")
    (at 40 20)
    (property "Reference" "U1" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000202"))
  )
)"#,
    )
    .unwrap();

    let mut eng = Engine::new();
    eng.open(&pcb).unwrap();
    let mut board = eng.board().unwrap().clone();
    assert!(board.rules.rule_severities.is_empty());
    std::sync::Arc::make_mut(&mut board.rules)
        .ignored
        .push("lib_footprint_issues".into());
    let snap = std::sync::Arc::new(ticad_core::Snapshot::new(
        eng.s().unwrap().rev(),
        std::sync::Arc::new(board),
    ));
    let report = eng.drc_at(&snap, None, 50).unwrap();
    assert!(
        !report.contains("lib_footprint_issues"),
        "ignored lib_footprint_issues via rules.ignored alone must hide summary:\n{report}"
    );
}

#[test]
fn check_begin_does_not_reuse_online_result_when_library_checks_needed() {
    let dir = TempDir::new("ticad-lib-no-reuse-online");
    let pretty = dir.0.join("TestLib.pretty");
    std::fs::create_dir_all(&pretty).unwrap();
    std::fs::write(pretty.join("R_0603.kicad_mod"), LIB_R_0603).unwrap();

    let pcb = dir.0.join("board.kicad_pcb");
    std::fs::write(
        &pcb,
        r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (33 "F.Paste" user) (37 "F.SilkS" user) (39 "F.Mask" user) (44 "Edge.Cuts" user))
  (net 0 "")
  (gr_rect (start 0 0) (end 100 100) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (footprint "TestLib:R_0603"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000101")
    (at 20 20)
    (attr smd)
    (property "Reference" "R1" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000102"))
    (fp_line (start -1.5 -0.7) (end 1.5 -0.7) (stroke (width 0.12) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000104"))
    (pad "1" smd rect (at -0.8 0) (size 1.4 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000105"))
    (pad "2" smd rect (at 0.8 0) (size 0.9 0.95) (layers "F.Cu" "F.Paste" "F.Mask") (uuid "00000000-0000-0000-0000-000000000106"))
  )
  (footprint "TestLib:MissingPart"
    (layer "F.Cu")
    (uuid "00000000-0000-0000-0000-000000000201")
    (at 40 20)
    (property "Reference" "U1" (at 0 -1.5 0) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000202"))
  )
)"#,
    )
    .unwrap();

    let mut eng = Engine::new();
    eng.open(&pcb).unwrap();
    eng.apply(vec![ticad_core::ops::Op::SetSetting {
        path: "drc.config".into(),
        value: ticad_model::Value::Str(
            r#"{"enables":{"lib_footprint_mismatch":{"online":true,"batch":true},"lib_footprint_issues":{"online":true,"batch":true}}}"#.into(),
        ),
    }])
    .unwrap();

    let t0 = std::time::Instant::now();
    while eng.online_drc_keys().is_none() {
        assert!(
            t0.elapsed() < std::time::Duration::from_secs(30),
            "online DRC never became current"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    let report = eng.drc(None, 50).unwrap();
    assert!(
        report.contains("\"lib_footprint_mismatch\": 1"),
        "expected lib_footprint_mismatch in batch DRC report even when online DRC is current:\n{report}"
    );
    assert!(report.contains("R1"), "expected R1 mismatch flagged:\n{report}");
    assert!(
        report.contains("lib_footprint_issues: 1 footprint(s) whose library footprint is not found"),
        "expected lib_footprint_issues summary in batch DRC report:\n{report}"
    );
    assert!(report.contains("TestLib:MissingPart: U1"), "expected U1 flagged:\n{report}");
}
