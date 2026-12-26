//! Test point report and probe location files (REQ_OUT_085, REQ_OUT_086, ARCH_OUT_011).

use std::sync::Arc;
use ticad_fab::framework::{OutputSink, Registry, Settings, Snapshot};
use ticad_model::padstack::{TestPoint, TestPointKind};
use ticad_model::{Board, LayerId};

/// A footprint with the given pads.
fn footprint(reference: &str, layer: &str, at: &str, pads: &str) -> String {
    format!(
        "(footprint \"Lib:{reference}\" (layer \"{layer}\") (at {at})\n\
         (property \"Reference\" \"{reference}\" (at 0 -2) (layer \"F.SilkS\"))\n{pads})\n"
    )
}

/// Nets /A to /D have accessible test points, /E only a tented one and /F none.
fn board() -> Board {
    let mark = "(property pad_prop_testpoint)";
    let footprints = [
        footprint("TP3", "F.Cu", "12 20", &format!("(pad \"1\" smd circle (at 0 0) (size 2 2) (layers \"F.Cu\" \"F.Mask\") {mark} (net 1 \"/A\"))")),
        footprint("TP1", "F.Cu", "10 20", &format!("(pad \"1\" smd circle (at 0 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\") {mark} (net 1 \"/A\"))")),
        footprint("TP2", "B.Cu", "30 25", &format!("(pad \"1\" smd rect (at 0 0) (size 2 1.5) (layers \"B.Cu\" \"B.Mask\") {mark} (net 2 \"/B\"))")),
        footprint("J1", "F.Cu", "40 10", &format!(
            "(pad \"1\" thru_hole circle (at 0 0) (size 1.6 1.6) (drill 0.8) (layers \"*.Cu\" \"*.Mask\") {mark} (net 3 \"/C\"))\n\
             (pad \"2\" thru_hole circle (at 2.54 0) (size 1.6 1.6) (drill 0.8) (layers \"*.Cu\" \"*.Mask\") (net 4 \"/D\"))"
        )),
        footprint("TP4", "F.Cu", "20 30", &format!("(pad \"1\" smd circle (at 0 0) (size 1 1) (layers \"F.Cu\") {mark} (net 5 \"/E\"))")),
        footprint("R1", "F.Cu", "25 35", "(pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\") (net 6 \"/F\"))"),
    ]
    .concat();
    let src = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\")\n\
         (general (thickness 1.6))\n\
         (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (1 \"F.Mask\" user) (3 \"B.Mask\" user))\n\
         (setup (aux_axis_origin 5 40))\n\
         (net 0 \"\") (net 1 \"/A\") (net 2 \"/B\") (net 3 \"/C\") (net 4 \"/D\") (net 5 \"/E\") (net 6 \"/F\")\n\
         {footprints}\
         (via (at 50 30) (size 0.8) (drill 0.4) (layers \"F.Cu\" \"B.Cu\") (tenting (front no) (back yes)) (net 4))\n)\n"
    );
    let tree = ticad_model::read::parse_parallel(&src).unwrap();
    let mut b = ticad_model::read::from_sexpr(&tree).unwrap();
    b.vias[0].padstack.test_point = Some(TestPoint { kind: TestPointKind::Assembly, layer: LayerId::F_CU });
    b
}

fn settings(pairs: &[(&str, toml::Value)]) -> Settings {
    let mut s = Settings::new();
    for (k, v) in pairs {
        s.set(*k, v.clone());
    }
    s
}

fn text(v: &str) -> toml::Value {
    toml::Value::String(v.into())
}

fn list(v: &[&str]) -> toml::Value {
    toml::Value::Array(v.iter().map(|s| text(s)).collect())
}

fn try_run(board: &Board, id: &str, s: &Settings) -> Result<Vec<(String, String)>, String> {
    let registry = Registry::with_defaults();
    let generator = registry.get(id).expect("registered generator");
    generator.settings().validate(s)?;
    let mut sink = OutputSink::new();
    generator.generate(&Snapshot::new(Arc::new(board.clone()), "demo"), s, &mut sink)?;
    Ok(sink.into_files().into_iter().map(|f| (f.name, String::from_utf8(f.bytes).unwrap())).collect())
}

