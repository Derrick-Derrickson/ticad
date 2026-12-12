//! DRC marker commands: `check.clear_markers` (T2.526, REQ_RUL_171).

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::EngineError;

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("check.clear_markers", "Clear DRC Markers");
    s.description = "Delete all DRC violation markers, keeping or removing waivers as requested.".into();
    s.keywords = vec!["drc".into(), "markers".into(), "clear".into(), "delete".into(), "waivers".into()];
    s.menu = Some("Tools/Clear DRC Markers".into());
    s.mcp_name = Some("check_clear_markers".into());
    s.example = Some("check.clear_markers keep_waivers".into());
    s.params = vec![
        ParamSpec::optional("waivers", ParamType::Text, Value::Text("keep_waivers".into()))
            .doc("Whether to keep or remove waivers: keep_waivers (default) or remove_waivers."),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            let mode = p.str("waivers").unwrap_or("keep_waivers").trim();
            let remove_waivers = match mode {
                "" | "keep_waivers" => false,
                "remove_waivers" => true,
                other => {
                    return reply(Err(EngineError(format!(
                        "invalid waivers mode '{other}'; expected keep_waivers or remove_waivers"
                    ))));
                }
            };
            reply(e.clear_markers(remove_waivers))
        }),
    )?;

    Ok(())
}
