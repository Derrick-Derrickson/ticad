//! Menubar, main toolbar, toolbox, right-click/hotkey context menus, and command tooltips
//! (T2.032, REQ_UI_195, REQ_UI_268, ARCH_UI_002, ARCH_UI_003,
//! UIG-007..011, UIG-035, UIG-038, UIG-067, UIG-118..120).

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use ticad_edit::keymap::Context as KeyContext;
use ticad_edit::view::ViewportSize;
use ticad_edit::{
    ContextMenuItem, MenuModel, Node, Registry, ToolbarModel, Tooltip, context_menu, pick,
};
use ticad_engine::Engine;
use ticad_engine::command::Params;
use ticad_engine::handle::EngineHandle;
use ticad_model::item::ItemKind;
use ticad_model::{Board, Nm};

use crate::app::ShellState;
use crate::icons::{command_initials, IconCache, IconColorRole, IconSize};
use crate::tokens::Tokens;

/// The nine top-level menus in the UI design guide's exact order (UIG-008).
pub const GUIDE_MENUS: [&str; 9] = [
    "File", "Edit", "View", "Place", "Route", "Inspect", "Tools", "Settings", "Help",
];

/// Return the localised display label for a top-level guide menu name.
pub fn localized_menu_name(name: &str) -> String {
    match name {
        "File" => crate::tr!("menu-file", context: "Top-level File menu"),
        "Edit" => crate::tr!("menu-edit", context: "Top-level Edit menu"),
        "View" => crate::tr!("menu-view", context: "Top-level View menu"),
        "Place" => crate::tr!("menu-place", context: "Top-level Place menu"),
        "Route" => crate::tr!("menu-route", context: "Top-level Route menu"),
        "Inspect" => crate::tr!("menu-inspect", context: "Top-level Inspect menu"),
        "Tools" => crate::tr!("menu-tools", context: "Top-level Tools menu"),
        "Settings" => crate::tr!("menu-settings", context: "Top-level Settings menu"),
        "Help" => crate::tr!("menu-help", context: "Top-level Help menu"),
        other => other.to_string(),
    }
}

/// Toolbox stage groups in display order (UIG-011).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ToolStage {
    SelectInspect = 0,
    Place = 1,
    Route = 2,
    Draw = 3,
    Measure = 4,
}

/// One registered canvas tool shown in the vertical toolbox (UIG-011).
#[derive(Clone, Debug)]
pub struct ToolEntry {
    pub id: String,
    pub title: String,
    pub stage: ToolStage,
    pub binding: Option<String>,
    pub icon: Option<String>,
    pub command_id: Option<String>,
}

#[derive(Clone, Debug)]
struct CmdMeta {
    tooltip: Tooltip,
    icon: Option<String>,
}

#[derive(Clone, Debug, Default)]
struct ContextMenuState {
    open: bool,
    pos: egui::Pos2,
    items: Vec<ContextMenuItem>,
    rect: Option<egui::Rect>,
    just_opened: bool,
}

/// Normalise a `MenuModel` tree into the nine `GUIDE_MENUS` in order (UIG-008).
///
/// Stage 1 includes commands under non-guide top-level menus (for example `Setup/Grids`), and
/// plugins or future commands may register bare top-level commands without a guide prefix.
/// Folding non-guide top-level menus into `Settings` and bare commands into `Tools` preserves
/// UIG-008's exact nine-menu menubar invariant while ensuring every registered command remains
/// reachable in exactly one menu.
pub fn normalize_guide_menus(tree: &[Node]) -> Vec<Node> {
    let mut buckets: Vec<Vec<Node>> = vec![Vec::new(); GUIDE_MENUS.len()];
    let settings_idx = GUIDE_MENUS
        .iter()
        .position(|&m| m == "Settings")
        .expect("Settings in GUIDE_MENUS");
    let tools_idx = GUIDE_MENUS
        .iter()
        .position(|&m| m == "Tools")
        .expect("Tools in GUIDE_MENUS");

    for node in tree {
        match node {
            Node::Menu { name, children } => {
                if let Some(idx) = GUIDE_MENUS.iter().position(|&g| g == name) {
                    buckets[idx].extend(children.iter().cloned());
                } else {
                    buckets[settings_idx].push(Node::Menu {
                        name: name.clone(),
                        children: children.clone(),
                    });
                }
            }
            Node::Command(id) => {
                buckets[tools_idx].push(Node::Command(id.clone()));
            }
            Node::Separator => {}
        }
    }

    GUIDE_MENUS
        .iter()
        .zip(buckets)
        .map(|(&name, children)| Node::Menu {
            name: name.to_string(),
            children,
        })
        .collect()
}

/// Resolve the live key binding for `id`, preferring `Keymap` overrides over `spec.bindings`.
pub fn live_binding(registry: &Registry, id: &str) -> Option<String> {
    let km_handle = registry.keymap();
    let km = km_handle.lock();
    for ctx in [KeyContext::Canvas, KeyContext::Panel, KeyContext::TextField] {
        if let Some((_, seq, _)) = km
            .override_bindings()
            .find(|(c, _, cmd)| *c == ctx && *cmd == id)
        {
            return Some(seq.to_string());
        }
    }
    for ctx in [KeyContext::Canvas, KeyContext::Panel, KeyContext::TextField] {
        let seqs = km.bindings_for(ctx, id);
        if let Some(first) = seqs.first() {
            return Some(first.to_string());
        }
    }
    drop(km);
    registry.get(id).and_then(|s| s.bindings.first().cloned())
}

