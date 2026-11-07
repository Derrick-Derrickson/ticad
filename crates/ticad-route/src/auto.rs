//! Walkaround auto-router: octilinear A* over a rasterised clearance map (multi-layer, with
//! vias). The found path is replayed through the exact rule checker ([`Route::to`]/[`Route::via`]),
//! so nothing is committed that the strict checker would reject.

use crate::{Outcome, Route};
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use ticad_geom::prim::{gap, P};
use ticad_geom::{CopperIndex, Prim};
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
}

impl Default for AutoOptions {
    fn default() -> Self {
        AutoOptions { pitch: 50_000, margin: 6_000_000, allow_vias: true, via_cost: 3_000_000.0, bend_cost: 300_000.0, max_cells: 4_000_000 }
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

/// Rasterise obstacles: a cell is blocked on a layer if a disc of radius `r` centred on it
/// would violate clearance with any foreign copper.
fn rasterise(b: &Board, idx: &CopperIndex, route: &Route, rect: Rect, pitch: Nm, layers: &[LayerId], r: Nm, opts_zones: bool) -> Vec<Vec<bool>> {
    let w = (rect.width() / pitch + 1) as usize;
    let h = (rect.height() / pitch + 1) as usize;
    let res = ticad_drc::Resolver::new(b);
    let mut out = Vec::new();
    for &l in layers {
        let mut g = vec![false; w * h];
        for j in idx.query_items(l, &rect) {
            let it = &idx.items[j as usize];
            if it.has_net(route.net) && !it.hole_only {
                continue;
            }
            if it.fill.is_some() && !opts_zones {
                continue;
            }
            let me = ticad_drc::rules::Subject { item: ticad_geom::ItemRef::Track(u32::MAX), net: route.net, prims: &[] };
            let them = ticad_drc::rules::Subject { item: it.item, net: it.net, prims: &it.prims };
            let req = if it.hole_only { res.hole_clearance(b, me, them, Some(l)) } else { res.clearance(b, me, them, Some(l)) };
            let reach = req + r + pitch;
            let bb = it.bbox.inflate(reach);
            let (cx0, cy0) = (((bb.min.x - rect.min.x).max(0) / pitch) as usize, ((bb.min.y - rect.min.y).max(0) / pitch) as usize);
            let (cx1, cy1) = ((((bb.max.x - rect.min.x) / pitch).max(0) as usize).min(w.saturating_sub(1)), (((bb.max.y - rect.min.y) / pitch).max(0) as usize).min(h.saturating_sub(1)));
            if bb.max.x < rect.min.x || bb.max.y < rect.min.y || bb.min.x > rect.max.x || bb.min.y > rect.max.y {
                continue;
            }
            for cy in cy0..=cy1 {
                for cx in cx0..=cx1 {
                    let k = cy * w + cx;
                    if g[k] {
                        continue;
                    }
                    let p = P::new((rect.min.x + cx as Nm * pitch) as f64, (rect.min.y + cy as Nm * pitch) as f64);
                    let disc = Prim::Cap { a: p, b: p, r: r as f64 };
                    let d = if let Some(f) = &it.fill {
                        if f.contains(p) { 0.0 } else { idx.gap_prims_item(std::slice::from_ref(&disc), l, j, req as f64) }
                    } else {
                        it.prims.iter().map(|q| gap(&disc, q)).fold(f64::INFINITY, f64::min)
                    };
                    // Margin of half a pitch keeps straight runs between cell centres legal too.
                    if d < req as f64 + pitch as f64 * 0.5 {
                        g[k] = true;
                    }
                }
            }
        }
        out.push(g);
    }
    // Board edge clearance and outline.
    let outline = crate::board_outline(b);
    let edges = ticad_drc::edge_prims(b);
    let ec = b.rules.min_copper_edge_clearance as f64;
    for cy in 0..h {
        for cx in 0..w {
            let p = P::new((rect.min.x + cx as Nm * pitch) as f64, (rect.min.y + cy as Nm * pitch) as f64);
            let disc = Prim::Cap { a: p, b: p, r: r as f64 };
            let bad = outline.as_ref().is_some_and(|o| !ticad_geom::prim::pt_in_poly(p, o))
                || edges.iter().any(|e| gap(&disc, e) < ec + pitch as f64 * 0.5);
            if bad {
                for g in &mut out {
                    g[cy * w + cx] = true;
                }
            }
        }
    }
    out
}

const DIRS: [(i32, i32); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];

/// Find a legal path from the route head to `target` (reachable on any of `target_layers`).
pub fn plan(b: &Board, idx: &CopperIndex, route: &Route, target: Point, target_layers: LayerSet, o: &AutoOptions) -> Result<Vec<Step>, String> {
    let start = route.head;
    let mut rect = Rect::from_points(start, target).inflate(o.margin);
    let mut pitch = o.pitch;
    while ((rect.width() / pitch + 1) * (rect.height() / pitch + 1)) as usize > o.max_cells / 2 {
        pitch *= 2;
    }
    // Snap the window to the grid so start/target fall on cell centres where possible.
    rect.min = Point::new(start.x - ((start.x - rect.min.x) / pitch) * pitch, start.y - ((start.y - rect.min.y) / pitch) * pitch);
    let layers: Vec<LayerId> = if o.allow_vias { b.copper_stack() } else { vec![route.layer] };
    let blocked = rasterise(b, idx, route, rect, pitch, &layers, route.width / 2, route.opts.zones_are_obstacles);
    let via_block = if o.allow_vias { rasterise(b, idx, route, rect, pitch, &layers, route.via_size / 2, route.opts.zones_are_obstacles) } else { vec![] };
    let w = (rect.width() / pitch + 1) as usize;
    let h = (rect.height() / pitch + 1) as usize;
    let via_ok: Vec<bool> = (0..w * h).map(|k| o.allow_vias && via_block.iter().all(|g| !g[k])).collect();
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
    let mut blocked = grid.blocked.clone();
    let clear_r = ((route.width / 2 + 300_000) / pitch) as i64 + 1;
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
    // A* over (x, y, layer, dir). Costs in nm.
    let idx_of = |x: usize, y: usize, l: usize, d: usize| ((y * w + x) * nl + l) * 9 + d;
    let n = w * h * nl * 9;
    let mut best = vec![f64::INFINITY; n];
    let mut prev = vec![u32::MAX; n];
    let heur = |x: usize, y: usize| {
        let (dx, dy) = ((x as f64 - tx as f64).abs(), (y as f64 - ty as f64).abs());
        (dx.max(dy) + (std::f64::consts::SQRT_2 - 1.0) * dx.min(dy)) * pitch as f64
    };
    let mut heap = BinaryHeap::new();
    let s = idx_of(sx, sy, li0, 8);
    best[s] = 0.0;
    heap.push((Reverse((heur(sx, sy) * 16.0) as u64), s as u32));
    let mut goal = None;
    while let Some((_, cur)) = heap.pop() {
        let cur = cur as usize;
        let d = cur % 9;
        let l = (cur / 9) % nl;
        let cell = cur / 9 / nl;
        let (x, y) = (cell % w, cell / w);
        let g = best[cur];
        if x == tx && y == ty && tls.contains(&l) {
            goal = Some(cur);
            break;
        }
        for (k, (dx, dy)) in DIRS.iter().enumerate() {
            let (nx, ny) = (x as i64 + *dx as i64, y as i64 + *dy as i64);
            if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h {
                continue;
            }
            let (nx, ny) = (nx as usize, ny as usize);
            if blocked[l][ny * w + nx] {
                continue;
            }
            // Diagonal moves must not cut blocked corners.
            if *dx != 0 && *dy != 0 && (blocked[l][y * w + nx] || blocked[l][ny * w + x]) {
                continue;
            }
            let step = if *dx != 0 && *dy != 0 { std::f64::consts::SQRT_2 } else { 1.0 } * pitch as f64;
            let turn = if d == 8 || d == k { 0.0 } else { o.bend_cost };
            let ni = idx_of(nx, ny, l, k);
            let ng = g + step + turn;
            if ng < best[ni] {
                best[ni] = ng;
                prev[ni] = cur as u32;
                heap.push((Reverse(((ng + heur(nx, ny)) * 16.0) as u64), ni as u32));
            }
        }
        if grid.via_ok[cell] || (x == sx && y == sy) {
            for nl2 in 0..nl {
                if nl2 == l || blocked[nl2][cell] {
                    continue;
                }
                let ni = idx_of(x, y, nl2, 8);
                let ng = g + o.via_cost;
                if ng < best[ni] {
                    best[ni] = ng;
                    prev[ni] = cur as u32;
                    heap.push((Reverse(((ng + heur(x, y)) * 16.0) as u64), ni as u32));
                }
            }
        }
    }
    let goal = goal.ok_or("no path found within the search window")?;
    // Reconstruct.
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
    for (i, &st) in states.iter().enumerate().skip(1) {
        let d = st % 9;
        let l = (st / 9) % nl;
        let cell = st / 9 / nl;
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
        let next_dir = states.get(i + 1).map(|&n| n % 9);
        // Emit a point at each change of direction (and at the end).
        if next_dir != Some(d) || i + 1 == states.len() {
            steps.push(Step::To(p));
            last_pt = p;
        }
        last_dir = d;
    }
    let _ = last_dir;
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
    let steps = plan(b, idx, route, target, target_layers, o)?;
    let mark = route.pending_len();
    for s in &steps {
        let out = match s {
            Step::To(p) => route.to(b, idx, *p),
            Step::Via(l) => route.via(b, idx, *l),
        };
        if let Outcome::Rejected { blocker, .. } = out {
            let k = route.pending_len() - mark;
            route.undo(k);
            return Err(format!("planned path rejected by the exact checker at {s:?}: {} (try a finer pitch)", blocker.what));
        }
    }
    Ok(steps)
}
