//! Integration tests for the Altium PcbDoc binary and ASCII reader (T4.082).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use ticad_interop::import::altium::records::{get_prop, AltiumPropertyRecord, AltiumRegion};
use ticad_interop::import::altium::{read_pcbdoc_bytes, AltiumBoardDoc, AltiumError};

fn corpus_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/import/altium")
}

fn load_check_json(board_dir: &Path, filename: &str) -> BTreeMap<String, String> {
    let text =
        std::fs::read_to_string(board_dir.join(filename)).expect("read altium-check json");
    serde_json::from_str(&text).expect("parse altium-check json")
}

fn check_count(map: &BTreeMap<String, String>, key: &str) -> usize {
    map.get(key)
        .unwrap_or_else(|| panic!("missing key {key} in altium-check json"))
        .parse()
        .unwrap_or_else(|e| panic!("invalid integer for {key}: {e}"))
}

const BOARDS: &[&str] = &["openrex", "issue24847", "issue13750", "edp_adapter"];

fn split_plane_count(polygons: &[AltiumPropertyRecord]) -> usize {
    polygons
        .iter()
        .filter(|p| {
            p.get("POLYGONTYPE")
                .is_some_and(|t| t.eq_ignore_ascii_case("Split Plane"))
        })
        .count()
}

fn non_split_polygon_count(polygons: &[AltiumPropertyRecord]) -> usize {
    polygons.len() - split_plane_count(polygons)
}

fn angles_match_deg(a: f64, b: f64) -> bool {
    let d = (a - b).rem_euclid(360.0);
    d < 1e-6 || (360.0 - d) < 1e-6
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

        // issue13750 has 4 Tracks6 + 16 embedded tracks (8 per dimension) and 0 Texts6 + 2
        // embedded texts (1 per dimension) inside its 2 Dimensions6 records.
        let dim_count = check_count(&expected, "count.dimensions");
        assert_eq!(doc.dimensions.len(), dim_count, "{board} dimensions");
        if board != "issue13750" {
            assert_eq!(doc.tracks.len(), check_count(&expected, "count.tracks"), "{board} tracks");
            assert_eq!(doc.texts.len(), check_count(&expected, "count.texts"), "{board} texts");
        } else {
            assert_eq!(
                doc.tracks.len() + dim_count * 8,
                check_count(&expected, "count.tracks"),
                "{board} tracks + dimension tracks"
            );
            assert_eq!(
                doc.texts.len() + dim_count,
                check_count(&expected, "count.texts"),
                "{board} texts + dimension texts"
            );
        }
        assert_eq!(doc.fills.len(), check_count(&expected, "count.fills"), "{board} fills");

        // openrex is a reduced QA fixture with 1 orphaned Component and 2 orphaned ComponentBodies6
        // records that Altium's own object counter omits when components are stripped.
        if board != "openrex" {
            assert_eq!(
                doc.component_bodies.len(),
                check_count(&expected, "count.bodies"),
                "{board} component_bodies"
            );
            assert_eq!(
                doc.components.len(),
                check_count(&expected, "count.components"),
                "{board} components"
            );
        } else {
            assert_eq!(check_count(&expected, "count.bodies"), 0, "openrex check bodies");
            assert_eq!(check_count(&expected, "count.components"), 0, "openrex check components");
        }

        assert_eq!(doc.nets.len(), check_count(&expected, "count.nets"), "{board} nets");

        // Polygons6 contains both Polygon and Split Plane records; Altium's count.polygons counts
        // non-split-plane polygons, while Split Planes are counted in count.regions.
        assert_eq!(
            non_split_polygon_count(&doc.polygons),
            check_count(&expected, "count.polygons"),
            "{board} polygons"
        );

        // Regions6 and ShapeBasedRegions6 are parallel representations of the same copper regions
        // and must not be double-counted. Altium's count.regions = Regions6 + BoardRegions + Split Planes.
        assert_eq!(
            doc.regions.len(),
            doc.shape_based_regions.len(),
            "{board} Regions6 vs ShapeBasedRegions6 must match 1:1"
        );
        let unique_regions =
            doc.regions.len() + doc.board_regions.len() + split_plane_count(&doc.polygons);
        if board == "openrex" {
            // Stripped QA fixture has no BoardRegions stream; Altium synthesizes 1 on open.
            assert_eq!(unique_regions + 1, check_count(&expected, "count.regions"), "{board} regions");
        } else {
            assert_eq!(unique_regions, check_count(&expected, "count.regions"), "{board} regions");
        }

        // Classes6 omits Altium's synthesized built-in class(es): openrex has 0 stored classes
        // and Altium synthesizes 15 built-in classes on open; other boards omit 1 built-in class.
        let expected_classes = check_count(&expected, "count.classes");
        if board == "openrex" {
            assert_eq!(doc.classes.len() + 15, expected_classes, "{board} classes");
        } else {
            assert_eq!(doc.classes.len() + 1, expected_classes, "{board} classes");
        }

        // edp_adapter.PcbDoc has 1 fewer rule in Rules6 than Altium's count.rules (Altium adds
        // 1 default rule on open).
        let expected_rules = check_count(&expected, "count.rules");
        if board == "edp_adapter" {
            assert_eq!(doc.rules.len() + 1, expected_rules, "{board} rules");
        } else if board != "openrex" {
            assert_eq!(doc.rules.len(), expected_rules, "{board} rules");
        }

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

        // Binary primitive streams must preserve raw record properties (zero dropped bytes).
        for (i, t) in doc.tracks.iter().enumerate() {
            assert!(!t.properties.is_empty(), "{board} track[{i}] missing properties");
            assert!(
                get_prop(&t.properties, "RAW_BINARY_RECORD").is_some(),
                "{board} track[{i}] missing RAW_BINARY_RECORD"
            );
        }
        for (i, p) in doc.pads.iter().enumerate() {
            assert!(!p.properties.is_empty(), "{board} pad[{i}] missing properties");
            assert!(
                get_prop(&p.properties, "RAW_BINARY_RECORD").is_some(),
                "{board} pad[{i}] missing RAW_BINARY_RECORD"
            );
        }
        for (i, a) in doc.arcs.iter().enumerate() {
            assert!(
                get_prop(&a.properties, "RAW_BINARY_RECORD").is_some(),
                "{board} arc[{i}] missing RAW_BINARY_RECORD"
            );
        }
        for (i, v) in doc.vias.iter().enumerate() {
            assert!(
                get_prop(&v.properties, "RAW_BINARY_RECORD").is_some(),
                "{board} via[{i}] missing RAW_BINARY_RECORD"
            );
        }
        for (i, f) in doc.fills.iter().enumerate() {
            assert!(
                get_prop(&f.properties, "RAW_BINARY_RECORD").is_some(),
                "{board} fill[{i}] missing RAW_BINARY_RECORD"
            );
        }
        for (i, txt) in doc.texts.iter().enumerate() {
            assert!(
                get_prop(&txt.properties, "RAW_BINARY_RECORD").is_some(),
                "{board} text[{i}] missing RAW_BINARY_RECORD"
            );
        }
        for (i, r) in doc.regions.iter().enumerate() {
            assert!(
                get_prop(&r.properties, "RAW_BINARY_RECORD").is_some(),
                "{board} region[{i}] missing RAW_BINARY_RECORD"
            );
        }
        for (i, r) in doc.shape_based_regions.iter().enumerate() {
            assert!(
                get_prop(&r.properties, "RAW_BINARY_RECORD").is_some(),
                "{board} shape_based_region[{i}] missing RAW_BINARY_RECORD"
            );
        }
        for (i, r) in doc.board_regions.iter().enumerate() {
            assert!(
                get_prop(&r.properties, "RAW_BINARY_RECORD").is_some(),
                "{board} board_region[{i}] missing RAW_BINARY_RECORD"
            );
        }
    }
}

