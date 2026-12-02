//! Board set-up commands (T2.403, REQ_BRD_061, REQ_BRD_066): `setup.set`, `setup.get`, and
//! `setup.origin`.

use crate::commands::reply;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_engine::command::Params;
use ticad_engine::Engine;

fn spec(id: &str, title: &str, description: &str, params: Vec<ParamSpec>, example: &str, menu: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.menu = Some(menu.into());
    s.keywords = id.split(['.', '_']).chain(title.split_whitespace()).map(|k| k.to_lowercase()).collect();
    s.params = params;
    s.example = Some(example.into());
    s
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    reg.register(
        spec(
            "setup.set",
            "Set design setting",
            "Set one reflected design setting (e.g. sheet.size, board.extents, rules.clearance) as a single undoable commit.",
            vec![
                ParamSpec::required("name", ParamType::Text).doc("Design setting path (e.g. sheet.size, board.extents, rules.clearance)."),
                ParamSpec::required("value", ParamType::Text).rest().doc("New value for the setting."),
            ],
            "setup.set sheet.size A3 portrait",
            "Setup/Design",
        ),
        Box::new(|e: &mut Engine, p: &Params| {
            reply(e.setup_set(p.str("name").unwrap_or_default(), p.str("value").unwrap_or_default()))
        }),
    )?;

    let mut get = spec(
        "setup.get",
        "Get design setting",
        "Read one reflected design setting by name, or list all design settings when name is omitted.",
        vec![ParamSpec::optional_keep("name", ParamType::Text).doc("Design setting path; omit to list all design settings.")],
        "setup.get sheet.size",
        "Setup/Design",
    );
    get.read_only = true;
    reg.register(
        get,
        Box::new(|e: &mut Engine, p: &Params| match p.str("name").filter(|s| !s.is_empty()) {
            Some(name) => reply(e.setup_get(name)),
            None => reply(e.setup_list()),
        }),
    )?;

    reg.register(
        spec(
            "setup.origin",
            "Set output origin",
            "Set the drill or placement origin used by fabrication outputs to X,Y in mm as one undoable commit.",
            vec![
                ParamSpec::required("kind", ParamType::Text).doc("Origin kind: drill or placement."),
                ParamSpec::required("at", ParamType::Text).doc("Origin position X,Y in mm (e.g. 10,20)."),
            ],
            "setup.origin drill 10,20",
            "Setup/Origins",
        ),
        Box::new(|e: &mut Engine, p: &Params| {
            reply(e.setup_origin(p.str("kind").unwrap_or_default(), p.str("at").unwrap_or_default()))
        }),
    )?;

    Ok(())
}
