//! Batch placement scoring kernels (T3.077, ARCH_REND_006, ARCH_PLACE_002, REQ_UI_296,
//! REQ_UI_297).
//!
//! Many candidate placements of one board are scored at once. Each candidate moves some
//! footprints; for every candidate the GPU computes, in integers only,
//!
//! * the sum over nets of the half perimeter of the box of the net's pad centres (the per-net
//!   bounding length), as an exact `u64` of nanometres, and
//! * the pairs of footprints on the same side whose courtyard boxes meet, for the pairs that
//!   involve a footprint the candidate moved.
//!
//! Coordinates are i64 nanometres on the host and i32 offsets from a common origin on the GPU
//! (the host refuses a board whose extent does not fit, and the dispatcher then runs the CPU
//! path). The shaders do integer arithmetic only, so the GPU's answer is exactly the CPU's, not
//! merely a superset of it. The pairs are candidates for the exact courtyard test, which the
//! caller runs on the CPU.

use crate::queue::{ComputeQueue, Flight};
use crate::stage::StageError;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use wgpu::util::DeviceExt;

/// A footprint's courtyard box: its corners in nanometres (`None` without a courtyard) and its
/// board side, so that only footprints on one side are paired.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaceBox {
    pub rect: Option<([i64; 2], [i64; 2])>,
    pub side: u32,
}

/// One footprint a candidate moves: its index, the new positions of its pads (`slots[k]` is the
/// index into the problem's pad table of `pads[k]`) and its new box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaceMove {
    pub footprint: u32,
    pub slots: Vec<u32>,
    pub pads: Vec<[i64; 2]>,
    pub boxed: PlaceBox,
}

/// The batch: the board as it is, and for each candidate the footprints it moves (ascending
/// footprint index, each at most once).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaceProblem {
    /// Pad centres of the pads that are in a net with two or more pads, by pad slot.
    pub base_pads: Vec<[i64; 2]>,
    /// `net_pads[net_starts[n]..net_starts[n + 1]]` are the pad slots of net `n`.
    pub net_starts: Vec<u32>,
    pub net_pads: Vec<u32>,
    pub base_boxes: Vec<PlaceBox>,
    pub candidates: Vec<Vec<PlaceMove>>,
}

/// The result: per candidate the total bounding length in nanometres, and the box-overlap pairs
/// `(lower, higher)` footprint index involving a moved footprint, ascending.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaceScores {
    pub wire: Vec<u64>,
    pub pairs: Vec<Vec<(u32, u32)>>,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuFpBox {
    lo: [i32; 2],
    hi: [i32; 2],
    side: u32,
    flags: u32,
    _p: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    a: u32,
    b: u32,
    c: u32,
    _pad: u32,
}

/// Most bytes of one dense per-chunk input buffer.
const CHUNK_BYTES: usize = 32 << 20;
/// Most overlap pairs one pass may return; more makes the stage fail so the CPU path runs.
const MAX_PAIRS: u64 = 4 * 1024 * 1024;
/// Workgroups along x of a dispatch; the shaders index `y * 65535 * 64 + x`.
const WG_X: u64 = 65535;

#[derive(Clone)]
struct Kernel {
    pipeline: wgpu::ComputePipeline,
    bgl: wgpu::BindGroupLayout,
}

struct Kernels {
    wire: Kernel,
    overlap: Kernel,
}

static KERNELS: Mutex<Vec<(wgpu::Device, Arc<Kernels>)>> = Mutex::new(Vec::new());

fn build(d: &wgpu::Device, label: &str, src: &str, entries: &[wgpu::BufferBindingType]) -> Kernel {
    let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some(label), source: wgpu::ShaderSource::Wgsl(src.into()) });
    let entries: Vec<wgpu::BindGroupLayoutEntry> = entries
        .iter()
        .enumerate()
        .map(|(i, ty)| wgpu::BindGroupLayoutEntry {
            binding: i as u32,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer { ty: *ty, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        })
        .collect();
    let bgl = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries: &entries });
    let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&bgl)], immediate_size: 0 });
    let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    Kernel { pipeline, bgl }
}

