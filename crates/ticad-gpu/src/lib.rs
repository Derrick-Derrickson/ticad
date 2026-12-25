//! ticad GPU compute: device management and parallel geometry kernels.
//!
//! [`CapsuleBroadphase`] finds all pairs of capsules (segment + radius) on shared layers and
//! different nets whose gap is below a threshold. Coordinates are f32 millimetres relative to
//! a local origin; callers confirm candidates exactly on the CPU.

pub mod clearance_raster;
pub mod device;
pub mod dispatch;
pub mod gate;
pub mod layer_raster;
pub mod place_score;
pub mod pool;
pub mod queue;
pub mod stage;
pub mod zone_cull;

pub use device::{
    BASELINE_FEATURES, DeviceError, DeviceInfo, DeviceKind, baseline_device_descriptor, baseline_limits, checked_features, checked_limits,
};
pub use dispatch::{ComputeMode, Dispatch, DispatchOutput, DispatchStats, Path};
pub use gate::{FrameGate, FrameGuard};
pub use pool::{AdapterEntry, GpuPool};
pub use queue::{ComputeQueue, Flight, PassError, PassResult};
pub use stage::{Candidates, SizeClass, Stage, StageError, StageId};
pub use place_score::{PlaceBox, PlaceMove, PlaceProblem, PlaceScores, score_candidates};
pub use zone_cull::{LayerBox, box_overlap_candidates};

use rayon::prelude::*;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuCap {
    pub a: [f32; 2],
    pub b: [f32; 2],
    pub r: f32,
    pub net: u32,
    pub layers_lo: u32,
    pub layers_hi: u32,
    /// Implicit clearance bound (mm): netclass, local and zone clearances.
    pub reach: f32,
    /// Custom clearance rules this item could be side A / side B of (bit k = rule k).
    pub mask_a: u32,
    pub mask_b: u32,
    pub _pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    origin: [f32; 2],
    cell: f32,
    max_gap: f32,
    dims: [u32; 2],
    count: u32,
    capacity: u32,
    margin: f32,
    /// First capsule of the slice being dispatched.
    first: u32,
    _p1: [u32; 2], // WGSL aligns the vec4 array to 16 bytes
    rule_min: [f32; 32],
}

/// The compiled pair-finding kernel. Cloned into each pass sent to the compute queue.
#[derive(Clone)]
struct Kernel {
    pipeline: wgpu::ComputePipeline,
    bgl: wgpu::BindGroupLayout,
}

pub struct CapsuleBroadphase {
    /// Added to the per-pair reach threshold (mm).
    pub margin: f32,
    /// Minimum clearance of custom rule k (mm), for the per-pair mask test.
    rule_mins: std::sync::Mutex<[f32; 32]>,
    /// Last needed output capacity (pairs per capsule), so steady-state runs dispatch once.
    last_ratio: Arc<AtomicU32>,
    /// The queue of this device, shared with every other user of the device.
    compute: Arc<ComputeQueue>,
    kernel: Kernel,
}

/// Everything one pair-search pass needs, owned so that the pass can run on the queue.
struct Plan {
    queue: Arc<ComputeQueue>,
    kernel: Kernel,
    caps: Arc<[GpuCap]>,
    starts: Arc<[u32]>,
    items: Arc<[u32]>,
    lo: [f32; 2],
    cell: f32,
    max_gap: f32,
    dims: [u32; 2],
    margin: f32,
    rule_min: [f32; 32],
    last_ratio: Arc<AtomicU32>,
}

/// Workgroups of the first slice on a shared device; later slices are sized from how long the
/// one before took.
const FIRST_SLICE: u32 = 4;

impl Plan {
    /// Queue one pass with the given output capacity; the receiver yields pairs and the raw total.
    /// On a device shared with a window that draws, the pass goes in slices of about the queue's
    /// budget each, so that frames get the device in between.
    fn submit(&self, capacity: u32) -> Receiver<PassResult<PairsOut>> {
        let params = Params {
            origin: self.lo,
            cell: self.cell,
            max_gap: self.max_gap,
            dims: self.dims,
            count: self.caps.len() as u32,
            capacity,
            margin: self.margin,
            first: 0,
            _p1: [0; 2],
            rule_min: self.rule_min,
        };
        let groups = (self.caps.len() as u32).div_ceil(64);
        let budget = self.queue.slice_budget();
        let mut search = Search {
            kernel: self.kernel.clone(),
            input: Some((self.caps.clone(), self.starts.clone(), self.items.clone())),
            buffers: None,
            params,
            next: 0,
            groups,
            size: Arc::new(AtomicU32::new(if budget.is_some() { FIRST_SLICE } else { groups })),
            budget,
        };
        self.queue.submit_slices(move |d, q| search.slice(d, q))
    }
}

