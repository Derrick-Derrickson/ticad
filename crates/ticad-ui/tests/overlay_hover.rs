use std::sync::Arc;
use std::time::{Duration, Instant};
use ticad_core::Snapshot;
use ticad_edit::prefs::{PrefValue, Prefs, PrefsHandle, Schema};
use ticad_edit::snap::SnapKind;
use ticad_edit::state::{CursorState, EditorState};
use ticad_model::board::{Board, DrillInfo, LayerDef, Track, TrackGeom, UnusedLayers, Via};
use ticad_model::footprint::{Attrs, Footprint, FootprintOverrides, Heights};
use ticad_model::numeric::LengthUnit;
use ticad_model::pad::{FabProperty, MaskPaste, Pad};
use ticad_model::padstack::Padstack;
use ticad_model::units::Point;
use ticad_model::{LayerId, LayerSet, NetId, Nm, PadKind, PadShape};
use ticad_render::overlay::{
    OverlayColor, OverlayList, OverlayPalette, OverlayPrimitive, OverlayTheme, OverlayToken,
    draw_overlays,
};
use ticad_render::{Image, View};
use ticad_ui::overlays::OverlayProvider;
use ticad_ui::overlays::hover::{
    HOVER_CARD_DELAY, HoverHighlightMode, HoverProvider, HoverSettings, HoverSettingsHandle,
    HoverTracker, HoverTrackerHandle, PREF_HOVER_CARD_ENABLED, PREF_HOVER_HIGHLIGHT_ENABLED,
    PREF_HOVER_HIGHLIGHT_MODE, hover_card_rect, place_hover_card_anchor, place_hover_card_pos,
    register_hover_prefs, show_hover_card,
};

fn mm(v: f64) -> Nm {
    (v * 1_000_000.0).round() as Nm
}

fn test_view(center_mm: (f64, f64), size_mm: (f64, f64), px: (u32, u32)) -> View {
    View {
        center_mm,
        size_mm,
        px,
        layers: Vec::new(),
        background: [0.1, 0.1, 0.12],
        nets: Default::default(),
        classes: Default::default(),
        antialiasing: Default::default(),
    }
}

