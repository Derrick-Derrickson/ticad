//! Net-name, pad-number, and via-span canvas overlay provider (ARCH_REND_004, REQ_UI_016,
//! REQ_UI_017, REQ_UI_018, REQ_RTE_168).
//!
//! Emits zoom-scaled labels that fit inside their copper and are suppressed below
//! [`MIN_LABEL_HEIGHT_PX`] (8 px), culled to the visible viewport and bounded per frame.

use super::{CursorReadoutHandle, MIN_LABEL_HEIGHT_PX, OverlayProvider, label_height_px};
use std::sync::{Arc, Mutex};
use ticad_core::Snapshot;
use ticad_edit::prefs::{PrefValue, PrefsHandle, Schema, SettingDef};
use ticad_edit::state::EditorState;
use ticad_model::board::{TrackGeom, Via};
use ticad_model::{LayerId, LayerSet, to_mm};
use ticad_render::View;
use ticad_render::overlay::{OverlayList, OverlayToken};
use ticad_render::scene::SceneLayer;

/// Default per-frame cap on emitted copper labels so large boards stay within budget.
pub const DEFAULT_MAX_LABELS: usize = 1024;

/// Maximum repeated net-name labels emitted along a single track segment.
const MAX_TRACK_REPEATS: usize = 16;

/// Preference path toggling net-name labels along tracks.
pub const PREF_LABEL_TRACK_NETS: &str = "display.labels.track_nets";
/// Preference path toggling net-name labels on pad copper.
pub const PREF_LABEL_PAD_NETS: &str = "display.labels.pad_nets";
/// Preference path toggling net-name labels on vias.
pub const PREF_LABEL_VIA_NETS: &str = "display.labels.via_nets";
/// Preference path toggling pad-number labels on pads.
pub const PREF_LABEL_PAD_NUMBERS: &str = "display.labels.pad_numbers";
/// Preference path toggling layer-span labels on vias.
pub const PREF_LABEL_VIA_SPANS: &str = "display.labels.via_spans";

/// Register the five canvas label visibility preferences in `Schema`.
pub fn register_label_prefs(schema: &mut Schema) {
    let defs = [
        SettingDef::new(
            PREF_LABEL_TRACK_NETS,
            "Display",
            "Track net names",
            "Draw net names along tracks when labels are at least 8 px high.",
            PrefValue::Bool(true),
        ),
        SettingDef::new(
            PREF_LABEL_PAD_NETS,
            "Display",
            "Pad net names",
            "Draw net names on pad copper when labels are at least 8 px high.",
            PrefValue::Bool(true),
        ),
        SettingDef::new(
            PREF_LABEL_VIA_NETS,
            "Display",
            "Via net names",
            "Draw net names on vias when labels are at least 8 px high.",
            PrefValue::Bool(true),
        ),
        SettingDef::new(
            PREF_LABEL_PAD_NUMBERS,
            "Display",
            "Pad numbers",
            "Draw pad numbers on pads when labels are at least 8 px high.",
            PrefValue::Bool(true),
        ),
        SettingDef::new(
            PREF_LABEL_VIA_SPANS,
            "Display",
            "Via layer spans",
            "Draw the layer span on vias when labels are at least 8 px high.",
            PrefValue::Bool(true),
        ),
    ];
    for def in defs {
        if schema.get(&def.path).is_none() {
            let _ = schema.register(def);
        }
    }
}

/// Visibility switches for each copper label kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LabelSettings {
    pub track_nets: bool,
    pub pad_nets: bool,
    pub via_nets: bool,
    pub pad_numbers: bool,
    pub via_spans: bool,
}

impl Default for LabelSettings {
    fn default() -> Self {
        Self {
            track_nets: true,
            pad_nets: true,
            via_nets: true,
            pad_numbers: true,
            via_spans: true,
        }
    }
}

impl LabelSettings {
    /// Read label visibility flags from `prefs`, falling back to defaults for missing keys.
    pub fn from_prefs(prefs: &PrefsHandle) -> Self {
        let get = |path: &str| {
            prefs
                .get(path)
                .and_then(|v| v.as_bool())
                .unwrap_or(true)
        };
        Self {
            track_nets: get(PREF_LABEL_TRACK_NETS),
            pad_nets: get(PREF_LABEL_PAD_NETS),
            via_nets: get(PREF_LABEL_VIA_NETS),
            pad_numbers: get(PREF_LABEL_PAD_NUMBERS),
            via_spans: get(PREF_LABEL_VIA_SPANS),
        }
    }
}

