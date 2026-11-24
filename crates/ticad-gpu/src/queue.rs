//! Compute queue per device and the GPU pool (ARCH_REND_001, ARCH_REND_006).
//!
//! A [`ComputeQueue`] owns one thread that runs the passes submitted to its device, one after
//! another. A submitter gets a channel receiver back at once and never waits for the GPU; the
//! result arrives on the channel when the pass has read its buffers back. The pass itself waits
//! for the device on the queue's thread, so the caller's thread is never the one waiting.
//!
//! [`GpuPool`] is built once at start: the render device, and one compute queue per other
//! hardware adapter when there are several GPUs, or the render device itself when there is one.

use crate::device::{self, DeviceError, DeviceInfo, DeviceKind};
use std::sync::mpsc::{channel, Receiver, Sender};

type Job = Box<dyn FnOnce(&wgpu::Device, &wgpu::Queue) + Send>;

/// Passes for one device, run in submission order on a dedicated thread. Dropping the queue
/// waits for the thread to finish its passes and to release its device handle, so the device is
/// torn down on the dropping thread and never concurrently with the driver's work elsewhere.
pub struct ComputeQueue {
    device: wgpu::Device,
    tx: Option<Sender<Job>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl ComputeQueue {
    /// Start the queue's thread on this device. The thread ends when the queue is dropped.
    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        let (tx, rx) = channel::<Job>();
        let (d, q) = (device.clone(), queue);
        let thread = std::thread::Builder::new()
            .name("gpu-compute".into())
            .spawn(move || {
                for job in rx {
                    job(&d, &q);
                }
            })
            .expect("gpu compute thread");
        ComputeQueue { device, tx: Some(tx), thread: Some(thread) }
    }

    /// The device this queue runs its passes on.
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// Queue `pass` and return at once. The receiver yields the pass's result when it is done.
    pub fn submit<T: Send + 'static>(&self, pass: impl FnOnce(&wgpu::Device, &wgpu::Queue) -> T + Send + 'static) -> Receiver<T> {
        let (rtx, rrx) = channel();
        let job: Job = Box::new(move |d, q| {
            let _ = rtx.send(pass(d, q));
        });
        // The queue thread lives as long as this sender, so the send cannot fail.
        if let Some(tx) = &self.tx {
            let _ = tx.send(job);
        }
        rrx
    }
}

impl Drop for ComputeQueue {
    fn drop(&mut self) {
        // Closing the channel ends the thread after its queued passes; then wait for it.
        self.tx.take();
        if let Some(t) = self.thread.take() {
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
    pub compute: Vec<ComputeQueue>,
}

impl GpuPool {
    /// Select the render device, then the compute devices.
    pub fn open() -> Result<GpuPool, DeviceError> {
        let (render, render_queue, render_info) = device::open(None)?;
        let mut compute: Vec<ComputeQueue> = Vec::new();
        if render_info.kind == DeviceKind::Hardware {
            let render_key = device::key_of(&device::select(None)?.adapter.get_info());
            for (d, q, _) in device::open_other_hardware(&render_key) {
                compute.push(ComputeQueue::new(d, q));
            }
        }
        if compute.is_empty() {
            compute.push(ComputeQueue::new(render.clone(), render_queue.clone()));
        }
        Ok(GpuPool { render, render_queue, render_info, compute })
    }
}
