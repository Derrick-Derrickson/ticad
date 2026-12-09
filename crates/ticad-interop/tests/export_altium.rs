//! Integration tests for the Altium ASCII PcbDoc writer (T4.220, REQ_LIB_190).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_interop::export::altium::writer::compute_workspace_offset;
use ticad_interop::export::altium::{write_pcbdoc_ascii, AltiumExporter};
use ticad_interop::export::{ExportOptions, Exporter, ExporterRegistry};
use ticad_interop::import::altium::{read_pcbdoc_bytes, AltiumImporter};
use ticad_interop::import::{ImportOptions, Importer};
use ticad_model::annot::{HAlign, TextItem, TextStyle, VAlign};
use ticad_model::footprint::{Field, FieldStyle};
use ticad_model::{
    Board, Drill, Footprint, Graphic, GraphicGeom, LayerDef, LayerId, LayerSet, NetId, Pad,
    PadKind, PadShape, Point, Shape, Track, TrackGeom, Via,
};

fn altium_corpus_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/import/altium")
}

fn kicad_corpus_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/boards")
}

struct TempFile(PathBuf);

impl TempFile {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "ticad_export_altium_test_{}_{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&p);
        Self(p)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn parse_check_json(path: &Path) -> HashMap<String, String> {
    let raw = std::fs::read_to_string(path).expect("read altium-check-ascii.json");
    serde_json::from_str(&raw).expect("parse altium-check-ascii.json")
}

fn json_count(map: &HashMap<String, String>, key: &str) -> usize {
    map.get(key)
        .unwrap_or_else(|| panic!("missing key {key} in altium-check-ascii.json"))
        .parse()
        .unwrap_or_else(|e| panic!("invalid integer for {key}: {e}"))
}

const BOARDS: &[&str] = &["openrex", "issue24847", "issue13750", "edp_adapter"];

// req: REQ_LIB_190
#[test]
fn req_lib_190_altium_ascii_export_counts() {
    let base = altium_corpus_dir();
    let importer = AltiumImporter;
    let reg = ExporterRegistry::with_builtins();
    let imp_opts = ImportOptions::default();
    let exp_opts = ExportOptions::default();

    for &name in BOARDS {
        let src = base.join(name).join(format!("{name}.altium-ascii.PcbDoc"));
        let copy = TempFile::new(&format!("{name}_in.PcbDoc"));
        std::fs::copy(&src, copy.path()).expect("copy corpus file to temp");

        let (board, _) = importer
            .import(copy.path(), &imp_opts)
            .unwrap_or_else(|e| panic!("import {name} failed: {e}"));

        let out = TempFile::new(&format!("{name}_out.PcbDoc"));
        let report = reg
            .export_file(&board, out.path(), Some("altium"), &exp_opts)
            .unwrap_or_else(|e| panic!("export {name} failed: {e}"));
        assert_eq!(report.format, "altium");

        let bytes = std::fs::read(out.path()).expect("read exported PcbDoc");
        let doc = read_pcbdoc_bytes(&bytes)
            .unwrap_or_else(|e| panic!("read_pcbdoc_bytes {name} failed: {e}"));

        let check = parse_check_json(&base.join(name).join("altium-check-ascii.json"));
        assert_eq!(
            doc.components.len(),
            json_count(&check, "count.components"),
            "{name} components vs altium-check-ascii.json"
        );
        assert_eq!(
            doc.nets.len(),
            json_count(&check, "count.nets"),
            "{name} nets vs altium-check-ascii.json"
        );
        assert_eq!(
            doc.pads.len(),
            json_count(&check, "count.pads"),
            "{name} pads vs altium-check-ascii.json"
        );
        assert_eq!(
            doc.vias.len(),
            json_count(&check, "count.vias"),
            "{name} vias vs altium-check-ascii.json"
        );
        let expected_tracks = if json_count(&check, "count.dimensions") > 0 {
            // Dimension-owned tracks are imported as Board::dimensions and reported in losses.
            assert!(
                report.losses.len() >= json_count(&check, "count.dimensions"),
                "{name}: dimensions must be reported in losses"
            );
            json_count(&check, "free.tracks")
        } else {
            json_count(&check, "count.tracks")
        };
        assert_eq!(
            doc.tracks.len(),
            expected_tracks,
            "{name} tracks vs altium-check-ascii.json"
        );
        assert_eq!(
            doc.arcs.len(),
            json_count(&check, "count.arcs"),
            "{name} arcs vs altium-check-ascii.json"
        );
        let expected_texts = if json_count(&check, "count.dimensions") > 0 {
            json_count(&check, "free.texts")
        } else {
            json_count(&check, "count.texts")
        };
        assert_eq!(
            doc.texts.len(),
            expected_texts,
            "{name} texts vs altium-check-ascii.json"
        );
    }

    // Native KiCad corpus board: verify export, positive workspace coords, and no silent drops.
    let kicad_src = kicad_corpus_dir().join("ecc83/ecc83-pp_v2.kicad_pcb");
    let kicad_copy = TempFile::new("ecc83_in.kicad_pcb");
    std::fs::copy(&kicad_src, kicad_copy.path()).expect("copy kicad corpus board to temp");
    let (kicad_board, _) = ticad_model::read::load(kicad_copy.path()).expect("load kicad board");

    let kicad_out = TempFile::new("ecc83_out.PcbDoc");
    let kicad_report = reg
        .export_file(&kicad_board, kicad_out.path(), Some("altium"), &exp_opts)
        .expect("export kicad board");
    let kicad_bytes = std::fs::read(kicad_out.path()).expect("read exported kicad PcbDoc");
    let kicad_doc = read_pcbdoc_bytes(&kicad_bytes).expect("read back kicad PcbDoc");

    assert_eq!(kicad_doc.components.len(), kicad_board.footprints.len());
    let expected_pads: usize = kicad_board.footprints.iter().map(|fp| fp.pads.len()).sum();
    assert_eq!(kicad_doc.pads.len(), expected_pads);
    assert_eq!(kicad_doc.vias.len(), kicad_board.vias.len());
    assert!(
        kicad_report.exported_objects > 0,
        "expected exported objects on native board"
    );

    // Every unexported zone/dimension/leader/table/barcode must be listed in report.losses.
    let dropped_count = kicad_report
        .losses
        .iter()
        .filter(|l| l.kind.is_dropped())
        .count();
    let expected_unmapped_top_level = kicad_board.zones.len()
        + kicad_board.dimensions.len()
        + kicad_board.leaders.len()
        + kicad_board.tables.len()
        + kicad_board.barcodes.len();
    assert!(
        dropped_count >= expected_unmapped_top_level,
        "dropped_count={dropped_count} < expected_unmapped_top_level={expected_unmapped_top_level}"
    );

    // Every coordinate in the native board export must be in the positive workspace.
    for v in &kicad_doc.vias {
        assert!(v.x_nm >= 0 && v.y_nm >= 0, "via outside positive workspace: {:?}", (v.x_nm, v.y_nm));
    }
    for p in &kicad_doc.pads {
        assert!(p.x_nm >= 0 && p.y_nm >= 0, "pad outside positive workspace: {:?}", (p.x_nm, p.y_nm));
    }
}

fn native_board_for_format_and_geometry() -> Board {
    let mut b = Board::new();
    b.layers = vec![
        LayerDef {
            id: LayerId::F_CU,
            kind: "signal".into(),
            user_name: None,
            function: None,
        },
        LayerDef {
            id: LayerId::B_CU,
            kind: "signal".into(),
            user_name: None,
            function: None,
        },
        LayerDef {
            id: LayerId::F_SILKS,
            kind: "user".into(),
            user_name: None,
            function: None,
        },
        LayerDef {
            id: LayerId::F_FAB,
            kind: "user".into(),
            user_name: None,
            function: None,
        },
        LayerDef {
            id: LayerId::EDGE_CUTS,
            kind: "user".into(),
            user_name: None,
            function: None,
        },
    ];
    b.nets = Arc::new(vec![String::new(), "GND".into(), "VCC".into()]);
    let mut ni = HashMap::new();
    ni.insert(String::new(), NetId(0));
    ni.insert("GND".into(), NetId(1));
    ni.insert("VCC".into(), NetId(2));
    b.net_index = Arc::new(ni);
    b.origins.aux = Point::new(1_000_000, 2_000_000);

    // Native Y-down outline in [0, 20mm] x [0, 10mm] with a rounded corner arc.
    for (a, b_pt) in [
        (Point::new(0, 0), Point::new(18_000_000, 0)),
        (Point::new(20_000_000, 2_000_000), Point::new(20_000_000, 10_000_000)),
        (Point::new(20_000_000, 10_000_000), Point::new(0, 10_000_000)),
        (Point::new(0, 10_000_000), Point::new(0, 0)),
    ] {
        b.graphics.push(Graphic {
            geom: GraphicGeom::Simple(Shape::Segment { a, b: b_pt }),
            layer: LayerId::EDGE_CUTS,
            width: 100_000,
            filled: false,
            net: NetId(0),
            uuid: format!("edge_{}_{}", a.x, a.y),
        });
    }
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Arc {
            start: Point::new(18_000_000, 0),
            mid: Point::new(19_414_214, 585_786),
            end: Point::new(20_000_000, 2_000_000),
        }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId(0),
        uuid: "edge_arc_corner".into(),
    });

    // Internal Edge.Cuts rectangular cutout.
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Rect {
            a: Point::new(12_000_000, 3_000_000),
            b: Point::new(15_000_000, 6_000_000),
        }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId(0),
        uuid: "edge_cutout_rect".into(),
    });

    // Stray unclosed Edge.Cuts segment (must be reported in report.losses, never dropped silently).
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Segment {
            a: Point::new(2_000_000, 2_000_000),
            b: Point::new(3_000_000, 2_000_000),
        }),
        layer: LayerId::EDGE_CUTS,
        width: 100_000,
        filled: false,
        net: NetId(0),
        uuid: "edge_stray".into(),
    });

    // Filled rect -> Fill record, unfilled Poly -> closed polyline (3 tracks), Arc -> Arc record, Text -> Text record.
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Rect {
            a: Point::new(1_000_000, 1_000_000),
            b: Point::new(3_000_000, 2_000_000),
        }),
        layer: LayerId::F_CU,
        width: 0,
        filled: true,
        net: NetId(1),
        uuid: "fill-1".into(),
    });
    b.graphics.push(Graphic {
        geom: GraphicGeom::Poly(vec![
            Point::new(1_000_000, 7_000_000),
            Point::new(2_000_000, 7_000_000),
            Point::new(1_500_000, 8_000_000),
        ]),
        layer: LayerId::F_SILKS,
        width: 120_000,
        filled: false,
        net: NetId(0),
        uuid: "poly-tri".into(),
    });
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Circle {
            center: Point::new(10_000_000, 5_000_000),
            radius: 500_000,
        }),
        layer: LayerId::F_SILKS,
        width: 120_000,
        filled: false,
        net: NetId(0),
        uuid: "circle-1".into(),
    });
    b.texts.push(TextItem {
        uuid: "txt-board".into(),
        text: "REV A".into(),
        at: Point::new(2_000_000, 9_000_000),
        angle: 0.0,
        layer: LayerId::F_SILKS,
        size: (1_000_000, 1_000_000),
        thickness: 150_000,
        h: HAlign::Left,
        v: VAlign::Bottom,
        style: TextStyle::default(),
        frame: None,
        font: None,
        outline: None,
    });

    let mut smd_layers = LayerSet::EMPTY;
    smd_layers.insert(LayerId::F_CU);
    smd_layers.insert(LayerId::F_MASK);
    smd_layers.insert(LayerId::F_PASTE);

    let mut thru_layers = LayerSet::EMPTY;
    thru_layers.insert(LayerId::F_CU);
    thru_layers.insert(LayerId::B_CU);
    thru_layers.insert(LayerId::F_MASK);
    thru_layers.insert(LayerId::B_MASK);

    let mut fp = Footprint {
        lib_id: "SOIC-8".into(),
        reference: "U1".into(),
        value: "IC".into(),
        pos: Point::new(5_000_000, 5_000_000),
        angle: 90.0,
        layer: LayerId::F_CU,
        locked: true,
        pads: Vec::new(),
        graphics: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: Default::default(),
        zones: Vec::new(),
        private_layers: vec![LayerId::ECO1_USER],
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: vec![
            Field {
                name: "Reference".into(),
                text: "U1".into(),
                layer: LayerId::F_SILKS,
                position: Point::new(0, -1_500_000),
                size: (1_000_000, 1_000_000),
                style: FieldStyle::default(),
                visible: true,
            },
            Field {
                name: "Value".into(),
                text: "IC".into(),
                layer: LayerId::F_FAB,
                position: Point::new(0, 1_500_000),
                size: (800_000, 800_000),
                style: FieldStyle::default(),
                visible: false,
            },
        ],
        component_class: Vec::new(),
        heights: Default::default(),
        embed_orientation: None,
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: "fp-u1".into(),
    };
    // Private-layer graphic that must NOT be exported (fp.board_graphics()).
    fp.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Segment {
            a: Point::new(4_000_000, 4_000_000),
            b: Point::new(6_000_000, 4_000_000),
        }),
        layer: LayerId::ECO1_USER,
        width: 100_000,
        filled: false,
        net: NetId(0),
        uuid: "fp-private".into(),
    });
    fp.pads.push(Pad {
        number: "1".into(),
        kind: PadKind::Connect,
        shape: PadShape::Rect,
        pos: Point::new(4_000_000, 5_000_000),
        angle: 90.0,
        size: (600_000, 1_200_000),
        drill: None,
        layers: smd_layers,
        net: NetId(1),
        clearance: None,
        mask_margin: Some(100_000),
        mask_paste: Default::default(),
        unused: Default::default(),
        padstack: Default::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        fab_property: Default::default(),
        uuid: "pad-1".into(),
    });
    fp.pads.push(Pad {
        number: "2".into(),
        kind: PadKind::ThruHole,
        shape: PadShape::Oval,
        pos: Point::new(6_000_000, 5_000_000),
        angle: 0.0,
        size: (1_500_000, 2_000_000),
        drill: Some(Drill {
            size: (600_000, 1_200_000), // vertical slot: y > x -> HOLEROTATION=90
            offset: Point::ZERO,
            info: Default::default(),
        }),
        layers: thru_layers,
        net: NetId(2),
        clearance: None,
        mask_margin: None,
        mask_paste: Default::default(),
        unused: Default::default(),
        padstack: Default::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        fab_property: Default::default(),
        uuid: "pad-2".into(),
    });
    b.footprints.push(fp);

    b.tracks.push(Track {
        geom: TrackGeom::Segment {
            a: Point::new(4_000_000, 5_000_000),
            b: Point::new(8_000_000, 5_000_000),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(1),
        locked: false,
        uuid: "trk-1".into(),
    });

    b.vias.push(Via {
        pos: Point::new(8_000_000, 5_000_000),
        size: 600_000,
        drill: 300_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId(1),
        locked: false,
        unused: Default::default(),
        padstack: Default::default(),
        uuid: "via-1".into(),
        drill_info: Default::default(),
    });

    b
}

