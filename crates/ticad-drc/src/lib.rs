//! Native DRC engine.
//!
//! Checks (KiCad violation type names in brackets):
//! copper clearance [clearance], shorts [shorting_items], crossing tracks
//! [tracks_crossing], board-edge clearance [copper_edge_clearance], track width
//! [track_width], via diameter [via_diameter], annular ring [annular_width],
//! minimum hole [drill_out_of_range], hole-to-hole [hole_to_hole], unconnected
//! [unconnected_items].

pub mod batch;
pub mod check;
pub mod checks;
pub mod config;
pub mod findings;
pub mod report;
pub mod rules;
pub use ticad_rules::Resolver;
pub use checks::silk;
pub mod violation;
pub mod waiver;

pub use batch::{parse_report_mode, ReportMode};
pub use report::{parse_report_format, report, DrcResults, ReportFormat, ReportViolation};
pub use checks::clearance::{
    copper_clearance, copper_clearance_gpu, copper_clearance_gpu_caps, copper_clearance_in,
    copper_clearance_with_tile,
};
pub use checks::holes::{hole_to_hole, hole_to_hole_in, holes};
pub use checks::pour::starved_thermals;
pub use config::{DrcConfig, DrcMode, EnableState};
pub use violation::{describe, fmt_mm_readout, item_uuid, Severity, Violation, ViolationKey, ViolationState};
pub(crate) use violation::sort_violations_in;

use ticad_geom::par::{par_items, Cancelled, NoCtx, TaskCtx};
use ticad_geom::prim::P;
use ticad_geom::{CopperIndex, ItemRef, Prim};
use ticad_model::*;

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
/// fan-out of every kernel in this crate goes through these three helpers, never the pool.
pub(crate) fn fan<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    par_items(items, &NoCtx, |_, t, _| f(t)).expect("no cancellation")
}

/// `fan` for tasks that yield at most one result each, flattened in item order.
pub(crate) fn fan_some<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> Option<R> + Sync) -> Vec<R> {
    fan(items, f).into_iter().flatten().collect()
}

/// `fan` for tasks that yield a list each, concatenated in item order.
pub(crate) fn fan_vecs<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> Vec<R> + Sync) -> Vec<R> {
    fan(items, f).into_iter().flatten().collect()
}

/// Maps `f` over contiguous index ranges of `0..len` (size `chunk`) through `ctx`, flattening in order.
#[track_caller]
pub(crate) fn par_chunks<R: Send>(len: usize, chunk: usize, ctx: &dyn TaskCtx, f: impl Fn(std::ops::Range<usize>) -> Vec<R> + Sync) -> Result<Vec<R>, Cancelled> {
    if len == 0 {
        return Ok(Vec::new());
    }
    let ranges: Vec<std::ops::Range<usize>> = (0..len).step_by(chunk).map(|s| s..(s + chunk).min(len)).collect();
    let parts = par_items(&ranges, ctx, |_, r, _| f(r.clone()))?;
    Ok(parts.into_iter().flatten().collect())
}

/// Convenience for callers without geometry (no area conditions): required clearance.
pub fn pair_clearance(b: &Board, a: ItemRef, an: NetId, c: ItemRef, cn: NetId) -> Nm {
    Resolver::new(b).clearance(b, rules::Subject { item: a, net: an, prims: &[] }, rules::Subject { item: c, net: cn, prims: &[] }, None)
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
    library: Option<&checks::library::LibraryComparison>,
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
    library: Option<&checks::library::LibraryComparison>,
    ctx: &dyn TaskCtx,
) -> Result<Vec<Violation>, Cancelled> {
    let c = check::Ctx::new(b, idx, opt)
        .with_gpu(gpu)
        .with_library(library)
        .with_task(ctx);
    let mut violations = check::Registry::default_checks().run_in(&c, opt.region)?;
    waiver::apply_waivers(b, &mut violations);
    Ok(violations)
}

/// All closed board bodies on `Edge.Cuts` (outer contour with its holes).
pub fn board_bodies(b: &Board) -> Vec<ticad_geom::contour::Body> {
    ticad_geom::contour::chain(b).bodies
}

/// First closed board body's outer contour on `Edge.Cuts` (first-body only; use [`board_bodies`] for multi-body boards).
pub fn board_outline_poly(b: &Board) -> Option<Vec<P>> {
    board_bodies(b).into_iter().next().map(|body| body.outer)
}

pub use checks::edge::{edge_clearance, edge_clearance_in, edge_prims};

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
    let cfg = DrcConfig::from_board(b);
    let mut v = Vec::new();
    if cfg.is_enabled("track_width", mode) {
        v.extend(checks::width::track_width_in(b, ctx)?);
    }
    if cfg.is_enabled("sizes", mode) {
        v.extend(sizes_in(b, ctx)?);
    }
    if cfg.is_enabled("annular_width", mode) {
        v.extend(checks::drill::annular_ring_in(b, idx, ctx)?);
    }
    if cfg.is_enabled("drill_out_of_range", mode) {
        v.extend(checks::drill::drill_size_in(b, ctx)?);
    }
    if cfg.is_enabled("aspect_ratio", mode) {
        v.extend(checks::drill::aspect_ratio_in(b, ctx)?);
    }
    Ok(v)
}

pub(crate) fn sizes_in(b: &Board, ctx: &dyn TaskCtx) -> Result<Vec<Violation>, Cancelled> {
    let res = Resolver::new(b);
    par_chunks(b.vias.len(), 2000, ctx, |r| {
        let mut out = Vec::new();
        for i in r {
            let via = &b.vias[i];
            let it = ItemRef::Via(i as u32);
            let prims = [Prim::cap(via.pos, via.pos, via.size / 2)];
            let s = rules::Subject { item: it, net: via.net, prims: &prims };
            let (min, max, custom_rule, sev) = res.item_limits_rule(b, &rules::RuleKind::ViaDiameter, s, None);
            let bad_min = min.is_some_and(|m| (via.size as f64) < m as f64 - DRC_EPSILON);
            let bad_max = max.is_some_and(|m| (via.size as f64) > m as f64 + DRC_EPSILON);
            if (bad_min || bad_max) && sev != rules::Severity::Ignore {
                let rule = custom_rule.unwrap_or(if bad_min { "minimum via diameter" } else { "maximum via diameter" });
                out.push(
                    Violation::new(b, "via_diameter", rule, vec![it], via.pos, None, if bad_min { min } else { max }, Some(via.size))
                        .with_severity(sev),
                );
            }
        }
        out
    })
}

