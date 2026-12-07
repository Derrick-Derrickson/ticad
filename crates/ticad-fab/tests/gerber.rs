//! Acceptance tests for T2.534 Gerber generator on the framework with zone fills as regions
//! (REQ_OUT_001, REQ_OUT_008, ARCH_OUT_002).

use std::path::Path;
use std::sync::Arc;
use ticad_fab::framework::{run_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_fab::gerber::{GerberNaming, GerberSettings, GerberUnits};
use ticad_fab::gerber_read::rasterise;
use ticad_fab::{fab_files, gerber_layer};
use ticad_model::{Board, LayerId};

fn full_layer_board() -> Board {
    let src = r#"(kicad_pcb (version 20240108) (generator ticad)
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (36 "B.SilkS" user)
    (37 "F.SilkS" user)
    (34 "B.Paste" user)
    (35 "F.Paste" user)
    (38 "B.Mask" user)
    (39 "F.Mask" user)
    (40 "Dwgs.User" user)
    (44 "Edge.Cuts" user)
    (46 "B.CrtYd" user)
    (47 "F.CrtYd" user)
    (48 "B.Fab" user)
    (49 "F.Fab" user)
  )
  (net 0 "")
  (net 1 "SIG")
  (gr_rect (start 0 0) (end 40 30) (stroke (width 0.15) (type solid)) (layer "Edge.Cuts"))
  (gr_line (start 2 2) (end 12 2) (stroke (width 0.2) (type solid)) (layer "F.SilkS"))
  (gr_line (start 2 4) (end 12 4) (stroke (width 0.2) (type solid)) (layer "B.SilkS"))
  (gr_line (start 3 6) (end 15 6) (stroke (width 0.15) (type solid)) (layer "F.Fab"))
  (gr_line (start 3 8) (end 15 8) (stroke (width 0.15) (type solid)) (layer "B.Fab"))
  (gr_rect (start 4 10) (end 14 16) (stroke (width 0.1) (type solid)) (layer "F.CrtYd"))
  (gr_rect (start 4 18) (end 14 24) (stroke (width 0.1) (type solid)) (layer "B.CrtYd"))
  (gr_line (start 18 2) (end 28 2) (stroke (width 0.15) (type solid)) (layer "Dwgs.User"))
  (footprint "R_0603" (layer "F.Cu") (at 20 15)
    (pad "1" smd rect (at -1 0) (size 1.2 1.0) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "SIG"))
    (pad "2" smd circle (at 1 0) (size 1.0 1.0) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "SIG"))
  )
  (footprint "R_0603_B" (layer "B.Cu") (at 25 15)
    (pad "1" smd rect (at 1 0) (size 1.2 1.0) (layers "B.Cu" "B.Paste" "B.Mask") (net 1 "SIG"))
    (pad "2" smd circle (at -1 0) (size 1.0 1.0) (layers "B.Cu" "B.Paste" "B.Mask") (net 1 "SIG"))
  )
  (segment (start 10 10) (end 30 10) (width 0.25) (layer "F.Cu") (net 1))
  (segment (start 10 20) (end 30 20) (width 0.25) (layer "B.Cu") (net 1))
  (via (at 30 10) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1))
)"#;
    let sx = ticad_sexpr::parse(src).expect("parse sexpr");
    ticad_model::read::from_sexpr(&sx).expect("from_sexpr")
}

fn run_gerber(board: &Board, settings: Settings) -> Vec<(String, String)> {
    let reg = Registry::with_defaults();
    let snap = Snapshot::new(Arc::new(board.clone()), "board".to_string());
    let defs = vec![OutputDef {
        generator: "gerber".to_string(),
        settings,
        name: None,
    }];
    run_outputs(&snap, &reg, &defs, None)
        .expect("run gerber")
        .into_iter()
        .map(|f| (f.name, String::from_utf8(f.bytes).expect("utf-8 gerber")))
        .collect()
}

