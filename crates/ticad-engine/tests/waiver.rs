//! Acceptance tests for DRC waivers (T2.525: REQ_RUL_158, REQ_RUL_159, REQ_RUL_160).

use std::path::{Path, PathBuf};

use ticad_core::Op;
use ticad_drc::waiver::{parse_waivers, WaiverStatus};
use ticad_drc::{Severity, ViolationState};
use ticad_engine::Engine;
use ticad_model::{LayerId, NetId, Point, Track, TrackGeom};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad-t2525-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write_clearance_board(dir: &Path) -> PathBuf {
    let pcb_path = dir.join("board.kicad_pcb");
    let pcb = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "N1")
  (net 2 "N2")
  (gr_rect (start 0 0) (end 50 50) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (segment (start 10 10) (end 15 10) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000010"))
  (segment (start 10 10.30) (end 15 10.30) (width 0.25) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000011"))
)
"#;
    let pro_path = dir.join("board.kicad_pro");
    let pro = r#"{
  "board": {
    "design_settings": {
      "rules": {
        "min_track_width": 0.15
      }
    }
  },
  "meta": { "filename": "board.kicad_pro", "version": 3 }
}"#;
    std::fs::write(&pcb_path, pcb).unwrap();
    std::fs::write(&pro_path, pro).unwrap();
    pcb_path
}

