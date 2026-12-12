//! Circular array command: `array.polar` (T2.442, REQ_BRD_165, REQ_BRD_166).

use super::array::{non_neg_usize, parse_mode, parse_point_on_board};
use super::reply;
use super::transform::resolve_uuids;
use crate::context::{ContextSpec, SelectionState};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::array::{ArrayMode, MAX_ARRAY_CELLS};
use ticad_engine::array_polar::{polar_array, PolarArrayOptions};
use ticad_engine::command::Value;
use ticad_engine::EngineError;

pub fn register(r: &mut Registry) -> Result<(), String> {
    let sel = r.selection();
    let units = r.units();
    let mut s = CommandSpec::new("array.polar", "Create Circular Array");
    s.description = "Duplicate or arrange the selected objects around a centre point with a user-set angle step, count, and start angle.".into();
    s.keywords = vec![
        "array".into(),
        "circular".into(),
        "polar".into(),
        "duplicate".into(),
        "arrange".into(),
        "rotate".into(),
    ];
    s.menu = Some("Edit/Create Circular Array…".into());
    s.mcp_name = Some("array_polar".into());
    s.example = Some("array.polar 50,50 90 4 items=R1".into());
    s.context = Some(ContextSpec {
        selection: SelectionState::NonEmpty,
        ..Default::default()
    });
    s.acts_on_selection = true;
    s.params = vec![
        ParamSpec::required("centre", ParamType::Text)
            .doc("Centre point 'X,Y' in mm."),
        ParamSpec::required("step", ParamType::Angle)
            .unit("deg")
            .doc("Angle step in degrees between consecutive items."),
        ParamSpec::required("count", ParamType::Int)
            .doc("Number of items in the circular array (>= 1)."),
        ParamSpec::optional("start", ParamType::Angle, Value::Angle(0.0))
            .unit("deg")
            .doc("Starting angle in degrees (default 0)."),
        ParamSpec::optional("mode", ParamType::Text, Value::Text("duplicate".into()))
            .doc("Array mode: 'duplicate' (default) or 'arrange'."),
        ParamSpec::optional("rotate_items", ParamType::Bool, Value::Bool(true))
            .doc("Rotate each item with its angular position (default true)."),
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional space-separated object UUIDs or footprint references (defaults to the current selection)."),
    ];

    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let centre = parse_point_on_board(
                    e.board().ok(),
                    p.str("centre").unwrap_or(""),
                    units.get().unit,
                    "centre",
                )?;
                let step_deg = p
                    .num("step")
                    .ok_or_else(|| EngineError("missing step angle".into()))?;
                let count = non_neg_usize(p.int("count").unwrap_or(0), "count")?;
                if count > MAX_ARRAY_CELLS {
                    return Err(EngineError(format!(
                        "array count {count} exceeds maximum of {MAX_ARRAY_CELLS}"
                    )));
                }
                let start_deg = p.num("start").unwrap_or(0.0);
                let mode = parse_mode(p.str("mode").unwrap_or(""))?;
                let rotate_items = p.bool("rotate_items").unwrap_or(true);
                let uuids = resolve_uuids(e, &sel, p.str("items").unwrap_or(""))?;

                let opts = PolarArrayOptions {
                    centre,
                    step_deg,
                    count,
                    start_deg,
                    mode,
                    rotate_items,
                };
                let snap = e.snapshot()?;
                let ops = polar_array(&snap, &uuids, &opts)?;
                let n = ops.len();
                e.apply(ops)?;
                let verb = match mode {
                    ArrayMode::Duplicate => "duplicated",
                    ArrayMode::Arrange => "arranged",
                };
                Ok(format!("{verb} {n} object(s) in circular array of {count}"))
            })();
            reply(res)
        }),
    )?;
    Ok(())
}
