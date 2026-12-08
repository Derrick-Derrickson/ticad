//! Zone merge and layer duplication commands: `zone.merge`, `zone.duplicate`
//! (T2.463, REQ_RTE_127, REQ_RTE_128).

use super::reply;
use crate::selection::SelectionHandle;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::{Engine, EngineError};

pub(crate) fn resolve_selectors(
    selection: &SelectionHandle,
    raw: &str,
    empty_msg: &str,
) -> Result<Vec<String>, EngineError> {
    let tokens: Vec<String> = raw
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if !tokens.is_empty() {
        return Ok(tokens);
    }
    let sel = selection.items();
    if sel.is_empty() {
        return Err(EngineError(empty_msg.into()));
    }
    Ok(sel)
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let sel_merge = r.selection();
    let mut s = CommandSpec::new("zone.merge", "Merge overlapping zones");
    s.description = "Merge selected overlapping zones of the same net and layers into one zone with the union outline and the first zone's settings.".into();
    s.keywords = vec!["zone".into(), "merge".into(), "union".into(), "pour".into()];
    s.menu = Some("Edit/Zone/Merge".into());
    s.mcp_name = Some("zone_merge".into());
    s.example = Some("zone.merge".into());
    s.params = vec![
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional zone selectors or UUIDs (defaults to the current selection)."),
    ];
    r.register(
        s,
        Box::new(move |e: &mut Engine, p| {
            let selectors = match resolve_selectors(
                &sel_merge,
                p.str("items").unwrap_or(""),
                "select at least two zones or pass their selectors",
            ) {
                Ok(v) => v,
                Err(err) => return reply(Err(err)),
            };
            reply(e.merge_zones(&selectors))
        }),
    )?;

    let sel_dup = r.selection();
    let mut s = CommandSpec::new("zone.duplicate", "Duplicate zone to layers");
    s.description = "Duplicate the selected zone onto other layers, optionally assigning a different net.".into();
    s.keywords = vec!["zone".into(), "duplicate".into(), "copy".into(), "layer".into()];
    s.menu = Some("Edit/Zone/Duplicate to layers".into());
    s.mcp_name = Some("zone_duplicate".into());
    s.example = Some("zone.duplicate B.Cu".into());
    s.params = vec![
        ParamSpec::required("layers", ParamType::TextList)
            .doc("Target layers, e.g. [\"B.Cu\"] or \"In1.Cu,In2.Cu\"."),
        ParamSpec::optional("net", ParamType::Text, Value::Text(String::new()))
            .doc("Optional net name for the duplicated zone (defaults to the source zone's net)."),
        ParamSpec::optional("zone", ParamType::Text, Value::Text(String::new()))
            .doc("Optional zone selector or UUID (defaults to the current selection)."),
    ];
    r.register(
        s,
        Box::new(move |e: &mut Engine, p| {
            let layers: Vec<String> = p
                .str("layers")
                .unwrap_or("")
                .split(|c: char| c.is_whitespace() || c == ',')
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_owned)
                .collect();
            let net = p
                .str("net")
                .map(str::trim)
                .filter(|n| !n.is_empty());
            let selectors = match resolve_selectors(
                &sel_dup,
                p.str("zone").unwrap_or(""),
                "select a zone or pass zone=<selector>",
            ) {
                Ok(v) => v,
                Err(err) => return reply(Err(err)),
            };
            reply(e.duplicate_zone(&selectors, &layers, net))
        }),
    )?;

    Ok(())
}
