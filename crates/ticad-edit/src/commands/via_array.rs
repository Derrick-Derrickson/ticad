//! Via array command: `via.array` (T2.493, REQ_RTE_120).

use super::array::{non_neg_usize, parse_point_on_board};
use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::via_array::{
    place_via_array, RejectedPosition, ViaArrayOptions, ViaArrayShape,
};
use ticad_engine::EngineError;
use ticad_model::numeric::{parse_length, LengthUnit};
use ticad_model::units::{fmt_mm, Nm, Point};
use ticad_model::{LayerId, NetId};

fn parse_style(raw: &str, default_unit: LengthUnit) -> Result<Option<(Nm, Nm)>, EngineError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let (s_str, d_str) = trimmed.split_once('/').ok_or_else(|| {
        EngineError(format!(
            "invalid style '{trimmed}': expected SIZE/DRILL in mm (e.g. 0.6/0.3)"
        ))
    })?;
    let size = parse_length(s_str.trim(), default_unit)
        .map_err(|e| EngineError(format!("invalid style size '{}': {e}", s_str.trim())))?;
    let drill = parse_length(d_str.trim(), default_unit)
        .map_err(|e| EngineError(format!("invalid style drill '{}': {e}", d_str.trim())))?;
    Ok(Some((size, drill)))
}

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

fn parse_bool_word(raw: &str) -> Result<bool, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        other => Err(EngineError(format!(
            "strict must be true or false, not '{other}'"
        ))),
    }
}

