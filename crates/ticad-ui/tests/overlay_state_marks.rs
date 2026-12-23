use std::sync::Arc;
use ticad_core::Snapshot;
use ticad_core::lock::set_locked;
use ticad_edit::state::EditorState;
use ticad_model::board::{
    Board, DrillInfo, Track, TrackGeom, UnusedLayers, Via, Zone, ZoneConnection,
};
use ticad_model::footprint::{Attrs, Footprint, FootprintOverrides, Heights};
use ticad_model::pad::{FabProperty, MaskPaste, Pad};
use ticad_model::padstack::Padstack;
use ticad_model::units::Point;
use ticad_model::{LayerId, LayerSet, NetId, Nm, PadKind, PadShape};

fn mm(v: f64) -> Nm {
    (v * 1_000_000.0).round() as Nm
}
use ticad_render::overlay::{
    GlyphKind, OverlayList, OverlayPalette, OverlayPrimitive, OverlayTheme, StrokePattern,
    draw_overlays,
};
use ticad_render::scene::SceneLayer;
use ticad_render::{Image, View};
use ticad_ui::overlays::state_marks::StateMarksProvider;
use ticad_ui::overlays::{OverlayProvider, OverlayRegistry};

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

fn make_pad(number: &str, pos: Point, size: (Nm, Nm)) -> Pad {
    Pad {
        number: number.to_owned(),
        kind: PadKind::Smd,
        shape: PadShape::Rect,
        pos,
        angle: 0.0,
        size,
        drill: None,
        layers: LayerSet::single(LayerId::F_CU),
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
        fab_property: FabProperty::default(),
        uuid: format!("pad-{number}"),
    }
}

