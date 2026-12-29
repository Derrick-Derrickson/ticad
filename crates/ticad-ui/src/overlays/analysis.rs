//! Analysis overlay (T3.114, ARCH_REND_004, ARCH_SIG_003, REQ_RUL_189, REQ_RUL_190,
//! REQ_RUL_199): the per-item values of the result picked with `view.analysis_overlay`, drawn as a
//! colour ramp of dashed stripes over the routes, with a legend giving the range and unit.
//!
//! Colour is never the only carrier: each table row's value is written on one of its items, and a
//! stale result has a different dash pattern and says so in the legend (UIG-045).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::{push_label_px_anchored, CursorReadoutHandle, OverlayProvider, OverlayRegistry, OverlayWorker};
use crate::tokens::{ANALYSIS_LEGEND_BG, ANALYSIS_LEGEND_FG, ANALYSIS_RAMP};
use crate::tr;
use ticad_core::Snapshot;
use ticad_edit::commands::analysis::{AnalysisHandle, StoredResult};
use ticad_edit::state::EditorState;
use ticad_geom::ItemRef;
use ticad_model::geom::arc_points;
use ticad_model::{to_mm, Board, LayerId, Nm, Point, TrackGeom};
use ticad_render::overlay::{LabelAnchor, OverlayColor, OverlayList, StrokePattern};
use ticad_render::scene::SceneLayer;
use ticad_render::View;
use ticad_signal::analysis::{Cell, Overlay};

/// Most items drawn; the legend says when more are in view.
pub const MAX_ITEMS: usize = 4096;
/// Most values written on the board.
const MAX_LABELS: usize = 200;
/// Room for [`MAX_ITEMS`] stripes (arcs take several), the labels and the legend.
const BUDGET: usize = 8192;
/// Results with more values than this are built off the UI thread (UIG-107).
const SYNC_VALUES: usize = 512;
const LEGEND_STEPS: usize = 10;
const FONT_PX: f64 = 10.0;

/// Register the provider on `registry`, under the tool previews, ratsnest and labels.
pub(crate) fn register(registry: &mut OverlayRegistry, handle: AnalysisHandle, readout: CursorReadoutHandle) {
    let provider = AnalysisOverlayProvider::new(handle).with_readout_handle(readout);
    registry.register_under("tool_preview", "analysis", BUDGET, Box::new(provider));
}

/// The ramp colour at `t`, 0 (lowest value) to 1 (highest).
pub fn ramp_colour(t: f64) -> [u8; 4] {
    let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.5 };
    let x = t * (ANALYSIS_RAMP.len() - 1) as f64;
    let i = (x as usize).min(ANALYSIS_RAMP.len() - 2);
    let f = x - i as f64;
    let (a, b) = (ANALYSIS_RAMP[i], ANALYSIS_RAMP[i + 1]);
    std::array::from_fn(|c| (f64::from(a[c]) + (f64::from(b[c]) - f64::from(a[c])) * f).round() as u8)
}

/// A value as the table, the board and the legend write it.
pub fn format_value(v: f64) -> String {
    if !v.is_finite() {
        return String::new();
    }
    if v != 0.0 && v.abs() < 0.001 {
        return format!("{v:.2e}");
    }
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".to_owned() } else { s.to_owned() }
}

/// An analysis ID as a heading: a shipped analysis is named in the locale, any other by its ID.
pub(crate) fn analysis_title(id: &str) -> String {
    match id {
        "decoupling" => tr!("analysis-title-decoupling", context: "Name of the decoupling placement analysis"),
        "quality" => tr!("analysis-title-quality", context: "Name of the route quality grading analysis"),
        _ => crate::widgets::fields::capitalise_first(&id.replace('_', " ")),
    }
}

#[derive(Clone, PartialEq)]
struct Key {
    serial: u64,
    rev: u64,
    center: (u64, u64),
    size: (u64, u64),
    px: (u32, u32),
    layers: Vec<SceneLayer>,
    scale: u32,
    locale: String,
}

/// Draws the overlay of the analysis the handle has switched on.
pub struct AnalysisOverlayProvider {
    handle: AnalysisHandle,
    readout: Option<CursorReadoutHandle>,
    worker: OverlayWorker<Key>,
}

impl AnalysisOverlayProvider {
    pub fn new(handle: AnalysisHandle) -> Self {
        Self { handle, readout: None, worker: OverlayWorker::new() }
    }

    /// Take the canvas scale (physical pixels per logical one) from `readout`.
    pub fn with_readout_handle(mut self, readout: CursorReadoutHandle) -> Self {
        self.readout = Some(readout);
        self
    }
}

impl OverlayProvider for AnalysisOverlayProvider {
    fn set_wake(&self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.worker.set_wake(wake);
    }

