//! The clearance map and the search heuristic of the autorouter as [`Stage`]s (T3.076,
//! ARCH_REND_006, ARCH_ROUTE_003, REQ_UI_296, REQ_UI_297).
//!
//! Two stages are offloaded:
//!
//! * [`ClearanceRaster`] rasterises, per layer and tile, the cells that the capsule obstacles
//!   (tracks, vias, round pads) block for a track or via of the route's size;
//! * [`HeuristicField`] builds the octile distance field the A* search uses as its heuristic.
//!
//! Why the GPU cannot change the map. A capsule blocks a cell when the distance from the cell
//! centre to its centreline is below a threshold the CPU computes in f64 (`gap`). The GPU works
//! in f32 and answers FREE or BLOCKED only when the distance is further from the threshold than a
//! margin of sixteen times its worst rounding error ([`ticad_gpu::clearance_raster::margin`]); the
//! cells inside the margin come back UNDECIDED and [`RasterJob::resolve`] decides each of them
//! with the same f64 `gap` test the CPU path uses, over the capsules near the cell. So a cell is
//! blocked on the GPU path exactly when the CPU path blocks it: the maps agree cell for cell.
//! Obstacles with polygons, arcs or zone fills are not given to the stage; the CPU path
//! rasterises them as before. Nothing in the map depends on the order the GPU returns cells.
//!
//! Why the GPU cannot change the path. The heuristic is an integer pair per cell, the larger and
//! the smaller of the axis distances to the target cell. The shader computes it in u32 and the CPU
//! checks every cell against the same integer formula before the search reads it; the cost is then
//! formed from the two integers by the one expression the CPU path uses. The field is therefore
//! bit for bit the CPU's, the heap keys are equal, and the search returns the same path. The
//! found path is replayed through the exact checker as before.

use rayon::prelude::*;
use ticad_geom::prim::{gap, P};
use ticad_geom::Prim;
use ticad_gpu::clearance_raster::{self as cr, RasterCap, RasterGrid};
use ticad_gpu::{Candidates, ComputeQueue, Dispatch, Path, SizeClass, Stage, StageError, StageId};
use ticad_model::{LayerId, Nm, Point, Rect};

/// The stage ids in the dispatch table.
pub const RASTER_STAGE: StageId = StageId::new("route.clearance_raster");
pub const FIELD_STAGE: StageId = StageId::new("route.heuristic_field");

/// Most cells one pass handles (see [`ticad_gpu::clearance_raster`]).
const MAX_CELLS: u64 = 16 * 1024 * 1024;

/// The size class of a window of `cells` cells: the work is the cells, a few dozen to the item.
fn window_class(cells: usize) -> SizeClass {
    SizeClass::from_item_count(cells / 32)
}

/// Whether a `w` x `h` window at `pitch` goes to the GPU under `dispatch`: it has a device, the
/// table (or the `gpu.compute` setting) says GPU for a window of this size, and the window fits one
/// pass.
pub fn raster_on_gpu(dispatch: &Dispatch, w: usize, h: usize, pitch: Nm) -> bool {
    fits(w, h, pitch) && dispatch.pool().is_some() && dispatch.get(&RASTER_STAGE, window_class(w * h)) == Path::Gpu
}

fn fits(w: usize, h: usize, pitch: Nm) -> bool {
    w > 0 && h > 0 && pitch > 0 && (w as u64 * h as u64) <= MAX_CELLS && w.max(h) as u64 * pitch as u64 <= u32::MAX as u64 / 2 && pitch <= u32::MAX as i64
}

/// One capsule of an obstacle: a cell is blocked when a disc of the route's radius centred on it
/// is nearer than `thr` to the capsule (the obstacle's required clearance plus half a pitch).
/// `win` is the inclusive window of cells the CPU path tests against the obstacle.
#[derive(Clone, Copy, Debug)]
pub struct CapObstacle {
    pub a: P,
    pub b: P,
    pub r: f64,
    pub thr: f64,
    pub win: [usize; 4],
}

