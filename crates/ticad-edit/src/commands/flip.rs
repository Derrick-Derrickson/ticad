//! Flip and component swap commands: `edit.flip` and `component.swap`
//! (T2.439, REQ_BRD_093, REQ_BRD_094).

use super::reply;
use super::transform::resolve_uuids;
use crate::context::{ContextSpec, SelectionState};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::flip::{flip_items, parse_flip_axis, swap_components};

pub fn register(r: &mut Registry) -> Result<(), String> {
    let ctx = ContextSpec {
        selection: SelectionState::NonEmpty,
        ..Default::default()
    };

    let sel_flip = r.selection();
    let mut s = CommandSpec::new("edit.flip", "Flip Selection to Opposite Side");
    s.description = "Flip the selected components and free items to the opposite board side, mirroring geometry about the chosen axis and swapping paired layers.".into();
    s.keywords = vec![
        "flip".into(),
        "mirror".into(),
        "side".into(),
        "bottom".into(),
        "top".into(),
    ];
    s.menu = Some("Edit/Flip".into());
    s.mcp_name = Some("edit_flip".into());
    s.example = Some("edit.flip axis=x items=U1".into());
    s.context = Some(ctx.clone());
    s.acts_on_selection = true;
    s.params = vec![
        ParamSpec::optional("axis", ParamType::Text, Value::Text("x".into()))
            .doc("Flip axis: 'x' (mirror about X / top-bottom, default) or 'y' (mirror about Y / left-right)."),
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional space-separated object UUIDs or footprint references (defaults to the current selection)."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let uuids = resolve_uuids(e, &sel_flip, p.str("items").unwrap_or(""))?;
                let axis = parse_flip_axis(p.str("axis").unwrap_or("x"))?;
                let snap = e.snapshot()?;
                let ops = flip_items(&snap, &uuids, axis)?;
                let n = ops.len();
                e.apply(ops)?;
                Ok(format!("flipped {n} object(s)"))
            })();
            reply(res)
        }),
    )?;

    let sel_swap = r.selection();
    let mut s = CommandSpec::new("component.swap", "Swap Two Components");
    s.description = "Exchange the positions, orientations, and board sides of two selected components.".into();
    s.keywords = vec![
        "swap".into(),
        "exchange".into(),
        "component".into(),
        "footprint".into(),
    ];
    s.menu = Some("Edit/Component/Swap".into());
    s.mcp_name = Some("component_swap".into());
    s.example = Some("component.swap U1 U3".into());
    s.context = Some(ContextSpec {
        selection_kinds: vec!["footprint".into()],
        ..ctx
    });
    s.acts_on_selection = true;
    s.params = vec![
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional two footprint references or UUIDs (defaults to the current selection)."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let uuids = resolve_uuids(e, &sel_swap, p.str("items").unwrap_or(""))?;
                let snap = e.snapshot()?;
                let ops = swap_components(&snap, &uuids)?;
                e.apply(ops)?;
                Ok("swapped 2 components".into())
            })();
            reply(res)
        }),
    )?;

    Ok(())
}
