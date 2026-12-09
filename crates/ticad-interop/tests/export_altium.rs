//! Integration tests for the Altium ASCII PcbDoc writer (T4.220, REQ_LIB_190).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_interop::export::altium::{write_pcbdoc_ascii, AltiumExporter};
use ticad_interop::export::{ExportOptions, Exporter, ExporterRegistry};
use ticad_interop::import::altium::{read_pcbdoc_bytes, AltiumImporter};
use ticad_interop::import::{ImportOptions, Importer};
use ticad_model::{
    Board, Drill, Footprint, Graphic, GraphicGeom, LayerDef, LayerId, LayerSet, NetId, Pad,
    PadKind, PadShape, Point, Shape, Track, TrackGeom, Via,
};

fn altium_corpus_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/import/altium")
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

fn count_board_tracks(board: &Board) -> usize {
    let free_seg = board
        .tracks
        .iter()
        .filter(|t| matches!(t.geom, TrackGeom::Segment { .. }))
        .count();
    let board_gfx_seg = board
        .graphics
        .iter()
        .filter(|g| {
            g.layer != LayerId::EDGE_CUTS
                && matches!(g.geom, GraphicGeom::Simple(Shape::Segment { .. }))
        })
        .count();
    let fp_gfx_seg: usize = board
        .footprints
        .iter()
        .flat_map(|fp| fp.graphics.iter())
        .filter(|g| matches!(g.geom, GraphicGeom::Simple(Shape::Segment { .. })))
        .count();
    free_seg + board_gfx_seg + fp_gfx_seg
}

fn count_board_arcs(board: &Board) -> usize {
    let free_arc = board
        .tracks
        .iter()
        .filter(|t| matches!(t.geom, TrackGeom::Arc { .. }))
        .count();
    let board_gfx_arc = board
        .graphics
        .iter()
        .filter(|g| {
            g.layer != LayerId::EDGE_CUTS
                && matches!(
                    g.geom,
                    GraphicGeom::Simple(Shape::Arc { .. } | Shape::Circle { .. })
                )
        })
        .count();
    let fp_gfx_arc: usize = board
        .footprints
        .iter()
        .flat_map(|fp| fp.graphics.iter())
        .filter(|g| {
            matches!(
                g.geom,
                GraphicGeom::Simple(Shape::Arc { .. } | Shape::Circle { .. })
            )
        })
        .count();
    free_arc + board_gfx_arc + fp_gfx_arc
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

        let expected_components = board
            .footprints
            .iter()
            .filter(|fp| fp.lib_id != "altium:free_pads")
            .count();
        let expected_nets = board.nets.iter().filter(|n| !n.is_empty()).count();
        let expected_pads: usize = board.footprints.iter().map(|fp| fp.pads.len()).sum();
        let expected_vias = board.vias.len();
        let expected_tracks = count_board_tracks(&board);
        let expected_arcs = count_board_arcs(&board);

        assert_eq!(doc.components.len(), expected_components, "{name} components");
        assert_eq!(doc.nets.len(), expected_nets, "{name} nets");
        assert_eq!(doc.pads.len(), expected_pads, "{name} pads");
        assert_eq!(doc.vias.len(), expected_vias, "{name} vias");
        assert_eq!(doc.tracks.len(), expected_tracks, "{name} tracks");
        assert_eq!(doc.arcs.len(), expected_arcs, "{name} arcs");
    }
}

