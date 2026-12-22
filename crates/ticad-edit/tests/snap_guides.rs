//! Acceptance tests for dynamic alignment guides (T2.132: REQ_UI_058, REQ_UI_059, ARCH_UI_007).

use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_edit::prefs::{PrefValue, PrefsHandle};
use ticad_edit::snap::{SnapContext, SnapKind, Snapper, SuspendModifier};
use ticad_edit::snap_guides::{
    build_alignment_guides_overlay, register_alignment_guide_prefs, AlignmentGuideOptions,
    DynamicGuideSource, ALIGNMENT_GUIDE_PATTERN, PREF_ALIGN_GUIDE_ENABLED,
    PREF_ALIGN_GUIDE_TOLERANCE_NM,
};
use ticad_edit::snap_objects::{ObjectHotspotSource, ObjectSnapScope};
use ticad_edit::tool::Modifiers;
use ticad_model::board::{Graphic, GraphicGeom, LayerDef, Shape, Track, TrackGeom};
use ticad_model::footprint::{Attrs, FootprintOverrides, Heights, MountType};
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::units::{Point, Rect};
use ticad_model::{Board, Footprint, LayerId, LayerSet, NetId, Pad, PadKind, PadShape, UnusedLayers};
use ticad_render::overlay::{
    OverlayColor, OverlayList, OverlayPrimitive, OverlayToken, StrokePattern,
};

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

// req: REQ_UI_058
#[test]
fn req_ui_058_guide_drawn_when_aligned() {
    let mut board = two_layer_board();
    let pad_pos = Point::mm(10.0, 20.0);
    board
        .footprints
        .push(make_footprint("U1", pad_pos, LayerId::F_CU, vec![make_pad(pad_pos, LayerId::F_CU)]));
    let snap = Snapshot::new(0, Arc::new(board));

    let mut snapper = Snapper::new();
    snapper.add_source(Box::new(DynamicGuideSource::new()));

    let view = Rect::from_points(Point::mm(0.0, 0.0), Point::mm(50.0, 50.0));
    let ctx = SnapContext::cursor(Modifiers::NONE)
        .with_active_layer(LayerId::F_CU)
        .with_view_rect(view);

    // Horizontally aligned within tolerance (0.5 mm default).
    let res_h = snapper.snap(Point::mm(18.0, 20.15), &ctx, &snap);
    assert_eq!(res_h.kind, SnapKind::AlignmentGuide);
    assert_eq!(res_h.guides.len(), 1);
    assert_eq!(res_h.guides[0].a, pad_pos);
    assert_eq!(res_h.guides[0].b, Point::mm(18.0, 20.0));

    // Overlay draws the guide with a dashed pattern distinct from solid selection and dotted grid (UIG-045).
    let mut overlay = OverlayList::new();
    build_alignment_guides_overlay(&res_h.guides, &mut overlay);
    assert!(
        matches!(ALIGNMENT_GUIDE_PATTERN, StrokePattern::Dashed { .. }),
        "alignment guide pattern must be dashed to differ from solid selection and dotted grid"
    );
    let has_dashed_line = overlay.primitives.iter().any(|p| {
        matches!(
            p,
            OverlayPrimitive::Line {
                a_mm,
                b_mm,
                color: OverlayColor::Token(OverlayToken::Info),
                pattern,
                ..
            } if *pattern == ALIGNMENT_GUIDE_PATTERN
                && *a_mm == (10.0, 20.0)
                && *b_mm == (18.0, 20.0)
        )
    });
    assert!(has_dashed_line, "expected dashed alignment guide line in overlay");
    let has_hotspot_glyph = overlay.primitives.iter().any(|p| {
        matches!(
            p,
            OverlayPrimitive::GlyphMarker { at_mm, .. } if *at_mm == (10.0, 20.0)
        )
    });
    assert!(has_hotspot_glyph, "expected hotspot glyph marker at guide origin");

    // Vertically aligned within tolerance.
    let res_v = snapper.snap(Point::mm(10.15, 32.0), &ctx, &snap);
    assert_eq!(res_v.kind, SnapKind::AlignmentGuide);
    assert_eq!(res_v.guides.len(), 1);
    assert_eq!(res_v.guides[0].a, pad_pos);
    assert_eq!(res_v.guides[0].b, Point::mm(10.0, 32.0));

    // Outside tolerance: no alignment guide emitted.
    let res_far = snapper.snap(Point::mm(18.0, 22.0), &ctx, &snap);
    assert_ne!(res_far.kind, SnapKind::AlignmentGuide);
    assert!(res_far.guides.is_empty());
}

