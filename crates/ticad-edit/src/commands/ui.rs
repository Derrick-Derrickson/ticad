//! UI chrome commands: `ui.theme` sets the application theme preference to `system`, `light`, or
//! `dark` without modifying the board.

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

    Ok(())
}
