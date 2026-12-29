//! Per-frame overlay assembly, provider registration, primitive budgets, and label/glyph
//! helpers (ARCH_REND_004, UIG-045, UIG-046).
//!
//! Each overlay is a pure function of `(Snapshot, EditorState, View)` implemented as an
//! [`OverlayProvider`] in its own submodule. Both the interactive canvas and offscreen views call
//! [`OverlayRegistry::assemble`] so people and agents see the same overlays.

pub mod analysis;
pub mod backdrill;
pub mod clearance;
pub mod cursor;
pub mod density;
pub mod grid;
pub mod hover;
pub mod labels;
pub mod markers;
pub mod ratsnest;
pub mod ratsnest_live;
pub mod readout;
pub mod route_hud;
pub mod rulers;
pub mod sheet;
pub mod state_marks;
pub mod tool_preview;

pub use analysis::AnalysisOverlayProvider;
pub use backdrill::BackdrillProvider;
pub use clearance::{
    ClearanceOutlineMode, ClearanceProvider, ClearanceSettings, ClearanceSettingsHandle,
};
pub use cursor::{CrosshairStyle, CursorProvider, CursorSettings, CursorSettingsHandle};
pub use density::DensityProvider;
pub use grid::{GridProvider, GridSettings, GridSettingsHandle, GridStyle};
pub use hover::{
    HoverHighlightMode, HoverProvider, HoverSettings, HoverSettingsHandle, HoverSummary,
    HoverTracker, HoverTrackerHandle,
};
pub use labels::{LabelSettings, LabelSettingsHandle, LabelsProvider};
pub use markers::MarkersProvider;
pub use ratsnest::RatsnestProvider;
pub use ratsnest_live::RatsnestLiveProvider;
pub use readout::{CursorReadoutHandle, CursorReadoutProvider, CursorReadoutSettings};
pub use route_hud::RouteHudProvider;
pub use sheet::SheetProvider;
pub use state_marks::StateMarksProvider;
pub use tool_preview::ToolPreviewProvider;

use ticad_core::Snapshot;
use ticad_edit::state::EditorState;
use ticad_render::overlay::{
    GlyphKind, LabelAnchor, OverlayColor, OverlayList, OverlayPalette, draw_overlays,
};
use ticad_render::{Gpu, GpuScene, Image, View};

/// Default per-provider primitive cap so no single overlay can blow the frame budget.
pub const DEFAULT_PROVIDER_BUDGET: usize = 4096;

/// Default total primitive cap across all registered overlay providers.
pub const DEFAULT_TOTAL_BUDGET: usize = 16384;

/// Minimum on-screen label height in pixels; labels smaller than this are suppressed.
pub const MIN_LABEL_HEIGHT_PX: f64 = 8.0;

/// Minimum constant on-screen glyph size in logical pixels (UIG-046).
pub const MIN_GLYPH_SIZE_PX: f32 = 12.0;

/// Maximum constant on-screen glyph size in logical pixels (UIG-046).
pub const MAX_GLYPH_SIZE_PX: f32 = 16.0;

/// Default constant on-screen glyph size in logical pixels (UIG-046).
pub const DEFAULT_GLYPH_SIZE_PX: f32 = 14.0;

/// A pure per-frame overlay builder.
pub trait OverlayProvider: Send + Sync {
    /// Append overlay primitives for the current frame into `out`.
    fn build(&self, snapshot: &Snapshot, editor: &EditorState, view: &View, out: &mut OverlayList);

    /// Attach a wakeup callback invoked when an asynchronous overlay worker finishes.
    fn set_wake(&self, _wake: std::sync::Arc<dyn Fn() + Send + Sync>) {}

    /// `true` while an asynchronous overlay worker is still building a requested list.
    fn is_pending(&self) -> bool {
        false
    }
}

struct OverlayWorkerCache<K> {
    latest_key: Option<K>,
    latest_list: OverlayList,
    in_flight_key: Option<K>,
}

