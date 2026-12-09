//! Optional horizontal and vertical canvas scrollbars (REQ_UI_042, ARCH_UI_005).
//!
//! Range is the board extents plus a margin; the thumb represents the visible viewport.
//! Dragging a thumb or clicking the track pans the view without touching the commit thread.

use crate::tokens::Tokens;
use egui::{CornerRadius, Pos2, Rect as EguiRect, Sense, Stroke, StrokeKind};
use ticad_edit::view::{ScreenPoint, ViewState, ViewportSize};
use ticad_model::units::Rect as BoardRect;

/// Thickness of the horizontal and vertical canvas scrollbars in logical pixels.
/// Kept compact so canvas area rule UIG-013 (>= 60% of window area) holds with scrollbars on.
pub const SCROLLBAR_THICKNESS: f32 = 12.0;

const MIN_THUMB_PX: f32 = 18.0;
const FALLBACK_HALF_EXTENT_NM: f64 = 50_000_000.0; // 50 mm
const MIN_MARGIN_NM: f64 = 10_000_000.0; // 10 mm
const MARGIN_FRACTION: f64 = 0.25;
const TRACK_INSET_PX: f32 = 2.0;

/// Computed track and thumb geometry for the canvas scrollbars.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollbarLayout {
    pub canvas_rect: EguiRect,
    pub h_track: EguiRect,
    pub v_track: EguiRect,
    pub corner_rect: EguiRect,
    pub h_thumb: EguiRect,
    pub v_thumb: EguiRect,
    h_scrollable_px: f32,
    h_scrollable_board: f64,
    h_view_span: f64,
    v_scrollable_px: f32,
    v_scrollable_board: f64,
    v_view_span: f64,
}

#[derive(Clone, Copy, Debug)]
struct AxisThumb {
    offset_px: f32,
    len_px: f32,
    scrollable_px: f32,
    scrollable_board: f64,
    view_span: f64,
}

fn compute_axis_thumb(
    track_len: f32,
    range_min: f64,
    range_max: f64,
    view_center: f64,
    view_span: f64,
) -> AxisThumb {
    let view_span = view_span.max(1.0);
    let view_min = view_center - view_span * 0.5;
    let view_max = view_center + view_span * 0.5;

    let total_min = range_min.min(view_min);
    let total_max = range_max.max(view_max);
    let total_span = (total_max - total_min).max(view_span);

    let track_len = track_len.max(0.0);
    let thumb_frac = (view_span / total_span).clamp(0.0, 1.0);
    let min_thumb = MIN_THUMB_PX.min(track_len);
    let len_px = (thumb_frac as f32 * track_len).clamp(min_thumb, track_len);
    let scrollable_px = (track_len - len_px).max(0.0);
    let scrollable_board = (total_span - view_span).max(0.0);

    let offset_px = if scrollable_board > 0.0 && scrollable_px > 0.0 {
        let pos_frac = ((view_min - total_min) / scrollable_board).clamp(0.0, 1.0);
        pos_frac as f32 * scrollable_px
    } else {
        0.0
    };

    AxisThumb {
        offset_px,
        len_px,
        scrollable_px,
        scrollable_board,
        view_span,
    }
}

fn effective_board_bounds(board_bbox: BoardRect) -> (f64, f64, f64, f64) {
    let w = (board_bbox.max.x as f64) - (board_bbox.min.x as f64);
    let h = (board_bbox.max.y as f64) - (board_bbox.min.y as f64);
    if w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite() {
        (
            board_bbox.min.x as f64,
            board_bbox.max.x as f64,
            board_bbox.min.y as f64,
            board_bbox.max.y as f64,
        )
    } else {
        (
            -FALLBACK_HALF_EXTENT_NM,
            FALLBACK_HALF_EXTENT_NM,
            -FALLBACK_HALF_EXTENT_NM,
            FALLBACK_HALF_EXTENT_NM,
        )
    }
}

