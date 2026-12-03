//! Application shell, frame loop, and dockable workspace (ARCH_UI_001, ARCH_UI_002, UIG-007, UIG-109).
//!
//! The UI thread holds only editor state and the latest immutable board snapshot; every board
//! change is a registry command sent to the commit thread via [`EngineHandle`] (ARCH_CORE_005).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ticad_core::{ChangeSet, Snapshot};
use ticad_edit::commands::board::{PREF_AUTOSAVE_HISTORY, PREF_AUTOSAVE_SECS};
use ticad_edit::prefs::PrefsHandle;
use ticad_edit::view_zoom::{ZoomSettings, zoom_percent};
use ticad_edit::{EditorState, LanguageHandle, Registry, ThemeHandle, ThemePreference, ViewHandle};
use ticad_engine::Reply;
use ticad_engine::command::Params;
use ticad_engine::handle::EngineHandle;
use ticad_render::{
    Antialiasing, Gpu, GpuScene, LayerFilter, PREF_ANTIALIASING, PassStats, Scene, TokenModel, View,
};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

use crate::a11y::{FocusManager, FrameRegions};
use crate::latency::{DEFAULT_PROBE_CAPACITY, ShellLatency};
use crate::live::{Live, Remote};
use crate::scale::{register_scale_prefs, DisplayScale};
use crate::tokens::{PortalColorScheme, ThemeMode, ThemeResolver, Tokens};

/// A dockable panel that later tasks register without editing `app.rs` (ARCH_UI_002).
pub trait Panel {
    fn id(&self) -> &str;
    fn title(&self) -> &str;
    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState);
}

/// Where a newly registered panel is docked in the `egui_tiles` tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockSide {
    Trailing,
    Bottom,
    Center,
}

/// A leaf pane inside the `egui_tiles` dock tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pane {
    Canvas,
    Panel(String),
}

/// Callback type for filling a fixed chrome region (menubar, toolbar, tool options, toolbox,
/// command line, status bar) without editing `app.rs`.
pub type RegionSlot = Box<dyn FnMut(&mut egui::Ui, &mut ShellState)>;

/// Callback type for drawing overlays onto the canvas rect.
pub type CanvasOverlaySlot = Box<dyn FnMut(&egui::Painter, egui::Rect, f32, &mut ShellState)>;

/// Screen-space rectangles of each shell region, recorded every frame for layout verification.
#[derive(Clone, Debug, Default)]
pub struct RegionRects {
    pub menubar: Option<egui::Rect>,
    pub toolbar: Option<egui::Rect>,
    pub tool_options: Option<egui::Rect>,
    pub toolbox: Option<egui::Rect>,
    pub dock_area: Option<egui::Rect>,
    pub bottom_dock: Option<egui::Rect>,
    pub canvas: Option<egui::Rect>,
    pub command_line: Option<egui::Rect>,
    pub status_bar: Option<egui::Rect>,
}

/// UI-thread editor state and latest board snapshot. Holds no `Engine` (ARCH_CORE_005).
pub struct ShellState {
    pub handle: EngineHandle,
    pub snapshot: Option<Arc<Snapshot>>,
    pub board_path: Option<PathBuf>,
    changes_rx: Option<Receiver<Arc<ChangeSet>>>,
    pending_replies: Vec<Receiver<Reply>>,
    pub log: Vec<String>,
    pub(crate) remote: Vec<Remote>,
    scene_cache: Option<(u64, Arc<GpuScene>)>,
    pub editor: EditorState,
    pub overlays: crate::overlays::OverlayRegistry,
    pub fitted: bool,
    pub filter: LayerFilter,
    pub tokens: TokenModel,
    pub ui_tokens: Tokens,
    theme_handle: Option<ThemeHandle>,
    theme_resolver: ThemeResolver,
    theme_dirty: bool,
    language_handle: Option<LanguageHandle>,
    prefs_handle: Option<PrefsHandle>,
    pub(crate) view_handle: Option<ViewHandle>,
    pub(crate) last_view_rev: u64,
    pub scale: DisplayScale,
    pub antialiasing: Antialiasing,
    pub journal_size: Option<u64>,
    last_autosave_check_ms: Option<u64>,
    pending_autosave: Option<Receiver<Result<bool, String>>>,
    pub frame_ms: f32,
    pub status: crate::status::StatusBarState,
    pub messages: crate::status::MessageBar,
    synced_jobs: bool,
    status_events: Vec<crate::status::StatusBarEvent>,
    message_events: Vec<crate::status::MessageBarEvent>,
    pub active_tool: String,
    pub selection_count: usize,
}

impl ShellState {
    /// Create `ShellState` backed by an `EngineHandle` on its commit thread.
    pub fn new(handle: EngineHandle, live: Live) -> Self {
        Self::new_with_wake(handle, live, Arc::new(|| {}))
    }

    /// Create `ShellState` with a wakeup callback invoked when background state changes.
    pub(crate) fn new_with_wake(
        handle: EngineHandle,
        live: Live,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        Self::new_with_wake_and_resolver(handle, live, wake, ThemeResolver::system())
    }

