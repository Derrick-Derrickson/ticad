use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use ticad_core::lock::set_locked;
use ticad_core::ops::Op;
use ticad_core::Snapshot;
use ticad_edit::appearance::{Appearance, AppearanceHandle};
use ticad_edit::commands::registry;
use ticad_edit::pick::{pick, Filter, LockedFilter, SideFilter};
use ticad_edit::prefs::{PrefValue, PrefsHandle};
use ticad_edit::select_filter::{filter_allows_uuid, SelectFilterHandle, PREF_LOCKED_SELECTABLE};
use ticad_edit::tools::select::{
    register_select_prefs, SelectTool, PREF_DRAG_UNSELECTED, PREF_LEFT_DRAG_MODE,
};
use ticad_edit::{EditorState, Input, Modifiers, MouseButton, Selection};
use ticad_engine::command::{Dispatch, Params, Value};
use ticad_engine::Engine;
use ticad_model::annot::{Barcode, BarcodeKind, DimKind, Dimension, TextItem};
use ticad_model::board::{
    DrillInfo, Graphic, GraphicGeom, Keepout, Shape, Track, TrackGeom, UnusedLayers, Via, Zone,
    ZoneConnection,
};
use ticad_model::padstack::Padstack;
use ticad_model::{Board, LayerId, LayerSet, NetId, Point};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_select_filter_test_{}_{}_{:?}",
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

fn add_track_and_lock(e: &mut Engine, track: Track, lock: bool) {
    let uuid = track.uuid.clone();
    e.apply(vec![Op::AddTrack(track)]).unwrap();
    if lock {
        let reg = registry();
        let p = Params::new().text("items", &uuid);
        let rep = reg.dispatch(e, "edit.lock", p);
        assert!(!rep.is_error, "{}", rep.text);
    }
}

fn all_visible_appearance(board: &Board) -> Appearance {
    let mut app = Appearance::default();
    for l in &board.layers {
        app.set_layer_visible(l.id, true);
    }
    app.set_layer_visible(LayerId::F_CU, true);
    app.set_layer_visible(LayerId::B_CU, true);
    app.set_layer_visible(LayerId::F_SILKS, true);
    app.set_layer_visible(LayerId::B_SILKS, true);
    app.set_layer_visible(LayerId::DWGS_USER, true);
    app
}

struct AllTypeUuids {
    footprint: String,
    pad: String,
    track: String,
    via: String,
    zone: String,
    rule_area: String,
    text: String,
    graphic: String,
    dimension: String,
    other: String,
    locked_track: String,
    fp_pt: Point,
}

