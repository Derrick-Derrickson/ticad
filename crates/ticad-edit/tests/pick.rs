use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::appearance::Appearance;
use ticad_edit::pick::{pick, Filter};
use ticad_engine::Engine;
use ticad_model::{
    annot::TextItem,
    board::{DrillInfo, PadKind, PadShape, Track, TrackGeom, UnusedLayers, Via, Zone, ZoneConnection},
    item::ItemKind,
    padstack::Padstack,
    LayerId, LayerSet, NetId, Point,
};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_pick_test_{}_{}_{:?}",
            name,
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self { path: dir }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn corpus_board_src() -> PathBuf {
    let rel = "corpus/boards/pic_programmer/pic_programmer.kicad_pcb";
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    here.ancestors()
        .map(|a| a.join(rel))
        .find(|p| p.exists())
        .expect("corpus board not found")
}

fn open_corpus_copy(name: &str) -> (TempDir, Engine) {
    let dir = TempDir::new(name);
    let dst = dir.path.join("pic_programmer.kicad_pcb");
    fs::copy(corpus_board_src(), &dst).unwrap();

    let mut e = Engine::new();
    e.open(&dst).unwrap();
    (dir, e)
}

// req: REQ_UI_107
#[test]
fn req_ui_107_click_selects_most_likely_object() {
    let (_dir, e) = open_corpus_copy("req_ui_107");
    let snap0 = e.snapshot().unwrap();
    let board0 = &snap0.board;

    // 1) Pick a track and a footprint pad from the corpus board to build our overlapping cases.
    let track = board0
        .tracks
        .iter()
        .find(|t| t.layer == LayerId::F_CU && !t.locked && matches!(t.geom, TrackGeom::Segment { .. }))
        .expect("corpus board has an unlocked F.Cu segment track")
        .clone();
    let (ta, tb) = track.endpoints();
    let via_pos = Point::new((ta.x + tb.x) / 2, (ta.y + tb.y) / 2);

    let (fp_idx, fp) = board0
        .footprints
        .iter()
        .enumerate()
        .find(|(_, f)| f.layer == LayerId::F_CU && !f.locked && !f.pads.is_empty())
        .expect("corpus board has an unlocked F.Cu footprint with pads");
    let pad = fp.pads[0].clone();
    let pad_pos = pad.pos;

    // Find a footprint on F.Cu with a non-copper graphic (e.g. F.SilkS or F.CrtYd) at a point
    // away from its pads, and place a board TextItem at that point.
    let (text_fp_idx, text_pos) = board0
        .footprints
        .iter()
        .enumerate()
        .find_map(|(i, f)| {
            if f.layer != LayerId::F_CU || f.locked {
                return None;
            }
            for (_, g) in f.board_graphics() {
                if g.layer != LayerId::F_SILKS && g.layer != LayerId::F_CRTYD {
                    continue;
                }
                let bb = ticad_model::geom::graphic_bbox(g);
                if bb.is_empty() {
                    continue;
                }
                let pt = match g.geom {
                    ticad_model::board::GraphicGeom::Simple(ticad_model::board::Shape::Segment { a, b }) => {
                        Point::new((a.x + b.x) / 2, (a.y + b.y) / 2)
                    }
                    ticad_model::board::GraphicGeom::Simple(ticad_model::board::Shape::Rect { a, b }) => {
                        Point::new(a.x, (a.y + b.y) / 2)
                    }
                    _ => continue,
                };
                let clear_of_pads = f.pads.iter().all(|p| {
                    (p.pos.x - pt.x).abs() > 1_000_000 || (p.pos.y - pt.y).abs() > 1_000_000
                });
                if clear_of_pads {
                    return Some((i, pt));
                }
            }
            None
        })
        .expect("corpus board has an F.Cu footprint graphic clear of pads");

    // Modify a copy of the board.
    let mut next_board = (**board0).clone();
    let via_uuid = "test-via-on-track".to_string();
    next_board.vias.push(Via {
        pos: via_pos,
        size: 800_000,
        drill: 400_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: track.net,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        uuid: via_uuid.clone(),
        drill_info: DrillInfo::default(),
    });

    // Add a filled zone on F.Cu covering `pad_pos` so we have a guaranteed pad-in-zone overlap.
    let zone_uuid = "test-zone-under-pad".to_string();
    let half = 5_000_000;
    let ring = vec![
        Point::new(pad_pos.x - half, pad_pos.y - half),
        Point::new(pad_pos.x + half, pad_pos.y - half),
        Point::new(pad_pos.x + half, pad_pos.y + half),
        Point::new(pad_pos.x - half, pad_pos.y + half),
    ];
    let zone = Zone {
        net: NetId::NONE,
        layers: LayerSet::single(LayerId::F_CU),
        name: String::new(),
        priority: 0,
        outline: vec![ring.clone()],
        fills: Arc::new(vec![(LayerId::F_CU, ring)]),
        clearance: 200_000,
        min_thickness: 200_000,
        thermal_gap: 200_000,
        thermal_bridge_width: 200_000,
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 0,
        min_island_area: 0.0,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: zone_uuid.clone(),
    };
    next_board.zones.push(zone);

    // Add a board-level TextItem on F.SilkS at `text_pos` overlapping `fp`.
    let text_uuid = "test-text-on-fp".to_string();
    let text = TextItem {
        uuid: text_uuid.clone(),
        layer: LayerId::F_SILKS,
        at: text_pos,
        text: "U_TEST".to_string(),
        size: (1_000_000, 1_000_000),
        thickness: 150_000,
        ..Default::default()
    };
    next_board.texts.push(text);

    // Case D setup: 0.8 mm via (bbox 0.64 mm²) at the end of a short 2.0 mm x 0.25 mm horizontal
    // stub track (bbox ~0.56 mm² < via bbox).
    let stub_start = Point::new(500_000_000, 500_000_000);
    let stub_via_pos = Point::new(502_000_000, 500_000_000);
    let stub_track_uuid = "test-short-stub-track".to_string();
    let stub_via_uuid = "test-via-on-short-stub".to_string();
    next_board.tracks.push(Track {
        geom: TrackGeom::Segment { a: stub_start, b: stub_via_pos },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId::NONE,
        locked: false,
        uuid: stub_track_uuid.clone(),
    });
    next_board.vias.push(Via {
        pos: stub_via_pos,
        size: 800_000,
        drill: 400_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        uuid: stub_via_uuid.clone(),
        drill_info: DrillInfo::default(),
    });

    // Case E setup: 1.0 x 1.5 mm SMD pad (1.5 mm²) where a short 3.0 mm x 0.25 mm horizontal
    // track (bbox ~0.81 mm² < pad bbox) ends.
    let short_pad_pos = Point::new(520_000_000, 500_000_000);
    let short_pad_track_start = Point::new(517_000_000, 500_000_000);
    let short_pad_track_uuid = "test-short-track-to-pad".to_string();
    let short_pad_uuid = "test-smd-pad-short-track".to_string();
    let mut short_pad = pad.clone();
    short_pad.kind = PadKind::Smd;
    short_pad.shape = PadShape::Rect;
    short_pad.pos = short_pad_pos;
    short_pad.angle = 0.0;
    short_pad.size = (1_000_000, 1_500_000);
    short_pad.drill = None;
    short_pad.layers = LayerSet::single(LayerId::F_CU);
    short_pad.padstack = Padstack::default();
    short_pad.uuid = short_pad_uuid.clone();
    let mut short_fp = fp.clone();
    short_fp.pos = short_pad_pos;
    short_fp.layer = LayerId::F_CU;
    short_fp.locked = false;
    short_fp.pads = vec![short_pad];
    short_fp.graphics.clear();
    short_fp.barcodes.clear();
    short_fp.zones.clear();
    short_fp.uuid = "test-fp-short-pad".to_string();
    let short_fp_idx = next_board.footprints.len();
    next_board.footprints.push(short_fp);
    next_board.tracks.push(Track {
        geom: TrackGeom::Segment { a: short_pad_track_start, b: short_pad_pos },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId::NONE,
        locked: false,
        uuid: short_pad_track_uuid.clone(),
    });

    // Apply via Engine::replace_board or write & reopen? Let's check if we can build a Snapshot
    // directly or use Engine. Using Snapshot::new with ItemIndex::build is also valid, or let's
    // test with a Snapshot that has the pipeline index attached.
    let snap = ticad_core::Snapshot::new(1, Arc::new(next_board));
    let app = Appearance::default();
    let filter = Filter::default();
    let radius = 250_000; // 0.25 mm

    // Table of overlapping cases:
    // Case A: via on track -> Via before Track
    let via_hits = pick(via_pos, radius, &filter, &app, &snap);
    assert!(!via_hits.is_empty(), "via_on_track should yield candidates");
    assert_eq!(via_hits[0].kind, ItemKind::Via, "via should rank first over track: {via_hits:?}");
    assert_eq!(via_hits[0].uuid, via_uuid);
    assert!(
        via_hits.iter().any(|c| c.kind == ItemKind::Track && c.uuid == track.uuid),
        "underlying track should also be a candidate"
    );

    // Case B: pad in zone (and on footprint) -> Pad before Footprint and Zone
    let pad_hits = pick(pad_pos, radius, &filter, &app, &snap);
    assert!(!pad_hits.is_empty(), "pad_in_zone should yield candidates");
    assert_eq!(pad_hits[0].kind, ItemKind::Pad, "pad should rank first in zone: {pad_hits:?}");
    assert_eq!(pad_hits[0].uuid, pad.uuid);
    let pad_pos_idx = pad_hits.iter().position(|c| c.uuid == pad.uuid).unwrap();
    let fp_pos_idx = pad_hits
        .iter()
        .position(|c| c.kind == ItemKind::Footprint && c.id.index == fp_idx as u32)
        .expect("parent footprint should be a candidate when clicking its pad");
    let zone_pos_idx = pad_hits
        .iter()
        .position(|c| c.kind == ItemKind::Zone && c.uuid == zone_uuid)
        .expect("underlying zone should be a candidate");
    assert!(pad_pos_idx < fp_pos_idx, "pad must rank before its footprint");
    assert!(pad_pos_idx < zone_pos_idx, "pad must rank before zone");

    // Case C: text on footprint -> Text before Footprint
    let text_hits = pick(text_pos, radius, &filter, &app, &snap);
    assert!(!text_hits.is_empty(), "text_on_footprint should yield candidates");
    assert_eq!(text_hits[0].kind, ItemKind::Text, "text should rank first over footprint: {text_hits:?}");
    assert_eq!(text_hits[0].uuid, text_uuid);
    assert!(
        text_hits.iter().any(|c| c.kind == ItemKind::Footprint && c.id.index == text_fp_idx as u32),
        "underlying footprint should also be a candidate"
    );

    // Case D: via at the end of a short horizontal stub track (track bbox < via bbox) -> Via before Track
    let stub_hits = pick(stub_via_pos, radius, &filter, &app, &snap);
    assert!(!stub_hits.is_empty(), "via_on_short_stub should yield candidates");
    assert_eq!(
        stub_hits[0].kind,
        ItemKind::Via,
        "via should rank first over short horizontal stub track: {stub_hits:?}"
    );
    assert_eq!(stub_hits[0].uuid, stub_via_uuid);
    assert!(
        stub_hits.iter().any(|c| c.kind == ItemKind::Track && c.uuid == stub_track_uuid),
        "short horizontal stub track should also be a candidate"
    );

    // Case E: SMD pad where a short horizontal track ends (track bbox < pad bbox) -> Pad before Track and Footprint
    let short_pad_hits = pick(short_pad_pos, radius, &filter, &app, &snap);
    assert!(!short_pad_hits.is_empty(), "pad_on_short_track should yield candidates");
    assert_eq!(
        short_pad_hits[0].kind,
        ItemKind::Pad,
        "pad should rank first over short horizontal track: {short_pad_hits:?}"
    );
    assert_eq!(short_pad_hits[0].uuid, short_pad_uuid);
    assert!(
        short_pad_hits
            .iter()
            .any(|c| c.kind == ItemKind::Track && c.uuid == short_pad_track_uuid),
        "short track ending on pad should also be a candidate"
    );
    assert!(
        short_pad_hits
            .iter()
            .any(|c| c.kind == ItemKind::Footprint && c.id.index == short_fp_idx as u32),
        "parent footprint should also be a candidate"
    );
}

