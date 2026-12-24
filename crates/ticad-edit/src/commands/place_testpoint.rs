//! Test point commands: `place.test_point` (REQ_BRD_217) and `edit.test_point` (REQ_BRD_218), T3.031.

use super::array::parse_point_on_board;
use super::reply;
use super::wire_bond::resolve_pad_uuid;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::mech::testpoint::{
    place_test_point, testpoint_set, TestPointKindArg, TestPointOptions,
};
use ticad_engine::EngineError;
use ticad_model::units::fmt_mm;
use ticad_model::LayerId;

fn parse_kind(raw: &str) -> Result<TestPointKindArg, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "pad" => Ok(TestPointKindArg::Pad),
        "via" => Ok(TestPointKindArg::Via),
        other => Err(EngineError(format!(
            "invalid test point kind '{other}': expected 'pad' or 'via'"
        ))),
    }
}

fn parse_side_layer(raw: &str) -> Result<Option<LayerId>, EngineError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    match trimmed {
        "F.Cu" | "front" => Ok(Some(LayerId::F_CU)),
        "B.Cu" | "back" => Ok(Some(LayerId::B_CU)),
        other => Err(EngineError(format!(
            "invalid test point layer '{other}': expected 'F.Cu' or 'B.Cu'"
        ))),
    }
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let units = r.units();
    let mut s = CommandSpec::new("place.test_point", "Place Test Point");
    s.description =
        "Place a board-only test point pad or via on a net at a given position.".into();
    s.keywords = vec![
        "test".into(),
        "point".into(),
        "testpoint".into(),
        "place".into(),
        "probe".into(),
    ];
    s.menu = Some("Place/Test Point…".into());
    s.mcp_name = Some("place_test_point".into());
    s.example = Some("place.test_point 120,100 kind=pad".into());
    s.params = vec![
        ParamSpec::required("at", ParamType::Text).doc("Test point position 'X,Y' in mm."),
        ParamSpec::optional("net", ParamType::Text, Value::Text(String::new()))
            .doc("Optional net name; omit for no net."),
        ParamSpec::optional("kind", ParamType::Text, Value::Text("pad".into()))
            .doc("Test point kind: 'pad' (default) or 'via'."),
        ParamSpec::optional("layer", ParamType::Text, Value::Text("F.Cu".into()))
            .doc("Copper side: 'F.Cu' (default) or 'B.Cu'."),
        ParamSpec::optional("size", ParamType::Length, Value::Length(0))
            .unit("mm")
            .doc("Optional pad diameter in mm when kind is 'pad' (default 1.0 mm)."),
    ];

    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let default_unit = units.get().unit;
                let at_str = p.str("at").unwrap_or("");
                let snap = e.snapshot()?;
                let pos = parse_point_on_board(Some(&snap.board), at_str, default_unit, "at")?;

                let net_str = p.str("net").unwrap_or("").trim();
                let net = if net_str.is_empty() {
                    None
                } else {
                    let id = snap
                        .board
                        .net(net_str)
                        .ok_or_else(|| EngineError(format!("no net '{net_str}'")))?;
                    Some(id)
                };

                let kind = parse_kind(p.str("kind").unwrap_or("pad"))?;
                let layer = parse_side_layer(p.str("layer").unwrap_or(""))?;
                let size_nm = p.length("size").filter(|&v| v > 0);

                let opts = TestPointOptions {
                    pos,
                    kind,
                    net,
                    layer,
                    size: size_nm,
                };
                let result = place_test_point(&snap, &opts)?;
                let net_label = if result.net.is_none() {
                    "no net".to_string()
                } else {
                    format!("net {}", snap.board.net_name(result.net))
                };
                let kind_label = match result.kind {
                    TestPointKindArg::Pad => "pad",
                    TestPointKindArg::Via => "via",
                };
                e.apply(result.ops)?;
                Ok(format!(
                    "placed test point {kind_label} at ({}, {}) on {} ({net_label})",
                    fmt_mm(pos.x),
                    fmt_mm(pos.y),
                    result.layer.name(),
                ))
            })();
            reply(res)
        }),
    )?;

    let mut s = CommandSpec::new("edit.test_point", "Flag as Test Point");
    s.description = "Flag or unflag an existing pad or via as a test point.".into();
    s.keywords = vec![
        "test".into(),
        "point".into(),
        "testpoint".into(),
        "flag".into(),
        "probe".into(),
    ];
    s.menu = Some("Edit/Test Point…".into());
    s.mcp_name = Some("edit_test_point".into());
    s.example = Some("edit.test_point U1.1 on=true".into());
    s.params = vec![
        ParamSpec::required("target", ParamType::Text).doc("Pad as REF.PAD, or a pad or via UUID."),
        ParamSpec::optional("on", ParamType::Bool, Value::Bool(true))
            .doc("Set the test-point flag (default), or clear it with 'false'."),
    ];

    r.register(
        s,
        Box::new(|e, p| {
            let res = (|| {
                let target = p.str("target").unwrap_or("").trim();
                let on = p.bool("on").unwrap_or(true);
                let snap = e.snapshot()?;
                let uuid = if snap.board.vias.iter().any(|v| v.uuid == target) {
                    target.to_owned()
                } else {
                    resolve_pad_uuid(&snap.board, target)?.0
                };
                let ops = testpoint_set(&snap, &uuid, on)?;
                let state = if on { "a test point" } else { "not a test point" };
                if ops.is_empty() {
                    return Ok(format!("'{target}' is already {state}"));
                }
                e.apply(ops)?;
                Ok(format!("'{target}' is now {state}"))
            })();
            reply(res)
        }),
    )?;

    Ok(())
}
