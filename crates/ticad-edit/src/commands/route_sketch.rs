//! `route.sketch`: route connections along a sketched path (T3.072, REQ_RTE_031).

use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::numeric::LengthUnit;
use ticad_route::sketch::{SketchParams, DEFAULT_TOLERANCE};

fn params(e: &Engine, p: &Params) -> Result<SketchParams, String> {
    let board = e.board().map_err(|x| x.0)?;
    let path = p
        .str("path")
        .unwrap_or_default()
        .split(|c: char| c.is_whitespace() || c == ';')
        .filter(|s| !s.is_empty())
        .map(|s| crate::guides::parse_typed_point(board, s, LengthUnit::Mm))
        .collect::<Result<_, _>>()?;
    let connections = p.str("connections").unwrap_or_default().split(',').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect();
    Ok(SketchParams { path, connections, tolerance: p.length("tolerance").unwrap_or(DEFAULT_TOLERANCE), layers: None })
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("route.sketch", "Sketch Route");
    s.description = "Route the chosen connections along a sketched path: each track stays within the tolerance of the path and passes the exact rule check, several connections lie side by side across it, nothing is ripped up, and it is one undoable change that reports each connection that did not fit and where the way is blocked.".into();
    s.menu = Some("Route/Sketch route".into());
    s.keywords = ["route", "sketch", "scribble", "freehand", "guide"].map(String::from).to_vec();
    s.mcp_name = Some("route_sketch".into());
    s.params = vec![
        ParamSpec::required("path", ParamType::Text).doc("The sketched path, \"x,y x,y ...\" in mm (or ref:NAME)."),
        ParamSpec::required("connections", ParamType::Text).doc("What to route, comma-separated: net names, pads \"U1.1\" or connections \"U1.1-R1.1\"."),
        ParamSpec::optional_keep("tolerance", ParamType::Length).unit("mm").doc("How far either side of the path tracks may go (default 2 mm)."),
    ];
    s.example = Some("route.sketch \"10,20 17,27 30,20\" GND tolerance=1".into());
    r.register(
        s,
        Box::new(|e, p| match params(e, p) {
            Ok(sketch) => e.route_sketch_reply(sketch),
            Err(why) => Reply::error(format!("route.sketch: {why}")),
        }),
    )
}