    /// Create `ShellState` with an explicit wakeup callback and [`ThemeResolver`].
    pub(crate) fn new_with_wake_and_resolver(
        handle: EngineHandle,
        live: Live,
        wake: Arc<dyn Fn() + Send + Sync>,
        mut theme_resolver: ThemeResolver,
    ) -> Self {
        let wake_commit = wake.clone();
        handle.set_wake(move || wake_commit());
        let snapshot = handle.latest();
        let board_path = handle.path();
        let changes_rx = handle.changes();
        let has_board = snapshot.is_some() || board_path.is_some();
        let mut remote = Vec::new();
        let mut log = Vec::new();
        if let Some(port) = &live.serve {
            remote.push(Remote::serve(port, handle.clone(), wake.clone()));
            log.push(crate::tr!(
                "live-serving",
                context: "Log message when serving the board over TCP",
                port = port
            ));
        }
        if let Some(port) = &live.attach {
            remote.push(Remote::attach(port, wake.clone()));
            log.push(crate::tr!(
                "live-following",
                context: "Log message when following a remote ticad serve instance",
                port = port
            ));
        } else if live.watch && has_board {
            remote.push(Remote::watch());
        }
        let theme_handle = handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.theme()));
        let language_handle = handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.language()));
        let prefs_handle = handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.prefs()));
        let view_handle = handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.view()));
        let antialiasing = Self::read_antialiasing(prefs_handle.as_ref());
        if let Some(th) = &theme_handle {
            theme_resolver.set_preference(th.get());
        }
        if let Some(lh) = &language_handle {
            crate::i18n::set_locale(&lh.get());
        }
        let journal_size = handle.journal_size();
        let mut scale = DisplayScale::default();
        if let Some(ph) = &prefs_handle {
            let _ = ph.register_schema(register_scale_prefs);
            scale.sync_from_prefs(ph);
        }
        let ui_tokens =
            Tokens::for_theme(theme_resolver.resolve()).with_font_scale(scale.effective_font_scale());
        let mut status = crate::status::StatusBarState::new();
        status.journal_bytes = journal_size;
        Self {
            handle,
            snapshot,
            board_path,
            changes_rx,
            pending_replies: Vec::new(),
            log,
            remote,
            scene_cache: None,
            editor: EditorState::new(),
            overlays: crate::overlays::OverlayRegistry::with_defaults(),
            fitted: false,
            filter: LayerFilter::Default,
            tokens: TokenModel::default(),
            ui_tokens,
            theme_handle,
            theme_resolver,
            theme_dirty: true,
            language_handle,
            prefs_handle,
            view_handle,
            last_view_rev: 0,
            scale,
            antialiasing,
            journal_size,
            last_autosave_check_ms: None,
            pending_autosave: None,
            frame_ms: 0.0,
            status,
            messages: crate::status::MessageBar::new(),
            synced_jobs: false,
            status_events: Vec::new(),
            message_events: Vec::new(),
            active_tool: crate::tr!("tool-select", context: "Default active tool name"),
            selection_count: 0,
        }
    }

    /// Post a non-modal inline message bar (ARCH_UI_013).
    pub fn notify(&mut self, msg: crate::status::Message) -> u64 {
        self.messages.notify(msg)
    }

    /// The background job scheduler used by the attached engine.
    pub fn jobs(&self) -> Arc<ticad_core::jobs::Jobs> {
        self.handle.jobs()
    }

    /// Drain status bar interaction events emitted since the last call.
    pub fn drain_status_events(&mut self) -> Vec<crate::status::StatusBarEvent> {
        std::mem::take(&mut self.status_events)
    }

    /// Drain message bar interaction events emitted since the last call.
    pub fn drain_message_events(&mut self) -> Vec<crate::status::MessageBarEvent> {
        std::mem::take(&mut self.message_events)
    }

    fn handle_status_events(&mut self, events: Vec<crate::status::StatusBarEvent>) {
        for event in events {
            match &event {
                crate::status::StatusBarEvent::CancelJob { key } => {
                    self.handle.jobs().cancel(key);
                    for job in &mut self.status.jobs {
                        if job.key == *key {
                            job.cancelled = true;
                        }
                    }
                }
            }
            self.status_events.push(event);
        }
    }

    pub(crate) fn sync_theme(&mut self) -> bool {
        if let Some(th) = &self.theme_handle {
            let pref = th.get();
            if pref != self.theme_resolver.preference() {
                if pref == ThemePreference::System {
                    self.theme_resolver.refresh_portal();
                }
                self.theme_resolver.set_preference(pref);
                let next = Tokens::for_theme(self.theme_resolver.resolve())
                    .with_font_scale(self.scale.effective_font_scale());
                if next != self.ui_tokens {
                    self.ui_tokens = next;
                    self.theme_dirty = true;
                }
                return true;
            }
        }
        false
    }

    pub(crate) fn sync_scale(&mut self, window_scale: f32) -> bool {
        let mut changed = (self.scale.window_scale - window_scale).abs() > 1e-4;
        self.scale.window_scale = window_scale;
        if let Some(ph) = &self.prefs_handle {
            let prev_font = self.scale.effective_font_scale();
            if self.scale.sync_from_prefs(ph) {
                changed = true;
                let next_font = self.scale.effective_font_scale();
                if (next_font - prev_font).abs() > 1e-4 {
                    self.ui_tokens =
                        Tokens::for_theme(self.theme_resolver.resolve()).with_font_scale(next_font);
                    self.theme_dirty = true;
                }
            }
        }
        changed
    }

    pub(crate) fn sync_language(&mut self) -> bool {
        if let Some(lh) = &self.language_handle {
            let next = lh.get();
            if next != crate::i18n::locale() && crate::i18n::set_locale(&next) {
                return true;
            }
        }
        false
    }

    fn read_antialiasing(prefs: Option<&PrefsHandle>) -> Antialiasing {
        prefs
            .and_then(|p| p.get(PREF_ANTIALIASING))
            .and_then(|v| v.as_str().and_then(Antialiasing::parse))
            .unwrap_or_default()
    }

    pub(crate) fn sync_antialiasing(&mut self) -> bool {
        let next = Self::read_antialiasing(self.prefs_handle.as_ref());
        if next != self.antialiasing {
            self.antialiasing = next;
            return true;
        }
        false
    }

    pub(crate) fn read_autosave_prefs(prefs: Option<&PrefsHandle>) -> (bool, u64) {
        let enabled = prefs
            .and_then(|p| p.get(PREF_AUTOSAVE_HISTORY))
            .and_then(|v| v.as_bool())
            .unwrap_or(true);
        let secs = prefs
            .and_then(|p| p.get(PREF_AUTOSAVE_SECS))
            .and_then(|v| v.as_int())
            .unwrap_or(300)
            .max(1) as u64;
        (enabled, secs.saturating_mul(1_000))
    }

    /// Drive periodic autosave history recording from user preferences without blocking the UI
    /// thread (REQ_UI_183).
    ///
    /// Returns `true` when a previously queued autosave check completed and recorded a version.
    pub fn sync_autosave_history_at(&mut self, now_ms: u64) -> bool {
        let mut recorded = false;
        if let Some(rx) = &self.pending_autosave {
            match rx.try_recv() {
                Ok(res) => {
                    self.pending_autosave = None;
                    recorded = matches!(res, Ok(true));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return false,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.pending_autosave = None;
                }
            }
        }
        if self.board_path.is_none() {
            return recorded;
        }
        if let Some(prev) = self.last_autosave_check_ms
            && now_ms.saturating_sub(prev) < 1_000
        {
            return recorded;
        }
        self.last_autosave_check_ms = Some(now_ms);
        let (enabled, interval_ms) = Self::read_autosave_prefs(self.prefs_handle.as_ref());
        self.pending_autosave = Some(
            self.handle
                .trigger_autosave_history(now_ms, enabled, interval_ms),
        );
        recorded
    }

    pub(crate) fn next_watch_poll(&self) -> Option<Instant> {
        let remote_next = self.remote.iter().filter_map(Remote::next_poll).min();
        let (enabled, interval_ms) = Self::read_autosave_prefs(self.prefs_handle.as_ref());
        let autosave_next = if enabled && self.board_path.is_some() {
            Some(Instant::now() + Duration::from_millis(interval_ms.clamp(1_000, 60_000)))
        } else {
            None
        };
        match (remote_next, autosave_next) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }

    /// Read the active wheel-zoom settings from preferences.
    pub(crate) fn zoom_settings(&self) -> ZoomSettings {
        self.prefs_handle
            .as_ref()
            .map(ZoomSettings::from_prefs)
            .unwrap_or_default()
    }

    /// Shared view handle for synchronous view commands and history.
    pub fn view_handle(&self) -> Option<&ViewHandle> {
        self.view_handle.as_ref()
    }

    /// Push local `editor.view` changes to the shared [`ViewHandle`] and update status zoom.
    pub(crate) fn push_view_to_handle(&mut self) {
        if let Some(vh) = &self.view_handle {
            self.last_view_rev = vh.set_state(self.editor.view.clone());
        }
        self.status.zoom_pct = Some(zoom_percent(&self.editor.view));
    }

    /// Push local `editor.view` changes from a continuous pan or zoom gesture to [`ViewHandle`].
    pub(crate) fn record_view_gesture(&mut self) {
        if let Some(vh) = &self.view_handle {
            self.last_view_rev = vh.record_continuous(self.editor.view.clone(), Instant::now());
        }
        self.status.zoom_pct = Some(zoom_percent(&self.editor.view));
    }

    fn sync_view_from_handle(&mut self) -> bool {
        let Some(vh) = &self.view_handle else {
            return false;
        };
        let rev = vh.rev();
        if rev != self.last_view_rev {
            self.editor.view = vh.state();
            self.last_view_rev = rev;
            self.status.zoom_pct = Some(zoom_percent(&self.editor.view));
            true
        } else {
            false
        }
    }

    fn is_ui_thread_view_command(&self, id: &str) -> bool {
        if !id.starts_with("view.") || id == "view.render" {
            return false;
        }
        self.handle
            .dispatcher()
            .and_then(|d| {
                d.as_any()
                    .downcast_ref::<Registry>()
                    .and_then(|r| r.get(id))
                    .map(|spec| spec.read_only)
            })
            .unwrap_or(false)
    }

    /// Send a registry command to the commit thread without blocking the UI thread.
    /// Read-only view commands are answered synchronously on the UI thread so they never
    /// enter the commit queue and take effect in the same frame (ARCH_UI_005).
    pub fn send_command(&mut self, id: &str, params: Params) {
        if self.is_ui_thread_view_command(id) {
            let reply = self.handle.invoke_read(id, params);
            if !reply.text.is_empty() {
                self.log.push(reply.text);
            }
            self.sync_view_from_handle();
            return;
        }
        let rx = self.handle.invoke(id, params);
        self.pending_replies.push(rx);
    }

    /// Poll for commit-thread snapshot updates, command replies, and remote updates.
    /// Returns `true` if any state changed and a redraw is needed.
    pub fn poll_changes(&mut self) -> bool {
        let mut changed = false;

        if self.changes_rx.is_none() {
            self.changes_rx = self.handle.changes();
        }
        if let Some(rx) = &self.changes_rx {
            while rx.try_recv().is_ok() {
                changed = true;
            }
        }

        let mut remaining = Vec::with_capacity(self.pending_replies.len());
        for rx in self.pending_replies.drain(..) {
            match rx.try_recv() {
                Ok(reply) => {
                    if !reply.text.is_empty() {
                        self.log.push(reply.text);
                    }
                    changed = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => remaining.push(rx),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => changed = true,
            }
        }
        self.pending_replies = remaining;

        if crate::live::pump_remote(self) {
            changed = true;
        }

        let latest = self.handle.latest();
        let prev_rev = self.snapshot.as_ref().map(|s| s.rev);
        let next_rev = latest.as_ref().map(|s| s.rev);
        if prev_rev != next_rev || (self.snapshot.is_none() && latest.is_some()) {
            self.snapshot = latest;
            self.board_path = self.handle.path();
            if let Some(snap) = &self.snapshot {
                self.editor.sync_snapshot(snap);
            }
            changed = true;
        }

        if self.sync_theme() {
            changed = true;
        }
        if self.sync_language() {
            changed = true;
        }
        if self.sync_antialiasing() {
            changed = true;
        }
        if let Some(vh) = &self.view_handle {
            vh.settle_history_if_idle(Instant::now());
        }
        if self.sync_view_from_handle() {
            changed = true;
        }
        if changed {
            self.journal_size = self.handle.journal_size();
            self.status.journal_bytes = self.journal_size;
        }
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let _ = self.sync_autosave_history_at(now_ms);

        changed
    }

    fn scene_for_draw(&mut self, gpu: &Gpu) -> Option<Arc<GpuScene>> {
        let snap = self.snapshot.as_ref()?;
        if let Some((rev, scene)) = &self.scene_cache
            && *rev == snap.rev
        {
            return Some(scene.clone());
        }
        let built = Scene::build(&snap.board, ticad_model::font::FontDb::system());
        let uploaded = Arc::new(gpu.upload(&built));
        self.scene_cache = Some((snap.rev, uploaded.clone()));
        Some(uploaded)
    }
}