type OverlayJob = Box<dyn FnOnce() + Send>;
type OverlayWake = std::sync::Arc<dyn Fn() + Send + Sync>;

/// Background worker that builds heavy board-wide overlays off the UI thread and returns the
/// last completed [`OverlayList`] immediately so UI input latency stays bounded (ARCH_REND_002).
pub(crate) struct OverlayWorker<K> {
    cache: std::sync::Arc<std::sync::Mutex<OverlayWorkerCache<K>>>,
    tx: std::sync::Mutex<Option<std::sync::mpsc::Sender<OverlayJob>>>,
    wake: std::sync::Arc<std::sync::Mutex<Option<OverlayWake>>>,
}

impl<K> Default for OverlayWorker<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K> OverlayWorker<K> {
    pub(crate) fn new() -> Self {
        Self {
            cache: std::sync::Arc::new(std::sync::Mutex::new(OverlayWorkerCache {
                latest_key: None,
                latest_list: OverlayList::new(),
                in_flight_key: None,
            })),
            tx: std::sync::Mutex::new(None),
            wake: std::sync::Arc::new(std::sync::Mutex::new(None)),
        }
    }

    pub(crate) fn set_wake(&self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        if let Ok(mut guard) = self.wake.lock() {
            *guard = Some(wake);
        }
    }

    /// `true` while a requested list is still being built on the worker thread.
    pub(crate) fn is_pending(&self) -> bool {
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .in_flight_key
            .is_some()
    }
}

impl<K: PartialEq + Clone + Send + 'static> OverlayWorker<K> {
    /// Return the cached [`OverlayList`] for `key` if ready; otherwise enqueue `build` on the
    /// background worker and return the most recent completed list (if any).
    pub(crate) fn get_or_request(
        &self,
        key: K,
        build: impl FnOnce() -> OverlayList + Send + 'static,
    ) -> Option<OverlayList> {
        self.get_or_request_matching(key, |_| true, build)
    }

    /// Return the cached [`OverlayList`] for `key` if ready; otherwise enqueue `build` on the
    /// background worker and return the most recent completed list only if `accept_prev`
    /// returns `true` for that previous list's key.
    pub(crate) fn get_or_request_matching(
        &self,
        key: K,
        accept_prev: impl FnOnce(&K) -> bool,
        build: impl FnOnce() -> OverlayList + Send + 'static,
    ) -> Option<OverlayList> {
        let (hit, need_send, prev) = {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            if cache.latest_key.as_ref() == Some(&key) {
                (Some(cache.latest_list.clone()), false, None)
            } else {
                let need_send = cache.in_flight_key.as_ref() != Some(&key);
                if need_send {
                    cache.in_flight_key = Some(key.clone());
                }
                let prev = cache
                    .latest_key
                    .as_ref()
                    .filter(|prev_key| accept_prev(prev_key))
                    .map(|_| cache.latest_list.clone());
                (None, need_send, prev)
            }
        };
        if let Some(list) = hit {
            return Some(list);
        }
        if need_send {
            let cache_arc = std::sync::Arc::clone(&self.cache);
            let wake_arc = std::sync::Arc::clone(&self.wake);
            let job: Box<dyn FnOnce() + Send> = Box::new(move || {
                let list = build();
                {
                    let mut cache = cache_arc.lock().unwrap_or_else(|e| e.into_inner());
                    cache.latest_list = list;
                    cache.latest_key = Some(key.clone());
                }
                // Wake before clearing the in-flight key, so a caller that sees no pending work
                // knows the result is already announced.
                let wake_fn = wake_arc.lock().ok().and_then(|g| g.clone());
                if let Some(wake) = wake_fn {
                    wake();
                }
                let mut cache = cache_arc.lock().unwrap_or_else(|e| e.into_inner());
                if cache.in_flight_key.as_ref() == Some(&key) {
                    cache.in_flight_key = None;
                }
            });
            let mut tx_guard = self.tx.lock().unwrap_or_else(|e| e.into_inner());
            let tx = tx_guard.get_or_insert_with(|| {
                let (req_tx, req_rx) =
                    std::sync::mpsc::channel::<Box<dyn FnOnce() + Send>>();
                let _ = std::thread::Builder::new()
                    .name("ticad-overlay".into())
                    .spawn(move || {
                        while let Ok(mut job) = req_rx.recv() {
                            while let Ok(newer) = req_rx.try_recv() {
                                job = newer;
                            }
                            job();
                        }
                    });
                req_tx
            });
            let _ = tx.send(job);
        }
        prev
    }
}