fn blank_image(w: u32, h: u32, rgb: [u8; 3]) -> Image {
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..(w * h) {
        rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    Image {
        width: w,
        height: h,
        rgba,
    }
}

fn count_non_bg_pixels_in_rect(
    img: &Image,
    bg: [u8; 3],
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
) -> usize {
    let mut count = 0;
    for y in y0.min(img.height)..y1.min(img.height) {
        for x in x0.min(img.width)..x1.min(img.width) {
            let i = ((y * img.width + x) * 4) as usize;
            if img.rgba[i] != bg[0] || img.rgba[i + 1] != bg[1] || img.rgba[i + 2] != bg[2] {
                count += 1;
            }
        }
    }
    count
}

fn make_pad(number: &str, pos: Point, size: (Nm, Nm), net: NetId) -> Pad {
    Pad {
        number: number.to_owned(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        angle: 0.0,
        size,
        drill: None,
        layers: LayerSet::single(LayerId::F_CU),
        net,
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
        fab_property: FabProperty::default(),
        uuid: format!("pad-{number}"),
    }
}

fn make_footprint(reference: &str, center_mm: (f64, f64), net: NetId) -> Footprint {
    let cx = mm(center_mm.0);
    let cy = mm(center_mm.1);
    Footprint {
        lib_id: "Test:Test".to_owned(),
        reference: reference.to_owned(),
        value: "10k".to_owned(),
        pos: Point::new(cx, cy),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked: false,
        pads: vec![make_pad("1", Point::new(cx, cy), (mm(1.6), mm(1.6)), net)],
        graphics: Vec::new(),
        barcodes: Vec::new(),
        mask_paste: MaskPaste::default(),
        zones: Vec::new(),
        private_layers: Vec::new(),
        net_tie_groups: Vec::new(),
        jumper_groups: Vec::new(),
        attrs: Attrs::default(),
        description: String::new(),
        keywords: String::new(),
        datasheet: String::new(),
        fields: Vec::new(),
        component_class: Vec::new(),
        heights: Heights::default(),
        embed_orientation: None,
        overrides: FootprintOverrides::default(),
        sheet_path: String::new(),
        symbol_path: String::new(),
        uuid: format!("fp-{reference}"),
    }
}

fn make_test_board() -> (Board, NetId, NetId) {
    let mut board = Board::new();
    board.layers.push(LayerDef {
        id: LayerId::F_CU,
        kind: "signal".to_owned(),
        user_name: None,
        function: None,
    });
    board.layers.push(LayerDef {
        id: LayerId::B_CU,
        kind: "signal".to_owned(),
        user_name: None,
        function: None,
    });
    let net_a = board.intern_net("SIG_A");
    let net_b = board.intern_net("SIG_B");
    Arc::make_mut(&mut board.rules).clearance = mm(0.25);

    // Track 1 on SIG_A at y = 20 mm, x = 10..30 mm
    board.tracks.push(Track {
        geom: TrackGeom::Segment {
            a: Point::new(mm(10.0), mm(20.0)),
            b: Point::new(mm(30.0), mm(20.0)),
        },
        width: mm(0.5),
        layer: LayerId::F_CU,
        net: net_a,
        locked: false,
        uuid: "trk-a1".to_owned(),
    });
    // Track 2 on SIG_A at y = 30 mm, x = 10..30 mm
    board.tracks.push(Track {
        geom: TrackGeom::Segment {
            a: Point::new(mm(10.0), mm(30.0)),
            b: Point::new(mm(30.0), mm(30.0)),
        },
        width: mm(0.5),
        layer: LayerId::F_CU,
        net: net_a,
        locked: false,
        uuid: "trk-a2".to_owned(),
    });
    // Via on SIG_A at (35, 30) mm
    board.vias.push(Via {
        pos: Point::new(mm(35.0), mm(30.0)),
        size: mm(0.8),
        drill: mm(0.4),
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: net_a,
        locked: false,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        uuid: "via-a1".to_owned(),
        drill_info: DrillInfo::default(),
    });
    // Pad on SIG_A at (5, 20) mm
    board.footprints.push(make_footprint("U1", (5.0, 20.0), net_a));

    // Track 3 on SIG_B at y = 50 mm, x = 10..30 mm
    board.tracks.push(Track {
        geom: TrackGeom::Segment {
            a: Point::new(mm(10.0), mm(50.0)),
            b: Point::new(mm(30.0), mm(50.0)),
        },
        width: mm(0.5),
        layer: LayerId::F_CU,
        net: net_b,
        locked: false,
        uuid: "trk-b1".to_owned(),
    });

    (board, net_a, net_b)
}

fn build_snapshot(board: Board) -> Snapshot {
    Snapshot::new(1, Arc::new(board))
}

fn set_cursor(editor: &mut EditorState, x_mm: f64, y_mm: f64) {
    let p = Point::new(mm(x_mm), mm(y_mm));
    editor.set_cursor(CursorState {
        raw: p,
        snapped: p,
        snap_kind: SnapKind::None,
        snap_target: None,
    });
}

fn primitive_y_range_mm(p: &OverlayPrimitive) -> Option<(f64, f64)> {
    match p {
        OverlayPrimitive::Line { a_mm, b_mm, .. } => Some((a_mm.1.min(b_mm.1), a_mm.1.max(b_mm.1))),
        OverlayPrimitive::Polyline { points_mm, .. } => {
            let mut min_y = f64::INFINITY;
            let mut max_y = f64::NEG_INFINITY;
            for pt in points_mm {
                min_y = min_y.min(pt.1);
                max_y = max_y.max(pt.1);
            }
            Some((min_y, max_y))
        }
        OverlayPrimitive::Rect { min_mm, max_mm, .. } => Some((min_mm.1, max_mm.1)),
        OverlayPrimitive::Circle {
            center_mm,
            radius_mm,
            ..
        } => Some((center_mm.1 - radius_mm, center_mm.1 + radius_mm)),
        _ => None,
    }
}

// req: REQ_UI_133
#[test]
fn req_ui_133_hover_highlight_object_or_net_toggle() {
    let (board, _net_a, _net_b) = make_test_board();
    let snap = build_snapshot(board);
    let view = test_view((25.0, 30.0), (60.0, 60.0), (600, 600));

    let mut schema = Schema::new();
    register_hover_prefs(&mut schema);
    let prefs = PrefsHandle::new(Prefs::new(schema));
    let settings = HoverSettingsHandle::default();
    settings.sync_from_prefs(&prefs);

    let provider = HoverProvider::with_handle(settings.clone());
    let mut editor = EditorState::new();
    // Point at track 1 on SIG_A (y = 20 mm)
    set_cursor(&mut editor, 20.0, 20.0);

    // 1. Object mode (default): outlines only track 1 around y = 20 mm, not track 2 (y = 30) or track 3 (y = 50).
    let mut out_obj = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut out_obj);
    assert!(
        !out_obj.is_empty(),
        "hover pre-highlight should outline the hovered object in object mode"
    );
    assert!(
        out_obj
            .primitives
            .iter()
            .all(|p| match p {
                OverlayPrimitive::Line { color, .. }
                | OverlayPrimitive::Polyline { color, .. } => {
                    *color == OverlayColor::Token(OverlayToken::Hover)
                }
                OverlayPrimitive::Rect { stroke, .. }
                | OverlayPrimitive::Circle { stroke, .. } => {
                    *stroke == Some(OverlayColor::Token(OverlayToken::Hover))
                }
                _ => true,
            }),
        "hover primitives must use OverlayToken::Hover"
    );
    assert!(
        out_obj
            .primitives
            .iter()
            .filter_map(primitive_y_range_mm)
            .all(|(y0, y1)| y0 >= 18.0 && y1 <= 22.0),
        "object mode must outline only the hovered track around y=20mm"
    );

    // 2. Net mode: outlines all items on SIG_A (y=20mm track & pad, y=30mm track & via), not SIG_B (y=50mm).
    prefs
        .set(
            PREF_HOVER_HIGHLIGHT_MODE,
            PrefValue::String(HoverHighlightMode::Net.as_str().into()),
        )
        .unwrap();
    assert!(settings.sync_from_prefs(&prefs));

    let mut out_net = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut out_net);
    let has_y20 = out_net
        .primitives
        .iter()
        .filter_map(primitive_y_range_mm)
        .any(|(y0, y1)| y0 >= 18.0 && y1 <= 22.0);
    let has_y30 = out_net
        .primitives
        .iter()
        .filter_map(primitive_y_range_mm)
        .any(|(y0, y1)| y0 >= 28.0 && y1 <= 32.0);
    let has_y50 = out_net
        .primitives
        .iter()
        .filter_map(primitive_y_range_mm)
        .any(|(y0, y1)| y0 >= 48.0 && y1 <= 52.0);
    assert!(has_y20, "net mode must outline track 1 at y=20mm");
    assert!(has_y30, "net mode must outline track 2 and via on SIG_A at y=30mm");
    assert!(!has_y50, "net mode must NOT outline track 3 on SIG_B at y=50mm");

    // Offscreen render confirms pixels appear at both y=20mm and y=30mm in Net mode
    let bg = [20, 20, 24];
    let palette = OverlayPalette::for_theme(OverlayTheme::Dark);
    let mut img_net = blank_image(600, 600, bg);
    draw_overlays(&mut img_net, &view, &out_net, &palette);
    // y=20mm in view (center 30, size 60 -> 0..60mm): py = (20/60)*600 = 200
    assert!(
        count_non_bg_pixels_in_rect(&img_net, bg, 100, 180, 300, 220) > 0,
        "offscreen render should draw hover outline at y=20mm"
    );
    // y=30mm -> py = 300
    assert!(
        count_non_bg_pixels_in_rect(&img_net, bg, 100, 280, 400, 320) > 0,
        "offscreen render should draw hover outline at y=30mm in net mode"
    );

    // 3. Toggle off: emits no primitives.
    prefs
        .set(PREF_HOVER_HIGHLIGHT_ENABLED, PrefValue::Bool(false))
        .unwrap();
    assert!(settings.sync_from_prefs(&prefs));

    let mut out_off = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut out_off);
    assert!(
        out_off.is_empty(),
        "hover pre-highlight must emit no primitives when disabled"
    );
}

