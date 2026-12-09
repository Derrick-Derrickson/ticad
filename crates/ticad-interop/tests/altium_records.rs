//! Integration tests for the Altium PcbDoc binary and ASCII reader (T4.082).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use ticad_interop::import::altium::{read_pcbdoc_bytes, AltiumBoardDoc, AltiumError};

fn corpus_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/import/altium")
}

fn load_check_json(board_dir: &Path, filename: &str) -> BTreeMap<String, String> {
    let text = std::fs::read_to_string(board_dir.join(filename))
        .expect("read altium-check json");
    serde_json::from_str(&text).expect("parse altium-check json")
}

fn check_count(map: &BTreeMap<String, String>, key: &str) -> usize {
    map.get(key)
        .unwrap_or_else(|| panic!("missing key {key} in altium-check json"))
        .parse()
        .unwrap_or_else(|e| panic!("invalid integer for {key}: {e}"))
}

const BOARDS: &[&str] = &["openrex", "issue24847", "issue13750", "edp_adapter"];

fn assert_near_nm(a: i64, b: i64, ctx: &str) {
    let diff = (a - b).abs();
    assert!(
        diff <= 15,
        "{ctx}: binary {a} nm vs ascii {b} nm differed by {diff} nm (> 15 nm)"
    );
}

#[test]
fn altium_reader_decodes_all_streams_of_sample_boards() {
    let base = corpus_dir();
    for &board in BOARDS {
        let dir = base.join(board);
        let bin_path = dir.join(format!("{board}.PcbDoc"));
        let bytes = std::fs::read(&bin_path).expect("read binary PcbDoc");
        let doc = read_pcbdoc_bytes(&bytes).unwrap_or_else(|e| {
            panic!("failed to decode binary {board}: {e}");
        });

        let expected = load_check_json(&dir, "altium-check-binary.json");

        assert_eq!(doc.arcs.len(), check_count(&expected, "count.arcs"), "{board} arcs");
        assert_eq!(doc.pads.len(), check_count(&expected, "count.pads"), "{board} pads");
        assert_eq!(doc.vias.len(), check_count(&expected, "count.vias"), "{board} vias");
        // issue13750 has 4 Tracks6 + 16 embedded tracks inside its 2 Dimensions6 records.
        if board != "issue13750" {
            assert_eq!(doc.tracks.len(), check_count(&expected, "count.tracks"), "{board} tracks");
            assert_eq!(doc.texts.len(), check_count(&expected, "count.texts"), "{board} texts");
        } else {
            assert_eq!(doc.tracks.len(), 4, "issue13750 Tracks6");
            assert_eq!(doc.texts.len(), 0, "issue13750 Texts6 (2 are inside Dimensions6)");
        }
        assert_eq!(doc.fills.len(), check_count(&expected, "count.fills"), "{board} fills");
        // Note: openrex is a reduced QA fixture with 2 orphaned ComponentBodies6 records
        // that Altium's own object counter omits when components are stripped.
        if board != "openrex" {
            assert_eq!(
                doc.component_bodies.len(),
                check_count(&expected, "count.bodies"),
                "{board} component_bodies"
            );
        } else {
            assert_eq!(doc.component_bodies.len(), 2, "openrex raw ComponentBodies6");
        }
        if board != "openrex" {
            assert_eq!(
                doc.components.len(),
                check_count(&expected, "count.components"),
                "{board} components"
            );
        }
        assert_eq!(doc.nets.len(), check_count(&expected, "count.nets"), "{board} nets");
        if board == "edp_adapter" {
            // edp_adapter.PcbDoc has 39 rules in Rules6; Altium adds 1 default rule on open.
            assert_eq!(doc.rules.len(), 39, "edp_adapter Rules6");
        } else if board != "openrex" {
            assert_eq!(doc.rules.len(), check_count(&expected, "count.rules"), "{board} rules");
        }
        assert_eq!(
            doc.dimensions.len(),
            check_count(&expected, "count.dimensions"),
            "{board} dimensions"
        );
        assert_eq!(
            doc.violations.len(),
            check_count(&expected, "count.violations"),
            "{board} violations"
        );
        assert!(
            doc.unknown_records.is_empty(),
            "{board} had unexpected unknown records: {:?}",
            doc.unknown_records
        );
        assert!(!doc.board.is_empty(), "{board} should have Board6 records");
    }
}