impl ScrollbarLayout {
    /// Compute the split canvas rect, scrollbar tracks, and thumb rects from `outer_rect`,
    /// `view`, and `board_bbox`.
    pub fn compute(outer_rect: EguiRect, view: &ViewState, board_bbox: BoardRect) -> Self {
        let t = SCROLLBAR_THICKNESS
            .min(outer_rect.width() * 0.25)
            .min(outer_rect.height() * 0.25)
            .max(0.0);

        let split_x = (outer_rect.max.x - t).max(outer_rect.min.x);
        let split_y = (outer_rect.max.y - t).max(outer_rect.min.y);

        let canvas_rect = EguiRect::from_min_max(outer_rect.min, Pos2::new(split_x, split_y));
        let h_track = EguiRect::from_min_max(
            Pos2::new(outer_rect.min.x, split_y),
            Pos2::new(split_x, outer_rect.max.y),
        );
        let v_track = EguiRect::from_min_max(
            Pos2::new(split_x, outer_rect.min.y),
            Pos2::new(outer_rect.max.x, split_y),
        );
        let corner_rect =
            EguiRect::from_min_max(Pos2::new(split_x, split_y), outer_rect.max);

        let viewport = ViewportSize::new(canvas_rect.width() as f64, canvas_rect.height() as f64);
        let (bmin_x, bmax_x, bmin_y, bmax_y) = effective_board_bounds(board_bbox);
        let margin_x = ((bmax_x - bmin_x) * MARGIN_FRACTION).max(MIN_MARGIN_NM);
        let margin_y = ((bmax_y - bmin_y) * MARGIN_FRACTION).max(MIN_MARGIN_NM);

        // In mirrored view, screen +X corresponds to board -X.
        let (range_min_x, range_max_x, center_x) = if view.mirrored {
            (-bmax_x - margin_x, -bmin_x + margin_x, -(view.center.x as f64))
        } else {
            (bmin_x - margin_x, bmax_x + margin_x, view.center.x as f64)
        };
        let range_min_y = bmin_y - margin_y;
        let range_max_y = bmax_y + margin_y;

        let view_w = viewport.width * view.nm_per_px;
        let view_h = viewport.height * view.nm_per_px;

        let h_axis = compute_axis_thumb(h_track.width(), range_min_x, range_max_x, center_x, view_w);
        let v_axis = compute_axis_thumb(
            v_track.height(),
            range_min_y,
            range_max_y,
            view.center.y as f64,
            view_h,
        );

        let inset_y = TRACK_INSET_PX.min(h_track.height() * 0.25);
        let h_thumb = EguiRect::from_min_max(
            Pos2::new(h_track.min.x + h_axis.offset_px, h_track.min.y + inset_y),
            Pos2::new(
                h_track.min.x + h_axis.offset_px + h_axis.len_px,
                h_track.max.y - inset_y,
            ),
        );

        let inset_x = TRACK_INSET_PX.min(v_track.width() * 0.25);
        let v_thumb = EguiRect::from_min_max(
            Pos2::new(v_track.min.x + inset_x, v_track.min.y + v_axis.offset_px),
            Pos2::new(
                v_track.max.x - inset_x,
                v_track.min.y + v_axis.offset_px + v_axis.len_px,
            ),
        );

        Self {
            canvas_rect,
            h_track,
            v_track,
            corner_rect,
            h_thumb,
            v_thumb,
            h_scrollable_px: h_axis.scrollable_px,
            h_scrollable_board: h_axis.scrollable_board,
            h_view_span: h_axis.view_span,
            v_scrollable_px: v_axis.scrollable_px,
            v_scrollable_board: v_axis.scrollable_board,
            v_view_span: v_axis.view_span,
        }
    }
}

