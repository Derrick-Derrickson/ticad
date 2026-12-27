//! Integration tests for the EasyEDA board importer (T4.081).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_interop::import::{ImportError, ImportOptions, ImportReport, ImporterRegistry};
use ticad_model::annot::{HAlign, VAlign};
use ticad_model::integrity::check_integrity;
use ticad_model::{Board, GraphicGeom, LayerId, PadKind, PadShape, Point, Shape, TrackGeom};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/easyeda").join(name)
}

fn import(path: &Path) -> Result<(Board, ImportReport), ImportError> {
    ImporterRegistry::with_builtins().import_file(path, None, &ImportOptions::default())
}

/// The helper writes `data` to a temporary file and imports that file.
fn import_bytes(data: &[u8]) -> Result<(Board, ImportReport), ImportError> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("ticad_easyeda_{}_{n}", std::process::id()));
    std::fs::write(&path, data).unwrap();
    let result = ImporterRegistry::with_builtins().import_file(&path, Some("easyeda"), &ImportOptions::default());
    std::fs::remove_file(&path).unwrap();
    result
}

fn mm(x: f64, y: f64) -> Point {
    Point::new((x * 1e6).round() as i64, (y * 1e6).round() as i64)
}

fn counts(board: &Board) -> BTreeMap<String, usize> {
    [
        ("copper_layers", board.layers.iter().filter(|l| l.id.is_copper()).count()),
        ("footprints", board.footprints.len()),
        ("pads", board.footprints.iter().map(|f| f.pads.len()).sum()),
        ("tracks", board.tracks.len()),
        ("vias", board.vias.len()),
        ("zones", board.zones.len()),
        ("outline", board.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS).count()),
        ("texts", board.texts.len()),
        ("nets", board.nets.len() - 1),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect()
}

fn reported(report: &ImportReport, what: &str) -> usize {
    report.entries().iter().filter(|e| format!("{e:?}").contains(what)).count()
}

/// The function saves the board in the native format and reads the saved text back.
fn save_and_reopen(board: &Board) -> Board {
    let empty_tree = ticad_sexpr::Sexpr::list(vec![ticad_sexpr::Sexpr::atom("kicad_pcb")]);
    let saved = ticad_core::save::update_tree(&empty_tree, &Board::new(), board);
    let tree = ticad_sexpr::parse(&ticad_sexpr::to_compact(&saved)).expect("parse saved board");
    ticad_model::read::from_sexpr(&tree).expect("reload saved board")
}