/// Build the stage-1 [`Tooltip`] for `id` with live keymap binding and localised title/description.
pub fn command_tooltip(registry: &Registry, engine: &Engine, id: &str) -> Option<Tooltip> {
    let mut tip = ticad_edit::tooltip(registry, engine, id)?;
    if let Some(spec) = registry.get(id) {
        tip.title = crate::i18n::command_title(spec);
        tip.description = crate::i18n::command_description(spec);
    }
    tip.binding = live_binding(registry, id);
    Some(tip)
}

/// Format a [`Tooltip`] into sentence-case display text (REQ_UI_268, UIG-038, UIG-067).
pub fn format_tooltip_text(tip: &Tooltip) -> String {
    let mut out = String::new();
    match &tip.binding {
        Some(key) if !key.is_empty() => {
            out.push_str(&format!("{} ({key})", tip.title));
        }
        _ => out.push_str(&tip.title),
    }
    if !tip.description.is_empty() {
        out.push('\n');
        out.push_str(&tip.description);
    }
    if let Some(reason) = &tip.disabled_reason {
        out.push('\n');
        out.push_str(&crate::tr!(
            "tooltip-disabled-reason",
            context: "Tooltip prefix for a disabled command",
            reason = reason.as_str()
        ));
    }
    out
}

/// What the enabled state and tooltip of a command depend on: they are cached until it changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MetaCacheKey {
    dispatcher_ptr: usize,
    reg_gen: u64,
    keymap_gen: u64,
    snap_ptr: usize,
    snap_rev: Option<u64>,
    selection_hash: u64,
    active_tool: Option<String>,
    can_step_back: bool,
    locale: String,
}

impl MetaCacheKey {
    /// The key of the current state of `state` with the registry `reg`.
    pub(crate) fn of(state: &ShellState, reg: &Registry) -> Self {
        Self {
            dispatcher_ptr: reg as *const Registry as usize,
            reg_gen: reg.generation(),
            keymap_gen: reg.keymap().lock().generation(),
            snap_ptr: state
                .snapshot
                .as_ref()
                .map_or(0, |s| Arc::as_ptr(s) as usize),
            snap_rev: state.snapshot.as_ref().map(|s| s.rev),
            selection_hash: selection_hash(state),
            active_tool: active_tool_id(state),
            can_step_back: state.editor.can_step_back() || reg.tool_back().has_handler(),
            locale: crate::i18n::locale(),
        }
    }
}

/// Menubar, main toolbar, toolbox, and context menu controller for [`crate::app::Shell`].
pub struct MenuChrome {
    menu_model: Option<MenuModel>,
    toolbar_model: Option<ToolbarModel>,
    menu_tree: Vec<Node>,
    toolbar_tree: Vec<Node>,
    /// Metadata of the commands shown since `last_meta_key` changed, filled as they are drawn.
    cmd_meta: HashMap<String, CmdMeta>,
    states_evaluated: u64,
    tools: Vec<ToolEntry>,
    context: ContextMenuState,
    last_tooltip: Option<Tooltip>,
    last_reg_key: Option<(usize, u64)>,
    last_meta_key: Option<MetaCacheKey>,
    last_toolbar_pref: Option<String>,
    last_menu_pref: Option<String>,
    icons: IconCache,
}

impl Default for MenuChrome {
    fn default() -> Self {
        Self::new()
    }
}

struct SettingsActions<'a> {
    menubar_visible: &'a mut bool,
    open_preferences: &'a mut bool,
    open_shortcuts: &'a mut bool,
    open_toolbars: &'a mut bool,
}

/// Shared list of all interactive canvas tool IDs used by both the toolbox and
/// `ShellState::activate_interactive_tool` (T2.605, UIG-011, UIG-055).
pub const INTERACTIVE_TOOL_IDS: &[&str] = &[
    "select",
    "select.lasso",
    "move",
    "wire_bond",
    "route",
    "sketch_route",
    "drag",
    "draw",
    "vertex",
    "measure",
];

