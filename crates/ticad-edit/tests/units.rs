use std::path::Path;
use ticad_edit::{CommandSpec, DisplayUnits, ParamSpec, ParamType, Registry};
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::numeric::{LengthUnit, format_length};

/// `edit.place REF X Y`: lengths bound in the display unit, reply written in it.
fn registry() -> Registry {
    let mut r = Registry::new();
    let units = r.units();
    let mut s = CommandSpec::new("edit.place", "Place");
    s.params = vec![
        ParamSpec::required("ref", ParamType::Text),
        ParamSpec::required("x", ParamType::Length),
        ParamSpec::required("y", ParamType::Length),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let (x, y) = (p.length("x").unwrap(), p.length("y").unwrap());
            let reference = p.str("ref").unwrap();
            let mm = |n: i64| n as f64 / 1e6;
            match e.place(reference, Some(mm(x)), Some(mm(y)), None) {
                Ok(_) => Reply::text(format!("placed {reference} @{}", units.get().format_xy(x, y))),
                Err(m) => Reply::error(m.0),
            }
        }),
    )
    .unwrap();
    r
}

fn board() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bench/exittest-route/ecc83-pp.kicad_pcb")
}

fn place(r: &Registry, e: &mut Engine, x: &str, y: &str) -> Reply {
    r.invoke(e, "edit.place", Params::new().text("ref", "C1").text("x", x).text("y", y))
}

#[test]
fn format_length_rounds_for_display() {
    assert_eq!(format_length(25_400_000, LengthUnit::Mil, 1), "1000.0mil");
    assert_eq!(format_length(25_400_000, LengthUnit::In, 3), "1.000in");
    assert_eq!(format_length(-1_500_000, LengthUnit::Mm, 2), "-1.50mm");
    assert_eq!(format_length(1_234_567, LengthUnit::Mm, 3), "1.235mm");
    assert_eq!(format_length(-100, LengthUnit::Mm, 2), "0.00mm");
    assert_eq!(format_length(12_700, LengthUnit::Mil, 0), "1mil");
    assert_eq!(DisplayUnits::default().unit, LengthUnit::Mm);
}

// req: REQ_BRD_062
#[test]
fn req_brd_062_display_unit_switch_leaves_geometry() {
    let r = registry();
    let mut e = Engine::new();
    e.open(&board()).unwrap();
    let dir = std::env::temp_dir().join(format!("ticad_units_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b) = (dir.join("a.kicad_pcb"), dir.join("b.kicad_pcb"));
    e.save(Some(&a)).unwrap();
    let mut replies = Vec::new();
    for u in [
        DisplayUnits::new(LengthUnit::Mil, 2),
        DisplayUnits::new(LengthUnit::In, 4),
        DisplayUnits::new(LengthUnit::Mm, 3),
        DisplayUnits::new(LengthUnit::Mm, 1),
    ] {
        r.units().set(u);
        replies.push(u.format_xy(25_400_000, 50_800_000));
    }
    e.save(Some(&b)).unwrap();
    assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
    assert_eq!(replies, ["1000.00mil,2000.00mil", "1.0000in,2.0000in", "25.400mm,50.800mm", "25.4mm,50.8mm"]);
    // The same stored position reads differently per unit, and is stored the same.
    r.units().set(DisplayUnits::new(LengthUnit::In, 3));
    let t = place(&r, &mut e, "1", "2");
    assert_eq!(t.text, "placed C1 @1.000in,2.000in", "{}", t.text);
    r.units().set(DisplayUnits::new(LengthUnit::Mm, 3));
    assert_eq!(place(&r, &mut e, "25.4", "50.8").text, "placed C1 @25.400mm,50.800mm");
    let _ = std::fs::remove_dir_all(&dir);
}

// req: REQ_UI_070
#[test]
fn req_ui_070_lengths_accepted_and_shown_in_chosen_unit() {
    let r = registry();
    let mut e = Engine::new();
    e.open(&board()).unwrap();
    // Default stays millimetres.
    assert_eq!(place(&r, &mut e, "10", "20").text, "placed C1 @10.000000mm,20.000000mm");
    r.units().set(DisplayUnits::new(LengthUnit::Mil, 1));
    let t = place(&r, &mut e, "1000", "2000");
    assert!(!t.is_error, "{}", t.text);
    assert_eq!(t.text, "placed C1 @1000.0mil,2000.0mil");
    let f = e.board().unwrap().footprint("C1").unwrap().pos;
    assert_eq!((f.x, f.y), (25_400_000, 50_800_000));
    // An explicit suffix overrides the display unit.
    place(&r, &mut e, "25.4mm", "50.8mm");
    let f = e.board().unwrap().footprint("C1").unwrap().pos;
    assert_eq!((f.x, f.y), (25_400_000, 50_800_000));
    assert!(place(&r, &mut e, "1xx", "1").is_error);
}
