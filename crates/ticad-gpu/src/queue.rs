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
//! thread limit (ARCH_CORE_004). The software adapter's own threads do count, but nothing in the
//! app builds the job scheduler yet (`Jobs::with_default_threads` has no caller), so there is no
//! limit to subtract them from. That accounting, and capping lavapipe's threads through
//! `LP_NUM_THREADS` before the instance exists, is deferred to the task that wires the scheduler
//! into the app.

use crate::device::{self, DeviceError, DeviceInfo, DeviceKind, Opened};
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU64, Ordering};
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

struct Running<T> {
    flight: Flight<T>,
    rtx: Sender<PassResult<T>>,
}

impl<T: Send + 'static> InFlight for Running<T> {
    fn ready(&self) -> bool {
        // A panicking readiness check counts as ready, so `finish` reports the error.
        catch_unwind(AssertUnwindSafe(|| (self.flight.ready)())).unwrap_or(true)
    }

    fn finish(self: Box<Self>) {
        let Running { flight, rtx } = *self;
        let result = catch_unwind(AssertUnwindSafe(move || (flight.collect)())).map_err(|p| PassError(panic_text(p)));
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
            tx: Mutex::new(Some(tx)),
            thread: Mutex::new(Some(thread)),
        }
    }

    /// The device this queue runs its passes on.
    pub fn device(&self) -> &wgpu::Device {
        &self.device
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
        let job: Start = Box::new(move |d: &wgpu::Device, q: &wgpu::Queue| -> Box<dyn InFlight> {
            match catch_unwind(AssertUnwindSafe(|| start(d, q))) {
                Ok(flight) => Box::new(Running { flight, rtx }),
                Err(p) => {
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

/// The devices of the process: one for rendering, and the compute queues.
pub struct GpuPool {
    /// The render device (the UI thread submits the render pass on it).
    pub render: wgpu::Device,
    pub render_queue: wgpu::Queue,
    pub render_info: DeviceInfo,
    /// Compute queues. One entry on the render device when there is one GPU; one per other
    /// hardware adapter when there are several.
    pub compute: Vec<Arc<ComputeQueue>>,
}

impl GpuPool {
    /// Select the render device, then the compute devices: every other hardware GPU, each once.
    pub fn open() -> Result<GpuPool, DeviceError> {
        let sel = device::select(None)?;
        let render_adapter = sel.adapter.get_info();
        let (render, render_queue, render_info) = device::open_selection(sel, true)?;
        let others = if render_info.kind == DeviceKind::Hardware { device::open_other_hardware(&render_adapter) } else { Vec::new() };
        Ok(GpuPool::from_devices((render, render_queue, render_info), others))
    }

    /// Build the pool from already opened devices. Any entry in `others` that is the render
    /// device itself is dropped; with no other device, compute runs on the render device.
    pub fn from_devices(render: Opened, others: Vec<Opened>) -> GpuPool {
        let (render_dev, render_queue, render_info) = render;
        let others: Vec<Opened> = others.into_iter().filter(|(d, _, _)| *d != render_dev).collect();
        let compute = if others.is_empty() {
            vec![ComputeQueue::for_device(&render_dev, &render_queue)]
        } else {
            others.iter().map(|(d, q, _)| ComputeQueue::for_device(d, q)).collect()
        };
        GpuPool { render: render_dev, render_queue, render_info, compute }
    }
}
