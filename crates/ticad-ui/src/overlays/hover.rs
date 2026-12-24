//! Hover pre-highlight overlay, status bar readout, and 500 ms hover card
//! (REQ_UI_133, ARCH_UI_009, UIG-049, UIG-053, UIG-054).

use super::OverlayProvider;
use crate::tokens::Tokens;
use std::f64::consts::PI;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use ticad_core::Snapshot;
use ticad_edit::appearance::{Appearance, AppearanceHandle};
use ticad_edit::inspect_report::{format_length_readout, format_size_readout};
use ticad_edit::pick::{Candidate, Filter, pick};
use ticad_edit::prefs::{PrefType, PrefValue, PrefsHandle, Schema, SettingDef};
use ticad_edit::state::EditorState;
use ticad_model::board::{Board, Track, TrackGeom};
use ticad_model::geom::{arc_center, graphic_bbox, pad_bbox, track_bbox};
use ticad_model::item::{Item, ItemId, ItemKind};
use ticad_model::numeric::LengthUnit;
use ticad_model::units::{Nm, Point};
use ticad_model::{Footprint, LayerId, NetId, Pad, PadShape, Rect, to_mm};
use ticad_render::View;
use ticad_render::overlay::{OverlayColor, OverlayList, OverlayToken, StrokePattern};
use ticad_render::scene::SceneLayer;
use ticad_rules::Resolver;
use ticad_rules::resolver::copper_subject;

/// Preference path switching hover pre-highlight on and off (`REQ_UI_133`).
pub const PREF_HOVER_HIGHLIGHT_ENABLED: &str = "display.hover.highlight";

/// Preference path selecting whether hover pre-highlight outlines the object or its net (`REQ_UI_133`, `UIG-049`).
pub const PREF_HOVER_HIGHLIGHT_MODE: &str = "display.hover.mode";

/// Preference path switching the 500 ms hover card on and off (`UIG-053`).
pub const PREF_HOVER_CARD_ENABLED: &str = "display.hover.card";

/// Delay before the hover card appears when the pointer stays stationary (`UIG-053`).
pub const HOVER_CARD_DELAY: Duration = Duration::from_millis(500);

/// Pick radius used for hover pre-highlight, matching `SelectTool` (`0.5 mm`).
pub const DEFAULT_HOVER_PICK_RADIUS_NM: Nm = 500_000;

/// Maximum number of net items outlined per frame in `HoverHighlightMode::Net`.
pub const DEFAULT_MAX_NET_OUTLINES: usize = 256;

const HOVER_STROKE_WIDTH_PX: f32 = 2.0;
const HOVER_STROKE_PATTERN: StrokePattern = StrokePattern::Solid;
const CARD_OFFSET_PX: f32 = 16.0;
const ESTIMATED_CARD_WIDTH_PX: f32 = 260.0;
const ESTIMATED_CARD_HEIGHT_PX: f32 = 110.0;
const ARC_STEPS: usize = 12;

/// Whether hover pre-highlight outlines only the hovered object or its entire net (`REQ_UI_133`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HoverHighlightMode {
    #[default]
    Object,
    Net,
}

impl HoverHighlightMode {
    /// Parse a hover highlight mode string (`"object"` or `"net"`).
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "object" | "item" => Ok(Self::Object),
            "net" => Ok(Self::Net),
            other => Err(format!(
                "unknown hover highlight mode '{other}' (expected object or net)"
            )),
        }
    }

    /// Canonical preference string for this mode.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Object => "object",
            Self::Net => "net",
        }
    }
}

/// Register hover pre-highlight and hover card preferences into `schema`.
pub fn register_hover_prefs(schema: &mut Schema) {
    if schema.get(PREF_HOVER_HIGHLIGHT_ENABLED).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_HOVER_HIGHLIGHT_ENABLED,
            "Display",
            "Hover pre-highlight",
            "Outline the object or net under the cursor before clicking.",
            PrefValue::Bool(true),
        ));
    }
    if schema.get(PREF_HOVER_HIGHLIGHT_MODE).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_HOVER_HIGHLIGHT_MODE,
                "Display",
                "Hover pre-highlight mode",
                "Highlight either the hovered object or its entire net.",
                PrefValue::String(HoverHighlightMode::default().as_str().into()),
            )
            .with_type(PrefType::Enum(vec!["object".into(), "net".into()])),
        );
    }
    if schema.get(PREF_HOVER_CARD_ENABLED).is_none() {
        let _ = schema.register(SettingDef::new(
            PREF_HOVER_CARD_ENABLED,
            "Display",
            "Hover info card",
            "Show a hover card near the cursor after 500 ms with object and rule details.",
            PrefValue::Bool(true),
        ));
    }
}

/// Live hover pre-highlight and hover card settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HoverSettings {
    pub enabled: bool,
    pub mode: HoverHighlightMode,
    pub card_enabled: bool,
    pub max_net_items: usize,
}

impl Default for HoverSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            mode: HoverHighlightMode::Object,
            card_enabled: true,
            max_net_items: DEFAULT_MAX_NET_OUTLINES,
        }
    }
}

impl HoverSettings {
    /// Read hover settings from `prefs`, falling back to defaults for missing or invalid keys.
    pub fn from_prefs(prefs: &PrefsHandle) -> Self {
        let enabled = prefs
            .get(PREF_HOVER_HIGHLIGHT_ENABLED)
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let mode = prefs
            .get(PREF_HOVER_HIGHLIGHT_MODE)
            .and_then(|v| v.as_str().and_then(|s| HoverHighlightMode::parse(s).ok()))
            .unwrap_or_default();
        let card_enabled = prefs
            .get(PREF_HOVER_CARD_ENABLED)
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        Self {
            enabled,
            mode,
            card_enabled,
            max_net_items: DEFAULT_MAX_NET_OUTLINES,
        }
    }
}

/// Thread-safe handle to live [`HoverSettings`] shared between the UI shell and [`HoverProvider`].
#[derive(Clone, Debug, Default)]
pub struct HoverSettingsHandle(Arc<Mutex<HoverSettings>>);

impl HoverSettingsHandle {
    pub fn new(settings: HoverSettings) -> Self {
        Self(Arc::new(Mutex::new(settings)))
    }

    pub fn get(&self) -> HoverSettings {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set(&self, settings: HoverSettings) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = settings;
    }

    /// Synchronise from `prefs`; returns `true` if any setting changed.
    pub fn sync_from_prefs(&self, prefs: &PrefsHandle) -> bool {
        let next = HoverSettings::from_prefs(prefs);
        let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if *guard != next {
            *guard = next;
            true
        } else {
            false
        }
    }
}