fn kernels(d: &wgpu::Device) -> Arc<Kernels> {
    let mut k = KERNELS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, ks)) = k.iter().find(|(dev, _)| dev == d) {
        return ks.clone();
    }
    use wgpu::BufferBindingType::{Storage, Uniform};
    let ro = Storage { read_only: true };
    let rw = Storage { read_only: false };
    let ks = Arc::new(Kernels {
        wire: build(d, "place_wire", include_str!("place_wire.wgsl"), &[ro, ro, ro, rw, Uniform]),
        overlap: build(d, "place_overlap", include_str!("place_overlap.wgsl"), &[ro, rw, Uniform]),
    });
    k.push((d.clone(), ks.clone()));
    ks
}

fn buf(d: &wgpu::Device, label: &str, data: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
    // A binding may not be empty.
    d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: if data.is_empty() { &[0u8; 16] } else { data }, usage })
}

fn dispatch_dims(threads: u64) -> (u32, u32) {
    let wgs = threads.div_ceil(64).max(1);
    (wgs.min(WG_X) as u32, wgs.div_ceil(WG_X) as u32)
}

fn read_back(d: &wgpu::Device, q: &wgpu::Queue, pipeline: &wgpu::ComputePipeline, bg: &wgpu::BindGroup, dims: (u32, u32), out_b: &wgpu::Buffer, out_size: u64) -> (wgpu::Buffer, Arc<AtomicBool>) {
    let read_out = d.create_buffer(&wgpu::BufferDescriptor { label: None, size: out_size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    let mut enc = d.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_compute_pass(&Default::default());
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bg, &[]);
        pass.dispatch_workgroups(dims.0, dims.1, 1);
    }
    enc.copy_buffer_to_buffer(out_b, 0, &read_out, 0, out_size);
    q.submit([enc.finish()]);
    let done = Arc::new(AtomicBool::new(false));
    let done_cb = done.clone();
    read_out.slice(..).map_async(wgpu::MapMode::Read, move |_| {
        done_cb.store(true, Ordering::Release);
    });
    (read_out, done)
}

/// The bounding lengths of `n_cand` candidates whose dense pad positions are `pads`.
fn start_wire(d: &wgpu::Device, q: &wgpu::Queue, pads: &[[i32; 2]], starts: &[u32], net_pads: &[u32], n_cand: usize, n_pads: usize) -> Flight<Vec<u64>> {
    let k = kernels(d);
    let n_nets = starts.len() - 1;
    let pads_b = buf(d, "pads", bytemuck::cast_slice(pads), wgpu::BufferUsages::STORAGE);
    let starts_b = buf(d, "net_start", bytemuck::cast_slice(starts), wgpu::BufferUsages::STORAGE);
    let net_pads_b = buf(d, "net_pad", bytemuck::cast_slice(net_pads), wgpu::BufferUsages::STORAGE);
    let out_size = n_cand as u64 * 8;
    let out_b = d.create_buffer(&wgpu::BufferDescriptor { label: Some("totals"), size: out_size, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
    let params = Params { a: n_nets as u32, b: n_pads as u32, c: n_cand as u32, _pad: 0 };
    let params_b = buf(d, "params", bytemuck::bytes_of(&params), wgpu::BufferUsages::UNIFORM);
    let bg = d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &k.wire.bgl,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: pads_b.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: starts_b.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: net_pads_b.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 3, resource: out_b.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 4, resource: params_b.as_entire_binding() },
        ],
    });
    let (read_out, done) = read_back(d, q, &k.wire.pipeline, &bg, dispatch_dims(n_cand as u64 * n_nets as u64), &out_b, out_size);
    Flight::new(
        move || done.load(Ordering::Acquire),
        move || {
            let data = read_out.slice(..).get_mapped_range().expect("place wire totals");
            let words: &[u32] = bytemuck::cast_slice(&data[..]);
            let (pairs, _) = words.as_chunks::<2>();
            pairs.iter().map(|w| w[0] as u64 | (w[1] as u64) << 32).collect()
        },
    )
}

