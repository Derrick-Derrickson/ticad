//! Acceptance tests for T2.564 mask, legend, via and hole plot options and single-layer boards
//! (REQ_OUT_012, REQ_OUT_013, REQ_OUT_014, REQ_BRD_059, ARCH_OUT_002).

use std::collections::BTreeMap;
use std::sync::Arc;
use ticad_fab::framework::{run_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_fab::gerber_read::{rasterise, read_flashes};
use ticad_model::Board;

fn run_gerber(board: &Board, settings: Settings) -> Result<BTreeMap<String, String>, String> {
    let reg = Registry::with_defaults();
    let snap = Snapshot::new(Arc::new(board.clone()), "board".to_string());
    let defs = vec![OutputDef {
        generator: "gerber".to_string(),
        settings,
        name: None,
    }];
    run_outputs(&snap, &reg, &defs, None).map(|files| {
        files
            .into_iter()
            .map(|f| (f.name, String::from_utf8(f.bytes).expect("utf-8 gerber")))
            .collect()
    })
}

fn pixel(
    img: &[u8],
    (x_mm, y_mm): (f64, f64),
    (x0, y0): (f64, f64),
    span: f64,
    (w, h): (u32, u32),
) -> u8 {
    let s = w as f64 / span;
    let ix = ((x_mm - x0) * s)
        .floor()
        .clamp(0.0, (w - 1) as f64) as usize;
    let iy = (h as f64 + (y0 - y_mm) * s)
        .floor()
        .clamp(0.0, (h - 1) as f64) as usize;
    img[iy * w as usize + ix]
}

// req: REQ_OUT_012
#[test]
fn req_out_012_legend_plotted_with_and_without_mask_subtraction() {
    let src = r#"(kicad_pcb (version 20240108) (generator ticad)
  (setup (pad_to_mask_clearance 0.1))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (36 "B.SilkS" user)
    (37 "F.SilkS" user)
    (38 "B.Mask" user)
    (39 "F.Mask" user)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (gr_rect (start 0 0) (end 30 20) (stroke (width 0.15) (type solid)) (layer "Edge.Cuts"))
  (footprint "lib:Pad" (layer "F.Cu") (at 15 10)
    (pad "1" smd rect (at 0 0) (size 4 4) (layers "F.Cu" "F.Mask"))
    (pad "2" smd rect (at 0 0) (size 4 4) (layers "B.Cu" "B.Mask"))
  )
  (gr_line (start 5 10) (end 25 10) (stroke (width 0.4) (type solid)) (layer "F.SilkS"))
  (gr_line (start 5 10) (end 25 10) (stroke (width 0.4) (type solid)) (layer "B.SilkS"))
)"#;
    let board = ticad_model::read::from_sexpr(&ticad_sexpr::parse(src).unwrap()).unwrap();

    // Without mask subtraction (default): silkscreen crosses right through the pad at (15, 10).
    let no_sub = run_gerber(&board, Settings::new()).expect("without mask subtraction");
    let f_raw = rasterise(&no_sub["board-F_Silkscreen.gbr"], 0.0, -20.0, 30.0, 300, 200);
    let b_raw = rasterise(&no_sub["board-B_Silkscreen.gbr"], 0.0, -20.0, 30.0, 300, 200);
    assert!(pixel(&f_raw, (15.0, -10.0), (0.0, -20.0), 30.0, (300, 200)) > 127);
    assert!(pixel(&f_raw, (7.0, -10.0), (0.0, -20.0), 30.0, (300, 200)) > 127);
    assert!(pixel(&b_raw, (15.0, -10.0), (0.0, -20.0), 30.0, (300, 200)) > 127);

    // With mask subtraction: mask opening is 4.2x4.2 around (15, 10), so (15, 10) is cleared,
    // while silkscreen outside the mask opening at (7, 10) and (23, 10) remains intact.
    let mut sub_settings = Settings::new();
    sub_settings.set("subtract_mask_from_legend", toml::Value::Boolean(true));
    let with_sub = run_gerber(&board, sub_settings).expect("with mask subtraction");
    let f_sub = rasterise(&with_sub["board-F_Silkscreen.gbr"], 0.0, -20.0, 30.0, 300, 200);
    let b_sub = rasterise(&with_sub["board-B_Silkscreen.gbr"], 0.0, -20.0, 30.0, 300, 200);
    assert_eq!(
        pixel(&f_sub, (15.0, -10.0), (0.0, -20.0), 30.0, (300, 200)),
        0,
        "front silkscreen inside mask opening must be subtracted"
    );
    assert!(
        pixel(&f_sub, (7.0, -10.0), (0.0, -20.0), 30.0, (300, 200)) > 127,
        "front silkscreen outside mask opening must remain"
    );
    assert!(
        pixel(&f_sub, (23.0, -10.0), (0.0, -20.0), 30.0, (300, 200)) > 127,
        "front silkscreen outside mask opening on right must remain"
    );
    assert_eq!(
        pixel(&b_sub, (15.0, -10.0), (0.0, -20.0), 30.0, (300, 200)),
        0,
        "back silkscreen inside mask opening must be subtracted"
    );
    assert!(
        pixel(&b_sub, (7.0, -10.0), (0.0, -20.0), 30.0, (300, 200)) > 127,
        "back silkscreen outside mask opening must remain"
    );
}