fn format_rejections(rejected: &[RejectedPosition]) -> String {
    const MAX_LIST: usize = 3;
    let mut parts: Vec<String> = rejected
        .iter()
        .take(MAX_LIST)
        .map(|r| {
            format!(
                "#{} ({}, {}): {}",
                r.index + 1,
                fmt_mm(r.pos.x),
                fmt_mm(r.pos.y),
                r.reason
            )
        })
        .collect();
    if rejected.len() > MAX_LIST {
        parts.push(format!("... and {} more", rejected.len() - MAX_LIST));
    }
    parts.join("; ")
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let units = r.units();
    let mut s = CommandSpec::new("via.array", "Create Via Array");
    s.description = "Place a rectangular or circular array of vias at a position on a net in one commit, skipping or refusing positions that fail the step check.".into();
    s.keywords = vec![
        "via".into(),
        "array".into(),
        "stitch".into(),
        "polar".into(),
        "rectangular".into(),
        "grid".into(),
    ];
    s.menu = Some("Route/Create Via Array…".into());
    s.mcp_name = Some("via_array".into());
    s.example = Some("via.array rect 2 2 2 2 at=120,100".into());
    s.params = vec![
        ParamSpec::required("kind", ParamType::Text).doc("Array shape: 'rect' or 'polar'."),
        ParamSpec::optional("args", ParamType::Text, Value::Text(String::new()))
            .rest()
            .doc("Positional and key=value arguments: for rect 'ROWS COLS DX DY', for polar 'COUNT RADIUS [start ANGLE]', plus optional at=X,Y net=NET style=SIZE/DRILL layers=FROM,TO strict=true."),
        ParamSpec::optional("at", ParamType::Text, Value::Text(String::new()))
            .doc("Origin point 'X,Y' in mm (default 0,0)."),
        ParamSpec::optional("net", ParamType::Text, Value::Text(String::new()))
            .doc("Net name for the placed vias."),
        ParamSpec::optional("style", ParamType::Text, Value::Text(String::new()))
            .doc("Optional via size/drill in mm (e.g. '0.6/0.3'); omit for rule-driven choice."),
        ParamSpec::optional("layers", ParamType::Text, Value::Text(String::new()))
            .doc("Optional layer span 'FROM,TO' (e.g. 'F.Cu,B.Cu'); omit for through via."),
        ParamSpec::optional("strict", ParamType::Bool, Value::Bool(false))
            .doc("If true, refuse the whole array when any position is rejected (default false)."),
        ParamSpec::optional_keep("rows", ParamType::Int)
            .doc("Number of rows for rect array (>= 1)."),
        ParamSpec::optional_keep("cols", ParamType::Int)
            .doc("Number of columns for rect array (>= 1)."),
        ParamSpec::optional_keep("dx", ParamType::Length)
            .unit("mm")
            .doc("Horizontal column spacing for rect array in mm."),
        ParamSpec::optional_keep("dy", ParamType::Length)
            .unit("mm")
            .doc("Vertical row spacing for rect array in mm."),
        ParamSpec::optional_keep("count", ParamType::Int)
            .doc("Number of vias for polar array (>= 1)."),
        ParamSpec::optional_keep("radius", ParamType::Length)
            .unit("mm")
            .doc("Circle radius for polar array in mm."),
        ParamSpec::optional("start", ParamType::Angle, Value::Angle(0.0))
            .unit("deg")
            .doc("Starting angle for polar array in degrees (default 0)."),
    ];

    r.register(
        s,
        Box::new(move |e, p| {
            let res = (|| {
                let default_unit = units.get().unit;
                let kind = p.str("kind").unwrap_or("").trim().to_ascii_lowercase();
                let raw_args = p.str("args").unwrap_or("");
                let mut bare: Vec<&str> = Vec::new();
                let mut kv_at: Option<&str> = None;
                let mut kv_net: Option<&str> = None;
                let mut kv_style: Option<&str> = None;
                let mut kv_layers: Option<&str> = None;
                let mut kv_strict: Option<bool> = None;
                let mut kv_start: Option<f64> = None;

                for tok in raw_args.split_whitespace() {
                    if let Some((k, v)) = tok.split_once('=') {
                        match k.to_ascii_lowercase().as_str() {
                            "at" | "pos" | "position" => kv_at = Some(v),
                            "net" => kv_net = Some(v),
                            "style" | "via" => kv_style = Some(v),
                            "layers" | "span" => kv_layers = Some(v),
                            "strict" => kv_strict = Some(parse_bool_word(v)?),
                            "start" => {
                                kv_start = Some(v.parse::<f64>().map_err(|_| {
                                    EngineError(format!("invalid start angle '{v}'"))
                                })?);
                            }
                            other => {
                                return Err(EngineError(format!(
                                    "unknown via.array option '{other}'"
                                )));
                            }
                        }
                    } else {
                        bare.push(tok);
                    }
                }

                let at_str = kv_at
                    .or_else(|| p.str("at").filter(|s| !s.is_empty()))
                    .unwrap_or("0,0");
                let origin = if at_str == "0,0" {
                    Point::ZERO
                } else {
                    parse_point_on_board(e.board().ok(), at_str, default_unit, "at")?
                };

                let net_str = kv_net
                    .or_else(|| p.str("net").filter(|s| !s.is_empty()))
                    .unwrap_or("");
                let style_str = kv_style
                    .or_else(|| p.str("style").filter(|s| !s.is_empty()))
                    .unwrap_or("");
                let layers_str = kv_layers
                    .or_else(|| p.str("layers").filter(|s| !s.is_empty()))
                    .unwrap_or("");
                let strict = kv_strict.unwrap_or_else(|| p.bool("strict").unwrap_or(false));

                let shape = match kind.as_str() {
                    "rect" => {
                        let rows = if let Some(r_val) = p.int("rows") {
                            non_neg_usize(r_val, "rows")?
                        } else if let Some(tok) = bare.first() {
                            tok.parse::<usize>().map_err(|_| {
                                EngineError(format!("invalid rows '{tok}'"))
                            })?
                        } else {
                            return Err(EngineError("via.array rect requires ROWS COLS DX DY".into()));
                        };
                        let cols = if let Some(c_val) = p.int("cols") {
                            non_neg_usize(c_val, "cols")?
                        } else if let Some(tok) = bare.get(1) {
                            tok.parse::<usize>().map_err(|_| {
                                EngineError(format!("invalid cols '{tok}'"))
                            })?
                        } else {
                            return Err(EngineError("via.array rect requires ROWS COLS DX DY".into()));
                        };
                        let dx = if let Some(d) = p.length("dx") {
                            d
                        } else if let Some(tok) = bare.get(2) {
                            parse_length(tok, default_unit)
                                .map_err(|e| EngineError(format!("invalid dx '{tok}': {e}")))?
                        } else {
                            return Err(EngineError("via.array rect requires ROWS COLS DX DY".into()));
                        };
                        let dy = if let Some(d) = p.length("dy") {
                            d
                        } else if let Some(tok) = bare.get(3) {
                            parse_length(tok, default_unit)
                                .map_err(|e| EngineError(format!("invalid dy '{tok}': {e}")))?
                        } else {
                            return Err(EngineError("via.array rect requires ROWS COLS DX DY".into()));
                        };
                        ViaArrayShape::Rect { rows, cols, dx, dy }
                    }
                    "polar" => {
                        let count = if let Some(c_val) = p.int("count") {
                            non_neg_usize(c_val, "count")?
                        } else if let Some(tok) = bare.first() {
                            tok.parse::<usize>().map_err(|_| {
                                EngineError(format!("invalid count '{tok}'"))
                            })?
                        } else {
                            return Err(EngineError(
                                "via.array polar requires COUNT RADIUS [start ANGLE]".into(),
                            ));
                        };
                        let radius = if let Some(rad) = p.length("radius") {
                            rad
                        } else if let Some(tok) = bare.get(1) {
                            parse_length(tok, default_unit)
                                .map_err(|e| EngineError(format!("invalid radius '{tok}': {e}")))?
                        } else {
                            return Err(EngineError(
                                "via.array polar requires COUNT RADIUS [start ANGLE]".into(),
                            ));
                        };
                        let start_deg = if let Some(st) = kv_start {
                            st
                        } else if bare.get(2).is_some_and(|t| t.eq_ignore_ascii_case("start")) {
                            let val = bare.get(3).ok_or_else(|| {
                                EngineError("missing angle after 'start'".into())
                            })?;
                            val.parse::<f64>().map_err(|_| {
                                EngineError(format!("invalid start angle '{val}'"))
                            })?
                        } else if let Some(tok) = bare.get(2) {
                            tok.parse::<f64>().map_err(|_| {
                                EngineError(format!("invalid start angle '{tok}'"))
                            })?
                        } else {
                            p.num("start").unwrap_or(0.0)
                        };
                        ViaArrayShape::Polar {
                            count,
                            radius,
                            start_deg,
                        }
                    }
                    other => {
                        return Err(EngineError(format!(
                            "unknown via.array kind '{other}': expected 'rect' or 'polar'"
                        )));
                    }
                };

                let snap = e.snapshot()?;
                let net = if net_str.is_empty() {
                    NetId::NONE
                } else {
                    snap.board
                        .net(net_str)
                        .ok_or_else(|| EngineError(format!("no net '{net_str}'")))?
                };
                let style = parse_style(style_str, default_unit)?;
                let layers = parse_layers(&snap.board, layers_str)?;

                let opts = ViaArrayOptions {
                    shape,
                    origin,
                    net,
                    layers,
                    style,
                    strict,
                };
                let result = place_via_array(&snap, &opts)?;
                if result.placed == 0 && result.skipped > 0 {
                    return Err(EngineError(format!(
                        "all {} via position(s) rejected: {}",
                        result.skipped,
                        format_rejections(&result.rejected)
                    )));
                }
                let placed = result.placed;
                let skipped = result.skipped;
                let rej_summary = if skipped > 0 {
                    format_rejections(&result.rejected)
                } else {
                    String::new()
                };
                e.apply(result.ops)?;
                if skipped > 0 {
                    Ok(format!(
                        "placed {placed} via(s) in {kind} array ({skipped} skipped: {rej_summary})"
                    ))
                } else {
                    Ok(format!("placed {placed} via(s) in {kind} array"))
                }
            })();
            reply(res)
        }),
    )?;
    Ok(())
}
