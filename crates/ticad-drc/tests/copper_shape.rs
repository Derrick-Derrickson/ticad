//! T2.505: Minimum connection width (REQ_RUL_058), slivers and acid traps (REQ_RUL_059).

use ticad_drc::{DrcOptions, Violation};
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

// req: REQ_RUL_058
#[test]
fn req_rul_058_zone_neck_narrower_than_minimum_connection_width_flagged() {
    // Two 2mm x 2mm copper zone pads joined by a 0.15mm wide zone neck (below 0.30mm min).
    // A second net has a 0.50mm wide zone neck (above 0.30mm min) and must not be flagged.
    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "PWR")
  (net 2 "WIDE")
  (gr_rect (start -10 -10) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  (zone (net 1) (net_name "PWR") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000101")
    (min_thickness 0.05)
    (fill yes (thermal_gap 0.2) (thermal_bridge_width 0.3))
    (polygon (pts (xy 0 0) (xy 5 0) (xy 5 2) (xy 0 2)))
    (filled_polygon (layer "F.Cu") (pts
      (xy 0 0) (xy 2 0) (xy 2 0.925) (xy 3 0.925) (xy 3 0)
      (xy 5 0) (xy 5 2) (xy 3 2) (xy 3 1.075) (xy 2 1.075) (xy 2 2) (xy 0 2)
    ))
  )

  (zone (net 2) (net_name "WIDE") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000102")
    (min_thickness 0.05)
    (fill yes (thermal_gap 0.2) (thermal_bridge_width 0.3))
    (polygon (pts (xy 0 5) (xy 5 5) (xy 5 7) (xy 0 7)))
    (filled_polygon (layer "F.Cu") (pts
      (xy 0 5) (xy 2 5) (xy 2 5.75) (xy 3 5.75) (xy 3 5)
      (xy 5 5) (xy 5 7) (xy 3 7) (xy 3 6.25) (xy 2 6.25) (xy 2 7) (xy 0 7)
    ))
  )
)
"#;
    let mut b = board_from_sexpr(src);
    b.custom_rules = r#"(version 1)
(rule "min_conn"
  (constraint connection_width (min 0.3mm)))
"#
    .to_owned();

    let hits: Vec<Violation> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "connection_width")
        .collect();

    assert_eq!(hits.len(), 1, "expected exactly 1 connection_width violation, got: {hits:?}");
    let v = &hits[0];
    assert_eq!(v.required, Some(300_000));
    assert_eq!(v.item_uuids, vec!["00000000-0000-0000-0000-000000000101".to_owned()]);
    assert!(
        (v.pos.x - 2_500_000).abs() <= 1_000_000 && (v.pos.y - 1_000_000).abs() <= 500_000,
        "expected violation near neck (2.5mm, 1.0mm), got {:?}",
        v.pos
    );
}

// req: REQ_RUL_059
#[test]
fn req_rul_059_sliver_and_acute_angle_feature_flagged() {
    // Net 1 has a thin 0.08mm sliver protruding from a 2mm x 2mm copper block.
    // Net 2 has a 2mm x 2mm copper block with a sharp ~28 degree acute wedge tip.
    // Net 3 has two wide blocks meeting at a ~28 degree acute notch (acid trap).
    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "SLIVER_NET")
  (net 2 "ACUTE_TIP_NET")
  (net 3 "ACUTE_NOTCH_NET")
  (gr_rect (start -10 -10) (end 30 30) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  (zone (net 1) (net_name "SLIVER_NET") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000201")
    (min_thickness 0.05)
    (fill yes (thermal_gap 0.2) (thermal_bridge_width 0.3))
    (polygon (pts (xy 0 0) (xy 4 0) (xy 4 2) (xy 0 2)))
    (filled_polygon (layer "F.Cu") (pts
      (xy 0 0) (xy 2 0) (xy 2 0.96) (xy 3.5 0.96) (xy 3.5 1.04) (xy 2 1.04) (xy 2 2) (xy 0 2)
    ))
  )

  (zone (net 2) (net_name "ACUTE_TIP_NET") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000202")
    (min_thickness 0.05)
    (fill yes (thermal_gap 0.2) (thermal_bridge_width 0.3))
    (polygon (pts (xy 0 5) (xy 4 5) (xy 4 7) (xy 0 7)))
    (filled_polygon (layer "F.Cu") (pts
      (xy 0 5) (xy 2 5) (xy 4 5.5) (xy 2 6.5) (xy 2 7) (xy 0 7)
    ))
  )

  (zone (net 3) (net_name "ACUTE_NOTCH_NET") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000203")
    (min_thickness 0.05)
    (fill yes (thermal_gap 0.2) (thermal_bridge_width 0.3))
    (polygon (pts (xy 0 10) (xy 4 10) (xy 4 14) (xy 0 14)))
    (filled_polygon (layer "F.Cu") (pts
      (xy 0 10) (xy 4 10) (xy 4 11) (xy 2 12) (xy 4 13) (xy 4 14) (xy 0 14)
    ))
  )
)
"#;
    let mut b = board_from_sexpr(src);
    b.custom_rules = r#"(version 1)
