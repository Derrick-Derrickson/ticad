//! DRC violation marker overlay builder and selection helpers (T2.527, REQ_RUL_153, ARCH_DRC_008, ARCH_REND_004).

use std::borrow::Cow;
use std::f64::consts::PI;

use ticad_core::Snapshot;
use ticad_drc::{Severity, Violation, ViolationKey, ViolationState};
use ticad_engine::markers::{any_from_snapshot as markers_any_from_snapshot, Marker};
use ticad_geom::prim::Prim;
use ticad_model::{to_mm, Board, Point, Rect};
use ticad_render::overlay::{
    GlyphKind, LabelAnchor, OverlayColor, OverlayList, OverlayToken, StrokePattern,
};
use ticad_render::View;

use crate::measure_objects::{measure_selected_distance, resolve_object};
use crate::selection::Selection;
use crate::state::EditorState;
use crate::units::DisplayUnits;

/// Prefix used to distinguish selected DRC markers from board object UUIDs in [`Selection`].
pub const MARKER_ID_PREFIX: &str = "marker:";

/// Default primitive cap for the violation marker overlay (matches UI provider budget).
pub const DEFAULT_MARKER_BUDGET: usize = 4096;

/// Constant on-screen glyph size in logical pixels (UIG-046: 12 to 16 px).
pub const MARKER_GLYPH_SIZE_PX: f32 = 14.0;

/// Selection identifier stored in [`Selection`] for a violation marker.
pub fn marker_selection_id(key: &ViolationKey) -> String {
    format!("{MARKER_ID_PREFIX}{key}")
}

/// Returns `true` when `id` names a violation marker in [`Selection`].
pub fn is_marker_selection_id(id: &str) -> bool {
    id.starts_with(MARKER_ID_PREFIX)
}

/// Extracts the serialized [`ViolationKey`] from a marker selection ID, if it has [`MARKER_ID_PREFIX`].
pub fn parse_marker_selection_id(id: &str) -> Option<&str> {
    id.strip_prefix(MARKER_ID_PREFIX)
}

/// Returns `true` when the marker identified by `key` is currently selected.
pub fn is_marker_selected(selection: &Selection, key: &ViolationKey) -> bool {
    let target = marker_selection_id(key);
    selection.contains(&target)
}

/// Select the violation marker `key` in `editor.selection`, replacing any prior selection.
pub fn select_marker(editor: &mut EditorState, key: &ViolationKey) -> bool {
    editor.selection.replace([marker_selection_id(key)])
}

/// Pick the closest violation marker within `tolerance_px` screen pixels of `point_mm`.
pub fn pick_marker_at(
    snapshot: &Snapshot,
    view: &View,
    point_mm: (f64, f64),
    tolerance_px: f64,
) -> Option<ViolationKey> {
    let markers = collect_markers(snapshot);
    if markers.is_empty() {
        return None;
    }
    let (px, py) = view.mm_to_px(point_mm.0, point_mm.1);
    let max_d2 = tolerance_px.max(0.0).powi(2);
    let mut best: Option<(f64, ViolationKey)> = None;
    for m in markers.iter() {
        let (mx, my) = view.mm_to_px(to_mm(m.pos.x), to_mm(m.pos.y));
        let d2 = (mx - px).powi(2) + (my - py).powi(2);
        if d2 <= max_d2 && best.as_ref().is_none_or(|(bd2, _)| d2 < *bd2) {
            best = Some((d2, m.key.clone()));
        }
    }
    best.map(|(_, k)| k)
}

/// Pick and select the closest violation marker within `tolerance_px` screen pixels of `point_mm`.
pub fn select_marker_at(
    editor: &mut EditorState,
    snapshot: &Snapshot,
    view: &View,
    point_mm: (f64, f64),
    tolerance_px: f64,
) -> Option<ViolationKey> {
    let key = pick_marker_at(snapshot, view, point_mm, tolerance_px)?;
    select_marker(editor, &key);
    Some(key)
}

/// Map `(Severity, ViolationState)` to a distinct constant-size glyph shape (UIG-045, UIG-133)
/// and overlay colour token (UIG-027).
pub fn marker_glyph_and_token(severity: Severity, state: ViolationState) -> (GlyphKind, OverlayToken) {
    if state == ViolationState::Waived {
        return (GlyphKind::Circle, OverlayToken::Info);
    }
    match severity {
        Severity::Error => (GlyphKind::Diamond, OverlayToken::Error),
        Severity::Warning => (GlyphKind::Triangle, OverlayToken::Warning),
        Severity::Ignore => (GlyphKind::Circle, OverlayToken::Info),
    }
}

