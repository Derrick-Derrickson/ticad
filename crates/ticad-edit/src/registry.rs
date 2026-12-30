//! The command registry. A `CommandSpec` is plain data that tl, MCP, menus, the palette and
//! plugins read; the handler is separate and gets the engine and typed parameters.

use crate::appearance::AppearanceHandle;
use crate::bug_report::BugReportHandle;
use crate::canvas_theme_edit::ThemeStoreHandle;
use crate::commands::find_text::FindStateHandle;
use crate::commands::recent::RecentHandle;
use crate::console_echo::{ConsoleEchoHandle, ConsoleEchoRecord};
use crate::documents::DocumentsHandle;
use crate::highlight::HighlightHandle;
use crate::kbd_cursor::{CursorClickHandle, CursorMoveHandle};
use crate::keymap::KeymapHandle;
use crate::keymap_preset::KeymapPresetStoreHandle;
use crate::language::LanguageHandle;
use crate::layer_cmds::LayerChangeHandle;
use crate::macro_rec::MacroHandle;
use crate::online_drc::OnlineDrcHandle;
use crate::origin::RelativeOriginHandle;
use crate::usage::{opted_in, UsageHandle};
use crate::params::{bind, ParamSpec};
use crate::prefs::PrefsHandle;
use crate::prefs_profiles::ProfileStoreHandle;
use crate::query::QueryFilterHandle;
use crate::query_store::QueryStoreHandle;
use crate::net_colours::NetColoursHandle;
use crate::net_rows::NetReportHandle;
use crate::violation_view::ViolationNavHandle;
use crate::next_unrouted::NextUnroutedHandle;
use crate::ratsnest_view::RatsnestViewHandle;
use crate::select_connected::SelectConnectedHandle;
use crate::select_filter::SelectFilterHandle;
use crate::select_slots::SelectionSlotsHandle;
use crate::selection::SelectionHandle;
use crate::theme::ThemeHandle;
use crate::tools::place::PlaceAttachHandle;
use crate::tools::steps::ToolBackHandle;
use crate::tour::TourHandle;
use crate::units::UnitsHandle;
use crate::view_zoom::ViewHandle;
use crate::vis_presets::VisPresetsHandle;
use crate::workspace::WorkspaceHandle;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use ticad_engine::command::{Dispatch, Params};
use ticad_engine::{Engine, Reply};

pub type Handler = Box<dyn Fn(&mut Engine, &Params) -> Reply + Send + Sync>;
/// Enabled-state check: `Err(reason)` when the command cannot run now.
pub type Enabled = Box<dyn Fn(&Engine) -> Result<(), String> + Send + Sync>;

#[derive(Clone, Debug, Default)]
pub struct CommandSpec {
    /// Stable ID, `<group>.<action>`.
    pub id: String,
    pub title: String,
    pub description: String,
    pub keywords: Vec<String>,
    /// Menu path, for example `Edit/Align`.
    pub menu: Option<String>,
    /// Toolbar group, for example `file`; commands with one appear on the default toolbar.
    pub toolbar: Option<String>,
    pub icon: Option<String>,
    /// Default key bindings, for example `Ctrl+Z`.
    pub bindings: Vec<String>,
    pub params: Vec<ParamSpec>,
    pub aliases: Vec<String>,
    /// tl short form, for example `mv`.
    pub tl_short: Option<String>,
    /// MCP tool name.
    pub mcp_name: Option<String>,
    pub example: Option<String>,
    /// Declared read-only: the command makes no commit and never changes the board.
    pub read_only: bool,
    /// Declared review: every commit it makes is of the review kind (`Session::apply_review`),
    /// so it stays enabled on a read-only board.
    pub review: bool,
    /// A long operation: the job system runs it off the calling thread with progress and cancel.
    pub long: bool,
    /// Declared to act on the current selection (or enter a pick phase when empty, UIG-057).
    pub acts_on_selection: bool,
    /// Where the command applies in context menus; `None` means never listed there.
    pub context: Option<crate::context::ContextSpec>,
    /// Help page relative to the documentation root; `None` derives it from the ID (`help`).
    pub help_page: Option<String>,
}