fn sort_key_for_props(rec: &AltiumPropertyRecord) -> (String, String, String, String, String, String) {
    (
        rec.get("NAME").unwrap_or("").to_owned(),
        rec.get("RULEKIND").unwrap_or("").to_owned(),
        rec.get("SOURCEUNIQUEID").unwrap_or("").to_owned(),
        rec.get("LAYER").unwrap_or("").to_owned(),
        rec.get("POLYGONTYPE").unwrap_or("").to_owned(),
        rec.get("NET").unwrap_or("").to_owned(),
    )
}

/// Keys that Altium itself adds on ASCII save across property-text streams.
const ASCII_SAVE_ADDED_KEYS: &[&str] = &["ID", "INDEXFORSAVE", "JUMPERSVISIBLE", "RECORD", "UNIQUEID"];

/// Keys that Altium drops or rewrites when saving Polygons6 to ASCII.
const POLYGON_EXCLUDED_KEYS: &[&str] = &[
    "ID",
    "INDEXFORSAVE",
    "KEEPOUT",
    "OBEYPOLYGONCUTOUT",
    "OPTIMALVOIDROTATION",
    "RECORD",
    "RESTORELAYER",
];

/// Keys that Altium drops or adds when saving Components6 to ASCII.
const COMPONENT_EXCLUDED_KEYS: &[&str] = &[
    "FLIPPED",
    "FLIPPINGCHANGED",
    "ID",
    "INDEXFORSAVE",
    "JUMPERSVISIBLE",
    "KEEPOUT",
    "RECORD",
    "UNICODE",
    "UNICODE__FOOTPRINTDESCRIPTION",
    "UNICODE__SOURCEDESCRIPTION",
    "UNIQUEID",
];

/// Returns true if `key` (already uppercased) is a Rules6 property that differs between a
/// binary rule and the DXPRule record Altium writes for it in ASCII. The ASCII reader takes
/// rules from the DXPRule records, which carry the same scope queries and values as the
/// binary; only save bookkeeping and a few keys Altium 20 adds or drops on save differ.
fn is_rule_excluded_key(key: &str) -> bool {
    matches!(
        key,
        // Save bookkeeping.
        "RECORD" | "INDEXFORSAVE"
        // Binary stores LAYER=UNKNOWN for rules; the DXPRule says TOP.
        | "LAYER"
        // Binary-only flags that the ASCII save drops.
        | "KEEPOUT" | "ISTENTINGTOP"
        // Keys newer Altium versions add when saving older designs.
        | "USEDELAYUNITS" | "GENERICCLEARANCE" | "IGNOREPADTOPADCLEARANCEINFOOTPRINT"
        | "OBJECTCLEARANCES"
    )
}

fn assert_record_props_equal(
    b: &AltiumPropertyRecord,
    a: &AltiumPropertyRecord,
    board: &str,
    kind: &str,
    idx: usize,
    is_excluded: impl Fn(&str) -> bool,
) {
    let b_map: std::collections::BTreeMap<String, &str> = b
        .properties
        .iter()
        .map(|(k, v)| (k.to_ascii_uppercase(), v.as_str()))
        .collect();
    let a_map: std::collections::BTreeMap<String, &str> = a
        .properties
        .iter()
        .map(|(k, v)| (k.to_ascii_uppercase(), v.as_str()))
        .collect();

    for (k, &bv) in &b_map {
        if is_excluded(k) {
            continue;
        }
        let Some(&av) = a_map.get(k) else {
            panic!("{board} {kind}[{idx}] key {k} present in binary but missing in ASCII");
        };
        assert_eq!(bv, av, "{board} {kind}[{idx}] key {k}");
    }
    for k in a_map.keys() {
        if is_excluded(k) {
            continue;
        }
        assert!(
            b_map.contains_key(k),
            "{board} {kind}[{idx}] key {k} present in ASCII but missing in binary"
        );
    }
}

fn assert_shared_props_equal(
    bin_recs: &[AltiumPropertyRecord],
    asc_recs: &[AltiumPropertyRecord],
    board: &str,
    kind: &str,
    is_excluded: impl Fn(&str) -> bool,
) {
    assert_eq!(bin_recs.len(), asc_recs.len(), "{board} {kind} len");
    let mut bin_sorted: Vec<&AltiumPropertyRecord> = bin_recs.iter().collect();
    let mut asc_sorted: Vec<&AltiumPropertyRecord> = asc_recs.iter().collect();
    bin_sorted.sort_by_key(|r| sort_key_for_props(r));
    asc_sorted.sort_by_key(|r| sort_key_for_props(r));
    for (i, (b, a)) in bin_sorted.iter().zip(&asc_sorted).enumerate() {
        assert_record_props_equal(b, a, board, kind, i, &is_excluded);
    }
}

