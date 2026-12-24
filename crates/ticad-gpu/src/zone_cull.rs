//! Box-overlap candidate finding for the zone fill stages (ARCH_REND_006, ARCH_ZONE_001).
//!
//! [`box_overlap_candidates`] returns every `(query, item)` pair whose boxes may overlap on a
//! shared layer. Coordinates are f64 in the caller's units (nanometres for board items); they
//! reach the GPU as f32 relative to a local origin, and the item boxes are widened by a margin
//! of several f32 ulps, so the GPU's answer is a superset of the exact one. The caller confirms
//! each pair with exact geometry; no result is read from the GPU floats.

use crate::queue::{ComputeQueue, Flight};
use crate::stage::StageError;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use wgpu::util::DeviceExt;

/// An axis-aligned box on a set of layers (bit k = layer k).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerBox {
    pub min: [f64; 2],
    pub max: [f64; 2],
    pub layers: u128,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuBox {
    lo: [f32; 2],
    hi: [f32; 2],
    layers: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    n_items: u32,
    n_queries: u32,
    capacity: u32,
    _pad: u32,
}

/// Most pairs one pass may return (a 128 MiB output buffer); more makes the stage fail so that
/// the dispatcher runs the CPU path.
const MAX_PAIRS: u64 = 16 * 1024 * 1024;

#[derive(Clone)]
struct Kernel {
    pipeline: wgpu::ComputePipeline,
    bgl: wgpu::BindGroupLayout,
}

static KERNELS: Mutex<Vec<(wgpu::Device, Kernel)>> = Mutex::new(Vec::new());

fn kernel(d: &wgpu::Device) -> Kernel {
    let mut k = KERNELS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, kernel)) = k.iter().find(|(dev, _)| dev == d) {
        return kernel.clone();
    }
    let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("zone_cull"),
        source: wgpu::ShaderSource::Wgsl(include_str!("zone_cull.wgsl").into()),
    });
    let entry = |binding: u32, ty: wgpu::BufferBindingType| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    };
    let ro = wgpu::BufferBindingType::Storage { read_only: true };
    let rw = wgpu::BufferBindingType::Storage { read_only: false };
    let bgl = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("zone_cull"),
        entries: &[entry(0, ro), entry(1, ro), entry(2, wgpu::BufferBindingType::Uniform), entry(3, rw)],
    });
    let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&bgl)], immediate_size: 0 });
    let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("zone_cull"),
        layout: Some(&layout),
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let kernel = Kernel { pipeline, bgl };
    k.push((d.clone(), kernel.clone()));
    kernel
}

fn layers_words(l: u128) -> [u32; 4] {
    [l as u32, (l >> 32) as u32, (l >> 64) as u32, (l >> 96) as u32]
}

/// Convert to f32 relative to `origin`. `widen` grows the box by that much on every side.
fn to_gpu(b: &LayerBox, origin: [f64; 2], widen: f64) -> GpuBox {
    GpuBox {
        lo: [(b.min[0] - origin[0] - widen) as f32, (b.min[1] - origin[1] - widen) as f32],
        hi: [(b.max[0] - origin[0] + widen) as f32, (b.max[1] - origin[1] + widen) as f32],
        layers: layers_words(b.layers),
    }
}