/// Thread-safe handle to live [`LabelSettings`] shared between the UI shell and [`LabelsProvider`].
#[derive(Clone, Debug, Default)]
pub struct LabelSettingsHandle(Arc<Mutex<LabelSettings>>);

impl LabelSettingsHandle {
    pub fn new(settings: LabelSettings) -> Self {
        Self(Arc::new(Mutex::new(settings)))
    }

    pub fn get(&self) -> LabelSettings {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set(&self, settings: LabelSettings) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = settings;
    }

    /// Synchronise from `prefs`; returns `true` if any flag changed.
    pub fn sync_from_prefs(&self, prefs: &PrefsHandle) -> bool {
        let next = LabelSettings::from_prefs(prefs);
        let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if *guard != next {
            *guard = next;
            true
        } else {
            false
        }
    }
}

#[derive(Clone, PartialEq)]
struct LabelsWorkerKey {
    rev: u64,
    board_ptr: usize,
    settings: LabelSettings,
    max_labels: usize,
    ui_scale: u32,
    center_mm: (u64, u64),
    size_mm: (u64, u64),
    px: (u32, u32),
    layers: Vec<ticad_render::SceneLayer>,
}

/// Overlay provider that draws net names, pad numbers, and via layer spans on copper in view.
#[derive(Clone)]
pub struct LabelsProvider {
    settings: LabelSettingsHandle,
    readout: Option<CursorReadoutHandle>,
    max_labels: usize,
    worker: Arc<crate::overlays::OverlayWorker<LabelsWorkerKey>>,
}

impl std::fmt::Debug for LabelsProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LabelsProvider")
            .field("settings", &self.settings)
            .field("max_labels", &self.max_labels)
            .finish()
    }
}

impl Default for LabelsProvider {
    fn default() -> Self {
        Self::new(LabelSettings::default())
    }
}

impl LabelsProvider {
    pub fn new(settings: LabelSettings) -> Self {
        Self {
            settings: LabelSettingsHandle::new(settings),
            readout: None,
            max_labels: DEFAULT_MAX_LABELS,
            worker: Arc::new(crate::overlays::OverlayWorker::new()),
        }
    }

    pub fn with_handle(settings: LabelSettingsHandle) -> Self {
        Self {
            settings,
            readout: None,
            max_labels: DEFAULT_MAX_LABELS,
            worker: Arc::new(crate::overlays::OverlayWorker::new()),
        }
    }

    pub fn with_handle_and_readout(
        settings: LabelSettingsHandle,
        readout: CursorReadoutHandle,
    ) -> Self {
        Self {
            settings,
            readout: Some(readout),
            max_labels: DEFAULT_MAX_LABELS,
            worker: Arc::new(crate::overlays::OverlayWorker::new()),
        }
    }

    fn ui_scale(&self) -> f32 {
        self.readout
            .as_ref()
            .map_or(1.0, |h| h.get().canvas_scale.max(crate::scale::MIN_SCALE_FACTOR))
    }

    pub fn with_max_labels(mut self, max_labels: usize) -> Self {
        self.max_labels = max_labels;
        self
    }

    pub fn settings_handle(&self) -> &LabelSettingsHandle {
        &self.settings
    }
}

/// Format a via's copper layer span (e.g. `"F.Cu-B.Cu"` or `"F.Cu-In1.Cu"`).
pub fn format_via_span(via: &Via) -> String {
    if via.layers.0 == via.layers.1 {
        via.layers.0.name()
    } else {
        format!("{}-{}", via.layers.0.name(), via.layers.1.name())
    }
}

