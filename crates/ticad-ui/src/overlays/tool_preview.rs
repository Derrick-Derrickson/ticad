//! Tool preview overlay provider: converts the active tool's pure-data preview geometry into
//! [`OverlayList`] primitives (ARCH_REND_004, UIG-045, UIG-046).

use super::readout::CursorReadoutHandle;
use super::{DEFAULT_GLYPH_SIZE_PX, OverlayProvider, push_constant_glyph, push_label_px};
use ticad_core::Snapshot;
use ticad_edit::state::EditorState;
use ticad_edit::tool::{OverlayColor as ToolColor, OverlayPrimitive as ToolPrimitive};
use ticad_model::to_mm;
use ticad_model::units::Nm;
use ticad_render::View;
use ticad_render::overlay::{OverlayColor, OverlayList, StrokePattern};

/// Logical-point offset below-right of the cursor for cursor-anchored tool readouts.
/// Derived from the default glyph half-size (7 pt) plus an 11 pt margin so the readout
/// box and its 2 pt background padding never touch the cursor glyph or snap label at any scale.
pub const CURSOR_READOUT_OFFSET_PT: f32 = DEFAULT_GLYPH_SIZE_PX * 0.5 + 11.0;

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
                    let offset_px = if cursor_anchored {
                        // Scale by canvas_scale so paint_overlay_list's division by scale_factor
                        // yields a constant CURSOR_READOUT_OFFSET_PT in logical points.
                        let scale = self
                            .readout
                            .get()
                            .canvas_scale
                            .max(crate::scale::MIN_SCALE_FACTOR);
                        let px = (CURSOR_READOUT_OFFSET_PT * scale).ceil() as i64;
                        (px, px)
                    } else {
                        (0, 0)
                    };
                    let display_text = if cursor_anchored {
                        text
                    } else {
                        crate::i18n::overlay_label(&text)
                    };
                    push_label_px(
                        out,
                        (to_mm(at.x), to_mm(at.y)),
                        offset_px,
                        12.0,
                        display_text,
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
