//! Rasterising a fabrication layer to a bitmap as a [`Stage`] (T3.078, ARCH_REND_006,
//! ARCH_OUT_010, REQ_UI_296, REQ_UI_297). The fabrication data comparison and the raster outputs
//! use it.
//!
//! A layer is a list of [`Drawn`] shapes (capsules for tracks and round flashes, rectangles,
//! polygons), each dark or clear, painted in order. Pixel `(x, y)` is sampled at its centre
//! `origin + (x * pitch + pitch / 2, y * pitch + pitch / 2)` without anti-aliasing and is set when
//! the last shape whose outline contains the centre (boundary included) is dark.
//!
//! One answer, two ways to find it. The only decision is [`covers`], an integer predicate on
//! nanometre coordinates (exact in `i128`); floating point never decides a pixel.
//!
//! * On the CPU a scan converter walks the rows each shape touches, fills the pixels it can prove
//!   inside (by a margin of one pixel) and applies [`covers`] to the few pixels near an outline.
//! * On the GPU ([`ticad_gpu::layer_raster`]) a compute kernel sorts pixels into clear, dark and
//!   undecided with an f32 margin larger than every rounding error; [`RasterJob::resolve`]
//!   decides each undecided pixel (those on or near shape edges) with [`covers`] over the shapes
//!   near it, in drawing order.
//!
//! So both paths return the same bitmap, pixel for pixel, on any adapter and on none.
//!
//! The kernel is a compute pass over the same shape primitives the board renderer draws, not the
//! renderer's draw pipeline: `ticad-fab` sits below `ticad-render` (which depends on it through
//! `ticad-core`), and a compute pass gives the sample-at-centre rule exactly, which a rasteriser's
//! fill rules do not. Writers of text formats (Gerber, Excellon) never use this module: they stay
//! on the CPU.
//!
//! [`compare_layers`] finds the differences between two layers: the rasters yield candidate
//! regions (connected pixels that differ), and each region is confirmed with exact geometry at
//! four sample points inside every pixel; a region the finer sampling does not confirm is dropped.

use rayon::prelude::*;
use ticad_gpu::layer_raster::{self as lr, LayerGrid, LayerInput, ShapeKind as GKind};
use ticad_gpu::{Candidates, ComputeQueue, Dispatch, Path, SizeClass, Stage, StageError, StageId};
use ticad_model::{Nm, Point, Rect};

/// The stage id in the dispatch table.
pub const RASTER_STAGE: StageId = StageId::new("fab.layer_raster");

/// Largest distance of a shape coordinate (or radius) from the grid origin, and of the far edge of
/// the grid from it: with these the exact tests stay inside `i128`.
const MAX_SHAPE: i64 = 1 << 29;
const MAX_EXTENT: i64 = 1 << 30;

/// The outline of a shape, in board nanometres.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Every point within `r` of the segment `a`-`b` (a track; a round flash when `a == b`).
    Capsule { a: Point, b: Point, r: Nm },
    /// The rectangle, boundary included.
    Rect(Rect),
    /// The polygon (even-odd rule, at least three vertices), boundary included.
    Polygon(Vec<Point>),
}

/// A shape and its polarity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drawn {
    pub shape: Shape,
    pub dark: bool,
}

/// Why a layer cannot be rasterised.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RasterError {
    /// The grid is empty, its pitch is zero or odd, or it is larger than 2^30 nm.
    BadGrid,
    /// A shape is malformed or lies more than 2^29 nm from the grid origin.
    BadShape(usize),
    /// The two layers of a comparison are not on the same grid.
    GridMismatch,
}

impl std::fmt::Display for RasterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RasterError::BadGrid => f.write_str("the raster grid is empty, has an odd pitch or is too large"),
            RasterError::BadShape(k) => write!(f, "shape {k} is malformed or too far from the grid origin"),
            RasterError::GridMismatch => f.write_str("the two layers are not on the same grid"),
        }
    }
}

impl std::error::Error for RasterError {}

