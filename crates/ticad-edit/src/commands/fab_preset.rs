//! Fabrication output preset commands (T2.529, REQ_OUT_184, REQ_OUT_185):
//! `fab.preset_save`, `fab.preset_load`, and `fab.preset_list`.

use crate::commands::reply;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_engine::command::{Params, Value};
use ticad_engine::Engine;

fn spec(
    id: &str,
    title: &str,
    description: &str,
    params: Vec<ParamSpec>,
    example: &str,
) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.menu = Some("File/Output presets".into());
    s.keywords = id
        .split(['.', '_'])
        .chain(title.split_whitespace())
        .chain(["output", "toml", "fabrication"])
        .map(|k| k.to_lowercase())
        .collect();
    s.params = params;
    s.example = Some(example.into());
    s
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    register_with_plugins(reg, crate::commands::script::PluginState::new(Vec::new()))
}

pub fn register_with_plugins(
    reg: &mut Registry,
    plugins: std::sync::Arc<crate::commands::script::PluginState>,
) -> Result<(), String> {
    let save_plugins = std::sync::Arc::clone(&plugins);
    reg.register(
        spec(
            "fab.preset_save",
            "Save Output Preset",
            "Save the current fabrication output settings to a named TOML preset file in the project or user configuration.",
            vec![
                ParamSpec::required("name", ParamType::Text)
                    .doc("Preset name saved as <name>.toml."),
                ParamSpec::optional("scope", ParamType::Text, Value::Text(String::new()))
                    .doc("Storage scope: project or user (defaults to project when a board is open)."),
            ],
            "fab.preset_save my_preset",
        ),
        Box::new(move |e: &mut Engine, p: &Params| {
            reply(e.fab_preset_save_with(
                p.str("name").unwrap_or_default(),
                p.str("scope"),
                &save_plugins.exporter_generators(),
            ))
        }),
    )?;

    let load_plugins = std::sync::Arc::clone(&plugins);
    reg.register(
        spec(
            "fab.preset_load",
            "Load Output Preset",
            "Load a named fabrication output preset from the project or user configuration into ticad.toml.",
            vec![
                ParamSpec::required("name", ParamType::Text)
                    .doc("Preset name to load."),
                ParamSpec::optional("scope", ParamType::Text, Value::Text(String::new()))
                    .doc("Optional scope to search: project or user."),
            ],
            "fab.preset_load my_preset",
        ),
        Box::new(move |e: &mut Engine, p: &Params| {
            reply(e.fab_preset_load_with(
                p.str("name").unwrap_or_default(),
                p.str("scope"),
                &load_plugins.exporter_generators(),
            ))
        }),
    )?;

    let mut list = spec(
        "fab.preset_list",
        "List Output Presets",
        "List user-defined fabrication output presets available in the project and user configuration.",
        vec![],
        "fab.preset_list",
    );
    list.read_only = true;
    reg.register(
        list,
        Box::new(|e: &mut Engine, _: &Params| reply(e.fab_preset_list())),
    )?;

    Ok(())
}
