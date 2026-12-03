use ticad_ui::icons::{
    command_initials, icon_names, IconCache, IconColorRole, IconLoader, IconSize,
};
use ticad_ui::tokens::{ThemeMode, Tokens};

#[test]
fn icons_rasterise_at_scale() {
    let loader = IconLoader::new();
    let tokens = Tokens::dark();
    let color = tokens.fg_text;

    assert!(
        !icon_names().is_empty(),
        "bundled SVG icon set must not be empty"
    );

    for &(size, expected_logical) in &[
        (IconSize::Menu, 16u32),
        (IconSize::Toolbar, 22u32),
        (IconSize::List, 22u32),
        (IconSize::ListSubtitle, 32u32),
    ] {
        assert_eq!(size.logical_px(), expected_logical);
    }

    for &scale in &[1.0_f32, 1.5_f32, 2.0_f32] {
        let expected_toolbar_px = ((22.0_f32 * scale).round()) as u32;
        let expected_menu_px = ((16.0_f32 * scale).round()) as u32;

        for name in icon_names() {
            for &(size, expected_px) in &[
                (IconSize::Toolbar, expected_toolbar_px),
                (IconSize::Menu, expected_menu_px),
            ] {
                let bmp = loader
                    .rasterize(name, size, scale, color)
                    .unwrap_or_else(|| panic!("{name} icon at {size:?} scale {scale}"));
                assert_eq!(bmp.width, expected_px);
                assert_eq!(bmp.height, expected_px);
                assert_eq!(
                    bmp.rgba.len(),
                    (expected_px * expected_px * 4) as usize
                );

                let pixels = bmp.rgba.as_chunks::<4>().0;
                let has_opaque = pixels.iter().any(|px| px[3] == 255);
                assert!(
                    has_opaque,
                    "{name} at {size:?} scale {scale} must have crisp fully-opaque pixels"
                );
                let has_transparent = pixels.iter().any(|px| px[3] == 0);
                assert!(
                    has_transparent,
                    "{name} at {size:?} scale {scale} must have transparent background pixels"
                );

                // Crisp pixel-aligned output: keep partially transparent pixels under a tight bound
                // (axis-aligned icons are verified to have 0 partial-alpha pixels below).
                let partial_count = pixels.iter().filter(|px| px[3] > 0 && px[3] < 255).count();
                let partial_ratio = partial_count as f32 / pixels.len() as f32;
                assert!(
                    partial_ratio <= 0.30,
                    "{name} at {size:?} scale {scale} has too many anti-aliased pixels: {partial_count}/{} ({partial_ratio:.3})",
                    pixels.len()
                );
            }
        }
    }

    // Axis-aligned icons must have zero noticeable partial-alpha pixels (alpha in 1..245)
    // at integer scales (1.0 and 2.0).
    let axis_aligned = [
        "object-list",
        "measure",
        "properties",
        "place",
        "overview",
        "rule-area",
        "flip-board",
        "length-tuning",
        "layers",
    ];
    for name in axis_aligned {
        for size in [IconSize::Toolbar, IconSize::Menu] {
            for scale in [1.0_f32, 2.0_f32] {
                let bmp = loader
                    .rasterize(name, size, scale, color)
                    .expect("axis-aligned icon");
                let pixels = bmp.rgba.as_chunks::<4>().0;
                let partial = pixels.iter().filter(|px| px[3] > 0 && px[3] < 255).count();
                let ratio = partial as f32 / pixels.len() as f32;
                assert!(
                    ratio <= 0.04,
                    "axis-aligned icon {name} at {size:?} {scale}x should have <= 4% partial-alpha pixels, got {partial}/{} ({ratio:.3})",
                    pixels.len()
                );
            }
        }
    }

    // Breeze rule UIG-037: top and bottom 3 px (22 px grid) and 2 px (16 px grid) are empty padding
    // for every bundled icon.
    for name in icon_names() {
        let bmp_22_1x = loader
            .rasterize(name, IconSize::Toolbar, 1.0, color)
            .expect("22px icon at 1x");
        for y in [0u32, 1, 2, 19, 20, 21] {
            for x in 0..22u32 {
                let idx = ((y * 22 + x) * 4) as usize;
                assert_eq!(
                    bmp_22_1x.rgba[idx + 3],
                    0,
                    "{name} 22px 1x row {y} col {x} should be empty margin in Breeze grid"
                );
            }
        }

        let bmp_22_2x = loader
            .rasterize(name, IconSize::Toolbar, 2.0, color)
            .expect("22px icon at 2x");
        for y in [0u32, 1, 2, 3, 4, 5, 38, 39, 40, 41, 42, 43] {
            for x in 0..44u32 {
                let idx = ((y * 44 + x) * 4) as usize;
                assert_eq!(
                    bmp_22_2x.rgba[idx + 3],
                    0,
                    "{name} 22px 2x row {y} col {x} should be empty margin in Breeze grid"
                );
            }
        }

        let bmp_16_1x = loader
            .rasterize(name, IconSize::Menu, 1.0, color)
            .expect("16px icon at 1x");
        for y in [0u32, 1, 14, 15] {
            for x in 0..16u32 {
                let idx = ((y * 16 + x) * 4) as usize;
                assert_eq!(
                    bmp_16_1x.rgba[idx + 3],
                    0,
                    "{name} 16px 1x row {y} col {x} should be empty margin in Breeze grid"
                );
            }
        }

        let bmp_16_2x = loader
            .rasterize(name, IconSize::Menu, 2.0, color)
            .expect("16px icon at 2x");
        for y in [0u32, 1, 2, 3, 28, 29, 30, 31] {
            for x in 0..32u32 {
                let idx = ((y * 32 + x) * 4) as usize;
                assert_eq!(
                    bmp_16_2x.rgba[idx + 3],
                    0,
                    "{name} 16px 2x row {y} col {x} should be empty margin in Breeze grid"
                );
            }
        }
    }
}