impl OverlayProvider for LabelsProvider {
    fn set_wake(&self, wake: Arc<dyn Fn() + Send + Sync>) {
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
        let settings = self.settings.get();
        if !settings.track_nets
            && !settings.pad_nets
            && !settings.via_nets
            && !settings.pad_numbers
            && !settings.via_spans
        {
            return;
        }
        if self.max_labels == 0 {
            return;
        }
        let Some(bounds) = view_bounds_mm(view) else {
            return;
        };

        let ui_scale = self.ui_scale();
        let board_items = snapshot.board.tracks.len()
            + snapshot.board.footprints.len()
            + snapshot.board.vias.len();

        if board_items <= 1024 {
            emit_view_labels(
                snapshot,
                view,
                bounds,
                settings,
                self.max_labels,
                ui_scale,
                out,
                true,
            );
            return;
        }

        // Larger boards are labelled on the worker, however far the view is zoomed in: what is
        // near a view is board-sized on a dense board. Until it answers, the previous result is
        // shown, or nothing (UIG-108).
        let key = LabelsWorkerKey {
            rev: snapshot.rev,
            board_ptr: Arc::as_ptr(&snapshot.board) as usize,
            settings,
            max_labels: self.max_labels,
            ui_scale: ui_scale.to_bits(),
            center_mm: (view.center_mm.0.to_bits(), view.center_mm.1.to_bits()),
            size_mm: (view.size_mm.0.to_bits(), view.size_mm.1.to_bits()),
            px: view.px,
            layers: view.layers.iter().map(|(l, _)| *l).collect(),
        };
        let snap_clone = snapshot.clone();
        let view_clone = view.clone();
        let max_labels = self.max_labels;
        if let Some(cached) = self.worker.get_or_request(key, move || {
            let mut list = OverlayList::new();
            emit_view_labels(
                &snap_clone,
                &view_clone,
                bounds,
                settings,
                max_labels,
                ui_scale,
                &mut list,
                false,
            );
            list
        }) {
            out.primitives.extend(cached.primitives);
        }
    }
}

/// Append the de-overlapped labels of `view` to `out`: through the copper index when the view is
/// zoomed in, else from the whole board.
#[allow(clippy::too_many_arguments)]
fn emit_view_labels(
    snapshot: &Snapshot,
    view: &View,
    bounds: (f64, f64, f64, f64),
    settings: LabelSettings,
    max_labels: usize,
    ui_scale: f32,
    out: &mut OverlayList,
    record_ui_visits: bool,
) {
    let start_len = out.len();
    let query_small = (bounds.2 - bounds.0) <= 50.0 && (bounds.3 - bounds.1) <= 50.0;
    if query_small && let Some(idx) = snapshot.index() {
        let mut emitted = 0usize;
        let (track_indices, pad_indices, via_indices) =
            query_view_items(idx, &snapshot.board, view, bounds, settings);
        if settings.track_nets {
            let tracks = track_indices
                .into_iter()
                .filter_map(|i| snapshot.board.tracks.nth(i as usize));
            emitted = emit_tracks_from_iter(
                tracks,
                snapshot,
                view,
                bounds,
                max_labels,
                ui_scale,
                emitted,
                out,
                record_ui_visits,
            );
        }
        if (settings.pad_numbers || settings.pad_nets) && emitted < max_labels {
            let pads = pad_indices.into_iter().filter_map(|(fi, pi)| {
                let fp = snapshot.board.footprints.nth(fi as usize)?;
                fp.pads.get(pi as usize)
            });
            emitted = emit_pads_from_iter(
                pads,
                snapshot,
                view,
                bounds,
                settings,
                max_labels,
                ui_scale,
                emitted,
                out,
                record_ui_visits,
            );
        }
        if (settings.via_nets || settings.via_spans) && emitted < max_labels {
            let vias = via_indices
                .into_iter()
                .filter_map(|i| snapshot.board.vias.nth(i as usize));
            let _ = emit_vias_from_iter(
                vias,
                snapshot,
                view,
                bounds,
                settings,
                max_labels,
                ui_scale,
                emitted,
                out,
                record_ui_visits,
            );
        }
    } else {
        emit_all_labels_sync(
            snapshot,
            view,
            bounds,
            settings,
            max_labels,
            ui_scale,
            out,
            record_ui_visits,
        );
    }
    deoverlap_labels(&mut out.primitives[start_len..], view, ui_scale);
}

