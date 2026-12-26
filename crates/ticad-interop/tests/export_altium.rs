//! Integration tests for the Altium ASCII PcbDoc writer (T4.220, REQ_LIB_190).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_interop::export::altium::writer::compute_workspace_offset;
use ticad_interop::export::altium::{write_pcbdoc_ascii, AltiumExporter};
use ticad_interop::export::{ExportOptions, Exporter, ExporterRegistry};
use ticad_interop::import::altium::{read_pcbdoc_bytes, AltiumImporter, ALTIUM_REGION_ZONE_PREFIX};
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

/// True for the BoardRegion record (Altium's layer-stack region), which every export writes.
fn is_board_region(r: &ticad_interop::import::altium::records::AltiumRegion) -> bool {
    r.properties
        .iter()
        .any(|(k, v)| k == "OBJECTKIND" && v.eq_ignore_ascii_case("BoardRegion"))
}

/// The drawn regions of a document: everything except the BoardRegion record.
fn drawn_regions(
    doc: &ticad_interop::import::altium::records::AltiumBoardDoc,
) -> Vec<&ticad_interop::import::altium::records::AltiumRegion> {
    doc.regions.iter().filter(|r| !is_board_region(r)).collect()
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
        // Pads stay on their layer: Altium boards draw artwork with pads on the overlays,
        // which must not become copper.
        let original = read_pcbdoc_bytes(&std::fs::read(copy.path()).unwrap()).unwrap();
        let pad_layers = |d: &ticad_interop::import::altium::AltiumBoardDoc| {
            let mut v: Vec<String> = d.pads.iter().map(|p| p.common.layer.to_ascii_uppercase()).collect();
            v.sort();
            v
        };
        assert!(pad_layers(&doc) == pad_layers(&original), "{name} pad layers vs the original");
        // Keep-out tracks and arcs (on copper or on the keep-out layer) stay keep-outs.
        let keepouts = |d: &ticad_interop::import::altium::AltiumBoardDoc| {
            let ko = |p: &[(String, String)]| p.iter().any(|(k, v)| k == "KEEPOUT" && v == "TRUE");
            d.tracks.iter().filter(|t| ko(&t.properties)).count() + d.arcs.iter().filter(|a| ko(&a.properties)).count()
        };
        assert_eq!(keepouts(&doc), keepouts(&original), "{name} keep-out tracks and arcs");
        assert_eq!(
            doc.vias.len(),
            json_count(&check, "count.vias"),
            "{name} vias vs altium-check-ascii.json"
        );
        // Free and component regions are shape-based, as Altium saves them; polygon pour
        // fragments are not. Altium's board clearance DRC misjudges regions without it.
        for r in drawn_regions(&doc) {
            let get = |k: &str| r.properties.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
            if get("POLYGON").is_some() {
                assert_eq!(get("ISSHAPEBASED"), None, "{name}: polygon fragment region");
                // Holes are real holes, not KiCad keyhole cuts: Altium's board outline
                // clearance check fails on a contour that touches itself.
                assert!(get("HOLECOUNT").is_some(), "{name}: pour fragment HOLECOUNT");
                let mut seen = std::collections::HashSet::new();
                for v in &r.outline {
                    assert!(seen.insert((v.x_nm, v.y_nm)), "{name}: pour fragment repeats a vertex");
                }
            } else {
                assert_eq!(get("ISSHAPEBASED"), Some("TRUE"), "{name}: free region {:?}", r.properties);
                assert_eq!(get("SUBPOLYINDEX"), Some("-1"), "{name}: free region SUBPOLYINDEX");
            }
        }
        // Dimensions are written back as `Embedded` records. Altium draws their lines and
        // text itself, so the file holds only the free tracks.
        assert_eq!(
            doc.dimensions.len(),
            json_count(&check, "count.dimensions"),
            "{name} dimensions vs altium-check-ascii.json"
        );
        assert!(
            !report.losses.iter().any(|l| l.item.starts_with("dimension:")),
            "{name}: no dimension may be dropped: {:?}",
            report.losses
        );
        for dim in &doc.dimensions {
            use ticad_interop::import::altium::records::parse_ascii_coord_to_nm;
            assert_eq!(dim.get("DIMENSIONKIND"), Some("1"), "{name}: linear dimension");
            for i in 0..2 {
                // Each reference names the track whose end it sits on, or Altium warns.
                let key = |k: &str| dim.get(&format!("REFERENCE{i}{k}")).unwrap();
                assert_eq!(key("OBJECTSTRING"), "Track", "{name}: reference {i} kind");
                let t = &doc.tracks[key("PRIM").parse::<usize>().unwrap()];
                let end = match key("ANCHOR") {
                    "1" => (t.x1_nm, t.y1_nm),
                    "2" => (t.x2_nm, t.y2_nm),
                    a => panic!("{name}: reference {i} anchor {a}"),
                };
                let at = (
                    parse_ascii_coord_to_nm(key("POINTX")).unwrap(),
                    parse_ascii_coord_to_nm(key("POINTY")).unwrap(),
                );
                assert_eq!(at, end, "{name}: dimension reference {i} must sit on its track end");
            }
        }
        let expected_tracks = if json_count(&check, "count.dimensions") > 0 {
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
        assert_eq!(
            doc.fills.len(),
            json_count(&check, "count.fills"),
            "{name} fills vs altium-check-ascii.json"
        );

        // The rest is compared with the Altium file itself.
        let reference = read_pcbdoc_bytes(&std::fs::read(copy.path()).unwrap()).unwrap();

        // Polygons: Altium's count leaves out split-plane polygons, which ticad has no plane
        // model for and writes as ordinary polygons on signal layers.
        let split_planes = reference
            .polygons
            .iter()
            .filter(|p| p.get("POLYGONTYPE").is_some_and(|t| t.eq_ignore_ascii_case("Split Plane")))
            .count();
        assert_eq!(
            doc.polygons.len(),
            json_count(&check, "count.polygons") + split_planes,
            "{name} polygons vs altium-check-ascii.json (+{split_planes} split planes)"
        );

        // Regions not owned by a polygon pour (free and component regions, keepouts,
        // cutouts) go back one for one; poured regions depend on ticad's own fill.
        let unpoured = |d: &ticad_interop::import::altium::AltiumBoardDoc| {
            drawn_regions(d)
                .iter()
                .filter(|r| r.common.polygon_index.is_none())
                .count()
        };
        assert_eq!(unpoured(&doc), unpoured(&reference), "{name} unpoured regions");

        // Board outline: the Board record vertices come back exactly, origin included.
        let outline = |d: &ticad_interop::import::altium::AltiumBoardDoc| -> Vec<(i64, i64)> {
            let props = &d.board[0].properties;
            let get = |k: String| props.iter().find(|(pk, _)| *pk == k).map(|(_, v)| v.clone());
            let mil = |v: String| -> i64 {
                let f: f64 = v.trim().trim_end_matches("mil").parse().unwrap();
                (f * 25_400.0).round() as i64
            };
            (0..)
                .map_while(|i| Some((get(format!("VX{i}"))?, get(format!("VY{i}"))?)))
                .map(|(x, y)| (mil(x), mil(y)))
                .collect()
        };
        let (got, want) = (outline(&doc), outline(&reference));
        assert_eq!(got.len(), want.len(), "{name} outline vertex count");
        for (g, w) in got.iter().zip(&want) {
            assert!(
                (g.0 - w.0).abs() <= 3 && (g.1 - w.1).abs() <= 3,
                "{name} outline vertex {g:?} vs Altium {w:?}"
            );
        }
        for key in ["ORIGINX", "ORIGINY"] {
            let val = |d: &ticad_interop::import::altium::AltiumBoardDoc| {
                d.board[0].properties.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
            };
            assert_eq!(val(&doc), val(&reference), "{name} {key}");
        }

        // Layer stack: the V9 stack names the same copper layers as Altium's (internal
        // planes aside, which ticad writes as signal layers).
        let copper_layers = |d: &ticad_interop::import::altium::AltiumBoardDoc| -> Vec<String> {
            let props = &d.board[0].properties;
            (0..)
                .map_while(|i| {
                    let name = props
                        .iter()
                        .find(|(k, _)| *k == format!("V9_STACK_LAYER{i}_NAME"))?
                        .1
                        .clone();
                    let id = props
                        .iter()
                        .find(|(k, _)| *k == format!("V9_STACK_LAYER{i}_LAYERID"))
                        .map(|(_, v)| v.parse::<u32>().unwrap_or(0))
                        .unwrap_or(0);
                    Some((name, id))
                })
                // Altium V9 layer ids 0x0100_0001..=0x0101_FFFF are signal and plane layers.
                .filter(|(_, id)| (0x0100_0001..=0x0101_FFFF).contains(id))
                .map(|(n, _)| n)
                .collect()
        };
        assert_eq!(
            copper_layers(&doc).len(),
            json_count(&check, "layerstack.count"),
            "{name} copper layer count"
        );
        if !check.get("layerstack.layers").is_some_and(|l| l.contains("Plane")) {
            assert_eq!(
                copper_layers(&doc).join(";"),
                check["layerstack.layers"],
                "{name} copper layer names"
            );
        }

        // Primitives stay on their Altium layers; mechanical layers keep their numbers.
        // Internal planes come back as MID layers (no negative-plane model in ticad).
        let layers = |d: &ticad_interop::import::altium::AltiumBoardDoc| -> std::collections::BTreeSet<String> {
            d.tracks
                .iter()
                .map(|t| &t.common.layer)
                .chain(d.arcs.iter().map(|a| &a.common.layer))
                .chain(d.texts.iter().map(|t| &t.common.layer))
                .chain(d.fills.iter().map(|f| &f.common.layer))
                .filter(|l| !l.contains("PLANE") && !l.starts_with("MID"))
                .cloned()
                .collect()
        };
        assert_eq!(layers(&doc), layers(&reference), "{name} primitive layers");

        // Rules: the same names as in the Altium file, except UnpouredPolygon, which Altium
        // adds to every design on load.
        let names = |d: &ticad_interop::import::altium::AltiumBoardDoc| -> std::collections::BTreeSet<String> {
            d.rules.iter().filter_map(|r| r.get("NAME")).map(str::to_owned).collect()
        };
        let (ours, theirs) = (names(&doc), names(&reference));
        let extra: Vec<_> = ours.difference(&theirs).collect();
        let missing: Vec<_> = theirs.difference(&ours).filter(|n| *n != "UnpouredPolygon").collect();
        assert!(extra.is_empty() && missing.is_empty(), "{name} rules: extra {extra:?}, missing {missing:?}");
        assert!(
            !bytes.windows(13).any(|w| w == b"|RECORD=Rule|"),
            "{name}: rules must be written as DXPRule records, which Altium loads"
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

    // Every unexported dimension/leader/table/barcode must be listed in report.losses
    // (zones are exported in T4.221).
    let dropped_count = kicad_report
        .losses
        .iter()
        .filter(|l| l.kind.is_dropped())
        .count();
    let expected_unmapped_top_level = kicad_board.dimensions.len()
        + kicad_board.leaders.len()
        + kicad_board.tables.len()
        + kicad_board.barcodes.len();
    assert!(
        dropped_count >= expected_unmapped_top_level,
        "dropped_count={dropped_count} < expected_unmapped_top_level={expected_unmapped_top_level}"
    );

    // (a) Exact accounting for tracks + arcs (board.tracks + non-Edge.Cuts board.graphics
    //     + footprint non-private graphics, after poly/rect expansion, minus any layer-dropped items).
    let mut expected_tracks_plus_arcs = kicad_board.tracks.len();
    let mut expected_fills = 0usize;
    let mut expected_board_texts = kicad_board.texts.len();
    let mut expected_dropped_polys = 0usize;

    let count_graphic = |g: &Graphic,
                         tracks_arcs: &mut usize,
                         fills: &mut usize,
                         texts: &mut usize,
                         dropped_polys: &mut usize| {
        match &g.geom {
            GraphicGeom::Simple(Shape::Segment { .. })
            | GraphicGeom::Simple(Shape::Arc { .. })
            | GraphicGeom::Simple(Shape::Circle { .. }) => *tracks_arcs += 1,
            GraphicGeom::Simple(Shape::Rect { .. }) => {
                if g.filled {
                    *fills += 1;
                } else {
                    *tracks_arcs += 4;
                }
            }
            GraphicGeom::Poly(pts) => {
                if g.filled {
                    let is_rect = pts.len() == 4
                        && pts.iter().all(|p| {
                            let min_x = pts.iter().map(|q| q.x).min().unwrap();
                            let max_x = pts.iter().map(|q| q.x).max().unwrap();
                            let min_y = pts.iter().map(|q| q.y).min().unwrap();
                            let max_y = pts.iter().map(|q| q.y).max().unwrap();
                            (p.x == min_x || p.x == max_x) && (p.y == min_y || p.y == max_y)
                        });
                    if is_rect {
                        *fills += 1;
                    } else {
                        *dropped_polys += 1;
                    }
                } else if pts.len() >= 2 {
                    *tracks_arcs += pts.len() - 1;
                    if pts.len() >= 3 && pts.first() != pts.last() {
                        *tracks_arcs += 1;
                    }
                }
            }
            GraphicGeom::Text { .. } => *texts += 1,
        }
    };

    for g in &kicad_board.graphics {
        if g.layer == LayerId::EDGE_CUTS {
            continue;
        }
        count_graphic(
            g,
            &mut expected_tracks_plus_arcs,
            &mut expected_fills,
            &mut expected_board_texts,
            &mut expected_dropped_polys,
        );
    }

    let mut expected_fp_texts = 0usize;
    let mut expected_fp_dropped = 0usize;
    for fp in &kicad_board.footprints {
        let mut has_ref_text = false;
        let mut has_val_text = false;
        for (_, g) in fp.board_graphics() {
            if let GraphicGeom::Text { item, .. } = &g.geom {
                if !has_ref_text && !fp.reference.is_empty() && item.text == fp.reference {
                    has_ref_text = true;
                } else if !has_val_text && !fp.value.is_empty() && item.text == fp.value {
                    has_val_text = true;
                }
            }
            count_graphic(
                g,
                &mut expected_tracks_plus_arcs,
                &mut expected_fills,
                &mut expected_fp_texts,
                &mut expected_dropped_polys,
            );
        }
        if !has_ref_text && !fp.reference.is_empty() {
            expected_fp_texts += 1;
        }
        if !has_val_text && !fp.value.is_empty() {
            expected_fp_texts += 1;
        }
        expected_fp_dropped += fp.barcodes.len() + fp.zones.len();
    }

    let dropped_tracks_arcs = kicad_report
        .losses
        .iter()
        .filter(|l| l.kind.is_dropped() && (l.item.starts_with("track:") || l.item.starts_with("arc:")))
        .count();
    let dropped_fills = kicad_report
        .losses
        .iter()
        .filter(|l| l.kind.is_dropped() && l.item.starts_with("fill:"))
        .count();
    let dropped_texts = kicad_report
        .losses
        .iter()
        .filter(|l| l.kind.is_dropped() && l.item.starts_with("text:"))
        .count();

    assert_eq!(
        kicad_doc.tracks.len() + kicad_doc.arcs.len(),
        expected_tracks_plus_arcs - dropped_tracks_arcs,
        "ecc83 tracks + arcs mismatch"
    );
    assert_eq!(
        kicad_doc.fills.len(),
        expected_fills - dropped_fills,
        "ecc83 fills mismatch"
    );
    assert_eq!(
        kicad_doc.texts.len(),
        expected_board_texts + expected_fp_texts - dropped_texts,
        "ecc83 texts mismatch"
    );

    // (b) Every Edge.Cuts graphic is either part of the Board outline or a cutout Region,
    //     or has a dropped loss entry with its uuid.
    let parse_mil_to_nm = |s: &str| -> Option<i64> {
        let trimmed = s.strip_suffix("mil")?;
        let mils: f64 = trimmed.parse().ok()?;
        Some((mils * 25_400.0).round() as i64)
    };
    let comp0_props = &kicad_doc.components[0].properties;
    let comp0_x = comp0_props
        .iter()
        .find(|(k, _)| k == "X")
        .and_then(|(_, v)| parse_mil_to_nm(v))
        .expect("Component 0 X");
    let comp0_y = comp0_props
        .iter()
        .find(|(k, _)| k == "Y")
        .and_then(|(_, v)| parse_mil_to_nm(v))
        .expect("Component 0 Y");
    let offset_x = comp0_x - kicad_board.footprints[0].pos.x;
    let offset_y = comp0_y + kicad_board.footprints[0].pos.y;
    let mut outline_vertices: Vec<(i64, i64)> = Vec::new();
    let board_props = &kicad_doc.board[0].properties;
    let mut vi = 0usize;
    while let (Some((_, vx_s)), Some((_, vy_s))) = (
        board_props.iter().find(|(k, _)| k == &format!("VX{vi}")),
        board_props.iter().find(|(k, _)| k == &format!("VY{vi}")),
    ) {
        let vx = parse_mil_to_nm(vx_s).expect("valid VX mil");
        let vy = parse_mil_to_nm(vy_s).expect("valid VY mil");
        outline_vertices.push((vx, vy));
        vi += 1;
    }
    for r in kicad_doc.regions.iter().filter(|r| r.is_board_cutout) {
        for v in &r.outline {
            outline_vertices.push((v.x_nm, v.y_nm));
        }
    }
    let has_outline_vertex = |pt: Point| -> bool {
        let tx = pt.x + offset_x;
        let ty = -pt.y + offset_y;
        outline_vertices
            .iter()
            .any(|&(ox, oy)| (ox - tx).abs() <= 2_000 && (oy - ty).abs() <= 2_000)
    };
    let mut dropped_edge_cuts = 0usize;
    for g in kicad_board
        .graphics
        .iter()
        .filter(|g| g.layer == LayerId::EDGE_CUTS)
    {
        let in_losses = kicad_report
            .losses
            .iter()
            .any(|l| l.kind.is_dropped() && l.item.contains(&g.uuid));
        if in_losses {
            dropped_edge_cuts += 1;
            continue;
        }
        let present = match &g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) => {
                has_outline_vertex(*a) && has_outline_vertex(*b)
            }
            GraphicGeom::Simple(Shape::Arc { start, end, .. }) => {
                has_outline_vertex(*start) && has_outline_vertex(*end)
            }
            GraphicGeom::Simple(Shape::Rect { a, b }) => {
                has_outline_vertex(*a)
                    && has_outline_vertex(Point::new(b.x, a.y))
                    && has_outline_vertex(*b)
                    && has_outline_vertex(Point::new(a.x, b.y))
            }
            GraphicGeom::Poly(pts) => pts.iter().all(|&p| has_outline_vertex(p)),
            GraphicGeom::Simple(Shape::Circle { center, radius }) => {
                has_outline_vertex(Point::new(center.x + radius, center.y))
                    && has_outline_vertex(Point::new(center.x - radius, center.y))
            }
            GraphicGeom::Text { .. } => false,
        };
        assert!(
            present,
            "Edge.Cuts graphic {} was neither in Board/Region outline nor in report.losses",
            g.uuid
        );
    }
    assert_eq!(
        dropped_count,
        expected_unmapped_top_level
            + expected_fp_dropped
            + expected_dropped_polys
            + dropped_tracks_arcs
            + dropped_fills
            + dropped_texts
            + dropped_edge_cuts,
        "every dropped loss entry on ecc83 must be accounted for"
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
        pad_to_die_delay: None,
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
        pad_to_die_delay: None,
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

/// Key/value pairs of the first `|RECORD=Board|` line in an Altium ASCII PcbDoc.
fn first_board_line_props(bytes: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(bytes);
    let line = text
        .split(['\r', '\n'])
        .find(|l| l.starts_with("|RECORD=Board|"))
        .expect("a Board line");
    line.split('|')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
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

    // 2. Export our native board and verify Altium's record framing: every record ends with
    // CRLF, except that the parts of the Board record are separated by a bare CR (as in
    // Altium's own sample).
    let board = native_board_for_format_and_geometry();
    let offset = compute_workspace_offset(&board);
    assert!(offset.1 > 0, "native Y-down board must be shifted into positive Y");

    let (bytes, report) = write_pcbdoc_ascii(&board, &ExportOptions::default()).unwrap();
    assert!(bytes.ends_with(b"\r\n"), "Altium ASCII output must end with CRLF");
    let bare_lf = bytes
        .iter()
        .enumerate()
        .filter(|&(i, &b)| b == b'\n' && (i == 0 || bytes[i - 1] != b'\r'))
        .count();
    assert_eq!(bare_lf, 0, "every LF must be part of a CRLF");
    let crlf = bytes.windows(2).filter(|w| w == b"\r\n").count();
    let bare_cr = bytes.iter().filter(|&&b| b == b'\r').count() - crlf;
    let sample_crlf = sample_bytes.windows(2).filter(|w| w == b"\r\n").count();
    let sample_bare_cr = sample_bytes.iter().filter(|&&b| b == b'\r').count() - sample_crlf;
    assert!(sample_bare_cr > 0, "Altium's sample separates Board parts with bare CR");
    assert!(bare_cr > 0, "Board parts must be separated by bare CR like Altium's sample");

    let raw_records: Vec<&[u8]> = bytes
        .split(|&b| b == b'\r')
        .map(|s| s.strip_prefix(b"\n").unwrap_or(s))
        .filter(|s| !s.is_empty())
        .collect();
    assert!(!raw_records.is_empty());
    for rec in &raw_records {
        assert!(rec.starts_with(b"|RECORD="), "bad record line");
    }
    // Bare CRs only ever precede a Board continuation part.
    for (i, w) in bytes.windows(2).enumerate() {
        if w[0] == b'\r' && w[1] != b'\n' {
            assert!(
                bytes[i + 1..].starts_with(b"|RECORD=Board|"),
                "bare CR must only separate Board parts"
            );
        }
    }

    // 3. Parse exported bytes with T4.082 reader and compare every record kind against sample.
    let doc = read_pcbdoc_bytes(&bytes).expect("read back exported bytes");

    // Like Altium, the Board record is written over several `|RECORD=Board|` lines (outline,
    // V9 stack, legacy layers); the reader joins them into one logical record.
    let board_lines = raw_records.iter().filter(|r| r.starts_with(b"|RECORD=Board|")).count();
    assert!(board_lines >= 3, "expected Board, V9 stack, and legacy layer lines, got {board_lines}");
    assert_eq!(doc.board.len(), 1, "Board continuation lines must read back as one record");
    // Key order is compared on the first Board line of each file (the outline line), since
    // ticad and Altium split the continuation lines at different points.
    assert_subsequence_order(
        &first_board_line_props(&bytes),
        &first_board_line_props(&sample_bytes),
        &["KIND", "VX", "VY", "CX", "CY", "SA", "EA", "R"],
        "Board[0]",
    );
    assert_value_formats(&doc.board[0].properties, "Board[0]");

    // V9 stack record uses Altium display names ("Top Layer", "Top Overlay"), not ticad names ("F.Cu").
    let v9_names: Vec<&str> = doc.board[0]
        .properties
        .iter()
        .filter(|(k, _)| k.starts_with("V9_STACK_LAYER") && k.ends_with("_NAME"))
        .map(|(_, v)| v.as_str())
        .collect();
    assert!(v9_names.contains(&"Top Layer"), "expected Top Layer in {v9_names:?}");
    assert!(!v9_names.contains(&"F.Cu"), "ticad layer name F.Cu must be mapped: {v9_names:?}");
    assert!(
        doc.board[0]
            .properties
            .iter()
            .any(|(k, _)| k.starts_with("LAYER") && k.ends_with("NAME")),
        "expected legacy LAYERnNAME in the Board record"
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
    let board_regions: Vec<_> = doc.regions.iter().filter(|r| is_board_region(r)).collect();
    assert_eq!(board_regions.len(), 1, "expected exactly one BoardRegion record");
    assert!(board_regions[0].outline.is_empty(), "BoardRegion has no vertices");
    assert!(board_regions[0]
        .properties
        .iter()
        .any(|(k, v)| k == "LAYERSTACKID" && !v.is_empty()));
    let regions = drawn_regions(&doc);
    assert_eq!(regions.len(), 1, "expected 1 board cutout Region");
    assert!(regions[0].is_board_cutout);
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

fn segments_intersect_strict(
    a1: (i64, i64),
    a2: (i64, i64),
    b1: (i64, i64),
    b2: (i64, i64),
) -> bool {
    let orient = |p: (i64, i64), q: (i64, i64), r: (i64, i64)| -> i128 {
        (q.0 as i128 - p.0 as i128) * (r.1 as i128 - p.1 as i128)
            - (q.1 as i128 - p.1 as i128) * (r.0 as i128 - p.0 as i128)
    };
    let on_seg = |p: (i64, i64), q: (i64, i64), r: (i64, i64)| -> bool {
        q.0.min(p.0) <= r.0 && r.0 <= q.0.max(p.0) && q.1.min(p.1) <= r.1 && r.1 <= q.1.max(p.1)
    };
    let o1 = orient(a1, a2, b1);
    let o2 = orient(a1, a2, b2);
    let o3 = orient(b1, b2, a1);
    let o4 = orient(b1, b2, a2);
    if ((o1 > 0 && o2 < 0) || (o1 < 0 && o2 > 0))
        && ((o3 > 0 && o4 < 0) || (o3 < 0 && o4 > 0))
    {
        return true;
    }
    (o1 == 0 && on_seg(a1, a2, b1))
        || (o2 == 0 && on_seg(a1, a2, b2))
        || (o3 == 0 && on_seg(b1, b2, a1))
        || (o4 == 0 && on_seg(b1, b2, a2))
}

#[test]
fn altium_export_arc_cutout_is_simple() {
    let mm = 1_000_000i64;
    let mut b = Board::new();
    b.layers.push(LayerDef {
        id: LayerId::EDGE_CUTS,
        kind: "user".into(),
        user_name: None,
        function: None,
    });
    // Outer board outline: (-20, -20) to (40, 30) mm.
    b.graphics.push(Graphic {
        uuid: "outer_rect".into(),
        layer: LayerId::EDGE_CUTS,
        geom: GraphicGeom::Simple(Shape::Rect {
            a: Point::new(-20 * mm, -20 * mm),
            b: Point::new(40 * mm, 30 * mm),
        }),
        width: 100_000,
        filled: false,
        net: NetId(0),
    });
    // Obround slot cutout: segments (0,0)->(10,0) and (10,10)->(0,10) with
    // arcs (10,0)-(15,5)-(10,10) and (0,10)-(-5,5)-(0,0) in board Y-down mm.
    // The first arc is traversed against its CCW SA(270)->EA(90) direction.
    b.graphics.push(Graphic {
        uuid: "slot_top".into(),
        layer: LayerId::EDGE_CUTS,
        geom: GraphicGeom::Simple(Shape::Segment {
            a: Point::new(0, 0),
            b: Point::new(10 * mm, 0),
        }),
        width: 100_000,
        filled: false,
        net: NetId(0),
    });
    b.graphics.push(Graphic {
        uuid: "slot_right_arc".into(),
        layer: LayerId::EDGE_CUTS,
        geom: GraphicGeom::Simple(Shape::Arc {
            start: Point::new(10 * mm, 0),
            mid: Point::new(15 * mm, 5 * mm),
            end: Point::new(10 * mm, 10 * mm),
        }),
        width: 100_000,
        filled: false,
        net: NetId(0),
    });
    b.graphics.push(Graphic {
        uuid: "slot_bottom".into(),
        layer: LayerId::EDGE_CUTS,
        geom: GraphicGeom::Simple(Shape::Segment {
            a: Point::new(10 * mm, 10 * mm),
            b: Point::new(0, 10 * mm),
        }),
        width: 100_000,
        filled: false,
        net: NetId(0),
    });
    b.graphics.push(Graphic {
        uuid: "slot_left_arc".into(),
        layer: LayerId::EDGE_CUTS,
        geom: GraphicGeom::Simple(Shape::Arc {
            start: Point::new(0, 10 * mm),
            mid: Point::new(-5 * mm, 5 * mm),
            end: Point::new(0, 0),
        }),
        width: 100_000,
        filled: false,
        net: NetId(0),
    });

    let (bytes, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    let doc = read_pcbdoc_bytes(&bytes).unwrap();
    let regions = drawn_regions(&doc);
    assert_eq!(regions.len(), 1);
    assert!(regions[0].is_board_cutout);

    let pts: Vec<(i64, i64)> = regions[0]
        .outline
        .iter()
        .map(|v| (v.x_nm, v.y_nm))
        .collect();
    assert_eq!(pts.len(), 34, "expected 2 straight + 2x16 arc vertices");

    // Consecutive vertices must be adjacent (no 10 mm zigzag jump across an arc).
    for i in 0..pts.len() {
        let p = pts[i];
        let q = pts[(i + 1) % pts.len()];
        let len_nm = ((q.0 - p.0) as f64).hypot((q.1 - p.1) as f64);
        assert!(
            len_nm > 100_000.0 && len_nm <= (10 * mm) as f64 + 5_000.0,
            "unexpected edge length {len_nm} nm at edge {i}: {p:?} -> {q:?}"
        );
        // Any edge shorter than 9 mm is an arc step (~0.98 mm); a zigzag would be ~10 mm.
        if i != 0 && i != 17 {
            assert!(
                len_nm < 1_500_000.0,
                "arc step {i} too long ({len_nm} nm): {p:?} -> {q:?}"
            );
        }
    }

    // Polygon must be simple (no non-adjacent edge intersections).
    let n = pts.len();
    for i in 0..n {
        let a1 = pts[i];
        let a2 = pts[(i + 1) % n];
        for j in (i + 2)..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            let b1 = pts[j];
            let b2 = pts[(j + 1) % n];
            assert!(
                !segments_intersect_strict(a1, a2, b1, b2),
                "cutout polygon self-intersects at edges {i} and {j}: {a1:?}->{a2:?} vs {b1:?}->{b2:?}"
            );
        }
    }
}

fn make_test_fp(lib_id: &str, reference: &str, value: &str, uuid: &str) -> Footprint {
    Footprint {
        lib_id: lib_id.to_owned(),
        reference: reference.to_owned(),
        value: value.to_owned(),
        pos: Point::ZERO,
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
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
        uuid: uuid.to_owned(),
    }
}

// req: REQ_LIB_190
#[test]
fn req_lib_190_altium_export_polygons_rules_and_classes() {
    use ticad_model::board::{Keepout, NetClass, Zone, ZoneConnection};
    let mm = 1_000_000i64;
    let mut b = Board::default();
    Arc::make_mut(&mut b.nets).push("GND".to_owned());
    Arc::make_mut(&mut b.nets).push("VCC".to_owned());

    let mut fp = make_test_fp("MyLib:SOIC8", "U1", "IC", "fp-u1-uuid");
    fp.component_class = vec!["PowerParts".to_owned()];
    b.footprints.push(fp);

    // Copper zone with pour settings, thermal reliefs, and pre-poured fill.
    let mut f_cu = LayerSet::EMPTY;
    f_cu.insert(LayerId::F_CU);
    let outline = vec![
        Point::new(0, 0),
        Point::new(20 * mm, 0),
        Point::new(20 * mm, 15 * mm),
        Point::new(0, 15 * mm),
    ];
    let fill = vec![
        Point::new(mm, mm),
        Point::new(19 * mm, mm),
        Point::new(19 * mm, 14 * mm),
        Point::new(mm, 14 * mm),
    ];
    b.zones.push(Zone {
        net: NetId(1),
        layers: f_cu,
        name: "GND_POUR".to_owned(),
        priority: 3,
        outline: vec![outline],
        fills: Arc::new(vec![(LayerId::F_CU, fill)]),
        clearance: 300_000,
        min_thickness: 200_000,
        thermal_gap: 400_000,
        thermal_bridge_width: 350_000,
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 2,
        min_island_area: 1.5,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: "zone-gnd-1".to_owned(),
    });

    // Keep-out rule area.
    b.zones.push(Zone {
        net: NetId(0),
        layers: f_cu,
        name: "NO_ROUTE".to_owned(),
        priority: 0,
        outline: vec![vec![
            Point::new(5 * mm, 5 * mm),
            Point::new(10 * mm, 5 * mm),
            Point::new(10 * mm, 10 * mm),
            Point::new(5 * mm, 10 * mm),
        ]],
        fills: Arc::new(Vec::new()),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: Some(Keepout {
            tracks: true,
            vias: true,
            pads: true,
            copperpour: true,
            footprints: false,
            keep_in: None,
            height: None,
            stencil: None,
        }),
        pad_connection: ZoneConnection::None,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "zone-ko-1".to_owned(),
    });

    // Board outline + cutout.
    b.graphics.push(Graphic {
        uuid: "edge-outer".into(),
        layer: LayerId::EDGE_CUTS,
        geom: GraphicGeom::Simple(Shape::Rect {
            a: Point::new(0, 0),
            b: Point::new(40 * mm, 30 * mm),
        }),
        width: 100_000,
        filled: false,
        net: NetId(0),
    });
    b.graphics.push(Graphic {
        uuid: "edge-cutout".into(),
        layer: LayerId::EDGE_CUTS,
        geom: GraphicGeom::Simple(Shape::Rect {
            a: Point::new(30 * mm, 5 * mm),
            b: Point::new(35 * mm, 10 * mm),
        }),
        width: 100_000,
        filled: false,
        net: NetId(0),
    });

    // Net class + board rules + custom rules (including one unsupported rule).
    {
        let rules = Arc::make_mut(&mut b.rules);
        rules.clearance = 200_000;
        rules.track_width = 250_000;
        rules.min_track_width = 150_000;
        rules.via_size = 600_000;
        rules.via_drill = 300_000;
        rules.pad_to_mask = 50_000;
        rules.pad_to_paste = -20_000;
        rules.netclasses_mut().push(NetClass {
            name: "Power".to_owned(),
            clearance: Some(400_000),
            track_width: Some(500_000),
            via_diameter: Some(800_000),
            via_drill: Some(400_000),
            diff_pair_gap: None,
            microvia_diameter: None,
            microvia_drill: None,
            diff_pair_width: None,
            diff_pair_via_gap: None,
            priority: None,
            patterns: Vec::new(),
        });
        rules
            .net_to_class_mut()
            .insert("GND".to_owned(), vec![0]);
    }

    b.custom_rules = r#"
(version 1)
(rule "GND_Clearance"
  (condition "A.NetName == 'GND'")
  (constraint clearance (min 0.35mm)))
(rule "Power_Width"
  (condition "A.NetClass == 'Power'")
  (constraint track_width (min 0.4mm) (opt 0.5mm) (max 1.0mm)))
(rule "Unsupported_Annular"
  (constraint annular_width (min 0.15mm)))
"#
    .to_owned();

    let (bytes, report) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    let doc = read_pcbdoc_bytes(&bytes).unwrap();

    // Polygon exported with net, layer, pour settings, and outline.
    assert_eq!(doc.polygons.len(), 1);
    let poly = &doc.polygons[0];
    assert_eq!(poly.get("LAYER"), Some("TOP"));
    assert_eq!(poly.get("NAME"), Some("GND_POUR"));
    assert_eq!(poly.get("POURINDEX"), Some("0"));
    assert_eq!(poly.get("REMOVEISLANDSBYAREA"), Some("TRUE"));
    let area_thresh: f64 = poly
        .get("AREATHRESHOLD")
        .expect("AREATHRESHOLD must be set")
        .parse()
        .expect("AREATHRESHOLD must be numeric");
    assert!(
        (2.3e11..2.35e11).contains(&area_thresh),
        "1.5 mm² must convert to ~2.325e11 internal units², got {area_thresh}"
    );
    assert!(poly.get("NET").is_some(), "polygon should reference GND net");

    // Regions: 1 poured polygon fill + 1 keepout + 1 board cutout.
    let regions = drawn_regions(&doc);
    let poured: Vec<_> = regions
        .iter()
        .filter(|r| !r.is_board_cutout && !r.is_keepout && r.common.polygon_index == Some(0))
        .collect();
    let keepouts: Vec<_> = regions.iter().filter(|r| r.is_keepout).collect();
    let cutouts: Vec<_> = regions.iter().filter(|r| r.is_board_cutout).collect();
    assert_eq!(poured.len(), 1, "expected 1 poured region linked to polygon 0");
    assert_eq!(keepouts.len(), 1, "expected 1 keepout region");
    assert_eq!(cutouts.len(), 1, "expected 1 board cutout region");

    // Classes: NetClass Power (KIND=0) and ComponentClass PowerParts (KIND=1).
    let net_cls = doc
        .classes
        .iter()
        .find(|c| c.get("KIND") == Some("0") && c.get("NAME") == Some("Power"))
        .expect("Power net class exported");
    assert_eq!(net_cls.get("M0"), Some("GND"));
    let comp_cls = doc
        .classes
        .iter()
        .find(|c| c.get("KIND") == Some("1") && c.get("NAME") == Some("PowerParts"))
        .expect("PowerParts component class exported");
    assert_eq!(comp_cls.get("M0"), Some("U1"));

    // Rules: Clearance, Width, RoutingVias, PlaneConnect, SolderMaskExpansion, PasteMaskExpansion.
    let has_rule_kind = |k: &str| doc.rules.iter().any(|r| r.get("RULEKIND") == Some(k));
    assert!(has_rule_kind("Clearance"));
    assert!(has_rule_kind("Width"));
    assert!(has_rule_kind("RoutingVias"));
    assert!(has_rule_kind("PolygonConnect"));
    assert!(has_rule_kind("PlaneConnect"));
    assert!(has_rule_kind("SolderMaskExpansion"));
    assert!(has_rule_kind("PasteMaskExpansion"));

    let zone_clr = doc
        .rules
        .iter()
        .find(|r| r.get("NAME") == Some("Clearance_Polygon_GND_POUR"))
        .expect("per-zone Clearance rule exported");
    assert_eq!(zone_clr.get("RULEKIND"), Some("Clearance"));
    assert_eq!(
        zone_clr.get("SCOPE1EXPRESSION"),
        Some("InNamedPolygon('GND_POUR')")
    );

    let zone_conn = doc
        .rules
        .iter()
        .find(|r| r.get("NAME") == Some("PolygonConnect_GND_POUR"))
        .expect("per-zone PolygonConnect rule exported");
    assert_eq!(zone_conn.get("RULEKIND"), Some("PolygonConnect"));
    assert_eq!(
        zone_conn.get("SCOPE1EXPRESSION"),
        Some("InNamedPolygon('GND_POUR')")
    );

    let gnd_rule = doc
        .rules
        .iter()
        .find(|r| r.get("NAME") == Some("GND_Clearance"))
        .expect("GND_Clearance rule exported");
    assert_eq!(gnd_rule.get("SCOPE1EXPRESSION"), Some("InNet('GND')"));
    assert_eq!(gnd_rule.get("SCOPE2EXPRESSION"), Some("All"));

    let pwr_rule = doc
        .rules
        .iter()
        .find(|r| r.get("NAME") == Some("Power_Width"))
        .expect("Power_Width rule exported");
    assert_eq!(pwr_rule.get("SCOPE1EXPRESSION"), Some("InNetClass('Power')"));

    // Unsupported rule must be reported in losses.
    assert!(
        report
            .losses
            .iter()
            .any(|l| l.kind.is_dropped() && l.item.contains("Unsupported_Annular")),
        "unsupported rule must be reported in losses: {:?}",
        report.losses
    );

    // Also verify corpus Altium boards with polygons/rules/classes round-trip cleanly.
    let edp_src = altium_corpus_dir().join("edp_adapter/edp_adapter.altium-ascii.PcbDoc");
    let edp_copy = TempFile::new("edp_poly_in.PcbDoc");
    std::fs::copy(&edp_src, edp_copy.path()).unwrap();
    let (edp_board, _) = AltiumImporter
        .import(edp_copy.path(), &ImportOptions::default())
        .unwrap();
    let (edp_bytes, _) = write_pcbdoc_ascii(&edp_board, &ExportOptions::default()).unwrap();
    let edp_doc = read_pcbdoc_bytes(&edp_bytes).unwrap();
    // Zones imported from Altium copper Regions and Fills are static copper, not pours: they
    // go back as Region and Fill records. Every other copper zone is a Polygon.
    let is_static = |z: &ticad_model::board::Zone| {
        edp_board
            .vars
            .user
            .contains_key(&format!("{ALTIUM_REGION_ZONE_PREFIX}{}", z.uuid))
    };
    assert_eq!(
        edp_doc.polygons.len(),
        edp_board
            .zones
            .iter()
            .filter(|z| z.keepout.is_none() && !is_static(z))
            .count(),
        "every poured copper zone in edp_adapter must export as a Polygon"
    );
    let edp_ref = read_pcbdoc_bytes(&std::fs::read(edp_copy.path()).unwrap()).unwrap();
    assert_eq!(
        edp_doc.fills.len(),
        edp_ref.fills.len(),
        "Altium Fills must go back as Fill records"
    );
    // Each Altium Fill comes back with the same shape: same corners after rotation about
    // its centre, on the same layer and component. Internal planes are imported as signal
    // copper (ticad has no negative-plane model), so their fills come back on a MID layer.
    let corners = |f: &ticad_interop::import::altium::AltiumFill| -> Vec<(i64, i64)> {
        let (cx, cy) = ((f.x1_nm + f.x2_nm) as f64 / 2.0, (f.y1_nm + f.y2_nm) as f64 / 2.0);
        let (s, c) = f.rotation_deg.to_radians().sin_cos();
        let mut pts: Vec<(i64, i64)> = [(f.x1_nm, f.y1_nm), (f.x2_nm, f.y1_nm), (f.x2_nm, f.y2_nm), (f.x1_nm, f.y2_nm)]
            .iter()
            .map(|&(x, y)| {
                let (dx, dy) = (x as f64 - cx, y as f64 - cy);
                ((cx + dx * c - dy * s).round() as i64, (cy + dx * s + dy * c).round() as i64)
            })
            .collect();
        pts.sort_unstable();
        pts
    };
    for (i, want) in edp_ref.fills.iter().enumerate() {
        let want_pts = corners(want);
        let found = edp_doc.fills.iter().any(|got| {
            (got.common.layer == want.common.layer
                || (want.common.layer.contains("PLANE") && got.common.layer.starts_with("MID")))
                && got.common.component_index.is_some() == want.common.component_index.is_some()
                && corners(got)
                    .iter()
                    .zip(&want_pts)
                    .all(|(g, w)| (g.0 - w.0).abs() <= 20 && (g.1 - w.1).abs() <= 20)
        });
        assert!(found, "edp_adapter fill[{i}] ({want_pts:?}) not written back");
    }
    assert_eq!(
        drawn_regions(&edp_doc)
            .iter()
            .filter(|r| r.common.polygon_index.is_none() && !r.is_keepout && !r.is_board_cutout)
            .count(),
        drawn_regions(&edp_ref)
            .iter()
            .filter(|r| r.common.polygon_index.is_none() && !r.is_keepout && !r.is_board_cutout)
            .count(),
        "free Altium Regions must go back as Region records"
    );

    // Every exported rule in edp_adapter round-trip must have a unique NAME
    // and no duplicate PRIORITY within the same RULEKIND.
    let mut seen_names = std::collections::HashSet::new();
    let mut seen_kind_prio = std::collections::HashSet::new();
    for r in &edp_doc.rules {
        let name = r.get("NAME").expect("rule must have NAME");
        assert!(
            seen_names.insert(name.to_ascii_lowercase()),
            "duplicate rule NAME in edp_adapter export: {name}"
        );
        if let (Some(kind), Some(prio)) = (r.get("RULEKIND"), r.get("PRIORITY")) {
            assert!(
                seen_kind_prio.insert((kind.to_owned(), prio.to_owned())),
                "duplicate PRIORITY={prio} for RULEKIND={kind} (rule {name})"
            );
        }
    }
}

#[test]
fn altium_export_pour_settings_priority_hatch_and_rule_uniqueness() {
    use ticad_model::board::{Keepout, Zone, ZoneConnection};
    use ticad_model::defaults::{ZoneFillMode, ZoneFillStyle};
    let mm = 1_000_000i64;
    let mut b = Board::default();
    Arc::make_mut(&mut b.nets).push("GND".to_owned());

    let mut f_cu = LayerSet::EMPTY;
    f_cu.insert(LayerId::F_CU);
    let rect = vec![
        Point::new(0, 0),
        Point::new(10 * mm, 0),
        Point::new(10 * mm, 10 * mm),
        Point::new(0, 10 * mm),
    ];

    // Low-priority unnamed zone (priority 0) with ThtThermal.
    b.zones.push(Zone {
        net: NetId(1),
        layers: f_cu,
        name: String::new(),
        priority: 0,
        outline: vec![rect.clone()],
        fills: Arc::new(Vec::new()),
        clearance: 300_000,
        min_thickness: 200_000,
        thermal_gap: 250_000,
        thermal_bridge_width: 300_000,
        keepout: None,
        pad_connection: ZoneConnection::ThtThermal,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "unnamed-low-prio".to_owned(),
    });

    // High-priority named hatched zone (priority 3).
    b.zones.push(Zone {
        net: NetId(1),
        layers: f_cu,
        name: "HI_HATCH".to_owned(),
        priority: 3,
        outline: vec![rect.clone()],
        fills: Arc::new(Vec::new()),
        clearance: 400_000,
        min_thickness: 200_000,
        thermal_gap: 250_000,
        thermal_bridge_width: 300_000,
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "named-hi-prio".to_owned(),
    });
    b.zone_fill_styles.insert(
        "named-hi-prio".to_owned(),
        ZoneFillStyle {
            fill_mode: ZoneFillMode::Hatch,
            hatch_width: 200_000,
            hatch_gap: 300_000,
            hatch_orientation: 45_000_000,
            ..Default::default()
        },
    );

    // Empty keep-out (all flags false) -> must be reported in losses.
    b.zones.push(Zone {
        net: NetId(0),
        layers: f_cu,
        name: "EMPTY_KO".to_owned(),
        priority: 0,
        outline: vec![rect],
        fills: Arc::new(Vec::new()),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: Some(Keepout::default()),
        pad_connection: ZoneConnection::None,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "zone-empty-ko".to_owned(),
    });

    // Verbatim rule occupying Clearance PRIORITY=1.
    b.vars.user.insert(
        "altium:untranslated_rule.0".to_owned(),
        "|RECORD=Rule|RULEKIND=Clearance|NAME=VerbatimClr|PRIORITY=1|ENABLED=TRUE|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|GAP=10mil".to_owned(),
    );

    let (bytes, report) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    let doc = read_pcbdoc_bytes(&bytes).unwrap();

    // High-priority zone pours first (POURINDEX=0), low-priority unnamed zone pours second (POURINDEX=1).
    assert_eq!(doc.polygons.len(), 2);
    let hi_poly = doc
        .polygons
        .iter()
        .find(|p| p.get("NAME") == Some("HI_HATCH"))
        .expect("HI_HATCH polygon");
    let lo_poly = doc
        .polygons
        .iter()
        .find(|p| p.get("NAME") != Some("HI_HATCH"))
        .expect("unnamed polygon");
    assert_eq!(hi_poly.get("POURINDEX"), Some("0"));
    assert_eq!(lo_poly.get("POURINDEX"), Some("1"));

    // Unnamed zone got a generated NAME and matching Clearance + PolygonConnect rules.
    let gen_name = lo_poly.get("NAME").expect("unnamed polygon must get generated NAME");
    assert!(!gen_name.is_empty());
    let expected_scope = format!("InNamedPolygon('{gen_name}')");
    assert!(
        doc.rules
            .iter()
            .any(|r| r.get("RULEKIND") == Some("Clearance")
                && r.get("SCOPE1EXPRESSION") == Some(expected_scope.as_str())),
        "unnamed zone must get a polygon-scoped Clearance rule"
    );
    assert!(
        doc.rules
            .iter()
            .any(|r| r.get("RULEKIND") == Some("PolygonConnect")
                && r.get("SCOPE1EXPRESSION") == Some(expected_scope.as_str())),
        "unnamed zone must get a polygon-scoped PolygonConnect rule"
    );

    // Hatched GRIDSIZE = hatch_gap + hatch_width = 500,000 nm (19.685mil), not 300,000 nm.
    let grid = hi_poly.get("GRIDSIZE").expect("GRIDSIZE");
    assert_ne!(grid, "11.811mil", "GRIDSIZE must be pitch (gap+width), not gap alone");
    assert_eq!(grid, "19.685mil");

    // ThtThermal approx and empty keep-out drop are reported.
    assert!(
        report
            .losses
            .iter()
            .any(|l| !l.kind.is_dropped() && l.item.contains("unnamed-low-prio")),
        "ThtThermal must be reported as approx: {:?}",
        report.losses
    );
    assert!(
        report
            .losses
            .iter()
            .any(|l| l.kind.is_dropped() && l.item.contains("zone-empty-ko")),
        "empty keep-out must be reported as dropped: {:?}",
        report.losses
    );

    // Generated Clearance rules must skip PRIORITY=1 (taken by VerbatimClr) and start at 2.
    let clr_prios: Vec<usize> = doc
        .rules
        .iter()
        .filter(|r| r.get("RULEKIND") == Some("Clearance"))
        .filter_map(|r| r.get("PRIORITY").and_then(|p| p.parse::<usize>().ok()))
        .collect();
    let unique_clr_prios: std::collections::HashSet<usize> = clr_prios.iter().copied().collect();
    assert_eq!(clr_prios.len(), unique_clr_prios.len(), "Clearance priorities must not clash: {clr_prios:?}");
}

// req: REQ_LIB_191
#[test]
fn req_lib_191_altium_identities_written_back() {
    let base = altium_corpus_dir();
    let src = base.join("edp_adapter/edp_adapter.altium-ascii.PcbDoc");
    let copy = TempFile::new("edp_ident_in.PcbDoc");
    std::fs::copy(&src, copy.path()).expect("copy edp_adapter");

    let (mut board, _) = AltiumImporter
        .import(copy.path(), &ImportOptions::default())
        .expect("import edp_adapter");

    // Add a synthetic imported component WITHOUT UNIQUEID to verify we never invent one.
    let no_id_fp = make_test_fp("altium:RESC1005N", "R999", "", "imported-no-uid");
    board.footprints.push(no_id_fp);

    let (bytes, _) = write_pcbdoc_ascii(&board, &ExportOptions::default()).unwrap();
    let doc = read_pcbdoc_bytes(&bytes).unwrap();

    // Every imported component keeps its UNIQUEID and SOURCE* fields unchanged.
    for (fp, comp) in board.footprints.iter().zip(doc.components.iter()) {
        let expected_uid = fp
            .fields
            .iter()
            .find(|f| f.name == "altium:UNIQUEID")
            .map(|f| f.text.as_str());
        assert_eq!(
            comp.get("UNIQUEID"),
            expected_uid,
            "component {} UNIQUEID mismatch (must never be invented for imported component)",
            fp.reference
        );
        for f in &fp.fields {
            if let Some(key) = f.name.strip_prefix("altium:")
                && (key == "UNIQUEID" || key.starts_with("SOURCE"))
            {
                assert_eq!(
                    comp.get(key),
                    Some(f.text.as_str()),
                    "component {} missing or altered {key}",
                    fp.reference
                );
            }
        }
    }

    // Untranslated rule records in board.vars.user are written back verbatim.
    let expected_untranslated = board
        .vars
        .user
        .keys()
        .filter(|k| k.starts_with("altium:untranslated_rule."))
        .count();
    assert!(
        expected_untranslated > 0,
        "edp_adapter should have untranslated rules to verify verbatim write-back"
    );
    for (k, v) in &board.vars.user {
        if k.starts_with("altium:untranslated_rule.") {
            let name = v
                .split('|')
                .find_map(|part| part.strip_prefix("NAME="))
                .expect("untranslated rule has NAME");
            assert!(
                doc.rules.iter().any(|r| r.get("NAME") == Some(name)),
                "untranslated rule {name} not written back"
            );
        }
    }
}

#[test]
fn altium_export_without_identities_uses_stable_ids() {
    let mut b = Board::default();
    let fp1 = make_test_fp("Resistor_SMD:R_0603", "R1", "10k", "native-uuid-r1");
    b.footprints.push(fp1);

    let (bytes1, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    let (bytes2, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    assert_eq!(bytes1, bytes2, "two exports of native board must be identical");

    let doc1 = read_pcbdoc_bytes(&bytes1).unwrap();
    let uid1 = doc1.components[0]
        .get("UNIQUEID")
        .expect("native component should get a generated UNIQUEID")
        .to_owned();
    assert!(!uid1.is_empty());

    // Changing ticad UUID changes the generated stable UNIQUEID.
    b.footprints[0].uuid = "native-uuid-r1-different".to_owned();
    let (bytes3, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    let doc3 = read_pcbdoc_bytes(&bytes3).unwrap();
    let uid3 = doc3.components[0]
        .get("UNIQUEID")
        .expect("native component should get a generated UNIQUEID");
    assert_ne!(uid1.as_str(), uid3);
}

/// Filled graphics go out as the Altium primitive that keeps their shape: a rotated
/// rectangle as a Fill with ROTATION, a circle as a Region of four arc edges, any other
/// polygon as a Region. Via size and hole rules with one scope merge into one RoutingVias.
#[test]
fn altium_export_filled_shapes_and_merged_rules() {
    let mut b = Board::default();
    let filled = |geom: GraphicGeom, uuid: &str| Graphic {
        geom,
        layer: LayerId::F_SILKS,
        width: 0,
        filled: true,
        net: NetId(0),
        uuid: uuid.to_owned(),
    };
    // A 4 mm x 2 mm rectangle rotated 30 degrees about (10, 10) mm.
    let (s, c) = 30f64.to_radians().sin_cos();
    let rot = |x: f64, y: f64| {
        // Board Y is down; Altium rotation is counter-clockwise with Y up.
        Point::new(
            (10e6 + x * c + y * s).round() as i64,
            (10e6 - x * s + y * c).round() as i64,
        )
    };
    let rect: Vec<Point> = [(-2e6, -1e6), (2e6, -1e6), (2e6, 1e6), (-2e6, 1e6)]
        .iter()
        .map(|&(x, y)| rot(x, y))
        .collect();
    b.graphics.push(filled(GraphicGeom::Poly(rect), "rot_rect"));
    b.graphics.push(filled(
        GraphicGeom::Simple(Shape::Circle { center: Point::new(20_000_000, 10_000_000), radius: 1_500_000 }),
        "disc",
    ));
    b.graphics.push(filled(
        GraphicGeom::Poly(vec![
            Point::new(30_000_000, 10_000_000),
            Point::new(33_000_000, 10_000_000),
            Point::new(31_000_000, 12_000_000),
        ]),
        "tri",
    ));
    b.custom_rules = r#"
(version 1)
(rule "PowerVias"
  (condition "A.NetClass == 'Power'")
  (constraint via_diameter (min 0.6mm) (opt 0.8mm) (max 1.0mm))
  (constraint hole_size (min 0.3mm) (opt 0.4mm) (max 0.5mm)))
"#
    .to_owned();

    let (bytes, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    let doc = read_pcbdoc_bytes(&bytes).unwrap();

    // Rotated rectangle: one Fill, 4 mm x 2 mm unrotated, ROTATION 30 (or the equivalent 210).
    assert_eq!(doc.fills.len(), 1, "rotated rectangle must be one Fill");
    let f = &doc.fills[0];
    let (w, h) = ((f.x2_nm - f.x1_nm).abs(), (f.y2_nm - f.y1_nm).abs());
    let rot = f.rotation_deg.rem_euclid(180.0);
    assert!(
        ((w - 4_000_000).abs() <= 10 && (h - 2_000_000).abs() <= 10 && (rot - 30.0).abs() < 1e-4)
            || ((w - 2_000_000).abs() <= 10 && (h - 4_000_000).abs() <= 10 && (rot - 120.0).abs() < 1e-4),
        "fill {w}x{h} rotated {}",
        f.rotation_deg
    );

    // Circle: a Region of four quarter arcs on the circle.
    let regions = drawn_regions(&doc);
    assert_eq!(regions.len(), 2, "circle and triangle regions");
    let disc = regions
        .iter()
        .find(|r| r.arcs.iter().any(Option::is_some))
        .expect("circle region with arc edges");
    assert_eq!(disc.outline.len(), 4);
    assert!(disc.arcs.iter().all(|a| a.is_some_and(|a| a.radius_nm == 1_500_000)));
    let sweep: f64 = disc
        .arcs
        .iter()
        .flatten()
        .map(|a| (a.end_deg - a.start_deg).rem_euclid(360.0))
        .sum();
    assert!((sweep - 360.0).abs() < 1e-6, "arcs must cover the circle, got {sweep}");
    let tri = regions.iter().find(|r| r.arcs.iter().all(Option::is_none)).expect("triangle");
    assert_eq!(tri.outline.len(), 3);

    // Via diameter + hole size with one condition: a single RoutingVias rule.
    let vias: Vec<_> = doc.rules.iter().filter(|r| r.get("NAME") == Some("PowerVias")).collect();
    assert_eq!(vias.len(), 1, "one merged rule");
    assert_eq!(vias[0].get("RULEKIND"), Some("RoutingVias"));
    assert_eq!(vias[0].get("SCOPE1EXPRESSION"), Some("InNetClass('Power')"));
    for key in ["MINWIDTH", "WIDTH", "MAXWIDTH", "MINHOLEWIDTH", "HOLEWIDTH", "MAXHOLEWIDTH"] {
        assert!(vias[0].get(key).is_some(), "RoutingVias {key}");
    }
}

#[test]
fn altium_export_dimensions_reference_their_tracks() {
    use ticad_model::annot::{DimKind, Dimension};
    let mm = |v: f64| (v * 1e6).round() as i64;
    let pt = |x: f64, y: f64| Point::new(mm(x), mm(y));
    let mut b = Board::default();
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Segment { a: pt(10.0, 10.0), b: pt(30.0, 10.0) }),
        layer: LayerId::F_SILKS,
        width: 100_000,
        filled: false,
        net: NetId(0),
        uuid: "measured".into(),
    });
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Segment { a: pt(10.0, 30.0), b: pt(30.0, 40.0) }),
        layer: LayerId::F_SILKS,
        width: 100_000,
        filled: false,
        net: NetId(0),
        uuid: "diagonal".into(),
    });
    let dim = |uuid: &str, kind, last: [Point; 2], height: f64| Dimension {
        uuid: uuid.into(),
        kind,
        layer: LayerId::F_SILKS,
        last,
        height: mm(height),
        ..Default::default()
    };
    // Board Y is down: a negative height puts a horizontal dimension line above the points.
    b.dimensions.push(dim("above", DimKind::Horizontal, [pt(10.0, 10.0), pt(30.0, 10.0)], -5.0));
    b.dimensions.push(dim("below", DimKind::Horizontal, [pt(10.0, 10.0), pt(30.0, 10.0)], 5.0));
    b.dimensions.push(dim("aligned", DimKind::Aligned, [pt(30.0, 10.0), pt(10.0, 10.0)], 3.0));
    b.dimensions.push(dim("horiz", DimKind::Horizontal, [pt(10.0, 30.0), pt(30.0, 40.0)], -4.0));
    b.dimensions.push(dim("vert", DimKind::Vertical, [pt(30.0, 40.0), pt(10.0, 30.0)], 6.0));
    // Nothing at these points: Altium would draw the dimension wrongly, so it is dropped.
    b.dimensions.push(dim("loose", DimKind::Aligned, [pt(10.0, 20.0), pt(30.0, 25.0)], 2.0));

    let (bytes, report) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    let doc = read_pcbdoc_bytes(&bytes).unwrap();
    assert_eq!(doc.dimensions.len(), 5, "attached dimensions are written");
    assert!(
        report.losses.iter().any(|l| l.item == "dimension:loose" && l.kind.is_dropped()),
        "an unattached dimension must be reported: {:?}",
        report.losses
    );
    // Altium keeps the dimension line on the right of ANGLE (Altium Y is up).
    let angles: Vec<f64> =
        doc.dimensions.iter().map(|d| d.get("ANGLE").unwrap().trim().parse().unwrap()).collect();
    assert_eq!(angles[0], 180.0, "line above the points");
    assert_eq!(angles[1], 0.0, "line below the points");
    for (d, prim) in doc.dimensions.iter().zip(["0", "0", "0", "1", "1"]) {
        for i in 0..2 {
            assert_eq!(d.get(&format!("REFERENCE{i}OBJECTSTRING")), Some("Track"));
            assert_eq!(d.get(&format!("REFERENCE{i}PRIM")), Some(prim));
        }
        assert_eq!(d.get("DIMENSIONLAYER"), Some("TOPOVERLAY"));
    }

    // Reading the file back gives the same drawing. The importer re-bases coordinates, so
    // points are compared relative to the first measured track's start.
    let file = TempFile::new("dims.PcbDoc");
    std::fs::write(file.path(), &bytes).unwrap();
    let (back, _) = AltiumImporter.import(file.path(), &ImportOptions::default()).unwrap();
    let origin = |b: &Board| {
        b.graphics
            .iter()
            .find_map(|g| match g.geom {
                GraphicGeom::Simple(Shape::Segment { a, b }) if a.y == b.y => Some(if a.x < b.x { a } else { b }),
                _ => None,
            })
            .unwrap()
    };
    // Measured points and dimension-line ends, as ticad draws them.
    let drawn = |d: &Dimension, o: Point| {
        let [p, q] = d.last;
        let (p2, q2) = match d.kind {
            DimKind::Horizontal => (Point::new(p.x, p.y + d.height), Point::new(q.x, p.y + d.height)),
            DimKind::Vertical => (Point::new(p.x + d.height, p.y), Point::new(p.x + d.height, q.y)),
            _ => {
                let (dx, dy) = ((q.x - p.x) as f64, (q.y - p.y) as f64);
                let len = dx.hypot(dy);
                let h = d.height as f64;
                let off = Point::new((-dy / len * h).round() as i64, (dx / len * h).round() as i64);
                (p + off, q + off)
            }
        };
        [p, q, p2, q2].map(|v| (v.x - o.x, v.y - o.y))
    };
    let (o_in, o_back) = (origin(&b), origin(&back));
    assert_eq!(back.dimensions.len(), 5);
    for (want, got) in b.dimensions.iter().zip(back.dimensions.iter()) {
        assert_eq!(got.layer, want.layer, "{}", want.uuid);
        for (w, g) in drawn(want, o_in).into_iter().zip(drawn(got, o_back)) {
            assert!(
                (w.0 - g.0).abs() <= 2 && (w.1 - g.1).abs() <= 2,
                "{}: {w:?} vs {g:?} ({:?} -> {:?})",
                want.uuid,
                want.kind,
                got.kind
            );
        }
    }
    // Points that are not level keep their projection kind.
    let kinds: Vec<_> = back.dimensions.iter().skip(3).map(|d| d.kind).collect();
    assert_eq!(kinds, [DimKind::Horizontal, DimKind::Vertical]);
}

#[test]
fn altium_export_pour_fragments_have_real_holes() {
    use ticad_interop::import::altium::records::parse_ascii_coord_to_nm;
    use ticad_model::board::{Zone, ZoneConnection};
    let mm = 1_000_000i64;
    let mut b = Board::default();
    Arc::make_mut(&mut b.nets).push("GND".to_owned());
    let mut f_cu = LayerSet::EMPTY;
    f_cu.insert(LayerId::F_CU);
    let sq = |x0: i64, y0: i64, x1: i64, y1: i64| {
        vec![Point::new(x0, y0), Point::new(x1, y0), Point::new(x1, y1), Point::new(x0, y1)]
    };
    // A 20 x 15 mm fill with a 4 x 4 mm hole, in KiCad's fractured form: the hole is joined
    // to the outline by a zero-width cut, so the cut's two ends repeat vertices.
    let fractured = vec![
        Point::new(0, 0),
        Point::new(8 * mm, 0),
        Point::new(8 * mm, 5 * mm),
        Point::new(8 * mm, 9 * mm),
        Point::new(12 * mm, 9 * mm),
        Point::new(12 * mm, 5 * mm),
        Point::new(8 * mm, 5 * mm),
        Point::new(8 * mm, 0),
        Point::new(20 * mm, 0),
        Point::new(20 * mm, 15 * mm),
        Point::new(0, 15 * mm),
    ];
    b.zones.push(Zone {
        net: NetId(1),
        layers: f_cu,
        name: "GND_POUR".to_owned(),
        priority: 0,
        outline: vec![sq(0, 0, 20 * mm, 15 * mm)],
        fills: Arc::new(vec![(LayerId::F_CU, fractured)]),
        clearance: 300_000,
        min_thickness: 200_000,
        thermal_gap: 400_000,
        thermal_bridge_width: 350_000,
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 0,
        min_island_area: 0.0,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: "zone-gnd".to_owned(),
    });

    let (bytes, report) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    assert!(report.losses.iter().all(|l| !l.item.starts_with("zone:")), "{:?}", report.losses);
    let doc = read_pcbdoc_bytes(&bytes).unwrap();
    let frags: Vec<_> = drawn_regions(&doc)
        .into_iter()
        .filter(|r| r.properties.iter().any(|(k, _)| k == "POLYGON"))
        .collect();
    assert_eq!(frags.len(), 1, "one pour fragment");
    let r = frags[0];
    let get = |k: &str| r.properties.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
    // The cut is gone: no vertex repeats (a collinear one may remain where it met the outline).
    let mut seen = std::collections::HashSet::new();
    assert!(r.outline.iter().all(|v| seen.insert((v.x_nm, v.y_nm))), "outline {:?}", r.outline);
    assert!(r.outline.len() <= 5, "outline without the cut: {:?}", r.outline);
    assert_eq!(get("HOLECOUNT"), Some("1"));
    assert_eq!(get("HOLE0VERTEXCOUNT"), Some("4"));
    // The hole spans 8..12 mm from the outline's left edge (Altium internal units).
    let xs: Vec<i64> = (0..4).map(|i| parse_ascii_coord_to_nm(get(&format!("H0VX{i}")).unwrap()).unwrap()).collect();
    let ox = r.outline.iter().map(|v| v.x_nm).min().unwrap();
    let (hx0, hx1) = (*xs.iter().min().unwrap() - ox, *xs.iter().max().unwrap() - ox);
    assert!((hx0 - 8 * mm).abs() <= 3 && (hx1 - 12 * mm).abs() <= 3, "hole x {hx0}..{hx1}");
}

/// Altium keep-out arcs on copper come back as keep-out arcs, not copper and not Regions.
#[test]
fn altium_export_keepout_arcs_round_trip() {
    let name = "issue24847";
    let src = altium_corpus_dir().join(name).join(format!("{name}.altium-ascii.PcbDoc"));
    let original = read_pcbdoc_bytes(&std::fs::read(&src).unwrap()).unwrap();
    let keepout_arcs = |doc: &ticad_interop::import::altium::AltiumBoardDoc| {
        doc.arcs
            .iter()
            .filter(|a| a.common.flags & 0x0200 != 0)
            .map(|a| {
                let r = a.properties.iter().find(|(k, _)| k == "KEEPOUTRESTRICTIONS");
                (
                    a.common.layer.clone(),
                    a.common.component_index,
                    a.radius_nm,
                    a.width_nm,
                    r.map(|(_, v)| v.clone()),
                )
            })
            .collect::<std::collections::BTreeSet<_>>()
    };
    let want = keepout_arcs(&original);
    assert_eq!(want.len(), 2, "issue24847 has two keep-out rings");

    let copy = TempFile::new("keepout_arcs_in.PcbDoc");
    std::fs::copy(&src, copy.path()).unwrap();
    let (mut board, _) = AltiumImporter.import(copy.path(), &ImportOptions::default()).unwrap();
    let (bytes, report) = write_pcbdoc_ascii(&board, &ExportOptions::default()).unwrap();
    let doc = read_pcbdoc_bytes(&bytes).unwrap();
    assert_eq!(keepout_arcs(&doc), want);
    assert_eq!(doc.arcs.len(), original.arcs.len());
    assert!(
        !doc.regions.iter().any(|r| r.is_keepout && r.common.layer == "TOP"),
        "keep-out arcs must not also be written as keep-out Regions"
    );
    assert!(
        report.losses.iter().all(|l| !l.item.starts_with("footprint_zone:")),
        "{:?}",
        report.losses
    );

    // Changed keep-out flags change the restrictions; a changed shape can no longer be the arc.
    let fp = board.footprints.iter_mut().find(|f| f.reference == "Z1").unwrap();
    fp.zones[0].keepout.as_mut().unwrap().vias = false;
    let (bytes, _) = write_pcbdoc_ascii(&board, &ExportOptions::default()).unwrap();
    let r: Vec<_> = keepout_arcs(&read_pcbdoc_bytes(&bytes).unwrap()).into_iter().map(|k| k.4).collect();
    assert!(r.contains(&Some("30".to_owned())) && r.contains(&Some("31".to_owned())), "{r:?}");
    let fp = board.footprints.iter_mut().find(|f| f.reference == "Z1").unwrap();
    for p in &mut fp.zones[0].outline[0] {
        p.x += 100_000;
    }
    let (bytes, report) = write_pcbdoc_ascii(&board, &ExportOptions::default()).unwrap();
    assert_eq!(keepout_arcs(&read_pcbdoc_bytes(&bytes).unwrap()).len(), 1);
    assert!(report.losses.iter().any(|l| l.item.starts_with("footprint_zone:")));
}

/// Altium keeps pours a clearance away from keep-outs; ticad fills up to them. The exported
/// pour fragment is cut back so Altium's DRC finds no pour-to-keep-out collision.
#[test]
fn altium_export_pour_fragments_clear_keepouts() {
    use ticad_interop::import::altium::records::parse_ascii_coord_to_nm;
    use ticad_model::board::{Keepout, Zone, ZoneConnection};
    let mm = 1_000_000i64;
    let mut b = Board::default();
    Arc::make_mut(&mut b.nets).push("GND".to_owned());
    Arc::make_mut(&mut b.rules).clearance = 200_000;
    let sq = |x0: i64, y0: i64, x1: i64, y1: i64| {
        vec![Point::new(x0, y0), Point::new(x1, y0), Point::new(x1, y1), Point::new(x0, y1)]
    };
    let zone = |uuid: &str, outline: Vec<Point>, keepout: Option<Keepout>, fills: Vec<(LayerId, Vec<Point>)>| Zone {
        net: if keepout.is_some() { NetId(0) } else { NetId(1) },
        layers: LayerSet::single(LayerId::F_CU),
        name: String::new(),
        priority: 0,
        outline: vec![outline],
        fills: Arc::new(fills),
        clearance: 300_000,
        min_thickness: 200_000,
        thermal_gap: 400_000,
        thermal_bridge_width: 350_000,
        keepout,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 0,
        min_island_area: 0.0,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: uuid.to_owned(),
    };
    // The fill runs right up to a 2 x 2 mm keep-out (ticad's rule-area semantics).
    let fill = vec![(LayerId::F_CU, sq(0, 0, 20 * mm, 15 * mm))];
    b.zones.push(zone("pour", sq(0, 0, 20 * mm, 15 * mm), None, fill));
    let ko = Keepout { tracks: true, vias: true, pads: true, copperpour: true, ..Default::default() };
    b.zones.push(zone("ko", sq(9 * mm, 6 * mm, 11 * mm, 8 * mm), Some(ko), Vec::new()));

    let (bytes, report) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    assert!(
        report.losses.iter().any(|l| l.item == "zone:pour" && l.reason.contains("keep-outs")),
        "the cut is reported: {:?}",
        report.losses
    );
    let doc = read_pcbdoc_bytes(&bytes).unwrap();
    let frags: Vec<_> = drawn_regions(&doc)
        .into_iter()
        .filter(|r| r.properties.iter().any(|(k, _)| k == "POLYGON"))
        .collect();
    assert_eq!(frags.len(), 1);
    let r = frags[0];
    let get = |k: &str| r.properties.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
    assert_eq!(get("HOLECOUNT"), Some("1"));
    let n: usize = get("HOLE0VERTEXCOUNT").unwrap().parse().unwrap();
    let xs: Vec<i64> =
        (0..n).map(|i| parse_ascii_coord_to_nm(get(&format!("H0VX{i}")).unwrap()).unwrap()).collect();
    let ox = r.outline.iter().map(|v| v.x_nm).min().unwrap();
    let (hx0, hx1) = (*xs.iter().min().unwrap() - ox, *xs.iter().max().unwrap() - ox);
    // The keep-out spans 9..11 mm; the pour stays the zone clearance (0.3 mm) away, plus a
    // few micrometres so that chords of the rounded corners are not closer.
    assert!(
        (8_690_000..8_700_000).contains(&hx0) && (11_300_001..11_310_000).contains(&hx1),
        "hole x {hx0}..{hx1}"
    );

    // A track on Altium's keep-out layer (ticad's Margin) is a keep-out too: across the pour,
    // it splits the pour in two.
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Segment { a: Point::new(-mm, 12 * mm), b: Point::new(21 * mm, 12 * mm) }),
        layer: LayerId::MARGIN,
        width: 200_000,
        filled: false,
        net: NetId(0),
        uuid: "edge-keepout".into(),
    });
    let (bytes, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    let doc = read_pcbdoc_bytes(&bytes).unwrap();
    let frags = drawn_regions(&doc).into_iter().filter(|r| r.properties.iter().any(|(k, _)| k == "POLYGON")).count();
    assert_eq!(frags, 2, "the keep-out-layer track splits the pour");
    let track = doc.tracks.iter().find(|t| t.common.layer == "KEEPOUT").expect("keep-out layer track");
    assert!(track.properties.iter().any(|(k, v)| k == "KEEPOUT" && v == "TRUE"));

    // The clearance is what the rules give the pour, like Altium's InPoly clearance rules.
    b.graphics.clear();
    b.custom_rules = "(version 1)\n(rule \"poly\" (condition \"A.Type == 'Zone'\") (constraint clearance (min 0.5mm)))".into();
    let (bytes, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    let doc = read_pcbdoc_bytes(&bytes).unwrap();
    let r = drawn_regions(&doc).into_iter().find(|r| r.properties.iter().any(|(k, _)| k == "POLYGON")).unwrap();
    let get = |k: &str| r.properties.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
    let n: usize = get("HOLE0VERTEXCOUNT").unwrap().parse().unwrap();
    let ox = r.outline.iter().map(|v| v.x_nm).min().unwrap();
    let hx0 = (0..n).map(|i| parse_ascii_coord_to_nm(get(&format!("H0VX{i}")).unwrap()).unwrap()).min().unwrap() - ox;
    assert!((8_490_000..8_500_000).contains(&hx0), "hole from x {hx0}");
}

fn layer_def(id: LayerId, kind: &str) -> LayerDef {
    LayerDef { id, kind: kind.into(), user_name: None, function: None }
}

/// Copper layers In18.Cu..In30.Cu have ids past ticad's user-layer start; they are still Mid
/// layers, and do not take mechanical layer numbers from the user layers.
#[test]
fn altium_export_deep_inner_layers_stay_mid_layers() {
    let mm = 1_000_000i64;
    let mut b = Board::new();
    b.layers.push(layer_def(LayerId::F_CU, "signal"));
    for n in 1..=20 {
        b.layers.push(layer_def(LayerId::inner(n), "signal"));
    }
    b.layers.push(layer_def(LayerId::B_CU, "signal"));
    b.layers.push(layer_def(LayerId::user(1), "user"));
    for (i, layer) in [LayerId::inner(18), LayerId::inner(20)].into_iter().enumerate() {
        b.tracks.push(Track {
            geom: TrackGeom::Segment { a: Point::new(0, i as i64 * mm), b: Point::new(5 * mm, i as i64 * mm) },
            width: 200_000,
            layer,
            net: NetId(0),
            locked: false,
            uuid: format!("deep-{i}"),
        });
    }
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Segment { a: Point::new(0, 5 * mm), b: Point::new(5 * mm, 5 * mm) }),
        layer: LayerId::user(1),
        width: 100_000,
        filled: false,
        net: NetId(0),
        uuid: "user-line".into(),
    });
    let (bytes, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    let doc = read_pcbdoc_bytes(&bytes).unwrap();
    let mut layers: Vec<&str> = doc.tracks.iter().map(|t| t.common.layer.as_str()).collect();
    layers.sort_unstable();
    assert_eq!(layers, ["MECHANICAL8", "MID18", "MID20"]);
}

