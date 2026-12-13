//! Switchable cursor heads-up readout overlay provider (ARCH_REND_004, REQ_UI_075,
//! UIG-034, UIG-054).
//!
//! Renders a non-focusable, offset readout near the cursor showing position, delta from the
//! relative origin, active layer, active grid, and a one-line description of the object under
//! the cursor. Controlled by `view.cursor_readout on|off` (`display.cursor_readout`).

use super::OverlayProvider;
use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_edit::appearance::Appearance;
pub use ticad_edit::commands::view::PREF_CURSOR_READOUT;
use ticad_edit::origin::{
    PREF_READOUT_ORIGIN, PREF_Y_AXIS_DIRECTION, ReadoutOrigin, YAxisDirection, display_coords,
};
use ticad_edit::pick::{Candidate, Filter, pick};
use ticad_edit::prefs::PrefsHandle;
use ticad_edit::state::EditorState;
use ticad_model::item::{Item, ItemId, ItemKind};
use ticad_model::numeric::{LengthUnit, format_length};
use ticad_model::units::{Nm, Point};
use ticad_model::{Board, to_mm};
use ticad_render::View;
use ticad_render::overlay::{OverlayColor, OverlayList, OverlayToken};

/// Line spacing in logical points for stacked 12 pt monospace readout lines (including bg pad).
const LINE_HEIGHT_PT: f64 = 18.0;
/// Minimum screen gap in logical points from the cursor so the readout never covers it (UIG-054).
const CURSOR_GAP_PT: f64 = 16.0;
/// Background padding in logical points matching `paint_overlay_list`'s `.expand(2.0)`.
const BG_PAD_PT: f64 = 2.0;
/// Conservative character advance in logical points for 12 pt monospace text.
const CHAR_WIDTH_PT: f64 = 7.8;

/// Live settings and per-frame pointer inputs for [`CursorReadoutProvider`].
#[derive(Clone, Debug, PartialEq)]
pub struct CursorReadoutSettings {
    pub enabled: bool,
    pub cursor: Option<Point>,
    pub units: LengthUnit,
    pub appearance: Appearance,
    pub y_axis: YAxisDirection,
    pub readout_origin: ReadoutOrigin,
    pub canvas_scale: f32,
}

impl Default for CursorReadoutSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            cursor: None,
            units: LengthUnit::Mm,
            appearance: Appearance::default(),
            y_axis: YAxisDirection::Down,
            readout_origin: ReadoutOrigin::Page,
            canvas_scale: 1.0,
        }
    }
}

impl CursorReadoutSettings {
    /// Synchronise preference-backed fields from `prefs`, keeping live cursor/appearance state.
    pub fn apply_prefs(&mut self, prefs: &PrefsHandle) {
        self.enabled = prefs
            .get(PREF_CURSOR_READOUT)
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        self.y_axis = prefs
            .get(PREF_Y_AXIS_DIRECTION)
            .and_then(|v| v.as_str().map(str::to_owned))
            .and_then(|s| YAxisDirection::parse(&s).ok())
            .unwrap_or_default();
        self.readout_origin = prefs
            .get(PREF_READOUT_ORIGIN)
            .and_then(|v| v.as_str().map(str::to_owned))
            .and_then(|s| ReadoutOrigin::parse(&s).ok())
            .unwrap_or_default();
    }
}

/// Thread-safe handle to [`CursorReadoutSettings`] shared between the UI shell and
/// [`CursorReadoutProvider`].
#[derive(Clone, Debug, Default)]
pub struct CursorReadoutHandle(Arc<Mutex<CursorReadoutSettings>>);

impl CursorReadoutHandle {
    pub fn new(settings: CursorReadoutSettings) -> Self {
        Self(Arc::new(Mutex::new(settings)))
    }

    pub fn get(&self) -> CursorReadoutSettings {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set(&self, settings: CursorReadoutSettings) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = settings;
    }

    pub fn set_cursor(&self, cursor: Option<Point>) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).cursor = cursor;
    }

    pub fn set_units(&self, units: LengthUnit) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).units = units;
    }

    pub fn set_appearance(&self, appearance: Appearance) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).appearance = appearance;
    }

    pub fn set_canvas_scale(&self, canvas_scale: f32) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .canvas_scale = canvas_scale.max(crate::scale::MIN_SCALE_FACTOR);
    }

    /// Synchronise preference-backed fields from `prefs`; returns `true` if anything changed.
    pub fn sync_from_prefs(&self, prefs: &PrefsHandle) -> bool {
        let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let prev = guard.clone();
        guard.apply_prefs(prefs);
        *guard != prev
    }
}

