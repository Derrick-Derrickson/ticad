//! Interactive route tool overlay builder (T2.545, REQ_RTE_001, REQ_RTE_025, ARCH_REND_004).
//!
//! Renders the pending route, clearance envelope, rejection blocker with reason and furthest legal
//! point, ignore-mode violation marks, and remaining ratsnest from the route head into an
//! [`OverlayList`].

use std::f64::consts::PI;

use crate::tool::{
    Overlay as ToolOverlay, OverlayColor as ToolOverlayColor,
    OverlayPrimitive as ToolOverlayPrimitive,
};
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

const PENDING_TOOL_COLOR: ToolOverlayColor = ToolOverlayColor::rgba(255, 210, 70, 235);
const PREVIEW_TOOL_COLOR: ToolOverlayColor = ToolOverlayColor::rgba(120, 220, 255, 220);
const CLEARANCE_TOOL_COLOR: ToolOverlayColor = ToolOverlayColor::rgba(130, 170, 255, 130);
const RATSNEST_TOOL_COLOR: ToolOverlayColor = ToolOverlayColor::rgba(255, 185, 90, 190);
const VIOLATION_TOOL_COLOR: ToolOverlayColor = ToolOverlayColor::rgba(255, 175, 45, 240);
const ERROR_TOOL_COLOR: ToolOverlayColor = ToolOverlayColor::rgba(255, 75, 75, 245);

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

/// Build the tool-preview [`ToolOverlay`] from a [`RouteOverlayState`] using the shared route
/// overlay builder.
pub fn build_route_tool_overlay(board: &Board, state: &RouteOverlayState) -> ToolOverlay {
    let mut out = ToolOverlay::new();
    let mut sink = ToolOverlaySink { out: &mut out };
    emit_route_overlay(board, state, &mut sink);
    out
}

/// Append pending route, clearance outline, rejection blocker, ignore-mode violation marks, and
/// remaining head ratsnest primitives into `out`.
pub fn build_route_overlay(
    snapshot: &Snapshot,
    state: &RouteOverlayState,
    view: &View,
    out: &mut OverlayList,
) {
    let mut sink = RenderOverlaySink {
        mm_per_px: view.mm_per_px().abs(),
        out,
    };
    emit_route_overlay(&snapshot.board, state, &mut sink);
}

trait RouteOverlaySink {
    fn ratsnest_line(&mut self, from: Point, to: Point);
    fn clearance_envelope(&mut self, tr: &Track, clearance_nm: Nm);
    fn track(&mut self, tr: &Track, is_preview: bool);
    fn via(&mut self, via: &Via);
    fn violation(&mut self, at: Point, what: &str);
    fn blocker_bbox(&mut self, bbox: Rect);
    fn furthest_legal_point(&mut self, at: Point);
    fn blocker_reason(&mut self, at: Point, reason: String);
}

fn emit_route_overlay(board: &Board, state: &RouteOverlayState, sink: &mut impl RouteOverlaySink) {
    // 1. Remaining ratsnest from the route head (REQ_RTE_025).
    if let Some(rat) = &state.head_ratsnest {
        sink.ratsnest_line(rat.from, rat.to);
    }

    // 2. Clearance envelope around pending and preview tracks.
    let half_env_nm = (state.width_nm / 2).saturating_add(state.clearance_nm);
    if half_env_nm > 0 {
        for tr in state.pending_tracks.iter().chain(state.preview_tracks.iter()) {
            sink.clearance_envelope(tr, state.clearance_nm);
        }
    }

    // 3. Pending (confirmed) tracks and vias.
    for tr in &state.pending_tracks {
        sink.track(tr, false);
    }
    for via in &state.pending_vias {
        sink.via(via);
    }

    // 4. Live cursor preview tracks.
    for tr in &state.preview_tracks {
        sink.track(tr, true);
    }

    // 5. Ignore-mode violation marks.
    for v in &state.violations {
        sink.violation(v.at, &v.what);
    }

    // 6. Rejection blocker, furthest legal point, and one-line reason (UIG-059).
    if let Some((blocker, furthest)) = &state.rejection {
        if let Some(item_ref) = blocker.item
            && let Some(bbox) = item_bbox(board, item_ref)
            && !bbox.is_empty()
        {
            sink.blocker_bbox(bbox);
        }
        sink.furthest_legal_point(*furthest);
        sink.blocker_reason(blocker.at, format_blocker_reason(blocker));
    }
}

struct RenderOverlaySink<'a> {
    mm_per_px: f64,
    out: &'a mut OverlayList,
}