fn sample_board() -> Board {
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

    // 20x10 mm outline on Edge.Cuts (ticad Y-down: y in [0, 10_000_000]).
    for (a, b_pt) in [
        (Point::new(0, 0), Point::new(20_000_000, 0)),
        (Point::new(20_000_000, 0), Point::new(20_000_000, 10_000_000)),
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
        lib_id: "altium:SOIC-8".into(),
        reference: "U1".into(),
        value: "IC".into(),
        pos: Point::new(5_000_000, -5_000_000),
        angle: 90.0,
        layer: LayerId::F_CU,
        locked: true,
        pads: Vec::new(),
        graphics: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: Default::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Default::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: Vec::new(),
        component_class: Vec::new(),
        heights: Default::default(),
        embed_orientation: None,
        overrides: Default::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: "fp-u1".into(),
    };
    fp.pads.push(Pad {
        number: "1".into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos: Point::new(4_000_000, -5_000_000),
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
        shape: PadShape::Circle,
        pos: Point::new(6_000_000, -5_000_000),
        angle: 0.0,
        size: (1_500_000, 1_500_000),
        drill: Some(Drill {
            size: (800_000, 800_000),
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
            a: Point::new(4_000_000, -5_000_000),
            b: Point::new(8_000_000, -5_000_000),
        },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId(1),
        locked: false,
        uuid: "trk-1".into(),
    });

    b.vias.push(Via {
        pos: Point::new(8_000_000, -5_000_000),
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

#[test]
fn altium_ascii_export_matches_altium_format() {
    let board = sample_board();
    let (bytes, _report) = write_pcbdoc_ascii(&board, &ExportOptions::default()).unwrap();
    let text = String::from_utf8_lossy(&bytes);

    // Every line uses CR/CRLF and starts with |RECORD=
    assert!(bytes.contains(&b'\r'), "expected CR in Altium ASCII output");
    let records: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    assert!(!records.is_empty());
    for rec in &records {
        assert!(rec.starts_with("|RECORD="), "bad record line: {rec}");
    }

    // Record order: Board before Net before Component before Pad/Via/Track.
    let pos_of = |kind: &str| {
        records
            .iter()
            .position(|r| r.starts_with(&format!("|RECORD={kind}|")))
            .unwrap_or_else(|| panic!("missing {kind} record"))
    };
    assert!(pos_of("Board") < pos_of("Net"));
    assert!(pos_of("Net") < pos_of("Component"));
    assert!(pos_of("Component") < pos_of("Pad"));
    assert!(pos_of("Pad") < pos_of("Via"));
    assert!(pos_of("Via") < pos_of("Track"));

    // Property formats: mil units, TRUE/FALSE booleans, Altium layer names, scientific angles.
    assert!(text.contains("KIND=Protel_Advanced_PCB"));
    assert!(text.contains("LAYER=TOP"));
    assert!(text.contains("LAYER=MULTILAYER"));
    assert!(text.contains("LOCKED=TRUE"));
    assert!(text.contains("mil|") || text.contains("mil\r"));
    assert!(text.contains("ROTATION= 9.00000000000000E+0001"));
    assert!(text.contains("SOURCEDESIGNATOR=U1"));
    assert!(text.contains("PATTERN=SOIC-8"));

    // Read back with Altium reader and verify coordinates (Y-down -> Y-up -> Y-down round-trip).
    let doc = read_pcbdoc_bytes(&bytes).expect("read back exported bytes");
    assert_eq!(doc.nets.len(), 2);
    assert_eq!(doc.components.len(), 1);
    assert_eq!(doc.pads.len(), 2);
    assert_eq!(doc.vias.len(), 1);
    assert_eq!(doc.tracks.len(), 1);

    // Y= -5_000_000 nm in ticad -> +5_000_000 nm in Altium Y-up
    assert!((doc.vias[0].x_nm - 8_000_000).abs() <= 5);
    assert!((doc.vias[0].y_nm - 5_000_000).abs() <= 5);

    // Re-import via AltiumImporter
    let tmp = TempFile::new("format_roundtrip.PcbDoc");
    let exporter = AltiumExporter;
    exporter
        .export(&board, tmp.path(), &ExportOptions::default())
        .unwrap();
    let (reimported, _) = AltiumImporter
        .import(tmp.path(), &ImportOptions::default())
        .unwrap();
    assert_eq!(reimported.footprints.len(), 1);
    assert_eq!(reimported.vias.len(), 1);
    assert_eq!(reimported.tracks.len(), 1);
}

#[test]
fn altium_export_is_deterministic() {
    let board = sample_board();
    let opts = ExportOptions::default();
    let (first, _) = write_pcbdoc_ascii(&board, &opts).unwrap();
    for _ in 0..4 {
        let (again, _) = write_pcbdoc_ascii(&board, &opts).unwrap();
        assert_eq!(first, again, "Altium ASCII export must be byte-deterministic");
    }
}