fn tool_entry_for_id(id: &str) -> ToolEntry {
    match id {
        "select" => ToolEntry {
            id: id.into(),
            title: crate::tr!("tool-select", context: "Default active tool name"),
            stage: ToolStage::SelectInspect,
            binding: Some("Esc".into()),
            icon: Some("select".into()),
            command_id: None,
        },
        "select.lasso" => ToolEntry {
            id: id.into(),
            title: crate::tr!("tool-lasso", context: "Toolbox lasso select tool name"),
            stage: ToolStage::SelectInspect,
            binding: None,
            icon: Some("select-lasso".into()),
            command_id: None,
        },
        "move" => ToolEntry {
            id: id.into(),
            title: crate::tr!("tool-move", context: "Toolbox move tool name"),
            stage: ToolStage::Place,
            binding: Some("M".into()),
            icon: Some("place".into()),
            command_id: None,
        },
        "wire_bond" => ToolEntry {
            id: id.into(),
            title: crate::tr!("tool-wire-bond", context: "Toolbox wire bond tool name"),
            stage: ToolStage::Place,
            binding: None,
            icon: Some("wire-bond".into()),
            command_id: None,
        },
        "route" => ToolEntry {
            id: id.into(),
            title: crate::tr!("tool-route", context: "Toolbox route tool name"),
            stage: ToolStage::Route,
            binding: Some("X".into()),
            icon: Some("route".into()),
            command_id: None,
        },
        "sketch_route" => ToolEntry {
            id: id.into(),
            title: crate::tr!("tool-sketch-route", context: "Toolbox sketch route tool name"),
            stage: ToolStage::Route,
            binding: None,
            icon: Some("sketch-route".into()),
            command_id: None,
        },
        "drag" => ToolEntry {
            id: id.into(),
            title: crate::tr!("tool-drag", context: "Toolbox drag tool name"),
            stage: ToolStage::Route,
            binding: None,
            icon: Some("drag".into()),
            command_id: None,
        },
        "draw" => ToolEntry {
            id: id.into(),
            title: crate::tr!("tool-draw", context: "Toolbox draw tool name"),
            stage: ToolStage::Draw,
            binding: None,
            icon: Some("zone".into()),
            command_id: None,
        },
        "vertex" => ToolEntry {
            id: id.into(),
            title: crate::tr!("tool-vertex", context: "Toolbox vertex tool name"),
            stage: ToolStage::Draw,
            binding: None,
            icon: Some("vertex".into()),
            command_id: None,
        },
        "measure" => ToolEntry {
            id: id.into(),
            title: crate::tr!("tool-measure", context: "Toolbox measure tool name"),
            stage: ToolStage::Measure,
            binding: None,
            icon: Some("measure".into()),
            command_id: None,
        },
        other => unreachable!("unknown interactive tool id in INTERACTIVE_TOOL_IDS: {other}"),
    }
}

impl MenuChrome {
    pub fn new() -> Self {
        let tools = INTERACTIVE_TOOL_IDS
            .iter()
            .map(|&id| tool_entry_for_id(id))
            .collect();
        Self {
            menu_model: None,
            toolbar_model: None,
            menu_tree: GUIDE_MENUS
                .iter()
                .map(|&name| Node::Menu {
                    name: name.to_string(),
                    children: Vec::new(),
                })
                .collect(),
            toolbar_tree: Vec::new(),
            cmd_meta: HashMap::new(),
            states_evaluated: 0,
            tools,
            context: ContextMenuState::default(),
            last_tooltip: None,
            last_reg_key: None,
            last_meta_key: None,
            last_toolbar_pref: None,
            last_menu_pref: None,
            icons: IconCache::new(),
        }
    }

