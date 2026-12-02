//! View commands: `view.theme` selects the canvas colour theme. Changes editor state only and
//! makes no commit.

use crate::canvas_theme::CanvasTheme;
use crate::params::{ParamSpec, ParamType};
use crate::prefs::{PrefType, PrefValue, Schema as PrefSchema, SettingDef};
use crate::registry::{CommandSpec, Registry};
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
    let appearance = r.appearance();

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
    name_param.doc = "Built-in theme name: standard-dark or standard-light.".into();
    theme.params = vec![name_param];

    r.register(
        theme,
        Box::new(move |_: &mut Engine, p| {
            let name = p.str("name").unwrap_or_default().trim();
            if CanvasTheme::builtin(name).is_some() {
                appearance.set_theme_name(name);
                Reply::text(format!("canvas theme {name}"))
            } else {
                Reply::error(format!(
                    "view.theme: unknown theme '{name}' (expected one of: {})",
                    CanvasTheme::builtin_names().join(", ")
                ))
            }
        }),
    )?;

    Ok(())
}