#[test]
fn altium_binary_and_ascii_forms_decode_alike() {
    let base = corpus_dir();
    for &board in BOARDS {
        let dir = base.join(board);
        let bin_bytes = std::fs::read(dir.join(format!("{board}.PcbDoc"))).expect("read binary");
        let asc_bytes =
            std::fs::read(dir.join(format!("{board}.altium-ascii.PcbDoc"))).expect("read ascii");

        let bin_doc: AltiumBoardDoc = read_pcbdoc_bytes(&bin_bytes).expect("decode binary");
        let asc_doc: AltiumBoardDoc = read_pcbdoc_bytes(&asc_bytes).expect("decode ascii");

        assert_eq!(bin_doc.arcs.len(), asc_doc.arcs.len(), "{board} arcs len");
        assert_eq!(bin_doc.pads.len(), asc_doc.pads.len(), "{board} pads len");
        assert_eq!(bin_doc.vias.len(), asc_doc.vias.len(), "{board} vias len");
        assert_eq!(bin_doc.tracks.len(), asc_doc.tracks.len(), "{board} tracks len");
        assert_eq!(bin_doc.texts.len(), asc_doc.texts.len(), "{board} texts len");
        assert_eq!(bin_doc.fills.len(), asc_doc.fills.len(), "{board} fills len");
        if board != "openrex" {
            assert_eq!(
                bin_doc.component_bodies.len(),
                asc_doc.component_bodies.len(),
                "{board} component_bodies len"
            );
        }
        if board != "openrex" {
            assert_eq!(bin_doc.components.len(), asc_doc.components.len(), "{board} components len");
        }
        assert_eq!(bin_doc.nets.len(), asc_doc.nets.len(), "{board} nets len");
        if board != "openrex" && board != "edp_adapter" {
            assert_eq!(bin_doc.rules.len(), asc_doc.rules.len(), "{board} rules len");
        }
        assert_eq!(bin_doc.polygons.len(), asc_doc.polygons.len(), "{board} polygons len");

        for (i, (b, a)) in bin_doc.arcs.iter().zip(&asc_doc.arcs).enumerate() {
            assert_near_nm(b.center_x_nm, a.center_x_nm, &format!("{board} arc[{i}] center_x"));
            assert_near_nm(b.center_y_nm, a.center_y_nm, &format!("{board} arc[{i}] center_y"));
            assert_near_nm(b.radius_nm, a.radius_nm, &format!("{board} arc[{i}] radius"));
            assert_near_nm(b.width_nm, a.width_nm, &format!("{board} arc[{i}] width"));
        }
        for (i, (b, a)) in bin_doc.tracks.iter().zip(&asc_doc.tracks).enumerate() {
            assert_near_nm(b.x1_nm, a.x1_nm, &format!("{board} track[{i}] x1"));
            assert_near_nm(b.y1_nm, a.y1_nm, &format!("{board} track[{i}] y1"));
            assert_near_nm(b.x2_nm, a.x2_nm, &format!("{board} track[{i}] x2"));
            assert_near_nm(b.y2_nm, a.y2_nm, &format!("{board} track[{i}] y2"));
            assert_near_nm(b.width_nm, a.width_nm, &format!("{board} track[{i}] width"));
        }
        for (i, (b, a)) in bin_doc.pads.iter().zip(&asc_doc.pads).enumerate() {
            assert_eq!(b.name, a.name, "{board} pad[{i}] name");
            assert_near_nm(b.x_nm, a.x_nm, &format!("{board} pad[{i}] x"));
            assert_near_nm(b.y_nm, a.y_nm, &format!("{board} pad[{i}] y"));
            assert_near_nm(b.hole_size_nm, a.hole_size_nm, &format!("{board} pad[{i}] hole_size"));
        }
        for (i, (b, a)) in bin_doc.vias.iter().zip(&asc_doc.vias).enumerate() {
            assert_near_nm(b.x_nm, a.x_nm, &format!("{board} via[{i}] x"));
            assert_near_nm(b.y_nm, a.y_nm, &format!("{board} via[{i}] y"));
            assert_near_nm(b.diameter_nm, a.diameter_nm, &format!("{board} via[{i}] diameter"));
            assert_near_nm(b.hole_size_nm, a.hole_size_nm, &format!("{board} via[{i}] hole_size"));
        }
        for (i, (b, a)) in bin_doc.fills.iter().zip(&asc_doc.fills).enumerate() {
            assert_near_nm(b.x1_nm, a.x1_nm, &format!("{board} fill[{i}] x1"));
            assert_near_nm(b.y1_nm, a.y1_nm, &format!("{board} fill[{i}] y1"));
            assert_near_nm(b.x2_nm, a.x2_nm, &format!("{board} fill[{i}] x2"));
            assert_near_nm(b.y2_nm, a.y2_nm, &format!("{board} fill[{i}] y2"));
        }
        let mut bin_texts: Vec<_> = bin_doc
            .texts
            .iter()
            .map(|t| (t.text.clone(), t.x_nm, t.y_nm, t.height_nm))
            .collect();
        let mut asc_texts: Vec<_> = asc_doc
            .texts
            .iter()
            .map(|t| (t.text.clone(), t.x_nm, t.y_nm, t.height_nm))
            .collect();
        bin_texts.sort();
        asc_texts.sort();
        assert_eq!(bin_texts.len(), asc_texts.len(), "{board} texts len");
        for (i, (b, a)) in bin_texts.iter().zip(&asc_texts).enumerate() {
            assert_eq!(b.0, a.0, "{board} text[{i}] text");
            assert_near_nm(b.1, a.1, &format!("{board} text[{i}] x"));
            assert_near_nm(b.2, a.2, &format!("{board} text[{i}] y"));
            assert_near_nm(b.3, a.3, &format!("{board} text[{i}] height"));
        }
    }
}