/// The closing vertex of the board outline repeats the first vertex's position only: with the
/// first vertex's arc data, Altium draws that arc edge twice.
#[test]
fn altium_export_outline_closing_vertex_is_plain() {
    let mm = 1_000_000i64;
    let mut b = Board::new();
    b.layers.push(layer_def(LayerId::EDGE_CUTS, "user"));
    // A circle drawn as two half arcs: every edge is an arc, so the first vertex is one.
    for (uuid, start, mid, end) in [
        ("upper", Point::new(10 * mm, 0), Point::new(0, -10 * mm), Point::new(-10 * mm, 0)),
        ("lower", Point::new(-10 * mm, 0), Point::new(0, 10 * mm), Point::new(10 * mm, 0)),
    ] {
        b.graphics.push(Graphic {
            geom: GraphicGeom::Simple(Shape::Arc { start, mid, end }),
            layer: LayerId::EDGE_CUTS,
            width: 100_000,
            filled: false,
            net: NetId(0),
            uuid: uuid.into(),
        });
    }
    let (bytes, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    let props = first_board_line_props(&bytes);
    let get = |k: &str| props.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
    let kinds: Vec<&str> = (0..).map_while(|i| get(&format!("KIND{i}"))).collect();
    assert_eq!(kinds, ["1", "1", "0"], "two arc edges, then the closing vertex");
    let r2 = get("R2").map(|v| ticad_interop::import::altium::records::parse_ascii_coord_to_nm(v).unwrap());
    assert_eq!(r2, Some(0), "no arc data on the closing vertex");
    assert_eq!((get("VX2"), get("VY2")), (get("VX0"), get("VY0")));
}

/// A zone imported from an Altium Fill goes back as a Fill only while it is on one copper
/// layer; on several it is a Region per layer, not a Fill on the first.
#[test]
fn altium_export_fill_zone_on_two_layers_is_regions() {
    use ticad_interop::import::altium::ALTIUM_FILL_ZONE_MARK;
    use ticad_model::board::{Zone, ZoneConnection};
    let mm = 1_000_000i64;
    let mut b = Board::new();
    b.layers.push(layer_def(LayerId::F_CU, "signal"));
    b.layers.push(layer_def(LayerId::B_CU, "signal"));
    let outline = vec![Point::new(0, 0), Point::new(4 * mm, 0), Point::new(4 * mm, 2 * mm), Point::new(0, 2 * mm)];
    b.zones.push(Zone {
        net: NetId(0),
        layers: LayerSet::single(LayerId::F_CU),
        name: String::new(),
        priority: 1,
        outline: vec![outline],
        fills: Arc::new(Vec::new()),
        clearance: 200_000,
        min_thickness: 200_000,
        thermal_gap: 400_000,
        thermal_bridge_width: 350_000,
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 0,
        min_island_area: 0.0,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: "fill-zone".into(),
    });
    b.vars.user.insert(format!("{ALTIUM_REGION_ZONE_PREFIX}fill-zone"), ALTIUM_FILL_ZONE_MARK.into());
    let (bytes, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    let doc = read_pcbdoc_bytes(&bytes).unwrap();
    assert_eq!(doc.fills.iter().map(|f| f.common.layer.as_str()).collect::<Vec<_>>(), ["TOP"]);

    b.zones[0].layers.insert(LayerId::B_CU);
    let (bytes, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    let doc = read_pcbdoc_bytes(&bytes).unwrap();
    assert!(doc.fills.is_empty());
    let mut layers: Vec<&str> = drawn_regions(&doc).iter().map(|r| r.common.layer.as_str()).collect();
    layers.sort_unstable();
    assert_eq!(layers, ["BOTTOM", "TOP"]);
}

/// A board from Altium gets no default rule of a kind it did not have, unless the setting was
/// changed in ticad.
#[test]
fn altium_export_changed_board_default_is_written() {
    use ticad_interop::import::altium::records::parse_ascii_coord_to_nm;
    let name = "openrex";
    let src = altium_corpus_dir().join(name).join(format!("{name}.altium-ascii.PcbDoc"));
    let copy = TempFile::new("changed_default_in.PcbDoc");
    std::fs::copy(&src, copy.path()).unwrap();
    let (mut board, _) = AltiumImporter.import(copy.path(), &ImportOptions::default()).unwrap();
    let outline_rules = |board: &Board| {
        let (bytes, _) = write_pcbdoc_ascii(board, &ExportOptions::default()).unwrap();
        read_pcbdoc_bytes(&bytes)
            .unwrap()
            .rules
            .iter()
            .filter(|r| r.get("RULEKIND") == Some("BoardOutlineClearance"))
            .map(|r| parse_ascii_coord_to_nm(r.get("GAP").unwrap()).unwrap())
            .collect::<Vec<_>>()
    };
    assert!(outline_rules(&board).is_empty(), "openrex has no BoardOutlineClearance rule");
    Arc::make_mut(&mut board.rules).min_copper_edge_clearance = 400_000;
    let gaps = outline_rules(&board);
    assert_eq!(gaps.len(), 1);
    assert!((gaps[0] - 400_000).abs() <= 100, "{gaps:?}");
}

/// Board-wide Altium rules come back once, whatever their names: no default rule of a kind the
/// source covered board-wide, and none of a kind it left alone (the plane connection here)
/// unless ticad changed its setting.
#[test]
fn altium_export_no_duplicate_board_wide_rules() {
    let name = "openrex";
    let src = altium_corpus_dir().join(name).join(format!("{name}.altium-ascii.PcbDoc"));
    let contains = |l: &[u8], s: &str| l.windows(s.len()).any(|w| w == s.as_bytes());
    // Rename the board-wide Clearance rule and drop the PlaneConnect rule.
    let mut edited = Vec::new();
    for line in std::fs::read(&src).unwrap().split_inclusive(|&b| b == b'\n') {
        if contains(line, "RULEKIND=PlaneConnect|") {
            continue;
        }
        if contains(line, "RULEKIND=Clearance|") && contains(line, "|NAME=Clearance|") {
            let text: Vec<u8> = String::from_utf8_lossy(line).replace("|NAME=Clearance|", "|NAME=MyClearance|").into();
            edited.extend_from_slice(&text);
        } else {
            edited.extend_from_slice(line);
        }
    }
    let copy = TempFile::new("board_wide_rules_in.PcbDoc");
    std::fs::write(copy.path(), &edited).unwrap();
    let (mut board, _) = AltiumImporter.import(copy.path(), &ImportOptions::default()).unwrap();
    let rules = |board: &Board, kind: &str| {
        let (bytes, _) = write_pcbdoc_ascii(board, &ExportOptions::default()).unwrap();
        read_pcbdoc_bytes(&bytes)
            .unwrap()
            .rules
            .iter()
            .filter(|r| r.get("RULEKIND") == Some(kind))
            .map(|r| r.get("NAME").unwrap_or("").to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(rules(&board, "Clearance"), ["MyClearance"]);
    assert_eq!(rules(&board, "PolygonConnect"), ["PolygonConnect"]);
    assert!(rules(&board, "PlaneConnect").is_empty(), "the source has no PlaneConnect rule");

    // A changed thermal setting is a changed plane connection too.
    board.zone_defaults.thermal_gap += 100_000;
    assert_eq!(rules(&board, "PlaneConnect"), ["PlaneConnect"]);

    // Without its board-wide rule (deleted in ticad), the board clearance needs a default rule.
    let mut rs = ticad_rules::RuleSet::parse(&board.custom_rules);
    rs.0.retain(|r| r.name != "MyClearance");
    board.custom_rules = ticad_rules::write_rules(&rs);
    assert_eq!(rules(&board, "Clearance"), ["Clearance"]);
}

/// Every rule of an Altium board comes back under its kind and name, and the board-wide
/// minimums folded into ticad's settings keep their values even at zero (a zero sliver or gap
/// turns the check off; without the rule Altium adds its own default, such as a 10 mil sliver).
#[test]
fn altium_rules_come_back_by_kind_and_name() {
    use std::collections::BTreeSet;
    use ticad_interop::import::altium::records::parse_ascii_coord_to_nm;
    let minimums = [
        ("MinimumSolderMaskSliver", "MINSOLDERMASKWIDTH"),
        ("BoardOutlineClearance", "GAP"),
        ("SilkToSilkClearance", "GAP"),
        ("HoleToHoleClearance", "GAP"),
    ];
    let rules = |doc: &ticad_interop::import::altium::AltiumBoardDoc| -> BTreeSet<(String, String, Option<i64>)> {
        doc.rules
            .iter()
            .map(|r| {
                let kind = r.get("RULEKIND").unwrap_or("").to_owned();
                let value = minimums
                    .iter()
                    .find(|(k, _)| *k == kind && r.get("SCOPE1EXPRESSION") == Some("All"))
                    .and_then(|(_, key)| r.get(key))
                    .map(|v| parse_ascii_coord_to_nm(v).unwrap());
                (kind, r.get("NAME").unwrap_or("").to_owned(), value)
            })
            .collect()
    };
    let mut zero_sliver = false;
    for board in ["issue13750", "issue24847", "openrex", "edp_adapter", "hifive1", "fastino"] {
        let src = std::fs::read(altium_corpus_dir().join(format!("{board}/{board}.altium-ascii.PcbDoc"))).unwrap();
        let file = TempFile::new(&format!("{board}_rules.PcbDoc"));
        std::fs::write(file.path(), &src).unwrap();
        let (b, _) = AltiumImporter.import(file.path(), &ImportOptions::default()).unwrap();
        let (bytes, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
        let orig = rules(&read_pcbdoc_bytes(&src).unwrap());
        let back = rules(&read_pcbdoc_bytes(&bytes).unwrap());
        zero_sliver |= orig.iter().any(|r| r.0 == "MinimumSolderMaskSliver" && r.2 == Some(0));
        let missing: Vec<_> = orig.difference(&back).collect();
        assert!(missing.is_empty(), "{board}: rules not written back: {missing:?}");
    }
    assert!(zero_sliver, "a corpus board has a zero mask sliver rule");
}

/// Compound Altium scopes (`and`, `or`, `not`, brackets) and `InComponent` and `HasFootprint`
/// become ticad rule conditions, and every rule goes back with its scopes as
/// written.
#[test]
fn altium_compound_rule_scopes_translate_and_come_back() {
    use std::collections::BTreeSet;
    let scopes = |doc: &ticad_interop::import::altium::AltiumBoardDoc| -> BTreeSet<(String, String, String)> {
        doc.rules
            .iter()
            .map(|r| {
                let get = |k: &str| r.get(k).unwrap_or("All").to_owned();
                (get("NAME"), get("SCOPE1EXPRESSION"), get("SCOPE2EXPRESSION"))
            })
            .collect()
    };
    let translated = [("hifive1", "AntennaImpedanceMatch"), ("fastino", "Clearance")];
    for board in ["issue13750", "issue24847", "openrex", "edp_adapter", "hifive1", "fastino"] {
        let src = std::fs::read(altium_corpus_dir().join(format!("{board}/{board}.altium-ascii.PcbDoc"))).unwrap();
        let file = TempFile::new(&format!("{board}_scopes.PcbDoc"));
        std::fs::write(file.path(), &src).unwrap();
        let (b, report) = AltiumImporter.import(file.path(), &ImportOptions::default()).unwrap();
        for (_, name) in translated.iter().filter(|(bd, _)| *bd == board) {
            assert!(
                !report.entries().iter().any(|e| e.item.ends_with(&format!(":{name}"))
                    && e.reason.contains("untranslatable")),
                "{board}: rule {name} has a translatable scope"
            );
            let set = ticad_rules::model::RuleSet::parse(&b.custom_rules);
            assert!(
                set.0.iter().any(|r| r.name == *name && r.condition.is_some()),
                "{board}: rule {name} is a ticad rule with a condition"
            );
        }
        if board == "hifive1" {
            // HiFive1 has static copper Regions, which are zones in ticad as its pours are, so
            // its InPolygon clearance stays verbatim rather than reach them in ticad's DRC.
            assert!(b.vars.user.keys().any(|k| k.starts_with("altium:region_zone.")));
            assert!(
                report.entries().iter().any(|e| e.item.ends_with(":PolygonClearance") && e.reason.contains("InPolygon scope")),
                "hifive1: PolygonClearance is kept verbatim"
            );
            assert!(!b.vars.user.contains_key("altium:rule_scope.PolygonClearance"));
        }
        let (bytes, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
        let orig = scopes(&read_pcbdoc_bytes(&src).unwrap());
        let back = scopes(&read_pcbdoc_bytes(&bytes).unwrap());
        let missing: Vec<_> = orig.difference(&back).collect();
        assert!(missing.is_empty(), "{board}: rule scopes not written back as they were: {missing:?}");
    }
}

/// An Altium board with internal planes between signal layers: the planes come in as power
/// layers in stack order, split planes as zones of their nets (inner splits above outer ones),
/// split lines, outline tracks and fills as copper keep-outs; and they go back to Altium as
/// planes with the same nets, pullbacks, split planes and plane primitives.
#[test]
fn altium_internal_planes_round_trip() {
    use ticad_interop::import::altium::{
        ALTIUM_PLANE_FILL_MARK, ALTIUM_PLANE_OUTLINE_MARK, ALTIUM_PLANE_PRIM_PREFIX, ALTIUM_PLANE_VOID_MARK,
        ALTIUM_PULLBACK_PREFIX,
    };
    use ticad_model::board::ZoneConnection;
    let synth = concat!(
        "|RECORD=Board|KIND=Protel_Advanced_PCB|VERSION=5.01|",
        "V9_STACK_LAYER0_NAME=Top Layer|V9_STACK_LAYER0_LAYERID=16777217|V9_STACK_LAYER0_COPTHICK=1.4mil|",
        "V9_STACK_LAYER1_NAME=Int1 (GND)|V9_STACK_LAYER1_LAYERID=16842753|V9_STACK_LAYER1_COPTHICK=1.4mil|V9_STACK_LAYER1_PULLBACKDISTANCE=15mil|",
        "V9_STACK_LAYER2_NAME=Signal 2|V9_STACK_LAYER2_LAYERID=16777218|V9_STACK_LAYER2_COPTHICK=1.4mil|",
        "V9_STACK_LAYER3_NAME=Int2 (PWR)|V9_STACK_LAYER3_LAYERID=16842754|V9_STACK_LAYER3_COPTHICK=1.4mil|V9_STACK_LAYER3_PULLBACKDISTANCE=20mil|",
        "V9_STACK_LAYER4_NAME=Bottom Layer|V9_STACK_LAYER4_LAYERID=16842751|V9_STACK_LAYER4_COPTHICK=1.4mil|",
        "PLANE1NETNAME=GND|PLANE2NETNAME=(Multiple Nets)|\n",
        "|RECORD=Net|NAME=GND|\n",
        "|RECORD=Net|NAME=VCC|\n",
        "|RECORD=Net|NAME=V5|\n",
        "|RECORD=Rule|RULEKIND=PlaneClearance|NAME=PlaneClearance|ENABLED=TRUE|PRIORITY=1|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|CLEARANCE=12mil|\n",
        "|RECORD=Rule|RULEKIND=PlaneConnect|NAME=PlaneConnect|ENABLED=TRUE|PRIORITY=1|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|PLANECONNECTSTYLE=Direct|RELIEFAIRGAP=10mil|RELIEFCONDUCTORWIDTH=10mil|RELIEFENTRIES=4|\n",
        "|RECORD=Polygon|ID=0|LAYER=PLANE1|NET=GND|POLYGONTYPE=Split Plane|KIND0=0|VX0=0mil|VY0=0mil|KIND1=0|VX1=1000mil|VY1=0mil|KIND2=0|VX2=1000mil|VY2=1000mil|KIND3=0|VX3=0mil|VY3=1000mil|KIND4=0|VX4=0mil|VY4=0mil|\n",
        "|RECORD=Polygon|ID=1|LAYER=PLANE2|NET=VCC|POLYGONTYPE=Split Plane|KIND0=0|VX0=0mil|VY0=0mil|KIND1=0|VX1=1000mil|VY1=0mil|KIND2=0|VX2=1000mil|VY2=1000mil|KIND3=0|VX3=0mil|VY3=1000mil|KIND4=0|VX4=0mil|VY4=0mil|\n",
        "|RECORD=Polygon|ID=2|LAYER=PLANE2|NET=V5|POLYGONTYPE=Split Plane|KIND0=0|VX0=200mil|VY0=200mil|KIND1=0|VX1=400mil|VY1=200mil|KIND2=0|VX2=400mil|VY2=400mil|KIND3=0|VX3=200mil|VY3=400mil|KIND4=0|VX4=200mil|VY4=200mil|\n",
        "|RECORD=Track|LAYER=PLANE2|X1=196mil|Y1=196mil|X2=404mil|Y2=196mil|WIDTH=8mil|\n",
        "|RECORD=Track|POLYGON=-2|LAYER=PLANE1|X1=0mil|Y1=0mil|X2=1000mil|Y2=0mil|WIDTH=30mil|\n",
        "|RECORD=Track|LAYER=MID1|NET=1|X1=100mil|Y1=500mil|X2=900mil|Y2=500mil|WIDTH=10mil|\n",
        "|RECORD=Fill|LAYER=PLANE1|X1=600mil|Y1=600mil|X2=700mil|Y2=650mil|ROTATION= 0.00000000000000E+0000|\n",
    );
    let tmp = TempFile::new("planes_in.PcbDoc");
    std::fs::write(tmp.path(), synth).unwrap();
    let (board, report) = AltiumImporter.import(tmp.path(), &ImportOptions::default()).unwrap();

    // Stack order: In1 plane, In2 signal, In3 plane.
    let kind = |l: LayerId| board.layers.iter().find(|d| d.id == l).map(|d| d.kind.as_str());
    assert_eq!(
        [kind(LayerId::inner(1)), kind(LayerId::inner(2)), kind(LayerId::inner(3))],
        [Some("power"), Some("signal"), Some("power")]
    );
    assert!(
        report.losses.entries().iter().any(|l| l.reason.contains("internal plane imported as power copper layer In3.Cu")),
        "{:?}",
        report.losses
    );
    assert_eq!(board.vars.user.get(&format!("{ALTIUM_PULLBACK_PREFIX}In1.Cu")).map(String::as_str), Some("381000"));
    assert_eq!(board.vars.user.get(&format!("{ALTIUM_PULLBACK_PREFIX}In3.Cu")).map(String::as_str), Some("508000"));
    // Each plane keeps its imported net by layer, which marks it as an Altium plane.
    let plane_net = |l: &str| board.vars.user.get(&format!("altium:plane_net.{l}")).map(String::as_str);
    assert_eq!([plane_net("In1.Cu"), plane_net("In2.Cu"), plane_net("In3.Cu")], [Some("GND"), None, Some("(Multiple Nets)")]);
    assert!(board.tracks.iter().all(|t| t.layer == LayerId::inner(2)), "only the signal track is copper");

    // Split planes: zones of their nets with the plane rules' clearance and connection.
    let splits: Vec<_> = board.zones.iter().filter(|z| z.keepout.is_none()).collect();
    let split = |layer: LayerId, net: &str| {
        let net = board.net_index[net];
        *splits.iter().find(|z| z.net == net && z.layers.contains(layer)).unwrap_or_else(|| panic!("split {net:?}"))
    };
    let (gnd, vcc, v5) = (split(LayerId::inner(1), "GND"), split(LayerId::inner(3), "VCC"), split(LayerId::inner(3), "V5"));
    assert_eq!(splits.len(), 3);
    assert!(v5.priority > vcc.priority, "the inner split wins over the outer one");
    for z in [gnd, vcc, v5] {
        assert_eq!(z.clearance, 304_800, "PlaneClearance");
        assert_eq!(z.pad_connection, ZoneConnection::Full, "PlaneConnect Direct");
    }

    // Plane primitives are copper keep-outs on their plane, marked for the writer.
    let marks: Vec<(LayerId, String)> = board
        .zones
        .iter()
        .filter(|z| z.keepout.is_some())
        .map(|z| {
            let mark = board.vars.user.get(&format!("{ALTIUM_PLANE_PRIM_PREFIX}{}", z.uuid)).cloned();
            (z.layers.iter().next().unwrap(), mark.expect("plane keep-out is marked"))
        })
        .collect();
    let mut marks_sorted = marks.clone();
    marks_sorted.sort();
    assert_eq!(
        marks_sorted,
        [
            (LayerId::inner(1), ALTIUM_PLANE_FILL_MARK.to_owned()),
            (LayerId::inner(1), ALTIUM_PLANE_OUTLINE_MARK.to_owned()),
            (LayerId::inner(3), ALTIUM_PLANE_VOID_MARK.to_owned()),
        ]
    );

    // Back to Altium. Split planes follow the board's plane rules: one given its own clearance
    // is reported.
    let own_settings = |r: &ticad_interop::export::ExportReport| {
        r.losses.iter().filter(|l| l.reason.contains("split plane's own")).count()
    };
    let mut changed = board.clone();
    changed.zones.iter_mut().find(|z| z.keepout.is_none()).unwrap().clearance = 500_000;
    assert_eq!(own_settings(&write_pcbdoc_ascii(&changed, &ExportOptions::default()).unwrap().1), 1);
    let (bytes, report) = write_pcbdoc_ascii(&board, &ExportOptions::default()).unwrap();
    assert_eq!(own_settings(&report), 0, "{:?}", report.losses);
    let doc = read_pcbdoc_bytes(&bytes).unwrap();
    let props = &doc.board[0].properties;
    let get = |k: &str| props.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
    let copper: Vec<(u32, Option<&str>)> = (0..)
        .map_while(|i| Some((get(&format!("V9_STACK_LAYER{i}_LAYERID"))?.parse::<u32>().ok()?, i)))
        .filter(|(id, _)| (0x0100_0001..=0x0101_FFFF).contains(id))
        .map(|(id, i)| (id, get(&format!("V9_STACK_LAYER{i}_PULLBACKDISTANCE"))))
        .collect();
    assert_eq!(
        copper,
        [
            (0x0100_0001, None),
            (0x0101_0001, Some("15mil")),
            (0x0100_0002, None),
            (0x0101_0002, Some("20mil")),
            (0x0100_FFFF, None),
        ]
    );
    assert_eq!(get("PLANE1NETNAME"), Some("GND"));
    assert_eq!(get("PLANE2NETNAME"), Some("(Multiple Nets)"));
    assert_eq!(get("PLANE3NETNAME"), Some("(No Net)"));

    let net_name = |idx: &str| doc.nets[idx.parse::<usize>().unwrap()].get("NAME").unwrap().to_owned();
    let mut split_planes: Vec<(String, String)> = doc
        .polygons
        .iter()
        .map(|p| {
            assert_eq!(p.get("POLYGONTYPE"), Some("Split Plane"));
            (p.get("LAYER").unwrap().to_owned(), net_name(p.get("NET").unwrap()))
        })
        .collect();
    split_planes.sort();
    assert_eq!(
        split_planes,
        [("PLANE1".into(), "GND".into()), ("PLANE2".into(), "V5".into()), ("PLANE2".into(), "VCC".into())]
    );

    // Plane primitives are plain tracks and fills on the planes (Altium draws them as voids);
    // the board outline track keeps POLYGON=-2.
    let tget = |t: &ticad_interop::import::altium::records::AltiumTrack, k: &str| {
        t.properties.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone())
    };
    let mut tracks: Vec<(String, i64, Option<String>, Option<String>)> = doc
        .tracks
        .iter()
        .map(|t| (t.common.layer.clone(), t.width_nm, tget(t, "POLYGON"), tget(t, "KEEPOUT")))
        .collect();
    tracks.sort();
    assert_eq!(
        tracks,
        [
            ("INTERNALPLANE1".into(), 762_000, Some("-2".into()), None),
            ("INTERNALPLANE2".into(), 203_200, None, None),
            ("MID1".into(), 254_000, None, None),
        ]
    );
    let fills: Vec<&str> = doc.fills.iter().map(|f| f.common.layer.as_str()).collect();
    assert_eq!(fills, ["INTERNALPLANE1"]);
}

/// A ticad power layer becomes an Altium internal plane when it only holds zones; with tracks
/// on it, it stays a signal (Mid) layer, as Altium planes cannot carry routing, and the export
/// says so.
#[test]
fn altium_export_planes_with_copper_become_mid_layers() {
    let mm = 1_000_000i64;
    let mut b = Board::new();
    let gnd = b.intern_net("GND");
    b.stack.layers.clear();
    b.layers.push(layer_def(LayerId::F_CU, "signal"));
    // All three were Altium planes; In1 now carries a track and In2 a copper graphic, which
    // a negative plane would turn into voids.
    for n in 1..=3 {
        b.layers.push(layer_def(LayerId::inner(n), "power"));
        b.vars.user.insert(format!("altium:plane_net.In{n}.Cu"), "GND".into());
    }
    b.layers.push(layer_def(LayerId::B_CU, "signal"));
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a: Point::new(0, 0), b: Point::new(5 * mm, 0) },
        width: 200_000,
        layer: LayerId::inner(1),
        net: gnd,
        locked: false,
        uuid: "plane-track".into(),
    });
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Segment { a: Point::new(0, mm), b: Point::new(5 * mm, mm) }),
        layer: LayerId::inner(2),
        width: 200_000,
        filled: false,
        net: gnd,
        uuid: "plane-graphic".into(),
    });
    let (bytes, report) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    let doc = read_pcbdoc_bytes(&bytes).unwrap();
    let props = &doc.board[0].properties;
    let get = |k: &str| props.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
    let ids: Vec<u32> = (0..)
        .map_while(|i| get(&format!("V9_STACK_LAYER{i}_LAYERID"))?.parse::<u32>().ok())
        .filter(|id| (0x0100_0001..=0x0101_FFFF).contains(id))
        .collect();
    assert_eq!(ids, [0x0100_0001, 0x0100_0002, 0x0100_0003, 0x0101_0001, 0x0100_FFFF], "In1 and In2 are Mid layers");
    let layers: Vec<&str> = doc.tracks.iter().map(|t| t.common.layer.as_str()).collect();
    assert_eq!(layers, ["MID1", "MID2"], "the track and the graphic stay copper on their Mid layers");
    for l in ["In1.Cu", "In2.Cu"] {
        assert!(
            report.losses.iter().any(|x| x.item == format!("layer:{l}") && x.reason.contains("has tracks or copper graphics")),
            "{l} written as a Mid layer is reported: {:?}",
            report.losses
        );
    }
    assert!(report.losses.iter().all(|x| x.item != "layer:In3.Cu"), "the empty plane stays a plane");
}

