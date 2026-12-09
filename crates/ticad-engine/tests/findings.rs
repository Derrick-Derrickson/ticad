//! Acceptance tests for DFM findings import and export (T2.528: REQ_OUT_188, REQ_OUT_189).

use std::path::{Path, PathBuf};

use ticad_drc::Severity;
use ticad_engine::{markers, Engine};
use ticad_model::{LayerId, Point, Rect};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad-t2528-{tag}-{}", std::process::id()));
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

fn write_board_with_violations(dir: &Path) -> PathBuf {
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
  (segment (start 20 20) (end 25 20) (width 0.10) (layer "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000020"))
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

// req: REQ_OUT_188
#[test]
fn req_out_188_imported_findings_become_navigable_markers_at_their_positions() {
    let dir = TempDir::new("req188");
    let pcb_path = write_board_with_violations(dir.path());
    let findings_path = dir.path().join("external_findings.json");

    let json = r#"{
  "version": 1,
  "findings": [
    {
      "id": "EXT-001",
      "severity": "error",
      "title": "Acid trap",
      "description": "Acute angle between traces may trap etchant",
      "layer": "F.Cu",
      "position": { "x_mm": 12.5, "y_mm": 18.25 },
      "source": "dfm-checker"
    },
    {
      "id": "EXT-002",
      "severity": "warning",
      "title": "Sliver",
      "description": "Solder mask sliver below minimum width",
      "layer": "B.Cu",
      "outline": [
        { "x_mm": 30.0, "y_mm": 40.0 },
        { "x_mm": 32.0, "y_mm": 40.0 },
        { "x_mm": 32.0, "y_mm": 44.0 },
        { "x_mm": 30.0, "y_mm": 44.0 }
      ],
      "source": "dfm-checker"
    }
  ]
}"#;
    std::fs::write(&findings_path, json).unwrap();

    let mut eng = Engine::new();
    eng.open(&pcb_path).unwrap();

    let hist_before = eng.s().unwrap().history().len();
    eng.import_findings(&findings_path).unwrap();
    assert_eq!(
        eng.s().unwrap().history().len(),
        hist_before,
        "importing findings must not create an undo step"
    );

    let snap = eng.snapshot().unwrap();
    let store = markers::from_snapshot(&snap).expect("marker store attached");
    let ext: Vec<_> = store.iter().filter(|m| m.kind == "external").collect();
    assert_eq!(ext.len(), 2, "expected 2 external markers");

    let m1 = ext.iter().find(|m| m.rule == "Acid trap").expect("EXT-001 marker");
    assert_eq!(m1.pos, Point::mm(12.5, 18.25));
    assert_eq!(m1.layer, Some(LayerId::F_CU));
    assert_eq!(m1.severity, Severity::Error);

    let m2 = ext.iter().find(|m| m.rule == "Sliver").expect("EXT-002 marker");
    assert_eq!(m2.pos, Point::mm(31.0, 42.0));
    assert_eq!(m2.layer, Some(LayerId::B_CU));
    assert_eq!(m2.severity, Severity::Warning);
    assert_eq!(
        m2.boxes,
        vec![Rect::from_points(Point::mm(30.0, 40.0), Point::mm(32.0, 44.0))]
    );

    // Running ticad's own DRC must not mix external findings into DRC results
    // and must preserve imported external markers until cleared.
    let drc_viols = eng.drc_violations(None).unwrap();
    assert!(
        drc_viols.iter().all(|v| v.kind != "external"),
        "external findings must never be mixed into ticad DRC results"
    );
    let snap_after_drc = eng.snapshot().unwrap();
    let store_after_drc = markers::from_snapshot(&snap_after_drc).expect("marker store after DRC");
    assert_eq!(
        store_after_drc.iter().filter(|m| m.kind == "external").count(),
        2,
        "imported findings must stay after DRC runs until cleared"
    );

    // Clearing markers removes external findings too.
    eng.clear_markers(false).unwrap();
    let snap_cleared = eng.snapshot().unwrap();
    let store_cleared = markers::from_snapshot(&snap_cleared).expect("marker store after clear");
    assert_eq!(
        store_cleared.iter().filter(|m| m.kind == "external").count(),
        0,
        "clear_markers must clear imported findings"
    );
}

