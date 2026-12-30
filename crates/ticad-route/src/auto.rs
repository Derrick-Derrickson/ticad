//! Walkaround auto-router: octilinear A* over a rasterised clearance map (multi-layer, with
//! vias). The found path is replayed through the exact rule checker ([`Route::to`]/[`Route::via`]),
//! so nothing is committed that the strict checker would reject.

use crate::finish::{Cancel, STOPPED};
use crate::{Outcome, Route};
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use ticad_geom::prim::{gap, P};
use ticad_geom::{CopperIndex, Prim};
use ticad_gpu::Dispatch;
use ticad_model::*;

#[derive(Clone, Debug)]
pub struct AutoOptions {
    /// Grid pitch (nm).
    pub pitch: Nm,
    /// Window margin around head/target (nm).
    pub margin: Nm,
    pub allow_vias: bool,
    pub via_cost: f64,
    pub bend_cost: f64,
    pub max_cells: usize,
    /// Copper layers tracks may use (None: [`Board::routing_layers`], i.e. not `power` planes).
    /// Vias still pass through every layer.
    pub layers: Option<Vec<LayerId>>,
    /// Search only the four orthogonal directions: 90-degree corners (REQ_RUL_143). A target
    /// off the grid is then reached by one final axis-aligned leg.
    pub orthogonal: bool,
    /// Confine the search window, and every track and via, to this channel (REQ_RTE_055).
    pub corridor: Option<Corridor>,
    /// Give the search up when requested.
    pub cancel: Cancel,
}

/// A channel a search is confined to: the area within half of `width` of the polyline `points`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Corridor {
    pub points: Vec<Point>,
    pub width: Nm,
}

/// The search keeps this far inside the channel's edge: at the inner side of a bend the straight
/// line between two cells can pass slightly outside the cells themselves.
const CORRIDOR_SLACK: Nm = 10_000;