/// The input of [`ClearanceRaster`]: one layer of one window.
pub struct RasterJob {
    /// The centre of cell (0, 0).
    pub origin: Point,
    pub pitch: Nm,
    pub w: usize,
    pub h: usize,
    /// Radius of the disc whose clearance is tested.
    pub disc_r: Nm,
    pub caps: Vec<CapObstacle>,
}

impl RasterJob {
    fn grid(&self) -> RasterGrid {
        RasterGrid { w: self.w as u32, h: self.h as u32, pitch: self.pitch as u32 }
    }

    fn raster_caps(&self) -> Vec<RasterCap> {
        let (ox, oy) = (self.origin.x as f64, self.origin.y as f64);
        self.caps
            .iter()
            .map(|c| RasterCap {
                a: [c.a.x - ox, c.a.y - oy],
                b: [c.b.x - ox, c.b.y - oy],
                reach: c.r + self.disc_r as f64 + c.thr,
                win: [c.win[0] as u32, c.win[1] as u32, c.win[2] as u32, c.win[3] as u32],
            })
            .collect()
    }

    fn candidates(classes: Vec<u8>) -> Candidates<(u32, u8)> {
        Candidates::new(classes.into_iter().enumerate().filter(|&(_, c)| c != cr::FREE).map(|(k, c)| (k as u32, c)).collect())
    }

    /// The exact CPU test of one cell: some capsule of a window holding the cell is nearer than
    /// its threshold, by the `gap` of a disc and a capsule.
    fn blocked_exact(&self, near: &[u32], x: usize, y: usize) -> bool {
        let p = P::new((self.origin.x + x as Nm * self.pitch) as f64, (self.origin.y + y as Nm * self.pitch) as f64);
        let disc = Prim::Cap { a: p, b: p, r: self.disc_r as f64 };
        near.iter().any(|&k| {
            let c = &self.caps[k as usize];
            x >= c.win[0] && y >= c.win[1] && x <= c.win[2] && y <= c.win[3] && gap(&disc, &Prim::Cap { a: c.a, b: c.b, r: c.r }) < c.thr
        })
    }

    /// The exact test of cell `(x, y)` over the capsules `near` (indices), for tests.
    #[doc(hidden)]
    pub fn blocked_exact_for_test(&self, near: &[u32], x: usize, y: usize) -> bool {
        self.blocked_exact(near, x, y)
    }

    /// The stage's capsules in the form the kernel takes, for tests.
    #[doc(hidden)]
    pub fn raster_caps_for_test(&self) -> Vec<RasterCap> {
        self.raster_caps()
    }

    /// Candidates from per-cell classes, for tests.
    #[doc(hidden)]
    pub fn candidates_for_test(classes: Vec<u8>) -> Vec<(u32, u8)> {
        classes.into_iter().enumerate().filter(|&(_, c)| c != cr::FREE).map(|(k, c)| (k as u32, c)).collect()
    }

    /// Confirm the candidates of the stage: the cells (row-major index) the CPU path would block,
    /// ascending. BLOCKED candidates are certain by the margin argument of the module; each
    /// UNDECIDED one is decided by the exact test.
    pub fn resolve(&self, cands: Vec<(u32, u8)>) -> Vec<u32> {
        let undecided = cands.iter().any(|c| c.1 == cr::UNDECIDED);
        let lists = undecided.then(|| cr::tile_lists(self.grid(), &self.raster_caps()));
        cands
            .into_par_iter()
            .filter(|&(k, class)| match class {
                cr::BLOCKED => true,
                _ => {
                    let (x, y) = (k as usize % self.w, k as usize / self.w);
                    self.blocked_exact(lists.as_ref().map_or(&[], |l| l.near(x as u32, y as u32)), x, y)
                }
            })
            .map(|c| c.0)
            .collect()
    }
}

