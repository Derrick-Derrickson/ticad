//! T2.412: Violation record with rule, values, items, and stable key.

use std::collections::HashSet;
use std::path::Path;

use ticad_drc::check::{Ctx, Registry};
use ticad_drc::{DrcOptions, Severity, Violation, ViolationKey, ViolationState};
use ticad_geom::CopperIndex;
use ticad_model::*;
use ticad_sexpr::parse;

fn parse_board(src: &str) -> Board {
    read::from_sexpr(&parse(src).unwrap()).unwrap()
}

/// Synthetic board that triggers at least one violation from every ported DRC check:
/// clearance, shorting_items, hole_clearance, copper_edge_clearance, track_width,
/// via_diameter, annular_width, drill_out_of_range, hole_to_hole, starved_thermal,
/// silk_edge_clearance, silk_over_copper, unconnected_items.
fn all_checks_board() -> Board {
    let src = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers
    (0 "F.Cu" signal)
    (1 "In1.Cu" signal)
    (2 "In2.Cu" signal)
    (31 "B.Cu" signal)
    (37 "F.SilkS" user "F.Silkscreen")
    (44 "Edge.Cuts" user)
  )
  (setup
    (pad_to_mask_clearance 0)
  )
  (net 0 "")
  (net 1 "N1")
  (net 2 "N2")
  (net 3 "N3")
  (net 4 "N4")

  ;; Board outline: 0..50 x 0..50 mm
  (gr_rect (start 0 0) (end 50 50) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000001"))

  ;; 1. clearance: two tracks on F.Cu, N1 and N2, gap 0.05 mm (< 0.2 mm)
  (segment (start 10 10) (end 15 10) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000010"))
  (segment (start 10 10.30) (end 15 10.30) (width 0.25) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000011"))

  ;; 2. shorting_items: two overlapping parallel tracks on F.Cu, N1 and N2 (their centrelines do
  ;; not cross, so KiCad reports a short rather than tracks_crossing)
  (segment (start 20 10) (end 24 10) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000012"))
  (segment (start 20 10.1) (end 24 10.1) (width 0.25) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000013"))

  ;; 3. copper_edge_clearance: track at x=0.1 mm from left edge (width 0.2 -> gap 0.0)
  (segment (start 0.1 20) (end 0.1 25) (width 0.2) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000014"))

  ;; 4. track_width: thin track 0.05 mm (< 0.1 mm)
  (segment (start 10 20) (end 15 20) (width 0.05) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000015"))

  ;; 5. via_diameter + drill_out_of_range + annular_width: tiny via size 0.2, drill 0.18
  (via (at 30 10) (size 0.2) (drill 0.18) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000020"))

  ;; 6. hole_to_hole: two vias close together (center dist 0.6, drill 0.4 -> hole gap 0.2 < 0.25)
  (via (at 30 20) (size 0.5) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000021"))
  (via (at 30.6 20) (size 0.5) (drill 0.4) (layers "F.Cu" "B.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000022"))

  ;; 6b. hole_clearance: via with unused layers removed (hole-only on In1.Cu) next to an In1.Cu track
  (via (at 25 20) (size 0.8) (drill 0.6) (layers "F.Cu" "B.Cu") (remove_unused_layers) (net 2) (uuid "00000000-0000-0000-0000-000000000026"))
  (segment (start 25 20.4) (end 27 20.4) (width 0.2) (layer "In1.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000027"))

  ;; 7. footprint with pad (for unconnected_items, silk_over_copper)
  (footprint "L:X" (layer "F.Cu") (at 40 10) (uuid "00000000-0000-0000-0000-000000000030")
    (pad "1" smd rect (at 0 0) (size 1.0 1.0) (layers "F.Cu" "F.Mask") (net 3 "N3") (uuid "00000000-0000-0000-0000-000000000031"))
    (pad "2" smd rect (at 5 0) (size 1.0 1.0) (layers "F.Cu" "F.Mask") (net 3 "N3") (uuid "00000000-0000-0000-0000-000000000032"))
    ;; silk_over_copper: silk line right across pad 1
    (fp_line (start -0.5 0) (end 0.5 0) (stroke (width 0.12) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000033"))
  )

  ;; 8. silk_edge_clearance: silk line crossing board edge at x=0
  (gr_line (start -0.5 30) (end 1.0 30) (stroke (width 0.12) (type solid)) (layer "F.SilkS") (uuid "00000000-0000-0000-0000-000000000040"))

  ;; 9. starved_thermal: zone on N4 with thermal pad having only 1 spoke
  (footprint "L:T" (layer "F.Cu") (at 10 40) (uuid "00000000-0000-0000-0000-000000000050")
    (pad "1" thru_hole circle (at 0 0) (size 1.5 1.5) (drill 0.8) (layers "*.Cu") (net 4 "N4") (uuid "00000000-0000-0000-0000-000000000051"))
  )
  (zone (net 4) (net_name "N4") (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000052")
    (connect_pads (clearance 0.2))
    (min_thickness 0.25)
    (fill yes (thermal_gap 0.3) (thermal_bridge_width 0.3))
    (polygon (pts (xy 9.85 37) (xy 10.15 37) (xy 10.15 39.8) (xy 9.85 39.8)))
    (filled_polygon (layer "F.Cu") (pts (xy 9.85 37) (xy 10.15 37) (xy 10.15 39.8) (xy 9.85 39.8)))
  )
)"#;
    let mut b = parse_board(src);
    let r = std::sync::Arc::make_mut(&mut b.rules);
    r.min_clearance = 200_000;
    r.min_copper_edge_clearance = 300_000;
    r.min_track_width = 150_000;
    r.min_via_diameter = 400_000;
    r.via_drill = 300_000;
    r.min_annular_ring = 100_000;
    r.min_hole_clearance = 250_000;
    r.min_hole_to_hole = 250_000;
    r.min_silk_clearance = 100_000;
    b
}

// req: REQ_RUL_156
#[test]
fn req_rul_156_violation_states_rule_name_rule_value_measured_value_objects_and_layer() {
    let b = all_checks_board();
    let idx = CopperIndex::build(&b);
    let opts = DrcOptions::default();
    let reg = Registry::default_checks();
    let violations = reg.run(&Ctx::new(&b, &idx, &opts), None);

    let expected_kinds = [
        "clearance",
        "shorting_items",
        "hole_clearance",
        "copper_edge_clearance",
        "track_width",
        "via_diameter",
        "annular_width",
        "drill_out_of_range",
        "hole_to_hole",
        "starved_thermal",
        "silk_edge_clearance",
        "silk_over_copper",
        "unconnected_items",
    ];

    for kind in expected_kinds {
        let v = violations
            .iter()
            .find(|v| v.kind == kind)
            .unwrap_or_else(|| panic!("expected at least one '{kind}' violation; got: {:?}", violations.iter().map(|x| x.kind).collect::<Vec<_>>()));

        assert_eq!(v.check_id(), kind);
        assert!(!v.rule.trim().is_empty(), "{kind}: rule name must be non-empty");
        assert!(!v.items.is_empty(), "{kind}: items must be non-empty");
        assert_eq!(
            v.item_uuids.len(),
            v.items.len(),
            "{kind}: item_uuids must match items"
        );
        assert!(
            v.item_uuids.iter().all(|u| !u.is_empty()),
            "{kind}: every item must have a non-empty UUID: {:?}",
            v.item_uuids
        );
        assert!(v.actual.is_some(), "{kind}: measured value (actual) must be present");
        if kind != "unconnected_items" {
            assert!(v.required.is_some(), "{kind}: rule value (required) must be present");
        }
        if !matches!(kind, "hole_to_hole" | "unconnected_items" | "drill_out_of_range" | "via_diameter" | "annular_width") {
            assert!(v.layer.is_some(), "{kind}: layer must be present");
        }
        assert_eq!(v.state, ViolationState::Open, "{kind}: default state is Open");
        assert_ne!(v.severity, Severity::Ignore, "{kind}: reported violation is not Ignore");

        let desc = v.describe();
        assert!(!desc.contains('\n'), "{kind}: describe() must be one line: {desc}");
        assert!(desc.contains(&v.rule), "{kind}: describe() must state rule name: {desc}");
        if kind == "starved_thermal" {
            assert!(desc.contains("spokes"), "{kind}: starved_thermal describe() should state spokes: {desc}");
        } else {
            // UIG-124 (space before unit) and UIG-126 (4 decimals for mm)
            assert!(desc.contains(" mm"), "{kind}: describe() must use ' mm' unit (UIG-124): {desc}");
        }
        if let Some(layer) = v.layer {
            assert!(desc.contains(&layer.to_string()), "{kind}: describe() must state layer {layer}: {desc}");
        }
    }
}

#[test]
fn violation_key_stable_across_reload_and_rerun() {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards/interf_u");
    let src_pcb = src_dir.join("interf_u.kicad_pcb");
    let b = ticad_model::load(&src_pcb).unwrap().0;
    let idx1 = CopperIndex::build(&b);
    let opts = DrcOptions::default();
    let reg = Registry::default_checks();
    let v1 = reg.run(&Ctx::new(&b, &idx1, &opts), None);
    assert!(!v1.is_empty(), "expected violations on interf_u");

    let keys1: Vec<ViolationKey> = v1.iter().map(Violation::key).collect();

    // Copy the board and its companion project/rule files to a temp directory, reload, and re-run DRC.
    let tmp_dir = std::env::temp_dir().join(format!("ticad_drc_t2412_{}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    for entry in std::fs::read_dir(&src_dir).unwrap().flatten() {
        let p = entry.path();
        if p.is_file()
            && let Some(name) = p.file_name()
        {
            std::fs::copy(&p, tmp_dir.join(name)).unwrap();
        }
    }
    let reloaded = ticad_model::load(tmp_dir.join("interf_u.kicad_pcb")).unwrap().0;
    let _ = std::fs::remove_dir_all(&tmp_dir);

    let idx2 = CopperIndex::build(&reloaded);
    let v2 = reg.run(&Ctx::new(&reloaded, &idx2, &opts), None);
    let keys2: Vec<ViolationKey> = v2.iter().map(Violation::key).collect();

    assert_eq!(keys1.len(), keys2.len(), "violation count changed across reload");
    let set1: HashSet<&ViolationKey> = keys1.iter().collect();
    let set2: HashSet<&ViolationKey> = keys2.iter().collect();
    assert_eq!(set1, set2, "ViolationKey set must be identical across save/reload/rerun");
}

#[test]
fn describe_follows_uig_124_and_uig_126() {
    let b = all_checks_board();
    let idx = CopperIndex::build(&b);
    let v = Registry::default_checks().run(&Ctx::new(&b, &idx, &DrcOptions::default()), None);
    let c = v.iter().find(|x| x.kind == "clearance").expect("clearance violation");
    let desc = c.describe();
    assert!(!desc.contains('\n'));
    // 200_000 nm = 0.2000 mm (UIG-126: 4 decimals, UIG-124: space before unit)
    assert!(desc.contains("0.2000 mm"), "expected '0.2000 mm' in {desc}");
    assert!(desc.contains("F.Cu"), "expected 'F.Cu' in {desc}");
}

// req: REQ_RUL_156
#[test]
fn custom_rule_sets_violation_rule_name_and_severity() {
    let src = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "HV")
  (net 2 "GND")
  (gr_rect (start 0 0) (end 40 40) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts") (uuid "00000000-0000-0000-0000-000000000101"))
  ;; Track on HV (width 0.25 mm; board min is 0.1 mm, custom rule requires 0.5 mm with warning)
  (segment (start 10 10) (end 20 10) (width 0.25) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-000000000102"))
  ;; Track on GND (gap 0.30 mm; board min is 0.2 mm, custom rule requires 0.6 mm with warning)
  (segment (start 10 10.55) (end 20 10.55) (width 0.25) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-000000000103"))
)"#;
    let mut b = parse_board(src);
    {
        let r = std::sync::Arc::make_mut(&mut b.rules);
        r.min_track_width = 100_000;
        r.min_clearance = 200_000;
    }
    b.custom_rules = concat!(
        "(rule \"HV_min_width\" (severity warning) (constraint track_width (min 0.5mm)) (condition \"A.NetName == 'HV'\"))\n",
        "(rule \"HV_clearance\" (severity warning) (constraint clearance (min 0.6mm)) (condition \"A.NetName == 'HV'\"))\n",
    )
    .to_owned();

    let idx = CopperIndex::build(&b);
    let violations = Registry::default_checks().run(&Ctx::new(&b, &idx, &DrcOptions::default()), None);

    let tw = violations.iter().find(|v| v.kind == "track_width").expect("expected track_width violation");
    assert_eq!(tw.rule, "HV_min_width");
    assert_eq!(tw.severity, Severity::Warning);
    assert!(tw.describe().contains("HV_min_width"), "describe() must name rule: {}", tw.describe());

    let cl = violations.iter().find(|v| v.kind == "clearance").expect("expected clearance violation");
    assert_eq!(cl.rule, "HV_clearance");
    assert_eq!(cl.severity, Severity::Warning);
    assert!(cl.describe().contains("HV_clearance"), "describe() must name rule: {}", cl.describe());
}