/// The application shell: fixed chrome regions + `egui_tiles` dock area.
pub struct Shell {
    pub state: ShellState,
    pub tree: egui_tiles::Tree<Pane>,
    pub bottom_tree: Option<egui_tiles::Tree<Pane>>,
    center_tile: egui_tiles::TileId,
    trailing_tile: Option<egui_tiles::TileId>,
    row_container: Option<egui_tiles::TileId>,
    panels: HashMap<String, Box<dyn Panel>>,
    menubar_slot: Option<RegionSlot>,
    toolbar_slot: Option<RegionSlot>,
    tool_options_slot: Option<RegionSlot>,
    toolbox_slot: Option<RegionSlot>,
    command_line_slot: Option<RegionSlot>,
    status_bar_slot: Option<RegionSlot>,
    canvas_overlay_slot: Option<CanvasOverlaySlot>,
    pub regions: RegionRects,
    pub(crate) frame_regions: FrameRegions,
    pub latency: ShellLatency,
    pub palette: crate::palette::CommandPalette,
    pub menus: crate::menus::MenuChrome,
    pub menubar_visible: bool,
    prev_menubar_visible: bool,
    menubar_restored_once: bool,
}

impl Shell {
    pub fn new(handle: EngineHandle, live: Live) -> Self {
        let report_path = live.latency_report.clone();
        let overlay_visible = live.latency_overlay;
        Self::with_state_and_latency(ShellState::new(handle, live), report_path, overlay_visible)
    }

    pub(crate) fn with_state_and_latency(
        state: ShellState,
        report_path: Option<PathBuf>,
        overlay_visible: bool,
    ) -> Self {
        let mut tiles = egui_tiles::Tiles::default();
        let canvas = tiles.insert_pane(Pane::Canvas);
        let tree = egui_tiles::Tree::new(egui::Id::unique("ticad_dock"), canvas, tiles);
        let mut latency = ShellLatency::new(DEFAULT_PROBE_CAPACITY, report_path);
        latency.set_overlay_visible(overlay_visible);
        Self {
            state,
            tree,
            bottom_tree: None,
            center_tile: canvas,
            trailing_tile: None,
            row_container: None,
            panels: HashMap::new(),
            menubar_slot: None,
            toolbar_slot: None,
            tool_options_slot: None,
            toolbox_slot: None,
            command_line_slot: None,
            status_bar_slot: None,
            canvas_overlay_slot: None,
            regions: RegionRects::default(),
            frame_regions: FrameRegions::default(),
            latency,
            palette: crate::palette::CommandPalette::new(),
            menus: crate::menus::MenuChrome::new(),
            menubar_visible: true,
            prev_menubar_visible: true,
            menubar_restored_once: false,
        }
    }

    fn push_to_tabs_in(
        tiles: &mut egui_tiles::Tiles<Pane>,
        target: egui_tiles::TileId,
        pane_id: egui_tiles::TileId,
    ) -> egui_tiles::TileId {
        if let Some(egui_tiles::Tile::Container(egui_tiles::Container::Tabs(tabs))) =
            tiles.get_mut(target)
        {
            tabs.add_child(pane_id);
            target
        } else {
            tiles.insert_tab_tile(vec![target, pane_id])
        }
    }

    fn set_linear_pair(
        &mut self,
        slot: &mut Option<egui_tiles::TileId>,
        dir: egui_tiles::LinearDir,
        first: egui_tiles::TileId,
        second: egui_tiles::TileId,
    ) -> egui_tiles::TileId {
        if let Some(id) = *slot
            && let Some(egui_tiles::Tile::Container(egui_tiles::Container::Linear(linear))) =
                self.tree.tiles.get_mut(id)
        {
            linear.dir = dir;
            linear.children = vec![first, second];
            linear.shares.set_share(first, 3.0);
            linear.shares.set_share(second, 1.0);
            return id;
        }
        let mut linear = egui_tiles::Linear::new(dir, vec![first, second]);
        linear.shares.set_share(first, 3.0);
        linear.shares.set_share(second, 1.0);
        let id = self.tree.tiles.insert_container(linear);
        *slot = Some(id);
        id
    }

    fn rebuild_dock_layout(&mut self) {
        let mut row_slot = self.row_container;
        self.tree.root = Some(match self.trailing_tile {
            Some(trailing) => self.set_linear_pair(
                &mut row_slot,
                egui_tiles::LinearDir::Horizontal,
                self.center_tile,
                trailing,
            ),
            None => self.center_tile,
        });
        self.row_container = row_slot;
    }

    /// Register a dockable panel without modifying `app.rs`.
    pub fn add_panel(&mut self, panel: Box<dyn Panel>, side: DockSide) {
        let id = panel.id().to_owned();
        self.panels.insert(id.clone(), panel);
        match side {
            DockSide::Center => {
                let pane_id = self.tree.tiles.insert_pane(Pane::Panel(id));
                self.center_tile =
                    Self::push_to_tabs_in(&mut self.tree.tiles, self.center_tile, pane_id);
                self.rebuild_dock_layout();
            }
            DockSide::Trailing => {
                let pane_id = self.tree.tiles.insert_pane(Pane::Panel(id));
                self.trailing_tile = Some(match self.trailing_tile {
                    Some(t) => Self::push_to_tabs_in(&mut self.tree.tiles, t, pane_id),
                    None => self.tree.tiles.insert_tab_tile(vec![pane_id]),
                });
                self.rebuild_dock_layout();
            }
            DockSide::Bottom => {
                if let Some(bottom_tree) = &mut self.bottom_tree {
                    let pane_id = bottom_tree.tiles.insert_pane(Pane::Panel(id));
                    if let Some(root) = bottom_tree.root {
                        bottom_tree.root =
                            Some(Self::push_to_tabs_in(&mut bottom_tree.tiles, root, pane_id));
                    }
                } else {
                    let mut tiles = egui_tiles::Tiles::default();
                    let pane_id = tiles.insert_pane(Pane::Panel(id));
                    let tabs = tiles.insert_tab_tile(vec![pane_id]);
                    self.bottom_tree = Some(egui_tiles::Tree::new(
                        egui::Id::unique("ticad_bottom_dock"),
                        tabs,
                        tiles,
                    ));
                }
            }
        }
    }