impl RouteOverlaySink for RenderOverlaySink<'_> {
    fn ratsnest_line(&mut self, from: Point, to: Point) {
        self.out.line(
            (to_mm(from.x), to_mm(from.y)),
            (to_mm(to.x), to_mm(to.y)),
            OverlayToken::Ratsnest.into(),
            1.2,
            ROUTE_RATSNEST_PATTERN,
        );
    }

    fn clearance_envelope(&mut self, tr: &Track, clearance_nm: Nm) {
        emit_track_clearance(tr, clearance_nm, self.out);
    }

    fn track(&mut self, tr: &Track, is_preview: bool) {
        let pattern = if is_preview {
            StrokePattern::Dashed {
                dash_px: 5.0,
                gap_px: 3.0,
            }
        } else {
            StrokePattern::Solid
        };
        emit_track(
            tr,
            self.mm_per_px,
            pattern,
            OverlayToken::Highlight.into(),
            self.out,
        );
    }

    fn via(&mut self, via: &Via) {
        let center = (to_mm(via.pos.x), to_mm(via.pos.y));
        self.out.circle(
            center,
            to_mm(via.size / 2),
            Some(OverlayToken::Highlight.into()),
            None,
            1.5,
            StrokePattern::Solid,
        );
        self.out.circle(
            center,
            to_mm(via.drill / 2),
            Some(OverlayToken::Info.into()),
            None,
            1.0,
            StrokePattern::Solid,
        );
    }

    fn violation(&mut self, at: Point, what: &str) {
        self.out.glyph_marker(
            (to_mm(at.x), to_mm(at.y)),
            GlyphKind::Diamond,
            OverlayToken::Warning.into(),
            ROUTE_GLYPH_SIZE_PX,
            Some(what.to_string()),
        );
    }

    fn blocker_bbox(&mut self, bbox: Rect) {
        self.out.rect(
            (to_mm(bbox.min.x), to_mm(bbox.min.y)),
            (to_mm(bbox.max.x), to_mm(bbox.max.y)),
            Some(OverlayToken::Error.into()),
            None,
            1.5,
            StrokePattern::Solid,
        );
    }

    fn furthest_legal_point(&mut self, at: Point) {
        self.out.glyph_marker(
            (to_mm(at.x), to_mm(at.y)),
            GlyphKind::Cross,
            OverlayToken::Error.into(),
            ROUTE_GLYPH_SIZE_PX,
            None,
        );
    }

    fn blocker_reason(&mut self, at: Point, reason: String) {
        self.out.glyph_marker(
            (to_mm(at.x), to_mm(at.y)),
            GlyphKind::Diamond,
            OverlayToken::Error.into(),
            ROUTE_GLYPH_SIZE_PX,
            None,
        );
        self.out.text_label_anchored(
            (to_mm(at.x), to_mm(at.y)),
            (10, -10),
            reason,
            OverlayToken::Error.into(),
            None,
            1,
            LabelAnchor::BottomLeft,
        );
    }
}

struct ToolOverlaySink<'a> {
    out: &'a mut ToolOverlay,
}

impl RouteOverlaySink for ToolOverlaySink<'_> {
    fn ratsnest_line(&mut self, from: Point, to: Point) {
        self.out.push(ToolOverlayPrimitive::Line {
            a: from,
            b: to,
            width_nm: 0,
            color: RATSNEST_TOOL_COLOR,
        });
    }

    fn clearance_envelope(&mut self, tr: &Track, clearance_nm: Nm) {
        let env_nm = (tr.width / 2).saturating_add(clearance_nm);
        if env_nm <= 0 {
            return;
        }
        let (a, b) = tr.endpoints();
        self.out.push(ToolOverlayPrimitive::Circle {
            center: b,
            radius: env_nm,
            filled: false,
            color: CLEARANCE_TOOL_COLOR,
        });
        if a != b {
            self.out.push(ToolOverlayPrimitive::Line {
                a,
                b,
                width_nm: tr.width.saturating_add(clearance_nm.saturating_mul(2)),
                color: CLEARANCE_TOOL_COLOR,
            });
        }
    }

    fn track(&mut self, tr: &Track, is_preview: bool) {
        let color = if is_preview {
            PREVIEW_TOOL_COLOR
        } else {
            PENDING_TOOL_COLOR
        };
        match tr.geom {
            TrackGeom::Segment { a, b } => {
                self.out.push(ToolOverlayPrimitive::Line {
                    a,
                    b,
                    width_nm: tr.width,
                    color,
                });
            }
            TrackGeom::Arc { start, mid, end } => {
                self.out.push(ToolOverlayPrimitive::Arc {
                    start,
                    mid,
                    end,
                    width_nm: tr.width,
                    color,
                });
            }
        }
    }

    fn via(&mut self, via: &Via) {
        self.out.push(ToolOverlayPrimitive::Circle {
            center: via.pos,
            radius: via.size / 2,
            filled: false,
            color: PENDING_TOOL_COLOR,
        });
    }

    fn violation(&mut self, at: Point, what: &str) {
        self.out.push(ToolOverlayPrimitive::Marker {
            at,
            label: Some(what.to_string()),
            color: VIOLATION_TOOL_COLOR,
        });
    }

    fn blocker_bbox(&mut self, bbox: Rect) {
        self.out.push(ToolOverlayPrimitive::Rect {
            a: bbox.min,
            b: bbox.max,
            filled: false,
            color: ERROR_TOOL_COLOR,
        });
    }

    fn furthest_legal_point(&mut self, at: Point) {
        self.out.push(ToolOverlayPrimitive::Marker {
            at,
            label: None,
            color: ERROR_TOOL_COLOR,
        });
    }

    fn blocker_reason(&mut self, at: Point, reason: String) {
        self.out.push(ToolOverlayPrimitive::Text {
            at,
            text: reason,
            color: ERROR_TOOL_COLOR,
            cursor_anchored: false,
        });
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