    fn is_pending(&self) -> bool {
        self.worker.is_pending()
    }

    fn build(&self, snapshot: &Snapshot, _editor: &EditorState, view: &View, out: &mut OverlayList) {
        let Some(id) = self.handle.overlay() else { return };
        let Some(stored) = self.handle.stored(&id) else { return };
        let Some(overlay) = &stored.result.overlay else { return };
        let mm_per_px = view.mm_per_px();
        if !mm_per_px.is_finite() || mm_per_px <= 0.0 {
            return;
        }
        let scale = self
            .readout
            .as_ref()
            .map_or(1.0, |h| h.get().canvas_scale)
            .max(crate::scale::MIN_SCALE_FACTOR);
        let stale = stored.result.revision != snapshot.rev;
        if overlay.values.len().max(stored.result.rows.len()) <= SYNC_VALUES {
            emit(&stored, stale, view, scale, out);
            return;
        }
        let key = Key {
            serial: stored.serial,
            rev: snapshot.rev,
            center: (view.center_mm.0.to_bits(), view.center_mm.1.to_bits()),
            size: (view.size_mm.0.to_bits(), view.size_mm.1.to_bits()),
            px: view.px,
            layers: view.layers.iter().map(|(l, _)| *l).collect(),
            scale: scale.to_bits(),
            locale: crate::i18n::locale(),
        };
        let view = view.clone();
        if let Some(cached) = self.worker.get_or_request(key, move || {
            let mut list = OverlayList::new();
            emit(&stored, stale, &view, scale, &mut list);
            list
        }) {
            out.primitives.extend(cached.primitives);
        }
    }
}

/// What an item looks like to the overlay.
enum Shape {
    Path { points: Vec<(f64, f64)>, width: f64 },
    Ring { center: (f64, f64), radius: f64 },
}

fn mm(p: Point) -> (f64, f64) {
    (to_mm(p.x), to_mm(p.y))
}

fn layer_visible(view: &View, layer: LayerId) -> bool {
    view.layers.is_empty()
        || view.layers.iter().any(|(l, rgba)| *l == SceneLayer::Board(layer) && rgba[3] > 0.0)
}

/// The shape of `item` on `board`; `None` for an item that is hidden or has no outline here.
fn shape(board: &Board, view: &View, item: ItemRef) -> Option<Shape> {
    match item {
        ItemRef::Track(i) => {
            let t = board.tracks.nth(i as usize)?;
            let points = match t.geom {
                TrackGeom::Segment { a, b } => vec![mm(a), mm(b)],
                TrackGeom::Arc { start, mid, end } => {
                    let error: Nm = 10_000;
                    arc_points(start, mid, end, error as f64).into_iter().map(mm).collect()
                }
            };
            layer_visible(view, t.layer).then(|| Shape::Path { points, width: to_mm(t.width) })
        }
        ItemRef::Via(i) => {
            let v = board.vias.nth(i as usize)?;
            Some(Shape::Ring { center: mm(v.pos), radius: to_mm(v.size) * 0.5 })
        }
        ItemRef::Pad { fp, pad } => {
            let p = board.footprints.nth(fp as usize)?.pads.get(pad as usize)?;
            Some(Shape::Ring { center: mm(p.pos), radius: to_mm(p.size.0.min(p.size.1)) * 0.5 })
        }
        ItemRef::Footprint(i) => {
            let f = board.footprints.nth(i as usize)?;
            Some(Shape::Ring { center: mm(f.pos), radius: 1.0 })
        }
        _ => None,
    }
}

fn in_view(view: &View, shape: &Shape) -> bool {
    let (x0, y0) = view.px_to_mm(0.0, 0.0);
    let (x1, y1) = view.px_to_mm(f64::from(view.px.0), f64::from(view.px.1));
    let overlaps = |min: (f64, f64), max: (f64, f64)| {
        max.0 >= x0 && min.0 <= x1 && max.1 >= y0 && min.1 <= y1
    };
    match shape {
        Shape::Path { points, width } => {
            let w = width * 0.5;
            let mut min = (f64::INFINITY, f64::INFINITY);
            let mut max = (f64::NEG_INFINITY, f64::NEG_INFINITY);
            for p in points {
                min = (min.0.min(p.0 - w), min.1.min(p.1 - w));
                max = (max.0.max(p.0 + w), max.1.max(p.1 + w));
            }
            overlaps(min, max)
        }
        Shape::Ring { center: c, radius: r } => overlaps((c.0 - r, c.1 - r), (c.0 + r, c.1 + r)),
    }
}