/// Concise hovered-object summary shown in the status bar and hover card (`UIG-053`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoverSummary {
    pub kind_label: String,
    pub net_or_ref: String,
    pub layer: String,
    pub dimension: String,
}

impl HoverSummary {
    /// Format a single-line status bar readout (`UIG-053`).
    pub fn status_line(&self) -> String {
        if self.net_or_ref.is_empty() {
            crate::tr!(
                "hover-status-short",
                context: "Status bar readout for hovered object without reference or net",
                kind = self.kind_label.as_str(),
                layer = self.layer.as_str(),
                dim = self.dimension.as_str()
            )
        } else {
            crate::tr!(
                "hover-status-full",
                context: "Status bar readout for hovered object with reference or net",
                kind = self.kind_label.as_str(),
                refnet = self.net_or_ref.as_str(),
                layer = self.layer.as_str(),
                dim = self.dimension.as_str()
            )
        }
    }
}

/// Per-frame hover pick, status summary, and 500 ms hover card timer (`UIG-053`, `UIG-054`).
#[derive(Clone, Debug)]
pub struct HoverTracker {
    pub target: Option<Candidate>,
    pub pointer_board: Option<Point>,
    pub pointer_screen: Option<egui::Pos2>,
    pub last_move_at: Instant,
    pub snapshot_rev: u64,
    pub summary: Option<HoverSummary>,
    pub card_rules: Option<Vec<String>>,
    pub last_card_size: Option<egui::Vec2>,
    pub owner_canvas: Option<egui::Id>,
    pub locale: String,
}

impl Default for HoverTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl HoverTracker {
    pub fn new() -> Self {
        Self {
            target: None,
            pointer_board: None,
            pointer_screen: None,
            last_move_at: Instant::now(),
            snapshot_rev: 0,
            summary: None,
            card_rules: None,
            last_card_size: None,
            owner_canvas: None,
            locale: String::new(),
        }
    }

    /// Clear hover state (e.g., when the pointer leaves the canvas).
    pub fn clear(&mut self) {
        self.target = None;
        self.pointer_board = None;
        self.pointer_screen = None;
        self.summary = None;
        self.card_rules = None;
        self.last_card_size = None;
        self.owner_canvas = None;
    }

    /// Update hover state for a specific canvas ID so an unhovered view of the same board
    /// does not clear the hover highlight owned by another view.
    #[allow(clippy::too_many_arguments)]
    pub fn update_pointer_for_canvas(
        &mut self,
        canvas_id: egui::Id,
        snapshot: &Snapshot,
        appearance: &Appearance,
        filter: &Filter,
        pointer_board: Option<Point>,
        pointer_screen: Option<egui::Pos2>,
        unit: LengthUnit,
        now: Instant,
    ) {
        if pointer_board.is_none() {
            if self.owner_canvas.is_none() || self.owner_canvas == Some(canvas_id) {
                self.clear();
            }
            return;
        }
        self.owner_canvas = Some(canvas_id);
        self.update_pointer(
            snapshot,
            appearance,
            filter,
            pointer_board,
            pointer_screen,
            unit,
            now,
        );
    }

    /// Update hover state for the current pointer position.
    ///
    /// Runs at most one bounded spatial-index pick when the pointer moves or the snapshot/appearance
    /// changes, keeping per-pointer-move cost well inside the 5 ms frame budget (`UIG-053`).
    #[allow(clippy::too_many_arguments)]
    pub fn update_pointer(
        &mut self,
        snapshot: &Snapshot,
        appearance: &Appearance,
        filter: &Filter,
        pointer_board: Option<Point>,
        pointer_screen: Option<egui::Pos2>,
        unit: LengthUnit,
        now: Instant,
    ) {
        let Some(pt) = pointer_board else {
            self.clear();
            return;
        };

        let loc = crate::i18n::locale();
        let moved_board = self.pointer_board != Some(pt);
        let moved_screen = self.pointer_screen != pointer_screen;
        let rev_changed = self.snapshot_rev != snapshot.rev;
        let locale_changed = self.locale != loc;

        if !moved_board && !moved_screen && !rev_changed && !locale_changed {
            return;
        }

        if moved_board || moved_screen {
            self.last_move_at = now;
        }

        self.pointer_board = Some(pt);
        self.pointer_screen = pointer_screen;
        self.snapshot_rev = snapshot.rev;
        self.locale = loc;

        let next_target = pick(pt, DEFAULT_HOVER_PICK_RADIUS_NM, filter, appearance, snapshot)
            .into_iter()
            .next();

        let target_changed =
            next_target.as_ref().map(|c| c.id) != self.target.as_ref().map(|c| c.id);
        if target_changed || rev_changed || locale_changed {
            self.card_rules = None;
            if target_changed {
                self.last_card_size = None;
            }
            self.summary = next_target
                .as_ref()
                .map(|c| summarize_candidate(&snapshot.board, c, unit));
            self.target = next_target;
        }
    }

    /// Returns `true` when the hover card should be displayed at `now` (`UIG-053`, `UIG-054`).
    pub fn should_show_card(&self, settings: HoverSettings, now: Instant) -> bool {
        settings.card_enabled
            && self.target.is_some()
            && self.summary.is_some()
            && now.saturating_duration_since(self.last_move_at) >= HOVER_CARD_DELAY
    }

    /// Remaining duration until the 500 ms hover card delay expires, if waiting.
    pub fn time_until_card(&self, settings: HoverSettings, now: Instant) -> Option<Duration> {
        if !settings.card_enabled || self.target.is_none() || self.summary.is_none() {
            return None;
        }
        let elapsed = now.saturating_duration_since(self.last_move_at);
        if elapsed >= HOVER_CARD_DELAY {
            None
        } else {
            Some(HOVER_CARD_DELAY - elapsed)
        }
    }

    /// Lazily compute and cache the applicable rule lines for the hovered object (`UIG-053`).
    pub fn ensure_card_rules(&mut self, snapshot: &Snapshot, unit: LengthUnit) -> &[String] {
        if self.card_rules.is_none() {
            let pointer_board = self.pointer_board;
            let rules = self
                .target
                .as_ref()
                .map(|c| resolve_candidate_rules(snapshot, c, pointer_board, unit))
                .unwrap_or_default();
            self.card_rules = Some(rules);
        }
        self.card_rules.as_deref().unwrap_or(&[])
    }
}

