use ticad_edit::appearance::Color;
use ticad_edit::canvas_theme::{CanvasTheme, ThemeKind};
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::LayerId;

// req: REQ_UI_283
#[test]
fn req_ui_283_default_colours_match_kicad_theme() {
    let theme = CanvasTheme::standard_dark();
    assert_eq!(theme.name, "standard-dark");
    assert_eq!(theme.kind, ThemeKind::Dark);
    assert_eq!(CanvasTheme::builtin("standard-dark"), Some(theme.clone()));

    // Background and system items from the UI design guide Standard palette table.
    assert_eq!(theme.background, Color::rgb(0x00, 0x10, 0x23));
    assert_eq!(theme.system.plated_holes, Color::rgb(0xC2, 0xC2, 0x00));
    assert_eq!(theme.system.non_plated_holes, Color::rgb(0x1A, 0xC4, 0xD2));

    // Every layer colour in the UI design guide Standard palette table.
    let expected: &[(LayerId, Color)] = &[
        (LayerId::F_CU, Color::rgb(0xC8, 0x34, 0x34)),
        (LayerId::B_CU, Color::rgb(0x4D, 0x7F, 0xC4)),
        (LayerId::inner(1), Color::rgb(0x7F, 0xC8, 0x7F)),
        (LayerId::inner(2), Color::rgb(0xCE, 0x7D, 0x2C)),
        (LayerId::inner(3), Color::rgb(0x4F, 0xCB, 0xCB)),
        (LayerId::inner(4), Color::rgb(0xDB, 0x62, 0x8B)),
        (LayerId::inner(5), Color::rgb(0xA7, 0xA5, 0xC6)),
        (LayerId::inner(6), Color::rgb(0x28, 0xCC, 0xD9)),
        (LayerId::inner(7), Color::rgb(0xE8, 0xB2, 0xA7)),
        (LayerId::inner(8), Color::rgb(0xF2, 0xED, 0xA1)),
        (LayerId::inner(9), Color::rgb(0x8D, 0xCB, 0x81)),
        (LayerId::inner(10), Color::rgb(0xED, 0x7C, 0x33)),
        (LayerId::inner(11), Color::rgb(0x5B, 0xC3, 0xEB)),
        (LayerId::inner(12), Color::rgb(0xF7, 0x6F, 0x8E)),
        (LayerId::EDGE_CUTS, Color::rgb(0xD0, 0xD2, 0xCD)),
        (LayerId::F_SILKS, Color::rgb(0xF2, 0xED, 0xA1)),
        (LayerId::B_SILKS, Color::rgb(0xE8, 0xB2, 0xA7)),
        (LayerId::F_MASK, Color::rgba(0xD8, 0x64, 0xFF, 0x66)),
        (LayerId::B_MASK, Color::rgba(0x02, 0xFF, 0xEE, 0x66)),
        (LayerId::F_CRTYD, Color::rgb(0xFF, 0x26, 0xE2)),
        (LayerId::B_CRTYD, Color::rgb(0x26, 0xE9, 0xFF)),
        (LayerId::F_FAB, Color::rgb(0xAF, 0xAF, 0xAF)),
        (LayerId::B_FAB, Color::rgb(0x58, 0x5D, 0x84)),
        (LayerId::F_PASTE, Color::rgba(0xB4, 0xA0, 0x9A, 0xE6)),
        (LayerId::B_PASTE, Color::rgba(0x00, 0xC2, 0xC2, 0xE6)),
    ];
    for &(layer, color) in expected {
        assert_eq!(
            theme.layer_color(layer),
            color,
            "layer {} colour mismatch",
            layer.name()
        );
    }

    // UIG-044 / Standard palette note: In13.Cu and up repeat In5.Cu to In12.Cu in order.
    for offset in 0..16u8 {
        let high = LayerId::inner(13 + offset);
        let reused = LayerId::inner(5 + (offset % 8));
        assert_eq!(
            theme.layer_color(high),
            theme.layer_color(reused),
            "{} should reuse {}",
            high.name(),
            reused.name()
        );
    }
}

// req: REQ_UI_088
#[test]
fn req_ui_088_light_and_dark_canvas_themes() {
    let dark = CanvasTheme::builtin("standard-dark").expect("standard-dark loads");
    let light = CanvasTheme::builtin("standard-light").expect("standard-light loads");

    assert_eq!(dark.kind, ThemeKind::Dark);
    assert_eq!(light.kind, ThemeKind::Light);

    // Background luminance differs as expected between dark and light themes.
    let dark_lum = dark.background_luminance();
    let light_lum = light.background_luminance();
    assert!(dark_lum < 0.05, "dark background luminance too high: {dark_lum}");
    assert!(light_lum > 0.80, "light background luminance too low: {light_lum}");
    assert!(light_lum > dark_lum);

    // Command switches the active theme in appearance state without touching a board.
    let mut engine = Engine::new();
    let registry = ticad_edit::commands::registry();
    let spec = registry.get("view.theme").expect("view.theme is registered");
    assert!(spec.read_only);
    assert!(spec.menu.is_some());
    assert!(!spec.description.trim().is_empty());

    assert_eq!(registry.appearance().theme_name(), "standard-dark");
    let rev0 = registry.appearance().revision();

    let reply = registry.invoke(
        &mut engine,
        "view.theme",
        Params::new().text("name", "standard-light"),
    );
    assert!(!reply.is_error, "{}", reply.text);
    assert_eq!(registry.appearance().theme_name(), "standard-light");
    assert!(registry.appearance().revision() > rev0);

    let reply = registry.invoke(
        &mut engine,
        "view.theme",
        Params::new().text("name", "standard-dark"),
    );
    assert!(!reply.is_error, "{}", reply.text);
    assert_eq!(registry.appearance().theme_name(), "standard-dark");

    let bad = registry.invoke(
        &mut engine,
        "view.theme",
        Params::new().text("name", "no-such-theme"),
    );
    assert!(bad.is_error);
    assert_eq!(registry.appearance().theme_name(), "standard-dark");
}
