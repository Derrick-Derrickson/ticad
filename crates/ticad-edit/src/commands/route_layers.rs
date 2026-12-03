//! Interactive routing layer-change, via-type and named layer-pair commands
//! (T2.475, REQ_RTE_019, REQ_RTE_020, REQ_RTE_021).

use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_core::ops::BoardPart;
use ticad_core::Op;
use ticad_engine::command::Params;
use ticad_engine::layer_change::{permitted_via_types, select_via_type};
use ticad_engine::{Engine, Reply};
use ticad_model::Board;

fn opt<'a>(p: &'a Params, name: &str) -> Option<&'a str> {
    p.str(name).map(str::trim).filter(|s| !s.is_empty())
}

fn copper_layer(b: &Board, name: &str) -> Result<ticad_model::LayerId, String> {
    let id = b
        .layer_by_name(name)
        .ok_or_else(|| format!("unknown layer '{name}'"))?;
    if !b.copper_stack().contains(&id) {
        return Err(format!("layer '{name}' is not a copper layer in the board stack"));
    }
    Ok(id)
}

fn via_type_cmd(e: &mut Engine, p: &Params) -> Reply {
    let b = match e.board() {
        Ok(b) => b.clone(),
        Err(err) => return Reply::error(format!("route.via_type: {}", err.0)),
    };
    let permitted = permitted_via_types(&b);
    let perm_list = if permitted.is_empty() {
        "none".to_owned()
    } else {
        permitted.iter().map(|k| k.as_str()).collect::<Vec<_>>().join(", ")
    };
    let Some(raw) = opt(p, "value") else {
        let cur = e.route_settings.via_kind.map_or("auto", |k| k.as_str());
        return Reply::text(format!("via_type={cur}; permitted: {perm_list}"));
    };
    let chosen = match select_via_type(&b, e.route_settings.via_kind, raw) {
        Ok(k) => k,
        Err(err) => return Reply::error(format!("route.via_type: {err}")),
    };
    e.route_settings.via_kind = chosen;
    if let Some(r) = e.route.as_mut() {
        r.settings.via_kind = chosen;
    }
    Reply::text(format!(
        "via_type={}",
        chosen.map_or("auto", |k| k.as_str())
    ))
}

fn layer_pair_cmd(e: &mut Engine, p: &Params) -> Reply {
    let name = p.str("name").unwrap_or_default().trim();
    let a_name = p.str("a").unwrap_or_default().trim();
    let b_name = p.str("b").unwrap_or_default().trim();
    let board = match e.board() {
        Ok(b) => b,
        Err(err) => return Reply::error(format!("route.layer_pair: {}", err.0)),
    };
    let la = match copper_layer(board, a_name) {
        Ok(id) => id,
        Err(err) => return Reply::error(format!("route.layer_pair: {err}")),
    };
    let lb = match copper_layer(board, b_name) {
        Ok(id) => id,
        Err(err) => return Reply::error(format!("route.layer_pair: {err}")),
    };
    let mut next = board.route_layer_pairs.clone();
    if let Err(err) = next.define(name, la, lb) {
        return Reply::error(format!("route.layer_pair: {err}"));
    }
    if let Err(err) = e.apply(vec![Op::SetBoardPart(BoardPart::RouteLayerPairs(next))]) {
        return Reply::error(format!("route.layer_pair: {}", err.0));
    }
    Reply::text(format!("layer_pair {name}: {a_name} <-> {b_name}"))
}

fn use_pair_cmd(e: &mut Engine, p: &Params) -> Reply {
    let name = p.str("name").unwrap_or_default().trim();
    let board = match e.board() {
        Ok(b) => b,
        Err(err) => return Reply::error(format!("route.use_pair: {}", err.0)),
    };
    let mut next = board.route_layer_pairs.clone();
    if name.eq_ignore_ascii_case("none") || name.eq_ignore_ascii_case("off") || name.is_empty() {
        next.clear_active();
        if let Err(err) = e.apply(vec![Op::SetBoardPart(BoardPart::RouteLayerPairs(next))]) {
            return Reply::error(format!("route.use_pair: {}", err.0));
        }
        return Reply::text("active layer_pair cleared");
    }
    let (la, lb) = match next.use_pair(name) {
        Ok(pair) => pair,
        Err(err) => return Reply::error(format!("route.use_pair: {err}")),
    };
    let la_name = board.layer_name(la);
    let lb_name = board.layer_name(lb);
    if let Err(err) = e.apply(vec![Op::SetBoardPart(BoardPart::RouteLayerPairs(next))]) {
        return Reply::error(format!("route.use_pair: {}", err.0));
    }
    Reply::text(format!("active layer_pair={name} ({la_name} <-> {lb_name})"))
}