/// Append DRC violation marker primitives for `snapshot` and `editor` into `out` using [`DEFAULT_MARKER_BUDGET`].
pub fn build_marker_overlay(
    snapshot: &Snapshot,
    editor: &EditorState,
    view: &View,
    out: &mut OverlayList,
) {
    build_marker_overlay_with_budget(snapshot, editor, view, DEFAULT_MARKER_BUDGET, out);
}

/// Append DRC violation marker primitives into `out`, capping emitted primitives at `budget`.
pub fn build_marker_overlay_with_budget(
    snapshot: &Snapshot,
    editor: &EditorState,
    view: &View,
    budget: usize,
    out: &mut OverlayList,
) {
    build_marker_overlay_with_budget_and_scale(snapshot, editor, view, budget, 1.0, out);
}

/// Append DRC violation marker primitives into `out`, capping emitted primitives at `budget`
/// and scaling screen-space label offsets by `ui_scale`.
pub fn build_marker_overlay_with_budget_and_scale(
    snapshot: &Snapshot,
    editor: &EditorState,
    view: &View,
    budget: usize,
    ui_scale: f32,
    out: &mut OverlayList,
) {
    if budget == 0 {
        return;
    }
    let markers = collect_markers(snapshot);
    if markers.is_empty() {
        return;
    }

    let start_len = out.len();
    let max_len = start_len.saturating_add(budget);
    let mm_per_px = view.mm_per_px().abs();
    let margin_mm = f64::from(MARKER_GLYPH_SIZE_PX) * mm_per_px;
    let half_w = view.size_mm.0.abs() * 0.5 + margin_mm;
    let half_h = view.size_mm.1.abs() * 0.5 + margin_mm;

    // 1. Always emit selected markers first (glyph, selection ring, object outlines, dimension line).
    let units = editor.display_units();
    for m in markers.iter() {
        if out.len() >= max_len {
            break;
        }
        if is_marker_selected(&editor.selection, &m.key) {
            emit_selected_marker(&snapshot.board, m, view, mm_per_px, units, ui_scale, out);
        }
    }
    if out.len() > max_len {
        out.truncate(max_len);
        return;
    }

    // 2. Emit unselected markers inside the viewport up to the remaining budget.
    let in_view = |m: &Marker| -> bool {
        let x = to_mm(m.pos.x);
        let y = to_mm(m.pos.y);
        (x - view.center_mm.0).abs() <= half_w && (y - view.center_mm.1).abs() <= half_h
    };

    let remaining = max_len - out.len();
    if markers.len() <= remaining {
        for m in markers.iter() {
            if !is_marker_selected(&editor.selection, &m.key) && in_view(m) {
                emit_glyph(m, out);
            }
        }
        return;
    }

    // When markers exceed the remaining budget, prioritize Error > Warning > Waived/Ignore.
    for tier in 0..3 {
        for m in markers.iter() {
            if out.len() >= max_len {
                return;
            }
            if is_marker_selected(&editor.selection, &m.key) || !in_view(m) {
                continue;
            }
            let m_tier = match (m.state, m.severity) {
                (ViolationState::Open, Severity::Error) => 0,
                (ViolationState::Open, Severity::Warning) => 1,
                _ => 2,
            };
            if m_tier == tier {
                emit_glyph(m, out);
            }
        }
    }
}

fn emit_glyph(m: &Marker, out: &mut OverlayList) {
    let (kind, token) = marker_glyph_and_token(m.severity, m.state);
    out.glyph_marker_with_halo(
        (to_mm(m.pos.x), to_mm(m.pos.y)),
        kind,
        token.into(),
        MARKER_GLYPH_SIZE_PX,
        None,
    );
}