/// Shared handle to [`HoverTracker`] for synchronizing canvas picking, status bar, and overlays.
#[derive(Clone, Debug, Default)]
pub struct HoverTrackerHandle(Arc<Mutex<HoverTracker>>);

impl HoverTrackerHandle {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_lock<R>(&self, f: impl FnOnce(&mut HoverTracker) -> R) -> R {
        let mut guard = self.0.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut guard)
    }
}

/// Pivot-anchored placement for the hover card (`UIG-054`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoverCardAnchor {
    pub anchor: egui::Pos2,
    pub pivot: egui::Align2,
}

/// Compute a pivot-anchored hover card placement inside `canvas_rect` so the card grows away
/// from `cursor` regardless of its rendered width or height (`UIG-054`).
pub fn place_hover_card_anchor(
    cursor: egui::Pos2,
    card_size_hint: egui::Vec2,
    canvas_rect: egui::Rect,
) -> HoverCardAnchor {
    let flip_x = cursor.x + CARD_OFFSET_PX + card_size_hint.x > canvas_rect.right()
        && (cursor.x - canvas_rect.left()) >= (canvas_rect.right() - cursor.x);
    let flip_y = cursor.y + CARD_OFFSET_PX + card_size_hint.y > canvas_rect.bottom()
        && (cursor.y - canvas_rect.top()) >= (canvas_rect.bottom() - cursor.y);

    let (x, h_align) = if flip_x {
        (
            (cursor.x - CARD_OFFSET_PX).max(canvas_rect.left()),
            egui::Align::RIGHT,
        )
    } else {
        (
            (cursor.x + CARD_OFFSET_PX).min(canvas_rect.right()),
            egui::Align::LEFT,
        )
    };

    let (y, v_align) = if flip_y {
        (
            (cursor.y - CARD_OFFSET_PX).max(canvas_rect.top()),
            egui::Align::BOTTOM,
        )
    } else {
        (
            (cursor.y + CARD_OFFSET_PX).min(canvas_rect.bottom()),
            egui::Align::TOP,
        )
    };

    HoverCardAnchor {
        anchor: egui::pos2(x, y),
        pivot: egui::Align2([h_align, v_align]),
    }
}

/// Compute the rendered rectangle of a pivot-anchored hover card given its `actual_size` (`UIG-054`).
pub fn hover_card_rect(placement: HoverCardAnchor, actual_size: egui::Vec2) -> egui::Rect {
    let min_x = match placement.pivot.x() {
        egui::Align::LEFT => placement.anchor.x,
        egui::Align::Center => placement.anchor.x - actual_size.x * 0.5,
        egui::Align::RIGHT => placement.anchor.x - actual_size.x,
    };
    let min_y = match placement.pivot.y() {
        egui::Align::TOP => placement.anchor.y,
        egui::Align::Center => placement.anchor.y - actual_size.y * 0.5,
        egui::Align::BOTTOM => placement.anchor.y - actual_size.y,
    };
    egui::Rect::from_min_size(egui::pos2(min_x, min_y), actual_size)
}

/// Compute a hover card top-left position inside `canvas_rect` that never covers `cursor` (`UIG-054`).
pub fn place_hover_card_pos(
    cursor: egui::Pos2,
    card_size: egui::Vec2,
    canvas_rect: egui::Rect,
) -> egui::Pos2 {
    let placement = place_hover_card_anchor(cursor, card_size, canvas_rect);
    let rect = hover_card_rect(placement, card_size);
    egui::pos2(
        rect.min.x.max(canvas_rect.left()),
        rect.min.y.max(canvas_rect.top()),
    )
}

/// Draw the non-focusable hover card near `pointer_screen` when `HoverTracker::should_show_card`
/// is true (`UIG-053`, `UIG-054`).
#[allow(clippy::too_many_arguments)]
pub fn show_hover_card(
    ctx: &egui::Context,
    canvas_rect: egui::Rect,
    tracker: &mut HoverTracker,
    snapshot: &Snapshot,
    unit: LengthUnit,
    settings: HoverSettings,
    tokens: &Tokens,
    now: Instant,
) {
    if !tracker.should_show_card(settings, now) {
        return;
    }
    let Some(cursor) = tracker.pointer_screen else {
        return;
    };
    let Some(summary) = tracker.summary.clone() else {
        return;
    };
    let rules = tracker.ensure_card_rules(snapshot, unit).to_vec();
    let size_hint = tracker
        .last_card_size
        .unwrap_or_else(|| egui::vec2(ESTIMATED_CARD_WIDTH_PX, ESTIMATED_CARD_HEIGHT_PX));
    let placement = place_hover_card_anchor(cursor, size_hint, canvas_rect);

    let area_resp = egui::Area::new(egui::Id::unique("ticad_hover_card"))
        .order(egui::Order::Tooltip)
        .pivot(placement.pivot)
        .fixed_pos(placement.anchor)
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(tokens.bg_tooltip)
                .stroke(egui::Stroke::new(1.0, tokens.border_control))
                .corner_radius(tokens.radius)
                .inner_margin(tokens.space_m)
                .show(ui, |ui| {
                    ui.set_max_width(ESTIMATED_CARD_WIDTH_PX);
                    let title = if summary.net_or_ref.is_empty() {
                        summary.kind_label.clone()
                    } else {
                        format!("{} — {}", summary.kind_label, summary.net_or_ref)
                    };
                    ui.label(
                        egui::RichText::new(title)
                            .font(tokens.text_body.clone())
                            .color(tokens.fg_text),
                    );
                    let layer_line = crate::tr!(
                        "hover-card-layer",
                        context: "Layer line in the hover card",
                        layer = summary.layer.as_str()
                    );
                    ui.label(
                        egui::RichText::new(layer_line)
                            .font(tokens.text_small.clone())
                            .color(tokens.fg_inactive),
                    );
                    let dim_line = crate::tr!(
                        "hover-card-dim",
                        context: "Dimension line in the hover card",
                        dim = summary.dimension.as_str()
                    );
                    ui.label(
                        egui::RichText::new(dim_line)
                            .font(tokens.text_small.clone())
                            .color(tokens.fg_inactive),
                    );
                    for rule in &rules {
                        ui.label(
                            egui::RichText::new(rule)
                                .font(tokens.text_small.clone())
                                .color(tokens.accent),
                        );
                    }
                });
        });
    tracker.last_card_size = Some(area_resp.response.rect.size());
}

#[derive(Clone, PartialEq)]
struct NetHoverWorkerKey {
    rev: u64,
    board_ptr: usize,
    net: NetId,
    cursor: Point,
    visible: Option<(Nm, Nm, Nm, Nm)>,
    max_items: usize,
    color: OverlayColor,
}