#[test]
fn hover_status_summary_and_500ms_card_lifecycle() {
    let (board, _net_a, _net_b) = make_test_board();
    let snap = build_snapshot(board);
    let app = ticad_edit::appearance::Appearance::default();
    let filter = ticad_edit::pick::Filter::all();
    let mut tracker = HoverTracker::new();
    let settings = HoverSettings {
        enabled: true,
        mode: HoverHighlightMode::Object,
        card_enabled: true,
        max_net_items: 256,
    };

    let t0 = Instant::now();
    // Move pointer onto Track 1 (SIG_A, F.Cu, width 0.5 mm)
    tracker.update_pointer(
        &snap,
        &app,
        &filter,
        Some(Point::new(mm(20.0), mm(20.0))),
        Some(egui::pos2(200.0, 200.0)),
        LengthUnit::Mm,
        t0,
    );

    let summary = tracker
        .summary
        .as_ref()
        .expect("hovering an object must immediately produce a status summary");
    assert!(summary.net_or_ref.contains("SIG_A"));
    assert!(summary.layer.contains("F.Cu"));
    assert!(!summary.dimension.is_empty());

    // Before 500 ms: card must NOT be ready
    assert!(!tracker.should_show_card(settings, t0 + Duration::from_millis(400)));
    // At 500 ms without movement: card opens and resolves rule values
    assert!(tracker.should_show_card(settings, t0 + HOVER_CARD_DELAY));
    let rules = tracker.ensure_card_rules(&snap, LengthUnit::Mm);
    assert!(
        rules.iter().any(|r| r.contains("0.2500 mm")),
        "hover card rules must include resolved clearance (0.2500 mm), got {rules:?}"
    );

    // First pointer movement that leaves the object closes the card immediately (UIG-054)
    tracker.update_pointer(
        &snap,
        &app,
        &filter,
        Some(Point::new(mm(20.0), mm(10.0))),
        Some(egui::pos2(200.0, 100.0)),
        LengthUnit::Mm,
        t0 + Duration::from_millis(600),
    );
    assert!(tracker.target.is_none());
    assert!(tracker.summary.is_none());
    assert!(!tracker.should_show_card(settings, t0 + Duration::from_millis(1200)));

    // Card toggle off disables the card even after 500 ms
    let prefs_schema = {
        let mut s = Schema::new();
        register_hover_prefs(&mut s);
        s
    };
    let prefs = PrefsHandle::new(Prefs::new(prefs_schema));
    prefs
        .set(PREF_HOVER_CARD_ENABLED, PrefValue::Bool(false))
        .unwrap();
    let handle = HoverSettingsHandle::default();
    handle.sync_from_prefs(&prefs);
    assert!(!handle.get().card_enabled);
}