/// Overlay provider emitting the switchable cursor heads-up readout (REQ_UI_075).
#[derive(Clone, Debug, Default)]
pub struct CursorReadoutProvider {
    settings: CursorReadoutHandle,
}

impl CursorReadoutProvider {
    pub fn new(settings: CursorReadoutSettings) -> Self {
        Self {
            settings: CursorReadoutHandle::new(settings),
        }
    }

    pub fn with_handle(settings: CursorReadoutHandle) -> Self {
        Self { settings }
    }

    pub fn settings_handle(&self) -> &CursorReadoutHandle {
        &self.settings
    }
}

impl OverlayProvider for CursorReadoutProvider {
    fn build(&self, snapshot: &Snapshot, editor: &EditorState, view: &View, out: &mut OverlayList) {
        let settings = self.settings.get();
        if !settings.enabled {
            return;
        }
        let Some(cursor) = settings.cursor else {
            return;
        };

        let lines = build_readout_lines(snapshot, editor, view, &settings, cursor);
        if lines.is_empty() {
            return;
        }

        let (ox, oy, line_step_px) = compute_layout_px(view, cursor, &lines, settings.canvas_scale);
        let at_mm = (to_mm(cursor.x), to_mm(cursor.y));
        let fg = OverlayColor::Token(OverlayToken::Info);
        let bg = Some(OverlayColor::Rgba([24, 26, 30, 220]));

        for (idx, line) in lines.into_iter().enumerate() {
            out.text_label(
                at_mm,
                (ox, oy + (idx as i64) * line_step_px),
                line,
                fg,
                bg,
                1,
            );
        }
    }
}

fn unit_precision(unit: LengthUnit) -> u32 {
    match unit {
        LengthUnit::Mm => 3,
        LengthUnit::Mil => 1,
        LengthUnit::Um => 0,
        LengthUnit::In => 4,
    }
}

fn build_readout_lines(
    snapshot: &Snapshot,
    editor: &EditorState,
    view: &View,
    settings: &CursorReadoutSettings,
    cursor: Point,
) -> Vec<String> {
    let units = settings.units;
    let precision = unit_precision(units);
    let board = &snapshot.board;

    let rel_orig = editor.relative_origin().get();
    let disp = display_coords(
        cursor,
        &board.origins,
        rel_orig,
        settings.readout_origin,
        settings.y_axis,
    );
    let pos_line = crate::tr!(
        "readout-pos",
        context: "Cursor readout position line",
        x = format_length(disp.x, units, precision),
        y = format_length(disp.y, units, precision)
    );

    let dist = ((disp.dx as f64).hypot(disp.dy as f64)).round() as Nm;
    let delta_line = crate::tr!(
        "readout-delta",
        context: "Cursor readout delta from relative origin",
        dx = format_length(disp.dx, units, precision),
        dy = format_length(disp.dy, units, precision),
        dist = format_length(dist, units, precision)
    );

    let active_layer = settings.appearance.active_layer();
    let layer_name = board
        .layers
        .iter()
        .find(|l| l.id == active_layer)
        .map(|l| l.name())
        .unwrap_or_else(|| active_layer.name());

    let layer_grid_line = match board.grids.active_grid() {
        Some(g) => crate::tr!(
            "readout-layer-grid",
            context: "Cursor readout active layer and grid",
            layer = layer_name,
            grid = format_length(g.spacing_x, units, precision)
        ),
        None => crate::tr!(
            "readout-layer-grid-off",
            context: "Cursor readout active layer when grid is off",
            layer = layer_name
        ),
    };

    let mut lines = vec![pos_line, delta_line, layer_grid_line];

    let mm_per_px = view.mm_per_px().abs();
    let pick_radius = if mm_per_px.is_finite() && mm_per_px > 0.0 {
        (mm_per_px * 6.0 * 1_000_000.0).round().max(100_000.0) as Nm
    } else {
        250_000
    };
    let candidates = pick(
        cursor,
        pick_radius,
        &Filter::default(),
        &settings.appearance,
        snapshot,
    );
    if let Some(cand) = candidates.first() {
        lines.push(describe_candidate(board, cand, units, precision));
    }

    lines
}

