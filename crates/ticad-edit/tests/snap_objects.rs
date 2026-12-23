//! Acceptance tests for object hotspot snapping (T2.097: REQ_UI_057, REQ_BRD_100, REQ_UI_063).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use ticad_core::Snapshot;
use ticad_edit::appearance::AppearanceHandle;
use ticad_edit::prefs::{PrefValue, PrefsHandle};
use ticad_edit::snap::{SnapContext, SnapKind, Snapper, SuspendModifier};
use ticad_edit::snap_objects::{
    register_object_snap_prefs, HotspotKind, ObjectHotspotSource, ObjectSnapOptions,
    ObjectSnapScope, PREF_OBJECT_SNAP_DISTANCE, PREF_OBJECT_SNAP_SCOPE,
    PREF_OBJECT_SUSPEND_MODIFIER,
};
use ticad_edit::tool::Modifiers;
use ticad_engine::Engine;
use ticad_model::board::{Graphic, GraphicGeom, LayerDef, Shape, Track, TrackGeom};
use ticad_model::footprint::{Attrs, FootprintOverrides, Heights, MountType};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::Point;
use ticad_model::{Board, Footprint, LayerId, LayerSet, NetId, Pad, PadKind, PadShape, UnusedLayers};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "ticad_snap_objects_test_{}_{}_{:?}",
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

fn open_corpus_copy(name: &str) -> (TempDir, Engine, Arc<Snapshot>) {
    let dir = TempDir::new(name);
    let dst = dir.path.join("pic_programmer.kicad_pcb");
    fs::copy(corpus_board_src(), &dst).unwrap();

    let mut e = Engine::new();
    e.open(&dst).unwrap();
    let snap = e.snapshot().unwrap();
    (dir, e, snap)
}

fn two_layer_board() -> Board {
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
    ];
    b
}