// req: REQ_LIB_169
#[test]
fn req_lib_169_easyeda_file_import() {
    // KiCad's counts of the same files (see PROVENANCE.md).
    let samples: BTreeMap<String, BTreeMap<String, BTreeMap<String, usize>>> =
        serde_json::from_slice(&std::fs::read(fixture("counts.json")).unwrap()).unwrap();
    assert_eq!(samples.len(), 2);
    for (name, sample) in &samples {
        let expected = &sample["kicad"];
        let (board, report) = import(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(report.format, "easyeda");
        assert_eq!(&counts(&board), expected, "{name}: {:#?}", report.entries());
        let findings = check_integrity(&board);
        assert!(findings.is_empty(), "{name}: {findings:#?}");
        assert_eq!(reported(&report, "DIMENSION"), 1, "{name}: {:#?}", report.entries());
        assert_eq!(reported(&report, "malformed"), 0, "{name}: {:#?}", report.entries());

        let fp = |r: &str| {
            board.footprints.iter().find(|f| f.reference == r).unwrap_or_else(|| panic!("{name}: {r}"))
        };
        assert_eq!(fp("R1").layer, LayerId::F_CU);
        assert_eq!(fp("R1").value, "10k");
        assert_eq!(fp("R2").layer, LayerId::B_CU);
        assert_eq!(fp("R2").value, "1k");
        // Both files turn R2 by 90 degrees. The standard edition mirrors a bottom footprint left to
        // right, which is 270 in the top to bottom flip that KiCad and ticad use.
        assert_eq!(fp("R2").angle, if name.ends_with(".json") { 270.0 } else { 90.0 });
        let j1 = fp("J1");
        assert!(j1.pads.iter().all(|p| p.kind == PadKind::ThruHole && p.layers.contains(LayerId::inner(1))));
        let slot = j1.pads[1].drill.as_ref().unwrap().size;
        assert!(slot.1 > slot.0, "{name}: slot {slot:?}");
        assert!(board.footprints.iter().any(|f| f.pads.iter().any(|p| p.kind == PadKind::NpThruHole)));
        assert!(board.zones.iter().any(|z| z.keepout.is_none() && board.net_name(z.net) == "GND"));
        assert!(board.texts.iter().any(|t| t.text == "TICAD TEST" && t.layer == LayerId::F_SILKS));
        assert!(board.tracks.iter().any(|t| t.layer == LayerId::inner(1)));

        let reloaded = save_and_reopen(&board);
        assert_eq!(&counts(&reloaded), expected, "{name} after save and reload");
        let findings = check_integrity(&reloaded);
        assert!(findings.is_empty(), "{name} after save and reload: {findings:#?}");
        let pads = |b: &Board| {
            let mut pads: Vec<_> = b
                .footprints
                .iter()
                .flat_map(|f| &f.pads)
                .map(|p| (p.pos.x, p.pos.y, p.size, p.angle.rem_euclid(360.0).to_bits(), p.number.clone()))
                .collect();
            pads.sort();
            pads
        };
        assert_eq!(pads(&reloaded), pads(&board), "{name}: pads after save and reload");
    }
}

#[test]
fn easyeda_positions_and_arcs() {
    // Standard edition: 10 mil units from the canvas origin, y down.
    let (board, _) = import(&fixture("board_std.json")).unwrap();
    let r1 = board.footprints.iter().find(|f| f.reference == "R1").unwrap();
    assert_eq!(r1.pos, mm(10.16, 10.16));
    assert_eq!(r1.pads[0].pos, mm(9.398, 10.16));
    assert_eq!(r1.pads[0].size, (762_000, 889_000));
    // As in KiCad, the copper arc is a drawing that keeps its net, not a track.
    assert!(board.tracks.iter().all(|t| !matches!(t.geom, TrackGeom::Arc { .. })));
    let (start, mid, end) = board
        .graphics
        .iter()
        .find_map(|g| match g.geom {
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) if g.layer == LayerId::F_CU => {
                assert_eq!(board.net_name(g.net), "SIG");
                Some((start, mid, end))
            }
            _ => None,
        })
        .unwrap();
    assert_eq!((start, end), (mm(10.922, 10.16), mm(13.462, 7.62)));
    // The midpoint lies 2.54 mm from the centre (10.922, 7.62), on the far side from that centre.
    let r = ((mid.x - 10_922_000) as f64).hypot((mid.y - 7_620_000) as f64);
    assert!((r - 2_540_000.0).abs() < 5.0 && mid.x > 10_922_000 && mid.y > 7_620_000, "{mid:?}");

    // Professional edition: mil, y up.
    let (board, _) = import(&fixture("board_pro.epro")).unwrap();
    let fp = |r: &str| board.footprints.iter().find(|f| f.reference == r).unwrap();
    assert_eq!(fp("R1").pos, mm(10.16, 10.16));
    assert_eq!(fp("R1").pads[0].pos, mm(9.398, 10.16));
    // Bottom side, turned 90 degrees: pad 1 stays at -x when flipped top to bottom, then turns to
    // -y (down), where KiCad puts it.
    assert_eq!(fp("R2").pads[0].pos, mm(20.32, 10.922));
    assert!(fp("R2").pads[0].layers.contains(LayerId::B_PASTE));
    let mid = board
        .tracks
        .iter()
        .find_map(|t| match t.geom {
            TrackGeom::Arc { mid, .. } => Some(mid),
            _ => None,
        })
        .unwrap();
    // The counter-clockwise arc from (430, -400) to (530, -300) bulges to the lower right.
    assert!(mid.x > 12_192_000 && mid.y > 8_890_000, "{mid:?}");
}