impl CommandSpec {
    pub fn new(id: &str, title: &str) -> CommandSpec {
        CommandSpec { id: id.into(), title: title.into(), ..Default::default() }
    }
}

struct Entry {
    spec: CommandSpec,
    palette: crate::palette::PaletteEntry,
    handler: Handler,
    enabled: Option<Enabled>,
}

/// Commands not declared read-only that leave the board alone: they answer queries, write files
/// or editor state, or (`edit.repeat`, `macro.play`, `script.run`) run edits that are refused one by one.
/// They stay enabled on a read-only board. `board.new` and `import.board` are not here.
const NOT_EDITS: &[&str] = &[
    "block.save", "board.open", "footprint.open", "project.open_file", "board.save", "board.save_template", "check.clear_markers", "check.drc",
    "check.integrity", "checkpoint.diff", "checkpoint.save", "edit.copy", "edit.copy_data", "edit.repeat",
    "fab.export", "fab.preset_save", "group.enter", "group.leave", "history.depth",
    "history.list", "job.run", "macro.play", "panel.add_instance", "panel.array", "panel.new", "project.open_recent", "route.arc_radius", "route.auto_layers", "route.options",
    "rules.export", "script.run", "tool.back", "zone.list",
];

/// `Err` with the reason when the command does not apply to the open document, or the board is
/// read-only and the command would edit it. For a read-only board this only reports: the
/// session's commit layer is what refuses the edit.
pub(crate) fn read_only_block(spec: &CommandSpec, engine: &Engine) -> Result<(), String> {
    crate::document_kind::block(&spec.id, engine)?;
    let Some(s) = engine.session.as_ref().filter(|s| s.read_only()) else { return Ok(()) };
    let allowed = match spec.id.as_str() {
        "edit.undo" => s.undo_allowed(),
        "edit.redo" => s.redo_allowed(),
        id => spec.read_only || spec.review || NOT_EDITS.contains(&id),
    };
    if allowed { Ok(()) } else { Err(ticad_core::READ_ONLY_REASON.into()) }
}

static NEXT_REGISTRY_GEN: AtomicU64 = AtomicU64::new(1);

fn next_registry_gen() -> u64 {
    NEXT_REGISTRY_GEN.fetch_add(1, Ordering::Relaxed)
}

/// Shared, thread-safe snapshot of registered command specs and aliases.
#[derive(Clone, Debug, Default)]
pub struct CommandCatalog {
    specs: BTreeMap<String, CommandSpec>,
    aliases: BTreeMap<String, String>,
}

/// Handle to the registry's command catalog, safe to capture in command handlers.
#[derive(Clone, Debug, Default)]
pub struct CommandCatalogHandle(Arc<Mutex<CommandCatalog>>);

impl CommandCatalogHandle {
    pub fn contains(&self, id_or_alias: &str) -> bool {
        let cat = self.0.lock().unwrap();
        cat.specs.contains_key(id_or_alias) || cat.aliases.contains_key(id_or_alias)
    }

    pub fn get(&self, id_or_alias: &str) -> Option<CommandSpec> {
        let cat = self.0.lock().unwrap();
        cat.specs
            .get(id_or_alias)
            .or_else(|| cat.aliases.get(id_or_alias).and_then(|c| cat.specs.get(c)))
            .cloned()
    }

    pub fn specs(&self) -> Vec<CommandSpec> {
        let cat = self.0.lock().unwrap();
        cat.specs.values().cloned().collect()
    }

    fn insert(&self, spec: &CommandSpec) {
        let mut cat = self.0.lock().unwrap();
        for a in &spec.aliases {
            cat.aliases.insert(a.clone(), spec.id.clone());
        }
        cat.specs.insert(spec.id.clone(), spec.clone());
    }
}