fn write_multi_rule_board(dir: &Path) -> PathBuf {
    let pcb_path = dir.join("board.kicad_pcb");
    let pcb = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "N1")
  (net 2 "N2")
  (gr_rect (start 0 0) (end 50 50) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (segment (start 10 10) (end 15 10) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000010"))
  (segment (start 10 10.30) (end 15 10.30) (width 0.25) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000011"))
  (segment (start 10 20) (end 15 20) (width 0.05) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000012"))
  (segment (start 10 25) (end 15 25) (width 0.06) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000013"))
)
"#;
    let pro_path = dir.join("board.kicad_pro");
    let pro = r#"{
  "board": {
    "design_settings": {
      "rules": {
        "min_track_width": 0.15
      }
    }
  },
  "meta": { "filename": "board.kicad_pro", "version": 3 }
}"#;
    std::fs::write(&pcb_path, pcb).unwrap();
    std::fs::write(&pro_path, pro).unwrap();
    pcb_path
}

// req: REQ_RUL_158
#[test]
fn req_rul_158_waiver_stores_comment_author_and_timestamp_in_board() {
    let dir = TempDir::new("req158");
    let pcb_path = write_clearance_board(dir.path());

    let mut eng = Engine::new();
    eng.open(&pcb_path).unwrap();
    eng.set_waiver_clock(|| 1_700_000_000_123);
    eng.set_user_author("alice");

    let before = eng.drc_violations(None).unwrap();
    let cl = before.iter().find(|v| v.kind == "clearance").expect("clearance violation");
    assert_eq!(cl.state, ViolationState::Open);
    let key_str = cl.key().to_string();

    eng.waive_violation(&key_str, "intentional tight pair").unwrap();

    // Waived violation keeps its record in state Waived and does not count as an error.
    let after = eng.drc_violations(None).unwrap();
    let waived = after.iter().find(|v| v.kind == "clearance").expect("waived record kept");
    assert_eq!(waived.state, ViolationState::Waived);
    assert_eq!(
        after
            .iter()
            .filter(|v| v.severity == Severity::Error && v.state == ViolationState::Open)
            .count(),
        0
    );
    let reply = eng.drc_reply(None, 30);
    assert!(!reply.is_error);
    assert!(reply.text.contains("waived)"), "drc_reply should note waived violation:\n{}", reply.text);

    // Waiver metadata is stored in the board.
    let waivers = parse_waivers(&eng.board().unwrap().waivers);
    assert_eq!(waivers.len(), 1);
    assert_eq!(waivers[0].comment, "intentional tight pair");
    assert_eq!(waivers[0].author, "alice");
    assert_eq!(waivers[0].timestamp_ms, 1_700_000_000_123);
    assert_ne!(waivers[0].geometry_hash, 0);

    // Undo removes the waiver; redo restores it (verify both drc_violations and check.drc).
    eng.undo().unwrap();
    assert!(parse_waivers(&eng.board().unwrap().waivers).is_empty());
    let undone = eng.drc_violations(None).unwrap();
    assert_eq!(undone.iter().find(|v| v.kind == "clearance").unwrap().state, ViolationState::Open);
    let undo_reply = eng.drc_reply(None, 30);
    assert!(!undo_reply.is_error);
    assert!(!undo_reply.text.contains("[waived]"), "check.drc after undo must not show [waived]:\n{}", undo_reply.text);
    assert!(undo_reply.text.contains("clearance"), "check.drc after undo must show open clearance:\n{}", undo_reply.text);

    eng.redo().unwrap();
    assert_eq!(parse_waivers(&eng.board().unwrap().waivers).len(), 1);
    let redo_reply = eng.drc_reply(None, 30);
    assert!(!redo_reply.is_error);
    assert!(redo_reply.text.contains("[waived]"), "check.drc after redo must show [waived]:\n{}", redo_reply.text);

    // Save and reload preserves comment, author, timestamp, and Waived state.
    eng.save(None).unwrap();
    let mut reloaded = Engine::new();
    reloaded.open(&pcb_path).unwrap();
    let reloaded_waivers = parse_waivers(&reloaded.board().unwrap().waivers);
    assert_eq!(reloaded_waivers.len(), 1);
    assert_eq!(reloaded_waivers[0].comment, "intentional tight pair");
    assert_eq!(reloaded_waivers[0].author, "alice");
    assert_eq!(reloaded_waivers[0].timestamp_ms, 1_700_000_000_123);
    let reloaded_v = reloaded.drc_violations(None).unwrap();
    assert_eq!(reloaded_v.iter().find(|v| v.kind == "clearance").unwrap().state, ViolationState::Waived);

    // Empty author is also allowed.
    let mut eng2 = Engine::new();
    eng2.open(&pcb_path).unwrap();
    eng2.set_waiver_clock(|| 42);
    // Re-open already has the waiver; test waiving with empty author on a fresh board.
    let dir2 = TempDir::new("req158-empty-author");
    let pcb2 = write_clearance_board(dir2.path());
    let mut eng3 = Engine::new();
    eng3.open(&pcb2).unwrap();
    eng3.set_waiver_clock(|| 42);
    eng3.waive_violation(&key_str, "no author").unwrap();
    let w3 = parse_waivers(&eng3.board().unwrap().waivers);
    assert_eq!(w3[0].author, "");
    assert_eq!(w3[0].timestamp_ms, 42);
}

// req: REQ_RUL_159
#[test]
fn req_rul_159_all_violations_of_one_rule_waived_at_once() {
    let dir = TempDir::new("req159");
    let pcb_path = write_multi_rule_board(dir.path());

    let mut eng = Engine::new();
    eng.open(&pcb_path).unwrap();
    eng.set_waiver_clock(|| 1_700_000_001_000);
    eng.set_user_author("bob");

    let before = eng.drc_violations(None).unwrap();
    assert_eq!(before.iter().filter(|v| v.kind == "track_width").count(), 2);
    assert_eq!(before.iter().filter(|v| v.kind == "clearance").count(), 1);

    eng.waive_rule("track_width", "fab approved thin traces").unwrap();

    let after = eng.drc_violations(None).unwrap();
    let tw: Vec<_> = after.iter().filter(|v| v.kind == "track_width").collect();
    assert_eq!(tw.len(), 2);
    assert!(tw.iter().all(|v| v.state == ViolationState::Waived));

    // Other rules remain open and counted as errors (unconnected_items aside).
    let cl = after.iter().find(|v| v.kind == "clearance").unwrap();
    assert_eq!(cl.state, ViolationState::Open);
    assert_eq!(
        after
            .iter()
            .filter(|v| v.kind != "unconnected_items"
                && v.severity == Severity::Error
                && v.state == ViolationState::Open)
            .count(),
        1
    );
}

// req: REQ_RUL_160
#[test]
fn req_rul_160_waiver_kept_across_unrelated_edits_and_reload() {
    let dir = TempDir::new("req160");
    let pcb_path = write_clearance_board(dir.path());

    let mut eng = Engine::new();
    eng.open(&pcb_path).unwrap();
    eng.set_waiver_clock(|| 1_700_000_002_000);

    let key = eng.drc_violations(None).unwrap().into_iter().find(|v| v.kind == "clearance").unwrap().key().to_string();
    eng.waive_violation(&key, "keep across edits").unwrap();

    // Unrelated edit: add a track elsewhere on the board.
    let unrelated = Track {
        geom: TrackGeom::Segment {
            a: Point::mm(30.0, 30.0),
            b: Point::mm(40.0, 30.0),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(1),
        uuid: "00000000-0000-0000-0000-000000000099".into(),
        locked: false,
    };
    eng.apply(vec![Op::AddTrack(unrelated)]).unwrap();
    eng.save(None).unwrap();

    let mut reloaded = Engine::new();
    reloaded.open(&pcb_path).unwrap();
    let v = reloaded.drc_violations(None).unwrap();
    let cl = v.iter().find(|x| x.kind == "clearance").unwrap();
    assert_eq!(cl.state, ViolationState::Waived);

    let waivers = parse_waivers(&reloaded.board().unwrap().waivers);
    assert_eq!(waivers.len(), 1);
    assert_eq!(waivers[0].status(reloaded.board().unwrap()), WaiverStatus::Active);

    // Related geometry edit on one of the waived items invalidates the waiver without dropping it.
    let mut moved = reloaded.board().unwrap().tracks.iter().find(|t| t.uuid == "00000000-0000-0000-0000-000000000011").unwrap().clone();
    if let TrackGeom::Segment { a, b } = &mut moved.geom {
        a.y += 50_000;
        b.y += 50_000;
    }
    reloaded.apply(vec![Op::Replace(ticad_model::Item::Track(moved))]).unwrap();

    let waivers_after = parse_waivers(&reloaded.board().unwrap().waivers);
    assert_eq!(waivers_after.len(), 1, "invalidated waiver must not be silently dropped");
    assert_eq!(waivers_after[0].status(reloaded.board().unwrap()), WaiverStatus::Invalidated);
    let v_after = reloaded.drc_violations(None).unwrap();
    assert_eq!(v_after.iter().find(|x| x.kind == "clearance").unwrap().state, ViolationState::Open);
}

#[test]
fn board_with_waivers_keeps_exclusions_readable_by_kicad() {
    let dir = TempDir::new("kicad-excl");
    let pcb_path = write_clearance_board(dir.path());

    let mut eng = Engine::new();
    eng.open(&pcb_path).unwrap();
    eng.set_waiver_clock(|| 1_700_000_003_000);
    let key = eng.drc_violations(None).unwrap().into_iter().find(|v| v.kind == "clearance").unwrap().key().to_string();
    eng.waive_violation(&key, "kicad readable").unwrap();
    eng.save(None).unwrap();

    let pro_path = pcb_path.with_extension("kicad_pro");
    let pro_text = std::fs::read_to_string(&pro_path).expect(".kicad_pro must be written");
    let pro_json: serde_json::Value = serde_json::from_str(&pro_text).unwrap();
    let excl = pro_json["board"]["design_settings"]["drc_exclusions"]
        .as_array()
        .expect("drc_exclusions array in .kicad_pro");
    assert_eq!(excl.len(), 1);
    let pair = excl[0].as_array().expect("[key, comment] pair in drc_exclusions");
    assert_eq!(pair.len(), 2);
    let excl_str = pair[0].as_str().unwrap();
    assert!(excl_str.starts_with("clearance|"), "{excl_str}");
    assert!(excl_str.contains("00000000-0000-0000-0000-000000000010"), "{excl_str}");
    assert!(excl_str.contains("00000000-0000-0000-0000-000000000011"), "{excl_str}");
    assert_eq!(pair[1].as_str().unwrap(), "kicad readable");

    // Verify with kicad-cli if available.
    if let Ok(status) = std::process::Command::new("kicad-cli").arg("--version").output()
        && status.status.success()
    {
        let out_json = dir.path().join("kicad_drc.json");
        let run = std::process::Command::new("kicad-cli")
            .args([
                "pcb",
                "drc",
                "--format",
                "json",
                "--severity-all",
                "--severity-exclusions",
                "-o",
            ])
            .arg(&out_json)
            .arg(&pcb_path)
            .output()
            .unwrap();
        assert!(run.status.success(), "kicad-cli failed: {}", String::from_utf8_lossy(&run.stderr));
        let report: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&out_json).unwrap()).unwrap();
        let cl = report["violations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["type"] == "clearance")
            .expect("clearance violation in kicad-cli report");
        assert_eq!(cl["excluded"], serde_json::Value::Bool(true), "kicad-cli must recognize exclusion: {cl}");
    }
}

#[test]
fn waive_by_index_matches_drc_report_order_after_new_violation() {
    let dir = TempDir::new("waive-index-order");
    let pcb_path = write_clearance_board(dir.path());

    let mut eng = Engine::new();
    eng.open(&pcb_path).unwrap();
    eng.set_waiver_clock(|| 1_700_000_004_000);

    // Disable track_dangling on this minimal pad-less test board so the thin track's
    // track_width violation is #0 and the pre-existing clearance violation is #1.
    let mut cfg = ticad_drc::DrcConfig::default();
    cfg.set_enabled("track_dangling", ticad_drc::DrcMode::Batch, false);
    cfg.set_enabled("track_dangling", ticad_drc::DrcMode::Online, false);
    eng.apply(vec![Op::SetSetting {
        path: "drc.config".into(),
        value: ticad_model::reflect::Value::Str(cfg.to_json()),
    }])
    .unwrap();

    // Add a new 0.05 mm track (min_track_width is 0.15 mm), which becomes #0 in check.drc
    // while the pre-existing clearance violation becomes #1 [pre-existing].
    let thin = Track {
        geom: TrackGeom::Segment {
            a: Point::mm(30.0, 30.0),
            b: Point::mm(35.0, 30.0),
        },
        width: 50_000,
        layer: LayerId::F_CU,
        net: NetId(1),
        uuid: "00000000-0000-0000-0000-000000000098".into(),
        locked: false,
    };
    eng.apply(vec![Op::AddTrack(thin)]).unwrap();

    let report = eng.drc_reply(None, 30);
    assert!(!report.is_error);
    assert!(report.text.contains("#0 track_width"), "expected #0 track_width in:\n{}", report.text);
    assert!(report.text.contains("#1 [pre-existing] clearance"), "expected #1 [pre-existing] clearance in:\n{}", report.text);

    let msg = eng.waive_violation("#0", "thin trace ok").unwrap();
    assert!(msg.starts_with("waived track_width|"), "waived wrong violation: {msg}");

    let v = eng.drc_violations(None).unwrap();
    let tw = v.iter().find(|x| x.kind == "track_width").unwrap();
    let cl = v.iter().find(|x| x.kind == "clearance").unwrap();
    assert_eq!(tw.state, ViolationState::Waived);
    assert_eq!(cl.state, ViolationState::Open);
}

#[test]
fn saving_waivers_preserves_existing_kicad_exclusions_and_undo_keeps_them() {
    let dir = TempDir::new("preserve-kicad-excl");
    let pcb_path = write_clearance_board(dir.path());
    let pro_path = pcb_path.with_extension("kicad_pro");
    let pro = r#"{
  "board": {
    "design_settings": {
      "drc_exclusions": [
        [
          "courtyards_overlap|100221000|45955000|11659109-eea0-488c-af3a-a134aa53be7b|86b7aa3e-5fae-4956-9584-486046f4c3e7",
          "Intentional Overlap"
        ]
      ],
      "rules": {
        "min_track_width": 0.15
      }
    }
  },
  "meta": { "filename": "board.kicad_pro", "version": 3 }
}"#;
    std::fs::write(&pro_path, pro).unwrap();

    let mut eng = Engine::new();
    eng.open(&pcb_path).unwrap();
    eng.set_waiver_clock(|| 1_700_000_005_000);

    let key = eng.drc_violations(None).unwrap().into_iter().find(|v| v.kind == "clearance").unwrap().key().to_string();
    eng.waive_violation(&key, "ticad waiver").unwrap();
    eng.save(None).unwrap();

    let pro_after_save: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&pro_path).unwrap()).unwrap();
    let excl = pro_after_save["board"]["design_settings"]["drc_exclusions"].as_array().unwrap();
    assert_eq!(excl.len(), 2, "both pre-existing KiCad exclusion and new ticad waiver must be present: {excl:?}");
    assert_eq!(excl[0][0].as_str().unwrap(), "courtyards_overlap|100221000|45955000|11659109-eea0-488c-af3a-a134aa53be7b|86b7aa3e-5fae-4956-9584-486046f4c3e7");
    assert_eq!(excl[0][1].as_str().unwrap(), "Intentional Overlap");
    assert!(excl[1][0].as_str().unwrap().starts_with("clearance|"));
    assert_eq!(excl[1][1].as_str().unwrap(), "ticad waiver");

    // Undoing the waiver and saving removes ticad's waiver but keeps the pre-existing KiCad exclusion.
    eng.undo().unwrap();
    eng.save(None).unwrap();

    let pro_after_undo: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&pro_path).unwrap()).unwrap();
    let excl_undo = pro_after_undo["board"]["design_settings"]["drc_exclusions"].as_array().unwrap();
    assert_eq!(excl_undo.len(), 1, "pre-existing KiCad exclusion must survive undo + save: {excl_undo:?}");
    assert_eq!(excl_undo[0][0].as_str().unwrap(), "courtyards_overlap|100221000|45955000|11659109-eea0-488c-af3a-a134aa53be7b|86b7aa3e-5fae-4956-9584-486046f4c3e7");
    assert_eq!(excl_undo[0][1].as_str().unwrap(), "Intentional Overlap");
}
