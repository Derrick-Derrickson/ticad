//! Shared line model for push-and-shove, walkaround, drag, and optimise (ARCH_ROUTE_002).
//!
//! A *line* is a chain of same-net, same-layer tracks (segments and arcs) between fixed points
//! (pads, vias, locked tracks, branch points, or free ends). This module provides line assembly,
//! splitting/reassembly, octagonal obstacle hulls, walk-round reshaping, and region DRC
//! verification.

use ticad_core::mech_owner::is_owned;
use std::collections::{HashMap, HashSet};
use ticad_core::{new_uuid, ops, Op, Snapshot};
use ticad_drc::{DrcOptions, Violation};
use ticad_geom::CopperIndex;
use ticad_model::*;

/// A 2D floating-point coordinate in nanometres for hull and intersection geometry.
pub type F = (f64, f64);

/// Convert an integer `Point` to `F`.
pub fn f(p: Point) -> F {
    (p.x as f64, p.y as f64)
}

/// Round an `F` back to an integer `Point`.
pub fn pt(p: F) -> Point {
    Point::new(p.0.round() as i64, p.1.round() as i64)
}

/// 2D cross product `(a - o) x (b - o)`.
pub fn cross(o: F, a: F, b: F) -> f64 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

/// Reverse the orientation of a `TrackGeom`.
fn reverse_geom(g: &TrackGeom) -> TrackGeom {
    match *g {
        TrackGeom::Segment { a, b } => TrackGeom::Segment { a: b, b: a },
        TrackGeom::Arc { start, mid, end } => TrackGeom::Arc { start: end, mid, end: start },
    }
}

/// A chain of same-net, same-layer tracks and arcs between fixed points, in order.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Indices of the tracks in `board.tracks`, in order along the line.
    pub tracks: Vec<usize>,
    /// Endpoints of each track along the line (`pts.len() == tracks.len() + 1` when non-empty).
    pub pts: Vec<Point>,
    /// Directed geometry of each track along the line.
    pub geoms: Vec<TrackGeom>,
    /// Net of the line.
    pub net: NetId,
    /// Copper layer of the line.
    pub layer: LayerId,
    /// Width of the line's first track.
    pub width: Nm,
}

impl Line {
    /// Assemble the line containing `board.tracks[start]` (segments and arcs).
    ///
    /// Locked and mechanically owned tracks, vias, pads, branch points, and free ends are fixed points that terminate
    /// the line. If `board.tracks[start]` itself is locked or owned, returns an empty `Line`.
    pub fn assemble(b: &Board, start: usize) -> Line {
        Self::assemble_inner(b, start, false)
    }

    /// Assemble the segment-only line containing `board.tracks[start]`.
    ///
    /// Same fixed-point rules as [`Line::assemble`], except arcs are not indexed so any
    /// segment-arc junction acts as a fixed point. Used by `shove::push` so pushing a
    /// segment never flattens an adjacent arc into chords.
    pub fn assemble_segments(b: &Board, start: usize) -> Line {
        Self::assemble_inner(b, start, true)
    }

    fn assemble_inner(b: &Board, start: usize, segments_only: bool) -> Line {
        let t0 = &b.tracks[start];
        let (net, layer) = (t0.net, t0.layer);
        let fixed = |i: usize| b.tracks[i].locked || is_owned(b, &b.tracks[i].uuid);
        if fixed(start) {
            return Line {
                tracks: Vec::new(),
                pts: Vec::new(),
                geoms: Vec::new(),
                net,
                layer,
                width: t0.width,
            };
        }

        let mut at: HashMap<Point, Vec<usize>> = HashMap::new();
        for (i, t) in b.tracks.iter().enumerate() {
            if t.net == net && t.layer == layer && (!segments_only || matches!(t.geom, TrackGeom::Segment { .. })) {
                let (a, e) = t.endpoints();
                at.entry(a).or_default().push(i);
                at.entry(e).or_default().push(i);
            }
        }

        // A joint stops the line: a pad, via, locked or owned track, or not exactly two tracks.
        let joint = |p: Point| {
            at.get(&p).is_none_or(|v| v.len() != 2 || v.iter().any(|&i| fixed(i)))
                || b.vias.iter().any(|v| v.net == net && v.pos.dist(p) <= (v.size / 2) as f64)
                || b.footprints
                    .iter()
                    .flat_map(|fp| fp.pads.iter())
                    .any(|pd| pd.net == net && pd.layers.contains(layer) && ticad_model::geom::pad_bbox(pd).contains(p))
        };

        let walk = |from: Point, via: usize, blocked: &HashSet<usize>| {
            let mut pts = vec![from];
            let mut ts = Vec::new();
            let mut geoms = Vec::new();
            let (mut p, mut cur) = (from, via);
            loop {
                ts.push(cur);
                let tr = &b.tracks[cur];
                let (a, e) = tr.endpoints();
                let (next, geom) = if a == p {
                    (e, tr.geom.clone())
                } else {
                    (a, reverse_geom(&tr.geom))
                };
                geoms.push(geom);
                pts.push(next);
                if joint(next) {
                    break;
                }
                let Some(&n) = at.get(&next).and_then(|v| v.iter().find(|&&j| j != cur)) else {
                    break;
                };
                if ts.contains(&n) || blocked.contains(&n) || fixed(n) {
                    break;
                }
                p = next;
                cur = n;
            }
            (pts, ts, geoms)
        };

        let (a, _e) = t0.endpoints();
        let empty = HashSet::new();
        let (mut pts, mut tracks, mut geoms) = walk(a, start, &empty);
        let fwd_set: HashSet<usize> = tracks.iter().copied().collect();

        if !joint(a)
            && let Some(&prev) = at.get(&a).and_then(|v| v.iter().find(|&&j| j != start))
            && !fixed(prev)
        {
            let (back_pts, back_ts, back_geoms) = walk(a, prev, &fwd_set);
            let mut bp: Vec<Point> = back_pts.into_iter().rev().collect();
            bp.pop(); // `a` is already the first point of the forward walk
            bp.extend(pts);
            pts = bp;

            let mut bt: Vec<usize> = back_ts.into_iter().rev().collect();
            bt.extend(tracks);
            tracks = bt;

            let mut bg: Vec<TrackGeom> = back_geoms.iter().rev().map(reverse_geom).collect();
            bg.extend(geoms);
            geoms = bg;
        }

        let width = tracks.first().map_or(t0.width, |&i| b.tracks[i].width);
        Line { tracks, pts, geoms, net, layer, width }
    }

