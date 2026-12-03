//! Paste command: `edit.paste` (T2.435, REQ_UI_166, REQ_UI_167, REQ_BRD_112, REQ_BRD_113).

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::clipboard_paste::{paste, NetMode, PasteOptions, RefMode};
use ticad_engine::command::Value;
use ticad_engine::{Engine, EngineError};
use ticad_model::units::{mm_f64, Point};

fn parse_at(s: &str) -> Result<Point, EngineError> {
    let parts: Vec<&str> = s.split(',').map(str::trim).collect();
    if parts.len() != 2 {
        return Err(EngineError("at: expected 'X,Y' in mm".into()));
    }
    let x = parts[0]
        .parse::<f64>()
        .map_err(|_| EngineError(format!("at: invalid x coordinate '{}'", parts[0])))?;
    let y = parts[1]
        .parse::<f64>()
        .map_err(|_| EngineError(format!("at: invalid y coordinate '{}'", parts[1])))?;
    if !x.is_finite() || !y.is_finite() {
        return Err(EngineError("at: coordinates must be finite".into()));
    }
    Ok(Point::new(mm_f64(x), mm_f64(y)))
}

fn parse_ref_mode(s: &str) -> Result<RefMode, EngineError> {
    match s.trim() {
        "keep" => Ok(RefMode::Keep),
        "reset" => Ok(RefMode::Reset),
        other => Err(EngineError(format!(
            "refs: expected 'keep' or 'reset', got '{other}'"
        ))),
    }
}

fn parse_net_mode(s: &str) -> Result<NetMode, EngineError> {
    match s.trim() {
        "keep" => Ok(NetMode::Keep),
        "reset" => Ok(NetMode::Reset),
        other => Err(EngineError(format!(
            "nets: expected 'keep' or 'reset', got '{other}'"
        ))),
    }
}

fn run_paste(
    e: &mut Engine,
    text: &str,
    at: Option<&str>,
    refs: &str,
    nets: &str,
    original_location: bool,
) -> Result<String, EngineError> {
    let at_pt = at.map(parse_at).transpose()?;
    let options = PasteOptions {
        at: at_pt,
        refs: parse_ref_mode(refs)?,
        nets: parse_net_mode(nets)?,
        original_location,
    };
    let n = paste(e, text, options)?;
    Ok(format!("pasted {n} object(s)"))
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("edit.paste", "Paste objects from clipboard");
    s.description = "Paste board objects from clipboard text at a point or their original location, keeping or resetting references and nets.".into();
    s.keywords = vec!["paste".into(), "clipboard".into(), "special".into()];
    s.menu = Some("Edit/Paste".into());
    s.aliases = vec!["paste".into()];
    s.tl_short = Some("paste".into());
    s.mcp_name = Some("edit_paste".into());
    s.example = Some(
        "edit.paste \"(kicad_pcb (version 20260206) (layers (0 \\\"F.Cu\\\" signal)) (segment (start 0 0) (end 10 0) (width 0.25) (layer \\\"F.Cu\\\") (net 0) (uuid \\\"00000000-0000-4000-8000-000000000001\\\")))\"".into(),
    );
    s.params = vec![
        ParamSpec::required("text", ParamType::Text)
            .doc("Clipboard board text (KiCad .kicad_pcb s-expression, e.g. from edit.copy)."),
        ParamSpec::optional_keep("at", ParamType::Text)
            .doc("Target position 'X,Y' in mm for the pasted selection's bounding-box center."),
        ParamSpec::optional("refs", ParamType::Text, Value::Text("reset".into()))
            .doc("Reference designator handling: 'keep' or 'reset' (default 'reset')."),
        ParamSpec::optional("nets", ParamType::Text, Value::Text("keep".into()))
            .doc("Net handling: 'keep' or 'reset' (default 'keep')."),
        ParamSpec::optional("original_location", ParamType::Bool, Value::Bool(false))
            .doc("Place pasted items at their original coordinates (default false)."),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            let text = p.str("text").unwrap_or("");
            let at = p.str("at");
            let refs = p.str("refs").unwrap_or("reset");
            let nets = p.str("nets").unwrap_or("keep");
            let original_location = p.bool("original_location").unwrap_or(false);
            reply(run_paste(e, text, at, refs, nets, original_location))
        }),
    )?;
    Ok(())
}