#[test]
fn altium_export_power_layers() {
    use ticad_model::board::{Keepout, Zone, ZoneConnection};
    let mm = 1_000_000i64;
    let square = |x0: i64| vec![vec![
        Point::new(x0, 0),
        Point::new(x0 + 10 * mm, 0),
        Point::new(x0 + 10 * mm, 10 * mm),
        Point::new(x0, 10 * mm),
    ]];
    let zone = |uuid: &str, layer: LayerId, net: NetId, keepout: Option<Keepout>| Zone {
        net,
        layers: LayerSet::single(layer),
        name: uuid.into(),
        priority: 0,
        outline: square(0),
        fills: Arc::new(Vec::new()),
        clearance: 254_000,
        min_thickness: 254_000,
        thermal_gap: 254_000,
        thermal_bridge_width: 254_000,
        keepout,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: uuid.into(),
    };
    let mut b = Board::new();
    let gnd = b.intern_net("GND");
    // No physical stack: the writer stacks the copper layers in order.
    b.stack.layers.clear();
    b.layers.push(layer_def(LayerId::F_CU, "signal"));
    // In1 and In3 were Altium internal planes; In2 and In4 are ticad power layers, positive
    // copper, which stay Mid layers.
    for n in 1..=4 {
        b.layers.push(layer_def(LayerId::inner(n), "power"));
    }
    b.layers.push(layer_def(LayerId::B_CU, "signal"));
    b.vars.user.insert("altium:plane_net.In1.Cu".into(), "GND".into());
    // A plane without split planes keeps the net it was imported with, which follows the
    // layer, not the plane number it had in Altium.
    b.vars.user.insert("altium:plane_net.In3.Cu".into(), "VCC".into());
    b.vars.user.insert("altium:board.PLANE1NETNAME".into(), "STALE".into());
    b.vars.user.insert("altium:board.PLANE2NETNAME".into(), "STALE".into());
    b.zones.push(zone("gnd plane", LayerId::inner(1), gnd, None));
    b.zones.push(zone("gnd pour", LayerId::inner(4), gnd, None));
    // On a plane, a keep-out that forbids copper pour is a void; one that only keeps vias out
    // stays a keep-out.
    let pour_ko = Keepout { copperpour: true, ..Default::default() };
    let via_ko = Keepout { vias: true, ..Default::default() };
    b.zones.push(zone("no-pour", LayerId::inner(3), NetId(0), Some(pour_ko)));
    b.zones.push(zone("no-via", LayerId::inner(3), NetId(0), Some(via_ko)));
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a: Point::new(0, 0), b: Point::new(5 * mm, 0) },
        width: 200_000,
        layer: LayerId::inner(2),
        net: gnd,
        locked: false,
        uuid: "routed-power".into(),
    });
    // A layer rule names the layer as Altium numbers it: In2 is the first Mid layer.
    b.custom_rules =
        "(version 1)\n(rule \"w\" (layer In2.Cu) (constraint track_width (min 0.3mm)))".into();
    let (bytes, report) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("OnLayer('Mid-Layer 1')"), "layer rule scope on Mid-Layer 1");
    assert!(!text.contains("Mid-Layer 2'"), "no rule on the second Mid layer");
    let doc = read_pcbdoc_bytes(&bytes).unwrap();
    let props = &doc.board[0].properties;
    let get = |k: &str| props.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
    let ids: Vec<u32> = (0..)
        .map_while(|i| get(&format!("V9_STACK_LAYER{i}_LAYERID"))?.parse::<u32>().ok())
        .filter(|id| (0x0100_0001..=0x0101_FFFF).contains(id))
        .collect();
    assert_eq!(ids, [0x0100_0001, 0x0101_0001, 0x0100_0002, 0x0101_0002, 0x0100_0003, 0x0100_FFFF]);
    assert_eq!(get("PLANE1NETNAME"), Some("GND"));
    assert_eq!(get("PLANE2NETNAME"), Some("VCC"), "an empty plane keeps its imported net");
    let polys: Vec<_> = doc
        .polygons
        .iter()
        .map(|p| (p.get("LAYER").unwrap_or_default(), p.get("POLYGONTYPE").unwrap_or_default()))
        .collect();
    assert_eq!(polys, [("PLANE1", "Split Plane"), ("MID2", "Polygon")], "the In4 pour stays a polygon");
    assert_eq!(doc.tracks.len(), 1);
    assert_eq!(doc.tracks[0].common.layer, "MID1", "the first Mid layer");
    let plane2: Vec<bool> =
        drawn_regions(&doc).into_iter().filter(|r| r.common.layer == "INTERNALPLANE2").map(|r| r.is_keepout).collect();
    assert_eq!(plane2, [false, true], "a plane void for the no-pour keep-out, a keep-out for the no-via one");
    assert!(
        report.losses.iter().all(|l| l.item != "zone:no-via" || !l.reason.contains("plane void")),
        "the no-via keep-out is not made a void: {:?}",
        report.losses
    );
}

