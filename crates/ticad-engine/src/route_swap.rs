//! Pin swap during routing (REQ_RTE_035, ARCH_ROUTE_003, ARCH_IO_005): the engine side.
//!
//! `route.swap_target` points the active route at the next equivalent pin of its target's swap
//! group. Heading for a pin other than the original needs the pins' nets exchanged, so the route
//! can end on that pin legally: the stage 2 pin swap (`eco::swap::plan_pin_swap`, which re-nets
//! the pads and their copper and records the swap for back-annotation) is applied at once,
//! inside an open session scope. Routing then goes on against the swapped board. Committing the
//! route closes the scope, so the swap and the route are one undo step; aborting the route, or
//! cycling back to the original pin, rolls the swap back. With the route option
//! `allow_pin_swap`, auto-routing to a pad in a swap group plans a path to each equivalent pin and
//! takes the cheapest.

use ticad_core::Op;
use ticad_route::retarget::{cheapest, connection_target, Candidate, SwapTargets};

use crate::eco::swap::{pin_swap_groups_for, plan_pin_swap};
use crate::{Engine, EngineError, Reply, R};

/// The equivalent targets of the active route, and the session scope holding the pin swap while
/// the route heads for a pin other than the original.
#[derive(Debug)]
pub struct RouteSwap {
    pub targets: SwapTargets,
    mark: Option<usize>,
    note: String,
}

impl Engine {
    /// The pins equivalent to pad `pad` (`REF.PAD`), original first; None when it is in no pin swap
    /// group.
    fn swap_targets_for(&self, pad: &str) -> R<Option<SwapTargets>> {
        let b = self.board()?;
        let (fi, pi) = b.find_pad(pad).ok_or_else(|| EngineError(format!("no pad '{pad}'")))?;
        let f = &b.footprints[fi];
        let number = &f.pads[pi].number;
        let nl = self.last_parsed_netlist()?;
        let groups = pin_swap_groups_for(f, nl.as_ref());
        let name = format!("{}.{}", f.reference, number);
        Ok(groups.iter().find(|g| g.contains(number)).and_then(|g| SwapTargets::new(&name, g)))
    }

    /// The pad (`REF.PAD`) the active route heads for: its connection's target.
    fn route_target_pad(&self) -> R<String> {
        let r = self.route.as_ref().ok_or_else(|| EngineError("no active route (route.begin first)".into()))?;
        let ix = self.item_index()?;
        let conn = self.connectivity()?;
        let b = self.board()?;
        let (fp, pad) = connection_target(ix.copper(), &conn, r)
            .ok_or_else(|| EngineError(format!("net {} has no unrouted pad left for this route", b.net_name(r.net))))?;
        let f = &b.footprints[fp as usize];
        Ok(format!("{}.{}", f.reference, f.pads[pad as usize].number))
    }

    /// Roll back the pin swap held for the active route, if any.
    fn undo_route_swap(&mut self) -> R<()> {
        if let Some(mark) = self.route_swap.as_mut().and_then(|s| s.mark.take()) {
            self.s_mut()?.abort_scope(mark);
            self.scene = None;
            self.invalidate_drc();
        }
        Ok(())
    }

    /// Apply the pin swap the active route's current target needs, in an open scope.
    fn apply_route_swap(&mut self) -> R<()> {
        let Some(s) = self.route_swap.as_ref() else { return Ok(()) };
        if !s.targets.is_swapped() {
            return Ok(());
        }
        let (orig, cur) = (s.targets.original().to_owned(), s.targets.current().to_owned());
        let snap = self.snapshot()?;
        let nl = self.last_parsed_netlist()?;
        let (ops, msg) = plan_pin_swap(&snap, nl.as_ref(), &orig, &cur)?;
        let mark = self.s_mut()?.begin_scope();
        if let Err(e) = self.apply(ops) {
            self.s_mut()?.abort_scope(mark);
            return Err(e);
        }
        if let Some(s) = self.route_swap.as_mut() {
            s.mark = Some(mark);
            s.note = msg;
        }
        Ok(())
    }