type Triples = (Vec<[u32; 3]>, u32);

/// The overlap pairs of `n_cand` candidates whose dense boxes are `boxes`.
fn start_overlap(d: &wgpu::Device, q: &wgpu::Queue, boxes: &[GpuFpBox], n_cand: usize, n_fp: usize, capacity: u32) -> Flight<Triples> {
    let k = kernels(d);
    let boxes_b = buf(d, "boxes", bytemuck::cast_slice(boxes), wgpu::BufferUsages::STORAGE);
    let out_size = 8 + capacity as u64 * 12;
    let out_b = d.create_buffer(&wgpu::BufferDescriptor { label: Some("out"), size: out_size, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
    let params = Params { a: n_fp as u32, b: n_cand as u32, c: capacity, _pad: 0 };
    let params_b = buf(d, "params", bytemuck::bytes_of(&params), wgpu::BufferUsages::UNIFORM);
    let bg = d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &k.overlap.bgl,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: boxes_b.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: out_b.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: params_b.as_entire_binding() },
        ],
    });
    let (read_out, done) = read_back(d, q, &k.overlap.pipeline, &bg, dispatch_dims(n_cand as u64 * n_fp as u64), &out_b, out_size);
    Flight::new(
        move || done.load(Ordering::Acquire),
        move || {
            let data = read_out.slice(..).get_mapped_range().expect("place overlap pairs");
            let total = u32::from_le_bytes(data[..4].try_into().unwrap());
            let n = total.min(capacity) as usize;
            let raw: &[u32] = bytemuck::cast_slice(&data[8..8 + n * 12]);
            (raw.as_chunks::<3>().0.to_vec(), total)
        },
    )
}

fn gpu_box(b: &PlaceBox, origin: [i64; 2], moved: bool) -> GpuFpBox {
    match b.rect {
        Some((lo, hi)) => GpuFpBox {
            lo: [(lo[0] - origin[0]) as i32, (lo[1] - origin[1]) as i32],
            hi: [(hi[0] - origin[0]) as i32, (hi[1] - origin[1]) as i32],
            side: b.side,
            flags: 1 | (moved as u32) << 1,
            _p: [0; 2],
        },
        None => GpuFpBox { lo: [0; 2], hi: [0; 2], side: b.side, flags: (moved as u32) << 1, _p: [0; 2] },
    }
}