pub struct Registry {
    entries: BTreeMap<String, Entry>,
    aliases: BTreeMap<String, String>,
    catalog: CommandCatalogHandle,
    units: UnitsHandle,
    repeat: crate::repeat::RepeatState,
    appearance: AppearanceHandle,
    theme_store: ThemeStoreHandle,
    keymap: KeymapHandle,
    keymap_presets: KeymapPresetStoreHandle,
    prefs: PrefsHandle,
    profiles: ProfileStoreHandle,
    theme: ThemeHandle,
    language: LanguageHandle,
    vis_presets: VisPresetsHandle,
    workspace: WorkspaceHandle,
    tour: TourHandle,
    documents: DocumentsHandle,
    generation: u64,
    view: ViewHandle,
    selection: SelectionHandle,
    select_connected: SelectConnectedHandle,
    select_filter: SelectFilterHandle,
    select_slots: SelectionSlotsHandle,
    query_filter: QueryFilterHandle,
    query_store: QueryStoreHandle,
    user_libraries: ticad_lib::UserLibraries,
    online_drc: OnlineDrcHandle,
    tool_back: ToolBackHandle,
    place_attach: PlaceAttachHandle,
    cursor_click: CursorClickHandle,
    cursor_move: CursorMoveHandle,
    layer_change: LayerChangeHandle,
    macro_rec: MacroHandle,
    relative_origin: RelativeOriginHandle,
    find_state: FindStateHandle,
    ratsnest: RatsnestViewHandle,
    net_colours: NetColoursHandle,
    highlight: HighlightHandle,
    net_report: NetReportHandle,
    violation_nav: ViolationNavHandle,
    next_unrouted: NextUnroutedHandle,
    analysis: crate::commands::analysis::AnalysisHandle,
    generators: crate::commands::lib_gen::GeneratorsHandle,
    console_echo: ConsoleEchoHandle,
    usage: UsageHandle,
    bug_report: BugReportHandle,
    help: crate::help::HelpHandle,
    recent: RecentHandle,
}

impl Default for Registry {
    fn default() -> Self {
        let prefs = PrefsHandle::default();
        let select_filter = SelectFilterHandle::with_prefs(prefs.clone());
        let appearance = AppearanceHandle::default();
        let query_filter = QueryFilterHandle::with_appearance(appearance.clone());
        Self {
            entries: BTreeMap::new(),
            aliases: BTreeMap::new(),
            catalog: CommandCatalogHandle::default(),
            units: UnitsHandle::default(),
            repeat: crate::repeat::RepeatState::default(),
            appearance,
            theme_store: ThemeStoreHandle::default(),
            keymap: KeymapHandle::default(),
            keymap_presets: KeymapPresetStoreHandle::default(),
            prefs,
            profiles: ProfileStoreHandle::default(),
            theme: ThemeHandle::default(),
            language: LanguageHandle::default(),
            vis_presets: VisPresetsHandle::default(),
            workspace: WorkspaceHandle::default(),
            tour: TourHandle::default(),
            documents: DocumentsHandle::default(),
            generation: next_registry_gen(),
            view: ViewHandle::default(),
            selection: SelectionHandle::default(),
            select_connected: SelectConnectedHandle::default(),
            select_filter,
            select_slots: SelectionSlotsHandle::default(),
            query_filter,
            query_store: QueryStoreHandle::default(),
            user_libraries: ticad_lib::UserLibraries::new(),
            online_drc: OnlineDrcHandle::default(),
            tool_back: ToolBackHandle::default(),
            place_attach: PlaceAttachHandle::default(),
            cursor_click: CursorClickHandle::default(),
            cursor_move: CursorMoveHandle::default(),
            layer_change: LayerChangeHandle::default(),
            macro_rec: MacroHandle::default(),
            relative_origin: RelativeOriginHandle::default(),
            find_state: FindStateHandle::default(),
            ratsnest: RatsnestViewHandle::default(),
            net_colours: NetColoursHandle::default(),
            highlight: HighlightHandle::default(),
            net_report: NetReportHandle::default(),
            violation_nav: ViolationNavHandle::default(),
            next_unrouted: NextUnroutedHandle::default(),
            analysis: Default::default(),
            generators: Default::default(),
            console_echo: ConsoleEchoHandle::default(),
            usage: UsageHandle::default(),
            bug_report: BugReportHandle::default(),
            help: crate::help::HelpHandle::default(),
            recent: RecentHandle::default(),
        }
    }
}

fn valid_id(id: &str) -> bool {
    let ok = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    matches!(id.split_once('.'), Some((g, a)) if ok(g) && ok(a))
}

fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i];
        for j in 1..=b.len() {
            cur.push((prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + usize::from(a[i - 1] != b[j - 1])));
        }
        prev = cur;
    }
    prev[b.len()]
}

impl Registry {
    pub fn new() -> Registry {
        Registry::default()
    }

    /// The command catalog; clone the handle into handlers that inspect registered commands.
    pub fn catalog(&self) -> CommandCatalogHandle {
        self.catalog.clone()
    }

    /// The desktop opener of the help commands; a front end sets it.
    pub fn help(&self) -> crate::help::HelpHandle {
        self.help.clone()
    }

    /// The display unit state; clone the handle into handlers that write lengths.
    pub fn units(&self) -> UnitsHandle {
        self.units.clone()
    }

    /// The per-view appearance state; clone the handle into handlers that update view settings.
    pub fn appearance(&self) -> AppearanceHandle {
        self.appearance.clone()
    }

    /// The user colour theme store; clone the handle into handlers that manage or resolve themes.
    pub fn theme_store(&self) -> ThemeStoreHandle {
        self.theme_store.clone()
    }

    /// The keymap state; clone the handle into handlers that bind or unbind keys.
    pub fn keymap(&self) -> KeymapHandle {
        self.keymap.clone()
    }

    /// The keymap preset store; clone or configure to override the presets directory.
    pub fn keymap_presets(&self) -> KeymapPresetStoreHandle {
        self.keymap_presets.clone()
    }

    /// The preferences store; clone the handle into handlers that read or modify preferences.
    pub fn prefs(&self) -> PrefsHandle {
        self.prefs.clone()
    }

    /// The named preference profiles store; clone the handle into handlers that manage or switch profiles.
    pub fn profiles(&self) -> ProfileStoreHandle {
        self.profiles.clone()
    }

    /// Replace the preferences handle (call before registering `prefs.*` commands, or use
    /// `self.prefs().attach(path)` to bind an existing handle to a file).
    pub fn set_prefs(&mut self, prefs: PrefsHandle) {
        self.select_filter.attach_prefs(prefs.clone());
        self.prefs = prefs;
    }

    /// The bug-report commands' handle: the front end reports its adapter, UI scale and clipboard.
    pub fn bug_report(&self) -> BugReportHandle {
        self.bug_report.clone()
    }

    /// Keep the front end's bug-report handle across a rebuilt registry. Call before registering.
    pub(crate) fn set_bug_report(&mut self, bug_report: BugReportHandle) {
        self.bug_report = bug_report;
    }

    /// The application theme preference; clone the handle into handlers that change the UI theme.
    pub fn theme(&self) -> ThemeHandle {
        self.theme.clone()
    }

    /// The application UI language preference; clone the handle into handlers that switch language.
    pub fn language(&self) -> LanguageHandle {
        self.language.clone()
    }

    /// The layer visibility presets store; clone the handle into handlers that apply or save presets.
    pub fn vis_presets(&self) -> VisPresetsHandle {
        self.vis_presets.clone()
    }

    /// The workspace handle; clone into handlers that show panels or reset the layout.
    pub fn workspace(&self) -> WorkspaceHandle {
        self.workspace.clone()
    }

    /// The first-run tour; clone into `help.*` handlers and the tour overlay.
    pub fn tour(&self) -> TourHandle {
        self.tour.clone()
    }

    /// The document manager handle; clone into handlers that close or switch open boards.
    pub fn documents(&self) -> DocumentsHandle {
        self.documents.clone()
    }

    /// Monotonic counter incremented whenever a command is registered.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The active canvas view handle; clone the handle into handlers that pan, zoom, or flip the view.
    pub fn view(&self) -> ViewHandle {
        self.view.clone()
    }

    /// The active text-find session handle; clone the handle into `find.*` command handlers.
    pub fn find_state(&self) -> FindStateHandle {
        self.find_state.clone()
    }

    /// The active selection handle; clone the handle into handlers that read or update selection.
    pub fn selection(&self) -> SelectionHandle {
        self.selection.clone()
    }