/// The pour fragments of each Polygon, as (polygon index, hole count) in file order.
fn pour_fragments(doc: &ticad_interop::import::altium::AltiumBoardDoc) -> Vec<(i32, usize)> {
    doc.regions
        .iter()
        .filter_map(|r| r.common.polygon_index.filter(|&p| p >= 0).map(|p| (i32::from(p), r.holes.len())))
        .collect()
}

/// A Polygon comes in with the pour Altium saved and goes back out as the same fragments, so
/// Altium needs no repour and counts the same regions. A changed fill is ticad's own again.
#[test]
fn altium_pour_fill_round_trips_unchanged() {
    use ticad_interop::import::altium::ALTIUM_POUR_FILL_PREFIX;
    let name = "edp_adapter";
    let ascii = altium_corpus_dir().join(name).join(format!("{name}.altium-ascii.PcbDoc"));
    let binary = altium_corpus_dir().join(name).join(format!("{name}.PcbDoc"));
    let original = read_pcbdoc_bytes(&std::fs::read(&ascii).unwrap()).unwrap();
    let want = pour_fragments(&original);
    assert_eq!(want.len(), 12, "edp_adapter has 12 pour fragments");
    assert!(want.iter().any(|&(_, h)| h > 0), "some fragments have holes");
    // The binary file stores the same fragments, holes included.
    let bin_doc = read_pcbdoc_bytes(&std::fs::read(&binary).unwrap()).unwrap();
    let bin_holes: usize = pour_fragments(&bin_doc).iter().map(|f| f.1).sum();
    assert_eq!(bin_holes, want.iter().map(|f| f.1).sum::<usize>(), "binary pour holes");

    for src in [&ascii, &binary] {
        let copy = TempFile::new(&format!("pour_fill_{}", src.file_name().unwrap().to_string_lossy()));
        std::fs::copy(src, copy.path()).unwrap();
        let (mut board, _) = AltiumImporter.import(copy.path(), &ImportOptions::default()).unwrap();
        let gnd = board.net_index["GND"];
        let pours: Vec<usize> = (0..board.zones.len())
            .filter(|&i| board.vars.user.contains_key(&format!("{ALTIUM_POUR_FILL_PREFIX}{}", board.zones[i].uuid)))
            .collect();
        assert_eq!(pours.len(), 2, "{src:?}: the two GND polygons keep Altium's pour");
        for &i in &pours {
            let z = &board.zones[i];
            assert!(z.net == gnd && z.filled && !z.fills.is_empty(), "{}", z.name);
        }
        let (bytes, report) = write_pcbdoc_ascii(&board, &ExportOptions::default()).unwrap();
        let doc = read_pcbdoc_bytes(&bytes).unwrap();
        let mut got: Vec<usize> = pour_fragments(&doc).iter().map(|f| f.1).collect();
        let mut exp: Vec<usize> = want.iter().map(|f| f.1).collect();
        got.sort();
        exp.sort();
        assert_eq!(got, exp, "{src:?}: same fragments and holes as Altium's pour");
        assert!(
            report.losses.iter().all(|l| !l.reason.contains("keep-outs")),
            "Altium's own pour is not cut back: {:?}",
            report.losses
        );

        // Once the fill changes it is ticad's: the marker no longer matches.
        let z = &mut board.zones[pours[0]];
        let mut fills = (*z.fills).clone();
        fills.truncate(1);
        z.fills = Arc::new(fills);
        let (bytes, _) = write_pcbdoc_ascii(&board, &ExportOptions::default()).unwrap();
        let n = pour_fragments(&read_pcbdoc_bytes(&bytes).unwrap()).len();
        assert!(n < want.len(), "{n}");
    }
}

