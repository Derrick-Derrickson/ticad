//! Locked-item and not-fitted component canvas overlay provider (ARCH_REND_004, REQ_UI_019,
//! REQ_BRD_109, REQ_BRD_196).
//!
//! Marks locked items with a lock glyph and a distinct dashed outline pattern, and components not
//! fitted in the active variant with a hatched cross and reduced-intensity veil (UIG-045, UIG-133:
//! distinguished by shape and stroke pattern, not colour alone). Items outside the viewport or
//! smaller than [`MIN_MARK_SIZE_PX`] on screen are suppressed, and emission is capped at
//! `max_marks` to stay within the per-frame overlay budget.

use super::{DEFAULT_GLYPH_SIZE_PX, OverlayProvider, push_constant_glyph};
use ticad_core::Snapshot;
use ticad_edit::state::EditorState;
use ticad_model::board::TrackGeom;
use ticad_model::geom::{graphic_bbox, pad_bbox, track_bbox};
use ticad_model::{Footprint, LayerId, LayerSet, Rect, to_mm};
use ticad_render::View;
use ticad_render::overlay::{GlyphKind, OverlayColor, OverlayList, OverlayToken, StrokePattern};
use ticad_render::scene::SceneLayer;

/// Default per-frame cap on emitted state-mark items so large boards stay within budget.
pub const DEFAULT_MAX_MARKS: usize = 1024;

/// Minimum largest on-screen dimension (in pixels) for an item to receive a state mark.
pub const MIN_MARK_SIZE_PX: f64 = 8.0;

const LOCK_OUTLINE_PATTERN: StrokePattern = StrokePattern::Dashed {
    dash_px: 5.0,
    gap_px: 3.0,
};
const NOT_FITTED_CROSS_PATTERN: StrokePattern = StrokePattern::Dashed {
    dash_px: 5.0,
    gap_px: 3.0,
};
const NOT_FITTED_BORDER_PATTERN: StrokePattern = StrokePattern::Dotted { step_px: 4.0 };
const NOT_FITTED_DIM_FILL: [u8; 4] = [32, 34, 38, 128];

#[derive(Clone, PartialEq)]
struct StateMarksWorkerKey {
    rev: u64,
    board_ptr: usize,
    max_marks: usize,
    center_mm: (u64, u64),
    size_mm: (u64, u64),
    px: (u32, u32),
    layers: Vec<SceneLayer>,
}

/// Overlay provider emitting lock marks and active-variant not-fitted component marks.
#[derive(Clone)]
pub struct StateMarksProvider {
    max_marks: usize,
    worker: std::sync::Arc<crate::overlays::OverlayWorker<StateMarksWorkerKey>>,
}

impl std::fmt::Debug for StateMarksProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StateMarksProvider")
            .field("max_marks", &self.max_marks)
            .finish()
    }
}

impl Default for StateMarksProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl StateMarksProvider {
    /// Create a provider with [`DEFAULT_MAX_MARKS`].
    pub fn new() -> Self {
        Self {
            max_marks: DEFAULT_MAX_MARKS,
            worker: std::sync::Arc::new(crate::overlays::OverlayWorker::new()),
        }
    }

    /// Override the per-frame item cap.
    pub fn with_max_marks(mut self, max_marks: usize) -> Self {
        self.max_marks = max_marks;
        self
    }
}

impl OverlayProvider for StateMarksProvider {
    fn set_wake(&self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        self.worker.set_wake(wake);
    }

    fn is_pending(&self) -> bool {
        self.worker.is_pending()
    }

