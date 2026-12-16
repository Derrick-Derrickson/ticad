//! `route.complete` (REQ_RTE_023, ARCH_ROUTE_003): complete the active route to its target.
//!
//! The search and the replay are `Engine::route_auto` (tl `>>`, MCP `route_auto`), unchanged:
//! the planned path is replayed step by step through the strict rule checker and rolled back if
//! a step is rejected. This command adds the default target, the nearest pad of the active
//! connection, and a reply that says when no legal path exists, with the furthest point reached,
//! leaving the route session open.

use ticad_engine::command::Params;
use ticad_engine::{Engine, Reply};
use ticad_geom::ItemRef;
use ticad_model::units::fmt_mm;

use crate::{CommandSpec, ParamSpec, ParamType, Registry};

/// The pad the active route is heading for when no target is given: of the ratsnest edges of
/// the route's net that leave the cluster the route started on, the pad end nearest the head.
/// When the route did not start on copper, the nearest ratsnest pad of the net.
pub fn default_target(e: &Engine) -> Result<String, String> {
    let r = e.route.as_ref().ok_or("no active route (route.begin first)")?;
    let b = e.board().map_err(|x| x.0)?;
    let ix = e.item_index().map_err(|x| x.0)?;
    let conn = e.connectivity().map_err(|x| x.0)?;
    let cu = ix.copper();
    let cluster_of = |it: ItemRef| cu.items.iter().position(|c| c.item == it).map(|i| conn.cluster[i]);
    let start: Vec<u32> = cu
        .items
        .iter()
        .enumerate()
        .filter(|(_, c)| c.net == r.net && c.bbox.contains(r.start))
        .map(|(i, _)| conn.cluster[i])
        .collect();
    let mut ends: Vec<(ItemRef, ticad_model::Point)> = Vec::new();
    for edge in conn.ratsnest.iter().filter(|x| x.net == r.net) {
        let (ca, cb) = (cluster_of(edge.a_item), cluster_of(edge.b_item));
        if start.is_empty() {
            ends.extend([(edge.a_item, edge.a), (edge.b_item, edge.b)]);
        } else if ca.is_some_and(|c| start.contains(&c)) {
            ends.push((edge.b_item, edge.b));
        } else if cb.is_some_and(|c| start.contains(&c)) {
            ends.push((edge.a_item, edge.a));
        }
    }
    let best = ends
        .into_iter()
        .filter_map(|(it, p)| match it {
            ItemRef::Pad { fp, pad } if p != r.start => Some((p.dist(r.head), fp, pad)),
            _ => None,
        })
        .min_by(|x, y| x.0.total_cmp(&y.0));
    let (_, fp, pad) = best.ok_or_else(|| format!("net {} has no unrouted pad left to complete to: give a target", b.net_name(r.net)))?;
    let f = b.footprints.nth(fp as usize).ok_or("pad's footprint is missing")?;
    let p = f.pads.get(pad as usize).ok_or("pad is missing")?;
    Ok(format!("{}.{}", f.reference, p.number))
}

/// `route.complete [target]`.
pub fn complete(e: &mut Engine, target: Option<&str>) -> Reply {
    let target = match target.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => t.to_owned(),
        None => match default_target(e) {
            Ok(t) => t,
            Err(m) => return Reply::error(format!("route.complete: {m}")),
        },
    };
    let reply = match e.route_auto(&target) {
        Ok(r) => r,
        Err(x) => return Reply::error(format!("route.complete: {}", x.0)),
    };
    if !reply.is_error {
        return reply;
    }
    // No legal path: the route is as it was, still open.
    let Some(r) = e.route.as_ref() else { return reply };
    let why = reply.text.lines().next().unwrap_or_default().trim_start_matches("AUTO FAILED: ").to_owned();
    Reply::error(format!(
        "no legal path to {target}: {why}; furthest point reached {},{} mm on {} (the route head); the route stays open: route.to, route.complete with another target, or route.abort",
        fmt_mm(r.head.x),
        fmt_mm(r.head.y),
        r.layer
    ))
}

pub fn register(reg: &mut Registry) -> Result<(), String> {
    let mut s = CommandSpec::new("route.complete", "Complete Route");
    s.description = "Complete the active route to a pad or point, by default the nearest pad of its unrouted connection, along a legal path checked by the rule checker; when none exists, say so and keep the route open.".into();
    s.mcp_name = Some("route_complete".into());
    s.keywords = ["route", "complete", "auto", "finish", "connection", "target"].iter().map(|k| k.to_string()).collect();
    s.menu = Some("Route/Complete route".into());
    s.params = vec![ParamSpec::optional_keep("target", ParamType::Text)
        .doc("Target pad \"R12.1\" or point \"x,y\" in mm; empty for the nearest pad of the route's unrouted connection.")];
    s.example = Some("route.complete".into());
    reg.register(s, Box::new(|e: &mut Engine, p: &Params| complete(e, p.str("target"))))
}