// req: REQ_LIB_172
#[test]
fn req_lib_172_easyeda_rules_translated() {
    for name in ["board_std.json", "board_pro.epro"] {
        let (board, report) = import(&fixture(name)).unwrap();
        let rules = &board.rules;
        assert_eq!(
            (rules.clearance, rules.track_width, rules.via_size, rules.via_drill),
            (152_400, 254_000, 609_600, 304_800),
            "{name}"
        );
        let pwr = &rules.netclasses()[0];
        assert_eq!((pwr.clearance, pwr.track_width), (Some(203_200), Some(508_000)), "{name}");
        assert!(rules.net_to_class()["VCC"].contains(&0), "{name}");
        assert!(rules.net_to_class()["GND"].contains(&0), "{name}");
        assert!(!rules.net_to_class().contains_key("SIG"), "{name}");
        assert_eq!(report.imported_rules, 2, "{name}");
    }
    // A rule with no equivalent is reported.
    let (_, report) = import(&fixture("board_pro.epro")).unwrap();
    assert_eq!(reported(&report, "7/plane"), 1, "{:#?}", report.entries());
}

#[test]
fn easyeda_reads_wrapped_documents_and_layer_overrides() {
    let doc: serde_json::Value =
        serde_json::from_slice(&std::fs::read(fixture("board_std.json")).unwrap()).unwrap();
    let wrapped = serde_json::json!({
        "editorVersion": "6.5.40",
        "schematics": [{"docType": "3", "dataStr": doc.to_string()}],
    });
    let (board, _) = import_bytes(wrapped.to_string().as_bytes()).unwrap();
    assert_eq!(board.vias.len(), 2);

    let mut options = ImportOptions::default();
    options.layer_map.drop_layer("TopSilkLayer");
    let (board, report) = ImporterRegistry::with_builtins()
        .import_file(&fixture("board_std.json"), None, &options)
        .unwrap();
    assert!(board.texts.is_empty());
    assert!(reported(&report, "layer 'TopSilkLayer' is not imported") > 0);
}

#[test]
fn easyeda_rejects_damaged_input_without_panicking() {
    assert!(import_bytes(b"{\"head\":{\"docType\":\"1\"},\"shape\":[]}").is_err());
    assert!(import_bytes("[".repeat(100_000).as_bytes()).is_err());
    assert!(import_bytes(b"PK\x03\x04").is_err());

    // Every truncation of both samples fails with an error.
    for name in ["board_std.json", "board_pro.epro"] {
        let data = std::fs::read(fixture(name)).unwrap();
        for len in (0..data.len() - 2).step_by(97) {
            assert!(import_bytes(&data[..len]).is_err(), "{name} cut to {len}");
        }
        // Damaged bytes must not panic either.
        for at in (0..data.len()).step_by(61) {
            let mut bad = data.clone();
            bad[at] ^= 0xFF;
            let _ = import_bytes(&bad);
        }
    }

    // The reader refuses an entry whose stated size is smaller than the inflated data.
    let mut data = std::fs::read(fixture("board_pro.epro")).unwrap();
    let central = data.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    data[central + 24..central + 28].copy_from_slice(&1u32.to_le_bytes());
    assert!(import_bytes(&data).is_err());

    // Out-of-range coordinates and short records are reported, not imported.
    let doc = br#"{"head":{"docType":"3"},"shape":["TRACK~1~1~A~0 0 1e300 0~g~0","VIA~1","LIB~a","ARC~1~1~~M x~~g","PAD~RECT~0~0~-1~1~1~~1"]}"#;
    let (board, report) = import_bytes(doc).unwrap();
    assert!(board.tracks.is_empty() && board.vias.is_empty() && board.footprints.is_empty());
    assert_eq!(reported(&report, "malformed"), 5, "{:#?}", report.entries());
}

