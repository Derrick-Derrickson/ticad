//! Layer stack thickness commands (T2.418, REQ_BRD_034, REQ_BRD_035): `stack.thickness` and
//! `stack.fit_thickness`.

use crate::commands::reply;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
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
    let mut thickness = spec(
        "stack.thickness",
        "Set Board Thickness",
        "Report the total board thickness summed from the layers of the stack.",
        vec![],
        "stack.thickness",
    );
    thickness.read_only = true;
    reg.register(
        thickness,
        Box::new(|e: &mut Engine, _p: &Params| reply(e.stack_thickness())),
    )?;

    reg.register(
        spec(
            "stack.fit_thickness",
            "Fit Board Thickness",
            "Scale unlocked dielectric layers in the stack so the total board thickness meets the target, in one commit.",
            vec![ParamSpec::required("target", ParamType::Length)
                .unit("mm")
                .doc("Target total board thickness.")],
            "stack.fit_thickness 2.0mm",
        ),
        Box::new(|e: &mut Engine, p: &Params| {
            reply(e.stack_fit_thickness(p.length("target").unwrap_or(0)))
        }),
    )?;

    Ok(())
}
