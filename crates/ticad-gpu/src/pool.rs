//! GPU device pool built at start-up from all available Vulkan adapters (ARCH_REND_001, ARCH_REND_006).
//!
//! Hardware adapters are ordered deterministically before software adapters (lavapipe / llvmpipe).
//! When multiple hardware GPUs are present, one renders and the others run compute; when only one
//! adapter (or only a software adapter) is present, compute shares that device.

use crate::device::{self, DeviceError, DeviceInfo, DeviceKind, Opened};
use crate::queue::ComputeQueue;
use std::sync::Arc;

/// Metadata for one enumerated, deduplicated graphics adapter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterEntry {
    pub info: DeviceInfo,
    pub key: String,
    pub physical_key: String,
}

fn kind_rank(kind: DeviceKind) -> u8 {
    match kind {
        DeviceKind::Hardware => 0,
        DeviceKind::Software => 1,
    }
}

fn device_type_rank(ty: wgpu::DeviceType) -> u8 {
    match ty {
        wgpu::DeviceType::DiscreteGpu => 0,
        wgpu::DeviceType::IntegratedGpu => 1,
        wgpu::DeviceType::VirtualGpu => 2,
        wgpu::DeviceType::Other => 3,
        wgpu::DeviceType::Cpu => 4,
    }
}

fn sort_key(adapter: &wgpu::Adapter) -> (u8, u8, String, String, String) {
    let raw = adapter.get_info();
    let kind = device::kind_of(&raw);
    (
        kind_rank(kind),
        device_type_rank(raw.device_type),
        device::physical_key(&raw),
        raw.name.clone(),
        device::key_of(&raw),
    )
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
    /// Enumerate all usable (Vulkan 1.2+) adapters in deterministic order, with software adapters last.
    pub fn enumerate_adapters() -> Vec<AdapterEntry> {
        let mut adapters = device::enumerate_unique();
        adapters.sort_by_cached_key(sort_key);
        adapters
            .into_iter()
            .map(|a| {
                let raw = a.get_info();
                AdapterEntry {
                    info: DeviceInfo::from_adapter(&a),
                    key: device::key_of(&raw),
                    physical_key: device::physical_key(&raw),
                }
            })
            .collect()
    }

    /// Select the render device, then the compute devices: every other hardware GPU, each once.
    pub fn open() -> Result<GpuPool, DeviceError> {
        Self::open_with_prefs(None, &[])
    }

    /// Open the pool using optional adapter preference overrides (`gpu.render_adapter` and
    /// `gpu.compute_adapters`). Empty strings / slices fall back to automatic selection.
    pub fn open_with_prefs(render_adapter: Option<&str>, compute_adapters: &[String]) -> Result<GpuPool, DeviceError> {
        let render_pref = render_adapter.map(str::trim).filter(|s| !s.is_empty());
        let sel = device::select(render_pref)?;
        let render_adapter_info = sel.adapter.get_info();
        let (render, render_queue, render_info) = device::open_selection(sel, render_pref.is_none())?;

        let explicit_compute: Vec<&str> = compute_adapters
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();

        let others = if !explicit_compute.is_empty() {
            let mut opened = Vec::new();
            for name in explicit_compute {
                if let Ok(dev) = device::open(Some(name)) {
                    opened.push(dev);
                }
            }
            opened
        } else if render_info.kind == DeviceKind::Hardware {
            device::open_other_hardware(&render_adapter_info)
        } else {
            Vec::new()
        };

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

    /// Primary compute queue for stages that run on a single device.
    pub fn primary_compute(&self) -> Option<&Arc<ComputeQueue>> {
        self.compute.first()
    }
}