#[test]
fn easyeda_importer_makes_no_network_request() {
    // The denial applies only to the spawned thread, so other tests keep networking.
    std::thread::spawn(|| {
        // Platforms without a way to deny networking still run the import.
        if ticad_platform::deny_networking_on_this_thread() {
            assert!(std::net::TcpListener::bind("127.0.0.1:0").is_err(), "networking is not denied");
        } else {
            assert!(!std::env::consts::OS.eq("linux"), "networking could not be denied");
        }
        for name in ["board_std.json", "board_pro.epro"] {
            let (board, _) = import(&fixture(name)).unwrap();
            assert_eq!(board.footprints.len(), 4);
        }
    })
    .join()
    .unwrap();
}

/// An enabled inner layer with nothing on it is still a layer of the board: through-hole pads
/// are on it.
#[test]
fn easyeda_keeps_empty_inner_layers() {
    let doc = br#"{"head":{"docType":"3","x":0,"y":0},"layers":["21~Inner1~#000~true~false~true~","22~Inner2~#000~true~false~true~"],
        "shape":["PAD~ELLIPSE~10~10~6~6~11~A~1~1.5~~0~g1~0~~Y~0","TRACK~1~10~~0 0 100 0~g2~0"]}"#;
    let (board, report) = import_bytes(doc).unwrap();
    assert_eq!(counts(&board)["copper_layers"], 4, "{:#?}", report.entries());
    let findings = check_integrity(&board);
    assert!(findings.is_empty(), "{findings:#?}");
}

/// A net class that sets only some values takes the others from the board defaults.
#[test]
fn easyeda_partial_net_class_falls_back_to_board_rules() {
    let doc = br#"{"head":{"docType":"3"},"shape":["TRACK~1~1~A~0 0 100 0~g~0"],
        "DRCRULE":{"Default":{"trackWidth":1,"clearance":0.6,"viaHoleDiameter":2.4,"viaHoleD":1.2},
                   "WIDE":{"trackWidth":2,"nets":["A"]}}}"#;
    let (board, _) = import_bytes(doc).unwrap();
    let net = board.tracks[0].net;
    let p = board.net_params(net).unwrap();
    assert_eq!((p.track_width, p.clearance, p.via_diameter, p.via_drill), (508_000, 152_400, 609_600, 304_800));
}