    /// `route.swap_target`: head the active route for the next pin equivalent to its target,
    /// exchanging the pins' nets (one swap at a time; back to the original after the last).
    pub fn route_swap_target(&mut self) -> R<Reply> {
        if self.route.is_none() {
            return Err(EngineError("no active route (route.begin first)".into()));
        }
        if self.route_swap.is_none() {
            let target = self.route_target_pad()?;
            let targets = self
                .swap_targets_for(&target)?
                .ok_or_else(|| EngineError(format!("{target} is in no pin swap group: it has no equivalent pin to route to")))?;
            self.route_swap = Some(RouteSwap { targets, mark: None, note: String::new() });
        }
        self.undo_route_swap()?;
        if let Some(s) = self.route_swap.as_mut() {
            s.targets.cycle();
        }
        self.apply_route_swap()?;
        let s = self.route_swap.as_ref().expect("set above");
        let all = s.targets.pads().join(", ");
        let text = if s.targets.is_swapped() {
            format!("target {} ({}); equivalent pins {all}; the swap commits with the route as one step", s.targets.current(), s.note)
        } else {
            format!("target {} (no swap); equivalent pins {all}", s.targets.current())
        };
        Ok(Reply::text(text))
    }

    /// With `allow_pin_swap`, the pin equivalent to `target` (`REF.PAD`) that the cheapest path
    /// reaches from the route head; its swap is applied. None when the target is in no swap
    /// group, no candidate is reachable, or the original is cheapest.
    pub(crate) fn pick_swap_target(&mut self, target: &str) -> R<Option<String>> {
        let Some(targets) = self.swap_targets_for(target)? else { return Ok(None) };
        let snap = self.snapshot()?;
        let nl = self.last_parsed_netlist()?;
        let ix = self.item_index()?;
        let b = &snap.board;
        // Each candidate's board: the original as it is, the others with their swap applied.
        let mut boards: Vec<(ticad_model::Board, ticad_geom::CopperIndex)> = Vec::new();
        let mut usable: Vec<usize> = Vec::new();
        for (i, pad) in targets.pads().iter().enumerate().skip(1) {
            let Ok((ops, _)) = plan_pin_swap(&snap, nl.as_ref(), targets.original(), pad) else { continue };
            let mut nb = (**b).clone();
            if ops.into_iter().map(|op: Op| ticad_core::ops::apply(&mut nb, op)).any(|r| r.is_err()) {
                continue;
            }
            let idx = ticad_geom::CopperIndex::build(&nb);
            boards.push((nb, idx));
            usable.push(i);
        }
        let place = |board: &ticad_model::Board, pad: &str| {
            board.find_pad(pad).map(|(fi, pi)| {
                let p = &board.footprints[fi].pads[pi];
                (p.pos, p.layers.copper())
            })
        };
        let mut cands: Vec<Candidate> = Vec::new();
        let mut which: Vec<usize> = Vec::new();
        if let Some((pos, layers)) = place(b, targets.original()) {
            cands.push(Candidate { board: b, idx: ix.copper(), target: pos, layers });
            which.push(0);
        }
        for ((nb, idx), &i) in boards.iter().zip(&usable) {
            if let Some((pos, layers)) = place(nb, &targets.pads()[i]) {
                cands.push(Candidate { board: nb, idx, target: pos, layers });
                which.push(i);
            }
        }
        let r = self.route.as_ref().ok_or_else(|| EngineError("no active route (route_begin first)".into()))?;
        let o = ticad_route::auto::AutoOptions { layers: self.auto_layers.clone(), ..Default::default() };
        let Some((k, _)) = cheapest(r, &cands, &o) else { return Ok(None) };
        let pick = which[k];
        if pick == 0 {
            return Ok(None);
        }
        let mut targets = targets;
        let chosen = targets.pads()[pick].clone();
        targets.select(&chosen);
        self.route_swap = Some(RouteSwap { targets, mark: None, note: String::new() });
        self.apply_route_swap()?;
        Ok(Some(chosen))
    }

    /// Close the pin swap scope after the route committed: swap and route become one undo step.
    pub(crate) fn finish_route_swap(&mut self) -> R<Option<String>> {
        let Some(s) = self.route_swap.take() else { return Ok(None) };
        if s.mark.is_some() {
            self.s_mut()?.end_scope(&format!("Route with pin swap {} <-> {}", s.targets.original(), s.targets.current()));
            return Ok(Some(s.note));
        }
        Ok(None)
    }

    /// Drop the pin swap of an abandoned route, restoring the pins' nets.
    pub(crate) fn drop_route_swap(&mut self) -> R<()> {
        self.undo_route_swap()?;
        self.route_swap = None;
        Ok(())
    }
}