    pub fn set_menubar(&mut self, slot: RegionSlot) {
        self.menubar_slot = Some(slot);
    }

    pub fn set_toolbar(&mut self, slot: RegionSlot) {
        self.toolbar_slot = Some(slot);
    }

    pub fn set_tool_options(&mut self, slot: RegionSlot) {
        self.tool_options_slot = Some(slot);
    }

    pub fn set_toolbox(&mut self, slot: RegionSlot) {
        self.toolbox_slot = Some(slot);
    }

    pub fn set_command_line(&mut self, slot: RegionSlot) {
        self.command_line_slot = Some(slot);
    }

    pub fn set_status_bar(&mut self, slot: RegionSlot) {
        self.status_bar_slot = Some(slot);
    }

    pub fn set_canvas_overlay(&mut self, slot: CanvasOverlaySlot) {
        self.canvas_overlay_slot = Some(slot);
    }

    fn draw_ui(
        &mut self,
        root: &mut egui::Ui,
        canvas_tex: Option<(egui::TextureId, (u32, u32))>,
    ) -> (Option<(u32, u32)>, Option<View>, bool) {
        self.frame_regions = FrameRegions::default();
        let chrome_fill = self.state.ui_tokens.bg_window;
        let bar_alt = self.state.ui_tokens.bg_window_alt;
        let view_fill = self.state.ui_tokens.bg_view;
        let bar_frame = |fill: egui::Color32| {
            egui::Frame::new()
                .fill(fill)
                .inner_margin(egui::Margin::symmetric(6, 2))
        };

        let menubar_h = (24.0_f32).max(self.state.ui_tokens.text_body.size + 8.0);
        let toolbar_h = (28.0_f32).max(self.state.ui_tokens.text_body.size + 12.0);
        let tool_options_h = (26.0_f32).max(self.state.ui_tokens.text_body.size + 10.0);
        let status_bar_h = (22.0_f32).max(self.state.ui_tokens.text_body.size + 8.0);
        let command_line_h = (24.0_f32).max(self.state.ui_tokens.text_mono.size + 8.0);

        // Toggle menubar visibility via Ctrl+M when no text field has keyboard focus (UIG-010).
        if !text_input_focused(root.ctx())
            && root
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::CTRL, egui::Key::M))
        {
            self.menubar_visible = !self.menubar_visible;
        }
        if self.menubar_visible && !self.prev_menubar_visible {
            self.menubar_restored_once = true;
        }
        self.state.status.show_menubar_hint = !self.menubar_visible && !self.menubar_restored_once;
        self.prev_menubar_visible = self.menubar_visible;

        // 1. Menubar (UIG-007, UIG-008, UIG-010)
        if self.menubar_visible {
            let r = egui::Panel::top("menubar")
                .min_size(menubar_h)
                .frame(bar_frame(chrome_fill))
                .show(root, |ui| {
                    let inner = ui.scope(|ui| {
                        if let Some(slot) = &mut self.menubar_slot {
                            slot(ui, &mut self.state);
                        } else {
                            self.menus
                                .draw_menubar(ui, &mut self.state, &mut self.menubar_visible);
                        }
                    });
                    crate::a11y::label_response(
                        &inner.response,
                        egui::accesskit::Role::MenuBar,
                        crate::tr!("region-menubar", context: "Accessible name for the menu bar"),
                    );
                    inner.response.id
                });
            self.regions.menubar = Some(r.response.rect);
            self.frame_regions.menubar = Some(r.inner);
        } else {
            self.regions.menubar = None;
            self.frame_regions.menubar = None;
        }

        // 2. Main toolbar (UIG-007, UIG-010)
        let r = egui::Panel::top("toolbar")
            .min_size(toolbar_h)
            .frame(bar_frame(bar_alt))
            .show(root, |ui| {
                let inner = ui.scope(|ui| {
                    if let Some(slot) = &mut self.toolbar_slot {
                        slot(ui, &mut self.state);
                    } else {
                        self.menus
                            .draw_toolbar(ui, &mut self.state, &mut self.menubar_visible);
                    }
                });
                crate::a11y::label_response(
                    &inner.response,
                    egui::accesskit::Role::Toolbar,
                    crate::tr!("region-toolbar", context: "Accessible name for the main toolbar"),
                );
                inner.response.id
            });
        self.regions.toolbar = Some(r.response.rect);
        self.frame_regions.toolbar = Some(r.inner);

        // 3. Tool options bar (UIG-007, UIG-012: present even when empty)
        let r = egui::Panel::top("tool_options")
            .min_size(tool_options_h)
            .frame(bar_frame(bar_alt))
            .show(root, |ui| {
                let inner = ui.scope(|ui| {
                    if let Some(slot) = &mut self.tool_options_slot {
                        slot(ui, &mut self.state);
                    }
                });
                crate::a11y::label_response(
                    &inner.response,
                    egui::accesskit::Role::Toolbar,
                    crate::tr!("region-tool-options", context: "Accessible name for the tool options bar"),
                );
                inner.response.id
            });
        self.regions.tool_options = Some(r.response.rect);
        self.frame_regions.tool_options = Some(r.inner);

        // 4. Status bar at the very bottom (UIG-007)
        let r = egui::Panel::bottom("status_bar")
            .min_size(status_bar_h)
            .frame(bar_frame(chrome_fill))
            .show(root, |ui| {
                let inner = ui.scope(|ui| {
                    if let Some(slot) = &mut self.status_bar_slot {
                        slot(ui, &mut self.state);
                    } else {
                        let live_jobs = self.state.jobs().list();
                        if !live_jobs.is_empty() || self.state.synced_jobs {
                            self.state.status.sync_from_jobs(&live_jobs);
                            self.state.synced_jobs = !live_jobs.is_empty();
                        }
                        if !self.state.status.jobs.is_empty() {
                            // Poll job progress/completion while background jobs are listed so an
                            // idle window updates and clears finished jobs without waiting for input.
                            ui.ctx().request_repaint_after(Duration::from_millis(250));
                        }
                        let events = self.state.status.show(ui, &self.state.ui_tokens);
                        self.state.handle_status_events(events);
                    }
                });
                crate::a11y::label_response(
                    &inner.response,
                    egui::accesskit::Role::Status,
                    crate::tr!("region-status-bar", context: "Accessible name for the status bar"),
                );
                inner.response.id
            });
        self.regions.status_bar = Some(r.response.rect);
        self.frame_regions.status_bar = Some(r.inner);

        // 5. Command line immediately above the status bar (UIG-007, UIG-014)
        let r = egui::Panel::bottom("command_line")
            .min_size(command_line_h)
            .frame(bar_frame(view_fill))
            .show(root, |ui| {
                let inner = ui.scope(|ui| {
                    if let Some(slot) = &mut self.command_line_slot {
                        slot(ui, &mut self.state);
                    }
                });
                crate::a11y::label_response(
                    &inner.response,
                    egui::accesskit::Role::Region,
                    crate::tr!("region-command-line", context: "Accessible name for the command line"),
                );
                inner.response.id
            });
        self.regions.command_line = Some(r.response.rect);
        self.frame_regions.command_line = Some(r.inner);

        // 6. Bottom dock band spanning full width above the command line (UIG-007).
        if let Some(bottom_tree) = &mut self.bottom_tree {
            let default_h = (root.available_rect_before_wrap().height() * 0.25).max(80.0);
            let mut want_bottom_canvas = None;
            let mut bottom_view = None;
            let mut bottom_canvas_rect = None;
            let mut bottom_view_changed = false;
            let mut behavior = DockBehavior {
                state: &mut self.state,
                panels: &mut self.panels,
                menus: &mut self.menus,
                canvas_tex: None,
                want_canvas: &mut want_bottom_canvas,
                view_for_draw: &mut bottom_view,
                view_changed: &mut bottom_view_changed,
                canvas_rect: &mut bottom_canvas_rect,
                overlay_slot: &mut self.canvas_overlay_slot,
                frame_regions: &mut self.frame_regions,
                is_bottom: true,
            };
            let r = egui::Panel::bottom("bottom_dock")
                .resizable(true)
                .default_size(default_h)
                .min_size(60.0)
                .frame(egui::Frame::NONE)
                .show(root, |ui| {
                    bottom_tree.ui(&mut behavior, ui);
                });
            self.regions.bottom_dock = Some(r.response.rect);
            self.frame_regions.bottom_dock = Some(r.response.id);
            crate::a11y::label_response(
                &r.response,
                egui::accesskit::Role::Region,
                crate::tr!("region-bottom-dock", context: "Accessible name for the bottom dock area"),
            );
        } else {
            self.regions.bottom_dock = None;
            self.frame_regions.bottom_dock = None;
        }

        // 7. Vertical toolbox on the leading edge of the central row (UIG-007, UIG-011)
        let r = egui::Panel::left("toolbox")
            .exact_size(38.0)
            .frame(bar_frame(bar_alt))
            .show(root, |ui| {
                let inner = ui.scope(|ui| {
                    if let Some(slot) = &mut self.toolbox_slot {
                        slot(ui, &mut self.state);
                    } else {
                        self.menus.draw_toolbox(ui, &mut self.state);
                    }
                });
                crate::a11y::label_response(
                    &inner.response,
                    egui::accesskit::Role::Toolbar,
                    crate::tr!("region-toolbox", context: "Accessible name for the toolbox"),
                );
                inner.response.id
            });
        self.regions.toolbox = Some(r.response.rect);
        self.frame_regions.toolbox = Some(r.inner);

        // 8. Central row (`egui_tiles`) holding the canvas and center/trailing dockable panels.
        let mut want_canvas = None;
        let mut view_for_draw = None;
        let mut view_changed = false;
        let mut canvas_rect = None;

        let dock_resp = egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(root, |ui| {
                if !self.state.messages.is_empty() {
                    let events = self.state.messages.show(ui, &self.state.ui_tokens);
                    self.state.message_events.extend(events);
                }
                self.regions.dock_area = Some(ui.available_rect_before_wrap());
                let mut behavior = DockBehavior {
                    state: &mut self.state,
                    panels: &mut self.panels,
                    menus: &mut self.menus,
                    canvas_tex,
                    want_canvas: &mut want_canvas,
                    view_for_draw: &mut view_for_draw,
                    view_changed: &mut view_changed,
                    canvas_rect: &mut canvas_rect,
                    overlay_slot: &mut self.canvas_overlay_slot,
                    frame_regions: &mut self.frame_regions,
                    is_bottom: false,
                };
                self.tree.ui(&mut behavior, ui);
            });
        if self.regions.dock_area.is_none() {
            self.regions.dock_area = Some(dock_resp.response.rect);
        }
        self.frame_regions.dock_area = Some(dock_resp.response.id);
        crate::a11y::label_response(
            &dock_resp.response,
            egui::accesskit::Role::Region,
            crate::tr!("region-dock-area", context: "Accessible name for the central workspace"),
        );
        self.regions.canvas = canvas_rect;

        (want_canvas, view_for_draw, view_changed)
    }
}

