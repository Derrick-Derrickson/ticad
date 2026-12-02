//! Thin wrappers registering Stage 1 DRC checks without altering their logic.

use ticad_geom::par::{one_task, Cancelled};
use ticad_model::Nm;

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::{par_chunks, DrcOptions, Violation};

pub use crate::checks::clearance::CopperClearanceCheck;

/// Copper-to-board-edge clearance.
pub struct EdgeClearanceCheck;

impl Check for EdgeClearanceCheck {
    fn id(&self) -> &'static str {
        "copper_edge_clearance"
    }

    fn unit(&self) -> Unit {
        Unit::Tile
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        let opts = DrcOptions { region: scope, ..ctx.options.clone() };
        crate::edge_clearance_in(ctx.board, ctx.index, &opts, ctx.task)
    }
}

/// Track width, via diameter, annular width, and drill-out-of-range checks.
pub struct SizesCheck;

impl Check for SizesCheck {
    fn id(&self) -> &'static str {
        "sizes"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        crate::sizes_in(ctx.board, ctx.task)
    }
}

/// Hole-to-hole clearance.
pub struct HoleToHoleCheck;

impl Check for HoleToHoleCheck {
    fn id(&self) -> &'static str {
        "hole_to_hole"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        crate::hole_to_hole_in(ctx.board, ctx.task)
    }
}

/// Starved thermal reliefs on zone-connected pads.
pub struct StarvedThermalsCheck;

impl Check for StarvedThermalsCheck {
    fn id(&self) -> &'static str {
        "starved_thermal"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, _scope: Region) -> Vec<Violation> {
        crate::starved_thermals(ctx.board)
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        one_task(ctx.task, || crate::starved_thermals(ctx.board))
    }
}

/// Silkscreen-to-edge and silkscreen-over-copper checks.
pub struct SilkscreenCheck;

impl Check for SilkscreenCheck {
    fn id(&self) -> &'static str {
        "silkscreen"
    }

    fn unit(&self) -> Unit {
        Unit::Board
    }

    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    fn run_in(&self, ctx: &Ctx<'_>, _scope: Region) -> Result<Vec<Violation>, Cancelled> {
        let mut out = crate::silk::silk_edge_clearance_in(ctx.board, ctx.task)?;
        out.extend(crate::silk::silk_over_copper_in(ctx.board, ctx.task)?);
        Ok(out)
    }
}

/// Unconnected items (ratsnest).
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
        let unconnected = if ctx.task.scheduled() {
            ticad_conn::ratsnest_in(ctx.board, ctx.index, ctx.task)?
        } else {
            ticad_conn::compute(ctx.board, ctx.index).ratsnest
        };
        par_chunks(unconnected.len(), 2000, ctx.task, |r| {
            unconnected[r]
                .iter()
                .map(|e| {
                    Violation::new(
                        ctx.board,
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
}

/// Registers all legacy Stage 1 checks.
pub fn register(reg: &mut Registry) {
    reg.register(EdgeClearanceCheck);
    reg.register(SizesCheck);
    reg.register(HoleToHoleCheck);
    reg.register(StarvedThermalsCheck);
    reg.register(SilkscreenCheck);
    reg.register(UnconnectedItemsCheck);
}
