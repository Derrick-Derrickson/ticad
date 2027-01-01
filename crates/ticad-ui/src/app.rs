//! Application shell, frame loop, and dockable workspace (ARCH_UI_001, ARCH_UI_002, UIG-007, UIG-109).
//!
//! The UI thread holds only editor state and the latest immutable board snapshot; every board
//! change is a registry command sent to the commit thread via [`EngineHandle`] (ARCH_CORE_005).

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ticad_core::{ChangeSet, Snapshot};
use ticad_edit::commands::board::{PREF_AUTOSAVE_HISTORY, PREF_AUTOSAVE_SECS};
use ticad_edit::keymap::KeymapHandle;
use ticad_edit::prefs::PrefsHandle;
use ticad_edit::units::UnitsHandle;
use ticad_edit::view_pan::MousePanMap;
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
pub use crate::panels::{DockEdge, Panel};
use crate::scale::{register_scale_prefs, DisplayScale};
use crate::tokens::{PortalColorScheme, ThemeMode, ThemeResolver, Tokens};
pub use crate::workspace::{Pane, Workspace};

/// Where a newly registered panel is docked in the `egui_tiles` tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockSide {
    Trailing,
    Bottom,
    Center,
}

impl From<DockSide> for DockEdge {
    fn from(side: DockSide) -> Self {
        match side {
            DockSide::Trailing => DockEdge::Trailing,
            DockSide::Bottom => DockEdge::Bottom,
            DockSide::Center => DockEdge::Center,
        }
    }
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
    pub panel_rects: HashMap<String, egui::Rect>,
    pub canvas: Option<egui::Rect>,
    pub command_line: Option<egui::Rect>,
    pub status_bar: Option<egui::Rect>,
}

/// A command on the commit thread: its ID and parameters, whether a hotkey or the command line
/// sent it, and where its reply arrives.
type PendingReply = (String, Params, bool, bool, Receiver<Reply>);