(rule "min_sliver"
  (constraint copper_sliver (min 0.2mm)))
"#
    .to_owned();

    let hits: Vec<Violation> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "copper_sliver")
        .collect();

    assert!(
        hits.iter().any(|v| v.item_uuids.contains(&"00000000-0000-0000-0000-000000000201".to_owned())),
        "expected sliver violation for SLIVER_NET, got: {hits:?}"
    );
    assert!(
        hits.iter().any(|v| v.item_uuids.contains(&"00000000-0000-0000-0000-000000000202".to_owned())),
        "expected acute-tip violation for ACUTE_TIP_NET, got: {hits:?}"
    );
    assert!(
        hits.iter().any(|v| v.item_uuids.contains(&"00000000-0000-0000-0000-000000000203".to_owned())),
        "expected acute-notch (acid trap) violation for ACUTE_NOTCH_NET, got: {hits:?}"
    );
}

#[test]
fn wide_copper_not_flagged() {
    // Wide 2mm x 2mm zone with 90-degree and 45-degree chamfered corners, a 0.5mm wide track,
    // and a 0.6mm zone neck — all well above connection_width (0.3mm) and copper_sliver (0.2mm).
    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "CLEAN")
  (gr_rect (start -10 -10) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  (zone (net 1) (net_name "CLEAN") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000301")
    (min_thickness 0.2)
    (fill yes (thermal_gap 0.2) (thermal_bridge_width 0.3))
    (polygon (pts (xy 0 0) (xy 6 0) (xy 6 3) (xy 0 3)))
    (filled_polygon (layer "F.Cu") (pts
      (xy 0 0) (xy 2 0) (xy 2 0.7) (xy 3 0.7) (xy 3 0)
      (xy 5.5 0) (xy 6 0.5) (xy 6 2) (xy 3 2) (xy 3 1.3) (xy 2 1.3) (xy 2 2) (xy 0 2)
    ))
  )
  (segment (start 1 1) (end 8 1) (width 0.5) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000302"))
  (segment (start 8 1) (end 10 3) (width 0.5) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000303"))
)
"#;
    let mut b = board_from_sexpr(src);
    b.custom_rules = r#"(version 1)
(rule "min_conn"
  (constraint connection_width (min 0.3mm)))
(rule "min_sliver"
  (constraint copper_sliver (min 0.2mm)))
"#
    .to_owned();

    let hits: Vec<Violation> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "connection_width" || v.kind == "copper_sliver")
        .collect();

    assert!(hits.is_empty(), "expected no copper shape violations on wide copper, got: {hits:?}");
}

#[test]
fn copper_shape_order_identical_at_1_and_8_threads() {
    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "N1")
  (net 2 "N2")
  (net 3 "N3")
  (gr_rect (start -10 -10) (end 30 30) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  (zone (net 1) (net_name "N1") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000401")
    (min_thickness 0.05)
    (fill yes (thermal_gap 0.2) (thermal_bridge_width 0.3))
    (polygon (pts (xy 0 0) (xy 5 0) (xy 5 2) (xy 0 2)))
    (filled_polygon (layer "F.Cu") (pts
      (xy 0 0) (xy 2 0) (xy 2 0.925) (xy 3 0.925) (xy 3 0)
      (xy 5 0) (xy 5 2) (xy 3 2) (xy 3 1.075) (xy 2 1.075) (xy 2 2) (xy 0 2)
    ))
  )
  (zone (net 2) (net_name "N2") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000402")
    (min_thickness 0.05)
    (fill yes (thermal_gap 0.2) (thermal_bridge_width 0.3))
    (polygon (pts (xy 0 5) (xy 4 5) (xy 4 7) (xy 0 7)))
    (filled_polygon (layer "F.Cu") (pts
      (xy 0 5) (xy 2 5) (xy 2 5.96) (xy 3.5 5.96) (xy 3.5 6.04) (xy 2 6.04) (xy 2 7) (xy 0 7)
    ))
  )
  (zone (net 3) (net_name "N3") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000403")
    (min_thickness 0.05)
    (fill yes (thermal_gap 0.2) (thermal_bridge_width 0.3))
    (polygon (pts (xy 0 10) (xy 4 10) (xy 4 12) (xy 0 12)))
    (filled_polygon (layer "F.Cu") (pts
      (xy 0 10) (xy 2 10) (xy 4 10.5) (xy 2 11.5) (xy 2 12) (xy 0 12)
    ))
  )
)
"#;
    let mut b = board_from_sexpr(src);
    b.custom_rules = r#"(version 1)
