//! Headless move-tool overlay builder (T2.549, REQ_BRD_107, ARCH_REND_004, UIG-045, UIG-060).
//!
//! Renders into [`OverlayList`]:
//! - Moved component's new outline and courtyard (UIG-060)
//! - Courtyard in `canvas.error` diagonal hatching when overlapping another courtyard (UIG-060)
//! - Offset readout next to the moved selection (UIG-060)
//! - Optimal-position vector from the moved component to the centroid of its connections' far ends
//!   using a dashed stroke pattern + target glyph so it differs from solid ratsnest lines by
//!   pattern, not colour alone (REQ_BRD_107, UIG-045)

use crate::tools::move_tool::{footprint_outline_rect, format_delta, MovePreviewData, MoveTool};
use crate::units::DisplayUnits;
use ticad_core::Snapshot;
use ticad_engine::courtyard;
use ticad_model::{to_mm, Footprint, LayerId, Point, Rect};
use ticad_render::overlay::{
    GlyphKind, OverlayColor, OverlayList, OverlayToken, StrokePattern,
};
use ticad_render::View;

/// Distinct dashed stroke pattern for the optimal-position vector (UIG-045: differs from
/// solid ratsnest lines by pattern, not colour alone).
pub const OPTIMAL_VECTOR_PATTERN: StrokePattern = StrokePattern::Dashed {
    dash_px: 8.0,
    gap_px: 4.0,
};

/// Dashed pattern for a clear (non-overlapping) courtyard preview.
pub const COURTYARD_CLEAR_PATTERN: StrokePattern = StrokePattern::Dashed {
    dash_px: 4.0,
    gap_px: 3.0,
};

const ANCHOR_GLYPH_SIZE_PX: f32 = 14.0;
const CENTROID_GLYPH_SIZE_PX: f32 = 12.0;
const HATCH_STEP_MM: f64 = 0.6;
const MAX_HATCH_LINES: usize = 64;

/// Build the move-tool overlay directly from a [`MoveTool`] instance.
pub fn build_move_overlay_from_tool(
    snapshot: &Snapshot,
    tool: &MoveTool,
    units: DisplayUnits,
    view: &View,
    out: &mut OverlayList,
) {
    let Some(preview) = tool.preview_data() else {
        return;
    };
    build_move_overlay(snapshot, &preview, view, units, out);
}

/// Build the move-tool [`OverlayList`] primitives from [`MovePreviewData`].
pub fn build_move_overlay(
    _snapshot: &Snapshot,
    preview: &MovePreviewData,
    view: &View,
    units: DisplayUnits,
    out: &mut OverlayList,
) {
    if let Some(cand) = preview.candidate_anchor {
        out.glyph_marker(
            (to_mm(cand.x), to_mm(cand.y)),
            GlyphKind::Diamond,
            OverlayColor::Token(OverlayToken::Highlight),
            ANCHOR_GLYPH_SIZE_PX,
            Some("anchor".into()),
        );
        return;
    }

    for fp_prev in &preview.moved_footprints {
        draw_moved_outline(&fp_prev.footprint, out);
        draw_moved_courtyard(&fp_prev.footprint, fp_prev.courtyard_overlap, view, out);

        if let Some(centroid) = fp_prev.optimal_centroid {
            draw_optimal_vector(fp_prev.new_pos, centroid, view, out);
        }
    }

    // Offset readout next to the moved selection (UIG-060), clear of cursor glyph and snap label.
    let readout = format_delta(preview.delta, units);
    out.text_label(
        (to_mm(preview.current_anchor.x), to_mm(preview.current_anchor.y)),
        (18, 18),
        readout,
        OverlayColor::Token(OverlayToken::Cursor),
        Some(OverlayColor::Rgba([16, 18, 24, 210])),
        1,
    );

    // Anchor marker.
    out.glyph_marker(
        (to_mm(preview.current_anchor.x), to_mm(preview.current_anchor.y)),
        GlyphKind::Cross,
        OverlayColor::Token(OverlayToken::Cursor),
        ANCHOR_GLYPH_SIZE_PX,
        None,
    );
}

fn draw_moved_outline(fp: &Footprint, out: &mut OverlayList) {
    let bbox = footprint_outline_rect(fp);
    if !bbox.is_empty() {
        out.rect(
            (to_mm(bbox.min.x), to_mm(bbox.min.y)),
            (to_mm(bbox.max.x), to_mm(bbox.max.y)),
            Some(OverlayColor::Token(OverlayToken::Selection)),
            None,
            1.5,
            StrokePattern::Solid,
        );
    }
}