    /// Top-level menu names currently in the menubar (in display order).
    pub fn top_level_menu_names(&self) -> Vec<String> {
        self.menu_tree
            .iter()
            .filter_map(|n| match n {
                Node::Menu { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect()
    }

    pub fn menu_tree(&self) -> &[Node] {
        &self.menu_tree
    }

    pub fn toolbar_tree(&self) -> &[Node] {
        &self.toolbar_tree
    }

    pub fn tools(&self) -> &[ToolEntry] {
        &self.tools
    }

    /// Register an additional canvas tool for the toolbox, keeping stage grouping order.
    pub fn register_tool(&mut self, entry: ToolEntry) {
        if let Some(existing) = self.tools.iter_mut().find(|t| t.id == entry.id) {
            *existing = entry;
        } else {
            self.tools.push(entry);
        }
        self.tools
            .sort_by(|a, b| (a.stage, &a.id).cmp(&(b.stage, &b.id)));
    }

    pub fn is_context_menu_open(&self) -> bool {
        self.context.open
    }

    pub fn context_menu_items(&self) -> &[ContextMenuItem] {
        &self.context.items
    }

    pub fn context_menu_rect(&self) -> Option<egui::Rect> {
        self.context.rect
    }

    pub fn close_context_menu(&mut self) {
        self.context.open = false;
        self.context.rect = None;
        self.context.just_opened = false;
    }

    pub fn last_tooltip(&self) -> Option<&Tooltip> {
        self.last_tooltip.as_ref()
    }

    /// Command enabled states evaluated since this controller was made.
    pub fn command_states_evaluated(&self) -> u64 {
        self.states_evaluated
    }

    /// The tooltip (with the disabled reason) of `id` as last drawn, if it has been shown since
    /// the state last changed.
    pub fn command_tooltip_shown(&self, id: &str) -> Option<&Tooltip> {
        self.cmd_meta.get(id).map(|m| &m.tooltip)
    }

    /// Evaluate the enabled state and tooltip of each of `ids` not yet cached. Only the commands
    /// about to be drawn are asked for, so a selection change costs what is on show rather than
    /// the whole registry.
    fn ensure_meta(&mut self, handle: &EngineHandle, ids: &[&str]) {
        let missing: Vec<&str> = ids
            .iter()
            .copied()
            .filter(|id| !self.cmd_meta.contains_key(*id))
            .collect();
        if missing.is_empty() {
            return;
        }
        let cmd_meta = &mut self.cmd_meta;
        let evaluated = &mut self.states_evaluated;
        handle.read(|engine| {
            let dispatcher = engine.dispatcher();
            let Some(reg) = dispatcher
                .as_ref()
                .and_then(|d| d.as_any().downcast_ref::<Registry>())
            else {
                return;
            };
            for id in missing {
                let Some(spec) = reg.get(id) else {
                    continue;
                };
                if let Some(tooltip) = command_tooltip(reg, engine, id) {
                    *evaluated += 1;
                    cmd_meta.insert(
                        id.to_string(),
                        CmdMeta {
                            tooltip,
                            icon: spec.icon.clone(),
                        },
                    );
                }
            }
        });
    }

    /// Rebuild the menu and toolbar trees when the registry or their layouts change, and drop the
    /// cached command metadata when the registry, keymap, board revision, selection, active tool,
    /// or UI locale changes.
    pub fn refresh(&mut self, state: &ShellState) {
        let Some(dispatcher) = state.handle.dispatcher() else {
            return;
        };
        let Some(reg) = dispatcher.as_any().downcast_ref::<Registry>() else {
            return;
        };
        let key = MetaCacheKey::of(state, reg);
        let reg_key = (key.dispatcher_ptr, key.reg_gen);

        let toolbar_pref = reg
            .prefs()
            .get(ticad_edit::commands::ui_customise::PREF_TOOLBAR_LAYOUT)
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default();
        let menu_pref = reg
            .prefs()
            .get(ticad_edit::commands::ui_customise::PREF_MENU_LAYOUT)
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default();
        let layout_changed = self.last_reg_key != Some(reg_key)
            || self.last_toolbar_pref.as_deref() != Some(toolbar_pref.as_str())
            || self.last_menu_pref.as_deref() != Some(menu_pref.as_str());

        if !layout_changed && self.last_meta_key.as_ref() == Some(&key) {
            return;
        }

        if layout_changed {
            let mut menu_model = if menu_pref.trim().is_empty() {
                MenuModel::new(reg)
            } else {
                MenuModel::from_text(reg, &menu_pref).unwrap_or_else(|_| MenuModel::new(reg))
            };
            menu_model.refresh(reg);
            self.menu_tree = normalize_guide_menus(menu_model.tree());
            self.menu_model = Some(menu_model);

            let mut toolbar_model = if toolbar_pref.trim().is_empty() {
                ToolbarModel::new(reg)
            } else {
                ToolbarModel::from_text(reg, &toolbar_pref)
                    .unwrap_or_else(|_| ToolbarModel::new(reg))
            };
            toolbar_model.refresh(reg);
            self.toolbar_tree = toolbar_model.tree().to_vec();
            self.toolbar_model = Some(toolbar_model);

            self.last_reg_key = Some(reg_key);
            self.last_toolbar_pref = Some(toolbar_pref);
            self.last_menu_pref = Some(menu_pref);
        }

        if self.last_meta_key.as_ref() != Some(&key) {
            self.cmd_meta.clear();
            self.last_meta_key = Some(key);
        }
    }

    /// Whether a non-empty registry menu tree has been built.
    pub fn has_menus(&self) -> bool {
        !self.menu_tree.is_empty()
    }

    /// Command IDs currently in the main toolbar (in display order).
    pub fn toolbar_commands(&self) -> Vec<String> {
        self.toolbar_tree
            .iter()
            .filter_map(|n| match n {
                Node::Command(id) => Some(id.clone()),
                _ => None,
            })
            .collect()
    }

    /// All command IDs currently in the normalised menubar.
    pub fn all_menu_commands(&self) -> Vec<String> {
        let mut out = Vec::new();
        collect_node_commands(&self.menu_tree, &mut out);
        out
    }

    /// Command IDs directly inside the menu at `path` (for example `"View"` or `"Edit/Align"`).
    pub fn menu_commands_in(&self, path: &str) -> Vec<String> {
        let mut cur: &[Node] = &self.menu_tree;
        for seg in path.split('/').filter(|s| !s.is_empty()) {
            let Some(next) = cur.iter().find_map(|n| match n {
                Node::Menu { name, children } if name == seg => Some(children.as_slice()),
                _ => None,
            }) else {
                return Vec::new();
            };
            cur = next;
        }
        cur.iter()
            .filter_map(|n| match n {
                Node::Command(id) => Some(id.clone()),
                _ => None,
            })
            .collect()
    }

    /// Current toolbar nodes.
    pub fn toolbar_nodes(&self) -> &[Node] {
        &self.toolbar_tree
    }

    /// Current normalised menu tree.
    pub fn menu_nodes(&self) -> &[Node] {
        &self.menu_tree
    }

    /// Current raw `MenuModel` tree (before guide-menu normalisation).
    pub fn raw_menu_nodes(&self) -> &[Node] {
        self.menu_model
            .as_ref()
            .map_or(&self.menu_tree, |m| m.tree())
    }

    /// Draw the top-level menubar with the nine guide menus in order (UIG-008).
    pub fn draw_menubar(
        &mut self,
        ui: &mut egui::Ui,
        state: &mut ShellState,
        menubar_visible: &mut bool,
    ) {
        state.sync_tool_back_handler();
        self.refresh(state);
        let mut invoke: Option<(String, Params)> = None;
        let mut open_preferences = false;
        let mut open_shortcuts = false;
        let mut open_toolbars = false;
        let tree = self.menu_tree.clone();
        egui::MenuBar::new().ui(ui, |ui| {
            for node in &tree {
                if let Node::Menu { name, children } = node {
                    let label = localized_menu_name(name);
                    let is_settings = name == "Settings";
                    let button = ui.menu_button(label, |ui| {
                        self.draw_menu_nodes(
                            ui,
                            children,
                            &state.handle,
                            &state.ui_tokens,
                            &mut invoke,
                            if is_settings {
                                Some(SettingsActions {
                                    menubar_visible: &mut *menubar_visible,
                                    open_preferences: &mut open_preferences,
                                    open_shortcuts: &mut open_shortcuts,
                                    open_toolbars: &mut open_toolbars,
                                })
                            } else {
                                None
                            },
                        );
                    });
                    crate::a11y::label_menu_button(&button.response, button.inner.is_some());
                    // The toolbox has a `Route` tool, and names are unique in a window (UIG-131).
                    if name == "Route" {
                        button.response.accessible_name(crate::tr!(
                            "menu-route-accessible",
                            context: "Screen-reader name of the top-level Route menu"
                        ));
                    }
                }
            }
        });
        if open_preferences {
            state.open_preferences_requested = true;
        }
        if open_shortcuts {
            state.open_shortcuts_requested = true;
        }
        if open_toolbars {
            state.open_toolbars_requested = true;
        }
        if let Some((id, params)) = invoke {
            state.send_command(&id, params);
        }
    }

    /// Draw the main toolbar and, when the menubar is hidden, the trailing menu button (UIG-010).
    pub fn draw_toolbar(
        &mut self,
        ui: &mut egui::Ui,
        state: &mut ShellState,
        menubar_visible: &mut bool,
    ) {
        state.sync_tool_back_handler();
        self.refresh(state);
        let mut invoke: Option<(String, Params)> = None;
        let toolbar_tree = self.toolbar_tree.clone();
        let show_menu_button = !*menubar_visible;
        let menu_tree = if show_menu_button {
            Some(self.menu_tree.clone())
        } else {
            None
        };

        let toolbar_ids: Vec<&str> = direct_commands(&toolbar_tree);
        self.ensure_meta(&state.handle, &toolbar_ids);

        ui.horizontal(|ui| {
            for node in &toolbar_tree {
                match node {
                    Node::Separator => {
                        ui.separator();
                    }
                    Node::Command(id) => {
                        self.draw_toolbar_button(ui, id, &state.ui_tokens, &mut invoke);
                    }
                    Node::Menu { .. } => {}
                }
            }

            if let Some(full_menu) = menu_tree {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let btn_label = crate::tr!(
                        "menu-button-label",
                        context: "Toolbar menu button shown when menubar is hidden"
                    );
                    let btn_a11y = crate::tr!(
                        "menu-button-name",
                        context: "Accessible name for the toolbar menu button"
                    );
                    let mut open_preferences = false;
                    let mut open_shortcuts = false;
                    let mut open_toolbars = false;
                    let mut settings = SettingsActions {
                        menubar_visible,
                        open_preferences: &mut open_preferences,
                        open_shortcuts: &mut open_shortcuts,
                        open_toolbars: &mut open_toolbars,
                    };
                    let resp = ui.menu_button(btn_label, |ui| {
                        self.draw_menu_nodes_with_settings(
                            ui,
                            &full_menu,
                            &state.handle,
                            &state.ui_tokens,
                            &mut invoke,
                            &mut settings,
                        );
                    });
                    if open_preferences {
                        state.open_preferences_requested = true;
                    }
                    if open_shortcuts {
                        state.open_shortcuts_requested = true;
                    }
                    if open_toolbars {
                        state.open_toolbars_requested = true;
                    }
                    crate::a11y::label_response(
                        &resp.response,
                        egui::accesskit::Role::Button,
                        btn_a11y,
                    );
                    crate::a11y::label_menu_button(&resp.response, resp.inner.is_some());
                });
            }
        });

        if let Some((id, params)) = invoke {
            state.send_command(&id, params);
        }
    }

    /// Draw the vertical toolbox on the leading edge of the canvas (UIG-011).
    pub fn draw_toolbox(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let editor_active_id = state.editor.active_tool_id().map(str::to_owned);
        let tools = self.tools.clone();
        let mut activate: Option<ToolEntry> = None;

        ui.vertical_centered(|ui| {
            let mut prev_stage: Option<ToolStage> = None;
            for entry in &tools {
                if let Some(prev) = prev_stage
                    && prev != entry.stage
                {
                    ui.separator();
                }
                prev_stage = Some(entry.stage);

                let is_active = match &editor_active_id {
                    Some(id) => id.eq_ignore_ascii_case(&entry.id),
                    None => {
                        state.active_tool.eq_ignore_ascii_case(&entry.id)
                            || state.active_tool == entry.title
                    }
                };
                let glyph_color = if is_active {
                    IconColorRole::Accent
                } else {
                    IconColorRole::Text
                }
                .resolve(&state.ui_tokens);
                let resp = icon_button(
                    ui,
                    &mut self.icons,
                    true,
                    is_active,
                    glyph_color,
                    entry.icon.as_deref(),
                    &entry.title,
                    &entry.id,
                );
                crate::a11y::label_response_with(
                    &resp,
                    egui::accesskit::Role::Button,
                    &entry.title,
                    |node| {
                        node.set_toggled(if is_active {
                            egui::accesskit::Toggled::True
                        } else {
                            egui::accesskit::Toggled::False
                        });
                    },
                );

                let tip = Tooltip {
                    title: entry.title.clone(),
                    description: String::new(),
                    binding: entry.binding.clone(),
                    disabled_reason: None,
                };
                if resp.hovered() || ui.rect_contains_pointer(resp.rect) {
                    self.last_tooltip = Some(tip.clone());
                }
                let tip_text = format_tooltip_text(&tip);
                resp.clone().on_hover_text(&tip_text);

                if resp.clicked() {
                    activate = Some(entry.clone());
                }
            }
        });

        if let Some(entry) = activate {
            state.active_tool = entry.title.clone();
            if let Some(cmd_id) = entry.command_id {
                state.send_command(&cmd_id, Params::new());
            } else {
                let _ = state.activate_interactive_tool(&entry.id);
            }
        }
    }

    fn draw_toolbar_button(
        &mut self,
        ui: &mut egui::Ui,
        id: &str,
        tokens: &Tokens,
        invoke: &mut Option<(String, Params)>,
    ) {
        let Some(meta) = self.cmd_meta.get(id).cloned() else {
            return;
        };
        let enabled = meta.tooltip.disabled_reason.is_none();
        let color = if enabled {
            IconColorRole::Text
        } else {
            IconColorRole::Inactive
        }
        .resolve(tokens);
        let resp = icon_button(
            ui,
            &mut self.icons,
            enabled,
            false,
            color,
            meta.icon.as_deref(),
            &meta.tooltip.title,
            id,
        );
        crate::a11y::label_response(&resp, egui::accesskit::Role::Button, &meta.tooltip.title);

        if resp.hovered() || ui.rect_contains_pointer(resp.rect) {
            self.last_tooltip = Some(meta.tooltip.clone());
        }
        let tip_text = format_tooltip_text(&meta.tooltip);
        resp.clone()
            .on_hover_text(&tip_text)
            .on_disabled_hover_text(&tip_text);

        if resp.clicked() && enabled {
            *invoke = Some((id.to_string(), Params::new()));
        }
    }

    fn draw_menu_nodes_with_settings(
        &mut self,
        ui: &mut egui::Ui,
        nodes: &[Node],
        handle: &EngineHandle,
        tokens: &Tokens,
        invoke: &mut Option<(String, Params)>,
        settings: &mut SettingsActions<'_>,
    ) {
        for node in nodes {
            if let Node::Menu { name, children } = node {
                let label = localized_menu_name(name);
                let is_settings = name == "Settings";
                ui.menu_button(label, |ui| {
                    self.draw_menu_nodes(
                        ui,
                        children,
                        handle,
                        tokens,
                        invoke,
                        if is_settings {
                            Some(SettingsActions {
                                menubar_visible: settings.menubar_visible,
                                open_preferences: settings.open_preferences,
                                open_shortcuts: settings.open_shortcuts,
                                open_toolbars: settings.open_toolbars,
                            })
                        } else {
                            None
                        },
                    );
                });
            }
        }
    }

    fn draw_menu_nodes(
        &mut self,
        ui: &mut egui::Ui,
        nodes: &[Node],
        handle: &EngineHandle,
        tokens: &Tokens,
        invoke: &mut Option<(String, Params)>,
        settings_actions: Option<SettingsActions<'_>>,
    ) {
        self.ensure_meta(handle, &direct_commands(nodes));
        for node in nodes {
            match node {
                Node::Separator => {
                    ui.separator();
                }
                Node::Menu { name, children } => {
                    let label = localized_menu_name(name);
                    ui.menu_button(label, |ui| {
                        self.draw_menu_nodes(ui, children, handle, tokens, invoke, None);
                    });
                }
                Node::Command(id) => {
                    let Some(meta) = self.cmd_meta.get(id).cloned() else {
                        continue;
                    };
                    let enabled = meta.tooltip.disabled_reason.is_none();
                    let scale = ui.ctx().pixels_per_point();
                    let icon_color = if enabled {
                        IconColorRole::Text
                    } else {
                        IconColorRole::Inactive
                    }
                    .resolve(tokens);
                    let icon_tex = self
                        .icons
                        .loader()
                        .resolve_command_icon(meta.icon.as_deref(), id)
                        .and_then(|name| {
                            self.icons
                                .texture(ui.ctx(), name, IconSize::Menu, scale, icon_color)
                        });
                    let mut btn = if let Some(tex) = icon_tex {
                        let sz = IconSize::Menu.logical_px() as f32;
                        egui::Button::image_and_text(
                            egui::Image::new((tex.id(), egui::vec2(sz, sz))),
                            &meta.tooltip.title,
                        )
                    } else {
                        egui::Button::new(&meta.tooltip.title)
                    };
                    if let Some(binding) = &meta.tooltip.binding {
                        btn = btn.shortcut_text(binding);
                    }
                    let resp = ui.add_enabled(enabled, btn);
                    if resp.hovered() || ui.rect_contains_pointer(resp.rect) {
                        self.last_tooltip = Some(meta.tooltip.clone());
                    }
                    let tip_text = format_tooltip_text(&meta.tooltip);
                    resp.clone()
                        .on_hover_text(&tip_text)
                        .on_disabled_hover_text(&tip_text);

                    if resp.clicked() && enabled {
                        *invoke = Some((id.clone(), Params::new()));
                        ui.close();
                    }
                }
            }
        }
        if let Some(settings) = settings_actions {
            if !nodes.is_empty() {
                ui.separator();
            }
            let shortcuts_label = crate::tr!(
                "menu-configure-shortcuts",
                context: "Settings menu item to open Configure Keyboard Shortcuts dialog"
            );
            if ui.button(shortcuts_label).clicked() {
                *settings.open_shortcuts = true;
                ui.close();
            }
            let toolbars_label = crate::tr!(
                "menu-configure-toolbars",
                context: "Settings menu item to open Configure Toolbars dialog"
            );
            if ui.button(toolbars_label).clicked() {
                *settings.open_toolbars = true;
                ui.close();
            }
            let configure_label = crate::tr!(
                "menu-configure-ticad",
                context: "Settings menu item to open Configure ticad preferences dialog"
            );
            if ui.button(configure_label).clicked() {
                *settings.open_preferences = true;
                ui.close();
            }
            ui.separator();
            let toggle_label = crate::tr!(
                "menu-show-menubar",
                context: "Settings menu toggle to show or hide the menu bar"
            );
            if ui.checkbox(settings.menubar_visible, toggle_label).changed() {
                ui.close();
            }
        }
    }

    /// Open the context menu for `(under_cursor, selection, tool)` at `pos` (REQ_UI_195).
    pub fn open_context_menu(
        &mut self,
        pos: egui::Pos2,
        state: &ShellState,
        under_cursor: Option<&str>,
        selection: &[&str],
        tool: Option<&str>,
    ) {
        self.refresh(state);
        let items = state.handle.read(|engine| {
            let dispatcher = engine.dispatcher();
            let Some(reg) = dispatcher
                .as_ref()
                .and_then(|d| d.as_any().downcast_ref::<Registry>())
            else {
                return Vec::new();
            };
            let mut menu = context_menu(reg, under_cursor, selection, tool);
            for item in &mut menu.items {
                if let Some(spec) = reg.get(&item.id) {
                    item.title = crate::i18n::command_title(spec);
                }
                item.binding = live_binding(reg, &item.id);
            }
            menu.items
        });

        self.context = ContextMenuState {
            open: true,
            pos,
            items,
            rect: None,
            just_opened: true,
        };
    }

    /// Draw the floating context menu if open, handling click-outside and Escape.
    pub fn draw_context_menu(&mut self, ctx: &egui::Context, state: &mut ShellState) {
        if !self.context.open {
            return;
        }

        let escape_pressed =
            ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if escape_pressed {
            self.close_context_menu();
            return;
        }

        let mut invoke: Option<(String, Params)> = None;
        let items = self.context.items.clone();
        let pos = self.context.pos;
        let ids: Vec<&str> = items.iter().map(|i| i.id.as_str()).collect();
        self.ensure_meta(&state.handle, &ids);

        let area_resp = egui::Area::new(egui::Id::unique("ticad_context_menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                egui::Frame::menu(ui.style()).show(ui, |ui| {
                    ui.set_min_width(180.0);
                    if items.is_empty() {
                        let empty_label = crate::tr!(
                            "context-menu-empty",
                            context: "Placeholder when context menu has no commands"
                        );
                        ui.add_enabled(false, egui::Label::new(empty_label));
                    } else {
                        let mut focused_first = false;
                        for item in &items {
                            let meta = self.cmd_meta.get(&item.id).cloned();
                            let enabled = meta
                                .as_ref()
                                .is_none_or(|m| m.tooltip.disabled_reason.is_none());
                            let mut btn = egui::Button::new(&item.title);
                            if let Some(binding) = &item.binding {
                                btn = btn.shortcut_text(binding);
                            }
                            let resp = ui.add_enabled(enabled, btn);
                            if self.context.just_opened && enabled && !focused_first {
                                resp.request_focus();
                                focused_first = true;
                            }
                            if let Some(meta) = meta {
                                if resp.hovered() || ui.rect_contains_pointer(resp.rect) {
                                    self.last_tooltip = Some(meta.tooltip.clone());
                                }
                                let tip_text = format_tooltip_text(&meta.tooltip);
                                resp.clone()
                                    .on_hover_text(&tip_text)
                                    .on_disabled_hover_text(&tip_text);
                            }
                            if resp.clicked() && enabled {
                                invoke = Some((item.id.clone(), Params::new()));
                            }
                        }
                    }
                });
            });

