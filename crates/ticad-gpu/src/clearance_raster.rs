//! Clearance map cells and the integer heuristic field for the autorouter (ARCH_REND_006,
//! ARCH_ROUTE_003, REQ_UI_296, REQ_UI_297).
//!
//! [`classify_cells`] sorts the cells of a grid into [`FREE`], [`BLOCKED`] and [`UNDECIDED`] for a
//! set of capsules ([`RasterCap`]): a cell centre is blocked when it lies nearer to a capsule
//! centreline than the capsule's `reach`. The GPU works in f32, so it answers FREE or BLOCKED only
//! when the distance differs from the reach by more than a [`margin`] that exceeds every f32
//! error it can make; cells inside the margin are UNDECIDED and the caller resolves them with the
//! exact test. [`classify_cells_cpu`] is the same classification in f64 with a one nanometre
//! margin, so both paths agree on every cell they decide and differ only in which cells they
//! leave to the caller.
//!
//! [`octile_field`] is the search heuristic as integers: per cell the larger and the smaller of
//! the distances to the target cell along the two axes. It is exact on the GPU (u32 arithmetic).

use crate::queue::{ComputeQueue, Flight};
use crate::stage::StageError;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use wgpu::util::DeviceExt;

/// Cell is certainly not blocked by any capsule.
pub const FREE: u8 = 0;
/// Cell is certainly blocked by some capsule.
pub const BLOCKED: u8 = 1;
/// Cell is within the margin of a capsule's reach (and not certainly blocked): the CPU decides.
pub const UNDECIDED: u8 = 2;

/// Cells per tile side; one workgroup handles one tile.
pub const TILE: u32 = 8;

/// Most grid cells one pass handles (a 64 MiB cell buffer); more makes the stage fail so that the
/// dispatcher runs the CPU path.
const MAX_CELLS: u64 = 16 * 1024 * 1024;

/// The cells of a window: cell `(x, y)` has its centre at `(x * pitch, y * pitch)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RasterGrid {
    pub w: u32,
    pub h: u32,
    /// Cell pitch, in the units of the capsule coordinates.
    pub pitch: u32,
}

/// A capsule centreline with the distance below which a cell centre is blocked, and the inclusive
/// window of cells that are tested against it. Coordinates are relative to the grid origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RasterCap {
    pub a: [f64; 2],
    pub b: [f64; 2],
    /// A cell centre is blocked when its distance to the segment `a`-`b` is below this.
    pub reach: f64,
    /// First and last cell column and row tested (inclusive).
    pub win: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuCap {
    a: [f32; 2],
    b: [f32; 2],
    reach: f32,
    pad: u32,
    win_lo: [u32; 2],
    win_hi: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    w: u32,
    h: u32,
    pitch: u32,
    tiles_x: u32,
    margin: f32,
    tx: u32,
    ty: u32,
    pad: u32,
}

/// Capsules binned by tile: `caps[starts[t]..starts[t + 1]]` are the capsules whose window meets
/// tile `t` (row-major), in capsule order.
pub struct TileLists {
    tiles_x: u32,
    tiles_y: u32,
    starts: Vec<u32>,
    caps: Vec<u32>,
}

impl TileLists {
    /// The capsules whose window meets the tile of cell `(x, y)`, ascending: a superset of the
    /// capsules that can block the cell.
    pub fn near(&self, x: u32, y: u32) -> &[u32] {
        let t = ((y / TILE) * self.tiles_x + x / TILE) as usize;
        &self.caps[self.starts[t] as usize..self.starts[t + 1] as usize]
    }
}