/// Board outline arcs (Board record `KINDn=1` vertices) come back as arcs, not chords, and go
/// out again as arcs.
#[test]
fn altium_outline_arcs_round_trip() {
    let mm = 1_000_000i64;
    let mut b = Board::new();
    b.layers.push(layer_def(LayerId::EDGE_CUTS, "user"));
    // A 20 x 10 mm slot: two straight sides and two half-circle ends.
    let edges = [
        Shape::Segment { a: Point::new(0, 0), b: Point::new(20 * mm, 0) },
        Shape::Arc {
            start: Point::new(20 * mm, 0),
            mid: Point::new(25 * mm, 5 * mm),
            end: Point::new(20 * mm, 10 * mm),
        },
        Shape::Segment { a: Point::new(20 * mm, 10 * mm), b: Point::new(0, 10 * mm) },
        Shape::Arc {
            start: Point::new(0, 10 * mm),
            mid: Point::new(-5 * mm, 5 * mm),
            end: Point::new(0, 0),
        },
    ];
    for (i, s) in edges.iter().enumerate() {
        b.graphics.push(Graphic {
            geom: GraphicGeom::Simple(*s),
            layer: LayerId::EDGE_CUTS,
            width: 100_000,
            filled: false,
            net: NetId(0),
            uuid: format!("edge-{i}"),
        });
    }
    let (bytes, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    let file = TempFile::new("outline_arcs.PcbDoc");
    std::fs::write(file.path(), &bytes).unwrap();
    let (back, report) = AltiumImporter.import(file.path(), &ImportOptions::default()).unwrap();
    let outline: Vec<&Shape> = back
        .graphics
        .iter()
        .filter(|g| g.layer == LayerId::EDGE_CUTS)
        .filter_map(|g| match &g.geom {
            GraphicGeom::Simple(s) => Some(s),
            _ => None,
        })
        .collect();
    let arcs: Vec<&&Shape> = outline.iter().filter(|s| matches!(s, Shape::Arc { .. })).collect();
    assert_eq!((outline.len(), arcs.len()), (4, 2), "two sides and two arcs: {outline:?}");
    for a in arcs {
        let Shape::Arc { start, mid, end } = a else { unreachable!() };
        // Each end is a 5 mm radius half circle; its mid point is 5 mm from both ends' centre.
        let cx = (start.x + end.x) / 2;
        let cy = (start.y + end.y) / 2;
        let r = (((mid.x - cx) as f64).powi(2) + ((mid.y - cy) as f64).powi(2)).sqrt();
        assert!((r - 5e6).abs() < 1_000.0, "arc radius {r} nm");
        assert!(((start.x - cx).abs() as f64) < 1_000.0, "half circle, start above the centre");
    }
    assert!(
        report.losses.entries().iter().all(|l| !l.reason.contains("arc")),
        "no outline arcs approximated: {:?}",
        report.losses.entries()
    );
    // And out again: the same KIND pattern.
    let (again, _) = write_pcbdoc_ascii(&back, &ExportOptions::default()).unwrap();
    let kinds = |bytes: &[u8]| {
        let props = first_board_line_props(bytes);
        let mut k: Vec<String> = (0..)
            .map_while(|i| props.iter().find(|(key, _)| *key == format!("KIND{i}")).map(|(_, v)| v.clone()))
            .collect();
        k.sort();
        k
    };
    assert_eq!(kinds(&again), kinds(&bytes));
}

/// A pad that Altium puts on TOPPASTE only (a paste aperture, no copper) stays there.
#[test]
fn altium_export_paste_only_pad_keeps_its_layer() {
    let mut b = Board::new();
    let mut fp = make_test_fp("lib:paste", "U1", "x", "fp-paste");
    for (n, layer) in [("1", LayerId::F_PASTE), ("2", LayerId::B_PASTE), ("3", LayerId::F_MASK)] {
        let mut layers = LayerSet::EMPTY;
        layers.insert(layer);
        fp.pads.push(Pad {
            number: n.into(),
            kind: PadKind::Smd,
            shape: PadShape::Rect,
            pos: Point::new(1_000_000 * n.parse::<i64>().unwrap(), 0),
            angle: 0.0,
            size: (500_000, 500_000),
            drill: None,
            layers,
            net: NetId(0),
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
            pad_to_die_delay: None,
            fab_property: Default::default(),
            uuid: format!("paste-pad-{n}"),
        });
    }
    b.footprints.push(fp);
    let (bytes, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    let doc = read_pcbdoc_bytes(&bytes).unwrap();
    let mut layers: Vec<(String, String)> =
        doc.pads.iter().map(|p| (p.name.clone(), p.common.layer.to_ascii_uppercase())).collect();
    layers.sort();
    assert_eq!(
        layers,
        [
            ("1".to_owned(), "TOPPASTE".to_owned()),
            ("2".to_owned(), "BOTTOMPASTE".to_owned()),
            ("3".to_owned(), "TOPSOLDER".to_owned())
        ]
    );
}

/// Altium's stroke font is wider than ticad's: a pour filled around ticad's glyphs is cut back
/// from the text as Altium draws it, and the text box is written as Altium computes it.
#[test]
fn altium_export_pour_clears_copper_text_in_altium_font() {
    use ticad_interop::import::altium::records::parse_ascii_coord_to_nm;
    use ticad_model::board::{Zone, ZoneConnection};
    let mm = 1_000_000i64;
    let mut b = Board::default();
    Arc::make_mut(&mut b.nets).push("GND".to_owned());
    Arc::make_mut(&mut b.rules).clearance = 200_000;
    let sq = |x0: i64, y0: i64, x1: i64, y1: i64| {
        vec![Point::new(x0, y0), Point::new(x1, y0), Point::new(x1, y1), Point::new(x0, y1)]
    };
    b.zones.push(Zone {
        net: NetId(1),
        layers: LayerSet::single(LayerId::F_CU),
        name: String::new(),
        priority: 0,
        outline: vec![sq(0, 0, 20 * mm, 15 * mm)],
        // As if ticad's narrower glyphs needed no knockout at all.
        fills: Arc::new(vec![(LayerId::F_CU, sq(0, 0, 20 * mm, 15 * mm))]),
        clearance: 300_000,
        min_thickness: 200_000,
        thermal_gap: 400_000,
        thermal_bridge_width: 350_000,
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 0,
        min_island_area: 0.0,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: "pour".to_owned(),
    });
    b.texts.push(TextItem {
        uuid: "cu-text".into(),
        text: "22".into(),
        at: Point::new(5 * mm, 10 * mm),
        angle: 0.0,
        layer: LayerId::F_CU,
        size: (mm, mm),
        thickness: 150_000,
        h: HAlign::Left,
        v: VAlign::Bottom,
        style: TextStyle::default(),
        frame: None,
        font: None,
        outline: None,
    });
    let (bytes, report) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    assert!(
        report.losses.iter().any(|l| l.item == "zone:pour" && l.reason.contains("texts")),
        "the cut is reported: {:?}",
        report.losses
    );
    let doc = read_pcbdoc_bytes(&bytes).unwrap();
    let nm = |v: &str| parse_ascii_coord_to_nm(v).unwrap();

    // The text record's box: two characters advance 2 mm less a third of a glyph cell, plus a
    // stroke width each side; one height plus a stroke width above and below.
    let t = doc.texts.iter().find(|t| t.text == "22").expect("text");
    let tget = |k: &str| t.properties.iter().find(|(key, _)| key == k).map(|(_, v)| nm(v)).unwrap();
    let (w, h) = (tget("X2") - tget("X1"), tget("Y2") - tget("Y1"));
    assert!((w - (2 * mm - mm / 3 + 300_000)).abs() < 100, "box width {w}");
    assert!((h - (mm + 300_000)).abs() < 100, "box height {h}");

    // The pour's hole clears that box (one third of a cell longer) by the zone clearance.
    let r = drawn_regions(&doc)
        .into_iter()
        .find(|r| r.properties.iter().any(|(k, _)| k == "POLYGON"))
        .expect("pour fragment");
    let get = |k: &str| r.properties.iter().find(|(key, _)| key == k).map(|(_, v)| v.as_str());
    assert_eq!(get("HOLECOUNT"), Some("1"));
    let n: usize = get("HOLE0VERTEXCOUNT").unwrap().parse().unwrap();
    let xs: Vec<i64> = (0..n).map(|i| nm(get(&format!("H0VX{i}")).unwrap())).collect();
    let ys: Vec<i64> = (0..n).map(|i| nm(get(&format!("H0VY{i}")).unwrap())).collect();
    let ox = r.outline.iter().map(|v| v.x_nm).min().unwrap();
    let oy = r.outline.iter().map(|v| v.y_nm).min().unwrap();
    let span = |v: &[i64], o: i64| (*v.iter().min().unwrap() - o, *v.iter().max().unwrap() - o);
    let ((hx0, hx1), (hy0, hy1)) = (span(&xs, ox), span(&ys, oy));
    // x: 5 - 0.15 .. 5 + 2 + 0.15 mm, then the clearance and a 5 um margin. Altium y is up and
    // the pour spans 0..15 mm, so the text's 8.85..10.15 mm is 4.85..6.15 mm from its bottom.
    let near = |v: i64, want: i64| (v - want).abs() <= 2_000;
    assert!(near(hx0, 4_545_000) && near(hx1, 7_455_000), "hole x {hx0}..{hx1}");
    assert!(near(hy0, 4_545_000) && near(hy1, 6_455_000), "hole y {hy0}..{hy1}");
}

/// Explicit differential pairs go out as Altium DifferentialPair records and come back.
#[test]
fn altium_differential_pairs_round_trip() {
    let mut b = Board::new();
    for n in ["USB_DP", "USB_DM", "CLK_P", "CLK_N"] {
        b.intern_net(n);
    }
    ticad_model::diffpair::define_pair(&mut b, "USB", "USB_DP", "USB_DM").unwrap();
    let (bytes, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    let doc = read_pcbdoc_bytes(&bytes).unwrap();
    // Only the explicit pair: CLK_P/CLK_N is inferred by ticad, not part of the design.
    assert_eq!(doc.differential_pairs.len(), 1);
    let p = &doc.differential_pairs[0];
    assert_eq!(
        (p.get("NAME"), p.get("POSITIVENETNAME"), p.get("NEGATIVENETNAME")),
        (Some("USB"), Some("USB_DP"), Some("USB_DM"))
    );
    let file = TempFile::new("diffpairs.PcbDoc");
    std::fs::write(file.path(), &bytes).unwrap();
    let (back, _) = AltiumImporter.import(file.path(), &ImportOptions::default()).unwrap();
    assert_eq!(back.diff_pairs, b.diff_pairs);
}

/// A board from Altium keeps its coordinates, even where Altium had objects below or left of
/// zero; a native board with negative coordinates is moved into the positive quadrant.
#[test]
fn altium_board_keeps_its_coordinates() {
    let mm = 1_000_000i64;
    let mut b = Board::new();
    // Altium y is up: board y = 30 mm is Altium y = -30 mm.
    b.tracks.push(Track {
        geom: TrackGeom::Segment { a: Point::new(-5 * mm, 30 * mm), b: Point::new(5 * mm, 30 * mm) },
        width: 200_000,
        layer: LayerId::F_CU,
        net: NetId(0),
        locked: false,
        uuid: "below-zero".into(),
    });
    assert_ne!(compute_workspace_offset(&b), (0, 0), "a native board is moved");
    b.vars.user.insert("altium:board.ORIGINX".into(), "1000mil".into());
    assert_eq!(compute_workspace_offset(&b), (0, 0));
    let (bytes, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    let doc = read_pcbdoc_bytes(&bytes).unwrap();
    let t = &doc.tracks[0];
    // Within Altium's 2.54 nm unit.
    let got = [t.x1_nm, t.y1_nm, t.x2_nm, t.y2_nm];
    let want = [-5 * mm, -30 * mm, 5 * mm, -30 * mm];
    assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() <= 2), "{got:?}");
}

/// Mechanical layers 17 and up are written as Altium writes them, `LAYER=MECHANICAL16` with
/// the real layer in `LAYER_V7`, and come back to the same layer.
#[test]
fn altium_mechanical_layers_above_16_round_trip() {
    let mm = 1_000_000i64;
    let mut b = Board::new();
    b.layers.push(layer_def(LayerId::F_CU, "signal"));
    b.layers.push(layer_def(LayerId::B_CU, "signal"));
    let mut named = layer_def(LayerId::user(1), "user");
    named.user_name = Some("Bottom Courtyard".into());
    b.layers.push(named);
    b.vars.user.insert("altium:layer.User.1".into(), "MECHANICAL20".into());
    b.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Segment { a: Point::new(0, 0), b: Point::new(5 * mm, 0) }),
        layer: LayerId::user(1),
        width: 100_000,
        filled: false,
        net: NetId(0),
        uuid: "mech20-line".into(),
    });
    let (bytes, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("|LAYER=MECHANICAL16|LAYER_V7=MECHANICAL20|"), "track layer keys");
    let doc = read_pcbdoc_bytes(&bytes).unwrap();
    assert_eq!(doc.tracks.len(), 1);
    assert_eq!(doc.tracks[0].common.layer, "MECHANICAL20");

    let file = TempFile::new("mech20.PcbDoc");
    std::fs::write(file.path(), &bytes).unwrap();
    let (back, _) = AltiumImporter.import(file.path(), &ImportOptions::default()).unwrap();
    let line = back.graphics.iter().find(|g| g.layer.0 >= LayerId::RESCUE.0).expect("line on a user layer");
    assert_eq!(
        back.vars.user.get(&format!("altium:layer.{}", line.layer.name())).map(String::as_str),
        Some("MECHANICAL20")
    );
    let def = back.layers.iter().find(|l| l.id == line.layer).unwrap();
    assert_eq!(def.user_name.as_deref(), Some("Bottom Courtyard"), "layer name");
}

