//! Acceptance tests for T2.560 Gerber X3 component files (REQ_OUT_004, ARCH_OUT_002).

use std::collections::BTreeMap;
use std::sync::Arc;
use ticad_fab::framework::{run_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_model::Board;

const BOARD_SRC: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (general (thickness 1.6))
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
  )
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "VCC")
  (net 2 "GND")
  (net 3 "SIG")
  (footprint "Lib:R_0603" (layer "F.Cu") (uuid "11111111-1111-1111-1111-111111111111") (at 10 20 90)
    (property "Reference" "R1" (at 0 -1.5) (layer "F.SilkS") (uuid "11111111-1111-1111-1111-111111111112"))
    (property "Value" "10k 1%" (at 0 1.5) (layer "F.Fab") (uuid "11111111-1111-1111-1111-111111111113"))
    (property "Manufacturer" "Yageo" (at 0 0) (layer "F.Fab") (hide yes) (uuid "11111111-1111-1111-1111-111111111114"))
    (property "MPN" "RC0603,10KL" (at 0 0) (layer "F.Fab") (hide yes) (uuid "11111111-1111-1111-1111-111111111115"))
    (attr smd)
    (pad "1" smd rect (at 0 -0.8) (size 0.8 0.8) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "VCC"))
    (pad "2" smd rect (at 0 0.8) (size 0.8 0.8) (layers "F.Cu" "F.Paste" "F.Mask") (net 3 "SIG"))
  )
  (footprint "Lib:C_0603" (layer "B.Cu") (uuid "22222222-2222-2222-2222-222222222221") (at 30 15 45)
    (property "Reference" "C1" (at 0 -1.5) (layer "B.SilkS") (uuid "22222222-2222-2222-2222-222222222222"))
    (property "Value" "100nF" (at 0 1.5) (layer "B.Fab") (uuid "22222222-2222-2222-2222-222222222223"))
    (property "Vendor" "Murata" (at 0 0) (layer "B.Fab") (hide yes) (uuid "22222222-2222-2222-2222-222222222224"))
    (property "PartNo" "GRM188R71C104KA01D" (at 0 0) (layer "B.Fab") (hide yes) (uuid "22222222-2222-2222-2222-222222222225"))
    (attr smd)
    (pad "1" smd rect (at -0.8 0) (size 0.8 0.8) (layers "B.Cu" "B.Paste" "B.Mask") (net 3 "SIG"))
    (pad "2" smd rect (at 0.8 0) (size 0.8 0.8) (layers "B.Cu" "B.Paste" "B.Mask") (net 2 "GND"))
  )
)"#;

fn parse_board(src: &str) -> Board {
    let sx = ticad_sexpr::parse(src).expect("parse sexpr");
    ticad_model::read::from_sexpr(&sx).expect("from_sexpr")
}

fn run_x3(board: &Board, settings: Settings) -> BTreeMap<String, String> {
    let reg = Registry::with_defaults();
    let snap = Snapshot::new(Arc::new(board.clone()), "board".to_string());
    let defs = vec![OutputDef {
        generator: "gerber_x3".to_string(),
        settings,
        name: None,
    }];
    run_outputs(&snap, &reg, &defs, None)
        .expect("run gerber_x3")
        .into_iter()
        .map(|f| (f.name, String::from_utf8(f.bytes).expect("utf-8 gerber x3")))
        .collect()
}

