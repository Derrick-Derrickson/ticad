use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use ticad_edit::appearance::{Color, EmphasisMode, FillMode, ObjectClass, ZoneDisplayMode};
use ticad_edit::commands::registry;
use ticad_edit::view_config::{LayerRole, ViewConfig, VIEW_CONFIG_VERSION};
use ticad_engine::command::Params;
use ticad_engine::Engine;
use ticad_model::board::LayerDef;
use ticad_model::LayerId;

struct TempDirGuard {
    dir: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "ticad_view_config_{prefix}_{}_{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

// req: REQ_UI_086
#[test]
fn req_ui_086_save_colours_and_visibilities() {
    let tmp = TempDirGuard::new("save");
    let board_path = tmp.path("four_layer.kicad_pcb");
    let config_path = tmp.path("my_view.toml");

    let mut engine = Engine::new();
    engine
        .new_board_from(&board_path, None, None, 4, &[], None)
        .expect("create 4-layer board");

    let reg = registry();
    let app_handle = reg.appearance();
    {
        let mut app = app_handle.get();
        app.set_theme_name("standard-light");
        app.set_active_layer(LayerId::inner(1));
        app.set_layer_color(LayerId::F_CU, Color::rgb(210, 45, 45));
        app.set_layer_color(LayerId::inner(1), Color::rgba(30, 160, 90, 220));
        app.set_layer_visible(LayerId::B_CU, false);
        app.set_layer_opacity(LayerId::F_CU, 0.75);
        app.set_class_visible(ObjectClass::Ratsnest, false);
        app.set_class_fill_mode(ObjectClass::Track, FillMode::Outline);
        app.set_emphasis_mode(EmphasisMode::Dim);
        app.set_zone_display(ZoneDisplayMode::Outline);
        app_handle.set(app);
    }

    let reply = reg.invoke(
        &mut engine,
        "view.config_save",
        Params::new().text("file", &config_path.display().to_string()),
    );
    assert!(!reply.is_error, "view.config_save failed: {}", reply.text);
    assert!(config_path.exists(), "config file should be written");

    let raw = std::fs::read_to_string(&config_path).expect("read saved config");
    let parsed = ViewConfig::from_toml_str(&raw).expect("parse saved ViewConfig");

    assert_eq!(parsed.version, VIEW_CONFIG_VERSION);
    assert_eq!(parsed.theme_name, "standard-light");
    assert_eq!(parsed.active_layer.as_deref(), Some("In1.Cu"));
    assert_eq!(parsed.emphasis_mode, EmphasisMode::Dim);
    assert_eq!(parsed.zone_display, ZoneDisplayMode::Outline);

    let f_cu = parsed
        .layers
        .iter()
        .find(|l| l.name == "F.Cu")
        .expect("F.Cu entry present");
    assert_eq!(f_cu.color, Color::rgb(210, 45, 45));
    assert!(f_cu.visible);
    assert!((f_cu.opacity - 0.75).abs() < 1e-6);
    assert_eq!(f_cu.role, LayerRole::FrontCopper);

    let in1 = parsed
        .layers
        .iter()
        .find(|l| l.name == "In1.Cu")
        .expect("In1.Cu entry present");
    assert_eq!(in1.color, Color::rgba(30, 160, 90, 220));
    assert_eq!(in1.role, LayerRole::InnerCopper);

    let b_cu = parsed
        .layers
        .iter()
        .find(|l| l.name == "B.Cu")
        .expect("B.Cu entry present");
    assert!(!b_cu.visible);
    assert_eq!(b_cu.role, LayerRole::BackCopper);

    let track_cls = parsed
        .classes
        .iter()
        .find(|c| c.class == ObjectClass::Track)
        .expect("Track class present");
    assert_eq!(track_cls.fill_mode, FillMode::Outline);

    let rats_cls = parsed
        .classes
        .iter()
        .find(|c| c.class == ObjectClass::Ratsnest)
        .expect("Ratsnest class present");
    assert!(!rats_cls.visible);
}

// req: REQ_UI_087
#[test]
fn req_ui_087_load_into_another_board() {
    let tmp = TempDirGuard::new("load_cross");
    let board4_path = tmp.path("four.kicad_pcb");
    let board6_path = tmp.path("six.kicad_pcb");
    let config4_path = tmp.path("four_view.toml");
    let config6_path = tmp.path("six_view.toml");

    // 1. Save from a 4-layer board.
    let mut engine4 = Engine::new();
    engine4
        .new_board_from(&board4_path, None, None, 4, &[], None)
        .expect("create 4-layer board");

    let reg4 = registry();
    {
        let mut app = reg4.appearance().get();
        app.set_layer_color(LayerId::F_CU, Color::rgb(11, 22, 33));
        app.set_layer_color(LayerId::inner(1), Color::rgb(44, 55, 66));
        app.set_layer_visible(LayerId::inner(2), false);
        app.set_layer_opacity(LayerId::B_CU, 0.4);
        app.set_zone_display(ZoneDisplayMode::Hidden);
        reg4.appearance().set(app);
    }
    let save4 = reg4.invoke(
        &mut engine4,
        "view.config_save",
        Params::new().text("file", &config4_path.display().to_string()),
    );
    assert!(!save4.is_error, "save4 failed: {}", save4.text);

    // 2. Load the 4-layer config into a 6-layer board.
    let mut engine6 = Engine::new();
    engine6
        .new_board_from(&board6_path, None, None, 6, &[], None)
        .expect("create 6-layer board");

    let reg6 = registry();
    let load_reply = reg6.invoke(
        &mut engine6,
        "view.config_load",
        Params::new().text("file", &config4_path.display().to_string()),
    );
    assert!(!load_reply.is_error, "load into 6-layer failed: {}", load_reply.text);

    let app6 = reg6.appearance().get();
    assert_eq!(app6.layer_color_override(LayerId::F_CU), Some(Color::rgb(11, 22, 33)));
    assert_eq!(app6.layer_color_override(LayerId::inner(1)), Some(Color::rgb(44, 55, 66)));
    assert!(!app6.is_layer_visible(LayerId::inner(2)));
    assert!((app6.layer_opacity(LayerId::B_CU) - 0.4).abs() < 1e-6);
    assert_eq!(app6.zone_display(), ZoneDisplayMode::Hidden);

    // The 6-layer board has In3.Cu and In4.Cu which were not in the 4-layer config:
    // the reply must report them, never silently drop the mismatch.
    assert!(
        load_reply.text.contains("In3.Cu") && load_reply.text.contains("In4.Cu"),
        "expected unconfigured layers In3.Cu and In4.Cu in reply, got: {}",
        load_reply.text
    );

    // 3. Save from the 6-layer board and load into the 4-layer board:
    // In3.Cu and In4.Cu do not exist on the 4-layer board and must be reported.
    let save6 = reg6.invoke(
        &mut engine6,
        "view.config_save",
        Params::new().text("file", &config6_path.display().to_string()),
    );
    assert!(!save6.is_error, "save6 failed: {}", save6.text);

    let load_into_4 = reg4.invoke(
        &mut engine4,
        "view.config_load",
        Params::new().text("file", &config6_path.display().to_string()),
    );
    assert!(
        !load_into_4.is_error,
        "load 6-layer config into 4-layer failed: {}",
        load_into_4.text
    );
    assert!(
        load_into_4.text.contains("In3.Cu") && load_into_4.text.contains("In4.Cu"),
        "expected missing layers In3.Cu and In4.Cu reported in reply, got: {}",
        load_into_4.text
    );
}

#[test]
fn rejects_unsupported_version() {
    let tmp = TempDirGuard::new("bad_ver");
    let path = tmp.path("bad.toml");
    let content = "version = 999\ntheme_name = \"standard-dark\"\n";
    std::fs::write(&path, content).expect("write bad version file");

    let mut engine = Engine::new();
    let reg = registry();
    let reply = reg.invoke(
        &mut engine,
        "view.config_load",
        Params::new().text("file", &path.display().to_string()),
    );
    assert!(reply.is_error, "expected error for unsupported version");
    assert!(
        reply.text.contains("version"),
        "expected version error message, got: {}",
        reply.text
    );
}

#[test]
fn maps_user_layer_by_role_when_index_differs() {
    let mut app_src = ticad_edit::appearance::Appearance::default();
    app_src.set_layer_color(LayerId::user(1), Color::rgb(12, 34, 56));
    app_src.set_layer_visible(LayerId::user(1), false);

    let mut board_src = ticad_model::board::Board::new();
    board_src.layers = vec![
        LayerDef {
            id: LayerId::F_CU,
            kind: "signal".into(),
            user_name: None,
            function: None,
        },
        LayerDef {
            id: LayerId::user(1),
            kind: "user".into(),
            user_name: Some("Mechanical.1".into()),
            function: Some("assembly drawing".into()),
        },
    ];

    let cfg = ViewConfig::from_appearance(&app_src, Some(&board_src), Some("src".into()));

    let mut board_dst = ticad_model::board::Board::new();
    board_dst.layers = vec![
        LayerDef {
            id: LayerId::F_CU,
            kind: "signal".into(),
            user_name: None,
            function: None,
        },
        LayerDef {
            id: LayerId::user(4),
            kind: "user".into(),
            user_name: Some("Assembly".into()),
            function: Some("assembly drawing".into()),
        },
    ];

    let mut app_dst = ticad_edit::appearance::Appearance::default();
    let report = cfg
        .apply_to_appearance(&mut app_dst, Some(&board_dst))
        .expect("apply config");

    assert_eq!(
        app_dst.layer_color_override(LayerId::user(4)),
        Some(Color::rgb(12, 34, 56))
    );
    assert!(!app_dst.is_layer_visible(LayerId::user(4)));
    assert!(
        !report.mapped_by_role.is_empty(),
        "expected role mapping to be recorded in report"
    );
}