    /// The active query filter handle; clone into handlers that read or update the query filter.
    pub fn query_filter(&self) -> QueryFilterHandle {
        self.query_filter.clone()
    }

    /// The query history and saved queries store handle.
    pub fn query_store(&self) -> QueryStoreHandle {
        self.query_store.clone()
    }

    /// The user's favourite libraries and recently used footprints; clones share one store.
    pub fn user_libraries(&self) -> ticad_lib::UserLibraries {
        self.user_libraries.clone()
    }

    /// The selection memory slots handle; clone the handle into handlers that store or recall slots.
    pub fn select_slots(&self) -> SelectionSlotsHandle {
        self.select_slots.clone()
    }

    /// The progressive connected-copper selection state handle.
    pub fn select_connected(&self) -> SelectConnectedHandle {
        self.select_connected.clone()
    }

    /// The persistent selection filter handle; clone into pickers, tools, and select commands.
    pub fn select_filter(&self) -> SelectFilterHandle {
        self.select_filter.clone()
    }

    /// The per-session online DRC mode handle; clone into handlers or UI status readers.
    pub fn online_drc(&self) -> OnlineDrcHandle {
        self.online_drc.clone()
    }

    /// The per-view ratsnest display settings handle (visibility, line mode, thickness, net/class filters).
    pub fn ratsnest(&self) -> RatsnestViewHandle {
        self.ratsnest.clone()
    }

    /// The design-level net and net class colour assignments handle.
    pub fn net_colours(&self) -> NetColoursHandle {
        self.net_colours.clone()
    }

    /// The per-view net and item highlight state handle.
    pub fn highlight(&self) -> HighlightHandle {
        self.highlight.clone()
    }

    /// The net report handle; shares the visible Nets panel table with `net.report`.
    pub fn net_report(&self) -> NetReportHandle {
        self.net_report.clone()
    }

    /// The violation navigation handle; shares the visible Violations panel order with `drc.next` and `drc.prev`.
    pub fn violation_nav(&self) -> ViolationNavHandle {
        self.violation_nav.clone()
    }

    /// The tool step-back handle; clone into `tool.back` or attach an active tool stack.
    pub fn tool_back(&self) -> ToolBackHandle {
        self.tool_back.clone()
    }

    /// The place-attach handle; receives `place.pick` and `place.find` cursor attachment requests.
    pub fn place_attach(&self) -> PlaceAttachHandle {
        self.place_attach.clone()
    }

    /// The keyboard cursor click handle; clone into UI or tests to receive `cursor.click` / `cursor.double_click`.
    pub fn cursor_click(&self) -> CursorClickHandle {
        self.cursor_click.clone()
    }

    /// The keyboard cursor movement handle; clone into UI or tests to sync `EditorState` and notify the active tool.
    pub fn cursor_move(&self) -> CursorMoveHandle {
        self.cursor_move.clone()
    }

    /// The active-layer change callback handle; notified when `layer.*` commands change the layer.
    pub fn layer_change(&self) -> LayerChangeHandle {
        self.layer_change.clone()
    }

    /// The macro recorder handle; clone into `EditorState::attach_macro` or `macro.*` commands.
    pub fn macro_rec(&self) -> MacroHandle {
        self.macro_rec.clone()
    }

    /// The relative (local) coordinate origin handle; clone into `origin.relative_set` or UI readouts.
    pub fn relative_origin(&self) -> RelativeOriginHandle {
        self.relative_origin.clone()
    }

    /// The command echo log handle; clone into the Console panel to observe every invoked command.
    pub fn console_echo(&self) -> ConsoleEchoHandle {
        self.console_echo.clone()
    }

    /// The unrouted-connection navigation handle; tracks cursor and highlighted endpoints.
    pub fn next_unrouted(&self) -> NextUnroutedHandle {
        self.next_unrouted.clone()
    }

    /// The screening analyses and their latest results.
    pub fn analysis(&self) -> crate::commands::analysis::AnalysisHandle {
        self.analysis.clone()
    }

    /// The usage-data recorder (REQ_UI_275).
    pub fn usage(&self) -> UsageHandle {
        self.usage.clone()
    }