/// Polygon pads keep their shape through a save, and the save is not refused.
#[test]
fn easyeda_polygon_pads_survive_a_save() {
    let doc = br#"{"head":{"docType":"3"},"shape":["LIB~0~0~package`P`~~~g0~1#@$PAD~POLYGON~10~10~8~8~1~A~1~0~6 6 14 6 14 14~90~g1~0~~Y~0"]}"#;
    let (board, _) = import_bytes(doc).unwrap();
    assert!(ticad_core::save::unwritable(&Board::new(), &board).is_empty());
    let points = |b: &Board| match &b.footprints[0].pads[0].shape {
        PadShape::Custom { prims, .. } => match &prims[0].geom {
            GraphicGeom::Poly(points) => points.clone(),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    };
    assert_eq!(points(&board), [mm(1.524, 1.524), mm(3.556, 1.524), mm(3.556, 3.556)]);
    assert_eq!(points(&save_and_reopen(&board)), points(&board));
}

/// The footprint header names its side, whatever layer its pads are on.
#[test]
fn easyeda_footprint_side_comes_from_the_header() {
    let doc = br#"{"head":{"docType":"3"},"shape":["LIB~0~0~package`P`~~~g0~1#@$PAD~RECT~0~0~4~4~2~A~1~0~~0~g1~0"]}"#;
    let (board, _) = import_bytes(doc).unwrap();
    assert_eq!(board.footprints[0].layer, LayerId::F_CU);
}

/// The expected values are those of KiCad 10.0.9's import of the same records.
#[test]
fn easyeda_professional_text_origin_and_side() {
    let text = |layer: u8, origin: u8, mirror: u8| {
        format!("[\"STRING\",\"s\",0,{layer},0,0,\"T\",\"default\",60,6,0,0,{origin},0,0,0,{mirror},0]\n")
    };
    let pcb = [text(3, 1, 0), text(3, 5, 0), text(3, 9, 1), text(4, 3, 0), text(4, 3, 1)].concat();
    let (board, _) = import_bytes(&zip(&[("PCB/b.epcb", &pcb)])).unwrap();
    let got: Vec<_> = board.texts.iter().map(|t| (t.h, t.v, t.style.mirrored)).collect();
    assert_eq!(
        got,
        [
            (HAlign::Left, VAlign::Top, false),
            (HAlign::Center, VAlign::Center, false),
            (HAlign::Right, VAlign::Bottom, true),
            (HAlign::Left, VAlign::Bottom, true),
            (HAlign::Left, VAlign::Bottom, false),
        ]
    );
}

/// The corner radius is a percentage of the short side, and the angle of a polygon pad turns its
/// points about the pad. The expected values are those of KiCad 10.0.9.
#[test]
fn easyeda_professional_rounded_and_turned_polygon_pads() {
    let pcb = "[\"COMPONENT\",\"c\",0,1,0,0,0,{\"Footprint\":\"f\"},0]\n";
    let footprint = "[\"PAD\",\"a\",0,\"\",1,\"1\",-200,0,0,null,[\"RECT\",80,40,25],[],0,0,0,1]\n\
                     [\"PAD\",\"b\",0,\"\",1,\"2\",100,0,90,null,[\"POLY\",[100,0,\"L\",140,0,140,20,100,0]],[],0,0,0,1]\n";
    let (board, _) = import_bytes(&zip(&[("PCB/b.epcb", pcb), ("FOOTPRINT/f.efoo", footprint)])).unwrap();
    let pads = &board.footprints[0].pads;
    assert_eq!(pads[0].shape, PadShape::RoundRect { rratio: 0.25 });
    let PadShape::Custom { prims, .. } = &pads[1].shape else { panic!("{:?}", pads[1].shape) };
    let GraphicGeom::Poly(points) = &prims[0].geom else { panic!("{prims:?}") };
    // (40, 0) and (40, 20) mil from the pad, turned a quarter turn counter-clockwise.
    assert_eq!(points, &[mm(2.54, 0.0), mm(2.54, -1.016), mm(2.032, -1.016)]);
}

#[test]
fn easyeda_footprint_holes_and_circles_stay_circles() {
    let pcb = "[\"COMPONENT\",\"c\",0,1,100,100,0,{\"Footprint\":\"f\"},0]\n\
               [\"POLY\",\"o\",0,\"\",11,4,[\"CIRCLE\",0,0,500],0]\n";
    let footprint = "[\"FILL\",\"h\",0,\"\",12,0.2,0,[\"CIRCLE\",0,0,40],0]\n";
    let (board, report) = import_bytes(&zip(&[("PCB/b.epcb", pcb), ("FOOTPRINT/f.efoo", footprint)])).unwrap();
    let edge: Vec<_> = board
        .graphics
        .iter()
        .chain(&board.footprints[0].graphics)
        .filter(|g| g.layer == LayerId::EDGE_CUTS)
        .collect();
    assert_eq!(edge.len(), 2, "{:#?}", report.entries());
    assert!(edge.iter().all(|g| !g.filled && matches!(g.geom, GraphicGeom::Simple(Shape::Circle { .. }))), "{edge:?}");
}

#[test]
fn easyeda_reports_what_it_does_not_read() {
    let (_, report) = import(&fixture("board_std.json")).unwrap();
    for what in ["mask and paste expansions", "pour fills", "locked flags"] {
        assert_eq!(reported(&report, what), 1, "{what}: {:#?}", report.entries());
    }
    let board = "[\"POLY\",\"o\",0,\"\",11,4,[\"R\",0,100,200,100,0,10],0]\n";
    let (_, report) = import_bytes(&zip(&[("PCB/b.epcb", board)])).unwrap();
    assert_eq!(reported(&report, "corner radius"), 1, "{:#?}", report.entries());
}

#[test]
fn easyeda_bounds_footprint_expansion() {
    // One large footprint placed many times: a small file that would expand without bound.
    let mut footprint = String::from("[\"FILL\",\"f\",0,\"\",3,6,0,[[0,0,\"L\"");
    for i in 0..100_000 {
        footprint += &format!(",{},{}", i % 100, i % 7);
    }
    footprint += "]],0]\n";
    let board: String =
        (0..1000).map(|i| format!("[\"COMPONENT\",\"c{i}\",0,1,0,0,0,{{\"Footprint\":\"f\"}},0]\n")).collect();
    let data = zip(&[("PCB/b.epcb", &board), ("FOOTPRINT/f.efoo", &footprint)]);
    let error = import_bytes(&data).unwrap_err();
    assert!(error.0.contains("expand"), "{error}");
}

/// The expected kinds, layers, nets and priorities are those of KiCad 10.0.9's import.
#[test]
fn easyeda_solid_regions_and_fills_are_zones() {
    let doc = br#"{"head":{"docType":"3"},"shape":[
        "SOLIDREGION~1~GND~M 0 0 L 10 0 L 10 10 L 0 10 Z M 4 4 L 6 4 L 6 6 Z~solid~a~0",
        "SOLIDREGION~3~~M 20 0 L 30 0 L 30 10 Z~solid~b~0",
        "SOLIDREGION~3~~M 40 0 L 50 0 L 50 10 Z~cutout~c~0",
        "LIB~100~0~package`P`~90~~g~1#@$SOLIDREGION~1~~M 100 0 L 110 0 L 110 10 Z~cutout~d~0"]}"#;
    let (board, _) = import_bytes(doc).unwrap();
    assert_eq!(board.zones.len(), 3);
    let copper = board.zones.iter().find(|z| z.layers.contains(LayerId::F_CU)).unwrap();
    assert_eq!((board.net_name(copper.net), copper.priority, copper.outline.len()), ("GND", 100, 2));
    assert_eq!((copper.clearance, copper.min_thickness, copper.fills.len()), (0, 0, 1));
    let silk: Vec<_> = board.zones.iter().filter(|z| z.layers.contains(LayerId::F_SILKS)).collect();
    assert_eq!(silk.iter().map(|z| (z.keepout.is_some(), z.fills.len())).collect::<Vec<_>>(), [(false, 1), (true, 0)]);
    // A cut-out in a footprint is a rule area of the footprint, at the place it has in the file.
    let fp = &board.footprints[0];
    assert_eq!(fp.zones.len(), 1);
    assert_eq!(fp.zone_on_board(&fp.zones[0]).outline[0], [mm(25.4, 0.0), mm(27.94, 0.0), mm(27.94, 2.54)]);
    let reloaded = save_and_reopen(&board);
    assert_eq!(reloaded.zones.len(), 3);
    assert_eq!(reloaded.footprints[0].zones.len(), 1);
    let fills = |b: &Board| b.zones.iter().map(|z| z.fills.len()).sum::<usize>();
    assert_eq!(fills(&reloaded), 2);

    let tri = |x: i32| format!("[{x},0,\"L\",{},0,{},100,{x},0]", x + 100, x + 100);
    let pcb = format!("[\"FILL\",\"f\",0,\"GND\",1,1,0,[{},{}],0]\n", tri(0), tri(200));
    let (board, _) = import_bytes(&zip(&[("PCB/b.epcb", &pcb)])).unwrap();
    let z = board.zones.iter().next().unwrap();
    assert_eq!((board.zones.len(), board.net_name(z.net), z.priority, z.fills.len()), (1, "GND", 500, 2));
    // Two separate areas in one fill: the outline is their bounding box.
    assert_eq!(z.outline.len(), 1);
    let corners: std::collections::BTreeSet<_> = z.outline[0].iter().map(|p| (p.x, p.y)).collect();
    assert_eq!(corners, [(0, 0), (7_620_000, 0), (7_620_000, -2_540_000), (0, -2_540_000)].into());
}

