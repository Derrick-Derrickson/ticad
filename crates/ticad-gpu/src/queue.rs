//! Compute queue per device and the GPU pool (ARCH_REND_001, ARCH_REND_006).
//!
//! There is one [`ComputeQueue`] per device, however many engines or boards use it:
//! [`ComputeQueue::for_device`] hands out the queue registered for that device. A queue runs a
//! poller thread that starts the submitted passes in order. A pass that submits GPU work returns
//! a [`Flight`]: the poller checks its completion signal (set by the buffer `map_async` callbacks)
//! without waiting, and collects the read-back when it is done. Submitters get a receiver at once
//! and join it when they need the result, so no thread waits on the GPU while another one runs.
//!
//! The queue of a device that also renders is gated by the window's frames
//! ([`ComputeQueue::set_frame_gate`]): it submits one pass at a time, only between frames, and a
//! pass made with [`ComputeQueue::submit_slices`] goes in bounded pieces.
//!
//! A panic inside a pass is caught per job: the caller gets a [`PassError`] on its own channel,
//! and later passes on the same queue still run.
//!
//! [`GpuPool`] is built once at start: the render device, and one compute queue per other
//! hardware adapter when there are several GPUs, or the render device's queue when there is one.
//!
//! Thread accounting: the poller is part of GPU compute, which does not count against the worker
//! thread limit (ARCH_CORE_004). The software adapter's own rasteriser threads are capped by
//! `LP_NUM_THREADS`, which `ticad_engine::set_default_threads` sets from `--threads N` before the
//! GPU instance exists (an `LP_NUM_THREADS` already in the environment wins).

use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use crate::gate::{FrameGate, SLICE_BUDGET};

/// How often the poller checks in-flight passes while nothing new arrives.
const POLL_INTERVAL: Duration = Duration::from_micros(200);

/// A pass produced no result: it panicked, and this is the panic message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PassError(pub String);

impl std::fmt::Display for PassError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "gpu compute pass failed: {}", self.0)
    }
}

impl std::error::Error for PassError {}

pub type PassResult<T> = Result<T, PassError>;

/// A pass whose GPU work has been submitted. The poller calls `ready` (which must not wait for the
/// GPU) until it returns true, then calls `collect` once to read the results back.
pub struct Flight<T> {
    ready: Box<dyn Fn() -> bool + Send>,
    collect: Box<dyn FnOnce() -> T + Send>,
}

impl<T: Send + 'static> Flight<T> {
    pub fn new(ready: impl Fn() -> bool + Send + 'static, collect: impl FnOnce() -> T + Send + 'static) -> Self {
        Flight { ready: Box::new(ready), collect: Box::new(collect) }
    }

    /// A pass whose result is known as soon as it starts.
    pub fn done(value: T) -> Self {
        Flight::new(|| true, move || value)
    }

    /// The same flight with `f` applied to what it collects.
    fn map<U>(self, f: impl FnOnce(T) -> U + Send + 'static) -> Flight<U> {
        let Flight { ready, collect } = self;
        Flight { ready, collect: Box::new(move || f(collect())) }
    }
}

type Start = Box<dyn FnOnce(&wgpu::Device, &wgpu::Queue) -> Box<dyn InFlight> + Send>;

/// A started job as the poller holds it until it finishes.
trait InFlight: Send {
    fn ready(&self) -> bool;
    /// Collect the flight. A pass with more slices to submit hands back the next one.
    fn finish(self: Box<Self>) -> Option<Start>;
}

/// Counts one job against its queue's load while the job is queued or in flight; dropping it
/// (the job finished, failed, or was never started) takes the job off the count.
struct LoadGuard(Arc<AtomicUsize>);

impl Drop for LoadGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// The job that submits the next slice of a pass: its flight yields the result after the last
/// one, `None` before that.
fn slice_job<T, F>(mut slice: F, rtx: Sender<PassResult<T>>, load: LoadGuard) -> Start
where
    T: Send + 'static,
    F: FnMut(&wgpu::Device, &wgpu::Queue) -> Flight<Option<T>> + Send + 'static,
{
    Box::new(move |d: &wgpu::Device, q: &wgpu::Queue| -> Box<dyn InFlight> {
        match catch_unwind(AssertUnwindSafe(|| slice(d, q))) {
            Ok(flight) => Box::new(Running { flight, slice, rtx, load }),
            Err(p) => {
                drop(load);
                let _ = rtx.send(Err(PassError(panic_text(p))));
                Box::new(Failed)
            }
        }
    })
}

struct Running<T, F> {
    flight: Flight<Option<T>>,
    slice: F,
    rtx: Sender<PassResult<T>>,
    load: LoadGuard,
}