    /// The footprint generators `lib.generate` runs; plug-ins register theirs here.
    pub fn generators(&self) -> crate::commands::lib_gen::GeneratorsHandle {
        self.generators.clone()
    }

    /// The recent-projects list; clone into the `project.*` command handlers.
    pub fn recent(&self) -> RecentHandle {
        self.recent.clone()
    }

    pub(crate) fn set_macro_rec(&mut self, handle: MacroHandle) {
        self.macro_rec = handle;
    }

    /// Keep the tour of an earlier registry; call before the `help.*` commands are registered.
    pub(crate) fn set_tour(&mut self, handle: TourHandle) {
        self.tour = handle;
    }
    /// Register a command. Fails on a malformed ID or when the ID or an alias is already taken.
    pub fn register(&mut self, spec: CommandSpec, handler: Handler) -> Result<(), String> {
        self.register_with(spec, handler, None)
    }

    pub fn register_with(&mut self, spec: CommandSpec, handler: Handler, enabled: Option<Enabled>) -> Result<(), String> {
        if !valid_id(&spec.id) {
            return Err(format!("command id '{}' is not of the form <group>.<action>", spec.id));
        }
        for name in std::iter::once(&spec.id).chain(&spec.aliases) {
            if self.entries.contains_key(name) || self.aliases.contains_key(name) {
                return Err(format!("duplicate command id or alias '{name}'"));
            }
        }
        for a in &spec.aliases {
            self.aliases.insert(a.clone(), spec.id.clone());
        }
        let palette = crate::palette::PaletteEntry::new(&spec);
        self.catalog.insert(&spec);
        self.entries.insert(spec.id.clone(), Entry { spec, palette, handler, enabled });
        self.generation = next_registry_gen();
        Ok(())
    }

    /// Update the `CommandSpec` of an already-registered command, refreshing its palette entry and
    /// catalog snapshot.
    pub(crate) fn update_spec(&mut self, id: &str, f: impl FnOnce(&mut CommandSpec)) {
        if let Some(entry) = self.entries.get_mut(id) {
            f(&mut entry.spec);
            entry.palette = crate::palette::PaletteEntry::new(&entry.spec);
            self.catalog.insert(&entry.spec);
            self.generation = next_registry_gen();
        }
    }

    /// Set or replace the enabled-check predicate of an already-registered command.
    pub(crate) fn set_enabled(&mut self, id: &str, enabled: Enabled) {
        if let Some(entry) = self.entries.get_mut(id) {
            entry.enabled = Some(enabled);
            self.generation = next_registry_gen();
        }
    }

    /// Whether an already-registered command has an explicit enabled-check predicate.
    pub(crate) fn has_enabled(&self, id: &str) -> bool {
        self.entries.get(id).is_some_and(|e| e.enabled.is_some())
    }

    fn resolve(&self, id: &str) -> Option<&Entry> {
        self.entries.get(id).or_else(|| self.aliases.get(id).and_then(|c| self.entries.get(c)))
    }

    /// The spec of a command by ID or alias.
    pub fn get(&self, id: &str) -> Option<&CommandSpec> {
        self.resolve(id).map(|e| &e.spec)
    }

    /// All specs sorted by ID.
    pub fn iter(&self) -> impl Iterator<Item = &CommandSpec> {
        self.entries.values().map(|e| &e.spec)
    }

    pub(crate) fn palette_entries(&self) -> impl Iterator<Item = (&CommandSpec, &crate::palette::PaletteEntry, Option<&Enabled>)> {
        self.entries.values().map(|e| (&e.spec, &e.palette, e.enabled.as_ref()))
    }

    /// The most recent repeatable command invoked through this registry, if any.
    pub fn last_repeatable(&self) -> Option<crate::repeat::RecordedCommand> {
        self.repeat.last()
    }

    /// Ok when the command exists and can run now; otherwise the reason.
    pub fn enabled(&self, id: &str, engine: &Engine) -> Result<(), String> {
        let e = self.resolve(id).ok_or_else(|| self.unknown(id))?;
        if e.spec.id == "edit.repeat" && self.repeat.last().is_none() {
            return Err("nothing to repeat".into());
        }
        read_only_block(&e.spec, engine)?;
        e.enabled.as_ref().map_or(Ok(()), |f| f(engine))
    }