/// Draw the horizontal and vertical scrollbars and handle thumb-drag / track-click panning.
/// Returns `Some(next_view)` when the user pans via a scrollbar.
pub(crate) fn draw_and_interact(
    ui: &mut egui::Ui,
    layout: &ScrollbarLayout,
    view: &ViewState,
    tokens: &Tokens,
) -> Option<ViewState> {
    let painter = ui.painter();
    let track_stroke = Stroke::new(1.0, tokens.border_subtle);
    let thumb_radius = CornerRadius::same((tokens.radius * 0.75).round().max(2.0) as u8);

    // Corner square.
    painter.rect_filled(layout.corner_rect, 0.0, tokens.bg_window);
    painter.rect_stroke(
        layout.corner_rect,
        0.0,
        track_stroke,
        StrokeKind::Inside,
    );

    // Horizontal scrollbar.
    let h_resp = ui.interact(
        layout.h_track,
        ui.scope_id().with("canvas_h_scrollbar"),
        Sense::click_and_drag(),
    );
    painter.rect_filled(layout.h_track, 0.0, tokens.bg_window);
    painter.rect_stroke(layout.h_track, 0.0, track_stroke, StrokeKind::Inside);
    let h_active = h_resp.hovered() || h_resp.dragged();
    let h_fill = if h_active {
        tokens.accent
    } else {
        tokens.border_control
    };
    painter.rect_filled(layout.h_thumb, thumb_radius, h_fill);

    // Vertical scrollbar.
    let v_resp = ui.interact(
        layout.v_track,
        ui.scope_id().with("canvas_v_scrollbar"),
        Sense::click_and_drag(),
    );
    painter.rect_filled(layout.v_track, 0.0, tokens.bg_window);
    painter.rect_stroke(layout.v_track, 0.0, track_stroke, StrokeKind::Inside);
    let v_active = v_resp.hovered() || v_resp.dragged();
    let v_fill = if v_active {
        tokens.accent
    } else {
        tokens.border_control
    };
    painter.rect_filled(layout.v_thumb, thumb_radius, v_fill);

    let mut next: Option<ViewState> = None;

    if h_resp.dragged() && layout.h_scrollable_px > 0.0 && layout.h_scrollable_board > 0.0 {
        let dx = h_resp.drag_delta().x;
        if dx.abs() > 0.0 {
            let board_dx = (dx as f64 / layout.h_scrollable_px as f64) * layout.h_scrollable_board;
            let screen_dx = board_dx / view.nm_per_px.max(1.0);
            let cur = next.as_ref().unwrap_or(view);
            next = Some(cur.pan_screen(ScreenPoint::new(-screen_dx, 0.0)));
        }
    } else if h_resp.clicked()
        && let Some(pos) = h_resp.interact_pointer_pos()
        && layout.h_scrollable_board > 0.0
    {
        let page_screen = (layout.h_view_span * 0.8) / view.nm_per_px.max(1.0);
        let cur = next.as_ref().unwrap_or(view);
        if pos.x < layout.h_thumb.min.x {
            next = Some(cur.pan_screen(ScreenPoint::new(page_screen, 0.0)));
        } else if pos.x > layout.h_thumb.max.x {
            next = Some(cur.pan_screen(ScreenPoint::new(-page_screen, 0.0)));
        }
    }

    if v_resp.dragged() && layout.v_scrollable_px > 0.0 && layout.v_scrollable_board > 0.0 {
        let dy = v_resp.drag_delta().y;
        if dy.abs() > 0.0 {
            let board_dy = (dy as f64 / layout.v_scrollable_px as f64) * layout.v_scrollable_board;
            let screen_dy = board_dy / view.nm_per_px.max(1.0);
            let cur = next.as_ref().unwrap_or(view);
            next = Some(cur.pan_screen(ScreenPoint::new(0.0, -screen_dy)));
        }
    } else if v_resp.clicked()
        && let Some(pos) = v_resp.interact_pointer_pos()
        && layout.v_scrollable_board > 0.0
    {
        let page_screen = (layout.v_view_span * 0.8) / view.nm_per_px.max(1.0);
        let cur = next.as_ref().unwrap_or(view);
        if pos.y < layout.v_thumb.min.y {
            next = Some(cur.pan_screen(ScreenPoint::new(0.0, page_screen)));
        } else if pos.y > layout.v_thumb.max.y {
            next = Some(cur.pan_screen(ScreenPoint::new(0.0, -page_screen)));
        }
    }

    next
}
