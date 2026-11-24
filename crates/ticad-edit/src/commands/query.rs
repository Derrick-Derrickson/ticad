//! Query and view family: `query.footprints`, `query.footprint`, `query.net`, `query.unrouted`,
//! `query.probe`, `query.placement_score`, `query.layers` and `view.render`. All are read-only:
//! they make no commit. Today's names are aliases; tl short forms and MCP names are recorded.

use crate::params::{ParamSpec, ParamType as T};
use crate::registry::{CommandSpec, Handler, Registry};
use ticad_engine::command::Value;
use ticad_engine::{Engine, EngineError, Reply};
use ticad_model::{LayerId, Point};
use ticad_render::{LayerFilter, ViewRequest};

/// Sentinel default meaning "not given" for optional lengths.
const NO_LEN: i64 = i64::MIN;

fn spec(id: &str, title: &str, desc: &str, aliases: &[&str], short: &str, mcp: Option<&str>, params: Vec<ParamSpec>) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = desc.into();
    s.aliases = aliases.iter().map(|a| a.to_string()).collect();
    s.tl_short = Some(short.into());
    s.mcp_name = mcp.map(Into::into);
    s.params = params;
    s.read_only = true;
    s
}

fn text_opt(name: &str) -> ParamSpec {
    ParamSpec::optional(name, T::Text, Value::Text(String::new()))
}

fn len_opt(name: &str) -> ParamSpec {
    ParamSpec::optional(name, T::Length, Value::Length(NO_LEN)).unit("mm")
}

fn text(r: Result<String, EngineError>) -> Reply {
    r.map_or_else(|e| Reply::error(e.0), Reply::text)
}

/// An optional text parameter: empty means not given.
fn opt(s: &str) -> Option<&str> {
    Some(s).filter(|s| !s.is_empty())
}

fn mm(nm: i64) -> Option<f64> {
    (nm != NO_LEN).then(|| nm as f64 / 1e6)
}

fn layer_filter(e: &Engine, s: &str) -> Result<LayerFilter, EngineError> {
    Ok(match s {
        "" | "default" => LayerFilter::Default,
        "copper" | "cu" => LayerFilter::Copper,
        "all" => LayerFilter::All,
        list => LayerFilter::Only(list.split(',').map(|l| e.layer(l.trim())).collect::<Result<_, _>>()?),
    })
}

fn layer_param(e: &Engine, name: &str, p: &ticad_engine::command::Params) -> Result<Option<LayerId>, EngineError> {
    opt(p.str(name).unwrap()).map(|l| e.layer(l)).transpose()
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut add = |s: CommandSpec, h: Handler| r.register(s, h);
    add(
        spec(
            "query.footprints",
            "List footprints",
            "List footprints, optionally filtered by reference, value or library ID substring.",
            &["footprints"],
            "?f",
            Some("footprints"),
            vec![text_opt("filter"), ParamSpec::optional("limit", T::Int, Value::Int(200))],
        ),
        Box::new(|e, p| text(e.footprints(opt(p.str("filter").unwrap()), p.int("limit").unwrap().max(0) as usize))),
    )?;
    add(
        spec("query.footprint", "Footprint details", "One footprint with its pads, positions and nets.", &["footprint"], "?fp", Some("footprint"), vec![ParamSpec::required("ref", T::Text)]),
        Box::new(|e, p| text(e.footprint(p.str("ref").unwrap()))),
    )?;
    add(
        spec("query.net", "Net details", "A net's class, rules, pads, tracks, vias and unrouted connections.", &["net"], "?n", Some("net"), vec![ParamSpec::required("name", T::Text)]),
        Box::new(|e, p| text(e.net(p.str("name").unwrap()))),
    )?;
    add(
        spec("query.unrouted", "Unrouted connections", "List unrouted connections (ratsnest).", &["unrouted"], "?u", Some("unrouted"), vec![ParamSpec::optional("limit", T::Int, Value::Int(50))]),
        Box::new(|e, p| text(e.unrouted(p.int("limit").unwrap().max(0) as usize))),
    )?;
    add(
        spec(
            "query.probe",
            "Probe point",
            "What copper and courtyards are at a point (text, no image).",
            &["probe"],
            "?p",
            Some("probe"),
            vec![
                ParamSpec::required("x", T::Length).unit("mm"),
                ParamSpec::required("y", T::Length).unit("mm"),
                text_opt("layer"),
                ParamSpec::optional("radius", T::Length, Value::Length(0)).unit("mm"),
            ],
        ),
        Box::new(|e, p| match layer_param(e, "layer", p) {
            Ok(l) => text(e.probe(Point::new(p.length("x").unwrap(), p.length("y").unwrap()), l, p.length("radius").unwrap())),
            Err(err) => Reply::error(err.0),
        }),
    )?;
    add(
        spec(
            "query.placement_score",
            "Placement score",
            "Placement quality: airwire length, unrouted ratsnest, courtyard overlaps and the footprints carrying the most airwire.",
            &["placement_score"],
            "?s",
            Some("placement_score"),
            vec![ParamSpec::optional("limit", T::Int, Value::Int(10))],
        ),
        Box::new(|e, p| text(e.placement_score(p.int("limit").unwrap().max(0) as usize))),
    )?;
    add(
        spec("query.layers", "Layer report", "The layer stack, or one layer's content.", &["layers"], "?L", None, vec![text_opt("layer")]),
        Box::new(|e, p| match layer_param(e, "layer", p) {
            Ok(l) => text(e.layer_report(l)),
            Err(err) => Reply::error(err.0),
        }),
    )?;
    add(
        spec(
            "view.render",
            "Render view",
            "Render a region of the board as an image with a labelled mm grid. Omit x/y/width/height to fit the whole board.",
            &["view"],
            "?v",
            Some("view"),
            vec![
                len_opt("x"),
                len_opt("y"),
                len_opt("width"),
                len_opt("height"),
                ParamSpec::optional("tokens", T::Int, Value::Int(0)),
                text_opt("layers"),
                text_opt("active"),
                text_opt("highlight_net"),
                ParamSpec::optional("grid", T::Bool, Value::Bool(true)),
                ParamSpec::optional("heat", T::Bool, Value::Bool(false)),
            ],
        ),
        Box::new(|e, p| {
            let res = (|| {
                let layers = layer_filter(e, p.str("layers").unwrap())?;
                let active = layer_param(e, "active", p)?;
                let hl = match opt(p.str("highlight_net").unwrap()) {
                    Some(n) => Some(e.board()?.net(n).ok_or_else(|| EngineError(format!("no net '{n}'")))?.0),
                    None => None,
                };
                let g = |n: &str| mm(p.length(n).unwrap());
                let req = ViewRequest {
                    center_mm: g("x").zip(g("y")),
                    size_mm: g("width").map(|w| (w, g("height").unwrap_or(w))),
                    tokens: Some(p.int("tokens").unwrap()).filter(|t| *t > 0).map(|t| t as u32),
                    px: None,
                    layers,
                    active,
                    highlight_net: hl,
                    grid: p.bool("grid").unwrap(),
                    heat: p.bool("heat").unwrap(),
                    labels: true,
                };
                e.view(&req, &[])
            })();
            res.unwrap_or_else(|err| Reply::error(err.0))
        }),
    )?;
    Ok(())
}