// req: REQ_OUT_004
#[test]
fn req_out_004_x3_component_file_per_side_with_reference_location_rotation_footprint_value_part_data_and_pins() {
    let board = parse_board(BOARD_SRC);
    let files = run_x3(&board, Settings::new());

    assert_eq!(files.len(), 2, "expected one X3 file per board side");
    let top = files
        .get("board-F_Component.gbr")
        .expect("top component X3 file");
    let bot = files
        .get("board-B_Component.gbr")
        .expect("bottom component X3 file");

    // Ucamco Gerber X3 headers & apertures
    assert!(top.contains("%TF.FileFunction,Component,L1,Top*%"), "{top}");
    assert!(top.contains("%TF.FilePolarity,Positive*%"), "{top}");
    assert!(top.contains("%FSLAX46Y46*%"), "{top}");
    assert!(top.contains("%MOMM*%"), "{top}");
    assert!(top.contains("%TA.AperFunction,ComponentMain*%"), "{top}");
    assert!(!top.contains("ComponentOutline,Body"), "{top}");
    assert!(top.contains("%TA.AperFunction,ComponentPin*%"), "{top}");
    assert!(top.ends_with("M02*\n"), "{top}");

    assert!(bot.contains("%TF.FileFunction,Component,L2,Bot*%"), "{bot}");
    assert!(bot.contains("%TF.FilePolarity,Positive*%"), "{bot}");
    assert!(bot.ends_with("M02*\n"), "{bot}");

    // Top file has R1, not C1
    assert!(top.contains("%TO.C,R1*%"), "{top}");
    assert!(!top.contains("%TO.C,C1*%"), "{top}");
    assert!(top.contains("%TO.CRot,90*%"), "{top}");
    assert!(top.contains("%TO.CFtp,R_0603*%"), "{top}");
    assert!(top.contains("%TO.CVal,10k 1\\u0025*%"), "{top}");
    assert!(top.contains("%TO.CMfr,Yageo*%"), "{top}");
    assert!(top.contains("%TO.CMPN,RC0603\\u002C10KL*%"), "{top}");
    // R1 at (10 mm, 20 mm) -> Gerber Y-up (10000000, -20000000)
    assert!(top.contains("X10000000Y-20000000D03*"), "{top}");
    // Pins of R1 with pin numbers, nets, and positions
    assert!(top.contains("%TO.P,R1,1*%"), "{top}");
    assert!(top.contains("%TO.N,VCC*%"), "{top}");
    assert!(top.contains("%TO.P,R1,2*%"), "{top}");
    assert!(top.contains("%TO.N,SIG*%"), "{top}");
    // R1 rotated 90 deg CCW: pad 1 at (10, 20) + (-0.8, 0) = (9.2, 20) -> Y-up -20000000
    assert!(top.contains("X9200000Y-20000000D03*"), "{top}");
    // R1 rotated 90 deg CCW: pad 2 at (10, 20) + (0.8, 0) = (10.8, 20) -> Y-up -20000000
    assert!(top.contains("X10800000Y-20000000D03*"), "{top}");

    // Bottom file has C1, not R1
    assert!(bot.contains("%TO.C,C1*%"), "{bot}");
    assert!(!bot.contains("%TO.C,R1*%"), "{bot}");
    assert!(bot.contains("%TO.CRot,45*%"), "{bot}");
    assert!(bot.contains("%TO.CFtp,C_0603*%"), "{bot}");
    assert!(bot.contains("%TO.CVal,100nF*%"), "{bot}");
    assert!(bot.contains("X30000000Y-15000000D03*"), "{bot}");
    assert!(bot.contains("%TO.P,C1,1*%"), "{bot}");
    assert!(bot.contains("%TO.P,C1,2*%"), "{bot}");
    assert!(bot.contains("%TO.N,GND*%"), "{bot}");
    // C1 at (30, 15) rotated 45 deg CCW viewed from top:
    // pad 1 (-0.8, 0) -> (29.434315, -15.565685) in Gerber Y-up
    // pad 2 (+0.8, 0) -> (30.565685, -14.434315) in Gerber Y-up
    assert!(bot.contains("X29434315Y-15565685D03*"), "{bot}");
    assert!(bot.contains("X30565685Y-14434315D03*"), "{bot}");

    // User-mapped part data columns (with no supplier named)
    let mut mapped = Settings::new();
    mapped.set("mfr_field", toml::Value::String("Vendor".into()));
    mapped.set("mpn_field", toml::Value::String("PartNo".into()));
    let mapped_files = run_x3(&board, mapped);
    let bot_mapped = mapped_files.get("board-B_Component.gbr").unwrap();
    assert!(bot_mapped.contains("%TO.CMfr,Murata*%"), "{bot_mapped}");
    assert!(
        bot_mapped.contains("%TO.CMPN,GRM188R71C104KA01D*%"),
        "{bot_mapped}"
    );
}

#[test]
fn not_fitted_component_omitted_from_x3() {
    let mut board = parse_board(BOARD_SRC);
    let r1_uuid = "11111111-1111-1111-1111-111111111111";
    let c1_uuid = "22222222-2222-2222-2222-222222222221";

    let lite = board.add_variant("Lite");
    let v = board.variant_mut(&lite).unwrap();
    v.set_fitted(r1_uuid, Some(false));
    v.set_field(c1_uuid, "Value", Some("220nF"));

    let mut settings = Settings::new();
    settings.set("variant", toml::Value::String("Lite".into()));
    settings.set("not_fitted", toml::Value::String("omit".into()));

    let files = run_x3(&board, settings);
    let top = files.get("board-F_Component.gbr").unwrap();
    let bot = files.get("board-B_Component.gbr").unwrap();

    assert!(!top.contains("%TO.C,R1*%"), "R1 should be omitted:\n{top}");
    assert!(!top.contains("%TO.P,R1,"), "R1 pins should be omitted:\n{top}");
    assert!(bot.contains("%TO.C,C1*%"), "C1 should remain:\n{bot}");
    assert!(
        bot.contains("%TO.CVal,220nF*%"),
        "variant field override should apply:\n{bot}"
    );
}