    fn build(
        &self,
        snapshot: &Snapshot,
        _editor: &EditorState,
        view: &View,
        out: &mut OverlayList,
    ) {
        let Some(bounds) = view_bounds_mm(view) else {
            return;
        };
        let mm_per_px = view.mm_per_px().abs();
        if !mm_per_px.is_finite() || mm_per_px <= 0.0 {
            return;
        }

        let board = &snapshot.board;
        let total_items = board.footprints.len()
            + board.tracks.len()
            + board.vias.len()
            + board.zones.len()
            + board.graphics.len();

        if total_items <= 1024 {
            emit_state_marks_sync(board, view, bounds, mm_per_px, self.max_marks, out, true);
            return;
        }

        let key = StateMarksWorkerKey {
            rev: snapshot.rev,
            board_ptr: std::sync::Arc::as_ptr(board) as usize,
            max_marks: self.max_marks,
            center_mm: (view.center_mm.0.to_bits(), view.center_mm.1.to_bits()),
            size_mm: (view.size_mm.0.to_bits(), view.size_mm.1.to_bits()),
            px: view.px,
            layers: view.layers.iter().map(|(l, _)| *l).collect(),
        };
        let board_arc = std::sync::Arc::clone(board);
        let view_clone = view.clone();
        let max_marks = self.max_marks;
        if let Some(cached) = self.worker.get_or_request(key, move || {
            let mut list = OverlayList::new();
            emit_state_marks_sync(
                &board_arc,
                &view_clone,
                bounds,
                mm_per_px,
                max_marks,
                &mut list,
                false,
            );
            list
        }) {
            out.primitives.extend(cached.primitives);
        }
    }
}

