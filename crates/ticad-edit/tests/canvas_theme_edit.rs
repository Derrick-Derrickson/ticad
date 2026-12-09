use std::path::PathBuf;
use ticad_edit::appearance::Color;
use ticad_edit::canvas_theme::CanvasTheme;
use ticad_edit::canvas_theme_edit::{ThemeStore, ThemeStoreHandle};
use ticad_edit::commands::registry;
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::LayerId;
use ticad_render::overlay::{draw_overlays, OverlayList, OverlayToken, StrokePattern};
use ticad_render::{Antialiasing, ClassTable, Image, View};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ticad_t2047_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// req: REQ_UI_089
#[test]
fn req_ui_089_create_and_edit_theme() {
    let dir = TempDir::new("create_edit");
    let reg = registry();
    reg.theme_store()
        .attach(dir.path().to_path_buf())
        .expect("attach theme dir");
    let mut eng = Engine::new();

    // Default config dir lives under ticad_platform::config_dir()/ticad/themes.
    if let Some(cfg) = ticad_platform::config_dir() {
        assert_eq!(
            ThemeStore::default_themes_dir(),
            Some(cfg.join("ticad").join("themes"))
        );
    }

    // Create a new theme from standard-dark and edit a layer and system item.
    let r = reg.invoke(
        &mut eng,
        "theme.new",
        Params::new().text("name", "my-dark"),
    );
    assert!(!r.is_error, "{}", r.text);
    assert!(dir.path().join("my-dark.toml").is_file());

    let r = reg.invoke(
        &mut eng,
        "theme.set",
        Params::new()
            .text("name", "my-dark")
            .text("item", "F.Cu")
            .text("colour", "#112233"),
    );
    assert!(!r.is_error, "{}", r.text);

    let r = reg.invoke(
        &mut eng,
        "theme.set",
        Params::new()
            .text("name", "my-dark")
            .text("item", "background")
            .text("colour", "#050607"),
    );
    assert!(!r.is_error, "{}", r.text);

    // Verify persistence by loading a fresh ThemeStore from the same directory.
    let reloaded = ThemeStore::with_dir(dir.path().to_path_buf()).expect("reload themes");
    let theme = reloaded.get("my-dark").expect("my-dark reloaded");
    assert_eq!(theme.layer_color(LayerId::F_CU), Color::rgb(0x11, 0x22, 0x33));
    assert_eq!(theme.background, Color::rgb(0x05, 0x06, 0x07));

    // Built-in themes are read-only: editing one makes a single <name>-custom copy,
    // leaving the built-in untouched and reusing that copy on subsequent edits.
    let r = reg.invoke(
        &mut eng,
        "theme.set",
        Params::new()
            .text("name", "standard-dark")
            .text("item", "F.Cu")
            .text("colour", "#AABBCC"),
    );
    assert!(!r.is_error, "{}", r.text);
    let r = reg.invoke(
        &mut eng,
        "theme.set",
        Params::new()
            .text("name", "standard-dark")
            .text("item", "cursor")
            .text("colour", "#DDEEFF"),
    );
    assert!(!r.is_error, "{}", r.text);
    assert!(
        reg.theme_store().get("standard-dark-custom-2").is_none(),
        "second edit to built-in must reuse standard-dark-custom"
    );
    assert_eq!(
        CanvasTheme::standard_dark().layer_color(LayerId::F_CU),
        Color::rgb(0xC8, 0x34, 0x34)
    );
    let copy = reg
        .theme_store()
        .get("standard-dark-custom")
        .expect("copy created");
    assert_eq!(copy.layer_color(LayerId::F_CU), Color::rgb(0xAA, 0xBB, 0xCC));
    assert_eq!(copy.overlay.cursor, Color::rgb(0xDD, 0xEE, 0xFF));

    // Switch to user theme without restarting, then delete it -> falls back to standard-dark.
    let r = reg.invoke(&mut eng, "view.theme", Params::new().text("name", "my-dark"));
    assert!(!r.is_error, "{}", r.text);
    assert_eq!(reg.appearance().theme_name(), "my-dark");

    let r = reg.invoke(&mut eng, "theme.delete", Params::new().text("name", "my-dark"));
    assert!(!r.is_error, "{}", r.text);
    assert!(!dir.path().join("my-dark.toml").exists());
    assert!(reg.theme_store().get("my-dark").is_none());
    assert_eq!(reg.appearance().theme_name(), "standard-dark");

    // Built-in themes cannot be deleted.
    let bad = reg.invoke(
        &mut eng,
        "theme.delete",
        Params::new().text("name", "standard-dark"),
    );
    assert!(bad.is_error);

    let _ = ThemeStoreHandle::default();
}

