//! Thin wrappers registering Stage 1 DRC checks without altering their logic.

use ticad_geom::par::Cancelled;

use crate::check::{Check, Ctx, Region, Registry, Unit};
use crate::Violation;

pub use crate::checks::clearance::CopperClearanceCheck;
pub use crate::checks::edge::{EdgeClearanceCheck, SilkEdgeClearanceCheck};
pub use crate::checks::holes::{HoleClearanceCheck, HoleToHoleCheck};
pub use crate::checks::pour::StarvedThermalsCheck;

/// Via diameter check.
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

/// Registers all legacy Stage 1 checks.
pub fn register(reg: &mut Registry) {
    reg.register(SizesCheck);
}