/// A shape relative to the grid origin.
#[derive(Clone, Debug)]
enum Rel {
    Capsule { a: (i64, i64), b: (i64, i64), r: i64 },
    Rect { x0: i64, y0: i64, x1: i64, y1: i64 },
    Polygon { first: usize, count: usize },
}

/// A pixel bitmap, one byte per pixel (1 = dark), row-major.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bitmap {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

impl Bitmap {
    pub fn get(&self, x: u32, y: u32) -> bool {
        self.px[y as usize * self.w as usize + x as usize] != 0
    }

    /// Number of dark pixels.
    pub fn count(&self) -> usize {
        self.px.iter().filter(|&&p| p != 0).count()
    }
}

/// One layer to rasterise: the grid and the shapes in drawing order.
pub struct RasterJob {
    pub origin: Point,
    pub pitch: Nm,
    pub w: u32,
    pub h: u32,
    shapes: Vec<Rel>,
    dark: Vec<bool>,
    /// Polygon vertices relative to the origin.
    verts: Vec<(i64, i64)>,
    /// The same shapes in the form the kernel takes.
    gpu_shapes: Vec<lr::LayerShape>,
    gpu_verts: Vec<[f64; 2]>,
}

impl RasterJob {
    /// A job over the `w` x `h` pixels from `origin` (the corner of pixel (0, 0)), `pitch` nm per
    /// pixel (even, so that pixel centres are integers).
    pub fn new(origin: Point, pitch: Nm, w: u32, h: u32, drawn: &[Drawn]) -> Result<RasterJob, RasterError> {
        if w == 0 || h == 0 || pitch <= 0 || pitch % 2 != 0 || pitch > MAX_EXTENT || w.max(h) as i64 * pitch > MAX_EXTENT {
            return Err(RasterError::BadGrid);
        }
        let rel = |p: Point| (p.x - origin.x, p.y - origin.y);
        let near = |p: (i64, i64)| p.0.abs() <= MAX_SHAPE && p.1.abs() <= MAX_SHAPE;
        let mut job = RasterJob { origin, pitch, w, h, shapes: Vec::new(), dark: Vec::new(), verts: Vec::new(), gpu_shapes: Vec::new(), gpu_verts: Vec::new() };
        for (k, d) in drawn.iter().enumerate() {
            let (rs, kind) = match &d.shape {
                Shape::Capsule { a, b, r } => {
                    let (a, b) = (rel(*a), rel(*b));
                    if !(near(a) && near(b) && (0..=MAX_SHAPE).contains(r)) {
                        return Err(RasterError::BadShape(k));
                    }
                    (Rel::Capsule { a, b, r: *r }, GKind::Capsule { a: [a.0 as f64, a.1 as f64], b: [b.0 as f64, b.1 as f64], r: *r as f64 })
                }
                Shape::Rect(r) => {
                    let (lo, hi) = (rel(r.min), rel(r.max));
                    if !(near(lo) && near(hi) && lo.0 <= hi.0 && lo.1 <= hi.1) {
                        return Err(RasterError::BadShape(k));
                    }
                    (Rel::Rect { x0: lo.0, y0: lo.1, x1: hi.0, y1: hi.1 }, GKind::Rect { lo: [lo.0 as f64, lo.1 as f64], hi: [hi.0 as f64, hi.1 as f64] })
                }
                Shape::Polygon(pts) => {
                    if pts.len() < 3 || pts.len() >= u32::MAX as usize / 4 || !pts.iter().all(|&p| near(rel(p))) {
                        return Err(RasterError::BadShape(k));
                    }
                    let first = job.verts.len();
                    for &p in pts {
                        let r = rel(p);
                        job.verts.push(r);
                        job.gpu_verts.push([r.0 as f64, r.1 as f64]);
                    }
                    (Rel::Polygon { first, count: pts.len() }, GKind::Polygon { first: first as u32, count: pts.len() as u32 })
                }
            };
            job.shapes.push(rs);
            job.dark.push(d.dark);
            job.gpu_shapes.push(lr::LayerShape { kind, dark: d.dark });
        }
        Ok(job)
    }

    fn grid(&self) -> LayerGrid {
        LayerGrid { w: self.w, h: self.h, pitch: self.pitch as u32 }
    }