// req: REQ_UI_090
#[test]
fn req_ui_090_theme_import_export_round_trip() {
    let dir = TempDir::new("import_export");
    let reg = registry();
    let mut eng = Engine::new();

    let r = reg.invoke(
        &mut eng,
        "theme.new",
        Params::new()
            .text("name", "export-src")
            .text("from", "standard-light"),
    );
    assert!(!r.is_error, "{}", r.text);

    for (item, colour) in [
        ("F.Cu", "#123456"),
        ("B.Cu", "#654321"),
        ("background", "#102030"),
        ("grid", "#203040"),
        ("cursor", "#304050"),
        ("selection", "#405060"),
        ("highlight", "#506070"),
        ("drc_markers", "#607080"),
        ("ratsnest", "#708090"),
        ("origin", "#8090A0"),
    ] {
        let r = reg.invoke(
            &mut eng,
            "theme.set",
            Params::new()
                .text("name", "export-src")
                .text("item", item)
                .text("colour", colour),
        );
        assert!(!r.is_error, "set {item}: {}", r.text);
    }

    let original = reg.theme_store().get("export-src").expect("export-src exists");
    let export_path = dir.path().join("shared-theme.toml");
    let export_str = export_path.display().to_string();

    let r = reg.invoke(
        &mut eng,
        "theme.export",
        Params::new()
            .text("name", "export-src")
            .text("file", &export_str),
    );
    assert!(!r.is_error, "{}", r.text);
    assert!(export_path.is_file());

    // Delete original and import back from file.
    let r = reg.invoke(
        &mut eng,
        "theme.delete",
        Params::new().text("name", "export-src"),
    );
    assert!(!r.is_error, "{}", r.text);

    let r = reg.invoke(
        &mut eng,
        "theme.import",
        Params::new().text("file", &export_str),
    );
    assert!(!r.is_error, "{}", r.text);

    let imported = reg
        .theme_store()
        .get("export-src")
        .expect("export-src imported");
    assert_eq!(imported, original);

    // Import again under an explicit override name.
    let r = reg.invoke(
        &mut eng,
        "theme.import",
        Params::new()
            .text("file", &export_str)
            .text("name", "imported-copy"),
    );
    assert!(!r.is_error, "{}", r.text);
    let copy = reg
        .theme_store()
        .get("imported-copy")
        .expect("imported-copy exists");
    assert_eq!(copy.background, original.background);
    assert_eq!(copy.overlay, original.overlay);
    assert_eq!(copy.system, original.system);
    assert_eq!(
        copy.layer_color(LayerId::F_CU),
        original.layer_color(LayerId::F_CU)
    );
}

