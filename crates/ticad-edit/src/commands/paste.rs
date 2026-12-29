//! Paste command: `edit.paste` (T2.435, REQ_UI_166, REQ_UI_167, REQ_BRD_112, REQ_BRD_113;
//! T3.085, REQ_BRD_176).

use super::reply;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::clipboard_paste::{paste_with, PasteOptions, RefMode};
use ticad_engine::command::Value;
use ticad_engine::reuse::append::NetOption;
use ticad_engine::{Engine, EngineError};
use ticad_model::numeric::LengthUnit;

fn parse_ref_mode(s: &str) -> Result<RefMode, EngineError> {
    match s.trim() {
        "keep" => Ok(RefMode::Keep),
        "reset" => Ok(RefMode::Reset),
        other => Err(EngineError(format!(
            "refs: expected 'keep' or 'reset', got '{other}'"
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
    let at_pt = at
        .map(|raw| {
            let b = e.board()?;
            crate::guides::parse_typed_point(b, raw, LengthUnit::Mm).map_err(EngineError)
        })
        .transpose()?;
    let options = PasteOptions {
        at: at_pt,
        refs: parse_ref_mode(refs)?,
        original_location,
        ..PasteOptions::default()
    };
    let done = paste_with(e, text, options, &NetOption::parse(nets)?)?;
    Ok(format!("pasted {} object(s){}", done.count, done.notes()))
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("edit.paste", "Paste Objects from Clipboard");
    s.description = "Paste board objects from clipboard text at a point or their original location, keeping or resetting references and keeping, resetting or remapping nets.".into();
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
            .doc(
            "Net handling: 'keep' (default: the net of the same name, else that of a matching component, else a new one), 'reset' (no nets), 'prefix:P' (every net new, with this prefix) or 'map:SRC=DST,...' (pairs chosen by hand, the rest as keep; '*=prefix:P' or '*=none' for the nets not found).",
        ),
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
