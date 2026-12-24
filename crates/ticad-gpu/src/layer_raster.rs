//! Fabrication layer rasterisation without anti-aliasing (ARCH_REND_006, ARCH_OUT_010,
//! REQ_UI_296, REQ_UI_297).
//!
//! [`classify_pixels`] rasterises a layer of [`LayerShape`]s (capsules, rectangles, polygons, each
//! dark or clear, drawn in order) onto a pixel grid: pixel `(x, y)` is sampled at its centre
//! `(x * pitch + pitch / 2, y * pitch + pitch / 2)` and gets the polarity of the last shape that
//! covers the centre. The GPU works in f32, so it answers [`CLEAR`] or [`DARK`] only for a pixel
//! whose centre is further from every shape outline than a [`margin`] that exceeds every f32 error
//! it can make; a pixel within the margin of an outline that decides it is [`UNDECIDED`] and the
//! caller resolves it with exact integer geometry. So the GPU only ever narrows down which
//! pixels need the exact test; a CLEAR or DARK answer is the answer of that test.
//!
//! Coordinates are f64 nanometres relative to the grid origin. [`tile_lists`] bins the shapes by
//! 8 x 8 pixel tile (in shape order), which the kernel and the caller's exact resolution both use.

use crate::queue::{ComputeQueue, Flight};
use crate::stage::StageError;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use wgpu::util::DeviceExt;

/// The pixel is certainly not covered by any dark shape (after the clear ones).
pub const CLEAR: u8 = 0;
/// The pixel is certainly covered, the last shape over it being dark.
pub const DARK: u8 = 1;
/// A shape outline is within the margin of the pixel centre: the CPU decides.
pub const UNDECIDED: u8 = 2;

/// Pixels per tile side; one workgroup handles one tile.
pub const TILE: u32 = 8;

/// Most pixels one pass handles (a 64 MiB pixel buffer); more makes the stage fail so that the
/// dispatcher runs the CPU path.
pub const MAX_PIXELS: u64 = 16 * 1024 * 1024;

/// The pixels of a layer: pixel `(x, y)` has its centre at `(x * pitch + pitch / 2, ...)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayerGrid {
    pub w: u32,
    pub h: u32,
    /// Pixel pitch, in the units of the shape coordinates (even, so that centres are integers).
    pub pitch: u32,
}

/// The outline of a shape. Rectangles and polygons include their boundary.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShapeKind {
    /// Every point within `r` of the segment `a`-`b` (a track, or a round flash when `a == b`).
    Capsule { a: [f64; 2], b: [f64; 2], r: f64 },
    /// The axis-aligned rectangle `lo`..`hi`.
    Rect { lo: [f64; 2], hi: [f64; 2] },
    /// The polygon of `count` vertices from `verts[first]` (even-odd rule, at least three).
    Polygon { first: u32, count: u32 },
}

/// A shape and its polarity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerShape {
    pub kind: ShapeKind,
    pub dark: bool,
}

/// A layer to rasterise: the grid, the shapes in drawing order and the polygon vertices.
#[derive(Clone, Copy, Debug)]
pub struct LayerInput<'a> {
    pub grid: LayerGrid,
    pub shapes: &'a [LayerShape],
    pub verts: &'a [[f64; 2]],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuShape {
    a: [f32; 2],
    b: [f32; 2],
    r: f32,
    kind: u32,
    first: u32,
    count: u32,
    dark: u32,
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
    list_at: u32,
    pad: [u32; 2],
}

impl LayerInput<'_> {
    /// The bounding box of shape `s`.
    fn bbox(&self, s: &LayerShape) -> ([f64; 2], [f64; 2]) {
        match s.kind {
            ShapeKind::Capsule { a, b, r } => ([a[0].min(b[0]) - r, a[1].min(b[1]) - r], [a[0].max(b[0]) + r, a[1].max(b[1]) + r]),
            ShapeKind::Rect { lo, hi } => (lo, hi),
            ShapeKind::Polygon { first, count } => {
                let v = &self.verts[first as usize..(first + count) as usize];
                let mut lo = [f64::MAX; 2];
                let mut hi = [f64::MIN; 2];
                for p in v {
                    for k in 0..2 {
                        lo[k] = lo[k].min(p[k]);
                        hi[k] = hi[k].max(p[k]);
                    }
                }
                (lo, hi)
            }
        }
    }

    /// The inclusive window of pixels whose centres may lie in the shape (one pixel wider than
    /// the bounding box on every side), clipped to the grid; `None` when it is empty.
    pub fn window(&self, s: &LayerShape) -> Option<[u32; 4]> {
        let (lo, hi) = self.bbox(s);
        let (pitch, half) = (self.grid.pitch as f64, (self.grid.pitch / 2) as f64);
        let axis = |l: f64, h: f64, n: u32| {
            let a = ((l - half) / pitch).floor() - 1.0;
            let b = ((h - half) / pitch).floor() + 1.0;
            let (a, b) = (a.max(0.0), b.min(n as f64 - 1.0));
            (a <= b).then_some((a as u32, b as u32))
        };
        let (x0, x1) = axis(lo[0], hi[0], self.grid.w)?;
        let (y0, y1) = axis(lo[1], hi[1], self.grid.h)?;
        Some([x0, y0, x1, y1])
    }
}