/// Score every candidate of `problem` on the compute queue. Blocks the calling worker until the
/// passes have finished. Fails (so the caller runs its CPU path) when the board's extent does not
/// fit 31 bits of nanometres, when a net's length could overflow, or when a pass returns more
/// pairs than the output limit.
pub fn score_candidates(queue: &ComputeQueue, problem: &PlaceProblem) -> Result<PlaceScores, StageError> {
    let n_cand = problem.candidates.len();
    let (n_pads, n_fp) = (problem.base_pads.len(), problem.base_boxes.len());
    let n_nets = problem.net_starts.len().saturating_sub(1);
    let mut out = PlaceScores { wire: vec![0; n_cand], pairs: vec![Vec::new(); n_cand] };
    if n_cand == 0 {
        return Ok(out);
    }
    if n_cand >= u32::MAX as usize / 2 || n_pads >= u32::MAX as usize / 16 || n_fp >= u32::MAX as usize / 16 {
        return Err(StageError::PassFailed("batch too large".into()));
    }
    // The origin is the least coordinate anywhere in the batch; every offset must fit an i32.
    let mut lo = [i64::MAX; 2];
    let mut hi = [i64::MIN; 2];
    let mut see = |p: [i64; 2]| {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    };
    let boxes = problem.base_boxes.iter().chain(problem.candidates.iter().flatten().map(|m| &m.boxed));
    for (a, c) in boxes.filter_map(|b| b.rect) {
        see(a);
        see(c);
    }
    for p in problem.base_pads.iter().chain(problem.candidates.iter().flatten().flat_map(|m| m.pads.iter())) {
        see(*p);
    }
    if lo[0] > hi[0] {
        return Ok(out);
    }
    if (0..2).any(|k| hi[k] - lo[k] > i32::MAX as i64 / 2) {
        return Err(StageError::PassFailed("board extent does not fit 31 bits".into()));
    }
    let origin = lo;
    let base_pads: Vec<[i32; 2]> = problem.base_pads.iter().map(|p| [(p[0] - origin[0]) as i32, (p[1] - origin[1]) as i32]).collect();
    let base_boxes: Vec<GpuFpBox> = problem.base_boxes.iter().map(|b| gpu_box(b, origin, false)).collect();
    let by_chunk = |bytes: usize| CHUNK_BYTES.checked_div(bytes).map_or(usize::MAX, |n| n.max(1));
    let chunk = by_chunk(n_pads * 8).min(by_chunk(n_fp * 32)).min(1 << 20);
    let (starts, net_pads): (Arc<[u32]>, Arc<[u32]>) = (problem.net_starts.as_slice().into(), problem.net_pads.as_slice().into());
    let mut at = 0;
    while at < n_cand {
        let cands = &problem.candidates[at..(at + chunk).min(n_cand)];
        if n_nets > 0 && n_pads > 0 {
            let mut dense = Vec::with_capacity(cands.len() * n_pads);
            for c in cands {
                let from = dense.len();
                dense.extend_from_slice(&base_pads);
                for m in c {
                    for (s, p) in m.slots.iter().zip(&m.pads) {
                        dense[from + *s as usize] = [(p[0] - origin[0]) as i32, (p[1] - origin[1]) as i32];
                    }
                }
            }
            let (st, np, nc) = (starts.clone(), net_pads.clone(), cands.len());
            let rx = queue.submit_flight(move |d, q| start_wire(d, q, &dense, &st, &np, nc, n_pads));
            let totals = rx.recv().map_err(|e| StageError::DeviceLost(e.to_string()))?.map_err(StageError::from)?;
            out.wire[at..at + cands.len()].copy_from_slice(&totals);
        }
        if n_fp > 1 && cands.iter().any(|c| !c.is_empty()) {
            let mut dense = Vec::with_capacity(cands.len() * n_fp);
            for c in cands {
                let from = dense.len();
                dense.extend_from_slice(&base_boxes);
                for m in c {
                    dense[from + m.footprint as usize] = gpu_box(&m.boxed, origin, true);
                }
            }
            let dense: Arc<[GpuFpBox]> = dense.into();
            let mut capacity = (cands.len() as u64 * 8).clamp(1024, MAX_PAIRS) as u32;
            let triples = loop {
                let (b, nc) = (dense.clone(), cands.len());
                let rx = queue.submit_flight(move |d, q| start_overlap(d, q, &b, nc, n_fp, capacity));
                let (t, total) = rx.recv().map_err(|e| StageError::DeviceLost(e.to_string()))?.map_err(StageError::from)?;
                if total <= capacity {
                    break t;
                }
                if total as u64 > MAX_PAIRS {
                    return Err(StageError::PassFailed(format!("{total} overlap pairs exceed the output limit")));
                }
                capacity = total;
            };
            for [c, a, b] in triples {
                out.pairs[at + c as usize].push((a, b));
            }
            for p in &mut out.pairs[at..at + cands.len()] {
                p.sort_unstable();
                p.dedup();
            }
        }
        at += cands.len();
    }
    Ok(out)
}