/// Length of a path and the point half way along it.
fn middle(points: &[(f64, f64)]) -> (f64, (f64, f64)) {
    let lengths: Vec<f64> = points.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).collect();
    let total: f64 = lengths.iter().sum();
    let mut left = total * 0.5;
    for (w, &len) in points.windows(2).zip(&lengths) {
        if left <= len && len > 0.0 {
            let f = left / len;
            return (total, (w[0].0 + (w[1].0 - w[0].0) * f, w[0].1 + (w[1].1 - w[0].1) * f));
        }
        left -= len;
    }
    (total, points.first().copied().unwrap_or_default())
}

/// The text of `value` as items of a result write it: the cell of the column named like the
/// overlay's unit (a grade letter) when there is one, else the number and unit.
struct ValueText<'a> {
    stored: &'a StoredResult,
    column: Option<usize>,
    unit: &'a str,
}

impl ValueText<'_> {
    fn new<'a>(stored: &'a StoredResult, overlay: &'a Overlay) -> ValueText<'a> {
        let column = stored.result.columns.iter().position(|c| c.name == overlay.unit);
        ValueText { stored, column, unit: &overlay.unit }
    }

    fn of(&self, row: Option<usize>, value: f64) -> String {
        if let (Some(row), Some(column)) = (row, self.column)
            && let Some(Cell::Text(text)) = self.stored.result.rows[row].cells.get(column)
        {
            return text.clone();
        }
        let number = format_value(value);
        if self.unit.is_empty() { number } else { format!("{number} {}", self.unit) }
    }

    /// The text of the legend's end at `value`.
    fn end(&self, overlay: &Overlay, value: f64) -> String {
        let row = self.column.and_then(|_| {
            let item = overlay.values.iter().find(|v| v.1 == value)?.0;
            self.stored.result.rows.iter().position(|r| r.items.contains(&item))
        });
        self.of(row, value)
    }
}

fn emit(stored: &StoredResult, stale: bool, view: &View, scale: f32, out: &mut OverlayList) {
    let Some(overlay) = &stored.result.overlay else { return };
    let mm_per_px = view.mm_per_px();
    let span = overlay.max - overlay.min;
    let pattern = if stale {
        StrokePattern::Dashed { dash_px: 4.0 * scale, gap_px: 6.0 * scale }
    } else {
        StrokePattern::Dashed { dash_px: 12.0 * scale, gap_px: 3.0 * scale }
    };

    let (mut shown, mut total) = (0usize, 0usize);
    let mut drawn: HashMap<ItemRef, f64> = HashMap::new();
    for &(item, value) in &overlay.values {
        if !value.is_finite() {
            continue;
        }
        let Some(shape) = shape(&stored.board, view, item).filter(|s| in_view(view, s)) else {
            continue;
        };
        total += 1;
        if shown >= MAX_ITEMS {
            continue;
        }
        shown += 1;
        drawn.insert(item, value);
        let t = if span > 0.0 { (value - overlay.min) / span } else { 0.5 };
        let colour = OverlayColor::Rgba(ramp_colour(t));
        match shape {
            Shape::Path { points, width } => {
                // Narrower than the track, so the layer colour stays visible at its edges.
                let width_px = (width * 0.6 / mm_per_px).max(f64::from(3.0 * scale)) as f32;
                for w in points.windows(2) {
                    out.line(w[0], w[1], colour, width_px, pattern);
                }
            }
            Shape::Ring { center, radius } => {
                out.circle(center, radius, Some(colour), None, 3.0 * scale, pattern);
            }
        }
    }

    let text = ValueText::new(stored, overlay);
    labels(stored, &text, &drawn, view, scale, out);
    legend(overlay, &text, stale, (shown, total), view, scale, out);
}

/// Write each row's value once, on the longest of its drawn items.
fn labels(
    stored: &StoredResult,
    text: &ValueText<'_>,
    drawn: &HashMap<ItemRef, f64>,
    view: &View,
    scale: f32,
    out: &mut OverlayList,
) {
    let mm_per_px = view.mm_per_px();
    let mut labelled = HashSet::new();
    for (row, r) in stored.result.rows.iter().enumerate() {
        if labelled.len() >= MAX_LABELS {
            break;
        }
        let mut best: Option<(f64, (f64, f64), ItemRef)> = None;
        let mut value = f64::NEG_INFINITY;
        for item in &r.items {
            let Some(&v) = drawn.get(item) else { continue };
            value = value.max(v);
            if labelled.contains(item) {
                continue;
            }
            let (len, at) = match shape(&stored.board, view, *item) {
                Some(Shape::Path { points, .. }) => middle(&points),
                Some(Shape::Ring { center, radius }) => (2.0 * radius, center),
                None => continue,
            };
            if best.is_none_or(|b| len > b.0) {
                best = Some((len, at, *item));
            }
        }
        // Too small on screen to carry a label: the table still says it.
        let Some((_, at, item)) = best.filter(|b| b.0 / mm_per_px >= f64::from(12.0 * scale)) else {
            continue;
        };
        labelled.insert(item);
        push_label_px_anchored(
            out,
            at,
            (0, 0),
            FONT_PX,
            text.of(Some(row), value),
            OverlayColor::Rgba(ANALYSIS_LEGEND_FG),
            Some(OverlayColor::Rgba(ANALYSIS_LEGEND_BG)),
            LabelAnchor::BottomLeft,
        );
    }
}