fn assert_subsequence_order(
    exported_props: &[(String, String)],
    sample_props: &[(String, String)],
    ignore_prefixes: &[&str],
    kind: &str,
) {
    let sample_keys: Vec<String> = sample_props
        .iter()
        .map(|(k, _)| k.to_ascii_uppercase())
        .collect();
    let mut cursor = 0usize;
    for (k, _) in exported_props {
        let ku = k.to_ascii_uppercase();
        if ignore_prefixes.iter().any(|p| ku.starts_with(p)) {
            continue;
        }
        if let Some(rel) = sample_keys[cursor..].iter().position(|sk| sk == &ku) {
            cursor += rel + 1;
        } else if sample_keys.contains(&ku) {
            panic!("{kind}: property {ku} is out of order relative to Altium sample");
        }
    }
}

fn assert_value_formats(props: &[(String, String)], kind: &str) {
    for (k, v) in props {
        if matches!(
            k.as_str(),
            "X" | "Y"
                | "X1"
                | "Y1"
                | "X2"
                | "Y2"
                | "LOCATION.X"
                | "LOCATION.Y"
                | "RADIUS"
                | "WIDTH"
                | "HEIGHT"
                | "DIAMETER"
                | "HOLESIZE"
                | "HOLEWIDTH"
                | "XSIZE"
                | "YSIZE"
                | "ORIGINX"
                | "ORIGINY"
        ) {
            assert!(v.ends_with("mil"), "{kind}: {k}={v} must end with mil");
        }
        if matches!(k.as_str(), "ROTATION" | "STARTANGLE" | "ENDANGLE" | "HOLEROTATION") {
            assert!(
                v.contains("E+") || v.contains("E-"),
                "{kind}: {k}={v} must use Delphi scientific notation"
            );
        }
        if matches!(
            k.as_str(),
            "SELECTION" | "LOCKED" | "POLYGONOUTLINE" | "USERROUTED" | "PLATED" | "MIRROR"
        ) {
            assert!(
                v == "TRUE" || v == "FALSE",
                "{kind}: {k}={v} must be TRUE or FALSE"
            );
        }
    }
}

