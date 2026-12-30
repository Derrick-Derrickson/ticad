//! DRC check trait, context, and registry (ARCH_DRC_001).

use ticad_geom::par::{one_task, par_items, Cancelled, NoCtx, TaskCtx};
use ticad_geom::{CopperIndex, Prim};
use ticad_model::{Board, NetId, Nm, Point, Rect};

use crate::checks::library::LibraryComparison;
use crate::checks::parity::NetlistParity;
use crate::config::DrcMode;
use crate::{sort_violations_in, waiver, Violation};

/// KiCad's DRC epsilon (ADVANCED_CFG m_DRCEpsilon = 0.5 µm): violations must exceed this.
pub const DRC_EPSILON: f64 = 500.0;

/// Edge of the square tiles the pairwise checks are scheduled in (nm, 5 mm).
pub const DRC_TILE: Nm = 5_000_000;

#[derive(Default, Clone, Debug)]
pub struct DrcOptions {
    pub skip_unconnected: bool,
    /// Restrict copper checks to items intersecting this region.
    pub region: Option<Rect>,
    /// Whether this run is an online (interactive) or batch check.
    pub mode: DrcMode,
}

/// Maps `f` over `items` as one task per item through `par_items` (results in item order). The
/// fan-out of every kernel in this crate goes through these helpers, never the pool.
pub(crate) fn fan<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    par_items(items, &NoCtx, |_, t, _| f(t)).expect("no cancellation")
}

/// `fan` for tasks that yield a list each, concatenated in item order.
pub(crate) fn fan_vecs<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> Vec<R> + Sync) -> Vec<R> {
    fan(items, f).into_iter().flatten().collect()
}

/// Maps `f` over contiguous index ranges of `0..len` (size `chunk`) through `ctx`, flattening in order.
#[track_caller]
pub(crate) fn par_chunks<R: Send>(
    len: usize,
    chunk: usize,
    ctx: &dyn TaskCtx,
    f: impl Fn(std::ops::Range<usize>) -> Vec<R> + Sync,
) -> Result<Vec<R>, Cancelled> {
    if len == 0 {
        return Ok(Vec::new());
    }
    let ranges: Vec<std::ops::Range<usize>> = (0..len).step_by(chunk).map(|s| s..(s + chunk).min(len)).collect();
    let parts = par_items(&ranges, ctx, |_, r, _| f(r.clone()))?;
    Ok(parts.into_iter().flatten().collect())
}

pub(crate) fn anchor(prims: &[Prim]) -> Point {
    match prims.first() {
        Some(p) => {
            let (a, b) = p.ends();
            Point::new(((a.x + b.x) / 2.0) as i64, ((a.y + b.y) / 2.0) as i64)
        }
        None => Point::ZERO,
    }
}

/// Spatial scope for a check run: `None` means the whole board.
pub type Region = Option<Rect>;

/// Granularity at which a check fans its work out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Unit {
    Tile,
    Net,
    /// One task per matched group or differential pair (see `net_check`).
    Group,
    Board,
}

/// Read-only inputs passed to every DRC check.
pub struct Ctx<'a> {
    pub board: &'a Board,
    pub index: &'a CopperIndex,
    pub options: &'a DrcOptions,
    pub gpu: Option<&'a ticad_gpu::CapsuleBroadphase>,
    /// Where the copper broad phase runs: with a dispatch table it goes through
    /// [`CopperPairs`](crate::broadphase_stage::CopperPairs), whatever `gpu` says.
    pub dispatch: Option<&'a ticad_gpu::Dispatch>,
    pub task: &'a dyn TaskCtx,
    pub library: Option<&'a LibraryComparison>,
    pub parity: Option<&'a NetlistParity>,
    pub conn: Option<&'a ticad_conn::Connectivity>,
    /// Optional net filter for `Unit::Net` checks, and for `Unit::Group` checks the groups with a
    /// member in it (`None` means all nets).
    pub nets: Option<&'a [NetId]>,
}

impl<'a> Ctx<'a> {
    /// Builds a context with no GPU broad phase and [`NoCtx`] as the task context.
    pub fn new(board: &'a Board, index: &'a CopperIndex, options: &'a DrcOptions) -> Self {
        Self { board, index, options, gpu: None, dispatch: None, task: &NoCtx, library: None, parity: None, conn: None, nets: None }
    }

    /// Attaches an optional GPU broad-phase accelerator.
    pub fn with_gpu(mut self, gpu: Option<&'a ticad_gpu::CapsuleBroadphase>) -> Self {
        self.gpu = gpu;
        self
    }

