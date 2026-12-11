//! Bulk property edit command: `edit.set` (T2.432, REQ_UI_157, REQ_UI_158).

use super::reply;
use super::transform::resolve_uuids;
use crate::context::{ContextSpec, SelectionState};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::bulk_edit::bulk_set;
use ticad_engine::command::Value;

pub fn register(r: &mut Registry) -> Result<(), String> {
    let sel = r.selection();
    let units = r.units();
    let mut s = CommandSpec::new("edit.set", "Set Property on Selection");
    s.description = "Set a property across the selected objects using a literal value, a relative expression (+0.1mm, *2, value + 0.1 mm), or a find-and-replace pattern (s/old/new/).".into();
    s.keywords = vec![
        "set".into(),
        "property".into(),
        "bulk".into(),
        "replace".into(),
        "expression".into(),
    ];
    s.menu = Some("Edit/Set Property".into());
    s.mcp_name = Some("edit_set".into());
    s.example = Some("edit.set Value 100nF items=U1".into());
    s.context = Some(ContextSpec {
        selection: SelectionState::NonEmpty,
        ..Default::default()
    });
    s.acts_on_selection = true;
    s.params = vec![
        ParamSpec::required("name", ParamType::Text)
            .doc("Property name to set (e.g. Width, Reference, Value, Layer)."),
        ParamSpec::required("value", ParamType::Text).doc(
            "Literal value, relative expression (+0.1mm, *2, value + 0.1 mm), or text pattern (s/old/new/).",
        ),
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional space-separated object UUIDs or footprint references (defaults to the current selection)."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let uuids = resolve_uuids(e, &sel, p.str("items").unwrap_or(""))?;
                let name = p.str("name").unwrap_or("");
                let value = p.str("value").unwrap_or("");
                let snap = e.snapshot()?;
                let outcome = bulk_set(&snap, &uuids, name, value, units.get().unit)?;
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
