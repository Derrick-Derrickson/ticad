//! Routing bundles (REQ_RTE_055): edit the planned channels and route member nets through a
//! channel.
//!
//! The walkaround router takes members one at a time in bundle order, confined to the channel, and
//! rips nothing up. Routing keeps a member whole or not at all. If one connection of a member does
//! not fit, the report names the member and the commit holds no new copper for that member.

use crate::auto::Corridor;
use crate::finish::{auto_opts_for, route_edge_with, FinishOptions};
use crate::Route;
use ticad_core::ops::{BoardPart, Op};
use ticad_geom::{CopperIndex, Prim};
use ticad_model::bundle::Bundle;
use ticad_model::*;
use ticad_rules::stored;

/// The spacing at which [`inside`] samples a track.
const SAMPLE: Nm = 50_000;

fn set(bundles: Vec<Bundle>) -> Vec<Op> {
    vec![Op::SetBoardPart(BoardPart::Bundles(bundles))]
}

fn position(b: &Board, name: &str) -> Result<usize, String> {
    b.bundles.iter().position(|x| x.name == name).ok_or_else(|| format!("unknown bundle '{name}'"))
}

/// Return the operations that add `bundle`.
pub fn add(b: &Board, bundle: Bundle) -> Result<Vec<Op>, String> {
    bundle.validate(b)?;
    if position(b, &bundle.name).is_ok() {
        return Err(format!("bundle '{}' already exists", bundle.name));
    }
    let mut next = b.bundles.clone();
    next.push(bundle);
    Ok(set(next))
}

/// Return the operations that replace the bundle `name` with `bundle`, including a rename. The
/// list is empty when nothing differs.
pub fn edit(b: &Board, name: &str, bundle: Bundle) -> Result<Vec<Op>, String> {
    let i = position(b, name)?;
    if b.bundles[i] == bundle {
        return Ok(Vec::new());
    }
    bundle.validate(b)?;
    if bundle.name != name && position(b, &bundle.name).is_ok() {
        return Err(format!("bundle '{}' already exists", bundle.name));
    }
    let mut next = b.bundles.clone();
    next[i] = bundle;
    Ok(set(next))
}

/// Return the operations that remove the bundle `name`. Routed copper stays on the board.
pub fn remove(b: &Board, name: &str) -> Result<Vec<Op>, String> {
    let i = position(b, name)?;
    let mut next = b.bundles.clone();
    next.remove(i);
    Ok(set(next))
}

/// This type reports the result of routing a bundle.
#[derive(Debug, Default)]
pub struct BundleRouted {
    /// The new copper, as the operations of one commit.
    pub ops: Vec<Op>,
    /// Members routed now.
    pub routed: Vec<String>,
    /// Members with no missing connection.
    pub connected: Vec<String>,
    /// Each member that did not fit, with the reason.
    pub unrouted: Vec<(String, String)>,
}

/// Route the members of the bundle `name` through the channel in bundle order.
pub fn route(b: &Board, name: &str) -> Result<BundleRouted, String> {
    let bundle = &b.bundles[position(b, name)?];
    bundle.check_shape()?;
    let corridor = Corridor { points: bundle.points.clone(), width: bundle.width };
    let rules = stored::stored_rules(b);
    let layers = (!bundle.layers.is_empty()).then(|| bundle.layers.clone());
    let options = FinishOptions { layers, ..Default::default() };
    let mut work = b.clone();
    let mut done = BundleRouted::default();
    for net_name in &bundle.nets {
        let Some(net) = work.net(net_name) else {
            done.unrouted.push((net_name.clone(), "the board has no such net".into()));
            continue;
        };
        let mut ao = auto_opts_for(&options, &work, &rules, net);
        ao.corridor = Some(corridor.clone());
        let mut member = work.clone();
        let mut ops = Vec::new();
        let mut missing = usize::MAX;
        let failure = loop {
            let mut edges = ticad_conn::ratsnest(&member).into_iter().filter(|e| e.net == net);
            let Some(e) = edges.next() else { break None };
            // A track that joins nothing would leave the member open and this loop running.
            let left = 1 + edges.count();
            if left >= missing {
                break Some(format!("{} -> {}: the new track did not join the connection", e.a, e.b));
            }
            missing = left;
            let idx = CopperIndex::build(&member);
            match route_edge_with(&member, &idx, &e, &ao) {
                Ok(r) if !inside(&corridor, &r) => break Some(format!("{} -> {}: the path left the corridor", e.a, e.b)),
                Ok(r) => {
                    for t in &r.tracks {
                        member.tracks.push(t.clone());
                    }
                    for v in &r.vias {
                        member.vias.push(v.clone());
                    }
                    for g in &r.groups {
                        member.groups.push(g.clone());
                    }
                    ops.extend(r.commit_ops());
                }
                Err(why) => break Some(format!("{} -> {}: {why}", e.a, e.b)),
            }
        };
        match failure {
            Some(why) => done.unrouted.push((net_name.clone(), why)),
            None if ops.is_empty() => done.connected.push(net_name.clone()),
            None => {
                done.routed.push(net_name.clone());
                done.ops.extend(ops);
                work = member;
            }
        }
    }
    Ok(done)
}

/// Report whether all copper of `r` lies inside the channel. The search keeps grid cells inside.
/// This check also covers copper that the route session adds between cells.
pub(crate) fn inside(corridor: &Corridor, r: &Route) -> bool {
    let tracks = r.tracks.iter().all(|t| {
        ticad_geom::index::track_prims(t).iter().all(|p| match p {
            Prim::Cap { a, b, .. } => {
                let steps = ((b.x - a.x).hypot(b.y - a.y) / SAMPLE as f64).ceil().max(1.0) as u32;
                (0..=steps).all(|k| {
                    let s = f64::from(k) / f64::from(steps);
                    let at = Point::new((a.x + (b.x - a.x) * s).round() as Nm, (a.y + (b.y - a.y) * s).round() as Nm);
                    corridor.holds(at, t.width)
                })
            }
            _ => true,
        })
    });
    tracks && r.vias.iter().all(|v| corridor.holds(v.pos, v.size))
}
