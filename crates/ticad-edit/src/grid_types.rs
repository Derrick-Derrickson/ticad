//! Per-object-type grid overrides and override switch (REQ_BRD_069, REQ_UI_046, REQ_UI_047).
//!
//! Tools pass a [`SnapContext`] explicitly rather than guessing from the current selection.
//! `grid.override` and `grid.overrides` replace `BoardPart::Grids` in a single commit so one
//! undo step restores the previous override map and enable switch.

pub use ticad_model::grid::{Grid, GridList, GridObjectType};

use crate::params::{ParamSpec, ParamType};
use crate::registry::{CommandSpec, Registry};
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::units::Point;

/// Snap context passed by the active tool to select a per-object-type grid override (ARCH_UI_007).
///
/// The context comes explicitly from the tool rather than guessing from the current selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SnapContext {
    pub object_type: Option<GridObjectType>,
}

impl SnapContext {
    /// Context with no object-type override (uses the active board grid).
    pub const fn none() -> Self {
        Self { object_type: None }
    }

    /// Context for a specific object category.
    pub const fn for_type(object_type: GridObjectType) -> Self {
        Self { object_type: Some(object_type) }
    }

    pub const fn components() -> Self {
        Self::for_type(GridObjectType::Components)
    }

    pub const fn routing() -> Self {
        Self::for_type(GridObjectType::Routing)
    }

    pub const fn vias() -> Self {
        Self::for_type(GridObjectType::Vias)
    }

    pub const fn text() -> Self {
        Self::for_type(GridObjectType::Text)
    }

    pub const fn graphics() -> Self {
        Self::for_type(GridObjectType::Graphics)
    }
}

/// Choose the effective grid for `context`: the per-object-type override when overrides are
/// enabled and one is configured for `context.object_type`, otherwise the board's active grid.
pub fn effective_grid(grids: &GridList, context: SnapContext) -> Option<&Grid> {
    if let Some(ty) = context.object_type
        && let Some(grid) = grids.override_grid(ty)
    {
        return Some(grid);
    }
    grids.active_grid()
}

/// Snap `point` to the effective grid selected by `context`.
pub fn snap_point(grids: &GridList, point: Point, context: SnapContext) -> Point {
    effective_grid(grids, context).map_or(point, |g| crate::grid_polar::snap_any_grid(g, point))
}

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

fn parse_override_state(s: &str, current: bool) -> Result<bool, String> {
    match s.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "enable" | "enabled" => Ok(true),
        "off" | "false" | "disable" | "disabled" => Ok(false),
        "toggle" => Ok(!current),
        _ => Err(format!("unknown override state '{s}' (expected on or off)")),
    }
}

fn cmd_override(e: &mut Engine, p: &Params) -> Result<String, String> {
    let ty_str = p.str("object_type").unwrap_or_default();
    let ty = GridObjectType::parse(ty_str)?;
    let grid = p.str("grid").unwrap_or_default().trim();
    if grid.is_empty() {
        return Err("missing grid name (or 'none')".into());
    }
    edit_grids(e, |list| {
        if grid.eq_ignore_ascii_case("none") {
            list.set_override(ty, None)?;
            Ok(format!("cleared grid override for {}", ty.as_str()))
        } else {
            list.set_override(ty, Some(grid))?;
            Ok(format!("set grid override for {} to '{grid}'", ty.as_str()))
        }
    })
}

fn cmd_overrides(e: &mut Engine, p: &Params) -> Result<String, String> {
    let state_str = p.str("state").unwrap_or_default();
    edit_grids(e, |list| {
        let next = parse_override_state(state_str, list.overrides_enabled)?;
        list.set_overrides_enabled(next);
        Ok(format!("grid overrides {}", if next { "on" } else { "off" }))
    })
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    reg.register(
        spec(
            "grid.override",
            "Set grid override",
            "Assign a named grid override to an object type, or 'none' to clear it.",
            vec![
                ParamSpec::required("object_type", ParamType::Text)
                    .doc("Object type: components, routing (connected copper), vias, text, or graphics."),
                ParamSpec::required("grid", ParamType::Text)
                    .doc("Named grid from the board's grid list, or 'none' to clear the override."),
            ],
            "grid.override routing fine",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(cmd_override(e, p))),
    )?;
    reg.register(
        spec(
            "grid.overrides",
            "Toggle grid overrides",
            "Enable or disable all per-object-type grid overrides at once.",
            vec![ParamSpec::required("state", ParamType::Text).doc("Override switch: on or off.")],
            "grid.overrides off",
        ),
        Box::new(|e: &mut Engine, p: &Params| done(cmd_overrides(e, p))),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_object_types_and_states() {
        assert_eq!(GridObjectType::parse("components").unwrap(), GridObjectType::Components);
        assert_eq!(GridObjectType::parse("routing").unwrap(), GridObjectType::Routing);
        assert_eq!(GridObjectType::parse("connected_copper").unwrap(), GridObjectType::Routing);
        assert_eq!(GridObjectType::parse("vias").unwrap(), GridObjectType::Vias);
        assert_eq!(GridObjectType::parse("text").unwrap(), GridObjectType::Text);
        assert_eq!(GridObjectType::parse("graphics").unwrap(), GridObjectType::Graphics);
        assert!(GridObjectType::parse("unknown").is_err());

        assert!(parse_override_state("on", false).unwrap());
        assert!(!parse_override_state("off", true).unwrap());
        assert!(!parse_override_state("toggle", true).unwrap());
        assert!(parse_override_state("toggle", false).unwrap());
        assert!(parse_override_state("maybe", true).is_err());
    }
}
