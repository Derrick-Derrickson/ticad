//! Tool preview overlay provider: converts the active tool's pure-data preview geometry into
//! [`OverlayList`] primitives (ARCH_REND_004, UIG-045, UIG-046).

use super::{DEFAULT_GLYPH_SIZE_PX, OverlayProvider, push_constant_glyph, push_label_px};
use ticad_core::Snapshot;
use ticad_edit::state::EditorState;
use ticad_edit::tool::{OverlayColor as ToolColor, OverlayPrimitive as ToolPrimitive};
use ticad_model::to_mm;
use ticad_model::units::Nm;
use ticad_render::View;
use ticad_render::overlay::{OverlayColor, OverlayList, StrokePattern};

/// Default overlay provider for the active tool's preview geometry.
#[derive(Clone, Copy, Debug, Default)]
pub struct ToolPreviewProvider;

impl OverlayProvider for ToolPreviewProvider {
    fn build(
        &self,
        _snapshot: &Snapshot,
        editor: &EditorState,
        view: &View,
        out: &mut OverlayList,
    ) {
        let preview = editor.preview();
        if preview.is_empty() {
            return;
        }
        let mm_per_px = view.mm_per_px().abs();
        for prim in preview.primitives {
            match prim {
                ToolPrimitive::Line {
                    a,
                    b,
                    width_nm,
                    color,
                } => {
                    out.line(
                        (to_mm(a.x), to_mm(a.y)),
                        (to_mm(b.x), to_mm(b.y)),
                        to_render_color(color),
                        stroke_width_px(width_nm, mm_per_px),
                        StrokePattern::Solid,
                    );
                }
                ToolPrimitive::Polyline {
                    points,
                    closed,
                    width_nm,
                    color,
                } => {
                    if points.len() >= 2 {
                        let pts = points
                            .into_iter()
                            .map(|p| (to_mm(p.x), to_mm(p.y)))
                            .collect();
                        out.polyline(
                            pts,
                            closed,
                            to_render_color(color),
                            stroke_width_px(width_nm, mm_per_px),
                            StrokePattern::Solid,
                        );
                    }
                }
                ToolPrimitive::Rect {
                    a,
                    b,
                    filled,
                    color,
                } => {
                    let rc = to_render_color(color);
                    let (stroke, fill) = if filled {
                        (None, Some(rc))
                    } else {
                        (Some(rc), None)
                    };
                    out.rect(
                        (to_mm(a.x), to_mm(a.y)),
                        (to_mm(b.x), to_mm(b.y)),
                        stroke,
                        fill,
                        1.5,
                        StrokePattern::Solid,
                    );
                }
                ToolPrimitive::DashedRect { a, b, color } => {
                    let rc = to_render_color(color);
                    out.rect(
                        (to_mm(a.x), to_mm(a.y)),
                        (to_mm(b.x), to_mm(b.y)),
                        Some(rc),
                        None,
                        1.5,
                        StrokePattern::Dashed {
                            dash_px: 6.0,
                            gap_px: 4.0,
                        },
                    );
                }
                ToolPrimitive::Circle {
                    center,
                    radius,
                    filled,
                    color,
                } => {
                    let rc = to_render_color(color);
                    let (stroke, fill) = if filled {
                        (None, Some(rc))
                    } else {
                        (Some(rc), None)
                    };
                    out.circle(
                        (to_mm(center.x), to_mm(center.y)),
                        to_mm(radius),
                        stroke,
                        fill,
                        1.5,
                        StrokePattern::Solid,
                    );
                }
                ToolPrimitive::Arc {
                    start,
                    mid,
                    end,
                    width_nm,
                    color,
                } => {
                    out.polyline(
                        vec![
                            (to_mm(start.x), to_mm(start.y)),
                            (to_mm(mid.x), to_mm(mid.y)),
                            (to_mm(end.x), to_mm(end.y)),
                        ],
                        false,
                        to_render_color(color),
                        stroke_width_px(width_nm, mm_per_px),
                        StrokePattern::Solid,
                    );
                }
                ToolPrimitive::Marker { at, label, color } => {
                    push_constant_glyph(
                        out,
                        (to_mm(at.x), to_mm(at.y)),
                        ticad_render::overlay::GlyphKind::Cross,
                        to_render_color(color),
                        DEFAULT_GLYPH_SIZE_PX,
                        label,
                    );
                }
                ToolPrimitive::Text { at, text, color } => {
                    // Offset below-right so the readout never covers the cursor glyph or snap label.
                    push_label_px(
                        out,
                        (to_mm(at.x), to_mm(at.y)),
                        (18, 18),
                        12.0,
                        text,
                        to_render_color(color),
                        None,
                    );
                }
            }
        }
    }
}

fn to_render_color(c: ToolColor) -> OverlayColor {
    OverlayColor::Rgba([c.r, c.g, c.b, c.a])
}

fn stroke_width_px(width_nm: Nm, mm_per_px: f64) -> f32 {
    if width_nm <= 0 || !mm_per_px.is_finite() || mm_per_px <= 0.0 {
        1.5
    } else {
        (to_mm(width_nm) / mm_per_px).max(1.0) as f32
    }
}