        let rect = area_resp.response.rect;
        self.context.rect = Some(rect);

        if let Some((id, params)) = invoke {
            state.send_command(&id, params);
            self.close_context_menu();
            return;
        }

        if !self.context.just_opened {
            let clicked_outside = ctx.input(|i| {
                i.pointer.primary_pressed()
                    && i.pointer.interact_pos().is_some_and(|p| !rect.contains(p))
            });
            if clicked_outside {
                self.close_context_menu();
            }
        }
        self.context.just_opened = false;
    }

    /// Open a context menu for the canvas at `screen_pos` using spatial picking, selection, and active tool.
    pub fn open_canvas_context_menu(
        &mut self,
        screen_pos: egui::Pos2,
        canvas_rect: egui::Rect,
        state: &ShellState,
    ) {
        let viewport = ViewportSize::new(canvas_rect.width() as f64, canvas_rect.height() as f64);
        let rel = ticad_edit::view::ScreenPoint::new(
            (screen_pos.x - canvas_rect.left()) as f64,
            (screen_pos.y - canvas_rect.top()) as f64,
        );
        let board_pt = state.editor.view.screen_to_board(rel, viewport);
        let pick_radius = (state.editor.view.nm_per_px * 6.0).round().max(100_000.0) as Nm;
        let mut appearance = state
            .handle
            .dispatcher()
            .and_then(|d| {
                d.as_any()
                    .downcast_ref::<Registry>()
                    .map(|r| r.appearance().get())
            })
            .unwrap_or_default();

        let under_cursor = state.snapshot.as_ref().and_then(|snap| {
            if appearance.visible_layers().next().is_none() {
                for l in &snap.board.layers {
                    appearance.set_layer_visible(l.id, true);
                }
            }
            pick(
                board_pt,
                pick_radius,
                &ticad_edit::pick::Filter::all(),
                &appearance,
                snap,
            )
            .into_iter()
            .next()
            .map(|c| item_kind_name(c.kind))
        });

        let selection_kinds = selection_item_kinds(state);
        let active_tool = active_tool_id(state);

        self.open_context_menu(
            screen_pos,
            state,
            under_cursor,
            &selection_kinds,
            active_tool.as_deref(),
        );
    }

    /// Open a context menu for a panel at `screen_pos`.
    pub fn open_panel_context_menu(&mut self, screen_pos: egui::Pos2, state: &ShellState) {
        let selection_kinds = selection_item_kinds(state);
        let active_tool = active_tool_id(state);
        self.open_context_menu(
            screen_pos,
            state,
            None,
            &selection_kinds,
            active_tool.as_deref(),
        );
    }
}