impl<T, F> InFlight for Running<T, F>
where
    T: Send + 'static,
    F: FnMut(&wgpu::Device, &wgpu::Queue) -> Flight<Option<T>> + Send + 'static,
{
    fn ready(&self) -> bool {
        // A panicking readiness check counts as ready, so `finish` reports the error.
        catch_unwind(AssertUnwindSafe(|| (self.flight.ready)())).unwrap_or(true)
    }

    fn finish(self: Box<Self>) -> Option<Start> {
        let Running { flight, slice, rtx, load } = *self;
        let result = match catch_unwind(AssertUnwindSafe(move || (flight.collect)())) {
            Ok(None) => return Some(slice_job(slice, rtx, load)),
            Ok(Some(value)) => Ok(value),
            Err(p) => Err(PassError(panic_text(p))),
        };
        // Off the load count before the result is visible, so a caller that has its result sees
        // the queue as free.
        drop(load);
        let _ = rtx.send(result);
        None
    }
}

/// A job that already sent its error (its start panicked); nothing is left to do.
struct Failed;

impl InFlight for Failed {
    fn ready(&self) -> bool {
        true
    }

    fn finish(self: Box<Self>) -> Option<Start> {
        None
    }
}

fn panic_text(p: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = p.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = p.downcast_ref::<String>() {
        s.clone()
    } else {
        "panic".to_string()
    }
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// The queue registered for each device: one per device, shared by every broadphase and pool
/// that runs on it.
struct Registered {
    id: u64,
    device: wgpu::Device,
    queue: Weak<ComputeQueue>,
}

static REGISTRY: Mutex<Vec<Registered>> = Mutex::new(Vec::new());

/// What a queue's handle and its poller share about the frames of a device that also renders.
#[derive(Default)]
struct Frames {
    /// The gate the queue obeys; `None` on a device that only computes.
    gate: Mutex<Option<&'static FrameGate>>,
    /// Submissions started so far.
    started: AtomicU64,
}

impl Frames {
    fn gate(&self) -> Option<&'static FrameGate> {
        *self.gate.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Passes for one device, started in submission order by one poller thread. Dropping the last
/// handle waits for the poller to finish the passes already submitted and to release its device
/// handle, so the device is torn down on the dropping thread.
pub struct ComputeQueue {
    id: u64,
    device: wgpu::Device,
    /// Jobs submitted and not yet finished: what the pool compares to pick the least-loaded device.
    load: Arc<AtomicUsize>,
    /// Set when the device was lost; the pool then skips this queue.
    lost: Arc<AtomicBool>,
    /// What the poller reads of the frames on a shared device.
    frames: Arc<Frames>,
    tx: Mutex<Option<Sender<Start>>>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl ComputeQueue {
    /// The queue for `device`: the one already running on it, else a new one. Every caller with
    /// the same device gets the same queue (and thread).
    pub fn for_device(device: &wgpu::Device, queue: &wgpu::Queue) -> Arc<ComputeQueue> {
        let mut reg = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(q) = reg.iter().filter(|r| r.device == *device).find_map(|r| r.queue.upgrade()) {
            return q;
        }
        let cq = Arc::new(ComputeQueue::spawn(device.clone(), queue.clone()));
        reg.push(Registered { id: cq.id, device: device.clone(), queue: Arc::downgrade(&cq) });
        cq
    }

    fn spawn(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let (tx, rx) = channel::<Start>();
        let (d, q) = (device.clone(), queue);
        let frames = Arc::new(Frames::default());
        let seen = frames.clone();
        let thread = std::thread::Builder::new()
            .name("gpu-compute".into())
            .spawn(move || poller(d, q, rx, &seen))
            .expect("gpu compute thread");
        ComputeQueue {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            device,
            load: Arc::new(AtomicUsize::new(0)),
            lost: Arc::new(AtomicBool::new(false)),
            frames,
            tx: Mutex::new(Some(tx)),
            thread: Mutex::new(Some(thread)),
        }
    }

    /// The device this queue runs its passes on.
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// Jobs submitted to this queue that have not finished yet.
    pub fn load(&self) -> usize {
        self.load.load(Ordering::Acquire)
    }

    /// Whether the device was lost. A lost queue takes no more work from the pool.
    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }

    /// Record that the device was lost (the pool calls this from the device's lost callback, and
    /// the dispatcher calls it when a pass reports the loss).
    pub fn mark_lost(&self) {
        self.lost.store(true, Ordering::Release);
    }

    /// The flag [`ComputeQueue::mark_lost`] sets, for a callback that outlives a borrow of the queue.
    pub(crate) fn lost_flag(&self) -> Arc<AtomicBool> {
        self.lost.clone()
    }

    /// The shared handle of this queue, for code handed a `&ComputeQueue` (a stage's GPU path)
    /// that has to keep it in a pass.
    pub fn handle(&self) -> Arc<ComputeQueue> {
        let reg = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
        let queue = reg.iter().find(|r| r.id == self.id).and_then(|r| r.queue.upgrade());
        queue.expect("a live queue is registered")
    }

    /// Queue `pass`; it runs on the poller and its result is ready at once. The receiver yields
    /// the result, or the panic as a [`PassError`].
    pub fn submit<T: Send + 'static>(&self, pass: impl FnOnce(&wgpu::Device, &wgpu::Queue) -> T + Send + 'static) -> Receiver<PassResult<T>> {
        self.submit_flight(move |d, q| Flight::done(pass(d, q)))
    }

    /// Queue a pass that submits GPU work. The poller collects its result when the flight is
    /// ready; the submitter never waits for it.
    pub fn submit_flight<T: Send + 'static>(&self, start: impl FnOnce(&wgpu::Device, &wgpu::Queue) -> Flight<T> + Send + 'static) -> Receiver<PassResult<T>> {
        let mut start = Some(start);
        self.submit_slices(move |d, q| (start.take().expect("a pass of one slice starts once"))(d, q).map(Some))
    }

    /// Queue a pass made of several bounded submissions. `slice` submits the next piece each time
    /// it is called; its flight yields `None` while more remain and the result after the last.
    /// On a device that also renders, each piece waits for a gap between frames. Keep a piece
    /// within [`ComputeQueue::slice_budget`].
    pub fn submit_slices<T: Send + 'static>(&self, slice: impl FnMut(&wgpu::Device, &wgpu::Queue) -> Flight<Option<T>> + Send + 'static) -> Receiver<PassResult<T>> {
        let (rtx, rrx) = channel();
        self.load.fetch_add(1, Ordering::AcqRel);
        let job = slice_job(slice, rtx, LoadGuard(self.load.clone()));
        // The poller lives as long as the sender, so the send cannot fail.
        if let Some(tx) = self.tx.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = tx.send(job);
        }
        rrx
    }

    /// Obey the frames of `gate`: this queue's device also renders. The pool sets the process's
    /// gate on the queue it shares with the render device.
    pub fn set_frame_gate(&self, gate: &'static FrameGate) {
        *self.frames.gate.lock().unwrap_or_else(|e| e.into_inner()) = Some(gate);
    }

    /// The gate this queue obeys, `None` on a device that only computes.
    pub fn frame_gate(&self) -> Option<&'static FrameGate> {
        self.frames.gate()
    }

    /// The most GPU time one submission should take now: a bound on a device that shares with a
    /// window that draws, else none.
    pub fn slice_budget(&self) -> Option<Duration> {
        self.frames.gate().filter(|g| g.has_drawn()).map(|_| SLICE_BUDGET)
    }

    /// Submissions this queue has started (a pass in slices counts each one).
    pub fn submissions(&self) -> u64 {
        self.frames.started.load(Ordering::Acquire)
    }
}

