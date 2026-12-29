//! Spreading compute work over every compute device, and keeping frames free (REQ_UI_298,
//! ARCH_REND_006, ARCH_CORE_004).
//!
//! Each compute device has its own submission queue ([`ticad_gpu::ComputeQueue`]). A job that
//! splits into tiles (the same data tiles as on the CPU) is handed out by [`spread`]: every tile
//! goes to the least-loaded device that has not been lost, and the results come back in tile
//! order, so they do not depend on which device ran which tile. A device that is lost leaves the
//! pool and its tiles are run again on the others; with none left the caller gets
//! [`SpreadError::NoDevice`] and runs the stage on the CPU.
//!
//! No stage calls [`spread`] yet. Until one does, one run of a stage uses one compute device (the
//! least loaded, chosen by `ticad_gpu::Dispatch::run`), and work divides over the devices only
//! when several stage runs overlap.
//!
//! With one adapter, compute shares the render device; its queue then submits one pass at a time,
//! between frames ([`ticad_gpu::gate`]), so the spreader needs no rule of its own for that.
//!
//! Threads: `spread` waits for results, so it runs on a worker (a job), never on the UI thread.

use std::sync::mpsc::Receiver;
use std::sync::Arc;

/// One compute device's submission queue as the spreader sees it.
pub trait Lane: Send + Sync {
    /// Jobs submitted to this device and not finished.
    fn load(&self) -> usize;
    /// The device was lost: it takes no more work.
    fn is_lost(&self) -> bool;
    /// Take the device out of the pool.
    fn mark_lost(&self);
}

impl Lane for ticad_gpu::ComputeQueue {
    fn load(&self) -> usize {
        ticad_gpu::ComputeQueue::load(self)
    }

    fn is_lost(&self) -> bool {
        ticad_gpu::ComputeQueue::is_lost(self)
    }

    fn mark_lost(&self) {
        ticad_gpu::ComputeQueue::mark_lost(self)
    }
}

/// Why one tile has no result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TileError {
    /// The device went away; the tile is run again elsewhere.
    DeviceLost,
    /// The pass failed on a live device; that is the stage's error, not a reason to reroute.
    Failed(String),
}

impl From<ticad_gpu::PassError> for TileError {
    fn from(e: ticad_gpu::PassError) -> Self {
        TileError::Failed(e.0)
    }
}

/// Why [`spread`] gave no result; the caller runs the stage on the CPU.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpreadError {
    /// Every compute device was lost (or there was none).
    NoDevice,
    Failed { tile: usize, message: String },
}

impl std::fmt::Display for SpreadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SpreadError::NoDevice => f.write_str("no GPU compute device left"),
            SpreadError::Failed { tile, message } => write!(f, "GPU tile {tile} failed: {message}"),
        }
    }
}

impl std::error::Error for SpreadError {}

/// The results of a spread, in tile order, and where each tile ran.
#[derive(Debug)]
pub struct Spread<R> {
    pub results: Vec<R>,
    /// For each tile, the index (in the lane list) of the device that produced its result.
    pub ran_on: Vec<usize>,
    /// Tiles run a second time because their device was lost.
    pub reruns: usize,
}

fn pick<L: Lane>(lanes: &[Arc<L>]) -> Option<usize> {
    let loads: Vec<usize> = lanes.iter().map(|l| l.load()).collect();
    let lost: Vec<bool> = lanes.iter().map(|l| l.is_lost()).collect();
    ticad_gpu::pool::least_loaded(&loads, &lost)
}

/// Run `tiles` tiles over `lanes`. `submit(lane, tile)` starts one tile on that device and returns
/// at once with the receiver of its result (as `ComputeQueue::submit` does).
/// Every tile is submitted first, each to the least-loaded device, then the results are collected
/// in tile order.
pub fn spread<L: Lane, R, E: Into<TileError>>(
    lanes: &[Arc<L>],
    tiles: usize,
    submit: impl Fn(&L, usize) -> Receiver<Result<R, E>>,
) -> Result<Spread<R>, SpreadError> {
    let mut results: Vec<Option<R>> = (0..tiles).map(|_| None).collect();
    let mut ran_on = vec![0usize; tiles];
    let mut reruns = 0usize;

    // Start tile `t` on the least-loaded live device.
    let start = |t: usize| -> Result<(usize, Receiver<Result<R, E>>), SpreadError> {
        let i = pick(lanes).ok_or(SpreadError::NoDevice)?;
        Ok((i, submit(&lanes[i], t)))
    };
    // Wait for one tile; on a lost device run it again on another until it has a result.
    let finish = |t: usize, mut at: (usize, Receiver<Result<R, E>>), reruns: &mut usize| -> Result<(usize, R), SpreadError> {
        loop {
            let (i, rx) = at;
            match rx.recv() {
                Ok(Ok(r)) => return Ok((i, r)),
                Ok(Err(e)) => match e.into() {
                    TileError::DeviceLost => lanes[i].mark_lost(),
                    // A failure on a device that was lost meanwhile is the loss.
                    TileError::Failed(_) if lanes[i].is_lost() => {}
                    TileError::Failed(message) => return Err(SpreadError::Failed { tile: t, message }),
                },
                // The queue went away with its device.
                Err(_) => lanes[i].mark_lost(),
            }
            *reruns += 1;
            at = start(t)?;
        }
    };

    let mut flying = Vec::with_capacity(tiles);
    for t in 0..tiles {
        flying.push(start(t)?);
    }
    for (t, at) in flying.into_iter().enumerate() {
        let (i, r) = finish(t, at, &mut reruns)?;
        ran_on[t] = i;
        results[t] = Some(r);
    }
    Ok(Spread { results: results.into_iter().map(|r| r.expect("every tile has a result")).collect(), ran_on, reruns })
}
