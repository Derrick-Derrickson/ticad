//! Compute queue per device and the GPU pool (ARCH_REND_001, ARCH_REND_006).
//!
//! There is one [`ComputeQueue`] per device, however many engines or boards use it:
//! [`ComputeQueue::for_device`] hands out the queue registered for that device. A queue runs a
//! poller thread that starts the submitted passes in order. A pass that submits GPU work returns
//! a [`Flight`]: the poller checks its completion signal (set by the buffer `map_async` callbacks)
//! without waiting, and collects the read-back when it is done. Submitters get a receiver at once
//! and join it when they need the result, so no thread waits on the GPU while another one runs.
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
use std::time::Duration;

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
}

type Start = Box<dyn FnOnce(&wgpu::Device, &wgpu::Queue) -> Box<dyn InFlight> + Send>;

/// A started job as the poller holds it until it finishes.
trait InFlight: Send {
    fn ready(&self) -> bool;
    fn finish(self: Box<Self>);
}

/// Counts one job against its queue's load while the job is queued or in flight; dropping it
/// (the job finished, failed, or was never started) takes the job off the count.
struct LoadGuard(Arc<AtomicUsize>);

impl Drop for LoadGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

struct Running<T> {
    flight: Flight<T>,
    rtx: Sender<PassResult<T>>,
    _load: LoadGuard,
}

impl<T: Send + 'static> InFlight for Running<T> {
    fn ready(&self) -> bool {
        // A panicking readiness check counts as ready, so `finish` reports the error.
        catch_unwind(AssertUnwindSafe(|| (self.flight.ready)())).unwrap_or(true)
    }

    fn finish(self: Box<Self>) {
        let Running { flight, rtx, _load } = *self;
        let result = catch_unwind(AssertUnwindSafe(move || (flight.collect)())).map_err(|p| PassError(panic_text(p)));
        // Off the load count before the result is visible, so a caller that has its result sees
        // the queue as free.
        drop(_load);
        let _ = rtx.send(result);
    }
}

/// A job that already sent its error (its start panicked); nothing is left to do.
struct Failed;

impl InFlight for Failed {
    fn ready(&self) -> bool {
        true
    }

    fn finish(self: Box<Self>) {}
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
        let thread = std::thread::Builder::new()
            .name("gpu-compute".into())
            .spawn(move || poller(d, q, rx))
            .expect("gpu compute thread");
        ComputeQueue {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            device,
            load: Arc::new(AtomicUsize::new(0)),
            lost: Arc::new(AtomicBool::new(false)),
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

    /// Queue `pass`; it runs on the poller and its result is ready at once. The receiver yields
    /// the result, or the panic as a [`PassError`].
    pub fn submit<T: Send + 'static>(&self, pass: impl FnOnce(&wgpu::Device, &wgpu::Queue) -> T + Send + 'static) -> Receiver<PassResult<T>> {
        self.submit_flight(move |d, q| Flight::done(pass(d, q)))
    }

    /// Queue a pass that submits GPU work. The poller collects its result when the flight is
    /// ready; the submitter never waits for it.
    pub fn submit_flight<T: Send + 'static>(&self, start: impl FnOnce(&wgpu::Device, &wgpu::Queue) -> Flight<T> + Send + 'static) -> Receiver<PassResult<T>> {
        let (rtx, rrx) = channel();
        self.load.fetch_add(1, Ordering::AcqRel);
        let load = LoadGuard(self.load.clone());
        let job: Start = Box::new(move |d: &wgpu::Device, q: &wgpu::Queue| -> Box<dyn InFlight> {
            match catch_unwind(AssertUnwindSafe(|| start(d, q))) {
                Ok(flight) => Box::new(Running { flight, rtx, _load: load }),
                Err(p) => {
                    drop(load);
                    let _ = rtx.send(Err(PassError(panic_text(p))));
                    Box::new(Failed)
                }
            }
        });
        // The poller lives as long as the sender, so the send cannot fail.
        if let Some(tx) = self.tx.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            let _ = tx.send(job);
        }
        rrx
    }
}

/// The poller: starts arrived jobs, checks in-flight passes without waiting for the GPU, and
/// finishes the ready ones. It sleeps on the job channel only while nothing is in flight.
fn poller(d: wgpu::Device, q: wgpu::Queue, rx: Receiver<Start>) {
    let mut running: VecDeque<Box<dyn InFlight>> = VecDeque::new();
    let mut open = true;
    let start = |job: Start, running: &mut VecDeque<Box<dyn InFlight>>| {
        // A job's start is caught inside the job itself; this only keeps the loop alive.
        running.push_back(job(&d, &q));
    };
    loop {
        loop {
            match rx.try_recv() {
                Ok(job) => start(job, &mut running),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    open = false;
                    break;
                }
            }
        }
        if !running.is_empty() {
            // Run the driver's callbacks (map completions) without waiting for the GPU.
            let _ = d.poll(wgpu::PollType::Poll);
        }
        let mut k = 0;
        while k < running.len() {
            if running[k].ready() {
                let job = running.remove(k).expect("in-flight job");
                job.finish();
            } else {
                k += 1;
            }
        }
        if running.is_empty() {
            if !open {
                break;
            }
            match rx.recv() {
                Ok(job) => start(job, &mut running),
                Err(_) => open = false,
            }
        } else {
            match rx.recv_timeout(POLL_INTERVAL) {
                Ok(job) => start(job, &mut running),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => open = false,
            }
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
