//! Integration tests for the Eagle board importer (T4.079).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use ticad_interop::import::{ImportOptions, ImportReport, ImporterRegistry, LayerMap};
use ticad_interop::loss::LossKind;
use ticad_model::integrity::check_integrity;
use ticad_model::{Board, Footprint, GraphicGeom, LayerId, PadKind, Point, TrackGeom, ZoneConnection};

fn corpus_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/import/eagle")
}

/// A new temporary file name; tests run in parallel.
fn temp_file(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("ticad_eagle_{}_{n}_{name}", std::process::id()))
}

fn import_path(path: &Path, options: &ImportOptions) -> Result<(Board, ImportReport), String> {
    ImporterRegistry::with_builtins().import_file(path, None, options).map_err(|e| e.0)
}

/// Import a temporary copy of a corpus board.
fn import_sample(name: &str, options: &ImportOptions) -> (Board, ImportReport) {
    let tmp = temp_file(name);
    std::fs::copy(corpus_dir().join(name), &tmp).expect("copy sample");
    let result = import_path(&tmp, options);
    let _ = std::fs::remove_file(&tmp);
    result.unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn import_text(text: &str) -> Result<(Board, ImportReport), String> {
    let tmp = temp_file("inline.brd");
    std::fs::write(&tmp, text).expect("write sample");
    let result = import_path(&tmp, &ImportOptions::default());
    let _ = std::fs::remove_file(&tmp);
    result
}

fn board_text(body: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?>\n<!DOCTYPE eagle SYSTEM \"eagle.dtd\">\n<eagle version=\"9.6.2\"><drawing><layers>\
         <layer number=\"1\" name=\"Top\"/><layer number=\"16\" name=\"Bottom\"/></layers>\
         <board>{body}</board></drawing></eagle>\n"
    )
}

fn counts(board: &Board) -> BTreeMap<&'static str, usize> {
    let mut nets: BTreeSet<_> = board.footprints.iter().flat_map(|f| f.pads.iter().map(|p| p.net)).collect();
    nets.extend(board.tracks.iter().map(|t| t.net));
    nets.extend(board.vias.iter().map(|v| v.net));
    nets.extend(board.zones.iter().map(|z| z.net));
    nets.retain(|n| !n.is_none());
    BTreeMap::from([
        ("components", board.footprints.len()),
        ("pads", board.footprints.iter().map(|f| f.pads.len()).sum()),
        ("nets", nets.len()),
        ("tracks", board.tracks.len()),
        ("vias", board.vias.len()),
    ])
}

/// The same counts from KiCad's own import. Exit status 3: pcbnew is not importable.
const KICAD_COUNTS: &str = r#"
import json, sys
try:
    import pcbnew
except ImportError:
    sys.exit(3)
b = pcbnew.LoadBoard(sys.argv[1], pcbnew.PCB_IO_MGR.EAGLE)
fps = list(b.GetFootprints())
pads = [p for f in fps for p in f.Pads()]
tracks = list(b.GetTracks())
vias = [t for t in tracks if t.GetClass() == "PCB_VIA"]
used = pads + tracks + [z for z in b.Zones() if not z.GetIsRuleArea()]
print(json.dumps({"components": len(fps), "pads": len(pads),
                  "nets": len({i.GetNetname() for i in used} - {""}),
                  "tracks": len(tracks) - len(vias), "vias": len(vias)}))
"#;

fn kicad_counts(name: &str) -> Option<BTreeMap<String, usize>> {
    let tmp = temp_file(name);
    std::fs::copy(corpus_dir().join(name), &tmp).expect("copy sample");
    let out = Command::new("python3").arg("-c").arg(KICAD_COUNTS).arg(&tmp).output();
    let _ = std::fs::remove_file(&tmp);
    let out = out.ok()?;
    if out.status.code() == Some(3) {
        return None;
    }
    assert!(out.status.success(), "pcbnew: {}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8_lossy(&out.stdout);
    Some(serde_json::from_str(text.lines().last().unwrap_or_default()).expect("counts from pcbnew"))
}

fn footprint<'a>(board: &'a Board, reference: &str) -> &'a Footprint {
    board.footprints.iter().find(|f| f.reference == reference).unwrap_or_else(|| panic!("no {reference}"))
}

/// `(x, y)` in millimetres with Y down, and the net name, of a pad.
fn pad(board: &Board, reference: &str, number: &str) -> (f64, f64, String) {
    let p = footprint(board, reference).pads.iter().find(|p| p.number == number).expect("pad");
    let round = |v: i64| (v as f64 / 1e6 * 1e4).round() / 1e4;
    (round(p.pos.x), round(p.pos.y), board.net_name(p.net).to_owned())
}