    fn input(&self) -> LayerInput<'_> {
        LayerInput { grid: self.grid(), shapes: &self.gpu_shapes, verts: &self.gpu_verts }
    }

    fn half(&self) -> i64 {
        self.pitch / 2
    }

    /// The centre of pixel `(x, y)` relative to the origin.
    fn centre(&self, x: i64, y: i64) -> (i64, i64) {
        (x * self.pitch + self.half(), y * self.pitch + self.half())
    }

    /// The exact test: does the outline of shape `k` contain the point `(px, py)` (relative to
    /// the origin, boundary included)?
    fn covers(&self, k: usize, px: i64, py: i64) -> bool {
        match &self.shapes[k] {
            Rel::Capsule { a, b, r } => capsule_covers(*a, *b, *r, px, py),
            Rel::Rect { x0, y0, x1, y1 } => *x0 <= px && px <= *x1 && *y0 <= py && py <= *y1,
            Rel::Polygon { first, count } => polygon_covers(&self.verts[*first..*first + *count], px, py),
        }
    }

    /// Whether the point is dark: the polarity of the last shape in `order` that covers it.
    fn dark_at(&self, order: impl Iterator<Item = u32>, px: i64, py: i64) -> bool {
        let mut dark = false;
        for k in order {
            if self.covers(k as usize, px, py) {
                dark = self.dark[k as usize];
            }
        }
        dark
    }

    /// Whether the point `(px, py)` (relative to the origin) is dark, by the exact test over every
    /// shape in drawing order. Slow (every shape); the reference the fast paths must equal.
    pub fn dark_exact(&self, px: i64, py: i64) -> bool {
        self.dark_at(0..self.shapes.len() as u32, px, py)
    }

    /// The reference raster: [`RasterJob::dark_exact`] at every pixel centre. Slow; for tests.
    pub fn reference(&self) -> Bitmap {
        let mut px = vec![0u8; self.w as usize * self.h as usize];
        px.par_chunks_mut(self.w as usize).enumerate().for_each(|(y, row)| {
            for (x, p) in row.iter_mut().enumerate() {
                let (cx, cy) = self.centre(x as i64, y as i64);
                *p = self.dark_exact(cx, cy) as u8;
            }
        });
        Bitmap { w: self.w, h: self.h, px }
    }

    /// Confirm the candidates of the stage: the bitmap the CPU path produces. DARK candidates are
    /// certain by the margin argument of [`ticad_gpu::layer_raster`]; each UNDECIDED one is decided
    /// by the exact test over the shapes near it, in drawing order.
    pub fn resolve(&self, cands: Vec<(u32, u8)>) -> Bitmap {
        let mut px = vec![0u8; self.w as usize * self.h as usize];
        let lists = cands.iter().any(|c| c.1 == lr::UNDECIDED).then(|| lr::tile_lists(&self.input()));
        let decided: Vec<(u32, bool)> = cands
            .into_par_iter()
            .filter_map(|(k, class)| match class {
                lr::DARK => Some((k, true)),
                lr::UNDECIDED => {
                    let (x, y) = (k % self.w, k / self.w);
                    let near = lists.as_ref().map_or(&[][..], |l| l.near(x, y));
                    let (cx, cy) = self.centre(x as i64, y as i64);
                    Some((k, self.dark_at(near.iter().copied(), cx, cy)))
                }
                _ => None,
            })
            .collect();
        for (k, dark) in decided {
            px[k as usize] = dark as u8;
        }
        Bitmap { w: self.w, h: self.h, px }
    }

    fn fits(&self) -> bool {
        self.w as u64 * self.h as u64 <= lr::MAX_PIXELS
    }

    /// The candidates of the CPU path: every dark pixel, none undecided.
    fn cpu_candidates(&self) -> Vec<(u32, u8)> {
        let bm = self.scan_convert();
        bm.px.iter().enumerate().filter(|&(_, &p)| p != 0).map(|(k, _)| (k as u32, lr::DARK)).collect()
    }
}