struct ProviderEntry {
    name: &'static str,
    budget: usize,
    provider: Box<dyn OverlayProvider>,
}

/// Ordered registration list of [`OverlayProvider`]s with per-provider and total budgets.
pub struct OverlayRegistry {
    providers: Vec<ProviderEntry>,
    max_total: usize,
}

impl Default for OverlayRegistry {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl OverlayRegistry {
    /// Create an empty registry with [`DEFAULT_TOTAL_BUDGET`].
    pub fn new() -> Self {
        Self {
            providers: Vec::new(),
            max_total: DEFAULT_TOTAL_BUDGET,
        }
    }

    /// Create a registry populated with the built-in overlay providers (tool previews and labels).
    pub fn with_defaults() -> Self {
        Self::with_label_settings(LabelSettingsHandle::default())
    }

    /// Create a default registry whose [`LabelsProvider`] shares `label_settings`.
    pub fn with_label_settings(label_settings: LabelSettingsHandle) -> Self {
        Self::with_settings(
            label_settings,
            CursorSettingsHandle::default(),
            ClearanceSettingsHandle::default(),
        )
    }

    /// Create a default registry sharing `label_settings` and `cursor_readout`.
    pub fn with_handles(
        label_settings: LabelSettingsHandle,
        cursor_readout: CursorReadoutHandle,
    ) -> Self {
        Self::with_all_settings_and_readout(
            label_settings,
            CursorSettingsHandle::default(),
            ClearanceSettingsHandle::default(),
            GridSettingsHandle::default(),
            cursor_readout,
        )
    }

    /// Create a default registry whose [`ClearanceProvider`] shares `clearance_settings`.
    pub fn with_clearance_settings(clearance_settings: ClearanceSettingsHandle) -> Self {
        Self::with_settings(
            LabelSettingsHandle::default(),
            CursorSettingsHandle::default(),
            clearance_settings,
        )
    }

    /// Create a default registry whose [`GridProvider`] shares `grid_settings`.
    pub fn with_grid_settings(grid_settings: GridSettingsHandle) -> Self {
        Self::with_all_settings(
            LabelSettingsHandle::default(),
            CursorSettingsHandle::default(),
            ClearanceSettingsHandle::default(),
            grid_settings,
        )
    }

    /// Create a default registry sharing `label_settings`, `cursor_settings`, and
    /// `clearance_settings`.
    pub fn with_settings(
        label_settings: LabelSettingsHandle,
        cursor_settings: CursorSettingsHandle,
        clearance_settings: ClearanceSettingsHandle,
    ) -> Self {
        Self::with_all_settings(
            label_settings,
            cursor_settings,
            clearance_settings,
            GridSettingsHandle::default(),
        )
    }

    /// Create a default registry sharing `label_settings`, `cursor_settings`,
    /// `clearance_settings`, and `grid_settings`.
    pub fn with_all_settings(
        label_settings: LabelSettingsHandle,
        cursor_settings: CursorSettingsHandle,
        clearance_settings: ClearanceSettingsHandle,
        grid_settings: GridSettingsHandle,
    ) -> Self {
        Self::with_all_settings_and_readout(
            label_settings,
            cursor_settings,
            clearance_settings,
            grid_settings,
            CursorReadoutHandle::default(),
        )
    }

