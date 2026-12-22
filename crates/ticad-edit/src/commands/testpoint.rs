//! Test point commands: `place.test_point` and `place.flag_test_point` (T3.031, REQ_BRD_217,
//! REQ_BRD_218).

use super::array::parse_point_on_board;
use super::object::{resolve, Target};
use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::mech::testpoint::{place_test_point, testpoint_set, TestPointForm, TestPointOptions};
use ticad_engine::EngineError;
use ticad_model::units::fmt_mm;

pub fn register(r: &mut Registry) -> Result<(), String> {
    let units = r.units();
    let mut s = CommandSpec::new("place.test_point", "Place Test Point");
    s.description = "Place a test point on a net as a board-only single-pad footprint or as a via.".into();
    s.keywords = vec!["test".into(), "point".into(), "testpoint".into(), "probe".into(), "place".into()];
    s.menu = Some("Place/Test Point…".into());
    s.mcp_name = Some("place_test_point".into());
    s.example = Some("place.test_point GND pad 120,100".into());
    s.params = vec![
        ParamSpec::required("net", ParamType::Text).doc("Net name."),
        ParamSpec::required("kind", ParamType::Text).doc("What to add: 'pad' or 'via'."),
        ParamSpec::required("at", ParamType::Text).doc("Position 'X,Y' in mm."),
        ParamSpec::optional("layer", ParamType::Text, Value::Text("F.Cu".into()))
            .doc("Probed side: F.Cu or B.Cu."),
        ParamSpec::optional_keep("size", ParamType::Length)
            .unit("mm")
            .doc("Pad diameter (default 1 mm); not for a via, which takes its size from the rules."),
    ];
    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let default_unit = units.get().unit;
                let snap = e.snapshot()?;
                let net_name = p.str("net").unwrap_or("").trim();
                let net = snap
                    .board
                    .net(net_name)
                    .filter(|n| !n.is_none())
                    .ok_or_else(|| EngineError(format!("no net '{net_name}'")))?;
                let form = match p.str("kind").unwrap_or("").trim() {
                    "pad" => TestPointForm::Pad,
                    "via" => TestPointForm::Via,
                    other => return Err(EngineError(format!("kind must be 'pad' or 'via', not '{other}'"))),
                };
                let pos = parse_point_on_board(Some(&snap.board), p.str("at").unwrap_or(""), default_unit, "at")?;
                let layer = p.str("layer").unwrap_or("F.Cu").trim();
                let side = snap
                    .board
                    .layer_by_name(layer)
                    .ok_or_else(|| EngineError(format!("unknown layer '{layer}'")))?;
                let opts = TestPointOptions { net, form, pos, side, size: p.length("size") };
                let placed = place_test_point(&snap, &opts)?;
                let what = placed.reference.unwrap_or_else(|| "via".into());
                e.apply(placed.ops)?;
                Ok(format!(
                    "placed test point {what} at ({}, {}) on net {net_name}",
                    fmt_mm(pos.x),
                    fmt_mm(pos.y)
                ))
            })();
            reply(res)
        }),
    )?;

    let mut s = CommandSpec::new("place.flag_test_point", "Flag as Test Point");
    s.description = "Flag an existing pad or via as a test point, or remove the flag.".into();
    s.keywords = vec!["test".into(), "point".into(), "testpoint".into(), "probe".into(), "pad".into()];
    s.menu = Some("Place/Flag as Test Point…".into());
    s.mcp_name = Some("place_flag_test_point".into());
    s.example = Some("place.flag_test_point U1.1".into());
    s.params = vec![
        ParamSpec::required("target", ParamType::Text).doc("Pad as REF.PAD (U3.7), or a pad or via UUID."),
        ParamSpec::optional("on", ParamType::Bool, Value::Bool(true)).doc("false removes the flag."),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            let res = (|| {
                let target = p.str("target").unwrap_or("").trim().to_owned();
                let on = p.bool("on").unwrap_or(true);
                let board = e.board()?;
                let Target::Object(item) = resolve(board, &target).map_err(EngineError)? else {
                    return Err(EngineError(format!("'{target}' is not a pad or a via")));
                };
                let ops = testpoint_set(board, &item, on)?;
                let state = if on { "a test point" } else { "not a test point" };
                if ops.is_empty() {
                    return Ok(format!("{target} is already {state}"));
                }
                e.apply(ops)?;
                Ok(format!("{target} is now {state}"))
            })();
            reply(res)
        }),
    )?;
    Ok(())
}