#[test]
fn hover_card_placement_never_covers_cursor() {
    let canvas = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(800.0, 600.0));
    let card_size = egui::vec2(220.0, 90.0);

    for cursor in [
        egui::pos2(100.0, 100.0),
        egui::pos2(780.0, 100.0),
        egui::pos2(100.0, 580.0),
        egui::pos2(780.0, 580.0),
    ] {
        let pos = place_hover_card_pos(cursor, card_size, canvas);
        let card_rect = egui::Rect::from_min_size(pos, card_size);
        assert!(
            !card_rect.contains(cursor),
            "hover card {card_rect:?} must never cover cursor {cursor:?}"
        );
    }
}

#[test]
fn hover_net_mode_respects_max_net_items_budget() {
    let mut board = Board::new();
    board.layers.push(LayerDef {
        id: LayerId::F_CU,
        kind: "signal".to_owned(),
        user_name: None,
        function: None,
    });
    let net = board.intern_net("BIG_NET");
    for i in 0..40 {
        let y = 10.0 + i as f64 * 1.0;
        board.tracks.push(Track {
            geom: TrackGeom::Segment {
                a: Point::new(mm(10.0), mm(y)),
                b: Point::new(mm(20.0), mm(y)),
            },
            width: mm(0.2),
            layer: LayerId::F_CU,
            net,
            locked: false,
            uuid: format!("trk-{i}"),
        });
    }
    let snap = build_snapshot(board);
    let view = test_view((15.0, 25.0), (100.0, 100.0), (600, 600));
    let settings = HoverSettingsHandle::new(HoverSettings {
        enabled: true,
        mode: HoverHighlightMode::Net,
        card_enabled: true,
        max_net_items: 5,
    });
    let provider = HoverProvider::with_handle(settings);
    let mut editor = EditorState::new();
    set_cursor(&mut editor, 15.0, 10.0);

    let mut out = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut out);
    assert!(
        out.len() <= 5,
        "net hover outline emission must be capped at max_net_items (5), got {}",
        out.len()
    );
}