fn build_all_types_board(base: &Board) -> (Board, AllTypeUuids) {
    let mut b = base.clone();

    // Reuse an existing unlocked F.Cu footprint with pads at a known position.
    let fp = b
        .footprints
        .iter()
        .find(|f| f.layer == LayerId::F_CU && !f.locked && !f.pads.is_empty())
        .expect("corpus board has an unlocked F.Cu footprint with pads")
        .clone();
    let fp_uuid = fp.uuid.clone();
    let pad_uuid = fp.pads[0].uuid.clone();
    let fp_pt = fp.pads[0].pos;

    // Track at (30mm, 20mm) -> (35mm, 20mm)
    b.tracks.push(Track {
        uuid: "trk-filter-1".into(),
        net: NetId::NONE,
        layer: LayerId::F_CU,
        width: 250_000,
        geom: TrackGeom::Segment {
            a: Point::mm(30.0, 20.0),
            b: Point::mm(35.0, 20.0),
        },
        locked: false,
    });

    // Via at (40mm, 20mm)
    b.vias.push(Via {
        pos: Point::mm(40.0, 20.0),
        size: 800_000,
        drill: 400_000,
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        uuid: "via-filter-1".into(),
        drill_info: DrillInfo::default(),
    });

    // Zone covering (50mm, 20mm) .. (55mm, 25mm)
    let zone_ring = vec![
        Point::mm(50.0, 20.0),
        Point::mm(55.0, 20.0),
        Point::mm(55.0, 25.0),
        Point::mm(50.0, 25.0),
    ];
    b.zones.push(Zone {
        net: NetId::NONE,
        layers: LayerSet::single(LayerId::F_CU),
        name: "Z900".into(),
        priority: 0,
        outline: vec![zone_ring.clone()],
        fills: Arc::new(vec![(LayerId::F_CU, zone_ring)]),
        clearance: 200_000,
        min_thickness: 100_000,
        thermal_gap: 200_000,
        thermal_bridge_width: 200_000,
        keepout: None,
        pad_connection: ZoneConnection::Full,
        island_removal: 0,
        min_island_area: 0.0,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: "zone-filter-1".into(),
    });

    // Rule area covering (60mm, 20mm) .. (65mm, 25mm)
    let area_ring = vec![
        Point::mm(60.0, 20.0),
        Point::mm(65.0, 20.0),
        Point::mm(65.0, 25.0),
        Point::mm(60.0, 25.0),
    ];
    b.zones.push(Zone {
        net: NetId::NONE,
        layers: LayerSet::single(LayerId::F_CU),
        name: "KA900".into(),
        priority: 0,
        outline: vec![area_ring],
        fills: Arc::new(Vec::new()),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: Some(Keepout::default()),
        pad_connection: ZoneConnection::Full,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "area-filter-1".into(),
    });

    // Text at (70mm, 20mm)
    b.texts.push(TextItem {
        uuid: "txt-filter-1".into(),
        layer: LayerId::F_SILKS,
        at: Point::mm(70.0, 20.0),
        text: "FILTER_TXT".into(),
        size: (1_000_000, 1_000_000),
        thickness: 150_000,
        ..Default::default()
    });

    // Board graphic at (80mm, 20mm) -> (85mm, 20mm)
    b.graphics.push(Graphic {
        uuid: "gfx-filter-1".into(),
        layer: LayerId::F_SILKS,
        width: 200_000,
        filled: false,
        net: NetId::NONE,
        geom: GraphicGeom::Simple(Shape::Segment {
            a: Point::mm(80.0, 20.0),
            b: Point::mm(85.0, 20.0),
        }),
    });

    // Dimension at (90mm, 20mm) .. (95mm, 20mm)
    b.dimensions.push(Dimension {
        uuid: "dim-filter-1".into(),
        kind: DimKind::Horizontal,
        layer: LayerId::DWGS_USER,
        a: None,
        b: None,
        height: 2_000_000,
        last: [Point::mm(90.0, 20.0), Point::mm(95.0, 20.0)],
        ..Default::default()
    });

    // Other (Barcode) at (100mm, 20mm)
    b.barcodes.push(Barcode {
        uuid: "other-filter-1".into(),
        kind: BarcodeKind::QrCode,
        content: "TICAD".into(),
        at: Point::mm(100.0, 20.0),
        angle: 0.0,
        layer: LayerId::F_CU,
        module: 250_000,
        height: 2_000_000,
        quiet: 500_000,
        ..Default::default()
    });

    // Locked track at (110mm, 20mm) -> (115mm, 20mm)
    b.tracks.push(Track {
        uuid: "trk-locked-1".into(),
        net: NetId::NONE,
        layer: LayerId::F_CU,
        width: 250_000,
        geom: TrackGeom::Segment {
            a: Point::mm(110.0, 20.0),
            b: Point::mm(115.0, 20.0),
        },
        locked: true,
    });
    set_locked(&mut b, "trk-locked-1", true).unwrap();

    let uuids = AllTypeUuids {
        footprint: fp_uuid,
        pad: pad_uuid,
        track: "trk-filter-1".into(),
        via: "via-filter-1".into(),
        zone: "zone-filter-1".into(),
        rule_area: "area-filter-1".into(),
        text: "txt-filter-1".into(),
        graphic: "gfx-filter-1".into(),
        dimension: "dim-filter-1".into(),
        other: "other-filter-1".into(),
        locked_track: "trk-locked-1".into(),
        fp_pt,
    };
    (b, uuids)
}