fn active_tool_id(state: &ShellState) -> Option<String> {
    if let Some(id) = state.editor.active_tool_id() {
        return Some(id.to_string());
    }
    let trimmed = state.active_tool.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_ascii_lowercase())
    }
}

fn selection_item_kinds(state: &ShellState) -> Vec<&'static str> {
    let Some(snap) = state.snapshot.as_ref() else {
        return Vec::new();
    };
    let board = &snap.board;
    state
        .editor
        .selection
        .items()
        .iter()
        .filter_map(|uuid| board_uuid_kind(board, uuid))
        .collect()
}

fn board_uuid_kind(b: &Board, uuid: &str) -> Option<&'static str> {
    if b.tracks.by_uuid(uuid).is_some() {
        Some("track")
    } else if b.vias.by_uuid(uuid).is_some() {
        Some("via")
    } else if b.footprints.by_uuid(uuid).is_some() {
        Some("footprint")
    } else if b.zones.by_uuid(uuid).is_some() {
        Some("zone")
    } else if b.graphics.by_uuid(uuid).is_some() {
        Some("graphic")
    } else if b.areas().iter().any(|a| a.uuid == uuid) {
        Some("rule_area")
    } else {
        None
    }
}

fn item_kind_name(kind: ItemKind) -> &'static str {
    match kind {
        ItemKind::Track => "track",
        ItemKind::Via => "via",
        ItemKind::Pad => "pad",
        ItemKind::Footprint => "footprint",
        ItemKind::Zone => "zone",
        ItemKind::Area => "rule_area",
        ItemKind::Text => "text",
        ItemKind::Graphic => "graphic",
        ItemKind::Barcode => "barcode",
        ItemKind::Group => "group",
        _ => "object",
    }
}

