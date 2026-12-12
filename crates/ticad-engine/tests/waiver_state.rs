//! Acceptance tests for DRC waiver review list, reversal, and invalidation
//! (T2.556: REQ_RUL_161, REQ_RUL_162, REQ_RUL_163).

use std::path::{Path, PathBuf};

use ticad_core::Op;
use ticad_drc::waiver::WaiverStatus;
use ticad_drc::{Severity, ViolationState};
use ticad_engine::Engine;
use ticad_model::{LayerId, NetId, Point, Track, TrackGeom};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad-t2556-{tag}-{}", std::process::id()));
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

fn write_mixed_board(dir: &Path) -> PathBuf {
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
  (segment (start 10 25) (end 15 25) (width 0.05) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000012"))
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

// req: REQ_RUL_161
#[test]
fn req_rul_161_waived_violations_listed_separately() {
    let dir = TempDir::new("req161");
    let pcb_path = write_mixed_board(dir.path());

    let mut eng = Engine::new();
    eng.open(&pcb_path).unwrap();
    eng.set_waiver_clock(|| 1_700_000_100_000);
    eng.set_user_author("alice");

    // Waive only the clearance violation; leave track_width open.
    let cl_key = eng
        .drc_violations(None)
        .unwrap()
        .into_iter()
        .find(|v| v.kind == "clearance")
        .unwrap()
        .key()
        .to_string();
    eng.waive_violation(&cl_key, "intentional tight pair").unwrap();

    // Structured review data for the violation browser lists only the waived item.
    let review = eng.waiver_review().unwrap();
    assert_eq!(review.active_count, 1);
    assert_eq!(review.invalidated_count, 0);
    assert_eq!(review.entries.len(), 1);
    let entry = &review.entries[0];
    assert_eq!(entry.check, "clearance");
    assert_eq!(entry.comment, "intentional tight pair");
    assert_eq!(entry.author, "alice");
    assert_eq!(entry.timestamp_ms, 1_700_000_100_000);
    assert_eq!(entry.status, WaiverStatus::Active);

    // check.waivers text lists the waived violation with comment, author, time, and state,
    // and does NOT include the open track_width violation.
    let reply = eng.list_waivers_reply().unwrap();
    assert!(reply.contains("clearance"), "expected clearance in:\n{reply}");
    assert!(reply.contains("intentional tight pair"), "expected comment in:\n{reply}");
    assert!(reply.contains("alice"), "expected author in:\n{reply}");
    assert!(reply.contains("1700000100000"), "expected timestamp in:\n{reply}");
    assert!(reply.contains("active"), "expected active state in:\n{reply}");
    assert!(!reply.contains("track_width"), "open violation must not appear in check.waivers:\n{reply}");
}

// req: REQ_RUL_162
#[test]
fn req_rul_162_waiver_reversed_and_violation_open_again() {
    let dir = TempDir::new("req162");
    let pcb_path = write_mixed_board(dir.path());

    let mut eng = Engine::new();
    eng.open(&pcb_path).unwrap();
    eng.set_waiver_clock(|| 1_700_000_200_000);
    eng.set_user_author("bob");

    let cl_key = eng
        .drc_violations(None)
        .unwrap()
        .into_iter()
        .find(|v| v.kind == "clearance")
        .unwrap()
        .key()
        .to_string();
    eng.waive_violation(&cl_key, "temporary waiver").unwrap();
    assert_eq!(
        eng.drc_violations(None)
            .unwrap()
            .into_iter()
            .find(|v| v.kind == "clearance")
            .unwrap()
            .state,
        ViolationState::Waived
    );

    // Reverse the waiver via check.unwaive (one undoable commit).
    let msg = eng.unwaive_violation(&cl_key).unwrap();
    assert!(msg.contains("unwaived"), "{msg}");

    assert!(eng.waiver_review().unwrap().entries.is_empty());
    let after = eng.drc_violations(None).unwrap();
    let cl_after = after.iter().find(|v| v.kind == "clearance").unwrap();
    assert_eq!(cl_after.state, ViolationState::Open);
    assert_eq!(cl_after.severity, Severity::Error);

    // Undo restores the waiver; redo reverses it again.
    eng.undo().unwrap();
    assert_eq!(eng.waiver_review().unwrap().entries.len(), 1);
    assert_eq!(
        eng.drc_violations(None)
            .unwrap()
            .into_iter()
            .find(|v| v.kind == "clearance")
            .unwrap()
            .state,
        ViolationState::Waived
    );

    eng.redo().unwrap();
    assert!(eng.waiver_review().unwrap().entries.is_empty());
    assert_eq!(
        eng.drc_violations(None)
            .unwrap()
            .into_iter()
            .find(|v| v.kind == "clearance")
            .unwrap()
            .state,
        ViolationState::Open
    );
}

// req: REQ_RUL_163
#[test]
fn req_rul_163_waiver_invalidated_when_waived_geometry_changes_and_kept_when_other_geometry_changes() {
    let dir = TempDir::new("req163");
    let pcb_path = write_mixed_board(dir.path());

    let mut eng = Engine::new();
    eng.open(&pcb_path).unwrap();
    eng.set_waiver_clock(|| 1_700_000_300_000);
    eng.set_user_author("carol");

    let cl_key = eng
        .drc_violations(None)
        .unwrap()
        .into_iter()
        .find(|v| v.kind == "clearance")
        .unwrap()
        .key()
        .to_string();
    eng.waive_violation(&cl_key, "paired traces ok").unwrap();

    // 1. Unrelated geometry change elsewhere on the board keeps the waiver Active.
    let other_track = Track {
        geom: TrackGeom::Segment {
            a: Point::mm(35.0, 35.0),
            b: Point::mm(40.0, 35.0),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(1),
        uuid: "00000000-0000-0000-0000-000000000099".into(),
        locked: false,
    };
    eng.apply(vec![Op::AddTrack(other_track)]).unwrap();
    assert_eq!(eng.waiver_review().unwrap().entries[0].status, WaiverStatus::Active);

    // 2. Rigid move of BOTH waived items together keeps the waiver Active.
    let mut t1 = eng
        .board()
        .unwrap()
        .tracks
        .iter()
        .find(|t| t.uuid == "00000000-0000-0000-0000-000000000010")
        .unwrap()
        .clone();
    let mut t2 = eng
        .board()
        .unwrap()
        .tracks
        .iter()
        .find(|t| t.uuid == "00000000-0000-0000-0000-000000000011")
        .unwrap()
        .clone();
    for t in [&mut t1, &mut t2] {
        if let TrackGeom::Segment { a, b } = &mut t.geom {
            a.x += 2_000_000;
            a.y += 2_000_000;
            b.x += 2_000_000;
            b.y += 2_000_000;
        }
    }
    eng.apply(vec![
        Op::Replace(ticad_model::Item::Track(t1)),
        Op::Replace(ticad_model::Item::Track(t2.clone())),
    ])
    .unwrap();
    assert_eq!(
        eng.waiver_review().unwrap().entries[0].status,
        WaiverStatus::Active,
        "rigid move of both waived items together must keep waiver active"
    );
    assert_eq!(
        eng.drc_violations(None)
            .unwrap()
            .into_iter()
            .find(|v| v.kind == "clearance")
            .unwrap()
            .state,
        ViolationState::Waived
    );

    // 3. Moving only ONE waived track changes relative geometry -> waiver becomes Invalidated
    //    (shown, never silently dropped), and violation is reported as Open again with old comment.
    let mut t2_moved = t2.clone();
    if let TrackGeom::Segment { a, b } = &mut t2_moved.geom {
        a.y += 50_000;
        b.y += 50_000;
    }
    eng.apply(vec![Op::Replace(ticad_model::Item::Track(t2_moved))]).unwrap();

    let review = eng.waiver_review().unwrap();
    assert_eq!(review.entries.len(), 1, "invalidated waiver must never be silently dropped");
    assert_eq!(review.active_count, 0);
    assert_eq!(review.invalidated_count, 1);
    assert_eq!(review.entries[0].status, WaiverStatus::Invalidated);
    assert_eq!(review.entries[0].comment, "paired traces ok");

    let list_text = eng.list_waivers_reply().unwrap();
    assert!(list_text.contains("invalidated"), "check.waivers must show invalidated:\n{list_text}");
    assert!(list_text.contains("paired traces ok"), "check.waivers must show old comment:\n{list_text}");

    let v_after = eng.drc_violations(None).unwrap();
    assert_eq!(
        v_after.iter().find(|v| v.kind == "clearance").unwrap().state,
        ViolationState::Open
    );

    let drc_reply = eng.drc_reply(None, 30);
    assert!(!drc_reply.is_error);
    assert!(
        drc_reply.text.contains("waiver invalidated") && drc_reply.text.contains("paired traces ok"),
        "check.drc must report open violation with old waiver comment:\n{}",
        drc_reply.text
    );

    // 4. Changing width of a waived item invalidates the waiver.
    eng.undo().unwrap();
    assert_eq!(eng.waiver_review().unwrap().entries[0].status, WaiverStatus::Active);
    let mut t2_wider = t2.clone();
    t2_wider.width = 300_000;
    eng.apply(vec![Op::Replace(ticad_model::Item::Track(t2_wider))]).unwrap();
    assert_eq!(eng.waiver_review().unwrap().entries[0].status, WaiverStatus::Invalidated);

    // 5. Changing layer of a waived item invalidates the waiver.
    eng.undo().unwrap();
    assert_eq!(eng.waiver_review().unwrap().entries[0].status, WaiverStatus::Active);
    let mut t2_layer = t2.clone();
    t2_layer.layer = LayerId::B_CU;
    eng.apply(vec![Op::Replace(ticad_model::Item::Track(t2_layer))]).unwrap();
    assert_eq!(eng.waiver_review().unwrap().entries[0].status, WaiverStatus::Invalidated);

    // 6. Deleting a waived item invalidates the waiver.
    eng.undo().unwrap();
    assert_eq!(eng.waiver_review().unwrap().entries[0].status, WaiverStatus::Active);
    eng.apply(vec![Op::RemoveTrack { uuid: t2.uuid }]).unwrap();
    assert_eq!(eng.waiver_review().unwrap().entries[0].status, WaiverStatus::Invalidated);
}

#[test]
fn single_item_copper_edge_clearance_waiver_invalidated_when_item_moves() {
    let dir = TempDir::new("edge_single_item");
    let pcb_path = dir.path().join("board.kicad_pcb");
    // Track width 0.20 mm centred at x = 0.29 mm -> copper edge at x = 0.19 mm (< 0.20 mm required).
    let pcb = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers
    (0 "F.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "N1")
  (gr_rect (start 0 0) (end 50 50) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (segment (start 0.29 10) (end 0.29 20) (width 0.20) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000020"))
)
"#;
    let pro_path = dir.path().join("board.kicad_pro");
    let pro = r#"{
  "board": {
    "design_settings": {
      "rules": {
        "min_copper_edge_clearance": 0.20
      }
    }
  },
  "meta": { "filename": "board.kicad_pro", "version": 3 }
}"#;
    std::fs::write(&pcb_path, pcb).unwrap();
    std::fs::write(&pro_path, pro).unwrap();

    let mut eng = Engine::new();
    eng.open(&pcb_path).unwrap();
    eng.set_waiver_clock(|| 1_700_000_400_000);
    eng.set_user_author("dave");

    let edge_v = eng
        .drc_violations(None)
        .unwrap()
        .into_iter()
        .find(|v| v.kind == "copper_edge_clearance")
        .expect("expected copper_edge_clearance violation");
    assert_eq!(edge_v.item_uuids.len(), 1);
    let edge_key = edge_v.key().to_string();

    eng.waive_violation(&edge_key, "0.19 mm edge clearance ok").unwrap();
    assert_eq!(eng.waiver_review().unwrap().entries[0].status, WaiverStatus::Active);
    assert_eq!(
        eng.drc_violations(None)
            .unwrap()
            .into_iter()
            .find(|v| v.kind == "copper_edge_clearance")
            .unwrap()
            .state,
        ViolationState::Waived
    );

    // Drag the track onto the board edge: single-item waiver must be invalidated.
    let mut track = eng
        .board()
        .unwrap()
        .tracks
        .iter()
        .find(|t| t.uuid == "00000000-0000-0000-0000-000000000020")
        .unwrap()
        .clone();
    if let TrackGeom::Segment { a, b } = &mut track.geom {
        a.x = 100_000;
        b.x = 100_000;
    }
    eng.apply(vec![Op::Replace(ticad_model::Item::Track(track))]).unwrap();

    let review = eng.waiver_review().unwrap();
    assert_eq!(review.entries.len(), 1);
    assert_eq!(review.entries[0].status, WaiverStatus::Invalidated);
    assert_eq!(
        eng.drc_violations(None)
            .unwrap()
            .into_iter()
            .find(|v| v.kind == "copper_edge_clearance")
            .unwrap()
            .state,
        ViolationState::Open
    );
    let drc_reply = eng.drc_reply(None, 30);
    assert!(
        drc_reply.text.contains("waiver invalidated")
            && drc_reply.text.contains("0.19 mm edge clearance ok"),
        "expected invalidated waiver with old comment in:\n{}",
        drc_reply.text
    );
}
