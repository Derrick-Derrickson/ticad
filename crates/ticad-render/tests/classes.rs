//! T2.027: Object classes, per-class visibility, opacity, and filled/outline modes.
use ticad_model::font::FontDb;
use ticad_model::{Board, LayerId};
use ticad_render::classes::{ClassTable, FillMode, ObjectClass};
use ticad_render::composite::{CompositeParams, LayerCache};
use ticad_render::overlay::{
    draw_overlays, GlyphKind, OverlayList, OverlayPalette, OverlayTheme, OverlayToken,
    StrokePattern,
};
use ticad_render::{Gpu, Scene, SceneLayer, View};

fn open_gpu() -> Option<Gpu> {
    match Gpu::new(None) {
        Ok(g) => Some(g),
        Err(e) => {
            assert!(
                std::env::var("TICAD_ALLOW_NO_SOFTWARE").is_ok(),
                "no graphics adapter ({e}); install mesa-vulkan-drivers or set TICAD_ALLOW_NO_SOFTWARE=1"
            );
            None
        }
    }
}

fn non_bg_pixels(img: &ticad_render::Image, x0: u32, y0: u32, x1: u32, y1: u32) -> usize {
    let bg = img.pixel(0, 0);
    let mut count = 0;
    for y in y0..=y1.min(img.height.saturating_sub(1)) {
        for x in x0..=x1.min(img.width.saturating_sub(1)) {
            let p = img.pixel(x, y);
            if p[0].abs_diff(bg[0]) > 15
                || p[1].abs_diff(bg[1]) > 15
                || p[2].abs_diff(bg[2]) > 15
            {
                count += 1;
            }
        }
    }
    count
}

fn region_for_mm(view: &View, x_mm: f64, y_mm: f64, half_mm: f64) -> (u32, u32, u32, u32) {
    let (px0, py0) = view.mm_to_px(x_mm - half_mm, y_mm - half_mm);
    let (px1, py1) = view.mm_to_px(x_mm + half_mm, y_mm + half_mm);
    (
        (px0.floor().max(0.0) as u32).min(view.px.0 - 1),
        (py0.floor().max(0.0) as u32).min(view.px.1 - 1),
        (px1.ceil().max(0.0) as u32).min(view.px.0 - 1),
        (py1.ceil().max(0.0) as u32).min(view.px.1 - 1),
    )
}

fn parse_board(src: &str) -> Board {
    let sx = ticad_sexpr::parse(src).expect("parse sexpr");
    ticad_model::read::from_sexpr(&sx).expect("from_sexpr")
}

fn make_test_board() -> Board {
    parse_board(
        r#"(kicad_pcb (version 20240108) (generator ticad)
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (36 "B.SilkS" user)
    (37 "F.SilkS" user)
    (44 "Edge.Cuts" user)
    (48 "B.Fab" user)
    (49 "F.Fab" user)
  )
  (net 0 "")
  (segment (start 10 10) (end 20 10) (width 2.0) (layer "F.Cu") (net 0) (uuid "trk1"))
  (via (at 30 10) (size 4.0) (drill 1.0) (layers "F.Cu" "B.Cu") (net 0) (uuid "via1"))
  (footprint "Test:R" (layer "F.Cu") (at 40 10)
    (property "Reference" "R1" (at 40 0 0) (layer "F.SilkS") (effects (font (size 2 2) (thickness 0.25))))
    (property "Value" "10K" (at 50 0 0) (layer "F.SilkS") (effects (font (size 2 2) (thickness 0.25))))
    (fp_rect (start 28 -2) (end 32 2) (stroke (width 0.2)) (fill solid) (layer "F.Fab"))
    (pad "1" smd rect (at 0 0) (size 4 4) (layers "F.Cu"))
    (pad "2" smd rect (at 10 0) (size 4 4) (layers "B.Cu"))
    (pad "3" thru_hole circle (at 20 0) (size 4 4) (drill 1.0) (layers "*.Cu"))
  )
  (footprint "Test:C" (layer "B.Cu") (at 15 30)
    (fp_rect (start -2 -2) (end 2 2) (stroke (width 0.2)) (fill solid) (layer "B.Fab"))
  )
  (zone (net 0) (net_name "") (layer "F.Cu")
    (polygon (pts (xy 27 27) (xy 33 27) (xy 33 33) (xy 27 33)))
    (filled_polygon (layer "F.Cu") (pts (xy 27 27) (xy 33 27) (xy 33 33) (xy 27 33)))
  )
  (gr_rect (start 43 28) (end 47 32) (stroke (width 0.2)) (fill solid) (layer "Edge.Cuts"))
  (gr_text "ABC" (at 60 30 0) (layer "F.SilkS") (effects (font (size 2 2) (thickness 0.25))))
)"#,
    )
}