struct DockBehavior<'a> {
    state: &'a mut ShellState,
    panels: &'a mut HashMap<String, Box<dyn Panel>>,
    menus: &'a mut crate::menus::MenuChrome,
    canvas_tex: Option<(egui::TextureId, (u32, u32))>,
    want_canvas: &'a mut Option<(u32, u32)>,
    view_for_draw: &'a mut Option<View>,
    view_changed: &'a mut bool,
    canvas_rect: &'a mut Option<egui::Rect>,
    overlay_slot: &'a mut Option<CanvasOverlaySlot>,
    frame_regions: &'a mut FrameRegions,
    is_bottom: bool,
}

impl<'a> egui_tiles::Behavior<Pane> for DockBehavior<'a> {
    fn tab_title_for_pane(&mut self, pane: &Pane) -> egui::WidgetText {
        match pane {
            Pane::Canvas => {
                crate::tr!("pane-board", context: "Tab title for the main board canvas").into()
            }
            Pane::Panel(id) => self
                .panels
                .get(id)
                .map(|p| p.title().to_owned())
                .unwrap_or_else(|| id.clone())
                .into(),
        }
    }

    fn tab_bar_height(&self, _style: &egui::Style) -> f32 {
        // UIG-016: with one board/pane, hide the tab bar until multiple tabs exist.
        0.0
    }

    fn pane_ui(
        &mut self,
        ui: &mut egui::Ui,
        _tile_id: egui_tiles::TileId,
        pane: &mut Pane,
    ) -> egui_tiles::UiResponse {
        match pane {
            Pane::Canvas => {
                let out = crate::canvas::canvas_ui(
                    ui,
                    self.state,
                    self.canvas_tex,
                    self.overlay_slot,
                    self.menus.is_context_menu_open(),
                );
                if out.response.clicked() {
                    out.response.request_focus();
                }
                crate::a11y::label_canvas(
                    &out.response,
                    &self.state.active_tool,
                    self.state.selection_count,
                );
                self.frame_regions.canvas = Some(out.response.id);
                self.frame_regions.canvas_rect = Some(out.rect);
                *self.canvas_rect = Some(out.rect);
                *self.want_canvas = out.want_px;
                *self.view_for_draw = out.view;
                *self.view_changed = out.view_changed;

                let text_focused = text_input_focused(ui.ctx());
                let focused_id = ui.ctx().memory(|m| m.focused());
                let canvas_active =
                    !text_focused && (out.response.has_focus() || focused_id.is_none());
                if out.response.secondary_clicked() {
                    out.response.request_focus();
                    let pos = out
                        .response
                        .interact_pointer_pos()
                        .unwrap_or_else(|| out.rect.center());
                    self.menus
                        .open_canvas_context_menu(pos, out.rect, self.state);
                } else if canvas_active && consume_context_menu_hotkey(ui.ctx()) {
                    let pos = ui
                        .input(|i| i.pointer.hover_pos())
                        .filter(|p| out.rect.contains(*p))
                        .unwrap_or_else(|| out.rect.center());
                    self.menus
                        .open_canvas_context_menu(pos, out.rect, self.state);
                }
            }
            Pane::Panel(id) => {
                if let Some(panel) = self.panels.get_mut(id) {
                    let title = panel.title().to_owned();
                    let resp = ui.scope(|ui| {
                        panel.ui(ui, self.state);
                    });
                    crate::a11y::label_response(
                        &resp.response,
                        egui::accesskit::Role::Region,
                        title,
                    );
                    let panel_rect = resp.response.rect;
                    let right_click = resp.response.secondary_clicked()
                        || (ui.rect_contains_pointer(panel_rect)
                            && ui.input(|i| {
                                i.pointer.button_released(egui::PointerButton::Secondary)
                            }));
                    let text_focused = text_input_focused(ui.ctx());
                    let focused_rect = if !text_focused {
                        ui.ctx()
                            .memory(|m| m.focused())
                            .and_then(|fid| ui.ctx().read_response(fid))
                            .map(|r| r.rect)
                            .filter(|r| panel_rect.intersects(*r))
                    } else {
                        None
                    };
                    let panel_focused = resp.response.has_focus() || focused_rect.is_some();
                    if right_click {
                        let pos = ui
                            .input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos()))
                            .unwrap_or_else(|| panel_rect.center());
                        self.menus.open_panel_context_menu(pos, self.state);
                    } else if panel_focused && consume_context_menu_hotkey(ui.ctx()) {
                        let pos = focused_rect
                            .map(|r| r.center())
                            .unwrap_or_else(|| panel_rect.center());
                        self.menus.open_panel_context_menu(pos, self.state);
                    }
                    let entry = (id.clone(), resp.response.id);
                    if self.is_bottom {
                        self.frame_regions.bottom_panels.push(entry);
                    } else {
                        self.frame_regions.trailing_panels.push(entry);
                    }
                }
            }
        }
        egui_tiles::UiResponse::None
    }
}

fn text_input_focused(ctx: &egui::Context) -> bool {
    ctx.memory(|m| m.focused())
        .is_some_and(|fid| egui::TextEdit::load_state(ctx, fid).is_some())
}

