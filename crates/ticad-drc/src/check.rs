//! DRC check trait, context, and registry (ARCH_DRC_001).

use ticad_geom::par::{one_task, par_items, Cancelled, NoCtx, TaskCtx};
use ticad_geom::CopperIndex;
use ticad_model::{Board, Rect};

use crate::checks::library::LibraryComparison;
use crate::checks::parity::NetlistParity;
use crate::{sort_violations_in, DrcOptions, Violation};

/// Spatial scope for a check run: `None` means the whole board.
pub type Region = Option<Rect>;

/// Granularity at which a check fans its work out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unit {
    Tile,
    Net,
    Board,
}

/// Read-only inputs passed to every DRC check.
pub struct Ctx<'a> {
    pub board: &'a Board,
    pub index: &'a CopperIndex,
    pub options: &'a DrcOptions,
    pub gpu: Option<&'a ticad_gpu::CapsuleBroadphase>,
    pub task: &'a dyn TaskCtx,
    pub library: Option<&'a LibraryComparison>,
    pub parity: Option<&'a NetlistParity>,
}

impl<'a> Ctx<'a> {
    /// Builds a context with no GPU broad phase and [`NoCtx`] as the task context.
    pub fn new(board: &'a Board, index: &'a CopperIndex, options: &'a DrcOptions) -> Self {
        Self { board, index, options, gpu: None, task: &NoCtx, library: None, parity: None }
    }

    /// Attaches an optional GPU broad-phase accelerator.
    pub fn with_gpu(mut self, gpu: Option<&'a ticad_gpu::CapsuleBroadphase>) -> Self {
        self.gpu = gpu;
        self
    }

    /// Attaches a scheduler or cancellation [`TaskCtx`].
    pub fn with_task(mut self, task: &'a dyn TaskCtx) -> Self {
        self.task = task;
        self
    }

    /// Attaches precomputed library footprint comparison data.
    pub fn with_library(mut self, library: Option<&'a LibraryComparison>) -> Self {
        self.library = library;
        self
    }

    /// Attaches precomputed netlist parity comparison data.
    pub fn with_parity(mut self, parity: Option<&'a NetlistParity>) -> Self {
        self.parity = parity;
        self
    }
}

/// A single DRC check registered in [`Registry`].
pub trait Check: Sync {
    /// Stable identifier of this check.
    fn id(&self) -> &'static str;

    /// Unit of parallelism for this check.
    fn unit(&self) -> Unit;

    /// Runs the check over `scope`.
    fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation>;

    /// Runs the check over `scope`, respecting cancellation and scheduling via `ctx.task`.
    fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        if ctx.task.cancelled() {
            return Err(Cancelled);
        }
        Ok(self.run(ctx, scope))
    }

    /// Whether this check should run for `ctx`.
    fn enabled(&self, _ctx: &Ctx<'_>) -> bool {
        true
    }
}

/// Ordered registry of DRC checks.
#[derive(Default)]
pub struct Registry {
    checks: Vec<Box<dyn Check>>,
}

impl Registry {
    /// Creates an empty check registry.
    pub fn new() -> Self {
        Self { checks: Vec::new() }
    }

    /// Creates a registry populated with all built-in DRC checks.
    pub fn default_checks() -> Self {
        let mut reg = Self::new();
        crate::checks::register(&mut reg);
        reg
    }

    /// Registers a check.
    pub fn register<C: Check + 'static>(&mut self, check: C) {
        self.checks.push(Box::new(check));
    }

    /// Returns all registered checks in registration order.
    pub fn checks(&self) -> &[Box<dyn Check>] {
        &self.checks
    }

    /// Returns the IDs of all registered checks in registration order.
    pub fn ids(&self) -> Vec<&'static str> {
        self.checks.iter().map(|c| c.id()).collect()
    }

    /// Runs all enabled checks and returns violations sorted by the stable key.
    pub fn run(&self, ctx: &Ctx<'_>, scope: Region) -> Vec<Violation> {
        self.run_in(ctx, scope).expect("no cancellation")
    }

    /// Runs all enabled checks through `ctx.task`, returning `Err(Cancelled)` if cancelled.
    pub fn run_in(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        let enabled = self.enabled_checks(ctx);
        let parts: Vec<Vec<Violation>> = if ctx.task.scheduled() {
            // Tile/Net checks fan out internally across workers; run them one at a time so each
            // gets the pool, then fan out coarse Unit::Board checks in parallel.
            let mut out = Vec::with_capacity(enabled.len());
            let mut board_checks = Vec::new();
            for check in enabled {
                match check.unit() {
                    Unit::Tile | Unit::Net => out.push(check.run_in(ctx, scope)?),
                    Unit::Board => board_checks.push(check),
                }
            }
            if !board_checks.is_empty() {
                let board_parts =
                    par_items(&board_checks, ctx.task, |_, check, _| check.run_in(ctx, scope))?;
                for part in board_parts {
                    out.push(part?);
                }
            }
            out
        } else {
            let results = par_items(&enabled, ctx.task, |_, check, _| check.run_in(ctx, scope))?;
            results.into_iter().collect::<Result<Vec<_>, Cancelled>>()?
        };
        Self::finish_run(ctx, scope, parts)
    }

    /// Runs all enabled checks sequentially in registration order (the pre-tuning scheduled order).
    #[doc(hidden)]
    pub fn run_sequential(&self, ctx: &Ctx<'_>, scope: Region) -> Result<Vec<Violation>, Cancelled> {
        let enabled = self.enabled_checks(ctx);
        let mut parts = Vec::with_capacity(enabled.len());
        for check in enabled {
            parts.push(check.run_in(ctx, scope)?);
        }
        Self::finish_run(ctx, scope, parts)
    }

    fn enabled_checks(&self, ctx: &Ctx<'_>) -> Vec<&dyn Check> {
        let cfg = crate::config::DrcConfig::from_board(ctx.board);
        self.checks
            .iter()
            .map(|c| c.as_ref())
            .filter(|c| c.enabled(ctx) && cfg.is_enabled(c.id(), ctx.options.mode))
            .collect()
    }

    fn finish_run(
        ctx: &Ctx<'_>,
        scope: Region,
        parts: Vec<Vec<Violation>>,
    ) -> Result<Vec<Violation>, Cancelled> {
        let mut out = one_task(ctx.task, move || {
            let mut out: Vec<Violation> = parts.into_iter().flatten().collect();
            crate::config::filter_and_stamp(ctx.board, ctx.options.mode, &mut out);
            if let Some(region) = scope {
                out.retain(|v| region.contains(v.pos));
            }
            out
        })?;

        sort_violations_in(ctx.board, &mut out, ctx.task)?;
        Ok(out)
    }
}