    /// Create a default registry sharing `label_settings`, `cursor_settings`,
    /// `clearance_settings`, `grid_settings`, and `cursor_readout`.
    pub fn with_all_settings_and_readout(
        label_settings: LabelSettingsHandle,
        cursor_settings: CursorSettingsHandle,
        clearance_settings: ClearanceSettingsHandle,
        grid_settings: GridSettingsHandle,
        cursor_readout: CursorReadoutHandle,
    ) -> Self {
        let mut reg = Self::new();
        reg.register("grid", Box::new(GridProvider::with_handle(grid_settings)));
        reg.register("density", Box::new(DensityProvider));
        reg.register("sheet", Box::new(SheetProvider));
        reg.register(
            "tool_preview",
            Box::new(ToolPreviewProvider::with_readout_handle(
                cursor_readout.clone(),
            )),
        );
        reg.register("route_hud", Box::new(RouteHudProvider));
        reg.register("ratsnest", Box::new(RatsnestProvider::new()));
        reg.register("ratsnest_live", Box::new(RatsnestLiveProvider::new()));
        reg.register(
            "clearance",
            Box::new(ClearanceProvider::with_handle(clearance_settings)),
        );
        reg.register(
            "labels",
            Box::new(LabelsProvider::with_handle_and_readout(
                label_settings,
                cursor_readout.clone(),
            )),
        );
        reg.register("backdrill", Box::new(BackdrillProvider::new()));
        reg.register("state_marks", Box::new(StateMarksProvider::new()));
        reg.register(
            "markers",
            Box::new(MarkersProvider::with_readout_handle(cursor_readout.clone())),
        );
        reg.register("hover", Box::new(HoverProvider::new()));
        reg.register(
            "cursor_readout",
            Box::new(CursorReadoutProvider::with_handle(cursor_readout)),
        );
        reg.register("cursor", Box::new(CursorProvider::with_handle(cursor_settings)));
        reg
    }

    /// Create a default registry with shared hover provider state and appearance.
    #[allow(clippy::too_many_arguments)]
    pub fn with_shell_settings(
        label_settings: LabelSettingsHandle,
        cursor_settings: CursorSettingsHandle,
        clearance_settings: ClearanceSettingsHandle,
        grid_settings: GridSettingsHandle,
        hover_settings: HoverSettingsHandle,
        hover_tracker: HoverTrackerHandle,
        cursor_readout: CursorReadoutHandle,
        appearance: Option<ticad_edit::appearance::AppearanceHandle>,
    ) -> Self {
        let mut reg = Self::new();
        reg.register("grid", Box::new(GridProvider::with_handle(grid_settings)));
        reg.register("density", Box::new(DensityProvider));
        reg.register("sheet", Box::new(SheetProvider));
        reg.register(
            "tool_preview",
            Box::new(ToolPreviewProvider::with_readout_handle(
                cursor_readout.clone(),
            )),
        );
        reg.register("route_hud", Box::new(RouteHudProvider));
        reg.register("ratsnest", Box::new(RatsnestProvider::new()));
        reg.register("ratsnest_live", Box::new(RatsnestLiveProvider::new()));
        reg.register(
            "clearance",
            Box::new(ClearanceProvider::with_handle(clearance_settings)),
        );
        reg.register(
            "labels",
            Box::new(LabelsProvider::with_handle_and_readout(
                label_settings,
                cursor_readout.clone(),
            )),
        );
        reg.register("backdrill", Box::new(BackdrillProvider::new()));
        reg.register("state_marks", Box::new(StateMarksProvider::new()));
        reg.register(
            "markers",
            Box::new(MarkersProvider::with_readout_handle(cursor_readout.clone())),
        );
        let hover_provider = match appearance {
            Some(app) => HoverProvider::with_shared(hover_settings, hover_tracker, app),
            None => HoverProvider::with_handle(hover_settings),
        };
        reg.register("hover", Box::new(hover_provider));
        reg.register(
            "cursor_readout",
            Box::new(CursorReadoutProvider::with_handle(cursor_readout)),
        );
        reg.register("cursor", Box::new(CursorProvider::with_handle(cursor_settings)));
        reg
    }