fn at(x: f64, y: f64) -> Point {
    Point::new((x * 1e6).round() as i64, (y * 1e6).round() as i64)
}

fn reported(report: &ImportReport, kind: LossKind, item: &str) -> bool {
    report.entries().iter().any(|e| e.kind == kind && e.item == item)
}

// req: REQ_LIB_169
#[test]
fn req_lib_169_eagle_board_import() {
    for name in ["two_layer", "four_layer"] {
        let (board, report) = import_sample(&format!("{name}.brd"), &ImportOptions::default());
        assert_eq!(report.format, "eagle");
        let text = std::fs::read_to_string(corpus_dir().join(format!("{name}.counts.json"))).expect("counts");
        let expected: BTreeMap<String, usize> = serde_json::from_str(&text).expect("counts json");
        let ours: BTreeMap<String, usize> = counts(&board).into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        assert_eq!(ours, expected, "{name}");
        if let Some(kicad) = kicad_counts(&format!("{name}.brd")) {
            assert_eq!(ours, kicad, "{name}: KiCad's import");
        } else {
            println!("{name}: pcbnew is not available, counts not compared with KiCad's import");
        }
        assert_eq!(check_integrity(&board), Vec::new(), "{name}");
    }
}

#[test]
fn eagle_places_turned_and_mirrored_parts() {
    let (board, _) = import_sample("two_layer.brd", &ImportOptions::default());
    // Unturned, turned a quarter counter-clockwise, and on the back.
    assert_eq!(pad(&board, "R1", "1"), (9.05, -10.0, "GND".into()));
    assert_eq!(pad(&board, "R1", "2"), (10.95, -10.0, "SIG".into()));
    assert_eq!(pad(&board, "R2", "1"), (20.0, -9.05, "SIG".into()));
    assert_eq!(pad(&board, "R2", "2"), (20.0, -10.95, "VCC".into()));
    // MR90: turned a quarter, then mirrored left to right, so pad 1 (at -x) stays below.
    assert_eq!(pad(&board, "R3", "1"), (30.0, -9.05, "GND".into()));
    assert_eq!(pad(&board, "R3", "2"), (30.0, -10.95, String::new()));
    let r3 = footprint(&board, "R3");
    assert_eq!(r3.layer, LayerId::B_CU);
    assert!(r3.attrs.dnp);
    assert!(r3.pads.iter().all(|p| p.layers.contains(LayerId::B_CU) && !p.layers.contains(LayerId::F_CU)));
    assert!(r3.graphics.iter().any(|g| g.layer == LayerId::B_SILKS));
    assert!(r3.graphics.iter().all(|g| g.layer != LayerId::F_SILKS && g.layer != LayerId::F_FAB));
    assert_eq!(r3.value, "100");

    let j1 = footprint(&board, "J1");
    assert!(j1.locked);
    assert_eq!(j1.pads.iter().filter(|p| p.kind == PadKind::NpThruHole).count(), 1);
    // The smashed NAME sits where the element puts it; VALUE is not shown.
    let name = j1.fields.iter().find(|f| f.name == "Reference").expect("reference");
    assert_eq!((name.visible, name.position), (true, at(-3.0, -4.0)));
    assert!(!j1.fields.iter().find(|f| f.name == "Value").expect("value").visible);
    let r2 = footprint(&board, "R2");
    assert!(r2.fields.iter().any(|f| f.name == "MPN" && f.text == "RC0805-4K7" && !f.visible));
    assert_eq!(footprint(&board, "@HOLE0").pads[0].pos, at(3.0, -3.0));
}

