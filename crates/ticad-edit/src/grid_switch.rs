//! Grid presets and quick-switching commands (`grid.next`, `grid.prev`, `grid.fast1`,
//! `grid.fast2`) for REQ_BRD_067, REQ_UI_044, REQ_UI_045 (ARCH_UI_007).
//!
//! All four commands are bindable via the keymap and update `BoardPart::Grids` through a single
//! commit so one undo step restores the previous active grid and fast-grid assignments.

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::grid::GridList;

fn done(r: Result<(String, String), String>) -> Reply {
    match r {
        Ok((s, ind)) => Reply::text(s).with_indicator(ind),
        Err(s) => Reply::error(s),
    }
}

fn edit_grids(
    e: &mut Engine,
    f: impl FnOnce(&mut GridList) -> Result<(String, String), String>,
) -> Result<(String, String), String> {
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

fn cmd_step(forward: bool, e: &mut Engine) -> Result<(String, String), String> {
    edit_grids(e, |list| {
        let grid = if forward { list.next_grid() } else { list.prev_grid() }
            .ok_or_else(|| "board has no grids".to_string())?;
        Ok((
            format!("active grid set to '{}'", grid.name),
            format!("Grid: {}", grid.name),
        ))
    })
}

fn cmd_fast(slot: u8, e: &mut Engine, p: &Params) -> Result<(String, String), String> {
    let name = p.str("name").map(str::trim).filter(|s| !s.is_empty());
    edit_grids(e, |list| match name {
        Some(n) if n.eq_ignore_ascii_case("none") => {
            list.set_fast(slot, None)?;
            Ok((
                format!("cleared fast grid {slot}"),
                format!("Fast grid {slot}: Cleared"),
            ))
        }
        Some(n) => {
            list.set_fast(slot, Some(n))?;
            let grid = list.activate_fast(slot)?;
            Ok((
                format!("fast grid {slot} set and activated: '{}'", grid.name),
                format!("Grid: {}", grid.name),
            ))
        }
        None => {
            let grid = list.activate_fast(slot)?;
            Ok((
                format!("active grid set to '{}'", grid.name),
                format!("Grid: {}", grid.name),
            ))
        }
    })
}

/// Register `grid.next`, `grid.prev`, `grid.fast1`, and `grid.fast2`.
pub fn register(reg: &mut Registry) -> Result<(), String> {
    reg.register(
        spec(
            "grid.next",
            "Next grid",
            "Select the next grid in the board's grid list, wrapping around at the end.",
            vec![],
            "grid.next",
        ),
        Box::new(|e: &mut Engine, _| done(cmd_step(true, e))),
    )?;
    reg.register(
        spec(
            "grid.prev",
            "Previous grid",
            "Select the previous grid in the board's grid list, wrapping around at the start.",
            vec![],
            "grid.prev",
        ),
        Box::new(|e: &mut Engine, _| done(cmd_step(false, e))),
    )?;
    for (slot, id, title, desc) in [
        (
            1u8,
            "grid.fast1",
            "Fast grid 1",
            "Switch to user-chosen fast grid 1, or assign a named grid to fast grid 1.",
        ),
        (
            2u8,
            "grid.fast2",
            "Fast grid 2",
            "Switch to user-chosen fast grid 2, or assign a named grid to fast grid 2.",
        ),
    ] {
        reg.register(
            spec(
                id,
                title,
                desc,
                vec![ParamSpec::optional_keep("name", ParamType::Text).doc(
                    "Grid name to assign to this fast grid (or 'none' to clear); omit to switch to it.",
                )],
                id,
            ),
            Box::new(move |e: &mut Engine, p: &Params| done(cmd_fast(slot, e, p))),
        )?;
    }
    Ok(())
}