/// Shapes binned by tile: `shapes[starts[t]..starts[t + 1]]` are the shapes whose window meets
/// tile `t` (row-major), in drawing order.
pub struct TileLists {
    tiles_x: u32,
    tiles_y: u32,
    starts: Vec<u32>,
    shapes: Vec<u32>,
}

impl TileLists {
    /// The shapes whose window meets the tile of pixel `(x, y)`, ascending: a superset of the
    /// shapes that can cover the pixel.
    pub fn near(&self, x: u32, y: u32) -> &[u32] {
        let t = ((y / TILE) * self.tiles_x + x / TILE) as usize;
        &self.shapes[self.starts[t] as usize..self.starts[t + 1] as usize]
    }
}

/// Bin the shapes of `input` by the tiles their windows meet.
pub fn tile_lists(input: &LayerInput) -> TileLists {
    let tiles_x = input.grid.w.div_ceil(TILE);
    let tiles_y = input.grid.h.div_ceil(TILE);
    let n = (tiles_x * tiles_y) as usize;
    let spans: Vec<Option<[u32; 4]>> = input.shapes.iter().map(|s| input.window(s).map(|w| [w[0] / TILE, w[1] / TILE, w[2] / TILE, w[3] / TILE])).collect();
    let mut starts = vec![0u32; n + 1];
    for sp in spans.iter().flatten() {
        for ty in sp[1]..=sp[3] {
            for tx in sp[0]..=sp[2] {
                starts[(ty * tiles_x + tx) as usize + 1] += 1;
            }
        }
    }
    for t in 0..n {
        starts[t + 1] += starts[t];
    }
    let mut fill = starts.clone();
    let mut list = vec![0u32; starts[n] as usize];
    for (k, sp) in spans.iter().enumerate() {
        if let Some(sp) = sp {
            for ty in sp[1]..=sp[3] {
                for tx in sp[0]..=sp[2] {
                    let t = (ty * tiles_x + tx) as usize;
                    list[fill[t] as usize] = k as u32;
                    fill[t] += 1;
                }
            }
        }
    }
    TileLists { tiles_x, tiles_y, starts, shapes: list }
}

/// The undecided band half-width the GPU uses: sixteen times the f32 error that a distance
/// between values of the size of the largest coordinate can carry (the error is at most about
/// `far * 2^-20`; the band is `far * 2^-16`), plus a floor for tiny layers.
pub fn margin(input: &LayerInput) -> f64 {
    let g = input.grid;
    let mut far = (g.w.max(g.h) as f64) * g.pitch as f64;
    for s in input.shapes {
        let (lo, hi) = input.bbox(s);
        for v in [lo[0], lo[1], hi[0], hi[1]] {
            far = far.max(v.abs());
        }
    }
    far * (1.0 / 65_536.0) + 16.0
}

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
        label: Some("layer_raster"),
        source: wgpu::ShaderSource::Wgsl(include_str!("layer_raster.wgsl").into()),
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
        label: Some("layer_raster"),
        entries: &[entry(0, ro), entry(1, ro), entry(2, ro), entry(3, wgpu::BufferBindingType::Uniform), entry(4, rw)],
    });
    let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&bgl)], immediate_size: 0 });
    let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("layer_raster"),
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

fn check_grid(grid: LayerGrid) -> Result<(), StageError> {
    if grid.w == 0 || grid.h == 0 || grid.pitch == 0 {
        return Err(StageError::PassFailed("empty grid".into()));
    }
    if grid.w as u64 * grid.h as u64 > MAX_PIXELS || grid.w.max(grid.h) as u64 * grid.pitch as u64 >= 1 << 31 {
        return Err(StageError::PassFailed(format!("a {} x {} layer at pitch {} is too large for one pass", grid.w, grid.h, grid.pitch)));
    }
    Ok(())
}

fn buf(d: &wgpu::Device, label: &str, data: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
    // A storage binding may not be empty.
    let contents: &[u8] = if data.is_empty() { &[0u8; 16] } else { data };
    d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
}

