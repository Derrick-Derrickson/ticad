//! Global edit command: `edit.global` (T2.433, REQ_UI_159, REQ_UI_160, REQ_RTE_088).

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::global_edit::{global_edit, GlobalKind, GlobalScope};

pub fn register(r: &mut Registry) -> Result<(), String> {
    let sel = r.selection();
    let units = r.units();
    let mut s = CommandSpec::new("edit.global", "Global edit by scope");
    s.description = "Edit a property on all tracks, vias, text items, or graphics matching a scope filter (net, netclass, layer, selection, or all), supporting literal values, expressions, patterns, and 'rule'.".into();
    s.keywords = vec![
        "global".into(),
        "tracks".into(),
        "vias".into(),
        "text".into(),
        "graphics".into(),
    ];
    s.menu = Some("Edit/Global Edit".into());
    s.mcp_name = Some("edit_global".into());
    s.example = Some("edit.global tracks \"layer=F.Cu\" Width 0.3mm".into());
    s.params = vec![
        ParamSpec::required("kind", ParamType::Text)
            .doc("Item kind to edit: tracks, vias, text, or graphics."),
        ParamSpec::required("scope", ParamType::Text)
            .doc("Scope filter (all, selection, net=NAME, netclass=NAME, layer=NAME, combined with spaces or 'and')."),
        ParamSpec::required("name", ParamType::Text)
            .doc("Property name to set (e.g. Width, Diameter, Drill, Layer, Thickness, Text)."),
        ParamSpec::required("value", ParamType::Text)
            .doc("Target value, expression, pattern, or 'rule' for the net class or rule value."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let kind = GlobalKind::parse(p.str("kind").unwrap_or(""))?;
                let scope = GlobalScope::parse(p.str("scope").unwrap_or(""))?;
                let name = p.str("name").unwrap_or("");
                let value = p.str("value").unwrap_or("");
                let selection = sel.items();
                let snap = e.snapshot()?;
                let outcome = global_edit(
                    &snap,
                    kind,
                    &scope,
                    &selection,
                    name,
                    value,
                    units.get().unit,
                )?;
                if !outcome.ops.is_empty() {
                    e.apply(outcome.ops.clone())?;
                }
                Ok(outcome.summary())
            })();
            reply(res)
        }),
    )?;
    Ok(())
}
