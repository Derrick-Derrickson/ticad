//! PADS ASCII board importer (T4.080). `corpus/import/pads` holds real PADS exports with their
//! reference counts (see its `PROVENANCE.md`); the small boards in `fixtures/pads/boards` are
//! written by hand for the targeted assertions.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ticad_interop::import::{ImportOptions, ImportReport, ImporterRegistry, LayerMap};
use ticad_interop::loss::LossKind;
use ticad_model::integrity::check_integrity;
use ticad_model::{Board, GraphicGeom, LayerId, PadKind, Point, TrackGeom};
use ticad_rules::model::{RuleKind, RuleSet};
use ticad_geom::ItemRef;
use ticad_rules::{Resolver, Subject};

fn sample(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pads/boards").join(name)
}

fn import(path: &Path, options: &ImportOptions) -> Result<(Board, ImportReport), String> {
    ImporterRegistry::with_builtins().import_file(path, None, options).map_err(|e| e.0)
}

fn load(name: &str) -> (Board, ImportReport) {
    import(&sample(name), &ImportOptions::default()).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Import `text` from a temporary file that is removed again.
fn import_str(tag: &str, text: &str, options: &ImportOptions) -> Result<(Board, ImportReport), String> {
    let path = std::env::temp_dir().join(format!("ticad-pads-{tag}-{}.asc", std::process::id()));
    std::fs::write(&path, text).expect("write temp board");
    let out = import(&path, options);
    std::fs::remove_file(&path).expect("remove temp board");
    out
}

/// Board coordinates of a PADS point in mils.
fn mil(x: f64, y: f64) -> Point {
    Point::new((x * 25_400.0).round() as i64, (-y * 25_400.0).round() as i64)
}

fn close(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= 2 && (a.y - b.y).abs() <= 2
}

fn pad(b: &Board, reference: &str, number: &str) -> (Point, String, PadKind) {
    let f = b.footprints.iter().find(|f| f.reference == reference).expect(reference);
    let p = f.pads.iter().find(|p| p.number == number).expect(number);
    (p.pos, b.net_name(p.net).to_owned(), p.kind)
}

/// Import a copy of a corpus board and compare its counts with the reference figures.
fn corpus_board(dir: &str, file: &str) -> Board {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpus/import/pads").join(dir);
    let temp = std::env::temp_dir().join(format!("ticad-pads-{dir}-{}", std::process::id()));
    std::fs::create_dir_all(&temp).expect("temp directory");
    std::fs::copy(source.join(file), temp.join(file)).expect("copy corpus board");
    let out = import(&temp.join(file), &ImportOptions::default());
    std::fs::remove_dir_all(&temp).expect("remove temp directory");
    let (board, report) = out.unwrap_or_else(|e| panic!("{file}: {e}"));

    let text = std::fs::read_to_string(source.join("reference.json")).expect("reference figures");
    let expected: BTreeMap<String, usize> = serde_json::from_str(&text).expect("reference figures");
    let pads = || board.footprints.iter().flat_map(|f| &f.pads);
    let actual: BTreeMap<String, usize> = [
        ("copper_layers", board.layers.iter().filter(|l| l.id.is_copper()).count()),
        ("footprints", board.footprints.len()),
        ("bottom_footprints", board.footprints.iter().filter(|f| f.layer == LayerId::B_CU).count()),
        ("pads", pads().count()),
        ("netted_pads", pads().filter(|p| !board.net_name(p.net).is_empty()).count()),
        ("tracks", board.tracks.len()),
        ("vias", board.vias.len()),
        ("zones", board.zones.len()),
        ("keepouts", board.zones.iter().filter(|z| z.keepout.is_some()).count()),
        ("nets", board.nets.len() - 1),
        ("outline_items", board.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS).count()),
        ("texts", board.texts.len()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect();
    assert_eq!(actual, expected, "{file}\n{}", report.to_text());
    assert_eq!(check_integrity(&board), Vec::new(), "{file}");
    assert_eq!(report.format, "pads");
    board
}

// req: REQ_LIB_169
#[test]
fn req_lib_169_pads_ascii_board_import() {
    corpus_board("claysight_mk1", "ClaySight_MK1.asc");
    let lcore_2 = corpus_board("lcore_2", "LCORE_2.asc");
    let lcore_4 = corpus_board("lcore_4", "LCORE_4.asc");
    let mais = corpus_board("mais_fc", "MAIS_FC.asc");
    let mc4 = corpus_board("mc4_plus_cshape", "MC4_PLUS_CSHAPE.asc");

    // Parts on the bottom, at positions that agree with KiCad's import.
    for (board, reference, number, x, y) in [
        (&lcore_2, "R6", "1", -2_100_000, 9_150_000),
        (&lcore_2, "R6", "2", -2_100_000, 10_050_000),
        (&lcore_2, "U5", "2", -4_100_000, 11_250_000),
        (&mais, "J7", "1", 7_750_000, -8_250_000),
    ] {
        let pos = pad(board, reference, number).0;
        assert!(close(pos, Point::new(x, y)), "{reference}.{number} at {pos:?}");
    }
    // The `CCW` corner of a route is the centre of the arc.
    let arc_end = Point::new(-3_821_137, 13_075_003);
    assert!(lcore_4.tracks.iter().any(|t| matches!(t.geom,
        TrackGeom::Arc { start, end, .. } if close(start, arc_end) || close(end, arc_end))));
    // Layer names of several words stay apart, and a text takes the layer of its level.
    for n in 1..=6 {
        let text = format!("{n} STRATO INTERNO");
        assert!(mc4.texts.iter().any(|t| t.text == text && t.layer == LayerId::inner(n)), "{text}");
    }
}

#[test]
fn pads_hand_written_boards_import_in_detail() {
    for name in ["two_layer_mils", "four_layer_metric"] {
        let (board, report) = load(&format!("{name}.asc"));
        let text = std::fs::read_to_string(sample(&format!("{name}.json"))).expect("reference figures");
        let expected: BTreeMap<String, usize> = serde_json::from_str(&text).expect("reference figures");
        let actual: BTreeMap<String, usize> = [
            ("copper_layers", board.layers.iter().filter(|l| l.id.is_copper()).count()),
            ("footprints", board.footprints.len()),
            ("pads", board.footprints.iter().map(|f| f.pads.len()).sum()),
            ("tracks", board.tracks.len()),
            ("vias", board.vias.len()),
            ("zones", board.zones.len()),
            ("nets", board.nets.len() - 1),
            ("outline_items", board.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS).count()),
            ("texts", board.texts.len()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        assert_eq!(actual, expected, "{name}\n{}", report.to_text());
        assert_eq!(check_integrity(&board), Vec::new(), "{name}");
    }

    let (board, report) = load("two_layer_mils.asc");
    // Placement, the bottom side and the nets of the pads.
    for (reference, number, x, y, net) in [
        ("R1", "1", 970.0, 1000.0, "VCC"),
        ("R1", "2", 1030.0, 1000.0, "SIG"),
        ("R2", "1", 2000.0, 1030.0, "SIG"),
        ("R2", "2", 2000.0, 970.0, "GND"),
        ("J1", "2", 300.0, 500.0, "GND"),
    ] {
        let (pos, actual, _) = pad(&board, reference, number);
        assert!(close(pos, mil(x, y)), "{reference}.{number} at {pos:?}");
        assert_eq!(actual, net, "{reference}.{number}");
    }
    assert_eq!(pad(&board, "J1", "1").2, PadKind::ThruHole);
    let r2 = board.footprints.iter().find(|f| f.reference == "R2").unwrap();
    assert_eq!((r2.layer, r2.value.as_str()), (LayerId::B_CU, "RES10K"));
    // Tracks, the arc (its corner in the file is the centre) and the via.
    let arc = board.tracks.iter().find_map(|t| match t.geom {
        TrackGeom::Arc { start, mid, end } => Some((start, mid, end, t.width)),
        TrackGeom::Segment { .. } => None,
    });
    let (start, mid, end, width) = arc.expect("arc track");
    let d = 100.0 * std::f64::consts::FRAC_1_SQRT_2;
    assert!(close(start, mil(200.0, 900.0)) && close(end, mil(300.0, 1000.0)));
    assert!(close(mid, mil(300.0 - d, 900.0 + d)), "{mid:?}");
    assert_eq!(width, 254_000);
    let via = board.vias.iter().next().unwrap();
    assert_eq!((via.pos, via.size, via.drill, via.layers), (mil(1500.0, 1000.0), 914_400, 457_200, (LayerId::F_CU, LayerId::B_CU)));
    // The pour outline is a zone of its net; the keep-out keeps its restrictions.
    let pour = board.zones.iter().find(|z| z.keepout.is_none()).unwrap();
    assert_eq!(board.net_name(pour.net), "GND");
    assert_eq!(pour.layers.iter().collect::<Vec<_>>(), [LayerId::B_CU]);
    let k = board.zones.iter().find_map(|z| z.keepout.as_ref()).unwrap();
    assert!(k.tracks && k.vias && !k.copperpour);
    assert!(report.to_text().contains("poured copper is not read"));
    // Stack thicknesses in mils.
    assert_eq!(board.stack.layers[1].thickness(), 1_524_000);

    // Metric file without font lines: a partial via, and an unknown section with its line.
    let (board, report) = load("four_layer_metric.asc");
    assert!(board.vias.iter().any(|v| v.layers == (LayerId::F_CU, LayerId::inner(1))));
    assert_eq!(pad(&board, "TP1", "1").0, Point::new(10_000_000, -2_000_000));
    assert_eq!(pad(&board, "U1", "3").1, "C");
    // U2 is on the bottom at 180 degrees: mirrored left to right, then turned.
    assert_eq!(pad(&board, "U2", "1").0, Point::new(13_050_000, -6_000_000));
    assert!(board.graphics.iter().any(|g| g.layer == LayerId::inner(1)
        && matches!(g.geom, GraphicGeom::Poly(_))
        && board.net_name(g.net) == "B"));
    let cluster = report.entries().iter().find(|e| e.reason.contains("*CLUSTER*")).expect("cluster entry");
    assert_eq!(cluster.location.line, Some(7));
}

// req: REQ_LIB_172
#[test]
fn req_lib_172_pads_rules_and_net_classes_translated() {
    let (board, report) = load("two_layer_mils.asc");
    let mils = |v: i64| v * 25_400;
    let r = &board.rules;
    assert_eq!((r.clearance, r.track_width, r.min_track_width), (mils(8), mils(8), mils(6)));
    assert_eq!((r.min_copper_edge_clearance, r.min_hole_to_hole), (mils(20), mils(15)));
    let class = &r.netclasses()[r.netclasses().iter().position(|c| c.name == "Power").expect("Power")];
    assert_eq!((class.clearance, class.track_width), (Some(mils(12)), Some(mils(20))));
    for net in ["VCC", "GND"] {
        assert_eq!(r.net_to_class().get(net).map(Vec::len), Some(1), "{net}");
    }

    let set = RuleSet::parse(&board.custom_rules);
    let find = |name: &str| set.0.iter().find(|r| r.name == name).unwrap_or_else(|| panic!("{name}: {}", board.custom_rules));
    let width = find("width Power");
    let v = width.constraint(&RuleKind::TrackWidth).unwrap();
    assert_eq!((v.min, v.opt, v.max), (Some(mils(10)), Some(mils(20)), Some(mils(200))));
    assert!(width.condition.is_some());
    assert!(find("width default").condition.is_none());
    assert_eq!(find("clearance SIG").constraint(&RuleKind::Clearance).unwrap().min, Some(mils(9)));

    let has = |kind: LossKind, text: &str| {
        report.entries().iter().any(|e| e.kind == kind && format!("{} {}", e.item, e.reason).contains(text) && e.location.line.is_some())
    };
    assert!(has(LossKind::ApproximatedRule, "PAD_TO_TRACK"), "{}", report.to_text());
    assert!(has(LossKind::DroppedRule, "HIGH_SPEED_RULE"), "{}", report.to_text());
    assert!(has(LossKind::DroppedRule, "GROUP DDR"), "{}", report.to_text());
}

// req: REQ_LIB_172
#[test]
fn pads_scoped_rules_resolve_as_the_source_ranks_them() {
    // The net rule set comes first and the class `Bare` has no rule set.
    let set = |target: &str, values: &str| format!("RULE_SET (1)\n{{\n{target}\nCLEARANCE_RULE\n{{\n{values}\n}}\n}}\n");
    let text = [
        "!PADS-POWERPCB-V9.4-MILS!\n*MISC*\nNET_CLASS DATA\n{\nNET_CLASS Fine\n{\nNET A\n}\nNET_CLASS Bare\n{\nNET C\n}\n}\n",
        &set("FOR : NET A", "TRACK_TO_TRACK 4\nMIN_TRACK_WIDTH 3"),
        &set("FOR :\n{\nDEFAULT\n}", "TRACK_TO_TRACK 8\nMIN_TRACK_WIDTH 6\nREC_TRACK_WIDTH 8"),
        &set("FOR :\n{\nNET_CLASS Fine\n}", "TRACK_TO_TRACK 5\nMIN_TRACK_WIDTH 4"),
        "*ROUTE*\n*SIGNAL* A\n0 0 1 8 0\n100 0 1 8 0\n*SIGNAL* B\n0 50 1 8 0\n100 50 1 8 0\n*SIGNAL* C\n0 90 1 8 0\n100 90 1 8 0\n*END*\n",
    ]
    .concat();
    let (board, report) = import_str("scopes", &text, &ImportOptions::default()).expect("import");
    let mils = |v: i64| v * 25_400;
    let resolver = Resolver::new(&board);
    let track = |net: &str| {
        let i = board.tracks.iter().position(|t| board.net_name(t.net) == net).expect(net);
        Subject { item: ItemRef::Track(i as u32), net: board.tracks.iter().nth(i).unwrap().net, prims: &[] }
    };
    let clearance = |a: &str, b: &str| resolver.clearance(&board, track(a), track(b), Some(LayerId::F_CU));
    // The net rule set (4) wins over the class rule set (5) and the default (8).
    assert_eq!(clearance("A", "B"), mils(4), "{}\n{}", board.custom_rules, report.to_text());
    assert_eq!(clearance("B", "A"), mils(4));
    assert_eq!(clearance("B", "C"), mils(8));
    // The board minimums do not clamp the narrower rules.
    assert_eq!((board.rules.min_clearance, board.rules.min_track_width), (mils(4), mils(3)));
    // A class without a rule set keeps the board defaults.
    let c = board.net("C").expect("C");
    assert_eq!((board.net_clearance(c), board.net_track_width(c)), (mils(8), mils(8)));
}

#[test]
fn pads_units_are_exact_and_bad_files_are_refused() {
    let board = |units: &str, x: &str| {
        format!("!PADS-POWERPCB-V9.4-{units}! DESIGN DATABASE ASCII FILE 1.0\n*LINES*\nB BOARD 0 0 1\nOPEN 2 1 0\n0 0\n{x} 0\n*END*\n")
    };
    for (units, x, nm) in [("BASIC", "38100000", 25_400_000), ("MILS", "1000", 25_400_000), ("METRIC", "25.4", 25_400_000), ("INCHES", "1", 25_400_000)] {
        let (b, _) = import_str(units, &board(units, x), &ImportOptions::default()).expect(units);
        let max = b.graphics.iter().map(|g| match g.geom {
            GraphicGeom::Simple(ticad_model::Shape::Segment { b, .. }) => b.x,
            _ => 0,
        });
        assert_eq!(max.max(), Some(nm), "{units}");
    }
    let opts = ImportOptions::default();
    let cut = board("MILS", "1").replace("*END*\n", "");
    assert!(import_str("cut", &cut, &opts).unwrap_err().contains("*END*"));
    let short = "!PADS-POWERPCB-V9.4-MILS!\n*LINES*\nB BOARD 0 0 1\nOPEN 9 1 0\n0 0\n*END*\n";
    assert!(import_str("short", short, &opts).unwrap_err().contains("*LINES*: line 4"));
    let deep = format!("!PADS-POWERPCB-V9.4-MILS!\n*MISC*\n{}*END*\n", "{\n".repeat(200_000));
    assert!(import_str("deep", &deep, &opts).unwrap_err().contains("nested"));
    assert!(import_str("nounit", "!PADS-POWERPCB-V9.4!\n*END*\n", &opts).unwrap_err().contains("units"));
}

#[test]
fn pads_layer_map_overrides_apply() {
    let mut map = LayerMap::new();
    map.drop_layer("Bottom");
    let options = ImportOptions { layer_map: map, ..ImportOptions::default() };
    let (board, report) = import(&sample("two_layer_mils.asc"), &options).expect("import");
    assert!(board.tracks.iter().all(|t| t.layer == LayerId::F_CU));
    assert!(report.to_text().contains("not mapped to copper"));
    assert_eq!(check_integrity(&board), Vec::new());
}

#[test]
fn pads_odd_records_are_kept_or_reported() {
    let misc = "*MISC*\nLAYER 26\n{\nLAYER_NAME Silkscreen Top\nLAYER_TYPE SILK_SCREEN\n}\n";
    let text = "*TEXT*\n0 0 0 26 50 5 N LEFT DOWN\nRegular <Romansim Stroke Font>\n*NOTE*\n";
    let pour = "*POUR*\nP1 POUROUT 0 0 1 0 P1 GND\nPOLY 3 0 10 26\n0 0\n100 0\n100 100\n";
    // A year-numbered version has font lines, as the versions from 9 have.
    let src = format!("!PADS-POWERPCB-V2007.0-MILS!\n{text}{pour}{misc}*END*\n");
    let (board, report) = import_str("odd", &src, &ImportOptions::default()).expect("import");
    let texts: Vec<_> = board.texts.iter().map(|t| (t.text.as_str(), t.layer)).collect();
    assert_eq!(texts, [("*NOTE*", LayerId::F_SILKS)]);
    assert!(board.zones.is_empty());
    assert!(report.to_text().contains("which is not copper"));
    assert!(!report.to_text().contains("is not a known one"));
}