/// Bin `caps` by the tiles their windows meet.
pub fn tile_lists(grid: RasterGrid, caps: &[RasterCap]) -> TileLists {
    let tiles_x = grid.w.div_ceil(TILE);
    let tiles_y = grid.h.div_ceil(TILE);
    let n = (tiles_x * tiles_y) as usize;
    let span = |c: &RasterCap| {
        let (x1, y1) = (c.win[2].min(grid.w.saturating_sub(1)), c.win[3].min(grid.h.saturating_sub(1)));
        (c.win[0] <= x1 && c.win[1] <= y1).then_some((c.win[0] / TILE, c.win[1] / TILE, x1 / TILE, y1 / TILE))
    };
    let mut starts = vec![0u32; n + 1];
    for c in caps {
        if let Some((tx0, ty0, tx1, ty1)) = span(c) {
            for ty in ty0..=ty1 {
                for tx in tx0..=tx1 {
                    starts[(ty * tiles_x + tx) as usize + 1] += 1;
                }
            }
        }
    }
    for t in 0..n {
        starts[t + 1] += starts[t];
    }
    let mut fill = starts.clone();
    let mut list = vec![0u32; starts[n] as usize];
    for (k, c) in caps.iter().enumerate() {
        if let Some((tx0, ty0, tx1, ty1)) = span(c) {
            for ty in ty0..=ty1 {
                for tx in tx0..=tx1 {
                    let t = (ty * tiles_x + tx) as usize;
                    list[fill[t] as usize] = k as u32;
                    fill[t] += 1;
                }
            }
        }
    }
    TileLists { tiles_x, tiles_y, starts, caps: list }
}

/// The largest coordinate magnitude the f32 shader sees: it bounds the f32 error of a distance.
fn far(grid: RasterGrid, caps: &[RasterCap]) -> f64 {
    let mut far = (grid.w.max(grid.h) as f64) * grid.pitch as f64;
    for c in caps {
        for v in [c.a[0], c.a[1], c.b[0], c.b[1], c.reach] {
            far = far.max(v.abs());
        }
    }
    far
}

/// The undecided band half-width the GPU uses for this input: sixteen times the f32 error that a
/// distance between values of the size `far` can carry (the error is at most about
/// `far * 2^-20`; the band is `far * 2^-16`), plus a floor for tiny grids.
pub fn margin(grid: RasterGrid, caps: &[RasterCap]) -> f64 {
    far(grid, caps) * (1.0 / 65_536.0) + 16.0
}

fn seg_dist(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let ap = [p[0] - a[0], p[1] - a[1]];
    let l2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if l2 == 0.0 { 0.0 } else { ((ap[0] * ab[0] + ap[1] * ab[1]) / l2).clamp(0.0, 1.0) };
    let (dx, dy) = (p[0] - (a[0] + ab[0] * t), p[1] - (a[1] + ab[1] * t));
    (dx * dx + dy * dy).sqrt()
}

/// Classify every cell, in f64 with a margin of one unit (nanometre): the CPU form of the stage.
/// Row-major, `w * h` entries.
pub fn classify_cells_cpu(grid: RasterGrid, caps: &[RasterCap]) -> Vec<u8> {
    let lists = tile_lists(grid, caps);
    let mut out = vec![FREE; grid.w as usize * grid.h as usize];
    for ty in 0..lists.tiles_y {
        for tx in 0..lists.tiles_x {
            let t = (ty * lists.tiles_x + tx) as usize;
            let mine = &lists.caps[lists.starts[t] as usize..lists.starts[t + 1] as usize];
            if mine.is_empty() {
                continue;
            }
            for y in ty * TILE..((ty + 1) * TILE).min(grid.h) {
                for x in tx * TILE..((tx + 1) * TILE).min(grid.w) {
                    let p = [x as f64 * grid.pitch as f64, y as f64 * grid.pitch as f64];
                    let mut state = FREE;
                    for &k in mine {
                        let c = &caps[k as usize];
                        if x < c.win[0] || y < c.win[1] || x > c.win[2] || y > c.win[3] {
                            continue;
                        }
                        let d = seg_dist(p, c.a, c.b) - c.reach;
                        if d < -1.0 {
                            state = BLOCKED;
                            break;
                        }
                        if d <= 1.0 {
                            state = UNDECIDED;
                        }
                    }
                    out[y as usize * grid.w as usize + x as usize] = state;
                }
            }
        }
    }
    out
}

#[derive(Clone)]
struct Kernel {
    raster: wgpu::ComputePipeline,
    raster_bgl: wgpu::BindGroupLayout,
    field: wgpu::ComputePipeline,
    field_bgl: wgpu::BindGroupLayout,
}

static KERNELS: Mutex<Vec<(wgpu::Device, Kernel)>> = Mutex::new(Vec::new());

