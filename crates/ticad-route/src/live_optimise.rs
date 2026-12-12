//! Live optimisation of the pending route after each accepted step (T2.540, REQ_RTE_030).
//!
//! Operates only on the active contiguous same-layer run of pending tracks in [`Route`], leaving
//! fixed points (`start`, `vias`, `head`) and all committed board copper untouched.

use std::collections::HashSet;
use ticad_core::new_uuid;
use ticad_geom::CopperIndex;
use ticad_model::{Board, Point, Track, TrackGeom};
use ticad_rules::Resolver;

use crate::optimise::{net_clearance_bound, optimise_pts, ProbeCtx};
use crate::{ConflictMode, CornerStyle, OptimiserEffort, Route};

/// Maximum lookback span (in segments) for greedy shortcutting during interactive steps,
/// keeping per-step latency bounded at `High` effort.
const LIVE_MAX_SPAN: usize = 32;

/// Optimise the active pending track run on `route` at `route.settings.optimiser_effort`.
///
/// Returns `true` if the pending tracks were modified. Fixed points (`start`, `vias`, `head`)
/// and committed copper on `board` are never modified.
pub fn optimise_pending(route: &mut Route, board: &Board, idx: &CopperIndex) -> bool {
    let effort = route.settings.optimiser_effort;
    if effort == OptimiserEffort::Off || route.settings.conflict_mode == ConflictMode::Ignore {
        return false;
    }

    let Some(range) = route.last_track_run() else {
        return false;
    };
    if range.len() < 2 {
        return false;
    }

    let run = &route.tracks[range.clone()];
    let width = run[0].width;
    let layer = run[0].layer;

    let mut pts = Vec::with_capacity(run.len() + 1);
    let mut orig_geoms = Vec::with_capacity(run.len());
    for (i, tr) in run.iter().enumerate() {
        if tr.width != width || tr.layer != layer {
            return false;
        }
        let TrackGeom::Segment { a, b } = tr.geom else {
            return false;
        };
        if i == 0 {
            pts.push(a);
        } else if pts.last().copied() != Some(a) {
            return false;
        }
        pts.push(b);
        orig_geoms.push(tr.geom.clone());
    }

    let res = Resolver::new(board);
    let req_bound = net_clearance_bound(board, &res, route.net);
    let ignore: HashSet<&str> = HashSet::new();
    let ctx = ProbeCtx {
        board,
        idx,
        res: &res,
        edge_prims: &route.edges,
        net: route.net,
        layer,
        width,
        req_bound,
        ignore: &ignore,
    };

    let corner_style = route.settings.corner_style;
    let allow_chamfer = !matches!(corner_style, CornerStyle::Ortho90 | CornerStyle::Arc90);
    let new_pts = optimise_pts(
        &ctx,
        pts,
        effort,
        |a, b| is_angle_allowed(corner_style, a, b),
        allow_chamfer,
        Some(LIVE_MAX_SPAN),
    );

    if new_pts.len() < 2 {
        return false;
    }

    let new_geoms: Vec<TrackGeom> = new_pts
        .windows(2)
        .filter(|w| w[0] != w[1])
        .map(|w| TrackGeom::Segment { a: w[0], b: w[1] })
        .collect();

    if new_geoms.is_empty() || new_geoms == orig_geoms {
        return false;
    }

    let new_tracks: Vec<Track> = new_geoms
        .into_iter()
        .map(|geom| Track {
            geom,
            width,
            layer,
            net: route.net,
            locked: false,
            uuid: new_uuid(),
        })
        .collect();

    route.replace_track_run(range, new_tracks);
    true
}

fn is_angle_allowed(style: CornerStyle, a: Point, b: Point) -> bool {
    let dx = (b.x - a.x).abs();
    let dy = (b.y - a.y).abs();
    match style {
        CornerStyle::Deg45 | CornerStyle::Arc45 => dx == 0 || dy == 0 || dx == dy,
        CornerStyle::Ortho90 | CornerStyle::Arc90 => dx == 0 || dy == 0,
        CornerStyle::AnyAngle => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn angle_allowed_matches_corner_style() {
        let o = Point::new(0, 0);
        let h = Point::new(1_000_000, 0);
        let d45 = Point::new(1_000_000, 1_000_000);
        let any = Point::new(3_000_000, 1_000_000);

        assert!(is_angle_allowed(CornerStyle::Deg45, o, h));
        assert!(is_angle_allowed(CornerStyle::Deg45, o, d45));
        assert!(!is_angle_allowed(CornerStyle::Deg45, o, any));

        assert!(is_angle_allowed(CornerStyle::Ortho90, o, h));
        assert!(!is_angle_allowed(CornerStyle::Ortho90, o, d45));
        assert!(!is_angle_allowed(CornerStyle::Ortho90, o, any));

        assert!(is_angle_allowed(CornerStyle::AnyAngle, o, any));
    }
}