    /// Override the total primitive cap across all providers.
    pub fn with_max_total(mut self, max_total: usize) -> Self {
        self.max_total = max_total;
        self
    }

    /// Register a provider with [`DEFAULT_PROVIDER_BUDGET`].
    pub fn register(&mut self, name: &'static str, provider: Box<dyn OverlayProvider>) {
        self.register_with_budget(name, DEFAULT_PROVIDER_BUDGET, provider);
    }

    /// Register a provider with an explicit per-provider primitive budget.
    pub fn register_with_budget(
        &mut self,
        name: &'static str,
        budget: usize,
        provider: Box<dyn OverlayProvider>,
    ) {
        self.providers.push(ProviderEntry {
            name,
            budget,
            provider,
        });
    }

    /// Register a provider so it draws under provider `above` (last when there is none).
    pub fn register_under(
        &mut self,
        above: &str,
        name: &'static str,
        budget: usize,
        provider: Box<dyn OverlayProvider>,
    ) {
        let at = self.providers.iter().position(|p| p.name == above);
        let at = at.unwrap_or(self.providers.len());
        self.providers.insert(at, ProviderEntry { name, budget, provider });
    }

    /// Number of registered providers.
    pub fn len(&self) -> usize {
        self.providers.len()
    }

    /// Returns `true` when no providers are registered.
    pub fn is_empty(&self) -> bool {
        self.providers.is_empty()
    }

    /// Names of registered providers in assembly order.
    pub fn provider_names(&self) -> Vec<&'static str> {
        self.providers.iter().map(|p| p.name).collect()
    }

    /// Assemble the per-frame [`OverlayList`], enforcing per-provider and total budgets.
    pub fn assemble(&self, snapshot: &Snapshot, editor: &EditorState, view: &View) -> OverlayList {
        let mut out = OverlayList::new();
        self.assemble_into(snapshot, editor, view, &mut out);
        out
    }

    /// Attach a wakeup callback to all registered overlay providers.
    pub fn set_wake(&self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        for entry in &self.providers {
            entry.provider.set_wake(std::sync::Arc::clone(&wake));
        }
    }

    /// `true` while any provider's asynchronous worker is still building a requested list.
    pub fn is_pending(&self) -> bool {
        self.providers.iter().any(|entry| entry.provider.is_pending())
    }

    /// Clear `out` and assemble all registered providers into it.
    pub fn assemble_into(
        &self,
        snapshot: &Snapshot,
        editor: &EditorState,
        view: &View,
        out: &mut OverlayList,
    ) {
        out.clear();
        for entry in &self.providers {
            if out.len() >= self.max_total {
                break;
            }
            let start = out.len();
            entry.provider.build(snapshot, editor, view, out);
            let cap = start.saturating_add(entry.budget).min(self.max_total);
            if out.len() > cap {
                out.truncate(cap);
            }
        }
    }
}

/// On-screen pixel height for a board-space text height `height_mm` at `view`'s zoom.
pub fn label_height_px(height_mm: f64, view: &View) -> f64 {
    let mm_per_px = view.mm_per_px().abs();
    if !height_mm.is_finite() || height_mm <= 0.0 || !mm_per_px.is_finite() || mm_per_px <= 0.0 {
        return 0.0;
    }
    height_mm / mm_per_px
}

/// Returns `true` when a board-space label of `height_mm` is at least [`MIN_LABEL_HEIGHT_PX`] (8 px) tall.
pub fn should_draw_label(height_mm: f64, view: &View) -> bool {
    label_height_px(height_mm, view) >= MIN_LABEL_HEIGHT_PX
}

/// Push a board-scaled text label if its on-screen height is at least [`MIN_LABEL_HEIGHT_PX`] (8 px).
/// Returns `true` if the label was added.
pub fn push_scaled_label(
    out: &mut OverlayList,
    view: &View,
    at_mm: (f64, f64),
    height_mm: f64,
    text: impl Into<String>,
    color: OverlayColor,
    bg_color: Option<OverlayColor>,
) -> bool {
    let px_h = label_height_px(height_mm, view);
    if px_h < MIN_LABEL_HEIGHT_PX {
        return false;
    }
    let scale = (px_h / 8.0).floor().max(1.0) as i64;
    out.text_label(at_mm, (0, 0), text.into(), color, bg_color, scale);
    true
}