/// The poller: starts arrived jobs, checks in-flight passes without waiting for the GPU, and
/// finishes the ready ones. On a gated queue a job waits until nothing else is in flight and no
/// frame is being drawn. It sleeps on the job channel only while it has nothing else to do.
fn poller(d: wgpu::Device, q: wgpu::Queue, rx: Receiver<Start>, frames: &Frames) {
    let mut pending: VecDeque<Start> = VecDeque::new();
    let mut running: VecDeque<Box<dyn InFlight>> = VecDeque::new();
    let mut held_since: Option<Instant> = None;
    let mut open = true;
    loop {
        loop {
            match rx.try_recv() {
                Ok(job) => pending.push_back(job),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    open = false;
                    break;
                }
            }
        }
        while !pending.is_empty() {
            if let Some(gate) = frames.gate() {
                if !running.is_empty() {
                    break;
                }
                // Also bounded per job: frames that follow each other without a gap the poller
                // sees must not starve compute.
                if gate.holds() && held_since.get_or_insert_with(Instant::now).elapsed() < gate.max_hold() {
                    break;
                }
            }
            held_since = None;
            let job = pending.pop_front().expect("a pending job");
            frames.started.fetch_add(1, Ordering::AcqRel);
            // A job's start is caught inside the job itself.
            running.push_back(job(&d, &q));
        }
        if !running.is_empty() {
            // Run the driver's callbacks (map completions) without waiting for the GPU.
            let _ = d.poll(wgpu::PollType::Poll);
        }
        let mut finished = false;
        let mut k = 0;
        while k < running.len() {
            if running[k].ready() {
                let job = running.remove(k).expect("in-flight job");
                // The next slice goes ahead of later passes: submission order is kept.
                if let Some(next) = job.finish() {
                    pending.push_front(next);
                }
                finished = true;
            } else {
                k += 1;
            }
        }
        if finished && !pending.is_empty() {
            continue;
        }
        if running.is_empty() && pending.is_empty() {
            if !open {
                break;
            }
            match rx.recv() {
                Ok(job) => pending.push_back(job),
                Err(_) => open = false,
            }
        } else if open {
            match rx.recv_timeout(POLL_INTERVAL) {
                Ok(job) => pending.push_back(job),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => open = false,
            }
        } else {
            std::thread::sleep(POLL_INTERVAL);
        }
    }
}

impl Drop for ComputeQueue {
    fn drop(&mut self) {
        REGISTRY.lock().unwrap_or_else(|e| e.into_inner()).retain(|r| r.id != self.id);
        // Closing the channel ends the poller after its queued passes; then wait for it.
        self.tx.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(t) = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = t.join();
        }
    }
}

pub use crate::pool::GpuPool;
