//! Multi-trace bus routing: `route.bus` (T3.066, REQ_RTE_052).

use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Value;
use ticad_engine::{Engine, Reply};
use ticad_model::units::{mm_f64, to_mm, Point};
use ticad_route::bus::{route_bus, BusConnection, BusParams, BusWaypoint};

/// Pad names from a comma- or space-separated list.
fn pads(list: &str) -> Vec<String> {
    list.split(|c: char| c == ',' || c.is_whitespace()).filter(|s| !s.is_empty()).map(str::to_owned).collect()
}

/// Centre-line points `x,y` or `x,y/spacing` (mm), separated by spaces or semicolons.
fn waypoints(text: &str) -> Result<Vec<BusWaypoint>, String> {
    let num = |s: &str, what: &str| s.trim().trim_end_matches("mm").trim().parse::<f64>().map_err(|_| format!("route.bus: bad {what} '{s}' in path (use x,y or x,y/spacing in mm)"));
    let mut out = Vec::new();
    for tok in text.split(|c: char| c == ';' || c.is_whitespace()).filter(|s| !s.is_empty()) {
        let (xy, spacing) = match tok.split_once('/') {
            Some((xy, s)) => (xy, Some(mm_f64(num(s, "spacing")?))),
            None => (tok, None),
        };
        let (x, y) = xy.split_once(',').ok_or_else(|| format!("route.bus: bad point '{tok}' in path (use x,y or x,y/spacing in mm)"))?;
        out.push(BusWaypoint { at: Point::mm(num(x, "x")?, num(y, "y")?), spacing });
    }
    Ok(out)
}

fn run(e: &mut Engine, from: &str, to: &str, spacing: Option<i64>, width: Option<i64>, layer: Option<&str>, path: &str) -> Reply {
    let (from, to) = (pads(from), pads(to));
    if from.len() != to.len() {
        return Reply::error(format!("route.bus: {} start pad(s) but {} target pad(s); give one target per start", from.len(), to.len()));
    }
    let snap = match e.snapshot() {
        Ok(s) => s,
        Err(err) => return Reply::error(err.0),
    };
    let mut p = BusParams::new(from.into_iter().zip(to).map(|(from, to)| BusConnection { from, to }).collect());
    p.spacing = spacing;
    p.width = width;
    p.settings = e.route_settings.clone();
    match layer.filter(|l| !l.is_empty()).map(|l| e.layer(l)).transpose() {
        Ok(l) => p.layer = l,
        Err(err) => return Reply::error(err.0),
    }
    match waypoints(path) {
        Ok(w) => p.path = w,
        Err(m) => return Reply::error(m),
    }
    let res = match route_bus(&snap, &p) {
        Ok(r) => r,
        Err(m) => return Reply::error(format!("route.bus: {m}")),
    };
    if res.ops.is_empty() {
        return Reply::error("route.bus: nothing to route");
    }
    if let Err(err) = e.apply(res.ops) {
        return Reply::error(err.0);
    }
    let names = |v: &[BusConnection]| v.iter().map(|c| format!("{}->{}", c.from, c.to)).collect::<Vec<_>>().join(", ");
    let mut text = format!("bus: routed {} of {} member(s) at spacing {:.3} mm ({})", res.routed.len(), res.routed.len() + res.open.len(), to_mm(res.spacing), names(&res.routed));
    if !res.open.is_empty() {
        let open: Vec<String> = res.open.iter().map(|o| format!("{}->{} ({})", o.from, o.to, o.reason)).collect();
        text.push_str(&format!("; left open: {}", open.join("; ")));
    }
    Reply::text(text)
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("route.bus", "Route Bus");
    s.description = "Route two or more connections together as a bus: members ordered across it from their start pads, gathered to a track-to-track spacing (default the clearance, a smaller value is refused), run along the centre line and fanned out to their own target pads as one undoable change, a member that cannot finish being left open and named.".into();
    s.keywords = vec!["route".into(), "bus".into(), "multi".into(), "spacing".into(), "parallel".into()];
    s.menu = Some("Route/Bus".into());
    s.mcp_name = Some("route_bus".into());
    s.example = Some("route.bus from=J1.1,J1.2,J1.3 to=J2.1,J2.2,J2.3 spacing=0.3".into());
    s.params = vec![
        ParamSpec::required("from", ParamType::Text).doc("Start pads of the connections, comma separated: \"J1.1,J1.2,J1.3\"."),
        ParamSpec::required("to", ParamType::Text).doc("Target pads, one per start pad and in the same order: \"J2.1,J2.2,J2.3\"."),
        ParamSpec::optional_keep("spacing", ParamType::Length).unit("mm").doc("Track-to-track spacing in mm (default the clearance; below the clearance is refused)."),
        ParamSpec::optional_keep("width", ParamType::Length).unit("mm").doc("Track width of every member in mm (default the rule width of each net)."),
        ParamSpec::optional_keep("layer", ParamType::Text).doc("Copper layer of the bus (default the first layer all the start pads share)."),
        ParamSpec::optional("path", ParamType::Text, Value::Text(String::new()))
            .doc("Centre-line points in mm after the gather point, \"x,y x,y\", each optionally \"x,y/spacing\" to change the spacing after it (default: straight to the fan-out point)."),
    ];
    r.register(
        s,
        Box::new(|e, p| run(e, p.str("from").unwrap_or(""), p.str("to").unwrap_or(""), p.length("spacing"), p.length("width"), p.str("layer"), p.str("path").unwrap_or(""))),
    )
}