/// Push a screen-sized text label if `font_px` is at least [`MIN_LABEL_HEIGHT_PX`] (8 px).
/// Returns `true` if the label was added.
pub fn push_label_px(
    out: &mut OverlayList,
    at_mm: (f64, f64),
    offset_px: (i64, i64),
    font_px: f64,
    text: impl Into<String>,
    color: OverlayColor,
    bg_color: Option<OverlayColor>,
) -> bool {
    push_label_px_anchored(
        out,
        at_mm,
        offset_px,
        font_px,
        text,
        color,
        bg_color,
        LabelAnchor::TopLeft,
    )
}

/// Push a screen-sized text label anchored at `anchor` if `font_px` is at least
/// [`MIN_LABEL_HEIGHT_PX`] (8 px). Returns `true` if the label was added.
#[allow(clippy::too_many_arguments)]
pub fn push_label_px_anchored(
    out: &mut OverlayList,
    at_mm: (f64, f64),
    offset_px: (i64, i64),
    font_px: f64,
    text: impl Into<String>,
    color: OverlayColor,
    bg_color: Option<OverlayColor>,
    anchor: LabelAnchor,
) -> bool {
    if !font_px.is_finite() || font_px < MIN_LABEL_HEIGHT_PX {
        return false;
    }
    let scale = (font_px / 8.0).floor().max(1.0) as i64;
    out.text_label_anchored(at_mm, offset_px, text.into(), color, bg_color, scale, anchor);
    true
}

/// Clamp a glyph size to the UI guide's constant 12–16 logical px range (UIG-046).
pub fn clamp_glyph_size_px(size_px: f32) -> f32 {
    if !size_px.is_finite() {
        return DEFAULT_GLYPH_SIZE_PX;
    }
    size_px.clamp(MIN_GLYPH_SIZE_PX, MAX_GLYPH_SIZE_PX)
}

/// Push a constant-size glyph marker clamped to 12–16 logical px (UIG-045, UIG-046).
pub fn push_constant_glyph(
    out: &mut OverlayList,
    at_mm: (f64, f64),
    kind: GlyphKind,
    color: OverlayColor,
    size_px: f32,
    label: Option<String>,
) {
    out.glyph_marker(at_mm, kind, color, clamp_glyph_size_px(size_px), label);
}

/// Assemble overlays using `registry` and draw them onto an offscreen [`Image`].
pub fn draw_offscreen_overlays(
    img: &mut Image,
    snapshot: &Snapshot,
    editor: &EditorState,
    view: &View,
    registry: &OverlayRegistry,
    palette: &OverlayPalette,
) -> OverlayList {
    let list = registry.assemble(snapshot, editor, view);
    draw_overlays(img, view, &list, palette);
    list
}

/// Render an offscreen board view with the exact same overlay assembly used on the canvas.
pub fn render_offscreen_with_overlays(
    gpu: &Gpu,
    scene: &GpuScene,
    snapshot: &Snapshot,
    editor: &EditorState,
    view: &View,
    registry: &OverlayRegistry,
    palette: &OverlayPalette,
) -> Image {
    let mut img = gpu.render(scene, view);
    draw_offscreen_overlays(&mut img, snapshot, editor, view, registry, palette);
    img
}

/// Screen-space obstacle (line segment or text rectangle) for [`choose_glyph_label_placement`].
#[derive(Clone, Copy, Debug)]
pub enum GlyphObstacle {
    Segment {
        a: egui::Pos2,
        b: egui::Pos2,
        /// `true` for standalone `Line` primitives (vectors, crosshairs), `false` for `Polyline`s.
        is_line: bool,
    },
    Rect(egui::Rect),
}