impl Corridor {
    /// Distance from `p` to the centreline.
    pub fn distance(&self, p: Point) -> f64 {
        let p = P::from(p);
        self.points
            .windows(2)
            .map(|w| {
                let (a, b) = (P::from(w[0]), P::from(w[1]));
                let (dx, dy) = (b.x - a.x, b.y - a.y);
                let len2 = dx * dx + dy * dy;
                let t = if len2 > 0.0 { (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
                (p.x - a.x - t * dx).hypot(p.y - a.y - t * dy)
            })
            .fold(f64::INFINITY, f64::min)
    }

    /// True if copper of diameter `copper` centred on `p` lies inside the channel.
    pub fn holds(&self, p: Point, copper: Nm) -> bool {
        self.distance(p) <= (self.width - copper) as f64 / 2.0
    }

    /// Distance along the centreline to the point of it nearest `p`.
    pub fn along(&self, p: Point) -> f64 {
        let p = P::from(p);
        let (mut before, mut best, mut at) = (0.0, f64::INFINITY, 0.0);
        for w in self.points.windows(2) {
            let (a, b) = (P::from(w[0]), P::from(w[1]));
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let len2 = dx * dx + dy * dy;
            let t = if len2 > 0.0 { (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
            let d = (p.x - a.x - t * dx).hypot(p.y - a.y - t * dy);
            if d < best {
                (best, at) = (d, before + t * len2.sqrt());
            }
            before += len2.sqrt();
        }
        at
    }

    /// The bounding box of the channel.
    pub fn bbox(&self) -> Rect {
        self.points.iter().fold(Rect::EMPTY, |r, p| r.union(&Rect::from_points(*p, *p))).inflate(self.width / 2)
    }
}

impl Default for AutoOptions {
    fn default() -> Self {
        AutoOptions { pitch: 50_000, margin: 6_000_000, allow_vias: true, via_cost: 3_000_000.0, bend_cost: 300_000.0, max_cells: 4_000_000, layers: None, orthogonal: false, corridor: None, cancel: Cancel::default() }
    }
}

impl AutoOptions {
    /// The layers tracks may use on board `b`.
    pub fn track_layers(&self, b: &Board) -> Vec<LayerId> {
        let stack = b.copper_stack();
        match &self.layers {
            Some(v) => stack.into_iter().filter(|l| v.contains(l)).collect(),
            None => b.routing_layers(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    To(Point),
    Via(LayerId),
}

struct Grid {
    x0: Nm,
    y0: Nm,
    pitch: Nm,
    w: usize,
    h: usize,
    layers: Vec<LayerId>,
    /// blocked[layer][cell] for a track of the route's width.
    blocked: Vec<Vec<bool>>,
    /// via_ok[cell]
    via_ok: Vec<bool>,
}

impl Grid {
    fn pt(&self, x: usize, y: usize) -> Point {
        Point::new(self.x0 + x as Nm * self.pitch, self.y0 + y as Nm * self.pitch)
    }
    fn cell(&self, p: Point) -> Option<(usize, usize)> {
        let x = ((p.x - self.x0) as f64 / self.pitch as f64).round();
        let y = ((p.y - self.y0) as f64 / self.pitch as f64).round();
        (x >= 0.0 && y >= 0.0 && (x as usize) < self.w && (y as usize) < self.h).then_some((x as usize, y as usize))
    }
}

/// What one obstacle contributes to a layer's map.
enum Marked {
    /// The cells it blocks, found on the CPU.
    Cells(Vec<u32>),
    /// Its capsules, for the raster stage.
    Caps(Vec<crate::gpu_stage::CapObstacle>),
}

/// Rasterise obstacles: a cell is blocked on a layer if a disc of radius `r` centred on it
/// would violate clearance with any foreign copper.
/// Items for which `skip` is true are left out (soft obstacles when ripping up).
///
/// The cells are those of `rect`; the obstacles are the items meeting `scope` (the window of the
/// whole map, which is `rect` itself unless a part of a map is patched). With a `dispatch` that
/// sends the clearance raster stage to the GPU, the obstacles made only of capsules are rasterised
/// there; the cells it leaves undecided are resolved on the CPU, so the map is cell for cell the
/// one the CPU computes (T3.076).
#[allow(clippy::too_many_arguments)]
pub(crate) fn rasterise(
    b: &Board,
    idx: &CopperIndex,
    route: &Route,
    rect: Rect,
    scope: Rect,
    pitch: Nm,
    layers: &[LayerId],
    r: Nm,
    opts_zones: bool,
    skip: Option<&Rippable<'_>>,
    for_via: bool,
    dispatch: Option<&Dispatch>,
) -> Vec<Vec<bool>> {
    let w = (rect.width() / pitch + 1) as usize;
    let h = (rect.height() / pitch + 1) as usize;
    use rayon::prelude::*;
    let mut res = ticad_rules::Resolver::new(b);
    let mut out = Vec::new();
    let gpu = dispatch.filter(|d| crate::gpu_stage::raster_on_gpu(d, w, h, pitch));
    for &l in layers {
        let items = idx.query_items(l, &scope);
        res.prime_items(b, idx, &items);
        // Each obstacle marks its cells independently (parallel); results are merged.
        let marked: Vec<Marked> = items
            .par_iter()
            .filter_map(|&j| {
                let it = &idx.items[j as usize];
                if crate::net_tie::copper_item_connectable_from(b, it, route.net) {
                    return None;
                }
                if it.fill.is_some() && !opts_zones {
                    return None;
                }
                if skip.is_some_and(|f| f(it)) {
                    return None;
                }
                let me = ticad_rules::Subject { item: ticad_geom::ItemRef::Track(u32::MAX), net: route.net, prims: &[] };
                let them = ticad_rules::Subject { item: it.item, net: it.net, prims: &it.prims };
                let req = if it.hole_only { res.hole_clearance(b, me, false, them, true, Some(l)) } else { res.clearance(b, me, them, Some(l)) };
                let reach = req + r + pitch;
                let bb = it.bbox.inflate(reach);
                if bb.max.x < rect.min.x || bb.max.y < rect.min.y || bb.min.x > rect.max.x || bb.min.y > rect.max.y {
                    return None;
                }
                let (cx0, cy0) = (((bb.min.x - rect.min.x).max(0) / pitch) as usize, ((bb.min.y - rect.min.y).max(0) / pitch) as usize);
                let (cx1, cy1) = ((((bb.max.x - rect.min.x) / pitch).max(0) as usize).min(w.saturating_sub(1)), (((bb.max.y - rect.min.y) / pitch).max(0) as usize).min(h.saturating_sub(1)));
                // Capsule-only obstacles go to the raster stage; the test is the one below.
                if gpu.is_some() && it.fill.is_none() && !it.prims.is_empty() {
                    let caps: Option<Vec<(P, P, f64)>> = it.prims.iter().map(|q| if let Prim::Cap { a, b, r } = q { Some((*a, *b, *r)) } else { None }).collect();
                    if let Some(caps) = caps {
                        let thr = req as f64 + pitch as f64 * 0.5;
                        return Some(Marked::Caps(caps.into_iter().map(|(a, b, cr)| crate::gpu_stage::CapObstacle { a, b, r: cr, thr, win: [cx0, cy0, cx1, cy1] }).collect()));
                    }
                }
                let mut v = Vec::new();
                for cy in cy0..=cy1 {
                    for cx in cx0..=cx1 {
                        let p = P::new((rect.min.x + cx as Nm * pitch) as f64, (rect.min.y + cy as Nm * pitch) as f64);
                        let disc = Prim::Cap { a: p, b: p, r: r as f64 };
                        let d = if let Some(f) = &it.fill {
                            if f.contains(p) { 0.0 } else { idx.gap_prims_item(std::slice::from_ref(&disc), l, j, req as f64) }
                        } else {
                            it.prims.iter().map(|q| gap(&disc, q)).fold(f64::INFINITY, f64::min)
                        };
                        // Margin of half a pitch keeps straight runs between cell centres legal too.
                        if d < req as f64 + pitch as f64 * 0.5 {
                            v.push((cy * w + cx) as u32);
                        }
                    }
                }
                Some(Marked::Cells(v))
            })
            .collect();
        let mut g = vec![false; w * h];
        let mut caps = Vec::new();
        for m in marked {
            match m {
                Marked::Cells(v) => {
                    for k in v {
                        g[k as usize] = true;
                    }
                }
                Marked::Caps(c) => caps.extend(c),
            }
        }
        if let Some(d) = gpu.filter(|_| !caps.is_empty()) {
            crate::gpu_stage::mark_caps(d, rect.min, pitch, w, h, r, &caps, &mut g);
        }
        out.push(g);
    }
    // Board edge clearance and outline.
    let bodies = crate::board_bodies(b);
    let edges = ticad_drc::edge_prims(b);
    let ec = ticad_rules::Resolver::new(b).max_edge_clearance(b) as f64;
    // Edges: only cells near an edge primitive need the distance test.
    let near_edge: Vec<Vec<usize>> = edges
        .par_iter()
        .map(|e| {
            let bb = e.bbox().inflate(ec as Nm + r + pitch);
            let mut v = Vec::new();
            if bb.max.x < rect.min.x || bb.max.y < rect.min.y || bb.min.x > rect.max.x || bb.min.y > rect.max.y {
                return v;
            }
            let (cx0, cy0) = (((bb.min.x - rect.min.x).max(0) / pitch) as usize, ((bb.min.y - rect.min.y).max(0) / pitch) as usize);
            let (cx1, cy1) = ((((bb.max.x - rect.min.x) / pitch).max(0) as usize).min(w - 1), (((bb.max.y - rect.min.y) / pitch).max(0) as usize).min(h - 1));
            for cy in cy0..=cy1 {
                for cx in cx0..=cx1 {
                    let p = P::new((rect.min.x + cx as Nm * pitch) as f64, (rect.min.y + cy as Nm * pitch) as f64);
                    if gap(&Prim::Cap { a: p, b: p, r: r as f64 }, e) < ec + pitch as f64 * 0.5 {
                        v.push(cy * w + cx);
                    }
                }
            }
            v
        })
        .collect();
    // Outside-the-outline: one scanline per row (even-odd crossings across all bodies and holes).
    let outside: Vec<Vec<usize>> = (0..h)
        .into_par_iter()
        .map(|cy| {
            if bodies.is_empty() {
                return Vec::new();
            }
            let y = (rect.min.y + cy as Nm * pitch) as f64;
            let mut xs: Vec<f64> = Vec::new();
            for body in &bodies {
                for ring in std::iter::once(&body.outer).chain(body.holes.iter()) {
                    let n = ring.len();
                    for i in 0..n {
                        let (a, c) = (ring[i], ring[(i + 1) % n]);
                        if (a.y > y) != (c.y > y) {
                            xs.push(a.x + (y - a.y) * (c.x - a.x) / (c.y - a.y));
                        }
                    }
                }
            }
            xs.sort_by(|a, b| a.total_cmp(b));
            (0..w)
                .filter(|&cx| {
                    let x = (rect.min.x + cx as Nm * pitch) as f64;
                    xs.iter().filter(|&&v| v > x).count() % 2 == 0
                })
                .map(|cx| cy * w + cx)
                .collect()
        })
        .collect();
    for k in near_edge.into_iter().flatten().chain(outside.into_iter().flatten()) {
        for g in &mut out {
            g[k] = true;
        }
    }
    // Rule areas (keepouts) that forbid tracks (or, for the via map, vias) on a layer.
    for (li, &l) in layers.iter().enumerate() {
        for z in &b.zones {
            let Some(k) = &z.keepout else { continue };
            if !z.layers.contains(l) || !(if for_via { k.vias } else { k.tracks }) {
                continue;
            }
            for ring in &z.outline {
                let poly: Vec<P> = ring.iter().map(|p| P::from(*p)).collect();
                let bb = ring.iter().fold(Rect::EMPTY, |a, p| a.union(&Rect::from_points(*p, *p))).inflate(r + pitch);
                if bb.max.x < rect.min.x || bb.max.y < rect.min.y || bb.min.x > rect.max.x || bb.min.y > rect.max.y {
                    continue;
                }
                let (cx0, cy0) = (((bb.min.x - rect.min.x).max(0) / pitch) as usize, ((bb.min.y - rect.min.y).max(0) / pitch) as usize);
                let (cx1, cy1) = ((((bb.max.x - rect.min.x) / pitch).max(0) as usize).min(w - 1), (((bb.max.y - rect.min.y) / pitch).max(0) as usize).min(h - 1));
                let area = Prim::Poly { pts: poly.clone() };
                for cy in cy0..=cy1 {
                    for cx in cx0..=cx1 {
                        let p = P::new((rect.min.x + cx as Nm * pitch) as f64, (rect.min.y + cy as Nm * pitch) as f64);
                        if ticad_geom::prim::pt_in_poly(p, &poly) || gap(&Prim::Cap { a: p, b: p, r: r as f64 }, &area) < pitch as f64 * 0.5 {
                            out[li][cy * w + cx] = true;
                        }
                    }
                }
            }
        }
    }
    out
}

const DIRS: [(i32, i32); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];

/// Which items a rip-up search may pass through.
pub type Rippable<'a> = dyn Fn(&ticad_geom::CopperItem) -> bool + Sync + 'a;

/// Rip-up search: `rippable` items are passable, at `cost` (nm of path length) per grid step
/// that crosses their clearance area.
pub struct RipUp<'a> {
    pub rippable: &'a Rippable<'a>,
    pub cost: f64,
}

/// Find a legal path from the route head to `target` (reachable on any of `target_layers`).
pub fn plan(b: &Board, idx: &CopperIndex, route: &Route, target: Point, target_layers: LayerSet, o: &AutoOptions) -> Result<Vec<Step>, String> {
    plan_with(b, idx, route, target, target_layers, o, None)
}

/// [`plan`], optionally passing through rippable items (the path is then not legal until they
/// are removed).
pub fn plan_with(b: &Board, idx: &CopperIndex, route: &Route, target: Point, target_layers: LayerSet, o: &AutoOptions, rip: Option<&RipUp>) -> Result<Vec<Step>, String> {
    plan_dispatch(b, idx, route, target, target_layers, o, rip, None)
}

/// [`plan_with`] with the clearance raster and the heuristic field routed through `dispatch`: on a
/// window large enough that the dispatch table sends them to the GPU, the GPU rasterises the map
/// and builds the field and the CPU resolves what it leaves undecided. The map, the field and so
/// the path found are the same as without a dispatch (REQ_UI_297).
#[allow(clippy::too_many_arguments)]
pub fn plan_dispatch(b: &Board, idx: &CopperIndex, route: &Route, target: Point, target_layers: LayerSet, o: &AutoOptions, rip: Option<&RipUp>, dispatch: Option<&Dispatch>) -> Result<Vec<Step>, String> {
    search(b, idx, route, target, target_layers, o, rip, dispatch, &mut None)
}

/// How far along `o`'s corridor the search from `route`'s head to `target` gets before it gives
/// up: the reached point furthest along the channel from the head. None when there is no corridor,
/// the search does not start, or it finds a path.
pub(crate) fn reached(b: &Board, idx: &CopperIndex, route: &Route, target: Point, target_layers: LayerSet, o: &AutoOptions) -> Option<Point> {
    let mut at = None;
    // Only the reached point is wanted: the reason is the caller's from its own run.
    let _ = search(b, idx, route, target, target_layers, o, None, None, &mut at);
    at
}

/// The A* search of [`plan_dispatch`]. When it finds no path in a corridor it sets `stopped`.
#[allow(clippy::too_many_arguments)]
fn search(b: &Board, idx: &CopperIndex, route: &Route, target: Point, target_layers: LayerSet, o: &AutoOptions, rip: Option<&RipUp>, dispatch: Option<&Dispatch>, stopped: &mut Option<Point>) -> Result<Vec<Step>, String> {
    if o.cancel.requested() {
        return Err(STOPPED.into());
    }
    let start = route.head;
    // Endpoints outside the board can never be reached legally: fail fast.
    let bodies = crate::board_bodies(b);
    if !bodies.is_empty() {
        for (what, p) in [("start", start), ("target", target)] {
            if !ticad_geom::contour::pt_in_bodies(P::from(p), &bodies) {
                return Err(format!("{what} {p} is outside the board outline"));
            }
        }
    }
    let mut rect = match &o.corridor {
        Some(c) => {
            for (what, p) in [("start", start), ("target", target)] {
                if !c.holds(p, route.width) {
                    return Err(format!("{what} {p} is outside the corridor"));
                }
            }
            c.bbox()
        }
        None => Rect::from_points(start, target).inflate(o.margin),
    };
    let mut pitch = o.pitch;
    while ((rect.width() / pitch + 1) * (rect.height() / pitch + 1)) as usize > o.max_cells / 2 {
        pitch *= 2;
    }
    // Snap the window to the grid so start/target fall on cell centres where possible.
    rect.min = Point::new(start.x - ((start.x - rect.min.x) / pitch) * pitch, start.y - ((start.y - rect.min.y) / pitch) * pitch);
    // Tracks only on the allowed layers; vias are checked against every layer they cross.
    let layers: Vec<LayerId> = if o.allow_vias { o.track_layers(b) } else { vec![route.layer] };
    if !layers.contains(&route.layer) {
        return Err(format!("the route is on {}, which auto-routing may not use (allowed: {})", route.layer, layers.iter().map(|l| l.name()).collect::<Vec<_>>().join(", ")));
    }
    let all_layers = b.copper_stack();
    let prof = std::env::var("TICAD_PROF").is_ok();
    let t0 = std::time::Instant::now();
    let zo = route.opts.zones_are_obstacles;
    let skip = rip.map(|r| r.rippable);
    let blocked = rasterise(b, idx, route, rect, rect, pitch, &layers, route.width / 2, zo, skip, false, dispatch);
    let via_block = if o.allow_vias { rasterise(b, idx, route, rect, rect, pitch, &all_layers, route.via_size / 2, zo, skip, true, dispatch) } else { vec![] };
    if o.cancel.requested() {
        return Err(STOPPED.into());
    }
    // Rip-up: cells blocked only by rippable items cost extra instead of being walls.
    let (soft, via_soft): (Vec<Vec<bool>>, Vec<bool>) = match rip {
        Some(_) => {
            let all = rasterise(b, idx, route, rect, rect, pitch, &layers, route.width / 2, zo, None, false, dispatch);
            let soft = all.iter().zip(&blocked).map(|(a, h)| a.iter().zip(h).map(|(a, h)| *a && !*h).collect()).collect();
            let vs = if o.allow_vias {
                let va = rasterise(b, idx, route, rect, rect, pitch, &all_layers, route.via_size / 2, zo, None, true, dispatch);
                (0..va.first().map_or(0, |g| g.len())).map(|k| va.iter().any(|g| g[k])).collect()
            } else {
                vec![]
            };
            (soft, vs)
        }
        None => (vec![], vec![]),
    };
    let rip_cost = rip.map_or(0.0, |r| r.cost);
    let w = (rect.width() / pitch + 1) as usize;
    let h = (rect.height() / pitch + 1) as usize;
    if prof {
        eprintln!("  raster {}x{} x{} layers: {:?}", w, h, layers.len(), t0.elapsed());
    }
    let mut via_ok: Vec<bool> = (0..w * h).map(|k| o.allow_vias && via_block.iter().all(|g| !g[k])).collect();
    // The rasteriser ignores our own net, but a via still may not sit on or next to one of its
    // drilled holes (own pads and vias).
    if o.allow_vias {
        let keep = route.via_size / 2 + b.rules.min_hole_clearance.max(b.rules.min_hole_to_hole) + pitch / 2;
        let own_holes = b
            .footprints
            .iter()
            .flat_map(|f| f.pads.iter())
            .filter(|p| p.net == route.net)
            .filter_map(|p| p.drill.as_ref().map(|d| (p.pos + d.offset.rotated(p.angle), d.size.0.max(d.size.1) / 2)))
            .chain(b.vias.iter().filter(|v| v.net == route.net).map(|v| (v.pos, v.drill / 2)));
        for (c, hr) in own_holes {
            let reach = hr + keep;
            let (cx0, cy0) = (((c.x - reach - rect.min.x).max(0) / pitch) as usize, ((c.y - reach - rect.min.y).max(0) / pitch) as usize);
            if c.x + reach < rect.min.x || c.y + reach < rect.min.y || c.x - reach > rect.max.x || c.y - reach > rect.max.y {
                continue;
            }
            let (cx1, cy1) = ((((c.x + reach - rect.min.x) / pitch) as usize).min(w - 1), (((c.y + reach - rect.min.y) / pitch) as usize).min(h - 1));
            for cy in cy0..=cy1 {
                for cx in cx0..=cx1 {
                    let p = Point::new(rect.min.x + cx as Nm * pitch, rect.min.y + cy as Nm * pitch);
                    if p.dist(c) < reach as f64 {
                        via_ok[cy * w + cx] = false;
                    }
                }
            }
        }
    }
    let grid = Grid { x0: rect.min.x, y0: rect.min.y, pitch, w, h, layers, blocked, via_ok };
    let (sx, sy) = grid.cell(start).ok_or("start outside window")?;
    let (tx, ty) = grid.cell(target).ok_or("target outside window")?;
    let li0 = grid.layers.iter().position(|l| *l == route.layer).ok_or("route layer not in stack")?;
    let tls: Vec<usize> = grid.layers.iter().enumerate().filter(|(_, l)| target_layers.contains(**l)).map(|(i, _)| i).collect();
    if tls.is_empty() {
        return Err("target is on no reachable layer".into());
    }
    // The start/target cells sit on our own pads: clear a small disc so we can leave/enter.
    let nl = grid.layers.len();
    let can_via: Vec<Vec<bool>> = (0..nl)
        .map(|a| (0..nl).map(|c| a != c && crate::via::span_for_board(b, grid.layers[a], grid.layers[c], None).is_ok()).collect())
        .collect();
    let mut blocked = grid.blocked.clone();
    let clear_r = ((route.width / 2 + 300_000) / pitch) + 1;
    for &(cx, cy) in &[(sx, sy), (tx, ty)] {
        for dy in -clear_r..=clear_r {
            for dx in -clear_r..=clear_r {
                let (x, y) = (cx as i64 + dx, cy as i64 + dy);
                if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h && dx * dx + dy * dy <= clear_r * clear_r {
                    // Only unblock cells that are blocked purely because of same-pad proximity:
                    // keep it simple and unblock the immediate neighbourhood.
                    for g in blocked.iter_mut() {
                        g[y as usize * w + x as usize] = false;
                    }
                }
            }
        }
    }
    // The corridor is applied after the end areas are cleared, so they cannot leave it either.
    let mut via_inside: Vec<bool> = Vec::new();
    if let Some(c) = &o.corridor {
        via_inside = (0..w * h).map(|k| c.holds(grid.pt(k % w, k / w), route.via_size)).collect();
        for k in 0..w * h {
            let ends = k == sy * w + sx || k == ty * w + tx;
            if !ends && !c.holds(grid.pt(k % w, k / w), route.width + 2 * CORRIDOR_SLACK) {
                for g in blocked.iter_mut() {
                    g[k] = true;
                }
            }
        }
    }
    // A through-hole start pad is on every layer already: a via in it only hits its hole.
    let start_tht = route.start_pad.as_deref().and_then(|p| b.find_pad(p)).is_some_and(|(f, p)| b.footprints[f].pads[p].kind == PadKind::ThruHole);
    // A* over (cell, layer); the arrival direction is kept per state for bend costs.
    let n = w * h * nl;
    let idx_of = |x: usize, y: usize, l: usize| (y * w + x) * nl + l;
    let mut best = vec![f32::INFINITY; n];
    let mut prev = vec![u32::MAX; n];
    let mut dir = vec![8u8; n];
    let mut closed = vec![false; n];
    const WEIGHT: f64 = 1.5;
    // The octile distances to the target as integers, from the GPU when the dispatch sends the
    // field there; the cost is formed from the two integers the same way either way.
    let field = dispatch.and_then(|d| crate::gpu_stage::heuristic_field(d, w, h, tx, ty));
    let heur = |x: usize, y: usize| {
        let (dmax, dmin) = match &field {
            Some(f) => {
                let (a, c) = f[y * w + x];
                (a as f64, c as f64)
            }
            None => {
                let (dx, dy) = ((x as f64 - tx as f64).abs(), (y as f64 - ty as f64).abs());
                (dx.max(dy), dx.min(dy))
            }
        };
        (dmax + (std::f64::consts::SQRT_2 - 1.0) * dmin) * pitch as f64
    };
    let mut heap = BinaryHeap::new();
    let s0 = idx_of(sx, sy, li0);
    best[s0] = 0.0;
    heap.push((Reverse((heur(sx, sy) * WEIGHT) as u64), s0 as u32));
    let mut goal = None;
    let mut pops = 0u32;
    while let Some((_, cur)) = heap.pop() {
        // About a millisecond of search between looks at the request to stop.
        pops = pops.wrapping_add(1);
        if pops.is_multiple_of(4096) && o.cancel.requested() {
            return Err(STOPPED.into());
        }
        let cur = cur as usize;
        if closed[cur] {
            continue;
        }
        closed[cur] = true;
        let l = cur % nl;
        let cell = cur / nl;
        let (x, y) = (cell % w, cell / w);
        let g = best[cur] as f64;
        if x == tx && y == ty && tls.contains(&l) {
            goal = Some(cur);
            break;
        }
        let d = dir[cur] as usize;
        for (k, (dx, dy)) in DIRS.iter().enumerate() {
            if o.orthogonal && *dx != 0 && *dy != 0 {
                continue;
            }
            let (nx, ny) = (x as i64 + *dx as i64, y as i64 + *dy as i64);
            if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h {
                continue;
            }
            let (nx, ny) = (nx as usize, ny as usize);
            if blocked[l][ny * w + nx] {
                continue;
            }
            if *dx != 0 && *dy != 0 && (blocked[l][y * w + nx] || blocked[l][ny * w + x]) {
                continue;
            }
            let step = if *dx != 0 && *dy != 0 { std::f64::consts::SQRT_2 } else { 1.0 } * pitch as f64;
            let turn = if d == 8 || d == k { 0.0 } else { o.bend_cost };
            let ni = idx_of(nx, ny, l);
            let ripped = if !soft.is_empty() && soft[l][ny * w + nx] { rip_cost } else { 0.0 };
            let ng = g + step + turn + ripped;
            if !closed[ni] && ng < best[ni] as f64 {
                best[ni] = ng as f32;
                prev[ni] = cur as u32;
                dir[ni] = k as u8;
                heap.push((Reverse((ng + heur(nx, ny) * WEIGHT) as u64), ni as u32));
            }
        }
        if (grid.via_ok[cell] || (x == sx && y == sy && !start_tht)) && via_inside.get(cell).copied().unwrap_or(true) {
            for (nl2, blocked_nl2) in blocked.iter().enumerate().take(nl) {
                if nl2 == l || !can_via[l][nl2] || blocked_nl2[cell] {
                    continue;
                }
                let ni = idx_of(x, y, nl2);
                let ripped = if !via_soft.is_empty() && via_soft[cell] { rip_cost * 4.0 } else { 0.0 };
                let ng = g + o.via_cost + ripped;
                if !closed[ni] && ng < best[ni] as f64 {
                    best[ni] = ng as f32;
                    prev[ni] = cur as u32;
                    dir[ni] = 8;
                    heap.push((Reverse((ng + heur(x, y) * WEIGHT) as u64), ni as u32));
                }
            }
        }
    }
    if prof {
        eprintln!("  A* done: {:?}", t0.elapsed());
    }
    if goal.is_none()
        && let Some(c) = &o.corridor
    {
        // Every closed state is reachable from the start, so the furthest one along the channel
        // is where the way ends. Of equals, the one nearest the centreline.
        let from = c.along(start);
        *stopped = closed
            .chunks(nl)
            .enumerate()
            .filter(|(_, states)| states.contains(&true))
            .map(|(cell, _)| grid.pt(cell % w, cell / w))
            .map(|p| ((c.along(p) - from).abs(), -c.distance(p), p))
            .max_by(|a, z| a.0.total_cmp(&z.0).then(a.1.total_cmp(&z.1)))
            .map(|x| x.2);
    }
    let goal = goal.ok_or("no path found within the search window")?;
    let mut states = vec![goal];
    let mut c = goal;
    while prev[c] != u32::MAX {
        c = prev[c] as usize;
        states.push(c);
    }
    states.reverse();
    let mut steps = Vec::new();
    let mut last_dir = 9usize;
    let mut last_layer = li0;
    let mut last_pt = start;
    let sdir = |st: usize| dir[st] as usize;
    for (i, &st) in states.iter().enumerate().skip(1) {
        let d = sdir(st);
        let l = st % nl;
        let cell = st / nl;
        let p = grid.pt(cell % w, cell / w);
        if l != last_layer {
            if last_pt != p {
                steps.push(Step::To(p));
            }
            steps.push(Step::Via(grid.layers[l]));
            last_layer = l;
            last_dir = 9;
            continue;
        }
        let next_dir = states.get(i + 1).map(|&n| sdir(n));
        // Emit a point at each change of direction (and at the end).
        if next_dir != Some(d) || i + 1 == states.len() {
            steps.push(Step::To(p));
            last_pt = p;
        }
        last_dir = d;
    }
    let _ = last_dir;
    // An orthogonal path ends on a grid cell: the leg to an off-grid target is one axis-aligned
    // leg (corner at the target's x), so every track of the path stays orthogonal.
    let at = steps.iter().rev().find_map(|s| match s {
        Step::To(p) => Some(*p),
        Step::Via(_) => None,
    });
    let at = at.unwrap_or(start);
    if o.orthogonal && at.x != target.x && at.y != target.y {
        steps.push(Step::To(Point::new(target.x, at.y)));
    }
    // Finish exactly on the target centre.
    match steps.last() {
        Some(Step::To(p)) if *p == target => {}
        _ => steps.push(Step::To(target)),
    }
    // First step from the exact head (which may be off-grid).
    Ok(steps)
}

/// Plan and replay through the exact checker. Returns the steps taken.
pub fn autoroute(b: &Board, idx: &CopperIndex, route: &mut Route, target: Point, target_layers: LayerSet, o: &AutoOptions) -> Result<Vec<Step>, String> {
    autoroute_dispatch(b, idx, route, target, target_layers, o, None)
}

/// [`autoroute`] with the planning stages routed through `dispatch` ([`plan_dispatch`]). The path
/// is replayed through the exact checker as before.
pub fn autoroute_dispatch(b: &Board, idx: &CopperIndex, route: &mut Route, target: Point, target_layers: LayerSet, o: &AutoOptions, dispatch: Option<&Dispatch>) -> Result<Vec<Step>, String> {
    let steps = plan_dispatch(b, idx, route, target, target_layers, o, None, dispatch)?;
    let mark = route.pending_len();
    // Return paths are added after the replay: the planned path does not know of them.
    let return_via = std::mem::take(&mut route.settings.return_via);
    for s in &steps {
        let out = match s {
            Step::To(p) => route.to(b, idx, *p),
            Step::Via(l) => route.via(b, idx, *l),
        };
        if let Outcome::Rejected { blocker, .. } = out {
            let k = route.pending_len() - mark;
            route.undo(k);
            route.settings.return_via = return_via;
            let step = match s {
                Step::To(p) => format!("at {p}"),
                Step::Via(l) => format!("at the via to {l}"),
            };
            return Err(format!("planned path rejected by the exact checker {step}: {} (try a finer pitch)", blocker.what));
        }
    }
    route.settings.return_via = return_via;
    crate::return_via::add_return_paths_from(route, b, idx, mark);
    Ok(steps)
}