/// An Altium mechanical layer named like one of ticad's own layers gets its number added, so
/// no two layers share a name.
#[test]
fn altium_mechanical_layer_name_clashing_with_a_ticad_layer_is_made_unique() {
    let mm = 1_000_000i64;
    let mut b = Board::new();
    b.layers.push(layer_def(LayerId::F_CU, "signal"));
    b.layers.push(layer_def(LayerId::B_CU, "signal"));
    let mut named = layer_def(LayerId::user(1), "user");
    named.user_name = Some("F.SilkS".into());
    b.layers.push(named);
    b.vars.user.insert("altium:layer.User.1".into(), "MECHANICAL20".into());
    for (i, layer) in [LayerId::user(1), LayerId::F_SILKS].into_iter().enumerate() {
        b.graphics.push(Graphic {
            geom: GraphicGeom::Simple(Shape::Segment { a: Point::new(0, i as i64 * mm), b: Point::new(5 * mm, i as i64 * mm) }),
            layer,
            width: 100_000,
            filled: false,
            net: NetId(0),
            uuid: format!("line{i}"),
        });
    }
    let (bytes, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    let file = TempFile::new("mech_clash.PcbDoc");
    std::fs::write(file.path(), &bytes).unwrap();
    let (back, _) = AltiumImporter.import(file.path(), &ImportOptions::default()).unwrap();
    let names: Vec<_> = back.layers.iter().filter_map(|l| l.user_name.clone()).collect();
    assert!(names.contains(&"F.SilkS (Mechanical 20)".to_owned()), "{names:?}");
}

/// Mechanical layer names come in as layer user names and go back out, on layers 1 to 16
/// and above.
#[test]
fn altium_mechanical_layer_names_round_trip() {
    let src = std::fs::read(altium_corpus_dir().join("fastino/fastino.PcbDoc")).unwrap();
    let file = TempFile::new("fastino_layers.PcbDoc");
    std::fs::write(file.path(), &src).unwrap();
    let (board, _) = AltiumImporter.import(file.path(), &ImportOptions::default()).unwrap();
    let names = |b: &Board| -> std::collections::BTreeSet<String> {
        b.layers.iter().filter_map(|l| l.user_name.clone()).collect()
    };
    let before = names(&board);
    for want in ["Board Shape", "Top Designator", "Top Component Center", "Bottom Courtyard", "Bottom Designator"] {
        assert!(before.contains(want), "{want} imported: {before:?}");
    }
    let (bytes, _) = write_pcbdoc_ascii(&board, &ExportOptions::default()).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("|LAYER72NAME=Top Designator|LAYER72MECHENABLED=TRUE|"), "legacy mechanical 16");
    assert!(text.contains("|LAYERV7_0LAYERID=16908305|LAYERV7_0NAME=Top Component Center|"), "V7 mechanical 17");
    let out = TempFile::new("fastino_layers_out.PcbDoc");
    std::fs::write(out.path(), &bytes).unwrap();
    let (back, _) = AltiumImporter.import(out.path(), &ImportOptions::default()).unwrap();
    // The board outline goes to Altium's board shape, not to mechanical 1, so "Board Shape"
    // (the name of mechanical 1, imported as Edge.Cuts) has nothing to come back on.
    let mut want = before.clone();
    want.remove("Board Shape");
    assert_eq!(names(&back), want);
}