/// Collect screen-space obstacle segments and text rectangles from an assembled [`OverlayList`].
pub fn collect_glyph_obstacles(
    list: &OverlayList,
    to_screen: impl Fn((f64, f64)) -> egui::Pos2,
) -> Vec<GlyphObstacle> {
    collect_glyph_obstacles_with_text(list, to_screen, 1.0, |text, px_h| {
        egui::vec2(
            (text.chars().count().max(1) as f32) * px_h * 0.62,
            px_h * 1.25,
        )
    })
}

/// Collect screen-space obstacle segments and text rectangles from an assembled [`OverlayList`]
/// using `scale_factor` and `measure_text` for exact [`TextLabel`](ticad_render::overlay::OverlayPrimitive::TextLabel) bounds.
pub fn collect_glyph_obstacles_with_text(
    list: &OverlayList,
    to_screen: impl Fn((f64, f64)) -> egui::Pos2,
    scale_factor: f32,
    mut measure_text: impl FnMut(&str, f32) -> egui::Vec2,
) -> Vec<GlyphObstacle> {
    use ticad_render::overlay::OverlayPrimitive as RenderOverlayPrimitive;

    let mut obstacles = Vec::new();
    for p in &list.primitives {
        match p {
            RenderOverlayPrimitive::Line { a_mm, b_mm, .. } => {
                obstacles.push(GlyphObstacle::Segment {
                    a: to_screen(*a_mm),
                    b: to_screen(*b_mm),
                    is_line: true,
                });
            }
            RenderOverlayPrimitive::Polyline {
                points_mm, closed, ..
            } if points_mm.len() >= 2 => {
                let pts: Vec<egui::Pos2> = points_mm.iter().map(|pt| to_screen(*pt)).collect();
                for w in pts.windows(2) {
                    obstacles.push(GlyphObstacle::Segment {
                        a: w[0],
                        b: w[1],
                        is_line: false,
                    });
                }
                if *closed {
                    obstacles.push(GlyphObstacle::Segment {
                        a: pts[pts.len() - 1],
                        b: pts[0],
                        is_line: false,
                    });
                }
            }
            RenderOverlayPrimitive::Rect {
                min_mm, max_mm, ..
            } => {
                let p0 = to_screen(*min_mm);
                let p2 = to_screen(*max_mm);
                obstacles.push(GlyphObstacle::Rect(egui::Rect::from_two_pos(p0, p2)));
            }
            RenderOverlayPrimitive::TextLabel {
                at_mm,
                offset_px,
                text,
                scale,
                anchor,
                bg_color,
                ..
            } => {
                let p = to_screen(*at_mm)
                    + egui::vec2(
                        offset_px.0 as f32 / scale_factor,
                        offset_px.1 as f32 / scale_factor,
                    );
                let px_h = ((*scale).max(1) as f32 * 8.0).max(12.0);
                let sz = measure_text(text, px_h);
                let min_pos = egui::pos2(
                    match anchor {
                        LabelAnchor::TopLeft | LabelAnchor::BottomLeft => p.x,
                        LabelAnchor::TopRight | LabelAnchor::BottomRight => p.x - sz.x,
                    },
                    match anchor {
                        LabelAnchor::TopLeft | LabelAnchor::TopRight => p.y,
                        LabelAnchor::BottomLeft | LabelAnchor::BottomRight => p.y - sz.y,
                    },
                );
                let mut rect = egui::Rect::from_min_size(min_pos, sz);
                if bg_color.is_some() {
                    rect = rect.expand(2.0);
                }
                obstacles.push(GlyphObstacle::Rect(rect));
            }
            _ => {}
        }
    }
    obstacles
}

