//! T2.520: Starved thermals (REQ_RUL_098) and isolated copper islands (REQ_RUL_099).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

use ticad_drc::check::{Ctx, Registry};
use ticad_drc::{DrcOptions, Severity, Violation};
use ticad_geom::CopperIndex;
use ticad_model::Board;

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_pour_drc_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn parse_board(src: &str) -> Board {
    ticad_model::read::from_sexpr(&ticad_sexpr::parse(src).unwrap()).unwrap()
}

fn run_default(b: &Board) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    let opts = DrcOptions::default();
    Registry::default_checks().run(&Ctx::new(b, &idx, &opts), None)
}

// req: REQ_RUL_098
#[test]
fn req_rul_098_pad_with_fewer_spokes_than_minimum_flagged() {
    // Pad at (10, 40), radius 0.75 mm; thermal_gap 0.3 mm -> mid_gap outline at radius 0.90 mm.
    // Starved zone has 1 spoke reaching into the pad; healthy zone has 2 spokes (minimum = 2).
    let src = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "N1")
  (net 2 "N2")
  (gr_rect (start 0 0) (end 60 60) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))

  (footprint "L:T" (layer "F.Cu") (at 10 40) (uuid "00000000-0000-0000-0000-000000000010")
    (pad "1" thru_hole circle (at 0 0) (size 1.5 1.5) (drill 0.8) (layers "*.Cu") (net 1 "N1") (uuid "00000000-0000-0000-0000-000000000011"))
  )
  (zone (net 1) (net_name "N1") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000012")
    (connect_pads (clearance 0.2))
    (min_thickness 0.25)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3))
    (polygon (pts (xy 9.85 37) (xy 10.15 37) (xy 10.15 39.8) (xy 9.85 39.8)))
    (filled_polygon (layer "F.Cu") (pts (xy 9.85 37) (xy 10.15 37) (xy 10.15 39.8) (xy 9.85 39.8)))
  )

  (footprint "L:T" (layer "F.Cu") (at 30 40) (uuid "00000000-0000-0000-0000-000000000020")
    (pad "1" thru_hole circle (at 0 0) (size 1.5 1.5) (drill 0.8) (layers "*.Cu") (net 2 "N2") (uuid "00000000-0000-0000-0000-000000000021"))
  )
  (zone (net 2) (net_name "N2") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000022")
    (connect_pads (clearance 0.2))
    (min_thickness 0.25)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3))
    (polygon (pts (xy 29.85 37) (xy 30.15 37) (xy 30.15 43) (xy 29.85 43)))
    (filled_polygon (layer "F.Cu") (pts (xy 29.85 37) (xy 30.15 37) (xy 30.15 39.8) (xy 29.85 39.8)))
    (filled_polygon (layer "F.Cu") (pts (xy 29.85 40.2) (xy 30.15 40.2) (xy 30.15 43) (xy 29.85 43)))
  )
)"#;
    let b = parse_board(src);
    let viols = run_default(&b);
    let starved: Vec<&Violation> = viols.iter().filter(|v| v.kind == "starved_thermal").collect();
    assert_eq!(starved.len(), 1, "expected 1 starved thermal, got {starved:?}");
    assert_eq!(starved[0].required, Some(2));
    assert_eq!(starved[0].actual, Some(1));
    assert!(
        starved[0].item_uuids.contains(&"00000000-0000-0000-0000-000000000011".to_owned()),
        "expected starved pad uuid in {:?}",
        starved[0].item_uuids
    );
}

