//! Batch route optimisation command: `route.optimise` (T2.483, REQ_RTE_085).

use crate::context::{ContextSpec, SelectionState};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::{OptimiserEffort, Reply};

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("route.optimise", "Optimise routes");
    s.description = "Re-optimise selected routes (or all unlocked routes when no items are given) by shortening lines, removing redundant corners, collinear joints and unnecessary vias, and smoothing around obstacles without changing connectivity.".into();
    s.keywords = vec!["route".into(), "optimise".into(), "optimize".into(), "gloss".into(), "smooth".into()];
    s.menu = Some("Route/Optimise routes".into());
    s.aliases = vec!["opt".into(), "route_optimise".into()];
    s.tl_short = Some("opt".into());
    s.mcp_name = Some("route_optimise".into());
    s.long = true;
    s.example = Some("route.optimise effort=medium".into());
    s.context = Some(ContextSpec {
        selection: SelectionState::Any,
        ..Default::default()
    });
    s.params = vec![
        ParamSpec::optional("effort", ParamType::Text, Value::Text("medium".into()))
            .doc("Optimisation effort: \"low\", \"medium\" (default), or \"high\"."),
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional space- or comma-separated track UUIDs or net names (default: all unlocked routes)."),
    ];

    let sel = r.selection();
    r.register(
        s,
        Box::new(move |e, p| {
            let raw_effort = p.str("effort").unwrap_or("medium").trim();
            let effort = match OptimiserEffort::parse(raw_effort) {
                Ok(OptimiserEffort::Off) => {
                    return Reply::error("effort must be low, medium, or high");
                }
                Ok(eff) => eff,
                Err(msg) => return Reply::error(msg),
            };
            let items = p.str("items").map(str::trim).filter(|s| !s.is_empty());
            let sel_items = if items.is_none() { sel.items() } else { Vec::new() };
            e.route_optimise_reply(items, &sel_items, effort)
        }),
    )?;

    Ok(())
}
