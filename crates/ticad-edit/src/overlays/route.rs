//! Interactive route tool overlay builder (T2.545, REQ_RTE_001, REQ_RTE_025, ARCH_REND_004).
//!
//! Renders the pending route, clearance envelope, rejection blocker with reason and furthest legal
//! point, ignore-mode violation marks, and remaining ratsnest from the route head into an
//! [`OverlayList`].

use std::f64::consts::PI;

use ticad_core::Snapshot;
use ticad_geom::ItemRef;
use ticad_model::geom::{arc_center, pad_bbox, track_bbox};
use ticad_model::{to_mm, Board, LayerId, Nm, Point, Rect, Track, TrackGeom, Via};
use ticad_render::overlay::{
    GlyphKind, LabelAnchor, OverlayColor, OverlayList, OverlayToken, StrokePattern,
};
use ticad_render::View;
use ticad_route::endpoints::HeadRatsnest;
use ticad_route::{Blocker, Route};

/// Constant on-screen glyph size for route markers (UIG-046: 12 to 16 px).
pub const ROUTE_GLYPH_SIZE_PX: f32 = 14.0;

/// Stroke pattern for the active route clearance envelope (distinct from solid copper, UIG-045).
pub const ROUTE_CLEARANCE_PATTERN: StrokePattern = StrokePattern::Dotted { step_px: 4.0 };

/// Stroke pattern for the remaining ratsnest line from the route head.
pub const ROUTE_RATSNEST_PATTERN: StrokePattern = StrokePattern::Dashed {
    dash_px: 6.0,
    gap_px: 4.0,
};

/// Pure-data snapshot of an active route session for overlay rendering.
#[derive(Clone, Debug)]
pub struct RouteOverlayState {
    pub head: Point,
    pub layer: LayerId,
    pub width_nm: Nm,
    pub clearance_nm: Nm,
    pub pending_tracks: Vec<Track>,
    pub pending_vias: Vec<Via>,
    pub preview_tracks: Vec<Track>,
    pub rejection: Option<(Blocker, Point)>,
    pub violations: Vec<Blocker>,
    pub head_ratsnest: Option<HeadRatsnest>,
}

/// Format a one-line rejection reason naming the blocker, required, and actual clearance (UIG-059).
pub fn format_blocker_reason(blocker: &Blocker) -> String {
    if blocker.required > 0 || blocker.actual > 0 {
        format!(
            "{} (required {:.3} mm, actual {:.3} mm)",
            blocker.what,
            to_mm(blocker.required),
            to_mm(blocker.actual),
        )
    } else {
        blocker.what.clone()
    }
}

/// Build the route overlay from a live [`Route`] session, preview tracks, and optional rejection.
pub fn build_route_overlay_from_route(
    snapshot: &Snapshot,
    route: &Route,
    preview_tracks: &[Track],
    rejection: Option<&(Blocker, Point)>,
    view: &View,
    out: &mut OverlayList,
) {
    let state = RouteOverlayState {
        head: route.head,
        layer: route.layer,
        width_nm: route.width,
        clearance_nm: route.clearance,
        pending_tracks: route.tracks.clone(),
        pending_vias: route.vias.clone(),
        preview_tracks: preview_tracks.to_vec(),
        rejection: rejection.cloned(),
        violations: route.violations(),
        head_ratsnest: route.head_ratsnest(),
    };
    build_route_overlay(snapshot, &state, view, out);
}

