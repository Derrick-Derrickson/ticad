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
//! With one adapter, compute shares the render device. Then [`spread`] takes a [`FrameGate`]:
//! it submits one tile at a time, only between frames, so a heavy stage never holds a frame back.
//! A tile is about one [`SLICE_BUDGET`] of GPU time.
//!
//! Threads: `spread` waits for results, so it runs on a worker (a job), never on the UI thread.
//! The UI thread only calls [`FrameGate::begin_frame`] and drops the guard, which never wait for
//! a compute device.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Longest GPU time one tile should take on a device shared with the render device.
pub const SLICE_BUDGET: Duration = Duration::from_millis(1);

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
    /// Tiles that took longer than [`SLICE_BUDGET`] on a shared device (0 without a gate).
    pub over_budget: usize,
}

/// Marks the frames being drawn. The UI thread raises it around the render pass; a shared compute
/// device submits its next slice only while it is down.
#[derive(Default)]
pub struct FrameGate {
    active: AtomicUsize,
    lock: Mutex<()>,
    cv: Condvar,
}

/// A frame is in progress while this lives.
pub struct FrameGuard<'a>(&'a FrameGate);

impl Drop for FrameGuard<'_> {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::AcqRel);
        self.0.cv.notify_all();
    }
}

impl FrameGate {
    pub fn new() -> Self {
        Self::default()
    }

    /// The process's gate, shared by the window and every shared-device spread.
    pub fn global() -> &'static FrameGate {
        static GATE: OnceLock<FrameGate> = OnceLock::new();
        GATE.get_or_init(FrameGate::new)
    }

    /// A frame starts. Never waits.
    pub fn begin_frame(&self) -> FrameGuard<'_> {
        self.active.fetch_add(1, Ordering::AcqRel);
        FrameGuard(self)
    }

    pub fn frame_active(&self) -> bool {
        self.active.load(Ordering::Acquire) > 0
    }

    /// Wait (on the calling worker) until no frame is in progress.
    pub fn wait_between_frames(&self) {
        let mut guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        while self.frame_active() {
            // A short timeout instead of a notification-only wait: the UI thread never takes the
            // lock, so a wake-up between the check and the wait is caught by the next turn.
            guard = self.cv.wait_timeout(guard, Duration::from_micros(500)).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

/// The gate to pass to [`spread`] for `pool`: the process's gate when compute shares the render
/// device (one adapter), none when compute has its own devices.
pub fn gate_for(pool: &ticad_gpu::GpuPool) -> Option<&'static FrameGate> {
    pool.shares_render_device().then(FrameGate::global)
}

fn pick<L: Lane>(lanes: &[Arc<L>]) -> Option<usize> {
    let loads: Vec<usize> = lanes.iter().map(|l| l.load()).collect();
    let lost: Vec<bool> = lanes.iter().map(|l| l.is_lost()).collect();
    ticad_gpu::pool::least_loaded(&loads, &lost)
}

/// Run `tiles` tiles over `lanes`. `submit(lane, tile)` starts one tile on that device and returns
/// at once with the receiver of its result (as `ComputeQueue::submit` does).
///
/// Without a `gate` every tile is submitted first, each to the least-loaded device, then the
/// results are collected in tile order. With a `gate` (compute shares the render device) the
/// tiles go one at a time, each only between frames.
pub fn spread<L: Lane, R, E: Into<TileError>>(
    lanes: &[Arc<L>],
    tiles: usize,
    gate: Option<&FrameGate>,
    submit: impl Fn(&L, usize) -> Receiver<Result<R, E>>,
) -> Result<Spread<R>, SpreadError> {
    let mut results: Vec<Option<R>> = (0..tiles).map(|_| None).collect();
    let mut ran_on = vec![0usize; tiles];
    let (mut reruns, mut over_budget) = (0usize, 0usize);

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

    if let Some(gate) = gate {
        for t in 0..tiles {
            gate.wait_between_frames();
            let began = Instant::now();
            let at = start(t)?;
            let (i, r) = finish(t, at, &mut reruns)?;
            if began.elapsed() > SLICE_BUDGET {
                over_budget += 1;
            }
            ran_on[t] = i;
            results[t] = Some(r);
        }
    } else {
        let mut flying = Vec::with_capacity(tiles);
        for t in 0..tiles {
            flying.push(start(t)?);
        }
        for (t, at) in flying.into_iter().enumerate() {
            let (i, r) = finish(t, at, &mut reruns)?;
            ran_on[t] = i;
            results[t] = Some(r);
        }
    }
    Ok(Spread { results: results.into_iter().map(|r| r.expect("every tile has a result")).collect(), ran_on, reruns, over_budget })
}