/// Every `(query index, item index)` whose boxes overlap on a shared layer, plus possibly more:
/// the pairs are a superset of the exact answer. Sorted ascending and without duplicates.
/// Blocks the calling worker until the compute queue has finished the pass.
pub fn box_overlap_candidates(queue: &ComputeQueue, items: &[LayerBox], queries: &[LayerBox]) -> Result<Vec<(u32, u32)>, StageError> {
    if items.is_empty() || queries.is_empty() {
        return Ok(Vec::new());
    }
    if items.len() >= u32::MAX as usize || queries.len() >= u32::MAX as usize {
        return Err(StageError::PassFailed("too many boxes".into()));
    }
    let mut origin = [f64::MAX; 2];
    let mut far = 0.0f64;
    for b in items.iter().chain(queries) {
        for k in 0..2 {
            origin[k] = origin[k].min(b.min[k]);
        }
    }
    for b in items.iter().chain(queries) {
        for k in 0..2 {
            far = far.max((b.max[k] - origin[k]).abs());
        }
    }
    if !far.is_finite() || !origin.iter().all(|v| v.is_finite()) {
        return Err(StageError::PassFailed("non-finite box".into()));
    }
    // The conversion error of a value is at most far * 2^-24; 2^-20 leaves 16 times that, and
    // the unit-sized floor covers boxes near the origin.
    let widen = far * (1.0 / 1_048_576.0) + 1.0;
    let item_boxes: Arc<[GpuBox]> = items.iter().map(|b| to_gpu(b, origin, widen)).collect();
    let query_boxes: Arc<[GpuBox]> = queries.iter().map(|b| to_gpu(b, origin, 0.0)).collect();
    let mut capacity = (items.len() as u64 * 2).clamp(1024, MAX_PAIRS) as u32;
    loop {
        let (it, qu) = (item_boxes.clone(), query_boxes.clone());
        let rx = queue.submit_flight(move |d, q| start(d, q, &it, &qu, capacity));
        let (mut pairs, total) = rx
            .recv()
            .map_err(|e| StageError::DeviceLost(e.to_string()))?
            .map_err(StageError::from)?;
        if total <= capacity {
            pairs.sort_unstable();
            pairs.dedup();
            return Ok(pairs);
        }
        if total as u64 > MAX_PAIRS {
            return Err(StageError::PassFailed(format!("{total} candidate pairs exceed the output limit")));
        }
        capacity = total;
    }
}

type Out = (Vec<(u32, u32)>, u32);

fn start(d: &wgpu::Device, q: &wgpu::Queue, items: &[GpuBox], queries: &[GpuBox], capacity: u32) -> Flight<Out> {
    let k = kernel(d);
    let buf = |label, data: &[u8], usage| d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: data, usage });
    let items_b = buf("items", bytemuck::cast_slice(items), wgpu::BufferUsages::STORAGE);
    let queries_b = buf("queries", bytemuck::cast_slice(queries), wgpu::BufferUsages::STORAGE);
    let params = Params { n_items: items.len() as u32, n_queries: queries.len() as u32, capacity, _pad: 0 };
    let params_b = buf("params", bytemuck::bytes_of(&params), wgpu::BufferUsages::UNIFORM);
    let out_size = 8 + capacity as u64 * 8;
    let out_b = d.create_buffer(&wgpu::BufferDescriptor { label: Some("out"), size: out_size, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
    let bg = d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &k.bgl,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: items_b.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: queries_b.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: params_b.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 3, resource: out_b.as_entire_binding() },
        ],
    });
    let read_out = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: out_size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    let mut enc = d.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_compute_pass(&Default::default());
        pass.set_pipeline(&k.pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.dispatch_workgroups((items.len() as u32).div_ceil(64), 1, 1);
    }
    enc.copy_buffer_to_buffer(&out_b, 0, &read_out, 0, out_size);
    q.submit([enc.finish()]);
    let done = Arc::new(AtomicBool::new(false));
    let done_cb = done.clone();
    read_out.slice(..).map_async(wgpu::MapMode::Read, move |_| {
        done_cb.store(true, Ordering::Release);
    });
    Flight::new(
        move || done.load(Ordering::Acquire),
        move || {
            let data = read_out.slice(..).get_mapped_range().expect("zone cull pairs");
            let total = u32::from_le_bytes(data[..4].try_into().unwrap());
            let n = total.min(capacity) as usize;
            let raw: &[[u32; 2]] = bytemuck::cast_slice(&data[8..8 + n * 8]);
            (raw.iter().map(|p| (p[0], p[1])).collect(), total)
        },
    )
}