/// Choose a quadrant around a glyph at `p` (half-size `half`) for a label of size `label_size`
/// so that its bounding box avoids screen-space overlay segments and text rectangles in
/// `obstacles`, prioritizing vector/line crossings and text rectangles over symmetric crosshairs
/// and ghost polylines.
pub fn choose_glyph_label_placement(
    p: egui::Pos2,
    half: f32,
    label_size: egui::Vec2,
    obstacles: &[GlyphObstacle],
) -> (egui::Pos2, egui::Align2) {
    let dx = half + 3.0;
    let dy = 4.0;
    let score_candidate = |pos: egui::Pos2, align: egui::Align2| -> u32 {
        let rect = align.anchor_size(pos, label_size).expand(2.0);
        let mut score: u32 = 0;
        for obs in obstacles {
            match *obs {
                GlyphObstacle::Segment { a, b, is_line } => {
                    if segment_intersects_rect(a, b, rect) {
                        let weight = if !is_line {
                            1
                        } else {
                            // Symmetric crosshair lines centered on `p` cross all 4 quadrants equally;
                            // weight vectors/non-crosshair lines much higher so they are avoided first.
                            let mid = egui::pos2((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
                            let is_centered_crosshair =
                                mid.distance(p) < 2.0 && a.distance(p) > 4.0 && b.distance(p) > 4.0;
                            if is_centered_crosshair { 1 } else { 100 }
                        };
                        score = score.saturating_add(weight);
                    }
                }
                GlyphObstacle::Rect(r) => {
                    if rect.intersects(r) {
                        score = score.saturating_add(100);
                    }
                }
            }
        }
        score
    };

    let mut best = (p + egui::vec2(dx, -dy), egui::Align2::LEFT_BOTTOM);
    let mut best_score = u32::MAX;
    for step in [0.0_f32, 12.0, 20.0, 28.0, 36.0] {
        let sx = dx + step;
        let sy = dy + step;
        let candidates = [
            (p + egui::vec2(sx, -sy), egui::Align2::LEFT_BOTTOM),
            (p + egui::vec2(sx, sy), egui::Align2::LEFT_TOP),
            (p + egui::vec2(-sx, -sy), egui::Align2::RIGHT_BOTTOM),
            (p + egui::vec2(-sx, sy), egui::Align2::RIGHT_TOP),
        ];
        for &(pos, align) in &candidates {
            let score = score_candidate(pos, align);
            if score == 0 {
                return (pos, align);
            }
            if score < best_score {
                best_score = score;
                best = (pos, align);
            }
        }
    }
    best
}

pub fn segment_intersects_rect(a: egui::Pos2, b: egui::Pos2, rect: egui::Rect) -> bool {
    if rect.contains(a) || rect.contains(b) {
        return true;
    }
    let edges = [
        (rect.left_top(), rect.right_top()),
        (rect.right_top(), rect.right_bottom()),
        (rect.right_bottom(), rect.left_bottom()),
        (rect.left_bottom(), rect.left_top()),
    ];
    let orient = |p: egui::Pos2, q: egui::Pos2, r: egui::Pos2| -> f32 {
        (q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x)
    };
    let on_seg = |p: egui::Pos2, q: egui::Pos2, r: egui::Pos2| -> bool {
        r.x >= p.x.min(q.x) - 1e-3
            && r.x <= p.x.max(q.x) + 1e-3
            && r.y >= p.y.min(q.y) - 1e-3
            && r.y <= p.y.max(q.y) + 1e-3
    };
    for (c, d) in edges {
        let o1 = orient(a, b, c);
        let o2 = orient(a, b, d);
        let o3 = orient(c, d, a);
        let o4 = orient(c, d, b);
        if ((o1 > 0.0 && o2 < 0.0) || (o1 < 0.0 && o2 > 0.0))
            && ((o3 > 0.0 && o4 < 0.0) || (o3 < 0.0 && o4 > 0.0))
        {
            return true;
        }
        if o1.abs() < 1e-3 && on_seg(a, b, c) {
            return true;
        }
        if o2.abs() < 1e-3 && on_seg(a, b, d) {
            return true;
        }
        if o3.abs() < 1e-3 && on_seg(c, d, a) {
            return true;
        }
        if o4.abs() < 1e-3 && on_seg(c, d, b) {
            return true;
        }
    }
    false
}
