//! Autorouting scopes and routing selected connections (T3.018, REQ_RTE_153, REQ_RTE_027):
//! `route.auto` (which also completes an active route to a target) and `route.selected`.

use crate::context::{ContextSpec, SelectionState};
use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_route::RouteScope;

/// The parameters of a scoped run that only `route.auto scope=` and `route.selected` read.
const RUN_PARAMS: [&str; 5] = ["seconds", "rip", "rip_outside", "on", "hold"];

fn opt<'a>(p: &'a Params, name: &str) -> Option<&'a str> {
    p.str(name).filter(|s| !s.trim().is_empty())
}

fn seconds() -> ParamSpec {
    ParamSpec::optional_keep("seconds", ParamType::Num).doc("Time budget in seconds (default 120).")
}

fn on() -> ParamSpec {
    ParamSpec::optional_keep("on", ParamType::Text).doc("Layers the auto-router may use for this run, as for route_options auto_layers (default: the current setting).")
}

/// Run a scoped autoroute, on the layers of `on` if given.
fn run(e: &mut Engine, p: &Params, command: &'static str, scope: RouteScope, rip: bool, rip_outside: bool) -> Reply {
    let hold = p.bool("hold").unwrap_or(false);
    let saved = e.auto_layers.clone();
    if let Some(l) = opt(p, "on")
        && let Err(err) = e.set_auto_layers(Some(l))
    {
        return Reply::error(err.0);
    }
    let r = e.route_scope_reply(command, scope, p.num("seconds").unwrap_or(120.0), rip, rip_outside, hold);
    e.auto_layers = saved;
    r
}

/// The footprints and pads of the selection: nothing else in it (copper, graphics, texts) names a
/// connection to route.
fn connections_of(e: &Engine, selection: Vec<String>) -> Vec<String> {
    let Ok(b) = e.board() else { return selection };
    selection.into_iter().filter(|s| b.footprints.iter().any(|f| &f.uuid == s || f.pads.iter().any(|p| &p.uuid == s)) || b.find_pad(s).is_some()).collect()
}

/// `route.auto`, registered among the routing commands.
pub(crate) fn register_auto(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("route.auto", "Auto-Route to Target");
    s.description = "Auto-route from the head of the active route to a pad (\"R12.1\") or a point (\"x,y\") with a walkaround router (A*, vias allowed); every segment is verified by the exact rule checker; or, with scope= and no active route, auto-route the missing connections of one scope as one undoable change and report routed, failed and ripped counts, as a job that route.auto_keep and route.auto_discard stop.".into();
    s.tl_short = Some(">>".into());
    s.mcp_name = Some("route_auto".into());
    s.aliases = vec!["route_auto".into(), ">>".into()];
    s.keywords = vec!["route".into(), "autoroute".into(), "scope".into()];
    s.menu = Some("Route/Auto-route to target".into());
    s.example = Some("route.auto R12.1".into());
    s.params = vec![
        ParamSpec::optional_keep("target", ParamType::Text).doc("Target pad \"R12.1\" or point \"x,y\" in mm, for the active route. Give target or scope."),
        ParamSpec::optional_keep("scope", ParamType::Text).doc("What to auto-route: \"all\", \"net:NAME\", \"class:NAME\", \"connection:R1.1-R2.1\", \"component:U1\", \"area:X0,Y0,X1,Y1\" (mm, both ends inside) or \"selection\" (the selected pads and footprints)."),
        seconds(),
        ParamSpec::optional_keep("rip", ParamType::Bool).doc("With scope: allow ripping up other nets (default true)."),
        ParamSpec::optional_keep("rip_outside", ParamType::Bool).doc("With scope: let rip-up cross nets outside the scope (default false)."),
        on(),
        ParamSpec::optional_keep("hold", ParamType::Bool).doc("With scope: leave the routes on a branch, the board unchanged, until route.auto_keep or route.auto_discard (default false)."),
    ];
    let sel = r.selection();
    r.register(
        s,
        Box::new(move |e, p| match (opt(p, "target"), opt(p, "scope")) {
            (Some(_), Some(_)) => Reply::error("route.auto takes target or scope, not both"),
            (None, None) => Reply::error("route.auto needs a target (R12.1 or x,y) for the active route, or scope=all|net:..|class:..|connection:..|component:..|area:..|selection"),
            (Some(target), None) => match RUN_PARAMS.iter().find(|n| p.get(n).is_some()) {
                Some(n) => Reply::error(format!("route.auto: {n} applies to scope=, not to a target")),
                None => e.route_auto(target).unwrap_or_else(|err| Reply::error(err.0)),
            },
            (None, Some(scope)) => {
                let items = connections_of(e, sel.items());
                match RouteScope::parse(scope, &items) {
                    Ok(scope) => run(e, p, "route.auto", scope, p.bool("rip").unwrap_or(true), p.bool("rip_outside").unwrap_or(false)),
                    Err(why) => Reply::error(format!("route.auto: {why}")),
                }
            }
        }),
    )
}

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("route.selected", "Route Selected");
    s.description = "Route every missing connection of the selected pads, footprints or ratsnest lines, one after another in selection order, without ripping anything up, as one undoable change; report routed and failed counts.".into();
    s.mcp_name = Some("route_selected".into());
    s.aliases = vec!["route_selected".into()];
    s.keywords = vec!["route".into(), "autoroute".into(), "finish".into(), "selected".into()];
    s.menu = Some("Route/Route selected".into());
    s.example = Some("route.selected R1.1-R2.1 U1.3".into());
    s.context = Some(ContextSpec { selection: SelectionState::Any, ..Default::default() });
    s.params = vec![
        ParamSpec::optional_keep("items", ParamType::Text)
            .rest()
            .doc("Space- or comma-separated pads (\"U1.3\" or UUID), footprint UUIDs and ratsnest lines (\"R1.1-R2.1\"), in routing order (default: the current selection)."),
        seconds(),
        on(),
    ];
    let sel = r.selection();
    r.register(
        s,
        Box::new(move |e, p| {
            let items: Vec<String> = match opt(p, "items") {
                Some(list) => list.split(|c: char| c.is_whitespace() || c == ',').filter(|s| !s.is_empty()).map(String::from).collect(),
                None => connections_of(e, sel.items()),
            };
            run(e, p, "route.selected", RouteScope::Selection(items), false, false)
        }),
    )
}