/// Altium's per-object clearances (OBJECTCLEARANCES: track to track, anything to a hole, ...)
/// have no ticad equivalent. They are kept from the import and written back with the rule, so
/// Altium's DRC finds what it found before; not once the rule's gap is changed.
#[test]
fn altium_object_clearances_round_trip() {
    let dir = altium_corpus_dir().join("hifive1");
    let src = std::fs::read(dir.join("hifive1.PcbDoc")).unwrap();
    let objects = |doc: &ticad_interop::import::altium::AltiumBoardDoc, name: &str| {
        let r = doc.rules.iter().find(|r| r.get("NAME") == Some(name)).unwrap_or_else(|| panic!("rule {name}"));
        (r.get("GAP").map(str::to_owned), r.get("OBJECTCLEARANCES").map(str::to_owned))
    };
    let orig = read_pcbdoc_bytes(&src).unwrap();
    let file = TempFile::new("hifive1_rules.PcbDoc");
    std::fs::write(file.path(), &src).unwrap();
    let (mut board, _) = AltiumImporter.import(file.path(), &ImportOptions::default()).unwrap();
    let (bytes, _) = write_pcbdoc_ascii(&board, &ExportOptions::default()).unwrap();
    let doc = read_pcbdoc_bytes(&bytes).unwrap();
    for name in ["Clearance", "PolygonClearance", "90ohm"] {
        let (gap, objs) = objects(&orig, name);
        assert!(objs.as_deref().is_some_and(|o| o.contains("ClearanceObj_")), "{name} source");
        let (new_gap, new_objs) = objects(&doc, name);
        assert_eq!(new_objs, objs, "{name} OBJECTCLEARANCES");
        let mil = |s: Option<String>| s.unwrap().trim_end_matches("mil").parse::<f64>().unwrap();
        assert!((mil(new_gap) - mil(gap)).abs() < 1e-3, "{name} GAP");
    }

    // A changed gap drops them, with a note in the report.
    board.custom_rules = board.custom_rules.replace("(min 0.1524mm)", "(min 0.2mm)");
    let (bytes, report) = write_pcbdoc_ascii(&board, &ExportOptions::default()).unwrap();
    let doc = read_pcbdoc_bytes(&bytes).unwrap();
    assert_eq!(objects(&doc, "Clearance").1, None);
    // 90ohm (scoped to regions, which ticad cannot express) is written back verbatim.
    assert!(objects(&doc, "PolygonClearance").1.is_some() && objects(&doc, "90ohm").1.is_some());
    assert!(report.losses.iter().any(|l| l.item == "rule:Clearance"), "{:?}", report.losses);
}