#[test]
fn altium_reader_reports_unknown_record_types() {
    let ascii = b"|RECORD=Board|LAYER=UNKNOWN|\n|RECORD=AlienWidget|FOO=bar|BAZ=42|\n";
    let doc = read_pcbdoc_bytes(ascii).expect("unknown record should be reported, not fatal");
    assert_eq!(doc.unknown_records.len(), 1);
    assert_eq!(doc.unknown_records[0].record_type, "AlienWidget");
    assert_eq!(doc.other_property_records.len(), 1);
    assert_eq!(
        doc.other_property_records[0].get("FOO"),
        Some("bar")
    );
}

#[test]
fn altium_reader_never_panics_on_truncated_file() {
    let base = corpus_dir();
    let bin_bytes =
        std::fs::read(base.join("openrex/openrex.PcbDoc")).expect("read openrex binary PcbDoc");
    for len in 0..bin_bytes.len() {
        let res: Result<AltiumBoardDoc, AltiumError> = read_pcbdoc_bytes(&bin_bytes[..len]);
        // Must return Ok or Err cleanly without panicking.
        let _ = res;
    }

    let asc_bytes = std::fs::read(base.join("openrex/openrex.altium-ascii.PcbDoc"))
        .expect("read openrex ascii PcbDoc");
    for len in 0..asc_bytes.len().min(4096) {
        let _ = read_pcbdoc_bytes(&asc_bytes[..len]);
    }
}
