//! Conversion between closed graphics, zones, and rule areas:
//! `convert.to_zone`, `convert.to_rule_area`, `convert.to_graphics`
//! (T2.431, REQ_BRD_152, REQ_BRD_153, REQ_BRD_154, REQ_RTE_129).

use super::reply;
use crate::selection::SelectionHandle;
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::structure::ZoneSettings;
use ticad_engine::{Engine, EngineError, Reply};

fn resolve_uuids(
    selection: &SelectionHandle,
    raw_items: &str,
    empty_msg: &str,
) -> Result<Vec<String>, EngineError> {
    let tokens: Vec<String> = raw_items
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    if !tokens.is_empty() {
        return Ok(tokens);
    }
    let sel = selection.items();
    if sel.is_empty() {
        return Err(EngineError(empty_msg.into()));
    }
    Ok(sel)
}

fn parse_layers(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let sel_zone = r.selection();
    let mut s = CommandSpec::new("convert.to_zone", "Convert selection to zone");
    s.description = "Convert selected closed graphics or rule areas into filled copper zones on `net` and `layers`.".into();
    s.keywords = vec!["convert".into(), "zone".into(), "pour".into(), "graphic".into(), "polygon".into()];
    s.menu = Some("Edit/Convert/To Zone".into());
    s.mcp_name = Some("convert_to_zone".into());
    s.example = Some("convert.to_zone GND F.Cu".into());
    s.params = vec![
        ParamSpec::required("net", ParamType::Text).doc("Net name for the created copper zone(s)."),
        ParamSpec::required("layers", ParamType::TextList).doc("Target copper layers, e.g. [\"F.Cu\"] or \"F.Cu,B.Cu\"."),
        ParamSpec::optional("keep_source", ParamType::Bool, Value::Bool(false)).doc("Keep the source graphics or rule areas instead of deleting them."),
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new())).rest().doc("Optional item UUIDs (defaults to the current selection)."),
    ];
    r.register(
        s,
        Box::new(move |e: &mut Engine, p| {
            let uuids = match resolve_uuids(
                &sel_zone,
                p.str("items").unwrap_or(""),
                "select one or more closed graphics or rule areas, or pass their UUIDs",
            ) {
                Ok(u) => u,
                Err(err) => return reply(Err(err)),
            };
            let net = p.str("net").unwrap_or("").trim();
            let layers = parse_layers(p.str("layers").unwrap_or(""));
            let keep = p.bool("keep_source").unwrap_or(false);
            reply(e.convert_to_zone(&uuids, net, &layers, keep))
        }),
    )?;

    let sel_area = r.selection();
    let mut s = CommandSpec::new("convert.to_rule_area", "Convert selection to rule area");
    s.description = "Convert selected closed graphics or zones into rule areas on `layers` with keep-out `flags`.".into();
    s.keywords = vec!["convert".into(), "rule area".into(), "keepout".into(), "graphic".into()];
    s.menu = Some("Edit/Convert/To Rule Area".into());
    s.mcp_name = Some("convert_to_rule_area".into());
    s.example = Some("convert.to_rule_area F.Cu tracks=no vias=no".into());
    s.params = vec![
        ParamSpec::required("layers", ParamType::TextList).doc("Target layers, e.g. [\"F.Cu\"] or \"F.Cu,B.Cu\"."),
        ParamSpec::optional("flags", ParamType::Text, Value::Text(String::new())).rest().doc("Keep-out flags as space-separated key=value words: tracks=no vias=yes pads=yes pour=no footprints=yes name=N."),
        ParamSpec::optional("keep_source", ParamType::Bool, Value::Bool(false)).doc("Keep the source graphics or zones instead of deleting them."),
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new())).doc("Optional item UUIDs (defaults to the current selection)."),
    ];
    r.register(
        s,
        Box::new(move |e: &mut Engine, p| {
            let uuids = match resolve_uuids(
                &sel_area,
                p.str("items").unwrap_or(""),
                "select one or more closed graphics or zones, or pass their UUIDs",
            ) {
                Ok(u) => u,
                Err(err) => return reply(Err(err)),
            };
            let layers = parse_layers(p.str("layers").unwrap_or(""));
            let flag_words: Vec<&str> = p.str("flags").unwrap_or("").split_whitespace().collect();
            let settings = match ZoneSettings::parse(&flag_words) {
                Ok(z) => z,
                Err(m) => return Reply::error(m),
            };
            let keep = p.bool("keep_source").unwrap_or(false);
            reply(e.convert_to_rule_area(&uuids, &layers, &settings, keep))
        }),
    )?;

    let sel_gfx = r.selection();
    let mut s = CommandSpec::new("convert.to_graphics", "Convert selection to graphics");
    s.description = "Convert selected zones or rule areas back into closed polygon graphics on `layer`.".into();
    s.keywords = vec!["convert".into(), "graphics".into(), "zone".into(), "rule area".into(), "polygon".into()];
    s.menu = Some("Edit/Convert/To Graphics".into());
    s.mcp_name = Some("convert_to_graphics".into());
    s.example = Some("convert.to_graphics Dwgs.User".into());
    s.params = vec![
        ParamSpec::required("layer", ParamType::Text).doc("Target graphic layer, e.g. Dwgs.User or Cmts.User."),
        ParamSpec::optional("keep_source", ParamType::Bool, Value::Bool(false)).doc("Keep the source zones or rule areas instead of deleting them."),
        ParamSpec::optional("items", ParamType::Text, Value::Text(String::new())).rest().doc("Optional zone or rule-area UUIDs (defaults to the current selection)."),
    ];
    r.register(
        s,
        Box::new(move |e: &mut Engine, p| {
            let uuids = match resolve_uuids(
                &sel_gfx,
                p.str("items").unwrap_or(""),
                "select one or more zones or rule areas, or pass their UUIDs",
            ) {
                Ok(u) => u,
                Err(err) => return reply(Err(err)),
            };
            let layer = p.str("layer").unwrap_or("").trim();
            let keep = p.bool("keep_source").unwrap_or(false);
            reply(e.convert_to_graphics(&uuids, layer, keep))
        }),
    )?;

    Ok(())
}