fn kernel(d: &wgpu::Device) -> Kernel {
    let mut k = KERNELS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, kernel)) = k.iter().find(|(dev, _)| dev == d) {
        return kernel.clone();
    }
    let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("clearance_raster"),
        source: wgpu::ShaderSource::Wgsl(include_str!("clearance_raster.wgsl").into()),
    });
    let entry = |binding: u32, ty: wgpu::BufferBindingType| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    };
    let ro = wgpu::BufferBindingType::Storage { read_only: true };
    let rw = wgpu::BufferBindingType::Storage { read_only: false };
    let uni = wgpu::BufferBindingType::Uniform;
    let pipeline = |label: &str, bgl: &wgpu::BindGroupLayout, entry_point: &str| {
        let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(bgl)], immediate_size: 0 });
        d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(label),
            layout: Some(&layout),
            module: &module,
            entry_point: Some(entry_point),
            compilation_options: Default::default(),
            cache: None,
        })
    };
    let raster_bgl = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("clearance_raster"),
        entries: &[entry(0, ro), entry(1, ro), entry(2, ro), entry(3, uni), entry(4, rw)],
    });
    let field_bgl = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("octile_field"), entries: &[entry(3, uni), entry(5, rw)] });
    let kernel = Kernel {
        raster: pipeline("clearance_raster", &raster_bgl, "raster"),
        field: pipeline("octile_field", &field_bgl, "field_main"),
        raster_bgl,
        field_bgl,
    };
    k.push((d.clone(), kernel.clone()));
    kernel
}

fn check_grid(grid: RasterGrid) -> Result<(), StageError> {
    if grid.w == 0 || grid.h == 0 || grid.pitch == 0 {
        return Err(StageError::PassFailed("empty grid".into()));
    }
    if grid.w as u64 * grid.h as u64 > MAX_CELLS || grid.w.max(grid.h) as u64 * grid.pitch as u64 >= 1 << 31 {
        return Err(StageError::PassFailed(format!("a {} x {} grid at pitch {} is too large for one pass", grid.w, grid.h, grid.pitch)));
    }
    Ok(())
}

/// Classify every cell of `grid` against `caps` on the GPU: [`FREE`], [`BLOCKED`] or
/// [`UNDECIDED`], row-major. Blocks the calling worker until the queue has finished the pass.
pub fn classify_cells(queue: &ComputeQueue, grid: RasterGrid, caps: &[RasterCap]) -> Result<Vec<u8>, StageError> {
    check_grid(grid)?;
    let n = grid.w as usize * grid.h as usize;
    if caps.is_empty() {
        return Ok(vec![FREE; n]);
    }
    if caps.len() >= u32::MAX as usize / 4 {
        return Err(StageError::PassFailed("too many capsules".into()));
    }
    let m = margin(grid, caps);
    if !m.is_finite() || m > 1e9 {
        return Err(StageError::PassFailed("non-finite capsule".into()));
    }
    let lists = tile_lists(grid, caps);
    if lists.caps.len() as u64 >= u32::MAX as u64 / 4 {
        return Err(StageError::PassFailed("too many tile entries".into()));
    }
    let gpu_caps: Arc<[GpuCap]> = caps
        .iter()
        .map(|c| GpuCap {
            a: [c.a[0] as f32, c.a[1] as f32],
            b: [c.b[0] as f32, c.b[1] as f32],
            reach: c.reach as f32,
            pad: 0,
            win_lo: [c.win[0], c.win[1]],
            win_hi: [c.win[2], c.win[3]],
        })
        .collect();
    let params = Params { w: grid.w, h: grid.h, pitch: grid.pitch, tiles_x: lists.tiles_x, margin: m as f32, tx: 0, ty: 0, pad: 0 };
    let (starts, tcaps) = (Arc::new(lists.starts), Arc::new(lists.caps));
    let rx = queue.submit_flight(move |d, q| start_raster(d, q, &gpu_caps, &starts, &tcaps, params, (lists.tiles_x, lists.tiles_y)));
    let words = rx.recv().map_err(|e| StageError::DeviceLost(e.to_string()))?.map_err(StageError::from)?;
    Ok(words.into_iter().map(|w| w as u8).collect())
}

fn buf(d: &wgpu::Device, label: &str, data: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
    d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents: data, usage })
}

