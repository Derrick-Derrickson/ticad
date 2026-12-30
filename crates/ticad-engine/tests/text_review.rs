//! T5.081: violation values in the `drc` reply carry the unit of their check.

use ticad_engine::Engine;

const BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "SIG")
  (gr_rect (start 0 0) (end 40 40) (stroke (width 0.1) (type default)) (fill none) (layer "Edge.Cuts") (uuid "edge-0001"))
  (segment (start 10 10) (end 15 10) (width 0.25) (layer "F.Cu") (net 1) (uuid "trk-0001"))
  (segment (start 15 10) (end 14 12) (width 0.25) (layer "F.Cu") (net 1) (uuid "trk-0002"))
)
"#;

#[test]
fn violation_texts_in_drc_reply_give_angles_in_degrees() {
    let dir = std::env::temp_dir().join(format!("ticad_text_review_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("board.kicad_pcb");
    std::fs::write(&path, BOARD).unwrap();
    std::fs::write(dir.join("board.kicad_dru"), "(version 1)\n(rule angles (constraint track_angle (min 90deg)))\n").unwrap();
    let mut engine = Engine::new();
    let report = engine.open(&path).and_then(|_| engine.drc(None, 20));
    drop(engine);
    let _ = std::fs::remove_dir_all(&dir);

    let report = report.unwrap();
    let line = report.lines().find(|l| l.contains(" track_angle @")).unwrap_or_else(|| panic!("{report}"));
    assert!(line.contains(" need 90.0° have ") && line.contains("° :: "), "{line}");
}