#[test]
fn altium_ascii_export_matches_altium_format() {
    // 1. Load Altium's own edp_adapter sample (via temp copy) using T4.082 reader.
    let sample_src = altium_corpus_dir().join("edp_adapter/edp_adapter.altium-ascii.PcbDoc");
    let sample_copy = TempFile::new("edp_sample_ref.PcbDoc");
    std::fs::copy(&sample_src, sample_copy.path()).expect("copy sample to temp");
    let sample_bytes = std::fs::read(sample_copy.path()).expect("read sample bytes");
    let sample_doc = read_pcbdoc_bytes(&sample_bytes).expect("parse sample with T4.082 reader");

    // 2. Export our native board and verify CR-only line endings.
    let board = native_board_for_format_and_geometry();
    let offset = compute_workspace_offset(&board);
    assert!(offset.1 > 0, "native Y-down board must be shifted into positive Y");

    let (bytes, report) = write_pcbdoc_ascii(&board, &ExportOptions::default()).unwrap();
    assert!(bytes.contains(&b'\r'), "expected CR in Altium ASCII output");
    assert!(!bytes.contains(&b'\n'), "Altium ASCII output must be CR-only (no LF)");

    let raw_records: Vec<&[u8]> = bytes
        .split(|&b| b == b'\r')
        .filter(|s| !s.is_empty())
        .collect();
    assert!(!raw_records.is_empty());
    for rec in &raw_records {
        assert!(rec.starts_with(b"|RECORD="), "bad record line");
    }

    // 3. Parse exported bytes with T4.082 reader and compare every record kind against sample.
    let doc = read_pcbdoc_bytes(&bytes).expect("read back exported CR-only bytes");

    assert!(doc.board.len() >= 3, "expected separate Board, V9 stack, and legacy layer records");
    assert_subsequence_order(
        &doc.board[0].properties,
        &sample_doc.board[0].properties,
        &["KIND", "VX", "VY", "CX", "CY", "SA", "EA", "R"],
        "Board[0]",
    );
    assert_value_formats(&doc.board[0].properties, "Board[0]");

    // V9 stack record uses Altium display names ("Top Layer", "Top Overlay"), not ticad names ("F.Cu").
    let v9_names: Vec<&str> = doc.board[1]
        .properties
        .iter()
        .filter(|(k, _)| k.starts_with("V9_STACK_LAYER") && k.ends_with("_NAME"))
        .map(|(_, v)| v.as_str())
        .collect();
    assert!(v9_names.contains(&"Top Layer"), "expected Top Layer in {v9_names:?}");
    assert!(!v9_names.contains(&"F.Cu"), "ticad layer name F.Cu must be mapped: {v9_names:?}");
    assert!(
        doc.board[2]
            .properties
            .iter()
            .any(|(k, _)| k.starts_with("LAYER") && k.ends_with("NAME")),
        "expected legacy LAYERnNAME in Board[2]"
    );

    assert_subsequence_order(&doc.nets[0].properties, &sample_doc.nets[0].properties, &[], "Net");
    assert_subsequence_order(
        &doc.components[0].properties,
        &sample_doc.components[0].properties,
        &[],
        "Component",
    );
    assert_subsequence_order(&doc.arcs[0].properties, &sample_doc.arcs[0].properties, &[], "Arc");
    assert_subsequence_order(&doc.pads[0].properties, &sample_doc.pads[0].properties, &[], "Pad");
    assert_subsequence_order(&doc.vias[0].properties, &sample_doc.vias[0].properties, &[], "Via");
    assert_subsequence_order(
        &doc.tracks[0].properties,
        &sample_doc.tracks[0].properties,
        &[],
        "Track",
    );
    assert_subsequence_order(&doc.texts[0].properties, &sample_doc.texts[0].properties, &[], "Text");
    assert_subsequence_order(&doc.fills[0].properties, &sample_doc.fills[0].properties, &[], "Fill");

    for (kind, props) in [
        ("Net", &doc.nets[0].properties),
        ("Component", &doc.components[0].properties),
        ("Arc", &doc.arcs[0].properties),
        ("Pad", &doc.pads[0].properties),
        ("Via", &doc.vias[0].properties),
        ("Track", &doc.tracks[0].properties),
        ("Text", &doc.texts[0].properties),
        ("Fill", &doc.fills[0].properties),
    ] {
        assert_value_formats(props, kind);
    }

    // 4. Verify Edge.Cuts arc vertices (KIND=1), cutout Region, and stray Edge.Cuts loss reporting.
    assert!(
        doc.board[0]
            .properties
            .iter()
            .any(|(k, v)| k.starts_with("KIND") && k != "KIND" && v == "1"),
        "expected KIND=1 arc vertex in Board outline"
    );
    assert_eq!(doc.regions.len(), 1, "expected 1 board cutout Region");
    assert!(doc.regions[0].is_board_cutout);
    assert!(
        report.losses.iter().any(|l| l.item.contains("edge_stray")),
        "unclosed Edge.Cuts segment must be reported in report.losses"
    );

    // 5. Verify Component Designator & Comment Text records + private layer exclusion.
    assert!(
        doc.texts.iter().any(|t| {
            t.common.component_index == Some(0)
                && t.text == "U1"
                && t.properties.iter().any(|(k, v)| k == "DESIGNATOR" && v == "True")
        }),
        "expected Designator Text record for U1"
    );
    assert!(
        doc.texts.iter().any(|t| {
            t.common.component_index == Some(0)
                && t.text == "IC"
                && t.properties.iter().any(|(k, v)| k == "COMMENT" && v == "True")
        }),
        "expected Comment Text record for U1"
    );
    // Tracks: 1 board track + 3 from closed unfilled triangle Poly = 4 (private-layer segment excluded!).
    assert_eq!(doc.tracks.len(), 4, "expected 4 tracks (3 closed poly + 1 board track, 0 private)");

    // 6. Verify PadKind::Connect is TOP (not MULTILAYER) and vertical slot has HOLEROTATION=90.
    assert_eq!(doc.pads[0].common.layer, "TOP");
    let slot_rot = doc.pads[1]
        .properties
        .iter()
        .find(|(k, _)| k == "HOLEROTATION")
        .map(|(_, v)| v.as_str())
        .unwrap();
    assert!(slot_rot.contains("9.00000000000000E+0001"), "expected HOLEROTATION=90 for vertical slot, got {slot_rot}");

    // 7. Exact round-trip positions on native board after removing workspace offset.
    assert!((doc.vias[0].x_nm - (8_000_000 + offset.0)).abs() <= 5);
    assert!((doc.vias[0].y_nm - (-5_000_000 + offset.1)).abs() <= 5);

    let tmp = TempFile::new("format_roundtrip.PcbDoc");
    AltiumExporter
        .export(&board, tmp.path(), &ExportOptions::default())
        .unwrap();
    let (reimported, _) = AltiumImporter
        .import(tmp.path(), &ImportOptions::default())
        .unwrap();
    assert_eq!(reimported.footprints.len(), 1);
    assert_eq!(reimported.vias.len(), 1);
    let via_back = reimported.vias[0].pos;
    assert!((via_back.x - offset.0 - 8_000_000).abs() <= 5);
    assert!((via_back.y + offset.1 - 5_000_000).abs() <= 5);
}

#[test]
fn altium_export_is_deterministic() {
    let board = native_board_for_format_and_geometry();
    let opts = ExportOptions::default();
    let (first, _) = write_pcbdoc_ascii(&board, &opts).unwrap();
    for _ in 0..4 {
        let (again, _) = write_pcbdoc_ascii(&board, &opts).unwrap();
        assert_eq!(first, again, "Altium ASCII export must be byte-deterministic");
    }
}
