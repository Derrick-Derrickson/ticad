//! The compute devices of an engine (REQ_UI_298, ARCH_REND_006): a pool built by the first job
//! that needs a GPU, and built again by the next job after the adapter preferences changed.
//!
//! A DRC copper search is described by a [`DrcCompute`] and becomes a dispatch table only on the
//! thread that runs the search, a worker. Devices are so opened there, and a replaced pool is
//! dropped on a thread of its own: the UI thread does neither.

use std::sync::{Arc, Mutex, MutexGuard};

use ticad_gpu::{device, pool, ComputeMode, Dispatch, GpuPool, SizeClass};
use ticad_render::Gpu;

/// Which DRC run a dispatch table is for.
#[derive(Clone, Copy)]
pub(crate) enum DrcRun {
    /// A `check.drc` job.
    Foreground = 0,
    /// The online pipeline stage.
    Online = 1,
}

#[derive(Default)]
pub(crate) struct DevicePool {
    /// The pool and the adapter preferences generation it was built for
    /// ([`pool::prefs_generation`]). Locked while devices are opened.
    built: Mutex<Option<(u64, Option<Arc<GpuPool>>)>>,
    /// The generation of the pool each [`DrcRun`] last searched over (for tests).
    served: Mutex<[Option<u64>; 2]>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Drop `value` on its own thread: dropping the last handle of a compute queue joins its poller,
/// which the caller must not wait for.
pub(crate) fn retire<T: Send + 'static>(value: T) {
    std::thread::spawn(move || drop(value));
}

impl DevicePool {
    /// The pool for the adapter preferences of now, and their generation. A pool built for older
    /// preferences is replaced; with none built yet, one is built only when `open`. `render` is
    /// the render device set from outside, if any.
    pub(crate) fn current(&self, render: Option<&Gpu>, open: bool) -> Option<(u64, Arc<GpuPool>)> {
        let mut built = lock(&self.built);
        let generation = pool::prefs_generation();
        let rebuild = match &*built {
            Some((g, p)) => *g != generation || (open && p.is_none()),
            None => open,
        };
        if rebuild {
            let next = build_pool(render).map(Arc::new);
            if let Some((_, Some(old))) = built.replace((generation, next)) {
                retire(old);
            }
        }
        built.as_ref().and_then(|(g, p)| p.as_ref().map(|p| (*g, p.clone())))
    }

    /// The preferences generation of the pool the last foreground and online DRC searches used.
    pub(crate) fn served(&self) -> (Option<u64>, Option<u64>) {
        let s = lock(&self.served);
        (s[DrcRun::Foreground as usize], s[DrcRun::Online as usize])
    }
}

/// Where the copper search of a DRC run goes, resolved by [`DrcCompute::dispatch`] on the thread
/// that runs it.
#[derive(Clone)]
pub(crate) struct DrcCompute {
    devices: Arc<DevicePool>,
    render: Option<Gpu>,
    mode: ComputeMode,
    /// Build the pool when there is none yet.
    open: bool,
}

impl DrcCompute {
    /// The search of a `TICAD_DRC` mode over `devices`.
    pub(crate) fn new(devices: Arc<DevicePool>, render: Option<Gpu>, mode: &str, open: bool) -> DrcCompute {
        let mode = match mode {
            "gpu" => ComputeMode::On,
            "auto" => ComputeMode::Auto,
            // `cpu`, and `both`, whose GPU search is the separate differential.
            _ => ComputeMode::Off,
        };
        DrcCompute { devices, render, mode, open }
    }

    /// The dispatch table over the device pool, when one is wanted. Under `auto` only the search
    /// of a large board (or of a re-check covering as much) goes to the GPU: on a medium one the
    /// CPU pool is as fast. May open devices, so call it on a worker.
    pub(crate) fn dispatch(&self, run: DrcRun) -> Arc<Dispatch> {
        let current = if self.mode == ComputeMode::Off { None } else { self.devices.current(self.render.as_ref(), self.open) };
        lock(&self.devices.served)[run as usize] = current.as_ref().map(|(g, _)| *g);
        let mut d = Dispatch::new(current.map(|(_, p)| p));
        d.set_mode(self.mode);
        d.set(ticad_drc::broadphase_stage::BROADPHASE_STAGE, SizeClass::Medium, ticad_gpu::Path::Cpu);
        Arc::new(d)
    }
}

/// The device pool. With a render device already set and no explicit `TICAD_COMPUTE_GPU`,
/// compute shares that device; with `TICAD_COMPUTE_GPU` it runs on that adapter; with neither,
/// the pool selects the render device and every other hardware GPU computes.
fn build_pool(render: Option<&Gpu>) -> Option<GpuPool> {
    let want = std::env::var("TICAD_COMPUTE_GPU").ok().filter(|s| !s.trim().is_empty());
    let prefs = pool::adapter_prefs();
    match (render, want) {
        (Some(g), None) => {
            // A device set from outside (the UI's) still leaves the other GPUs to compute, those
            // `gpu.compute_adapters` names or else every other hardware GPU, as
            // `GpuPool::open_with_prefs` does; with none, compute shares the render device.
            let others = match &g.adapter_info {
                Some(info) => pool::open_compute_others(info, g.kind(), &prefs.compute),
                None => Vec::new(),
            };
            Some(GpuPool::from_devices((g.device.clone(), g.queue.clone(), g.device_info.clone()), others))
        }
        (Some(g), Some(w)) => {
            let other = device::open(Some(&w)).ok()?;
            Some(GpuPool::from_devices((g.device.clone(), g.queue.clone(), g.device_info.clone()), vec![other]))
        }
        (None, _) => GpuPool::open_with_prefs(Some(&prefs.render), &prefs.compute).ok(),
    }
}