fn make_footprint(reference: &str, center_mm: (f64, f64), locked: bool) -> Footprint {
    let cx = mm(center_mm.0);
    let cy = mm(center_mm.1);
    let pads = vec![
        make_pad("1", Point::new(cx - mm(2.0), cy), (mm(1.5), mm(2.0))),
        make_pad("2", Point::new(cx + mm(2.0), cy), (mm(1.5), mm(2.0))),
    ];
    Footprint {
        lib_id: "Test:Test".to_owned(),
        reference: reference.to_owned(),
        value: "10k".to_owned(),
        pos: Point::new(cx, cy),
        angle: 0.0,
        layer: LayerId::F_CU,
        locked,
        pads,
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

fn count_non_bg_pixels_in_rect(
    img: &Image,
    bg: [u8; 3],
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
) -> usize {
    let mut count = 0;
    for y in y0..y1.min(img.height) {
        for x in x0..x1.min(img.width) {
            let idx = ((y * img.width + x) * 4) as usize;
            let px = &img.rgba[idx..idx + 3];
            if px != bg {
                count += 1;
            }
        }
    }
    count
}

// req: REQ_UI_019
#[test]
fn req_ui_019_locked_objects_drawn_differently() {
    let mut board = Board::default();
    board
        .footprints
        .push(make_footprint("U_LOCKED", (15.0, 20.0), true));
    board
        .footprints
        .push(make_footprint("U_FREE", (45.0, 20.0), false));

    let snap = Arc::new(Snapshot::new(1, Arc::new(board)));
    let editor = EditorState::new();
    let view = test_view((30.0, 20.0), (60.0, 40.0), (600, 400));

    let registry = OverlayRegistry::with_defaults();
    let list = registry.assemble(&snap, &editor, &view);

    let lock_glyphs: Vec<_> = list
        .primitives
        .iter()
        .filter_map(|p| match p {
            OverlayPrimitive::GlyphMarker {
                at_mm,
                kind: GlyphKind::Lock,
                ..
            } => Some(*at_mm),
            _ => None,
        })
        .collect();
    assert_eq!(
        lock_glyphs.len(),
        1,
        "only the locked footprint should emit a Lock glyph"
    );
    assert!(
        (lock_glyphs[0].0 - 15.0).abs() < 5.0 && (lock_glyphs[0].1 - 20.0).abs() < 5.0,
        "Lock glyph should be near U_LOCKED, got {:?}",
        lock_glyphs[0]
    );

    let has_non_solid_outline = list.primitives.iter().any(|p| match p {
        OverlayPrimitive::Rect {
            stroke: Some(_),
            pattern,
            ..
        } => *pattern != StrokePattern::Solid,
        _ => false,
    });
    assert!(
        has_non_solid_outline,
        "locked object must have a distinct non-solid outline pattern (UIG-045)"
    );

    let mut marks_only = OverlayList::new();
    StateMarksProvider::new().build(&snap, &editor, &view, &mut marks_only);

    let mut img = blank_image(600, 400, [20, 20, 24]);
    let palette = OverlayPalette::for_theme(OverlayTheme::Dark);
    draw_overlays(&mut img, &view, &marks_only, &palette);

    let locked_px = count_non_bg_pixels_in_rect(&img, [20, 20, 24], 50, 100, 250, 300);
    let free_px = count_non_bg_pixels_in_rect(&img, [20, 20, 24], 350, 100, 550, 300);
    assert!(
        locked_px > 20,
        "locked object overlay should draw visible pixels, got {locked_px}"
    );
    assert_eq!(
        free_px, 0,
        "unlocked object should not draw state-mark overlay pixels, got {free_px}"
    );
}

// req: REQ_BRD_109
#[test]
fn req_brd_109_lock_state_shown() {
    let mut board = Board::default();
    board
        .footprints
        .push(make_footprint("U1", (15.0, 20.0), true));
    board.tracks.push(Track {
        geom: TrackGeom::Segment {
            a: Point::new(mm(25.0), mm(15.0)),
            b: Point::new(mm(35.0), mm(25.0)),
        },
        width: mm(0.5),
        layer: LayerId::F_CU,
        net: NetId::NONE,
        locked: true,
        uuid: "trk-locked".to_owned(),
    });
    board.vias.push(Via {
        pos: Point::new(mm(45.0), mm(20.0)),
        size: mm(1.6),
        drill: mm(0.8),
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: true,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        uuid: "via-locked".to_owned(),
        drill_info: DrillInfo::default(),
    });
    board.zones.push(Zone {
        net: NetId::NONE,
        layers: LayerSet::single(LayerId::F_CU),
        name: String::new(),
        priority: 0,
        outline: vec![vec![
            Point::new(mm(5.0), mm(30.0)),
            Point::new(mm(20.0), mm(30.0)),
            Point::new(mm(20.0), mm(36.0)),
            Point::new(mm(5.0), mm(36.0)),
        ]],
        fills: Arc::new(Vec::new()),
        clearance: mm(0.2),
        min_thickness: mm(0.2),
        thermal_gap: mm(0.3),
        thermal_bridge_width: mm(0.3),
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "zone-locked".to_owned(),
    });
    set_locked(&mut board, "zone-locked", true).unwrap();

    // Out-of-view locked footprint should be culled.
    board
        .footprints
        .push(make_footprint("U_OOB", (500.0, 500.0), true));

    let provider = StateMarksProvider::new();
    let editor = EditorState::new();
    let view = test_view((30.0, 22.0), (60.0, 40.0), (600, 400));

    let snap_locked = Arc::new(Snapshot::new(1, Arc::new(board.clone())));
    let mut out = OverlayList::new();
    provider.build(&snap_locked, &editor, &view, &mut out);

    let lock_count = out
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                OverlayPrimitive::GlyphMarker {
                    kind: GlyphKind::Lock,
                    ..
                }
            )
        })
        .count();
    assert_eq!(
        lock_count, 4,
        "all 4 in-view locked items (footprint, track, via, zone) must show lock state, while OOB is culled"
    );

    // Zoomed way out: items below size threshold are suppressed.
    let tiny_view = test_view((30.0, 22.0), (10_000.0, 10_000.0), (200, 200));
    let mut tiny_out = OverlayList::new();
    provider.build(&snap_locked, &editor, &tiny_view, &mut tiny_out);
    assert!(
        tiny_out.is_empty(),
        "items below pixel size threshold should be suppressed when zoomed way out"
    );

    // Unlocking the track and via removes their lock marks.
    set_locked(&mut board, "trk-locked", false).unwrap();
    set_locked(&mut board, "via-locked", false).unwrap();
    let snap_unlocked = Arc::new(Snapshot::new(2, Arc::new(board)));
    let mut out_after = OverlayList::new();
    provider.build(&snap_unlocked, &editor, &view, &mut out_after);
    let lock_count_after = out_after
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                OverlayPrimitive::GlyphMarker {
                    kind: GlyphKind::Lock,
                    ..
                }
            )
        })
        .count();
    assert_eq!(
        lock_count_after, 2,
        "unlocking track and via should remove their lock marks"
    );
}

