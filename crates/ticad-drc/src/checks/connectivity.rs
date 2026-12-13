//! Connectivity DRC checks: unrouted connections, shorts, and net-tie exemptions
//! (REQ_RUL_103, REQ_RUL_105, REQ_RUL_106).
//!
//! Unrouted connections (`unconnected_items`) are produced here from the connectivity graph.
//! Shorting items (`shorting_items`) and net-tie exemptions are evaluated in
//! [`crate::checks::clearance::CopperClearanceCheck`] during the tiled copper broad-phase and
//! deduplicated per item pair so each short is reported once.

use ticad_geom::par::{Cancelled, NoCtx, TaskCtx};
use ticad_geom::CopperIndex;
use ticad_model::{Board, NetId, Nm};

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, Violation};

/// Unconnected items (ratsnest): reports every unrouted connection with its endpoints.
pub struct UnconnectedItemsCheck;

impl Check for UnconnectedItemsCheck {
    fn id(&self) -> &'static str {
        "unconnected_items"
    }

    fn unit(&self) -> Unit {
        Unit::Net
    }

    fn enabled(&self, ctx: &Ctx<'_>) -> bool {
        !ctx.options.skip_unconnected
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        unconnected_items_for_nets_in(ctx.board, ctx.index, ctx.conn, ctx.nets, ctx.task)
    }
}

/// Registers connectivity DRC checks.
pub fn register(reg: &mut Registry) {
    reg.register(UnconnectedItemsCheck);
}

/// Returns one `unconnected_items` violation per unrouted ratsnest edge, with its endpoints.
pub fn unconnected_items(b: &Board, idx: &CopperIndex) -> Vec<Violation> {
    unconnected_items_in(b, idx, &NoCtx).expect("no cancellation")
}

pub(crate) fn unconnected_items_in(
    b: &Board,
    idx: &CopperIndex,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    unconnected_items_for_nets_in(b, idx, None, None, ctx)
}

fn unconnected_items_for_nets_in(
    b: &Board,
    idx: &CopperIndex,
    precomputed: Option<&ticad_conn::Connectivity>,
    nets: Option<&[NetId]>,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    if nets.is_some_and(<[NetId]>::is_empty) {
        return Ok(Vec::new());
    }
    let owned_unconnected;
    let unconnected = match precomputed {
        Some(conn) => &conn.ratsnest,
        None => {
            owned_unconnected = if ctx.scheduled() {
                ticad_conn::ratsnest_in(b, idx, ctx)?
            } else {
                ticad_conn::compute(b, idx).ratsnest
            };
            &owned_unconnected
        }
    };
    par_chunks(unconnected.len(), 2000, ctx, |r| {
        unconnected[r]
            .iter()
            .filter(|e| nets.is_none_or(|n| n.contains(&e.net)))
            .map(|e| {
                Violation::new(
                    b,
                    "unconnected_items",
                    "unconnected items",
                    vec![e.a_item, e.b_item],
                    e.a,
                    None,
                    None,
                    Some(e.length as Nm),
                )
            })
            .collect()
    })
}