/// Canvas overlay provider that outlines the hovered object or its net (`REQ_UI_133`, `UIG-049`).
#[derive(Clone)]
pub struct HoverProvider {
    settings: HoverSettingsHandle,
    tracker: Option<HoverTrackerHandle>,
    appearance: Option<AppearanceHandle>,
    worker: Arc<crate::overlays::OverlayWorker<NetHoverWorkerKey>>,
}

impl std::fmt::Debug for HoverProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HoverProvider")
            .field("settings", &self.settings)
            .finish()
    }
}

impl Default for HoverProvider {
    fn default() -> Self {
        Self {
            settings: HoverSettingsHandle::default(),
            tracker: None,
            appearance: None,
            worker: Arc::new(crate::overlays::OverlayWorker::new()),
        }
    }
}

impl HoverProvider {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_handle(settings: HoverSettingsHandle) -> Self {
        Self {
            settings,
            tracker: None,
            appearance: None,
            worker: Arc::new(crate::overlays::OverlayWorker::new()),
        }
    }

    pub fn with_shared(
        settings: HoverSettingsHandle,
        tracker: HoverTrackerHandle,
        appearance: AppearanceHandle,
    ) -> Self {
        Self {
            settings,
            tracker: Some(tracker),
            appearance: Some(appearance),
            worker: Arc::new(crate::overlays::OverlayWorker::new()),
        }
    }

    fn fallback_pick(
        &self,
        snapshot: &Snapshot,
        editor: &EditorState,
        view: &View,
        point: Point,
    ) -> Option<Candidate> {
        let app = self
            .appearance
            .as_ref()
            .map(|a| a.get())
            .unwrap_or_else(|| appearance_from_view(view));
        let filter = editor.select_filter().get();
        pick(point, DEFAULT_HOVER_PICK_RADIUS_NM, &filter, &app, snapshot)
            .into_iter()
            .next()
    }
}

impl OverlayProvider for HoverProvider {
    fn set_wake(&self, wake: Arc<dyn Fn() + Send + Sync>) {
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
        let settings = self.settings.get();
        if !settings.enabled {
            return;
        }
        let Some(cursor) = editor.cursor() else {
            return;
        };

        let candidate = if let Some(t) = &self.tracker {
            enum CachedPick {
                Cleared,
                Hit(Option<Candidate>),
                Miss,
            }
            let cached = t.with_lock(|tr| {
                if tr.pointer_board.is_none() {
                    CachedPick::Cleared
                } else if tr.snapshot_rev == snapshot.rev && tr.pointer_board == Some(cursor.raw) {
                    CachedPick::Hit(tr.target.clone())
                } else {
                    CachedPick::Miss
                }
            });
            match cached {
                CachedPick::Cleared | CachedPick::Hit(None) => return,
                CachedPick::Hit(Some(c)) => c,
                CachedPick::Miss => {
                    let Some(c) = self.fallback_pick(snapshot, editor, view, cursor.raw) else {
                        return;
                    };
                    c
                }
            }
        } else {
            let Some(c) = self.fallback_pick(snapshot, editor, view, cursor.raw) else {
                return;
            };
            c
        };

        let color: OverlayColor = OverlayToken::Hover.into();
        let board = &snapshot.board;
        let visible = view_visible_rect(view);

        match settings.mode {
            HoverHighlightMode::Object => {
                emit_item_outline(board, candidate.id, color, out);
            }
            HoverHighlightMode::Net => {
                if let Some(net) = item_net(board, candidate.id)
                    && net.0 != 0
                {
                    let board_items = board.tracks.len()
                        + board.vias.len()
                        + board.footprints.len()
                        + board.zones.len();
                    if board_items <= 1024 {
                        emit_net_outlines(
                            board,
                            net,
                            cursor.raw,
                            visible,
                            settings.max_net_items,
                            color,
                            out,
                            true,
                        );
                    } else {
                        let key = NetHoverWorkerKey {
                            rev: snapshot.rev,
                            board_ptr: Arc::as_ptr(&snapshot.board) as usize,
                            net,
                            cursor: cursor.raw,
                            visible: visible
                                .as_ref()
                                .map(|r| (r.min.x, r.min.y, r.max.x, r.max.y)),
                            max_items: settings.max_net_items,
                            color,
                        };
                        let snap_clone = snapshot.clone();
                        let cursor_raw = cursor.raw;
                        let max_items = settings.max_net_items;
                        if let Some(cached) = self.worker.get_or_request_matching(
                            key,
                            |prev_key| prev_key.net == net,
                            move || {
                                let mut list = OverlayList::new();
                                emit_net_outlines(
                                    &snap_clone.board,
                                    net,
                                    cursor_raw,
                                    visible,
                                    max_items,
                                    color,
                                    &mut list,
                                    false,
                                );
                                list
                            },
                        ) {
                            out.primitives.extend(cached.primitives);
                        } else {
                            emit_item_outline(board, candidate.id, color, out);
                        }
                    }
                } else {
                    emit_item_outline(board, candidate.id, color, out);
                }
            }
        }
    }
}

fn appearance_from_view(view: &View) -> Appearance {
    let mut app = Appearance::default();
    if !view.layers.is_empty() {
        for layer_id in ticad_model::LayerSet(u128::MAX).iter() {
            app.set_layer_visible(layer_id, false);
        }
        for (sl, _) in &view.layers {
            if let SceneLayer::Board(id) = sl {
                app.set_layer_visible(*id, true);
            }
        }
    }
    app
}

fn item_net(board: &Board, id: ItemId) -> Option<NetId> {
    match board.item(id)? {
        Item::Track(t) => Some(t.net),
        Item::Via(v) => Some(v.net),
        Item::Pad(p) => Some(p.net),
        Item::Zone(z) => Some(z.net),
        _ => None,
    }
}

fn view_visible_rect(view: &View) -> Option<Rect> {
    if !view.size_mm.0.is_finite()
        || !view.size_mm.1.is_finite()
        || view.size_mm.0 <= 0.0
        || view.size_mm.1 <= 0.0
    {
        return None;
    }
    let hx = view.size_mm.0 * 0.5;
    let hy = view.size_mm.1 * 0.5;
    let min_x = ((view.center_mm.0 - hx) * 1_000_000.0).floor() as Nm;
    let max_x = ((view.center_mm.0 + hx) * 1_000_000.0).ceil() as Nm;
    let min_y = ((view.center_mm.1 - hy) * 1_000_000.0).floor() as Nm;
    let max_y = ((view.center_mm.1 + hy) * 1_000_000.0).ceil() as Nm;
    Some(Rect::from_points(
        Point::new(min_x, min_y),
        Point::new(max_x, max_y),
    ))
}

