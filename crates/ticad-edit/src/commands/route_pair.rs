//! Differential pair routing: `route.pair` (T3.065, REQ_RTE_046, REQ_RTE_047, ARCH_ROUTE_004),
//! which only starts the pair (the following steps are the verbs of single-track routing), and
//! `route.pair_set` (T3.128, REQ_RTE_048), which sets its dimensions. A command ID has one dot
//! (`<group>.<action>`), so the plan's `route.pair.set` is its alias.

use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::Reply;
use ticad_route::PairOverride;

pub fn register(r: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("route.pair", "Route Differential Pair");
    s.description = "Start routing both nets of a differential pair together at a pad of either net, at the pair rule's width and gap; route_to (a point, or a pad of the pair to finish on it and its partner), route_via (a coupled via pair), route_undo, route_commit and route_abort then act on the pair, in the walkaround and shove modes too.".into();
    s.keywords = vec!["route".into(), "differential".into(), "pair".into(), "diff".into(), "coupled".into()];
    s.menu = Some("Route/Differential pair".into());
    s.mcp_name = Some("route_pair".into());
    s.example = Some("route.pair U1.1".into());
    s.params = vec![
        ParamSpec::required("from", ParamType::Text).doc("A pad of the pair, \"U3.7\"; the partner pad of the other net is found by itself."),
        ParamSpec::optional_keep("layer", ParamType::Text).doc("Starting copper layer (default F.Cu when both pads are on it)."),
    ];
    r.register(
        s,
        Box::new(|e, p| {
            let layer = p.str("layer").filter(|l| !l.is_empty());
            e.route_pair(p.str("from").unwrap_or(""), layer).unwrap_or_else(|err| Reply::error(err.0))
        }),
    )?;

    let mut set = CommandSpec::new("route.pair_set", "Set Differential Pair Dimensions");
    set.description = "Set the width, gap and via gap of the differential pair being routed, within the limits of its rules, from the next step until the route ends, or report them and their ranges.".into();
    set.keywords = vec!["route".into(), "differential".into(), "pair".into(), "width".into(), "gap".into(), "via".into()];
    set.menu = Some("Route/Differential pair dimensions".into());
    set.mcp_name = Some("route_pair_set".into());
    set.aliases = vec!["route.pair.set".into()];
    set.example = Some("route.pair_set width=0.2 gap=0.25".into());
    set.params = vec![
        ParamSpec::optional_keep("width", ParamType::Length).unit("mm").doc("Track width of both legs in mm (default: unchanged)."),
        ParamSpec::optional_keep("gap", ParamType::Length).unit("mm").doc("Edge-to-edge gap between the legs in mm (default: unchanged)."),
        ParamSpec::optional_keep("via_gap", ParamType::Length).unit("mm").doc("Edge-to-edge gap between the two vias of a via pair in mm (default: unchanged)."),
    ];
    r.register(
        set,
        Box::new(|e, p| {
            let change = PairOverride { width: p.length("width"), gap: p.length("gap"), via_gap: p.length("via_gap") };
            e.route_pair_set(change).unwrap_or_else(|err| Reply::error(err.0))
        }),
    )
}