    /// Up to three IDs or aliases closest to `id`.
    pub fn near(&self, id: &str) -> Vec<String> {
        let mut c: Vec<(usize, &String)> = self
            .entries
            .keys()
            .chain(self.aliases.keys())
            .map(|k| (if k.contains(id) || id.contains(k.as_str()) { 1 } else { distance(k, id) }, k))
            .filter(|(d, _)| *d <= 3.max(id.len() / 3))
            .collect();
        c.sort();
        c.into_iter().take(3).map(|(_, k)| k.clone()).collect()
    }

    fn unknown(&self, id: &str) -> String {
        let n = self.near(id);
        if n.is_empty() { format!("unknown command '{id}'") } else { format!("unknown command '{id}'; did you mean {}?", n.join(", ")) }
    }

    /// Run a command by ID or alias: bind parameters, check enabled state, call the handler.
    pub fn invoke(&self, engine: &mut Engine, id: &str, params: Params) -> Reply {
        let Some(e) = self.resolve(id) else {
            let msg = self.unknown(id);
            self.console_echo.record(ConsoleEchoRecord {
                command_id: id.to_owned(),
                long_line: id.to_owned(),
                short_line: None,
                read_only: false,
                reply_text: msg.clone(),
                warning: None,
                is_error: true,
            });
            return Reply::error(msg);
        };
        // For crash records (REQ_UI_274): the ID only, and only of a command that exists.
        ticad_platform::crash::note_command(&e.spec.id);
        let bound = match bind(&e.spec.id, &e.spec.params, &params, &self.units.get()) {
            Ok(b) => b,
            Err(m) => {
                self.console_echo.record(ConsoleEchoRecord {
                    command_id: e.spec.id.clone(),
                    long_line: e.spec.id.clone(),
                    short_line: e.spec.tl_short.clone(),
                    read_only: e.spec.read_only,
                    reply_text: m.clone(),
                    warning: None,
                    is_error: true,
                });
                return Reply::error(m);
            }
        };
        if let Err(why) = read_only_block(&e.spec, engine).and_then(|()| e.enabled.as_ref().map_or(Ok(()), |f| f(engine))) {
            let msg = format!("{}: not available: {why}", e.spec.id);
            self.console_echo.record(ConsoleEchoRecord {
                command_id: e.spec.id.clone(),
                long_line: e.spec.id.clone(),
                short_line: e.spec.tl_short.clone(),
                read_only: e.spec.read_only,
                reply_text: msg.clone(),
                warning: None,
                is_error: true,
            });
            return Reply::error(msg);
        }
        if e.spec.id == "edit.repeat" {
            let Some(last) = self.repeat.last() else {
                let msg = "edit.repeat: not available: nothing to repeat";
                self.console_echo.record(ConsoleEchoRecord {
                    command_id: e.spec.id.clone(),
                    long_line: e.spec.id.clone(),
                    short_line: e.spec.tl_short.clone(),
                    read_only: e.spec.read_only,
                    reply_text: msg.to_owned(),
                    warning: None,
                    is_error: true,
                });
                return Reply::error(msg);
            };
            // The repeat is an invocation of its own, besides that of the command it runs.
            let origin = ticad_engine::invocation::current().unwrap_or_default();
            self.usage.count(&e.spec.id, origin, &self.prefs);
            return self.invoke(engine, &last.id, last.params);
        }
        let _invoke_guard = self.macro_rec.enter_invoke();
        // The command is one commit scope: its operations are one history entry titled with the
        // command, or none (rolled back) when it fails.
        // The entry is titled with the command's title and its canonical tl line, so two runs of
        // one command on different arguments are told apart in the history.
        let line = crate::tl::format_line(self, &e.spec.id, &bound).unwrap_or_else(|_| e.spec.id.clone());
        let short_line = crate::tl::format_line_short(self, &e.spec.id, &bound).ok().flatten();
        let title = format!("{}: {line}", e.spec.title);
        let mark = engine.session.as_mut().map(|s| s.begin_scope());
        let counting = opted_in(&self.prefs);
        // A handler that panics must not leave the scope open: the scope is rolled back and the
        // panic continues to the caller.
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (e.handler)(engine, &bound)));
        let reply = match run {
            Ok(reply) => reply,
            Err(panic) => {
                if let (Some(mark), Some(s)) = (mark, engine.session.as_mut()) {
                    s.abort_scope(mark);
                }
                std::panic::resume_unwind(panic);
            }
        };
        if let (Some(mark), Some(s)) = (mark, engine.session.as_mut()) {
            if reply.is_error {
                s.abort_scope(mark);
            } else {
                s.end_scope(&title);
            }
        }
        self.console_echo.record(ConsoleEchoRecord {
            command_id: e.spec.id.clone(),
            long_line: line.clone(),
            short_line,
            read_only: e.spec.read_only,
            reply_text: reply.text.clone(),
            warning: reply.warning.clone(),
            is_error: reply.is_error,
        });
        // Counted only when opted in both before and after, so neither the command that turns
        // the preference on nor the one that turns it off is counted.
        if counting {
            let origin = ticad_engine::invocation::current().unwrap_or_default();
            self.usage.count(&e.spec.id, origin, &self.prefs);
        }
        if !reply.is_error {
            if !e.spec.id.starts_with("macro.") {
                self.macro_rec.record_line(&line);
            }
            if matches!(
                e.spec.id.as_str(),
                "board.open"
                    | "board.new"
                    | "import.board"
                    | "samples.open"
                    | "project.open_file"
                    | "project.open_recent"
                    | "project.new"
            ) {
                self.repeat.clear();
                self.select_connected.clear();
                self.select_slots.clear();
                self.selection.clear();
                self.analysis.clear_results();
            } else if !e.spec.read_only && crate::repeat::is_repeatable(&e.spec.id) {
                self.repeat.record(&e.spec.id, &bound);
            }
        }
        reply
    }
}