fn emit_selected_marker(
    board: &Board,
    m: &Marker,
    view: &View,
    mm_per_px: f64,
    units: DisplayUnits,
    ui_scale: f32,
    out: &mut OverlayList,
) {
    emit_glyph(m, out);
    let pos_mm = (to_mm(m.pos.x), to_mm(m.pos.y));
    let ring_r_mm = (f64::from(MARKER_GLYPH_SIZE_PX) * 0.65) * mm_per_px;
    if ring_r_mm > 0.0 {
        out.circle(
            pos_mm,
            ring_r_mm,
            Some(OverlayToken::Selection.into()),
            None,
            1.5,
            StrokePattern::Solid,
        );
    }

    // Outlines of the offending objects.
    let mut outlined_any = false;
    for uuid in &m.key.item_uuids {
        if let Some(shape) = resolve_object(board, uuid) {
            for (_, prim) in &shape.prims {
                emit_prim_outline(prim, OverlayToken::Selection.into(), out);
                outlined_any = true;
            }
        }
    }
    if !outlined_any {
        for r in &m.boxes {
            if !r.is_empty() {
                out.rect(
                    (to_mm(r.min.x), to_mm(r.min.y)),
                    (to_mm(r.max.x), to_mm(r.max.y)),
                    Some(OverlayToken::Selection.into()),
                    None,
                    1.5,
                    StrokePattern::Solid,
                );
            }
        }
    }

    // Dimension line between the closest points and measured value label.
    if let Some((a, b, measured_nm)) = closest_offending_points(board, m) {
        let a_mm = (to_mm(a.x), to_mm(a.y));
        let b_mm = (to_mm(b.x), to_mm(b.y));
        out.line(
            a_mm,
            b_mm,
            OverlayToken::Selection.into(),
            1.5,
            StrokePattern::Dashed {
                dash_px: 4.0,
                gap_px: 3.0,
            },
        );
        let mid_mm = ((a_mm.0 + b_mm.0) * 0.5, (a_mm.1 + b_mm.1) * 0.5);
        let label = format_measured_value(m.kind, m.actual.or(Some(measured_nm)), units);
        if let Some(text) = label {
            emit_marker_label(mid_mm, pos_mm, view, ui_scale, text, out);
        }
    } else if let Some(text) = format_measured_value(m.kind, m.actual, units) {
        emit_marker_label(pos_mm, pos_mm, view, ui_scale, text, out);
    }
}

fn emit_marker_label(
    at_mm: (f64, f64),
    glyph_mm: (f64, f64),
    view: &View,
    ui_scale: f32,
    text: String,
    out: &mut OverlayList,
) {
    let scale = f64::from(ui_scale.max(0.5));
    let (ax, ay) = view.mm_to_px(at_mm.0, at_mm.1);
    let (gx, gy) = view.mm_to_px(glyph_mm.0, glyph_mm.1);
    let clear_r = (f64::from(MARKER_GLYPH_SIZE_PX) * 0.65 + 2.0) * scale;
    let gx0 = gx - clear_r;
    let gx1 = gx + clear_r;
    let gy0 = gy - clear_r;
    let gy1 = gy + clear_r;

    let font_h = 12.0 * scale;
    let w = (text.chars().count().max(1) as f64) * font_h * 0.62;
    let h = font_h * 1.25;
    let step = (12.0 * scale).round() as i64;

    let candidates = [
        ((step, -step), LabelAnchor::BottomLeft),
        ((step, step), LabelAnchor::TopLeft),
        ((-step, -step), LabelAnchor::BottomRight),
        ((-step, step), LabelAnchor::TopRight),
    ];

    let mut chosen = candidates[0];
    let mut found = false;
    for &(offset, anchor) in &candidates {
        let px = ax + offset.0 as f64;
        let py = ay + offset.1 as f64;
        let (lx0, lx1) = match anchor {
            LabelAnchor::TopLeft | LabelAnchor::BottomLeft => (px, px + w),
            LabelAnchor::TopRight | LabelAnchor::BottomRight => (px - w, px),
        };
        let (ly0, ly1) = match anchor {
            LabelAnchor::TopLeft | LabelAnchor::TopRight => (py, py + h),
            LabelAnchor::BottomLeft | LabelAnchor::BottomRight => (py - h, py),
        };
        if !(lx0 < gx1 && lx1 > gx0 && ly0 < gy1 && ly1 > gy0) {
            chosen = (offset, anchor);
            found = true;
            break;
        }
    }
    if !found {
        let pad = (2.0 * scale).ceil() as i64;
        let dx = (gx1 - ax).ceil() as i64 + pad;
        let dy = (gy0 - ay).floor() as i64 - pad;
        chosen = ((dx, dy), LabelAnchor::BottomLeft);
    }

    out.text_label_anchored(
        at_mm,
        chosen.0,
        text,
        OverlayToken::Selection.into(),
        Some(OverlayColor::Rgba([0, 0, 0, 180])),
        1,
        chosen.1,
    );
}

fn closest_offending_points(board: &Board, m: &Marker) -> Option<(Point, Point, i64)> {
    if m.key.item_uuids.len() >= 2 {
        let mut best: Option<(Point, Point, f64)> = None;
        for i in 0..m.key.item_uuids.len() {
            for j in (i + 1)..m.key.item_uuids.len() {
                if let Ok(d) =
                    measure_selected_distance(board, &m.key.item_uuids[i], &m.key.item_uuids[j])
                    && best
                        .as_ref()
                        .is_none_or(|(_, _, bg)| d.edge_to_edge_nm < *bg)
                {
                    best = Some((d.closest_a, d.closest_b, d.edge_to_edge_nm));
                }
            }
        }
        if let Some((a, b, g)) = best {
            return Some((a, b, g.round() as i64));
        }
    }
    if m.boxes.len() >= 2 {
        let (a, b, d) = closest_rect_points(&m.boxes[0], &m.boxes[1]);
        return Some((a, b, d));
    }
    None
}

