//! Back-drill display overlay provider (REQ_RTE_107, ARCH_REND_004).
//!
//! For each back-drilled via on the board, draws a distinct ring pattern on the drilled side
//! (dashed for top/F.Cu, dotted for bottom/B.Cu), a constant-size marker glyph, and a label
//! showing the drilled depth and remaining stub formatted per UIG-124 and UIG-126 when large
//! enough on screen.

use super::{
    DEFAULT_GLYPH_SIZE_PX, OverlayProvider, push_constant_glyph, push_label_px_anchored,
};
use crate::widgets::fields::format_length_readout;
use ticad_core::Snapshot;
use ticad_edit::state::EditorState;
use ticad_model::padstack::{Face, barrel_length};
use ticad_model::{LayerId, Nm, to_mm};
use ticad_render::View;
use ticad_render::overlay::{
    GlyphKind, LabelAnchor, OverlayColor, OverlayList, OverlayToken, StrokePattern,
};
use ticad_render::scene::SceneLayer;

/// Default per-frame cap on emitted back-drill overlays.
pub const DEFAULT_MAX_BACKDRILLS: usize = 1024;

/// Minimum on-screen ring diameter in logical pixels to emit the ring and marker.
const MIN_RING_DIAMETER_PX: f64 = 8.0;

/// Minimum on-screen ring diameter in logical pixels to emit the depth/stub label.
const MIN_LABEL_DIAMETER_PX: f64 = 16.0;

const LABEL_FONT_PX: f64 = 10.0;
const LABEL_BG_COLOR: OverlayColor = OverlayColor::Rgba([24, 26, 30, 220]);

const TOP_RING_PATTERN: StrokePattern = StrokePattern::Dashed {
    dash_px: 5.0,
    gap_px: 3.0,
};
const BOTTOM_RING_PATTERN: StrokePattern = StrokePattern::Dotted { step_px: 4.0 };

#[derive(Clone, PartialEq)]
struct BackdrillWorkerKey {
    rev: u64,
    board_ptr: usize,
    max_vias: usize,
    unit: ticad_model::numeric::LengthUnit,
    center_mm: (u64, u64),
    size_mm: (u64, u64),
    px: (u32, u32),
    layers: Vec<SceneLayer>,
}

/// Overlay provider that displays back-drilled depth, remaining stub, and drilled-side rings.
#[derive(Clone)]
pub struct BackdrillProvider {
    max_vias: usize,
    worker: std::sync::Arc<crate::overlays::OverlayWorker<BackdrillWorkerKey>>,
}

impl std::fmt::Debug for BackdrillProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackdrillProvider")
            .field("max_vias", &self.max_vias)
            .finish()
    }
}

impl Default for BackdrillProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl BackdrillProvider {
    /// Create a provider with [`DEFAULT_MAX_BACKDRILLS`].
    pub fn new() -> Self {
        Self {
            max_vias: DEFAULT_MAX_BACKDRILLS,
            worker: std::sync::Arc::new(crate::overlays::OverlayWorker::new()),
        }
    }

    /// Override the per-frame via cap.
    pub fn with_max_vias(mut self, max_vias: usize) -> Self {
        self.max_vias = max_vias;
        self
    }
}

impl OverlayProvider for BackdrillProvider {
    fn set_wake(&self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.worker.set_wake(wake);
    }

    fn is_pending(&self) -> bool {
        self.worker.is_pending()
    }

