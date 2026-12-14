//! Free-space queries over the clearance map (ARCH_ROUTE_003, ARCH_ROUTE_005): how far a track
//! may move beside a segment, and the two obstacles bounding a track across its run. Used by
//! tuning, track centring and fanout.
//!
//! The map is the one path search rasterises ([`crate::auto`]): a cell is blocked when a track of
//! the given width centred on it would break clearance with copper the net may not connect to, the
//! board edge, the outline or a keepout. Clearances come from the rule resolver. After an edit,
//! [`FreeSpace::patch`] re-rasterises only the cells the edit's dirty rectangle can reach.
//!
//! Results are candidates on a grid: a caller commits a geometry through the route-session
//! checker, which has the last word.

use ticad_geom::CopperIndex;
use ticad_model::{Board, LayerId, NetId, Nm, Point, Rect};

use crate::auto::rasterise;

/// Grid pitch of the map (nm), as path search uses by default.
pub const DEFAULT_PITCH: Nm = 50_000;

/// Which side of a segment, looking from its start to its end. On the board (y down) `Left` is
/// the side of the normal `(dy, -dx)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// The clearance map of one layer for a track of one net and width, over a window of the board.
#[derive(Clone, Debug, PartialEq)]
pub struct FreeSpace {
    layer: LayerId,
    net: NetId,
    width: Nm,
    zones: bool,
    /// Window; its `min` is the centre of cell (0, 0).
    rect: Rect,
    pitch: Nm,
    w: usize,
    h: usize,
    blocked: Vec<bool>,
}

impl FreeSpace {
    /// The map of `layer` over `area` for a track of `net` and `width` (`zones`: other nets'
    /// zone fills are obstacles).
    #[allow(clippy::too_many_arguments)]
    pub fn build(b: &Board, idx: &CopperIndex, layer: LayerId, net: NetId, width: Nm, area: Rect, pitch: Nm, zones: bool) -> FreeSpace {
        let pitch = pitch.max(1);
        let rect = Rect { min: area.min, max: Point::new(area.min.x + area.width() / pitch * pitch, area.min.y + area.height() / pitch * pitch) };
        let w = (rect.width() / pitch + 1) as usize;
        let h = (rect.height() / pitch + 1) as usize;
        let blocked = rasterise(b, idx, net, rect, pitch, &[layer], width / 2, zones, None, false).pop().unwrap_or_default();
        FreeSpace { layer, net, width, zones, rect, pitch, w, h, blocked }
    }

    /// Grid pitch (nm).
    pub fn pitch(&self) -> Nm {
        self.pitch
    }

    /// The window the map covers.
    pub fn rect(&self) -> Rect {
        self.rect
    }

    /// Bring the map up to date with `b` after an edit inside `dirty` (the old and new extents of
    /// the changed items, on any layer): only the cells within clearance reach of `dirty` are
    /// rasterised again, on the same grid, so the result equals a fresh build.
    pub fn patch(&mut self, b: &Board, idx: &CopperIndex, dirty: Rect) {
        if dirty.is_empty() {
            return;
        }
        let res = ticad_rules::Resolver::new(b);
        let reach = res.max_clearance(b).max(res.max_edge_clearance(b)).max(b.rules.min_hole_clearance) + self.width / 2 + 2 * self.pitch;
        let d = dirty.inflate(reach);
        let p = self.pitch;
        let cx0 = ((d.min.x - self.rect.min.x).max(0) / p) as usize;
        let cy0 = ((d.min.y - self.rect.min.y).max(0) / p) as usize;
        if d.max.x < self.rect.min.x || d.max.y < self.rect.min.y || cx0 >= self.w || cy0 >= self.h {
            return;
        }
        let cx1 = (((d.max.x - self.rect.min.x) / p) as usize).min(self.w - 1);
        let cy1 = (((d.max.y - self.rect.min.y) / p) as usize).min(self.h - 1);
        let sub = Rect {
            min: Point::new(self.rect.min.x + cx0 as Nm * p, self.rect.min.y + cy0 as Nm * p),
            max: Point::new(self.rect.min.x + cx1 as Nm * p, self.rect.min.y + cy1 as Nm * p),
        };
        let part = rasterise(b, idx, self.net, sub, p, &[self.layer], self.width / 2, self.zones, None, false).pop().unwrap_or_default();
        let sw = cx1 - cx0 + 1;
        for cy in cy0..=cy1 {
            for cx in cx0..=cx1 {
                self.blocked[cy * self.w + cx] = part[(cy - cy0) * sw + (cx - cx0)];
            }
        }
    }

