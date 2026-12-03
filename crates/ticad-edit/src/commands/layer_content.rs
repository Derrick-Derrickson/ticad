//! Layer content move and swap commands (T2.421, REQ_BRD_057, REQ_BRD_058).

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
    s.menu = Some("Setup/Layers".into());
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
    reg.register(
        spec(
            "layer.move_content",
            "Move layer content",
            "Move every unlocked track, zone, graphic and text from layer `from` to layer `to` in one commit; vias and pads keep their spans.",
            vec![
                ParamSpec::required("from", ParamType::Text),
                ParamSpec::required("to", ParamType::Text),
            ],
            "layer.move_content F.Cu B.Cu",
        ),
        Box::new(|e: &mut Engine, p: &Params| {
            reply(e.layer_move_content(
                p.str("from").unwrap_or_default(),
                p.str("to").unwrap_or_default(),
            ))
        }),
    )?;
    reg.register(
        spec(
            "layer.swap_content",
            "Swap layer content",
            "Swap every unlocked track, zone, graphic and text between layers `a` and `b` in one commit; vias and pads keep their spans.",
            vec![
                ParamSpec::required("a", ParamType::Text),
                ParamSpec::required("b", ParamType::Text),
            ],
            "layer.swap_content F.Cu B.Cu",
        ),
        Box::new(|e: &mut Engine, p: &Params| {
            reply(e.layer_swap_content(
                p.str("a").unwrap_or_default(),
                p.str("b").unwrap_or_default(),
            ))
        }),
    )?;
    Ok(())
}
