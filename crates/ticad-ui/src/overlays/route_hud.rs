//! Routing heads-up readout overlay provider (REQ_RTE_043, ARCH_REND_004, ARCH_ROUTE_001).
//!
//! Draws net, layer, width, via, mode, and routed/target length near the route head without
//! covering the head itself. Uses fixed-precision unit formatting (UIG-124, UIG-126) and
//! tabular digits (UIG-034).

use super::{OverlayProvider, push_label_px_anchored};
use crate::widgets::fields::format_length_readout;
use ticad_core::Snapshot;
use ticad_edit::state::EditorState;
use ticad_model::to_mm;
use ticad_render::View;
use ticad_render::overlay::{LabelAnchor, OverlayColor, OverlayList, OverlayToken};

const HUD_FONT_PX: f64 = 12.0;
const HUD_LINE_STEP_PX: i64 = 12;
const HUD_HEAD_OFFSET_PX: i64 = 16;
const HUD_BG_COLOR: OverlayColor = OverlayColor::Rgba([24, 26, 30, 220]);

/// Overlay provider that renders [`EditorState::route_status`] near the route head.
#[derive(Clone, Copy, Debug, Default)]
pub struct RouteHudProvider;

impl OverlayProvider for RouteHudProvider {
    fn build(
        &self,
        _snapshot: &Snapshot,
        editor: &EditorState,
        view: &View,
        out: &mut OverlayList,
    ) {
        let Some(status) = editor.route_status() else {
            return;
        };

        let unit = editor.display_unit();
        let width_str = format_length_readout(status.width_nm, unit);
        let via_str = match &status.via {
            Some(via) => format!(
                "{} {} / {}",
                via.kind,
                format_length_readout(via.diameter_nm, unit),
                format_length_readout(via.drill_nm, unit),
            ),
            None => crate::tr!(
                "route-hud-via-auto",
                context: "Automatic via label in routing heads-up readout"
            ),
        };
        let routed_str = format_length_readout(status.routed_length_nm, unit);
        let length_line = match status.target_length_nm {
            Some(target_nm) => {
                let target_str = format_length_readout(target_nm, unit);
                crate::tr!(
                    "route-hud-length-target",
                    context: "Routed and target length in routing heads-up readout",
                    routed = routed_str,
                    target = target_str
                )
            }
            None => crate::tr!(
                "route-hud-length",
                context: "Routed length in routing heads-up readout",
                routed = routed_str
            ),
        };

        let lines = [
            crate::tr!(
                "route-hud-net",
                context: "Net name in routing heads-up readout",
                net = status.net.as_str()
            ),
            crate::tr!(
                "route-hud-layer",
                context: "Active layer in routing heads-up readout",
                layer = status.layer.as_str()
            ),
            crate::tr!(
                "route-hud-width",
                context: "Track width in routing heads-up readout",
                width = width_str
            ),
            crate::tr!(
                "route-hud-via",
                context: "Via style and size in routing heads-up readout",
                via = via_str
            ),
            crate::tr!(
                "route-hud-mode",
                context: "Routing mode in routing heads-up readout",
                mode = status.mode.as_str()
            ),
            length_line,
        ];

        let head_mm = (to_mm(status.head.x), to_mm(status.head.y));
        let (head_px_x, head_px_y) = view.mm_to_px(head_mm.0, head_mm.1);
        let max_chars = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as i64;
        let box_w_px = max_chars * 8 + 4;
        let box_h_px = (lines.len() as i64) * HUD_LINE_STEP_PX;

        let flip_x = head_px_x + (HUD_HEAD_OFFSET_PX + box_w_px) as f64 > view.px.0 as f64;
        let flip_y = head_px_y + (HUD_HEAD_OFFSET_PX + box_h_px) as f64 > view.px.1 as f64;
        let offset_x = if flip_x {
            -HUD_HEAD_OFFSET_PX
        } else {
            HUD_HEAD_OFFSET_PX
        };
        let offset_y = if flip_y {
            -HUD_HEAD_OFFSET_PX
        } else {
            HUD_HEAD_OFFSET_PX
        };
        let anchor = match (flip_x, flip_y) {
            (false, false) => LabelAnchor::TopLeft,
            (true, false) => LabelAnchor::TopRight,
            (false, true) => LabelAnchor::BottomLeft,
            (true, true) => LabelAnchor::BottomRight,
        };

        let text = lines.join("\n");
        push_label_px_anchored(
            out,
            head_mm,
            (offset_x, offset_y),
            HUD_FONT_PX,
            text,
            OverlayToken::Selection.into(),
            Some(HUD_BG_COLOR),
            anchor,
        );
    }
}