fn consume_context_menu_hotkey(ctx: &egui::Context) -> bool {
    ctx.input_mut(|i| {
        i.consume_key(egui::Modifiers::NONE, egui::Key::Menu)
            || i.consume_key(egui::Modifiers::SHIFT, egui::Key::F10)
    })
}

/// Tracks whether a frame needs to be drawn and presented (UIG-109: redraw on input or change only).
#[derive(Debug)]
pub struct RedrawTracker {
    dirty: bool,
    frames_presented: u64,
    next_repaint: Option<Instant>,
}

impl Default for RedrawTracker {
    fn default() -> Self {
        Self {
            dirty: true,
            frames_presented: 0,
            next_repaint: None,
        }
    }
}

impl RedrawTracker {
    pub fn mark_input(&mut self) {
        self.dirty = true;
    }

    pub fn mark_change(&mut self) {
        self.dirty = true;
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn frames_presented(&self) -> u64 {
        self.frames_presented
    }

    /// Next scheduled wakeup deadline requested by egui (e.g. transient message expiry).
    pub fn next_repaint(&self) -> Option<Instant> {
        self.next_repaint
    }

    /// Consume the dirty flag before presenting a frame. Returns `false` if idle.
    pub fn take_should_draw(&mut self) -> bool {
        let draw = self.dirty;
        self.dirty = false;
        if draw {
            self.next_repaint = None;
        }
        draw
    }

    /// Mark dirty if a previously scheduled egui repaint deadline has arrived.
    pub fn poll_scheduled_repaint(&mut self, now: Instant) -> bool {
        if let Some(deadline) = self.next_repaint
            && now >= deadline
        {
            self.next_repaint = None;
            self.dirty = true;
            return true;
        }
        false
    }

    pub fn record_presented(
        &mut self,
        canvas_dirty: bool,
        egui_next_repaint: Option<Instant>,
        state_changed: bool,
    ) {
        self.frames_presented += 1;
        let now = Instant::now();
        if canvas_dirty || state_changed || egui_next_repaint.is_some_and(|t| t <= now) {
            self.dirty = true;
            self.next_repaint = None;
        } else {
            self.next_repaint = egui_next_repaint;
        }
    }
}

/// Window-independent rendering core (shared by the windowed app and headless snapshots).
pub(crate) struct Core {
    pub(crate) gpu: Gpu,
    egui_ctx: egui::Context,
    egui_renderer: egui_wgpu::Renderer,
    canvas: crate::canvas::CanvasRenderer,
    pub(crate) canvas_dirty: bool,
    last_frame_texts: Vec<String>,
    last_frame_text_rects: Vec<(String, egui::Rect)>,
    focus: FocusManager,
    pub(crate) last_accesskit_update: Option<egui::accesskit::TreeUpdate>,
}

fn collect_shape_texts(
    shape: &egui::epaint::Shape,
    texts: &mut Vec<String>,
    rects: &mut Vec<(String, egui::Rect)>,
) {
    match shape {
        egui::epaint::Shape::Text(t) => {
            let text = t.galley.text().to_owned();
            let rect = t.visual_bounding_rect();
            texts.push(text.clone());
            rects.push((text, rect));
        }
        egui::epaint::Shape::Vec(v) => {
            for s in v {
                collect_shape_texts(s, texts, rects);
            }
        }
        _ => {}
    }
}

impl Core {
    pub(crate) fn new(gpu: Gpu, format: wgpu::TextureFormat) -> Self {
        Self::new_with_mode(gpu, format, ThemeResolver::system().resolve())
    }

    pub(crate) fn new_with_mode(
        gpu: Gpu,
        format: wgpu::TextureFormat,
        initial_mode: ThemeMode,
    ) -> Self {
        let egui_ctx = egui::Context::default();
        egui_ctx.enable_accesskit();
        Tokens::for_theme(initial_mode).apply(&egui_ctx);
        let egui_renderer =
            egui_wgpu::Renderer::new(&gpu.device, format, egui_wgpu::RendererOptions::default());
        Self {
            gpu,
            egui_ctx,
            egui_renderer,
            canvas: crate::canvas::CanvasRenderer::new(),
            canvas_dirty: false,
            last_frame_texts: Vec::new(),
            last_frame_text_rects: Vec::new(),
            focus: FocusManager::default(),
            last_accesskit_update: None,
        }
    }

    fn run(
        &mut self,
        shell: &mut Shell,
        mut raw: egui::RawInput,
        target_view: &wgpu::TextureView,
        size: [u32; 2],
    ) -> (egui::PlatformOutput, Option<Instant>) {
        let t0 = Instant::now();
        shell.state.sync_theme();
        shell.state.sync_language();
        shell.state.sync_scale(self.egui_ctx.pixels_per_point());
        shell.state.sync_antialiasing();
        if std::mem::take(&mut shell.state.theme_dirty) {
            shell.state.ui_tokens.apply(&self.egui_ctx);
        }
        if !shell.palette.is_open() {
            self.focus.preprocess_input(&self.egui_ctx, &mut raw);
        }
        let canvas_tex = self.canvas.texture();
        let mut want_canvas: Option<(u32, u32)> = None;
        let mut view_for_draw: Option<View> = None;
        let mut view_changed = false;

        let mut out = self.egui_ctx.clone().run_ui(raw, |root| {
            let open_palette = root.ctx().input_mut(|i| {
                i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::P)
                    || i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::ALT, egui::Key::I)
            });
            if open_palette {
                shell.palette.open();
            }
            let (wc, vd, vc) = shell.draw_ui(root, canvas_tex);
            want_canvas = wc;
            view_for_draw = vd;
            view_changed = vc;
            shell.menus.draw_context_menu(root.ctx(), &mut shell.state);
            shell
                .palette
                .draw(root.ctx(), &mut shell.state, &shell.regions);
            self.focus.paint_focus_ring(
                root.ctx(),
                &shell.state.ui_tokens,
                shell.frame_regions.canvas,
                shell.frame_regions.canvas_rect,
            );
            if shell.latency.overlay_visible() {
                shell
                    .latency
                    .draw_overlay(root.ctx(), &shell.state.ui_tokens, &shell.regions);
            }
        });
        if let Some(update) = out.platform_output.accesskit_update.take() {
            self.focus
                .update_from_accesskit(&shell.frame_regions, &update);
            self.last_accesskit_update = Some(update);
        }

        let scene = shell.state.scene_for_draw(&self.gpu);
        let snap_rev = shell.state.snapshot.as_ref().map(|s| s.rev);
        self.canvas_dirty = self.canvas.render(
            &self.gpu,
            &mut self.egui_renderer,
            scene.as_deref(),
            view_for_draw.as_ref(),
            snap_rev,
            want_canvas,
            view_changed,
        );

        self.last_frame_texts.clear();
        self.last_frame_text_rects.clear();
        for clipped in &out.shapes {
            collect_shape_texts(
                &clipped.shape,
                &mut self.last_frame_texts,
                &mut self.last_frame_text_rects,
            );
        }

        let jobs = self.egui_ctx.tessellate(out.shapes, out.pixels_per_point);
        for (id, deltas) in &out.textures_delta.set {
            for delta in deltas {
                self.egui_renderer
                    .update_texture(&self.gpu.device, &self.gpu.queue, *id, delta);
            }
        }
        let sd = egui_wgpu::ScreenDescriptor {
            size_in_pixels: size,
            pixels_per_point: out.pixels_per_point,
        };
        let mut enc = self.gpu.device.create_command_encoder(&Default::default());
        let extra = self.egui_renderer.update_buffers(
            &self.gpu.device,
            &self.gpu.queue,
            &mut enc,
            &jobs,
            &sd,
        );
        {
            let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("egui"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.06,
                            g: 0.07,
                            b: 0.09,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let mut pass = pass.forget_lifetime();
            self.egui_renderer.render(&mut pass, &jobs, &sd);
        }
        self.gpu
            .queue
            .submit(extra.into_iter().chain([enc.finish()]));
        for id in &out.textures_delta.free {
            self.egui_renderer.free_texture(id);
        }
        out.textures_delta.clear();
        shell.state.frame_ms = shell.state.frame_ms * 0.9 + t0.elapsed().as_secs_f32() * 100.0;
        let next_repaint = out
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .and_then(|v| {
                if v.repaint_delay == Duration::MAX {
                    None
                } else {
                    Instant::now().checked_add(v.repaint_delay)
                }
            });
        (out.platform_output, next_repaint)
    }
}

