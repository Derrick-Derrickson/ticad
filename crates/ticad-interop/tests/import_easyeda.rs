//! Integration tests for the EasyEDA board importer (T4.081).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use ticad_interop::import::{ImportError, ImportOptions, ImportReport, ImporterRegistry};
use ticad_model::integrity::check_integrity;
use ticad_model::{Board, LayerId, PadKind, Point, TrackGeom};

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
    let expected: BTreeMap<String, BTreeMap<String, usize>> =
        serde_json::from_slice(&std::fs::read(fixture("counts.json")).unwrap()).unwrap();
    assert_eq!(expected.len(), 2);
    for (name, expected) in &expected {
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
        assert_eq!(fp("R2").angle, 90.0);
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
    let (start, mid, end) = board
        .tracks
        .iter()
        .find_map(|t| match t.geom {
            TrackGeom::Arc { start, mid, end } => Some((start, mid, end)),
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
    // Bottom side, turned 90 degrees: pad 1 is mirrored to +x, then turned to +y (up).
    assert_eq!(fp("R2").pads[0].pos, mm(20.32, 9.398));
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
    assert_eq!(reported(&report, "Plane/plane"), 1, "{:#?}", report.entries());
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
            assert!(std::net::UdpSocket::bind("127.0.0.1:0").is_err(), "networking is not denied");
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