fn rect_dist_sq(r: &Rect, p: Point) -> i128 {
    let dx = if p.x < r.min.x {
        (r.min.x - p.x) as i128
    } else if p.x > r.max.x {
        (p.x - r.max.x) as i128
    } else {
        0
    };
    let dy = if p.y < r.min.y {
        (r.min.y - p.y) as i128
    } else if p.y > r.max.y {
        (p.y - r.max.y) as i128
    } else {
        0
    };
    dx * dx + dy * dy
}

fn zone_bbox(outline: &[Vec<Point>]) -> Rect {
    let mut bb = Rect::EMPTY;
    for ring in outline {
        for pt in ring {
            bb = bb.union(&Rect::from_points(*pt, *pt));
        }
    }
    bb
}

enum NetOutlineItem<'a> {
    Track(&'a Track),
    Via(&'a ticad_model::board::Via),
    Pad(&'a Pad),
    Zone(&'a ticad_model::board::Zone),
}

#[allow(clippy::too_many_arguments)]
fn emit_net_outlines(
    board: &Board,
    net: NetId,
    cursor: Point,
    visible: Option<Rect>,
    max_items: usize,
    color: OverlayColor,
    out: &mut OverlayList,
    record_ui: bool,
) {
    if max_items == 0 {
        return;
    }
    let mut candidates: Vec<(i128, NetOutlineItem<'_>)> = Vec::new();

    for t in &board.tracks {
        if record_ui {
            crate::latency::record_ui_item_visit(1);
        }
        if t.net != net {
            continue;
        }
        let bb = track_bbox(t);
        if visible.as_ref().is_some_and(|v| !bb.intersects(v)) {
            continue;
        }
        candidates.push((rect_dist_sq(&bb, cursor), NetOutlineItem::Track(t)));
    }

    for v in &board.vias {
        if record_ui {
            crate::latency::record_ui_item_visit(1);
        }
        if v.net != net {
            continue;
        }
        let r = v.size / 2;
        let bb = Rect::from_points(
            Point::new(v.pos.x - r, v.pos.y - r),
            Point::new(v.pos.x + r, v.pos.y + r),
        );
        if visible.as_ref().is_some_and(|vis| !bb.intersects(vis)) {
            continue;
        }
        candidates.push((rect_dist_sq(&bb, cursor), NetOutlineItem::Via(v)));
    }

    for fp in board.footprints.iter() {
        if record_ui {
            crate::latency::record_ui_item_visit(1);
        }
        for p in &fp.pads {
            if p.net != net {
                continue;
            }
            let bb = pad_bbox(p);
            if visible.as_ref().is_some_and(|v| !bb.intersects(v)) {
                continue;
            }
            candidates.push((rect_dist_sq(&bb, cursor), NetOutlineItem::Pad(p)));
        }
    }

    for z in &board.zones {
        if record_ui {
            crate::latency::record_ui_item_visit(1);
        }
        if z.net != net || z.outline.is_empty() {
            continue;
        }
        let bb = zone_bbox(&z.outline);
        if visible.as_ref().is_some_and(|v| !bb.intersects(v)) {
            continue;
        }
        candidates.push((rect_dist_sq(&bb, cursor), NetOutlineItem::Zone(z)));
    }

    if candidates.len() > max_items {
        candidates.select_nth_unstable_by_key(max_items, |(d, _)| *d);
        candidates.truncate(max_items);
    }

    for (_, item) in candidates {
        match item {
            NetOutlineItem::Track(t) => emit_track_outline(t, color, out),
            NetOutlineItem::Via(v) => out.circle(
                (to_mm(v.pos.x), to_mm(v.pos.y)),
                to_mm(v.size) * 0.5,
                Some(color),
                None,
                HOVER_STROKE_WIDTH_PX,
                HOVER_STROKE_PATTERN,
            ),
            NetOutlineItem::Pad(p) => emit_pad_outline(p, color, out),
            NetOutlineItem::Zone(z) => {
                if let Some(ring) = z.outline.first() {
                    emit_poly_outline(ring, color, out);
                }
            }
        }
    }
}

pub(crate) fn emit_item_outline(board: &Board, id: ItemId, color: OverlayColor, out: &mut OverlayList) {
    let Some(item) = board.item(id) else {
        return;
    };
    match item {
        Item::WireBond(w) => {
            if let Some((a, b)) = w.endpoints(board) {
                out.line(
                    (to_mm(a.x), to_mm(a.y)),
                    (to_mm(b.x), to_mm(b.y)),
                    color,
                    HOVER_STROKE_WIDTH_PX,
                    HOVER_STROKE_PATTERN,
                );
            }
        }
        Item::Track(t) => emit_track_outline(&t, color, out),
        Item::Via(v) => out.circle(
            (to_mm(v.pos.x), to_mm(v.pos.y)),
            to_mm(v.size) * 0.5,
            Some(color),
            None,
            HOVER_STROKE_WIDTH_PX,
            HOVER_STROKE_PATTERN,
        ),
        Item::Pad(p) => emit_pad_outline(&p, color, out),
        Item::Footprint(fp) => {
            let bb = footprint_bbox(&fp);
            if !bb.is_empty() {
                emit_rect_outline(bb, color, out);
            }
        }
        Item::Zone(z) => {
            if let Some(ring) = z.outline.first() {
                emit_poly_outline(ring, color, out);
            }
        }
        Item::Area(a) => {
            if let Some(area) = board.areas().into_iter().find(|cand| cand.uuid == a.uuid)
                && let Some(ring) = area.outline.first()
            {
                emit_poly_outline(ring, color, out);
            }
        }
        Item::Graphic(g) => emit_rect_outline(graphic_bbox(&g), color, out),
        Item::Text(t) => {
            let h = t.size.0.max(250_000);
            let w = (t.text.chars().count().max(1) as i64) * h * 6 / 10;
            let bb = Rect::from_points(
                Point::new(t.at.x - w / 2, t.at.y - h / 2),
                Point::new(t.at.x + w / 2, t.at.y + h / 2),
            );
            emit_rect_outline(bb, color, out);
        }
        Item::Dimension(d) => {
            let layout = d.layout(board);
            let mut bb = Rect::EMPTY;
            for (a, b) in &layout.lines {
                bb = bb.union(&Rect::from_points(*a, *b));
            }
            if !bb.is_empty() {
                emit_rect_outline(bb, color, out);
            }
        }
        Item::Barcode(b) => {
            let r = (b.height / 2).max(250_000);
            let bb = Rect::from_points(
                Point::new(b.at.x - r, b.at.y - r),
                Point::new(b.at.x + r, b.at.y + r),
            );
            emit_rect_outline(bb, color, out);
        }
        _ => {}
    }
}

pub(crate) fn emit_rect_outline(bb: Rect, color: OverlayColor, out: &mut OverlayList) {
    if bb.is_empty() {
        return;
    }
    out.rect(
        (to_mm(bb.min.x), to_mm(bb.min.y)),
        (to_mm(bb.max.x), to_mm(bb.max.y)),
        Some(color),
        None,
        HOVER_STROKE_WIDTH_PX,
        HOVER_STROKE_PATTERN,
    );
}

fn emit_poly_outline(pts: &[Point], color: OverlayColor, out: &mut OverlayList) {
    if pts.len() < 2 {
        return;
    }
    let pts_mm: Vec<(f64, f64)> = pts.iter().map(|p| (to_mm(p.x), to_mm(p.y))).collect();
    out.polyline(
        pts_mm,
        true,
        color,
        HOVER_STROKE_WIDTH_PX,
        HOVER_STROKE_PATTERN,
    );
}

fn emit_pad_outline(pad: &Pad, color: OverlayColor, out: &mut OverlayList) {
    if matches!(pad.shape, PadShape::Circle) {
        let r = to_mm(pad.size.0.max(pad.size.1)) * 0.5;
        out.circle(
            (to_mm(pad.pos.x), to_mm(pad.pos.y)),
            r,
            Some(color),
            None,
            HOVER_STROKE_WIDTH_PX,
            HOVER_STROKE_PATTERN,
        );
        return;
    }
    let hx = to_mm(pad.size.0) * 0.5;
    let hy = to_mm(pad.size.1) * 0.5;
    let cx = to_mm(pad.pos.x);
    let cy = to_mm(pad.pos.y);
    let rad = pad.angle.to_radians();
    let (s, c) = rad.sin_cos();
    let corners = [(-hx, -hy), (hx, -hy), (hx, hy), (-hx, hy)]
        .into_iter()
        .map(|(lx, ly)| (cx + lx * c - ly * s, cy + lx * s + ly * c))
        .collect();
    out.polyline(
        corners,
        true,
        color,
        HOVER_STROKE_WIDTH_PX,
        HOVER_STROKE_PATTERN,
    );
}

fn arc_params(start: Point, mid: Point, end: Point) -> Option<(f64, f64, f64, f64, f64)> {
    let (cx, cy, r) = arc_center(start, mid, end)?;
    let a0 = (start.y as f64 - cy).atan2(start.x as f64 - cx);
    let a1 = (end.y as f64 - cy).atan2(end.x as f64 - cx);
    let cross = (mid.x as f64 - start.x as f64) * (end.y as f64 - start.y as f64)
        - (mid.y as f64 - start.y as f64) * (end.x as f64 - start.x as f64);
    let mut sweep = a1 - a0;
    if cross >= 0.0 && sweep < 0.0 {
        sweep += 2.0 * PI;
    } else if cross < 0.0 && sweep > 0.0 {
        sweep -= 2.0 * PI;
    }
    Some((cx, cy, r, a0, sweep))
}

fn emit_track_outline(track: &Track, color: OverlayColor, out: &mut OverlayList) {
    let half_w = to_mm(track.width) * 0.5;
    match track.geom {
        TrackGeom::Segment { a, b } => {
            let ax = to_mm(a.x);
            let ay = to_mm(a.y);
            let bx = to_mm(b.x);
            let by = to_mm(b.y);
            let dx = bx - ax;
            let dy = by - ay;
            let len = dx.hypot(dy);
            if len < 1e-6 {
                out.circle(
                    (ax, ay),
                    half_w,
                    Some(color),
                    None,
                    HOVER_STROKE_WIDTH_PX,
                    HOVER_STROKE_PATTERN,
                );
                return;
            }
            let nx = -dy / len * half_w;
            let ny = dx / len * half_w;
            let pts = vec![
                (ax + nx, ay + ny),
                (bx + nx, by + ny),
                (bx - nx, by - ny),
                (ax - nx, ay - ny),
            ];
            out.polyline(
                pts,
                true,
                color,
                HOVER_STROKE_WIDTH_PX,
                HOVER_STROKE_PATTERN,
            );
        }
        TrackGeom::Arc { start, mid, end } => {
            if let Some((cx, cy, r, a0, sweep)) = arc_params(start, mid, end) {
                let cx_mm = cx / 1_000_000.0;
                let cy_mm = cy / 1_000_000.0;
                let r_mm = r / 1_000_000.0;
                let mut pts = Vec::with_capacity(ARC_STEPS + 1);
                for i in 0..=ARC_STEPS {
                    let ang = a0 + sweep * (i as f64 / ARC_STEPS as f64);
                    pts.push((cx_mm + r_mm * ang.cos(), cy_mm + r_mm * ang.sin()));
                }
                out.polyline(
                    pts,
                    false,
                    color,
                    HOVER_STROKE_WIDTH_PX,
                    HOVER_STROKE_PATTERN,
                );
            } else {
                let bb = track_bbox(track);
                emit_rect_outline(bb, color, out);
            }
        }
    }
}

fn footprint_bbox(fp: &Footprint) -> Rect {
    let mut bb = Rect::EMPTY;
    for p in &fp.pads {
        bb = bb.union(&pad_bbox(p));
    }
    for g in &fp.graphics {
        bb = bb.union(&graphic_bbox(g));
    }
    bb
}

fn net_display_name(board: &Board, net: NetId) -> String {
    if net.0 == 0 {
        return String::new();
    }
    let name = board.net_name(net);
    if name.is_empty() {
        format!("Net {}", net.0)
    } else {
        name.to_owned()
    }
}

fn layer_pair_label(board: &Board, layers: &ticad_model::LayerSet, fallback: LayerId) -> String {
    let names: Vec<String> = layers
        .iter()
        .map(|id| crate::panels::layers::layer_display_name(board, id))
        .collect();
    match names.len() {
        0 => crate::panels::layers::layer_display_name(board, fallback),
        1 => names[0].clone(),
        _ => format!("{}–{}", names[0], names[names.len() - 1]),
    }
}

fn summarize_candidate(board: &Board, c: &Candidate, unit: LengthUnit) -> HoverSummary {
    let kind_label = item_kind_label(c.kind);
    let layer = crate::panels::layers::layer_display_name(board, c.layer);

    let Some(item) = board.item(c.id) else {
        return HoverSummary {
            kind_label,
            net_or_ref: String::new(),
            layer,
            dimension: String::new(),
        };
    };

    match item {
        Item::WireBond(w) => HoverSummary {
            kind_label,
            net_or_ref: board.net_name(w.net).to_owned(),
            layer,
            dimension: format_length_readout(w.diameter, unit),
        },
        Item::Track(t) => {
            let len_nm = match t.geom {
                TrackGeom::Segment { a, b } => {
                    ((b.x - a.x) as f64).hypot((b.y - a.y) as f64).round() as Nm
                }
                TrackGeom::Arc { start, mid, end } => {
                    if let Some((_, _, r, _, sweep)) = arc_params(start, mid, end) {
                        (r * sweep.abs()).round() as Nm
                    } else {
                        ((end.x - start.x) as f64)
                            .hypot((end.y - start.y) as f64)
                            .round() as Nm
                    }
                }
            };
            HoverSummary {
                kind_label,
                net_or_ref: net_display_name(board, t.net),
                layer: crate::panels::layers::layer_display_name(board, t.layer),
                dimension: format!(
                    "W {} · L {}",
                    format_length_readout(t.width, unit),
                    format_length_readout(len_nm, unit)
                ),
            }
        }
        Item::Via(v) => HoverSummary {
            kind_label,
            net_or_ref: net_display_name(board, v.net),
            layer: format!(
                "{}–{}",
                crate::panels::layers::layer_display_name(board, v.layers.0),
                crate::panels::layers::layer_display_name(board, v.layers.1)
            ),
            dimension: format!(
                "Ø {} / {}",
                format_length_readout(v.size, unit),
                format_length_readout(v.drill, unit)
            ),
        },
        Item::Pad(p) => {
            let fp_ref = board
                .footprints
                .nth(c.id.index as usize)
                .map(|fp| fp.reference.as_str())
                .unwrap_or("");
            let net = net_display_name(board, p.net);
            let net_or_ref = match (fp_ref.is_empty(), net.is_empty()) {
                (false, false) => format!("{fp_ref}.{} ({net})", p.number),
                (false, true) => format!("{fp_ref}.{}", p.number),
                (true, false) => format!("{} ({net})", p.number),
                (true, true) => p.number.clone(),
            };
            HoverSummary {
                kind_label,
                net_or_ref,
                layer: layer_pair_label(board, &p.layers, c.layer),
                dimension: format_size_readout(p.size.0, p.size.1, unit),
            }
        }
        Item::Footprint(fp) => {
            let bb = footprint_bbox(&fp);
            let dim = if bb.is_empty() {
                format!("{} pads", fp.pads.len())
            } else {
                format_size_readout(bb.width(), bb.height(), unit)
            };
            HoverSummary {
                kind_label,
                net_or_ref: fp.reference.clone(),
                layer: crate::panels::layers::layer_display_name(board, fp.layer),
                dimension: dim,
            }
        }
        Item::Zone(z) => {
            let mut bb = Rect::EMPTY;
            for ring in &z.outline {
                for pt in ring {
                    bb = bb.union(&Rect::from_points(*pt, *pt));
                }
            }
            HoverSummary {
                kind_label,
                net_or_ref: net_display_name(board, z.net),
                layer: layer_pair_label(board, &z.layers, c.layer),
                dimension: if bb.is_empty() {
                    String::new()
                } else {
                    format_size_readout(bb.width(), bb.height(), unit)
                },
            }
        }
        Item::Area(a) => {
            let area = board.areas().into_iter().find(|cand| cand.uuid == a.uuid);
            let mut bb = Rect::EMPTY;
            if let Some(ar) = &area {
                for ring in &ar.outline {
                    for pt in ring {
                        bb = bb.union(&Rect::from_points(*pt, *pt));
                    }
                }
            }
            HoverSummary {
                kind_label,
                net_or_ref: area.as_ref().map(|ar| ar.name.clone()).unwrap_or_default(),
                layer: area
                    .as_ref()
                    .map(|ar| layer_pair_label(board, &ar.layers, c.layer))
                    .unwrap_or(layer),
                dimension: if bb.is_empty() {
                    String::new()
                } else {
                    format_size_readout(bb.width(), bb.height(), unit)
                },
            }
        }
        Item::Text(t) => HoverSummary {
            kind_label,
            net_or_ref: t.text.lines().next().unwrap_or("").to_owned(),
            layer: crate::panels::layers::layer_display_name(board, t.layer),
            dimension: format_length_readout(t.size.0, unit),
        },
        Item::Graphic(g) => {
            let bb = graphic_bbox(&g);
            HoverSummary {
                kind_label,
                net_or_ref: String::new(),
                layer: crate::panels::layers::layer_display_name(board, g.layer),
                dimension: format_size_readout(bb.width(), bb.height(), unit),
            }
        }
        Item::Dimension(d) => {
            let layout = d.layout(board);
            HoverSummary {
                kind_label,
                net_or_ref: String::new(),
                layer: crate::panels::layers::layer_display_name(board, d.layer),
                dimension: layout
                    .texts
                    .first()
                    .map(|(_, text)| text.clone())
                    .unwrap_or_default(),
            }
        }
        Item::Barcode(b) => HoverSummary {
            kind_label,
            net_or_ref: b.content.clone(),
            layer: crate::panels::layers::layer_display_name(board, b.layer),
            dimension: format_length_readout(b.height, unit),
        },
        _ => HoverSummary {
            kind_label,
            net_or_ref: String::new(),
            layer,
            dimension: String::new(),
        },
    }
}

pub(crate) fn item_kind_label(kind: ItemKind) -> String {
    match kind {
        ItemKind::Track => crate::tr!("hover-kind-track", context: "Hovered item kind: track"),
        ItemKind::Via => crate::tr!("hover-kind-via", context: "Hovered item kind: via"),
        ItemKind::Pad => crate::tr!("hover-kind-pad", context: "Hovered item kind: pad"),
        ItemKind::Footprint => {
            crate::tr!("hover-kind-footprint", context: "Hovered item kind: footprint")
        }
        ItemKind::Zone => crate::tr!("hover-kind-zone", context: "Hovered item kind: copper zone"),
        ItemKind::WireBond => {
            crate::tr!("hover-kind-wire-bond", context: "Hovered item kind: wire bond")
        }
        ItemKind::Area => crate::tr!("hover-kind-area", context: "Hovered item kind: rule area"),
        ItemKind::Text => crate::tr!("hover-kind-text", context: "Hovered item kind: text"),
        ItemKind::Graphic => {
            crate::tr!("hover-kind-graphic", context: "Hovered item kind: graphic")
        }
        ItemKind::Dimension => {
            crate::tr!("hover-kind-dimension", context: "Hovered item kind: dimension")
        }
        ItemKind::Barcode => {
            crate::tr!("hover-kind-barcode", context: "Hovered item kind: barcode")
        }
        _ => crate::tr!("hover-kind-object", context: "Hovered item kind: generic object"),
    }
}

fn candidate_matches_item_ref(board: &Board, id: ItemId, item_ref: ticad_geom::ItemRef) -> bool {
    match (id.kind, item_ref) {
        (ItemKind::Track, ticad_geom::ItemRef::Track(i)) => i == id.index,
        (ItemKind::Via, ticad_geom::ItemRef::Via(i)) => i == id.index,
        (ItemKind::Zone, ticad_geom::ItemRef::ZoneFill { zone, .. }) => zone == id.index,
        (ItemKind::Pad, ticad_geom::ItemRef::Pad { fp, pad }) => {
            let Some(Item::Pad(target)) = board.item(id) else {
                return false;
            };
            board
                .footprints
                .nth(fp as usize)
                .and_then(|f| f.pads.get(pad as usize))
                .is_some_and(|p| p.uuid == target.uuid)
        }
        _ => false,
    }
}

fn candidate_query_rect(board: &Board, c: &Candidate, pointer_board: Option<Point>) -> Rect {
    if let Some(item) = board.item(c.id) {
        let bb = match item {
            Item::Track(t) => track_bbox(&t),
            Item::Via(v) => {
                let r = v.size / 2;
                Rect::from_points(
                    Point::new(v.pos.x - r, v.pos.y - r),
                    Point::new(v.pos.x + r, v.pos.y + r),
                )
            }
            Item::Pad(p) => pad_bbox(&p),
            Item::Zone(z) => zone_bbox(&z.outline),
            _ => Rect::EMPTY,
        };
        if !bb.is_empty() {
            return bb.inflate(1);
        }
    }
    let pt = pointer_board.unwrap_or(Point::new(0, 0));
    Rect::from_points(pt, pt).inflate(DEFAULT_HOVER_PICK_RADIUS_NM)
}

fn find_copper_item<'a>(
    board: &Board,
    copper: &'a ticad_geom::CopperIndex,
    item_index: Option<&ticad_geom::ItemIndex>,
    c: &Candidate,
    pointer_board: Option<Point>,
) -> Option<&'a ticad_geom::CopperItem> {
    let query_rect = candidate_query_rect(board, c, pointer_board);
    if let Some(idx) = item_index {
        let copper_count = idx.copper_count();
        for item_idx in idx.query(c.layer, &query_rect) {
            if (item_idx as usize) < copper_count {
                let cit = &copper.items[item_idx as usize];
                if candidate_matches_item_ref(board, c.id, cit.item) {
                    return Some(cit);
                }
            }
        }
        return None;
    }

    let mut entries = Vec::new();
    copper.query(c.layer, &query_rect, &mut entries);
    for (item_idx, _) in entries {
        if let Some(cit) = copper.items.get(item_idx as usize)
            && candidate_matches_item_ref(board, c.id, cit.item)
        {
            return Some(cit);
        }
    }
    None
}

fn direct_copper_ref(board: &Board, id: ItemId) -> Option<(ticad_geom::ItemRef, NetId)> {
    match board.item(id)? {
        Item::Track(t) => Some((ticad_geom::ItemRef::Track(id.index), t.net)),
        Item::Via(v) => Some((ticad_geom::ItemRef::Via(id.index), v.net)),
        Item::Zone(z) => Some((
            ticad_geom::ItemRef::ZoneFill {
                zone: id.index,
                fill: 0,
            },
            z.net,
        )),
        Item::Pad(p) => Some((
            ticad_geom::ItemRef::Pad {
                fp: id.index,
                pad: id.sub,
            },
            p.net,
        )),
        _ => None,
    }
}

fn resolve_candidate_rules(
    snapshot: &Snapshot,
    c: &Candidate,
    pointer_board: Option<Point>,
    unit: LengthUnit,
) -> Vec<String> {
    let mut lines = Vec::new();
    let board = &snapshot.board;
    let resolver = Resolver::new(board);

    let item_index = snapshot
        .stage(ticad_engine::pipeline::index::KEY)
        .and_then(|v| v.clone().downcast::<ticad_geom::ItemIndex>().ok());
    let copper_arc = item_index
        .as_ref()
        .map(|idx| idx.copper_arc())
        .or_else(|| snapshot.index().cloned());

    let clr_opt = if let Some(copper) = copper_arc.as_deref() {
        find_copper_item(board, copper, item_index.as_deref(), c, pointer_board)
            .map(|cit| resolver.clearance_bound(board, copper_subject(cit)))
    } else {
        direct_copper_ref(board, c.id).map(|(item_ref, net)| {
            resolver.clearance_bound(
                board,
                ticad_rules::Subject {
                    item: item_ref,
                    net,
                    prims: &[],
                },
            )
        })
    };

    if let Some(clr) = clr_opt {
        let clr_str = format_length_readout(clr, unit);
        lines.push(crate::tr!(
            "hover-rule-clearance",
            context: "Clearance rule value shown in hover card",
            clearance = clr_str
        ));
    } else if matches!(
        c.kind,
        ItemKind::Track | ItemKind::Via | ItemKind::Pad | ItemKind::Zone
    ) {
        let clr_str = format_length_readout(board.rules.clearance, unit);
        lines.push(crate::tr!(
            "hover-rule-clearance",
            context: "Clearance rule value shown in hover card",
            clearance = clr_str
        ));
    }

    if let Some(net) = item_net(board, c.id)
        && net.0 != 0
        && let Some(nc) = board.netclass_for(net)
        && !nc.name.is_empty()
    {
        lines.push(crate::tr!(
            "hover-rule-netclass",
            context: "Netclass name shown in hover card",
            netclass = nc.name.as_str()
        ));
    }

    if c.locked {
        lines.push(crate::tr!(
            "hover-rule-locked",
            context: "Locked indicator shown in hover card"
        ));
    }

    lines
}