// req: REQ_RUL_099
#[test]
fn req_rul_099_unconnected_fill_island_flagged() {
    // Zone 1 has two fill polygons on F.Cu:
    // - one covering the pad of net GND at (10, 10) (connected -> not flagged)
    // - one at (30..35, 10..15) with no pad, track, or via of net GND (isolated -> flagged)
    // Zone 2 has no net (net 0) and must not be flagged as an isolated copper island.
    let src = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "GND")
  (gr_rect (start 0 0) (end 50 50) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))

  (footprint "L:P" (layer "F.Cu") (at 10 10) (uuid "00000000-0000-0000-0000-000000000010")
    (pad "1" smd rect (at 0 0) (size 1.5 1.5) (layers "F.Cu") (net 1 "GND") (uuid "00000000-0000-0000-0000-000000000011"))
  )

  (zone (net 1) (net_name "GND") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000020")
    (connect_pads yes (clearance 0.2))
    (min_thickness 0.25)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3) (island_removal_mode 1))
    (polygon (pts (xy 5 5) (xy 40 5) (xy 40 20) (xy 5 20)))
    (filled_polygon (layer "F.Cu") (pts (xy 5 5) (xy 15 5) (xy 15 15) (xy 5 15)))
    (filled_polygon (layer "F.Cu") (pts (xy 30 10) (xy 35 10) (xy 35 15) (xy 30 15)))
  )

  (zone (net 0) (net_name "") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000030")
    (connect_pads (clearance 0.2))
    (min_thickness 0.25)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3) (island_removal_mode 1))
    (polygon (pts (xy 5 30) (xy 15 30) (xy 15 40) (xy 5 40)))
    (filled_polygon (layer "F.Cu") (pts (xy 5 30) (xy 15 30) (xy 15 40) (xy 5 40)))
  )
)"#;
    let b = parse_board(src);
    let viols = run_default(&b);
    let isolated: Vec<&Violation> = viols.iter().filter(|v| v.kind == "isolated_copper").collect();
    assert_eq!(isolated.len(), 1, "expected 1 isolated_copper violation, got {isolated:?}");
    assert_eq!(isolated[0].severity, Severity::Warning);
    assert_eq!(
        isolated[0].item_uuids,
        vec!["00000000-0000-0000-0000-000000000020".to_owned()]
    );
}

#[test]
fn kicad_agrees_on_both() {
    if Command::new("kicad-cli").arg("--version").output().is_err() {
        panic!("kicad-cli not found in PATH");
    }

    let pcb = r#"(kicad_pcb (version 20241229) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (setup
    (pad_to_mask_clearance 0)
  )
  (net 0 "")
  (net 1 "N1")
  (net 2 "N2")
  (net 3 "GND")
  (gr_rect (start 0 0) (end 80 80) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))

  (footprint "L:T" (layer "F.Cu") (at 15 40) (uuid "00000000-0000-0000-0000-000000000100")
    (pad "1" thru_hole circle (at 0 0) (size 1.5 1.5) (drill 0.8) (layers "*.Cu") (net 1 "N1") (uuid "00000000-0000-0000-0000-000000000101"))
    (pad "2" thru_hole circle (at 10 0) (size 1.5 1.5) (drill 0.8) (layers "*.Cu") (net 1 "N1") (uuid "00000000-0000-0000-0000-000000000102"))
  )
  (zone (net 1) (net_name "N1") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000103")
    (connect_pads (clearance 0.2))
    (min_thickness 0.25)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3))
    (polygon (pts (xy 14.85 37) (xy 15.15 37) (xy 15.15 39.8) (xy 14.85 39.8)))
    (filled_polygon (layer "F.Cu") (pts (xy 14.85 37) (xy 15.15 37) (xy 15.15 39.8) (xy 14.85 39.8)))
  )

  (footprint "L:T" (layer "F.Cu") (at 40 40) (uuid "00000000-0000-0000-0000-000000000200")
    (pad "1" thru_hole circle (at 0 0) (size 1.5 1.5) (drill 0.8) (layers "*.Cu") (net 2 "N2") (uuid "00000000-0000-0000-0000-000000000201"))
  )
  (zone (net 2) (net_name "N2") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000202")
    (connect_pads (clearance 0.2))
    (min_thickness 0.25)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3))
    (polygon (pts (xy 39.85 37) (xy 40.15 37) (xy 40.15 43) (xy 39.85 43)))
    (filled_polygon (layer "F.Cu") (pts (xy 39.85 37) (xy 40.15 37) (xy 40.15 39.8) (xy 39.85 39.8)))
    (filled_polygon (layer "F.Cu") (pts (xy 39.85 40.2) (xy 40.15 40.2) (xy 40.15 43) (xy 39.85 43)))
  )

  (footprint "L:P" (layer "F.Cu") (at 10 10) (uuid "00000000-0000-0000-0000-000000000300")
    (pad "1" smd rect (at 0 0) (size 1.5 1.5) (layers "F.Cu") (net 3 "GND") (uuid "00000000-0000-0000-0000-000000000301"))
  )
  (zone (net 3) (net_name "GND") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000302")
    (connect_pads yes (clearance 0.2))
    (min_thickness 0.25)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3) (island_removal_mode 1))
    (polygon (pts (xy 5 5) (xy 40 5) (xy 40 20) (xy 5 20)))
    (filled_polygon (layer "F.Cu") (pts (xy 5 5) (xy 15 5) (xy 15 15) (xy 5 15)))
    (filled_polygon (layer "F.Cu") (pts (xy 30 10) (xy 35 10) (xy 35 15) (xy 30 15)))
  )
)"#;

    let tmp = TempDir::new("kicad");
    let pcb_path = tmp.path().join("board.kicad_pcb");
    let out_path = tmp.path().join("drc.json");
    std::fs::write(&pcb_path, pcb).unwrap();

    let status = Command::new("kicad-cli")
        .args([
            "pcb",
            "drc",
            "--format",
            "json",
            "--severity-all",
            "--output",
            out_path.to_str().unwrap(),
            pcb_path.to_str().unwrap(),
        ])
        .status()
        .expect("run kicad-cli");
    assert!(status.success(), "kicad-cli failed: {status}");

    let kjson: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&out_path).unwrap()).unwrap();
    let kicad_by_type = |ty: &str| -> BTreeSet<String> {
        kjson["violations"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["type"].as_str() == Some(ty))
            .flat_map(|v| {
                v["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|i| i["uuid"].as_str().map(str::to_owned))
            })
            .collect()
    };

    let b = parse_board(pcb);
    let viols = run_default(&b);
    let ticad_by_type = |ty: &str| -> BTreeSet<String> {
        viols
            .iter()
            .filter(|v| v.kind == ty)
            .flat_map(|v| v.item_uuids.iter().cloned())
            .collect()
    };

    let k_starved = kicad_by_type("starved_thermal");
    let t_starved = ticad_by_type("starved_thermal");
    assert!(!k_starved.is_empty(), "expected KiCad starved_thermal");
    assert_eq!(t_starved, k_starved, "starved_thermal mismatch");

    let k_isolated = kicad_by_type("isolated_copper");
    let t_isolated = ticad_by_type("isolated_copper");
    assert!(!k_isolated.is_empty(), "expected KiCad isolated_copper");
    assert_eq!(t_isolated, k_isolated, "isolated_copper mismatch");
}