/// The capsules and the grid over them: cell starts and the capsules of each cell.
type SearchInput = (Arc<[GpuCap]>, Arc<[u32]>, Arc<[u32]>);

/// One pair search on the queue: its buffers, uploaded by the first slice, and how far it got.
struct Search {
    kernel: Kernel,
    input: Option<SearchInput>,
    buffers: Option<Buffers>,
    params: Params,
    /// First workgroup not yet submitted, and the number of workgroups in all.
    next: u32,
    groups: u32,
    /// Workgroups the next slice takes.
    size: Arc<AtomicU32>,
    budget: Option<Duration>,
}

struct Buffers {
    caps: wgpu::Buffer,
    starts: wgpu::Buffer,
    items: wgpu::Buffer,
    /// Every slice appends to it, and the pair count in it runs on from slice to slice.
    out: wgpu::Buffer,
    out_size: u64,
}

/// The size of the slice after one of `size` workgroups that took `took`: aim at half the budget,
/// growing at most twofold.
fn next_slice(size: u32, took: Duration, budget: Duration) -> u32 {
    let aim = u128::from(size) * (budget / 2).as_nanos() / took.as_nanos().max(1);
    aim.clamp(1, u128::from(size) * 2) as u32
}

impl Search {
    /// Submit the next slice. Returns at once; the flight is ready when the GPU has finished the
    /// slice (after the last: when the read-back map has completed), which the queue's poller
    /// observes without waiting.
    fn slice(&mut self, d: &wgpu::Device, q: &wgpu::Queue) -> Flight<Option<PairsOut>> {
        let began = Instant::now();
        if let Some((caps, starts, items)) = self.input.take() {
            let buf = |label, data: &[u8]| d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: data, usage: wgpu::BufferUsages::STORAGE });
            let out_size = 8 + u64::from(self.params.capacity) * 8;
            self.buffers = Some(Buffers {
                caps: buf("caps", bytemuck::cast_slice(&caps)),
                starts: buf("starts", bytemuck::cast_slice(&starts)),
                items: buf("items", if items.is_empty() { &[0u8; 4] } else { bytemuck::cast_slice(&items) }),
                out: d.create_buffer(&wgpu::BufferDescriptor { label: Some("out"), size: out_size, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false }),
                out_size,
            });
        }
        let b = self.buffers.as_ref().expect("the first slice uploaded the input");
        let groups = self.size.load(Ordering::Relaxed).min(self.groups - self.next);
        let params = Params { first: self.next * 64, ..self.params };
        self.next += groups;
        let last = self.next == self.groups;
        let params_b = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("params"), contents: bytemuck::bytes_of(&params), usage: wgpu::BufferUsages::UNIFORM });
        let bg = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.kernel.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: b.caps.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: b.starts.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: b.items.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: params_b.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: b.out.as_entire_binding() },
            ],
        });
        let mut enc = d.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.kernel.pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.dispatch_workgroups(groups, 1, 1);
        }
        let done = Arc::new(AtomicBool::new(false));
        let done_cb = done.clone();
        let ready = move || done.load(Ordering::Acquire);
        if !last {
            q.submit([enc.finish()]);
            q.on_submitted_work_done(move || done_cb.store(true, Ordering::Release));
            let (size, budget) = (self.size.clone(), self.budget);
            return Flight::new(ready, move || {
                if let Some(budget) = budget {
                    size.store(next_slice(groups, began.elapsed(), budget), Ordering::Relaxed);
                }
                None
            });
        }
        let read_out = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: b.out_size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        enc.copy_buffer_to_buffer(&b.out, 0, &read_out, 0, b.out_size);
        q.submit([enc.finish()]);
        read_out.slice(..).map_async(wgpu::MapMode::Read, move |_| {
            done_cb.store(true, Ordering::Release);
        });
        let capacity = self.params.capacity;
        Flight::new(ready, move || {
            let s = read_out.slice(..);
            let data = s.get_mapped_range().expect("pairs");
            let total = u32::from_le_bytes(data[..4].try_into().unwrap());
            let n = total.min(capacity) as usize;
            let raw: &[[u32; 2]] = bytemuck::cast_slice(&data[8..8 + n * 8]);
            let pairs = raw.iter().map(|p| (p[0], p[1])).collect();
            Some((pairs, total))
        })
    }
}

type PairsOut = (Vec<(u32, u32)>, u32);

/// A pair search that is running on the compute queue. [`PairsTicket::join`] waits for it at the
/// caller's job boundary; the caller's thread does nothing else with the GPU in the meantime.
pub struct PairsTicket(Ticket);

enum Ticket {
    /// Nothing to search (fewer than two capsules).
    Ready(Vec<(u32, u32)>),
    Running { plan: Box<Plan>, rx: Receiver<PassResult<PairsOut>>, capacity: u32, started: Instant },
}

