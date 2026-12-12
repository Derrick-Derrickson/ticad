//! Zone fill and unfill commands: `zone.fill`, `zone.unfill_all`, `zone.unfill`
//! (T2.460, REQ_RTE_144, REQ_RTE_145).

use super::reply;
use super::zone_edit::resolve_selectors;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::Engine;

pub fn register(r: &mut Registry) -> Result<(), String> {
    let sel_fill = r.selection();
    let mut s = CommandSpec::new("zone.fill", "Fill Selected Zones");
    s.description = "Fill the selected copper zones, marking them active for automatic refill.".into();
    s.keywords = vec!["zone".into(), "fill".into(), "pour".into(), "selected".into()];
    s.menu = Some("Edit/Zone/Fill selected".into());
    s.mcp_name = Some("zone_fill".into());
    s.example = Some("zone.fill".into());
    s.params = vec![
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional zone selectors or UUIDs (defaults to the current selection)."),
    ];
    r.register(
        s,
        Box::new(move |e: &mut Engine, p| {
            let selectors = match resolve_selectors(
                &sel_fill,
                p.str("items").unwrap_or(""),
                "select at least one zone or pass zone selectors",
            ) {
                Ok(v) => v,
                Err(err) => return reply(Err(err)),
            };
            e.fill_selected_reply(&selectors)
        }),
    )?;

    let mut s = CommandSpec::new("zone.unfill_all", "Unfill All Zones");
    s.description = "Remove copper fills from all zones while keeping their outlines, and mark them unfilled so automatic refill leaves them alone.".into();
    s.keywords = vec!["zone".into(), "unfill".into(), "shelve".into(), "clear".into()];
    s.menu = Some("Edit/Zone/Unfill all".into());
    s.mcp_name = Some("zone_unfill_all".into());
    s.example = Some("zone.unfill_all".into());
    r.register(s, Box::new(|e: &mut Engine, _| reply(e.unfill_all())))?;

    let sel_unfill = r.selection();
    let mut s = CommandSpec::new("zone.unfill", "Unfill Selected Zones");
    s.description = "Remove copper fills from the selected zones while keeping their outlines, and mark them unfilled so automatic refill leaves them alone.".into();
    s.keywords = vec!["zone".into(), "unfill".into(), "shelve".into(), "selected".into()];
    s.menu = Some("Edit/Zone/Unfill selected".into());
    s.mcp_name = Some("zone_unfill".into());
    s.example = Some("zone.unfill".into());
    s.params = vec![
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional zone selectors or UUIDs (defaults to the current selection)."),
    ];
    r.register(
        s,
        Box::new(move |e: &mut Engine, p| {
            let selectors = match resolve_selectors(
                &sel_unfill,
                p.str("items").unwrap_or(""),
                "select at least one zone or pass zone selectors",
            ) {
                Ok(v) => v,
                Err(err) => return reply(Err(err)),
            };
            reply(e.unfill_zones(&selectors))
        }),
    )
}
