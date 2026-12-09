//! Integration tests for the Altium Designer round trip (T4.222, REQ_LIB_190, REQ_LIB_191).
//!
//! Covers the full flow: import an Altium sample, edit it (move a part, route a net, add a via),
//! save and reopen in ticad's KiCad-format S-expression file, export ASCII PcbDoc, read that back
//! with the T4.082 reader, and import it again.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use ticad_interop::export::altium::writer::compute_workspace_offset;
use ticad_interop::export::{ExportOptions, ExporterRegistry};
use ticad_interop::import::altium::{read_pcbdoc_bytes, AltiumImporter};
use ticad_interop::import::{ImportOptions, Importer, ImporterRegistry};
use ticad_model::read::from_sexpr;
use ticad_model::{
    Board, DrillInfo, GraphicGeom, LayerId, NetId, Nm, Point, Shape, Track, TrackGeom,
    UnusedLayers, Via,
};
use ticad_sexpr::Sexpr;

/// Tolerance for coordinate comparisons after Altium 1/10,000 mil (2.54 nm) quantization.
const ALTIUM_UNIT_TOL_NM: Nm = 3;

fn corpus_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus/import/altium")
}

struct TempFile(PathBuf);

impl TempFile {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "ticad_altium_round_trip_{}_{name}",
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

fn save_and_reopen(board: &Board, tmp_name: &str) -> Board {
    let empty = Board::new();
    let empty_tree = Sexpr::list(vec![Sexpr::atom("kicad_pcb")]);
    let saved_tree = ticad_core::save::update_tree(&empty_tree, &empty, board);
    let saved_text = ticad_sexpr::to_compact(&saved_tree);

    let file = TempFile::new(tmp_name);
    std::fs::write(file.path(), saved_text.as_bytes()).expect("write saved kicad_pcb");
    let text = std::fs::read_to_string(file.path()).expect("read saved kicad_pcb");
    let parsed_tree = ticad_sexpr::parse(&text).expect("parse saved kicad_pcb");
    from_sexpr(&parsed_tree).expect("reload saved board")
}

fn edit_board(board: &mut Board) -> (String, Point, Point, Point) {
    // 1. Move a real component (not the synthetic altium:free_pads container).
    let fp_idx = board
        .footprints
        .iter()
        .position(|fp| fp.lib_id != "altium:free_pads" && !fp.reference.is_empty())
        .expect("board has at least one component footprint");
    let move_delta = Point::new(1_270_000, -508_000); // 50 mil right, 20 mil up in Y-down
    let moved_ref = board.footprints[fp_idx].reference.clone();
    board.footprints[fp_idx].pos = board.footprints[fp_idx].pos + move_delta;
    for pad in &mut board.footprints[fp_idx].pads {
        pad.pos = pad.pos + move_delta;
    }
    let moved_pos = board.footprints[fp_idx].pos;

    // 2. Pick an existing non-empty net, route a track, and add a via on it.
    let net_id = board
        .nets
        .iter()
        .enumerate()
        .find(|(idx, name)| *idx != 0 && !name.is_empty())
        .map(|(idx, _)| NetId(idx as u32))
        .expect("board has at least one named net");

    let track_a = Point::new(-5_080_000, -2_540_000);
    let track_b = Point::new(-2_540_000, -2_540_000);
    board.tracks.push(Track {
        geom: TrackGeom::Segment {
            a: track_a,
            b: track_b,
        },
        width: 254_000, // 10 mil
        layer: LayerId::F_CU,
        net: net_id,
        locked: false,
        uuid: "t4222-added-track-1".to_owned(),
    });

    board.vias.push(Via {
        pos: track_b,
        size: 635_000,  // 25 mil
        drill: 304_800, // 12 mil
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: net_id,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Default::default(),
        uuid: "t4222-added-via-1".to_owned(),
        drill_info: DrillInfo::default(),
    });

    (moved_ref, moved_pos, track_a, track_b)
}

fn assert_pt_near(actual: Point, expected: Point, offset: (Nm, Nm), label: &str) {
    // Export translates by (offset.0, offset.1) in Altium Y-up:
    // reimported.x = orig.x + offset.0; reimported.y = orig.y - offset.1
    let unshifted = Point::new(actual.x - offset.0, actual.y + offset.1);
    let dx = (unshifted.x - expected.x).abs();
    let dy = (unshifted.y - expected.y).abs();
    assert!(
        dx <= ALTIUM_UNIT_TOL_NM && dy <= ALTIUM_UNIT_TOL_NM,
        "{label}: expected {expected:?}, got {unshifted:?} (dx={dx} nm, dy={dy} nm)"
    );
}

fn net_name_map(board: &Board) -> BTreeMap<u32, String> {
    board
        .nets
        .iter()
        .enumerate()
        .map(|(idx, name)| (idx as u32, name.clone()))
        .collect()
}

fn outline_segments(board: &Board) -> Vec<(Point, Point)> {
    let mut segs = Vec::new();
    for g in &board.graphics {
        if g.layer != LayerId::EDGE_CUTS {
            continue;
        }
        match &g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) => segs.push((*a, *b)),
            GraphicGeom::Poly(pts) => {
                for i in 0..pts.len() {
                    let j = (i + 1) % pts.len();
                    segs.push((pts[i], pts[j]));
                }
            }
            GraphicGeom::Simple(Shape::Rect { a, b }) => {
                let p0 = *a;
                let p1 = Point::new(b.x, a.y);
                let p2 = *b;
                let p3 = Point::new(a.x, b.y);
                segs.push((p0, p1));
                segs.push((p1, p2));
                segs.push((p2, p3));
                segs.push((p3, p0));
            }
            _ => {}
        }
    }
    segs
}