fn deoverlap_labels(
    primitives: &mut [ticad_render::overlay::OverlayPrimitive],
    view: &View,
    ui_scale: f32,
) {
    let scale_f = f64::from(ui_scale.max(crate::scale::MIN_SCALE_FACTOR));
    let mut placed: Vec<(f64, f64, f64, f64)> = Vec::new();
    for prim in primitives {
        let ticad_render::overlay::OverlayPrimitive::TextLabel {
            at_mm,
            offset_px,
            text,
            scale,
            ..
        } = prim
        else {
            continue;
        };
        let (px, py) = view.mm_to_px(at_mm.0, at_mm.1);
        let s = (*scale).max(1) as f64;
        let font_h = ((s * 8.0).max(12.0)) * scale_f;
        let w = (text.chars().count().max(1) as f64) * font_h * 0.6;
        let pad_px = (2.0 * scale_f).ceil() as i64;
        for _ in 0..16 {
            let x0 = px + offset_px.0 as f64;
            let y0 = py + offset_px.1 as f64;
            let x1 = x0 + w;
            let y1 = y0 + font_h;
            if let Some(&(_, _, _, py1)) = placed
                .iter()
                .find(|&&(ax0, ay0, ax1, ay1)| x0 < ax1 && x1 > ax0 && y0 < ay1 && y1 > ay0)
            {
                offset_px.1 += (py1 - y0).ceil() as i64 + pad_px;
            } else {
                placed.push((x0, y0, x1, y1));
                break;
            }
        }
    }
}

/// Find the tracks, pads and vias near the view through the copper index.
///
/// Index numbers are live positions in the board's stores (as `CopperIndex` builds them with
/// `iter().enumerate()`), so callers resolve them with `Store::nth`, never `Store::get`.
///
/// Every copper layer of the board is queried, not only the visible ones: a pad whose copper
/// is hidden but whose mask is shown, or a via when no copper layer is shown, is still labelled
/// (the emit functions apply the same visibility rules as the whole-board path). Tracks sit on
/// one layer, so they are only collected from visible layers.
fn query_view_items(
    idx: &ticad_geom::CopperIndex,
    board: &ticad_model::Board,
    view: &View,
    bounds: (f64, f64, f64, f64),
    settings: LabelSettings,
) -> (Vec<u32>, Vec<(u32, u32)>, Vec<u32>) {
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
    let want_tracks = settings.track_nets;
    let want_pads = settings.pad_numbers || settings.pad_nets;
    let want_vias = settings.via_nets || settings.via_spans;
    let mut tracks = Vec::new();
    let mut pads = Vec::new();
    let mut vias = Vec::new();
    let mut entries = Vec::new();
    for l in board.copper_layers().iter() {
        let tracks_here = want_tracks && layer_visible(view, l);
        if !tracks_here && !want_pads && !want_vias {
            continue;
        }
        entries.clear();
        idx.query_nonfill(l, &query_rect, &mut entries);
        for &(item_idx, _) in &entries {
            if let Some(cit) = idx.items.get(item_idx as usize) {
                match cit.item {
                    ticad_geom::ItemRef::Track(ti) if tracks_here => tracks.push(ti),
                    ticad_geom::ItemRef::Pad { fp, pad } if want_pads => {
                        pads.push((fp, pad));
                    }
                    ticad_geom::ItemRef::Via(vi) if want_vias => vias.push(vi),
                    _ => {}
                }
            }
        }
    }
    tracks.sort_unstable();
    tracks.dedup();
    pads.sort_unstable();
    pads.dedup();
    vias.sort_unstable();
    vias.dedup();
    (tracks, pads, vias)
}