/// `p` is within `r` of the segment `a`-`b`, exactly. Coordinates are at most 2^30 apart, so the
/// squares and products fit `i128`.
fn capsule_covers(a: (i64, i64), b: (i64, i64), r: i64, px: i64, py: i64) -> bool {
    let (dx, dy) = ((b.0 - a.0) as i128, (b.1 - a.1) as i128);
    let (wx, wy) = ((px - a.0) as i128, (py - a.1) as i128);
    let r2 = r as i128 * r as i128;
    let len2 = dx * dx + dy * dy;
    let dot = wx * dx + wy * dy;
    if len2 == 0 || dot <= 0 {
        wx * wx + wy * wy <= r2
    } else if dot >= len2 {
        let (ex, ey) = ((px - b.0) as i128, (py - b.1) as i128);
        ex * ex + ey * ey <= r2
    } else {
        let cross = dx * wy - dy * wx;
        cross * cross <= r2 * len2
    }
}

/// `p` is on or inside the polygon (even-odd), exactly.
fn polygon_covers(v: &[(i64, i64)], px: i64, py: i64) -> bool {
    let mut inside = false;
    let mut prev = v[v.len() - 1];
    for &cur in v {
        let (dx, dy) = ((cur.0 - prev.0) as i128, (cur.1 - prev.1) as i128);
        let (wx, wy) = ((px - prev.0) as i128, (py - prev.1) as i128);
        let cross = dx * wy - dy * wx;
        if cross == 0 && px >= prev.0.min(cur.0) && px <= prev.0.max(cur.0) && py >= prev.1.min(cur.1) && py <= prev.1.max(cur.1) {
            return true;
        }
        if (prev.1 > py) != (cur.1 > py) {
            // The point is left of an upward edge (right of a downward one): the ray to +x crosses.
            if (dy > 0) == (cross > 0) {
                inside = !inside;
            }
        }
        prev = cur;
    }
    inside
}

/// One run of pixels `x0..=x1` of row `y` that shape `shape` may cover. `certain` runs are inside
/// the shape by more than a pixel; the others are decided pixel by pixel with [`covers`].
#[derive(Clone, Copy, Debug)]
struct Op {
    y: u32,
    shape: u32,
    x0: u32,
    x1: u32,
    certain: bool,
}

fn div_floor(a: f64, b: f64) -> i64 {
    (a / b).floor() as i64
}

fn div_ceil(a: f64, b: f64) -> i64 {
    (a / b).ceil() as i64
}

impl RasterJob {
    /// The CPU path: scan-convert every shape into runs, then paint the runs row by row in drawing
    /// order. Rows are independent and painted in parallel.
    fn scan_convert(&self) -> Bitmap {
        let per_shape: Vec<Vec<Op>> = (0..self.shapes.len()).into_par_iter().map(|k| self.ops(k)).collect();
        let mut starts = vec![0usize; self.h as usize + 1];
        for o in per_shape.iter().flatten() {
            starts[o.y as usize + 1] += 1;
        }
        for y in 0..self.h as usize {
            starts[y + 1] += starts[y];
        }
        let mut fill = starts.clone();
        let mut ops = vec![Op { y: 0, shape: 0, x0: 0, x1: 0, certain: false }; starts[self.h as usize]];
        for o in per_shape.iter().flatten() {
            ops[fill[o.y as usize]] = *o;
            fill[o.y as usize] += 1;
        }
        let mut px = vec![0u8; self.w as usize * self.h as usize];
        px.par_chunks_mut(self.w as usize).enumerate().for_each(|(y, row)| {
            for o in &ops[starts[y]..starts[y + 1]] {
                let dark = self.dark[o.shape as usize] as u8;
                if o.certain {
                    row[o.x0 as usize..=o.x1 as usize].fill(dark);
                } else {
                    for x in o.x0..=o.x1 {
                        let (cx, cy) = self.centre(x as i64, y as i64);
                        if self.covers(o.shape as usize, cx, cy) {
                            row[x as usize] = dark;
                        }
                    }
                }
            }
        });
        Bitmap { w: self.w, h: self.h, px }
    }

