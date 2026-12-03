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

/// Removes the temporary directory when the test ends, pass or fail.
struct TempDir(std::path::PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// req: REQ_BRD_062
#[test]
fn req_brd_062_display_unit_switch_leaves_geometry() {
    // The real registry and its `view.units` command, not the toy `edit.place` above.
    let r = ticad_edit::commands::registry();
    let dir = TempDir(std::env::temp_dir().join(format!("ticad_units_{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let src_copy = dir.0.join("ecc83-pp.kicad_pcb");
    std::fs::copy(board(), &src_copy).unwrap();
    let mut e = Engine::new();
    e.open(&src_copy).unwrap();
    let (a, b) = (dir.0.join("a.kicad_pcb"), dir.0.join("b.kicad_pcb"));
    e.save(Some(&a)).unwrap();
    let pos = e.board().unwrap().footprint("C1").unwrap().pos;
    let rev = e.s_mut().unwrap().rev();

    // Each switch goes through the command and changes what a stored position reads as.
    let mut shown = Vec::new();
    for unit in ["mil", "in", "mm"] {
        let reply = r.invoke(&mut e, "view.units", Params::new().text("unit", unit));
        assert!(!reply.is_error, "{}", reply.text);
        assert_eq!(reply.text, format!("display unit {unit}"));
        shown.push(r.units().get().format_xy(pos.x, pos.y));
    }
    assert!(shown[0].ends_with("mil") && shown[0].contains(','), "{shown:?}");
    assert!(shown[1].ends_with("in"), "{shown:?}");
    assert!(shown[2].ends_with("mm"), "{shown:?}");
    assert_eq!(shown.iter().collect::<std::collections::BTreeSet<_>>().len(), 3, "{shown:?}");
    // What is shown reads back to the stored nanometres in the same unit.
    for text in &shown {
        let (x, y) = text.split_once(',').unwrap();
        assert_eq!(r.units().get().parse(x).unwrap(), pos.x, "{text}");
        assert_eq!(r.units().get().parse(y).unwrap(), pos.y, "{text}");
    }
    // Precision is the user's choice, set through the command: a set precision shows exactly
    // that many decimals, and an out-of-range one is refused.
    let set4 = r.invoke(&mut e, "view.units", Params::new().text("unit", "in").text("precision", "4"));
    assert_eq!(set4.text, "display unit in precision 4");
    let inch = r.units().get().format_xy(pos.x, pos.y);
    assert_eq!(inch.split_once(',').unwrap().0.split('.').nth(1).unwrap().trim_end_matches("in").len(), 4, "{inch}");
    assert!(r.invoke(&mut e, "view.units", Params::new().text("unit", "mm").text("precision", "12")).is_error);
    assert_eq!(r.units().get().precision, 4, "a refused precision changes nothing");

    // Switching the unit makes no commit and leaves the saved board byte-identical.
    assert_eq!(e.s_mut().unwrap().rev(), rev);
    e.save(Some(&b)).unwrap();
    assert_eq!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
}

// req: REQ_UI_070
#[test]
fn req_ui_070_lengths_accepted_and_shown_in_chosen_unit() {
    let r = registry();
    let dir = TempDir(std::env::temp_dir().join(format!("ticad_units_070_{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let src_copy = dir.0.join("ecc83-pp.kicad_pcb");
    std::fs::copy(board(), &src_copy).unwrap();
    let mut e = Engine::new();
    e.open(&src_copy).unwrap();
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