#[test]
fn easyeda_lists_layers_for_preview() {
    let registry = ImporterRegistry::with_builtins();
    let importer = registry.get("easyeda").unwrap();
    for name in ["board_std.json", "board_pro.epro"] {
        let layers = importer.layers(&fixture(name)).unwrap();
        let get = |n: &str| layers.iter().find(|l| l.name == n).unwrap_or_else(|| panic!("{name}: {n}"));
        assert_eq!(get("TopLayer").matched, Some(LayerId::F_CU), "{name}");
        assert_eq!(get("BottomLayer").matched, Some(LayerId::B_CU), "{name}");
        assert_eq!(get("Inner1").matched, Some(LayerId::inner(1)), "{name}");
        assert_eq!(get("BoardOutLine").matched, Some(LayerId::EDGE_CUTS), "{name}");
        assert!(get("BoardOutLine").objects > 0 && get("TopSilkLayer").objects > 0, "{name}: {layers:?}");
    }
    // Objects of a bottom footprint count on the flipped layer, once for each placement.
    let pcb = "[\"COMPONENT\",\"a\",0,1,0,0,0,{\"Footprint\":\"f\"},0]\n\
               [\"COMPONENT\",\"b\",0,2,0,0,0,{\"Footprint\":\"f\"},0]\n\
               [\"LINE\",\"l\",0,\"\",1,0,0,10,0,6,0]\n";
    let footprint = "[\"FILL\",\"h\",0,\"\",3,6,0,[[\"CIRCLE\",0,0,40]],0]\n";
    let path = std::env::temp_dir().join(format!("ticad_easyeda_layers_{}", std::process::id()));
    std::fs::write(&path, zip(&[("PCB/b.epcb", pcb), ("FOOTPRINT/f.efoo", footprint)])).unwrap();
    let layers = importer.layers(&path);
    std::fs::remove_file(&path).unwrap();
    let layers = layers.unwrap();
    let objects = |n: &str| layers.iter().find(|l| l.name == n).unwrap().objects;
    assert_eq!((objects("TopLayer"), objects("TopSilkLayer"), objects("BottomSilkLayer")), (1, 1, 1), "{layers:?}");
    assert!(importer.layers(&fixture("counts.json")).is_err());
}