#[test]
fn hidden_layers_never_picked() {
    let (_dir, e) = open_corpus_copy("hidden_layers");
    let snap = e.snapshot().unwrap();
    let track = snap
        .board
        .tracks
        .iter()
        .find(|t| t.layer == LayerId::F_CU)
        .expect("corpus board has F.Cu track");
    let (ta, tb) = track.endpoints();
    let mid = Point::new((ta.x + tb.x) / 2, (ta.y + tb.y) / 2);

    let mut app = Appearance::default();
    assert!(app.set_layer_visible(LayerId::F_CU, false));

    let hits = pick(mid, 250_000, &Filter::default(), &app, &snap);
    assert!(
        !hits.iter().any(|c| c.layer == LayerId::F_CU || c.uuid == track.uuid),
        "hidden layer F.Cu must never be picked: {hits:?}"
    );
}

#[test]
fn active_layer_and_unlocked_rank_first() {
    let (_dir, e) = open_corpus_copy("active_and_locked");
    let mut board = (*e.snapshot().unwrap().board).clone();
    board.tracks.clear();
    board.vias.clear();
    board.footprints.clear();
    board.zones.clear();

    let a = Point::new(0, 0);
    let b = Point::new(5_000_000, 0);
    let mid = Point::new(2_500_000, 0);

    board.tracks.push(Track {
        geom: TrackGeom::Segment { a, b },
        width: 250_000,
        layer: LayerId::B_CU,
        net: NetId::NONE,
        locked: false,
        uuid: "track-b-cu".to_string(),
    });
    board.tracks.push(Track {
        geom: TrackGeom::Segment { a, b },
        width: 250_000,
        layer: LayerId::F_CU,
        net: NetId::NONE,
        locked: false,
        uuid: "track-f-cu".to_string(),
    });

    let snap = ticad_core::Snapshot::new(1, Arc::new(board.clone()));
    let mut app = Appearance::default();
    app.set_active_layer(LayerId::F_CU);

    let hits = pick(mid, 200_000, &Filter::default(), &app, &snap);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].uuid, "track-f-cu", "active layer F.Cu should rank first");
    assert_eq!(hits[1].uuid, "track-b-cu");

    // Now switch active layer to B.Cu: B.Cu should rank first.
    app.set_active_layer(LayerId::B_CU);
    let hits_b = pick(mid, 200_000, &Filter::default(), &app, &snap);
    assert_eq!(hits_b[0].uuid, "track-b-cu", "active layer B.Cu should rank first");

    // Lock the B.Cu track while B.Cu is active: unlocked F.Cu track must now rank first.
    board.tracks[0].locked = true;
    let snap_locked = ticad_core::Snapshot::new(2, Arc::new(board));
    let hits_locked = pick(mid, 200_000, &Filter::default(), &app, &snap_locked);
    assert_eq!(hits_locked[0].uuid, "track-f-cu", "unlocked item must rank before locked item");
    assert_eq!(hits_locked[1].uuid, "track-b-cu");

    // With include_locked = false, locked item is excluded.
    let f_no_lock = Filter { include_locked: false, ..Default::default() };
    let hits_filtered = pick(mid, 200_000, &f_no_lock, &app, &snap_locked);
    assert_eq!(hits_filtered.len(), 1);
    assert_eq!(hits_filtered[0].uuid, "track-f-cu");
}