#[test]
fn eagle_translates_outline_copper_texts_and_areas() {
    let (board, report) = import_sample("two_layer.brd", &ImportOptions::default());
    assert_eq!(board.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS).count(), 5);
    assert_eq!(board.tracks.iter().filter(|t| matches!(t.geom, TrackGeom::Arc { .. })).count(), 1);
    let title = board.texts.iter().find(|t| t.text == "SAMPLE A").expect("text");
    assert_eq!((title.at, title.layer, title.thickness), (at(10.0, -27.0), LayerId::F_SILKS, 180_000));
    assert!(board.texts.iter().any(|t| t.text == "BOTTOM" && t.style.mirrored && t.layer == LayerId::B_SILKS));
    let zone = &board.zones.iter().next().expect("zone");
    assert_eq!(board.net_name(zone.net), "GND");
    assert_eq!((zone.clearance, zone.min_thickness, zone.priority), (400_000, 200_000, 5));
    assert_eq!(zone.pad_connection, ZoneConnection::Full);
    for item in ["dimension", "airwire", "contactref", "signal", "autorouter", "errors", "settings", "grid"] {
        assert!(reported(&report, LossKind::DroppedObject, item), "{item} not reported\n{}", report.to_text());
    }
    // The text on the user layer, which has no board layer.
    assert!(report.entries().iter().any(|e| e.reason.contains("layer 100 (Muster)")));

    let (four, report) = import_sample("four_layer.brd", &ImportOptions::default());
    let copper: Vec<String> = four.copper_stack().iter().map(|l| l.name()).collect();
    assert_eq!(copper, ["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"]);
    assert_eq!(four.vias.iter().next().expect("via").layers, (LayerId::F_CU, LayerId::inner(1)));
    let keepouts: Vec<_> = four.zones.iter().filter_map(|z| z.keepout()).collect();
    assert_eq!(keepouts.len(), 4, "tRestrict, vRestrict, bRestrict and a cut-out");
    assert_eq!(keepouts.iter().filter(|k| k.vias).count(), 1);
    // The two libraries of one name are told apart by their URN.
    assert_eq!(footprint(&four, "U1").pads.len(), 8);
    assert_eq!(footprint(&four, "U2").pads.len(), 1);
    assert!(footprint(&four, "U1").graphics.iter().any(|g| matches!(g.geom, GraphicGeom::Text { .. })));
    assert!(reported(&report, LossKind::DroppedObject, "frame"));
}

// req: REQ_LIB_172
#[test]
fn req_lib_172_eagle_rules_and_net_classes_translated() {
    let (board, report) = import_sample("two_layer.brd", &ImportOptions::default());
    let r = &board.rules;
    assert_eq!(r.clearance, 203_200, "the wire to wire rule; the default class sets none");
    assert_eq!(r.min_clearance, 152_400);
    assert_eq!(r.min_track_width, 152_400);
    assert_eq!(r.track_width, 300_000);
    assert_eq!(r.min_through_hole, 350_000);
    assert_eq!(r.min_copper_edge_clearance, 1_016_000);
    assert_eq!(r.min_hole_to_hole, 203_200);
    assert_eq!(r.min_annular_ring, 203_200);
    // Drill 0.35 mm with the smallest restring of 8 mil.
    assert_eq!(r.min_via_diameter, 756_400);
    assert_eq!(r.pad_to_mask, 101_600);
    assert_eq!(board.zone_defaults.thermal_gap, 254_000);
    let pair = |a: &str, b: &str| r.clearance_pairs.iter().find(|p| p.0 == a && p.1 == b).map(|p| p.2);
    assert_eq!(pair("th_pad", "th_pad"), Some(254_000));
    assert_eq!(pair("smd_pad", "smd_pad"), Some(152_400));
    assert_eq!(pair("track", "track"), None, "the default clearance");

    let classes = r.netclasses();
    assert_eq!(classes.len(), 1);
    let power = &classes[0];
    assert_eq!(power.name, "power");
    assert_eq!((power.clearance, power.track_width, power.via_drill), (Some(300_000), Some(600_000), Some(500_000)));
    assert_eq!(power.via_diameter, Some(906_400));
    assert_eq!(r.net_to_class().get("VCC"), Some(&vec![0]));
    assert_eq!(r.net_to_class().get("GND"), None);
    // The one clearance of `power` is to the default class, and applies to all of its nets.
    let why = "clearance to class 0 used for all of the class's nets";
    assert!(report.entries().iter().any(|e| e.reason == why), "{}", report.to_text());

    // Pads without a diameter take the restring rule (10 mil on a 1.016 mm drill).
    let p = footprint(&board, "J1").pads.iter().find(|p| p.number == "2").expect("pad");
    assert_eq!(p.size, (1_524_000, 1_524_000));
    // A via is never smaller than the rules make it.
    assert!(board.vias.iter().any(|v| v.size == 1_200_000) && board.vias.iter().all(|v| v.size >= 806_400));

    for rule in ["psElongationLong", "srRoundness"] {
        assert!(reported(&report, LossKind::DroppedRule, rule), "{rule}\n{}", report.to_text());
    }
    assert!(report.imported_rules > 10);

    let (four, report) = import_sample("four_layer.brd", &ImportOptions::default());
    let fast = &four.rules.netclasses()[0];
    assert_eq!((fast.clearance, fast.track_width, fast.via_drill), (Some(250_000), Some(150_000), None));
    assert!(reported(&report, LossKind::ApproximatedRule, "class clearance"));
    assert!(reported(&report, LossKind::ApproximatedRule, "mlMinStopFrame"));
    // mtCopper and mtIsolate of the layers in use: 1, 2, 15 and 16.
    let slabs: Vec<i64> = four
        .stack
        .layers
        .iter()
        .filter(|l| l.name.ends_with(".Cu") || l.name.starts_with("dielectric"))
        .map(|l| l.thickness())
        .collect();
    assert_eq!(slabs, [35_000, 200_000, 18_000, 800_000, 18_000, 200_000, 35_000]);
}