// req: REQ_LIB_190
#[test]
fn req_lib_190_altium_round_trip_keeps_geometry() {
    let src = corpus_dir().join("edp_adapter/edp_adapter.PcbDoc");
    let in_copy = TempFile::new("edp_geom_in.PcbDoc");
    std::fs::copy(&src, in_copy.path()).expect("copy edp_adapter.PcbDoc");

    let imp_reg = ImporterRegistry::with_builtins();
    let (mut board, imp_report) = imp_reg
        .import_file(in_copy.path(), None, &ImportOptions::default())
        .expect("import edp_adapter.PcbDoc");
    assert_eq!(imp_report.format, "altium");

    // Edit: move a part, route a net, add a via.
    let (moved_ref, moved_pos, added_track_a, added_track_b) = edit_board(&mut board);

    // Save and reopen in ticad's format.
    let reopened = save_and_reopen(&board, "edp_geom_saved.kicad_pcb");
    let offset = compute_workspace_offset(&reopened);

    // Export ASCII PcbDoc.
    let out_pcbdoc = TempFile::new("edp_geom_out.PcbDoc");
    let exp_reg = ExporterRegistry::with_builtins();
    let exp_report = exp_reg
        .export_file(&reopened, out_pcbdoc.path(), Some("altium"), &ExportOptions::default())
        .expect("export altium ASCII PcbDoc");
    assert_eq!(exp_report.format, "altium");

    // Read back with T4.082 reader.
    let exported_bytes = std::fs::read(out_pcbdoc.path()).expect("read exported PcbDoc");
    let doc = read_pcbdoc_bytes(&exported_bytes).expect("read_pcbdoc_bytes on exported file");
    let expected_components = reopened
        .footprints
        .iter()
        .filter(|fp| fp.lib_id != "altium:free_pads")
        .count();
    assert_eq!(doc.components.len(), expected_components);
    assert_eq!(doc.vias.len(), reopened.vias.len());

    // Re-import the exported ASCII PcbDoc.
    let (reimported, reimp_report) = AltiumImporter
        .import(out_pcbdoc.path(), &ImportOptions::default())
        .expect("re-import exported ASCII PcbDoc");
    assert_eq!(reimp_report.format, "altium");

    // 1. Counts match.
    let re_components: Vec<_> = reimported
        .footprints
        .iter()
        .filter(|fp| fp.lib_id != "altium:free_pads")
        .collect();
    let orig_components: Vec<_> = reopened
        .footprints
        .iter()
        .filter(|fp| fp.lib_id != "altium:free_pads")
        .collect();
    assert_eq!(re_components.len(), orig_components.len(), "component count");

    let orig_pads: usize = reopened.footprints.iter().map(|fp| fp.pads.len()).sum();
    let re_pads: usize = reimported.footprints.iter().map(|fp| fp.pads.len()).sum();
    assert_eq!(re_pads, orig_pads, "pad count");
    assert_eq!(reimported.vias.len(), reopened.vias.len(), "via count");
    assert_eq!(reimported.tracks.len(), reopened.tracks.len(), "track count");

    // 2. Nets match exactly (by name set).
    let orig_net_names: BTreeSet<String> = reopened
        .nets
        .iter()
        .enumerate()
        .filter(|(idx, name)| *idx != 0 && !name.is_empty())
        .map(|(_, name)| name.clone())
        .collect();
    let re_net_names: BTreeSet<String> = reimported
        .nets
        .iter()
        .enumerate()
        .filter(|(idx, name)| *idx != 0 && !name.is_empty())
        .map(|(_, name)| name.clone())
        .collect();
    assert_eq!(re_net_names, orig_net_names, "net names");

    // 3. Component positions, angles, and pad positions/nets match within one Altium unit.
    let orig_nets = net_name_map(&reopened);
    let re_nets = net_name_map(&reimported);
    let re_by_ref: BTreeMap<&str, _> = re_components
        .iter()
        .map(|fp| (fp.reference.as_str(), *fp))
        .collect();
    for orig_fp in &orig_components {
        let re_fp = re_by_ref
            .get(orig_fp.reference.as_str())
            .unwrap_or_else(|| panic!("missing component {}", orig_fp.reference));
        assert_pt_near(
            re_fp.pos,
            orig_fp.pos,
            offset,
            &format!("component {} pos", orig_fp.reference),
        );
        let da = (re_fp.angle - orig_fp.angle).abs();
        assert!(
            da < 1e-4 || (da - 360.0).abs() < 1e-4,
            "component {} angle mismatch: orig={}, re={}",
            orig_fp.reference,
            orig_fp.angle,
            re_fp.angle
        );
        assert_eq!(re_fp.pads.len(), orig_fp.pads.len(), "pad count for {}", orig_fp.reference);
        let mut orig_pads_sorted: Vec<_> = orig_fp
            .pads
            .iter()
            .map(|p| {
                (
                    p.number.as_str(),
                    p.pos.x,
                    p.pos.y,
                    orig_nets.get(&p.net.0).cloned().unwrap_or_default(),
                )
            })
            .collect();
        let mut re_pads_sorted: Vec<_> = re_fp
            .pads
            .iter()
            .map(|p| {
                (
                    p.number.as_str(),
                    p.pos.x - offset.0,
                    p.pos.y + offset.1,
                    re_nets.get(&p.net.0).cloned().unwrap_or_default(),
                )
            })
            .collect();
        orig_pads_sorted.sort();
        re_pads_sorted.sort();
        for (op, rp) in orig_pads_sorted.iter().zip(re_pads_sorted.iter()) {
            assert_eq!(rp.0, op.0, "pad number on {}", orig_fp.reference);
            assert!(
                (rp.1 - op.1).abs() <= ALTIUM_UNIT_TOL_NM
                    && (rp.2 - op.2).abs() <= ALTIUM_UNIT_TOL_NM,
                "pad {} on {} pos mismatch: orig=({}, {}), re=({}, {})",
                op.0,
                orig_fp.reference,
                op.1,
                op.2,
                rp.1,
                rp.2
            );
            assert_eq!(rp.3, op.3, "pad {} on {} net mismatch", op.0, orig_fp.reference);
        }
    }
    // Specifically verify the moved component is at its edited position.
    let re_moved = re_by_ref
        .get(moved_ref.as_str())
        .expect("moved component present");
    assert_pt_near(re_moved.pos, moved_pos, offset, "moved component pos");

    // 4. Vias match in position, size, drill, and net name.
    let mut orig_vias: Vec<_> = reopened
        .vias
        .iter()
        .map(|v| {
            (
                v.pos.x,
                v.pos.y,
                v.size,
                v.drill,
                orig_nets.get(&v.net.0).cloned().unwrap_or_default(),
            )
        })
        .collect();
    let mut re_vias: Vec<_> = reimported
        .vias
        .iter()
        .map(|v| {
            (
                v.pos.x - offset.0,
                v.pos.y + offset.1,
                v.size,
                v.drill,
                re_nets.get(&v.net.0).cloned().unwrap_or_default(),
            )
        })
        .collect();
    orig_vias.sort();
    re_vias.sort();
    assert_eq!(re_vias.len(), orig_vias.len());
    for (i, (re_v, orig_v)) in re_vias.iter().zip(orig_vias.iter()).enumerate() {
        assert!(
            (re_v.0 - orig_v.0).abs() <= ALTIUM_UNIT_TOL_NM
                && (re_v.1 - orig_v.1).abs() <= ALTIUM_UNIT_TOL_NM,
            "via {i} pos mismatch: orig=({}, {}), re=({}, {})",
            orig_v.0,
            orig_v.1,
            re_v.0,
            re_v.1
        );
        assert!(
            (re_v.2 - orig_v.2).abs() <= ALTIUM_UNIT_TOL_NM,
            "via {i} size mismatch: orig={}, re={}",
            orig_v.2,
            re_v.2
        );
        assert!(
            (re_v.3 - orig_v.3).abs() <= ALTIUM_UNIT_TOL_NM,
            "via {i} drill mismatch: orig={}, re={}",
            orig_v.3,
            re_v.3
        );
        assert_eq!(re_v.4, orig_v.4, "via {i} net mismatch");
    }
    // Confirm the newly added via is present at track_b.
    assert!(
        reimported.vias.iter().any(|v| {
            let ux = v.pos.x - offset.0;
            let uy = v.pos.y + offset.1;
            (ux - added_track_b.x).abs() <= ALTIUM_UNIT_TOL_NM
                && (uy - added_track_b.y).abs() <= ALTIUM_UNIT_TOL_NM
        }),
        "added via not found after round trip"
    );

    // 5. Tracks match in endpoints, layer, width, and net name (including the added track).
    let track_key = |t: &Track, nets: &BTreeMap<u32, String>, off: (Nm, Nm)| {
        let (a, b) = t.endpoints();
        let mut p1 = (a.x - off.0, a.y + off.1);
        let mut p2 = (b.x - off.0, b.y + off.1);
        if p2 < p1 {
            std::mem::swap(&mut p1, &mut p2);
        }
        (
            t.layer.0,
            nets.get(&t.net.0).cloned().unwrap_or_default(),
            p1,
            p2,
            t.width,
        )
    };
    let mut orig_tracks: Vec<_> = reopened
        .tracks
        .iter()
        .map(|t| track_key(t, &orig_nets, (0, 0)))
        .collect();
    let mut re_tracks: Vec<_> = reimported
        .tracks
        .iter()
        .map(|t| track_key(t, &re_nets, offset))
        .collect();
    orig_tracks.sort();
    re_tracks.sort();
    assert_eq!(re_tracks.len(), orig_tracks.len());
    for (i, (re_t, orig_t)) in re_tracks.iter().zip(orig_tracks.iter()).enumerate() {
        assert_eq!(re_t.0, orig_t.0, "track {i} layer");
        assert_eq!(re_t.1, orig_t.1, "track {i} net");
        assert!(
            (re_t.2 .0 - orig_t.2 .0).abs() <= ALTIUM_UNIT_TOL_NM
                && (re_t.2 .1 - orig_t.2 .1).abs() <= ALTIUM_UNIT_TOL_NM
                && (re_t.3 .0 - orig_t.3 .0).abs() <= ALTIUM_UNIT_TOL_NM
                && (re_t.3 .1 - orig_t.3 .1).abs() <= ALTIUM_UNIT_TOL_NM,
            "track {i} endpoints mismatch: orig={:?}..{:?}, re={:?}..{:?}",
            orig_t.2,
            orig_t.3,
            re_t.2,
            re_t.3
        );
        assert!(
            (re_t.4 - orig_t.4).abs() <= ALTIUM_UNIT_TOL_NM,
            "track {i} width mismatch: orig={}, re={}",
            orig_t.4,
            re_t.4
        );
    }
    assert!(
        reimported.tracks.iter().any(|t| {
            let (a, b) = t.endpoints();
            let ua = Point::new(a.x - offset.0, a.y + offset.1);
            let ub = Point::new(b.x - offset.0, b.y + offset.1);
            ((ua.x - added_track_a.x).abs() <= ALTIUM_UNIT_TOL_NM
                && (ua.y - added_track_a.y).abs() <= ALTIUM_UNIT_TOL_NM
                && (ub.x - added_track_b.x).abs() <= ALTIUM_UNIT_TOL_NM
                && (ub.y - added_track_b.y).abs() <= ALTIUM_UNIT_TOL_NM)
                || ((ub.x - added_track_a.x).abs() <= ALTIUM_UNIT_TOL_NM
                    && (ub.y - added_track_a.y).abs() <= ALTIUM_UNIT_TOL_NM
                    && (ua.x - added_track_b.x).abs() <= ALTIUM_UNIT_TOL_NM
                    && (ua.y - added_track_b.y).abs() <= ALTIUM_UNIT_TOL_NM)
        }),
        "added track not found after round trip"
    );

    // 6. Board outline segments match within one Altium unit.
    let mut orig_outline: Vec<_> = outline_segments(&reopened)
        .into_iter()
        .map(|(a, b)| {
            let mut p1 = (a.x, a.y);
            let mut p2 = (b.x, b.y);
            if p2 < p1 {
                std::mem::swap(&mut p1, &mut p2);
            }
            (p1, p2)
        })
        .collect();
    let mut re_outline: Vec<_> = outline_segments(&reimported)
        .into_iter()
        .map(|(a, b)| {
            let mut p1 = (a.x - offset.0, a.y + offset.1);
            let mut p2 = (b.x - offset.0, b.y + offset.1);
            if p2 < p1 {
                std::mem::swap(&mut p1, &mut p2);
            }
            (p1, p2)
        })
        .collect();
    orig_outline.sort();
    re_outline.sort();
    assert!(!orig_outline.is_empty(), "board must have an outline");
    assert_eq!(re_outline.len(), orig_outline.len(), "outline segment count");
    for (i, (re_s, orig_s)) in re_outline.iter().zip(orig_outline.iter()).enumerate() {
        assert!(
            (re_s.0 .0 - orig_s.0 .0).abs() <= ALTIUM_UNIT_TOL_NM
                && (re_s.0 .1 - orig_s.0 .1).abs() <= ALTIUM_UNIT_TOL_NM
                && (re_s.1 .0 - orig_s.1 .0).abs() <= ALTIUM_UNIT_TOL_NM
                && (re_s.1 .1 - orig_s.1 .1).abs() <= ALTIUM_UNIT_TOL_NM,
            "outline segment {i} mismatch: orig={orig_s:?}, re={re_s:?}"
        );
    }
}