/// A ZIP archive of stored entries.
fn zip(entries: &[(&str, &str)]) -> Vec<u8> {
    let (mut out, mut central) = (Vec::new(), Vec::new());
    let le16 = |v: &mut Vec<u8>, n: usize| v.extend((n as u16).to_le_bytes());
    let le32 = |v: &mut Vec<u8>, n: usize| v.extend((n as u32).to_le_bytes());
    for (name, text) in entries {
        let mut crc = flate2::Crc::new();
        crc.update(text.as_bytes());
        let offset = out.len();
        out.extend(b"PK\x03\x04");
        out.extend([0; 22]);
        le16(&mut out, name.len());
        le16(&mut out, 0);
        out.extend(name.as_bytes());
        out.extend(text.as_bytes());
        central.extend(b"PK\x01\x02");
        central.extend([0; 12]);
        le32(&mut central, crc.sum() as usize);
        le32(&mut central, text.len());
        le32(&mut central, text.len());
        le16(&mut central, name.len());
        central.extend([0; 12]);
        le32(&mut central, offset);
        central.extend(name.as_bytes());
    }
    let at = out.len();
    out.extend(&central);
    out.extend(b"PK\x05\x06");
    out.extend([0; 4]);
    le16(&mut out, entries.len());
    le16(&mut out, entries.len());
    le32(&mut out, central.len());
    le32(&mut out, at);
    le16(&mut out, 0);
    out
}