struct Gfx {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    egui_state: egui_winit::State,
    core: Core,
}

/// The windowed application shell (`winit` + `egui` on `wgpu`).
pub struct App {
    gfx: Option<Gfx>,
    pub shell: Shell,
    redraw: RedrawTracker,
}

impl App {
    pub fn new(board: Option<PathBuf>) -> App {
        Self::with_live(board, Live::default())
    }

    pub fn with_live(board: Option<PathBuf>, live: Live) -> App {
        Self::with_live_and_wake(board, live, Arc::new(|| {}))
    }

    fn with_live_and_wake(
        board: Option<PathBuf>,
        live: Live,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> App {
        std::thread::spawn(|| ticad_model::font::FontDb::system().prepare());
        let mut engine = ticad_dsl::front_end_engine();
        if let Some(p) = board
            && let Err(e) = engine.open(&p)
        {
            eprintln!("ticad-ui: open failed: {e}");
        }
        let handle = EngineHandle::spawn(engine);
        let report_path = live.latency_report.clone();
        let overlay_visible = live.latency_overlay;
        App {
            gfx: None,
            shell: Shell::with_state_and_latency(
                ShellState::new_with_wake(handle, live, wake),
                report_path,
                overlay_visible,
            ),
            redraw: RedrawTracker::default(),
        }
    }

    fn frame(&mut self) {
        let g = self.gfx.as_mut().unwrap();
        let raw = g.egui_state.take_egui_input(&g.window);
        let frame = match g.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => {
                g.surface.configure(&g.core.gpu.device, &g.config);
                return;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let state_changed = self.shell.state.poll_changes();
        let (out, egui_next_repaint) =
            g.core
                .run(&mut self.shell, raw, &view, [g.config.width, g.config.height]);
        g.egui_state.handle_platform_output(&g.window, out);
        g.core.gpu.queue.present(frame);
        self.shell.latency.on_presented();
        self.redraw
            .record_presented(g.core.canvas_dirty, egui_next_repaint, state_changed);
        if self.redraw.is_dirty() {
            g.window.request_redraw();
        }
    }
}

impl ApplicationHandler for App {
    fn exiting(&mut self, _el: &ActiveEventLoop) {
        let _ = self.shell.state.handle.close_clean();
        if let Err(e) = self.shell.latency.flush_report() {
            eprintln!("ticad gui: latency report: {e}");
        }
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let window = Arc::new(
            el.create_window(
                Window::default_attributes()
                    .with_title(crate::tr!("app-title", context: "Main window title"))
                    .with_inner_size(winit::dpi::LogicalSize::new(1500.0, 950.0)),
            )
            .expect("window"),
        );
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let surface = instance.create_surface(window.clone()).expect("surface");
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .expect("adapter");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("ticad-ui"),
            required_limits: wgpu::Limits {
                max_buffer_size: adapter.limits().max_buffer_size,
                ..wgpu::Limits::default()
            },
            ..Default::default()
        }))
        .expect("device");
        let size = window.inner_size();
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or(caps.formats[0]);
        // UIG-109: lowest-latency present mode (mailbox, else immediate, else FIFO with frame latency 1).
        let present = crate::present::select_present_mode(&caps.present_modes);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: present.mode,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: present.desired_maximum_frame_latency,
            color_space: Default::default(),
        };
        surface.configure(&device, &config);
        let gpu = Gpu::from_device(device.clone(), queue, &adapter.get_info());
        let core = Core::new(gpu, format);
        let egui_state = egui_winit::State::new(
            core.egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );
        self.gfx = Some(Gfx {
            window,
            surface,
            config,
            egui_state,
            core,
        });
        self.redraw.mark_change();
        if let Some(g) = &self.gfx {
            g.window.request_redraw();
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(g) = self.gfx.as_mut() else { return };
        let resp = g.egui_state.on_window_event(&g.window, &event);
        let is_input = matches!(
            event,
            WindowEvent::KeyboardInput { .. }
                | WindowEvent::ModifiersChanged(_)
                | WindowEvent::Ime(_)
                | WindowEvent::CursorMoved { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::MouseInput { .. }
                | WindowEvent::PinchGesture { .. }
                | WindowEvent::PanGesture { .. }
                | WindowEvent::Touch(_)
        );
        if is_input {
            self.shell.latency.on_input();
        }
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(s) => {
                g.config.width = s.width.max(1);
                g.config.height = s.height.max(1);
                g.surface.configure(&g.core.gpu.device, &g.config);
                self.redraw.mark_change();
                g.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                self.redraw.mark_change();
                g.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                let _ = self.redraw.take_should_draw();
                self.frame();
            }
            _ => {
                if is_input || resp.repaint {
                    self.redraw.mark_input();
                    g.window.request_redraw();
                }
            }
        }
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, _event: ()) {
        if self.shell.state.poll_changes() {
            self.redraw.mark_change();
            if let Some(g) = &self.gfx {
                g.window.request_redraw();
            }
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let now = Instant::now();
        if self.shell.state.poll_changes() {
            self.redraw.mark_change();
        }
        self.redraw.poll_scheduled_repaint(now);
        if self.redraw.is_dirty()
            && let Some(g) = &self.gfx
        {
            g.window.request_redraw();
        }
        let deadline = match (self.shell.state.next_watch_poll(), self.redraw.next_repaint()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        el.set_control_flow(match deadline {
            Some(next) => ControlFlow::WaitUntil(next),
            None => ControlFlow::Wait,
        });
    }
}

pub fn run(board: Option<PathBuf>) -> Result<(), Box<dyn std::error::Error>> {
    run_live(
        board,
        Live {
            watch: true,
            ..Default::default()
        },
    )
}

/// The GUI, optionally serving tl, following a server, or watching its file (see [`Live`]).
pub fn run_live(board: Option<PathBuf>, live: Live) -> Result<(), Box<dyn std::error::Error>> {
    let el = EventLoop::new()?;
    let proxy = el.create_proxy();
    let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        let _ = proxy.send_event(());
    });
    let mut app = App::with_live_and_wake(board, live, wake);
    el.run_app(&mut app)?;
    Ok(())
}

/// Headless shell driver for lavapipe UI tests and `snapshot`.
pub struct HeadlessShell {
    core: Core,
    pub shell: Shell,
    redraw: RedrawTracker,
    woken: Arc<AtomicBool>,
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    size: [u32; 2],
    scale_factor: f32,
}

impl HeadlessShell {
    pub fn new(board: Option<PathBuf>, size: [u32; 2]) -> Result<Self, Box<dyn std::error::Error>> {
        Self::new_with_live_and_adapter(board, size, Live::default(), None)
    }

    pub fn new_with_live(
        board: Option<PathBuf>,
        size: [u32; 2],
        live: Live,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::new_with_live_and_adapter(board, size, live, None)
    }

    pub fn new_with_adapter(
        board: Option<PathBuf>,
        size: [u32; 2],
        prefer_adapter: Option<&str>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::new_with_live_and_adapter(board, size, Live::default(), prefer_adapter)
    }

    pub fn new_with_live_and_adapter(
        board: Option<PathBuf>,
        size: [u32; 2],
        live: Live,
        prefer_adapter: Option<&str>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::new_inner(board, size, live, prefer_adapter, None, None)
    }

    /// Build a headless shell with a caller-supplied [`ticad_engine::Engine`].
    pub fn new_with_engine(
        engine: ticad_engine::Engine,
        size: [u32; 2],
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::new_inner(
            None,
            size,
            Live::default(),
            Some("software"),
            None,
            Some(engine),
        )
    }

    /// Build a headless shell with an isolated private `Jobs` scheduler so concurrent tests
    /// sharing the process do not inject foreign jobs into this shell's status bar.
    pub fn new_with_private_jobs(
        board: Option<PathBuf>,
        size: [u32; 2],
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::new_inner(
            board,
            size,
            Live::default(),
            None,
            Some(Arc::new(ticad_core::jobs::Jobs::new(2))),
            None,
        )
    }

