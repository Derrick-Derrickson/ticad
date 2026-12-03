use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::commands::registry;
use ticad_edit::measure_objects::{measure_selected_distance, ObjectDistance};
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_geom::index::{pad_prims, track_prims};
use ticad_geom::prim::{gap, Prim, P};
use ticad_model::{
    mm_f64, Board, LayerId, LayerSet, NetId, Pad, PadKind, PadShape, Point, Track, TrackGeom,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_measure_objects_{}_{}_{}",
            std::process::id(),
            tag,
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn copy_corpus_board(tag: &str) -> (TempDir, PathBuf) {
    let src_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|a| a.join("corpus/boards/pic_programmer"))
        .find(|p| p.is_dir())
        .expect("corpus board not found");
    let dir = TempDir::new(tag);
    for entry in std::fs::read_dir(&src_dir).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), dir.0.join(entry.file_name())).unwrap();
        }
    }
    let board = dir.0.join("pic_programmer.kicad_pcb");
    (dir, board)
}

fn parse_metric_mm(reply_text: &str, key: &str) -> f64 {
    let line = reply_text
        .lines()
        .find(|l| l.starts_with(key))
        .unwrap_or_else(|| panic!("missing key '{key}' in:\n{reply_text}"));
    let val = line
        .strip_prefix(key)
        .unwrap()
        .trim()
        .trim_end_matches("mm")
        .trim();
    val.parse::<f64>()
        .unwrap_or_else(|e| panic!("bad float '{val}' for '{key}': {e}"))
}

fn make_round_pad(template: &Pad, uuid: &str, pos: Point, diameter_nm: i64, layer: LayerId) -> Pad {
    let mut p = template.clone();
    p.uuid = uuid.into();
    p.number = "1".into();
    p.kind = PadKind::Smd;
    p.shape = PadShape::Circle;
    p.pos = pos;
    p.size = (diameter_nm, diameter_nm);
    p.layers = LayerSet::single(layer);
    p
}

fn make_track(uuid: &str, a: Point, b: Point, width_nm: i64, layer: LayerId) -> Track {
    Track {
        geom: TrackGeom::Segment { a, b },
        width: width_nm,
        layer,
        net: NetId(1),
        locked: false,
        uuid: uuid.into(),
    }
}