#[test]
fn hover_card_anchor_grows_away_from_cursor_even_when_taller_than_estimate() {
    let canvas = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(800.0, 600.0));
    let hint_size = egui::vec2(260.0, 110.0);
    // Real card can be much taller/wider than the 260x110 estimate when title wraps and
    // clearance, netclass, and Locked lines are present.
    let actual_tall = egui::vec2(300.0, 240.0);

    for cursor in [
        egui::pos2(100.0, 100.0),
        egui::pos2(780.0, 100.0),
        egui::pos2(100.0, 580.0),
        egui::pos2(780.0, 580.0),
        egui::pos2(400.0, 590.0),
        egui::pos2(790.0, 300.0),
    ] {
        let placement = place_hover_card_anchor(cursor, hint_size, canvas);
        let rect = hover_card_rect(placement, actual_tall);
        assert!(
            !rect.contains(cursor),
            "tall/wide hover card {rect:?} must never cover cursor {cursor:?}"
        );
    }

    // Headless egui pass with a long wrapped title + rules near the bottom-right corner
    let mut board = Board::new();
    board.layers.push(LayerDef {
        id: LayerId::F_CU,
        kind: "signal".to_owned(),
        user_name: None,
        function: None,
    });
    let long_net = board.intern_net("/hier/very/long/differential/net/name_p");
    board.footprints.push(make_footprint("U12", (10.0, 10.0), long_net));
    board.tracks.push(Track {
        geom: TrackGeom::Segment {
            a: Point::new(mm(10.0), mm(10.0)),
            b: Point::new(mm(20.0), mm(10.0)),
        },
        width: mm(0.25),
        layer: LayerId::F_CU,
        net: long_net,
        locked: true,
        uuid: "trk-long".to_owned(),
    });
    let snap = build_snapshot(board);
    let app = ticad_edit::appearance::Appearance::default();
    let filter = ticad_edit::pick::Filter::all();
    let mut tracker = HoverTracker::new();
    let t0 = Instant::now();
    let cursor = egui::pos2(780.0, 580.0);
    tracker.update_pointer(
        &snap,
        &app,
        &filter,
        Some(Point::new(mm(15.0), mm(10.0))),
        Some(cursor),
        LengthUnit::Mm,
        t0,
    );
    let settings = HoverSettings::default();
    let tokens = ticad_ui::tokens::Tokens::dark();
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        show_hover_card(
            ui.ctx(),
            canvas,
            &mut tracker,
            &snap,
            LengthUnit::Mm,
            settings,
            &tokens,
            t0 + HOVER_CARD_DELAY,
        );
    });
    output.textures_delta.clear();
    let measured = tracker
        .last_card_size
        .expect("show_hover_card should record the rendered card size");
    assert!(measured.x > 0.0 && measured.y > 0.0);
    let placement = place_hover_card_anchor(cursor, measured, canvas);
    let rendered_rect = hover_card_rect(placement, measured);
    assert!(
        !rendered_rect.contains(cursor),
        "rendered card {rendered_rect:?} must not overlap cursor {cursor:?}"
    );
}

#[test]
fn hover_provider_respects_cleared_tracker_and_cached_none() {
    let (board, _net_a, _net_b) = make_test_board();
    let snap = build_snapshot(board);
    let view = test_view((25.0, 30.0), (60.0, 60.0), (600, 600));
    let settings = HoverSettingsHandle::default();
    let tracker_handle = HoverTrackerHandle::new();
    let app_handle = ticad_edit::appearance::AppearanceHandle::default();
    let provider =
        HoverProvider::with_shared(settings, tracker_handle.clone(), app_handle.clone());

    let mut editor = EditorState::new();
    // Editor cursor is over Track 1 (20, 20), but tracker is cleared (e.g. during pan drag or off canvas).
    set_cursor(&mut editor, 20.0, 20.0);
    tracker_handle.with_lock(|tr| tr.clear());

    let mut out_cleared = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut out_cleared);
    assert!(
        out_cleared.is_empty(),
        "cleared tracker (pan/off-canvas) must suppress hover outline even when editor.cursor is set"
    );

    // Cached 'no target' result at (snapshot.rev, cursor.raw) must be authoritative (no fallback pick).
    tracker_handle.with_lock(|tr| {
        tr.snapshot_rev = snap.rev;
        tr.pointer_board = Some(Point::new(mm(20.0), mm(20.0)));
        tr.target = None;
    });
    let mut out_cached_none = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut out_cached_none);
    assert!(
        out_cached_none.is_empty(),
        "cached None target must be authoritative without running fallback pick"
    );
}