fn closest_rect_points(r1: &Rect, r2: &Rect) -> (Point, Point, i64) {
    let clamp_pt = |r: &Rect, x: i64, y: i64| -> Point {
        Point::new(x.clamp(r.min.x, r.max.x), y.clamp(r.min.y, r.max.y))
    };
    let cx = r2.min.x.clamp(r1.min.x, r1.max.x);
    let cy = r2.min.y.clamp(r1.min.y, r1.max.y);
    let a = clamp_pt(r1, cx, cy);
    let b = clamp_pt(r2, a.x, a.y);
    let a = clamp_pt(r1, b.x, b.y);
    let d = ((b.x - a.x) as f64).hypot((b.y - a.y) as f64).round() as i64;
    (a, b, d)
}

fn format_measured_value(kind: &str, actual: Option<i64>, units: DisplayUnits) -> Option<String> {
    let v = actual?;
    if kind == "starved_thermal" {
        return Some(format!("{v} spokes"));
    }
    Some(units.format_readout(v))
}

fn emit_prim_outline(prim: &Prim, color: OverlayColor, out: &mut OverlayList) {
    match prim {
        Prim::Cap { a, b, r } => {
            let r_mm = *r / 1_000_000.0;
            let dx = b.x - a.x;
            let dy = b.y - a.y;
            let len = dx.hypot(dy);
            if len < 1e-3 {
                if r_mm > 0.0 {
                    out.circle(
                        (a.x / 1_000_000.0, a.y / 1_000_000.0),
                        r_mm,
                        Some(color),
                        None,
                        1.5,
                        StrokePattern::Solid,
                    );
                }
                return;
            }
            let theta = dy.atan2(dx);
            let mut pts = Vec::with_capacity(18);
            for i in 0..=8 {
                let ang = theta + PI * 0.5 + PI * (i as f64 / 8.0);
                pts.push((
                    (a.x + r * ang.cos()) / 1_000_000.0,
                    (a.y + r * ang.sin()) / 1_000_000.0,
                ));
            }
            for i in 0..=8 {
                let ang = theta - PI * 0.5 + PI * (i as f64 / 8.0);
                pts.push((
                    (b.x + r * ang.cos()) / 1_000_000.0,
                    (b.y + r * ang.sin()) / 1_000_000.0,
                ));
            }
            out.polyline(pts, true, color, 1.5, StrokePattern::Solid);
        }
        Prim::Poly { pts } => {
            if pts.len() >= 2 {
                let pts_mm = pts
                    .iter()
                    .map(|p| (p.x / 1_000_000.0, p.y / 1_000_000.0))
                    .collect();
                out.polyline(pts_mm, true, color, 1.5, StrokePattern::Solid);
            }
        }
        Prim::Arc {
            c,
            rad,
            a0,
            sweep,
            w,
        } => {
            let steps = 16;
            let mut pts = Vec::with_capacity(steps * 2 + 2);
            for i in 0..=steps {
                let ang = a0 + sweep * (i as f64 / steps as f64);
                let r_out = rad + w;
                pts.push((
                    (c.x + r_out * ang.cos()) / 1_000_000.0,
                    (c.y + r_out * ang.sin()) / 1_000_000.0,
                ));
            }
            let r_in = (rad - w).max(0.0);
            for i in (0..=steps).rev() {
                let ang = a0 + sweep * (i as f64 / steps as f64);
                pts.push((
                    (c.x + r_in * ang.cos()) / 1_000_000.0,
                    (c.y + r_in * ang.sin()) / 1_000_000.0,
                ));
            }
            out.polyline(pts, true, color, 1.5, StrokePattern::Solid);
        }
    }
}

/// Collect all violation markers from the snapshot's [`MarkerStore`] or fallback DRC violations.
pub fn collect_markers(snapshot: &Snapshot) -> Cow<'_, [Marker]> {
    if let Some(store) = markers_any_from_snapshot(snapshot) {
        return Cow::Owned(store.iter().cloned().collect());
    }
    if let Some(violations) = snapshot.violations() {
        let converted = violations.iter().map(marker_from_violation).collect();
        return Cow::Owned(converted);
    }
    Cow::Borrowed(&[])
}

fn marker_from_violation(v: &Violation) -> Marker {
    Marker {
        key: v.key(),
        kind: v.kind,
        rule: v.rule.clone(),
        pos: v.pos,
        layer: v.layer,
        required: v.required,
        actual: v.actual,
        severity: v.severity,
        state: v.state,
        items: v.item_uuids.clone(),
        boxes: vec![Rect::from_points(v.pos, v.pos)],
    }
}
