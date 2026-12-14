//! Pin swap during routing (REQ_RTE_035, ARCH_ROUTE_003, ARCH_IO_005): the router side.
//!
//! When the pad a route is heading for belongs to a pin swap group, the other pins of the group
//! are equivalent targets. [`SwapTargets`] holds them, original first, and cycles through them;
//! [`connection_target`] finds the pad the active route is heading for; [`cheapest`] plans a path
//! to each candidate (each on its own board, with that pin swap applied) and picks the cheapest.
//! The swap itself (re-netting the pads and their copper, the back-annotation record) is the
//! stage 2 swap, applied by the engine.

use ticad_geom::{CopperIndex, ItemRef};
use ticad_model::{Board, LayerSet, Point};

use crate::auto::{plan, AutoOptions, Step};
use crate::Route;

/// The equivalent target pins of a connection: the original target and the other pins of its
/// swap group, as `REF.PAD`, and which of them the route now heads for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwapTargets {
    pads: Vec<String>,
    at: usize,
}

impl SwapTargets {
    /// The targets for `original` (`REF.PAD`) whose swap group holds the pad numbers `group`, or
    /// None when the group holds no other pin.
    pub fn new(original: &str, group: &[String]) -> Option<SwapTargets> {
        let (reference, number) = original.split_once('.')?;
        let mut pads = vec![original.to_owned()];
        for n in group {
            let p = format!("{reference}.{n}");
            if n != number && !pads.contains(&p) {
                pads.push(p);
            }
        }
        (pads.len() > 1).then_some(SwapTargets { pads, at: 0 })
    }

    /// The pad the route heads for now.
    pub fn current(&self) -> &str {
        &self.pads[self.at]
    }

    /// The connection's own target.
    pub fn original(&self) -> &str {
        &self.pads[0]
    }

    /// All targets, the original first.
    pub fn pads(&self) -> &[String] {
        &self.pads
    }

    /// Whether the route heads for a pin other than the original (a swap is needed).
    pub fn is_swapped(&self) -> bool {
        self.at != 0
    }

    /// Head for the next equivalent pin, back to the original after the last.
    pub fn cycle(&mut self) -> &str {
        self.at = (self.at + 1) % self.pads.len();
        self.current()
    }

    /// Head for pin `pad`; false when it is not one of the targets.
    pub fn select(&mut self, pad: &str) -> bool {
        match self.pads.iter().position(|p| p == pad) {
            Some(i) => {
                self.at = i;
                true
            }
            None => false,
        }
    }
}

/// The pad the active route is heading for: of the ratsnest edges of the route's net that leave
/// the cluster the route started on, the pad end nearest the head, as `(footprint, pad)`.
pub fn connection_target(idx: &CopperIndex, conn: &ticad_conn::Connectivity, route: &Route) -> Option<(u32, u32)> {
    let cluster_of = |it: ItemRef| idx.items.iter().position(|c| c.item == it).map(|i| conn.cluster[i]);
    let start: Vec<u32> = idx
        .items
        .iter()
        .enumerate()
        .filter(|(_, c)| c.net == route.net && c.bbox.contains(route.start))
        .map(|(i, _)| conn.cluster[i])
        .collect();
    let mut best: Option<(f64, u32, u32)> = None;
    for e in conn.ratsnest.iter().filter(|e| e.net == route.net) {
        let ends = if start.is_empty() {
            vec![(e.a_item, e.a), (e.b_item, e.b)]
        } else if cluster_of(e.a_item).is_some_and(|c| start.contains(&c)) {
            vec![(e.b_item, e.b)]
        } else if cluster_of(e.b_item).is_some_and(|c| start.contains(&c)) {
            vec![(e.a_item, e.a)]
        } else {
            Vec::new()
        };
        for (it, p) in ends {
            if let ItemRef::Pad { fp, pad } = it
                && p != route.start
            {
                let d = p.dist(route.head);
                if best.is_none_or(|(bd, _, _)| d < bd) {
                    best = Some((d, fp, pad));
                }
            }
        }
    }
    best.map(|(_, fp, pad)| (fp, pad))
}

/// One candidate target for [`cheapest`]: the board as it would be with the candidate's pin swap
/// applied, its copper index, and the target pad's position and copper layers.
pub struct Candidate<'a> {
    pub board: &'a Board,
    pub idx: &'a CopperIndex,
    pub target: Point,
    pub layers: LayerSet,
}

/// The cost of a planned path: its length plus `via_cost` per via.
pub fn path_cost(start: Point, steps: &[Step], o: &AutoOptions) -> f64 {
    let mut at = start;
    let mut cost = 0.0;
    for s in steps {
        match s {
            Step::To(p) => {
                cost += at.dist(*p);
                at = *p;
            }
            Step::Via(_) => cost += o.via_cost,
        }
    }
    cost
}

/// Plan a path from the route's head to each candidate and return the index of the cheapest
/// with its steps; None when no candidate can be reached. Ties go to the earlier candidate (the
/// original target first).
pub fn cheapest(route: &Route, candidates: &[Candidate], o: &AutoOptions) -> Option<(usize, Vec<Step>)> {
    let mut best: Option<(f64, usize, Vec<Step>)> = None;
    for (i, c) in candidates.iter().enumerate() {
        let Ok(steps) = plan(c.board, c.idx, route, c.target, c.layers, o) else { continue };
        let cost = path_cost(route.head, &steps, o);
        if best.as_ref().is_none_or(|(bc, _, _)| cost < *bc) {
            best = Some((cost, i, steps));
        }
    }
    best.map(|(_, i, s)| (i, s))
}
