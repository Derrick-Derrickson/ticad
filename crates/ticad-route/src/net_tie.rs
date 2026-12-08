//! Net-tie awareness for interactive routing step checks (REQ_RTE_034).
//!
//! Reads the footprint's `net_tie_groups` (the same data `ticad-drc` uses for short exemptions)
//! so a route on one tied net may enter and end on another pad of the same tie group without
//! being rejected as a short.

use ticad_geom::{CopperItem, ItemRef};
use ticad_model::{Board, NetId};

/// Returns `true` if `pad_idx` of `fp_idx` may be connected to by a route on `route_net`.
///
/// A pad is connectable if it already belongs to `route_net`, or if it belongs to a
/// `net_tie_groups` entry on its footprint that also contains a pad on `route_net`.
pub fn pad_connectable_from(b: &Board, fp_idx: usize, pad_idx: usize, route_net: NetId) -> bool {
    if route_net.is_none() || fp_idx >= b.footprints.len() {
        return false;
    }
    let fp = &b.footprints[fp_idx];
    let Some(pad) = fp.pads.get(pad_idx) else {
        return false;
    };
    if pad.net == route_net {
        return true;
    }
    if fp.net_tie_groups.is_empty() {
        return false;
    }
    fp.net_tie_groups.iter().any(|group| {
        group.iter().any(|n| n == &pad.number)
            && fp
                .pads
                .iter()
                .any(|other| other.net == route_net && group.iter().any(|n| n == &other.number))
    })
}

/// Returns `true` if `it` is a non-hole copper item connectable from `route_net`,
/// including pads in a net-tie group shared with `route_net`.
pub fn copper_item_connectable_from(b: &Board, it: &CopperItem, route_net: NetId) -> bool {
    if it.hole_only {
        return false;
    }
    if it.has_net(route_net) {
        return true;
    }
    if let ItemRef::Pad { fp, pad } = it.item {
        return pad_connectable_from(b, fp as usize, pad as usize, route_net);
    }
    false
}