(rule "min_conn"
  (constraint connection_width (min 0.3mm)))
(rule "min_sliver"
  (constraint copper_sliver (min 0.2mm)))
"#
    .to_owned();

    let run_threads = |n: usize| -> Vec<Violation> {
        rayon::ThreadPoolBuilder::new()
            .num_threads(n)
            .build()
            .unwrap()
            .install(|| run_drc(&b))
    };

    let t1 = run_threads(1);
    let t8 = run_threads(8);
    assert_eq!(t1, t8, "1-thread and 8-thread DRC results must be identical");
    assert!(t1.iter().any(|v| v.kind == "connection_width"));
    assert!(t1.iter().any(|v| v.kind == "copper_sliver"));
}

#[test]
fn board_setup_min_connection_and_min_sliver_work_without_custom_rules() {
    let dir = std::env::temp_dir().join(format!("ticad-copper-shape-pro-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pcb_path = dir.join("board.kicad_pcb");
    let pro_path = dir.join("board.kicad_pro");

    let pcb = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "PWR")
  (gr_rect (start -10 -10) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))
  (zone (net 1) (net_name "PWR") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000501")
    (min_thickness 0.05)
    (fill yes (thermal_gap 0.2) (thermal_bridge_width 0.3))
    (polygon (pts (xy 0 0) (xy 5 0) (xy 5 2) (xy 0 2)))
    (filled_polygon (layer "F.Cu") (pts
      (xy 0 0) (xy 2 0) (xy 2 0.925) (xy 3 0.925) (xy 3 0)
      (xy 5 0) (xy 5 2) (xy 3 2) (xy 3 1.075) (xy 2 1.075) (xy 2 2) (xy 0 2)
    ))
  )
)
"#;
    let pro = r#"{
  "board": {
    "design_settings": {
      "rules": {
        "min_connection": 0.3
      }
    }
  }
}
"#;
    std::fs::write(&pcb_path, pcb).unwrap();
    std::fs::write(&pro_path, pro).unwrap();

    let (mut b, _) = ticad_model::read::load(&pcb_path).unwrap();
    assert_eq!(b.rules.min_connection, 300_000);
    assert!(b.custom_rules.trim().is_empty());

    let conn_hits: Vec<Violation> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "connection_width")
        .collect();
    assert_eq!(conn_hits.len(), 1, "expected min_connection from .kicad_pro to flag neck, got: {conn_hits:?}");
    let actual = conn_hits[0].actual.expect("measured actual width");
    assert!((actual - 150_000).abs() <= 5_000, "expected measured neck ~150_000 nm, got {actual}");

    std::sync::Arc::make_mut(&mut b.rules).min_sliver = 200_000;
    let sliver_hits: Vec<Violation> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "copper_sliver")
        .collect();
    assert!(
        sliver_hits.iter().any(|v| v.kind == "copper_sliver"),
        "expected b.rules.min_sliver to flag narrow neck/sliver, got: {sliver_hits:?}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn track_pad_overlap_and_exact_min_neck_not_flagged() {
    // 1) A 0.1mm track ending 0.025mm inside a pad (chord ~0.0866mm) must not be flagged under
    //    connection_width (min_connection = 0.0969mm), matching KiCad's zone-neck semantics.
    // 2) A zone neck at the exact minimum width (0.300mm) must not be flagged due to tessellation.
    let src = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "SIG")
  (net 2 "PWR")
  (gr_rect (start -10 -10) (end 20 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000099"))

  (footprint "R_0402" (layer "F.Cu") (at 10.295 5)
    (pad "1" smd roundrect (at 0 0) (size 0.59 0.64) (roundrect_rratio 0.25) (layers "F.Cu") (net 1 "SIG") (uuid "00000000-0000-0000-0000-000000000601"))
  )
  (segment (start 9.0 5.0) (end 9.975 5.0) (width 0.1) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000602"))

  (zone (net 2) (net_name "PWR") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000603")
    (min_thickness 0.05)
    (fill yes (thermal_gap 0.2) (thermal_bridge_width 0.3))
    (polygon (pts (xy 0 0) (xy 5 0) (xy 5 2) (xy 0 2)))
    (filled_polygon (layer "F.Cu") (pts
      (xy 0 0) (xy 2 0) (xy 2 0.85) (xy 3 0.85) (xy 3 0)
      (xy 5 0) (xy 5 2) (xy 3 2) (xy 3 1.15) (xy 2 1.15) (xy 2 2) (xy 0 2)
    ))
  )
)
"#;
    let mut b = board_from_sexpr(src);
    std::sync::Arc::make_mut(&mut b.rules).min_connection = 300_000;
    let hits: Vec<Violation> = run_drc(&b)
        .into_iter()
        .filter(|v| v.kind == "connection_width")
        .collect();
    assert!(hits.is_empty(), "expected no connection_width false positives, got: {hits:?}");
}