// req: REQ_UI_059
#[test]
fn req_ui_059_cursor_snaps_onto_guide() {
    let mut board = two_layer_board();
    let pad1 = Point::mm(10.0, 20.0);
    let pad2 = Point::mm(30.0, 40.0);
    board
        .footprints
        .push(make_footprint("U1", pad1, LayerId::F_CU, vec![make_pad(pad1, LayerId::F_CU)]));
    board
        .footprints
        .push(make_footprint("U2", pad2, LayerId::F_CU, vec![make_pad(pad2, LayerId::F_CU)]));
    // Track midpoint / endpoint at (25, 10) -> (35, 10)
    board
        .tracks
        .push(make_track(Point::mm(25.0, 10.0), Point::mm(35.0, 10.0), LayerId::F_CU));
    // Graphic line outside the view rect
    board.graphics.push(Graphic {
        geom: GraphicGeom::Simple(Shape::Segment {
            a: Point::mm(120.0, 25.0),
            b: Point::mm(140.0, 25.0),
        }),
        width: 150_000,
        layer: LayerId::F_CU,
        filled: false,
        net: NetId::NONE,
        uuid: "gfx-outside".into(),
    });
    let snap = Snapshot::new(0, Arc::new(board));

    let mut snapper = Snapper::new();
    snapper.add_source(Box::new(ObjectHotspotSource::new()));
    snapper.add_source(Box::new(DynamicGuideSource::new()));

    let view = Rect::from_points(Point::mm(0.0, 0.0), Point::mm(50.0, 50.0));
    let ctx = SnapContext::cursor(Modifiers::NONE)
        .with_active_layer(LayerId::F_CU)
        .with_view_rect(view);

    // 1. Horizontal snap: Y snaps to 20.0 mm, X remains raw 15.23 mm.
    let res_h = snapper.snap(Point::mm(15.23, 20.2), &ctx, &snap);
    assert_eq!(res_h.kind, SnapKind::AlignmentGuide);
    assert_eq!(res_h.point, Point::mm(15.23, 20.0));

    // 2. Vertical snap: X snaps to 10.0 mm, Y remains raw 27.41 mm.
    let res_v = snapper.snap(Point::mm(9.8, 27.41), &ctx, &snap);
    assert_eq!(res_v.kind, SnapKind::AlignmentGuide);
    assert_eq!(res_v.point, Point::mm(10.0, 27.41));

    // 3. Dual-axis snap: H from pad1 (y=20) and V from pad2 (x=30).
    let res_both = snapper.snap(Point::mm(30.15, 19.85), &ctx, &snap);
    assert_eq!(res_both.kind, SnapKind::AlignmentGuide);
    assert_eq!(res_both.point, Point::mm(30.0, 20.0));
    assert_eq!(res_both.guides.len(), 2);

    // 4. Priority: direct hotspot wins over alignment guide when within hotspot distance.
    let res_hotspot = snapper.snap(Point::mm(10.1, 20.1), &ctx, &snap);
    assert_eq!(res_hotspot.kind, SnapKind::ObjectHotspot);
    assert_eq!(res_hotspot.point, pad1);

    // 5. View-boundedness: object at y=25.0 outside `view` (x=120..140) is NOT a candidate.
    let res_outside_view = snapper.snap(Point::mm(15.0, 25.1), &ctx, &snap);
    assert_ne!(res_outside_view.kind, SnapKind::AlignmentGuide);

    // Expanding view to include (120..140, 25) enables the guide.
    let wide_ctx = ctx.with_view_rect(Rect::from_points(Point::mm(0.0, 0.0), Point::mm(150.0, 50.0)));
    let res_in_wide_view = snapper.snap(Point::mm(15.0, 25.1), &wide_ctx, &snap);
    assert_eq!(res_in_wide_view.kind, SnapKind::AlignmentGuide);
    assert_eq!(res_in_wide_view.point, Point::mm(15.0, 25.0));
}