/// The legend in the bottom left corner: title, ramp and its range, and what needs saying.
fn legend(
    overlay: &Overlay,
    text: &ValueText<'_>,
    stale: bool,
    (shown, total): (usize, usize),
    view: &View,
    scale: f32,
    out: &mut OverlayList,
) {
    // Logical points from the left edge and up from the bottom edge, clear of the rulers.
    const LEFT: f64 = 40.0;
    const BOTTOM: f64 = 14.0;
    const STEP: f64 = 14.0;
    const LINE: f64 = 18.0;
    /// Width of one character of the label font.
    const CHAR: f64 = 7.4;
    let scale = f64::from(scale);
    let at = |x: f64, up: f64| view.px_to_mm(x * scale, f64::from(view.px.1) - up * scale);

    let mut title = analysis_title(&text.stored.result.analysis);
    if !overlay.unit.is_empty() {
        title = format!("{title} ({})", overlay.unit);
    }
    let low = text.end(overlay, overlay.min);
    let high = text.end(overlay, overlay.max);
    let mut lines = vec![title];
    if stale {
        lines.push(tr!("analysis-legend-stale", context: "Analysis overlay legend: the result is older than the board"));
    }
    if shown < total {
        lines.push(tr!(
            "analysis-legend-truncated",
            context: "Analysis overlay legend: not every item in view is coloured",
            shown = shown,
            total = total
        ));
    }
    let chars = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
    let ramp = STEP * LEGEND_STEPS as f64;
    let width = ramp
        .max(chars as f64 * CHAR)
        .max((low.chars().count() + high.chars().count() + 2) as f64 * CHAR);
    let height = 2.0 * LINE + 14.0 + lines.len() as f64 * LINE;
    out.rect(
        at(LEFT - 6.0, BOTTOM + height),
        at(LEFT + width + 6.0, BOTTOM - 6.0),
        None,
        Some(OverlayColor::Rgba(ANALYSIS_LEGEND_BG)),
        0.0,
        StrokePattern::Solid,
    );
    let mut label = |x: f64, up: f64, s: String, anchor: LabelAnchor| {
        push_label_px_anchored(
            out,
            at(x, up),
            (0, 0),
            FONT_PX,
            s,
            OverlayColor::Rgba(ANALYSIS_LEGEND_FG),
            None,
            anchor,
        );
    };
    let swatch_top = BOTTOM + LINE + 12.0;
    label(LEFT, BOTTOM + LINE, low, LabelAnchor::TopLeft);
    label(LEFT + ramp, BOTTOM + LINE, high, LabelAnchor::TopRight);
    for (i, line) in lines.into_iter().rev().enumerate() {
        label(LEFT, swatch_top + 4.0 + i as f64 * LINE, line, LabelAnchor::BottomLeft);
    }
    for i in 0..LEGEND_STEPS {
        let x = LEFT + i as f64 * STEP;
        let colour = ramp_colour(i as f64 / (LEGEND_STEPS - 1) as f64);
        out.rect(
            at(x, swatch_top),
            at(x + STEP, BOTTOM + LINE + 2.0),
            None,
            Some(OverlayColor::Rgba(colour)),
            0.0,
            StrokePattern::Solid,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: [u8; 4]) -> f64 {
        let channel = |v: u8| {
            let s = f64::from(v) / 255.0;
            if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * channel(c[0]) + 0.7152 * channel(c[1]) + 0.0722 * channel(c[2])
    }

    #[test]
    fn ramp_gets_lighter_and_stands_out_on_the_canvas() {
        let canvas = crate::tokens::Tokens::dark().canvas_bg.to_array();
        let mut last = 0.0;
        for i in 0..=20 {
            let l = luminance(ramp_colour(f64::from(i) / 20.0));
            assert!(l > last, "step {i}");
            assert!((l + 0.05) / (luminance(canvas) + 0.05) >= 3.0, "step {i}");
            last = l;
        }
    }

    #[test]
    fn values_are_written_short() {
        assert_eq!(format_value(50.0), "50");
        assert_eq!(format_value(0.1234), "0.123");
        assert_eq!(format_value(-0.0), "0");
        assert_eq!(format_value(0.00012), "1.20e-4");
    }
}