fn selection_hash(state: &ShellState) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let items = state.editor.selection.items();
    items.len().hash(&mut hasher);
    for id in items {
        id.hash(&mut hasher);
    }
    hasher.finish()
}

#[allow(clippy::too_many_arguments)]
fn icon_button(
    ui: &mut egui::Ui,
    icons: &mut IconCache,
    enabled: bool,
    selected: bool,
    glyph_color: egui::Color32,
    icon_name: Option<&str>,
    title: &str,
    id: &str,
) -> egui::Response {
    let sz = IconSize::Toolbar.logical_px() as f32;
    let hit = sz.max(24.0);
    let scale = ui.ctx().pixels_per_point();
    let tex = icons
        .loader()
        .resolve_command_icon(icon_name, id)
        .and_then(|name| icons.texture(ui.ctx(), name, IconSize::Toolbar, scale, glyph_color));

    ui.add_enabled_ui(enabled, |ui| {
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(hit, hit), egui::Sense::click());
        if ui.is_rect_visible(rect) {
            let visuals = ui.style().interact_selectable(&resp, selected);
            ui.painter().rect(
                rect,
                visuals.corner_radius,
                visuals.bg_fill,
                visuals.bg_stroke,
                egui::StrokeKind::Inside,
            );
            let icon_rect = egui::Rect::from_center_size(rect.center(), egui::vec2(sz, sz));
            if let Some(tex) = tex {
                egui::Image::new((tex.id(), egui::vec2(sz, sz))).paint_at(ui, icon_rect);
            } else {
                let initials = command_initials(title, id);
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    initials,
                    egui::FontId::proportional(10.0),
                    glyph_color,
                );
            }
        }
        resp
    })
    .inner
}


/// The commands directly in `nodes`, not those of submenus (which are drawn only when open).
fn direct_commands(nodes: &[Node]) -> Vec<&str> {
    nodes
        .iter()
        .filter_map(|n| match n {
            Node::Command(id) => Some(id.as_str()),
            _ => None,
        })
        .collect()
}

fn collect_node_commands(nodes: &[Node], out: &mut Vec<String>) {
    for n in nodes {
        match n {
            Node::Command(id) => out.push(id.clone()),
            Node::Menu { children, .. } => collect_node_commands(children, out),
            Node::Separator => {}
        }
    }
}
