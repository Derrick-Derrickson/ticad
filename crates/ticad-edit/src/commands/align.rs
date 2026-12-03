//! Align, distribute, and move-to-grid commands:
//! `align.left`, `align.right`, `align.top`, `align.bottom`, `align.centre_x`, `align.centre_y`,
//! `distribute.horizontal`, `distribute.vertical`, and `align.to_grid`
//! (T2.440, REQ_BRD_095, REQ_BRD_096, REQ_BRD_097, REQ_BRD_101).

use super::object::{resolve, Target};
use super::reply;
use super::transform::resolve_uuids;
use crate::context::{ContextSpec, SelectionState};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::align::{
    align_items, align_to_grid, distribute_items, parse_distribute_mode, AlignEdge,
    DistributeAxis,
};
use ticad_engine::command::Value;
use ticad_engine::{Engine, EngineError};

fn resolve_anchor(e: &Engine, raw: &str) -> Result<Option<String>, EngineError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let b = e.board()?;
    match resolve(b, trimmed).map_err(EngineError)? {
        Target::Object(r) => Ok(Some(r.uuid)),
        _ => Err(EngineError(format!("'{trimmed}' is not a board object"))),
    }
}

fn register_align_edge(
    r: &mut Registry,
    id: &str,
    title: &str,
    description: &str,
    menu: &str,
    mcp_name: &str,
    edge: AlignEdge,
) -> Result<(), String> {
    let sel = r.selection();
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.keywords = vec![
        "align".into(),
        "placement".into(),
        "component".into(),
        "courtyard".into(),
    ];
    s.menu = Some(menu.into());
    s.mcp_name = Some(mcp_name.into());
    s.example = Some(format!("{id} items=U1,R3"));
    s.context = Some(ContextSpec {
        selection: SelectionState::NonEmpty,
        ..Default::default()
    });
    s.acts_on_selection = true;
    s.params = vec![
        ParamSpec::optional("anchor", ParamType::Text, Value::Text(String::new()))
            .doc("Optional anchor object UUID or footprint reference to align to (defaults to the selection extreme)."),
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional space-separated object UUIDs or footprint references (defaults to the current selection)."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let uuids = resolve_uuids(e, &sel, p.str("items").unwrap_or(""))?;
                let anchor = resolve_anchor(e, p.str("anchor").unwrap_or(""))?;
                let snap = e.snapshot()?;
                let outcome = align_items(&snap, &uuids, edge, anchor.as_deref())?;
                if !outcome.ops.is_empty() {
                    e.apply(outcome.ops)?;
                }
                Ok(format!(
                    "aligned {} object(s) (extents: {})",
                    outcome.moved,
                    outcome.extent_kind.describe()
                ))
            })();
            reply(res)
        }),
    )
}