/// A via's tenting and the board's via solder mask expansion come back as imported: fastino's
/// open vias with 0.03 mm from the hole edge, hifive1's tented vias.
#[test]
fn altium_via_solder_mask_round_trip() {
    let setting = |doc: &ticad_interop::import::altium::AltiumBoardDoc| -> Vec<(String, String, String, String)> {
        doc.vias
            .iter()
            .map(|v| {
                let get = |k: &str| {
                    v.properties.iter().find(|(key, _)| key == k).map(|(_, val)| val.trim().to_owned()).unwrap_or_default()
                };
                (get("SOLDERMASKEXPANSIONMODE"), get("CSE"), get("TENTINGTOP"), get("SOLDERMASKEXPANSIONFROMHOLEEDGE"))
            })
            .collect()
    };
    for board in ["fastino", "hifive1"] {
        let src = std::fs::read(altium_corpus_dir().join(format!("{board}/{board}.altium-ascii.PcbDoc"))).unwrap();
        let file = TempFile::new(&format!("{board}_vias.PcbDoc"));
        std::fs::write(file.path(), &src).unwrap();
        let (b, _) = AltiumImporter.import(file.path(), &ImportOptions::default()).unwrap();
        let (bytes, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
        let orig = setting(&read_pcbdoc_bytes(&src).unwrap());
        let back = setting(&read_pcbdoc_bytes(&bytes).unwrap());
        assert_eq!(back.len(), orig.len(), "{board} vias");
        for (o, n) in orig.iter().zip(&back) {
            assert_eq!(n.2, o.2, "{board} top tenting");
            // Tented vias have no opening, so only open ones must keep the expansion.
            if o.2 != "TRUE" {
                assert_eq!((&n.0, &n.1, &n.3), (&o.0, &o.1, &o.3), "{board} via mask");
            }
        }
    }
}

/// Altium radial dimensions (DIMENSIONKIND=3) give the radius of the arc their first
/// reference names; they come in as ticad radius dimensions and go back as radial ones that
/// name the same arc, with the leader ending where it did.
#[test]
fn altium_radial_dimensions_round_trip() {
    use ticad_interop::import::altium::records::parse_ascii_coord_to_nm;
    use ticad_model::annot::DimKind;
    // (arc centre, arc radius, leader end relative to the centre), sorted.
    type Radial = ((i64, i64), i64, (i64, i64));
    let radials = |doc: &ticad_interop::import::altium::AltiumBoardDoc| -> Vec<Radial> {
        let mut v: Vec<_> = doc
            .dimensions
            .iter()
            .filter(|d| d.get("DIMENSIONKIND").map(str::trim) == Some("3"))
            .map(|d| {
                let nm = |k: &str| parse_ascii_coord_to_nm(d.get(k).unwrap()).unwrap();
                assert_eq!(d.get("REFERENCE0OBJECTSTRING"), Some("Arc"));
                let arc = &doc.arcs[d.get("REFERENCE0PRIM").unwrap().trim().parse::<usize>().unwrap()];
                let c = (arc.center_x_nm, arc.center_y_nm);
                assert_eq!((nm("REFERENCE0POINTX"), nm("REFERENCE0POINTY")), c, "reference 0 is the arc centre");
                // To 0.1 um, as the file holds mils to four places.
                let rel = |v: i64| (v as f64 / 100.0).round() as i64;
                (c, arc.radius_nm, (rel(nm("REFERENCE1POINTX") - c.0), rel(nm("REFERENCE1POINTY") - c.1)))
            })
            .collect();
        v.sort();
        v
    };
    let src = std::fs::read(altium_corpus_dir().join("hifive1/hifive1.altium-ascii.PcbDoc")).unwrap();
    let file = TempFile::new("hifive1_radial.PcbDoc");
    std::fs::write(file.path(), &src).unwrap();
    let (b, _) = AltiumImporter.import(file.path(), &ImportOptions::default()).unwrap();
    let radius: Vec<_> = b.dimensions.iter().filter(|d| d.kind == DimKind::Radius).collect();
    assert_eq!(radius.len(), 3, "hifive1 has three radial dimensions");
    for d in &radius {
        // The rim point is rounded to whole nanometres.
        let [c, r] = d.last;
        let len = ((r.x - c.x) as f64).hypot((r.y - c.y) as f64);
        assert!((len - 1_016_000.0).abs() < 2.0, "40 mil radius, got {len}");
    }
    let (bytes, report) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
    assert!(!report.losses.iter().any(|l| l.item.starts_with("dimension:")), "{:?}", report.losses);
    let orig = radials(&read_pcbdoc_bytes(&src).unwrap());
    let back = radials(&read_pcbdoc_bytes(&bytes).unwrap());
    assert_eq!(orig.len(), 3);
    // The export moves the board to its own origin, so compare relative to the first centre.
    let base = |v: &[Radial]| -> Vec<Radial> {
        let o = v[0].0;
        // ticad keeps arcs as three points, so an arc comes back a few nm off: compare to 0.1 um.
        let q = |v: i64| (v as f64 / 100.0).round() as i64;
        v.iter().map(|&(c, r, l)| ((q(c.0 - o.0), q(c.1 - o.1)), q(r), l)).collect()
    };
    assert_eq!(base(&back), base(&orig));
}

/// Pads keep their manual solder mask and paste expansions. Altium holds the expansion in
/// CSE/CPE; its ASCII save leaves the *_MANUAL keys at 0mil, so those are not enough.
#[test]
fn altium_pad_mask_expansions_round_trip() {
    let masks = |doc: &ticad_interop::import::altium::AltiumBoardDoc| -> Vec<(String, i64, String, i64)> {
        let mut v: Vec<_> = doc
            .pads
            .iter()
            .map(|p| {
                let get = |k: &str| {
                    p.properties.iter().find(|(key, _)| key == k).map(|(_, val)| val.trim().to_owned()).unwrap_or_default()
                };
                let nm = |mode: &str, k: &str| {
                    if mode == "Manual" {
                        (get(k).trim_end_matches("mil").parse::<f64>().unwrap() * 25_400.0 / 100.0).round() as i64
                    } else {
                        0
                    }
                };
                let (sm, pm) = (get("SOLDERMASKEXPANSIONMODE"), get("PASTEMASKEXPANSIONMODE"));
                let (cse, cpe) = (nm(&sm, "CSE"), nm(&pm, "CPE"));
                (sm, cse, pm, cpe)
            })
            .collect();
        v.sort();
        v
    };
    for board in ["fastino", "hifive1"] {
        let src = std::fs::read(altium_corpus_dir().join(format!("{board}/{board}.altium-ascii.PcbDoc"))).unwrap();
        let file = TempFile::new(&format!("{board}_pad_masks.PcbDoc"));
        std::fs::write(file.path(), &src).unwrap();
        let (b, _) = AltiumImporter.import(file.path(), &ImportOptions::default()).unwrap();
        let (bytes, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
        let orig = masks(&read_pcbdoc_bytes(&src).unwrap());
        assert!(orig.iter().any(|m| m.0 == "Manual" && m.1 != 0), "{board}: manual pad mask expansions");
        assert_eq!(masks(&read_pcbdoc_bytes(&bytes).unwrap()), orig, "{board} pad mask and paste expansions");
    }
}

/// Altium polygon cut-out regions (KIND=1) keep pours out; they are not copper. They come in
/// as pour-only rule areas (a component's in its footprint) and go back as cut-outs.
#[test]
fn altium_polygon_cutouts_round_trip() {
    let cutouts = |doc: &ticad_interop::import::altium::AltiumBoardDoc| -> Vec<(String, bool)> {
        let mut v: Vec<_> = doc
            .regions
            .iter()
            .chain(doc.shape_based_regions.iter())
            .filter(|r| r.kind == 1 && !r.is_keepout && r.common.layer != "KEEPOUT")
            .map(|r| (r.common.layer.clone(), r.common.component_index.is_some_and(|c| c >= 0)))
            .collect();
        v.sort();
        v
    };
    for (board, want) in [
        ("hifive1", vec![("MULTILAYER".to_owned(), false), ("TOP".to_owned(), false)]),
        ("fastino", vec![("TOP".to_owned(), true)]),
    ] {
        let src = std::fs::read(altium_corpus_dir().join(format!("{board}/{board}.altium-ascii.PcbDoc"))).unwrap();
        let file = TempFile::new(&format!("{board}_cutouts.PcbDoc"));
        std::fs::write(file.path(), &src).unwrap();
        let (b, report) = AltiumImporter.import(file.path(), &ImportOptions::default()).unwrap();
        let pour_only = |z: &ticad_model::Zone| {
            z.keepout.as_ref().is_some_and(|k| k.copperpour && !k.tracks && !k.vias && !k.pads)
        };
        let n = b.zones.iter().filter(|z| pour_only(z)).count()
            + b.footprints.iter().flat_map(|f| &f.zones).filter(|z| pour_only(z)).count();
        assert_eq!(n, want.len(), "{board} pour-only rule areas");
        if board == "hifive1" {
            assert!(
                format!("{:?}", report.entries()).contains("polygon cut-out on non-copper layer 'BOTTOMOVERLAY'"),
                "overlay cut-out reported"
            );
        }
        let (bytes, _) = write_pcbdoc_ascii(&b, &ExportOptions::default()).unwrap();
        let back = read_pcbdoc_bytes(&bytes).unwrap();
        assert_eq!(cutouts(&back), want, "{board} cut-outs written");
        // In place: the same outline vertices, to within rounding.
        let outlines = |doc: &ticad_interop::import::altium::AltiumBoardDoc| -> Vec<Vec<(i64, i64)>> {
            let mut v: Vec<Vec<(i64, i64)>> = doc
                .regions
                .iter()
                .chain(doc.shape_based_regions.iter())
                .filter(|r| r.kind == 1 && !r.is_keepout && (r.common.layer == "TOP" || r.common.layer == "MULTILAYER"))
                .map(|r| r.outline.iter().map(|v| (v.x_nm / 100, v.y_nm / 100)).collect())
                .collect();
            v.sort();
            v
        };
        assert_eq!(outlines(&back), outlines(&read_pcbdoc_bytes(&src).unwrap()), "{board} cut-out outlines");
    }
}

/// A KiCad footprint whose visible Value is empty reads with an empty text (the reader keeps
/// empty texts); that field text has no Altium counterpart and is not exported, while an empty
/// user text still is.
#[test]
fn altium_export_skips_empty_field_texts() {
    let font = r#"(effects (font (size 1 1) (thickness 0.15)))"#;
    let src = format!(
        r#"(kicad_pcb (version 20240108) (generator "test")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (37 "F.SilkS" user) (49 "F.Fab" user))
  (footprint "lib:R" (layer "F.Cu") (uuid "fp-1") (at 10 10)
    (property "Reference" "R1" (at 0 -1) (layer "F.SilkS") (uuid "t-ref") {font})
    (property "Value" "" (at 0 1) (layer "F.Fab") (uuid "t-val") {font})
    (fp_text user "" (at 0 2) (layer "F.SilkS") (uuid "t-user") {font})))"#
    );
    let board = ticad_model::read::from_sexpr(&ticad_sexpr::parse(&src).expect("parse")).expect("read");
    let fp = &board.footprints[0];
    let empty = fp
        .graphics
        .iter()
        .filter(|g| matches!(&g.geom, GraphicGeom::Text { item, .. } if item.text.is_empty()))
        .count();
    assert_eq!(empty, 2, "the reader keeps the empty Value and the empty user text");

    let (bytes, _) = write_pcbdoc_ascii(&board, &ExportOptions::default()).expect("export");
    let doc = read_pcbdoc_bytes(&bytes).expect("read export back");
    let texts: Vec<&str> = doc.texts.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(texts.iter().filter(|t| t.is_empty()).count(), 1, "only the user text: {texts:?}");
    assert!(texts.contains(&"R1"));
}