    /// Push the pixel run `[x0, x1]` (any integers; clipped to the grid) of row `y`.
    fn push(&self, out: &mut Vec<Op>, k: usize, y: i64, x0: i64, x1: i64, certain: bool) {
        let (x0, x1) = (x0.max(0), x1.min(self.w as i64 - 1));
        if x0 <= x1 {
            out.push(Op { y: y as u32, shape: k as u32, x0: x0 as u32, x1: x1 as u32, certain });
        }
    }

    /// Pixel columns whose centres lie in `[lo, hi]` (relative nm, f64), widened by `slack`.
    fn cols(&self, lo: f64, hi: f64, slack: f64) -> (i64, i64) {
        let (p, h) = (self.pitch as f64, self.half() as f64);
        (div_ceil(lo - slack - h, p), div_floor(hi + slack - h, p))
    }

    /// Pixel rows whose centres lie in `[lo, hi]`, clipped to the grid.
    fn rows(&self, lo: f64, hi: f64, slack: f64) -> std::ops::RangeInclusive<i64> {
        let (a, b) = self.cols(lo, hi, slack);
        a.max(0)..=b.min(self.h as i64 - 1)
    }

    fn ops(&self, k: usize) -> Vec<Op> {
        let mut out = Vec::new();
        let (p, half) = (self.pitch as f64, self.half() as f64);
        match &self.shapes[k] {
            Rel::Rect { x0, y0, x1, y1 } => {
                let (c0, c1) = self.cols(*x0 as f64, *x1 as f64, 0.0);
                for y in self.rows(*y0 as f64, *y1 as f64, 0.0) {
                    // The rows and columns are exact: the bounds are integers, the pitch even.
                    self.push(&mut out, k, y, c0, c1, true);
                }
            }
            Rel::Capsule { a, b, r } => {
                let (ax, ay, bx, by, r) = (a.0 as f64, a.1 as f64, b.0 as f64, b.1 as f64, *r as f64);
                let reach = r + p;
                for y in self.rows(ay.min(by), ay.max(by), reach) {
                    let cy = y as f64 * p + half;
                    // The part of the segment within `reach` of the row; the capsule's cells on the
                    // row lie within `reach` of it.
                    let dy = by - ay;
                    let (t0, t1) = if dy == 0.0 {
                        if (ay - cy).abs() <= reach { (0.0, 1.0) } else { continue }
                    } else {
                        let (u, v) = ((cy - reach - ay) / dy, (cy + reach - ay) / dy);
                        (u.min(v).max(0.0), u.max(v).min(1.0))
                    };
                    if t0 > t1 {
                        continue;
                    }
                    let (xa, xb) = (ax + (bx - ax) * t0, ax + (bx - ax) * t1);
                    let (c0, c1) = self.cols(xa.min(xb), xa.max(xb), reach);
                    // A round flash: the middle of each row is inside by more than a pixel.
                    let core = (a == b && r > p).then(|| {
                        let d = cy - ay;
                        let rr = r - p;
                        (d.abs() < rr).then(|| (rr * rr - d * d).sqrt())
                    });
                    match core.flatten() {
                        Some(hw) => {
                            let (m0, m1) = self.cols(ax - hw, ax + hw, 0.0);
                            self.push(&mut out, k, y, c0, m0 - 1, false);
                            self.push(&mut out, k, y, m0, m1, true);
                            self.push(&mut out, k, y, m1 + 1, c1, false);
                        }
                        None => self.push(&mut out, k, y, c0, c1, false),
                    }
                }
            }
            Rel::Polygon { first, count } => self.polygon_ops(k, &self.verts[*first..*first + *count], &mut out),
        }
        out
    }