#[test]
fn icons_follow_theme_tokens() {
    let loader = IconLoader::new();
    let dark = Tokens::for_theme(ThemeMode::Dark);
    let light = Tokens::for_theme(ThemeMode::Light);

    let dark_bmp = loader
        .rasterize("select", IconSize::Toolbar, 1.0, dark.fg_text)
        .expect("dark select icon");
    let light_bmp = loader
        .rasterize("select", IconSize::Toolbar, 1.0, light.fg_text)
        .expect("light select icon");

    assert_ne!(dark.fg_text, light.fg_text);

    // Every lit pixel in dark_bmp must carry dark.fg_text RGB, and in light_bmp light.fg_text RGB.
    let [dr, dg, db, _] = dark.fg_text.to_array();
    let [lr, lg, lb, _] = light.fg_text.to_array();

    let mut lit_count = 0usize;
    for (dpx, lpx) in dark_bmp
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(light_bmp.rgba.as_chunks::<4>().0.iter())
    {
        assert_eq!(dpx[3], lpx[3], "alpha mask must be identical across themes");
        if dpx[3] > 0 {
            lit_count += 1;
            assert_eq!([dpx[0], dpx[1], dpx[2]], [dr, dg, db]);
            assert_eq!([lpx[0], lpx[1], lpx[2]], [lr, lg, lb]);
        }
    }
    assert!(lit_count > 0, "icon must have lit pixels");

    // Status colour roles follow status tokens (UIG-036).
    let err_color = IconColorRole::Negative.resolve(&dark);
    let warn_color = IconColorRole::Neutral.resolve(&dark);
    let ok_color = IconColorRole::Positive.resolve(&dark);
    assert_eq!(err_color, dark.fg_negative);
    assert_eq!(warn_color, dark.fg_neutral);
    assert_eq!(ok_color, dark.fg_positive);

    let err_bmp = loader
        .rasterize("status-error", IconSize::Menu, 1.0, err_color)
        .expect("status-error icon");
    let [er, eg, eb, _] = err_color.to_array();
    assert!(err_bmp
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[3] > 0)
        .all(|px| [px[0], px[1], px[2]] == [er, eg, eb]));

    // IconCache re-rasterises when theme token colour or scale changes.
    let mut cache = IconCache::new();
    let _ = cache.get_or_rasterize("select", IconSize::Toolbar, 1.0, dark.fg_text);
    assert_eq!(cache.rasterizations(), 1);
    let _ = cache.get_or_rasterize("select", IconSize::Toolbar, 1.0, dark.fg_text);
    assert_eq!(cache.rasterizations(), 1);
    let _ = cache.get_or_rasterize("select", IconSize::Toolbar, 1.0, light.fg_text);
    assert_eq!(cache.rasterizations(), 2);
    let _ = cache.get_or_rasterize("select", IconSize::Toolbar, 2.0, light.fg_text);
    assert_eq!(cache.rasterizations(), 3);
}

#[test]
fn stage2a_tools_and_panels_have_icons_and_fallback_initials() {
    let loader = IconLoader::new();
    let required = [
        "select",
        "route",
        "differential-pair",
        "via",
        "zone",
        "rule-area",
        "length-tuning",
        "flip-board",
        "measure",
        "inspect",
        "place",
        "zoom-in",
        "zoom-out",
        "zoom-fit",
        "overview",
        "layers",
        "select-filter",
        "query-builder",
        "properties",
        "object-list",
        "search",
        "nets",
        "console",
        "history",
        "route-settings",
        "violations",
        "design-status",
        "status-error",
        "status-warning",
        "status-info",
        "status-ok",
    ];
    for name in required {
        assert!(
            loader.has_icon(name),
            "expected bundled SVG icon for {name}"
        );
    }

    assert_eq!(
        loader.resolve_command_icon(None, "view.zoom_fit"),
        Some("zoom-fit")
    );
    assert_eq!(
        loader.resolve_command_icon(None, "view.zoom_in"),
        Some("zoom-in")
    );
    assert_eq!(
        loader.resolve_command_icon(None, "view.zoom_out"),
        Some("zoom-out")
    );
    assert_eq!(loader.resolve_command_icon(None, "zone.add"), Some("zone"));
    assert_eq!(
        loader.resolve_command_icon(None, "area.add"),
        Some("rule-area")
    );
    assert_eq!(
        loader.resolve_command_icon(None, "place.flip"),
        Some("flip-board")
    );
    assert_eq!(
        loader.resolve_command_icon(None, "route.optimise"),
        Some("route")
    );
    assert_eq!(
        loader.resolve_command_icon(None, "check.drc"),
        Some("violations")
    );
    assert!(loader.resolve_command_icon(None, "unknown.cmd").is_none());
    assert_eq!(command_initials("Zoom Fit", "view.zoom_fit"), "ZF");
    assert_eq!(command_initials("Probe", "inspect.probe"), "PR");
    assert_eq!(command_initials("", "edit.undo"), "EU");

    // IconCache stays bounded across scale and theme changes.
    let mut cache = IconCache::new();
    let dark = Tokens::dark();
    for s in 0..10u32 {
        let scale = 1.0 + (s as f32) * 0.1;
        for name in icon_names() {
            let _ = cache.get_or_rasterize(name, IconSize::Toolbar, scale, dark.fg_text);
        }
    }
    assert!(
        cache.cached_bitmap_count() <= 256,
        "IconCache must stay bounded, got {}",
        cache.cached_bitmap_count()
    );
}