impl PairsTicket {
    /// The candidate pairs, sorted and without duplicates. Reruns with a larger output when the
    /// first pass overflowed. Panics with the pass error when the GPU pass failed.
    pub fn join(self) -> Vec<(u32, u32)> {
        self.try_join().unwrap_or_else(|e| panic!("{e}"))
    }

    /// [`PairsTicket::join`] with the pass error returned, for a caller that has a CPU fallback.
    pub fn try_join(self) -> Result<Vec<(u32, u32)>, PassError> {
        let (plan, mut rx, mut capacity, mut started) = match self.0 {
            Ticket::Ready(p) => return Ok(p),
            Ticket::Running { plan, rx, capacity, started } => (plan, rx, capacity, started),
        };
        loop {
            let (pairs, total) = rx.recv().map_err(|_| PassError("gpu compute queue closed".to_owned()))??;
            if std::env::var("TICAD_PROF").is_ok() {
                eprintln!("    gpu dispatch+readback {:?} ({total} raw)", started.elapsed());
            }
            if total <= capacity {
                let mut p = pairs;
                p.par_sort_unstable();
                p.dedup();
                return Ok(p);
            }
            capacity = total.next_power_of_two();
            plan.last_ratio.store(((capacity as u64 / plan.caps.len().max(1) as u64) + 1) as u32, Ordering::Relaxed);
            started = Instant::now();
            rx = plan.submit(capacity);
        }
    }
}

impl CapsuleBroadphase {
    /// The device the broadphase runs on.
    pub fn device(&self) -> &wgpu::Device {
        self.compute.device()
    }

    /// The compute queue of this broadphase's device (the one the pool registered for it).
    pub fn queue(&self) -> &Arc<ComputeQueue> {
        &self.compute
    }

    pub fn new(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        Self::with_queue(ComputeQueue::for_device(&device, &queue))
    }

    /// A broadphase that submits through an existing compute queue (e.g. one from a [`GpuPool`]);
    /// it runs on that queue's device.
    pub fn with_queue(compute: Arc<ComputeQueue>) -> Self {
        CapsuleBroadphase {
            margin: 0.002,
            rule_mins: std::sync::Mutex::new([0.0; 32]),
            last_ratio: Arc::new(AtomicU32::new(8)),
            kernel: Kernel::for_device(compute.device()),
            compute,
        }
    }

    /// Set custom-rule minimum clearances (mm) used with the per-capsule rule masks.
    pub fn set_rules(&self, mins: &[f32]) {
        let mut r = self.rule_mins.lock().unwrap();
        *r = [0.0; 32];
        for (k, m) in mins.iter().take(32).enumerate() {
            r[k] = *m;
        }
    }

    /// Candidate pairs (i < j) with approximate gap below `max_gap` (mm).
    pub fn pairs(&self, caps: &[GpuCap], max_gap: f32) -> Vec<(u32, u32)> {
        self.pairs_submit(caps, max_gap).join()
    }