fn emit_state_marks_sync(
    board: &ticad_model::Board,
    view: &View,
    bounds: (f64, f64, f64, f64),
    mm_per_px: f64,
    max_marks: usize,
    out: &mut OverlayList,
    record_ui_visits: bool,
) {
    let active_variant = board.active_variant();
    let copper = board.copper_stack();
    let lock_color: OverlayColor = OverlayToken::Warning.into();
    let nf_stroke: OverlayColor = OverlayToken::Error.into();
    let nf_fill: OverlayColor = NOT_FITTED_DIM_FILL.into();

    let mut marked = 0usize;

    for fp in board.footprints.iter() {
        if marked >= max_marks {
            return;
        }
        if record_ui_visits {
            crate::latency::record_ui_item_visit(1);
        }
            let fitted = active_variant
                .and_then(|v| v.overlay.get(&fp.uuid))
                .and_then(|o| o.fitted)
                .unwrap_or(!fp.has_attr("dnp"));
            let locked = fp.locked || board.locks.contains(&fp.uuid);
            if fitted && !locked {
                continue;
            }
            if !footprint_visible(view, fp) {
                continue;
            }
            let bbox = footprint_bbox_mm(fp);
            if !in_view_and_large_enough(bbox, bounds, mm_per_px) {
                continue;
            }

            if !fitted {
                let min_mm = (bbox.0, bbox.1);
                let max_mm = (bbox.2, bbox.3);
                out.rect(
                    min_mm,
                    max_mm,
                    Some(nf_stroke),
                    Some(nf_fill),
                    1.2,
                    NOT_FITTED_BORDER_PATTERN,
                );
                out.line(
                    (bbox.0, bbox.1),
                    (bbox.2, bbox.3),
                    nf_stroke,
                    1.5,
                    NOT_FITTED_CROSS_PATTERN,
                );
                out.line(
                    (bbox.0, bbox.3),
                    (bbox.2, bbox.1),
                    nf_stroke,
                    1.5,
                    NOT_FITTED_CROSS_PATTERN,
                );
            }

            if locked {
                out.rect(
                    (bbox.0, bbox.1),
                    (bbox.2, bbox.3),
                    Some(lock_color),
                    None,
                    1.5,
                    LOCK_OUTLINE_PATTERN,
                );
                let center = ((bbox.0 + bbox.2) * 0.5, (bbox.1 + bbox.3) * 0.5);
                push_constant_glyph(
                    out,
                    center,
                    GlyphKind::Lock,
                    lock_color,
                    DEFAULT_GLYPH_SIZE_PX,
                    None,
                );
            }

            marked += 1;
        }

        for trk in board.tracks.iter() {
            if marked >= max_marks {
                return;
            }
            if record_ui_visits {
                crate::latency::record_ui_item_visit(1);
            }
            if !(trk.locked || board.locks.contains(&trk.uuid)) || !layer_visible(view, trk.layer) {
                continue;
            }
            let bbox = rect_to_mm_tuple(track_bbox(trk));
            if !in_view_and_large_enough(bbox, bounds, mm_per_px) {
                continue;
            }
            match trk.geom {
                TrackGeom::Segment { a, b } => {
                    let a_mm = (to_mm(a.x), to_mm(a.y));
                    let b_mm = (to_mm(b.x), to_mm(b.y));
                    out.line(a_mm, b_mm, lock_color, 1.5, LOCK_OUTLINE_PATTERN);
                    let mid = ((a_mm.0 + b_mm.0) * 0.5, (a_mm.1 + b_mm.1) * 0.5);
                    push_constant_glyph(
                        out,
                        mid,
                        GlyphKind::Lock,
                        lock_color,
                        DEFAULT_GLYPH_SIZE_PX,
                        None,
                    );
                }
                TrackGeom::Arc { mid, .. } => {
                    out.rect(
                        (bbox.0, bbox.1),
                        (bbox.2, bbox.3),
                        Some(lock_color),
                        None,
                        1.5,
                        LOCK_OUTLINE_PATTERN,
                    );
                    push_constant_glyph(
                        out,
                        (to_mm(mid.x), to_mm(mid.y)),
                        GlyphKind::Lock,
                        lock_color,
                        DEFAULT_GLYPH_SIZE_PX,
                        None,
                    );
                }
            }
            marked += 1;
        }

        for via in board.vias.iter() {
            if marked >= max_marks {
                return;
            }
            if record_ui_visits {
                crate::latency::record_ui_item_visit(1);
            }
            if !(via.locked || board.locks.contains(&via.uuid))
                || !via_visible(view, &copper, via.layers)
            {
                continue;
            }
            let r_mm = (to_mm(via.size) * 0.5).max(0.05);
            let c_mm = (to_mm(via.pos.x), to_mm(via.pos.y));
            let bbox = (c_mm.0 - r_mm, c_mm.1 - r_mm, c_mm.0 + r_mm, c_mm.1 + r_mm);
            if !in_view_and_large_enough(bbox, bounds, mm_per_px) {
                continue;
            }
            out.circle(
                c_mm,
                r_mm,
                Some(lock_color),
                None,
                1.5,
                LOCK_OUTLINE_PATTERN,
            );
            push_constant_glyph(
                out,
                c_mm,
                GlyphKind::Lock,
                lock_color,
                DEFAULT_GLYPH_SIZE_PX,
                None,
            );
            marked += 1;
        }

        for zone in board.zones.iter() {
            if marked >= max_marks {
                return;
            }
            if record_ui_visits {
                crate::latency::record_ui_item_visit(1);
            }
            let Some(outer) = zone.outline.first() else {
                continue;
            };
            if !board.locks.contains(&zone.uuid)
                || outer.is_empty()
                || !any_zone_layer_visible(view, zone.layers)
            {
                continue;
            }
            let mut r = Rect::EMPTY;
            let mut pts_mm = Vec::with_capacity(outer.len());
            for pt in outer {
                r.add_point(*pt);
                pts_mm.push((to_mm(pt.x), to_mm(pt.y)));
            }
            let bbox = rect_to_mm_tuple(r);
            if !in_view_and_large_enough(bbox, bounds, mm_per_px) {
                continue;
            }
            out.polyline(pts_mm, true, lock_color, 1.5, LOCK_OUTLINE_PATTERN);
            let center = ((bbox.0 + bbox.2) * 0.5, (bbox.1 + bbox.3) * 0.5);
            push_constant_glyph(
                out,
                center,
                GlyphKind::Lock,
                lock_color,
                DEFAULT_GLYPH_SIZE_PX,
                None,
            );
            marked += 1;
        }

        for g in board.graphics.iter() {
            if marked >= max_marks {
                return;
            }
            if record_ui_visits {
                crate::latency::record_ui_item_visit(1);
            }
            if !board.locks.contains(&g.uuid) || !layer_visible(view, g.layer) {
                continue;
            }
            let bbox = rect_to_mm_tuple(graphic_bbox(g));
            if !in_view_and_large_enough(bbox, bounds, mm_per_px) {
                continue;
            }
            out.rect(
                (bbox.0, bbox.1),
                (bbox.2, bbox.3),
                Some(lock_color),
                None,
                1.5,
                LOCK_OUTLINE_PATTERN,
            );
            let center = ((bbox.0 + bbox.2) * 0.5, (bbox.1 + bbox.3) * 0.5);
            push_constant_glyph(
                out,
                center,
                GlyphKind::Lock,
                lock_color,
                DEFAULT_GLYPH_SIZE_PX,
                None,
            );
            marked += 1;
        }
    }


