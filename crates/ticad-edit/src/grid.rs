//! Grid model re-exports and the `grid.*` board design-setting commands (REQ_UI_043,
//! REQ_BRD_068). Every command replaces `BoardPart::Grids` through a commit so one undo step
//! restores the previous grid list and active grid.

pub use ticad_model::grid::{Grid, GridKind, GridList};

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_engine::command::{Params, Value};
use ticad_engine::{Engine, Reply};
use ticad_model::units::Point;

fn done(r: Result<String, String>) -> Reply {
    match r {
        Ok(s) => Reply::text(s),
        Err(s) => Reply::error(s),
    }
}

fn edit_grids(e: &mut Engine, f: impl FnOnce(&mut GridList) -> Result<String, String>) -> Result<String, String> {
    let current = e.board().map_err(|x| x.0)?.grids.clone();
    let mut next = current.clone();
    let msg = f(&mut next)?;
    if next == current {
        return Ok(msg);
    }
    e.apply(vec![Op::SetBoardPart(BoardPart::Grids(next))]).map_err(|x| x.0)?;
    Ok(msg)
}

fn spec(id: &str, title: &str, description: &str, params: Vec<ParamSpec>, example: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.menu = Some("Setup/Grids".into());
    s.keywords = id.split(['.', '_']).chain(title.split_whitespace()).map(|k| k.to_lowercase()).collect();
    s.params = params;
    s.example = Some(example.into());
    s
}

fn cmd_add(e: &mut Engine, p: &Params) -> Result<String, String> {
    let name = p.str("name").unwrap_or_default().to_string();
    let x = p.length("x").ok_or_else(|| "missing X spacing".to_string())?;
    let y = p.length("y").unwrap_or(x);
    let ox = p.length("origin_x").unwrap_or(0);
    let oy = p.length("origin_y").unwrap_or(0);
    let kind = GridKind::parse(p.str("kind").unwrap_or("cartesian"))?;
    edit_grids(e, |list| {
        list.add(Grid { name: name.clone(), spacing_x: x, spacing_y: y, origin: Point::new(ox, oy), kind })?;
        Ok(format!("added grid '{name}'"))
    })
}

fn cmd_edit(e: &mut Engine, p: &Params) -> Result<String, String> {
    let name = p.str("name").unwrap_or_default();
    let new_name = p.str("new_name").map(str::to_string);
    let x = p.length("x");
    let y = p.length("y");
    let ox = p.length("origin_x");
    let oy = p.length("origin_y");
    let kind = p.str("kind").map(GridKind::parse).transpose()?;
    edit_grids(e, |list| {
        list.edit(name, new_name, x, y, ox, oy, kind)?;
        Ok(format!("updated grid '{name}'"))
    })
}

fn cmd_remove(e: &mut Engine, p: &Params) -> Result<String, String> {
    let name = p.str("name").unwrap_or_default();
    edit_grids(e, |list| {
        list.remove(name)?;
        Ok(format!("removed grid '{name}'"))
    })
}

fn cmd_move(e: &mut Engine, p: &Params) -> Result<String, String> {
    let name = p.str("name").unwrap_or_default();
    let to = p.int("to").ok_or_else(|| "missing target index".to_string())?;
    let to_idx = usize::try_from(to).map_err(|_| format!("target index {to} must be non-negative"))?;
    edit_grids(e, |list| {
        list.move_to(name, to_idx)?;
        Ok(format!("moved grid '{name}' to index {to_idx}"))
    })
}

fn cmd_set(e: &mut Engine, p: &Params) -> Result<String, String> {
    let name = p.str("name").unwrap_or_default();
    edit_grids(e, |list| {
        list.set_active(name)?;
        Ok(format!("active grid set to '{name}'"))
    })
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    reg.register(
        spec(
            "grid.add",
            "Add grid",
            "Add a named grid with X and Y spacing, origin and kind to the board's grid list.",
            vec![
                ParamSpec::required("name", ParamType::Text).doc("Unique grid name."),
                ParamSpec::required("x", ParamType::Length).unit("mm").doc("X grid spacing."),
                ParamSpec::optional_keep("y", ParamType::Length).unit("mm").doc("Y grid spacing (defaults to X spacing)."),
                ParamSpec::optional("origin_x", ParamType::Length, Value::Length(0)).unit("mm").doc("Grid origin X."),
                ParamSpec::optional("origin_y", ParamType::Length, Value::Length(0)).unit("mm").doc("Grid origin Y."),
                ParamSpec::optional("kind", ParamType::Text, Value::Text("cartesian".into())).doc("Grid kind: cartesian or polar."),
            ],
            "grid.add fine 0.1 0.2",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(cmd_add(e, p))),
    )?;
    reg.register(
        spec(
            "grid.edit",
            "Edit grid",
            "Edit the name, spacing, origin or kind of an existing grid in the board's grid list.",
            vec![
                ParamSpec::required("name", ParamType::Text).doc("Name of the grid to edit."),
                ParamSpec::optional_keep("new_name", ParamType::Text).doc("New unique grid name."),
                ParamSpec::optional_keep("x", ParamType::Length).unit("mm").doc("New X grid spacing."),
                ParamSpec::optional_keep("y", ParamType::Length).unit("mm").doc("New Y grid spacing."),
                ParamSpec::optional_keep("origin_x", ParamType::Length).unit("mm").doc("New grid origin X."),
                ParamSpec::optional_keep("origin_y", ParamType::Length).unit("mm").doc("New grid origin Y."),
                ParamSpec::optional_keep("kind", ParamType::Text).doc("New grid kind: cartesian or polar."),
            ],
            "grid.edit fine x=0.25",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(cmd_edit(e, p))),
    )?;
    reg.register(
        spec(
            "grid.remove",
            "Remove grid",
            "Remove a named grid from the board's grid list.",
            vec![ParamSpec::required("name", ParamType::Text).doc("Name of the grid to remove.")],
            "grid.remove fine",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(cmd_remove(e, p))),
    )?;
    reg.register(
        spec(
            "grid.move",
            "Move grid",
            "Reorder a named grid to a 0-based position in the board's grid list.",
            vec![
                ParamSpec::required("name", ParamType::Text).doc("Name of the grid to move."),
                ParamSpec::required("to", ParamType::Int).doc("Target 0-based index in the grid list."),
            ],
            "grid.move fine 0",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(cmd_move(e, p))),
    )?;
    reg.register(
        spec(
            "grid.set",
            "Set active grid",
            "Select a named grid from the board's grid list as the active grid.",
            vec![ParamSpec::required("name", ParamType::Text).doc("Name of the grid to activate.")],
            "grid.set fine",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(cmd_set(e, p))),
    )?;
    Ok(())
}