    /// Start the pair search on the compute queue and return at once. The caller joins the ticket
    /// when it needs the pairs; the queue's poller completes the GPU work in the meantime.
    pub fn pairs_submit(&self, caps: &[GpuCap], max_gap: f32) -> PairsTicket {
        if caps.len() < 2 {
            return PairsTicket(Ticket::Ready(Vec::new()));
        }
        // Uniform grid (CPU-built counting sort; tiny compared with the pair search).
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        let mut sizes: Vec<f32> = Vec::with_capacity(caps.len());
        for c in caps {
            for k in 0..2 {
                lo[k] = lo[k].min(c.a[k].min(c.b[k]));
                hi[k] = hi[k].max(c.a[k].max(c.b[k]));
            }
            sizes.push(2.0 * c.r + (c.a[0] - c.b[0]).abs().max((c.a[1] - c.b[1]).abs()));
        }
        // Cell ~ typical feature size (large items simply span several cells).
        let mid = sizes.len() / 2;
        let typical = *sizes.select_nth_unstable_by(mid, |a, b| a.total_cmp(b)).1;
        let cell = (typical + max_gap).clamp(0.25, 2.0);
        let dims = [(((hi[0] - lo[0]) / cell).floor() as u32 + 1).min(4096), (((hi[1] - lo[1]) / cell).floor() as u32 + 1).min(4096)];
        let ncell = (dims[0] * dims[1]) as usize;
        let cell_of = |x: f32, y: f32| {
            let cx = (((x - lo[0]) / cell).floor() as i64).clamp(0, dims[0] as i64 - 1) as u32;
            let cy = (((y - lo[1]) / cell).floor() as i64).clamp(0, dims[1] as i64 - 1) as u32;
            (cx, cy)
        };
        // Insert each capsule into every cell its bbox touches: parallel (cell, cap) list,
        // parallel sort, then cell start offsets.
        let span = |c: &GpuCap| {
            let (x0, y0) = cell_of(c.a[0].min(c.b[0]) - c.r, c.a[1].min(c.b[1]) - c.r);
            let (x1, y1) = cell_of(c.a[0].max(c.b[0]) + c.r, c.a[1].max(c.b[1]) + c.r);
            (x0, y0, x1, y1)
        };
        let mut refs: Vec<(u32, u32)> = caps
            .par_iter()
            .enumerate()
            .flat_map_iter(|(i, c)| {
                let (x0, y0, x1, y1) = span(c);
                (y0..=y1).flat_map(move |y| (x0..=x1).map(move |x| (y * dims[0] + x, i as u32)))
            })
            .collect();
        refs.par_sort_unstable();
        let mut counts = vec![0u32; ncell + 1];
        for &(c, _) in &refs {
            counts[c as usize + 1] += 1;
        }
        for k in 1..=ncell {
            counts[k] += counts[k - 1];
        }
        let items: Vec<u32> = refs.into_par_iter().map(|r| r.1).collect();
        let ratio = self.last_ratio.load(Ordering::Relaxed);
        let capacity = (caps.len() as u64 * ratio as u64).clamp(1024, u32::MAX as u64 / 2) as u32;
        if std::env::var("TICAD_PROF").is_ok() {
            eprintln!("    grid {}x{} cell {cell:.3}mm, {} refs", dims[0], dims[1], items.len());
        }
        let plan = Plan {
            queue: self.compute.clone(),
            kernel: self.kernel.clone(),
            caps: Arc::from(caps),
            starts: Arc::from(counts),
            items: Arc::from(items),
            lo,
            cell,
            max_gap,
            dims,
            margin: self.margin,
            rule_min: *self.rule_mins.lock().unwrap(),
            last_ratio: self.last_ratio.clone(),
        };
        let rx = plan.submit(capacity);
        PairsTicket(Ticket::Running { plan: Box::new(plan), rx, capacity, started: Instant::now() })
    }
}

/// Compiled kernels by device: a broadphase made for a stage run must not compile one each time.
static KERNELS: std::sync::Mutex<Vec<(wgpu::Device, Kernel)>> = std::sync::Mutex::new(Vec::new());

impl Kernel {
    /// The pair-finding kernel of `d`, compiled on first use.
    fn for_device(d: &wgpu::Device) -> Kernel {
        let mut known = KERNELS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, kernel)) = known.iter().find(|(dev, _)| dev == d) {
            return kernel.clone();
        }
        let kernel = Kernel::compile(d);
        known.push((d.clone(), kernel.clone()));
        kernel
    }

    fn compile(d: &wgpu::Device) -> Kernel {
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("broadphase"),
            source: wgpu::ShaderSource::Wgsl(include_str!("broadphase.wgsl").into()),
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
            label: Some("broadphase"),
            entries: &[entry(0, ro), entry(1, ro), entry(2, ro), entry(3, wgpu::BufferBindingType::Uniform), entry(4, rw)],
        });
        let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&bgl)], immediate_size: 0 });
        let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("broadphase"),
            layout: Some(&layout),
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        Kernel { pipeline, bgl }
    }
}

/// Create a compute-capable device (prefers a discrete GPU; `TICAD_COMPUTE_GPU` substring picks).
pub fn compute_device() -> Option<(wgpu::Device, wgpu::Queue, String)> {
    let want = std::env::var("TICAD_COMPUTE_GPU").ok();
    let (d, q, info) = device::open(want.as_deref()).ok()?;
    Some((d, q, info.name))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slice_size_follows_the_time_taken() {
        let budget = Duration::from_millis(1);
        // Too slow: down towards half the budget, never below one workgroup.
        assert_eq!(next_slice(64, Duration::from_millis(4), budget), 8);
        assert_eq!(next_slice(4, Duration::from_millis(40), budget), 1);
        // Fast: up, at most twofold.
        assert_eq!(next_slice(8, Duration::from_micros(1), budget), 16);
        assert_eq!(next_slice(8, Duration::from_micros(500), budget), 8);
    }

    #[test]
    fn finds_close_pairs() {
        let Some((d, q, _)) = compute_device() else { return };
        let bp = CapsuleBroadphase::new(d, q);
        let cap = |x: f32, net: u32| GpuCap { a: [x, 0.0], b: [x, 10.0], r: 0.1, net, layers_lo: 1, layers_hi: 0, reach: 0.2, mask_a: 0, mask_b: 0, _pad: 0 };
        let caps = vec![cap(0.0, 1), cap(0.35, 2), cap(5.0, 3), cap(0.3, 1)];
        let p = bp.pairs(&caps, 0.2);
        // 0-1 gap 0.15, 1-3 gap -0.15 (overlap), 0-3 same net.
        assert_eq!(p, vec![(0, 1), (1, 3)]);
    }
}