    fn build(
        &self,
        snapshot: &Snapshot,
        editor: &EditorState,
        view: &View,
        out: &mut OverlayList,
    ) {
        if self.max_vias == 0 {
            return;
        }
        let Some(bounds) = view_bounds_mm(view) else {
            return;
        };
        let mm_per_px = view.mm_per_px().abs();
        if !mm_per_px.is_finite() || mm_per_px <= 0.0 {
            return;
        }

        let unit = editor.display_unit();
        let query_small = (bounds.2 - bounds.0) <= 50.0 && (bounds.3 - bounds.1) <= 50.0;

        if query_small && let Some(idx) = snapshot.index() {
            let query_rect = ticad_model::units::Rect {
                min: ticad_model::Point::new(
                    (bounds.0 * 1_000_000.0) as i64,
                    (bounds.1 * 1_000_000.0) as i64,
                ),
                max: ticad_model::Point::new(
                    (bounds.2 * 1_000_000.0) as i64,
                    (bounds.3 * 1_000_000.0) as i64,
                ),
            };
            let mut via_indices = Vec::new();
            let mut entries = Vec::new();
            // Query every copper layer, not only visible ones, so the marks match the
            // whole-board path; the emitter applies the visibility rules itself.
            for l in snapshot.board.copper_layers().iter() {
                entries.clear();
                idx.query_nonfill(l, &query_rect, &mut entries);
                for &(item_idx, _) in &entries {
                    if let Some(cit) = idx.items.get(item_idx as usize)
                        && let ticad_geom::ItemRef::Via(vi) = cit.item
                    {
                        via_indices.push(vi);
                    }
                }
            }
            via_indices.sort_unstable();
            via_indices.dedup();
            let vias = via_indices
                .into_iter()
                // Index numbers are live positions (`iter().enumerate()`), not slot ids.
                .filter_map(|i| snapshot.board.vias.nth(i as usize));
            emit_backdrills_from_iter(
                vias,
                &snapshot.board,
                view,
                bounds,
                mm_per_px,
                unit,
                self.max_vias,
                out,
                true,
            );
            return;
        }

        if snapshot.board.vias.len() <= 1024 {
            emit_backdrills_from_iter(
                snapshot.board.vias.iter(),
                &snapshot.board,
                view,
                bounds,
                mm_per_px,
                unit,
                self.max_vias,
                out,
                true,
            );
            return;
        }

        let key = BackdrillWorkerKey {
            rev: snapshot.rev,
            board_ptr: std::sync::Arc::as_ptr(&snapshot.board) as usize,
            max_vias: self.max_vias,
            unit,
            center_mm: (view.center_mm.0.to_bits(), view.center_mm.1.to_bits()),
            size_mm: (view.size_mm.0.to_bits(), view.size_mm.1.to_bits()),
            px: view.px,
            layers: view.layers.iter().map(|(l, _)| *l).collect(),
        };
        let board_arc = std::sync::Arc::clone(&snapshot.board);
        let view_clone = view.clone();
        let max_vias = self.max_vias;
        if let Some(cached) = self.worker.get_or_request(key, move || {
            let mut list = OverlayList::new();
            emit_backdrills_from_iter(
                board_arc.vias.iter(),
                &board_arc,
                &view_clone,
                bounds,
                mm_per_px,
                unit,
                max_vias,
                &mut list,
                false,
            );
            list
        }) {
            out.primitives.extend(cached.primitives);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_backdrills_from_iter<'a>(
    vias_iter: impl Iterator<Item = &'a ticad_model::Via>,
    board: &ticad_model::Board,
    view: &View,
    bounds: (f64, f64, f64, f64),
    mm_per_px: f64,
    unit: ticad_model::numeric::LengthUnit,
    max_vias: usize,
    out: &mut OverlayList,
    record_ui_visits: bool,
) {
    let stack = &board.stack;
    let total = barrel_length(stack);
    let mut emitted = 0usize;

    for via in vias_iter {
        if emitted >= max_vias {
            break;
        }
        if record_ui_visits {
            crate::latency::record_ui_item_visit(1);
        }
            let bd = &via.padstack.back_drill;
            if bd.is_empty() {
                continue;
            }

            let pos_mm = (to_mm(via.pos.x), to_mm(via.pos.y));
            let via_radius_mm = to_mm(via.size) * 0.5;
            let (top_end, bottom_end) = bd.ends(stack);

            let sides = [
                (
                    Face::Top,
                    LayerId::F_CU,
                    bd.top.as_ref(),
                    top_end.map(|end| {
                        let depth = end.clamp(0, total);
                        let stub = total.saturating_sub(depth);
                        (depth, stub)
                    }),
                ),
                (
                    Face::Bottom,
                    LayerId::B_CU,
                    bd.bottom.as_ref(),
                    bottom_end.map(|end| {
                        let stub = end.clamp(0, total);
                        let depth = total.saturating_sub(stub);
                        (depth, stub)
                    }),
                ),
            ];

            let mut via_emitted = false;
            for (face, layer, cut_opt, metrics_opt) in sides {
                let (Some(cut), Some((depth_nm, stub_nm))) = (cut_opt, metrics_opt) else {
                    continue;
                };
                if !layer_visible(view, layer) {
                    continue;
                }
                let ring_radius_mm = if cut.size > 0 {
                    to_mm(cut.size) * 0.5
                } else {
                    via_radius_mm
                };
                if ring_radius_mm <= 0.0 || !point_in_view(pos_mm, bounds, ring_radius_mm) {
                    continue;
                }
                let ring_diameter_px = (ring_radius_mm * 2.0) / mm_per_px;
                if ring_diameter_px < MIN_RING_DIAMETER_PX {
                    continue;
                }

                emit_side_overlay(
                    out,
                    pos_mm,
                    ring_radius_mm,
                    ring_diameter_px,
                    face,
                    depth_nm,
                    stub_nm,
                    unit,
                );
                via_emitted = true;
            }

        if via_emitted {
            emitted += 1;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_side_overlay(
    out: &mut OverlayList,
    pos_mm: (f64, f64),
    ring_radius_mm: f64,
    ring_diameter_px: f64,
    face: Face,
    depth_nm: Nm,
    stub_nm: Nm,
    unit: ticad_model::numeric::LengthUnit,
) {
    let (color, pattern, offset_y_px, anchor): (OverlayColor, StrokePattern, i64, LabelAnchor) =
        match face {
            Face::Top => (
                OverlayToken::Warning.into(),
                TOP_RING_PATTERN,
                (ring_diameter_px * 0.5).ceil() as i64 + 4,
                LabelAnchor::TopLeft,
            ),
            Face::Bottom => (
                OverlayToken::Info.into(),
                BOTTOM_RING_PATTERN,
                -((ring_diameter_px * 0.5).ceil() as i64 + 4),
                LabelAnchor::BottomLeft,
            ),
        };

    out.circle(pos_mm, ring_radius_mm, Some(color), None, 1.5, pattern);
    push_constant_glyph(
        out,
        pos_mm,
        GlyphKind::Cross,
        color,
        DEFAULT_GLYPH_SIZE_PX,
        None,
    );

    if ring_diameter_px >= MIN_LABEL_DIAMETER_PX {
        let depth_str = format_length_readout(depth_nm, unit);
        let stub_str = format_length_readout(stub_nm, unit);
        let text = match face {
            Face::Top => crate::tr!(
                "backdrill-label-top",
                context: "Back-drill overlay label showing drilled depth and remaining stub from the top side",
                depth = depth_str,
                stub = stub_str
            ),
            Face::Bottom => crate::tr!(
                "backdrill-label-bottom",
                context: "Back-drill overlay label showing drilled depth and remaining stub from the bottom side",
                depth = depth_str,
                stub = stub_str
            ),
        };
        push_label_px_anchored(
            out,
            pos_mm,
            (0, offset_y_px),
            LABEL_FONT_PX,
            text,
            color,
            Some(LABEL_BG_COLOR),
            anchor,
        );
    }
}

fn view_bounds_mm(view: &View) -> Option<(f64, f64, f64, f64)> {
    let w = view.size_mm.0.abs();
    let h = view.size_mm.1.abs();
    if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
        return None;
    }
    Some((
        view.center_mm.0 - w * 0.5,
        view.center_mm.1 - h * 0.5,
        view.center_mm.0 + w * 0.5,
        view.center_mm.1 + h * 0.5,
    ))
}

fn point_in_view(pt: (f64, f64), bounds: (f64, f64, f64, f64), margin_mm: f64) -> bool {
    pt.0 + margin_mm >= bounds.0
        && pt.0 - margin_mm <= bounds.2
        && pt.1 + margin_mm >= bounds.1
        && pt.1 - margin_mm <= bounds.3
}

fn layer_visible(view: &View, layer: LayerId) -> bool {
    if view.layers.is_empty() {
        return true;
    }
    view.layers
        .iter()
        .any(|(sl, rgba)| *sl == SceneLayer::Board(layer) && rgba[3] > 0.0)
}
