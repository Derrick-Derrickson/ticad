//! Routing bundle commands: `route.bundle_add`, `route.bundle_edit`, `route.bundle_remove`,
//! and `route.bundle_route` (T3.019, REQ_RTE_055).

use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_model::bundle::Bundle;
use ticad_model::numeric::LengthUnit;
use ticad_model::{LayerId, Point};

/// The items of a comma-separated list.
fn list(text: &str) -> impl Iterator<Item = &str> {
    text.split(',').map(str::trim).filter(|s| !s.is_empty())
}

fn points(e: &Engine, text: &str) -> Result<Vec<Point>, String> {
    let board = e.board().map_err(|x| x.0)?;
    text.split(|c: char| c.is_whitespace() || c == ';')
        .filter(|s| !s.is_empty())
        .map(|s| crate::guides::parse_typed_point(board, s, LengthUnit::Mm))
        .collect()
}

fn layers(e: &Engine, text: &str) -> Result<Vec<LayerId>, String> {
    list(text).map(|s| e.layer(s).map_err(|x| x.0)).collect()
}

fn nets(text: &str) -> Vec<String> {
    list(text).map(String::from).collect()
}

fn add(e: &mut Engine, p: &Params) -> Result<String, String> {
    let bundle = Bundle {
        name: p.str("name").unwrap_or_default().trim().into(),
        points: points(e, p.str("points").unwrap_or_default())?,
        width: p.length("width").unwrap_or(0),
        layers: layers(e, p.str("layers").unwrap_or_default())?,
        nets: nets(p.str("nets").unwrap_or_default()),
    };
    let message = format!("added bundle '{}' with {} net(s)", bundle.name, bundle.nets.len());
    let ops = ticad_route::bundle::add(e.board().map_err(|x| x.0)?, bundle)?;
    e.apply(ops).map_err(|x| x.0)?;
    Ok(message)
}

fn edit(e: &mut Engine, p: &Params) -> Result<String, String> {
    let name = p.str("name").unwrap_or_default();
    let mut bundle = e
        .board()
        .map_err(|x| x.0)?
        .bundles
        .iter()
        .find(|b| b.name == name)
        .cloned()
        .ok_or_else(|| format!("unknown bundle '{name}'"))?;
    if let Some(s) = p.str("new_name") {
        bundle.name = s.trim().into();
    }
    if let Some(s) = p.str("points") {
        bundle.points = points(e, s)?;
    }
    if let Some(w) = p.length("width") {
        bundle.width = w;
    }
    if let Some(s) = p.str("layers") {
        bundle.layers = layers(e, s)?;
    }
    if let Some(s) = p.str("nets") {
        bundle.nets = nets(s);
    }
    let ops = ticad_route::bundle::edit(e.board().map_err(|x| x.0)?, name, bundle)?;
    if ops.is_empty() {
        return Ok(format!("bundle '{name}' is unchanged"));
    }
    e.apply(ops).map_err(|x| x.0)?;
    Ok(format!("edited bundle '{name}'"))
}

fn remove(e: &mut Engine, p: &Params) -> Result<String, String> {
    let name = p.str("name").unwrap_or_default();
    let ops = ticad_route::bundle::remove(e.board().map_err(|x| x.0)?, name)?;
    e.apply(ops).map_err(|x| x.0)?;
    Ok(format!("removed bundle '{name}'"))
}

fn reply(r: Result<String, String>) -> Reply {
    r.map_or_else(Reply::error, Reply::text)
}

fn spec(id: &str, title: &str, description: &str, params: Vec<ParamSpec>, example: &str) -> CommandSpec {
    let mut s = CommandSpec::new(id, title);
    s.description = description.into();
    s.menu = Some("Route/Bundles".into());
    s.keywords = ["route", "bundle", "corridor", "channel", "flow"].map(String::from).to_vec();
    s.mcp_name = Some(id.replace('.', "_"));
    s.params = params;
    s.example = Some(example.into());
    s
}

fn name_param() -> ParamSpec {
    ParamSpec::required("name", ParamType::Text).doc("Bundle name.")
}

/// The bundle's parts as optional parameters (`route.bundle_edit`).
fn part(name: &str, kind: ParamType, doc: &str) -> ParamSpec {
    ParamSpec::optional_keep(name, kind).doc(doc)
}

const POINTS: &str = "Centreline points \"x,y x,y ...\" in mm (or ref:NAME).";
const WIDTH: &str = "Full width of the channel.";
const NETS: &str = "Member nets, comma-separated, in the order they are routed.";
const LAYERS: &str = "Copper layers for the tracks, comma-separated (empty: the routing layers).";

pub fn register(r: &mut Registry) -> Result<(), String> {
    r.register(
        spec(
            "route.bundle_add",
            "Add Routing Bundle",
            "Plan a routing bundle, a channel (polyline and width) for a list of nets that is stored with the board and is never copper.",
            vec![
                name_param(),
                ParamSpec::required("points", ParamType::Text).doc(POINTS),
                ParamSpec::required("width", ParamType::Length).unit("mm").doc(WIDTH),
                ParamSpec::required("nets", ParamType::Text).doc(NETS),
                part("layers", ParamType::Text, LAYERS),
            ],
            "route.bundle_add bus \"10,10 30,10\" 3 GND",
        ),
        Box::new(|e, p| reply(add(e, p))),
    )?;
    r.register(
        spec(
            "route.bundle_edit",
            "Edit Routing Bundle",
            "Change a routing bundle's name, centreline, width, layers, or nets; parts not given stay.",
            vec![
                name_param(),
                part("new_name", ParamType::Text, "New name."),
                part("points", ParamType::Text, POINTS),
                part("width", ParamType::Length, WIDTH).unit("mm"),
                part("nets", ParamType::Text, NETS),
                part("layers", ParamType::Text, LAYERS),
            ],
            "route.bundle_edit bus width=4",
        ),
        Box::new(|e, p| reply(edit(e, p))),
    )?;
    r.register(
        spec(
            "route.bundle_remove",
            "Remove Routing Bundle",
            "Remove a routing bundle, keeping the tracks already routed through it.",
            vec![name_param()],
            "route.bundle_remove bus",
        ),
        Box::new(|e, p| reply(remove(e, p))),
    )?;
    r.register(
        spec(
            "route.bundle_route",
            "Route Bundle",
            "Route each member net of a bundle inside its channel in the listed order, ripping nothing up, as one undoable change that reports the members that did not fit.",
            vec![name_param()],
            "route.bundle_route bus",
        ),
        Box::new(|e, p| e.route_bundle_reply(p.str("name").unwrap_or_default())),
    )?;
    Ok(())
}
