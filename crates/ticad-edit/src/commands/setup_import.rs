//! Setup import command (T2.424, REQ_BRD_081): `setup.import`.

use crate::commands::reply;
use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use std::path::Path;
use ticad_engine::command::Params;
use ticad_engine::Engine;

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("setup.import", "Import Setup from Board");
    s.description = "Import selected setup categories (layers, stack, rules, netclasses, defaults) from another board file, or list what it holds when categories are omitted.".into();
    s.menu = Some("Setup/Design".into());
    s.keywords = ["setup", "import", "layers", "stack", "rules", "netclasses", "defaults"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    s.params = vec![
        ParamSpec::required("file", ParamType::Text).doc("Path to the source board file (.kicad_pcb) to read."),
        ParamSpec::optional_keep("categories", ParamType::Text)
            .rest()
            .doc("Categories to import (layers, stack, rules, netclasses, defaults); omit to list what the source board holds."),
    ];
    s.example = Some("setup.import other.kicad_pcb netclasses,defaults".into());

    reg.register(
        s,
        Box::new(|e: &mut Engine, p: &Params| {
            reply(e.setup_import(
                Path::new(p.str("file").unwrap_or_default()),
                p.str("categories"),
            ))
        }),
    )?;

    Ok(())
}