fn layer_change_cmd(e: &mut Engine, p: &Params) -> Reply {
    e.route_layer_change(opt(p, "layer"))
        .unwrap_or_else(|err| Reply::error(err.0))
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut via_type = CommandSpec::new("route.via_type", "Route via type");
    via_type.description = "Choose, step through (next or previous), revert to auto, or report the active via type from the rule-permitted types.".into();
    via_type.keywords = vec!["route".into(), "via".into(), "type".into(), "blind".into(), "buried".into(), "micro".into()];
    via_type.menu = Some("Route/Via type".into());
    via_type.mcp_name = Some("route_via_type".into());
    via_type.aliases = vec!["route_via_type".into()];
    via_type.read_only = true;
    via_type.example = Some("route.via_type next".into());
    via_type.params = vec![ParamSpec::optional_keep("value", ParamType::Text)
        .doc("Via type (through, blind, buried, micro, stacked_micro, staggered_micro), \"next\", \"previous\", \"auto\", or omit to report.")];
    r.register(via_type, Box::new(via_type_cmd))?;

    let mut layer_pair = CommandSpec::new("route.layer_pair", "Define route layer pair");
    layer_pair.description = "Define or update a named copper layer pair stored with the board for toggling during routing.".into();
    layer_pair.keywords = vec!["route".into(), "layer".into(), "pair".into(), "via".into(), "toggle".into()];
    layer_pair.menu = Some("Route/Layer pair".into());
    layer_pair.mcp_name = Some("route_layer_pair".into());
    layer_pair.aliases = vec!["route_layer_pair".into()];
    layer_pair.example = Some("route.layer_pair sig F.Cu B.Cu".into());
    layer_pair.params = vec![
        ParamSpec::required("name", ParamType::Text).doc("Name of the layer pair."),
        ParamSpec::required("a", ParamType::Text).doc("First copper layer name (for example F.Cu)."),
        ParamSpec::required("b", ParamType::Text).doc("Second copper layer name (for example B.Cu)."),
    ];
    r.register(layer_pair, Box::new(layer_pair_cmd))?;

    let mut use_pair = CommandSpec::new("route.use_pair", "Use route layer pair");
    use_pair.description = "Activate a named layer pair stored with the board so layer-change toggling switches between its two layers, or pass \"none\" to clear.".into();
    use_pair.keywords = vec!["route".into(), "layer".into(), "pair".into(), "use".into(), "active".into()];
    use_pair.menu = Some("Route/Use layer pair".into());
    use_pair.mcp_name = Some("route_use_pair".into());
    use_pair.aliases = vec!["route_use_pair".into()];
    use_pair.example = Some("route.use_pair sig".into());
    use_pair.params = vec![ParamSpec::required("name", ParamType::Text)
        .doc("Name of the layer pair to activate, or \"none\" to clear.")];
    r.register(use_pair, Box::new(use_pair_cmd))?;

    let mut layer_change = CommandSpec::new("route.layer_change", "Change route layer");
    layer_change.description = "Insert a rule-compliant via of a permitted type at the route head and continue on the target layer, or toggle the active layer pair when layer is omitted.".into();
    layer_change.keywords = vec!["route".into(), "layer".into(), "change".into(), "via".into(), "toggle".into()];
    layer_change.menu = Some("Route/Change layer".into());
    layer_change.mcp_name = Some("route_layer_change".into());
    layer_change.aliases = vec!["route_layer_change".into()];
    layer_change.example = Some("route.layer_change B.Cu".into());
    layer_change.params = vec![ParamSpec::optional_keep("layer", ParamType::Text)
        .doc("Target copper layer name, or omit to toggle between the active layer pair.")];
    r.register(layer_change, Box::new(layer_change_cmd))?;

    Ok(())
}