fn test_view(classes: ClassTable) -> View {
    View {
        center_mm: (50.0, 20.0),
        size_mm: (100.0, 40.0),
        px: (500, 200),
        layers: vec![
            (SceneLayer::ZoneFill(LayerId::F_CU), [0.3, 0.1, 0.1, 1.0]),
            (SceneLayer::Board(LayerId::B_FAB), [0.4, 0.4, 0.6, 1.0]),
            (SceneLayer::Board(LayerId::B_CU), [0.25, 0.45, 0.95, 1.0]),
            (SceneLayer::Board(LayerId::F_CU), [0.86, 0.20, 0.18, 1.0]),
            (SceneLayer::Board(LayerId::F_FAB), [0.6, 0.6, 0.6, 1.0]),
            (SceneLayer::Board(LayerId::F_SILKS), [0.9, 0.9, 0.2, 1.0]),
            (SceneLayer::Board(LayerId::EDGE_CUTS), [0.9, 0.8, 0.1, 1.0]),
            (SceneLayer::Holes, [0.02, 0.02, 0.03, 1.0]),
        ],
        background: [0.02, 0.02, 0.03],
        highlight_net: 0,
        highlight_color: [1.0, 1.0, 1.0, 1.0],
        dim_others: 0.6,
        classes,
        antialiasing: Default::default(),
    }
}

// req: REQ_UI_080
#[test]
fn req_ui_080_object_class_visibility() {
    let Some(gpu) = open_gpu() else { return };
    let board = make_test_board();
    let scene = Scene::build(&board, &FontDb::none());
    let gs = gpu.upload(&scene);

    let regions: &[(ObjectClass, (f64, f64))] = &[
        (ObjectClass::Track, (15.0, 10.0)),
        (ObjectClass::Via, (30.0, 10.0)),
        (ObjectClass::PadFront, (40.0, 10.0)),
        (ObjectClass::PadBack, (50.0, 10.0)),
        (ObjectClass::PadThru, (60.0, 10.0)),
        (ObjectClass::FootprintFront, (70.0, 10.0)),
        (ObjectClass::Reference, (80.0, 10.0)),
        (ObjectClass::Value, (90.0, 10.0)),
        (ObjectClass::FootprintBack, (15.0, 30.0)),
        (ObjectClass::Zone, (30.0, 30.0)),
        (ObjectClass::Graphic, (45.0, 30.0)),
        (ObjectClass::Text, (60.0, 30.0)),
    ];

    // Baseline: all classes visible.
    let base_view = test_view(ClassTable::default());
    let base_img = gpu.render(&gs, &base_view);
    for (cls, (x, y)) in regions {
        let (x0, y0, x1, y1) = region_for_mm(&base_view, *x, *y, 2.5);
        assert!(
            non_bg_pixels(&base_img, x0, y0, x1, y1) > 0,
            "baseline should show {cls:?}"
        );
    }

    // Hide each class alone and assert only its region disappears while all others stay visible.
    for (hidden_cls, _) in regions {
        let mut classes = ClassTable::default();
        classes.set_visible(*hidden_cls, false);
        let view = test_view(classes);
        let img = gpu.render(&gs, &view);
        for (cls, (x, y)) in regions {
            let (x0, y0, x1, y1) = region_for_mm(&view, *x, *y, 2.5);
            let count = non_bg_pixels(&img, x0, y0, x1, y1);
            if cls == hidden_cls {
                assert_eq!(count, 0, "hiding {hidden_cls:?} should hide its geometry");
            } else {
                assert!(
                    count > 0,
                    "hiding {hidden_cls:?} must leave {cls:?} visible"
                );
            }
        }
    }

    // Overlay classes: Ratsnest and DrcMarker obey the same visibility switch.
    let mut list = OverlayList::new();
    list.line((10.0, 20.0), (20.0, 20.0), OverlayToken::Ratsnest.into(), 2.0, StrokePattern::Solid);
    list.glyph_marker((30.0, 20.0), GlyphKind::Cross, OverlayToken::Error.into(), 8.0, None);
    let palette = OverlayPalette::for_theme(OverlayTheme::Dark);

    let mut rats_hidden = ClassTable::default();
    rats_hidden.set_visible(ObjectClass::Ratsnest, false);
    let mut img_rats_hidden = base_img.clone();
    draw_overlays(&mut img_rats_hidden, &test_view(rats_hidden), &list, &palette);
    let (rx0, ry0, rx1, ry1) = region_for_mm(&base_view, 15.0, 20.0, 2.0);
    let (dx0, dy0, dx1, dy1) = region_for_mm(&base_view, 30.0, 20.0, 2.0);
    assert_eq!(non_bg_pixels(&img_rats_hidden, rx0, ry0, rx1, ry1), 0, "ratsnest hidden");
    assert!(non_bg_pixels(&img_rats_hidden, dx0, dy0, dx1, dy1) > 0, "drc marker still visible");

    let mut drc_hidden = ClassTable::default();
    drc_hidden.set_visible(ObjectClass::DrcMarker, false);
    let mut img_drc_hidden = base_img.clone();
    draw_overlays(&mut img_drc_hidden, &test_view(drc_hidden), &list, &palette);
    assert!(non_bg_pixels(&img_drc_hidden, rx0, ry0, rx1, ry1) > 0, "ratsnest still visible");
    assert_eq!(non_bg_pixels(&img_drc_hidden, dx0, dy0, dx1, dy1), 0, "drc marker hidden");

    // Selective re-render: changing a class re-renders only the layers holding that class.
    let mut cache = LayerCache::new();
    let target = gpu.target(base_view.px.0, base_view.px.1);
    let params = CompositeParams::from_view(&base_view);
    let s1 = cache.draw(&gpu, &gs, &base_view, &params, &target);
    assert!(s1.geometry_passes >= 6);

    // Hide FootprintBack (only present on B.Fab -> 1 layer re-rendered).
    let mut classes_fpb = ClassTable::default();
    classes_fpb.set_visible(ObjectClass::FootprintBack, false);
    let view_fpb = test_view(classes_fpb);
    let s2 = cache.draw(&gpu, &gs, &view_fpb, &CompositeParams::from_view(&view_fpb), &target);
    assert_eq!(
        s2.geometry_passes, 1,
        "only B.Fab holds FootprintBack, expected 1 geometry pass"
    );
}