// req: REQ_UI_114
#[test]
fn req_ui_114_filter_restricts_picking_by_type() {
    let (dir, mut e) = open_corpus_copy("req_ui_114");
    let snap0 = e.snapshot().unwrap();
    let (board, u) = build_all_types_board(&snap0.board);
    let snap = Arc::new(Snapshot::new(1, Arc::new(board)));
    let app = all_visible_appearance(&snap.board);
    let r = 1_000_000;

    let fp_pt = u.fp_pt;
    let trk_pt = Point::mm(32.5, 20.0);
    let via_pt = Point::mm(40.0, 20.0);
    let zone_pt = Point::mm(52.5, 22.5);
    let area_pt = Point::mm(62.5, 22.5);
    let txt_pt = Point::mm(70.0, 20.0);
    let gfx_pt = Point::mm(82.5, 20.0);
    let dim_pt = Point::mm(92.5, 22.0);
    let other_pt = Point::mm(100.0, 20.0);
    let locked_pt = Point::mm(112.5, 20.0);

    // 1. Default permissive filter picks every type.
    let all = Filter::all();
    assert!(pick(fp_pt, r, &all, &app, &snap).iter().any(|c| c.uuid == u.footprint));
    assert!(pick(fp_pt, r, &all, &app, &snap).iter().any(|c| c.uuid == u.pad));
    assert!(pick(trk_pt, r, &all, &app, &snap).iter().any(|c| c.uuid == u.track));
    assert!(pick(via_pt, r, &all, &app, &snap).iter().any(|c| c.uuid == u.via));
    assert!(pick(zone_pt, r, &all, &app, &snap).iter().any(|c| c.uuid == u.zone));
    assert!(pick(area_pt, r, &all, &app, &snap).iter().any(|c| c.uuid == u.rule_area));
    assert!(pick(txt_pt, r, &all, &app, &snap).iter().any(|c| c.uuid == u.text));
    assert!(pick(gfx_pt, r, &all, &app, &snap).iter().any(|c| c.uuid == u.graphic));
    assert!(pick(dim_pt, r, &all, &app, &snap).iter().any(|c| c.uuid == u.dimension));
    assert!(pick(other_pt, r, &all, &app, &snap).iter().any(|c| c.uuid == u.other));
    assert!(pick(locked_pt, r, &all, &app, &snap).iter().any(|c| c.uuid == u.locked_track));

    // 2. Disabling each type blocks only that type.
    let f_no_fp = Filter { footprints: false, ..Filter::all() };
    assert!(!pick(fp_pt, r, &f_no_fp, &app, &snap).iter().any(|c| c.uuid == u.footprint));
    assert!(pick(fp_pt, r, &f_no_fp, &app, &snap).iter().any(|c| c.uuid == u.pad));

    let f_no_pads = Filter { pads: false, ..Filter::all() };
    assert!(!pick(fp_pt, r, &f_no_pads, &app, &snap).iter().any(|c| c.uuid == u.pad));
    assert!(pick(fp_pt, r, &f_no_pads, &app, &snap).iter().any(|c| c.uuid == u.footprint));

    let f_no_tracks = Filter { tracks: false, ..Filter::all() };
    assert!(!pick(trk_pt, r, &f_no_tracks, &app, &snap).iter().any(|c| c.uuid == u.track));
    assert!(pick(via_pt, r, &f_no_tracks, &app, &snap).iter().any(|c| c.uuid == u.via));

    let f_no_vias = Filter { vias: false, ..Filter::all() };
    assert!(!pick(via_pt, r, &f_no_vias, &app, &snap).iter().any(|c| c.uuid == u.via));

    let f_no_zones = Filter { zones: false, ..Filter::all() };
    assert!(!pick(zone_pt, r, &f_no_zones, &app, &snap).iter().any(|c| c.uuid == u.zone));

    let f_no_areas = Filter { rule_areas: false, ..Filter::all() };
    assert!(!pick(area_pt, r, &f_no_areas, &app, &snap).iter().any(|c| c.uuid == u.rule_area));

    let f_no_text = Filter { text: false, ..Filter::all() };
    assert!(!pick(txt_pt, r, &f_no_text, &app, &snap).iter().any(|c| c.uuid == u.text));

    let f_no_gfx = Filter { graphics: false, ..Filter::all() };
    assert!(!pick(gfx_pt, r, &f_no_gfx, &app, &snap).iter().any(|c| c.uuid == u.graphic));

    let f_no_dim = Filter { dimensions: false, ..Filter::all() };
    assert!(!pick(dim_pt, r, &f_no_dim, &app, &snap).iter().any(|c| c.uuid == u.dimension));

    // Note: ItemKind has no Point variant and the board model has no standalone point object,
    // so Filter::points has no pickable target yet; only flag state and persistence are checked.
    let f_no_points = Filter { points: false, ..Filter::all() };
    assert!(!f_no_points.points);

    let f_no_other = Filter { other: false, ..Filter::all() };
    assert!(!pick(other_pt, r, &f_no_other, &app, &snap).iter().any(|c| c.uuid == u.other));

    let f_no_locked = Filter { include_locked: false, ..Filter::all() };
    assert!(!pick(locked_pt, r, &f_no_locked, &app, &snap).iter().any(|c| c.uuid == u.locked_track));

    // 3. Persistence via PrefsHandle and select.filter command.
    let prefs_path = dir.path.join("prefs.toml");
    {
        let reg = registry();
        reg.prefs().attach(prefs_path.clone()).unwrap();
        let p = Params::new().text("types", "tracks,vias,dimensions");
        let rep = reg.dispatch(&mut e, "select.filter", p);
        assert!(!rep.is_error, "{}", rep.text);
        assert!(!reg.select_filter().get().footprints);
        assert!(reg.select_filter().get().tracks);
        assert!(reg.select_filter().get().vias);
        assert!(reg.select_filter().get().dimensions);
        assert!(!reg.select_filter().get().points);
        reg.prefs().flush().unwrap();
    }

    // Reload preferences into a fresh handle and verify the filter persisted.
    let prefs2 = PrefsHandle::default();
    prefs2.attach(prefs_path).unwrap();
    let fh2 = SelectFilterHandle::with_prefs(prefs2);
    let restored = fh2.get();
    assert!(!restored.footprints);
    assert!(restored.tracks);
    assert!(restored.vias);
    assert!(restored.dimensions);
    assert!(!restored.points);
    assert!(!restored.other);
}