    fn polygon_ops(&self, k: usize, v: &[(i64, i64)], out: &mut Vec<Op>) {
        let (p, half) = (self.pitch as f64, self.half());
        let (ymin, ymax) = (v.iter().map(|q| q.1).min().unwrap(), v.iter().map(|q| q.1).max().unwrap());
        let (xmin, xmax) = (v.iter().map(|q| q.0).min().unwrap(), v.iter().map(|q| q.0).max().unwrap());
        let rows = self.rows(ymin as f64, ymax as f64, 0.0);
        if rows.is_empty() {
            return;
        }
        let (r0, r1) = (*rows.start(), *rows.end());
        // A row through a vertex has boundary points the crossing rule does not see (a horizontal
        // edge, a vertex that touches the row): its pixels are all decided exactly.
        let mut vertex_rows: Vec<i64> = v.iter().filter(|q| (q.1 - half).rem_euclid(self.pitch) == 0).map(|q| (q.1 - half) / self.pitch).collect();
        vertex_rows.sort_unstable();
        let mut cross: Vec<Vec<f64>> = vec![Vec::new(); (r1 - r0 + 1) as usize];
        let mut prev = v[v.len() - 1];
        for &cur in v {
            if prev.1 != cur.1 {
                let (lo, hi) = (prev.1.min(cur.1), prev.1.max(cur.1));
                // Rows with lo <= centre < hi.
                let j0 = (lo - half).div_euclid(self.pitch) + i64::from((lo - half).rem_euclid(self.pitch) != 0);
                let j1 = (hi - half).div_euclid(self.pitch) + i64::from((hi - half).rem_euclid(self.pitch) != 0) - 1;
                for j in j0.max(r0)..=j1.min(r1) {
                    let cy = j as f64 * p + half as f64;
                    let x = prev.0 as f64 + (cy - prev.1 as f64) * (cur.0 - prev.0) as f64 / (cur.1 - prev.1) as f64;
                    cross[(j - r0) as usize].push(x);
                }
            }
            prev = cur;
        }
        for j in r0..=r1 {
            let xs = &mut cross[(j - r0) as usize];
            if vertex_rows.binary_search(&j).is_ok() || !xs.len().is_multiple_of(2) {
                let (c0, c1) = self.cols(xmin as f64, xmax as f64, 0.0);
                self.push(out, k, j, c0, c1, false);
                continue;
            }
            xs.sort_unstable_by(f64::total_cmp);
            for pair in xs.chunks(2) {
                let (xa, xb) = (pair[0], pair[1]);
                let (lo_e, hi_e) = self.cols(xa, xb, p);
                let (cert_lo, cert_hi) = (div_floor(xa + p - half as f64, p) + 1, div_ceil(xb - p - half as f64, p) - 1);
                if cert_lo <= cert_hi {
                    self.push(out, k, j, lo_e, cert_lo - 1, false);
                    self.push(out, k, j, cert_lo, cert_hi, true);
                    self.push(out, k, j, cert_hi + 1, hi_e, false);
                } else {
                    self.push(out, k, j, lo_e, hi_e, false);
                }
            }
        }
    }
}

/// The stage: which pixels of a layer are dark. The GPU path returns the DARK and UNDECIDED
/// pixels (`(row-major index, class)`); the CPU path returns the dark pixels.
pub struct LayerRasteriser;

impl Stage for LayerRasteriser {
    type Input = RasterJob;
    type Candidate = (u32, u8);

    fn id(&self) -> StageId {
        RASTER_STAGE
    }

    fn size_class(&self, input: &RasterJob) -> SizeClass {
        SizeClass::from_item_count(input.w as usize * input.h as usize / 32)
    }

    fn run_cpu(&self, input: &RasterJob) -> Candidates<(u32, u8)> {
        Candidates::new(input.cpu_candidates())
    }

    fn run_gpu(&self, device: &ComputeQueue, input: &RasterJob) -> Result<Candidates<(u32, u8)>, StageError> {
        if !input.fits() {
            return Err(StageError::PassFailed("layer too large for one pass".into()));
        }
        let classes = lr::classify_pixels(device, &input.input())?;
        Ok(Candidates::new(classes.into_iter().enumerate().filter(|&(_, c)| c != lr::CLEAR).map(|(k, c)| (k as u32, c)).collect()))
    }
}