// req: REQ_OUT_001
#[test]
fn req_out_001_each_copper_mask_paste_legend_outline_and_documentation_layer_exported_with_embedded_apertures() {
    let board = full_layer_board();
    let mut settings = Settings::new();
    settings.set("documentation", toml::Value::Boolean(true));

    let files = run_gerber(&board, settings);
    let by_name: std::collections::BTreeMap<String, String> = files.into_iter().collect();

    let expected_stems = [
        "F_Cu",
        "B_Cu",
        "F_Mask",
        "B_Mask",
        "F_Silkscreen",
        "B_Silkscreen",
        "F_Paste",
        "B_Paste",
        "Edge_Cuts",
        "F_Fab",
        "B_Fab",
        "F_CrtYd",
        "B_CrtYd",
        "Dwgs_User",
    ];

    for stem in expected_stems {
        let filename = format!("board-{stem}.gbr");
        let content = by_name
            .get(&filename)
            .unwrap_or_else(|| panic!("missing exported layer file {filename}"));

        // Extended Gerber RS-274X with 4.6 mm format, positive image polarity, embedded apertures.
        assert!(content.contains("%FSLAX46Y46*%"), "{filename}: missing 4.6 format");
        assert!(content.contains("%MOMM*%"), "{filename}: missing mm units");
        assert!(content.contains("%LPD*%"), "{filename}: missing positive polarity %LPD*%");
        assert!(content.contains("%ADD10"), "{filename}: missing embedded aperture definition");
        assert!(content.ends_with("M02*\n"), "{filename}: missing M02* EOF");

        // Read back with gerber_read::rasterise and verify non-empty rendered coverage.
        let img = rasterise(content, -5.0, -35.0, 50.0, 500, 400);
        let covered = img.iter().filter(|&&p| p > 127).count();
        assert!(covered > 0, "{filename}: gerber_read rasterised 0 covered pixels");
    }

    assert!(by_name["board-F_Fab.gbr"].contains("%TF.FileFunction,AssemblyDrawing,Top*%"));
    assert!(by_name["board-B_Fab.gbr"].contains("%TF.FileFunction,AssemblyDrawing,Bot*%"));
    assert!(by_name["board-Dwgs_User.gbr"].contains("%TF.FileFunction,OtherDrawing,Comment*%"));
}

// req: REQ_OUT_008
#[test]
fn req_out_008_zone_fill_written_as_region() {
    let src = r#"(kicad_pcb (version 20240108) (generator ticad)
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "GND")
  (gr_rect (start 0 0) (end 30 20) (stroke (width 0.1) (type solid)) (layer "Edge.Cuts"))
  (zone (net 1) (net_name "GND") (layer "F.Cu")
    (polygon (pts (xy 5 5) (xy 25 5) (xy 25 15) (xy 5 15)))
    (filled_polygon (layer "F.Cu") (pts (xy 5 5) (xy 25 5) (xy 25 15) (xy 5 15)))
  )
)"#;
    let sx = ticad_sexpr::parse(src).expect("parse sexpr");
    let board = ticad_model::read::from_sexpr(&sx).expect("from_sexpr");

    let files = run_gerber(&board, Settings::new());
    let f_cu = files
        .into_iter()
        .find(|(n, _)| n == "board-F_Cu.gbr")
        .map(|(_, c)| c)
        .expect("board-F_Cu.gbr missing");

    // Region delimiters and 4.6 nanometre coordinates for (5 mm, 5 mm) -> (5_000_000, -5_000_000).
    assert!(f_cu.contains("G36*\n"), "zone fill must start a Gerber region (G36*)");
    assert!(f_cu.contains("G37*\n"), "zone fill must end a Gerber region (G37*)");
    assert!(f_cu.contains("X5000000Y-5000000D02*"), "4.6 integer coordinate must equal nm");
    assert!(f_cu.contains("X25000000Y-15000000D01*"), "4.6 integer coordinate must equal nm");

    // Read back with gerber_read: interior (15, -10) covered, exterior (2, -2) empty.
    let w = 150u32;
    let h = 100u32;
    let img = rasterise(&f_cu, 0.0, -20.0, 30.0, w, h);
    let px = |x_mm: f64, y_mm: f64| -> u8 {
        let ix = ((x_mm / 30.0) * w as f64) as usize;
        let iy = ((y_mm / 20.0) * h as f64) as usize;
        img[iy * w as usize + ix]
    };
    assert!(px(15.0, 10.0) > 127, "inside zone fill should be covered");
    assert_eq!(px(2.0, 2.0), 0, "outside zone fill should be empty");
}