fn register_distribute_axis(
    r: &mut Registry,
    id: &str,
    title: &str,
    description: &str,
    menu: &str,
    mcp_name: &str,
    axis: DistributeAxis,
) -> Result<(), String> {
    let sel = r.selection();
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.keywords = vec![
        "distribute".into(),
        "space".into(),
        "spacing".into(),
        "placement".into(),
        "component".into(),
    ];
    s.menu = Some(menu.into());
    s.mcp_name = Some(mcp_name.into());
    s.example = Some(format!("{id} mode=centres items=U1,R3,C9"));
    s.context = Some(ContextSpec {
        selection: SelectionState::NonEmpty,
        ..Default::default()
    });
    s.acts_on_selection = true;
    s.params = vec![
        ParamSpec::optional("mode", ParamType::Text, Value::Text("centres".into()))
            .doc("Distribution mode: 'centres' (equal centre spacing, default) or 'gaps' (equal edge-to-edge gaps)."),
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional space-separated object UUIDs or footprint references (at least 3; defaults to the current selection)."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let uuids = resolve_uuids(e, &sel, p.str("items").unwrap_or(""))?;
                let mode = parse_distribute_mode(p.str("mode").unwrap_or("centres"))?;
                let snap = e.snapshot()?;
                let outcome = distribute_items(&snap, &uuids, axis, mode)?;
                if !outcome.ops.is_empty() {
                    e.apply(outcome.ops)?;
                }
                Ok(format!(
                    "distributed {} object(s) (extents: {})",
                    outcome.moved,
                    outcome.extent_kind.describe()
                ))
            })();
            reply(res)
        }),
    )
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    register_align_edge(
        r,
        "align.left",
        "Align left",
        "Align selected objects to their leftmost extent or to an anchor object's left edge (using courtyard where present).",
        "Edit/Align/Align Left",
        "align_left",
        AlignEdge::Left,
    )?;
    register_align_edge(
        r,
        "align.right",
        "Align right",
        "Align selected objects to their rightmost extent or to an anchor object's right edge (using courtyard where present).",
        "Edit/Align/Align Right",
        "align_right",
        AlignEdge::Right,
    )?;
    register_align_edge(
        r,
        "align.top",
        "Align top",
        "Align selected objects to their topmost extent or to an anchor object's top edge (using courtyard where present).",
        "Edit/Align/Align Top",
        "align_top",
        AlignEdge::Top,
    )?;
    register_align_edge(
        r,
        "align.bottom",
        "Align bottom",
        "Align selected objects to their bottommost extent or to an anchor object's bottom edge (using courtyard where present).",
        "Edit/Align/Align Bottom",
        "align_bottom",
        AlignEdge::Bottom,
    )?;
    register_align_edge(
        r,
        "align.centre_x",
        "Align centres horizontally",
        "Align selected objects on a vertical line through their horizontal centre or an anchor object's horizontal centre (using courtyard where present).",
        "Edit/Align/Align Centre X",
        "align_centre_x",
        AlignEdge::CentreX,
    )?;
    register_align_edge(
        r,
        "align.centre_y",
        "Align centres vertically",
        "Align selected objects on a horizontal line through their vertical centre or an anchor object's vertical centre (using courtyard where present).",
        "Edit/Align/Align Centre Y",
        "align_centre_y",
        AlignEdge::CentreY,
    )?;

    register_distribute_axis(
        r,
        "distribute.horizontal",
        "Distribute horizontally",
        "Distribute three or more selected objects horizontally with equal centre spacing or equal gaps, leaving the end objects unmoved (using courtyard where present).",
        "Edit/Align/Distribute Horizontally",
        "distribute_horizontal",
        DistributeAxis::Horizontal,
    )?;
    register_distribute_axis(
        r,
        "distribute.vertical",
        "Distribute vertically",
        "Distribute three or more selected objects vertically with equal centre spacing or equal gaps, leaving the end objects unmoved (using courtyard where present).",
        "Edit/Align/Distribute Vertically",
        "distribute_vertical",
        DistributeAxis::Vertical,
    )?;

    let sel_grid = r.selection();
    let mut s = CommandSpec::new("align.to_grid", "Move to placement grid");
    s.description = "Snap the origins of all selected components onto the nearest point of the placement grid in one commit.".into();
    s.keywords = vec![
        "align".into(),
        "grid".into(),
        "snap".into(),
        "placement".into(),
        "origin".into(),
    ];
    s.menu = Some("Edit/Align/Move to Grid".into());
    s.mcp_name = Some("align_to_grid".into());
    s.example = Some("align.to_grid items=U1,R3".into());
    s.context = Some(ContextSpec {
        selection: SelectionState::NonEmpty,
        ..Default::default()
    });
    s.acts_on_selection = true;
    s.params = vec![
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional space-separated object UUIDs or footprint references (defaults to the current selection)."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let uuids = resolve_uuids(e, &sel_grid, p.str("items").unwrap_or(""))?;
                let snap = e.snapshot()?;
                let ops = align_to_grid(&snap, &uuids)?;
                let n = ops.len();
                if !ops.is_empty() {
                    e.apply(ops)?;
                }
                Ok(format!("snapped {n} object(s) to placement grid"))
            })();
            reply(res)
        }),
    )?;

    Ok(())
}