fn find_matching_bin_region<'a>(
    asc_r: &AltiumRegion,
    bin_doc: &'a AltiumBoardDoc,
) -> Option<&'a AltiumRegion> {
    let is_board_region = get_prop(&asc_r.properties, "OBJECTKIND")
        .is_some_and(|k| k.eq_ignore_ascii_case("BoardRegion"));
    if is_board_region {
        return bin_doc.board_regions.iter().find(|br| {
            br.common.layer == asc_r.common.layer
                && br.subpoly_index == asc_r.subpoly_index
                && br.is_board_cutout == asc_r.is_board_cutout
                && br.is_keepout == asc_r.is_keepout
                && br.name == asc_r.name
        });
    }
    let candidates = bin_doc
        .shape_based_regions
        .iter()
        .chain(bin_doc.regions.iter());
    candidates.into_iter().find(|br| {
        br.common.layer == asc_r.common.layer
            && br.subpoly_index == asc_r.subpoly_index
            && br.is_board_cutout == asc_r.is_board_cutout
            && br.is_keepout == asc_r.is_keepout
            && br.outline == asc_r.outline
    })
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

        // Known PROVENANCE.md difference: violations stored in binary are not saved in ASCII.
        assert!(
            asc_doc.violations.is_empty(),
            "{board} ASCII should not contain saved violations"
        );

        // Arcs (exact field-for-field equality).
        assert_eq!(bin_doc.arcs.len(), asc_doc.arcs.len(), "{board} arcs len");
        for (i, (b, a)) in bin_doc.arcs.iter().zip(&asc_doc.arcs).enumerate() {
            assert_eq!(b.common, a.common, "{board} arc[{i}] common");
            assert_eq!(b.center_x_nm, a.center_x_nm, "{board} arc[{i}] center_x");
            assert_eq!(b.center_y_nm, a.center_y_nm, "{board} arc[{i}] center_y");
            assert_eq!(b.radius_nm, a.radius_nm, "{board} arc[{i}] radius");
            assert!((b.start_angle_deg - a.start_angle_deg).abs() < 1e-6, "{board} arc[{i}] start_angle");
            assert!((b.end_angle_deg - a.end_angle_deg).abs() < 1e-6, "{board} arc[{i}] end_angle");
            assert_eq!(b.width_nm, a.width_nm, "{board} arc[{i}] width");
            assert_eq!(b.subpoly_index, a.subpoly_index, "{board} arc[{i}] subpoly_index");
        }

        // Tracks (exact field-for-field equality).
        assert_eq!(bin_doc.tracks.len(), asc_doc.tracks.len(), "{board} tracks len");
        for (i, (b, a)) in bin_doc.tracks.iter().zip(&asc_doc.tracks).enumerate() {
            assert_eq!(b.common, a.common, "{board} track[{i}] common");
            assert_eq!(b.x1_nm, a.x1_nm, "{board} track[{i}] x1");
            assert_eq!(b.y1_nm, a.y1_nm, "{board} track[{i}] y1");
            assert_eq!(b.x2_nm, a.x2_nm, "{board} track[{i}] x2");
            assert_eq!(b.y2_nm, a.y2_nm, "{board} track[{i}] y2");
            assert_eq!(b.width_nm, a.width_nm, "{board} track[{i}] width");
            assert_eq!(b.subpoly_index, a.subpoly_index, "{board} track[{i}] subpoly_index");
        }

        // Pads (exact field-for-field equality including shapes, sizes, layers, flags, plated).
        assert_eq!(bin_doc.pads.len(), asc_doc.pads.len(), "{board} pads len");
        for (i, (b, a)) in bin_doc.pads.iter().zip(&asc_doc.pads).enumerate() {
            assert_eq!(b.common, a.common, "{board} pad[{i}] common");
            assert_eq!(b.name, a.name, "{board} pad[{i}] name");
            assert_eq!(b.x_nm, a.x_nm, "{board} pad[{i}] x");
            assert_eq!(b.y_nm, a.y_nm, "{board} pad[{i}] y");
            assert_eq!(b.x_size_top_nm, a.x_size_top_nm, "{board} pad[{i}] x_size_top");
            assert_eq!(b.y_size_top_nm, a.y_size_top_nm, "{board} pad[{i}] y_size_top");
            assert_eq!(b.x_size_mid_nm, a.x_size_mid_nm, "{board} pad[{i}] x_size_mid");
            assert_eq!(b.y_size_mid_nm, a.y_size_mid_nm, "{board} pad[{i}] y_size_mid");
            assert_eq!(b.x_size_bot_nm, a.x_size_bot_nm, "{board} pad[{i}] x_size_bot");
            assert_eq!(b.y_size_bot_nm, a.y_size_bot_nm, "{board} pad[{i}] y_size_bot");
            assert_eq!(b.hole_size_nm, a.hole_size_nm, "{board} pad[{i}] hole_size");
            assert_eq!(b.shape_top, a.shape_top, "{board} pad[{i}] shape_top");
            assert_eq!(b.shape_mid, a.shape_mid, "{board} pad[{i}] shape_mid");
            assert_eq!(b.shape_bot, a.shape_bot, "{board} pad[{i}] shape_bot");
            assert!((b.rotation_deg - a.rotation_deg).abs() < 1e-6, "{board} pad[{i}] rotation");
            assert_eq!(b.plated, a.plated, "{board} pad[{i}] plated");
        }

        // Vias (exact field-for-field equality).
        assert_eq!(bin_doc.vias.len(), asc_doc.vias.len(), "{board} vias len");
        for (i, (b, a)) in bin_doc.vias.iter().zip(&asc_doc.vias).enumerate() {
            assert_eq!(b.common, a.common, "{board} via[{i}] common");
            assert_eq!(b.x_nm, a.x_nm, "{board} via[{i}] x");
            assert_eq!(b.y_nm, a.y_nm, "{board} via[{i}] y");
            assert_eq!(b.diameter_nm, a.diameter_nm, "{board} via[{i}] diameter");
            assert_eq!(b.hole_size_nm, a.hole_size_nm, "{board} via[{i}] hole_size");
            assert_eq!(b.start_layer, a.start_layer, "{board} via[{i}] start_layer");
            assert_eq!(b.end_layer, a.end_layer, "{board} via[{i}] end_layer");
        }

        // Fills (Altium adjusts rotated Fill corner coordinates by up to ~10 nm on ASCII save).
        assert_eq!(bin_doc.fills.len(), asc_doc.fills.len(), "{board} fills len");
        for (i, (b, a)) in bin_doc.fills.iter().zip(&asc_doc.fills).enumerate() {
            assert_eq!(b.common, a.common, "{board} fill[{i}] common");
            assert!((b.x1_nm - a.x1_nm).abs() <= 15, "{board} fill[{i}] x1: {} vs {}", b.x1_nm, a.x1_nm);
            assert!((b.y1_nm - a.y1_nm).abs() <= 15, "{board} fill[{i}] y1: {} vs {}", b.y1_nm, a.y1_nm);
            assert!((b.x2_nm - a.x2_nm).abs() <= 15, "{board} fill[{i}] x2: {} vs {}", b.x2_nm, a.x2_nm);
            assert!((b.y2_nm - a.y2_nm).abs() <= 15, "{board} fill[{i}] y2: {} vs {}", b.y2_nm, a.y2_nm);
            assert!((b.rotation_deg - a.rotation_deg).abs() < 1e-6, "{board} fill[{i}] rotation");
        }

        // Texts (sorted because binary Texts6 and ASCII Text order can differ).
        let mut bin_texts: Vec<_> = bin_doc.texts.iter().collect();
        let mut asc_texts: Vec<_> = asc_doc.texts.iter().collect();
        bin_texts.sort_by(|a, b| {
            (&a.text, a.x_nm, a.y_nm, &a.common.layer).cmp(&(&b.text, b.x_nm, b.y_nm, &b.common.layer))
        });
        asc_texts.sort_by(|a, b| {
            (&a.text, a.x_nm, a.y_nm, &a.common.layer).cmp(&(&b.text, b.x_nm, b.y_nm, &b.common.layer))
        });
        assert_eq!(bin_texts.len(), asc_texts.len(), "{board} texts len");
        for (i, (b, a)) in bin_texts.iter().zip(&asc_texts).enumerate() {
            assert_eq!(b.common, a.common, "{board} text[{i}] common");
            assert_eq!(b.text, a.text, "{board} text[{i}] text");
            assert_eq!(b.x_nm, a.x_nm, "{board} text[{i}] x");
            assert_eq!(b.y_nm, a.y_nm, "{board} text[{i}] y");
            assert_eq!(b.height_nm, a.height_nm, "{board} text[{i}] height");
            assert_eq!(b.stroke_width_nm, a.stroke_width_nm, "{board} text[{i}] stroke_width");
            assert!(
                angles_match_deg(b.rotation_deg, a.rotation_deg),
                "{board} text[{i}] rotation: {} vs {}",
                b.rotation_deg,
                a.rotation_deg
            );
            assert_eq!(b.is_mirrored, a.is_mirrored, "{board} text[{i}] is_mirrored");
            assert_eq!(b.is_comment, a.is_comment, "{board} text[{i}] is_comment");
            assert_eq!(b.is_designator, a.is_designator, "{board} text[{i}] is_designator");
        }

        // Regions (normalised: openrex binary has no BoardRegions stream so Altium adds 1 on save).
        if board == "openrex" {
            assert_eq!(bin_doc.regions.len(), 0);
            assert_eq!(bin_doc.board_regions.len(), 0);
            assert_eq!(asc_doc.regions.len(), 1);
        } else {
            assert_eq!(
                bin_doc.regions.len() + bin_doc.board_regions.len(),
                asc_doc.regions.len(),
                "{board} regions len"
            );
            for (i, asc_r) in asc_doc.regions.iter().enumerate() {
                let bin_r = find_matching_bin_region(asc_r, &bin_doc).unwrap_or_else(|| {
                    panic!(
                        "{board} asc region[{i}] (layer={}, subpoly={}, verts={}) had no exact match in binary",
                        asc_r.common.layer,
                        asc_r.subpoly_index,
                        asc_r.outline.len()
                    )
                });
                assert_eq!(bin_r.common, asc_r.common, "{board} region[{i}] common");
                assert_eq!(bin_r.name, asc_r.name, "{board} region[{i}] name");
                assert_eq!(bin_r.kind, asc_r.kind, "{board} region[{i}] kind");
                if !asc_r.outline.is_empty() {
                    assert_eq!(bin_r.outline, asc_r.outline, "{board} region[{i}] outline");
                }
                // Arc edges come from the shape-based copy of the same region.
                if asc_r.arcs.iter().any(Option::is_some) {
                    let shaped = bin_doc
                        .shape_based_regions
                        .iter()
                        .find(|r| r.outline == asc_r.outline && r.common == asc_r.common)
                        .unwrap_or_else(|| panic!("{board} region[{i}] has no shape-based copy"));
                    assert_eq!(shaped.arcs.len(), asc_r.arcs.len(), "{board} region[{i}] arcs");
                    for (j, (b, a)) in shaped.arcs.iter().zip(&asc_r.arcs).enumerate() {
                        let (Some(b), Some(a)) = (b, a) else {
                            assert_eq!(b.is_some(), a.is_some(), "{board} region[{i}] arc[{j}] kind");
                            continue;
                        };
                        assert_eq!(
                            (b.cx_nm, b.cy_nm, b.radius_nm),
                            (a.cx_nm, a.cy_nm, a.radius_nm),
                            "{board} region[{i}] arc[{j}] centre/radius"
                        );
                        assert!(
                            angles_match_deg(b.start_deg, a.start_deg)
                                && angles_match_deg(b.end_deg, a.end_deg),
                            "{board} region[{i}] arc[{j}] angles"
                        );
                    }
                }
            }
        }

        // Nets, Polygons, DifferentialPairs (full property set comparison after documented exclusions).
        assert_shared_props_equal(&bin_doc.nets, &asc_doc.nets, board, "nets", |k| {
            ASCII_SAVE_ADDED_KEYS.contains(&k)
        });
        assert_shared_props_equal(&bin_doc.polygons, &asc_doc.polygons, board, "polygons", |k| {
            POLYGON_EXCLUDED_KEYS.contains(&k)
        });
        assert_shared_props_equal(
            &bin_doc.differential_pairs,
            &asc_doc.differential_pairs,
            board,
            "differential_pairs",
            |k| ASCII_SAVE_ADDED_KEYS.contains(&k),
        );

        // openrex is a stripped QA fixture where binary has 1 orphaned component, 2 orphaned
        // bodies, and 0 rules; Altium strips the orphans and adds 35 default rules on save.
        if board != "openrex" {
            assert_eq!(
                bin_doc.component_bodies.len(),
                asc_doc.component_bodies.len(),
                "{board} component_bodies len"
            );
            for (i, (b, a)) in bin_doc
                .component_bodies
                .iter()
                .zip(&asc_doc.component_bodies)
                .enumerate()
            {
                assert_eq!(b.common, a.common, "{board} body[{i}] common");
                assert_eq!(b.name, a.name, "{board} body[{i}] name");
                assert_eq!(
                    b.standoff_height_nm, a.standoff_height_nm,
                    "{board} body[{i}] standoff"
                );
                assert_eq!(
                    b.overall_height_nm, a.overall_height_nm,
                    "{board} body[{i}] overall"
                );
                assert_eq!(b.outline, a.outline, "{board} body[{i}] outline");
            }

            assert_shared_props_equal(
                &bin_doc.components,
                &asc_doc.components,
                board,
                "components",
                |k| COMPONENT_EXCLUDED_KEYS.contains(&k),
            );

            // edp_adapter binary has 39 rules; Altium adds 1 default rule when saving ASCII.
            if board == "edp_adapter" {
                assert_eq!(bin_doc.rules.len() + 1, asc_doc.rules.len(), "{board} rules len");
                for (i, b) in bin_doc.rules.iter().enumerate() {
                    let b_name = b.get("NAME").unwrap_or("");
                    let b_kind = b.get("RULEKIND").unwrap_or("");
                    let a = asc_doc
                        .rules
                        .iter()
                        .find(|r| r.get("NAME") == Some(b_name) && r.get("RULEKIND") == Some(b_kind))
                        .unwrap_or_else(|| panic!("{board} rule[{i}] ({b_name}, {b_kind}) missing in ASCII"));
                    assert_record_props_equal(b, a, board, "rules", i, is_rule_excluded_key);
                }
            } else {
                assert_shared_props_equal(
                    &bin_doc.rules,
                    &asc_doc.rules,
                    board,
                    "rules",
                    is_rule_excluded_key,
                );
            }
        }
    }
}