    /// Attaches an optional stage dispatch table for the copper broad phase.
    pub fn with_dispatch(mut self, dispatch: Option<&'a ticad_gpu::Dispatch>) -> Self {
        self.dispatch = dispatch;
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

    /// Attaches precomputed connectivity data.
    pub fn with_conn(mut self, conn: Option<&'a ticad_conn::Connectivity>) -> Self {
        self.conn = conn;
        self
    }

    /// Restricts `Unit::Net` checks to the given nets (`None` checks all nets).
    pub fn with_nets(mut self, nets: Option<&'a [NetId]>) -> Self {
        self.nets = nets;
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
            // Tile/Net/Group checks fan out internally across workers; run them one at a time so each
            // gets the pool, then fan out coarse Unit::Board checks in parallel.
            let mut out = Vec::with_capacity(enabled.len());
            let mut board_checks = Vec::new();
            for check in enabled {
                match check.unit() {
                    Unit::Tile | Unit::Net | Unit::Group => out.push(check.run_in(ctx, scope)?),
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

    /// Runs only the checks whose IDs are in `ids` and that are enabled for `ctx`, without
    /// post-filtering or sorting.
    pub fn run_selected_in(
        &self,
        ids: &[&str],
        ctx: &Ctx<'_>,
        scope: Region,
    ) -> Result<Vec<Violation>, Cancelled> {
        let cfg = crate::config::DrcConfig::from_board(ctx.board);
        let mut out = Vec::new();
        for id in ids {
            let Some(check) = self.checks.iter().find(|c| c.id() == *id) else {
                continue;
            };
            if check.enabled(ctx) && cfg.is_enabled(check.id(), ctx.options.mode) {
                out.extend(check.run_in(ctx, scope)?);
            }
        }
        Ok(out)
    }
}

pub fn run(b: &Board, idx: &CopperIndex, opt: &DrcOptions) -> Vec<Violation> {
    run_with(b, idx, opt, None)
}

/// Full DRC including the spatial index build.
pub fn run_board(b: &Board, opt: &DrcOptions) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    run(b, &idx, opt)
}

/// Full DRC; the copper-clearance search runs on the GPU when `gpu` is given.
pub fn run_with(b: &Board, idx: &CopperIndex, opt: &DrcOptions, gpu: Option<&ticad_gpu::CapsuleBroadphase>) -> Vec<Violation> {
    run_core(b, idx, opt, gpu, None, &NoCtx).expect("no cancellation")
}

/// Full DRC with precomputed library comparison results; the copper-clearance search runs on the
/// GPU when `gpu` is given.
pub fn run_with_library(
    b: &Board,
    idx: &CopperIndex,
    opt: &DrcOptions,
    gpu: Option<&ticad_gpu::CapsuleBroadphase>,
    library: Option<&LibraryComparison>,
) -> Vec<Violation> {
    run_core(b, idx, opt, gpu, library, &NoCtx).expect("no cancellation")
}

/// Full DRC (CPU) whose tile and rule tasks run through `ctx`: a scheduler's job runs each one
/// as a task of its scope, so an interactive job waits for at most one of them (ARCH_CORE_004,
/// T1.158). The result is the one `run` gives, whatever the context. Returns `Err(Cancelled)` if
/// the context cancels the run before every task ran.
pub fn run_in(b: &Board, idx: &CopperIndex, opt: &DrcOptions, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    run_core(b, idx, opt, None, None, ctx)
}

fn run_core(
    b: &Board,
    idx: &CopperIndex,
    opt: &DrcOptions,
    gpu: Option<&ticad_gpu::CapsuleBroadphase>,
    library: Option<&LibraryComparison>,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    let c = Ctx::new(b, idx, opt)
        .with_gpu(gpu)
        .with_library(library)
        .with_task(ctx);
    let mut violations = Registry::default_checks().run_in(&c, opt.region)?;
    waiver::apply_waivers(b, &mut violations);
    Ok(violations)
}

pub fn sizes(b: &Board) -> Vec<Violation> {
    let idx = CopperIndex::build(b);
    sizes_with_index(b, &idx)
}

/// Runs per-item size, annular ring, drill size, and aspect ratio checks using a prebuilt
/// [`CopperIndex`].
pub fn sizes_with_index(b: &Board, idx: &CopperIndex) -> Vec<Violation> {
    sizes_with_index_for_mode(b, idx, DrcMode::Batch)
}

/// Runs enabled per-item size, annular ring, drill size, and aspect ratio checks for `mode`.
pub fn sizes_with_index_for_mode(b: &Board, idx: &CopperIndex, mode: DrcMode) -> Vec<Violation> {
    sizes_with_index_for_mode_in(b, idx, mode, &NoCtx).expect("no cancellation")
}

/// Runs enabled per-item size, annular ring, drill size, and aspect ratio checks for `mode`
/// through `ctx`.
pub fn sizes_with_index_for_mode_in(
    b: &Board,
    idx: &CopperIndex,
    mode: DrcMode,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    let opt = DrcOptions { mode, ..Default::default() };
    let drc_ctx = Ctx::new(b, idx, &opt).with_task(ctx);
    Registry::default_checks().run_selected_in(
        &["track_width", "sizes", "annular_width", "drill_out_of_range", "aspect_ratio"],
        &drc_ctx,
        None,
    )
}