// req: REQ_BRD_196
#[test]
fn req_brd_196_not_fitted_components_distinguished() {
    let mut board = Board::default();
    let fp1 = make_footprint("U1", (15.0, 20.0), false);
    let fp2 = make_footprint("U2", (45.0, 20.0), false);
    let u1_id = fp1.uuid.clone();
    let u2_id = fp2.uuid.clone();
    board.footprints.push(fp1);
    board.footprints.push(fp2);

    let var_a = board.add_variant("VarA");
    board
        .variant_mut(&var_a)
        .unwrap()
        .set_fitted(&u1_id, Some(false));
    board
        .variant_mut(&var_a)
        .unwrap()
        .set_fitted(&u2_id, Some(true));

    let var_b = board.add_variant("VarB");
    board
        .variant_mut(&var_b)
        .unwrap()
        .set_fitted(&u1_id, Some(true));
    board
        .variant_mut(&var_b)
        .unwrap()
        .set_fitted(&u2_id, Some(false));

    let provider = StateMarksProvider::new();
    let editor = EditorState::new();
    let view = test_view((30.0, 20.0), (60.0, 40.0), (600, 400));
    let palette = OverlayPalette::for_theme(OverlayTheme::Dark);

    // Activate VarA: U1 is not fitted, U2 is fitted.
    assert!(board.set_active_variant(Some(&var_a)));
    let snap_a = Arc::new(Snapshot::new(1, Arc::new(board.clone())));
    let mut list_a = OverlayList::new();
    provider.build(&snap_a, &editor, &view, &mut list_a);

    let cross_lines_a: Vec<_> = list_a
        .primitives
        .iter()
        .filter(|p| matches!(p, OverlayPrimitive::Line { pattern, .. } if *pattern != StrokePattern::Solid))
        .collect();
    assert!(
        cross_lines_a.len() >= 2,
        "not-fitted U1 should have a hatched (non-solid) cross"
    );
    let has_dim_fill_a = list_a.primitives.iter().any(|p| {
        matches!(
            p,
            OverlayPrimitive::Rect {
                fill: Some(_),
                min_mm,
                ..
            } if min_mm.0 < 30.0
        )
    });
    assert!(
        has_dim_fill_a,
        "not-fitted U1 should have a reduced-intensity fill over its bounds"
    );

    let mut img_a = blank_image(600, 400, [20, 20, 24]);
    draw_overlays(&mut img_a, &view, &list_a, &palette);
    let u1_px_a = count_non_bg_pixels_in_rect(&img_a, [20, 20, 24], 50, 100, 250, 300);
    let u2_px_a = count_non_bg_pixels_in_rect(&img_a, [20, 20, 24], 350, 100, 550, 300);
    assert!(u1_px_a > 20, "U1 should be marked not-fitted in VarA");
    assert_eq!(u2_px_a, 0, "U2 is fitted in VarA and should have no marks");

    // Switch active variant to VarB: now U1 is fitted and U2 is not fitted.
    assert!(board.set_active_variant(Some(&var_b)));
    let snap_b = Arc::new(Snapshot::new(2, Arc::new(board)));
    let mut list_b = OverlayList::new();
    provider.build(&snap_b, &editor, &view, &mut list_b);

    let mut img_b = blank_image(600, 400, [20, 20, 24]);
    draw_overlays(&mut img_b, &view, &list_b, &palette);
    let u1_px_b = count_non_bg_pixels_in_rect(&img_b, [20, 20, 24], 50, 100, 250, 300);
    let u2_px_b = count_non_bg_pixels_in_rect(&img_b, [20, 20, 24], 350, 100, 550, 300);
    assert_eq!(u1_px_b, 0, "U1 is fitted in VarB and should have no marks");
    assert!(u2_px_b > 20, "U2 should be marked not-fitted in VarB");
}

#[test]
fn many_unmarked_footprints_empty_and_max_marks_cap_respected() {
    let mut board = Board::default();
    for i in 0..2_000 {
        let x = 5.0 + (i % 50) as f64;
        let y = 5.0 + (i / 50) as f64;
        board
            .footprints
            .push(make_footprint(&format!("R{i}"), (x, y), false));
    }

    let snap_unmarked = Arc::new(Snapshot::new(1, Arc::new(board)));
    let editor = EditorState::new();
    let view = test_view((30.0, 25.0), (60.0, 50.0), (600, 500));
    let provider = StateMarksProvider::new();

    let mut out = OverlayList::new();
    provider.build(&snap_unmarked, &editor, &view, &mut out);
    assert!(
        out.is_empty(),
        "2000 unlocked, fitted footprints must emit no state marks"
    );

    let mut capped_board = Board::default();
    for i in 0..30 {
        let x = 10.0 + (i % 6) as f64 * 8.0;
        let y = 10.0 + (i / 6) as f64 * 6.0;
        capped_board
            .footprints
            .push(make_footprint(&format!("L{i}"), (x, y), true));
    }
    let snap_capped = Arc::new(Snapshot::new(2, Arc::new(capped_board)));
    let capped_provider = StateMarksProvider::new().with_max_marks(5);
    let mut capped_out = OverlayList::new();
    capped_provider.build(&snap_capped, &editor, &view, &mut capped_out);

    let lock_glyphs = capped_out
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                OverlayPrimitive::GlyphMarker {
                    kind: GlyphKind::Lock,
                    ..
                }
            )
        })
        .count();
    assert_eq!(lock_glyphs, 5, "with_max_marks(5) must cap emitted marks");
}