// req: REQ_OUT_189
#[test]
fn req_out_189_exported_findings_reimport_as_the_same_markers() {
    let dir = TempDir::new("req189");
    let pcb_path = write_board_with_violations(dir.path());
    let export_path = dir.path().join("exported_findings.json");

    let mut eng = Engine::new();
    eng.open(&pcb_path).unwrap();

    // Run DRC and record ticad's own markers.
    let viols = eng.drc_violations(None).unwrap();
    assert!(!viols.is_empty(), "expected violations on test board");
    let snap1 = eng.snapshot().unwrap();
    let orig_markers: Vec<_> = markers::from_snapshot(&snap1)
        .expect("marker store populated")
        .iter()
        .cloned()
        .collect();
    assert!(!orig_markers.is_empty());

    // Export ticad's violations, clear markers, then re-import.
    eng.export_findings(&export_path).unwrap();
    eng.clear_markers(false).unwrap();
    eng.import_findings(&export_path).unwrap();

    let snap2 = eng.snapshot().unwrap();
    let reimported: Vec<_> = markers::from_snapshot(&snap2)
        .expect("marker store after re-import")
        .iter()
        .filter(|m| m.kind == "external")
        .cloned()
        .collect();

    assert_eq!(
        reimported.len(),
        orig_markers.len(),
        "re-imported marker count must match exported violations"
    );

    let mut orig_sig: Vec<_> = orig_markers
        .iter()
        .map(|m| (m.pos, m.layer, format!("{:?}", m.severity), m.rule.clone()))
        .collect();
    orig_sig.sort();

    let mut reimp_sig: Vec<_> = reimported
        .iter()
        .map(|m| (m.pos, m.layer, format!("{:?}", m.severity), m.rule.clone()))
        .collect();
    reimp_sig.sort();

    assert_eq!(
        reimp_sig, orig_sig,
        "re-imported markers must match original positions, layers, severities, and rules"
    );
}

#[test]
fn malformed_file_rejected_with_reason() {
    let dir = TempDir::new("malformed");
    let pcb_path = write_board_with_violations(dir.path());

    let mut eng = Engine::new();
    eng.open(&pcb_path).unwrap();

    // Missing file.
    let err = eng.import_findings(&dir.path().join("does_not_exist.json")).unwrap_err();
    assert!(!err.0.is_empty(), "missing file must return an error reason");

    let cases = [
        ("invalid_json", "{not valid json"),
        ("wrong_version", r#"{"version": 99, "findings": []}"#),
        (
            "empty_id",
            r#"{"version": 1, "findings": [{"id": "", "severity": "error", "title": "T", "position": {"x_mm": 1.0, "y_mm": 2.0}, "source": "s"}]}"#,
        ),
        (
            "empty_title",
            r#"{"version": 1, "findings": [{"id": "1", "severity": "error", "title": "  ", "position": {"x_mm": 1.0, "y_mm": 2.0}, "source": "s"}]}"#,
        ),
        (
            "no_position_or_outline",
            r#"{"version": 1, "findings": [{"id": "1", "severity": "error", "title": "T", "source": "s"}]}"#,
        ),
        (
            "empty_outline",
            r#"{"version": 1, "findings": [{"id": "1", "severity": "error", "title": "T", "outline": [], "source": "s"}]}"#,
        ),
        (
            "out_of_range_coord",
            r#"{"version": 1, "findings": [{"id": "1", "severity": "error", "title": "T", "position": {"x_mm": 1e12, "y_mm": 0.0}, "source": "s"}]}"#,
        ),
        (
            "bad_severity",
            r#"{"version": 1, "findings": [{"id": "1", "severity": "critical", "title": "T", "position": {"x_mm": 1.0, "y_mm": 2.0}, "source": "s"}]}"#,
        ),
        (
            "bad_layer",
            r#"{"version": 1, "findings": [{"id": "1", "severity": "error", "title": "T", "layer": "NoSuchLayer", "position": {"x_mm": 1.0, "y_mm": 2.0}, "source": "s"}]}"#,
        ),
        (
            "duplicate_id",
            r#"{"version": 1, "findings": [{"id": "DUP", "severity": "error", "title": "T1", "position": {"x_mm": 1.0, "y_mm": 2.0}, "source": "s"}, {"id": "DUP", "severity": "warning", "title": "T2", "position": {"x_mm": 3.0, "y_mm": 4.0}, "source": "s"}]}"#,
        ),
    ];

    for (name, body) in cases {
        let p = dir.path().join(format!("{name}.json"));
        std::fs::write(&p, body).unwrap();
        let res = eng.import_findings(&p);
        assert!(res.is_err(), "case '{name}' must be rejected");
        let msg = res.unwrap_err().0;
        assert!(!msg.trim().is_empty(), "case '{name}' must include a reason");
    }
}
