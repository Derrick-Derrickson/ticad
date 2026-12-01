//! Deterministic parallel helpers (ARCH_CORE_009).
//!
//! Work is partitioned by the data (fixed-size board-unit tiles, or one task per item), never by
//! the thread count. Tasks run on the current rayon pool, their outputs are collected by task
//! index and folded in task order, so the result is the same on 1 core and on 64.
//! A task closure gets only `&` access to shared state plus its own worker-local [`Scratch`].
use rayon::prelude::*;
use crate::{Nm, Point, Rect};

/// Scheduler hooks consulted between tasks.
pub trait TaskCtx: Sync {
    /// True once the job should stop; tasks not yet started are skipped.
    fn cancelled(&self) -> bool;
    /// Called before each task; a scheduler may block here to pause the job.
    fn yield_point(&self) {}
    /// Runs `f(0)` to `f(n - 1)`, each as one task, and returns when all have run (or, on
    /// cancellation, when the tasks not yet started are skipped). A scheduler runs them as its
    /// own tasks, so that a higher class waits for at most one of them (ARCH_CORE_004). The
    /// default fans them out on the rayon pool.
    #[track_caller]
    fn run_tasks(&self, n: usize, f: &(dyn Fn(usize) + Sync)) {
        (0..n).into_par_iter().with_max_len(1).for_each(|i| f(i));
    }
    /// True when this context is a scheduler's job scope. Its tasks are timed and yield to higher
    /// classes, so a kernel runs its serial stretches as tasks of the scope (see [`one_task`]) and
    /// keeps its own pool work (`rayon::join`) for the plain path only.
    fn scheduled(&self) -> bool {
        false
    }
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

/// The tiles of `region` in row-major order. The grid is anchored at the board origin: tile
/// edges lie at multiples of `tile` nm, so the same board area falls in the same tile whatever
/// the region is (an online run can keep the tiles whose inputs did not change). Tiles are
/// inclusive-bounded and disjoint, clipped to the region. Depends only on `region` and `tile`.
pub fn tile_list(region: Rect, tile: Nm) -> Vec<Rect> {
    assert!(tile > 0, "tile size must be positive");
    if region.is_empty() {
        return Vec::new();
    }
    // Last coordinate of the grid cell containing `v`.
    let cell_end = |v: Nm| v.div_euclid(tile).saturating_add(1).saturating_mul(tile).saturating_sub(1);
    let mut out = Vec::new();
    let mut y = region.min.y;
    loop {
        let y1 = cell_end(y).min(region.max.y);
        let mut x = region.min.x;
        loop {
            let x1 = cell_end(x).min(region.max.x);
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

thread_local! {
    static WORKER_SCRATCH: std::cell::RefCell<Scratch> = std::cell::RefCell::new(Scratch::default());
}

/// Runs `f` as one task of `ctx`, so a scheduler times it and a higher class waits for it at most
/// (T1.158). A plain context calls `f` directly. Use it for a serial stretch of a kernel (a whole
/// board operation, or a stage that calls rayon itself): its length is then the length of one task.
#[track_caller]
pub fn one_task<R: Send>(ctx: &dyn TaskCtx, f: impl FnOnce() -> R + Send) -> Result<R, Cancelled> {
    if !ctx.scheduled() {
        return Ok(f());
    }
    let f = std::sync::Mutex::new(Some(f));
    let mut out = run(&[()], ctx, &|_, _, _| (f.lock().unwrap().take().expect("one task"))())?;
    Ok(out.pop().expect("one task, one result"))
}

#[track_caller]
fn run<T: Sync, R: Send>(
    tasks: &[T],
    ctx: &dyn TaskCtx,
    f: &(dyn Fn(usize, &T, &mut Scratch) -> R + Sync),
) -> Result<Vec<R>, Cancelled> {
    // One task per item (`with_max_len(1)` on the default pool, `run_tasks` otherwise): the tasks
    // are of very different sizes and the big ones can be next to each other (a net's layers), so
    // the default chunking, which hands a run of neighbours to one worker, left one worker with
    // most of the work (T1.153).
    let slots: Vec<std::sync::Mutex<Option<R>>> = (0..tasks.len()).map(|_| std::sync::Mutex::new(None)).collect();
    ctx.run_tasks(tasks.len(), &|i| {
        if ctx.cancelled() {
            return;
        }
        ctx.yield_point();
        if ctx.cancelled() {
            return;
        }
        // The arena belongs to the worker thread and is reused across its tasks. It is taken
        // out while the task runs, so a nested parallel call on this thread cannot alias it.
        let mut s = WORKER_SCRATCH.with(|c| std::mem::take(&mut *c.borrow_mut()));
        s.reset();
        let r = f(i, &tasks[i], &mut s);
        WORKER_SCRATCH.with(|c| *c.borrow_mut() = s);
        *slots[i].lock().unwrap() = Some(r);
    });
    slots.into_iter().map(|m| m.into_inner().unwrap()).collect::<Option<Vec<R>>>().ok_or(Cancelled)
}

/// Run `f(tile_index, tile, scratch)` over the tiles of `region`; results in tile order.
#[track_caller]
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
#[track_caller]
pub fn par_items<T: Sync, R: Send>(
    items: &[T],
    ctx: &dyn TaskCtx,
    f: impl Fn(usize, &T, &mut Scratch) -> R + Sync,
) -> Result<Vec<R>, Cancelled> {
    run(items, ctx, &f)
}

/// Map each item in parallel, then fold the outputs sequentially in item order (so a float
/// fold is reproducible).
#[track_caller]
pub fn par_reduce<T: Sync, R: Send, A>(
    items: &[T],
    ctx: &dyn TaskCtx,
    f: impl Fn(usize, &T, &mut Scratch) -> R + Sync,
    init: A,
    fold: impl FnMut(A, R) -> A,
) -> Result<A, Cancelled> {
    Ok(par_items(items, ctx, f)?.into_iter().fold(init, fold))
}
