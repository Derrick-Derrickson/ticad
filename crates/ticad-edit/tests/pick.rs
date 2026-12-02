use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use ticad_edit::appearance::Appearance;
use ticad_edit::pick::{pick, Filter};
use ticad_edit::Registry;
use ticad_edit::commands::object;
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;
use ticad_model::{
    annot::TextItem,
    board::{DrillInfo, Track, TrackGeom, UnusedLayers, Via, Zone, ZoneConnection},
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

    let mut reg = Registry::new();
    object::register(&mut reg).unwrap();
    let mut e = Engine::new();
    e.open(&dst).unwrap();
    e.set_dispatch(Arc::new(reg));
    (dir, e)
}

fn call(e: &mut Engine, id: &str, args: &[(&str, &str)]) {
    let mut p = Params::new();
    for (k, v) in args {
        p = p.with(k, Value::Text((*v).to_string()));
    }
    let r = e.invoke(id, p);
    assert!(!r.is_error, "{id} failed: {}", r.text);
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
    let mut text = TextItem::default();
    text.uuid = text_uuid.clone();
    text.layer = LayerId::F_SILKS;
    text.at = text_pos;
    text.text = "U_TEST".to_string();
    text.size = (1_000_000, 1_000_000);
    text.thickness = 150_000;
    next_board.texts.push(text);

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

    let _ = call;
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
    let mut f_no_lock = Filter::default();
    f_no_lock.include_locked = false;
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