#[allow(clippy::too_many_arguments)]
fn emit_all_labels_sync(
    snapshot: &Snapshot,
    view: &View,
    bounds: (f64, f64, f64, f64),
    settings: LabelSettings,
    max_labels: usize,
    ui_scale: f32,
    out: &mut OverlayList,
    record_ui_visits: bool,
) {
    let mut emitted = 0usize;
    if settings.track_nets {
        emitted = emit_tracks_from_iter(
            snapshot.board.tracks.iter(),
            snapshot,
            view,
            bounds,
            max_labels,
            ui_scale,
            emitted,
            out,
            record_ui_visits,
        );
    }
    if (settings.pad_numbers || settings.pad_nets) && emitted < max_labels {
        let pads = snapshot.board.footprints.iter().flat_map(|fp| {
            if record_ui_visits {
                crate::latency::record_ui_item_visit(1);
            }
            fp.pads.iter()
        });
        emitted = emit_pads_from_iter(
            pads,
            snapshot,
            view,
            bounds,
            settings,
            max_labels,
            ui_scale,
            emitted,
            out,
            record_ui_visits,
        );
    }
    if (settings.via_nets || settings.via_spans) && emitted < max_labels {
        let _ = emit_vias_from_iter(
            snapshot.board.vias.iter(),
            snapshot,
            view,
            bounds,
            settings,
            max_labels,
            ui_scale,
            emitted,
            out,
            record_ui_visits,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_tracks_from_iter<'a>(
    tracks_iter: impl Iterator<Item = &'a ticad_model::Track>,
    snapshot: &Snapshot,
    view: &View,
    bounds: (f64, f64, f64, f64),
    max_labels: usize,
    ui_scale: f32,
    mut emitted: usize,
    out: &mut OverlayList,
    record_ui_visits: bool,
) -> usize {
    for trk in tracks_iter {
        if emitted >= max_labels {
            break;
        }
        if record_ui_visits {
            crate::latency::record_ui_item_visit(1);
        }
        if trk.net.is_none() || !layer_visible(view, trk.layer) {
            continue;
        }
        let net_name = snapshot.board.net_name(trk.net);
        if net_name.is_empty() {
            continue;
        }
        let width_mm = to_mm(trk.width);
        if width_mm <= 0.0 {
            continue;
        }

        match trk.geom {
            TrackGeom::Segment { a, b } => {
                let a_mm = (to_mm(a.x), to_mm(a.y));
                let b_mm = (to_mm(b.x), to_mm(b.y));
                let margin = width_mm * 0.5;
                let min_x = a_mm.0.min(b_mm.0) - margin;
                let max_x = a_mm.0.max(b_mm.0) + margin;
                let min_y = a_mm.1.min(b_mm.1) - margin;
                let max_y = a_mm.1.max(b_mm.1) + margin;
                if !aabb_intersects((min_x, min_y, max_x, max_y), bounds) {
                    continue;
                }

                let dx = b_mm.0 - a_mm.0;
                let dy = b_mm.1 - a_mm.1;
                let len_mm = dx.hypot(dy);
                if len_mm <= 0.0 {
                    continue;
                }
                let cos_t = (dx / len_mm).abs();
                let sin_t = (dy / len_mm).abs();
                let height_mm =
                    fit_oriented_height_mm(len_mm, width_mm, cos_t, sin_t, net_name);
                if label_height_px(height_mm, view) < MIN_LABEL_HEIGHT_PX {
                    continue;
                }

                let text_w_mm = (net_name.chars().count().max(1) as f64) * height_mm;
                let along_span_mm = text_w_mm * cos_t + height_mm * sin_t;
                let step_mm = (along_span_mm * 3.0).max(height_mm * 10.0);
                let count = (len_mm / step_mm)
                    .floor()
                    .clamp(1.0, MAX_TRACK_REPEATS as f64) as usize;
                for i in 0..count {
                    if emitted >= max_labels {
                        break;
                    }
                    let t = (i as f64 + 0.5) / (count as f64);
                    let pt = (a_mm.0 + dx * t, a_mm.1 + dy * t);
                    if point_in_view(pt, bounds, margin)
                        && emit_centered_label(out, view, pt, height_mm, 0, ui_scale, net_name)
                    {
                        emitted += 1;
                    }
                }
            }
            TrackGeom::Arc { start, mid, end } => {
                let s_mm = (to_mm(start.x), to_mm(start.y));
                let m_mm = (to_mm(mid.x), to_mm(mid.y));
                let e_mm = (to_mm(end.x), to_mm(end.y));
                let margin = width_mm * 0.5;
                if !point_in_view(m_mm, bounds, margin) {
                    continue;
                }
                let chord_dx = e_mm.0 - s_mm.0;
                let chord_dy = e_mm.1 - s_mm.1;
                let chord_mm = chord_dx.hypot(chord_dy);
                let height_mm = if chord_mm > 1e-9 {
                    let cos_t = (chord_dx / chord_mm).abs();
                    let sin_t = (chord_dy / chord_mm).abs();
                    fit_oriented_height_mm(
                        chord_mm.max(width_mm),
                        width_mm,
                        cos_t,
                        sin_t,
                        net_name,
                    )
                } else {
                    fit_height_mm(width_mm, width_mm, net_name)
                };
                if emit_centered_label(out, view, m_mm, height_mm, 0, ui_scale, net_name) {
                    emitted += 1;
                }
            }
        }
    }
    emitted
}

#[allow(clippy::too_many_arguments)]
fn emit_pads_from_iter<'a>(
    pads_iter: impl Iterator<Item = &'a ticad_model::Pad>,
    snapshot: &Snapshot,
    view: &View,
    bounds: (f64, f64, f64, f64),
    settings: LabelSettings,
    max_labels: usize,
    ui_scale: f32,
    mut emitted: usize,
    out: &mut OverlayList,
    record_ui_visits: bool,
) -> usize {
    for pad in pads_iter {
        if emitted >= max_labels {
            break;
        }
        if record_ui_visits {
            crate::latency::record_ui_item_visit(1);
        }
        if pad.kind.is_aperture_only() || !any_layer_visible(view, pad.layers) {
            continue;
        }
        let pos_mm = (to_mm(pad.pos.x), to_mm(pad.pos.y));
        let w_mm = to_mm(pad.size.0);
        let h_mm = to_mm(pad.size.1);
        if w_mm <= 0.0 || h_mm <= 0.0 {
            continue;
        }
        let rad = pad.angle.to_radians();
        let c = rad.cos().abs();
        let s = rad.sin().abs();
        let eff_w = w_mm * c + h_mm * s;
        let eff_h = w_mm * s + h_mm * c;
        if !point_in_view(pos_mm, bounds, eff_w.max(eff_h) * 0.5) {
            continue;
        }

        let num = (settings.pad_numbers && !pad.number.is_empty()).then_some(pad.number.as_str());
        let net = (settings.pad_nets && !pad.net.is_none())
            .then(|| snapshot.board.net_name(pad.net))
            .filter(|n| !n.is_empty());
        emitted += emit_stacked_pair(
            out,
            view,
            pos_mm,
            eff_w,
            eff_h,
            num,
            net,
            ui_scale,
            max_labels - emitted,
        );
    }
    emitted
}

#[allow(clippy::too_many_arguments)]
fn emit_vias_from_iter<'a>(
    vias_iter: impl Iterator<Item = &'a Via>,
    snapshot: &Snapshot,
    view: &View,
    bounds: (f64, f64, f64, f64),
    settings: LabelSettings,
    max_labels: usize,
    ui_scale: f32,
    mut emitted: usize,
    out: &mut OverlayList,
    record_ui_visits: bool,
) -> usize {
    for via in vias_iter {
        if emitted >= max_labels {
            break;
        }
        if record_ui_visits {
            crate::latency::record_ui_item_visit(1);
        }
        let pos_mm = (to_mm(via.pos.x), to_mm(via.pos.y));
        let size_mm = to_mm(via.size);
        if size_mm <= 0.0 || !point_in_view(pos_mm, bounds, size_mm * 0.5) {
            continue;
        }

        let net = (settings.via_nets && !via.net.is_none())
            .then(|| snapshot.board.net_name(via.net))
            .filter(|n| !n.is_empty());
        let span = settings.via_spans.then(|| format_via_span(via));
        emitted += emit_stacked_pair(
            out,
            view,
            pos_mm,
            size_mm * 0.9,
            size_mm * 0.9,
            net,
            span.as_deref(),
            ui_scale,
            max_labels - emitted,
        );
    }
    emitted
}