#[test]
fn footprint_via_and_zone_marks_respect_layer_visibility() {
    let mut board = Board::default();

    let mut fp_back = make_footprint("U_BACK", (15.0, 20.0), true);
    fp_back.layer = LayerId::B_CU;
    board.footprints.push(fp_back);

    board.vias.push(Via {
        pos: Point::new(mm(30.0), mm(20.0)),
        size: mm(1.6),
        drill: mm(0.8),
        layers: (LayerId::F_CU, LayerId::B_CU),
        net: NetId::NONE,
        locked: true,
        unused: UnusedLayers::default(),
        padstack: Padstack::default(),
        uuid: "via-layer-vis".to_owned(),
        drill_info: DrillInfo::default(),
    });

    board.zones.push(Zone {
        net: NetId::NONE,
        layers: LayerSet::single(LayerId::B_CU),
        name: String::new(),
        priority: 0,
        outline: vec![vec![
            Point::new(mm(40.0), mm(15.0)),
            Point::new(mm(50.0), mm(15.0)),
            Point::new(mm(50.0), mm(25.0)),
            Point::new(mm(40.0), mm(25.0)),
        ]],
        fills: Arc::new(Vec::new()),
        clearance: mm(0.2),
        min_thickness: mm(0.2),
        thermal_gap: mm(0.3),
        thermal_bridge_width: mm(0.3),
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 0,
        min_island_area: 0.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid: "zone-layer-vis".to_owned(),
    });
    set_locked(&mut board, "zone-layer-vis", true).unwrap();

    let snap = Arc::new(Snapshot::new(1, Arc::new(board)));
    let editor = EditorState::new();
    let provider = StateMarksProvider::new();

    let count_locks = |view: &View| {
        let mut out = OverlayList::new();
        provider.build(&snap, &editor, view, &mut out);
        out.primitives
            .iter()
            .filter(|p| {
                matches!(
                    p,
                    OverlayPrimitive::GlyphMarker {
                        kind: GlyphKind::Lock,
                        ..
                    }
                )
            })
            .count()
    };

    // Hide all layers (both F.Cu and B.Cu alpha = 0): nothing should be marked.
    let mut view_all_hidden = test_view((30.0, 20.0), (60.0, 40.0), (600, 400));
    view_all_hidden.layers = vec![
        (SceneLayer::Board(LayerId::F_CU), [1.0, 0.0, 0.0, 0.0]),
        (SceneLayer::Board(LayerId::B_CU), [0.0, 0.0, 1.0, 0.0]),
    ];
    assert_eq!(
        count_locks(&view_all_hidden),
        0,
        "hidden layers should suppress footprint, via, and zone marks"
    );

    // Only F.Cu visible, every B.* layer hidden: only the through via (F.Cu..B.Cu) is marked.
    let mut view_front_only = test_view((30.0, 20.0), (60.0, 40.0), (600, 400));
    view_front_only.layers = vec![
        (SceneLayer::Board(LayerId::F_CU), [1.0, 0.0, 0.0, 1.0]),
        (SceneLayer::Board(LayerId::B_CU), [0.0, 0.0, 1.0, 0.0]),
    ];
    assert_eq!(
        count_locks(&view_front_only),
        1,
        "bottom-side footprint and B.Cu zone must be suppressed when every B.* layer is hidden"
    );

    // B.SilkS visible (even with B.Cu hidden): bottom-side footprint becomes visible (via + fp = 2).
    let mut view_back_silk = test_view((30.0, 20.0), (60.0, 40.0), (600, 400));
    view_back_silk.layers = vec![
        (SceneLayer::Board(LayerId::F_CU), [1.0, 0.0, 0.0, 1.0]),
        (SceneLayer::Board(LayerId::B_CU), [0.0, 0.0, 1.0, 0.0]),
        (SceneLayer::Board(LayerId::B_SILKS), [0.0, 1.0, 1.0, 1.0]),
    ];
    assert_eq!(
        count_locks(&view_back_silk),
        2,
        "bottom-side footprint should be marked when a B.* layer (B.SilkS) is visible"
    );

    // B.Cu visible: footprint, via, and B.Cu zone are all marked (3).
    let mut view_back_cu = test_view((30.0, 20.0), (60.0, 40.0), (600, 400));
    view_back_cu.layers = vec![
        (SceneLayer::Board(LayerId::F_CU), [1.0, 0.0, 0.0, 0.0]),
        (SceneLayer::Board(LayerId::B_CU), [0.0, 0.0, 1.0, 1.0]),
    ];
    assert_eq!(
        count_locks(&view_back_cu),
        3,
        "footprint, via, and zone should all be marked when B.Cu is visible"
    );
}
