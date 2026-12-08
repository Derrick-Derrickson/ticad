//! Acceptance tests for DRC marker store (T2.526: REQ_RUL_170, REQ_RUL_171).

use std::path::{Path, PathBuf};

use ticad_core::Op;
use ticad_drc::waiver::parse_waivers;
use ticad_drc::ViolationState;
use ticad_engine::{markers, Engine};
use ticad_model::{Point, Rect};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad-t2526-{tag}-{}", std::process::id()));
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

fn write_two_region_board(dir: &Path) -> PathBuf {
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
  (gr_rect (start 0 0) (end 60 60) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))
  (segment (start 10 10) (end 15 10) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000010"))
  (segment (start 10 10.30) (end 15 10.30) (width 0.25) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000011"))
  (segment (start 40 40) (end 45 40) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000020"))
  (segment (start 40 40.30) (end 45 40.30) (width 0.25) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000021"))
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

// req: REQ_RUL_170
#[test]
fn req_rul_170_stale_marker_cleared_when_drc_runs_again() {
    let dir = TempDir::new("req170");
    let pcb_path = write_two_region_board(dir.path());

    let mut eng = Engine::new();
    eng.open(&pcb_path).unwrap();

    // First DRC run populates markers on the snapshot.
    eng.drc(None, 30).unwrap();
    let snap1 = eng.snapshot().unwrap();
    let store1 = markers::from_snapshot(&snap1).expect("marker store attached to snapshot");
    let clearance_markers_1: Vec<_> = store1.iter().filter(|m| m.kind == "clearance").collect();
    assert_eq!(clearance_markers_1.len(), 2, "expected 2 clearance markers initially");

    // Re-running DRC without changes must not accumulate duplicate markers.
    eng.drc(None, 30).unwrap();
    let snap2 = eng.snapshot().unwrap();
    let store2 = markers::from_snapshot(&snap2).expect("marker store attached");
    assert_eq!(store2.len(), store1.len(), "markers must not accumulate across re-runs");

    // Fix the first clearance violation by deleting one of its tracks.
    eng.apply(vec![Op::RemoveTrack { uuid: "00000000-0000-0000-0000-000000000011".into() }]).unwrap();

    // Run DRC again: the stale marker for the fixed pair must be cleared.
    eng.drc(None, 30).unwrap();
    let snap3 = eng.snapshot().unwrap();
    let store3 = markers::from_snapshot(&snap3).expect("marker store attached after second DRC");
    let clearance_markers_3: Vec<_> = store3.iter().filter(|m| m.kind == "clearance").collect();
    assert_eq!(clearance_markers_3.len(), 1, "stale marker must be cleared after DRC re-runs");
    assert!(
        clearance_markers_3[0].key.item_uuids.iter().all(|u| u != "00000000-0000-0000-0000-000000000011"),
        "remaining marker must be the unfixed pair"
    );
}

// req: REQ_RUL_171
#[test]
fn req_rul_171_all_markers_deleted_keeping_or_removing_waivers() {
    let dir = TempDir::new("req171");
    let pcb_path = write_two_region_board(dir.path());

    let mut eng = Engine::new();
    eng.open(&pcb_path).unwrap();
    eng.set_waiver_clock(|| 1_700_000_000_000);
    eng.set_user_author("alice");

    // Waive one violation and run DRC so markers are populated.
    eng.waive_violation("0", "accepted").unwrap();
    eng.drc(None, 30).unwrap();

    let snap_before = eng.snapshot().unwrap();
    let store_before = markers::from_snapshot(&snap_before).expect("marker store populated");
    assert!(!store_before.is_empty(), "expected markers before clear");
    assert!(!parse_waivers(&eng.board().unwrap().waivers).is_empty(), "expected waiver before clear");

    // Clear markers with keep_waivers: must not create an undo step or remove waivers.
    let hist_before_keep = eng.s().unwrap().history().len();
    let rev_before_keep = eng.s().unwrap().rev();
    eng.clear_markers(false).unwrap();
    assert_eq!(eng.s().unwrap().history().len(), hist_before_keep, "keep_waivers must not add an undo step");
    assert_eq!(eng.s().unwrap().rev(), rev_before_keep, "keep_waivers must not change board revision");

    let snap_kept = eng.snapshot().unwrap();
    let store_kept = markers::from_snapshot(&snap_kept).expect("empty marker store attached");
    assert!(store_kept.is_empty(), "all markers must be deleted");
    assert_eq!(parse_waivers(&eng.board().unwrap().waivers).len(), 1, "waivers must be kept");

    // Re-run DRC: waived violation is still waived.
    let v_after_keep = eng.drc_violations(None).unwrap();
    assert!(v_after_keep.iter().any(|v| v.state == ViolationState::Waived), "waiver still active");

    // Now clear markers with remove_waivers: must delete all markers AND remove waivers in one commit.
    let hist_before_remove = eng.s().unwrap().history().len();
    eng.clear_markers(true).unwrap();
    assert_eq!(eng.s().unwrap().history().len(), hist_before_remove + 1, "remove_waivers must be one commit");

    let snap_removed = eng.snapshot().unwrap();
    let store_removed = markers::from_snapshot(&snap_removed).expect("empty marker store attached");
    assert!(store_removed.is_empty(), "all markers must be deleted");
    assert!(parse_waivers(&eng.board().unwrap().waivers).is_empty(), "waivers must be removed");

    // Undoing the remove_waivers commit restores the waiver.
    eng.undo().unwrap();
    assert_eq!(parse_waivers(&eng.board().unwrap().waivers).len(), 1, "undo restores removed waivers");
}

#[test]
fn region_run_replaces_only_its_region() {
    let dir = TempDir::new("region");
    let pcb_path = write_two_region_board(dir.path());

    let mut eng = Engine::new();
    eng.open(&pcb_path).unwrap();

    // Full DRC populates markers in both (10,10) and (40,40) regions.
    eng.drc(None, 30).unwrap();
    let snap1 = eng.snapshot().unwrap();
    let store1 = markers::from_snapshot(&snap1).expect("marker store populated");
    let initial_clearance: Vec<_> = store1.iter().filter(|m| m.kind == "clearance").collect();
    assert_eq!(initial_clearance.len(), 2);

    // Fix the (10,10) violation, leaving the (40,40) violation untouched.
    eng.apply(vec![Op::RemoveTrack { uuid: "00000000-0000-0000-0000-000000000011".into() }]).unwrap();

    // Run DRC only on region (0, 0) .. (25, 25).
    let region = Rect::from_points(Point::mm(0.0, 0.0), Point::mm(25.0, 25.0));
    eng.drc(Some(region), 30).unwrap();

    let snap2 = eng.snapshot().unwrap();
    let store2 = markers::from_snapshot(&snap2).expect("marker store updated");
    let remaining_clearance: Vec<_> = store2.iter().filter(|m| m.kind == "clearance").collect();
    assert_eq!(remaining_clearance.len(), 1, "region run must clear (10,10) and keep (40,40)");
    assert!(
        remaining_clearance[0].key.item_uuids.iter().any(|u| u == "00000000-0000-0000-0000-000000000020"),
        "marker outside the checked region must be preserved"
    );
}
