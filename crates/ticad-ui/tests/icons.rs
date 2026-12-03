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

        let route_bmp = loader
            .rasterize("route", IconSize::Toolbar, scale, color)
            .expect("route icon must exist");
        assert_eq!(route_bmp.width, expected_toolbar_px);
        assert_eq!(route_bmp.height, expected_toolbar_px);
        assert_eq!(
            route_bmp.rgba.len(),
            (expected_toolbar_px * expected_toolbar_px * 4) as usize
        );

        let has_opaque = route_bmp
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[3] == 255);
        assert!(
            has_opaque,
            "rasterised icon at scale {scale} must have crisp fully-opaque pixels"
        );

        let has_transparent = route_bmp
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[3] == 0);
        assert!(
            has_transparent,
            "rasterised icon at scale {scale} must have transparent background pixels"
        );

        let select_menu_bmp = loader
            .rasterize("select", IconSize::Menu, scale, color)
            .expect("select menu icon must exist");
        assert_eq!(select_menu_bmp.width, expected_menu_px);
        assert_eq!(select_menu_bmp.height, expected_menu_px);
    }

    // Breeze rule UIG-037: top and bottom 3 px (on 22 px grid) are empty padding.
    let bmp_1x = loader
        .rasterize("select", IconSize::Toolbar, 1.0, color)
        .expect("select icon at 1x");
    for y in [0u32, 1, 2, 19, 20, 21] {
        for x in 0..22u32 {
            let idx = ((y * 22 + x) * 4) as usize;
            assert_eq!(
                bmp_1x.rgba[idx + 3],
                0,
                "row {y} col {x} should be empty margin in 22px Breeze grid"
            );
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

    assert!(loader.resolve_command_icon(None, "unknown.cmd").is_none());
    assert_eq!(command_initials("Zoom Fit", "view.zoom_fit"), "ZF");
    assert_eq!(command_initials("Probe", "inspect.probe"), "PR");
    assert_eq!(command_initials("", "edit.undo"), "EU");
}