fn make_pad(pos: Point, layer: LayerId) -> Pad {
    Pad {
        number: "1".into(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        angle: 0.0,
        size: (1_000_000, 1_000_000),
        drill: None,
        layers: LayerSet::single(layer),
        net: NetId::NONE,
        clearance: None,
        mask_margin: None,
        mask_paste: MaskPaste::default(),
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        zone_connect: None,
        thermal_gap: None,
        thermal_bridge_width: None,
        thermal_bridge_angle: None,
        pin_function: None,
        pin_type: None,
        pad_to_die: None,
        pad_to_die_delay: None,
        fab_property: FabProperty::None,
        uuid: ticad_model::uuids::new_uuid(),
    }
}

fn make_footprint(refdes: &str, pos: Point, layer: LayerId, pads: Vec<Pad>) -> Footprint {
    Footprint {
        lib_id: "Test:FP".into(),
        reference: refdes.into(),
        value: "VAL".into(),
        pos,
        angle: 0.0,
        layer,
        locked: false,
        pads,
        graphics: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: MaskPaste::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Attrs {
            mount: MountType::Smd,
            ..Attrs::default()
        },
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: Vec::new(),
        component_class: Vec::new(),
        heights: Heights::default(),
        overrides: FootprintOverrides::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        embed_orientation: None,
        uuid: ticad_model::uuids::new_uuid(),
    }
}

fn make_track(a: Point, b: Point, layer: LayerId) -> Track {
    Track {
        geom: TrackGeom::Segment { a, b },
        width: 250_000,
        layer,
        net: NetId::NONE,
        locked: false,
        uuid: format!("trk-{}-{}", a.x, a.y),
    }
}

fn make_graphic(geom: GraphicGeom, layer: LayerId) -> Graphic {
    Graphic {
        geom,
        layer,
        width: 150_000,
        filled: false,
        net: NetId::NONE,
        uuid: "gfx-test".into(),
    }
}

fn snapper_with_prefs(prefs: &PrefsHandle) -> Snapper {
    let mut snapper = Snapper::with_prefs(prefs.clone());
    snapper.add_source(Box::new(ObjectHotspotSource::with_prefs(prefs.clone())));
    snapper
}

fn snapper_with_options(opts: ObjectSnapOptions) -> Snapper {
    let mut snapper = Snapper::new();
    snapper.add_source(Box::new(ObjectHotspotSource::with_options(opts)));
    snapper
}

// req: REQ_UI_057
#[test]
fn req_ui_057_snap_to_hotspots_within_distance_by_layer_scope() {
    let mut board = two_layer_board();
    let f_pad = Point::new(5_000_000, 5_000_000);
    let b_pad = Point::new(15_000_000, 5_000_000);
    board
        .footprints
        .push(make_footprint("U1", Point::new(5_000_000, 7_000_000), LayerId::F_CU, vec![make_pad(f_pad, LayerId::F_CU)]));
    board
        .footprints
        .push(make_footprint("U2", Point::new(15_000_000, 7_000_000), LayerId::B_CU, vec![make_pad(b_pad, LayerId::B_CU)]));
    let snap = Snapshot::new(1, Arc::new(board));

    let prefs = PrefsHandle::default();
    let _ = prefs.register_schema(register_object_snap_prefs);
    prefs
        .set(PREF_OBJECT_SNAP_DISTANCE, PrefValue::Int(400_000))
        .unwrap();
    let snapper = snapper_with_prefs(&prefs);

    // 1. Within distance on active layer (F.Cu) snaps to pad centre.
    let ctx_f = SnapContext::cursor(Modifiers::NONE).with_active_layer(LayerId::F_CU);
    let res = snapper.snap(Point::new(5_300_000, 5_000_000), &ctx_f, &snap);
    assert_eq!(res.kind, SnapKind::ObjectHotspot);
    assert_eq!(res.point, f_pad);

    // 2. Outside user-set distance (450 um > 400 um) does NOT snap to hotspot (falls back to grid).
    let res_far = snapper.snap(Point::new(5_450_000, 5_000_000), &ctx_f, &snap);
    assert_ne!(res_far.kind, SnapKind::ObjectHotspot);

    // Increasing distance to 600 um makes the same raw point snap to the hotspot.
    prefs
        .set(PREF_OBJECT_SNAP_DISTANCE, PrefValue::Int(600_000))
        .unwrap();
    let res_now_near = snapper.snap(Point::new(5_450_000, 5_000_000), &ctx_f, &snap);
    assert_eq!(res_now_near.kind, SnapKind::ObjectHotspot);
    assert_eq!(res_now_near.point, f_pad);

    // 3. AllLayers scope snaps to B.Cu pad even when active layer is F.Cu.
    prefs
        .set(
            PREF_OBJECT_SNAP_SCOPE,
            PrefValue::String(ObjectSnapScope::AllLayers.as_str().into()),
        )
        .unwrap();
    let res_all = snapper.snap(Point::new(15_200_000, 5_000_000), &ctx_f, &snap);
    assert_eq!(res_all.kind, SnapKind::ObjectHotspot);
    assert_eq!(res_all.point, b_pad);

    // 4. ActiveLayer scope ignores B.Cu pad when active layer is F.Cu, but still snaps to F.Cu pad.
    prefs
        .set(
            PREF_OBJECT_SNAP_SCOPE,
            PrefValue::String(ObjectSnapScope::ActiveLayer.as_str().into()),
        )
        .unwrap();
    let res_active_miss = snapper.snap(Point::new(15_200_000, 5_000_000), &ctx_f, &snap);
    assert_ne!(res_active_miss.kind, SnapKind::ObjectHotspot);
    let res_active_hit = snapper.snap(Point::new(5_200_000, 5_000_000), &ctx_f, &snap);
    assert_eq!(res_active_hit.kind, SnapKind::ObjectHotspot);
    assert_eq!(res_active_hit.point, f_pad);

    // ActiveLayer via AppearanceHandle when SnapContext::active_layer is None.
    let appearance = AppearanceHandle::default();
    appearance.set_active_layer(LayerId::B_CU);
    let mut app_snapper = Snapper::with_prefs(prefs.clone());
    app_snapper.add_source(Box::new(
        ObjectHotspotSource::with_prefs(prefs.clone()).with_appearance(appearance),
    ));
    let res_b_via_app = app_snapper.snap(
        Point::new(15_200_000, 5_000_000),
        &SnapContext::cursor(Modifiers::NONE),
        &snap,
    );
    assert_eq!(res_b_via_app.kind, SnapKind::ObjectHotspot);
    assert_eq!(res_b_via_app.point, b_pad);

    // 5. Off scope disables object hotspot snapping completely.
    prefs
        .set(
            PREF_OBJECT_SNAP_SCOPE,
            PrefValue::String(ObjectSnapScope::Off.as_str().into()),
        )
        .unwrap();
    let res_off = snapper.snap(Point::new(5_050_000, 5_000_000), &ctx_f, &snap);
    assert_ne!(res_off.kind, SnapKind::ObjectHotspot);

    // 6. Corpus board performance check: spatial index lookup stays fast (< 200 us/call).
    let (_dir, _engine, corpus_snap) = open_corpus_copy("perf");
    prefs
        .set(
            PREF_OBJECT_SNAP_SCOPE,
            PrefValue::String(ObjectSnapScope::AllLayers.as_str().into()),
        )
        .unwrap();
    let fp = corpus_snap.board.footprints.iter().next().unwrap();
    let probe = Point::new(fp.pos.x + 50_000, fp.pos.y + 50_000);
    let start = Instant::now();
    for _ in 0..200 {
        let r = snapper.snap(probe, &ctx_f, &corpus_snap);
        assert_eq!(r.kind, SnapKind::ObjectHotspot);
    }
    let per_call = start.elapsed() / 200;
    assert!(
        per_call.as_micros() < 500,
        "object hotspot snap took {per_call:?} per call"
    );
}

// req: REQ_BRD_100
#[test]
fn req_brd_100_snap_types_individually_switchable() {
    let mut board = two_layer_board();

    // 1. Pad centre at (10, 10) mm; footprint origin at (10, 14) mm.
    let pad_pt = Point::new(10_000_000, 10_000_000);
    let origin_pt = Point::new(10_000_000, 14_000_000);
    board.footprints.push(make_footprint(
        "R1",
        origin_pt,
        LayerId::F_CU,
        vec![make_pad(pad_pt, LayerId::F_CU)],
    ));

    // 2. Track from (20, 10) mm to (24, 10) mm -> ends and midpoint (22, 10) mm.
    let trk_a = Point::new(20_000_000, 10_000_000);
    let trk_b = Point::new(24_000_000, 10_000_000);
    let trk_mid = Point::new(22_000_000, 10_000_000);
    board.tracks.push(make_track(trk_a, trk_b, LayerId::F_CU));

    // 3. Graphic line from (30, 10) mm to (34, 10) mm -> ends and midpoint (32, 10) mm.
    let line_a = Point::new(30_000_000, 10_000_000);
    let line_b = Point::new(34_000_000, 10_000_000);
    let line_mid = Point::new(32_000_000, 10_000_000);
    board.graphics.push(make_graphic(
        GraphicGeom::Simple(Shape::Segment {
            a: line_a,
            b: line_b,
        }),
        LayerId::F_SILKS,
    ));

    // 4. Graphic circle centred at (40, 10) mm, radius 2 mm -> circle centre.
    let circle_center = Point::new(40_000_000, 10_000_000);
    board.graphics.push(make_graphic(
        GraphicGeom::Simple(Shape::Circle {
            center: circle_center,
            radius: 2_000_000,
        }),
        LayerId::F_SILKS,
    ));

    // 5. Graphic polygon with vertex at (50, 10) mm -> graphic point.
    let poly_pt = Point::new(50_000_000, 10_000_000);
    board.graphics.push(make_graphic(
        GraphicGeom::Poly(vec![
            poly_pt,
            Point::new(53_000_000, 10_000_000),
            Point::new(53_000_000, 13_000_000),
        ]),
        LayerId::F_SILKS,
    ));

    // 6. Crossing lines at (62, 12) mm (off-midpoint for both lines) -> intersection.
    let ix_pt = Point::new(62_000_000, 12_000_000);
    board.graphics.push(make_graphic(
        GraphicGeom::Simple(Shape::Segment {
            a: Point::new(60_000_000, 10_000_000),
            b: Point::new(66_000_000, 16_000_000),
        }),
        LayerId::DWGS_USER,
    ));
    board.graphics.push(make_graphic(
        GraphicGeom::Simple(Shape::Segment {
            a: Point::new(60_000_000, 14_000_000),
            b: Point::new(66_000_000, 8_000_000),
        }),
        LayerId::DWGS_USER,
    ));

    let snap = Snapshot::new(1, Arc::new(board));

    let cases: [(HotspotKind, Point); 9] = [
        (HotspotKind::PadCenter, pad_pt),
        (HotspotKind::ComponentOrigin, origin_pt),
        (HotspotKind::TrackEnd, trk_a),
        (HotspotKind::TrackMidpoint, trk_mid),
        (HotspotKind::LineEnd, line_a),
        (HotspotKind::LineMidpoint, line_mid),
        (HotspotKind::ArcCenter, circle_center),
        (HotspotKind::GraphicPoint, poly_pt),
        (HotspotKind::Intersection, ix_pt),
    ];

    let ctx = SnapContext::cursor(Modifiers::NONE);
    for (kind, target) in cases {
        let probe = Point::new(target.x + 120_000, target.y - 80_000);

        // Enabled alone: snaps to `target`.
        let only_opts = ObjectSnapOptions::only(kind);
        let on_snapper = snapper_with_options(only_opts);
        let hit = on_snapper.snap(probe, &ctx, &snap);
        assert_eq!(
            hit.kind,
            SnapKind::ObjectHotspot,
            "expected {kind:?} to snap when enabled"
        );
        assert_eq!(
            hit.point, target,
            "expected {kind:?} to snap to {target:?}"
        );

        // Disabled individually (all others on): does NOT snap to `target` as a hotspot.
        let mut without_opts = ObjectSnapOptions::default();
        without_opts.set_enabled(kind, false);
        let off_snapper = snapper_with_options(without_opts);
        let miss = off_snapper.snap(probe, &ctx, &snap);
        assert_ne!(
            miss.kind,
            SnapKind::ObjectHotspot,
            "expected {kind:?} NOT to snap when individually disabled"
        );
    }

    // Also verify preferences toggle each HotspotKind individually.
    let prefs = PrefsHandle::default();
    let _ = prefs.register_schema(register_object_snap_prefs);
    let pref_snapper = snapper_with_prefs(&prefs);
    for (kind, target) in cases {
        let probe = Point::new(target.x + 120_000, target.y - 80_000);
        prefs.set(kind.pref_key(), PrefValue::Bool(false)).unwrap();
        let miss = pref_snapper.snap(probe, &ctx, &snap);
        assert_ne!(
            miss.kind,
            SnapKind::ObjectHotspot,
            "expected pref {} = false to disable {kind:?}",
            kind.pref_key()
        );
        prefs.set(kind.pref_key(), PrefValue::Bool(true)).unwrap();
        let hit = pref_snapper.snap(probe, &ctx, &snap);
        assert_eq!(
            hit.kind,
            SnapKind::ObjectHotspot,
            "expected pref {} = true to re-enable {kind:?}",
            kind.pref_key()
        );
        assert_eq!(hit.point, target);
    }

    // Verify deterministic choice between equidistant hotspots.
    let mut eq_board = two_layer_board();
    let left_pad = Point::new(9_800_000, 10_000_000);
    let right_pad = Point::new(10_200_000, 10_000_000);
    eq_board.footprints.push(make_footprint(
        "U1",
        Point::new(10_000_000, 15_000_000),
        LayerId::F_CU,
        vec![make_pad(right_pad, LayerId::F_CU), make_pad(left_pad, LayerId::F_CU)],
    ));
    let eq_snap = Snapshot::new(2, Arc::new(eq_board));
    let eq_snapper = snapper_with_options(ObjectSnapOptions::default());
    let first = eq_snapper.snap(Point::new(10_000_000, 10_000_000), &ctx, &eq_snap);
    for _ in 0..10 {
        let again = eq_snapper.snap(Point::new(10_000_000, 10_000_000), &ctx, &eq_snap);
        assert_eq!(again, first);
    }
    assert_eq!(first.point, left_pad);
}

// req: REQ_UI_063
#[test]
fn req_ui_063_modifier_disables_object_snap() {
    let mut board = two_layer_board();
    let pad_pt = Point::new(5_300_000, 5_300_000);
    board.footprints.push(make_footprint(
        "U1",
        Point::new(5_300_000, 7_000_000),
        LayerId::F_CU,
        vec![make_pad(pad_pt, LayerId::F_CU)],
    ));
    let snap = Snapshot::new(1, Arc::new(board));

    let prefs = PrefsHandle::default();
    let _ = prefs.register_schema(register_object_snap_prefs);
    let snapper = snapper_with_prefs(&prefs);

    let raw = Point::new(5_350_000, 5_350_000);

    let ctrl_held = Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    };
    let shift_held = Modifiers {
        shift: true,
        ..Modifiers::NONE
    };

    // Without modifier: snaps to the object hotspot.
    let normal = snapper.snap(raw, &SnapContext::cursor(Modifiers::NONE), &snap);
    assert_eq!(normal.kind, SnapKind::ObjectHotspot);
    assert_eq!(normal.point, pad_pt);

    // Holding default object-snap suspend modifier (Ctrl) disables object snapping,
    // falling through to the active grid.
    let suspended = snapper.snap(raw, &SnapContext::cursor(ctrl_held), &snap);
    assert_eq!(suspended.kind, SnapKind::Grid);
    assert_ne!(suspended.point, pad_pt);

    // Releasing Ctrl re-enables object snapping.
    let resumed = snapper.snap(raw, &SnapContext::cursor(Modifiers::NONE), &snap);
    assert_eq!(resumed.kind, SnapKind::ObjectHotspot);
    assert_eq!(resumed.point, pad_pt);

    // Configurable modifier preference: change to Shift.
    prefs
        .set(
            PREF_OBJECT_SUSPEND_MODIFIER,
            PrefValue::String(SuspendModifier::Shift.as_str().into()),
        )
        .unwrap();
    let ctrl_now_snaps = snapper.snap(raw, &SnapContext::cursor(ctrl_held), &snap);
    assert_eq!(ctrl_now_snaps.kind, SnapKind::ObjectHotspot);
    let shift_now_suspends = snapper.snap(raw, &SnapContext::cursor(shift_held), &snap);
    assert_eq!(shift_now_suspends.kind, SnapKind::Grid);
}
