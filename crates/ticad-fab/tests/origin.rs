//! Acceptance tests for T2.531 Output origin and top-view coordinates (REQ_OUT_025).

use std::sync::Arc;
use ticad_fab::framework::{run_outputs, OutputDef, Registry, Settings, Snapshot};
use ticad_fab::origin::OutputOrigin;
use ticad_model::units::Point;
use ticad_model::Board;

fn make_board(aux: Point, drill: Point) -> Board {
    let src = r#"(kicad_pcb (version 20240108) (generator ticad)
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (44 "Edge.Cuts" user)
  )
  (net 0 "")
  (footprint "Test:TH" (layer "F.Cu") (at 20 30)
    (property "Reference" "U1")
    (property "Value" "Part1")
    (pad "1" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers "*.Cu" "*.Mask"))
  )
  (footprint "Test:SMD" (layer "B.Cu") (at 40 15)
    (property "Reference" "U2")
    (property "Value" "Part2")
    (pad "1" smd rect (at 0 0) (size 1.0 1.0) (layers "B.Cu" "B.Mask" "B.Paste"))
  )
)"#;
    let sx = ticad_sexpr::parse(src).expect("parse sexpr");
    let mut board = ticad_model::read::from_sexpr(&sx).expect("from_sexpr");
    board.origins.aux = aux;
    board.origins.drill = drill;
    board
}

fn run_one(board: &Board, generator: &str, settings: Settings) -> Result<Vec<(String, String)>, String> {
    let reg = Registry::with_defaults();
    let snap = Snapshot::new(Arc::new(board.clone()), "test".to_string());
    let defs = vec![OutputDef {
        generator: generator.to_string(),
        settings,
        name: None,
    }];
    let files = run_outputs(&snap, &reg, &defs, None)?;
    Ok(files
        .into_iter()
        .map(|f| (f.name, String::from_utf8(f.bytes).expect("utf-8 output")))
        .collect())
}

fn placement_settings(origin: Option<&str>) -> Settings {
    let mut s = Settings::new();
    s.set("file", toml::Value::String("{board}-place.csv".into()));
    s.set(
        "columns",
        toml::Value::Array(vec![
            toml::Value::Array(vec!["Ref".into(), "{ref}".into()]),
            toml::Value::Array(vec!["X".into(), "{x:.3}".into()]),
            toml::Value::Array(vec!["Y".into(), "{y:.3}".into()]),
            toml::Value::Array(vec!["YUp".into(), "{y_up:.3}".into()]),
        ]),
    );
    if let Some(o) = origin {
        s.set("origin", toml::Value::String(o.into()));
    }
    s
}

// req: REQ_OUT_025
#[test]
fn req_out_025_drill_and_placement_coordinates_relative_to_absolute_and_to_user_origin() {
    let board = make_board(Point::mm(5.0, 10.0), Point::mm(2.0, 4.0));

    // 1. Default (omitted) and explicit "absolute" produce identical coordinates relative to (0, 0).
    let drl_default = run_one(&board, "excellon", Settings::new()).unwrap();
    let mut abs_s = Settings::new();
    abs_s.set("origin", toml::Value::String("absolute".into()));
    let drl_abs = run_one(&board, "excellon", abs_s.clone()).unwrap();
    assert_eq!(drl_default, drl_abs);
    let pth_abs = &drl_abs.iter().find(|(n, _)| n == "test-PTH.drl").unwrap().1;
    // Excellon is top-view, Y up: U1 at (20, 30) -> X20Y-30.
    assert!(pth_abs.contains("X20Y-30\n"), "unexpected absolute PTH drill:\n{pth_abs}");

    let pos_default = run_one(&board, "position", Settings::new()).unwrap();
    let pos_abs = run_one(&board, "position", abs_s).unwrap();
    assert_eq!(pos_default, pos_abs);
    let pos_abs_text = &pos_abs[0].1;
    // KiCad position CSV is top-view, Y up: U2 at (40, 15) -> 40,-15; U1 at (20, 30) -> 20,-30.
    assert!(
        pos_abs_text.contains("\"U2\",\"Part2\",\"SMD\",40.000000,-15.000000,0.000000,bottom"),
        "unexpected absolute pos U2:\n{pos_abs_text}"
    );
    assert!(
        pos_abs_text.contains("\"U1\",\"Part1\",\"TH\",20.000000,-30.000000,0.000000,top"),
        "unexpected absolute pos U1:\n{pos_abs_text}"
    );

    let tpl_abs = run_one(&board, "placement", placement_settings(Some("absolute"))).unwrap();
    assert!(
        tpl_abs[0].1.contains("U1,20.000,30.000,-30.000"),
        "unexpected absolute template placement:\n{}",
        tpl_abs[0].1
    );

    // 2. User-placed origin: drill uses origins.drill (2, 4); placement uses origins.aux (5, 10).
    let mut user_s = Settings::new();
    user_s.set("origin", toml::Value::String("user".into()));

    let drl_user = run_one(&board, "excellon", user_s.clone()).unwrap();
    let pth_user = &drl_user.iter().find(|(n, _)| n == "test-PTH.drl").unwrap().1;
    // Relative to drill origin (2, 4): (20-2, -(30-4)) = (18, -26).
    assert!(pth_user.contains("X18Y-26\n"), "unexpected user-origin PTH drill:\n{pth_user}");

    let pos_user = run_one(&board, "position", user_s).unwrap();
    let pos_user_text = &pos_user[0].1;
    // Relative to placement origin (5, 10): U1 = (15, -20), U2 = (35, -5).
    assert!(
        pos_user_text.contains("\"U2\",\"Part2\",\"SMD\",35.000000,-5.000000,0.000000,bottom"),
        "unexpected user-origin pos U2:\n{pos_user_text}"
    );
    assert!(
        pos_user_text.contains("\"U1\",\"Part1\",\"TH\",15.000000,-20.000000,0.000000,top"),
        "unexpected user-origin pos U1:\n{pos_user_text}"
    );

    let tpl_user = run_one(&board, "placement", placement_settings(Some("user"))).unwrap();
    assert!(
        tpl_user[0].1.contains("U1,15.000,20.000,-20.000"),
        "unexpected user-origin template placement:\n{}",
        tpl_user[0].1
    );

    // 3. When origins.drill is (0, 0) (KiCad boards only have aux_axis_origin), "user" on drill
    //    falls back to origins.aux (5, 10) -> (20-5, -(30-10)) = (15, -20).
    let kicad_like = make_board(Point::mm(5.0, 10.0), Point::ZERO);
    let mut user_s2 = Settings::new();
    user_s2.set("origin", toml::Value::String("user".into()));
    let drl_kicad = run_one(&kicad_like, "excellon", user_s2).unwrap();
    let pth_kicad = &drl_kicad.iter().find(|(n, _)| n == "test-PTH.drl").unwrap().1;
    assert!(
        pth_kicad.contains("X15Y-20\n"),
        "expected drill user-origin fallback to aux_axis_origin:\n{pth_kicad}"
    );

    // 4. Invalid origin string is rejected with a clear error.
    let mut bad_s = Settings::new();
    bad_s.set("origin", toml::Value::String("bogus".into()));
    let err = run_one(&board, "excellon", bad_s).unwrap_err();
    assert!(err.contains("bogus"), "expected error to mention 'bogus': {err}");

    assert_eq!(OutputOrigin::default(), OutputOrigin::Absolute);
}