#[test]
fn same_net_fill_touching_connected_fill_not_flagged() {
    // Zone 1's fill covers the GND pad at (10, 10). Zone 2's fill (same net GND) has no pad,
    // track, or via of its own, but overlaps Zone 1's fill. Because `isolated_copper` uses
    // `ticad_conn::compute` cluster connectivity (matching KiCad), Zone 2's fill joins Zone 1's
    // connected cluster and is not flagged as an isolated copper island.
    let src = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "")
  (net 1 "GND")
  (gr_rect (start 0 0) (end 50 50) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))

  (footprint "L:P" (layer "F.Cu") (at 10 10) (uuid "00000000-0000-0000-0000-000000000010")
    (pad "1" smd rect (at 0 0) (size 1.5 1.5) (layers "F.Cu") (net 1 "GND") (uuid "00000000-0000-0000-0000-000000000011"))
  )

  (zone (net 1) (net_name "GND") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000020")
    (priority 1)
    (connect_pads yes (clearance 0.2))
    (min_thickness 0.25)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3) (island_removal_mode 1))
    (polygon (pts (xy 5 5) (xy 15 5) (xy 15 15) (xy 5 15)))
    (filled_polygon (layer "F.Cu") (pts (xy 5 5) (xy 15 5) (xy 15 15) (xy 5 15)))
  )

  (zone (net 1) (net_name "GND") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000021")
    (priority 0)
    (connect_pads yes (clearance 0.2))
    (min_thickness 0.25)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3) (island_removal_mode 1))
    (polygon (pts (xy 14 5) (xy 25 5) (xy 25 15) (xy 14 15)))
    (filled_polygon (layer "F.Cu") (pts (xy 14 5) (xy 25 5) (xy 25 15) (xy 14 15)))
  )
)"#;
    let b = parse_board(src);
    let viols = run_default(&b);
    let isolated: Vec<&Violation> = viols.iter().filter(|v| v.kind == "isolated_copper").collect();
    assert!(isolated.is_empty(), "expected no isolated_copper, got {isolated:?}");
}