// req: REQ_LIB_191
#[test]
fn req_lib_191_altium_round_trip_keeps_identities() {
    let src = corpus_dir().join("edp_adapter/edp_adapter.PcbDoc");
    let in_copy = TempFile::new("edp_ident_in.PcbDoc");
    std::fs::copy(&src, in_copy.path()).expect("copy edp_adapter.PcbDoc");

    // Read the original Altium file directly with the T4.082 reader to capture original identities.
    let orig_bytes = std::fs::read(in_copy.path()).expect("read original PcbDoc");
    let orig_doc = read_pcbdoc_bytes(&orig_bytes).expect("parse original PcbDoc");
    assert!(!orig_doc.components.is_empty());

    let mut orig_identities: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for comp in &orig_doc.components {
        let desig = comp
            .get("SOURCEDESIGNATOR")
            .or_else(|| comp.get("DESIGNATOR"))
            .expect("component has designator")
            .to_owned();
        let mut props = BTreeMap::new();
        for (k, v) in &comp.properties {
            if k == "UNIQUEID" || k.starts_with("SOURCE") {
                props.insert(k.clone(), v.clone());
            }
        }
        assert!(
            !props.is_empty(),
            "expected UNIQUEID or SOURCE* on component {desig}"
        );
        orig_identities.insert(desig, props);
    }

    // Import -> edit -> save & reopen -> export ASCII PcbDoc -> read back & re-import.
    let (mut board, _) = AltiumImporter
        .import(in_copy.path(), &ImportOptions::default())
        .expect("import edp_adapter.PcbDoc");
    edit_board(&mut board);
    let reopened = save_and_reopen(&board, "edp_ident_saved.kicad_pcb");

    let out_pcbdoc = TempFile::new("edp_ident_out.PcbDoc");
    ExporterRegistry::with_builtins()
        .export_file(&reopened, out_pcbdoc.path(), Some("altium"), &ExportOptions::default())
        .expect("export altium ASCII PcbDoc");

    let exported_bytes = std::fs::read(out_pcbdoc.path()).expect("read exported PcbDoc");
    let exported_doc = read_pcbdoc_bytes(&exported_bytes).expect("read exported PcbDoc with T4.082");

    // Every component in the exported PcbDoc has the exact same UNIQUEID and SOURCE* properties
    // as in the original file.
    assert_eq!(exported_doc.components.len(), orig_doc.components.len());
    for comp in &exported_doc.components {
        let desig = comp
            .get("SOURCEDESIGNATOR")
            .or_else(|| comp.get("DESIGNATOR"))
            .expect("exported component has designator");
        let expected = orig_identities
            .get(desig)
            .unwrap_or_else(|| panic!("unexpected component {desig} in exported PcbDoc"));
        let mut actual = BTreeMap::new();
        for (k, v) in &comp.properties {
            if k == "UNIQUEID" || k.starts_with("SOURCE") {
                actual.insert(k.clone(), v.clone());
            }
        }
        assert_eq!(
            &actual, expected,
            "component {desig} UNIQUEID/SOURCE* properties changed on export"
        );
    }

    // Re-import the exported file and verify identities remain intact and hidden on footprints.
    let (reimported, _) = AltiumImporter
        .import(out_pcbdoc.path(), &ImportOptions::default())
        .expect("re-import exported ASCII PcbDoc");
    for fp in &reimported.footprints {
        if fp.lib_id == "altium:free_pads" {
            continue;
        }
        let expected = orig_identities
            .get(fp.reference.as_str())
            .unwrap_or_else(|| panic!("unexpected footprint {} after re-import", fp.reference));
        let mut actual = BTreeMap::new();
        for f in &fp.fields {
            if let Some(key) = f.name.strip_prefix("altium:")
                && (key == "UNIQUEID" || key.starts_with("SOURCE"))
            {
                assert!(
                    !f.visible,
                    "footprint {} identity field {} must remain hidden",
                    fp.reference, f.name
                );
                actual.insert(key.to_owned(), f.text.clone());
            }
        }
        assert_eq!(
            &actual, expected,
            "footprint {} altium:* identities changed after re-import",
            fp.reference
        );
    }
}
