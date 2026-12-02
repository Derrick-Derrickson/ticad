//! T2.005: Overlay renderer core tests.
use ticad_render::overlay::{
    GlyphKind, LayerImageCache, OverlayColor, OverlayList, OverlayPalette, OverlayTheme,
    OverlayToken, StrokePattern,
};
use ticad_render::{Gpu, Scene, TokenModel, View, ViewRequest};

const BOARD: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../bench/exittest-route/ecc83-pp.kicad_pcb");

fn test_view() -> View {
    View {
        center_mm: (50.0, 50.0),
        size_mm: (100.0, 100.0),
        px: (200, 200),
        layers: Vec::new(),
        background: [0.1, 0.1, 0.12],
        highlight_net: 0,
        highlight_color: [1.0, 1.0, 1.0, 1.0],
        dim_others: 0.6,
        classes: Default::default(),
        antialiasing: Default::default(),
    }
}

fn blank_image(w: u32, h: u32, rgb: [u8; 3]) -> ticad_render::Image {
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..(w * h) {
        rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    ticad_render::Image { width: w, height: h, rgba }
}

fn has_color_near(img: &ticad_render::Image, x0: u32, y0: u32, x1: u32, y1: u32, target: [u8; 3], tol: u8) -> bool {
    for y in y0..=y1.min(img.height.saturating_sub(1)) {
        for x in x0..=x1.min(img.width.saturating_sub(1)) {
            let p = img.pixel(x, y);
            if p[0].abs_diff(target[0]) <= tol
                && p[1].abs_diff(target[1]) <= tol
                && p[2].abs_diff(target[2]) <= tol
            {
                return true;
            }
        }
    }
    false
}

#[test]
fn overlay_pass_draws_primitives() {
    let view = test_view();
    let palette = OverlayPalette::for_theme(OverlayTheme::Dark);
    let base = blank_image(200, 200, [20, 20, 24]);

    let mut list = OverlayList::new();
    // 1. Solid line across top-left quadrant
    list.line(
        (10.0, 20.0),
        (40.0, 20.0),
        OverlayToken::Cursor.into(),
        2.0,
        StrokePattern::Solid,
    );
    // 2. Polyline (L-shape) in bottom-left
    list.polyline(
        vec![(10.0, 60.0), (30.0, 60.0), (30.0, 80.0)],
        false,
        OverlayToken::Ratsnest.into(),
        1.5,
        StrokePattern::Dashed { dash_px: 6.0, gap_px: 4.0 },
    );
    // 3. Rectangle (dashed agent box with subtle fill)
    list.rect(
        (55.0, 15.0),
        (85.0, 40.0),
        Some(OverlayToken::Agent.into()),
        Some(OverlayColor::Rgba([0x9B, 0x59, 0xB6, 64])),
        2.0,
        StrokePattern::Dashed { dash_px: 6.0, gap_px: 3.0 },
    );
    // 4. Circle
    list.circle(
        (70.0, 70.0),
        12.0,
        Some(OverlayToken::Hover.into()),
        None,
        2.0,
        StrokePattern::Solid,
    );
    // 5. Text label
    list.text_label(
        (10.0, 90.0),
        (0, 0),
        "NET1".to_string(),
        OverlayToken::Selection.into(),
        Some(OverlayColor::Rgba([0, 0, 0, 200])),
        1,
    );
    // 6. Glyph markers (error diamond, warning triangle, info circle)
    list.glyph_marker((50.0, 50.0), GlyphKind::Diamond, OverlayToken::Error.into(), 14.0, None);
    list.glyph_marker((40.0, 50.0), GlyphKind::Triangle, OverlayToken::Warning.into(), 14.0, None);
    list.glyph_marker((60.0, 50.0), GlyphKind::Circle, OverlayToken::Info.into(), 14.0, None);

    let out = ticad_render::overlay::render_over(&base, &view, &list, &palette);
    assert_eq!((out.width, out.height), (200, 200));

    // Verify each primitive produced pixels of its expected token colour in its region.
    let cursor_rgb = [0xFC, 0xFC, 0xFC];
    assert!(has_color_near(&out, 20, 38, 80, 42, cursor_rgb, 10), "line missing");

    let ratsnest_rgb = [0xA1, 0xA9, 0xB1];
    assert!(has_color_near(&out, 20, 118, 62, 162, ratsnest_rgb, 20), "polyline missing");

    let agent_rgb = [0x9B, 0x59, 0xB6];
    assert!(has_color_near(&out, 108, 28, 172, 82, agent_rgb, 20), "rect missing");

    let hover_rgb = [0x3D, 0xAE, 0xE9];
    assert!(has_color_near(&out, 114, 114, 166, 166, hover_rgb, 20), "circle missing");

    // Text label near (20, 180)
    assert!(has_color_near(&out, 18, 178, 85, 192, cursor_rgb, 10), "text label missing");

    // Glyph markers at (100, 100), (80, 100), (120, 100)
    let err_rgb = [0xF0, 0x66, 0x74];
    let warn_rgb = [0xF6, 0x74, 0x00];
    let info_rgb = [0x3D, 0xAE, 0xE9];
    assert!(has_color_near(&out, 90, 90, 110, 110, err_rgb, 20), "diamond glyph missing");
    assert!(has_color_near(&out, 70, 90, 90, 110, warn_rgb, 20), "triangle glyph missing");
    assert!(has_color_near(&out, 110, 90, 130, 110, info_rgb, 20), "circle glyph missing");

    // Verify dashed pattern actually leaves gaps in the rectangle top edge.
    let mut bg_pixels = 0;
    let mut fg_pixels = 0;
    for x in 114..166 {
        let p = out.pixel(x, 30);
        if p[0].abs_diff(agent_rgb[0]) < 30 && p[1].abs_diff(agent_rgb[1]) < 30 {
            fg_pixels += 1;
        } else {
            bg_pixels += 1;
        }
    }
    assert!(fg_pixels > 5 && bg_pixels > 5, "dashed stroke should have both dashes ({fg_pixels}) and gaps ({bg_pixels})");

    // Also verify base image was not mutated.
    assert_eq!(base.pixel(40, 40), [20, 20, 24, 255]);
}

#[test]
fn overlay_redraw_does_not_rerender_layers() {
    let gpu = match Gpu::new(Some("software")) {
        Ok(g) => g,
        Err(e) => {
            assert!(
                std::env::var("TICAD_ALLOW_NO_SOFTWARE").is_ok(),
                "no software adapter ({e}); install mesa-vulkan-drivers or set TICAD_ALLOW_NO_SOFTWARE=1"
            );
            return;
        }
    };
    let (board, _) = ticad_model::load(BOARD).expect("load board");
    let scene = Scene::build(&board, &ticad_model::font::FontDb::none());
    let gs = gpu.upload(&scene);
    let view = ViewRequest { tokens: Some(400), ..Default::default() }
        .resolve(&board, &TokenModel::default());
    let palette = OverlayPalette::for_theme(OverlayTheme::Dark);

    let mut cache = LayerImageCache::new();
    let view_key = 1u64;

    // Frame 1: overlay marker at center
    let mut list1 = OverlayList::new();
    list1.glyph_marker(view.center_mm, GlyphKind::Cross, OverlayToken::Cursor.into(), 14.0, None);
    let frame1 = cache.draw_frame(view_key, || gpu.render(&gs, &view), &view, &list1, &palette);
    assert_eq!(cache.layer_render_count(), 1);

    // Frame 2: same board/view key, moved overlay marker -> layers must NOT be re-rendered.
    let mut list2 = OverlayList::new();
    list2.glyph_marker(
        (view.center_mm.0 + 10.0, view.center_mm.1 + 10.0),
        GlyphKind::Diamond,
        OverlayToken::Error.into(),
        14.0,
        None,
    );
    let frame2 = cache.draw_frame(view_key, || gpu.render(&gs, &view), &view, &list2, &palette);
    assert_eq!(cache.layer_render_count(), 1, "overlay redraw must not re-render board layers");

    // The two frames must differ (overlay changed) and have the same dimensions.
    assert_eq!((frame1.width, frame1.height), (frame2.width, frame2.height));
    assert_ne!(frame1.rgba, frame2.rgba, "frames with different overlays must differ");

    // Frame 3: view key changes -> layers ARE re-rendered once.
    let frame3 = cache.draw_frame(view_key + 1, || gpu.render(&gs, &view), &view, &list2, &palette);
    assert_eq!(cache.layer_render_count(), 2);
    assert_eq!(frame2.rgba, frame3.rgba);
}