fn view_bounds_mm(view: &View) -> Option<(f64, f64, f64, f64)> {
    if !view.size_mm.0.is_finite()
        || !view.size_mm.1.is_finite()
        || view.size_mm.0 <= 0.0
        || view.size_mm.1 <= 0.0
        || view.px.0 == 0
        || view.px.1 == 0
    {
        return None;
    }
    let hx = view.size_mm.0 * 0.5;
    let hy = view.size_mm.1 * 0.5;
    Some((
        view.center_mm.0 - hx,
        view.center_mm.1 - hy,
        view.center_mm.0 + hx,
        view.center_mm.1 + hy,
    ))
}

fn rect_to_mm_tuple(r: Rect) -> (f64, f64, f64, f64) {
    (
        to_mm(r.min.x),
        to_mm(r.min.y),
        to_mm(r.max.x),
        to_mm(r.max.y),
    )
}

fn footprint_bbox_mm(fp: &Footprint) -> (f64, f64, f64, f64) {
    let mut r = fp
        .pads
        .iter()
        .fold(Rect::EMPTY, |acc, p| acc.union(&pad_bbox(p)));
    r = fp
        .graphics
        .iter()
        .fold(r, |acc, g| acc.union(&graphic_bbox(g)));
    if r.is_empty() {
        let cx = to_mm(fp.pos.x);
        let cy = to_mm(fp.pos.y);
        (cx - 0.5, cy - 0.5, cx + 0.5, cy + 0.5)
    } else {
        rect_to_mm_tuple(r)
    }
}

fn in_view_and_large_enough(
    bbox: (f64, f64, f64, f64),
    view_bounds: (f64, f64, f64, f64),
    mm_per_px: f64,
) -> bool {
    let intersects = bbox.2 >= view_bounds.0
        && bbox.0 <= view_bounds.2
        && bbox.3 >= view_bounds.1
        && bbox.1 <= view_bounds.3;
    if !intersects {
        return false;
    }
    let w_px = (bbox.2 - bbox.0).abs() / mm_per_px;
    let h_px = (bbox.3 - bbox.1).abs() / mm_per_px;
    w_px.max(h_px) >= MIN_MARK_SIZE_PX
}

fn layer_visible(view: &View, layer: LayerId) -> bool {
    if view.layers.is_empty() {
        return true;
    }
    view.layers
        .iter()
        .any(|(sl, rgba)| *sl == SceneLayer::Board(layer) && rgba[3] > 0.0)
}

fn footprint_visible(view: &View, fp: &Footprint) -> bool {
    if view.layers.is_empty() {
        return true;
    }
    if fp.layer.is_front() {
        return view.layers.iter().any(|(sl, rgba)| match sl {
            SceneLayer::Board(id) => rgba[3] > 0.0 && id.is_front(),
            _ => false,
        });
    }
    if fp.layer.is_back() {
        return view.layers.iter().any(|(sl, rgba)| match sl {
            SceneLayer::Board(id) => rgba[3] > 0.0 && id.is_back(),
            _ => false,
        });
    }
    layer_visible(view, fp.layer)
}

fn via_visible(view: &View, copper: &[LayerId], layers: (LayerId, LayerId)) -> bool {
    if view.layers.is_empty() {
        return true;
    }
    let (top, bot) = layers;
    if let (Some(ti), Some(bi)) = (
        copper.iter().position(|l| *l == top),
        copper.iter().position(|l| *l == bot),
    ) {
        let (lo, hi) = (ti.min(bi), ti.max(bi));
        return copper[lo..=hi].iter().any(|l| layer_visible(view, *l));
    }
    layer_visible(view, top) || layer_visible(view, bot)
}

fn any_zone_layer_visible(view: &View, layers: LayerSet) -> bool {
    if view.layers.is_empty() {
        return true;
    }
    view.layers.iter().any(|(sl, rgba)| match sl {
        SceneLayer::Board(id) | SceneLayer::ZoneFill(id) => rgba[3] > 0.0 && layers.contains(*id),
        _ => false,
    })
}