#[test]
fn raster_comparison_with_kicad_on_the_corpus_unchanged() {
    let corpus_board = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/boards/pic_programmer/pic_programmer.kicad_pcb");
    let (board, _) = ticad_model::load(&corpus_board).expect("load corpus board");
    let files = run_gerber(&board, Settings::new());
    let by_name: std::collections::BTreeMap<String, String> = files.into_iter().collect();

    let bb = board.bbox().inflate(2_000_000);
    let (x0, y1) = (bb.min.x as f64 / 1e6, -(bb.max.y as f64) / 1e6);
    let span = bb.width() as f64 / 1e6;
    let w = 240u32;
    let h = ((bb.height() as f64 / 1e6) / span * w as f64).ceil().max(1.0) as u32;

    for (layer, stem) in [
        (LayerId::F_CU, "F_Cu"),
        (LayerId::B_CU, "B_Cu"),
        (LayerId::F_SILKS, "F_Silkscreen"),
        (LayerId::EDGE_CUTS, "Edge_Cuts"),
    ] {
        let gen_gbr = &by_name[&format!("board-{stem}.gbr")];
        let leg_gbr = gerber_layer(&board, layer, "board");
        let r_gen = rasterise(gen_gbr, x0, y1, span, w, h);
        let r_leg = rasterise(&leg_gbr, x0, y1, span, w, h);
        assert_eq!(r_gen, r_leg, "{stem}: raster differs from prior writer");
    }

    // Also compare against kicad-cli when installed.
    if std::process::Command::new("kicad-cli").arg("--version").output().is_ok() {
        let tmp = std::env::temp_dir().join(format!("ticad-gerber-cmp-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        let status = std::process::Command::new("kicad-cli")
            .args(["pcb", "export", "gerbers", "-o"])
            .arg(&tmp)
            .arg(&corpus_board)
            .status()
            .expect("run kicad-cli");
        assert!(status.success(), "kicad-cli export gerbers failed");

        let kicad_fcu = std::fs::read_dir(&tmp)
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.path())
            .find(|p| {
                std::fs::read_to_string(p)
                    .is_ok_and(|s| s.contains("%TF.FileFunction,Copper,L1,Top*%"))
            })
            .expect("kicad F_Cu gerber");
        let r_ours = rasterise(&by_name["board-F_Cu.gbr"], x0, y1, span, w, h);
        let r_kicad = rasterise(&std::fs::read_to_string(kicad_fcu).unwrap(), x0, y1, span, w, h);
        let (mut inter, mut union) = (0u64, 0u64);
        for (a, b) in r_ours.iter().zip(&r_kicad) {
            let (a, b) = (*a > 127, *b > 127);
            inter += u64::from(a && b);
            union += u64::from(a || b);
        }
        let iou = inter as f64 / union.max(1) as f64;
        let _ = std::fs::remove_dir_all(&tmp);
        assert!(iou >= 0.85, "F_Cu KiCad raster IoU regressed: {iou:.3}");
    }
}

#[test]
fn default_output_byte_identical_to_before() {
    let defaults = GerberSettings::default();
    assert!(defaults.x2);
    assert!(!defaults.net_attributes);
    assert!(!defaults.documentation);
    assert_eq!(defaults.units, GerberUnits::Mm);
    assert_eq!(defaults.integer_digits, 4);
    assert_eq!(defaults.decimal_digits, 6);
    assert!(defaults.aperture_macros);
    assert_eq!(defaults.naming, GerberNaming::Standard);

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards");
    for rel in [
        "pic_programmer/pic_programmer.kicad_pcb",
        "interf_u/interf_u.kicad_pcb",
    ] {
        let path = root.join(rel);
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        let (board, _) = ticad_model::load(&path).unwrap();

        let reg = Registry::with_defaults();
        let snap = Snapshot::new(Arc::new(board.clone()), name.clone());
        let defs = vec![OutputDef {
            generator: "gerber".to_string(),
            settings: Settings::new(),
            name: None,
        }];
        let got: Vec<(String, String)> = run_outputs(&snap, &reg, &defs, None)
            .unwrap()
            .into_iter()
            .map(|f| (f.name, String::from_utf8(f.bytes).unwrap()))
            .collect();
        let expected: Vec<(String, String)> = fab_files(&board, &name)
            .into_iter()
            .filter(|f| f.name.ends_with(".gbr"))
            .map(|f| (f.name, f.text))
            .collect();
        assert_eq!(got, expected, "{name}: default Gerber output changed");
    }
}