// req: REQ_UI_141
#[test]
fn req_ui_141_minimum_edge_to_edge_between_selected() {
    let (_dir, board_path) = copy_corpus_board("req_ui_141");
    let reg = Arc::new(registry());
    let mut engine = Engine::new();
    engine.open(&board_path).unwrap();
    engine.set_dispatch(reg.clone());

    // 1. Synthetic board (cloned templates from corpus): round pad to track, and zone to via,
    // compared against exact geometry kernel `gap`.
    let mut b = Board::default();
    let cb = engine.board().unwrap();

    let pad = make_round_pad(
        &cb.footprints[0].pads[0],
        "pad-1",
        Point::new(0, 0),
        mm_f64(2.0),
        LayerId::F_CU,
    );
    let mut fp = cb.footprints[0].clone();
    fp.uuid = "fp-1".into();
    fp.reference = "U1".into();
    fp.layer = LayerId::F_CU;
    fp.pads = vec![pad.clone()];
    fp.graphics.clear();
    b.footprints.push(fp);

    let track = make_track(
        "trk-1",
        Point::new(mm_f64(4.0), mm_f64(-2.0)),
        Point::new(mm_f64(4.0), mm_f64(2.0)),
        mm_f64(1.0),
        LayerId::F_CU,
    );
    b.tracks.push(track.clone());

    // Kernel gap between round pad (r = 1.0 mm at (0,0)) and track (x = 4.0 mm, half-width = 0.5 mm):
    // 4.0 - 1.0 - 0.5 = 2.5 mm.
    let pad_p = &pad_prims(&pad)[0];
    let trk_p = &track_prims(&track)[0];
    let kernel_pad_trk = gap(pad_p, trk_p);
    assert!((kernel_pad_trk - mm_f64(2.5) as f64).abs() < 1.0);

    let d_pad_trk: ObjectDistance =
        measure_selected_distance(&b, "pad-1", "trk-1").expect("pad to track distance");
    assert!(
        (d_pad_trk.edge_to_edge_nm - kernel_pad_trk).abs() < 1e-6,
        "expected {}, got {}",
        kernel_pad_trk,
        d_pad_trk.edge_to_edge_nm
    );
    assert!(d_pad_trk.shares_layer);
    assert_eq!(d_pad_trk.closest_a, Point::new(mm_f64(1.0), 0));
    assert_eq!(d_pad_trk.closest_b, Point::new(mm_f64(3.5), 0));

    // Zone to via on B.Cu:
    let mut via = cb.vias[0].clone();
    via.uuid = "via-1".into();
    via.pos = Point::new(mm_f64(12.0), mm_f64(2.0));
    via.size = mm_f64(1.0);
    via.drill = mm_f64(0.5);
    via.layers = (LayerId::F_CU, LayerId::B_CU);
    b.vias.push(via.clone());

    let fill_pts = vec![
        Point::new(mm_f64(6.0), 0),
        Point::new(mm_f64(10.0), 0),
        Point::new(mm_f64(10.0), mm_f64(4.0)),
        Point::new(mm_f64(6.0), mm_f64(4.0)),
    ];
    let mut zone = cb.zones[0].clone();
    zone.uuid = "zone-1".into();
    zone.layers = LayerSet::single(LayerId::B_CU);
    zone.outline = vec![fill_pts.clone()];
    zone.fills = Arc::new(vec![(LayerId::B_CU, fill_pts.clone())]);
    b.zones.push(zone);

    let zone_prim = Prim::Poly {
        pts: fill_pts.iter().map(|p| P::from(*p)).collect(),
    };
    let via_prim = Prim::cap(via.pos, via.pos, via.size / 2);
    let kernel_zone_via = gap(&zone_prim, &via_prim);
    // x from 10.0 to 12.0 with via radius 0.5 -> 1.5 mm.
    assert!((kernel_zone_via - mm_f64(1.5) as f64).abs() < 1.0);

    let d_zone_via =
        measure_selected_distance(&b, "zone-1", "via-1").expect("zone to via distance");
    assert!(
        (d_zone_via.edge_to_edge_nm - kernel_zone_via).abs() < 1e-6,
        "expected {}, got {}",
        kernel_zone_via,
        d_zone_via.edge_to_edge_nm
    );
    assert!(d_zone_via.shares_layer);
    assert_eq!(d_zone_via.closest_a, Point::new(mm_f64(10.0), mm_f64(2.0)));
    assert_eq!(d_zone_via.closest_b, Point::new(mm_f64(11.5), mm_f64(2.0)));

    // 2. Corpus board via `inspect.distance` on selected round pad and track.
    let (pad_uuid, trk_uuid, expected_gap_nm) = {
        let cb = engine.board().unwrap();
        let pad = cb
            .footprints
            .iter()
            .flat_map(|f| f.pads.iter())
            .find(|p| p.shape == PadShape::Circle && p.layers.contains(LayerId::F_CU))
            .expect("round pad on F.Cu in pic_programmer");
        let trk = cb
            .tracks
            .iter()
            .find(|t| t.layer == LayerId::F_CU)
            .expect("track on F.Cu in pic_programmer");
        let pp = pad_prims(pad);
        let tp = track_prims(trk);
        let mut best = f64::INFINITY;
        for a in &pp {
            for b in &tp {
                best = best.min(gap(a, b));
            }
        }
        (pad.uuid.clone(), trk.uuid.clone(), best)
    };

    reg.selection()
        .replace([pad_uuid.clone(), trk_uuid.clone()]);
    let reply = engine.invoke("inspect.distance", Params::new());
    assert!(!reply.is_error, "inspect.distance failed: {}", reply.text);
    let reported_mm = parse_metric_mm(&reply.text, "edge_to_edge:");
    assert!(
        (reported_mm * 1_000_000.0 - expected_gap_nm).abs() <= 1.5,
        "reported {reported_mm} mm != kernel {} nm",
        expected_gap_nm
    );
}

