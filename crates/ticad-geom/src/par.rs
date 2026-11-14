//! Deterministic parallel helpers (ARCH_CORE_009).
//!
//! Work is partitioned by the data (fixed-size board-unit tiles, or one task per item), never by
//! the thread count. Tasks run on the current rayon pool, their outputs are collected by task
//! index and folded in task order, so the result is the same on 1 core and on 64.
//! A task closure gets only `&` access to shared state plus its own worker-local [`Scratch`].
use rayon::prelude::*;
use ticad_model::{Nm, Point, Rect};

/// Scheduler hooks consulted between tasks.
pub trait TaskCtx: Sync {
    /// True once the job should stop; tasks not yet started are skipped.
    fn cancelled(&self) -> bool;
    /// Called before each task; a scheduler may block here to pause the job.
    fn yield_point(&self) {}
}

/// Context for callers outside a job: never cancelled, never pauses.
pub struct NoCtx;
impl TaskCtx for NoCtx {
    fn cancelled(&self) -> bool {
        false
    }
}

/// The job was cancelled before every task ran.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cancelled;

/// Per-worker reusable buffers, cleared before each task so no state leaks between tasks.
#[derive(Default)]
pub struct Scratch {
    pub bytes: Vec<u8>,
    pub ints: Vec<i64>,
    pub points: Vec<Point>,
}

impl Scratch {
    fn reset(&mut self) {
        self.bytes.clear();
        self.ints.clear();
        self.points.clear();
    }
}

/// The tiles of `region` in row-major order. Tiles are `tile` nm square (inclusive bounds,
/// disjoint), clipped to the region. Depends only on `region` and `tile`.
pub fn tile_list(region: Rect, tile: Nm) -> Vec<Rect> {
    assert!(tile > 0, "tile size must be positive");
    if region.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut y = region.min.y;
    loop {
        let y1 = y.saturating_add(tile - 1).min(region.max.y);
        let mut x = region.min.x;
        loop {
            let x1 = x.saturating_add(tile - 1).min(region.max.x);
            out.push(Rect { min: Point::new(x, y), max: Point::new(x1, y1) });
            if x1 >= region.max.x {
                break;
            }
            x = x1 + 1;
        }
        if y1 >= region.max.y {
            break;
        }
        y = y1 + 1;
    }
    out
}

/// Index of the tile that owns a pair of items that straddle tiles: the tile of the
/// lower-numbered item.
pub fn pair_owner(item_a: usize, tile_a: usize, item_b: usize, tile_b: usize) -> usize {
    if item_a <= item_b {
        tile_a
    } else {
        tile_b
    }
}

fn run<T: Sync, R: Send>(
    tasks: &[T],
    ctx: &dyn TaskCtx,
    f: &(dyn Fn(usize, &T, &mut Scratch) -> R + Sync),
) -> Result<Vec<R>, Cancelled> {
    let out: Vec<Option<R>> = tasks
        .par_iter()
        .enumerate()
        .map_init(Scratch::default, |s, (i, t)| {
            if ctx.cancelled() {
                return None;
            }
            ctx.yield_point();
            if ctx.cancelled() {
                return None;
            }
            s.reset();
            Some(f(i, t, s))
        })
        .collect();
    out.into_iter().collect::<Option<Vec<R>>>().ok_or(Cancelled)
}

/// Run `f(tile_index, tile, scratch)` over the tiles of `region`; results in tile order.
pub fn par_tiles<R: Send>(
    region: Rect,
    tile_size: Nm,
    ctx: &dyn TaskCtx,
    f: impl Fn(usize, Rect, &mut Scratch) -> R + Sync,
) -> Result<Vec<R>, Cancelled> {
    let tiles = tile_list(region, tile_size);
    run(&tiles, ctx, &|i, t, s| f(i, *t, s))
}

/// Run `f(index, item, scratch)` once per item; results in item order.
pub fn par_items<T: Sync, R: Send>(
    items: &[T],
    ctx: &dyn TaskCtx,
    f: impl Fn(usize, &T, &mut Scratch) -> R + Sync,
) -> Result<Vec<R>, Cancelled> {
    run(items, ctx, &f)
}

/// Map each item in parallel, then fold the outputs sequentially in item order (so a float
/// fold is reproducible).
pub fn par_reduce<T: Sync, R: Send, A>(
    items: &[T],
    ctx: &dyn TaskCtx,
    f: impl Fn(usize, &T, &mut Scratch) -> R + Sync,
    init: A,
    fold: impl FnMut(A, R) -> A,
) -> Result<A, Cancelled> {
    Ok(par_items(items, ctx, f)?.into_iter().fold(init, fold))
}