// req: REQ_BRD_119
#[test]
fn req_brd_119_filter_by_type_side_locked_layer() {
    let (_dir, mut e) = open_corpus_copy("req_brd_119");
    add_track_and_lock(
        &mut e,
        Track {
            uuid: "t-front-unlocked".into(),
            net: NetId::NONE,
            layer: LayerId::F_CU,
            width: 250_000,
            geom: TrackGeom::Segment {
                a: Point::mm(10.0, 10.0),
                b: Point::mm(15.0, 10.0),
            },
            locked: false,
        },
        false,
    );
    add_track_and_lock(
        &mut e,
        Track {
            uuid: "t-front-locked".into(),
            net: NetId::NONE,
            layer: LayerId::F_CU,
            width: 250_000,
            geom: TrackGeom::Segment {
                a: Point::mm(10.0, 12.0),
                b: Point::mm(15.0, 12.0),
            },
            locked: false,
        },
        true,
    );
    add_track_and_lock(
        &mut e,
        Track {
            uuid: "t-back-unlocked".into(),
            net: NetId::NONE,
            layer: LayerId::B_CU,
            width: 250_000,
            geom: TrackGeom::Segment {
                a: Point::mm(10.0, 14.0),
                b: Point::mm(15.0, 14.0),
            },
            locked: false,
        },
        false,
    );
    let snap_eng = e.snapshot().unwrap();
    let mut b = (*snap_eng.board).clone();
    b.graphics.push(Graphic {
        uuid: "g-front-silk".into(),
        layer: LayerId::F_SILKS,
        width: 200_000,
        filled: false,
        net: NetId::NONE,
        geom: GraphicGeom::Simple(Shape::Segment {
            a: Point::mm(10.0, 16.0),
            b: Point::mm(15.0, 16.0),
        }),
    });
    let snap = Arc::new(Snapshot::new(snap_eng.rev + 1, Arc::new(b)));
    let app = all_visible_appearance(&snap.board);

    // 1. Filter by side: Front excludes B.Cu track; Back excludes F.Cu tracks.
    let f_front = Filter { side: SideFilter::Front, ..Filter::all() };
    assert!(pick(Point::mm(12.5, 10.0), 500_000, &f_front, &app, &snap)
        .iter()
        .any(|c| c.uuid == "t-front-unlocked"));
    assert!(!pick(Point::mm(12.5, 14.0), 500_000, &f_front, &app, &snap)
        .iter()
        .any(|c| c.uuid == "t-back-unlocked"));

    let f_back = Filter { side: SideFilter::Back, ..Filter::all() };
    assert!(!pick(Point::mm(12.5, 10.0), 500_000, &f_back, &app, &snap)
        .iter()
        .any(|c| c.uuid == "t-front-unlocked"));
    assert!(pick(Point::mm(12.5, 14.0), 500_000, &f_back, &app, &snap)
        .iter()
        .any(|c| c.uuid == "t-back-unlocked"));

    // 2. Filter by layer: F.Cu includes tracks on F.Cu, excludes F.SilkS graphic and B.Cu track.
    let f_fcu = Filter { layer: Some(LayerId::F_CU), ..Filter::all() };
    assert!(pick(Point::mm(12.5, 10.0), 500_000, &f_fcu, &app, &snap)
        .iter()
        .any(|c| c.uuid == "t-front-unlocked"));
    assert!(!pick(Point::mm(12.5, 16.0), 500_000, &f_fcu, &app, &snap)
        .iter()
        .any(|c| c.uuid == "g-front-silk"));

    // 3. Filter by locked state: LockedOnly selects only locked items; Unlocked excludes locked.
    let f_locked_only = Filter {
        locked: LockedFilter::Locked,
        include_locked: true,
        ..Filter::all()
    };
    assert!(!pick(Point::mm(12.5, 10.0), 500_000, &f_locked_only, &app, &snap)
        .iter()
        .any(|c| c.uuid == "t-front-unlocked"));
    assert!(pick(Point::mm(12.5, 12.0), 500_000, &f_locked_only, &app, &snap)
        .iter()
        .any(|c| c.uuid == "t-front-locked"));

    // 4. Filter applies to SelectTool rectangle selection and select.all command.
    let reg = registry();
    let p = Params::new()
        .text("types", "tracks")
        .text("side", "front")
        .text("locked", "unlocked");
    let rep = reg.dispatch(&mut e, "select.filter", p);
    assert!(!rep.is_error, "{}", rep.text);

    // select.all must respect the filter.
    let rep = reg.dispatch(&mut e, "select.all", Params::new());
    assert!(!rep.is_error, "{}", rep.text);
    let sel_items = reg.selection().items();
    assert!(sel_items.contains(&"t-front-unlocked".to_string()));
    assert!(!sel_items.contains(&"t-front-locked".to_string()));
    assert!(!sel_items.contains(&"t-back-unlocked".to_string()));
    assert!(!sel_items.contains(&"g-front-silk".to_string()));

    // Rectangle drag in SelectTool bound to the same SelectFilterHandle must also respect it.
    let sel = Arc::new(Mutex::new(Selection::new()));
    let app_handle = AppearanceHandle::default();
    app_handle.set(app);
    let tool = SelectTool::new_with_filter(
        sel.clone(),
        app_handle,
        reg.prefs(),
        reg.select_filter(),
    );
    let mut state = EditorState::with_default_tool(Box::new(tool));
    state.on_input(
        &Input::PointerDown {
            point: Point::mm(9.0, 9.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    state.on_input(
        &Input::PointerMove {
            point: Point::mm(16.0, 17.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    state.on_input(
        &Input::PointerUp {
            point: Point::mm(16.0, 17.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    let rect_items = sel.lock().unwrap().items().to_vec();
    assert!(rect_items.contains(&"t-front-unlocked".to_string()));
    assert!(!rect_items.contains(&"t-front-locked".to_string()));
    assert!(!rect_items.contains(&"t-back-unlocked".to_string()));
    assert!(!rect_items.contains(&"g-front-silk".to_string()));
}

// req: REQ_UI_170
#[test]
fn req_ui_170_locked_objects_selectable_setting() {
    let (dir, mut e) = open_corpus_copy("req_ui_170");
    add_track_and_lock(
        &mut e,
        Track {
            uuid: "trk-u".into(),
            net: NetId::NONE,
            layer: LayerId::F_CU,
            width: 250_000,
            geom: TrackGeom::Segment {
                a: Point::mm(25.0, 25.0),
                b: Point::mm(30.0, 25.0),
            },
            locked: false,
        },
        false,
    );
    add_track_and_lock(
        &mut e,
        Track {
            uuid: "trk-l".into(),
            net: NetId::NONE,
            layer: LayerId::F_CU,
            width: 250_000,
            geom: TrackGeom::Segment {
                a: Point::mm(25.0, 27.0),
                b: Point::mm(30.0, 27.0),
            },
            locked: false,
        },
        true,
    );
    let snap = e.snapshot().unwrap();
    let prefs_path = dir.path.join("prefs.toml");
    let reg = registry();
    reg.prefs().attach(prefs_path).unwrap();

    // Default: locked objects are selectable.
    assert_eq!(
        reg.prefs().get(PREF_LOCKED_SELECTABLE),
        Some(PrefValue::Bool(true))
    );
    assert!(reg.select_filter().get().include_locked);

    // Disable locked object selectability via select.locked_selectable false.
    let p = Params::new().with("enabled", Value::Bool(false));
    let rep = reg.dispatch(&mut e, "select.locked_selectable", p);
    assert!(!rep.is_error, "{}", rep.text);
    assert_eq!(
        reg.prefs().get(PREF_LOCKED_SELECTABLE),
        Some(PrefValue::Bool(false))
    );
    assert!(!reg.select_filter().get().include_locked);

    // Click via SelectTool skips locked track, selects unlocked track.
    let sel = Arc::new(Mutex::new(Selection::new()));
    let app_handle = AppearanceHandle::default();
    app_handle.set(all_visible_appearance(&snap.board));
    let tool = SelectTool::new_with_filter(
        sel.clone(),
        app_handle,
        reg.prefs(),
        reg.select_filter(),
    );
    let mut state = EditorState::with_default_tool(Box::new(tool));
    state.on_input(
        &Input::PointerDown {
            point: Point::mm(27.5, 27.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    state.on_input(
        &Input::PointerUp {
            point: Point::mm(27.5, 27.0),
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    assert!(sel.lock().unwrap().is_empty());

    // select.all also excludes locked track when locked_selectable is false.
    let rep = reg.dispatch(&mut e, "select.all", Params::new());
    assert!(!rep.is_error, "{}", rep.text);
    assert!(!reg.selection().items().contains(&"trk-l".to_string()));
    assert!(reg.selection().items().contains(&"trk-u".to_string()));

    // Re-enable via prefs.set and verify locked track becomes selectable again.
    let p = Params::new()
        .text("path", PREF_LOCKED_SELECTABLE)
        .text("value", "true");
    let rep = reg.dispatch(&mut e, "prefs.set", p);
    assert!(!rep.is_error, "{}", rep.text);
    assert!(reg.select_filter().get().include_locked);

    let rep = reg.dispatch(&mut e, "select.all", Params::new());
    assert!(!rep.is_error, "{}", rep.text);
    assert!(reg.selection().items().contains(&"trk-l".to_string()));
}

#[test]
fn select_filter_error_does_not_persist_partial_changes() {
    let (dir, mut e) = open_corpus_copy("filter_atomic_err");
    let prefs_path = dir.path.join("prefs.toml");
    let reg = registry();
    reg.prefs().attach(prefs_path.clone()).unwrap();

    // Baseline: default Filter::all().
    let before = reg.select_filter().get();
    assert_eq!(before, Filter::all());

    // 1. Failing inside types list (`tracks,bogus`) must not leave `tracks`-only filter applied.
    let rep = reg.dispatch(&mut e, "select.filter", Params::new().text("types", "tracks,bogus"));
    assert!(rep.is_error);
    assert_eq!(reg.select_filter().get(), before);

    // 2. Failing on a later parameter (`types=tracks side=sideways`) must not commit `types=tracks`.
    let rep = reg.dispatch(
        &mut e,
        "select.filter",
        Params::new().text("types", "tracks").text("side", "sideways"),
    );
    assert!(rep.is_error);
    assert_eq!(reg.select_filter().get(), before);

    // Reloading from prefs must also still see the untouched baseline filter.
    reg.prefs().flush().unwrap();
    let prefs2 = PrefsHandle::default();
    prefs2.attach(prefs_path).unwrap();
    let restored = SelectFilterHandle::with_prefs(prefs2).get();
    assert_eq!(restored, before);
}

#[test]
fn select_filter_locked_unlocked_then_all_preserves_locked_selectable() {
    let (dir, mut e) = open_corpus_copy("locked_unlocked_then_all");
    add_track_and_lock(
        &mut e,
        Track {
            uuid: "trk-locked".into(),
            net: NetId::NONE,
            layer: LayerId::F_CU,
            width: 250_000,
            geom: TrackGeom::Segment {
                a: Point::mm(25.0, 27.0),
                b: Point::mm(30.0, 27.0),
            },
            locked: false,
        },
        true,
    );
    let prefs_path = dir.path.join("prefs.toml");
    let reg = registry();
    reg.prefs().attach(prefs_path).unwrap();
    assert!(reg.select_filter().get().include_locked);

    // Restrict filter to unlocked only; REQ_UI_170 `include_locked` must remain true.
    let rep = reg.dispatch(&mut e, "select.filter", Params::new().text("locked", "unlocked"));
    assert!(!rep.is_error, "{}", rep.text);
    assert_eq!(reg.select_filter().get().locked, LockedFilter::Unlocked);
    assert!(reg.select_filter().get().include_locked);
    assert_eq!(
        reg.prefs().get(PREF_LOCKED_SELECTABLE),
        Some(PrefValue::Bool(true))
    );

    let rep = reg.dispatch(&mut e, "select.all", Params::new());
    assert!(!rep.is_error, "{}", rep.text);
    assert!(!reg.selection().items().contains(&"trk-locked".to_string()));

    // Restore filter to `locked=all`; locked track must be selectable again.
    let rep = reg.dispatch(&mut e, "select.filter", Params::new().text("locked", "all"));
    assert!(!rep.is_error, "{}", rep.text);
    assert_eq!(reg.select_filter().get().locked, LockedFilter::All);
    assert!(reg.select_filter().get().include_locked);

    let rep = reg.dispatch(&mut e, "select.all", Params::new());
    assert!(!rep.is_error, "{}", rep.text);
    assert!(reg.selection().items().contains(&"trk-locked".to_string()));
}

#[test]
fn drag_move_on_unselected_pad_respects_disabled_footprints_filter() {
    let (dir, mut e) = open_corpus_copy("drag_move_fp_filter");
    let snap0 = e.snapshot().unwrap();
    let (board, u) = build_all_types_board(&snap0.board);
    let snap = Arc::new(Snapshot::new(1, Arc::new(board)));

    let prefs_path = dir.path.join("prefs.toml");
    let reg = registry();
    reg.prefs().attach(prefs_path).unwrap();
    let _ = reg.prefs().register_schema(register_select_prefs);
    reg.prefs()
        .set(PREF_LEFT_DRAG_MODE, PrefValue::String("move".into()))
        .unwrap();
    reg.prefs()
        .set(PREF_DRAG_UNSELECTED, PrefValue::Bool(true))
        .unwrap();

    // Allow pads, disable footprints.
    let rep = reg.dispatch(&mut e, "select.filter", Params::new().text("types", "pads"));
    assert!(!rep.is_error, "{}", rep.text);

    let sel = Arc::new(Mutex::new(Selection::new()));
    let app_handle = AppearanceHandle::default();
    app_handle.set(all_visible_appearance(&snap.board));
    let tool = SelectTool::new_with_filter(
        sel.clone(),
        app_handle,
        reg.prefs(),
        reg.select_filter(),
    );
    let mut state = EditorState::with_default_tool(Box::new(tool));

    // Drag starting on the pad (u.fp_pt) far enough to exceed drag threshold.
    state.on_input(
        &Input::PointerDown {
            point: u.fp_pt,
            button: MouseButton::Left,
            modifiers: Modifiers::NONE,
        },
        &snap,
    );
    state.on_input(
        &Input::PointerMove {
            point: Point::mm(25.0, 25.0),
            modifiers: Modifiers::NONE,
        },
        &snap,
    );

    // Must not have selected the parent footprint when footprints are filtered out.
    assert!(!sel.lock().unwrap().contains(&u.footprint));
}

#[test]
fn filter_allows_uuid_checks_side_and_layer_for_rule_areas() {
    let (_dir, e) = open_corpus_copy("area_side_layer");
    let snap0 = e.snapshot().unwrap();
    let mut b = (*snap0.board).clone();

    b.zones.push(Zone {
        net: NetId::NONE,
        layers: LayerSet::single(LayerId::F_CU),
        name: "KA_FRONT".into(),
        priority: 0,
        outline: vec![vec![
            Point::mm(60.0, 20.0),
            Point::mm(65.0, 20.0),
            Point::mm(65.0, 25.0),
            Point::mm(60.0, 25.0),
        ]],
        fills: Arc::new(Vec::new()),
        clearance: 0,
        min_thickness: 0,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: Some(Keepout::default()),
        pad_connection: ZoneConnection::Full,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "area-front".into(),
    });
    b.areas.push(ticad_model::area::Area {
        uuid: "area-front".into(),
    });
    b.areas.push(ticad_model::area::Area {
        uuid: "area-unlayered".into(),
    });

    let back_filter = Filter {
        side: SideFilter::Back,
        ..Filter::all()
    };
    assert!(!filter_allows_uuid(&b, &back_filter, "area-front"));
    assert!(!filter_allows_uuid(&b, &back_filter, "area-unlayered"));

    let front_filter = Filter {
        side: SideFilter::Front,
        ..Filter::all()
    };
    assert!(filter_allows_uuid(&b, &front_filter, "area-front"));
    assert!(!filter_allows_uuid(&b, &front_filter, "area-unlayered"));

    let bcu_filter = Filter {
        layer: Some(LayerId::B_CU),
        ..Filter::all()
    };
    assert!(!filter_allows_uuid(&b, &bcu_filter, "area-front"));
    assert!(!filter_allows_uuid(&b, &bcu_filter, "area-unlayered"));
}