#[test]
fn prefs_scope_and_suspend_control_alignment_guides() {
    let mut board = two_layer_board();
    let pad_b = Point::mm(10.0, 20.0);
    board
        .footprints
        .push(make_footprint("U1", pad_b, LayerId::B_CU, vec![make_pad(pad_b, LayerId::B_CU)]));
    let snap = Snapshot::new(0, Arc::new(board));

    let prefs = PrefsHandle::default();
    prefs.register_schema(register_alignment_guide_prefs).unwrap();

    let mut snapper = Snapper::new();
    snapper.add_source(Box::new(DynamicGuideSource::with_prefs(prefs.clone())));

    let view = Rect::from_points(Point::mm(0.0, 0.0), Point::mm(50.0, 50.0));
    let ctx = SnapContext::cursor(Modifiers::NONE)
        .with_active_layer(LayerId::F_CU)
        .with_view_rect(view);

    // Default tolerance 0.5 mm snaps at 0.3 mm offset.
    let res = snapper.snap(Point::mm(20.0, 20.3), &ctx, &snap);
    assert_eq!(res.kind, SnapKind::AlignmentGuide);

    // Narrow tolerance to 0.1 mm -> no longer snaps at 0.3 mm offset.
    prefs.set(PREF_ALIGN_GUIDE_TOLERANCE_NM, PrefValue::Int(100_000)).unwrap();
    let res_narrow = snapper.snap(Point::mm(20.0, 20.3), &ctx, &snap);
    assert_ne!(res_narrow.kind, SnapKind::AlignmentGuide);

    // Restore tolerance, disable alignment guides via pref.
    prefs.set(PREF_ALIGN_GUIDE_TOLERANCE_NM, PrefValue::Int(500_000)).unwrap();
    prefs.set(PREF_ALIGN_GUIDE_ENABLED, PrefValue::Bool(false)).unwrap();
    let res_disabled = snapper.snap(Point::mm(20.0, 20.3), &ctx, &snap);
    assert_ne!(res_disabled.kind, SnapKind::AlignmentGuide);

    // ActiveLayer scope ignores B.Cu pad when active layer is F.Cu.
    let scoped_src = DynamicGuideSource::with_options(AlignmentGuideOptions {
        scope: ObjectSnapScope::ActiveLayer,
        suspend_modifier: SuspendModifier::Ctrl,
        ..AlignmentGuideOptions::default()
    });
    let mut scoped_snapper = Snapper::new();
    scoped_snapper.add_source(Box::new(scoped_src));
    let res_active = scoped_snapper.snap(Point::mm(20.0, 20.3), &ctx, &snap);
    assert_ne!(res_active.kind, SnapKind::AlignmentGuide);

    // When active layer is B.Cu, it snaps unless Ctrl suspend modifier is held.
    let ctx_b = ctx.with_active_layer(LayerId::B_CU);
    assert_eq!(
        scoped_snapper.snap(Point::mm(20.0, 20.3), &ctx_b, &snap).kind,
        SnapKind::AlignmentGuide
    );
    let ctx_ctrl = ctx_b.with_modifiers(Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    });
    assert_ne!(
        scoped_snapper.snap(Point::mm(20.0, 20.3), &ctx_ctrl, &snap).kind,
        SnapKind::AlignmentGuide
    );
}