#[test]
fn deterministic_order_for_equal_rank() {
    let (_dir, e) = open_corpus_copy("deterministic");
    let mut board = (*e.snapshot().unwrap().board).clone();
    board.tracks.clear();
    board.vias.clear();
    board.footprints.clear();
    board.zones.clear();

    let a = Point::new(0, 0);
    let b = Point::new(4_000_000, 0);
    let mid = Point::new(2_000_000, 0);
    for i in 0..3 {
        board.tracks.push(Track {
            geom: TrackGeom::Segment { a, b },
            width: 250_000,
            layer: LayerId::F_CU,
            net: NetId::NONE,
            locked: false,
            uuid: format!("eq-track-{i}"),
        });
    }

    let snap = ticad_core::Snapshot::new(1, Arc::new(board));
    let app = Appearance::default();
    let filter = Filter::default();

    let first = pick(mid, 200_000, &filter, &app, &snap);
    assert_eq!(first.len(), 3);
    for _ in 0..10 {
        let again = pick(mid, 200_000, &filter, &app, &snap);
        assert_eq!(again, first);
    }
}

#[test]
fn filter_layer_excludes_mismatched_footprint_layer() {
    let (_dir, e) = open_corpus_copy("filter_layer_fp");
    let snap = e.snapshot().unwrap();
    let (fp_idx, pad_pos) = snap
        .board
        .footprints
        .iter()
        .enumerate()
        .find_map(|(i, f)| {
            if f.layer != LayerId::F_CU {
                return None;
            }
            let th_pad = f.pads.iter().find(|p| p.kind == PadKind::ThruHole)?;
            Some((i, th_pad.pos))
        })
        .expect("corpus board has an F.Cu footprint with a thru-hole pad");

    let app = Appearance::default();
    let filter = Filter { layer: Some(LayerId::B_CU), ..Default::default() };

    let hits = pick(pad_pos, 250_000, &filter, &app, &snap);
    assert!(
        hits.iter().any(|c| c.kind == ItemKind::Pad),
        "thru-hole pad should still be picked on B.Cu: {hits:?}"
    );
    assert!(
        !hits.iter().any(|c| c.kind == ItemKind::Footprint && c.id.index == fp_idx as u32),
        "F.Cu footprint must not be returned when Filter.layer is B.Cu: {hits:?}"
    );
}

