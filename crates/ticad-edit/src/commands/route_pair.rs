//! Differential pair routing: `route.pair` (T3.065, REQ_RTE_046, REQ_RTE_047, ARCH_ROUTE_004).
//! It only starts the pair; the following steps are the verbs of single-track routing.

use crate::{CommandSpec, ParamSpec, ParamType, Registry};
use ticad_engine::Reply;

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
    )
}