fn run(id: &str, pairs: &[(&str, toml::Value)]) -> Vec<(String, String)> {
    try_run(&board(), id, &settings(pairs)).unwrap()
}

// req: REQ_OUT_085
#[test]
fn req_out_085_test_point_report_csv_columns_and_values() {
    let files = run("testpoint_report", &[("origin", text("aux"))]);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].0, "demo-testpoints.csv");
    assert_eq!(
        files[0].1,
        "Side,Net,Reference,Pad,Type,Usage,X (mm),Y (mm),Pad width (mm),Pad height (mm),Access\n\
         top,/A,TP1,1,pad,fabrication,5.0000,20.0000,1.0000,1.0000,top\n\
         top,/A,TP3,1,pad,fabrication,7.0000,20.0000,2.0000,2.0000,top\n\
         bottom,/B,TP2,1,pad,fabrication,25.0000,15.0000,2.0000,1.5000,bottom\n\
         top,/C,J1,1,pad,fabrication,35.0000,30.0000,1.6000,1.6000,both\n\
         top,/D,,,via,assembly,45.0000,10.0000,0.8000,0.8000,top\n\
         top,/E,TP4,1,pad,fabrication,15.0000,10.0000,1.0000,1.0000,none\n"
    );

    // Columns, separator and file name are chosen by template; the default origin is absolute.
    let columns = toml::Value::Array(
        [["Point", "{ref}.{pad}"], ["Net", "{net}"], ["At", "{x} {y}"], ["Size", "{size:.2}"], ["S", "{side:T|B}"]]
            .iter()
            .map(|c| list(c))
            .collect(),
    );
    let files = run("testpoint_report", &[("columns", columns), ("separator", text(";")), ("file", text("{board}.tp"))]);
    assert_eq!(files[0].0, "demo.tp");
    assert!(files[0].1.starts_with("Point;Net;At;Size;S\nTP1.1;/A;10 20;1.00;T\n"), "{}", files[0].1);
    assert!(files[0].1.contains("\nTP2.1;/B;30 25;1.50;B\n"), "{}", files[0].1);

    let bad = toml::Value::Array(vec![list(&["X", "{nope}"])]);
    let err = try_run(&board(), "testpoint_report", &settings(&[("columns", bad)])).unwrap_err();
    assert!(err.contains("{nope}"), "{err}");
}

/// Data rows of a probe file without the running probe number.
fn rows(csv: &str) -> Vec<String> {
    csv.lines().skip(1).map(|l| l.split_once(',').unwrap().1.to_owned()).collect()
}

/// The `Net,Side,Reference` of every probe.
fn probed(csv: &str) -> Vec<String> {
    rows(csv).iter().map(|r| r.split(',').take(3).collect::<Vec<_>>().join(",")).collect()
}