/// Classify every pixel of the layer on the GPU: [`CLEAR`], [`DARK`] or [`UNDECIDED`], row-major.
/// Blocks the calling worker until the queue has finished the pass.
pub fn classify_pixels(queue: &ComputeQueue, input: &LayerInput) -> Result<Vec<u8>, StageError> {
    check_grid(input.grid)?;
    let n = input.grid.w as usize * input.grid.h as usize;
    if input.shapes.is_empty() {
        return Ok(vec![CLEAR; n]);
    }
    if input.shapes.len() >= u32::MAX as usize / 4 || input.verts.len() >= u32::MAX as usize / 4 {
        return Err(StageError::PassFailed("too many shapes".into()));
    }
    let m = margin(input);
    if !m.is_finite() || m > 1e9 {
        return Err(StageError::PassFailed("non-finite shape".into()));
    }
    let lists = tile_lists(input);
    if lists.shapes.len() as u64 >= u32::MAX as u64 / 4 {
        return Err(StageError::PassFailed("too many tile entries".into()));
    }
    let gpu_shapes: Arc<[GpuShape]> = input
        .shapes
        .iter()
        .map(|s| {
            let w = input.window(s).unwrap_or([1, 1, 0, 0]);
            let mut g = GpuShape { a: [0.0; 2], b: [0.0; 2], r: 0.0, kind: 0, first: 0, count: 0, dark: s.dark as u32, pad: 0, win_lo: [w[0], w[1]], win_hi: [w[2], w[3]] };
            match s.kind {
                ShapeKind::Capsule { a, b, r } => {
                    g.a = [a[0] as f32, a[1] as f32];
                    g.b = [b[0] as f32, b[1] as f32];
                    g.r = r as f32;
                }
                ShapeKind::Rect { lo, hi } => {
                    g.kind = 1;
                    g.a = [lo[0] as f32, lo[1] as f32];
                    g.b = [hi[0] as f32, hi[1] as f32];
                }
                ShapeKind::Polygon { first, count } => {
                    g.kind = 2;
                    g.first = first;
                    g.count = count;
                }
            }
            g
        })
        .collect();
    let verts: Arc<[[f32; 2]]> = input.verts.iter().map(|v| [v[0] as f32, v[1] as f32]).collect();
    let g = input.grid;
    let params = Params { w: g.w, h: g.h, pitch: g.pitch, tiles_x: lists.tiles_x, margin: m as f32, list_at: lists.starts.len() as u32, pad: [0; 2] };
    let tiles = (lists.tiles_x, lists.tiles_y);
    let tile_data: Arc<[u32]> = lists.starts.iter().chain(&lists.shapes).copied().collect();
    let rx = queue.submit_flight(move |d, q| start(d, q, &gpu_shapes, &verts, &tile_data, params, tiles));
    let words = rx.recv().map_err(|e| StageError::DeviceLost(e.to_string()))?.map_err(StageError::from)?;
    Ok(words.into_iter().map(|w| w as u8).collect())
}

fn start(d: &wgpu::Device, q: &wgpu::Queue, shapes: &[GpuShape], verts: &[[f32; 2]], tile_data: &[u32], params: Params, tiles: (u32, u32)) -> Flight<Vec<u32>> {
    let k = kernel(d);
    let shapes_b = buf(d, "shapes", bytemuck::cast_slice(shapes), wgpu::BufferUsages::STORAGE);
    let verts_b = buf(d, "verts", bytemuck::cast_slice(verts), wgpu::BufferUsages::STORAGE);
    let tiles_b = buf(d, "tile_data", bytemuck::cast_slice(tile_data), wgpu::BufferUsages::STORAGE);
    let params_b = buf(d, "params", bytemuck::bytes_of(&params), wgpu::BufferUsages::UNIFORM);
    let size = params.w as u64 * params.h as u64 * 4;
    let out_b = d.create_buffer(&wgpu::BufferDescriptor { label: Some("pixels"), size, usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
    let bg = d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &k.bgl,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: shapes_b.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: verts_b.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: tiles_b.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 3, resource: params_b.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 4, resource: out_b.as_entire_binding() },
        ],
    });
    let mut enc = d.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_compute_pass(&Default::default());
        pass.set_pipeline(&k.pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.dispatch_workgroups(tiles.0, tiles.1, 1);
    }
    let read_out = d.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    enc.copy_buffer_to_buffer(&out_b, 0, &read_out, 0, size);
    q.submit([enc.finish()]);
    let done = Arc::new(AtomicBool::new(false));
    let done_cb = done.clone();
    read_out.slice(..).map_async(wgpu::MapMode::Read, move |_| {
        done_cb.store(true, Ordering::Release);
    });
    Flight::new(
        move || done.load(Ordering::Acquire),
        move || {
            let data = read_out.slice(..).get_mapped_range().expect("layer raster output");
            bytemuck::cast_slice::<u8, u32>(&data).to_vec()
        },
    )
}