    fn new_inner(
        board: Option<PathBuf>,
        size: [u32; 2],
        live: Live,
        prefer_adapter: Option<&str>,
        private_jobs: Option<Arc<ticad_core::jobs::Jobs>>,
        custom_engine: Option<ticad_engine::Engine>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let gpu = Gpu::new(prefer_adapter)?;
        let mut engine = custom_engine.unwrap_or_else(ticad_dsl::front_end_engine);
        if let Some(jobs) = private_jobs {
            engine.set_jobs(jobs);
        }
        if let Some(p) = board {
            engine.open(&p)?;
        }
        let handle = EngineHandle::spawn(engine);
        let fmt = wgpu::TextureFormat::Rgba8Unorm;
        let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("headless-shell"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: fmt,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        let core = Core::new_with_mode(gpu, fmt, ThemeMode::Dark);
        let woken = Arc::new(AtomicBool::new(false));
        let wake_flag = woken.clone();
        let report_path = live.latency_report.clone();
        let overlay_visible = live.latency_overlay;
        let state = ShellState::new_with_wake_and_resolver(
            handle,
            live,
            Arc::new(move || wake_flag.store(true, Ordering::Release)),
            ThemeResolver::fixed(PortalColorScheme::PreferDark),
        );
        let shell = Shell::with_state_and_latency(state, report_path, overlay_visible);
        Ok(Self {
            core,
            shell,
            redraw: RedrawTracker::default(),
            woken,
            tex,
            view,
            size,
            scale_factor: 1.0,
        })
    }

    /// Set the simulated display scale factor (`pixels_per_point`) for headless high-DPI testing.
    pub fn set_scale_factor(&mut self, scale: f32) {
        let s = scale.clamp(crate::scale::MIN_SCALE_FACTOR, crate::scale::MAX_SCALE_FACTOR);
        self.scale_factor = s;
        self.shell.state.sync_scale(s);
        self.redraw.mark_change();
    }

    /// Current physical pixel dimensions of the offscreen canvas target, if allocated.
    pub fn canvas_target_size(&self) -> Option<(u32, u32)> {
        self.core.canvas.texture().map(|(_, sz)| sz)
    }

    pub fn regions(&self) -> &RegionRects {
        &self.shell.regions
    }

    pub fn egui_ctx(&self) -> &egui::Context {
        &self.core.egui_ctx
    }

    pub fn visible_strings(&self) -> &[String] {
        &self.core.last_frame_texts
    }

    /// Bounding rectangle of the first visible text matching `needle` in the last frame.
    pub fn find_text_rect(&self, needle: &str) -> Option<egui::Rect> {
        self.core
            .last_frame_text_rects
            .iter()
            .find(|(text, _)| text == needle)
            .map(|(_, rect)| *rect)
    }

    pub fn accesskit_update(&self) -> Option<&egui::accesskit::TreeUpdate> {
        self.core.last_accesskit_update.as_ref()
    }

    pub fn focused_id(&self) -> Option<egui::Id> {
        self.core.egui_ctx.memory(|m| m.focused())
    }

    pub fn focused_accesskit_node(&self) -> Option<&egui::accesskit::Node> {
        let update = self.accesskit_update()?;
        let target = self
            .focused_id()
            .map_or(update.focus, |id| id.accesskit_id());
        update
            .nodes
            .iter()
            .find(|(id, _)| *id == target)
            .map(|(_, node)| node)
    }

    pub fn keyboard_focus_visible(&self) -> bool {
        self.core.focus.keyboard_focus_visible()
    }

    pub fn frames_presented(&self) -> u64 {
        self.redraw.frames_presented()
    }

    /// Next scheduled egui wakeup deadline, if any.
    pub fn next_repaint(&self) -> Option<Instant> {
        self.redraw.next_repaint()
    }

    pub fn adapter_kind(&self) -> ticad_render::gpu::DeviceKind {
        self.core.gpu.kind()
    }

    pub fn adapter_name(&self) -> &str {
        &self.core.gpu.adapter_name
    }

    pub fn cached_layer_count(&self) -> usize {
        self.core.canvas.cached_layer_count()
    }

    pub fn last_canvas_stats(&self) -> PassStats {
        self.core.canvas.last_stats()
    }

    pub fn is_canvas_rerender_pending(&self) -> bool {
        self.core.canvas.is_rerender_pending()
    }

    /// Render initial frames until layout and canvas texture settle, then enter idle state.
    pub fn render_initial(&mut self) {
        for i in 0..4 {
            self.redraw.mark_change();
            self.draw_frame(Vec::new(), Duration::from_millis(i * 16));
        }
        // Clear any trailing egui settle flag and initial wake so idle starts cleanly.
        let _ = self.redraw.take_should_draw();
        self.woken.store(false, Ordering::Release);
    }

    /// Returns `true` if a background wake signal arrived since the last check.
    pub fn is_woken(&self) -> bool {
        self.woken.load(Ordering::Acquire)
    }

    /// Simulate `ControlFlow::Wait`: only polls and draws if a background wake signal arrived.
    pub fn step_if_woken(&mut self, time: Duration) -> bool {
        if !self.woken.swap(false, Ordering::AcqRel) {
            return false;
        }
        self.step_idle(time)
    }

    /// Advance one idle tick with no input. Presents a frame only if a background change
    /// or scheduled egui repaint deadline arrived.
    pub fn step_idle(&mut self, time: Duration) -> bool {
        if self.shell.state.poll_changes() {
            self.redraw.mark_change();
        }
        self.redraw.poll_scheduled_repaint(Instant::now());
        if !self.redraw.take_should_draw() {
            return false;
        }
        self.draw_frame(Vec::new(), time);
        true
    }

    /// Deliver one input event and present the resulting frame.
    pub fn step_input(&mut self, event: egui::Event, time: Duration) -> bool {
        self.step_inputs(vec![event], time)
    }

    /// Deliver a batch of input events and present the resulting frame.
    pub fn step_inputs(&mut self, events: Vec<egui::Event>, time: Duration) -> bool {
        for _ in &events {
            self.shell.latency.on_input();
        }
        self.redraw.mark_input();
        if !self.redraw.take_should_draw() {
            return false;
        }
        self.draw_frame(events, time);
        true
    }

    #[cfg(feature = "testkit")]
    pub(crate) fn take_accesskit_update(&mut self) -> Option<egui::accesskit::TreeUpdate> {
        self.core.last_accesskit_update.take()
    }

    fn draw_frame(&mut self, events: Vec<egui::Event>, time: Duration) {
        let ppp = self.scale_factor;
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(self.size[0] as f32 / ppp, self.size[1] as f32 / ppp),
            )),
            time: Some(time.as_secs_f64()),
            events,
            ..Default::default()
        };
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(ppp);
        let state_changed = self.shell.state.poll_changes();
        let (_out, egui_next_repaint) =
            self.core
                .run(&mut self.shell, raw, &self.view, self.size);
        self.shell.latency.on_presented();
        self.redraw
            .record_presented(self.core.canvas_dirty, egui_next_repaint, state_changed);
    }

    pub fn screenshot_rgba(&self) -> Vec<u8> {
        ticad_render::gpu::read_texture(&self.core.gpu, &self.tex, self.size[0], self.size[1]).rgba
    }

    pub fn screenshot_png(&self) -> Vec<u8> {
        ticad_render::gpu::read_texture(&self.core.gpu, &self.tex, self.size[0], self.size[1])
            .to_png()
    }
}

/// Render the UI headlessly (no window) and save a PNG.
pub fn snapshot(
    board: Option<PathBuf>,
    out: &std::path::Path,
    size: [u32; 2],
    tl: &[String],
) -> Result<(), Box<dyn std::error::Error>> {
    let mut headless = HeadlessShell::new(board, size)?;
    for script in tl {
        for line in script.lines() {
            if let Some(r) = ticad_dsl::exec_line(&mut &headless.shell.state.handle, line)
                && r.reply.is_error
            {
                eprintln!("ticad gui --snapshot --tl '{line}': {}", r.reply.text);
            }
        }
    }
    headless.render_initial();
    std::fs::write(out, headless.screenshot_png())?;
    Ok(())
}