#[test]
fn eagle_layer_map_overrides_by_layer_name() {
    let mut map = LayerMap::new();
    map.drop_layer("tDocu");
    map.map("Muster", LayerId::CMTS_USER);
    let options = ImportOptions { layer_map: map, ..ImportOptions::default() };
    let (board, report) = import_sample("two_layer.brd", &options);
    assert!(board.texts.iter().any(|t| t.text == "user layer note" && t.layer == LayerId::CMTS_USER));
    assert!(report.entries().iter().any(|e| e.reason.contains("layer 51 (tDocu)")));
}

#[test]
fn eagle_refuses_hostile_input_without_expanding_entities() {
    let bomb = "<?xml version=\"1.0\"?>\n<!DOCTYPE eagle [<!ENTITY a \"aaaaaaaaaa\"><!ENTITY b \"&a;&a;&a;&a;\">]>\n\
                <eagle><drawing><board><elements><element name=\"&b;\"/></elements></board></drawing></eagle>";
    assert!(import_text(bomb).is_err(), "a declared entity is not expanded");
    for body in [
        "<plain><wire x1=\"1e300\" y1=\"0\" x2=\"0\" y2=\"0\" width=\"1\" layer=\"20\"/></plain>",
        "<plain><wire x1=\"NaN\" y1=\"0\" x2=\"0\" y2=\"0\" width=\"1\" layer=\"20\"/></plain>",
        "<plain><wire x1=\"0\" y1=\"0\" x2=\"1\" y2=\"0\" width=\"1\" layer=\"20\" curve=\"1e9\"/></plain>",
        "<plain><text x=\"0\" y=\"0\" layer=\"1\">no size</text></plain>",
    ] {
        assert!(import_text(&board_text(body)).is_err(), "{body}");
    }
    assert!(import_text(&board_text(&"<a>".repeat(10_000))).is_err());
    assert!(import_text("<eagle><drawing><library/></drawing></eagle>").is_err(), "not a board");
    // Cut off anywhere, the sample is an error and never a panic.
    let sample = std::fs::read_to_string(corpus_dir().join("two_layer.brd")).expect("sample");
    for end in (100..sample.len() - 20).step_by(97) {
        if let Some(cut) = sample.get(..end) {
            let tmp = temp_file("cut.brd");
            std::fs::write(&tmp, cut).expect("write");
            let result = import_path(&tmp, &ImportOptions::default());
            let _ = std::fs::remove_file(&tmp);
            assert!(result.is_err(), "cut at {end}");
        }
    }
    // Odd but legal values are reported, not fatal.
    let (board, report) = import_text(&board_text(
        "<plain><hole x=\"0\" y=\"0\" drill=\"0\"/></plain><signals><signal name=\"N\">\
         <via x=\"0\" y=\"0\" drill=\"-1\"/><wire x1=\"0\" y1=\"0\" x2=\"1\" y2=\"0\" width=\"0\" layer=\"1\"/>\
         <polygon width=\"0\" layer=\"1\"/><surprise/></signal>\
         <signal name=\"CUT\"><polygon width=\"0\" layer=\"1\" pour=\"cutout\"><vertex x=\"0\" y=\"0\"/>\
         <vertex x=\"1\" y=\"0\"/><vertex x=\"1\" y=\"1\"/></polygon></signal></signals><modules><module/></modules>",
    ))
    .expect("imports");
    assert_eq!(counts(&board).values().sum::<usize>(), 0);
    assert_eq!(board.zones.len(), 1, "the cut-out");
    assert_eq!(check_integrity(&board), Vec::new());
    for item in ["hole", "via", "wire", "polygon", "surprise", "signal", "modules"] {
        assert!(reported(&report, LossKind::DroppedObject, item), "{item}\n{}", report.to_text());
    }
}

