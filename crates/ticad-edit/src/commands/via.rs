//! Free-standing via command: `via.place` (T2.489, REQ_RTE_114).

use super::array::parse_point_on_board;
use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::free_via::{place_free_via, FreeViaOptions};
use ticad_engine::EngineError;
use ticad_model::units::fmt_mm;
use ticad_model::LayerId;

fn parse_layers(
    board: &ticad_model::Board,
    raw: &str,
) -> Result<Option<(LayerId, LayerId)>, EngineError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let (a, b) = trimmed.split_once(',').ok_or_else(|| {
        EngineError(format!(
            "invalid layers '{trimmed}': expected FROM,TO (e.g. F.Cu,B.Cu)"
        ))
    })?;
    let from = board
        .layer_by_name(a.trim())
        .ok_or_else(|| EngineError(format!("unknown layer '{}'", a.trim())))?;
    let to = board
        .layer_by_name(b.trim())
        .ok_or_else(|| EngineError(format!("unknown layer '{}'", b.trim())))?;
    Ok(Some((from, to)))
}

fn strip_leading_net(s: &str) -> Option<&str> {
    let prefix = s.get(..3)?;
    if !prefix.eq_ignore_ascii_case("net") {
        return None;
    }
    let after = &s[3..];
    after.starts_with(char::is_whitespace).then(|| after.trim_start())
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let units = r.units();
    let mut s = CommandSpec::new("via.place", "Place Free Via");
    s.description = "Place a free-standing via at a position, inheriting the net of the highest-priority enclosing zone when no net is given.".into();
    s.keywords = vec![
        "via".into(),
        "place".into(),
        "free".into(),
        "stitch".into(),
        "zone".into(),
    ];
    s.menu = Some("Route/Place Via…".into());
    s.mcp_name = Some("via_place".into());
    s.example = Some("via.place 120,100".into());
    s.params = vec![
        ParamSpec::required("at", ParamType::Text).doc("Via position 'X,Y' in mm."),
        ParamSpec::optional("layers", ParamType::Text, Value::Text(String::new()))
            .doc("Optional layer span 'FROM,TO' (e.g. 'F.Cu,B.Cu'); omit for through via."),
        ParamSpec::optional("net", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Optional net name (or 'net NET'); omit to inherit the net of the highest-priority enclosing zone."),
    ];

    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let default_unit = units.get().unit;
                let at_str = p.str("at").unwrap_or("");
                let snap = e.snapshot()?;
                let pos = parse_point_on_board(Some(&snap.board), at_str, default_unit, "at")?;

                let raw_layers = p.str("layers").unwrap_or("").trim();
                let raw_net = p.str("net").unwrap_or("").trim();

                // Support `via.place X,Y net=NET`, `via.place X,Y net NET`, and `via.place X,Y LAYERS net NET`.
                let (layers_str, net_str) = if raw_layers.eq_ignore_ascii_case("net") {
                    if raw_net.is_empty() {
                        return Err(EngineError("expected net name after 'net'".into()));
                    }
                    ("", raw_net)
                } else if let Some(rest) = strip_leading_net(raw_net) {
                    (raw_layers, rest)
                } else {
                    (raw_layers, raw_net)
                };

                let layers = parse_layers(&snap.board, layers_str)?;
                let net = if net_str.is_empty() {
                    None
                } else {
                    let id = snap
                        .board
                        .net(net_str)
                        .ok_or_else(|| EngineError(format!("no net '{net_str}'")))?;
                    Some(id)
                };

                let opts = FreeViaOptions { pos, layers, net };
                let result = place_free_via(&snap, &opts)?;
                let net_label = if result.net.is_none() {
                    "no net".to_string()
                } else {
                    format!("net {}", snap.board.net_name(result.net))
                };
                e.apply(result.ops)?;
                Ok(format!(
                    "placed via at ({}, {}) on {},{} ({net_label})",
                    fmt_mm(pos.x),
                    fmt_mm(pos.y),
                    result.layers.0.name(),
                    result.layers.1.name(),
                ))
            })();
            reply(res)
        }),
    )?;

    Ok(())
}