    /// Whether a track centred at `p` is clear (false outside the window).
    pub fn is_free(&self, p: Point) -> bool {
        let x = ((p.x - self.rect.min.x) as f64 / self.pitch as f64).round();
        let y = ((p.y - self.rect.min.y) as f64 / self.pitch as f64).round();
        x >= 0.0 && y >= 0.0 && (x as usize) < self.w && (y as usize) < self.h && !self.blocked[y as usize * self.w + x as usize]
    }

    /// The legal depth beside `segment` on `side`: the largest offset, in whole steps of the
    /// pitch and at most `max_depth`, such that the segment moved sideways by every offset up to
    /// it is clear along its whole length. 0 when the first step is already blocked.
    pub fn free_corridor(&self, segment: (Point, Point), side: Side, max_depth: Nm) -> Nm {
        let (a, b) = segment;
        let Some(n) = normal(a, b, side) else { return 0 };
        let len = a.dist(b);
        let samples = (len / self.pitch as f64).ceil().max(1.0) as usize;
        let mut depth = 0;
        let mut k: Nm = 1;
        while k * self.pitch <= max_depth {
            let off = k as f64 * self.pitch as f64;
            let clear = (0..=samples).all(|i| {
                let t = i as f64 / samples as f64;
                self.is_free(at(a, b, t, n, off))
            });
            if !clear {
                break;
            }
            depth = k * self.pitch;
            k += 1;
        }
        depth
    }

    /// The two obstacles bounding a track at `point` running along `direction`: the distance to
    /// the first blocked position on its left and on its right, in whole steps of the pitch.
    /// None on a side with no obstacle inside the window. Centring the track is moving it to the
    /// middle of the two.
    pub fn nearest_obstacles(&self, point: Point, direction: Point) -> Across {
        let walk = |side: Side| -> Option<Nm> {
            let n = normal(Point::ZERO, direction, side)?;
            let mut k: Nm = 1;
            loop {
                let off = k as f64 * self.pitch as f64;
                let p = at(point, point, 0.0, n, off);
                if !self.rect.contains(p) {
                    return None;
                }
                if !self.is_free(p) {
                    return Some(k * self.pitch);
                }
                k += 1;
            }
        };
        Across { left: walk(Side::Left), right: walk(Side::Right) }
    }
}

/// The obstacles either side of a track (see [`FreeSpace::nearest_obstacles`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Across {
    pub left: Option<Nm>,
    pub right: Option<Nm>,
}

/// Unit normal of `a -> b` on `side`; None for a zero-length direction.
fn normal(a: Point, b: Point, side: Side) -> Option<(f64, f64)> {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let l = dx.hypot(dy);
    if l == 0.0 {
        return None;
    }
    let (nx, ny) = (dy / l, -dx / l);
    Some(match side {
        Side::Left => (nx, ny),
        Side::Right => (-nx, -ny),
    })
}

/// The point at `t` along `a -> b`, moved `off` along `n`.
fn at(a: Point, b: Point, t: f64, n: (f64, f64), off: f64) -> Point {
    let x = a.x as f64 + (b.x - a.x) as f64 * t + n.0 * off;
    let y = a.y as f64 + (b.y - a.y) as f64 * t + n.1 * off;
    Point::new(x.round() as Nm, y.round() as Nm)
}

/// The window a query needs: the segment grown by `depth` and a margin of two pitches.
fn window(a: Point, b: Point, depth: Nm, pitch: Nm) -> Rect {
    Rect::from_points(a, b).inflate(depth + 2 * pitch)
}

/// [`FreeSpace::free_corridor`] on a map built for the query alone, at [`DEFAULT_PITCH`], with
/// other nets' zone fills as obstacles.
#[allow(clippy::too_many_arguments)]
pub fn free_corridor(b: &Board, idx: &CopperIndex, layer: LayerId, segment: (Point, Point), side: Side, max_depth: Nm, net: NetId, width: Nm) -> Nm {
    let map = FreeSpace::build(b, idx, layer, net, width, window(segment.0, segment.1, max_depth, DEFAULT_PITCH), DEFAULT_PITCH, true);
    map.free_corridor(segment, side, max_depth)
}

/// [`FreeSpace::nearest_obstacles`] on a map built for the query alone, looking up to `reach`
/// either side, at [`DEFAULT_PITCH`], with other nets' zone fills as obstacles.
#[allow(clippy::too_many_arguments)]
pub fn nearest_obstacles(b: &Board, idx: &CopperIndex, layer: LayerId, point: Point, direction: Point, reach: Nm, net: NetId, width: Nm) -> Across {
    let map = FreeSpace::build(b, idx, layer, net, width, window(point, point, reach, DEFAULT_PITCH), DEFAULT_PITCH, true);
    map.nearest_obstacles(point, direction)
}
