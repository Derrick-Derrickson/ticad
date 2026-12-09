//! Ratsnest canvas overlay provider (ARCH_REND_004, REQ_UI_095, REQ_UI_096, REQ_RTE_162,
//! REQ_RTE_164).
//!
//! Reads precomputed connectivity edges from `Snapshot::connectivity()` (never computes
//! connectivity on the UI thread), filters by global, per-net, and per-net-class visibility,
//! culls to the visible viewport, caps emitted lines per frame, and draws straight or curved
//! lines at the user-configured pixel thickness.

use super::OverlayProvider;
use std::collections::HashMap;
use ticad_core::Snapshot;
use ticad_edit::ratsnest_view::RatsnestLineMode;
use ticad_edit::state::EditorState;
use ticad_model::{NetId, to_mm};
use ticad_render::overlay::{OverlayColor, OverlayList, OverlayToken, StrokePattern};
use ticad_render::{ObjectClass, View};

/// Default per-frame cap on emitted ratsnest lines so large boards stay within the 5 ms budget.
pub const DEFAULT_MAX_RATSNEST_LINES: usize = 2048;

/// Number of polyline segments used to approximate a curved ratsnest arc.
const CURVE_SEGMENTS: usize = 12;

/// Sagitta-to-chord ratio for curved ratsnest lines.
const CURVE_SAGITTA_RATIO: f64 = 0.14;

/// Maximum sagitta in millimetres so very long airwires stay tidy.
const MAX_CURVE_SAGITTA_MM: f64 = 6.0;

/// Overlay provider that draws snapshot ratsnest edges.
#[derive(Clone, Debug)]
pub struct RatsnestProvider {
    max_lines: usize,
}

impl Default for RatsnestProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl RatsnestProvider {
    /// Create a provider with [`DEFAULT_MAX_RATSNEST_LINES`].
    pub fn new() -> Self {
        Self {
            max_lines: DEFAULT_MAX_RATSNEST_LINES,
        }
    }

    /// Override the per-frame emitted line cap.
    pub fn with_max_lines(mut self, max_lines: usize) -> Self {
        self.max_lines = max_lines;
        self
    }
}

impl OverlayProvider for RatsnestProvider {
    fn build(&self, snapshot: &Snapshot, editor: &EditorState, view: &View, out: &mut OverlayList) {
        if !view.classes.is_visible(ObjectClass::Ratsnest)
            || view.classes.opacity(ObjectClass::Ratsnest) <= 0.0
        {
            return;
        }
        let settings = editor.ratsnest().get();
        if !settings.visible {
            return;
        }
        let Some(conn) = snapshot.resolved_connectivity() else {
            return;
        };
        let Some(bounds) = view_bounds_mm(view) else {
            return;
        };

        let board = &snapshot.board;
        let netclasses = board.rules.netclasses();
        let color: OverlayColor = OverlayToken::Ratsnest.into();
        let thickness_px = settings.thickness_px;
        let mut net_vis_cache: HashMap<NetId, bool> = HashMap::new();
        let mut emitted = 0usize;

        for edge in &conn.ratsnest {
            if emitted >= self.max_lines {
                break;
            }
            let visible = *net_vis_cache.entry(edge.net).or_insert_with(|| {
                let net_name = board.net_name(edge.net);
                let class_indices = ticad_model::netclass::classes_of_net(board, edge.net);
                settings.is_net_visible(
                    net_name,
                    class_indices
                        .iter()
                        .filter_map(|&i| netclasses.get(i).map(|c| c.name.as_str())),
                )
            });
            if !visible {
                continue;
            }

            let a_mm = (to_mm(edge.a.x), to_mm(edge.a.y));
            let b_mm = (to_mm(edge.b.x), to_mm(edge.b.y));
            let pad = match settings.line_mode {
                RatsnestLineMode::Straight => 0.0,
                RatsnestLineMode::Curved => curve_sagitta(a_mm, b_mm),
            };
            if !segment_intersects_bounds(a_mm, b_mm, pad, bounds) {
                continue;
            }

            match settings.line_mode {
                RatsnestLineMode::Straight => {
                    out.line(a_mm, b_mm, color, thickness_px, StrokePattern::Solid);
                }
                RatsnestLineMode::Curved => {
                    let pts = curved_points(a_mm, b_mm);
                    if pts.len() == 2 {
                        out.line(pts[0], pts[1], color, thickness_px, StrokePattern::Solid);
                    } else {
                        out.polyline(pts, false, color, thickness_px, StrokePattern::Solid);
                    }
                }
            }
            emitted += 1;
        }
    }
}

fn view_bounds_mm(view: &View) -> Option<(f64, f64, f64, f64)> {
    let half_w = view.size_mm.0.abs() * 0.5;
    let half_h = view.size_mm.1.abs() * 0.5;
    if !half_w.is_finite()
        || !half_h.is_finite()
        || !view.center_mm.0.is_finite()
        || !view.center_mm.1.is_finite()
        || half_w <= 0.0
        || half_h <= 0.0
    {
        return None;
    }
    Some((
        view.center_mm.0 - half_w,
        view.center_mm.1 - half_h,
        view.center_mm.0 + half_w,
        view.center_mm.1 + half_h,
    ))
}

fn segment_intersects_bounds(
    a: (f64, f64),
    b: (f64, f64),
    pad: f64,
    bounds: (f64, f64, f64, f64),
) -> bool {
    let min_x = a.0.min(b.0) - pad;
    let max_x = a.0.max(b.0) + pad;
    let min_y = a.1.min(b.1) - pad;
    let max_y = a.1.max(b.1) + pad;
    max_x >= bounds.0 && min_x <= bounds.2 && max_y >= bounds.1 && min_y <= bounds.3
}

fn curve_sagitta(a: (f64, f64), b: (f64, f64)) -> f64 {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len = (dx * dx + dy * dy).sqrt();
    (len * CURVE_SAGITTA_RATIO).min(MAX_CURVE_SAGITTA_MM)
}

fn curved_points(a: (f64, f64), b: (f64, f64)) -> Vec<(f64, f64)> {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 1e-6 {
        return vec![a, b];
    }
    let sagitta = (len * CURVE_SAGITTA_RATIO).min(MAX_CURVE_SAGITTA_MM);
    // Deterministic perpendicular normal; quadratic Bezier peak is at 0.5 * control offset.
    let nx = -dy / len;
    let ny = dx / len;
    let cx = 0.5 * (a.0 + b.0) + nx * (sagitta * 2.0);
    let cy = 0.5 * (a.1 + b.1) + ny * (sagitta * 2.0);

    let mut pts = Vec::with_capacity(CURVE_SEGMENTS + 1);
    for i in 0..=CURVE_SEGMENTS {
        let t = i as f64 / CURVE_SEGMENTS as f64;
        let u = 1.0 - t;
        let x = u * u * a.0 + 2.0 * u * t * cx + t * t * b.0;
        let y = u * u * a.1 + 2.0 * u * t * cy + t * t * b.1;
        pts.push((x, y));
    }
    pts
}