#[test]
fn hover_arc_track_reports_arc_length_not_chord_length() {
    let mut board = Board::new();
    board.layers.push(LayerDef {
        id: LayerId::F_CU,
        kind: "signal".to_owned(),
        user_name: None,
        function: None,
    });
    let net = board.intern_net("ARC_NET");
    // Quarter-circle arc of radius 10 mm centered at (0, 0):
    // start = (10, 0), mid = (10*cos(45°), 10*sin(45°)), end = (0, 10)
    // Chord length = 14.1421 mm, Arc length = 10 * pi / 2 = 15.7080 mm.
    let mid_coord = (10.0_f64 * std::f64::consts::FRAC_1_SQRT_2 * 1_000_000.0).round() as Nm;
    board.tracks.push(Track {
        geom: TrackGeom::Arc {
            start: Point::new(mm(10.0), mm(0.0)),
            mid: Point::new(mid_coord, mid_coord),
            end: Point::new(mm(0.0), mm(10.0)),
        },
        width: mm(0.5),
        layer: LayerId::F_CU,
        net,
        locked: false,
        uuid: "arc-1".to_owned(),
    });
    let snap = build_snapshot(board);
    let app = ticad_edit::appearance::Appearance::default();
    let filter = ticad_edit::pick::Filter::all();
    let mut tracker = HoverTracker::new();
    tracker.update_pointer(
        &snap,
        &app,
        &filter,
        Some(Point::new(mid_coord, mid_coord)),
        Some(egui::pos2(100.0, 100.0)),
        LengthUnit::Mm,
        Instant::now(),
    );
    let summary = tracker.summary.expect("arc track should be picked");
    assert!(
        summary.dimension.contains("15.7080 mm"),
        "arc track L should report arc length (~15.7080 mm), got '{}'",
        summary.dimension
    );
}

#[test]
fn hover_net_mode_favours_visible_items_over_offscreen_tracks() {
    let mut board = Board::new();
    board.layers.push(LayerDef {
        id: LayerId::F_CU,
        kind: "signal".to_owned(),
        user_name: None,
        function: None,
    });
    let net = board.intern_net("GND");
    // 20 off-screen tracks at x = 500..510 mm
    for i in 0..20 {
        let y = 10.0 + i as f64;
        board.tracks.push(Track {
            geom: TrackGeom::Segment {
                a: Point::new(mm(500.0), mm(y)),
                b: Point::new(mm(510.0), mm(y)),
            },
            width: mm(0.2),
            layer: LayerId::F_CU,
            net,
            locked: false,
            uuid: format!("offscreen-trk-{i}"),
        });
    }
    // Visible track and visible pad inside view centered at (20, 20), size (40, 40)
    board.tracks.push(Track {
        geom: TrackGeom::Segment {
            a: Point::new(mm(10.0), mm(20.0)),
            b: Point::new(mm(30.0), mm(20.0)),
        },
        width: mm(0.5),
        layer: LayerId::F_CU,
        net,
        locked: false,
        uuid: "visible-trk".to_owned(),
    });
    board.footprints.push(make_footprint("U1", (25.0, 25.0), net));

    let snap = build_snapshot(board);
    let view = test_view((20.0, 20.0), (40.0, 40.0), (400, 400));
    let settings = HoverSettingsHandle::new(HoverSettings {
        enabled: true,
        mode: HoverHighlightMode::Net,
        card_enabled: true,
        max_net_items: 5,
    });
    let provider = HoverProvider::with_handle(settings);
    let mut editor = EditorState::new();
    set_cursor(&mut editor, 20.0, 20.0);

    let mut out = OverlayList::new();
    provider.build(&snap, &editor, &view, &mut out);
    assert_eq!(
        out.len(),
        2,
        "only the 2 visible net items (1 track + 1 pad) should be outlined, skipping 20 off-screen tracks"
    );
}

#[test]
fn hover_card_rules_reuse_snapshot_item_index() {
    let (board, _net_a, _net_b) = make_test_board();
    let idx = Arc::new(ticad_geom::ItemIndex::build(&board));
    let snap = build_snapshot(board).with_part(
        1,
        ticad_core::snapshot::Part::Stage(ticad_engine::pipeline::index::KEY, idx),
    );
    let app = ticad_edit::appearance::Appearance::default();
    let filter = ticad_edit::pick::Filter::all();
    let mut tracker = HoverTracker::new();
    tracker.update_pointer(
        &snap,
        &app,
        &filter,
        Some(Point::new(mm(20.0), mm(20.0))),
        Some(egui::pos2(200.0, 200.0)),
        LengthUnit::Mm,
        Instant::now(),
    );
    let rules = tracker.ensure_card_rules(&snap, LengthUnit::Mm);
    assert!(
        rules.iter().any(|r| r.contains("0.2500 mm")),
        "hover card rules via snapshot ItemIndex must include clearance (0.2500 mm), got {rules:?}"
    );
}