// req: REQ_BRD_229
#[test]
fn req_brd_229_edge_to_edge_and_centre_to_centre() {
    let (_dir, board_path) = copy_corpus_board("req_brd_229");
    let reg = Arc::new(registry());
    let mut engine = Engine::new();
    engine.open(&board_path).unwrap();
    engine.set_dispatch(reg.clone());

    let (f_pad_uuid, f_trk_uuid, b_only_uuid) = {
        let cb = engine.board().unwrap();
        let f_pad = cb
            .footprints
            .iter()
            .flat_map(|f| f.pads.iter())
            .find(|p| p.layers.contains(LayerId::F_CU) && !p.layers.contains(LayerId::B_CU))
            .unwrap_or_else(|| &cb.footprints[0].pads[0]);
        let f_trk = cb
            .tracks
            .iter()
            .find(|t| t.layer == LayerId::F_CU)
            .expect("F.Cu track");
        let b_trk = cb
            .tracks
            .iter()
            .find(|t| t.layer == LayerId::B_CU)
            .expect("B.Cu track");
        (f_pad.uuid.clone(), f_trk.uuid.clone(), b_trk.uuid.clone())
    };

    // Error when fewer than 2 objects selected.
    reg.selection().replace([f_pad_uuid.clone()]);
    let err_reply = engine.invoke("inspect.distance", Params::new());
    assert!(err_reply.is_error, "expected error with 1 selected object");

    // Same-layer measurement: check both edge_to_edge and centre_to_centre, and overlay points.
    reg.selection()
        .replace([f_pad_uuid.clone(), f_trk_uuid.clone()]);
    let direct = {
        let cb = engine.board().unwrap();
        measure_selected_distance(cb, &f_pad_uuid, &f_trk_uuid).unwrap()
    };
    let overlay = direct.overlay();
    assert!(
        !overlay.primitives.is_empty(),
        "overlay should contain closest-point primitives"
    );

    let reply = engine.invoke("inspect.distance", Params::new());
    assert!(!reply.is_error, "{}", reply.text);
    let edge_mm = parse_metric_mm(&reply.text, "edge_to_edge:");
    let centre_mm = parse_metric_mm(&reply.text, "centre_to_centre:");
    assert!((edge_mm * 1_000_000.0 - direct.edge_to_edge_nm).abs() <= 1.5);
    assert!((centre_mm * 1_000_000.0 - direct.centre_to_centre_nm).abs() <= 1.5);
    assert!(reply.text.contains("closest_a:"));
    assert!(reply.text.contains("closest_b:"));

    // Verify tl and MCP see the exact same command and numbers.
    let spec = reg.get("inspect.distance").expect("inspect.distance spec");
    assert!(spec.read_only);
    assert_eq!(ticad_mcp::generated::tool_name(spec), "inspect_distance");
    let tl_line = ticad_edit::tl::format_line(&reg, "inspect.distance", &Params::new()).unwrap();
    assert_eq!(tl_line, "inspect.distance");

    // Cross-layer measurement: F.Cu track vs B.Cu track -> still measures in 2D XY and includes note.
    reg.selection()
        .replace([f_trk_uuid.clone(), b_only_uuid.clone()]);
    let cross_reply = engine.invoke("inspect.distance", Params::new());
    assert!(!cross_reply.is_error, "{}", cross_reply.text);
    assert!(
        cross_reply.text.to_lowercase().contains("share no layer"),
        "expected cross-layer note in:\n{}",
        cross_reply.text
    );
    let _ = parse_metric_mm(&cross_reply.text, "edge_to_edge:");
    let _ = parse_metric_mm(&cross_reply.text, "centre_to_centre:");
}
