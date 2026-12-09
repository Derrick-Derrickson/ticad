//! Acceptance tests for T2.562 Gerber units, coordinate precision and aperture macros
//! (REQ_OUT_006, REQ_OUT_007, REQ_OUT_009, ARCH_OUT_002).

use std::collections::BTreeMap;
use std::sync::Arc;
use ticad_fab::framework::{run_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_fab::gerber_read::rasterise;
use ticad_model::Board;

/// Board with a circle pad, a rounded-rectangle pad, a rotated rect pad, a custom pad,
/// a track, a via, and an outline, so units, precision, and aperture macros are all exercised.
fn macro_test_board() -> Board {
    let src = r#"(kicad_pcb (version 20240108) (generator ticad)
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (39 "F.Mask" user)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (net 1 "SIG")
  (gr_rect (start 0 0) (end 30 20) (stroke (width 0.15) (type solid)) (layer "Edge.Cuts"))
  (footprint "U1" (layer "F.Cu") (at 15 10)
    (pad "1" smd circle (at -6 0) (size 1.4 1.4) (layers "F.Cu" "F.Mask") (net 1 "SIG"))
    (pad "2" smd roundrect (at -2 0) (size 1.6 1.2) (roundrect_rratio 0.25) (layers "F.Cu" "F.Mask") (net 1 "SIG"))
    (pad "3" smd rect (at 2 0 45) (size 1.6 1.0) (layers "F.Cu" "F.Mask") (net 1 "SIG"))
    (pad "4" smd custom (at 6 0) (size 1.0 1.0) (layers "F.Cu" "F.Mask") (net 1 "SIG")
      (options (clearance outline) (anchor rect))
      (primitives
        (gr_poly (pts (xy 0.5 -0.8) (xy 1.5 -0.8) (xy 1.5 0.8) (xy 0.5 0.8)) (width 0))
      )
    )
  )
  (segment (start 9 10) (end 13 10) (width 0.25) (layer "F.Cu") (net 1))
  (via (at 21 15) (size 0.8) (drill 0.4) (layers "F.Cu" "B.Cu") (net 1))
)"#;
    let sx = ticad_sexpr::parse(src).expect("parse sexpr");
    ticad_model::read::from_sexpr(&sx).expect("from_sexpr")
}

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

// req: REQ_OUT_006
#[test]
fn req_out_006_gerber_in_millimetres_and_inches() {
    let board = macro_test_board();

    let mm_files = run_gerber(&board, Settings::new()).expect("default mm");
    let mm_fcu = &mm_files["board-F_Cu.gbr"];
    assert!(mm_fcu.contains("%MOMM*%\n"), "default Gerber must use mm");
    assert!(mm_fcu.contains("%FSLAX46Y46*%\n"), "default Gerber must be 4.6");
    // 25.4 mm = 1.000000 in, test a coordinate at (9 mm, 10 mm) -> X9000000Y-10000000 in 4.6 mm.
    assert!(mm_fcu.contains("X9000000Y-10000000D02*"));

    let mut inch_settings = Settings::new();
    inch_settings.set("units", toml::Value::String("inch".to_string()));
    let inch_files = run_gerber(&board, inch_settings).expect("inch");
    let inch_fcu = &inch_files["board-F_Cu.gbr"];
    assert!(inch_fcu.contains("%MOIN*%\n"), "inch Gerber must emit %MOIN*%");
    assert!(!inch_fcu.contains("%MOMM*%\n"), "inch Gerber must not emit %MOMM*%");
    // 9 mm / 25.4 = 0.35433070866... in -> 354331 in 6 decimal places.
    // -10 mm / 25.4 = -0.39370078740... in -> -393701 in 6 decimal places.
    assert!(
        inch_fcu.contains("X354331Y-393701D02*"),
        "expected inch coordinate X354331Y-393701D02* in:\n{inch_fcu}"
    );
    // Aperture diameters must also be in inches (0.25 mm / 25.4 = 0.009843 in).
    assert!(
        inch_fcu.contains(",0.009843*%"),
        "expected 0.25 mm track aperture in inches (,0.009843*%) in:\n{inch_fcu}"
    );
}

// req: REQ_OUT_007
#[test]
fn req_out_007_coordinate_digits_as_selected_with_4_6_default() {
    let board = macro_test_board();

    let default_files = run_gerber(&board, Settings::new()).expect("default");
    assert!(default_files["board-F_Cu.gbr"].contains("%FSLAX46Y46*%\n"));

    let mut s35 = Settings::new();
    s35.set("integer_digits", toml::Value::Integer(3));
    s35.set("decimal_digits", toml::Value::Integer(5));
    let files_35 = run_gerber(&board, s35).expect("3.5 mm");
    let fcu_35 = &files_35["board-F_Cu.gbr"];
    assert!(fcu_35.contains("%FSLAX35Y35*%\n"), "expected %FSLAX35Y35*%");
    // 9 mm in 3.5 mm format -> 900000; -10 mm -> -1000000.
    assert!(
        fcu_35.contains("X900000Y-1000000D02*"),
        "expected 3.5 mm coordinate in:\n{fcu_35}"
    );

    // Format too small for the board (Edge.Cuts reaches 30 mm >= 10^1 mm for 1 integer digit) must be refused.
    let mut too_small = Settings::new();
    too_small.set("integer_digits", toml::Value::Integer(1));
    too_small.set("decimal_digits", toml::Value::Integer(5));
    let err = run_gerber(&board, too_small).expect_err("1.5 mm format must refuse 30 mm board");
    assert!(
        err.contains("overflow") || err.contains("1.5"),
        "unexpected overflow error message: {err}"
    );
}