/// Which cells of a layer the capsule obstacles may block: [`cr::BLOCKED`] and [`cr::UNDECIDED`]
/// cells, row-major index first.
pub struct ClearanceRaster;

impl Stage for ClearanceRaster {
    type Input = RasterJob;
    /// `(cell index, class)`.
    type Candidate = (u32, u8);

    fn id(&self) -> StageId {
        RASTER_STAGE
    }

    fn size_class(&self, input: &RasterJob) -> SizeClass {
        window_class(input.w * input.h)
    }

    fn run_cpu(&self, input: &RasterJob) -> Candidates<(u32, u8)> {
        RasterJob::candidates(cr::classify_cells_cpu(input.grid(), &input.raster_caps()))
    }

    fn run_gpu(&self, device: &ComputeQueue, input: &RasterJob) -> Result<Candidates<(u32, u8)>, StageError> {
        if !fits(input.w, input.h, input.pitch) {
            return Err(StageError::PassFailed("window too large for one pass".into()));
        }
        Ok(RasterJob::candidates(cr::classify_cells(device, input.grid(), &input.raster_caps())?))
    }
}

/// Rasterise `caps` for a `w` x `h` window through `dispatch` and set the blocked cells in `g`
/// (row-major, `w * h`).
#[allow(clippy::too_many_arguments)]
pub fn mark_caps(dispatch: &Dispatch, origin: Point, pitch: Nm, w: usize, h: usize, disc_r: Nm, caps: &[CapObstacle], g: &mut [bool]) {
    let job = RasterJob { origin, pitch, w, h, disc_r, caps: caps.to_vec() };
    for k in dispatch.run(&ClearanceRaster, &job).confirm(|c| job.resolve(c)) {
        g[k as usize] = true;
    }
}

/// The octile heuristic field of a `w` x `h` window for the target cell `(tx, ty)`: per cell,
/// row-major, `(max(|dx|, |dy|), min(|dx|, |dy|))`.
pub struct HeuristicField {
    pub w: u32,
    pub h: u32,
    pub tx: u32,
    pub ty: u32,
}

impl HeuristicField {
    fn at(&self, x: u32, y: u32) -> (u32, u32) {
        let (dx, dy) = (x.abs_diff(self.tx), y.abs_diff(self.ty));
        (dx.max(dy), dx.min(dy))
    }

    fn exact(&self) -> Vec<(u32, u32)> {
        (0..self.h).flat_map(|y| (0..self.w).map(move |x| (x, y))).map(|(x, y)| self.at(x, y)).collect()
    }

    /// Confirm the candidate field: every cell is compared with the integer formula; a field with
    /// any wrong cell (or the wrong size) is replaced by the CPU's.
    pub fn confirm(&self, cands: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
        let ok = cands.len() == self.w as usize * self.h as usize && cands.par_iter().enumerate().all(|(k, &v)| v == self.at(k as u32 % self.w, k as u32 / self.w));
        if ok {
            cands
        } else {
            self.exact()
        }
    }
}

impl Stage for HeuristicField {
    type Input = ();
    type Candidate = (u32, u32);

    fn id(&self) -> StageId {
        FIELD_STAGE
    }

    fn size_class(&self, _input: &()) -> SizeClass {
        window_class(self.w as usize * self.h as usize)
    }

    fn run_cpu(&self, _input: &()) -> Candidates<(u32, u32)> {
        Candidates::new(self.exact())
    }

    fn run_gpu(&self, device: &ComputeQueue, _input: &()) -> Result<Candidates<(u32, u32)>, StageError> {
        Ok(Candidates::new(cr::octile_field(device, self.w, self.h, self.tx, self.ty)?))
    }
}