#[test]
fn active_layer_track_ranks_before_inactive_layer_smd_pad() {
    let (_dir, e) = open_corpus_copy("active_track_under_inactive_smd_pad");
    let mut board = (*e.snapshot().unwrap().board).clone();
    let template_fp = board
        .footprints
        .iter()
        .find(|f| !f.pads.is_empty())
        .expect("corpus board has a footprint with pads")
        .clone();
    let template_pad = template_fp.pads[0].clone();

    board.tracks.clear();
    board.vias.clear();
    board.footprints.clear();
    board.zones.clear();

    let center = Point::new(10_000_000, 10_000_000);
    let mut smd_pad = template_pad;
    smd_pad.kind = PadKind::Smd;
    smd_pad.shape = PadShape::Rect;
    smd_pad.pos = center;
    smd_pad.angle = 0.0;
    smd_pad.size = (1_000_000, 1_000_000);
    smd_pad.drill = None;
    smd_pad.layers = LayerSet::single(LayerId::F_CU);
    smd_pad.padstack = Padstack::default();
    smd_pad.uuid = "f-cu-smd-pad".to_string();

    let mut fp = template_fp;
    fp.pos = center;
    fp.layer = LayerId::F_CU;
    fp.locked = false;
    fp.pads = vec![smd_pad];
    fp.graphics.clear();
    fp.barcodes.clear();
    fp.zones.clear();
    fp.uuid = "f-cu-fp".to_string();
    board.footprints.push(fp);

    board.tracks.push(Track {
        geom: TrackGeom::Segment {
            a: Point::new(center.x - 5_000_000, center.y),
            b: Point::new(center.x + 5_000_000, center.y),
        },
        width: 250_000,
        layer: LayerId::B_CU,
        net: NetId::NONE,
        locked: false,
        uuid: "b-cu-track".to_string(),
    });

    let snap = ticad_core::Snapshot::new(1, Arc::new(board));
    let mut app = Appearance::default();
    app.set_active_layer(LayerId::B_CU);

    let hits = pick(center, 200_000, &Filter::default(), &app, &snap);
    assert!(
        hits.iter().any(|c| c.uuid == "f-cu-smd-pad"),
        "F.Cu SMD pad should also be picked: {hits:?}"
    );
    assert_eq!(
        hits[0].uuid, "b-cu-track",
        "B.Cu track on active layer must rank before F.Cu SMD pad: {hits:?}"
    );
    assert_eq!(hits[0].kind, ItemKind::Track);
}