#[allow(clippy::too_many_arguments)]
fn emit_stacked_pair(
    out: &mut OverlayList,
    view: &View,
    center_mm: (f64, f64),
    avail_w_mm: f64,
    avail_h_mm: f64,
    top: Option<&str>,
    bottom: Option<&str>,
    ui_scale: f32,
    budget: usize,
) -> usize {
    if budget == 0 {
        return 0;
    }
    match (top, bottom) {
        (Some(t), Some(b)) => {
            let half_h = avail_h_mm * 0.5;
            let ht = fit_height_mm(avail_w_mm, half_h, t);
            let hb = fit_height_mm(avail_w_mm, half_h, b);
            let st = scale_for_height(ht, view, ui_scale);
            let sb = scale_for_height(hb, view, ui_scale);
            let mut added = 0;
            if let Some(scale) = st
                && added < budget
            {
                emit_label_with_scale(out, center_mm, scale, -(4 * scale + 1), ui_scale, t);
                added += 1;
            }
            if let Some(scale) = sb
                && added < budget
            {
                let shift = if st.is_some() { 4 * scale + 1 } else { 0 };
                emit_label_with_scale(out, center_mm, scale, shift, ui_scale, b);
                added += 1;
            }
            added
        }
        (Some(text), None) | (None, Some(text)) => {
            let h = fit_height_mm(avail_w_mm, avail_h_mm, text);
            usize::from(emit_centered_label(out, view, center_mm, h, 0, ui_scale, text))
        }
        (None, None) => 0,
    }
}