// req: REQ_OUT_013
#[test]
fn req_out_013_vias_and_non_plated_holes_included_or_excluded_per_layer() {
    let src = r#"(kicad_pcb (version 20240108) (generator ticad)
  (setup (pad_to_mask_clearance 0.1) (tenting (front no) (back no)))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (38 "B.Mask" user)
    (39 "F.Mask" user)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "SIG")
  (gr_rect (start 0 0) (end 30 20) (stroke (width 0.15) (type solid)) (layer "Edge.Cuts"))
  (footprint "lib:Holes" (layer "F.Cu") (at 10 10)
    (pad "" np_thru_hole circle (at 0 0) (size 3.2 3.2) (drill 3.2) (layers "*.Cu" "*.Mask"))
  )
  (via (at 20 10) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1))
)"#;
    let board = ticad_model::read::from_sexpr(&ticad_sexpr::parse(src).unwrap()).unwrap();

    // Default: vias included on F.Cu, B.Cu, F.Mask, B.Mask; NPTH included on F.Mask, B.Mask.
    let def_files = run_gerber(&board, Settings::new()).expect("default");
    assert_eq!(read_flashes(&def_files["board-F_Cu.gbr"]).len(), 1);
    assert_eq!(read_flashes(&def_files["board-B_Cu.gbr"]).len(), 1);
    assert_eq!(read_flashes(&def_files["board-F_Mask.gbr"]).len(), 2);
    assert_eq!(read_flashes(&def_files["board-B_Mask.gbr"]).len(), 2);

    // Exclude vias on F.Mask and B.Cu only; exclude NPTH on B.Mask only.
    let mut via_map = toml::map::Map::new();
    via_map.insert("F.Mask".into(), toml::Value::Boolean(false));
    via_map.insert("B.Cu".into(), toml::Value::Boolean(false));

    let mut npth_map = toml::map::Map::new();
    npth_map.insert("B.Mask".into(), toml::Value::Boolean(false));

    let mut per_layer = Settings::new();
    per_layer.set("include_vias", toml::Value::Table(via_map));
    per_layer.set("include_npth", toml::Value::Table(npth_map));

    let filtered = run_gerber(&board, per_layer).expect("per-layer inclusion");
    // F.Cu still has the via; B.Cu has it excluded.
    assert_eq!(read_flashes(&filtered["board-F_Cu.gbr"]).len(), 1);
    assert_eq!(read_flashes(&filtered["board-B_Cu.gbr"]).len(), 0);
    // F.Mask has only NPTH (via excluded); B.Mask has only the via (NPTH excluded).
    let f_mask_flashes = read_flashes(&filtered["board-F_Mask.gbr"]);
    assert_eq!(f_mask_flashes.len(), 1);
    assert!((f_mask_flashes[0].x_mm - 10.0).abs() < 1e-3);
    let b_mask_flashes = read_flashes(&filtered["board-B_Mask.gbr"]);
    assert_eq!(b_mask_flashes.len(), 1);
    assert!((b_mask_flashes[0].x_mm - 20.0).abs() < 1e-3);

    // Global false also excludes them on all layers.
    let mut global_off = Settings::new();
    global_off.set("include_vias", toml::Value::Boolean(false));
    global_off.set("include_npth", toml::Value::Boolean(false));
    let none = run_gerber(&board, global_off).expect("global off");
    assert_eq!(read_flashes(&none["board-F_Cu.gbr"]).len(), 0);
    assert_eq!(read_flashes(&none["board-F_Mask.gbr"]).len(), 0);
    assert_eq!(read_flashes(&none["board-B_Mask.gbr"]).len(), 0);
}