    /// Split this line back into `Track`s preserving its segment and arc geometries.
    pub fn split(&self, proto: &Track) -> Vec<Track> {
        self.geoms
            .iter()
            .map(|g| Track {
                geom: g.clone(),
                uuid: new_uuid(),
                locked: false,
                ..proto.clone()
            })
            .collect()
    }
}

/// Reassemble a polyline `pts` into straight `Track` segments using `proto` for net, layer, and width.
pub fn reassemble(proto: &Track, pts: &[Point]) -> Vec<Track> {
    pts.windows(2)
        .filter(|w| w[0] != w[1])
        .map(|w| Track {
            geom: TrackGeom::Segment { a: w[0], b: w[1] },
            uuid: new_uuid(),
            locked: false,
            ..proto.clone()
        })
        .collect()
}

/// Why a line could not be reshaped around an obstacle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReshapeError {
    /// This end of the line lies inside the push hull.
    EndHeld(Point),
    /// Reshaping failed with an explanation.
    Failed(String),
}

/// Convex octagonal hull (counter-clockwise) around segment `a`-`b` at distance >= `d`.
pub fn hull(a: F, b: F, d: f64) -> Vec<F> {
    let t = d * (std::f64::consts::PI / 8.0).tan();
    let mut v = Vec::new();
    for c in [a, b] {
        for (dx, dy) in [(d, t), (t, d), (-t, d), (-d, t), (-d, -t), (-t, -d), (t, -d), (d, -t)] {
            v.push((c.0 + dx, c.1 + dy));
        }
    }
    v.sort_by(|p, q| p.partial_cmp(q).unwrap());
    v.dedup();
    let mut lower: Vec<F> = Vec::new();
    for &p in &v {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<F> = Vec::new();
    for &p in v.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Returns `true` if `p` is strictly inside the counter-clockwise convex polygon `h`.
pub fn inside(h: &[F], p: F) -> bool {
    (0..h.len()).all(|i| cross(h[i], h[(i + 1) % h.len()], p) > 1e-6)
}

/// Intersection parameter `(t along p0-p1, u along q0-q1)` of two segments, if they cross.
pub fn seg_x(p0: F, p1: F, q0: F, q1: F) -> Option<(f64, f64)> {
    let r = (p1.0 - p0.0, p1.1 - p0.1);
    let s = (q1.0 - q0.0, q1.1 - q0.1);
    let den = r.0 * s.1 - r.1 * s.0;
    if den.abs() < 1e-9 {
        return None;
    }
    let qp = (q0.0 - p0.0, q0.1 - p0.1);
    let t = (qp.0 * s.1 - qp.1 * s.0) / den;
    let u = (qp.0 * r.1 - qp.1 * r.0) / den;
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some((t, u))
}

/// Reshape `line` around the octagonal hull of `pusher` at required clearance `req`.
/// Returns the new polyline with the exact original endpoints.
pub fn reshape(line: &Line, pusher: &Track, req: Nm) -> Result<Vec<Point>, ReshapeError> {
    if line.pts.len() < 2 {
        return Err(ReshapeError::Failed("empty line".into()));
    }
    let w = line.width;
    let (pa, pb) = pusher.endpoints();
    // 20 um margin: hull corners are rounded to nm and near-collinear points are dropped.
    let d = req as f64 + (w as f64 + pusher.width as f64) / 2.0 + 20_000.0;
    let h = hull(f(pa), f(pb), d);
    let pts: Vec<F> = line.pts.iter().map(|&p| f(p)).collect();
    if inside(&h, pts[0]) {
        return Err(ReshapeError::EndHeld(line.pts[0]));
    }
    if inside(&h, *pts.last().unwrap()) {
        return Err(ReshapeError::EndHeld(*line.pts.last().unwrap()));
    }
    // Crossings of the polyline with the hull boundary, in polyline order: (seg index, t, hull edge, point).
    let mut xs: Vec<(usize, f64, usize, F)> = Vec::new();
    for i in 0..pts.len() - 1 {
        for e in 0..h.len() {
            if let Some((t, _)) = seg_x(pts[i], pts[i + 1], h[e], h[(e + 1) % h.len()]) {
                let p = (pts[i].0 + t * (pts[i + 1].0 - pts[i].0), pts[i].1 + t * (pts[i + 1].1 - pts[i].1));
                xs.push((i, t, e, p));
            }
        }
    }
    xs.sort_by(|a, c| (a.0, a.1).partial_cmp(&(c.0, c.1)).unwrap());
    if xs.len() < 2 {
        return Err(ReshapeError::Failed("could not find where the track meets the push hull".into()));
    }
    let (ein, eout) = (xs[0], *xs.last().unwrap());
    // Two ways round the hull from the entry edge to the exit edge.
    let n = h.len();
    let ccw: Vec<F> = {
        let mut v = vec![ein.3];
        let mut e = ein.2;
        while e != eout.2 {
            e = (e + 1) % n;
            v.push(h[e]);
        }
        v.push(eout.3);
        v
    };
    let cw: Vec<F> = {
        let mut v = vec![ein.3];
        let mut e = ein.2;
        while e != eout.2 {
            v.push(h[e]);
            e = (e + n - 1) % n;
        }
        v.push(eout.3);
        v
    };
    // Push to the side the line already lies on (relative to the pusher's axis); if the line
    // runs straight across the pusher, take the shorter way round.
    let removed: Vec<F> = pts[ein.0 + 1..=eout.0].to_vec();
    let side = |v: &[F]| {
        let m = v.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0, s.1 + p.1));
        let m = (m.0 / v.len() as f64, m.1 / v.len() as f64);
        cross(f(pa), f(pb), m)
    };
    let len = |v: &[F]| v.windows(2).map(|w| ((w[1].0 - w[0].0).powi(2) + (w[1].1 - w[0].1).powi(2)).sqrt()).sum::<f64>();
    let line_side = if removed.is_empty() { 0.0 } else { side(&removed) };
    // A path's side is judged by its hull corners (its first and last points lie on the line).
    let path_side = |v: &[F]| if v.len() > 2 { side(&v[1..v.len() - 1]) } else { side(v) };
    let around = if line_side.abs() > 1.0 && pa != pb {
        if path_side(&ccw).signum() == line_side.signum() { ccw } else { cw }
    } else if len(&ccw) <= len(&cw) {
        ccw
    } else {
        cw
    };
    let mut out: Vec<F> = pts[..=ein.0].to_vec();
    out.extend(around);
    out.extend_from_slice(&pts[eout.0 + 1..]);
    // Integer points, without repeats or collinear midpoints.
    let mut ip: Vec<Point> = Vec::new();
    for p in out {
        let q = pt(p);
        if ip.last() != Some(&q) {
            ip.push(q);
        }
    }
    let mut k = 1;
    while k + 1 < ip.len() {
        let (a, m, c) = (f(ip[k - 1]), f(ip[k]), f(ip[k + 1]));
        let l = ((c.0 - a.0).powi(2) + (c.1 - a.1).powi(2)).sqrt().max(1.0);
        if (cross(a, m, c) / l).abs() < 5.0 {
            ip.remove(k);
        } else {
            k += 1;
        }
    }
    // Ends stay exactly where they were.
    *ip.first_mut().unwrap() = line.pts[0];
    *ip.last_mut().unwrap() = *line.pts.last().unwrap();
    Ok(ip)
}

/// Apply `ops` to a copy of `snapshot`'s board and run exact region DRC on `region`.
pub fn verify(snapshot: &Snapshot, ops_list: &[Op], region: Rect) -> Result<Vec<Violation>, String> {
    let mut board = (*snapshot.board).clone();
    for op in ops_list {
        ops::apply(&mut board, op.clone()).map_err(|e| format!("kernel operation failed: {e}"))?;
    }
    let idx = CopperIndex::build(&board);
    let opt = DrcOptions {
        region: Some(region),
        skip_unconnected: true,
        mode: ticad_drc::DrcMode::Online,
    };
    Ok(ticad_drc::run(&board, &idx, &opt))
}
