//! Outline corner commands: `outline.fillet`, `outline.chamfer`, `outline.dogbone` (T2.428).

use std::collections::HashSet;

use ticad_core::ops::ItemRef;
use ticad_core::{new_uuid, Op};
use ticad_engine::command::Value;
use ticad_engine::{Engine, EngineError};
use ticad_geom::corner::{apply_corner_op, CornerOp};
use ticad_model::layer::LayerId;
use ticad_model::{Item, ItemKind, Nm};

use super::reply;
use crate::selection::SelectionHandle;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};

fn resolve_target_uuids(
    e: &Engine,
    selection: &SelectionHandle,
    raw_items: &str,
) -> Result<Option<HashSet<String>>, EngineError> {
    let board = e.board()?;
    let edge_uuids: HashSet<&str> = board
        .graphics
        .iter()
        .filter(|g| g.layer == LayerId::EDGE_CUTS)
        .map(|g| g.uuid.as_str())
        .collect();

    let tokens: Vec<&str> = raw_items
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .collect();

    if !tokens.is_empty() {
        let mut set = HashSet::with_capacity(tokens.len());
        for tok in tokens {
            if !edge_uuids.contains(tok) {
                return Err(EngineError(format!("'{tok}' is not an Edge.Cuts graphic UUID")));
            }
            set.insert(tok.to_owned());
        }
        return Ok(Some(set));
    }

    let sel = selection.items();
    if !sel.is_empty() {
        let set: HashSet<String> = sel
            .into_iter()
            .filter(|u| edge_uuids.contains(u.as_str()))
            .collect();
        if set.is_empty() {
            return Err(EngineError("no Edge.Cuts outline graphics in selection".into()));
        }
        return Ok(Some(set));
    }

    Ok(None)
}

fn run_corner_op(
    e: &mut Engine,
    selection: &SelectionHandle,
    raw_items: &str,
    op: CornerOp,
) -> Result<String, EngineError> {
    let valid = match op {
        CornerOp::Fillet { radius } => radius > 0,
        CornerOp::Chamfer { distance } => distance > 0,
        CornerOp::Dogbone { tool_diameter } => tool_diameter > 0,
    };
    if !valid {
        return Err(EngineError("corner dimension must be positive".into()));
    }

    let selected = resolve_target_uuids(e, selection, raw_items)?;
    let plan = {
        let board = e.board()?;
        apply_corner_op(board.graphics.iter(), selected.as_ref(), op)
    };

    if !plan.removed_uuids.is_empty() || !plan.added_graphics.is_empty() {
        let mut ops: Vec<Op> = plan
            .removed_uuids
            .iter()
            .map(|u| Op::Remove(ItemRef::new(ItemKind::Graphic, u.clone())))
            .collect();
        for mut g in plan.added_graphics {
            g.uuid = new_uuid();
            ops.push(Op::Add(Item::Graphic(g)));
        }
        e.apply(ops)?;
    }

    let verb = match op {
        CornerOp::Fillet { .. } => "filleted",
        CornerOp::Chamfer { .. } => "chamfered",
        CornerOp::Dogbone { .. } => "dog-boned",
    };
    let r = plan.report;
    if r.skipped_short > 0 {
        Ok(format!(
            "{verb} {} corner(s), skipped {} (too short)",
            r.applied, r.skipped_short
        ))
    } else {
        Ok(format!("{verb} {} corner(s)", r.applied))
    }
}

fn items_param() -> ParamSpec {
    ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
        .rest()
        .doc("Optional Edge.Cuts graphic UUIDs (defaults to selection, or all outlines if nothing is selected).")
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let sel_fillet = r.selection();
    let mut s = CommandSpec::new("outline.fillet", "Fillet Outline Corners");
    s.description = "Fillet selected board outline corners with a tangent arc of the given radius.".into();
    s.keywords = vec!["outline".into(), "fillet".into(), "corner".into(), "arc".into(), "round".into()];
    s.menu = Some("Edit/Outline/Fillet corners".into());
    s.mcp_name = Some("outline_fillet".into());
    s.example = Some("outline.fillet 1mm".into());
    s.params = vec![
        ParamSpec::required("radius", ParamType::Length).unit("mm").doc("Fillet radius in mm."),
        items_param(),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let radius: Nm = p.length("radius").unwrap_or(0);
            let items = p.str("items").unwrap_or("");
            reply(run_corner_op(e, &sel_fillet, items, CornerOp::Fillet { radius }))
        }),
    )?;

    let sel_chamfer = r.selection();
    let mut s = CommandSpec::new("outline.chamfer", "Chamfer Outline Corners");
    s.description = "Chamfer selected board outline corners by trimming both edges by the given distance.".into();
    s.keywords = vec!["outline".into(), "chamfer".into(), "corner".into(), "bevel".into()];
    s.menu = Some("Edit/Outline/Chamfer corners".into());
    s.mcp_name = Some("outline_chamfer".into());
    s.example = Some("outline.chamfer 1mm".into());
    s.params = vec![
        ParamSpec::required("distance", ParamType::Length).unit("mm").doc("Chamfer setback distance in mm."),
        items_param(),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let distance: Nm = p.length("distance").unwrap_or(0);
            let items = p.str("items").unwrap_or("");
            reply(run_corner_op(e, &sel_chamfer, items, CornerOp::Chamfer { distance }))
        }),
    )?;

    let sel_dogbone = r.selection();
    let mut s = CommandSpec::new("outline.dogbone", "Dog-Bone Outline Corners");
    s.description = "Add dog-bone relief arcs of the given tool diameter to internal corners of routed slots and cut-outs.".into();
    s.keywords = vec!["outline".into(), "dogbone".into(), "slot".into(), "relief".into(), "corner".into()];
    s.menu = Some("Edit/Outline/Dog-bone corners".into());
    s.mcp_name = Some("outline_dogbone".into());
    s.example = Some("outline.dogbone 1mm".into());
    s.params = vec![
        ParamSpec::required("tool_diameter", ParamType::Length)
            .unit("mm")
            .doc("Router tool diameter in mm."),
        items_param(),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let tool_diameter: Nm = p.length("tool_diameter").unwrap_or(0);
            let items = p.str("items").unwrap_or("");
            reply(run_corner_op(e, &sel_dogbone, items, CornerOp::Dogbone { tool_diameter }))
        }),
    )?;

    Ok(())
}