// req: REQ_UI_006
#[test]
fn req_ui_006_filled_or_outline_per_class() {
    let Some(gpu) = open_gpu() else { return };
    let board = make_test_board();
    let scene = Scene::build(&board, &FontDb::none());
    let gs = gpu.upload(&scene);

    // Zoomed-in view where interiors of 4mm pads, 4mm zone, 4mm graphic, 2mm track, 4mm via are many pixels wide.
    let mut classes = ClassTable::default();
    let base_view = test_view(classes.clone());
    let filled_img = gpu.render(&gs, &base_view);
    let bg = filled_img.pixel(0, 0);

    // Check interior pixel of PadFront at (40, 10), Zone at (30, 30), Graphic at (45, 30).
    let is_non_bg = |img: &ticad_render::Image, x_mm: f64, y_mm: f64| -> bool {
        let (px, py) = base_view.mm_to_px(x_mm, y_mm);
        let p = img.pixel(px.round() as u32, py.round() as u32);
        p[0].abs_diff(bg[0]) > 15 || p[1].abs_diff(bg[1]) > 15 || p[2].abs_diff(bg[2]) > 15
    };

    assert!(is_non_bg(&filled_img, 40.0, 10.0), "filled PadFront interior should be painted");
    assert!(is_non_bg(&filled_img, 30.0, 30.0), "filled Zone interior should be painted");
    assert!(is_non_bg(&filled_img, 45.0, 30.0), "filled Graphic interior should be painted");

    // Switch PadFront to Outline: its interior becomes background, while Zone & Graphic stay filled.
    classes.set_fill_mode(ObjectClass::PadFront, FillMode::Outline);
    let outline_pad_img = gpu.render(&gs, &test_view(classes.clone()));
    assert!(!is_non_bg(&outline_pad_img, 40.0, 10.0), "outline PadFront interior should be hollow");
    let (px0, py0, px1, py1) = region_for_mm(&base_view, 40.0, 10.0, 2.5);
    assert!(non_bg_pixels(&outline_pad_img, px0, py0, px1, py1) > 0, "outline PadFront border must still be visible");
    assert!(is_non_bg(&outline_pad_img, 30.0, 30.0), "Zone must remain filled");
    assert!(is_non_bg(&outline_pad_img, 45.0, 30.0), "Graphic must remain filled");

    // Switch Zone and Graphic to Outline independently.
    classes.set_fill_mode(ObjectClass::Zone, FillMode::Outline);
    let outline_zone_img = gpu.render(&gs, &test_view(classes.clone()));
    assert!(!is_non_bg(&outline_zone_img, 30.0, 30.0), "outline Zone interior should be hollow");
    let (zx0, zy0, zx1, zy1) = region_for_mm(&base_view, 30.0, 30.0, 3.5);
    assert!(non_bg_pixels(&outline_zone_img, zx0, zy0, zx1, zy1) > 0, "outline Zone border must still be visible");
    assert!(is_non_bg(&outline_zone_img, 45.0, 30.0), "Graphic must remain filled");

    classes.set_fill_mode(ObjectClass::Graphic, FillMode::Outline);
    let outline_graphic_img = gpu.render(&gs, &test_view(classes.clone()));
    assert!(!is_non_bg(&outline_graphic_img, 45.0, 30.0), "outline Graphic interior should be hollow");
    let (gx0, gy0, gx1, gy1) = region_for_mm(&base_view, 45.0, 30.0, 2.5);
    assert!(non_bg_pixels(&outline_graphic_img, gx0, gy0, gx1, gy1) > 0, "outline Graphic border must still be visible");

    classes.set_fill_mode(ObjectClass::Text, FillMode::Outline);
    let outline_text_img = gpu.render(&gs, &test_view(classes));
    let (tx0, ty0, tx1, ty1) = region_for_mm(&base_view, 60.0, 30.0, 2.5);
    assert!(non_bg_pixels(&outline_text_img, tx0, ty0, tx1, ty1) > 0, "outline Text must still be visible");
}