// req: REQ_OUT_014
#[test]
fn req_out_014_vias_on_mask_layers_follow_tenting_setting() {
    // Board has front tented, back untented; via 0 follows board default,
    // via 1 has per-via override opening front and tenting back.
    let src = r#"(kicad_pcb (version 20240108) (generator ticad)
  (setup (pad_to_mask_clearance 0.1) (tenting (front yes) (back no)))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (38 "B.Mask" user)
    (39 "F.Mask" user)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "SIG")
  (gr_rect (start 0 0) (end 30 20) (stroke (width 0.15) (type solid)) (layer "Edge.Cuts"))
  (via (at 10 10) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1))
  (via (at 20 10) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1))
)"#;
    let mut board = ticad_model::read::from_sexpr(&ticad_sexpr::parse(src).unwrap()).unwrap();
    board.vias[1].padstack.protection.top = Some(ticad_model::padstack::SideProtection {
        open: true,
        ..Default::default()
    });
    board.vias[1].padstack.protection.bottom = Some(ticad_model::padstack::SideProtection {
        open: false,
        ..Default::default()
    });

    // Following board + per-via settings:
    // F.Mask opens only via 1 (x=20); B.Mask opens only via 0 (x=10).
    let files = run_gerber(&board, Settings::new()).expect("board+via tenting");
    let f_flashes = read_flashes(&files["board-F_Mask.gbr"]);
    let b_flashes = read_flashes(&files["board-B_Mask.gbr"]);
    assert_eq!(f_flashes.len(), 1);
    assert!((f_flashes[0].x_mm - 20.0).abs() < 1e-3);
    assert_eq!(b_flashes.len(), 1);
    assert!((b_flashes[0].x_mm - 10.0).abs() < 1e-3);

    // Plot-option override tent_vias = true covers all vias on both mask layers.
    let mut force_tent = Settings::new();
    force_tent.set("tent_vias", toml::Value::Boolean(true));
    let tented = run_gerber(&board, force_tent).expect("force tent");
    assert_eq!(read_flashes(&tented["board-F_Mask.gbr"]).len(), 0);
    assert_eq!(read_flashes(&tented["board-B_Mask.gbr"]).len(), 0);

    // Plot-option override tent_vias = false opens all vias on both mask layers.
    let mut force_open = Settings::new();
    force_open.set("tent_vias", toml::Value::Boolean(false));
    let opened = run_gerber(&board, force_open).expect("force open");
    assert_eq!(read_flashes(&opened["board-F_Mask.gbr"]).len(), 2);
    assert_eq!(read_flashes(&opened["board-B_Mask.gbr"]).len(), 2);
}

