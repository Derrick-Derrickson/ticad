//! Placement density and connection congestion overlay provider (T3.025, REQ_BRD_137,
//! ARCH_REND_004, UIG-027, UIG-045, UIG-107).
//!
//! Reads the precomputed [`DensityMaps`] from the snapshot's pipeline stage (never computes on
//! the UI thread) and emits cell rectangles + a legend with both colour tokens and stroke/shape
//! cues so the map is not conveyed by colour alone.

use super::{OverlayProvider, push_label_px_anchored};
use ticad_core::Snapshot;
use ticad_edit::state::EditorState;
use ticad_engine::place_auto::density::{DensityMaps, DensityMode, STAGE_KEY};
use ticad_render::View;
use ticad_render::overlay::{
    LabelAnchor, OverlayColor, OverlayList, OverlayToken, StrokePattern,
};

/// A token, so the panel stays readable under the text colour of either theme.
const LEGEND_BG: OverlayColor = OverlayColor::TokenAlpha(OverlayToken::Grid, 210);
const LEGEND_FONT_PX: f64 = 12.0;

/// Overlay provider for placement density and connection congestion heat maps.
#[derive(Clone, Copy, Debug, Default)]
pub struct DensityProvider;

impl OverlayProvider for DensityProvider {
    fn build(
        &self,
        snapshot: &Snapshot,
        editor: &EditorState,
        view: &View,
        out: &mut OverlayList,
    ) {
        let mode = editor.density_mode();
        if mode == DensityMode::Off {
            return;
        }
        let Some(maps) = snapshot
            .stage(STAGE_KEY)
            .and_then(|v| v.clone().downcast::<DensityMaps>().ok())
        else {
            return;
        };
        let Some(grid) = maps.for_mode(mode) else {
            return;
        };

        for (x0, y0, x1, y1, val) in grid.cells() {
            let (fill, stroke, pattern, cross) = band_style(val);
            out.rect((x0, y0), (x1, y1), Some(stroke), Some(fill), 1.0, pattern);
            if cross {
                out.line((x0, y0), (x1, y1), stroke, 1.0, StrokePattern::Solid);
            }
        }

        draw_legend(mode, view, out);
    }
}

fn band_style(val: f64) -> (OverlayColor, OverlayColor, StrokePattern, bool) {
    if val >= 0.75 {
        (
            OverlayColor::TokenAlpha(OverlayToken::Error, 128),
            OverlayColor::Token(OverlayToken::Error),
            StrokePattern::Solid,
            true,
        )
    } else if val >= 0.40 {
        (
            OverlayColor::TokenAlpha(OverlayToken::Warning, 96),
            OverlayColor::TokenAlpha(OverlayToken::Warning, 200),
            StrokePattern::Dashed {
                dash_px: 5.0,
                gap_px: 3.0,
            },
            false,
        )
    } else {
        (
            OverlayColor::TokenAlpha(OverlayToken::Info, 64),
            OverlayColor::TokenAlpha(OverlayToken::Info, 160),
            StrokePattern::Dotted { step_px: 4.0 },
            false,
        )
    }
}

fn draw_legend(mode: DensityMode, view: &View, out: &mut OverlayList) {
    if view.px.0 < 160 || view.px.1 < 120 {
        return;
    }
    let title = match mode {
        DensityMode::Placement => crate::tr!(
            "density-legend-placement",
            context: "Legend title for placement density overlay"
        ),
        DensityMode::Congestion => crate::tr!(
            "density-legend-congestion",
            context: "Legend title for connection congestion overlay"
        ),
        DensityMode::Off => return,
    };
    let bands = [
        (
            OverlayToken::Info,
            64u8,
            StrokePattern::Dotted { step_px: 4.0 },
            false,
            crate::tr!("density-legend-low", context: "Low density legend label"),
        ),
        (
            OverlayToken::Warning,
            96u8,
            StrokePattern::Dashed {
                dash_px: 5.0,
                gap_px: 3.0,
            },
            false,
            crate::tr!(
                "density-legend-medium",
                context: "Medium density legend label"
            ),
        ),
        (
            OverlayToken::Error,
            128u8,
            StrokePattern::Solid,
            true,
            crate::tr!("density-legend-high", context: "High density legend label"),
        ),
    ];

    let x0_px = 14.0;
    let y0_px = 14.0;
    let box_w_px = 196.0;
    let box_h_px = 82.0;

    let min_mm = view.px_to_mm(x0_px, y0_px);
    let max_mm = view.px_to_mm(x0_px + box_w_px, y0_px + box_h_px);
    out.rect(
        min_mm,
        max_mm,
        Some(OverlayToken::Ratsnest.into()),
        Some(LEGEND_BG),
        1.0,
        StrokePattern::Solid,
    );

    let title_mm = view.px_to_mm(x0_px + 8.0, y0_px + 6.0);
    push_label_px_anchored(
        out,
        title_mm,
        (0, 0),
        LEGEND_FONT_PX,
        title,
        OverlayToken::Selection.into(),
        None,
        LabelAnchor::TopLeft,
    );

    for (idx, (token, alpha, pattern, cross, label)) in bands.into_iter().enumerate() {
        let row_y = y0_px + 26.0 + (idx as f64) * 18.0;
        let sw_min = view.px_to_mm(x0_px + 8.0, row_y);
        let sw_max = view.px_to_mm(x0_px + 22.0, row_y + 12.0);
        let stroke = OverlayColor::Token(token);
        let fill = OverlayColor::TokenAlpha(token, alpha);
        out.rect(sw_min, sw_max, Some(stroke), Some(fill), 1.0, pattern);
        if cross {
            out.line(sw_min, sw_max, stroke, 1.0, StrokePattern::Solid);
        }
        let lbl_mm = view.px_to_mm(x0_px + 28.0, row_y);
        push_label_px_anchored(
            out,
            lbl_mm,
            (0, 0),
            LEGEND_FONT_PX,
            label,
            OverlayToken::Selection.into(),
            None,
            LabelAnchor::TopLeft,
        );
    }
}