// req: REQ_OUT_086
#[test]
fn req_out_086_probe_locations_for_ict_and_flying_probe() {
    let files = run("probe_locations", &[("origin", text("aux"))]);
    assert_eq!(files[0].0, "demo-probes-ict.csv");
    assert_eq!(files[1].0, "demo-probes-ict-uncovered.csv");
    assert_eq!(
        files[0].1,
        "Probe,Net,Side,Reference,Pad,X (mm),Y (mm),Pad size (mm),Probe type\n\
         1,/A,top,TP3,1,7.0000,20.0000,2.0000,\n\
         2,/B,bottom,TP2,1,25.0000,15.0000,1.5000,\n\
         3,/C,top,J1,1,35.0000,30.0000,1.6000,\n\
         4,/D,top,,,45.0000,10.0000,0.8000,\n"
    );
    assert_eq!(files[1].1, "Net,Reason\n/E,no accessible side\n/F,no test point\n");
    assert_eq!(run("probe_locations", &[("origin", text("aux"))]), files, "same input, same bytes");

    // Flying probe: every accessible test point by default.
    let files = run("probe_locations", &[("method", text("flying_probe"))]);
    assert_eq!(files[0].0, "demo-probes-flying-probe.csv");
    assert_eq!(probed(&files[0].1), ["/A,top,TP1", "/A,top,TP3", "/B,bottom,TP2", "/C,top,J1", "/D,top,"]);
    assert_eq!(files[1].1, "Net,Reason\n/E,no accessible side\n/F,no test point\n");
    let one_per_net = run("probe_locations", &[("method", text("flying_probe")), ("per", text("net"))]);
    assert_eq!(rows(&one_per_net[0].1).len(), 4);

    // Side filter: a through-hole point is probed from the other side.
    let files = run("probe_locations", &[("side", text("bottom"))]);
    assert_eq!(probed(&files[0].1), ["/B,bottom,TP2", "/C,bottom,J1"]);
    assert_eq!(
        files[1].1,
        "Net,Reason\n/A,not accessible on the selected side\n/D,not accessible on the selected side\n\
         /E,no accessible side\n/F,no test point\n"
    );

    // Probe type by pad size.
    let files = run("probe_locations", &[("per", text("point")), ("probe_types", list(&["1.5:large", "0:fine"]))]);
    let types: Vec<String> = rows(&files[0].1).iter().map(|r| r.rsplit(',').next().unwrap().to_owned()).collect();
    assert_eq!(types, ["fine", "large", "large", "large", "fine"]);
    let files = run("probe_locations", &[("probe_types", list(&["1.2:large"]))]);
    assert_eq!(probed(&files[0].1), ["/A,top,TP3", "/B,bottom,TP2", "/C,top,J1"]);
    assert!(files[1].1.contains("\n/D,no probe type for the pad size\n"), "{}", files[1].1);

    // A file name per output keeps a top and a bottom list apart.
    let files = run("probe_locations", &[("side", text("top")), ("file", text("{board}-{method}-top.txt"))]);
    assert_eq!((files[0].0.as_str(), files[1].0.as_str()), ("demo-ict-top.txt", "demo-ict-top-uncovered.txt"));

    for (key, value) in [("method", text("x")), ("per", text("x")), ("side", text("x")), ("probe_types", list(&["large"]))] {
        assert!(try_run(&board(), "probe_locations", &settings(&[(key, value)])).is_err(), "{key}");
    }
}

// req: REQ_OUT_086
#[test]
fn req_out_086_no_probe_where_unused_layer_removal_leaves_no_copper() {
    let mut b = board();
    // Nothing connects to J1 pad 1 or to the via, so removing unused layers takes their copper.
    let j1 = b.footprints.iter().position(|f| f.reference == "J1").unwrap();
    let mut footprint = b.footprints[j1].clone();
    footprint.pads[0].unused.remove = true;
    b.footprints[j1] = footprint;
    b.vias[0].unused.remove = true;
    let files = try_run(&b, "probe_locations", &Settings::new()).unwrap();
    assert_eq!(probed(&files[0].1), ["/A,top,TP3", "/B,bottom,TP2"]);
    assert!(files[1].1.starts_with("Net,Reason\n/C,no accessible side\n/D,no accessible side\n"), "{}", files[1].1);
}

// req: REQ_OUT_086
#[test]
fn req_out_086_one_probe_per_net_for_names_that_sort_alike() {
    let pad = |reference: &str, x: &str, net: &str| {
        footprint(reference, "F.Cu", x, &format!("(pad \"1\" smd circle (at 0 0) (size 1 1) (layers \"F.Cu\" \"F.Mask\") (property pad_prop_testpoint) (net {net}))"))
    };
    // `/D1` and `/D01` have the same natural sort key, and their references interleave.
    let footprints = [
        pad("TP1", "10 10", "1 \"/D1\""),
        pad("TP2", "20 10", "2 \"/D01\""),
        pad("TP3", "30 10", "1 \"/D1\""),
        pad("TP4", "40 10", "2 \"/D01\""),
    ]
    .concat();
    let src = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\")\n\
         (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (1 \"F.Mask\" user) (3 \"B.Mask\" user))\n\
         (net 0 \"\") (net 1 \"/D1\") (net 2 \"/D01\")\n{footprints})\n"
    );
    let b = ticad_model::read::from_sexpr(&ticad_model::read::parse_parallel(&src).unwrap()).unwrap();
    let files = try_run(&b, "probe_locations", &Settings::new()).unwrap();
    assert_eq!(probed(&files[0].1), ["/D01,top,TP2", "/D1,top,TP1"]);
}