/// Append pending route, clearance outline, rejection blocker, ignore-mode violation marks, and
/// remaining head ratsnest primitives into `out`.
pub fn build_route_overlay(
    snapshot: &Snapshot,
    state: &RouteOverlayState,
    view: &View,
    out: &mut OverlayList,
) {
    let mm_per_px = view.mm_per_px().abs();

    // 1. Remaining ratsnest from the route head (REQ_RTE_025).
    if let Some(rat) = &state.head_ratsnest {
        out.line(
            (to_mm(rat.from.x), to_mm(rat.from.y)),
            (to_mm(rat.to.x), to_mm(rat.to.y)),
            OverlayToken::Ratsnest.into(),
            1.2,
            ROUTE_RATSNEST_PATTERN,
        );
    }

    // 2. Clearance envelope around pending and preview tracks.
    let half_env_mm = to_mm((state.width_nm / 2).saturating_add(state.clearance_nm));
    if half_env_mm > 0.0 {
        for tr in state.pending_tracks.iter().chain(state.preview_tracks.iter()) {
            emit_track_clearance(tr, state.clearance_nm, out);
        }
    }

    // 3. Pending (confirmed) tracks and vias.
    for tr in &state.pending_tracks {
        emit_track(tr, mm_per_px, StrokePattern::Solid, OverlayToken::Highlight.into(), out);
    }
    for via in &state.pending_vias {
        let center = (to_mm(via.pos.x), to_mm(via.pos.y));
        out.circle(
            center,
            to_mm(via.size / 2),
            Some(OverlayToken::Highlight.into()),
            None,
            1.5,
            StrokePattern::Solid,
        );
        out.circle(
            center,
            to_mm(via.drill / 2),
            Some(OverlayToken::Info.into()),
            None,
            1.0,
            StrokePattern::Solid,
        );
    }

    // 4. Live cursor preview tracks.
    let preview_pattern = StrokePattern::Dashed {
        dash_px: 5.0,
        gap_px: 3.0,
    };
    for tr in &state.preview_tracks {
        emit_track(tr, mm_per_px, preview_pattern, OverlayToken::Highlight.into(), out);
    }

    // 5. Ignore-mode violation marks.
    for v in &state.violations {
        out.glyph_marker(
            (to_mm(v.at.x), to_mm(v.at.y)),
            GlyphKind::Diamond,
            OverlayToken::Warning.into(),
            ROUTE_GLYPH_SIZE_PX,
            Some(v.what.clone()),
        );
    }

    // 6. Rejection blocker, furthest legal point, and one-line reason (UIG-059).
    if let Some((blocker, furthest)) = &state.rejection {
        if let Some(item_ref) = blocker.item
            && let Some(bbox) = item_bbox(&snapshot.board, item_ref)
            && !bbox.is_empty()
        {
            out.rect(
                (to_mm(bbox.min.x), to_mm(bbox.min.y)),
                (to_mm(bbox.max.x), to_mm(bbox.max.y)),
                Some(OverlayToken::Error.into()),
                None,
                1.5,
                StrokePattern::Solid,
            );
        }

        out.glyph_marker(
            (to_mm(furthest.x), to_mm(furthest.y)),
            GlyphKind::Cross,
            OverlayToken::Error.into(),
            ROUTE_GLYPH_SIZE_PX,
            None,
        );

        let reason = format_blocker_reason(blocker);
        out.glyph_marker(
            (to_mm(blocker.at.x), to_mm(blocker.at.y)),
            GlyphKind::Diamond,
            OverlayToken::Error.into(),
            ROUTE_GLYPH_SIZE_PX,
            None,
        );
        out.text_label_anchored(
            (to_mm(blocker.at.x), to_mm(blocker.at.y)),
            (10, -10),
            reason,
            OverlayToken::Error.into(),
            None,
            1,
            LabelAnchor::BottomLeft,
        );
    }
}

fn stroke_px(width_nm: Nm, mm_per_px: f64) -> f32 {
    if width_nm <= 0 || !mm_per_px.is_finite() || mm_per_px <= 0.0 {
        1.5
    } else {
        (to_mm(width_nm) / mm_per_px).max(1.5) as f32
    }
}

fn emit_track(
    tr: &Track,
    mm_per_px: f64,
    pattern: StrokePattern,
    color: OverlayColor,
    out: &mut OverlayList,
) {
    let w = stroke_px(tr.width, mm_per_px);
    match tr.geom {
        TrackGeom::Segment { a, b } => {
            out.line((to_mm(a.x), to_mm(a.y)), (to_mm(b.x), to_mm(b.y)), color, w, pattern);
        }
        TrackGeom::Arc { start, mid, end } => {
            let pts = sample_arc_mm(start, mid, end, 16);
            out.polyline(pts, false, color, w, pattern);
        }
    }
}

