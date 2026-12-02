//! UI chrome commands: `ui.theme` sets the application theme preference to `system`, `light`, or
//! `dark` without modifying the board; `ui.language` switches the UI language at run time.

use crate::language::parse_language;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use crate::theme::ThemePreference;
use ticad_engine::Reply;

/// Register `ui.theme`.
pub fn register(r: &mut Registry) -> Result<(), String> {
    let theme = r.theme();
    let mut spec = CommandSpec::new("ui.theme", "Set UI theme");
    spec.description = "Set the application chrome theme to system, light or dark.".into();
    spec.keywords = vec![
        "theme".into(),
        "dark".into(),
        "light".into(),
        "system".into(),
        "appearance".into(),
    ];
    spec.menu = Some("View/Theme".into());
    spec.example = Some("ui.theme dark".into());
    spec.read_only = true;
    let mut param = ParamSpec::required("theme", ParamType::Text);
    param.doc = "Theme preference: system, light or dark.".into();
    spec.params = vec![param];

    r.register(
        spec,
        Box::new(move |_, p| match p.str("theme").and_then(ThemePreference::parse) {
            Some(pref) => {
                theme.set(pref);
                Reply::text(format!("ui theme {}", pref.as_str()))
            }
            None => Reply::error(format!(
                "ui.theme: theme must be system, light or dark, got '{}'",
                p.str("theme").unwrap_or_default()
            )),
        }),
    )?;

    let language = r.language();
    let mut lang_spec = CommandSpec::new("ui.language", "Set UI language");
    lang_spec.description = "Switch the application UI language without restarting.".into();
    lang_spec.keywords = vec![
        "language".into(),
        "locale".into(),
        "translation".into(),
        "i18n".into(),
    ];
    lang_spec.menu = Some("View/Language".into());
    lang_spec.example = Some("ui.language qps".into());
    lang_spec.read_only = true;
    let mut lang_param = ParamSpec::required("language", ParamType::Text);
    lang_param.doc = "Language code: en or qps.".into();
    lang_spec.params = vec![lang_param];

    r.register(
        lang_spec,
        Box::new(move |_, p| match p.str("language").and_then(parse_language) {
            Some(code) => {
                language.set(code);
                Reply::text(format!("ui language {code}"))
            }
            None => Reply::error(format!(
                "ui.language: language must be en or qps, got '{}'",
                p.str("language").unwrap_or_default()
            )),
        }),
    )?;

    Ok(())
}
