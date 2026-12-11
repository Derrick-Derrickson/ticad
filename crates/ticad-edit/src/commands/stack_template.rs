//! Layer stack template commands (T2.420, REQ_BRD_049): `stack.save_template` and
//! `stack.load_template`.

use crate::commands::reply;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::path::Path;
use ticad_engine::command::Params;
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
    s.menu = Some("Setup/Layer stack".into());
    s.keywords = id
        .split(['.', '_'])
        .chain(title.split_whitespace())
        .map(|k| k.to_lowercase())
        .collect();
    s.params = params;
    s.example = Some(example.into());
    s
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut save = spec(
        "stack.save_template",
        "Save Stack Template",
        "Save the current layer stack (layers, materials, thicknesses, dielectric constants and permitted via spans) as a TOML template file.",
        vec![ParamSpec::required("file", ParamType::Text).doc("Path to the stack template TOML file to write.")],
        "stack.save_template stack.toml",
    );
    save.read_only = true;
    reg.register(
        save,
        Box::new(|e: &mut Engine, p: &Params| {
            reply(e.stack_save_template(Path::new(p.str("file").unwrap_or_default())))
        }),
    )?;

    reg.register(
        spec(
            "stack.load_template",
            "Load Stack Template",
            "Replace the board's layer stack from a TOML template file in one commit; refused if it would remove a copper layer that holds items.",
            vec![ParamSpec::required("file", ParamType::Text).doc("Path to the stack template TOML file to load.")],
            "stack.load_template stack.toml",
        ),
        Box::new(|e: &mut Engine, p: &Params| {
            reply(e.stack_load_template(Path::new(p.str("file").unwrap_or_default())))
        }),
    )?;

    Ok(())
}