// req: REQ_BRD_059
#[test]
fn req_brd_059_single_copper_layer_board_gives_correct_mask_and_silkscreen_outputs() {
    let pcb_src = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (setup (pad_to_mask_clearance 0.05))
  (layers
    (0 "F.Cu" signal)
    (36 "B.SilkS" user)
    (37 "F.SilkS" user)
    (38 "B.Mask" user)
    (39 "F.Mask" user)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "VCC")
  (gr_rect (start 0 0) (end 30 20) (stroke (width 0.15) (type solid)) (layer "Edge.Cuts"))
  (gr_line (start 2 4) (end 28 4) (stroke (width 0.3) (type solid)) (layer "F.SilkS"))
  (gr_line (start 2 16) (end 28 16) (stroke (width 0.3) (type solid)) (layer "B.SilkS"))
  (footprint "lib:SingleLayer" (layer "F.Cu") (at 10 10)
    (pad "1" thru_hole circle (at 0 0) (size 2.0 2.0) (drill 1.0) (layers "*.Cu" "*.Mask") (net 1 "VCC"))
    (pad "2" smd circle (at 10 0) (size 2.0 2.0) (layers "F.Cu" "F.Mask") (net 1 "VCC"))
  )
)"#;
    let board = ticad_model::read::from_sexpr(&ticad_sexpr::parse(pcb_src).unwrap()).unwrap();
    assert_eq!(board.copper_stack(), vec![ticad_model::LayerId::F_CU]);

    let files = run_gerber(&board, Settings::new()).expect("single layer gerbers");
    assert!(files.contains_key("board-F_Cu.gbr"));
    assert!(!files.contains_key("board-B_Cu.gbr"));
    assert!(files.contains_key("board-F_Mask.gbr"));
    assert!(files.contains_key("board-B_Mask.gbr"));
    assert!(files.contains_key("board-F_Silkscreen.gbr"));
    assert!(files.contains_key("board-B_Silkscreen.gbr"));

    // Through-hole pad 1 (10, 10) opens on both F_Mask and B_Mask (even though B.Cu does not
    // exist); SMD pad 2 (20, 10) opens only on F_Mask.
    let f_mask = rasterise(&files["board-F_Mask.gbr"], 0.0, -20.0, 30.0, 300, 200);
    let b_mask = rasterise(&files["board-B_Mask.gbr"], 0.0, -20.0, 30.0, 300, 200);
    assert!(pixel(&f_mask, (10.0, -10.0), (0.0, -20.0), 30.0, (300, 200)) > 127);
    assert!(pixel(&f_mask, (20.0, -10.0), (0.0, -20.0), 30.0, (300, 200)) > 127);
    assert!(pixel(&b_mask, (10.0, -10.0), (0.0, -20.0), 30.0, (300, 200)) > 127);
    assert_eq!(pixel(&b_mask, (20.0, -10.0), (0.0, -20.0), 30.0, (300, 200)), 0);

    // Rasterise both silkscreen files and verify both have ink.
    let f_silk = rasterise(&files["board-F_Silkscreen.gbr"], 0.0, -20.0, 30.0, 300, 200);
    let b_silk = rasterise(&files["board-B_Silkscreen.gbr"], 0.0, -20.0, 30.0, 300, 200);
    assert!(pixel(&f_silk, (15.0, -4.0), (0.0, -20.0), 30.0, (300, 200)) > 127);
    assert!(pixel(&b_silk, (15.0, -16.0), (0.0, -20.0), 30.0, (300, 200)) > 127);

    // Compare against kicad-cli by raster when available.
    if std::process::Command::new("kicad-cli").arg("--version").output().is_ok() {
        struct TempDirGuard(std::path::PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let tmp_path = std::env::temp_dir().join(format!("ticad-1layer-cmp-{}", std::process::id()));
        std::fs::create_dir_all(&tmp_path).unwrap();
        let _guard = TempDirGuard(tmp_path.clone());
        let pcb_path = tmp_path.join("single.kicad_pcb");
        // KiCad 8/20240108 s-expr schema requires at least 2 copper layers in `(layers ...)`;
        // adding an empty B.Cu for kicad-cli yields identical F.Cu, mask, and silkscreen plots.
        let kicad_src = pcb_src.replace(
            "(0 \"F.Cu\" signal)",
            "(0 \"F.Cu\" signal)\n    (31 \"B.Cu\" signal)",
        );
        std::fs::write(&pcb_path, kicad_src).unwrap();
        let status = std::process::Command::new("kicad-cli")
            .args(["pcb", "export", "gerbers", "-o"])
            .arg(&tmp_path)
            .arg(&pcb_path)
            .status()
            .expect("run kicad-cli");
        assert!(status.success(), "kicad-cli export gerbers failed");

        let find_kicad = |attr: &str| -> String {
            let path = std::fs::read_dir(&tmp_path)
                .unwrap()
                .filter_map(Result::ok)
                .map(|e| e.path())
                .find(|p| {
                    p.extension().is_some_and(|e| e != "kicad_pcb")
                        && std::fs::read_to_string(p).is_ok_and(|s| s.contains(attr))
                })
                .unwrap_or_else(|| panic!("missing kicad gerber for {attr}"));
            std::fs::read_to_string(path).unwrap()
        };

        for (ours_name, kicad_attr) in [
            ("board-F_Cu.gbr", "%TF.FileFunction,Copper,L1,Top*%"),
            ("board-F_Mask.gbr", "%TF.FileFunction,Soldermask,Top*%"),
            ("board-B_Mask.gbr", "%TF.FileFunction,Soldermask,Bot*%"),
            ("board-F_Silkscreen.gbr", "%TF.FileFunction,Legend,Top*%"),
            ("board-B_Silkscreen.gbr", "%TF.FileFunction,Legend,Bot*%"),
        ] {
            let r_ours = rasterise(&files[ours_name], -2.0, -22.0, 34.0, 340, 240);
            let r_kicad = rasterise(&find_kicad(kicad_attr), -2.0, -22.0, 34.0, 340, 240);
            let (mut inter, mut union) = (0u64, 0u64);
            for (a, b) in r_ours.iter().zip(&r_kicad) {
                let (a, b) = (*a > 127, *b > 127);
                inter += u64::from(a && b);
                union += u64::from(a || b);
            }
            let iou = inter as f64 / union.max(1) as f64;
            assert!(
                iou >= 0.85,
                "{ours_name}: KiCad single-layer raster IoU too low: {iou:.3}"
            );
        }
    }
}