/// Whether `job` goes to the GPU under `dispatch`: it has a device, the table (or the
/// `gpu.compute` setting) says GPU for a layer of this size, and the layer fits one pass.
pub fn raster_on_gpu(dispatch: &Dispatch, job: &RasterJob) -> bool {
    job.fits() && dispatch.pool().is_some() && dispatch.get(&RASTER_STAGE, LayerRasteriser.size_class(job)) == Path::Gpu
}

/// Rasterise a layer through `dispatch` (CPU only without one) and confirm the candidates.
pub fn rasterise_layer(dispatch: Option<&Dispatch>, job: &RasterJob) -> Bitmap {
    match dispatch {
        Some(d) => d.run(&LayerRasteriser, job).confirm(|c| job.resolve(c)),
        None => job.resolve(LayerRasteriser.run_cpu(job).confirm(|c| c)),
    }
}

/// A confirmed difference between two layers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Difference {
    /// The bounding box of the differing pixels.
    pub region: Rect,
    /// Pixels of the region that differ at their centres.
    pub pixels: u32,
    /// Of the four sample points inside each of those pixels, how many differ exactly.
    pub samples: u32,
}

/// Compare two layers on the same grid. Both are rasterised through `dispatch`; the pixels that
/// differ are grouped into candidate regions (8-connected); a region is a [`Difference`] when exact
/// geometry confirms it: at four points inside each differing pixel (a quarter pitch from its
/// centre) the layers' exact darkness differs somewhere. Regions are ordered by their first pixel
/// in row-major order, so the result does not depend on the path or the thread count.
pub fn compare_layers(dispatch: Option<&Dispatch>, a: &RasterJob, b: &RasterJob) -> Result<Vec<Difference>, RasterError> {
    if (a.origin, a.pitch, a.w, a.h) != (b.origin, b.pitch, b.w, b.h) {
        return Err(RasterError::GridMismatch);
    }
    let (ba, bb) = (rasterise_layer(dispatch, a), rasterise_layer(dispatch, b));
    let (w, h) = (a.w as usize, a.h as usize);
    let differs: Vec<bool> = ba.px.par_iter().zip(&bb.px).map(|(x, y)| x != y).collect();
    if !differs.iter().any(|&d| d) {
        return Ok(Vec::new());
    }
    let (la, lb) = (lr::tile_lists(&a.input()), lr::tile_lists(&b.input()));
    let off = a.pitch / 4;
    let mut seen = vec![false; w * h];
    let mut found = Vec::new();
    for start in 0..w * h {
        if !differs[start] || seen[start] {
            continue;
        }
        // The region of pixels connected to `start`.
        let mut stack = vec![start];
        seen[start] = true;
        let mut region: Vec<usize> = Vec::new();
        while let Some(k) = stack.pop() {
            region.push(k);
            let (x, y) = (k % w, k / w);
            for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let n = ny * w + nx;
                    if differs[n] && !seen[n] {
                        seen[n] = true;
                        stack.push(n);
                    }
                }
            }
        }
        let samples: u32 = region
            .par_iter()
            .map(|&k| {
                let (x, y) = ((k % w) as u32, (k / w) as u32);
                let (cx, cy) = a.centre(x as i64, y as i64);
                let (na, nb) = (la.near(x, y), lb.near(x, y));
                [(-off, -off), (off, -off), (-off, off), (off, off)]
                    .iter()
                    .filter(|&&(dx, dy)| a.dark_at(na.iter().copied(), cx + dx, cy + dy) != b.dark_at(nb.iter().copied(), cx + dx, cy + dy))
                    .count() as u32
            })
            .sum();
        if samples > 0 {
            let mut bbox = Rect::EMPTY;
            for &k in &region {
                bbox.add_point(Point::new((k % w) as i64, (k / w) as i64));
            }
            let corner = |x: i64, y: i64| Point::new(a.origin.x + x * a.pitch, a.origin.y + y * a.pitch);
            found.push((start, Difference { region: Rect { min: corner(bbox.min.x, bbox.min.y), max: corner(bbox.max.x + 1, bbox.max.y + 1) }, pixels: region.len() as u32, samples }));
        }
    }
    found.sort_by_key(|f| f.0);
    Ok(found.into_iter().map(|f| f.1).collect())
}