fn emit_track_clearance(tr: &Track, clearance_nm: Nm, out: &mut OverlayList) {
    let env_mm = to_mm((tr.width / 2).saturating_add(clearance_nm));
    if env_mm <= 0.0 {
        return;
    }
    let color: OverlayColor = OverlayToken::Info.into();
    match tr.geom {
        TrackGeom::Segment { a, b } => {
            let (ax, ay) = (to_mm(a.x), to_mm(a.y));
            let (bx, by) = (to_mm(b.x), to_mm(b.y));
            let dx = bx - ax;
            let dy = by - ay;
            let len = dx.hypot(dy);
            if len <= 1e-9 {
                out.circle((ax, ay), env_mm, Some(color), None, 1.0, ROUTE_CLEARANCE_PATTERN);
                return;
            }
            let nx = -dy / len * env_mm;
            let ny = dx / len * env_mm;
            out.line((ax + nx, ay + ny), (bx + nx, by + ny), color, 1.0, ROUTE_CLEARANCE_PATTERN);
            out.line((ax - nx, ay - ny), (bx - nx, by - ny), color, 1.0, ROUTE_CLEARANCE_PATTERN);
            out.circle((bx, by), env_mm, Some(color), None, 1.0, ROUTE_CLEARANCE_PATTERN);
        }
        TrackGeom::Arc { start, mid, end } => {
            let pts = sample_arc_mm(start, mid, end, 16);
            out.polyline(pts, false, color, 1.0, ROUTE_CLEARANCE_PATTERN);
        }
    }
}

fn sample_arc_mm(start: Point, mid: Point, end: Point, steps: usize) -> Vec<(f64, f64)> {
    let Some((cx_nm, cy_nm, r_nm)) = arc_center(start, mid, end) else {
        return vec![
            (to_mm(start.x), to_mm(start.y)),
            (to_mm(mid.x), to_mm(mid.y)),
            (to_mm(end.x), to_mm(end.y)),
        ];
    };
    let (cx, cy, r) = (cx_nm / 1_000_000.0, cy_nm / 1_000_000.0, r_nm / 1_000_000.0);
    let (sx, sy) = (to_mm(start.x), to_mm(start.y));
    let (mx, my) = (to_mm(mid.x), to_mm(mid.y));
    let (ex, ey) = (to_mm(end.x), to_mm(end.y));
    let a0 = (sy - cy).atan2(sx - cx);
    let am = (my - cy).atan2(mx - cx);
    let a1 = (ey - cy).atan2(ex - cx);
    let ccw_m = (am - a0).rem_euclid(2.0 * PI);
    let ccw_1 = (a1 - a0).rem_euclid(2.0 * PI);
    let sweep = if ccw_m <= ccw_1 { ccw_1 } else { ccw_1 - 2.0 * PI };
    let n = steps.max(4);
    (0..=n)
        .map(|i| {
            let a = a0 + sweep * (i as f64 / n as f64);
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

pub(crate) fn item_bbox(board: &Board, item: ItemRef) -> Option<Rect> {
    match item {
        ItemRef::Pad { fp, pad } => {
            let fi = fp as usize;
            let pi = pad as usize;
            if fi < board.footprints.len() && pi < board.footprints[fi].pads.len() {
                Some(pad_bbox(&board.footprints[fi].pads[pi]))
            } else {
                None
            }
        }
        ItemRef::Track(i) => {
            let idx = i as usize;
            if idx < board.tracks.len() {
                Some(track_bbox(&board.tracks[idx]))
            } else {
                None
            }
        }
        ItemRef::Via(i) => {
            let idx = i as usize;
            if idx < board.vias.len() {
                let v = &board.vias[idx];
                let r = (v.size / 2).max(1);
                Some(Rect::from_points(v.pos, v.pos).inflate(r))
            } else {
                None
            }
        }
        _ => None,
    }
}