fn draw_moved_courtyard(
    fp: &Footprint,
    overlap: bool,
    view: &View,
    out: &mut OverlayList,
) {
    let color = if overlap {
        OverlayColor::Token(OverlayToken::Error)
    } else {
        OverlayColor::Token(OverlayToken::Info)
    };
    let pattern = if overlap {
        StrokePattern::Solid
    } else {
        COURTYARD_CLEAR_PATTERN
    };

    let mut drew_ring = false;
    for side in [LayerId::F_CRTYD, LayerId::B_CRTYD] {
        if let Some(outline) = fp.courtyard(side) {
            for ring in &outline.rings {
                if ring.len() >= 2 {
                    let pts: Vec<(f64, f64)> =
                        ring.iter().map(|p| (to_mm(p.x), to_mm(p.y))).collect();
                    out.polyline(pts, true, color, 1.5, pattern);
                    drew_ring = true;
                }
            }
        }
    }

    let rect = courtyard(fp);
    if !drew_ring && !rect.is_empty() {
        out.rect(
            (to_mm(rect.min.x), to_mm(rect.min.y)),
            (to_mm(rect.max.x), to_mm(rect.max.y)),
            Some(color),
            None,
            1.5,
            pattern,
        );
    }

    if overlap && !rect.is_empty() {
        draw_error_hatch(&rect, view, out);
    }
}

fn draw_error_hatch(rect: &Rect, view: &View, out: &mut OverlayList) {
    let min_x = to_mm(rect.min.x);
    let min_y = to_mm(rect.min.y);
    let max_x = to_mm(rect.max.x);
    let max_y = to_mm(rect.max.y);
    let w = max_x - min_x;
    let h = max_y - min_y;
    if w <= 0.0 || h <= 0.0 {
        return;
    }

    let min_step_mm = (view.mm_per_px().abs() * 6.0).max(HATCH_STEP_MM);
    let span = w + h;
    let step = (span / MAX_HATCH_LINES as f64).max(min_step_mm);
    let color = OverlayColor::Token(OverlayToken::Error);

    let mut d = step;
    let mut count = 0usize;
    while d < span && count < MAX_HATCH_LINES {
        // Diagonal x - min_x + y - min_y = d -> clip to [min_x, max_x] x [min_y, max_y]
        let x0 = (min_x + d - h).max(min_x);
        let y0 = min_y + d - (x0 - min_x);
        let x1 = (min_x + d).min(max_x);
        let y1 = min_y + d - (x1 - min_x);
        if (x0 - x1).abs() > 1e-6 || (y0 - y1).abs() > 1e-6 {
            out.line((x0, y0), (x1, y1), color, 1.0, StrokePattern::Solid);
            count += 1;
        }
        d += step;
    }
}

fn draw_optimal_vector(from: Point, to: Point, view: &View, out: &mut OverlayList) {
    let a_mm = (to_mm(from.x), to_mm(from.y));
    let b_mm = (to_mm(to.x), to_mm(to.y));
    let color = OverlayColor::Token(OverlayToken::Highlight);

    out.line(a_mm, b_mm, color, 2.0, OPTIMAL_VECTOR_PATTERN);

    // Arrowhead wings at `to` so direction is clear without relying on colour alone (UIG-045).
    let dx = b_mm.0 - a_mm.0;
    let dy = b_mm.1 - a_mm.1;
    let len = (dx * dx + dy * dy).sqrt();
    if len > 1e-6 {
        let ux = dx / len;
        let uy = dy / len;
        let arrow_mm = (view.mm_per_px().abs() * 10.0).clamp(0.4, len * 0.35);
        let back_x = b_mm.0 - ux * arrow_mm;
        let back_y = b_mm.1 - uy * arrow_mm;
        let perp_x = -uy * arrow_mm * 0.45;
        let perp_y = ux * arrow_mm * 0.45;
        out.line(
            b_mm,
            (back_x + perp_x, back_y + perp_y),
            color,
            2.0,
            StrokePattern::Solid,
        );
        out.line(
            b_mm,
            (back_x - perp_x, back_y - perp_y),
            color,
            2.0,
            StrokePattern::Solid,
        );
    }

    out.glyph_marker(
        b_mm,
        GlyphKind::Diamond,
        color,
        CENTROID_GLYPH_SIZE_PX,
        None,
    );
}