// req: REQ_RTE_167
#[test]
fn req_rte_167_track_and_via_outline_mode() {
    let Some(gpu) = open_gpu() else { return };
    let board = parse_board(
        r#"(kicad_pcb (version 20240108) (generator ticad)
  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
  )
  (net 0 "")
  (segment (start 5 10) (end 25 10) (width 4.0) (layer "F.Cu") (net 0) (uuid "trk_wide"))
  (via (at 35 10) (size 6.0) (drill 0.0) (layers "F.Cu" "B.Cu") (net 0) (uuid "via_wide"))
)"#,
    );

    let scene = Scene::build(&board, &FontDb::none());
    let gs = gpu.upload(&scene);

    let mut classes = ClassTable::default();
    classes.set_fill_mode(ObjectClass::Track, FillMode::Outline);
    classes.set_fill_mode(ObjectClass::Via, FillMode::Outline);

    let view = View {
        center_mm: (20.0, 10.0),
        size_mm: (40.0, 20.0),
        px: (400, 200), // 10 px / mm
        layers: vec![
            (SceneLayer::Board(LayerId::F_CU), [0.86, 0.20, 0.18, 1.0]),
        ],
        background: [0.02, 0.02, 0.03],
        highlight_net: 0,
        highlight_color: [1.0, 1.0, 1.0, 1.0],
        dim_others: 0.6,
        classes,
        antialiasing: Default::default(),
    };

    let img = gpu.render(&gs, &view);
    let bg = img.pixel(0, 0);
    let is_lit = |x: u32, y: u32| -> bool {
        let p = img.pixel(x, y);
        p[0].abs_diff(bg[0]) > 20 || p[1].abs_diff(bg[1]) > 20 || p[2].abs_diff(bg[2]) > 20
    };

    // Scan vertical column across track at x_mm = 15.0 (px = 150).
    // Track is centred at y_mm = 10.0 (py = 100), radius = 2.0 mm = 20 px -> edges at py = 80 and py = 120.
    let x_trk = 150;
    assert!(is_lit(x_trk, 80), "track top outline must be visible");
    assert!(is_lit(x_trk, 120), "track bottom outline must be visible");
    assert!(is_lit(x_trk, 100), "track centre line must be visible");
    assert!(!is_lit(x_trk, 90), "track interior between edge and centre must be hollow");
    assert!(!is_lit(x_trk, 110), "track interior between centre and edge must be hollow");

    // Outline thickness at top edge (around y = 80) should be ~1 pixel (<= 3 px with AA).
    let edge_lit_count: u32 = (77..=83).filter(|&y| is_lit(x_trk, y)).count() as u32;
    assert!(
        (1..=3).contains(&edge_lit_count),
        "track outline width should be ~1 px, got {edge_lit_count} lit pixels"
    );

    // Scan vertical column across via at x_mm = 35.0 (px = 350).
    // Via is centred at y_mm = 10.0 (py = 100), radius = 3.0 mm = 30 px -> edges at py = 70 and py = 130.
    let x_via = 350;
    assert!(is_lit(x_via, 70), "via top outline must be visible");
    assert!(is_lit(x_via, 130), "via bottom outline must be visible");
    assert!(is_lit(x_via, 100), "via centre must be visible");
    assert!(!is_lit(x_via, 85), "via interior between edge and centre must be hollow");
    assert!(!is_lit(x_via, 115), "via interior between centre and edge must be hollow");
}