/// Copy `out_b` to a mappable buffer and wait for the mapping without blocking the poller.
fn read_back<T: Send + 'static>(d: &wgpu::Device, q: &wgpu::Queue, mut enc: wgpu::CommandEncoder, out_b: &wgpu::Buffer, size: u64, decode: impl FnOnce(&[u8]) -> T + Send + 'static) -> Flight<T> {
    let read_out = d.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    enc.copy_buffer_to_buffer(out_b, 0, &read_out, 0, size);
    q.submit([enc.finish()]);
    let done = Arc::new(AtomicBool::new(false));
    let done_cb = done.clone();
    read_out.slice(..).map_async(wgpu::MapMode::Read, move |_| {
        done_cb.store(true, Ordering::Release);
    });
    Flight::new(
        move || done.load(Ordering::Acquire),
        move || {
            let data = read_out.slice(..).get_mapped_range().expect("clearance raster output");
            decode(&data)
        },
    )
}

fn start_raster(d: &wgpu::Device, q: &wgpu::Queue, caps: &[GpuCap], starts: &[u32], tcaps: &[u32], params: Params, tiles: (u32, u32)) -> Flight<Vec<u32>> {
    let k = kernel(d);
    let caps_b = buf(d, "caps", bytemuck::cast_slice(caps), wgpu::BufferUsages::STORAGE);
    let starts_b = buf(d, "tile_starts", bytemuck::cast_slice(starts), wgpu::BufferUsages::STORAGE);
    // A storage binding may not be empty.
    let tcaps_b = buf(d, "tile_caps", bytemuck::cast_slice(if tcaps.is_empty() { &[0u32] } else { tcaps }), wgpu::BufferUsages::STORAGE);
    let params_b = buf(d, "params", bytemuck::bytes_of(&params), wgpu::BufferUsages::UNIFORM);
    let size = params.w as u64 * params.h as u64 * 4;
    let out_b = d.create_buffer(&wgpu::BufferDescriptor { label: Some("cells"), size, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
    let bg = d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &k.raster_bgl,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: caps_b.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: starts_b.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: tcaps_b.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 3, resource: params_b.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 4, resource: out_b.as_entire_binding() },
        ],
    });
    let mut enc = d.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_compute_pass(&Default::default());
        pass.set_pipeline(&k.raster);
        pass.set_bind_group(0, &bg, &[]);
        pass.dispatch_workgroups(tiles.0, tiles.1, 1);
    }
    read_back(d, q, enc, &out_b, size, |data| bytemuck::cast_slice::<u8, u32>(data).to_vec())
}

/// The octile heuristic as integers on the GPU: for each cell, row-major, `(max(|dx|, |dy|),
/// min(|dx|, |dy|))` where `dx`, `dy` are its cell distances to the cell `(tx, ty)`.
pub fn octile_field(queue: &ComputeQueue, w: u32, h: u32, tx: u32, ty: u32) -> Result<Vec<(u32, u32)>, StageError> {
    check_grid(RasterGrid { w, h, pitch: 1 })?;
    let params = Params { w, h, pitch: 1, tiles_x: w.div_ceil(TILE), margin: 0.0, tx, ty, pad: 0 };
    let rx = queue.submit_flight(move |d, q| start_field(d, q, params));
    let words = rx.recv().map_err(|e| StageError::DeviceLost(e.to_string()))?.map_err(StageError::from)?;
    Ok(bytemuck::cast_slice::<u32, [u32; 2]>(&words).iter().map(|p| (p[0], p[1])).collect())
}

fn start_field(d: &wgpu::Device, q: &wgpu::Queue, params: Params) -> Flight<Vec<u32>> {
    let k = kernel(d);
    let params_b = buf(d, "params", bytemuck::bytes_of(&params), wgpu::BufferUsages::UNIFORM);
    let size = params.w as u64 * params.h as u64 * 8;
    let out_b = d.create_buffer(&wgpu::BufferDescriptor { label: Some("field"), size, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
    let bg = d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &k.field_bgl,
        entries: &[wgpu::BindGroupEntry { binding: 3, resource: params_b.as_entire_binding() }, wgpu::BindGroupEntry { binding: 5, resource: out_b.as_entire_binding() }],
    });
    let mut enc = d.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_compute_pass(&Default::default());
        pass.set_pipeline(&k.field);
        pass.set_bind_group(0, &bg, &[]);
        pass.dispatch_workgroups(params.w.div_ceil(TILE), params.h.div_ceil(TILE), 1);
    }
    read_back(d, q, enc, &out_b, size, |data| bytemuck::cast_slice::<u8, u32>(data).to_vec())
}