// req: REQ_UI_094
#[test]
fn req_ui_094_system_item_colours() {
    let reg = registry();
    let mut eng = Engine::new();

    let r = reg.invoke(
        &mut eng,
        "theme.new",
        Params::new().text("name", "sys-colours"),
    );
    assert!(!r.is_error, "{}", r.text);

    let items: &[(&str, Color)] = &[
        ("background", Color::rgb(0x12, 0x18, 0x20)),
        ("grid", Color::rgb(0x28, 0x38, 0x48)),
        ("cursor", Color::rgb(0xFA, 0x50, 0x10)),
        ("selection", Color::rgb(0x10, 0xF0, 0x30)),
        ("highlight", Color::rgb(0x40, 0x90, 0xF8)),
        ("drc_markers", Color::rgb(0xE8, 0x20, 0x70)),
        ("ratsnest", Color::rgb(0xC0, 0xA0, 0x20)),
        ("origin", Color::rgb(0x90, 0x40, 0xE0)),
    ];

    for &(item, color) in items {
        let r = reg.invoke(
            &mut eng,
            "theme.set",
            Params::new()
                .text("name", "sys-colours")
                .text("item", item)
                .text("colour", &color.to_hex()),
        );
        assert!(!r.is_error, "set {item}: {}", r.text);
    }

    let r = reg.invoke(
        &mut eng,
        "view.theme",
        Params::new().text("name", "sys-colours"),
    );
    assert!(!r.is_error, "{}", r.text);

    let theme = reg
        .theme_store()
        .resolve(&reg.appearance().theme_name())
        .expect("active theme resolves");
    let palette = theme.to_overlay_palette();
    let bg_f = theme.to_background_rgb();

    // Build a 100x100 px canvas (0..100 mm) filled with the theme's background colour.
    let bg_u8 = [
        (bg_f[0] * 255.0).round() as u8,
        (bg_f[1] * 255.0).round() as u8,
        (bg_f[2] * 255.0).round() as u8,
        255,
    ];
    let mut rgba = Vec::with_capacity(100 * 100 * 4);
    for _ in 0..(100 * 100) {
        rgba.extend_from_slice(&bg_u8);
    }
    let mut img = Image {
        width: 100,
        height: 100,
        rgba,
    };
    let view = View {
        center_mm: (50.0, 50.0),
        size_mm: (100.0, 100.0),
        px: (100, 100),
        layers: Vec::new(),
        background: bg_f,
        nets: {
            let mut n = ticad_render::NetTable::default();
            n.set_highlight_color(Some(theme.to_highlight_rgba()));
            n.set_dim_intensity(0.7);
            n
        },
        classes: ClassTable::default(),
        antialiasing: Antialiasing::Fast,
    };

    let mut list = OverlayList::default();
    list.line((10.0, 10.0), (20.0, 10.0), OverlayToken::Grid.into(), 3.0, StrokePattern::Solid);
    list.line((10.0, 25.0), (20.0, 25.0), OverlayToken::Cursor.into(), 3.0, StrokePattern::Solid);
    list.line((10.0, 40.0), (20.0, 40.0), OverlayToken::Selection.into(), 3.0, StrokePattern::Solid);
    list.line((10.0, 55.0), (20.0, 55.0), OverlayToken::Highlight.into(), 3.0, StrokePattern::Solid);
    list.line((10.0, 70.0), (20.0, 70.0), OverlayToken::Error.into(), 3.0, StrokePattern::Solid);
    list.line((10.0, 85.0), (20.0, 85.0), OverlayToken::Ratsnest.into(), 3.0, StrokePattern::Solid);
    list.line((50.0, 10.0), (60.0, 10.0), OverlayToken::Origin.into(), 3.0, StrokePattern::Solid);

    draw_overlays(&mut img, &view, &list, &palette);

    let px_at = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 100 + x) * 4;
        [img.rgba[i], img.rgba[i + 1], img.rgba[i + 2], img.rgba[i + 3]]
    };

    assert_eq!(px_at(90, 90), [0x12, 0x18, 0x20, 255], "background");
    assert_eq!(px_at(15, 10), [0x28, 0x38, 0x48, 255], "grid");
    assert_eq!(px_at(15, 25), [0xFA, 0x50, 0x10, 255], "cursor");
    assert_eq!(px_at(15, 40), [0x10, 0xF0, 0x30, 255], "selection");
    assert_eq!(px_at(15, 55), [0x40, 0x90, 0xF8, 255], "highlight");
    assert_eq!(px_at(15, 70), [0xE8, 0x20, 0x70, 255], "drc_markers");
    assert_eq!(px_at(15, 85), [0xC0, 0xA0, 0x20, 255], "ratsnest");
    assert_eq!(px_at(55, 10), [0x90, 0x40, 0xE0, 255], "origin");
}

#[test]
fn view_config_save_records_active_user_theme_layer_colours() {
    let dir = TempDir::new("view_config_user_theme");
    let reg = registry();
    let mut eng = Engine::new();

    let r = reg.invoke(
        &mut eng,
        "theme.new",
        Params::new().text("name", "custom-view"),
    );
    assert!(!r.is_error, "{}", r.text);

    let r = reg.invoke(
        &mut eng,
        "theme.set",
        Params::new()
            .text("name", "custom-view")
            .text("item", "F.Cu")
            .text("colour", "#12AB34"),
    );
    assert!(!r.is_error, "{}", r.text);

    let r = reg.invoke(
        &mut eng,
        "view.theme",
        Params::new().text("name", "custom-view"),
    );
    assert!(!r.is_error, "{}", r.text);

    let cfg_path = dir.path().join("user_view.toml");
    let r = reg.invoke(
        &mut eng,
        "view.config_save",
        Params::new().text("file", &cfg_path.display().to_string()),
    );
    assert!(!r.is_error, "{}", r.text);

    let cfg = ticad_edit::view_config::ViewConfig::load_from_file(&cfg_path)
        .expect("load saved view config");
    assert_eq!(cfg.theme_name, "custom-view");
    let f_cu = cfg
        .layers
        .iter()
        .find(|l| l.name == "F.Cu")
        .expect("F.Cu entry present");
    assert_eq!(f_cu.color, Color::rgb(0x12, 0xAB, 0x34));
}