/// UI-thread editor state and latest board snapshot. Holds no `Engine` (ARCH_CORE_005).
pub struct ShellState {
    pub handle: EngineHandle,
    pub snapshot: Option<Arc<Snapshot>>,
    pub board_path: Option<PathBuf>,
    changes_rx: Option<Receiver<Arc<ChangeSet>>>,
    pending_replies: Vec<PendingReply>,
    pub log: Vec<String>,
    pub(crate) remote: Vec<Remote>,
    pub(crate) scene_cache: Option<(u64, Arc<ticad_model::Board>, Arc<GpuScene>)>,
    scene_worker: Option<SceneWorker>,
    pub(crate) view3d: crate::view3d::View3dShown,
    /// How many times a 3D view of this state has been drawn.
    pub view3d_draws: u64,
    pub(crate) gpu: Option<Gpu>,
    /// The bug-report handle and the UI scale last reported to it (0 before the first frame).
    bug_report: Option<(ticad_edit::bug_report::BugReportHandle, f32)>,
    pub editor: EditorState,
    pub overlays: crate::overlays::OverlayRegistry,
    pub(crate) label_settings: crate::overlays::LabelSettingsHandle,
    pub(crate) cursor_readout: crate::overlays::CursorReadoutHandle,
    pub(crate) cursor_settings: crate::overlays::CursorSettingsHandle,
    pub(crate) clearance_settings: crate::overlays::ClearanceSettingsHandle,
    pub(crate) grid_settings: crate::overlays::GridSettingsHandle,
    pub(crate) hover_settings: crate::overlays::HoverSettingsHandle,
    pub(crate) hover_tracker: crate::overlays::HoverTrackerHandle,
    /// Set by screenshot captures: the hover card waits on the wall clock, so whether it shows
    /// would depend on how fast the machine is. The user's preference is left alone.
    pub(crate) hover_card_suppressed: bool,
    pub fitted: bool,
    pub scrollbars: bool,
    pub rulers: bool,
    pub filter: LayerFilter,
    pub tokens: TokenModel,
    pub ui_tokens: Tokens,
    pub(crate) icons: crate::icons::IconCache,
    theme_handle: Option<ThemeHandle>,
    theme_resolver: ThemeResolver,
    theme_dirty: bool,
    language_handle: Option<LanguageHandle>,
    pub(crate) prefs_handle: Option<PrefsHandle>,
    pub(crate) console_echo: Option<ticad_edit::ConsoleEchoHandle>,
    pub(crate) keymap_handle: Option<KeymapHandle>,
    pub(crate) units_handle: Option<UnitsHandle>,
    pub(crate) net_report_handle: Option<ticad_edit::net_rows::NetReportHandle>,
    pub(crate) violation_nav_handle: Option<ticad_edit::violation_view::ViolationNavHandle>,
    pub(crate) pending_open_rule: Option<String>,
    /// A footprint library the Libraries panel is to be shown at, `None` inside for all of them.
    pub(crate) pending_open_library: Option<Option<String>>,
    pub(crate) pending_violations_filter: Option<ticad_edit::violation_view::SeverityFilter>,
    pub(crate) panel_context_menu_handled: bool,
    /// A context menu is open, so the canvas draws no hover card over it.
    pub(crate) context_menu_open: bool,
    last_units: ticad_model::numeric::LengthUnit,
    pub(crate) view_handle: Option<ViewHandle>,
    pub(crate) last_view_rev: u64,
    pub input: crate::input::InputRouter,
    pub gesture_recorder: ticad_edit::gesture::StrokeRecorder,
    pub scale: DisplayScale,
    pub antialiasing: Antialiasing,
    pub(crate) appearance_mapper: crate::canvas::appearance_map::AppearanceMapper,
    pub(crate) appearance_handle: Option<ticad_edit::appearance::AppearanceHandle>,
    pub(crate) last_appearance_rev: u64,
    pub(crate) board_group_id: crate::multi_view::BoardGroupId,
    pub journal_size: Option<u64>,
    last_autosave_check_ms: Option<u64>,
    pending_autosave: Option<Receiver<Result<bool, String>>>,
    pub(crate) board_bbox_cache: Option<(u64, usize, ticad_model::units::Rect)>,
    pub frame_ms: f32,
    pub(crate) frame_phases: crate::latency::PhaseTimings,
    pub status: crate::status::StatusBarState,
    pub progress: crate::progress::ProgressTracker,
    pub window_focused: bool,
    pub osd: crate::osd::OsdState,
    pub messages: crate::status::MessageBar,
    pub drc_prefill: crate::drc_prefill::DrcPrefillDialog,
    pub cmdline: crate::cmdline::CommandLineState,
    synced_jobs: bool,
    status_events: Vec<crate::status::StatusBarEvent>,
    message_events: Vec<crate::status::MessageBarEvent>,
    pub active_tool: String,
    pub tool_options: crate::tool_options::ToolOptionsState,
    pub selection_count: usize,
    tool_back_installed: bool,
    pending_tool_back: Arc<AtomicBool>,
    cursor_click_installed: bool,
    pending_cursor_clicks: Arc<Mutex<Vec<ticad_edit::kbd_cursor::CursorClickKind>>>,
    cursor_move_installed: bool,
    pending_cursor_moves:
        Arc<Mutex<Vec<(ticad_model::units::Point, ticad_edit::tool::Modifiers)>>>,
    pub(crate) kbd_cursor_active: bool,
    pub(crate) disk_diverged: bool,
    pending_save_params: Option<Params>,
    pub(crate) external_change_msg_id: Option<u64>,
    pub(crate) stale_zones_msg_id: Option<u64>,
    pub(crate) stale_zones_count: usize,
    pub(crate) stale_zones_dismissed: bool,
    /// The branch of the auto-routing run on screen, drawn in place of the board (`route_run`).
    pub(crate) route_branch: Option<Arc<ticad_model::Board>>,
    /// Counts the cached scenes that replaced one of another board at the same revision, so the
    /// canvas redraws for them.
    scene_serial: u64,
    /// The text of the auto-routing message bar while it is up.
    pub(crate) route_bar: Option<String>,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// Set by the scene and overlay workers when a result is ready, so [`Self::poll_changes`]
    /// reports a change and the next frame shows it (UIG-108: nothing deferred indefinitely).
    async_ready: Arc<AtomicBool>,
    /// Wake callback handed to the scene and overlay workers: sets `async_ready`, then wakes.
    async_wake: Arc<dyn Fn() + Send + Sync>,
    recovery_state_dir: Option<PathBuf>,
    track_active_board: bool,
    watch_on_open: bool,
    pending_open: Option<Receiver<Result<String, String>>>,
    last_pending_eco_gen: u64,
    last_has_pending_eco: bool,
    pub(crate) pending_eco_became_some: bool,
    pub(crate) open_preferences_requested: bool,
    pub(crate) open_shortcuts_requested: bool,
    pub(crate) open_toolbars_requested: bool,
    /// `(file, format)` of an `import.board` that waits for the Import Board dialog.
    pub(crate) open_import_board_requested: Option<(Option<String>, Option<String>)>,
    /// Translation report of the latest import, and a counter bumped with each one.
    pub(crate) import_report: Option<Arc<ticad_interop::import::ImportReport>>,
    pub(crate) import_report_gen: u64,
    show_import_report: bool,
    pub(crate) open_cleanup_requested: bool,
    pub(crate) open_update_footprints_requested: bool,
    pub(crate) open_global_footprints_requested: bool,
    /// A reuse command whose partial mapping waits for the mapping dialog.
    open_reuse_mapping_requested: Option<crate::dialogs::reuse_mapping::ReuseRequest>,
    /// Footprint UUIDs the mapping dialog marks on the canvas.
    pub reuse_highlight: Vec<String>,
    pub(crate) unsaved_cached: bool,
    pub(crate) canvas_layer_id: Option<egui::LayerId>,
    pub(crate) last_canvas_rect: Option<egui::Rect>,
    pub(crate) dialog_bounds: Option<egui::Rect>,
    pub pick_menu: crate::canvas::pick_menu::PickMenuState,
    pub(crate) manage_documents: bool,
    pub(crate) pending_document_opens: Vec<PathBuf>,
    pub(crate) route_options_in_flight: u32,
    pub(crate) last_route_options_error: Option<String>,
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
        Self::new_with_wake_and_resolver(handle, live, wake, ThemeResolver::system(), false)
    }

    /// Create `ShellState` with an explicit wakeup callback and [`ThemeResolver`].
    pub(crate) fn new_with_wake_and_resolver(
        handle: EngineHandle,
        live: Live,
        wake: Arc<dyn Fn() + Send + Sync>,
        mut theme_resolver: ThemeResolver,
        attach_default_prefs: bool,
    ) -> Self {
        let wake_commit = wake.clone();
        handle.set_wake(move || wake_commit());
        let async_ready = Arc::new(AtomicBool::new(false));
        let async_wake: Arc<dyn Fn() + Send + Sync> = {
            let ready = async_ready.clone();
            let wake = wake.clone();
            Arc::new(move || {
                ready.store(true, Ordering::Release);
                wake();
            })
        };
        let snapshot = handle.latest();
        let board_path = handle.path();
        let changes_rx = handle.changes();
        let has_board = snapshot.is_some() || board_path.is_some();
        let mut remote = Vec::new();
        let mut log = Vec::new();
        let mut status = crate::status::StatusBarState::new();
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
            remote.push(Remote::watch(board_path.clone(), wake.clone()));
            status.live_indicator = board_path.as_deref().map(crate::live::watch_indicator_text);
        }
        let bug_report_handle = handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.bug_report()));
        let theme_handle = handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.theme()));
        let language_handle = handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.language()));
        let prefs_handle = handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.prefs()));
        let console_echo = handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.console_echo()));
        let keymap_handle = handle.dispatcher().and_then(|d| {
            d.as_any().downcast_ref::<Registry>().map(|r| {
                crate::input::seed_default_bindings(r);
                r.keymap()
            })
        });
        let units_handle = handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.units()));
        let net_report_handle = handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.net_report()));
        let violation_nav_handle = handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.violation_nav()));
        let view_handle = handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.view()));
        let online_drc_handle = handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.online_drc()));
        let macro_handle = handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.macro_rec()));
        let selection_handle = handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.selection()));
        let ratsnest_handle = handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.ratsnest()));
        let select_filter_handle = handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.select_filter()));
        let relative_origin_handle = handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.relative_origin()));
        if let Some(th) = &theme_handle {
            theme_resolver.set_preference(th.get());
        }
        if let Some(lh) = &language_handle {
            crate::i18n::set_locale(&lh.get());
        }
        let journal_size = handle.journal_size();
        let recovery_state_dir = live.state_dir.clone();
        let recovery_status = handle.recovery_status();
        let mut scale = DisplayScale::default();
        let label_settings = crate::overlays::LabelSettingsHandle::default();
        let cursor_readout = crate::overlays::CursorReadoutHandle::default();
        let cursor_settings = crate::overlays::CursorSettingsHandle::default();
        let clearance_settings = crate::overlays::ClearanceSettingsHandle::default();
        let grid_settings = crate::overlays::GridSettingsHandle::default();
        let hover_settings = crate::overlays::HoverSettingsHandle::default();
        let hover_tracker = crate::overlays::HoverTrackerHandle::new();
        if let Some(ph) = &prefs_handle {
            let _ = ph.register_schema(register_scale_prefs);
            let _ = ph.register_schema(ticad_edit::console_echo::register_console_prefs);
            let _ = ph.register_schema(crate::overlays::labels::register_label_prefs);
            let _ = ph.register_schema(crate::overlays::cursor::register_cursor_prefs);
            let _ = ph.register_schema(crate::overlays::clearance::register_clearance_prefs);
            let _ = ph.register_schema(crate::overlays::grid::register_grid_prefs);
            let _ = ph.register_schema(crate::overlays::hover::register_hover_prefs);
            let _ = ph.register_schema(crate::status_fields::register_status_prefs);
            let _ = ph.register_schema(crate::session_restore::register_session_prefs);
            let _ = ph.register_schema(crate::widgets::table_sync::register_table_sync_prefs);
            if let Some(dir) = &recovery_state_dir {
                let _ = ph.attach(dir.join("prefs.toml"));
            } else if attach_default_prefs
                && let Some(prefs_path) = ticad_edit::prefs::Prefs::default_path()
            {
                let _ = ph.attach(prefs_path);
            }
            scale.sync_from_prefs(ph);
            label_settings.sync_from_prefs(ph);
            cursor_readout.sync_from_prefs(ph);
            cursor_settings.sync_from_prefs(ph);
            clearance_settings.sync_from_prefs(ph);
            grid_settings.sync_from_prefs(ph);
            hover_settings.sync_from_prefs(ph);
        }
        let antialiasing = Self::read_antialiasing(prefs_handle.as_ref());
        let ui_tokens =
            Tokens::for_theme(theme_resolver.resolve()).with_font_scale(scale.effective_font_scale());
        let mut editor = if let Some(tool) = handle.dispatcher().and_then(|d| {
            d.as_any().downcast_ref::<Registry>().map(|reg| {
                ticad_edit::tools::select::SelectTool::new_with_filter(
                    reg.selection().inner().clone(),
                    reg.appearance(),
                    reg.prefs(),
                    reg.select_filter(),
                )
            })
        }) {
            EditorState::with_default_tool(Box::new(tool))
        } else {
            EditorState::new()
        };
        if let Some(sf) = select_filter_handle {
            editor.attach_select_filter(sf);
        }
        if let Some(drc) = online_drc_handle {
            editor.attach_online_drc(drc);
        }
        if let Some(macro_rec) = macro_handle {
            editor.attach_macro(macro_rec);
        }
        if let Some(sel) = selection_handle {
            editor.attach_selection(sel);
        }
        if let Some(uh) = &units_handle {
            editor.attach_units(uh.clone());
        }
        if let Some(rn) = ratsnest_handle {
            editor.attach_ratsnest(rn);
        }
        if let Some(ro) = relative_origin_handle {
            editor.attach_relative_origin(ro);
        }
        editor.set_sheet_visible(view_handle.as_ref().is_some_and(ViewHandle::sheet));
        editor.set_grid_visible(view_handle.as_ref().is_none_or(ViewHandle::grid));
        editor.set_density_mode(
            view_handle
                .as_ref()
                .map_or(Default::default(), ViewHandle::density_map),
        );
        editor.attach_wake(wake.clone());
        editor.attach_jobs(handle.jobs());
        editor.set_route_settings(handle.route_settings());
        if let Some(sender) = handle.tool_state_sender() {
            editor.attach_tool_state_sender(sender);
        }
        status.journal_bytes = journal_size;
        status.rule_mode = editor.rule_mode();
        let last_units = units_handle
            .as_ref()
            .map(|uh| uh.get().unit)
            .unwrap_or(status.units);
        status.units = last_units;
        status.grid = snapshot.as_ref().and_then(|s| s.board.grids.active_grid()).map(|g| g.spacing_x);
        status.grid_hidden = !editor.grid_visible();
        status.zoom_pct = snapshot.as_ref().map(|_| zoom_percent(&editor.view));
        status.unrouted_count = snapshot
            .as_deref()
            .and_then(crate::status_unrouted::unrouted_count_from_snapshot);
        let appearance_handle = handle.dispatcher().and_then(|d| {
            d.as_any()
                .downcast_ref::<Registry>()
                .map(|reg| reg.appearance())
        });
        let analysis_handle = handle.dispatcher().and_then(|d| {
            d.as_any().downcast_ref::<Registry>().map(Registry::analysis)
        });
        let mut state = Self {
            handle,
            snapshot,
            board_path,
            changes_rx,
            pending_replies: Vec::new(),
            log,
            remote,
            scene_cache: None,
            scene_worker: None,
            view3d: Default::default(),
            view3d_draws: 0,
            gpu: None,
            bug_report: bug_report_handle.map(|h| (h, 0.0)),
            editor,
            overlays: {
                let mut reg = crate::overlays::OverlayRegistry::with_shell_settings(
                    label_settings.clone(),
                    cursor_settings.clone(),
                    clearance_settings.clone(),
                    grid_settings.clone(),
                    hover_settings.clone(),
                    hover_tracker.clone(),
                    cursor_readout.clone(),
                    appearance_handle.clone(),
                );
                if let Some(analysis) = analysis_handle {
                    crate::overlays::analysis::register(&mut reg, analysis, cursor_readout.clone());
                }
                reg.set_wake(async_wake.clone());
                reg
            },
            label_settings,
            cursor_readout,
            cursor_settings,
            clearance_settings,
            grid_settings,
            hover_settings,
            hover_tracker,
            hover_card_suppressed: false,
            fitted: false,
            scrollbars: view_handle.as_ref().is_some_and(ViewHandle::scrollbars),
            rulers: view_handle.as_ref().is_some_and(ViewHandle::rulers),
            filter: LayerFilter::Default,
            tokens: TokenModel::default(),
            ui_tokens,
            icons: crate::icons::IconCache::new(),
            theme_handle,
            theme_resolver,
            theme_dirty: true,
            language_handle,
            prefs_handle,
            console_echo,
            keymap_handle,
            units_handle,
            net_report_handle,
            violation_nav_handle,
            pending_open_rule: None,
            pending_open_library: None,
            pending_violations_filter: None,
            panel_context_menu_handled: false,
            context_menu_open: false,
            last_units,
            view_handle,
            last_view_rev: 0,
            input: crate::input::InputRouter::new(),
            gesture_recorder: ticad_edit::gesture::StrokeRecorder::new(),
            scale,
            antialiasing,
            appearance_mapper: crate::canvas::appearance_map::AppearanceMapper::new(),
            appearance_handle,
            last_appearance_rev: 0,
            board_group_id: crate::multi_view::next_board_group_id(),
            journal_size,
            last_autosave_check_ms: None,
            pending_autosave: None,
            board_bbox_cache: None,
            frame_ms: 0.0,
            frame_phases: crate::latency::PhaseTimings::default(),
            status,
            progress: crate::progress::ProgressTracker::new(),
            drc_prefill: crate::drc_prefill::DrcPrefillDialog::new(),
            cmdline: crate::cmdline::CommandLineState::new(),
            window_focused: true,
            osd: crate::osd::OsdState::default(),
            messages: crate::status::MessageBar::new(),
            synced_jobs: false,
            status_events: Vec::new(),
            message_events: Vec::new(),
            active_tool: crate::tr!("tool-select", context: "Default active tool name"),
            tool_options: crate::tool_options::ToolOptionsState::new(),
            selection_count: 0,
            tool_back_installed: false,
            pending_tool_back: Arc::new(AtomicBool::new(false)),
            cursor_click_installed: false,
            pending_cursor_clicks: Arc::new(Mutex::new(Vec::new())),
            cursor_move_installed: false,
            pending_cursor_moves: Arc::new(Mutex::new(Vec::new())),
            kbd_cursor_active: false,
            disk_diverged: false,
            pending_save_params: None,
            external_change_msg_id: None,
            stale_zones_msg_id: None,
            stale_zones_count: 0,
            stale_zones_dismissed: false,
            route_branch: None,
            route_bar: None,
            scene_serial: 0,
            wake,
            async_ready,
            async_wake,
            recovery_state_dir,
            track_active_board: false,
            watch_on_open: false,
            pending_open: None,
            last_pending_eco_gen: 0,
            last_has_pending_eco: false,
            pending_eco_became_some: false,
            open_preferences_requested: false,
            open_shortcuts_requested: false,
            open_toolbars_requested: false,
            open_import_board_requested: None,
            import_report: None,
            import_report_gen: 0,
            show_import_report: false,
            open_cleanup_requested: false,
            open_update_footprints_requested: false,
            open_global_footprints_requested: false,
            open_reuse_mapping_requested: None,
            reuse_highlight: Vec::new(),
            unsaved_cached: false,
            canvas_layer_id: None,
            last_canvas_rect: None,
            dialog_bounds: None,
            pick_menu: crate::canvas::pick_menu::PickMenuState::new(),
            manage_documents: false,
            pending_document_opens: Vec::new(),
            route_options_in_flight: 0,
            last_route_options_error: None,
        };
        state.refresh_unsaved();
        if let Some(status) = recovery_status {
            crate::recovery::post_recovery_message(&mut state, &status);
            crate::recovery_resume::resume_after_recovery(&mut state, &status);
        }
        state.sync_cursor_click_handler();
        state.sync_cursor_move_handler();
        crate::status_fields::sync_status_fields(&mut state);
        state
    }

    pub(crate) fn enable_active_board_tracking(&mut self) {
        self.track_active_board = true;
        if let Some(p) = &self.board_path {
            crate::recovery::record_open_board(self.recovery_state_dir.as_deref(), p);
        }
    }

    /// Post a non-modal inline message bar (ARCH_UI_013).
    pub fn notify(&mut self, msg: crate::status::Message) -> u64 {
        self.messages.notify(msg)
    }

    /// Wake callback for a worker whose result replaces what is on show: it asks for a frame
    /// when the result is ready (UIG-108).
    pub(crate) fn async_wake(&self) -> Arc<dyn Fn() + Send + Sync> {
        Arc::clone(&self.async_wake)
    }

    /// The background job scheduler used by the attached engine.
    pub fn jobs(&self) -> Arc<ticad_core::jobs::Jobs> {
        self.handle.jobs()
    }

    /// The analyses and latest results of the registry behind this shell (T3.114).
    pub fn analysis(&self) -> Option<ticad_edit::commands::analysis::AnalysisHandle> {
        self.handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(Registry::analysis))
    }

    /// Drain status bar interaction events emitted since the last call.
    pub fn drain_status_events(&mut self) -> Vec<crate::status::StatusBarEvent> {
        std::mem::take(&mut self.status_events)
    }

    /// Drain message bar interaction events emitted since the last call.
    pub fn drain_message_events(&mut self) -> Vec<crate::status::MessageBarEvent> {
        std::mem::take(&mut self.message_events)
    }

    fn handle_message_events(&mut self, events: Vec<crate::status::MessageBarEvent>) {
        for event in events {
            match &event {
                crate::status::MessageBarEvent::Action { id, action_id } => {
                    match action_id.as_str() {
                        crate::live::ACTION_FILE_CHANGE_RELOAD => {
                            self.messages.dismiss(*id);
                            self.external_change_msg_id = None;
                            self.send_command_inner("file.revert", Params::new(), true, false, false);
                        }
                        crate::live::ACTION_FILE_CHANGE_KEEP => {
                            self.messages.dismiss(*id);
                            self.external_change_msg_id = None;
                            self.disk_diverged = true;
                        }
                        crate::live::ACTION_SAVE_OVERWRITE_CONFIRM => {
                            self.messages.dismiss(*id);
                            self.disk_diverged = false;
                            let params = self.pending_save_params.take().unwrap_or_default();
                            self.send_command_inner("board.save", params, false, false, false);
                        }
                        crate::live::ACTION_SAVE_OVERWRITE_CANCEL => {
                            self.messages.dismiss(*id);
                            self.pending_save_params = None;
                        }
                        _ => {}
                    }
                }
                crate::status::MessageBarEvent::Dismissed { id } => {
                    if self.external_change_msg_id == Some(*id) {
                        self.external_change_msg_id = None;
                        self.disk_diverged = true;
                    }
                }
            }
            self.message_events.push(event);
        }
    }

    pub fn handle_status_events(&mut self, events: Vec<crate::status::StatusBarEvent>) {
        for event in events {
            match &event {
                crate::status::StatusBarEvent::CancelJob { key } => {
                    self.handle.jobs().cancel(key);
                    self.progress.mark_cancelled(key, &mut self.status);
                }
                crate::status::StatusBarEvent::NextUnrouted => {
                    crate::status_unrouted::on_unrouted_clicked(self);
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

    pub fn appearance_and_theme(
        &self,
    ) -> (
        ticad_edit::appearance::Appearance,
        ticad_edit::canvas_theme::CanvasTheme,
    ) {
        let Some(disp) = self.handle.dispatcher() else {
            return (
                ticad_edit::appearance::Appearance::default(),
                ticad_edit::canvas_theme::CanvasTheme::standard_dark(),
            );
        };
        let Some(reg) = disp.as_any().downcast_ref::<Registry>() else {
            return (
                ticad_edit::appearance::Appearance::default(),
                ticad_edit::canvas_theme::CanvasTheme::standard_dark(),
            );
        };
        let appearance = self
            .appearance_handle
            .as_ref()
            .map(ticad_edit::appearance::AppearanceHandle::get)
            .unwrap_or_else(|| reg.appearance().get());
        let theme = reg
            .theme_store()
            .resolve(appearance.theme_name())
            .unwrap_or_else(ticad_edit::canvas_theme::CanvasTheme::standard_dark);
        (appearance, theme)
    }

    pub(crate) fn sync_appearance(&mut self) -> bool {
        let rev = self
            .appearance_handle
            .as_ref()
            .map(ticad_edit::appearance::AppearanceHandle::revision)
            .or_else(|| {
                self.handle.dispatcher().and_then(|d| {
                    d.as_any()
                        .downcast_ref::<Registry>()
                        .map(|r| r.appearance().revision())
                })
            })
            .unwrap_or(0);
        if rev != self.last_appearance_rev {
            self.last_appearance_rev = rev;
            return true;
        }
        false
    }

    pub(crate) fn sync_antialiasing(&mut self) -> bool {
        let next = Self::read_antialiasing(self.prefs_handle.as_ref());
        if next != self.antialiasing {
            self.antialiasing = next;
            return true;
        }
        false
    }

    pub(crate) fn sync_label_settings(&mut self) -> bool {
        self.prefs_handle
            .as_ref()
            .is_some_and(|ph| self.label_settings.sync_from_prefs(ph))
    }

    pub(crate) fn sync_cursor_readout(&mut self) -> bool {
        let mut changed = self
            .prefs_handle
            .as_ref()
            .is_some_and(|ph| self.cursor_readout.sync_from_prefs(ph));
        if let Some(d) = self.handle.dispatcher()
            && let Some(reg) = d.as_any().downcast_ref::<Registry>()
        {
            let app = reg.appearance().get();
            if self.cursor_readout.get().appearance != app {
                self.cursor_readout.set_appearance(app);
                changed = true;
            }
        }
        changed
    }

    pub(crate) fn sync_cursor_settings(&mut self) -> bool {
        self.prefs_handle
            .as_ref()
            .is_some_and(|ph| self.cursor_settings.sync_from_prefs(ph))
    }

    pub(crate) fn sync_clearance_settings(&mut self) -> bool {
        self.prefs_handle
            .as_ref()
            .is_some_and(|ph| self.clearance_settings.sync_from_prefs(ph))
    }

    pub(crate) fn sync_grid_settings(&mut self) -> bool {
        self.prefs_handle
            .as_ref()
            .is_some_and(|ph| self.grid_settings.sync_from_prefs(ph))
    }

    pub(crate) fn sync_hover_settings(&mut self) -> bool {
        self.prefs_handle
            .as_ref()
            .is_some_and(|ph| self.hover_settings.sync_from_prefs(ph))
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

    /// Read the active mouse/wheel pan settings from preferences.
    pub(crate) fn mouse_pan_map(&self) -> MousePanMap {
        self.prefs_handle
            .as_ref()
            .map(MousePanMap::from_prefs)
            .unwrap_or_default()
    }

    /// Read the active mouse stroke gesture settings from preferences.
    pub fn gesture_settings(&self) -> ticad_edit::gesture::GestureSettings {
        self.prefs_handle
            .as_ref()
            .map(ticad_edit::gesture::GestureSettings::from_prefs)
            .unwrap_or_default()
    }

    /// Shared view handle for synchronous view commands and history.
    pub fn view_handle(&self) -> Option<&ViewHandle> {
        self.view_handle.as_ref()
    }

    /// Shared appearance handle for layer visibility, opacity, and active layer state.
    pub fn appearance_handle(&self) -> Option<&ticad_edit::appearance::AppearanceHandle> {
        self.appearance_handle.as_ref()
    }

    /// Shared keymap handle for shortcut resolution and binding management.
    pub fn keymap_handle(&self) -> Option<KeymapHandle> {
        self.keymap_handle.clone()
    }

    fn sync_units_from_handle(&mut self) -> bool {
        let Some(uh) = &self.units_handle else {
            return false;
        };
        let u = uh.get().unit;
        if u != self.last_units {
            self.last_units = u;
            self.status.units = u;
            true
        } else {
            false
        }
    }

    /// Shared preferences handle attached to this shell, if any.
    pub fn prefs_handle(&self) -> Option<&PrefsHandle> {
        self.prefs_handle.as_ref()
    }

    /// Detach the preferences handle (used by tests to exercise the unavailable-prefs dialog state).
    pub fn clear_prefs_handle(&mut self) {
        self.prefs_handle = None;
    }

    /// Push local `editor.view` changes to the shared [`ViewHandle`] and update status zoom.
    pub(crate) fn push_view_to_handle(&mut self) {
        if let Some(vh) = &self.view_handle {
            self.last_view_rev = vh.set_state(self.editor.view.clone());
        }
        self.status.zoom_pct = self.snapshot.as_ref().map(|_| zoom_percent(&self.editor.view));
    }

    /// Push local `editor.view` changes from a continuous pan or zoom gesture to [`ViewHandle`].
    pub(crate) fn record_view_gesture(&mut self) {
        if let Some(vh) = &self.view_handle {
            self.last_view_rev = vh.record_continuous(self.editor.view.clone(), Instant::now());
        }
        self.status.zoom_pct = self.snapshot.as_ref().map(|_| zoom_percent(&self.editor.view));
    }

    fn sync_view_from_handle(&mut self) -> bool {
        let Some(vh) = self.view_handle.clone() else {
            return false;
        };
        let rev = vh.rev();
        let scrollbars = vh.scrollbars();
        let rulers = vh.rulers();
        let sheet = vh.sheet();
        let grid = vh.grid();
        let density_map = vh.density_map();
        if rev != self.last_view_rev {
            self.editor.view = vh.state();
            self.last_view_rev = rev;
            self.scrollbars = scrollbars;
            self.rulers = rulers;
            self.editor.set_sheet_visible(sheet);
            self.editor.set_grid_visible(grid);
            self.editor.set_density_mode(density_map);
            self.status.grid_hidden = !grid;
            self.status.zoom_pct = self.snapshot.as_ref().map(|_| zoom_percent(&self.editor.view));
            if let Some(bc) = vh.take_board_cursor() {
                self.apply_board_cursor(bc);
            }
            if let Some(msg) = vh.take_status_message() {
                self.status.set_transient(msg);
            }
            true
        } else {
            let mut changed = false;
            if scrollbars != self.scrollbars {
                self.scrollbars = scrollbars;
                changed = true;
            }
            if rulers != self.rulers {
                self.rulers = rulers;
                changed = true;
            }
            if sheet != self.editor.sheet_visible() {
                self.editor.set_sheet_visible(sheet);
                changed = true;
            }
            if grid != self.editor.grid_visible() {
                self.editor.set_grid_visible(grid);
                self.status.grid_hidden = !grid;
                changed = true;
            }
            if density_map != self.editor.density_mode() {
                self.editor.set_density_mode(density_map);
                changed = true;
            }
            if let Some(bc) = vh.take_board_cursor() {
                self.apply_board_cursor(bc);
                changed = true;
            }
            if let Some(msg) = vh.take_status_message() {
                self.status.set_transient(msg);
                changed = true;
            }
            changed
        }
    }

    fn is_ui_thread_view_command(&self, id: &str) -> bool {
        if id == "drc.next" || id == "drc.prev" {
            return true;
        }
        if (!id.starts_with("view.")
            && !id.starts_with("cursor.")
            && !id.starts_with("ui.toolbar_")
            && !id.starts_with("ui.menu_"))
            || id == "view.render"
        {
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

    /// Keep the registry's `ToolBackHandle` synchronized with whether the UI's active tool
    /// currently has a confirmed step that `tool.back` can remove.
    pub fn sync_tool_back_handler(&mut self) {
        let want = self.editor.can_step_back();
        if want == self.tool_back_installed {
            return;
        }
        let Some(dispatcher) = self.handle.dispatcher() else {
            return;
        };
        let Some(reg) = dispatcher.as_any().downcast_ref::<Registry>() else {
            return;
        };
        if want {
            let pending = Arc::clone(&self.pending_tool_back);
            reg.tool_back().set_handler(move || {
                pending.store(true, Ordering::Release);
                true
            });
        } else {
            reg.tool_back().clear_handler();
        }
        self.tool_back_installed = want;
    }

    /// Keep the registry's `CursorClickHandle` synchronized with whether a canvas/board is open.
    pub fn sync_cursor_click_handler(&mut self) {
        let want = self.snapshot.is_some();
        if want == self.cursor_click_installed {
            return;
        }
        let Some(dispatcher) = self.handle.dispatcher() else {
            return;
        };
        let Some(reg) = dispatcher.as_any().downcast_ref::<Registry>() else {
            return;
        };
        if want {
            let pending = Arc::clone(&self.pending_cursor_clicks);
            let wake = Arc::clone(&self.wake);
            reg.cursor_click().set_handler(move |kind| {
                pending.lock().unwrap().push(kind);
                wake();
                true
            });
        } else {
            reg.cursor_click().clear_handler();
        }
        self.cursor_click_installed = want;
    }

    /// Keep the registry's `CursorMoveHandle` synchronized with whether a canvas/board is open.
    pub fn sync_cursor_move_handler(&mut self) {
        let want = self.snapshot.is_some();
        if !want {
            self.kbd_cursor_active = false;
            if let Some(vh) = &self.view_handle {
                vh.set_kbd_cursor(None);
            }
        }
        if want == self.cursor_move_installed {
            return;
        }
        let Some(dispatcher) = self.handle.dispatcher() else {
            return;
        };
        let Some(reg) = dispatcher.as_any().downcast_ref::<Registry>() else {
            return;
        };
        if want {
            let pending = Arc::clone(&self.pending_cursor_moves);
            let wake = Arc::clone(&self.wake);
            reg.cursor_move().set_handler(move |pt, mods| {
                pending.lock().unwrap().push((pt, mods));
                wake();
            });
        } else {
            reg.cursor_move().clear_handler();
        }
        self.cursor_move_installed = want;
    }

    fn apply_board_cursor(&mut self, point: ticad_model::units::Point) {
        self.apply_cursor_with_modifiers(point, ticad_edit::tool::Modifiers::NONE);
    }

    fn apply_cursor_with_modifiers(
        &mut self,
        point: ticad_model::units::Point,
        modifiers: ticad_edit::tool::Modifiers,
    ) {
        crate::status_fields::sync_cursor_fields(self, point);
        self.kbd_cursor_active = true;
        let tool_commands = if let Some(snap) = self.snapshot.clone() {
            let step = ticad_edit::kbd_cursor::apply_cursor_position(
                &mut self.editor,
                point,
                modifiers,
                &snap,
            );
            self.sync_tool_back_handler();
            step.commands
        } else {
            self.editor.set_cursor(ticad_edit::state::CursorState {
                raw: point,
                snapped: point,
                snap_kind: ticad_edit::snap::SnapKind::Grid,
                snap_target: None,
            });
            Vec::new()
        };
        for cmd in tool_commands {
            self.send_command(&cmd.id, cmd.params);
        }
    }

    fn drain_pending_cursor_moves(&mut self) -> bool {
        let moves = {
            let mut guard = self.pending_cursor_moves.lock().unwrap();
            if guard.is_empty() {
                return false;
            }
            std::mem::take(&mut *guard)
        };
        for (point, modifiers) in moves {
            self.apply_cursor_with_modifiers(point, modifiers);
        }
        true
    }

    fn drain_pending_cursor_clicks(&mut self) -> bool {
        let kinds = {
            let mut guard = self.pending_cursor_clicks.lock().unwrap();
            if guard.is_empty() {
                return false;
            }
            std::mem::take(&mut *guard)
        };
        let Some(snap) = self.snapshot.clone() else {
            return false;
        };
        let mut tool_commands = Vec::new();
        for kind in kinds {
            let steps = ticad_edit::kbd_cursor::click_at_cursor(
                &mut self.editor,
                kind,
                ticad_edit::tool::Modifiers::NONE,
                &snap,
            );
            for step in steps {
                tool_commands.extend(step.commands);
            }
        }
        self.sync_tool_back_handler();
        for cmd in tool_commands {
            self.send_command(&cmd.id, cmd.params);
        }
        true
    }

    fn board_file_name(&self) -> String {
        self.board_path
            .as_deref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                self.board_path
                    .as_deref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default()
            })
    }

    fn board_diverged_on_disk(&self) -> bool {
        let Some(path) = self.board_path.as_deref() else {
            return false;
        };
        let Some(expected) = self.handle.query(|e| e.last_saved_hash()).flatten() else {
            return false;
        };
        let Ok(bytes) = std::fs::read(path) else {
            return false;
        };
        ticad_project::board_hash(&bytes) != expected
    }

    fn handle_command_reply(&mut self, cmd: &str, reply: &Reply) {
        match cmd {
            "file.revert" => {
                if reply.is_error {
                    let file_name = self.board_file_name();
                    let msg = crate::status::Message::warning(crate::tr!(
                        "live-reload-failed",
                        context: "Message bar warning when reloading the externally modified board file fails",
                        file = file_name,
                        error = reply.text.clone()
                    ))
                    .with_key(crate::live::EXTERNAL_FILE_CHANGE_KEY)
                    .with_action(
                        crate::live::ACTION_FILE_CHANGE_RELOAD,
                        crate::tr!(
                            "live-action-reload",
                            context: "Action button on external file change message bar to reload from disk"
                        ),
                    )
                    .with_action(
                        crate::live::ACTION_FILE_CHANGE_KEEP,
                        crate::tr!(
                            "live-action-keep",
                            context: "Action button on external file change message bar to keep local in-memory edits"
                        ),
                    );
                    self.external_change_msg_id = Some(self.notify(msg));
                } else {
                    self.disk_diverged = false;
                    self.pending_save_params = None;
                    self.external_change_msg_id = None;
                    self.messages.dismiss_key(crate::live::SAVE_OVERWRITE_WARNING_KEY);
                    self.messages.dismiss_key(crate::live::EXTERNAL_FILE_CHANGE_KEY);
                }
            }
            "board.open" | "board.save" | "import.board" if !reply.is_error => {
                if cmd == "import.board" {
                    self.import_report = self
                        .handle
                        .query(|e| e.last_import_report().cloned())
                        .flatten()
                        .map(Arc::new);
                    self.import_report_gen += 1;
                    self.show_import_report = true;
                }
                self.disk_diverged = false;
                self.pending_save_params = None;
                self.external_change_msg_id = None;
                self.messages.dismiss_key(crate::live::SAVE_OVERWRITE_WARNING_KEY);
                self.messages.dismiss_key(crate::live::EXTERNAL_FILE_CHANGE_KEY);
                self.refresh_unsaved();
            }
            "route.options" => {
                self.route_options_in_flight = self.route_options_in_flight.saturating_sub(1);
                if reply.is_error {
                    self.status.set_transient(reply.text.clone());
                    self.last_route_options_error = Some(reply.text.clone());
                } else {
                    self.refresh_unsaved();
                }
            }
            // A missing page or missing documentation must be seen with the console closed.
            "help.open" | "help.contents" => self.status.set_transient(reply.text.clone()),
            _ => {
                if !reply.is_error {
                    self.refresh_unsaved();
                }
            }
        }
        self.editor
            .on_command_result(cmd, !reply.is_error, self.snapshot.as_deref());
        self.sync_tool_routes();
    }

    /// Hand the engine's route in progress (a track or a differential pair) to the active tool.
    fn sync_tool_routes(&mut self) {
        let route = self.handle.active_route();
        self.editor
            .sync_route(route.as_deref(), self.snapshot.as_deref());
        let pair = self.handle.active_pair_route();
        self.editor
            .sync_pair_route(pair.as_deref(), self.snapshot.as_deref());
    }

    fn open_under_cursor_popup(
        &mut self,
        id: &str,
        params: &Params,
    ) -> Option<ticad_model::units::Point> {
        let snap = self.snapshot.clone()?;
        let point = match (params.length("x"), params.length("y")) {
            (Some(x), Some(y)) => ticad_model::units::Point::new(x, y),
            _ => self
                .editor
                .cursor()
                .map(|c| c.raw)
                .unwrap_or(self.editor.view.center),
        };
        let screen_pos = if let Some(rect) = self.last_canvas_rect {
            let vp = ticad_edit::view::ViewportSize::new(rect.width() as f64, rect.height() as f64);
            let sp = self.editor.view.board_to_screen(point, vp);
            egui::pos2(rect.min.x + sp.x as f32, rect.min.y + sp.y as f32)
        } else {
            egui::pos2(200.0, 200.0)
        };
        if id == "inspect.under_cursor" {
            let (appearance, _) = self.appearance_and_theme();
            let candidates = ticad_edit::pick::pick(
                point,
                crate::canvas::pick_menu::UNDER_CURSOR_RADIUS_NM,
                &self.editor.select_filter().get(),
                &appearance,
                &snap,
            );
            self.pick_menu
                .open_objects_under_cursor(screen_pos, &candidates, &snap.board);
        } else if id == "drc.under_cursor" {
            use crate::canvas::pick_menu::ViolationSource;
            let markers = crate::canvas::pick_menu::SnapshotViolationSource.violations_at(
                &snap,
                point,
                crate::canvas::pick_menu::UNDER_CURSOR_RADIUS_NM,
            );
            self.pick_menu
                .open_violations_under_cursor(screen_pos, &markers);
        }
        Some(point)
    }

    pub(crate) fn apply_pick_menu_actions(
        &mut self,
        actions: Vec<crate::canvas::pick_menu::PickMenuAction>,
    ) {
        use crate::canvas::pick_menu::PickMenuAction;
        for action in actions {
            match action {
                PickMenuAction::SelectObject { uuid, modifiers } => {
                    if modifiers.shift {
                        self.editor.selection.add(uuid);
                    } else if modifiers.ctrl {
                        self.editor.selection.toggle(uuid);
                    } else {
                        self.editor.selection.replace([uuid]);
                    }
                    let items = self.editor.selection.items().to_vec();
                    if let Some(sh) = self.editor.shared_selection() {
                        sh.replace(items.clone());
                    }
                    let _ = self
                        .handle
                        .invoke_read("select.set", Params::new().text("items", &items.join(" ")));
                }
                PickMenuAction::ZoomObject { uuid } => {
                    self.trigger_pick_menu_object_zoom(&uuid);
                }
                PickMenuAction::InspectObject { uuid } => {
                    self.trigger_pick_menu_object_inspect(&uuid);
                }
                PickMenuAction::SelectViolation { selection_id } => {
                    self.trigger_pick_menu_violation_select(&selection_id);
                }
                PickMenuAction::ZoomViolation { goto_target } => {
                    self.trigger_pick_menu_violation_zoom(&goto_target);
                }
                PickMenuAction::InspectViolation { key } => {
                    self.trigger_pick_menu_violation_inspect(&key);
                }
            }
        }
    }

    pub fn trigger_pick_menu_object_select(&mut self, uuid: &str) {
        self.editor.selection.replace([uuid.to_owned()]);
        if let Some(sh) = self.editor.shared_selection() {
            sh.replace(self.editor.selection.items().to_vec());
        }
        let _ = self
            .handle
            .invoke_read("select.set", Params::new().text("items", uuid));
        self.pick_menu.close();
    }

    pub fn trigger_pick_menu_object_zoom(&mut self, uuid: &str) {
        self.editor.selection.replace([uuid.to_owned()]);
        if let Some(sh) = self.editor.shared_selection() {
            sh.replace(self.editor.selection.items().to_vec());
        }
        let _ = self
            .handle
            .invoke_read("select.set", Params::new().text("items", uuid));
        self.send_command("view.zoom_fit_selection", Params::new());
        self.pick_menu.close();
    }

    pub fn trigger_pick_menu_object_inspect(&mut self, uuid: &str) {
        self.editor.selection.replace([uuid.to_owned()]);
        if let Some(sh) = self.editor.shared_selection() {
            sh.replace(self.editor.selection.items().to_vec());
        }
        let reply = self
            .handle
            .invoke_read("inspect.report", Params::new().text("item", uuid));
        if !reply.text.is_empty() {
            if reply.is_error {
                self.status.set_transient(reply.text.clone());
            }
            self.log.push(reply.text);
        }
        self.pick_menu.close();
    }

    pub fn trigger_pick_menu_violation_select(&mut self, selection_id: &str) {
        self.editor.selection.replace([selection_id.to_owned()]);
        if let Some(sh) = self.editor.shared_selection() {
            sh.replace(self.editor.selection.items().to_vec());
        }
        self.pick_menu.close();
    }

    pub fn trigger_pick_menu_violation_zoom(&mut self, goto_target: &str) {
        self.send_command("view.goto", Params::new().text("target", goto_target));
        self.pick_menu.close();
    }

    pub fn trigger_pick_menu_violation_inspect(&mut self, key: &ticad_drc::ViolationKey) {
        let sel_id = ticad_edit::overlays::markers::marker_selection_id(key);
        self.editor.selection.replace([sel_id]);
        if let Some(sh) = self.editor.shared_selection() {
            sh.replace(self.editor.selection.items().to_vec());
        }
        let summary = if let Some(snap) = self.snapshot.as_ref() {
            ticad_edit::overlays::markers::collect_markers(snap)
                .iter()
                .find(|m| &m.key == key)
                .map(|m| {
                    let entry = crate::canvas::pick_menu::ViolationEntry::from_marker(m);
                    if entry.detail.is_empty() {
                        crate::tr!(
                            "violation-marker-status",
                            context: "Status bar summary when inspecting a DRC violation marker",
                            label = entry.label.as_str()
                        )
                    } else {
                        crate::tr!(
                            "violation-marker-status-detail",
                            context: "Status bar summary with item details when inspecting a DRC violation marker",
                            label = entry.label.as_str(),
                            detail = entry.detail.as_str()
                        )
                    }
                })
                .unwrap_or_else(|| key.to_string())
        } else {
            key.to_string()
        };
        self.status.set_transient(summary.clone());
        self.log.push(summary);
        self.pick_menu.close();
        crate::panels::violations_actions::open_library_differences(self, key.check, &key.item_uuids);
    }

    /// Activate an interactive canvas tool (any id in [`crate::menus::INTERACTIVE_TOOL_IDS`]) via `EditorState::activate_tool`.
    pub fn activate_interactive_tool(&mut self, tool_id: &str) -> bool {
        if !crate::menus::INTERACTIVE_TOOL_IDS.contains(&tool_id) {
            return false;
        }
        let Some(snap) = self.snapshot.clone() else {
            return false;
        };
        let (selection, appearance, units) = if let Some(d) = self.handle.dispatcher()
            && let Some(reg) = d.as_any().downcast_ref::<Registry>()
        {
            (
                reg.selection().inner().clone(),
                reg.appearance(),
                reg.units(),
            )
        } else {
            (
                self.editor
                    .shared_selection()
                    .map(|s| s.inner().clone())
                    .unwrap_or_else(|| {
                        Arc::new(std::sync::Mutex::new(self.editor.selection.clone()))
                    }),
                ticad_edit::appearance::AppearanceHandle::default(),
                ticad_edit::units::UnitsHandle::default(),
            )
        };
        match tool_id {
            "select" => {
                while self
                    .editor
                    .active_tool_id()
                    .is_some_and(|id| id != "select")
                {
                    if self.editor.pop_tool(&snap).is_none() {
                        break;
                    }
                }
                self.active_tool = crate::tr!("tool-select", context: "Default active tool name");
                true
            }
            "move" => {
                let snapper = self.tool_snapper(&appearance, false);
                let tool = ticad_edit::tools::MoveTool::new(selection, appearance, units)
                    .with_snapper(snapper);
                let step = self.editor.activate_tool(Box::new(tool), &snap);
                self.sync_tool_back_handler();
                self.active_tool = crate::tr!("tool-move", context: "Toolbox move tool name");
                for cmd in step.commands {
                    self.send_command(&cmd.id, cmd.params);
                }
                true
            }
            "route" => {
                let snapper = self.tool_snapper(&appearance, true);
                let tool = ticad_edit::tools::RouteTool::new_with_settings(
                    appearance,
                    self.handle.route_settings(),
                )
                .with_snapper(snapper)
                .with_units(units);
                let step = self.editor.activate_tool(Box::new(tool), &snap);
                if let Some(active_route) = self.handle.active_route() {
                    self.editor.sync_route(Some(&active_route), Some(&snap));
                }
                if let Some(pair) = self.handle.active_pair_route() {
                    self.editor.sync_pair_route(Some(&pair), Some(&snap));
                }
                self.sync_tool_back_handler();
                self.active_tool = crate::tr!("tool-route", context: "Toolbox route tool name");
                for cmd in step.commands {
                    self.send_command(&cmd.id, cmd.params);
                }
                true
            }
            "draw" => {
                let snapper = self.tool_snapper(&appearance, false);
                let tool = ticad_edit::tools::DrawTool::new(appearance)
                    .with_units(units)
                    .with_snapper(snapper);
                let step = self.editor.activate_tool(Box::new(tool), &snap);
                self.sync_tool_back_handler();
                self.active_tool = crate::tr!("tool-draw", context: "Toolbox draw tool name");
                for cmd in step.commands {
                    self.send_command(&cmd.id, cmd.params);
                }
                true
            }
            "drag" => {
                let tool = ticad_edit::tools::DragTool::new(selection, appearance)
                    .with_units(units);
                let step = self.editor.activate_tool(Box::new(tool), &snap);
                self.sync_tool_back_handler();
                self.active_tool = crate::tr!("tool-drag", context: "Toolbox drag tool name");
                for cmd in step.commands {
                    self.send_command(&cmd.id, cmd.params);
                }
                true
            }
            "sketch_route" => {
                let selection = ticad_edit::selection::SelectionHandle::from_arc(selection);
                let tool = ticad_edit::tools::SketchRouteTool::new(selection, appearance);
                let step = self.editor.activate_tool(Box::new(tool), &snap);
                self.sync_tool_back_handler();
                self.active_tool = crate::tr!("tool-sketch-route", context: "Toolbox sketch route tool name");
                for cmd in step.commands {
                    self.send_command(&cmd.id, cmd.params);
                }
                true
            }
            "wire_bond" => {
                let tool = ticad_edit::tools::WireBondTool::new(appearance);
                let step = self.editor.activate_tool(Box::new(tool), &snap);
                self.sync_tool_back_handler();
                self.active_tool = crate::tr!("tool-wire-bond", context: "Toolbox wire bond tool name");
                for cmd in step.commands {
                    self.send_command(&cmd.id, cmd.params);
                }
                true
            }
            "vertex" => {
                let tool = ticad_edit::tools::VertexTool::new(selection);
                let step = self.editor.activate_tool(Box::new(tool), &snap);
                self.sync_tool_back_handler();
                self.active_tool = crate::tr!("tool-vertex", context: "Toolbox vertex tool name");
                for cmd in step.commands {
                    self.send_command(&cmd.id, cmd.params);
                }
                true
            }
            "select.lasso" => {
                let select_filter = if let Some(d) = self.handle.dispatcher()
                    && let Some(reg) = d.as_any().downcast_ref::<Registry>()
                {
                    reg.select_filter()
                } else {
                    ticad_edit::select_filter::SelectFilterHandle::default()
                };
                let prefs = self.prefs_handle.clone().unwrap_or_default();
                let tool = ticad_edit::tools::select_shapes::SelectLassoTool::new(
                    ticad_edit::selection::SelectionHandle::from_arc(selection),
                    appearance,
                    prefs,
                    select_filter,
                );
                let step = self.editor.activate_tool(Box::new(tool), &snap);
                self.sync_tool_back_handler();
                self.active_tool = crate::tr!("tool-lasso", context: "Toolbox lasso select tool name");
                for cmd in step.commands {
                    self.send_command(&cmd.id, cmd.params);
                }
                true
            }
            "measure" => {
                let snapper = self.tool_snapper(&appearance, true);
                let tool = ticad_edit::tools::MeasureTool::new(appearance)
                    .with_units(units)
                    .with_snapper(snapper);
                let step = self.editor.activate_tool(Box::new(tool), &snap);
                self.sync_tool_back_handler();
                self.active_tool = crate::tr!("tool-measure", context: "Toolbox measure tool name");
                for cmd in step.commands {
                    self.send_command(&cmd.id, cmd.params);
                }
                true
            }
            _ => false,
        }
    }

    fn tool_snapper(
        &self,
        appearance: &ticad_edit::appearance::AppearanceHandle,
        include_hotspots: bool,
    ) -> Arc<ticad_edit::snap::Snapper> {
        let mut snapper = match &self.prefs_handle {
            Some(prefs) => ticad_edit::snap::Snapper::with_prefs(prefs.clone()),
            None => ticad_edit::snap::Snapper::new(),
        };
        if include_hotspots {
            let source = match &self.prefs_handle {
                Some(prefs) => ticad_edit::snap_objects::ObjectHotspotSource::with_prefs(
                    prefs.clone(),
                ),
                None => ticad_edit::snap_objects::ObjectHotspotSource::new(),
            }
            .with_appearance(appearance.clone());
            snapper.add_source(Box::new(source));
        }
        Arc::new(snapper)
    }

    /// Send a registry command to the commit thread without blocking the UI thread.
    /// Read-only view commands are answered synchronously on the UI thread so they never
    /// enter the commit queue and take effect in the same frame (ARCH_UI_005).
    pub fn send_command(&mut self, id: &str, params: Params) {
        self.send_command_inner(id, params, true, false, false);
    }

    /// Send a registry command invoked from the main-window command line.
    pub fn send_command_from_cmdline(&mut self, id: &str, params: Params) {
        self.send_command_inner(id, params, true, false, true);
    }

    /// Send a registry command invoked by a hotkey; if the reply declares an indicator,
    /// show it on the canvas OSD (REQ_UI_078, UIG-062).
    pub fn send_command_from_hotkey(&mut self, id: &str, params: Params) {
        self.send_command_inner(id, params, true, true, false);
    }

    fn send_command_inner(
        &mut self,
        id: &str,
        mut params: Params,
        check_overwrite: bool,
        from_hotkey: bool,
        from_cmdline: bool,
    ) {
        if id == "route.begin" && params.0.is_empty() && !from_cmdline {
            let _ = self.activate_interactive_tool("route");
            return;
        }
        if id == "route.cleanup" && params.0.is_empty() && !from_cmdline {
            self.open_cleanup_requested = true;
            return;
        }
        if id == "footprint.update" && params.0.is_empty() && !from_cmdline {
            self.open_update_footprints_requested = true;
            return;
        }
        if id == "footprint.update_matching" && params.0.is_empty() && !from_cmdline {
            self.open_global_footprints_requested = true;
            return;
        }
        // The menu and palette start a pair on the canvas: the route tool in pair mode.
        if id == "route.pair" && params.0.is_empty() && !from_cmdline {
            if self.activate_interactive_tool("route")
                && let Some(snap) = self.snapshot.clone()
            {
                let on = ticad_engine::command::Value::Bool(true);
                let input = ticad_edit::tool::Input::Value { name: "pair".into(), value: on };
                let _ = self.editor.on_input(&input, &snap);
            }
            return;
        }
        // The menu and palette take the sketch from the canvas, with the sketch tool.
        if id == "route.sketch" && params.0.is_empty() && !from_cmdline {
            let _ = self.activate_interactive_tool("sketch_route");
            return;
        }
        // The menu and palette place bonds on the canvas, with the bonding tool.
        if id == "place.wire_bond" && params.0.is_empty() && !from_cmdline {
            let _ = self.activate_interactive_tool("wire_bond");
            return;
        }
        if id == "edit.move" && params.0.is_empty() && from_hotkey {
            let _ = self.activate_interactive_tool("move");
            return;
        }
        if id == "check.drc" && params.bool("refill").is_none() {
            let stale_count = self
                .snapshot
                .as_deref()
                .map_or(0, crate::notifications::stale_zone_count);
            if stale_count > 0 {
                if crate::drc_prefill::DrcPrefillDialog::always_refill_enabled(
                    self.prefs_handle.as_ref(),
                ) {
                    params = params.with("refill", ticad_engine::command::Value::Bool(true));
                } else {
                    self.drc_prefill.open(stale_count, params, from_hotkey);
                    return;
                }
            }
        }
        // The layer mapping is a decision to make before the import runs (UIG-090). A typed
        // command line, or a call that already carries `map`, runs as given.
        if id == "import.board" && !from_cmdline && params.get("map").is_none() {
            let text = |name| params.str(name).filter(|s| !s.is_empty()).map(str::to_owned);
            self.open_import_board_requested = Some((text("file"), text("format")));
            return;
        }
        if id == "board.open"
            && self.manage_documents
            && let Some(path) = params.str("path").filter(|s| !s.is_empty())
        {
            self.pending_document_opens.push(PathBuf::from(path));
            return;
        }
        if id == "board.save" && check_overwrite {
            let target = params.str("path").filter(|s| !s.is_empty());
            let same_file = match (target, self.board_path.as_deref()) {
                (None, _) => true,
                (Some(p), Some(cur)) => std::path::Path::new(p) == cur,
                (Some(_), None) => false,
            };
            if same_file && (self.disk_diverged || self.board_diverged_on_disk()) {
                self.disk_diverged = true;
                self.pending_save_params = Some(params);
                let file_name = self.board_file_name();
                let msg = crate::status::Message::warning(crate::tr!(
                    "live-save-overwrite-warning",
                    context: "Message bar warning when saving after keeping local edits over an external disk change",
                    file = file_name
                ))
                .with_key(crate::live::SAVE_OVERWRITE_WARNING_KEY)
                .with_action(
                    crate::live::ACTION_SAVE_OVERWRITE_CONFIRM,
                    crate::tr!(
                        "live-action-overwrite",
                        context: "Action button to confirm overwriting the externally modified file"
                    ),
                )
                .with_action(
                    crate::live::ACTION_SAVE_OVERWRITE_CANCEL,
                    crate::tr!(
                        "live-action-cancel",
                        context: "Action button to cancel overwriting the externally modified file"
                    ),
                );
                self.notify(msg);
                return;
            }
        }
        if id == "inspect.under_cursor" || id == "drc.under_cursor" {
            let resolved_params = if let Some(point) = self.open_under_cursor_popup(id, &params)
                && params.get("x").is_none()
                && params.get("y").is_none()
            {
                params
                    .clone()
                    .with("x", ticad_engine::command::Value::Length(point.x))
                    .with("y", ticad_engine::command::Value::Length(point.y))
            } else {
                params
            };
            let reply = self.handle.invoke_read(id, resolved_params);
            if !reply.text.is_empty() {
                if reply.is_error {
                    self.status.set_transient(reply.text.clone());
                }
                self.log.push(reply.text.clone());
            }
            if from_cmdline {
                if reply.is_error {
                    self.cmdline.set_error(reply.text.clone());
                } else {
                    self.cmdline.clear_error();
                }
            }
            return;
        }
        if self.is_ui_thread_view_command(id) {
            let reply = self.handle.invoke_read(id, params);
            if !reply.text.is_empty() {
                if reply.is_error || id == "drc.next" || id == "drc.prev" {
                    self.status.set_transient(reply.text.clone());
                }
                self.log.push(reply.text.clone());
            }
            if from_cmdline {
                if reply.is_error {
                    self.cmdline.set_error(reply.text.clone());
                } else {
                    self.cmdline.clear_error();
                }
            }
            if from_hotkey
                && !reply.is_error
                && let Some(indicator) = &reply.indicator
            {
                self.osd.show(indicator.clone());
            }
            self.sync_view_from_handle();
            let _ = crate::multi_view::sync_shared_selection(self);
            self.sync_units_from_handle();
            let _ = self.drain_pending_cursor_moves();
            let _ = self.drain_pending_cursor_clicks();
            return;
        }
        self.progress.note_pending_command(id);
        let rx = if from_cmdline {
            self.handle.invoke_tl(id, params.clone())
        } else {
            self.handle.invoke(id, params.clone())
        };
        self.pending_replies
            .push((id.to_owned(), params, from_hotkey, from_cmdline, rx));
    }

    /// `true` while a board is being opened, or a command sent to the engine has not been answered.
    pub(crate) fn has_pending_replies(&self) -> bool {
        self.pending_open.is_some() || !self.pending_replies.is_empty()
    }

    /// `true` while command `id`, sent to the engine, has not been answered.
    pub(crate) fn is_command_pending(&self, id: &str) -> bool {
        self.pending_replies.iter().any(|p| p.0 == id)
    }

    /// Poll for commit-thread snapshot updates, command replies, and remote updates.
    /// Returns `true` if any state changed and a redraw is needed.
    pub fn poll_changes(&mut self) -> bool {
        let mut changed = false;

        if let Some(rx) = self.pending_open.take() {
            match rx.try_recv() {
                Ok(Ok(_)) => {
                    self.board_path = self.handle.path();
                    self.editor
                        .sync_tool_state_sender(self.handle.tool_state_sender());
                    self.refresh_unsaved();
                    if self.track_active_board
                        && let Some(p) = &self.board_path
                    {
                        crate::recovery::record_open_board(self.recovery_state_dir.as_deref(), p);
                    }
                    if let Some(status) = self.handle.recovery_status() {
                        crate::recovery::post_recovery_message(self, &status);
                        crate::recovery_resume::resume_after_recovery(self, &status);
                    }
                    if self.watch_on_open
                        && !self
                            .remote
                            .iter()
                            .any(|r| matches!(r, crate::live::Remote::Watch { .. }))
                    {
                        self.remote.push(crate::live::Remote::watch(
                            self.board_path.clone(),
                            self.wake.clone(),
                        ));
                        self.status.live_indicator =
                            self.board_path.as_deref().map(crate::live::watch_indicator_text);
                    }
                    changed = true;
                }
                Ok(Err(e)) => {
                    eprintln!("ticad-ui: open failed: {e}");
                    changed = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    self.pending_open = Some(rx);
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    changed = true;
                }
            }
        }

        if self.changes_rx.is_none() && self.pending_open.is_none() {
            self.changes_rx = self.handle.changes();
        }
        if let Some(rx) = &self.changes_rx {
            while let Ok(changes) = rx.try_recv() {
                self.view3d.changes = Some(changes);
                changed = true;
            }
        }

        let mut remaining = Vec::with_capacity(self.pending_replies.len());
        for (cmd, params, from_hotkey, from_cmdline, rx) in std::mem::take(&mut self.pending_replies) {
            match rx.try_recv() {
                Ok(reply) => {
                    if !reply.text.is_empty() {
                        self.log.push(reply.text.clone());
                    }
                    if from_cmdline {
                        if reply.is_error {
                            self.cmdline.set_error(reply.text.clone());
                        } else {
                            self.cmdline.clear_error();
                        }
                    }
                    if from_hotkey
                        && !reply.is_error
                        && let Some(indicator) = &reply.indicator
                    {
                        self.osd.show(indicator.clone());
                    }
                    self.progress.finish_pending_command(
                        &cmd,
                        reply.is_error,
                        &reply.text,
                        &mut self.status,
                    );
                    self.handle_command_reply(&cmd, &reply);
                    let partial = ticad_engine::reuse::PartialMapping::from_reply(&reply.text);
                    if !partial.is_empty() {
                        self.open_reuse_mapping_requested =
                            Some(crate::dialogs::reuse_mapping::ReuseRequest {
                                command: cmd,
                                params,
                                from_cmdline,
                                partial,
                            });
                    }
                    changed = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    remaining.push((cmd, params, from_hotkey, from_cmdline, rx));
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if from_cmdline {
                        self.cmdline.set_error("commit thread stopped");
                    }
                    self.progress.finish_pending_command(
                        &cmd,
                        true,
                        "disconnected",
                        &mut self.status,
                    );
                    changed = true;
                }
            }
        }
        self.pending_replies = remaining;

        if crate::live::pump_remote(self) {
            changed = true;
        }

        // A scene or overlay worker finished: draw a frame so its result replaces the previous
        // image now rather than at the next input (ARCH_REND_002, UIG-108).
        if self.async_ready.swap(false, Ordering::AcqRel) {
            changed = true;
        }

        let latest = self.handle.latest();
        let eco_gen = self.handle.pending_eco_gen();
        let has_eco = self.handle.pending_eco().is_some();
        if eco_gen != self.last_pending_eco_gen || has_eco != self.last_has_pending_eco {
            self.last_pending_eco_gen = eco_gen;
            if has_eco && !self.last_has_pending_eco {
                self.pending_eco_became_some = true;
            }
            self.last_has_pending_eco = has_eco;
            changed = true;
        }
        let prev_rev = self.snapshot.as_ref().map(|s| s.rev);
        let next_rev = latest.as_ref().map(|s| s.rev);
        let board_changed = match (&self.snapshot, &latest) {
            (Some(a), Some(b)) => !Arc::ptr_eq(&a.board, &b.board),
            _ => false,
        };
        let snap_ptr_changed = match (&self.snapshot, &latest) {
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            (None, None) => false,
            _ => true,
        };
        if snap_ptr_changed {
            self.snapshot = latest;
            self.board_path = self.handle.path();
            self.refresh_unsaved();
            if (board_changed || self.snapshot.is_none())
                && let Some(h) = &self.net_report_handle
            {
                h.clear();
            }
            if prev_rev != next_rev || board_changed || prev_rev.is_none() {
                if let Some(snap) = &self.snapshot {
                    self.editor.sync_snapshot(snap);
                    self.status.grid = snap.board.grids.active_grid().map(|g| g.spacing_x);
                } else {
                    self.status.grid = None;
                    self.status.zoom_pct = None;
                }
            }
            changed = true;
        }
        let rs = self.handle.route_settings();
        if rs != *self.editor.route_settings() {
            self.editor.set_route_settings(rs);
            changed = true;
        }
        self.sync_tool_routes();
        if crate::route_run::sync_route_run(self) {
            changed = true;
        }
        if crate::notifications::sync_stale_zones(self) {
            changed = true;
        }
        if crate::status_unrouted::sync_unrouted_count(self) {
            changed = true;
        }
        if crate::status_fields::sync_status_fields(self) {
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
        if self.sync_appearance() {
            changed = true;
        }
        if self.sync_label_settings() {
            changed = true;
        }
        if self.sync_cursor_readout() {
            changed = true;
        }
        if self.sync_cursor_settings() {
            changed = true;
        }
        if self.sync_clearance_settings() {
            changed = true;
        }
        if self.sync_grid_settings() {
            changed = true;
        }
        if self.sync_hover_settings() {
            changed = true;
        }
        if let Some(vh) = &self.view_handle {
            vh.settle_history_if_idle(Instant::now());
        }
        if self.sync_view_from_handle() {
            changed = true;
        }
        if self.sync_units_from_handle() {
            changed = true;
        }
        if crate::multi_view::sync_shared_selection(self) {
            changed = true;
        }
        if self.pending_tool_back.swap(false, Ordering::AcqRel) {
            let _ = self.editor.step_back();
            changed = true;
        }
        if self.drain_pending_cursor_moves() {
            changed = true;
        }
        if self.drain_pending_cursor_clicks() {
            changed = true;
        }
        if self.editor.poll() {
            changed = true;
        }
        self.sync_tool_back_handler();
        self.sync_cursor_click_handler();
        self.sync_cursor_move_handler();
        self.editor
            .sync_tool_state_sender(self.handle.tool_state_sender());

        let rule_mode = self.editor.rule_mode();
        if self.status.rule_mode != rule_mode {
            self.status.rule_mode = rule_mode;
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

    pub(crate) fn is_unsaved(&self) -> bool {
        self.unsaved_cached
    }

    pub(crate) fn refresh_unsaved(&mut self) {
        self.unsaved_cached = self.handle.is_unsaved();
    }

    pub(crate) fn clone_shell_config_for_new_document(&self, handle: EngineHandle) -> Self {
        let live = Live {
            state_dir: self.recovery_state_dir.clone(),
            watch: self.watch_on_open,
            ..Default::default()
        };
        let mut s = Self::new_with_wake_and_resolver(
            handle,
            live,
            self.wake.clone(),
            self.theme_resolver.clone(),
            false,
        );
        s.track_active_board = self.track_active_board;
        s.watch_on_open = self.watch_on_open;
        s.manage_documents = self.manage_documents;
        s
    }

    /// Clone a new synchronised view of the same board, sharing `EngineHandle`, `Snapshot`,
    /// `SelectionHandle`, and `HoverTrackerHandle`, with independent `View` and `Appearance`.
    pub(crate) fn clone_synchronized_view(&self) -> Self {
        let mut s = self.clone_shell_config_for_new_document(self.handle.clone());
        s.board_group_id = self.board_group_id;
        s.snapshot = self.snapshot.clone();
        s.board_path = self.board_path.clone();
        s.scene_cache = self.scene_cache.clone();
        s.scene_worker = None;
        s.gpu = self.gpu.clone();
        s.fitted = self.fitted;
        s.hover_tracker = self.hover_tracker.clone();
        let view_handle = self
            .view_handle
            .as_ref()
            .map(ViewHandle::clone_independent);
        let appearance_handle = self
            .appearance_handle
            .as_ref()
            .map(ticad_edit::appearance::AppearanceHandle::clone_independent);
        s.editor.view = self.editor.view.clone();
        if let Some(vh) = &view_handle {
            s.last_view_rev = vh.rev();
        }
        s.view_handle = view_handle;
        if let Some(ah) = &appearance_handle {
            s.last_appearance_rev = ah.revision();
        }
        s.appearance_handle = appearance_handle.clone();
        s.overlays = crate::overlays::OverlayRegistry::with_shell_settings(
            s.label_settings.clone(),
            s.cursor_settings.clone(),
            s.clearance_settings.clone(),
            s.grid_settings.clone(),
            s.hover_settings.clone(),
            s.hover_tracker.clone(),
            s.cursor_readout.clone(),
            appearance_handle,
        );
        if let Some(analysis) = s.analysis() {
            crate::overlays::analysis::register(&mut s.overlays, analysis, s.cursor_readout.clone());
        }
        s.overlays.set_wake(s.async_wake.clone());
        let _ = crate::multi_view::sync_shared_selection(&mut s);
        s
    }

    pub(crate) fn board_bbox(&mut self) -> ticad_model::units::Rect {
        let Some(snap) = self.snapshot.as_ref() else {
            return ticad_model::units::Rect {
                min: ticad_model::units::Point::ZERO,
                max: ticad_model::units::Point::ZERO,
            };
        };
        let ptr = Arc::as_ptr(&snap.board) as usize;
        if let Some((rev, cached_ptr, rect)) = self.board_bbox_cache
            && rev == snap.rev
            && cached_ptr == ptr
        {
            return rect;
        }
        crate::latency::record_ui_item_visit(
            snap.board.tracks.len()
                + snap.board.vias.len()
                + snap.board.footprints.len()
                + snap.board.zones.len()
                + snap.board.graphics.len(),
        );
        let rect = snap.board.bbox();
        self.board_bbox_cache = Some((snap.rev, ptr, rect));
        rect
    }

    /// `true` while a scene or overlay worker is still building a result the canvas has asked
    /// for; the canvas shows the previous image until it arrives (UIG-108).
    pub(crate) fn async_render_pending(&self) -> bool {
        let scene_pending = match (&self.snapshot, &self.scene_cache, &self.scene_worker) {
            (Some(snap), Some((rev, board, _)), Some(worker)) => {
                let shown = self.route_branch.as_ref().unwrap_or(&snap.board);
                worker.is_building() && !(*rev == snap.rev && Arc::ptr_eq(board, shown))
            }
            _ => false,
        };
        scene_pending || self.overlays.is_pending() || self.view3d.is_pending()
    }

    pub(crate) fn scene_for_draw(&mut self, gpu: &Gpu) -> Option<DrawScene> {
        let snap = self.snapshot.as_ref()?;
        // An auto-routing run shows its branch in place of the board (UIG-023).
        let shown = self.route_branch.as_ref().unwrap_or(&snap.board);
        if let Some((rev, board, scene)) = &self.scene_cache
            && *rev == snap.rev
            && Arc::ptr_eq(board, shown)
        {
            return Some(DrawScene {
                scene: scene.clone(),
                key: scene_key(*rev, self.scene_serial),
                is_board: Arc::ptr_eq(board, &snap.board),
            });
        }

        if let Some(worker) = &mut self.scene_worker
            && let Some((built_rev, built_board, uploaded)) = worker.poll_latest()
        {
            // The worker built and uploaded the scene; the UI thread only swaps it in
            // (ARCH_REND_002).
            if self.scene_cache.as_ref().is_some_and(|(r, b, _)| *r == built_rev && !Arc::ptr_eq(b, &built_board)) {
                self.scene_serial += 1;
            }
            self.scene_cache = Some((built_rev, built_board.clone(), uploaded.clone()));
            if built_rev == snap.rev && Arc::ptr_eq(&built_board, shown) {
                return Some(DrawScene {
                    scene: uploaded,
                    key: scene_key(built_rev, self.scene_serial),
                    is_board: Arc::ptr_eq(&built_board, &snap.board),
                });
            }
        }

        // Keep showing the previous GpuScene while a worker builds the new revision off the UI
        // thread (ARCH_REND_002, UIG-108). Only the very first frame builds synchronously.
        if let Some((prev_rev, _, prev_scene)) = &self.scene_cache {
            let prev = prev_scene.clone();
            let prev_rev = *prev_rev;
            let worker = self.scene_worker.get_or_insert_with(SceneWorker::new);
            worker.request(snap.rev, shown.clone(), self.async_wake.clone(), gpu);
            return Some(DrawScene { scene: prev, key: scene_key(prev_rev, self.scene_serial), is_board: false });
        }

        // The very first frame of a document builds and uploads its scene synchronously; both
        // are board-sized, so the visit counter records them.
        crate::latency::record_ui_item_visit(
            shown.tracks.len()
                + shown.vias.len()
                + shown.footprints.len()
                + shown.zones.len()
                + shown.graphics.len(),
        );
        let built = Scene::build(shown, ticad_model::font::FontDb::system());
        let uploaded = Arc::new(gpu.upload(&built));
        self.scene_cache = Some((snap.rev, shown.clone(), uploaded.clone()));
        Some(DrawScene {
            scene: uploaded,
            key: scene_key(snap.rev, self.scene_serial),
            is_board: Arc::ptr_eq(shown, &snap.board),
        })
    }
}

/// The scene to draw now ([`ShellState::scene_for_draw`]).
pub(crate) struct DrawScene {
    pub(crate) scene: Arc<GpuScene>,
    /// The canvas renderer's cache key ([`scene_key`]). It is not a board revision.
    pub(crate) key: u64,
    /// The scene is the snapshot's own board at the snapshot's revision, not the previous
    /// revision's or an auto-routing run's branch.
    pub(crate) is_board: bool,
}

/// What the canvas keys its drawn layers on: the revision, and which board of that revision.
fn scene_key(rev: u64, serial: u64) -> u64 {
    rev.wrapping_add(serial << 40)
}

type SceneJob = (u64, Arc<ticad_model::Board>, Arc<dyn Fn() + Send + Sync>, Gpu);

/// Builds the scene of a revision and uploads it to the GPU on its own thread, so neither
/// board-sized step runs on the UI thread (ARCH_REND_002). `wgpu` devices are shared between
/// threads, so buffers created here are drawn by the UI thread's render pass.
struct SceneWorker {
    tx: std::sync::mpsc::Sender<SceneJob>,
    rx: Receiver<(u64, Arc<ticad_model::Board>, Arc<GpuScene>)>,
    pending: Option<(u64, usize)>,
    /// Jobs sent but not yet finished by the worker thread. The thread wakes the UI before it
    /// decrements this, so a zero count means every result is already announced.
    in_flight: Arc<std::sync::atomic::AtomicUsize>,
}

impl SceneWorker {
    fn new() -> Self {
        let (req_tx, req_rx) = std::sync::mpsc::channel::<SceneJob>();
        let (res_tx, res_rx) = std::sync::mpsc::channel();
        let in_flight = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let thread_in_flight = in_flight.clone();
        let _ = std::thread::Builder::new()
            .name("ticad-scene".into())
            .spawn(move || {
                while let Ok(mut job) = req_rx.recv() {
                    let mut consumed = 1;
                    while let Ok(newer) = req_rx.try_recv() {
                        job = newer;
                        consumed += 1;
                    }
                    let (rev, board, wake, gpu) = job;
                    let built = Scene::build(&board, ticad_model::font::FontDb::system());
                    let uploaded = Arc::new(gpu.upload(&built));
                    drop(built);
                    if res_tx.send((rev, board, uploaded)).is_err() {
                        break;
                    }
                    wake();
                    thread_in_flight.fetch_sub(consumed, Ordering::AcqRel);
                }
            });
        Self {
            tx: req_tx,
            rx: res_rx,
            pending: None,
            in_flight,
        }
    }

    /// `true` while a requested scene is still being built on the worker thread.
    fn is_building(&self) -> bool {
        self.in_flight.load(Ordering::Acquire) > 0
    }

    fn request(
        &mut self,
        rev: u64,
        board: Arc<ticad_model::Board>,
        wake: Arc<dyn Fn() + Send + Sync>,
        gpu: &Gpu,
    ) {
        let key = (rev, Arc::as_ptr(&board) as usize);
        if self.pending == Some(key) {
            return;
        }
        self.pending = Some(key);
        self.in_flight.fetch_add(1, Ordering::AcqRel);
        if self.tx.send((rev, board, wake, gpu.clone())).is_err() {
            self.in_flight.fetch_sub(1, Ordering::AcqRel);
        }
    }

    fn poll_latest(&mut self) -> Option<(u64, Arc<ticad_model::Board>, Arc<GpuScene>)> {
        let mut latest = None;
        while let Ok(item) = self.rx.try_recv() {
            latest = Some(item);
        }
        if let Some((rev, ref board, _)) = latest
            && self.pending == Some((rev, Arc::as_ptr(board) as usize))
        {
            self.pending = None;
        }
        latest
    }
}

impl Drop for ShellState {
    fn drop(&mut self) {
        if (self.cursor_click_installed || self.cursor_move_installed)
            && let Some(dispatcher) = self.handle.dispatcher()
            && let Some(reg) = dispatcher.as_any().downcast_ref::<Registry>()
        {
            if self.cursor_click_installed {
                reg.cursor_click().clear_handler();
            }
            if self.cursor_move_installed {
                reg.cursor_move().clear_handler();
            }
        }
    }
}

/// The application shell: fixed chrome regions + `egui_tiles` dockable [`Workspace`].
pub struct Shell {
    pub state: ShellState,
    pub documents: crate::documents::Documents,
    documents_handle: Option<ticad_edit::DocumentsHandle>,
    pub view_arranger: crate::view_arrange::ViewArranger,
    pub workspace: Workspace,
    pub workspace_store: crate::workspace_store::WorkspaceStore,
    pub session_store: crate::session_restore::SessionStore,
    last_observed_layout: Option<crate::workspace_store::StoredLayout>,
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
    pub preferences: crate::dialogs::preferences::PreferencesDialog,
    pub shortcuts: crate::dialogs::shortcuts::ShortcutsDialog,
    pub toolbars: crate::dialogs::toolbars::ToolbarsDialog,
    pub board_setup: crate::dialogs::board_setup::BoardSetupDialog,
    pub import_board: crate::dialogs::import_board::ImportBoardDialog,
    pub cleanup: crate::dialogs::cleanup::CleanupDialog,
    pub update_footprints: crate::dialogs::update_footprints::UpdateFootprintsDialog,
    pub global_footprints: crate::dialogs::global_footprints::GlobalFootprintsDialog,
    pub reuse_mapping: crate::dialogs::reuse_mapping::ReuseMappingDialog,
    pub menus: crate::menus::MenuChrome,
    pub menubar_visible: bool,
    prev_menubar_visible: bool,
    menubar_restored_once: bool,
    last_canvas_id: Option<egui::Id>,
}

impl std::ops::Deref for Shell {
    type Target = Workspace;

    fn deref(&self) -> &Self::Target {
        &self.workspace
    }
}

impl std::ops::DerefMut for Shell {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.workspace
    }
}

impl Shell {
    pub fn new(handle: EngineHandle, live: Live) -> Self {
        let report_path = live.latency_report.clone();
        let overlay_visible = live.latency_overlay;
        Self::with_state_and_latency(ShellState::new(handle, live), report_path, overlay_visible)
    }

    pub(crate) fn with_state_and_latency(
        mut state: ShellState,
        report_path: Option<PathBuf>,
        overlay_visible: bool,
    ) -> Self {
        state.manage_documents = true;
        let mut workspace = Workspace::new();
        if let Some(wh) = state
            .handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.workspace()))
        {
            workspace.attach_handle(wh);
        }
        let documents_handle = state
            .handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.documents()));
        let mut documents = crate::documents::Documents::new();
        if state.board_path.is_some() || state.snapshot.is_some() || state.pending_open.is_some() {
            documents.push_view_slot(
                state.board_path.clone(),
                state.is_unsaved(),
                state.board_group_id,
            );
        }
        if let Some(dh) = &documents_handle {
            dh.set_open_boards(documents.open_entries(), documents.active_index());
        }
        let mut latency = ShellLatency::new(DEFAULT_PROBE_CAPACITY, report_path);
        latency.set_overlay_visible(overlay_visible);
        let workspace_store =
            crate::workspace_store::WorkspaceStore::load(state.recovery_state_dir.as_deref());
        let session_store =
            crate::session_restore::SessionStore::load(state.recovery_state_dir.as_deref());
        let mut shell = Self {
            state,
            documents,
            documents_handle,
            view_arranger: crate::view_arrange::ViewArranger::new(),
            workspace,
            workspace_store,
            session_store,
            last_observed_layout: None,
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
            preferences: crate::dialogs::preferences::PreferencesDialog::new(),
            shortcuts: crate::dialogs::shortcuts::ShortcutsDialog::new(),
            toolbars: crate::dialogs::toolbars::ToolbarsDialog::new(),
            board_setup: crate::dialogs::board_setup::BoardSetupDialog::new(),
            import_board: crate::dialogs::import_board::ImportBoardDialog::new(),
            cleanup: crate::dialogs::cleanup::CleanupDialog::new(),
            update_footprints: Default::default(),
            global_footprints: Default::default(),
            reuse_mapping: crate::dialogs::reuse_mapping::ReuseMappingDialog::new(),
            menus: crate::menus::MenuChrome::new(),
            menubar_visible: true,
            prev_menubar_visible: true,
            menubar_restored_once: false,
            last_canvas_id: None,
        };
        shell.palette.warm(&shell.state);
        crate::panels::analysis::AnalysisPanel::register(&mut shell);
        crate::panels::console::ConsolePanel::register(&mut shell);
        crate::panels::constraints::ConstraintsPanel::register(&mut shell);
        crate::panels::design_status::DesignStatusPanel::register(&mut shell);
        crate::panels::history::HistoryPanel::register(&mut shell);
        crate::panels::history_versions::VersionsPanel::register(&mut shell);
        crate::panels::jobs::JobsPanel::register(&mut shell);
        crate::panels::layers::LayersPanel::register(&mut shell);
        crate::panels::library::LibrariesPanel::register(&mut shell);
        crate::panels::library_filter::LibraryFilterPanel::register(&mut shell);
        crate::panels::model_paths::ModelPathsPanel::register(&mut shell);
        crate::panels::nets::NetsPanel::register(&mut shell);
        crate::panels::object_list::ObjectListPanel::register(&mut shell);
        crate::panels::overview::OverviewPanel::register(&mut shell);
        crate::panels::padstack_editor::PadstackEditorPanel::register(&mut shell);
        crate::panels::project::ProjectPanel::register(&mut shell);
        crate::panels::properties::PropertiesPanel::register(&mut shell);
        crate::panels::query_builder::QueryBuilderPanel::register(&mut shell);
        crate::panels::route_settings::RouteSettingsPanel::register(&mut shell);
        crate::panels::search::SearchPanel::register(&mut shell);
        crate::panels::select_filter::SelectFilterPanel::register(&mut shell);
        crate::panels::unplaced::UnplacedPanel::register(&mut shell);
        crate::panels::violations::ViolationsPanel::register(&mut shell);
        shell.restore_workspace_layout();
        shell
    }

    /// Initialize the workspace store from `dir` (used by `App` when no test `state_dir` is set).
    pub fn init_workspace_store(&mut self, dir: Option<&std::path::Path>) {
        self.workspace_store = crate::workspace_store::WorkspaceStore::load(dir);
    }

    /// Initialize the session store from `dir` (used by `App` when no test `state_dir` is set).
    pub fn init_session_store(&mut self, dir: Option<&std::path::Path>) {
        self.session_store = crate::session_restore::SessionStore::load(dir);
    }

    /// Capture current open boards, views, appearance, and named views and queue a throttled save.
    pub fn sync_session_store(&mut self) {
        let data = crate::session_restore::capture_session_data(self);
        self.session_store.set_data(data);
        self.session_store.save_if_due();
    }

    /// Flush the current session state to disk immediately (e.g. on exit).
    pub fn save_session_now(&mut self) {
        let data = crate::session_restore::capture_session_data(self);
        self.session_store.set_data(data);
        self.session_store.save_if_dirty();
    }

    /// Restore the saved panel layout (or active preset) from `workspace_store`.
    pub fn restore_workspace_layout(&mut self) {
        if let Some(layout) = self.workspace_store.current_layout().cloned() {
            self.workspace.apply_stored_layout(&layout);
        } else if let Some(preset) =
            crate::workspace_store::shipped_preset_name(self.workspace_store.active_workspace())
            && preset != crate::workspace_store::DEFAULT_WORKSPACE_NAME
        {
            self.workspace.apply_shipped_preset(preset);
        }
        self.workspace.sync_handle_workspaces(
            self.workspace_store.available_workspaces(),
            self.workspace_store.active_workspace(),
        );
        self.last_observed_layout = Some(self.workspace.export_layout());
    }

    /// Name of the currently active workspace (shipped preset or user-saved).
    pub fn active_workspace_name(&self) -> &str {
        self.workspace_store.active_workspace()
    }

    /// Save the current panel layout under `name` and persist it.
    pub fn save_workspace(&mut self, name: &str) {
        let layout = self.workspace.export_layout();
        self.workspace_store.save_workspace(name, layout.clone());
        self.last_observed_layout = Some(layout);
        self.workspace.sync_handle_workspaces(
            self.workspace_store.available_workspaces(),
            self.workspace_store.active_workspace(),
        );
        self.workspace_store.save_if_dirty();
    }

    /// Switch to a shipped preset or user-saved workspace without touching board/selection/tool/view.
    pub fn switch_workspace(&mut self, name: &str) {
        if let Some((canonical, layout)) = self.workspace_store.saved_workspace(name) {
            let canonical = canonical.to_owned();
            let layout = layout.clone();
            self.workspace.apply_stored_layout(&layout);
            self.workspace_store.set_active_workspace(&canonical);
            self.workspace_store.set_current_layout(layout);
        } else if let Some(preset) = crate::workspace_store::shipped_preset_name(name) {
            self.workspace.apply_shipped_preset(preset);
            self.workspace_store.set_active_workspace(preset);
            self.workspace_store
                .set_current_layout(self.workspace.export_layout());
        } else {
            return;
        }
        self.last_observed_layout = Some(self.workspace.export_layout());
        self.workspace.sync_handle_workspaces(
            self.workspace_store.available_workspaces(),
            self.workspace_store.active_workspace(),
        );
        self.workspace_store.save_if_dirty();
    }

    /// Reset the current workspace to its shipped preset state (or default `Layout`).
    pub fn reset_workspace(&mut self) {
        if let Some(preset) =
            crate::workspace_store::shipped_preset_name(self.workspace_store.active_workspace())
        {
            self.workspace_store.remove_saved_workspace(preset);
            self.workspace.apply_shipped_preset(preset);
        } else {
            self.workspace.reset();
            self.workspace_store
                .set_active_workspace(crate::workspace_store::DEFAULT_WORKSPACE_NAME);
        }
        let layout = self.workspace.export_layout();
        self.last_observed_layout = Some(layout.clone());
        self.workspace_store.set_current_layout(layout);
        self.workspace.sync_handle_workspaces(
            self.workspace_store.available_workspaces(),
            self.workspace_store.active_workspace(),
        );
        self.workspace_store.save_if_dirty();
    }

    fn poll_workspace_requests(&mut self) {
        let Some(handle) = self
            .state
            .handle
            .dispatcher()
            .and_then(|d| {
                d.as_any()
                    .downcast_ref::<Registry>()
                    .map(|r| r.workspace())
            })
            .or_else(|| self.workspace.handle().cloned())
        else {
            let _ = self.workspace.poll_requests();
            return;
        };
        let (shows, reset) = handle.take_requests();
        if reset {
            self.reset_workspace();
        }
        for id in shows {
            self.workspace.show_panel(&id);
        }
        let (saves, switches) = handle.take_workspace_requests();
        for name in saves {
            self.save_workspace(&name);
        }
        for name in switches {
            self.switch_workspace(&name);
        }
        for page_opt in handle.take_board_setup_requests() {
            self.preferences.close();
            self.shortcuts.close();
            self.toolbars.close();
            self.import_board.close();
            match page_opt {
                Some(page) => self.board_setup.open_page(&page),
                None => self.board_setup.open(),
            }
        }
        if let Some(rule) = self.state.pending_open_rule.take() {
            self.preferences.close();
            self.shortcuts.close();
            self.toolbars.close();
            self.import_board.close();
            let snap = self.state.snapshot.clone();
            self.board_setup
                .open_rule(&rule, snap.as_ref().map(|s| &*s.board));
        }
        if let Some(library) = self.state.pending_open_library.take()
            && self.workspace.show_panel(crate::panels::library::PANEL_ID)
            && let Some(panel) = self
                .workspace
                .panel_mut::<crate::panels::library::LibrariesPanel>(crate::panels::library::PANEL_ID)
        {
            panel.show_library(library.as_deref());
        }
        if self.workspace.is_panel_visible(crate::panels::project::PANEL_ID)
            && let Some(panel) = self
                .workspace
                .panel_mut::<crate::panels::project::ProjectPanel>(crate::panels::project::PANEL_ID)
        {
            panel.set_documents(self.documents.slots());
        }
        if let Some(filter) = self.state.pending_violations_filter.take()
            && let Some(panel) = self
                .workspace
                .panel_mut::<crate::panels::violations::ViolationsPanel>(
                    crate::panels::violations::PANEL_ID,
                )
        {
            panel.set_severity_filter(filter);
        }
    }

    /// Window title following UIG-018.
    pub fn window_title(&self) -> String {
        self.documents.window_title()
    }

    /// Open a board as a document (reloading in place if already open, or adding a new document).
    pub fn open_board(&mut self, path: PathBuf) {
        if let Some(idx) = self.documents.find_by_path(&path) {
            self.switch_document_index(idx);
            self.state.pending_open = Some(self.state.handle.open_with_recovery_async(path, true));
            self.sync_document_handles();
            return;
        }
        if self.documents.is_empty() {
            self.state.pending_open = Some(self.state.handle.open_with_recovery_async(path.clone(), true));
            self.documents
                .push_view_slot(Some(path), false, self.state.board_group_id);
            self.sync_document_handles();
            return;
        }
        let engine = ticad_dsl::front_end_engine();
        let handle = EngineHandle::spawn(engine);
        let mut new_state = self.state.clone_shell_config_for_new_document(handle);
        let new_group_id = new_state.board_group_id;
        new_state.pending_open = Some(new_state.handle.open_with_recovery_async(path.clone(), true));
        crate::multi_view::detach_active_view_handles(&mut self.state);
        let old = std::mem::replace(&mut self.state, new_state);
        self.documents
            .park_and_push_view_slot(old, Some(path), false, new_group_id);
        self.reattach_active_handles();
        self.sync_document_handles();
    }

    /// Switch the active document to slot `idx`.
    pub fn switch_document_index(&mut self, idx: usize) {
        if !self.documents.can_switch_to(idx) {
            return;
        }
        crate::multi_view::detach_active_view_handles(&mut self.state);
        self.documents.swap_active_with(idx, &mut self.state);
        crate::multi_view::attach_active_view_handles(&mut self.state);
        self.reattach_active_handles();
        self.sync_document_handles();
    }

    /// Focus and activate an open document by its [`DocumentId`].
    pub fn focus_document(&mut self, id: crate::documents::DocumentId) {
        if let Some(idx) = self.documents.index_of_id(id) {
            self.switch_document_index(idx);
        }
    }

    /// Request closing a document by ID. Prompts if unsaved unless `force` is true (UIG-004).
    /// Closing one view when other views of the same board remain open skips the prompt.
    pub fn close_document_by_id(&mut self, id: crate::documents::DocumentId, force: bool) {
        let Some(idx) = self.documents.index_of_id(id) else {
            return;
        };
        let group_id = self.documents.slots()[idx].board_group_id;
        let is_last_view = self.documents.count_board_views(group_id) <= 1;
        if !force && is_last_view && self.documents.request_close(idx).is_none() {
            return;
        }
        self.force_close_index(idx);
    }

    fn force_close_index(&mut self, idx: usize) {
        let (removed, next_state, was_active) = self.documents.remove_slot(idx);
        let is_last_view = self.documents.count_board_views(removed.board_group_id) == 0;
        if was_active {
            let replacement = next_state.unwrap_or_else(|| {
                let engine = ticad_dsl::front_end_engine();
                let handle = EngineHandle::spawn(engine);
                self.state.clone_shell_config_for_new_document(handle)
            });
            let old = std::mem::replace(&mut self.state, replacement);
            crate::multi_view::attach_active_view_handles(&mut self.state);
            if is_last_view {
                if old.track_active_board
                    && let Some(p) = &old.board_path
                {
                    crate::recovery::clear_open_board(old.recovery_state_dir.as_deref(), p);
                }
                let _ = old.handle.close_clean();
            }
            self.reattach_active_handles();
        } else if let Some(old) = removed.state
            && is_last_view
        {
            if old.track_active_board
                && let Some(p) = &old.board_path
            {
                crate::recovery::clear_open_board(old.recovery_state_dir.as_deref(), p);
            }
            let _ = old.handle.close_clean();
        }
        self.sync_document_handles();
    }

    /// Discard unsaved changes and close the document awaiting confirmation (UIG-004).
    pub fn confirm_close_discard(&mut self) {
        let Some(conf) = self.documents.pending_close_confirmation().cloned() else {
            return;
        };
        self.documents.cancel_close();
        self.close_document_by_id(conf.id, true);
    }

    /// Save changes and close the document awaiting confirmation (UIG-004).
    pub fn confirm_close_save(&mut self) {
        let Some(conf) = self.documents.pending_close_confirmation().cloned() else {
            return;
        };
        let Some(idx) = self.documents.index_of_id(conf.id) else {
            self.documents.cancel_close();
            return;
        };
        self.documents.cancel_close();
        let (reply, still_unsaved) = if self.documents.active_index() == Some(idx) {
            let reply = self.state.handle.invoke_wait("board.save", Params::new());
            self.state.refresh_unsaved();
            (Some(reply), self.state.is_unsaved())
        } else if let Some(slot) = self.documents.slots_mut().get_mut(idx)
            && let Some(s) = &mut slot.state
        {
            let reply = s.handle.invoke_wait("board.save", Params::new());
            s.refresh_unsaved();
            let unsaved = s.is_unsaved();
            slot.unsaved = unsaved;
            (Some(reply), unsaved)
        } else {
            (None, false)
        };
        if let Some(r) = reply
            && (r.is_error || still_unsaved)
        {
            let err_text = if r.is_error {
                r.text
            } else {
                crate::tr!(
                    "doc-save-failed-unsaved",
                    context: "Fallback error when saving before close still leaves unsaved changes"
                )
            };
            self.state.notify(crate::status::Message::error(crate::tr!(
                "doc-save-before-close-failed",
                context: "Error message bar shown when Save & Close fails",
                error = err_text
            )));
            return;
        }
        self.close_document_by_id(conf.id, true);
    }

    /// Cancel a pending unsaved-changes close confirmation.
    pub fn cancel_close(&mut self) {
        self.documents.cancel_close();
    }

    pub(crate) fn reattach_active_handles(&mut self) {
        if let Some(wh) = self
            .state
            .handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.workspace()))
        {
            self.workspace.attach_handle(wh);
        }
        self.documents_handle = self
            .state
            .handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.documents()));
        self.state
            .editor
            .sync_tool_state_sender(self.state.handle.tool_state_sender());
    }

    pub(crate) fn sync_document_handles(&self) {
        let entries = self.documents.open_entries();
        let active = self.documents.active_index();
        if let Some(dh) = &self.documents_handle {
            dh.set_open_boards(entries.clone(), active);
        }
        for slot in self.documents.slots() {
            if let Some(s) = &slot.state
                && let Some(dh) = s
                    .handle
                    .dispatcher()
                    .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.documents()))
            {
                dh.set_open_boards(entries.clone(), active);
            }
        }
    }

    /// Poll document state, inactive commit threads, and `board.open`/`board.close`/`board.switch`
    /// requests. Returns `true` if any document state changed.
    pub fn poll_documents(&mut self) -> bool {
        let mut changed = false;
        let has_board = self.state.snapshot.is_some()
            || self.state.board_path.is_some()
            || self.state.pending_open.is_some();
        let active_path = self.state.board_path.clone().or_else(|| {
            if self.state.pending_open.is_some() {
                self.documents
                    .active_index()
                    .and_then(|i| self.documents.slots().get(i))
                    .and_then(|s| s.path.clone())
            } else {
                None
            }
        });
        self.documents.sync_active(
            active_path,
            self.state.is_unsaved(),
            has_board,
            self.state.board_group_id,
        );

        for slot in self.documents.slots_mut() {
            if let Some(s) = &mut slot.state {
                if s.poll_changes() {
                    changed = true;
                }
                slot.path = s.board_path.clone();
                slot.unsaved = s.is_unsaved();
            }
        }

        let opens = std::mem::take(&mut self.state.pending_document_opens);
        for p in opens {
            self.open_board(p);
            changed = true;
        }

        self.sync_document_handles();
        let mut handles = Vec::new();
        if let Some(dh) = &self.documents_handle {
            handles.push(dh.clone());
        }
        for slot in self.documents.slots() {
            if let Some(s) = &slot.state
                && let Some(dh) = s
                    .handle
                    .dispatcher()
                    .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.documents()))
            {
                handles.push(dh);
            }
        }
        for dh in handles {
            let (opens, closes, switches) = dh.take_requests();
            for p in opens {
                self.open_board(p);
                changed = true;
            }
            for target in closes {
                let idx = match target {
                    None => self.documents.active_index(),
                    Some(q) => self.documents.find_by_query(&q),
                };
                if let Some(i) = idx
                    && let Some(id) = self.documents.slots().get(i).map(|s| s.id)
                {
                    self.close_document_by_id(id, false);
                    changed = true;
                }
            }
            for target in switches {
                if let Some(idx) = self.documents.find_by_query(&target) {
                    self.switch_document_index(idx);
                    changed = true;
                }
            }
            for req in dh.take_arrange_requests() {
                match req {
                    ticad_edit::ViewArrangeRequest::Tabs => {
                        self.view_arranger.set_tabs();
                        changed = true;
                    }
                    ticad_edit::ViewArrangeRequest::Tile { horizontal } => {
                        self.view_arranger.set_tile(horizontal);
                        changed = true;
                    }
                    ticad_edit::ViewArrangeRequest::Detach(target) => {
                        let idx = match target {
                            None => self.documents.active_index(),
                            Some(q) => self.documents.find_by_query(&q),
                        };
                        if let Some(i) = idx
                            && let Some(id) = self.documents.slots().get(i).map(|s| s.id)
                        {
                            let title = format!(
                                "{} — {}",
                                self.documents.display_label(i),
                                crate::tr!("app-title", context: "Main window title")
                            );
                            self.view_arranger.detach(id, title, None);
                            changed = true;
                        }
                    }
                    ticad_edit::ViewArrangeRequest::NewView(target) => {
                        let idx = match target {
                            None => self.documents.active_index(),
                            Some(q) => self.documents.find_by_query(&q),
                        };
                        if let Some(i) = idx
                            && crate::multi_view::spawn_synchronized_view(self, i).is_some()
                        {
                            changed = true;
                        }
                    }
                }
            }
        }
        self.view_arranger.sync_documents(&self.documents);
        self.sync_session_store();
        changed
    }

    fn apply_tab_bar_action(&mut self, action: crate::documents::TabBarAction) {
        match action {
            crate::documents::TabBarAction::Switch(id) => {
                if let Some(idx) = self.documents.index_of_id(id) {
                    self.switch_document_index(idx);
                }
            }
            crate::documents::TabBarAction::Close(id) => {
                self.close_document_by_id(id, false);
            }
            crate::documents::TabBarAction::Reorder(from, to) => {
                self.documents.reorder(from, to);
                self.sync_document_handles();
            }
        }
    }

    fn apply_placeholder_action(&mut self, action: crate::documents::PlaceholderAction) {
        match action {
            crate::documents::PlaceholderAction::OpenBoard => {
                self.palette.open_with("board.open ");
            }
            crate::documents::PlaceholderAction::ImportNetlist => {
                self.palette.open_with("netlist.import ");
            }
            crate::documents::PlaceholderAction::NewBoard => {
                self.palette.open_with("board.new ");
            }
            crate::documents::PlaceholderAction::OpenRecent(path) => {
                self.open_board(path);
            }
        }
    }

    fn apply_close_dialog_action(&mut self, action: crate::documents::CloseDialogAction) {
        match action {
            crate::documents::CloseDialogAction::SaveAndClose(_) => {
                self.confirm_close_save();
            }
            crate::documents::CloseDialogAction::Discard(_) => {
                self.confirm_close_discard();
            }
            crate::documents::CloseDialogAction::Cancel => {
                self.cancel_close();
            }
        }
    }

    fn persist_workspace_if_changed(&mut self) {
        let current = self.workspace.export_layout();
        if self.last_observed_layout.as_ref() != Some(&current) {
            self.last_observed_layout = Some(current.clone());
            self.workspace_store.set_current_layout(current);
            self.workspace_store.save_if_dirty();
        }
    }

    fn update_window_geometry(&mut self, window: &Window) {
        let scale = window.scale_factor().max(1.0);
        let size = window.inner_size().to_logical::<u32>(scale);
        let pos = window
            .outer_position()
            .ok()
            .map(|p| p.to_logical::<i32>(scale));
        let geom = crate::workspace_store::WindowGeometry {
            x: pos.map(|p| p.x),
            y: pos.map(|p| p.y),
            width: size.width.max(320),
            height: size.height.max(240),
            maximized: window.is_maximized(),
        };
        self.workspace_store.set_window_geometry(geom);
    }

    /// Register a dockable panel without modifying `app.rs`.
    pub fn add_panel(&mut self, panel: Box<dyn Panel>, side: DockSide) {
        self.workspace.add_panel(panel, side.into());
    }

    /// Authoritative list of all stage-owned dialogs for UI conformance checking.
    pub const DIALOG_IDS: &[&'static str] = &[
        "preferences",
        "shortcuts",
        "toolbars",
        "board_setup",
        "import_board",
        "drc_prefill",
        "close_confirmation",
    ];

    /// Authoritative list of all chrome toolbars for UI conformance checking.
    pub const TOOLBAR_IDS: &[&'static str] = &["main_toolbar", "tool_options"];

    /// Register the built-in application panels with their default placements.
    pub fn register_default_panels(&mut self) {
        self.add_panel_with_default(
            Box::new(crate::panels::eco_review::EcoReviewPanel::new()),
            crate::panels::DefaultPlacement::hidden(crate::panels::DockEdge::Trailing),
        );
        crate::dialogs::import_board::ImportReportPanel::register(self);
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

    /// Draw View > Panels toggle items into a menu `Ui`.
    pub fn view_panels_menu_ui(&mut self, ui: &mut egui::Ui) {
        self.workspace.view_panels_menu_ui(ui);
    }

    fn draw_ui(
        &mut self,
        root: &mut egui::Ui,
        canvas_tex: Option<(egui::TextureId, (u32, u32))>,
        extra_textures: &HashMap<crate::documents::DocumentId, (egui::TextureId, (u32, u32))>,
    ) -> DrawUiResult {
        self.poll_workspace_requests();
        if std::mem::take(&mut self.state.pending_eco_became_some) {
            self.workspace
                .show_panel(crate::panels::eco_review::ECO_REVIEW_PANEL_ID);
        }
        if std::mem::take(&mut self.state.open_preferences_requested) {
            self.board_setup.close();
            self.shortcuts.close();
            self.toolbars.close();
            self.import_board.close();
            self.cleanup.close();
            self.update_footprints.close();
            self.global_footprints.close();
            self.reuse_mapping.close(&mut self.state);
            self.preferences.open();
        }
        if std::mem::take(&mut self.state.open_shortcuts_requested) {
            self.board_setup.close();
            self.preferences.close();
            self.toolbars.close();
            self.import_board.close();
            self.cleanup.close();
            self.update_footprints.close();
            self.global_footprints.close();
            self.reuse_mapping.close(&mut self.state);
            self.shortcuts.open();
        }
        if std::mem::take(&mut self.state.open_toolbars_requested) {
            self.board_setup.close();
            self.preferences.close();
            self.shortcuts.close();
            self.import_board.close();
            self.cleanup.close();
            self.update_footprints.close();
            self.global_footprints.close();
            self.reuse_mapping.close(&mut self.state);
            self.toolbars.open();
        }
        if let Some((file, format)) = self.state.open_import_board_requested.take() {
            self.board_setup.close();
            self.preferences.close();
            self.shortcuts.close();
            self.toolbars.close();
            self.cleanup.close();
            self.update_footprints.close();
            self.global_footprints.close();
            self.reuse_mapping.close(&mut self.state);
            self.import_board.open(&self.state, file, format);
        }
        if std::mem::take(&mut self.state.show_import_report) {
            self.workspace
                .show_panel(crate::dialogs::import_board::REPORT_PANEL_ID);
        }
        if std::mem::take(&mut self.state.open_cleanup_requested) {
            self.board_setup.close();
            self.preferences.close();
            self.shortcuts.close();
            self.toolbars.close();
            self.import_board.close();
            self.reuse_mapping.close(&mut self.state);
            self.update_footprints.close();
            self.global_footprints.close();
            self.cleanup.open();
        }
        if std::mem::take(&mut self.state.open_update_footprints_requested) {
            self.board_setup.close();
            self.preferences.close();
            self.shortcuts.close();
            self.toolbars.close();
            self.import_board.close();
            self.cleanup.close();
            self.reuse_mapping.close(&mut self.state);
            self.global_footprints.close();
            self.update_footprints.open();
        }
        if std::mem::take(&mut self.state.open_global_footprints_requested) {
            self.board_setup.close();
            self.preferences.close();
            self.shortcuts.close();
            self.toolbars.close();
            self.import_board.close();
            self.cleanup.close();
            self.update_footprints.close();
            self.reuse_mapping.close(&mut self.state);
            self.global_footprints.open();
        }
        if let Some(request) = self.state.open_reuse_mapping_requested.take() {
            self.board_setup.close();
            self.preferences.close();
            self.shortcuts.close();
            self.toolbars.close();
            self.import_board.close();
            self.cleanup.close();
            self.update_footprints.close();
            self.global_footprints.close();
            self.reuse_mapping.open(&mut self.state, request);
        }
        self.frame_regions = FrameRegions::default();
        self.state.frame_phases = crate::latency::PhaseTimings::default();
        if let Some(ov) = self
            .workspace
            .panel_mut::<crate::panels::overview::OverviewPanel>(crate::panels::overview::PANEL_ID)
        {
            ov.background_tick(root.ctx(), &mut self.state);
        }
        root.ctx().input(|i| {
            if let Some(focused) = i.viewport().focused {
                self.state.window_focused = focused;
            }
            for ev in &i.events {
                if let egui::Event::WindowFocused(focused) = ev {
                    self.state.window_focused = *focused;
                }
            }
        });
        // After the focus is known: a run that ends unfocused sends a notification (UIG-112).
        let jobs_shown = self.workspace.is_panel_visible(crate::panels::jobs::PANEL_ID);
        if let Some(jobs) = self
            .workspace
            .panel_mut::<crate::panels::jobs::JobsPanel>(crate::panels::jobs::PANEL_ID)
        {
            jobs.background_tick(root.ctx(), &mut self.state, jobs_shown);
        }
        let suppress_keys = self.palette.is_open()
            || self.menus.is_context_menu_open()
            || self.preferences.is_open()
            || self.shortcuts.is_open()
            || self.toolbars.is_open()
            || self.board_setup.is_open()
            || self.import_board.is_open()
            || self.cleanup.is_open()
            || self.update_footprints.is_open()
            || self.global_footprints.is_open()
            || self.reuse_mapping.is_open()
            || self.documents.pending_close_confirmation().is_some()
            || self.state.pick_menu.is_open();
        let t_key = Instant::now();
        crate::input::dispatch_key_events(
            root.ctx(),
            &mut self.state,
            self.last_canvas_id,
            suppress_keys,
        );
        self.state.frame_phases.event_handling_ns = self
            .state
            .frame_phases
            .event_handling_ns
            .saturating_add(t_key.elapsed().as_nanos() as u64);
        let chrome_fill = self.state.ui_tokens.bg_window;
        let bar_alt = self.state.ui_tokens.bg_window_alt;
        let view_fill = self.state.ui_tokens.bg_view;
        let bar_frame = |fill: egui::Color32| {
            egui::Frame::new()
                .fill(fill)
                .inner_margin(egui::Margin::symmetric(6, 2))
        };

        self.regions.panel_rects.clear();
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
                            if !self.menus.has_menus()
                                && !self.workspace.registered_panel_ids().is_empty()
                            {
                                ui.menu_button(
                                    crate::tr!("menu-view", context: "View top-level menu"),
                                    |ui| {
                                        ui.menu_button(
                                            crate::tr!("menu-panels", context: "View > Panels submenu"),
                                            |ui| {
                                                self.workspace.view_panels_menu_ui(ui);
                                            },
                                        );
                                        ui.menu_button(
                                            crate::tr!("menu-workspaces", context: "View > Workspaces submenu"),
                                            |ui| {
                                                let active = self.workspace_store.active_workspace().to_owned();
                                                let mut switch_to = None;
                                                for name in self.workspace_store.available_workspaces() {
                                                    let checked = active.eq_ignore_ascii_case(&name);
                                                    if ui.selectable_label(checked, &name).clicked() {
                                                        switch_to = Some(name);
                                                        ui.close();
                                                    }
                                                }
                                                ui.separator();
                                                let mut do_reset = false;
                                                if ui
                                                    .button(crate::tr!(
                                                        "workspace-reset-item",
                                                        context: "Menu item to reset active workspace"
                                                    ))
                                                    .clicked()
                                                {
                                                    do_reset = true;
                                                    ui.close();
                                                }
                                                if let Some(name) = switch_to {
                                                    self.switch_workspace(&name);
                                                } else if do_reset {
                                                    self.reset_workspace();
                                                }
                                            },
                                        );
                                    },
                                );
                            }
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

        // 3. Tool options bar (UIG-007, UIG-012: present even when empty, fixed height)
        let r = egui::Panel::top("tool_options")
            .exact_size(tool_options_h)
            .frame(bar_frame(bar_alt))
            .show(root, |ui| {
                let inner = ui.scope(|ui| {
                    if let Some(slot) = &mut self.tool_options_slot {
                        slot(ui, &mut self.state);
                    } else {
                        crate::tool_options::show(ui, &mut self.state);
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
                        if !live_jobs.is_empty()
                            || self.state.synced_jobs
                            || self.state.progress.has_active()
                        {
                            let to_cancel = self.state.progress.sync(
                                &live_jobs,
                                &mut self.state.status,
                            );
                            for key in to_cancel {
                                self.state.jobs().cancel(&key);
                            }
                            self.state.synced_jobs =
                                !live_jobs.is_empty() || self.state.progress.has_active();
                        }
                        if !self.state.status.jobs.is_empty() {
                            // Poll job progress/completion while background jobs are listed so an
                            // idle window updates and clears finished jobs without waiting for input.
                            ui.ctx().request_repaint_after(Duration::from_millis(250));
                        }
                        if let Some(tool) = self.state.editor.active_tool() {
                            self.state.status.mode = Some(crate::i18n::tool_title(tool.title()));
                            self.state.status.tool_hint =
                                tool.status_hint().map(|h| crate::i18n::tool_hint(&h));
                        } else {
                            self.state.status.mode = None;
                            self.state.status.tool_hint = None;
                        }
                        let board_layers = self
                            .state
                            .snapshot
                            .as_ref()
                            .map_or(&[][..], |s| s.board.layers.as_slice());
                        self.state.status.selection_filter =
                            crate::panels::select_filter::summarize_filter_with_layers(
                                &self.state.editor.select_filter().get(),
                                board_layers,
                            );
                        crate::status_fields::sync_cursor_from_egui_input(
                            &mut self.state,
                            ui.ctx(),
                            self.regions.canvas,
                        );
                        crate::status_fields::sync_status_fields(&mut self.state);
                        let events = self.state.status.show(ui, &self.state.ui_tokens);
                        if !events.is_empty() {
                            ui.ctx().request_repaint();
                        }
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
        // No vertical margin or separator: the input is already a full 24 px target (UIG-032), and
        // any extra height comes out of the canvas (canvas at least 60 % of the default layout).
        let r = egui::Panel::bottom("command_line")
            .min_size(command_line_h)
            .show_separator_line(false)
            .frame(bar_frame(view_fill).inner_margin(egui::Margin::symmetric(6, 0)))
            .show(root, |ui| {
                let inner = ui.scope(|ui| {
                    if let Some(slot) = &mut self.command_line_slot {
                        slot(ui, &mut self.state);
                    } else {
                        crate::cmdline::show(ui, &mut self.state);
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
        let mut bottom_tab_action = None;
        let mut bottom_placeholder_action = None;
        if let Some(mut bottom_tree) = self.workspace.bottom_tree.take() {
            let needs_tall = !tree_has_side_dock(&self.workspace.tree)
                && bottom_tree_needs_tall_dock(&bottom_tree);
            let panel_min_h = bottom_tree_active_min_height(&bottom_tree, &self.workspace);
            let avail_h = root.available_rect_before_wrap().height();
            let (min_bottom_h, default_h) = if needs_tall {
                let min_h = 186.0_f32.min(avail_h * 0.40).max(80.0);
                (min_h, (avail_h * 0.28).clamp(min_h, 224.0))
            } else if let Some(req_h) = panel_min_h {
                let min_h = req_h.min(avail_h * 0.30).max(81.0);
                (min_h, (avail_h * 0.12).max(min_h))
            } else {
                const MIN_DEFAULT: f32 = 81.0;
                (MIN_DEFAULT, (avail_h * 0.12).max(MIN_DEFAULT))
            };
            let mut want_bottom_canvas = None;
            let mut bottom_view = None;
            let mut bottom_canvas_rect = None;
            let mut bottom_view_changed = false;
            let mut pending_action = None;
            let tabbed_panes = tabbed_panes_in(&bottom_tree);
            let dock_targets = visible_dock_targets(&self.workspace);
            let mut dummy_arranger = crate::view_arrange::ViewArranger::new();
            let mut dummy_arrange_out = crate::view_arrange::ArrangeFrameOutput::default();
            let empty_extra_tex = HashMap::new();
            let mut behavior = DockBehavior {
                state: &mut self.state,
                documents: &mut self.documents,
                view_arranger: &mut dummy_arranger,
                extra_textures: &empty_extra_tex,
                arrange_out: &mut dummy_arrange_out,
                panels: self.workspace.panels_mut(),
                menus: &mut self.menus,
                canvas_tex: None,
                want_canvas: &mut want_bottom_canvas,
                view_for_draw: &mut bottom_view,
                view_changed: &mut bottom_view_changed,
                canvas_rect: &mut bottom_canvas_rect,
                overlay_slot: &mut self.canvas_overlay_slot,
                panel_rects: &mut self.regions.panel_rects,
                frame_regions: &mut self.frame_regions,
                is_bottom: true,
                tabbed_panes: &tabbed_panes,
                dock_targets: &dock_targets,
                pending_action: &mut pending_action,
                tab_bar_action: &mut bottom_tab_action,
                placeholder_action: &mut bottom_placeholder_action,
            };
            let r = egui::Panel::bottom("bottom_dock")
                .resizable(true)
                .default_size(default_h)
                .min_size(min_bottom_h)
                .frame(egui::Frame::new().fill(chrome_fill))
                .show(root, |ui| {
                    ui.set_clip_rect(ui.max_rect());
                    bottom_tree.ui(&mut behavior, ui);
                });
            self.workspace.bottom_tree = Some(bottom_tree);
            if let Some((panel_id, action)) = pending_action {
                self.apply_panel_tab_action(&panel_id, action);
            }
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
            // A fixed width has nothing to resize: publish no resize handle.
            .resizable(false)
            .frame(bar_frame(bar_alt))
            .show(root, |ui| {
                ui.set_clip_rect(ui.max_rect());
                let inner = ui.scope(|ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("toolbox_scroll")
                        .scroll_bar_visibility(
                            egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                        )
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if let Some(slot) = &mut self.toolbox_slot {
                                slot(ui, &mut self.state);
                            } else {
                                self.menus.draw_toolbox(ui, &mut self.state);
                            }
                        });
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

        let mut tree = std::mem::replace(
            &mut self.workspace.tree,
            egui_tiles::Tree::empty(egui::Id::unique("ticad_dock_tmp")),
        );
        let mut pending_action = None;
        let mut tab_bar_action = None;
        let mut placeholder_action = None;
        let tabbed_panes = tabbed_panes_in(&tree);
        let dock_targets = visible_dock_targets(&self.workspace);
        let mut arrange_out = crate::view_arrange::ArrangeFrameOutput::default();
        let dock_resp = egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(chrome_fill))
            .show(root, |ui| {
                if !self.state.messages.is_empty() {
                    let events = self.state.messages.show(ui, &self.state.ui_tokens);
                    for ev in &events {
                        crate::recovery::handle_message_event(&mut self.state, ev);
                        crate::notifications::handle_message_event(&mut self.state, ev);
                        crate::route_run::handle_message_event(&mut self.state, ev);
                    }
                    self.state.handle_message_events(events);
                }
                self.regions.dock_area = Some(ui.available_rect_before_wrap());
                let mut behavior = DockBehavior {
                    state: &mut self.state,
                    documents: &mut self.documents,
                    view_arranger: &mut self.view_arranger,
                    extra_textures,
                    arrange_out: &mut arrange_out,
                    panels: self.workspace.panels_mut(),
                    menus: &mut self.menus,
                    canvas_tex,
                    want_canvas: &mut want_canvas,
                    view_for_draw: &mut view_for_draw,
                    view_changed: &mut view_changed,
                    canvas_rect: &mut canvas_rect,
                    overlay_slot: &mut self.canvas_overlay_slot,
                    panel_rects: &mut self.regions.panel_rects,
                    frame_regions: &mut self.frame_regions,
                    is_bottom: false,
                    tabbed_panes: &tabbed_panes,
                    dock_targets: &dock_targets,
                    pending_action: &mut pending_action,
                    tab_bar_action: &mut tab_bar_action,
                    placeholder_action: &mut placeholder_action,
                };
                let trailing_min_w = (ui.available_width() * 0.14).clamp(160.0, 240.0);
                enforce_trailing_min_width(&mut tree, ui.available_width(), trailing_min_w);
                tree.ui(&mut behavior, ui);
            });
        self.workspace.tree = tree;
        if let Some((panel_id, action)) = pending_action {
            self.apply_panel_tab_action(&panel_id, action);
        }
        if let Some(action) = bottom_tab_action.or(tab_bar_action) {
            self.apply_tab_bar_action(action);
        }
        if let Some(action) = bottom_placeholder_action.or(placeholder_action) {
            self.apply_placeholder_action(action);
        }
        if !self.workspace.is_panel_visible(crate::panels::nets::PANEL_ID)
            && let Some(h) = &self.state.net_report_handle
        {
            h.clear();
        }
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
        if self.frame_regions.canvas.is_some() {
            self.last_canvas_id = self.frame_regions.canvas;
        }
        if let Some(cr) = canvas_rect {
            let actions = self
                .state
                .pick_menu
                .show(root.ctx(), cr, &self.state.ui_tokens);
            self.state.apply_pick_menu_actions(actions);
        }

        self.workspace
            .draw_floating_viewports(root.ctx(), &mut self.state);
        self.view_arranger.draw_detached_viewports(
            root.ctx(),
            &mut self.state,
            &mut self.documents,
            canvas_tex,
            extra_textures,
            &mut want_canvas,
            &mut view_for_draw,
            &mut view_changed,
            &mut arrange_out,
        );
        if let Some(cid) = arrange_out.focus_canvas_id {
            self.last_canvas_id = Some(cid);
        }
        if let Some(doc_id) = arrange_out.focus_doc {
            self.focus_document(doc_id);
        }
        self.persist_workspace_if_changed();

        DrawUiResult {
            want_canvas,
            view_for_draw,
            view_changed,
            extra_draws: arrange_out.extra_draws,
        }
    }
}

struct DrawUiResult {
    want_canvas: Option<(u32, u32)>,
    view_for_draw: Option<CanvasDrawState>,
    view_changed: bool,
    extra_draws: Vec<crate::view_arrange::ExtraCanvasDraw>,
}

#[derive(Clone)]
enum PanelTabAction {
    Float,
    Hide,
    Dock(DockEdge),
    TabWith(String),
}

impl Shell {
    fn apply_panel_tab_action(&mut self, panel_id: &str, action: PanelTabAction) {
        match action {
            PanelTabAction::Float => {
                self.workspace.float_panel(panel_id);
            }
            PanelTabAction::Hide => {
                self.workspace.hide_panel(panel_id);
            }
            PanelTabAction::Dock(edge) => {
                self.workspace.dock_panel(panel_id, edge);
            }
            PanelTabAction::TabWith(target_id) => {
                self.workspace.tab_panel(panel_id, &target_id);
            }
        }
    }
}

fn tabbed_panes_in(tree: &egui_tiles::Tree<Pane>) -> std::collections::HashSet<egui_tiles::TileId> {
    let mut set = std::collections::HashSet::new();
    for (_, tile) in tree.tiles.iter() {
        if let egui_tiles::Tile::Container(egui_tiles::Container::Tabs(tabs)) = tile
            && tabs.children.len() > 1
        {
            for &child in &tabs.children {
                set.insert(child);
            }
        }
    }
    set
}

fn tree_has_side_dock(tree: &egui_tiles::Tree<Pane>) -> bool {
    let Some(root_id) = tree.root else {
        return false;
    };
    let Some(egui_tiles::Tile::Container(egui_tiles::Container::Linear(lin))) =
        tree.tiles.get(root_id)
    else {
        return false;
    };
    lin.dir == egui_tiles::LinearDir::Horizontal && lin.children.len() > 1
}

fn bottom_tree_active_min_height(
    tree: &egui_tiles::Tree<Pane>,
    workspace: &Workspace,
) -> Option<f32> {
    tree.active_tiles()
        .into_iter()
        .filter_map(|tile_id| match tree.tiles.get(tile_id) {
            Some(egui_tiles::Tile::Pane(Pane::Panel(id))) => {
                workspace.panel_min_bottom_dock_height(id)
            }
            _ => None,
        })
        .reduce(f32::max)
}

fn bottom_tree_needs_tall_dock(tree: &egui_tiles::Tree<Pane>) -> bool {
    tree.tiles.iter().any(|(_, tile)| {
        matches!(
            tile,
            egui_tiles::Tile::Pane(Pane::Panel(id))
                if matches!(id.as_str(), "violations" | "object_list" | "console")
        )
    })
}

fn enforce_trailing_min_width(
    tree: &mut egui_tiles::Tree<Pane>,
    avail_w: f32,
    min_w: f32,
) {
    if avail_w <= 1.0 {
        return;
    }
    let Some(root) = tree.root else { return };
    let canvas_id = tree.tiles.iter().find_map(|(id, tile)| {
        matches!(tile, egui_tiles::Tile::Pane(Pane::Canvas)).then_some(*id)
    });
    let Some(canvas_id) = canvas_id else { return };

    fn subtree_has(tiles: &egui_tiles::Tiles<Pane>, root: egui_tiles::TileId, target: egui_tiles::TileId) -> bool {
        if root == target {
            return true;
        }
        if let Some(egui_tiles::Tile::Container(c)) = tiles.get(root) {
            c.children().any(|&ch| subtree_has(tiles, ch, target))
        } else {
            false
        }
    }

    let Some(egui_tiles::Tile::Container(egui_tiles::Container::Linear(lin))) =
        tree.tiles.get(root)
    else {
        return;
    };
    if lin.dir != egui_tiles::LinearDir::Horizontal || lin.children.len() < 2 {
        return;
    }
    let Some(canvas_col_idx) = lin
        .children
        .iter()
        .position(|&c| subtree_has(&tree.tiles, c, canvas_id))
    else {
        return;
    };
    let trailing_children: Vec<egui_tiles::TileId> = lin.children[canvas_col_idx + 1..].to_vec();
    if trailing_children.is_empty() {
        return;
    }

    let target_w = min_w.min(avail_w * 0.45);
    if target_w >= avail_w - 1.0 {
        return;
    }
    let children = lin.children.clone();
    let total_share: f32 = children.iter().map(|c| lin.shares[*c]).sum();
    if total_share <= 0.0 {
        return;
    }
    let mut updates: Vec<(egui_tiles::TileId, f32)> = Vec::new();
    for c in trailing_children {
        let cur_share = lin.shares[c];
        let cur_w = (cur_share / total_share) * avail_w;
        if cur_w < target_w - 0.5 {
            let other_share = (total_share - cur_share).max(0.01);
            let new_share = other_share * (target_w / (avail_w - target_w));
            updates.push((c, new_share));
        }
    }
    if !updates.is_empty()
        && let Some(egui_tiles::Tile::Container(egui_tiles::Container::Linear(lin_mut))) =
            tree.tiles.get_mut(root)
    {
        for (id, share) in updates {
            lin_mut.shares.set_share(id, share);
        }
    }
}

fn visible_dock_targets(workspace: &crate::workspace::Workspace) -> Vec<(String, String)> {
    workspace
        .panel_toggles()
        .into_iter()
        .filter(|t| t.visible && !workspace.is_panel_floating(&t.id))
        .map(|t| (t.id, t.title))
        .collect()
}

fn draw_panel_actions_menu(
    ui: &mut egui::Ui,
    panel_id: &str,
    dock_targets: &[(String, String)],
    pending_action: &mut Option<(String, PanelTabAction)>,
) {
    if ui
        .button(crate::tr!("panel-action-float", context: "Panel menu: float window"))
        .clicked()
    {
        *pending_action = Some((panel_id.to_owned(), PanelTabAction::Float));
        ui.close();
    }
    if ui
        .button(crate::tr!("panel-action-hide", context: "Panel menu: hide panel"))
        .clicked()
    {
        *pending_action = Some((panel_id.to_owned(), PanelTabAction::Hide));
        ui.close();
    }
    ui.separator();
    for (label, edge) in [
        (
            crate::tr!("panel-action-dock-leading", context: "Panel menu: dock leading"),
            DockEdge::Leading,
        ),
        (
            crate::tr!("panel-action-dock-trailing", context: "Panel menu: dock trailing"),
            DockEdge::Trailing,
        ),
        (
            crate::tr!("panel-action-dock-top", context: "Panel menu: dock top"),
            DockEdge::Top,
        ),
        (
            crate::tr!("panel-action-dock-bottom", context: "Panel menu: dock bottom"),
            DockEdge::Bottom,
        ),
        (
            crate::tr!("panel-action-dock-center", context: "Panel menu: dock center"),
            DockEdge::Center,
        ),
    ] {
        if ui.button(label).clicked() {
            *pending_action = Some((panel_id.to_owned(), PanelTabAction::Dock(edge)));
            ui.close();
        }
    }
    let others: Vec<&(String, String)> = dock_targets
        .iter()
        .filter(|(other_id, _)| other_id != panel_id)
        .collect();
    if !others.is_empty() {
        ui.separator();
        ui.menu_button(
            crate::tr!("panel-action-tab-with", context: "Panel menu: tab with another panel"),
            |ui| {
                for (other_id, other_title) in others {
                    if ui.button(other_title).clicked() {
                        *pending_action = Some((
                            panel_id.to_owned(),
                            PanelTabAction::TabWith(other_id.clone()),
                        ));
                        ui.close();
                    }
                }
            },
        );
    }
}

pub(crate) type CanvasDrawState = (View, ticad_render::CompositeParams, u64);

struct DockBehavior<'a> {
    state: &'a mut ShellState,
    documents: &'a mut crate::documents::Documents,
    view_arranger: &'a mut crate::view_arrange::ViewArranger,
    extra_textures: &'a HashMap<crate::documents::DocumentId, (egui::TextureId, (u32, u32))>,
    arrange_out: &'a mut crate::view_arrange::ArrangeFrameOutput,
    panels: &'a mut HashMap<String, Box<dyn Panel>>,
    menus: &'a mut crate::menus::MenuChrome,
    canvas_tex: Option<(egui::TextureId, (u32, u32))>,
    want_canvas: &'a mut Option<(u32, u32)>,
    view_for_draw: &'a mut Option<CanvasDrawState>,
    view_changed: &'a mut bool,
    canvas_rect: &'a mut Option<egui::Rect>,
    overlay_slot: &'a mut Option<CanvasOverlaySlot>,
    panel_rects: &'a mut HashMap<String, egui::Rect>,
    frame_regions: &'a mut FrameRegions,
    is_bottom: bool,
    tabbed_panes: &'a std::collections::HashSet<egui_tiles::TileId>,
    dock_targets: &'a [(String, String)],
    pending_action: &'a mut Option<(String, PanelTabAction)>,
    tab_bar_action: &'a mut Option<crate::documents::TabBarAction>,
    placeholder_action: &'a mut Option<crate::documents::PlaceholderAction>,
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
                .map(|p| p.title())
                .unwrap_or_else(|| id.clone())
                .into(),
        }
    }

    fn tab_bar_height(&self, style: &egui::Style) -> f32 {
        // UIG-016: single panes are simplified by egui_tiles (no tab bar); multi-tab groups
        // show their tab bar so users can switch and drag tabs.
        style.spacing.interact_size.y.max(22.0)
    }

    fn on_tab_button(
        &mut self,
        tiles: &mut egui_tiles::Tiles<Pane>,
        tile_id: egui_tiles::TileId,
        button_response: egui::Response,
    ) -> egui::Response {
        if let Some(egui_tiles::Tile::Pane(Pane::Panel(id))) = tiles.get(tile_id) {
            let panel_id = id.clone();
            button_response.context_menu(|ui| {
                draw_panel_actions_menu(ui, &panel_id, self.dock_targets, self.pending_action);
            });
        }
        button_response
    }

    fn pane_ui(
        &mut self,
        ui: &mut egui::Ui,
        tile_id: egui_tiles::TileId,
        pane: &mut Pane,
    ) -> egui_tiles::UiResponse {
        match pane {
            Pane::Canvas => {
                if self.view_arranger.arrangement() == crate::view_arrange::ViewArrangement::Tabs
                    && let Some(act) = self.documents.draw_tab_bar_filtered(
                        ui,
                        &self.state.ui_tokens,
                        |id| !self.view_arranger.is_detached(id),
                    )
                {
                    *self.tab_bar_action = Some(act);
                }
                let mut arranged_canvas_id = None;
                if self.view_arranger.draw_tiled_or_detached_placeholder(
                    ui,
                    self.state,
                    self.documents,
                    self.canvas_tex,
                    self.extra_textures,
                    self.want_canvas,
                    self.view_for_draw,
                    self.view_changed,
                    self.canvas_rect,
                    &mut arranged_canvas_id,
                    self.arrange_out,
                ) {
                    if let Some(cid) = arranged_canvas_id {
                        self.frame_regions.canvas = Some(cid);
                    }
                    self.frame_regions.canvas_rect = *self.canvas_rect;
                    return egui_tiles::UiResponse::None;
                }
                if self.documents.is_empty() {
                    let rect = ui.available_rect_before_wrap();
                    let resp = ui.allocate_rect(rect, egui::Sense::click());
                    crate::a11y::label_canvas(&resp, &self.state.active_tool, 0);
                    ui.painter().rect_filled(rect, 0.0, self.state.ui_tokens.bg_view);
                    if let Some(act) =
                        self.documents
                            .draw_placeholder(ui, rect, &self.state.ui_tokens)
                    {
                        *self.placeholder_action = Some(act);
                    }
                    self.frame_regions.canvas = Some(resp.id);
                    self.frame_regions.canvas_rect = Some(rect);
                    *self.canvas_rect = Some(rect);
                } else {
                    self.state.context_menu_open = self.menus.is_context_menu_open();
                    let out = crate::canvas::canvas_ui(
                        ui,
                        self.state,
                        self.canvas_tex,
                        self.overlay_slot,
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
                    if let Some(cancel_key) = crate::progress::show_canvas_load_progress(
                        ui,
                        out.rect,
                        &self.state.status.jobs,
                        &self.state.ui_tokens,
                    ) {
                        self.state
                            .handle_status_events(vec![crate::status::StatusBarEvent::CancelJob {
                                key: cancel_key,
                            }]);
                        ui.ctx().request_repaint();
                    }
                    *self.want_canvas = out.want_px;
                    *self.view_for_draw = out.view.map(|v| {
                        let comp = out
                            .composite
                            .unwrap_or_else(|| ticad_render::CompositeParams::from_view(&v));
                        (v, comp, out.appearance_rev)
                    });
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
            }
            Pane::Panel(id) => {
                if let Some(panel) = self.panels.get_mut(id) {
                    let title = panel.title();
                    let is_solo = !self.tabbed_panes.contains(&tile_id);
                    let pane_rect = ui.max_rect();
                    ui.painter()
                        .rect_filled(pane_rect, 0.0, self.state.ui_tokens.bg_window);
                    let resp = ui.scope(|ui| {
                        ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                        if is_solo {
                            let space_m = self.state.ui_tokens.space_m.round() as i8;
                            let header = egui::Frame::new()
                                .inner_margin(egui::Margin::symmetric(space_m, 0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.strong(&title);
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let more_icon = self.state.icons.image(
                                                    ui,
                                                    "more",
                                                    crate::icons::IconSize::Menu,
                                                    self.state.ui_tokens.fg_text,
                                                );
                                                let btn = match more_icon {
                                                    Some(img) => egui::Button::image(img),
                                                    None => egui::Button::new(String::new()),
                                                }
                                                .min_size(egui::vec2(24.0, 24.0));
                                                let (btn_resp, menu) =
                                                    egui::containers::menu::MenuButton::from_button(btn)
                                                        .ui(ui, |ui| {
                                                            draw_panel_actions_menu(
                                                                ui,
                                                                id,
                                                                self.dock_targets,
                                                                self.pending_action,
                                                            );
                                                        });
                                                let actions_label = crate::tr!(
                                                    "panel-actions-label",
                                                    context: "Accessible name and tooltip for the panel actions menu button",
                                                    panel = title.as_str()
                                                );
                                                crate::a11y::label_response(
                                                    &btn_resp,
                                                    egui::accesskit::Role::Button,
                                                    &actions_label,
                                                );
                                                crate::a11y::label_menu_button(
                                                    &btn_resp,
                                                    menu.is_some(),
                                                );
                                                btn_resp.on_hover_text(actions_label);
                                            },
                                        );
                                    });
                                });
                            header.response.context_menu(|ui| {
                                draw_panel_actions_menu(
                                    ui,
                                    id,
                                    self.dock_targets,
                                    self.pending_action,
                                );
                            });
                            ui.separator();
                        }
                        let space_m = self.state.ui_tokens.space_m.round() as i8;
                        let space_v = if self.is_bottom { 0 } else { space_m };
                        egui::Frame::new()
                            .inner_margin(egui::Margin::symmetric(space_m, space_v))
                            .show(ui, |ui| {
                                panel.ui(ui, self.state);
                            });
                    });
                    crate::a11y::label_response(
                        &resp.response,
                        egui::accesskit::Role::Region,
                        title,
                    );
                    let panel_rect = resp.response.rect;
                    self.panel_rects.insert(id.clone(), pane_rect);
                    let right_click = resp.response.secondary_clicked()
                        || (ui.rect_contains_pointer(panel_rect)
                            && ui.input(|i| {
                                i.pointer.button_released(egui::PointerButton::Secondary)
                            }));
                    let handled_by_panel = std::mem::take(&mut self.state.panel_context_menu_handled);
                    if !handled_by_panel && right_click {
                        let pos = ui
                            .input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos()))
                            .unwrap_or_else(|| panel_rect.center());
                        self.menus.open_panel_context_menu(pos, self.state);
                    } else if !handled_by_panel
                        && !text_input_focused(ui.ctx())
                        && ui.input(|i| {
                            i.key_pressed(egui::Key::Menu)
                                || (i.modifiers.shift && i.key_pressed(egui::Key::F10))
                        })
                    {
                        let focused_rect = ui
                            .ctx()
                            .memory(|m| m.focused())
                            .and_then(|fid| ui.ctx().read_response(fid))
                            .map(|r| r.rect)
                            .filter(|r| panel_rect.intersects(*r));
                        let panel_focused = resp.response.has_focus() || focused_rect.is_some();
                        if panel_focused && consume_context_menu_hotkey(ui.ctx()) {
                            let pos = focused_rect
                                .map(|r| r.center())
                                .unwrap_or_else(|| panel_rect.center());
                            self.menus.open_panel_context_menu(pos, self.state);
                        }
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
    extra_canvases: HashMap<crate::documents::DocumentId, crate::canvas::CanvasRenderer>,
    views3d: HashMap<Option<crate::documents::DocumentId>, crate::view3d::View3dRenderer>,
    canvas_dirty_3d: bool,
    pub(crate) canvas_dirty: bool,
    last_frame_texts: Vec<String>,
    last_frame_text_rects: Vec<(String, egui::Rect)>,
    last_frame_clipped_texts: Vec<(String, egui::Rect, egui::Rect)>,
    last_frame_rendered_texts: Vec<(String, egui::Rect, egui::Rect, bool)>,
    last_frame_scroll_clips: Vec<egui::Rect>,
    focus: FocusManager,
    pub(crate) last_accesskit_update: Option<egui::accesskit::TreeUpdate>,
    pub(crate) last_viewport_outputs: BTreeMap<egui::ViewportId, egui::ViewportOutput>,
    pub(crate) last_frame_timings: crate::latency::FrameTimings,
    pub(crate) max_frame_timings: crate::latency::FrameTimings,
    fonts_warmed: bool,
}

fn collect_shape_texts(
    shape: &egui::epaint::Shape,
    clip_rect: egui::Rect,
    texts: &mut Vec<String>,
    rects: &mut Vec<(String, egui::Rect)>,
    clipped: &mut Vec<(String, egui::Rect, egui::Rect)>,
    rendered: &mut Vec<(String, egui::Rect, egui::Rect, bool)>,
) {
    match shape {
        egui::epaint::Shape::Text(t) => {
            let text = t.galley.text().to_owned();
            let rect = t.visual_bounding_rect();
            let laid_out = if t.galley.rows.is_empty() {
                text.clone()
            } else {
                t.galley
                    .rows
                    .iter()
                    .map(|r| r.glyphs.iter().map(|g| g.chr).collect::<String>())
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            texts.push(text.clone());
            rects.push((text.clone(), rect));
            clipped.push((text, rect, clip_rect));
            rendered.push((laid_out, rect, clip_rect, t.galley.elided));
        }
        egui::epaint::Shape::Vec(v) => {
            for s in v {
                collect_shape_texts(s, clip_rect, texts, rects, clipped, rendered);
            }
        }
        _ => {}
    }
}

struct WinitHostArgs<'a> {
    el: &'a ActiveEventLoop,
    instance: &'a wgpu::Instance,
    base_config: &'a wgpu::SurfaceConfiguration,
    children: &'a mut HashMap<egui::ViewportId, ChildViewport>,
    window_to_viewport: &'a mut HashMap<WindowId, egui::ViewportId>,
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
        egui_ctx.set_embed_viewports(false);
        egui::Context::set_immediate_viewport_renderer(render_immediate_viewport);
        Tokens::for_theme(initial_mode).apply(&egui_ctx);
        let egui_renderer =
            egui_wgpu::Renderer::new(&gpu.device, format, egui_wgpu::RendererOptions::default());
        Self {
            gpu,
            egui_ctx,
            egui_renderer,
            canvas: crate::canvas::CanvasRenderer::new(),
            extra_canvases: HashMap::new(),
            views3d: HashMap::new(),
            canvas_dirty_3d: false,
            canvas_dirty: false,
            last_frame_texts: Vec::new(),
            last_frame_text_rects: Vec::new(),
            last_frame_clipped_texts: Vec::new(),
            last_frame_rendered_texts: Vec::new(),
            last_frame_scroll_clips: Vec::new(),
            focus: FocusManager::default(),
            last_accesskit_update: None,
            last_viewport_outputs: BTreeMap::new(),
            last_frame_timings: crate::latency::FrameTimings::default(),
            max_frame_timings: crate::latency::FrameTimings::default(),
            fonts_warmed: false,
        }
    }

    fn run(
        &mut self,
        shell: &mut Shell,
        raw: egui::RawInput,
        target_view: &wgpu::TextureView,
        size: [u32; 2],
    ) -> (egui::PlatformOutput, Option<Instant>) {
        self.run_with_host(shell, raw, target_view, size, None)
    }

    fn run_with_host(
        &mut self,
        shell: &mut Shell,
        mut raw: egui::RawInput,
        target_view: &wgpu::TextureView,
        size: [u32; 2],
        winit_host: Option<WinitHostArgs<'_>>,
    ) -> (egui::PlatformOutput, Option<Instant>) {
        let t0 = Instant::now();
        let t_sync = Instant::now();
        if shell.state.gpu.is_none() {
            shell.state.gpu = Some(self.gpu.clone());
        }
        shell.state.sync_theme();
        shell.state.sync_language();
        shell.state.sync_scale(self.egui_ctx.pixels_per_point());
        shell.state.sync_antialiasing();
        shell.state.sync_label_settings();
        shell.state.sync_cursor_settings();
        shell.state.sync_clearance_settings();
        shell.state.sync_grid_settings();
        shell.state.sync_hover_settings();
        if std::mem::take(&mut shell.state.theme_dirty) {
            shell.state.ui_tokens.apply(&self.egui_ctx);
        }
        // What `help.version_info` reports about this window: the adapter once, the scale when it
        // changes.
        let scale = self.egui_ctx.pixels_per_point();
        if let Some((bug_report, reported)) = &mut shell.state.bug_report
            && *reported != scale
        {
            if *reported == 0.0 {
                bug_report.set_gpu(&self.gpu.startup_summary());
                bug_report.attach_window();
            }
            bug_report.set_ui_scale(scale);
            *reported = scale;
        }
        let sync_ns = t_sync.elapsed().as_nanos() as u64;
        let t_input = Instant::now();
        if !shell.palette.is_open()
            && !shell.preferences.is_open()
            && !shell.board_setup.is_open()
            && !shell.import_board.is_open()
            && !shell.reuse_mapping.is_open()
        {
            self.focus.preprocess_input(
                &self.egui_ctx,
                &mut raw,
                crate::cmdline::wants_tab(&shell.state),
            );
        }
        let input_ns = t_input.elapsed().as_nanos() as u64;
        let canvas_tex = self.canvas.texture();
        let extra_textures: HashMap<crate::documents::DocumentId, (egui::TextureId, (u32, u32))> =
            self.extra_canvases
                .iter()
                .filter_map(|(&id, c)| c.texture().map(|t| (id, t)))
                .collect();
        let mut want_canvas: Option<(u32, u32)> = None;
        let mut view_for_draw: Option<(View, ticad_render::CompositeParams, u64)> = None;
        let mut view_changed = false;
        let mut extra_draws = Vec::new();

        let mut host_storage = winit_host.map(|args| WinitViewportHost {
            el: args.el,
            instance: args.instance,
            base_config: args.base_config,
            gpu: &self.gpu,
            egui_renderer: &mut self.egui_renderer,
            children: args.children,
            window_to_viewport: args.window_to_viewport,
        });
        let _host_guard = host_storage.as_mut().map(|host| {
            let ptr = (host as *mut WinitViewportHost<'_>).cast::<WinitViewportHost<'static>>();
            ACTIVE_VIEWPORT_HOST.with(|cell| {
                *cell.borrow_mut() = Some(ptr);
            });
            ViewportHostGuard
        });

        HEADLESS_VIEWPORT_OUTPUTS.with(|cell| cell.borrow_mut().clear());
        HEADLESS_VIEWPORT_TEXTURES_DELTA.with(|cell| cell.borrow_mut().clear());
        let t_ui = Instant::now();
        let warm_fonts = !self.fonts_warmed;
        self.fonts_warmed = true;
        let mut out = self.egui_ctx.clone().run_ui(raw, |root| {
            if warm_fonts {
                let tokens = &shell.state.ui_tokens;
                let sample = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789._-+/:()[] ";
                let transparent = tokens.fg_inactive.gamma_multiply(0.0);
                let painter = root.painter();
                for font in [&tokens.text_body, &tokens.text_small, &tokens.text_mono] {
                    painter.text(
                        egui::pos2(-1000.0, -1000.0),
                        egui::Align2::LEFT_TOP,
                        sample,
                        font.clone(),
                        transparent,
                    );
                }
            }
            let open_palette = root.ctx().input_mut(|i| {
                i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::P)
                    || i.consume_key(egui::Modifiers::CTRL | egui::Modifiers::ALT, egui::Key::I)
            });
            if open_palette {
                shell.palette.open();
            }
            shell.palette.preload_glyphs(root.ctx(), &shell.state.ui_tokens);
            let res = shell.draw_ui(root, canvas_tex, &extra_textures);
            want_canvas = res.want_canvas;
            view_for_draw = res.view_for_draw;
            view_changed = res.view_changed;
            extra_draws = res.extra_draws;
            shell.menus.draw_context_menu(root.ctx(), &mut shell.state);
            shell
                .palette
                .draw(root.ctx(), &mut shell.state, &shell.regions);
            shell.palette.prepare(&shell.state);
            shell.state.dialog_bounds = shell.regions.dock_area;
            shell.preferences.draw(root.ctx(), &mut shell.state);
            shell.shortcuts.draw(root.ctx(), &mut shell.state);
            shell.toolbars.draw(root.ctx(), &mut shell.state, &mut shell.menus);
            shell.board_setup.draw(root.ctx(), &mut shell.state);
            shell.import_board.draw(root.ctx(), &mut shell.state);
            shell.cleanup.draw(root.ctx(), &mut shell.state);
            shell.update_footprints.draw(root.ctx(), &mut shell.state);
            shell.global_footprints.draw(root.ctx(), &mut shell.state);
            shell.reuse_mapping.draw(root.ctx(), &mut shell.state);
            if let Some(act) = shell
                .documents
                .draw_close_confirmation(root.ctx(), &shell.state.ui_tokens)
            {
                shell.apply_close_dialog_action(act);
            }
            crate::drc_prefill::draw(&mut shell.state, root.ctx());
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
            // `help.report_bug` offers its version block to the clipboard.
            if let Some(text) = shell.state.bug_report.as_ref().and_then(|(h, _)| h.take_clipboard()) {
                root.ctx().copy_text(text);
            }
        });
        drop(_host_guard);
        let ui_ns = t_ui.elapsed().as_nanos() as u64;
        if let Some(update) = out.platform_output.accesskit_update.take() {
            self.focus
                .update_from_accesskit(&shell.frame_regions, &update);
            self.last_accesskit_update = Some(update);
        }

        let t_scene = Instant::now();
        let drawn = shell.state.scene_for_draw(&self.gpu);
        let scene_ns = t_scene.elapsed().as_nanos() as u64;
        let t_canvas = Instant::now();
        let (scene_ref, scene_key) = match drawn.as_ref() {
            Some(d) => (Some(&*d.scene), Some(d.key)),
            None => (None, None),
        };
        let (view_ref, comp_ref, app_rev) = match view_for_draw.as_ref() {
            Some((v, c, rev)) => (Some(v), Some(c), *rev),
            None => (None, None, 0),
        };
        self.canvas_dirty = self.canvas.render(
            &self.gpu,
            &mut self.egui_renderer,
            scene_ref,
            view_ref,
            comp_ref,
            app_rev,
            scene_key,
            want_canvas,
            view_changed,
        );
        let open_ids: Vec<crate::documents::DocumentId> =
            shell.documents.slots().iter().map(|s| s.id).collect();
        self.extra_canvases.retain(|id, _| open_ids.contains(id));
        let egui_renderer = &mut self.egui_renderer;
        self.views3d.retain(|id, view| {
            let open = id.is_none_or(|id| open_ids.contains(&id));
            if !open {
                view.release(egui_renderer);
            }
            open
        });
        let active = shell.documents.active_index().and_then(|i| shell.documents.slots().get(i)).map(|s| s.id);
        if self.views3d.entry(active).or_default().frame(&self.gpu, &mut self.egui_renderer, &mut shell.state) {
            self.canvas_dirty_3d = true;
        }
        for draw in &extra_draws {
            if let Some(slot) = shell.documents.slots_mut().iter_mut().find(|s| s.id == draw.doc_id)
                && let Some(slot_state) = slot.state.as_mut()
                && self.views3d.entry(Some(draw.doc_id)).or_default().frame(&self.gpu, &mut self.egui_renderer, slot_state)
            {
                self.canvas_dirty_3d = true;
            }
        }
        for draw in extra_draws {
            if let Some(slot) = shell
                .documents
                .slots_mut()
                .iter_mut()
                .find(|s| s.id == draw.doc_id)
                && let Some(slot_state) = slot.state.as_mut()
            {
                let extra = slot_state.scene_for_draw(&self.gpu);
                let (extra_scene_ref, extra_scene_key) = match extra.as_ref() {
                    Some(d) => (Some(&*d.scene), Some(d.key)),
                    None => (None, None),
                };
                let (ev, ec, er) = match draw.view_for_draw.as_ref() {
                    Some((v, c, rev)) => (Some(v), Some(c), *rev),
                    None => (None, None, 0),
                };
                let renderer = self.extra_canvases.entry(draw.doc_id).or_default();
                if renderer.render(
                    &self.gpu,
                    &mut self.egui_renderer,
                    extra_scene_ref,
                    ev,
                    ec,
                    er,
                    extra_scene_key,
                    draw.want_canvas,
                    draw.view_changed,
                ) {
                    self.canvas_dirty = true;
                }
            }
        }
        self.canvas_dirty |= std::mem::take(&mut self.canvas_dirty_3d);
        let canvas_ns = t_canvas.elapsed().as_nanos() as u64;

        self.last_frame_texts.clear();
        self.last_frame_text_rects.clear();
        self.last_frame_clipped_texts.clear();
        self.last_frame_rendered_texts.clear();
        self.last_frame_scroll_clips = crate::a11y::take_scroll_clips(&self.egui_ctx);
        for clipped in &out.shapes {
            collect_shape_texts(
                &clipped.shape,
                clipped.clip_rect,
                &mut self.last_frame_texts,
                &mut self.last_frame_text_rects,
                &mut self.last_frame_clipped_texts,
                &mut self.last_frame_rendered_texts,
            );
        }
        self.last_viewport_outputs = out.viewport_output.clone();
        HEADLESS_VIEWPORT_OUTPUTS.with(|cell| {
            let drained = std::mem::take(&mut *cell.borrow_mut());
            for (vp_id, mut vo) in drained {
                self.last_viewport_outputs
                    .entry(vp_id)
                    .and_modify(|existing| existing.commands.append(&mut vo.commands))
                    .or_insert(vo);
            }
        });

        let mut pending_viewport_frees = Vec::new();
        HEADLESS_VIEWPORT_TEXTURES_DELTA.with(|cell| {
            for mut delta in cell.borrow_mut().drain(..) {
                for (id, deltas) in &delta.set {
                    for d in deltas {
                        self.egui_renderer
                            .update_texture(&self.gpu.device, &self.gpu.queue, *id, d);
                    }
                }
                pending_viewport_frees.extend(delta.free.iter().copied());
                delta.clear();
            }
        });

        let t_egui_render = Instant::now();
        let submit_ns = render_egui_to_view(
            &self.gpu,
            &mut self.egui_renderer,
            &self.egui_ctx,
            &mut out,
            target_view,
            size,
            shell.state.ui_tokens.clear_color(),
        );
        for id in &pending_viewport_frees {
            self.egui_renderer.free_texture(id);
        }
        let egui_render_ns = t_egui_render.elapsed().as_nanos() as u64;
        let total_ns = t0.elapsed().as_nanos() as u64;
        let ui_accounted_ns = shell
            .state
            .frame_phases
            .event_handling_ns
            .saturating_add(shell.state.frame_phases.snapshot_access_ns)
            .saturating_add(shell.state.frame_phases.overlay_build_ns);
        let phases = crate::latency::PhaseTimings {
            event_handling_ns: input_ns.saturating_add(shell.state.frame_phases.event_handling_ns),
            snapshot_access_ns: sync_ns.saturating_add(shell.state.frame_phases.snapshot_access_ns),
            overlay_build_ns: shell.state.frame_phases.overlay_build_ns,
            scene_update_ns: scene_ns.saturating_add(canvas_ns),
            egui_layout_ns: ui_ns
                .saturating_sub(ui_accounted_ns)
                .saturating_add(egui_render_ns.saturating_sub(submit_ns)),
            present_wait_ns: submit_ns,
        };
        let timings = crate::latency::FrameTimings {
            poll_ns: 0,
            sync_ns,
            input_ns,
            ui_ns,
            scene_ns,
            canvas_ns,
            egui_render_ns,
            total_ns,
            phases,
        };
        self.last_frame_timings = timings;
        self.max_frame_timings = crate::latency::FrameTimings::max_of(self.max_frame_timings, timings);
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

fn render_egui_to_view(
    gpu: &Gpu,
    egui_renderer: &mut egui_wgpu::Renderer,
    egui_ctx: &egui::Context,
    out: &mut egui::FullOutput,
    target_view: &wgpu::TextureView,
    size: [u32; 2],
    clear_color: [f64; 4],
) -> u64 {
    let shapes = std::mem::take(&mut out.shapes);
    let jobs = egui_ctx.tessellate(shapes, out.pixels_per_point);
    for (id, deltas) in &out.textures_delta.set {
        // egui's font texture is its first managed texture.
        if *id == egui::TextureId::default() {
            crate::latency::record_font_texture_upload();
        }
        for delta in deltas {
            egui_renderer.update_texture(&gpu.device, &gpu.queue, *id, delta);
        }
    }
    let sd = egui_wgpu::ScreenDescriptor {
        size_in_pixels: size,
        pixels_per_point: out.pixels_per_point,
    };
    let mut enc = gpu.device.create_command_encoder(&Default::default());
    let extra = egui_renderer.update_buffers(&gpu.device, &gpu.queue, &mut enc, &jobs, &sd);
    {
        let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("egui"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: clear_color[0],
                        g: clear_color[1],
                        b: clear_color[2],
                        a: clear_color[3],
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
        egui_renderer.render(&mut pass, &jobs, &sd);
    }
    let t_submit = Instant::now();
    gpu.queue.submit(extra.into_iter().chain([enc.finish()]));
    let submit_ns = t_submit.elapsed().as_nanos() as u64;
    for id in &out.textures_delta.free {
        egui_renderer.free_texture(id);
    }
    out.textures_delta.clear();
    submit_ns
}

struct ChildViewport {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    egui_state: egui_winit::State,
    viewport_info: egui::ViewportInfo,
}

struct WinitViewportHost<'a> {
    el: &'a ActiveEventLoop,
    instance: &'a wgpu::Instance,
    base_config: &'a wgpu::SurfaceConfiguration,
    gpu: &'a Gpu,
    egui_renderer: &'a mut egui_wgpu::Renderer,
    children: &'a mut HashMap<egui::ViewportId, ChildViewport>,
    window_to_viewport: &'a mut HashMap<WindowId, egui::ViewportId>,
}

impl<'a> WinitViewportHost<'a> {
    fn render_child(&mut self, ctx: &egui::Context, mut viewport: egui::ImmediateViewport<'_>) {
        let vp_id = viewport.ids.this;
        let is_init = !self.children.contains_key(&vp_id);
        if is_init {
            let Ok(window) = egui_winit::create_window(ctx, self.el, &viewport.builder) else {
                return;
            };
            let window = Arc::new(window);
            let Ok(surface) = self.instance.create_surface(window.clone()) else {
                return;
            };
            let size = window.inner_size();
            let mut config = self.base_config.clone();
            config.width = size.width.max(1);
            config.height = size.height.max(1);
            surface.configure(&self.gpu.device, &config);
            let egui_state = egui_winit::State::new(
                ctx.clone(),
                vp_id,
                &window,
                Some(window.scale_factor() as f32),
                None,
                None,
            );
            self.window_to_viewport.insert(window.id(), vp_id);
            self.children.insert(
                vp_id,
                ChildViewport {
                    window,
                    surface,
                    config,
                    egui_state,
                    viewport_info: egui::ViewportInfo::default(),
                },
            );
        }

        let Some(child) = self.children.get_mut(&vp_id) else {
            return;
        };
        let mut raw = child.egui_state.take_egui_input(&child.window);
        let info = raw
            .viewports
            .entry(vp_id)
            .or_insert_with(|| std::mem::take(&mut child.viewport_info));
        info.events.append(&mut child.viewport_info.events);
        egui_winit::update_viewport_info(info, ctx, &child.window, is_init);
        child.viewport_info = info.clone();
        child.viewport_info.events.clear();
        let mut out = ctx.run_ui(raw, |ui| (viewport.viewport_ui_cb)(ui));
        let frame = match child.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => {
                child.surface.configure(&self.gpu.device, &child.config);
                return;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let wf = ctx.style_of(ctx.theme()).visuals.window_fill;
        let vp_clear = [
            wf.r() as f64 / 255.0,
            wf.g() as f64 / 255.0,
            wf.b() as f64 / 255.0,
            1.0,
        ];
        render_egui_to_view(
            self.gpu,
            self.egui_renderer,
            ctx,
            &mut out,
            &view,
            [child.config.width, child.config.height],
            vp_clear,
        );
        child
            .egui_state
            .handle_platform_output(&child.window, out.platform_output);
        if let Some(vo) = out.viewport_output.get(&vp_id) {
            let mut actions = Vec::new();
            egui_winit::process_viewport_commands(
                ctx,
                &mut child.viewport_info,
                vo.commands.clone(),
                &child.window,
                &mut actions,
            );
            if !child.viewport_info.events.is_empty() {
                ctx.request_repaint();
            }
        }
        self.gpu.queue.present(frame);
    }
}

thread_local! {
    static ACTIVE_VIEWPORT_HOST: RefCell<Option<*mut WinitViewportHost<'static>>> =
        const { RefCell::new(None) };
    static IN_RENDER_CHILD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static HEADLESS_VIEWPORT_OUTPUTS: RefCell<BTreeMap<egui::ViewportId, egui::ViewportOutput>> =
        const { RefCell::new(BTreeMap::new()) };
    static HEADLESS_VIEWPORT_TEXTURES_DELTA: RefCell<Vec<egui::TexturesDelta>> =
        const { RefCell::new(Vec::new()) };
    static HEADLESS_VIEWPORT_OUTER_RECTS: RefCell<HashMap<egui::ViewportId, egui::Rect>> =
        RefCell::new(HashMap::new());
    static HEADLESS_VIEWPORT_EVENTS: RefCell<HashMap<egui::ViewportId, Vec<egui::Event>>> =
        RefCell::new(HashMap::new());
    static HEADLESS_VIEWPORT_CLOSE: RefCell<std::collections::HashSet<egui::ViewportId>> =
        RefCell::new(std::collections::HashSet::new());
}

struct ViewportHostGuard;

impl Drop for ViewportHostGuard {
    fn drop(&mut self) {
        ACTIVE_VIEWPORT_HOST.with(|cell| {
            *cell.borrow_mut() = None;
        });
    }
}

struct RenderChildGuard(*mut WinitViewportHost<'static>);

impl Drop for RenderChildGuard {
    fn drop(&mut self) {
        IN_RENDER_CHILD.with(|in_child| in_child.set(false));
        ACTIVE_VIEWPORT_HOST.with(|cell| {
            *cell.borrow_mut() = Some(self.0);
        });
    }
}

fn render_immediate_viewport(ctx: &egui::Context, mut viewport: egui::ImmediateViewport<'_>) {
    let reentered = IN_RENDER_CHILD.with(|in_child| in_child.get());
    assert!(
        !reentered,
        "nested show_viewport_immediate inside a floating panel is unsupported"
    );
    // Take the pointer out of ACTIVE_VIEWPORT_HOST for the duration of `render_child` so no
    // nested call can ever alias `&mut WinitViewportHost`.
    let ptr = ACTIVE_VIEWPORT_HOST.with(|cell| cell.borrow_mut().take());
    if let Some(ptr) = ptr {
        IN_RENDER_CHILD.with(|in_child| in_child.set(true));
        let _restore = RenderChildGuard(ptr);
        // SAFETY: The pointer is installed only for the synchronous duration of `App::frame`
        // on the main thread, cleared on drop by `ViewportHostGuard`, and taken out of
        // `ACTIVE_VIEWPORT_HOST` while `render_child` executes so no two `&mut` can exist.
        unsafe { (*ptr).render_child(ctx, viewport) };
    } else {
        let size = viewport.builder.inner_size.unwrap_or(egui::vec2(320.0, 420.0));
        let mut info = egui::ViewportInfo::default();
        HEADLESS_VIEWPORT_OUTER_RECTS.with(|cell| {
            if let Some(rect) = cell.borrow().get(&viewport.ids.this).copied() {
                info.outer_rect = Some(rect);
            }
        });
        let close_requested =
            HEADLESS_VIEWPORT_CLOSE.with(|cell| cell.borrow_mut().remove(&viewport.ids.this));
        if close_requested {
            info.events.push(egui::ViewportEvent::Close);
        }
        let events = HEADLESS_VIEWPORT_EVENTS
            .with(|cell| cell.borrow_mut().remove(&viewport.ids.this))
            .unwrap_or_default();
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            viewport_id: viewport.ids.this,
            viewports: std::iter::once((viewport.ids.this, info)).collect(),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| (viewport.viewport_ui_cb)(ui));
        HEADLESS_VIEWPORT_OUTPUTS.with(|cell| {
            let mut map = cell.borrow_mut();
            for (vp_id, mut vo) in std::mem::take(&mut out.viewport_output) {
                map.entry(vp_id)
                    .and_modify(|existing| existing.commands.append(&mut vo.commands))
                    .or_insert(vo);
            }
        });
        HEADLESS_VIEWPORT_TEXTURES_DELTA.with(|cell| {
            cell.borrow_mut()
                .push(std::mem::take(&mut out.textures_delta));
        });
    }
}

struct Gfx {
    window: Arc<Window>,
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    egui_state: egui_winit::State,
    core: Core,
    child_viewports: HashMap<egui::ViewportId, ChildViewport>,
    window_to_viewport: HashMap<WindowId, egui::ViewportId>,
}

/// The windowed application shell (`winit` + `egui` on `wgpu`).
pub struct App {
    gfx: Option<Gfx>,
    pub shell: Shell,
    redraw: RedrawTracker,
    geometry_save_at: Option<Instant>,
    last_window_title: String,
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
        let engine = ticad_dsl::front_end_engine();
        let effective_board = board.or_else(|| {
            if !live.no_recover {
                crate::recovery::boards_to_reopen(live.state_dir.as_deref())
                    .into_iter()
                    .next()
            } else {
                None
            }
        });
        let watch_on_open = live.watch && live.attach.is_none();
        let no_recover = live.no_recover;
        let handle = EngineHandle::spawn(engine);
        let report_path = live.latency_report.clone();
        let overlay_visible = live.latency_overlay;
        let mut state = ShellState::new_with_wake_and_resolver(
            handle,
            live,
            wake,
            ThemeResolver::system(),
            true,
        );
        state.enable_active_board_tracking();
        state.watch_on_open = watch_on_open;
        state.pending_open = effective_board
            .map(|p| state.handle.open_with_recovery_async(p, !no_recover));
        let mut app = App {
            gfx: None,
            shell: Shell::with_state_and_latency(state, report_path, overlay_visible),
            redraw: RedrawTracker::default(),
            geometry_save_at: None,
            last_window_title: String::new(),
        };
        if app.shell.workspace_store.path().is_none() {
            app.shell.init_workspace_store(
                crate::workspace_store::WorkspaceStore::default_config_dir().as_deref(),
            );
        }
        if app.shell.session_store.path().is_none() {
            app.shell.init_session_store(
                crate::workspace_store::WorkspaceStore::default_config_dir().as_deref(),
            );
        }
        let had_initial_board = app.shell.state.board_path.is_some()
            || app.shell.state.snapshot.is_some()
            || app.shell.state.pending_open.is_some();
        crate::session_restore::restore_session(&mut app.shell, had_initial_board);
        app.shell.register_default_panels();
        app.shell.restore_workspace_layout();
        app
    }

    fn frame(&mut self, el: &ActiveEventLoop) {
        let g = self.gfx.as_mut().unwrap();
        let raw = g.egui_state.take_egui_input(&g.window);
        let frame = match g.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            _ => {
                self.shell.state.input.clear();
                g.surface.configure(&g.core.gpu.device, &g.config);
                return;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let mut state_changed = self.shell.state.poll_changes();
        if self.shell.poll_documents() {
            state_changed = true;
        }
        let title = self.shell.window_title();
        if title != self.last_window_title {
            g.window.set_title(&title);
            self.last_window_title = title;
        }
        let (out, egui_next_repaint) = g.core.run_with_host(
            &mut self.shell,
            raw,
            &view,
            [g.config.width, g.config.height],
            Some(WinitHostArgs {
                el,
                instance: &g.instance,
                base_config: &g.config,
                children: &mut g.child_viewports,
                window_to_viewport: &mut g.window_to_viewport,
            }),
        );
        self.shell.state.input.clear();
        g.egui_state.handle_platform_output(&g.window, out);
        g.child_viewports.retain(|vp_id, child| {
            let keep = g.core.last_viewport_outputs.contains_key(vp_id);
            if !keep {
                g.window_to_viewport.remove(&child.window.id());
            }
            keep
        });
        let t_present = Instant::now();
        g.core.gpu.queue.present(frame);
        let present_ns = t_present.elapsed().as_nanos() as u64;
        g.core.last_frame_timings.phases.present_wait_ns = g
            .core
            .last_frame_timings
            .phases
            .present_wait_ns
            .saturating_add(present_ns);
        g.core.max_frame_timings.phases.present_wait_ns = g
            .core
            .max_frame_timings
            .phases
            .present_wait_ns
            .max(g.core.last_frame_timings.phases.present_wait_ns);
        self.shell.latency.record_frame_timings(g.core.last_frame_timings);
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
        self.shell.save_session_now();
        let _ = self.shell.state.handle.close_clean();
        for slot in self.shell.documents.slots_mut() {
            if let Some(s) = &mut slot.state {
                let _ = s.handle.close_clean();
                if let Some(p) = &s.board_path {
                    crate::recovery::clear_open_board(s.recovery_state_dir.as_deref(), p);
                }
            }
        }
        if let Some(p) = &self.shell.state.board_path {
            crate::recovery::clear_open_board(self.shell.state.recovery_state_dir.as_deref(), p);
        }
        if let Err(e) = self.shell.latency.flush_report() {
            eprintln!("ticad gui: latency report: {e}");
        }
    }

    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let mut attrs = Window::default_attributes()
            .with_title(crate::tr!("app-title", context: "Main window title"))
            .with_inner_size(winit::dpi::LogicalSize::new(1500.0, 950.0));
        if let Some(geom) = self.shell.workspace_store.window_geometry() {
            attrs = attrs
                .with_inner_size(winit::dpi::LogicalSize::new(
                    geom.width.max(320) as f64,
                    geom.height.max(240) as f64,
                ))
                .with_maximized(geom.maximized);
            if let (Some(x), Some(y)) = (geom.x, geom.y) {
                attrs = attrs.with_position(winit::dpi::LogicalPosition::new(x, y));
            }
        }
        let window = Arc::new(el.create_window(attrs).expect("window"));
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let surface = instance.create_surface(window.clone()).expect("surface");
        let opened = crate::sw_notice::open_with_fallback(
            |force_fallback| {
                pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: if force_fallback {
                        wgpu::PowerPreference::None
                    } else {
                        wgpu::PowerPreference::HighPerformance
                    },
                    compatible_surface: Some(&surface),
                    force_fallback_adapter: force_fallback,
                    ..Default::default()
                }))
                .ok()
            },
            |adapter| {
                ticad_render::gpu::DeviceInfo::from_adapter_info(&adapter.get_info()).kind
                    == ticad_render::gpu::DeviceKind::Hardware
            },
            |adapter| adapter.get_info().name,
            |adapter| {
                let desc = ticad_render::gpu::baseline_device_descriptor(
                    Some("ticad-ui"),
                    adapter,
                    wgpu::Features::empty(),
                );
                pollster::block_on(adapter.request_device(&desc))
            },
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let adapter = opened.adapter;
        let (device, queue) = opened.device;
        let fallback_reason = opened.driver_error;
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
        let gpu = Gpu::from_adapter(device.clone(), queue, &adapter);
        eprintln!("{}", gpu.startup_summary());
        let notice_kind = match gpu.kind() {
            ticad_render::gpu::DeviceKind::Hardware => crate::sw_notice::GpuNoticeKind::Hardware,
            ticad_render::gpu::DeviceKind::Software => crate::sw_notice::GpuNoticeKind::SoftwareFallback {
                reason: fallback_reason,
            },
        };
        crate::sw_notice::apply_gpu_notice(&mut self.shell.state, notice_kind);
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
            instance,
            surface,
            config,
            egui_state,
            core,
            child_viewports: HashMap::new(),
            window_to_viewport: HashMap::new(),
        });
        self.redraw.mark_change();
        if let Some(g) = &self.gfx {
            g.window.request_redraw();
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(g) = self.gfx.as_mut() else { return };
        if let Some(&vp_id) = g.window_to_viewport.get(&id)
            && let Some(child) = g.child_viewports.get_mut(&vp_id)
        {
            let resp = child.egui_state.on_window_event(&child.window, &event);
            match event {
                WindowEvent::CloseRequested => {
                    child.viewport_info.events.push(egui::ViewportEvent::Close);
                    self.redraw.mark_change();
                    g.window.request_redraw();
                }
                WindowEvent::Resized(s) => {
                    child.config.width = s.width.max(1);
                    child.config.height = s.height.max(1);
                    child.surface.configure(&g.core.gpu.device, &child.config);
                    self.redraw.mark_change();
                    g.window.request_redraw();
                }
                WindowEvent::RedrawRequested => {
                    self.redraw.mark_change();
                    g.window.request_redraw();
                }
                _ => {
                    if resp.repaint {
                        self.redraw.mark_input();
                        g.window.request_redraw();
                    }
                }
            }
            return;
        }

        let prev_len = g.egui_state.egui_input().events.len();
        let resp = g.egui_state.on_window_event(&g.window, &event);
        let hover_pos = g.egui_state.egui_ctx().pointer_hover_pos();
        for ev in &g.egui_state.egui_input().events[prev_len..] {
            self.shell.state.input.stamp_event(
                ev,
                self.shell.state.snapshot.clone(),
                self.shell.state.editor.view.clone(),
                self.shell.regions.canvas,
                hover_pos,
            );
        }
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
            WindowEvent::CloseRequested => {
                self.shell.save_session_now();
                self.shell.workspace_store.save_if_dirty();
                el.exit();
            }
            WindowEvent::Resized(s) => {
                g.config.width = s.width.max(1);
                g.config.height = s.height.max(1);
                g.surface.configure(&g.core.gpu.device, &g.config);
                let win = g.window.clone();
                self.shell.update_window_geometry(&win);
                self.geometry_save_at =
                    Some(Instant::now() + std::time::Duration::from_millis(250));
                self.redraw.mark_change();
                g.window.request_redraw();
            }
            WindowEvent::Moved(_) => {
                let win = g.window.clone();
                self.shell.update_window_geometry(&win);
                self.geometry_save_at =
                    Some(Instant::now() + std::time::Duration::from_millis(250));
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                self.redraw.mark_change();
                g.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                let _ = self.redraw.take_should_draw();
                self.frame(el);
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
        if self.geometry_save_at.is_some_and(|t| now >= t) {
            self.geometry_save_at = None;
            self.shell.workspace_store.save_if_dirty();
        }
        self.shell.session_store.save_if_due();
        if self.shell.state.poll_changes() {
            self.redraw.mark_change();
        }
        self.redraw.poll_scheduled_repaint(now);
        if self.redraw.is_dirty()
            && let Some(g) = &self.gfx
        {
            g.window.request_redraw();
        }
        let deadline = [
            self.shell.state.next_watch_poll(),
            self.redraw.next_repaint(),
            self.geometry_save_at,
            self.shell.session_store.next_save_at(),
        ]
        .into_iter()
        .flatten()
        .min();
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

/// Run the GUI headlessly on the software (lavapipe) adapter, optionally serving `tl` over TCP.
///
/// Prints `TICAD_GUI_STATE active_tool=<id|none>` to stdout on startup and whenever the active
/// tool changes, so child-process crash-recovery tests can verify GUI tool resumption without a
/// display server.
pub fn run_headless_live(
    board: Option<PathBuf>,
    live: Live,
) -> Result<(), Box<dyn std::error::Error>> {
    use std::io::Write as _;
    let mut shell =
        HeadlessShell::new_with_live_and_adapter(board, [1280, 800], live, Some("software"))?;
    let start = Instant::now();
    let report = |tool: Option<&str>| {
        let name = tool.unwrap_or("none");
        println!("TICAD_GUI_STATE active_tool={name}");
        let _ = std::io::stdout().flush();
    };
    let mut last_tool = shell.shell.state.editor.active_tool_id().map(str::to_owned);
    report(last_tool.as_deref());
    loop {
        if !shell.step_if_woken(start.elapsed()) {
            let _ = shell.step_idle(start.elapsed());
        }
        let cur = shell.shell.state.editor.active_tool_id().map(str::to_owned);
        if cur != last_tool {
            report(cur.as_deref());
            last_tool = cur;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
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
    pending_events: Vec<egui::Event>,
    last_copied_text: Option<String>,
    /// Time of the latest frame drawn, `None` before the first.
    frame_time: Option<Duration>,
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

    pub fn new_with_adapter_and_jobs(
        board: Option<PathBuf>,
        size: [u32; 2],
        prefer_adapter: Option<&str>,
        jobs: Arc<ticad_core::jobs::Jobs>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::new_inner(board, size, Live::default(), prefer_adapter, Some(jobs), None)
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

    /// [`Self::new_with_live`] with the isolated `Jobs` scheduler of
    /// [`Self::new_with_private_jobs`].
    pub fn new_with_live_and_private_jobs(
        board: Option<PathBuf>,
        size: [u32; 2],
        live: Live,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        Self::new_inner(
            board,
            size,
            live,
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
        let effective_board = board.or_else(|| {
            if live.reopen_recovered && !live.no_recover {
                crate::recovery::boards_to_reopen(live.state_dir.as_deref())
                    .into_iter()
                    .next()
            } else {
                None
            }
        });
        if let Some(p) = effective_board {
            engine.open_with_recovery(&p, !live.no_recover)?;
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
        let gpu_kind = gpu.kind();
        let core = Core::new_with_mode(gpu, fmt, ThemeMode::Dark);
        let woken = Arc::new(AtomicBool::new(false));
        let wake_flag = woken.clone();
        let report_path = live.latency_report.clone();
        let overlay_visible = live.latency_overlay;
        let mut state = ShellState::new_with_wake_and_resolver(
            handle,
            live,
            Arc::new(move || wake_flag.store(true, Ordering::Release)),
            ThemeResolver::fixed(PortalColorScheme::PreferDark),
            false,
        );
        let explicit_software = prefer_adapter
            .map(|s| s.trim().eq_ignore_ascii_case("software"))
            .unwrap_or(false);
        let notice_kind = match gpu_kind {
            ticad_render::gpu::DeviceKind::Hardware => crate::sw_notice::GpuNoticeKind::Hardware,
            ticad_render::gpu::DeviceKind::Software if explicit_software => {
                crate::sw_notice::GpuNoticeKind::ExplicitSoftware
            }
            ticad_render::gpu::DeviceKind::Software => crate::sw_notice::GpuNoticeKind::SoftwareFallback {
                reason: ticad_render::gpu::fallback_reason(),
            },
        };
        crate::sw_notice::apply_gpu_notice(&mut state, notice_kind);
        if state.recovery_state_dir.is_some() {
            state.enable_active_board_tracking();
        }
        let mut shell = Shell::with_state_and_latency(state, report_path, overlay_visible);
        let had_initial_board = shell.state.board_path.is_some()
            || shell.state.snapshot.is_some()
            || shell.state.pending_open.is_some();
        crate::session_restore::restore_session(&mut shell, had_initial_board);
        Ok(Self {
            core,
            shell,
            redraw: RedrawTracker::default(),
            woken,
            tex,
            view,
            size,
            scale_factor: 1.0,
            pending_events: Vec::new(),
            last_copied_text: None,
            frame_time: None,
        })
    }

    /// Set the simulated display scale factor (`pixels_per_point`) for headless high-DPI testing.
    pub fn set_scale_factor(&mut self, scale: f32) {
        let s = scale.clamp(crate::scale::MIN_SCALE_FACTOR, crate::scale::MAX_SCALE_FACTOR);
        self.scale_factor = s;
        self.shell.state.sync_scale(s);
        self.redraw.mark_change();
    }

    /// Current simulated display scale factor (`pixels_per_point`).
    pub fn scale_factor(&self) -> f32 {
        self.scale_factor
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

    pub fn viewport_output(&self, id: egui::ViewportId) -> Option<&egui::ViewportOutput> {
        self.core.last_viewport_outputs.get(&id)
    }

    pub fn requested_viewport_ids(&self) -> Vec<egui::ViewportId> {
        self.core.last_viewport_outputs.keys().copied().collect()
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

    /// Bounding rectangles of all visible texts matching `needle` in the last frame.
    pub fn find_all_text_rects(&self, needle: &str) -> Vec<egui::Rect> {
        self.core
            .last_frame_text_rects
            .iter()
            .filter(|(text, _)| text == needle)
            .map(|(_, rect)| *rect)
            .collect()
    }

    /// Bounding rectangles and clip rects of all visible texts in the last frame.
    pub fn last_frame_clipped_texts(&self) -> &[(String, egui::Rect, egui::Rect)] {
        &self.core.last_frame_clipped_texts
    }

    /// Laid-out row text, bounding rect, clip rect, and `galley.elided` flag of all visible texts
    /// in the last frame.
    pub fn last_frame_rendered_texts(&self) -> &[(String, egui::Rect, egui::Rect, bool)] {
        &self.core.last_frame_rendered_texts
    }

    /// Viewport clip rects of all `ScrollArea`s rendered in the last frame.
    pub fn last_frame_scroll_clips(&self) -> &[egui::Rect] {
        &self.core.last_frame_scroll_clips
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

    /// Block until all submitted GPU work on this shell's device has completed.
    pub fn wait_gpu(&self) {
        let _ = self.core.gpu.device.poll(wgpu::PollType::wait_indefinitely());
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

    /// `true` while the History, Versions, Libraries, Library Browser or Search panel is still
    /// loading off the UI thread, so the panel does not show its content yet.
    pub fn is_panel_fetch_pending(&mut self) -> bool {
        use crate::panels::{history, history_versions, library, library_filter};
        let workspace = &mut self.shell.workspace;
        workspace
            .panel_mut::<history::HistoryPanel>(history::PANEL_ID)
            .is_some_and(|p| p.is_pending_fetch())
            || workspace
                .panel_mut::<history_versions::VersionsPanel>(history_versions::PANEL_ID)
                .is_some_and(|p| p.is_pending_fetch())
            || workspace
                .panel_mut::<library::LibrariesPanel>(library::PANEL_ID)
                .is_some_and(|p| p.is_pending_fetch())
            || workspace
                .panel::<library_filter::LibraryFilterPanel>(library_filter::PANEL_ID)
                .is_some_and(library_filter::LibraryFilterPanel::is_pending_fetch)
            || self.is_table_filter_pending()
    }

    /// `true` while the Search panel's table or filter is still being computed off the UI thread,
    /// so the panel still shows the previous rows (UIG-108).
    pub fn is_table_filter_pending(&self) -> bool {
        use crate::panels::search;
        self.shell
            .workspace
            .panel::<search::SearchPanel>(search::PANEL_ID)
            .is_some_and(search::SearchPanel::is_pending)
    }

    /// `true` while the scene or an overlay is still being built off the UI thread, so the
    /// canvas still shows the previous image (UIG-108).
    pub fn is_async_render_pending(&self) -> bool {
        self.shell.state.async_render_pending()
    }

    /// Time of the latest frame drawn (zero before the first).
    pub fn frame_time(&self) -> Duration {
        self.frame_time.unwrap_or_default()
    }

    /// Render initial frames until layout and canvas texture settle, then enter idle state.
    pub fn render_initial(&mut self) {
        // Carry on from the latest frame: egui runs its animations backwards if time does,
        // which can leave a window collapsed or placed for the wrong size.
        let tick = Duration::from_millis(16);
        let mut time = self.frame_time.map_or(Duration::ZERO, |t| t + tick);
        for _ in 0..4 {
            self.redraw.mark_change();
            self.draw_frame(Vec::new(), time);
            time += tick;
        }
        // Wait for any initial async panel fetch (e.g. HistoryPanel) so screenshots taken
        // immediately after `render_initial()` are deterministic even on slow runners.
        let deadline = Instant::now() + Duration::from_secs(2);
        while self.is_panel_fetch_pending() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
            self.redraw.mark_change();
            self.draw_frame(Vec::new(), time);
            time += tick;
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
        let state_changed = self.shell.state.poll_changes();
        let docs_changed = self.shell.poll_documents();
        if state_changed || docs_changed {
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

    /// Queue a raw egui input event before the next frame, stamping canvas pointer/wheel
    /// events with the current snapshot and view at arrival time (UIG-140).
    pub fn queue_input(&mut self, event: egui::Event) {
        self.shell.latency.on_input();
        self.redraw.mark_input();
        self.shell.state.input.stamp_event(
            &event,
            self.shell.state.snapshot.clone(),
            self.shell.state.editor.view.clone(),
            self.shell.regions.canvas,
            None,
        );
        self.pending_events.push(event);
    }

    #[cfg(feature = "testkit")]
    pub(crate) fn take_accesskit_update(&mut self) -> Option<egui::accesskit::TreeUpdate> {
        self.core.last_accesskit_update.take()
    }

    /// Render a single frame (useful for frame-by-frame viewport command assertions in tests).
    pub fn render_frame(&mut self, time: std::time::Duration) {
        self.redraw.mark_change();
        self.draw_frame(Vec::new(), time);
    }

    /// Seed `ViewportInfo::outer_rect` for a headless child viewport on subsequent frames.
    pub fn set_child_viewport_outer_rect(
        &mut self,
        vp_id: egui::ViewportId,
        outer_rect: Option<egui::Rect>,
    ) {
        HEADLESS_VIEWPORT_OUTER_RECTS.with(|cell| {
            let mut map = cell.borrow_mut();
            match outer_rect {
                Some(rect) => {
                    map.insert(vp_id, rect);
                }
                None => {
                    map.remove(&vp_id);
                }
            }
        });
    }

    /// Queue egui input events for a headless child viewport on the next frame.
    pub fn queue_child_viewport_inputs(
        &mut self,
        vp_id: egui::ViewportId,
        events: Vec<egui::Event>,
    ) {
        HEADLESS_VIEWPORT_EVENTS.with(|cell| {
            cell.borrow_mut().entry(vp_id).or_default().extend(events);
        });
        self.redraw.mark_input();
    }

    /// Request closing a headless child viewport on the next frame (`ViewportEvent::Close`).
    pub fn request_child_viewport_close(&mut self, vp_id: egui::ViewportId) {
        HEADLESS_VIEWPORT_CLOSE.with(|cell| {
            cell.borrow_mut().insert(vp_id);
        });
        self.redraw.mark_change();
    }

    /// Most recent frame's per-section UI-thread timings.
    pub fn last_frame_timings(&self) -> crate::latency::FrameTimings {
        self.core.last_frame_timings
    }

    /// Element-wise maximum of per-section UI-thread timings since startup or last reset.
    pub fn max_frame_timings(&self) -> crate::latency::FrameTimings {
        self.core.max_frame_timings
    }

    /// Reset the accumulated maximum per-section UI-thread timings.
    pub fn reset_max_frame_timings(&mut self) {
        self.core.max_frame_timings = crate::latency::FrameTimings::default();
    }

    fn draw_frame(&mut self, events: Vec<egui::Event>, time: Duration) {
        self.frame_time = Some(time);
        let mut all_events = std::mem::take(&mut self.pending_events);
        all_events.extend(events);
        let ppp = self.scale_factor;
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(self.size[0] as f32 / ppp, self.size[1] as f32 / ppp),
            )),
            time: Some(time.as_secs_f64()),
            events: all_events,
            ..Default::default()
        };
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(ppp);
        let t_poll = Instant::now();
        let mut state_changed = self.shell.state.poll_changes();
        if self.shell.poll_documents() {
            state_changed = true;
        }
        let poll_ns = t_poll.elapsed().as_nanos() as u64;
        let (out, egui_next_repaint) =
            self.core
                .run(&mut self.shell, raw, &self.view, self.size);
        self.core.last_frame_timings.poll_ns = poll_ns;
        self.core.last_frame_timings.phases.snapshot_access_ns = self
            .core
            .last_frame_timings
            .phases
            .snapshot_access_ns
            .saturating_add(poll_ns);
        self.core.last_frame_timings.total_ns =
            self.core.last_frame_timings.total_ns.saturating_add(poll_ns);
        self.core.max_frame_timings.poll_ns = self.core.max_frame_timings.poll_ns.max(poll_ns);
        self.core.max_frame_timings.phases.snapshot_access_ns = self
            .core
            .max_frame_timings
            .phases
            .snapshot_access_ns
            .max(self.core.last_frame_timings.phases.snapshot_access_ns);
        self.core.max_frame_timings.total_ns = self
            .core
            .max_frame_timings
            .total_ns
            .max(self.core.last_frame_timings.total_ns);
        self.shell
            .latency
            .record_frame_timings(self.core.last_frame_timings);
        for cmd in &out.commands {
            if let egui::OutputCommand::CopyText(text) = cmd {
                self.last_copied_text = Some(text.clone());
            }
        }
        self.shell.state.input.clear();
        self.shell.latency.on_presented();
        self.redraw
            .record_presented(self.core.canvas_dirty, egui_next_repaint, state_changed);
    }

    pub fn last_copied_text(&self) -> Option<&str> {
        self.last_copied_text.as_deref()
    }

    pub fn screenshot_rgba(&self) -> Vec<u8> {
        ticad_render::gpu::read_texture(&self.core.gpu, &self.tex, self.size[0], self.size[1]).rgba
    }

    pub fn screenshot_png(&self) -> Vec<u8> {
        ticad_render::gpu::read_texture(&self.core.gpu, &self.tex, self.size[0], self.size[1])
            .to_png()
    }
}

impl Drop for HeadlessShell {
    fn drop(&mut self) {
        self.shell.save_session_now();
        let _ = self.shell.state.handle.close_clean();
        if let (Some(state_dir), Some(p)) = (
            &self.shell.state.recovery_state_dir,
            &self.shell.state.board_path,
        ) {
            crate::recovery::clear_open_board(Some(state_dir.as_path()), p);
        }
        HEADLESS_VIEWPORT_OUTER_RECTS.with(|cell| cell.borrow_mut().clear());
        HEADLESS_VIEWPORT_EVENTS.with(|cell| cell.borrow_mut().clear());
        HEADLESS_VIEWPORT_CLOSE.with(|cell| cell.borrow_mut().clear());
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    fn temp_test_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "ticad-app-test-{name}-{}-{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn minimal_pcb() -> &'static str {
        "(kicad_pcb (version 20241229) (generator \"ticad\")\n  (general (thickness 1.6))\n  (layers\n    (0 \"F.Cu\" signal)\n    (31 \"B.Cu\" signal)\n    (44 \"Edge.Cuts\" user)\n  )\n  (net 0 \"\")\n  (net 1 \"GND\")\n)\n"
    }

    #[test]
    fn app_with_live_async_open_installs_watch_and_recovery_after_open() {
        let dir = temp_test_dir("watch-and-recovery");
        let state_dir = dir.join("state");
        std::fs::create_dir_all(&state_dir).unwrap();
        let board_path = dir.join("board.kicad_pcb");
        std::fs::write(&board_path, minimal_pcb()).unwrap();

        // Create an unclosed recovery journal for the board.
        {
            let mut engine = ticad_dsl::front_end_engine();
            engine.open(&board_path).unwrap();
            let r = engine.invoke(
                "via.place",
                ticad_engine::command::Params::new()
                    .text("at", "10,10")
                    .text("net", "GND"),
            );
            assert!(!r.is_error, "via.place failed: {}", r.text);
            engine.flush_journal();
            std::mem::forget(engine);
        }

        let live = Live {
            watch: true,
            state_dir: Some(state_dir),
            ..Default::default()
        };
        let mut app = App::with_live(Some(board_path.clone()), live);
        assert!(
            app.shell.state.pending_open.is_some(),
            "App::with_live should queue open asynchronously"
        );

        let deadline = Instant::now() + Duration::from_secs(5);
        while app.shell.state.pending_open.is_some() && Instant::now() < deadline {
            app.shell.state.poll_changes();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            app.shell.state.pending_open.is_none(),
            "pending_open did not finish in time"
        );
        assert_eq!(
            app.shell.state.board_path.as_deref(),
            Some(board_path.as_path())
        );
        assert!(
            app.shell
                .state
                .remote
                .iter()
                .any(|r| matches!(r, crate::live::Remote::Watch { .. })),
            "Remote::Watch should be installed when live.watch is true"
        );
        assert!(
            app.shell
                .state
                .messages
                .messages()
                .iter()
                .any(|m| m.key.as_deref() == Some(crate::recovery::KEY_RECOVERY_RESTORED)),
            "recovery message should be posted after async open completes"
        );

        let _ = app.shell.state.handle.close_clean();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn footprint_update_menu_opens_dialog_without_applying() {
        let mut app = App::new(None);
        app.shell.state.send_command("footprint.update", Params::new());
        assert!(app.shell.state.open_update_footprints_requested);
    }

    #[test]
    fn footprint_update_matching_menu_opens_dialog_without_applying() {
        let mut app = App::new(None);
        app.shell.state.send_command("footprint.update_matching", Params::new());
        assert!(app.shell.state.open_global_footprints_requested);
    }

    #[test]
    fn route_cleanup_menu_opens_dialog_without_applying() {
        let mut app = App::new(None);
        assert!(!app.shell.state.open_cleanup_requested);
        app.shell.state.send_command("route.cleanup", Params::new());
        assert!(
            app.shell.state.open_cleanup_requested,
            "GUI route.cleanup without params must request opening the cleanup dialog"
        );
    }
}