fn fit_height_mm(avail_w_mm: f64, avail_h_mm: f64, text: &str) -> f64 {
    let chars = text.chars().count().max(1) as f64;
    (avail_h_mm * 0.8).min((avail_w_mm * 0.9) / chars)
}

/// Maximum board-space text height (for horizontal 1:1-aspect glyphs) that fits inside a
/// copper track of length `len_mm` and width `width_mm` oriented at `(|cos θ|, |sin θ|)`.
fn fit_oriented_height_mm(
    len_mm: f64,
    width_mm: f64,
    abs_cos: f64,
    abs_sin: f64,
    text: &str,
) -> f64 {
    let chars = text.chars().count().max(1) as f64;
    let perp_limit = (width_mm * 0.8) / (chars * abs_sin + abs_cos);
    let along_limit = (len_mm * 0.9) / (chars * abs_cos + abs_sin);
    perp_limit.min(along_limit)
}

fn scale_for_height(height_mm: f64, view: &View, ui_scale: f32) -> Option<i64> {
    let px_h = label_height_px(height_mm, view) / f64::from(ui_scale.max(crate::scale::MIN_SCALE_FACTOR));
    if px_h < MIN_LABEL_HEIGHT_PX {
        return None;
    }
    Some((px_h / 8.0).floor().max(1.0) as i64)
}

fn emit_centered_label(
    out: &mut OverlayList,
    view: &View,
    at_mm: (f64, f64),
    height_mm: f64,
    y_shift_pt: i64,
    ui_scale: f32,
    text: &str,
) -> bool {
    let Some(scale) = scale_for_height(height_mm, view, ui_scale) else {
        return false;
    };
    emit_label_with_scale(out, at_mm, scale, y_shift_pt, ui_scale, text);
    true
}

fn emit_label_with_scale(
    out: &mut OverlayList,
    at_mm: (f64, f64),
    scale: i64,
    y_shift_pt: i64,
    ui_scale: f32,
    text: &str,
) {
    let s = f64::from(ui_scale.max(crate::scale::MIN_SCALE_FACTOR));
    let half_w_px = ((text.chars().count() as f64) * 4.0 * (scale as f64) * s).round() as i64;
    let half_h_px = (4.0 * (scale as f64) * s).round() as i64;
    let shift_px = ((y_shift_pt as f64) * s).round() as i64;
    out.text_label(
        at_mm,
        (-half_w_px, -half_h_px + shift_px),
        text.to_owned(),
        OverlayToken::Info.into(),
        None,
        scale,
    );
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

fn aabb_intersects(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> bool {
    a.0 <= b.2 && a.2 >= b.0 && a.1 <= b.3 && a.3 >= b.1
}

fn point_in_view(pt: (f64, f64), bounds: (f64, f64, f64, f64), margin: f64) -> bool {
    pt.0 >= bounds.0 - margin
        && pt.0 <= bounds.2 + margin
        && pt.1 >= bounds.1 - margin
        && pt.1 <= bounds.3 + margin
}

fn layer_visible(view: &View, layer: LayerId) -> bool {
    if view.layers.is_empty() {
        return true;
    }
    view.layers
        .iter()
        .any(|(sl, rgba)| *sl == SceneLayer::Board(layer) && rgba[3] > 0.0)
}

fn any_layer_visible(view: &View, layers: LayerSet) -> bool {
    if view.layers.is_empty() {
        return true;
    }
    view.layers.iter().any(|(sl, rgba)| match sl {
        SceneLayer::Board(id) => rgba[3] > 0.0 && layers.contains(*id),
        _ => false,
    })
}