/// The heuristic field of the window when `dispatch` sends the stage to the GPU, else `None`
/// (the search then computes each value where it needs it, from the same integers).
pub fn heuristic_field(dispatch: &Dispatch, w: usize, h: usize, tx: usize, ty: usize) -> Option<Vec<(u32, u32)>> {
    if !fits(w, h, 1) || dispatch.pool().is_none() || dispatch.get(&FIELD_STAGE, window_class(w * h)) != Path::Gpu {
        return None;
    }
    let stage = HeuristicField { w: w as u32, h: h as u32, tx: tx as u32, ty: ty as u32 };
    Some(dispatch.run(&stage, &()).confirm(|c| stage.confirm(c)))
}

/// The clearance map of one window: per layer, the cells where a track (or a via) of the route's
/// size would violate clearance, as the autorouter's search reads them.
pub struct ClearanceMap {
    /// The window the map was made for.
    pub rect: Rect,
    pub pitch: Nm,
    pub layers: Vec<LayerId>,
    /// `blocked[layer][y * w + x]`.
    pub blocked: Vec<Vec<bool>>,
}

impl ClearanceMap {
    pub fn width(&self) -> usize {
        (self.rect.width() / self.pitch + 1) as usize
    }

    pub fn height(&self) -> usize {
        (self.rect.height() / self.pitch + 1) as usize
    }

    /// Rasterise `rect` for a disc of radius `r` (a track half-width, or a via radius when
    /// `for_via`). With a `dispatch` that sends the stage to the GPU the capsule obstacles are
    /// rasterised there; the map is the same either way.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        b: &ticad_model::Board,
        idx: &ticad_geom::CopperIndex,
        route: &crate::Route,
        rect: Rect,
        pitch: Nm,
        layers: &[LayerId],
        r: Nm,
        zones: bool,
        for_via: bool,
        dispatch: Option<&Dispatch>,
    ) -> ClearanceMap {
        let blocked = crate::auto::rasterise(b, idx, route, rect, rect, pitch, layers, r, zones, None, for_via, dispatch);
        ClearanceMap { rect, pitch, layers: layers.to_vec(), blocked }
    }

    /// Re-rasterise only the cells under `dirty` (a rectangle around what changed on the board,
    /// at least as far as the largest clearance plus `r` plus a pitch) and write them into the
    /// map. The board and index are the edited ones; the cells outside `dirty` keep their value.
    #[allow(clippy::too_many_arguments)]
    pub fn patch(&mut self, b: &ticad_model::Board, idx: &ticad_geom::CopperIndex, route: &crate::Route, r: Nm, zones: bool, for_via: bool, dirty: Rect, dispatch: Option<&Dispatch>) {
        let (w, h, pitch) = (self.width(), self.height(), self.pitch);
        let origin = self.rect.min;
        if dirty.max.x < origin.x || dirty.max.y < origin.y {
            return;
        }
        let floor = |v: Nm| (v.div_euclid(pitch)).clamp(0, i64::MAX / 2);
        let ceil = |v: Nm| ((v + pitch - 1).div_euclid(pitch)).clamp(0, i64::MAX / 2);
        let (cx0, cy0) = (floor(dirty.min.x - origin.x), floor(dirty.min.y - origin.y));
        let (cx1, cy1) = (ceil(dirty.max.x - origin.x).min(w as i64 - 1), ceil(dirty.max.y - origin.y).min(h as i64 - 1));
        if cx0 > cx1 || cy0 > cy1 {
            return;
        }
        let sub = Rect { min: Point::new(origin.x + cx0 * pitch, origin.y + cy0 * pitch), max: Point::new(origin.x + cx1 * pitch, origin.y + cy1 * pitch) };
        let patch = crate::auto::rasterise(b, idx, route, sub, self.rect, pitch, &self.layers, r, zones, None, for_via, dispatch);
        let sw = (cx1 - cx0 + 1) as usize;
        for (layer, cells) in self.blocked.iter_mut().zip(&patch) {
            for sy in 0..(cy1 - cy0 + 1) as usize {
                let row = (cy0 as usize + sy) * w + cx0 as usize;
                layer[row..row + sw].copy_from_slice(&cells[sy * sw..(sy + 1) * sw]);
            }
        }
    }
}