/// Build a minimal valid CFB v3 container with `Arcs6` (containing an unknown record type `0x7F`)
/// and `Vias6` (optional mismatched header count to verify per-stream header-count checking).
fn build_minimal_cfb_with_unknown_arc(vias_header_count: Option<u32>) -> Vec<u8> {
    const SEC: usize = 512;
    let num_sectors = if vias_header_count.is_some() { 6 } else { 4 };
    let mut buf = vec![0u8; SEC * (1 + num_sectors)];

    // CFB v3 header
    buf[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    buf[0x18..0x1A].copy_from_slice(&0x003Eu16.to_le_bytes()); // minor version
    buf[0x1A..0x1C].copy_from_slice(&0x0003u16.to_le_bytes()); // major version 3
    buf[0x1C..0x1E].copy_from_slice(&0xFFFEu16.to_le_bytes()); // little-endian
    buf[0x1E..0x20].copy_from_slice(&9u16.to_le_bytes()); // sector shift (512)
    buf[0x20..0x22].copy_from_slice(&6u16.to_le_bytes()); // mini sector shift (64)
    buf[0x2C..0x30].copy_from_slice(&1u32.to_le_bytes()); // num FAT sectors
    buf[0x30..0x34].copy_from_slice(&1u32.to_le_bytes()); // first dir sector = 1
    buf[0x38..0x3C].copy_from_slice(&0u32.to_le_bytes()); // mini_stream_cutoff = 0
    buf[0x3C..0x40].copy_from_slice(&0xFFFF_FFFEu32.to_le_bytes()); // no mini FAT
    buf[0x44..0x48].copy_from_slice(&0xFFFF_FFFEu32.to_le_bytes()); // no extra DIFAT
    // DIFAT[0] = sector 0; rest = FREESECT (0xFFFF_FFFF)
    buf[0x4C..0x50].copy_from_slice(&0u32.to_le_bytes());
    for i in 1..109 {
        let off = 0x4C + i * 4;
        buf[off..off + 4].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    }

    // Sector 0: FAT
    let fat_off = SEC;
    let fat_entries: &[u32] = if vias_header_count.is_some() {
        &[
            0xFFFF_FFFD, // 0: FATSECT
            0xFFFF_FFFE, // 1: dir (single sector, 6 entries -> wait: 1 dir sector holds 4 entries; use 2 dir sectors if >4!)
            0xFFFF_FFFE, // 2: Arcs6/Header
            0xFFFF_FFFE, // 3: Arcs6/Data
            0xFFFF_FFFE, // 4: Vias6/Header
            0xFFFF_FFFE, // 5: Vias6/Data
        ]
    } else {
        &[
            0xFFFF_FFFD, // 0: FATSECT
            0xFFFF_FFFE, // 1: dir
            0xFFFF_FFFE, // 2: Arcs6/Header
            0xFFFF_FFFE, // 3: Arcs6/Data
        ]
    };
    for (i, &val) in fat_entries.iter().enumerate() {
        let off = fat_off + i * 4;
        buf[off..off + 4].copy_from_slice(&val.to_le_bytes());
    }
    for i in fat_entries.len()..128 {
        let off = fat_off + i * 4;
        buf[off..off + 4].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
    }
    // If vias_header_count is Some, chain dir sector 1 -> sector 6? Simpler: chain 1 -> 6 in FAT.
    if vias_header_count.is_some() {
        buf.resize(SEC * (1 + 7), 0);
        // sector 1 -> 6, sector 6 -> ENDOFCHAIN
        buf[fat_off + 4..fat_off + 8].copy_from_slice(&6u32.to_le_bytes());
        buf[fat_off + 6 * 4..fat_off + 6 * 4 + 4].copy_from_slice(&0xFFFF_FFFEu32.to_le_bytes());
    }

    let write_dir_entry = |buf: &mut [u8],
                           idx: usize,
                           name: &str,
                           etype: u8,
                           left: u32,
                           right: u32,
                           child: u32,
                           start: u32,
                           size: u64| {
        let sector = if idx < 4 { 1 } else { 6 };
        let slot = idx % 4;
        let off = SEC * (1 + sector) + slot * 128;
        let utf16: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        for (j, u) in utf16.iter().enumerate() {
            buf[off + j * 2..off + j * 2 + 2].copy_from_slice(&u.to_le_bytes());
        }
        let name_bytes = (utf16.len() * 2) as u16;
        buf[off + 0x40..off + 0x42].copy_from_slice(&name_bytes.to_le_bytes());
        buf[off + 0x42] = etype;
        buf[off + 0x43] = 1; // black node
        buf[off + 0x44..off + 0x48].copy_from_slice(&left.to_le_bytes());
        buf[off + 0x48..off + 0x4C].copy_from_slice(&right.to_le_bytes());
        buf[off + 0x4C..off + 0x50].copy_from_slice(&child.to_le_bytes());
        buf[off + 0x74..off + 0x78].copy_from_slice(&start.to_le_bytes());
        buf[off + 0x78..off + 0x80].copy_from_slice(&size.to_le_bytes());
    };

    const NO: u32 = 0xFFFF_FFFF;
    let root_right_sibling_for_arcs = if vias_header_count.is_some() { 4 } else { NO };
    write_dir_entry(&mut buf, 0, "Root Entry", 5, NO, NO, 1, 0, 0);
    write_dir_entry(&mut buf, 1, "Arcs6", 1, NO, root_right_sibling_for_arcs, 2, 0, 0);
    write_dir_entry(&mut buf, 2, "Header", 2, NO, 3, NO, 2, 4);
    write_dir_entry(&mut buf, 3, "Data", 2, NO, NO, NO, 3, 9);

    // Sector 2: Arcs6/Header = 1
    buf[SEC * 3..SEC * 3 + 4].copy_from_slice(&1u32.to_le_bytes());
    // Sector 3: Arcs6/Data = 1 record of unknown type 0x7F, len=4, body=[1,2,3,4]
    let arcs_data = SEC * 4;
    buf[arcs_data] = 0x7F;
    buf[arcs_data + 1..arcs_data + 5].copy_from_slice(&4u32.to_le_bytes());
    buf[arcs_data + 5..arcs_data + 9].copy_from_slice(&[1, 2, 3, 4]);

    if let Some(vh) = vias_header_count {
        write_dir_entry(&mut buf, 4, "Vias6", 1, NO, NO, 5, 0, 0);
        write_dir_entry(&mut buf, 5, "Header", 2, NO, 6, NO, 4, 4);
        write_dir_entry(&mut buf, 6, "Data", 2, NO, NO, NO, 5, 0);
        buf[SEC * 5..SEC * 5 + 4].copy_from_slice(&vh.to_le_bytes());
    }

    buf
}

#[test]
fn altium_reader_reports_unknown_record_types() {
    // ASCII unknown record
    let ascii = b"|RECORD=Board|LAYER=UNKNOWN|\n|RECORD=AlienWidget|FOO=bar|BAZ=42|\n";
    let doc = read_pcbdoc_bytes(ascii).expect("unknown record should be reported, not fatal");
    assert_eq!(doc.unknown_records.len(), 1);
    assert_eq!(doc.unknown_records[0].record_type, "AlienWidget");
    assert_eq!(doc.other_property_records.len(), 1);
    assert_eq!(doc.other_property_records[0].get("FOO"), Some("bar"));

    // Binary unknown record in Arcs6
    let bin = build_minimal_cfb_with_unknown_arc(None);
    let bin_doc = read_pcbdoc_bytes(&bin).expect("binary unknown record should be reported");
    assert_eq!(bin_doc.unknown_records.len(), 1);
    assert_eq!(bin_doc.unknown_records[0].source, "Arcs6");
    assert_eq!(bin_doc.unknown_records[0].record_type, "0x7f");
    assert!(bin_doc.arcs.is_empty());

    // Header count check on later stream (Vias6) must still trigger even after Arcs6 had an unknown record.
    let bin_mismatch = build_minimal_cfb_with_unknown_arc(Some(5));
    let err = read_pcbdoc_bytes(&bin_mismatch).expect_err("Vias6 header count mismatch must fail");
    assert!(
        matches!(
            err,
            AltiumError::RecordCountMismatch {
                ref stream,
                header: 5,
                decoded: 0
            } if stream == "Vias6"
        ),
        "unexpected error: {err:?}"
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

/// A minimal CFB v3 container holding `streams` (`"Storage/Stream"` paths, one level deep).
/// Every stream lives in regular 512-byte sectors (mini stream cutoff 0); siblings are chained
/// through right-sibling links.
fn build_cfb(streams: &[(&str, Vec<u8>)]) -> Vec<u8> {
    const SEC: usize = 512;
    const NO: u32 = 0xFFFF_FFFF;
    const END: u32 = 0xFFFF_FFFE;
    // Directory entries: root, then per storage the storage followed by its streams.
    struct Ent {
        name: String,
        etype: u8,
        right: u32,
        child: u32,
        data: Option<Vec<u8>>,
    }
    type Storage<'a> = (&'a str, Vec<(&'a str, &'a Vec<u8>)>);
    let mut storages: Vec<Storage> = Vec::new();
    for (path, data) in streams {
        let (st, name) = path.split_once('/').expect("storage/stream path");
        match storages.iter_mut().find(|(s, _)| *s == st) {
            Some((_, v)) => v.push((name, data)),
            None => storages.push((st, vec![(name, data)])),
        }
    }
    let mut ents = vec![Ent { name: "Root Entry".into(), etype: 5, right: NO, child: NO, data: None }];
    let mut prev_storage: Option<usize> = None;
    for (st, items) in &storages {
        let si = ents.len();
        ents.push(Ent { name: (*st).into(), etype: 1, right: NO, child: NO, data: None });
        match prev_storage {
            Some(p) => ents[p].right = si as u32,
            None => ents[0].child = si as u32,
        }
        prev_storage = Some(si);
        let mut prev: Option<usize> = None;
        for (name, data) in items {
            let ei = ents.len();
            ents.push(Ent { name: (*name).into(), etype: 2, right: NO, child: NO, data: Some((*data).clone()) });
            match prev {
                Some(p) => ents[p].right = ei as u32,
                None => ents[si].child = ei as u32,
            }
            prev = Some(ei);
        }
    }
    // Sector 0 is the FAT, then the directory, then each stream's sectors.
    let dir_sectors = ents.len().div_ceil(4);
    let mut fat: Vec<u32> = vec![0xFFFF_FFFD];
    let chain = |fat: &mut Vec<u32>, n: usize| -> u32 {
        let start = fat.len() as u32;
        for i in 0..n {
            fat.push(if i + 1 == n { END } else { start + i as u32 + 1 });
        }
        start
    };
    let dir_start = chain(&mut fat, dir_sectors);
    let mut starts = Vec::new();
    for e in &ents {
        let n = e.data.as_ref().map_or(0, |d| d.len().div_ceil(SEC));
        starts.push(if n == 0 { END } else { chain(&mut fat, n) });
    }
    assert!(fat.len() <= SEC / 4, "test container too big for one FAT sector");
    let mut buf = vec![0u8; SEC * (1 + fat.len())];
    buf[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    buf[0x18..0x1A].copy_from_slice(&0x003Eu16.to_le_bytes());
    buf[0x1A..0x1C].copy_from_slice(&3u16.to_le_bytes());
    buf[0x1C..0x1E].copy_from_slice(&0xFFFEu16.to_le_bytes());
    buf[0x1E..0x20].copy_from_slice(&9u16.to_le_bytes());
    buf[0x20..0x22].copy_from_slice(&6u16.to_le_bytes());
    buf[0x2C..0x30].copy_from_slice(&1u32.to_le_bytes());
    buf[0x30..0x34].copy_from_slice(&dir_start.to_le_bytes());
    buf[0x38..0x3C].copy_from_slice(&0u32.to_le_bytes());
    buf[0x3C..0x40].copy_from_slice(&END.to_le_bytes());
    buf[0x44..0x48].copy_from_slice(&END.to_le_bytes());
    buf[0x4C..0x50].copy_from_slice(&0u32.to_le_bytes());
    for i in 1..109 {
        buf[0x4C + i * 4..0x50 + i * 4].copy_from_slice(&NO.to_le_bytes());
    }
    for i in 0..SEC / 4 {
        let v = fat.get(i).copied().unwrap_or(NO);
        buf[SEC + i * 4..SEC + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
    }
    let sector_off = |s: u32| SEC * (1 + s as usize);
    for (idx, e) in ents.iter().enumerate() {
        let off = sector_off(dir_start) + idx * 128;
        let utf16: Vec<u16> = e.name.encode_utf16().chain(std::iter::once(0)).collect();
        for (j, u) in utf16.iter().enumerate() {
            buf[off + j * 2..off + j * 2 + 2].copy_from_slice(&u.to_le_bytes());
        }
        buf[off + 0x40..off + 0x42].copy_from_slice(&((utf16.len() * 2) as u16).to_le_bytes());
        buf[off + 0x42] = e.etype;
        buf[off + 0x43] = 1;
        buf[off + 0x44..off + 0x48].copy_from_slice(&NO.to_le_bytes());
        buf[off + 0x48..off + 0x4C].copy_from_slice(&e.right.to_le_bytes());
        buf[off + 0x4C..off + 0x50].copy_from_slice(&e.child.to_le_bytes());
        let size = e.data.as_ref().map_or(0, Vec::len);
        let start = if e.etype == 2 { starts[idx] } else { 0 };
        buf[off + 0x74..off + 0x78].copy_from_slice(&start.to_le_bytes());
        buf[off + 0x78..off + 0x80].copy_from_slice(&(size as u64).to_le_bytes());
        if let Some(d) = &e.data
            && !d.is_empty()
        {
            let o = sector_off(starts[idx]);
            buf[o..o + d.len()].copy_from_slice(d);
        }
    }
    buf
}

/// A property-text stream body: each record is a u32 length and the `|K=V|` text.
fn property_stream(records: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    for r in records {
        let mut text = r.as_bytes().to_vec();
        text.push(0);
        out.extend_from_slice(&(text.len() as u32).to_le_bytes());
        out.extend_from_slice(&text);
    }
    out
}

const BOARD6: &str = "|RECORD=Board|SHEETX=0mil|SHEETY=0mil|";
const NET_GND: &str = "|NAME=GND|";

/// Option streams hold one settings record; some files (KiCad's issue24456 board) count 0
/// for it in the header. The board still reads.
#[test]
fn altium_reader_ignores_option_stream_header_counts() {
    let cfb = build_cfb(&[
        ("Board6/Header", 1u32.to_le_bytes().to_vec()),
        ("Board6/Data", property_stream(&[BOARD6])),
        ("Nets6/Header", 1u32.to_le_bytes().to_vec()),
        ("Nets6/Data", property_stream(&[NET_GND])),
        ("Advanced Placer Options6/Header", 0u32.to_le_bytes().to_vec()),
        ("Advanced Placer Options6/Data", property_stream(&["|PLACERGROUPING=TRUE|"])),
    ]);
    let doc = read_pcbdoc_bytes(&cfb).expect("option stream header count is not checked");
    assert_eq!(doc.nets.len(), 1);
    assert_eq!(doc.options.len(), 1);
    // Object streams are still checked.
    let bad = build_cfb(&[
        ("Board6/Header", 1u32.to_le_bytes().to_vec()),
        ("Board6/Data", property_stream(&[BOARD6])),
        ("Nets6/Header", 0u32.to_le_bytes().to_vec()),
        ("Nets6/Data", property_stream(&[NET_GND])),
    ]);
    assert!(matches!(read_pcbdoc_bytes(&bad), Err(AltiumError::RecordCountMismatch { .. })));
}

/// Altium CircuitStudio boards (`.CSPcbDoc`) name their storages by GUID.
#[test]
fn altium_reader_maps_circuit_studio_storages() {
    let cfb = build_cfb(&[
        ("88857D7F1DF64F7BBB61848C965636/Header", 1u32.to_le_bytes().to_vec()),
        ("88857D7F1DF64F7BBB61848C965636/Data", property_stream(&[BOARD6])),
        ("D95A0DA2FE9047779A5194C127F30B/Header", 2u32.to_le_bytes().to_vec()),
        ("D95A0DA2FE9047779A5194C127F30B/Data", property_stream(&[NET_GND, "|NAME=VCC|"])),
    ]);
    let doc = read_pcbdoc_bytes(&cfb).expect("CircuitStudio board reads");
    assert_eq!(doc.board.len(), 1);
    let names: Vec<&str> = doc.nets.iter().filter_map(|n| get_prop(&n.properties, "NAME")).collect();
    assert_eq!(names, ["GND", "VCC"]);
}

/// hifive1 and fastino: primitives decode alike from the binary file and from Altium's own ASCII
/// save (their nets, rules and components differ in Altium's save bookkeeping, so the property
/// records are only compared on the boards in [`BOARDS`]).
fn assert_same<T: PartialEq + std::fmt::Debug>(b: &[T], a: &[T], board: &str, kind: &str) {
    assert_eq!(b.len(), a.len(), "{board} {kind} len");
    if let Some(i) = (0..b.len()).find(|&i| b[i] != a[i]) {
        panic!("{board} {kind}[{i}]: binary {:?}, ASCII {:?}", b[i], a[i]);
    }
}

/// A via's solder mask settings as (mode, manual expansion in nm, from the hole edge).
fn via_masks(d: &AltiumBoardDoc) -> Vec<(String, Option<i64>, bool)> {
    d.vias
        .iter()
        .map(|v| {
            let get = |k: &str| v.properties.iter().find(|(key, _)| key == k).map(|(_, val)| val.trim().to_owned());
            let mode = get("SOLDERMASKEXPANSIONMODE").unwrap_or_default();
            let manual = (mode == "Manual")
                .then(|| get("CSE"))
                .flatten()
                .map(|m| (m.trim_end_matches("mil").parse::<f64>().unwrap() * 25_400.0).round() as i64);
            let from_hole = mode == "Manual" && get("SOLDERMASKEXPANSIONFROMHOLEEDGE").as_deref() == Some("TRUE");
            (mode, manual, from_hole)
        })
        .collect()
}

#[test]
fn altium_binary_and_ascii_via_masks_decode_alike() {
    for board in ["edp_adapter", "hifive1", "fastino"] {
        let dir = corpus_dir().join(board);
        let read = |name: String| read_pcbdoc_bytes(&std::fs::read(dir.join(name)).expect("read board")).unwrap();
        let bin = read(format!("{board}.PcbDoc"));
        let asc = read(format!("{board}.altium-ascii.PcbDoc"));
        assert!(via_masks(&bin).iter().any(|m| m.0 == "Manual"), "{board}: manual via masks");
        assert_same(&via_masks(&bin), &via_masks(&asc), board, "via solder mask");
    }
}

#[test]
fn altium_binary_and_ascii_pad_masks_decode_alike() {
    // (pad name, solder mask mode and expansion, paste mode and expansion), in Altium units.
    let masks = |d: &AltiumBoardDoc| -> Vec<(String, String, String)> {
        d.pads
            .iter()
            .map(|p| {
                let get = |k: &str| p.properties.iter().find(|(key, _)| key == k).map(|(_, v)| v.trim().to_owned());
                let mil = |k: &str| get(k).map(|v| (v.trim_end_matches("mil").parse::<f64>().unwrap() * 10_000.0).round());
                let (sm, pm) = (get("SOLDERMASKEXPANSIONMODE").unwrap_or_default(), get("PASTEMASKEXPANSIONMODE").unwrap_or_default());
                (p.name.clone(), format!("{sm} {:?}", mil("CSE")), format!("{pm} {:?}", mil("CPE")))
            })
            .collect()
    };
    for board in ["edp_adapter", "hifive1", "fastino"] {
        let dir = corpus_dir().join(board);
        let read = |name: String| read_pcbdoc_bytes(&std::fs::read(dir.join(name)).expect("read board")).unwrap();
        let bin = read(format!("{board}.PcbDoc"));
        let asc = read(format!("{board}.altium-ascii.PcbDoc"));
        assert_same(&masks(&bin), &masks(&asc), board, "pad mask expansions");
    }
}

#[test]
fn altium_binary_and_ascii_primitives_decode_alike_on_larger_boards() {
    for board in ["hifive1", "fastino"] {
        let dir = corpus_dir().join(board);
        let read = |name: String| read_pcbdoc_bytes(&std::fs::read(dir.join(name)).expect("read board")).unwrap();
        let bin = read(format!("{board}.PcbDoc"));
        let asc = read(format!("{board}.altium-ascii.PcbDoc"));
        // Altium moves the drill drawing legend when it saves fastino, so only its layer and
        // width are compared.
        let tracks = |d: &AltiumBoardDoc| -> Vec<_> {
            d.tracks
                .iter()
                .map(|t| {
                    let at = if t.common.layer == "DRILLDRAWING" { [0; 4] } else { [t.x1_nm, t.y1_nm, t.x2_nm, t.y2_nm] };
                    (t.common.clone(), at, t.width_nm)
                })
                .collect()
        };
        assert_same(&tracks(&bin), &tracks(&asc), board, "tracks");
        let arcs = |d: &AltiumBoardDoc| -> Vec<_> {
            d.arcs.iter().map(|a| (a.common.clone(), a.center_x_nm, a.center_y_nm, a.radius_nm, a.width_nm)).collect()
        };
        assert_same(&arcs(&bin), &arcs(&asc), board, "arcs");
        let pads = |d: &AltiumBoardDoc| -> Vec<_> {
            d.pads.iter().map(|p| (p.common.clone(), p.name.clone(), p.x_nm, p.y_nm, p.hole_size_nm)).collect()
        };
        assert_same(&pads(&bin), &pads(&asc), board, "pads");
        let vias = |d: &AltiumBoardDoc| -> Vec<_> {
            d.vias.iter().map(|v| (v.common.clone(), v.x_nm, v.y_nm, v.diameter_nm, v.hole_size_nm)).collect()
        };
        assert_same(&vias(&bin), &vias(&asc), board, "vias");
        assert_same(&via_masks(&bin), &via_masks(&asc), board, "via solder mask");
        let fills = |d: &AltiumBoardDoc| -> Vec<_> { d.fills.iter().map(|f| f.common.clone()).collect() };
        assert_same(&fills(&bin), &fills(&asc), board, "fills");
        let texts = |d: &AltiumBoardDoc| {
            let mut v: Vec<_> = d
                .texts
                .iter()
                .map(|t| {
                    let at = if t.common.layer == "DRILLDRAWING" { [0; 2] } else { [t.x_nm, t.y_nm] };
                    (t.common.clone(), t.text.clone(), at, t.height_nm)
                })
                .collect();
            v.sort_by(|a, b| (&a.1, a.2, &a.0.layer).cmp(&(&b.1, b.2, &b.0.layer)));
            v
        };
        assert_same(&texts(&bin), &texts(&asc), board, "texts");
    }
}

/// fastino has tracks, arcs and texts on mechanical layers 17 to 32. The binary file keeps them
/// on MECHANICAL16 with the real layer in a V7 layer ID; the reader must find the same layers
/// as Altium's own ASCII save.
#[test]
fn altium_reader_finds_mechanical_layers_above_16() {
    let dir = corpus_dir().join("fastino");
    let read = |name: &str| read_pcbdoc_bytes(&std::fs::read(dir.join(name)).expect("read fastino")).unwrap();
    let bin = read("fastino.PcbDoc");
    let asc = read("fastino.altium-ascii.PcbDoc");
    let layers = |d: &AltiumBoardDoc| {
        let mut m: BTreeMap<String, usize> = BTreeMap::new();
        let all = d.tracks.iter().map(|t| ("track", &t.common.layer))
            .chain(d.arcs.iter().map(|a| ("arc", &a.common.layer)))
            .chain(d.fills.iter().map(|f| ("fill", &f.common.layer)))
            .chain(d.texts.iter().map(|t| ("text", &t.common.layer)));
        for (kind, layer) in all {
            *m.entry(format!("{kind} {layer}")).or_default() += 1;
        }
        m
    };
    let (b, a) = (layers(&bin), layers(&asc));
    assert_eq!(b, a);
    for (key, n) in [
        ("track MECHANICAL17", 184),
        ("track MECHANICAL22", 155),
        ("track MECHANICAL25", 244),
        ("track MECHANICAL27", 126),
        ("arc MECHANICAL22", 7),
        ("arc MECHANICAL25", 3),
        ("text MECHANICAL22", 8),
        ("text MECHANICAL26", 63),
        ("text MECHANICAL32", 5),
    ] {
        assert_eq!(b.get(key), Some(&n), "{key}");
    }
    for (i, (t, u)) in bin.tracks.iter().zip(&asc.tracks).enumerate() {
        assert_eq!(t.common.layer, u.common.layer, "track[{i}]");
    }
}