// req: REQ_OUT_009
#[test]
fn req_out_009_gerber_with_and_without_aperture_macros() {
    let board = macro_test_board();

    let with_macros = run_gerber(&board, Settings::new()).expect("default macros on");
    let fcu_on = &with_macros["board-F_Cu.gbr"];
    assert!(
        fcu_on.contains("%AM"),
        "macros-on Gerber must define %AM aperture macros for roundrect/rotated/custom pads:\n{fcu_on}"
    );
    // Roundrect pad 2 at (13, 10) mm is flashed with D03 when macros are on.
    assert!(
        fcu_on.contains("X13000000Y-10000000D03*"),
        "macros-on Gerber must flash roundrect pad at (13, 10) with D03:\n{fcu_on}"
    );

    let mut off_settings = Settings::new();
    off_settings.set("aperture_macros", toml::Value::Boolean(false));
    let without_macros = run_gerber(&board, off_settings).expect("macros off");
    let fcu_off = &without_macros["board-F_Cu.gbr"];
    assert!(
        !fcu_off.contains("%AM"),
        "macros-off Gerber must not emit %AM aperture macros:\n{fcu_off}"
    );
    assert!(
        !fcu_off.contains("X13000000Y-10000000D03*"),
        "macros-off Gerber must not flash roundrect pad at (13, 10) with D03:\n{fcu_off}"
    );
    assert!(
        fcu_off.contains("G36*\n") && fcu_off.contains("G37*\n"),
        "macros-off Gerber must write macro-needing pads as regions (G36*/G37*)"
    );
}

#[test]
fn same_image_in_every_setting() {
    let board = macro_test_board();
    let (x0, y0, span, w, h) = (-2.0, -22.0, 34.0, 340u32, 240u32);

    let base_files = run_gerber(&board, Settings::new()).expect("base 4.6 mm macros on");
    let base_img = rasterise(&base_files["board-F_Cu.gbr"], x0, y0, span, w, h);
    let base_covered = base_img.iter().filter(|&&p| p > 127).count();
    assert!(base_covered > 100, "base image should have substantial coverage");

    let configs: Vec<(&str, Settings)> = vec![
        ("mm_3_5_macros_on", {
            let mut s = Settings::new();
            s.set("integer_digits", toml::Value::Integer(3));
            s.set("decimal_digits", toml::Value::Integer(5));
            s
        }),
        ("mm_4_6_macros_off", {
            let mut s = Settings::new();
            s.set("aperture_macros", toml::Value::Boolean(false));
            s
        }),
        ("inch_2_5_macros_on", {
            let mut s = Settings::new();
            s.set("units", toml::Value::String("inch".to_string()));
            s.set("integer_digits", toml::Value::Integer(2));
            s.set("decimal_digits", toml::Value::Integer(5));
            s
        }),
        ("inch_2_4_macros_off", {
            let mut s = Settings::new();
            s.set("units", toml::Value::String("inch".to_string()));
            s.set("integer_digits", toml::Value::Integer(2));
            s.set("decimal_digits", toml::Value::Integer(4));
            s.set("aperture_macros", toml::Value::Boolean(false));
            s
        }),
    ];

    for (label, settings) in configs {
        let files = run_gerber(&board, settings).expect(label);
        let img = rasterise(&files["board-F_Cu.gbr"], x0, y0, span, w, h);
        let (mut inter, mut union) = (0u64, 0u64);
        for (a, b) in base_img.iter().zip(&img) {
            let (a, b) = (*a > 127, *b > 127);
            inter += u64::from(a && b);
            union += u64::from(a || b);
        }
        let iou = inter as f64 / union.max(1) as f64;
        assert!(
            iou >= 0.98,
            "{label}: rasterised F_Cu diverged from default (IoU = {iou:.4})"
        );
    }
}

#[test]
fn try_gerber_layer_and_layers_return_err_on_10m_overflow() {
    let src = r#"(kicad_pcb (version 20240108) (generator ticad)
  (layers (0 "F.Cu" signal))
  (net 0 "")
  (segment (start 0 0) (end 10000 0) (width 0.25) (layer "F.Cu") (net 0))
)"#;
    let sx = ticad_sexpr::parse(src).expect("parse sexpr");
    let board = ticad_model::read::from_sexpr(&sx).expect("from_sexpr");
    let err_one = ticad_fab::try_gerber_layer(&board, ticad_model::LayerId::F_CU, "huge")
        .expect_err("10 m coordinate must return Err from try_gerber_layer");
    assert!(err_one.contains("overflow"), "unexpected error: {err_one}");
    let err_many = ticad_fab::try_gerber_layers(&board, &[ticad_model::LayerId::F_CU], "huge")
        .expect_err("10 m coordinate must return Err from try_gerber_layers");
    assert!(err_many.contains("overflow"), "unexpected error: {err_many}");
}
