//! Tool preview overlay provider: converts the active tool's pure-data preview geometry into
//! [`OverlayList`] primitives (ARCH_REND_004, UIG-045, UIG-046).

use super::readout::CursorReadoutHandle;
use super::{
    DEFAULT_GLYPH_SIZE_PX, OverlayProvider, push_constant_glyph, push_label_px_anchored,
};
use ticad_core::Snapshot;
use ticad_edit::state::EditorState;
use ticad_edit::tool::{OverlayColor as ToolColor, OverlayPrimitive as ToolPrimitive};
use ticad_model::to_mm;
use ticad_model::units::Nm;
use ticad_render::View;
use ticad_render::overlay::{LabelAnchor, OverlayColor, OverlayList, OverlayToken, StrokePattern};

/// Logical-point offset below-right of the cursor for cursor-anchored tool readouts.
/// Derived from the default glyph half-size (7 pt) plus an 11 pt margin so the readout
/// box and its 2 pt background padding never touch the cursor glyph or snap label at any scale.
pub const CURSOR_READOUT_OFFSET_PT: f32 = DEFAULT_GLYPH_SIZE_PX * 0.5 + 11.0;

/// Perpendicular logical-point offset keeping line-anchored readouts (e.g. Measure) clear of the line.
pub const LINE_READOUT_OFFSET_PT: f32 = 10.0;

/// Default overlay provider for the active tool's preview geometry.
#[derive(Clone, Debug, Default)]
pub struct ToolPreviewProvider {
    readout: CursorReadoutHandle,
}

impl ToolPreviewProvider {
    /// Create a provider sharing `readout` so cursor-anchored offsets track `canvas_scale`.
    pub fn with_readout_handle(readout: CursorReadoutHandle) -> Self {
        Self { readout }
    }
}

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
        let line_segments_px: Vec<PxSegment> = preview
            .primitives
            .iter()
            .filter_map(|p| match p {
                ToolPrimitive::Line { a, b, .. } => Some((
                    view.mm_to_px(to_mm(a.x), to_mm(a.y)),
                    view.mm_to_px(to_mm(b.x), to_mm(b.y)),
                )),
                _ => None,
            })
            .collect();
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
                        label.as_deref().map(crate::i18n::overlay_label),
                    );
                }
                ToolPrimitive::Text {
                    at,
                    text,
                    color,
                    cursor_anchored,
                } => {
                    let scale = self
                        .readout
                        .get()
                        .canvas_scale
                        .max(crate::scale::MIN_SCALE_FACTOR);
                    let (offset_px, anchor) = if cursor_anchored {
                        // Scale by canvas_scale so paint_overlay_list's division by scale_factor
                        // yields a constant CURSOR_READOUT_OFFSET_PT in logical points.
                        let px = (CURSOR_READOUT_OFFSET_PT * scale).ceil() as i64;
                        ((px, px), LabelAnchor::TopLeft)
                    } else {
                        let pt = view.mm_to_px(to_mm(at.x), to_mm(at.y));
                        line_clear_label_placement(pt, &line_segments_px, scale)
                    };
                    let display_text = if cursor_anchored {
                        // These tools' cursor text is their refusal reason (UIG-059).
                        if matches!(editor.active_tool_id(), Some("wire_bond" | "sketch_route")) {
                            crate::i18n::tool_hint(&text)
                        } else {
                            crate::i18n::overlay_text(&text)
                        }
                    } else {
                        crate::i18n::overlay_label(&text)
                    };
                    push_label_px_anchored(
                        out,
                        (to_mm(at.x), to_mm(at.y)),
                        offset_px,
                        12.0,
                        display_text,
                        to_render_color(color),
                        None,
                        anchor,
                    );
                }
            }
        }
    }
}

fn to_render_color(c: ToolColor) -> OverlayColor {
    if c == ToolColor::CANVAS_ERROR {
        return OverlayToken::Error.into();
    }
    OverlayColor::Rgba([c.r, c.g, c.b, c.a])
}

fn stroke_width_px(width_nm: Nm, mm_per_px: f64) -> f32 {
    if width_nm <= 0 || !mm_per_px.is_finite() || mm_per_px <= 0.0 {
        1.5
    } else {
        (to_mm(width_nm) / mm_per_px).max(1.0) as f32
    }
}

type PxPoint = (f64, f64);
type PxSegment = (PxPoint, PxPoint);