fn describe_candidate(
    board: &Board,
    cand: &Candidate,
    units: LengthUnit,
    precision: u32,
) -> String {
    let layer = cand.layer.name();
    let summary = match board.item(cand.id) {
        Some(Item::Track(trk)) => {
            let w = format_length(trk.width, units, precision);
            let net = board.net_name(trk.net);
            if net.is_empty() {
                crate::tr!(
                    "readout-obj-track",
                    context: "Hovered track summary without net",
                    layer = layer,
                    width = w
                )
            } else {
                crate::tr!(
                    "readout-obj-track-net",
                    context: "Hovered track summary with net",
                    layer = layer,
                    width = w,
                    net = net
                )
            }
        }
        Some(Item::Pad(pad)) => {
            let fp_ref = match board.item(ItemId::new(ItemKind::Footprint, cand.id.index)) {
                Some(Item::Footprint(fp)) => fp.reference,
                _ => String::new(),
            };
            let label = if fp_ref.is_empty() {
                pad.number.clone()
            } else {
                format!("{fp_ref}.{}", pad.number)
            };
            let net = board.net_name(pad.net);
            if net.is_empty() {
                crate::tr!(
                    "readout-obj-pad",
                    context: "Hovered pad summary without net",
                    label = label
                )
            } else {
                crate::tr!(
                    "readout-obj-pad-net",
                    context: "Hovered pad summary with net",
                    label = label,
                    net = net
                )
            }
        }
        Some(Item::Via(via)) => {
            let span = super::labels::format_via_span(&via);
            let net = board.net_name(via.net);
            if net.is_empty() {
                crate::tr!(
                    "readout-obj-via",
                    context: "Hovered via summary without net",
                    span = span
                )
            } else {
                crate::tr!(
                    "readout-obj-via-net",
                    context: "Hovered via summary with net",
                    span = span,
                    net = net
                )
            }
        }
        Some(Item::Footprint(fp)) => crate::tr!(
            "readout-obj-footprint",
            context: "Hovered footprint summary",
            reference = fp.reference,
            value = fp.value
        ),
        Some(Item::Zone(zone)) => {
            let net = board.net_name(zone.net);
            if net.is_empty() {
                crate::tr!(
                    "readout-obj-generic",
                    context: "Generic hovered object summary",
                    kind = cand.kind.name(),
                    layer = layer
                )
            } else {
                crate::tr!(
                    "readout-obj-zone-net",
                    context: "Hovered zone summary with net",
                    layer = layer,
                    net = net
                )
            }
        }
        _ => crate::tr!(
            "readout-obj-generic",
            context: "Generic hovered object summary",
            kind = cand.kind.name(),
            layer = layer
        ),
    };

    if cand.locked {
        crate::tr!(
            "readout-obj-locked",
            context: "Locked suffix for hovered object summary",
            summary = summary
        )
    } else {
        summary
    }
}

fn compute_layout_px(
    view: &View,
    cursor: Point,
    lines: &[String],
    canvas_scale: f32,
) -> (i64, i64, i64) {
    let scale = (canvas_scale.max(crate::scale::MIN_SCALE_FACTOR)) as f64;
    let max_chars = lines.iter().map(|s| s.chars().count()).max().unwrap_or(16);
    let est_text_w_pt = (max_chars as f64) * CHAR_WIDTH_PT;
    let est_box_w_pt = est_text_w_pt + 2.0 * BG_PAD_PT;
    let est_box_h_pt = (lines.len() as f64) * LINE_HEIGHT_PT + 2.0 * BG_PAD_PT;

    let (cx_px, cy_px) = view.mm_to_px(to_mm(cursor.x), to_mm(cursor.y));
    let cx_pt = cx_px / scale;
    let cy_pt = cy_px / scale;
    let vw_pt = (view.px.0 as f64) / scale;
    let vh_pt = (view.px.1 as f64) / scale;

    let ox_pt = if vw_pt > 0.0 && cx_pt + CURSOR_GAP_PT + est_box_w_pt > vw_pt {
        -(CURSOR_GAP_PT + BG_PAD_PT + est_text_w_pt)
    } else {
        CURSOR_GAP_PT + BG_PAD_PT
    };
    let oy_pt = if vh_pt > 0.0 && cy_pt + CURSOR_GAP_PT + est_box_h_pt > vh_pt {
        -(CURSOR_GAP_PT + est_box_h_pt - BG_PAD_PT)
    } else {
        CURSOR_GAP_PT + BG_PAD_PT
    };

    let ox = (ox_pt * scale).round() as i64;
    let oy = (oy_pt * scale).round() as i64;
    let line_step_px = (LINE_HEIGHT_PT * scale).round() as i64;
    (ox, oy, line_step_px)
}
