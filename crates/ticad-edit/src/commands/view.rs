//! View commands: `view.theme` selects the canvas colour theme. Changes editor state only and
//! makes no commit.

use crate::params::{ParamSpec, ParamType};
use crate::prefs::{PrefType, PrefValue, Schema as PrefSchema, SettingDef};
use crate::registry::{CommandSpec, Registry};
use crate::view_config::ViewConfig;
use std::path::Path;
use ticad_engine::{Engine, Reply};
use ticad_render::{Antialiasing, PREF_ANTIALIASING};

/// Register display view settings (`display.antialiasing`) into a preference [`PrefSchema`].
pub fn register_view_prefs(schema: &mut PrefSchema) {
    if schema.get(PREF_ANTIALIASING).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_ANTIALIASING,
                "Display",
                "Canvas antialiasing",
                "Choose the canvas antialiasing level: off (fastest, binary edges), fast (1x shader SDF), or high (4x MSAA + smoothstep).",
                PrefValue::String(Antialiasing::default().as_str().into()),
            )
            .with_type(PrefType::Enum(
                Antialiasing::ALL.iter().map(|a| a.as_str().into()).collect(),
            )),
        );
    }
}

/// Register `view.theme` and the display view preference schema.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let _ = r.prefs().register_schema(register_view_prefs);
    let _ = r.prefs().register_schema(crate::view_autopan::register_autopan_prefs);
    let appearance = r.appearance();
    let theme_store = r.theme_store();
    let store_save = theme_store.clone();

    let mut theme = CommandSpec::new("view.theme", "Set canvas colour theme");
    theme.description = "Set the canvas colour theme by name.".into();
    theme.keywords = vec![
        "theme".into(),
        "color".into(),
        "colour".into(),
        "dark".into(),
        "light".into(),
        "canvas".into(),
    ];
    theme.menu = Some("View/Theme".into());
    theme.example = Some("view.theme name=standard-light".into());
    theme.read_only = true;
    let mut name_param = ParamSpec::required("name", ParamType::Text);
    name_param.doc =
        "Theme name (built-in: standard-dark, standard-light, colour-blind-dark, colour-blind-light, or a user theme)."
            .into();
    theme.params = vec![name_param];

    r.register(
        theme,
        Box::new(move |_: &mut Engine, p| {
            let name = p.str("name").unwrap_or_default().trim();
            if theme_store.resolve(name).is_some() {
                appearance.set_theme_name(name);
                Reply::text(format!("canvas theme {name}"))
            } else {
                Reply::error(format!(
                    "view.theme: unknown theme '{name}' (expected one of: {})",
                    theme_store.names().join(", ")
                ))
            }
        }),
    )?;

    let app_save = r.appearance();
    let mut config_save = CommandSpec::new("view.config_save", "Save view configuration");
    config_save.description =
        "Save the current layer colours, visibilities, opacities and display modes to a view configuration file."
            .into();
    config_save.keywords = vec![
        "view".into(),
        "config".into(),
        "save".into(),
        "export".into(),
        "layers".into(),
        "colour".into(),
        "color".into(),
        "visibility".into(),
    ];
    config_save.menu = Some("View/Save Configuration…".into());
    config_save.example = Some("view.config_save view.toml".into());
    config_save.read_only = true;
    let mut save_file = ParamSpec::required("file", ParamType::Text);
    save_file.doc = "Path to the view configuration file to write.".into();
    config_save.params = vec![save_file];

    r.register(
        config_save,
        Box::new(move |e: &mut Engine, p| {
            let file = p.str("file").unwrap_or_default().trim();
            if file.is_empty() {
                return Reply::error("view.config_save: file path must not be empty");
            }
            let path = Path::new(file);
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(str::to_owned);
            let board = e.board().ok();
            let app = app_save.get();
            let theme = store_save
                .resolve(app.theme_name())
                .unwrap_or_else(crate::canvas_theme::CanvasTheme::standard_dark);
            let cfg = ViewConfig::from_appearance_with_theme(&app, &theme, board, name);
            match cfg.save_to_file(path) {
                Ok(()) => Reply::text(format!(
                    "saved view config to {file} ({} layers)",
                    cfg.layers.len()
                )),
                Err(err) => Reply::error(format!("view.config_save: {err}")),
            }
        }),
    )?;

    let app_load = r.appearance();
    let mut config_load = CommandSpec::new("view.config_load", "Load view configuration");
    config_load.description =
        "Load layer colours, visibilities, opacities and display modes from a view configuration file."
            .into();
    config_load.keywords = vec![
        "view".into(),
        "config".into(),
        "load".into(),
        "import".into(),
        "layers".into(),
        "colour".into(),
        "color".into(),
        "visibility".into(),
    ];
    config_load.menu = Some("View/Load Configuration…".into());
    config_load.example = Some("view.config_load view.toml".into());
    config_load.read_only = true;
    let mut load_file = ParamSpec::required("file", ParamType::Text);
    load_file.doc = "Path to the view configuration file to read.".into();
    config_load.params = vec![load_file];

    r.register(
        config_load,
        Box::new(move |e: &mut Engine, p| {
            let file = p.str("file").unwrap_or_default().trim();
            if file.is_empty() {
                return Reply::error("view.config_load: file path must not be empty");
            }
            let cfg = match ViewConfig::load_from_file(Path::new(file)) {
                Ok(c) => c,
                Err(err) => return Reply::error(format!("view.config_load: {err}")),
            };
            let board = e.board().ok();
            let mut app = app_load.get();
            match cfg.apply_to_appearance(&mut app, board) {
                Ok(report) => {
                    app_load.set(app);
                    Reply::text(report.format_message(file))
                }
                Err(err) => Reply::error(format!("view.config_load: {err}")),
            }
        }),
    )?;

    Ok(())
}