#[test]
fn eagle_class_clearance_never_undercuts_the_design_rules() {
    let (board, report) = import_text(&board_text(
        "<classes><class number=\"1\" name=\"low\"><clearance class=\"0\" value=\"0.1\"/></class>\
         <class number=\"0\" name=\"default\"><clearance class=\"0\" value=\"0.3\"/></class></classes>\
         <designrules><param name=\"mdWireWire\" value=\"0.2mm\"/><param name=\"mdPadPad\" value=\"0.5mm\"/>\
         <param name=\"mdSmdSmd\" value=\"0.15mm\"/></designrules>",
    ))
    .expect("imports");
    let r = &board.rules;
    assert_eq!(r.netclasses()[0].clearance, Some(200_000), "the wire to wire distance is larger");
    assert!(reported(&report, LossKind::ApproximatedRule, "class clearance"), "pad to pad is larger still");
    // The default class raises every distance below it and leaves the larger ones.
    assert_eq!(r.clearance, 300_000);
    assert_eq!(r.clearance_pairs, [("th_pad".to_owned(), "th_pad".to_owned(), 500_000)]);
}

#[test]
fn eagle_reports_what_it_leaves_out() {
    let body = "<libraries><library name=\"l\"><packages><package name=\"P\">\
                <pad name=\"1\" x=\"0\" y=\"0\" drill=\"1\" thermals=\"no\"/>\
                <text x=\"0\" y=\"2\" size=\"1\" layer=\"21\" font=\"fixed\">in package</text></package></packages>\
                <packages3d><package3d name=\"P\"/><package3d name=\"Q\"/></packages3d><symbols/></library></libraries>\
                <elements><element name=\"X1\" library=\"l\" package=\"P\" value=\"\" x=\"0\" y=\"0\" smashed=\"yes\">\
                <attribute name=\"NAME\" x=\"1\" y=\"1\" size=\"1\" layer=\"25\" align=\"top-right\" font=\"proportional\"/>\
                <attribute name=\"MPN\" x=\"1\" y=\"2\" size=\"1\" layer=\"27\"/></element>\
                <element name=\"X2\" library=\"l\" package=\"MISSING\" value=\"\" x=\"5\" y=\"0\"/></elements>\
                <plain><rectangle x1=\"0\" y1=\"0\" x2=\"1\" y2=\"1\" layer=\"41\"/>\
                <text x=\"0\" y=\"0\" size=\"1\" layer=\"1\" font=\"proportional\">a</text>\
                <text x=\"0\" y=\"3\" size=\"1\" layer=\"1\" font=\"vector\">b</text></plain>";
    let text = board_text(body).replace("</layers>", "<layer number=\"41\" name=\"tRestrict\"/></layers>");
    let tmp = temp_file("left_out.brd");
    std::fs::write(&tmp, text).expect("write");
    let mut map = LayerMap::new();
    map.drop_layer("tRestrict");
    let result = import_path(&tmp, &ImportOptions { layer_map: map, ..ImportOptions::default() });
    let _ = std::fs::remove_file(&tmp);
    let (board, report) = result.expect("imports");
    assert_eq!(board.footprints.len(), 1);
    assert!(board.zones.is_empty());
    for item in ["element", "rectangle"] {
        assert!(reported(&report, LossKind::DroppedObject, item), "{item}\n{}", report.to_text());
    }
    assert!(reported(&report, LossKind::ApproximatedObject, "pad"), "thermals\n{}", report.to_text());
    let entries = |kind: LossKind, reason: &str| {
        report.entries().iter().filter(|e| e.kind == kind && e.reason == reason).count()
    };
    assert_eq!(entries(LossKind::DroppedObject, "3D package models are not translated"), 1);
    assert_eq!(entries(LossKind::DroppedObject, "<symbols> is not read"), 0, "an empty section");
    assert_eq!(entries(LossKind::DroppedObject, "attribute MPN has no value: no field is made"), 1);
    // The board text and the smashed name; the text in the package.
    assert_eq!(entries(LossKind::ApproximatedObject, "proportional font drawn in the stroke font"), 2);
    assert_eq!(entries(LossKind::ApproximatedObject, "fixed font drawn in the stroke font"), 1);
    assert!(footprint(&board, "X1").fields.iter().all(|f| f.name != "MPN"));
    let name = footprint(&board, "X1").fields.iter().find(|f| f.name == "Reference").expect("reference");
    assert_eq!(name.style.justify, "right top");
}

#[test]
fn eagle_draws_an_arc_of_impossible_radius_as_a_line() {
    let (board, report) = import_text(&board_text(
        "<plain><wire x1=\"0\" y1=\"0\" x2=\"10000\" y2=\"0\" width=\"0.1\" layer=\"20\" curve=\"359.999999\"/></plain>",
    ))
    .expect("imports");
    assert!(board.graphics.iter().all(|g| matches!(g.geom, GraphicGeom::Simple(ticad_model::Shape::Segment { .. }))));
    assert_eq!(board.graphics.len(), 1);
    assert!(reported(&report, LossKind::ApproximatedObject, "wire"));
}