/// Place a line-anchored readout strictly on one side of the nearest preview line segment.
fn line_clear_label_placement(
    pt: PxPoint,
    segments: &[PxSegment],
    scale: f32,
) -> ((i64, i64), LabelAnchor) {
    let mut best: Option<(f64, PxSegment)> = None;
    for &(a, b) in segments {
        let vx = b.0 - a.0;
        let vy = b.1 - a.1;
        let len_sq = vx * vx + vy * vy;
        let t = if len_sq > 1e-9 {
            (((pt.0 - a.0) * vx + (pt.1 - a.1) * vy) / len_sq).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let cx = a.0 + t * vx;
        let cy = a.1 + t * vy;
        let dist_sq = (pt.0 - cx).powi(2) + (pt.1 - cy).powi(2);
        if dist_sq <= 400.0 && best.is_none_or(|(d, _)| dist_sq < d) {
            best = Some((dist_sq, (a, b)));
        }
    }
    let Some((_, (a, b))) = best else {
        return ((0, 0), LabelAnchor::TopLeft);
    };

    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len = dx.hypot(dy);
    let (nx, ny) = if len > 1e-6 {
        let n1 = (-dy / len, dx / len);
        let n2 = (dy / len, -dx / len);
        // Prefer upward in screen space (negative y), or rightward for vertical lines.
        if n1.1 < -1e-6 || (n1.1.abs() <= 1e-6 && n1.0 > 0.0) {
            n1
        } else {
            n2
        }
    } else {
        (0.0, -1.0)
    };

    let off = f64::from(LINE_READOUT_OFFSET_PT * scale);
    let ox = (nx * off).round() as i64;
    let oy = (ny * off).round() as i64;
    let anchor = match (nx >= 0.0, ny >= 0.0) {
        (true, true) => LabelAnchor::TopLeft,
        (false, true) => LabelAnchor::TopRight,
        (true, false) => LabelAnchor::BottomLeft,
        (false, false) => LabelAnchor::BottomRight,
    };
    ((ox, oy), anchor)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use ticad_edit::tool::{Input, Overlay, Tool, ToolStep};
    use ticad_model::board::Board;
    use ticad_model::units::Point;
    use ticad_render::overlay::OverlayPrimitive;

    struct DualTextTool;
    impl Tool for DualTextTool {
        fn id(&self) -> &str {
            "test.dual_text"
        }
        fn on_input(&mut self, _input: &Input, _snap: &Snapshot) -> ToolStep {
            ToolStep::cont()
        }
        fn preview(&self) -> Overlay {
            let mut ov = Overlay::new();
            ov.push(ToolPrimitive::Text {
                at: Point::mm(10.0, 10.0),
                text: "midpoint".to_owned(),
                color: ToolColor::rgb(255, 255, 255),
                cursor_anchored: false,
            });
            ov.push(ToolPrimitive::Text {
                at: Point::mm(20.0, 20.0),
                text: "ΔX 1.0000 mm".to_owned(),
                color: ToolColor::rgb(255, 255, 255),
                cursor_anchored: true,
            });
            ov
        }
    }

    #[test]
    fn cursor_anchored_text_scales_offset_while_point_text_stays_unshifted() {
        let snap = Snapshot::new(1, Arc::new(Board::new()));
        let editor = EditorState::with_default_tool(Box::new(DualTextTool));
        let view = View {
            center_mm: (0.0, 0.0),
            size_mm: (100.0, 100.0),
            px: (1000, 1000),
            layers: Vec::new(),
            background: [0.0; 3],
            nets: Default::default(),
            classes: Default::default(),
            antialiasing: Default::default(),
        };

        let readout = CursorReadoutHandle::default();
        readout.set_canvas_scale(2.0);
        let provider = ToolPreviewProvider::with_readout_handle(readout);
        let mut out = OverlayList::new();
        provider.build(&snap, &editor, &view, &mut out);

        let labels: Vec<(&str, (i64, i64))> = out
            .primitives
            .iter()
            .filter_map(|p| match p {
                OverlayPrimitive::TextLabel {
                    text, offset_px, ..
                } => Some((text.as_str(), *offset_px)),
                _ => None,
            })
            .collect();

        assert_eq!(labels.len(), 2);
        assert_eq!(labels[0], ("midpoint", (0, 0)));
        assert_eq!(labels[1], ("ΔX 1.0000 mm", (36, 36)));
    }
}