impl Dispatch for Registry {
    fn dispatch(&self, engine: &mut Engine, id: &str, params: Params) -> Reply {
        self.invoke(engine, id, params)
    }
    fn batch_guard(&self) -> Box<dyn FnOnce(bool) + Send> {
        let saved_repeat = self.repeat.last();
        let saved_macro_len = self.macro_rec.line_count();
        let repeat = self.repeat.clone();
        let macro_rec = self.macro_rec.clone();
        Box::new(move |committed| {
            if !committed {
                repeat.restore(saved_repeat);
                macro_rec.truncate(saved_macro_len);
            }
        })
    }
    fn project_used(&self, path: &std::path::Path) {
        self.recent.record(path);
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_guard_rolls_back_repeat_and_macro_on_abort() {
        let mut reg = Registry::new();
        reg.register(CommandSpec::new("test.op", "Test op"), Box::new(|_, _| Reply::text("ok")))
            .unwrap();
        reg.register(
            CommandSpec::new("test.other", "Test other"),
            Box::new(|_, _| Reply::text("ok")),
        )
        .unwrap();

        let mut engine = Engine::new();
        // Record an initial repeatable command and a macro line before the batch.
        assert!(!reg.invoke(&mut engine, "test.op", Params::new()).is_error);
        reg.macro_rec().start().unwrap();
        reg.macro_rec().record_line("test.op");

        let guard = reg.batch_guard();
        assert!(!reg.invoke(&mut engine, "test.other", Params::new()).is_error);
        assert_eq!(reg.last_repeatable().unwrap().id, "test.other");
        assert_eq!(reg.macro_rec().lines(), vec!["test.op", "test.other"]);

        // Aborting restores both repeat-last and macro recording to pre-batch state.
        guard(false);
        assert_eq!(reg.last_repeatable().unwrap().id, "test.op");
        assert_eq!(reg.macro_rec().lines(), vec!["test.op"]);

        // Committing keeps the recorded entries.
        let guard = reg.batch_guard();
        assert!(!reg.invoke(&mut engine, "test.other", Params::new()).is_error);
        guard(true);
        assert_eq!(reg.last_repeatable().unwrap().id, "test.other");
        assert_eq!(reg.macro_rec().lines(), vec!["test.op", "test.other"]);
    }
}
