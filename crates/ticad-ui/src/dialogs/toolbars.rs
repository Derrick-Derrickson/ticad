//! Configure Toolbars and Menus dialog (T2.163, REQ_UI_196, REQ_UI_197, ARCH_UI_003,
//! ARCH_UI_012, UIG-008, UIG-089..094).

use egui::{Align, Layout, RichText, Vec2};
use ticad_edit::{Node, Registry};
use ticad_engine::command::{Params, Value};

use crate::app::ShellState;
use crate::menus::{GUIDE_MENUS, MenuChrome, localized_menu_name};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TargetKind {
    Toolbar,
    Menu,
}

/// Configure Toolbars and Menus dialog.
#[derive(Debug)]
pub struct ToolbarsDialog {
    open: bool,
    target_kind: TargetKind,
    selected_menu_path: String,
    search: String,
    selected_cmd: Option<String>,
    selected_target_idx: Option<usize>,
}

impl Default for ToolbarsDialog {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolbarsDialog {
    pub fn new() -> Self {
        Self {
            open: false,
            target_kind: TargetKind::Toolbar,
            selected_menu_path: "View".to_string(),
            search: String::new(),
            selected_cmd: None,
            selected_target_idx: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn draw(&mut self, ctx: &egui::Context, state: &mut ShellState, menus: &mut MenuChrome) {
        if !self.open {
            return;
        }
        menus.refresh(state);

        let Some(dispatcher) = state.handle.dispatcher() else {
            return;
        };
        let Some(reg) = dispatcher.as_any().downcast_ref::<Registry>() else {
            return;
        };

        let title = crate::tr!(
            "dialog-toolbars-title",
            context: "Configure Toolbars dialog title"
        );
        let mut open = self.open;
        let mut close_clicked = false;
        let tokens = state.ui_tokens.clone();
        let mut pending_cmd: Option<(&'static str, Params)> = None;
        let mut pending_select_cmd: Option<String> = None;

        let bounds = state.dialog_bounds.unwrap_or_else(|| ctx.content_rect());
        let avail = (bounds.size() - Vec2::splat(40.0)).max(Vec2::splat(200.0));
        let default_sz = Vec2::new(760.0_f32.min(avail.x), 500.0_f32.min(avail.y));
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .constrain_to(bounds)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_size(default_sz)
            .min_size(Vec2::new(560.0_f32.min(avail.x), 380.0_f32.min(avail.y)))
            .max_size(avail)
            .show(ctx, |ui| {
                // Target selector: Toolbar vs Menu + menu path.
                ui.horizontal(|ui| {
                    let target_lbl = crate::tr!(
                        "toolbars-target-label",
                        context: "Label for selecting toolbar or menu to customise"
                    );
                    ui.label(target_lbl);
                    let tb_lbl = crate::tr!(
                        "toolbars-target-toolbar",
                        context: "Target selector option for the main toolbar"
                    );
                    if ui
                        .selectable_label(self.target_kind == TargetKind::Toolbar, tb_lbl)
                        .clicked()
                    {
                        self.target_kind = TargetKind::Toolbar;
                        self.selected_target_idx = None;
                    }
                    let menu_lbl = crate::tr!(
                        "toolbars-target-menu",
                        context: "Target selector option for menus"
                    );
                    if ui
                        .selectable_label(self.target_kind == TargetKind::Menu, menu_lbl)
                        .clicked()
                    {
                        self.target_kind = TargetKind::Menu;
                        self.selected_target_idx = None;
                    }
                });

                if self.target_kind == TargetKind::Menu {
                    ui.horizontal_wrapped(|ui| {
                        for &g in &GUIDE_MENUS {
                            let label = localized_menu_name(g);
                            let selected = self.selected_menu_path == g
                                || self.selected_menu_path.starts_with(&format!("{g}/"));
                            if ui.selectable_label(selected, label).clicked() {
                                self.selected_menu_path = g.to_string();
                                self.selected_target_idx = None;
                            }
                        }
                    });
                }

                ui.separator();

                let target_nodes: Vec<Node> = match self.target_kind {
                    TargetKind::Toolbar => menus.toolbar_nodes().to_vec(),
                    TargetKind::Menu => {
                        menu_children_at(menus.menu_nodes(), &self.selected_menu_path)
                    }
                };
                if self
                    .selected_target_idx
                    .is_some_and(|i| i >= target_nodes.len())
                {
                    self.selected_target_idx = None;
                }

                ui.columns(2, |cols| {
                    // Left column: searchable list of all registry commands.
                    let left_heading = crate::tr!(
                        "toolbars-available-commands",
                        context: "Heading for the left-hand list of all commands"
                    );
                    cols[0].label(
                        RichText::new(left_heading)
                            .font(tokens.text_heading.clone())
                            .color(tokens.fg_text),
                    );
                    let search_hint = crate::tr!(
                        "toolbars-search-hint",
                        context: "Placeholder in command search field"
                    );
                    let search_resp = cols[0].add(
                        egui::TextEdit::singleline(&mut self.search)
                            .hint_text(search_hint.clone())
                            .desired_width(f32::INFINITY),
                    );
                    crate::a11y::label_response(
                        &search_resp,
                        egui::accesskit::Role::TextInput,
                        &search_hint,
                    );

                    let q = self.search.trim().to_ascii_lowercase();
                    let mut cmds: Vec<(String, String)> = reg
                        .iter()
                        .filter(|spec| {
                            if q.is_empty() {
                                return true;
                            }
                            let title = crate::i18n::command_title(spec).to_ascii_lowercase();
                            spec.id.to_ascii_lowercase().contains(&q)
                                || title.contains(&q)
                                || spec
                                    .keywords
                                    .iter()
                                    .any(|k| k.to_ascii_lowercase().contains(&q))
                        })
                        .map(|spec| (spec.id.clone(), crate::i18n::command_title(spec)))
                        .collect();
                    cmds.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));

                    let list_max_h = (avail.y - 240.0).clamp(60.0, 300.0);
                    egui::ScrollArea::vertical()
                        .id_salt("toolbars_dialog_left")
                        .max_height(list_max_h)
                        .show(&mut cols[0], |ui| {
                            if cmds.is_empty() {
                                let empty_lbl = crate::tr!(
                                    "toolbars-no-matching-commands",
                                    context: "Empty state when command search has no matches"
                                );
                                ui.label(RichText::new(empty_lbl).color(tokens.fg_inactive));
                            }
                            for (id, cmd_title) in &cmds {
                                let selected = self.selected_cmd.as_deref() == Some(id.as_str());
                                let label = crate::tr!(
                                    "toolbars-command-entry",
                                    context: "Command entry with title and ID in Configure Toolbars",
                                    title = cmd_title.as_str(),
                                    id = id.as_str()
                                );
                                if ui.selectable_label(selected, label).clicked() {
                                    self.selected_cmd = Some(id.clone());
                                }
                            }
                        });

                    // Right column: chosen toolbar or menu items.
                    let right_heading = match self.target_kind {
                        TargetKind::Toolbar => crate::tr!(
                            "toolbars-current-toolbar",
                            context: "Heading for the right-hand toolbar items list"
                        ),
                        TargetKind::Menu => crate::tr!(
                            "toolbars-current-menu",
                            context: "Heading for the right-hand menu items list",
                            path = self.selected_menu_path.as_str()
                        ),
                    };
                    cols[1].label(
                        RichText::new(right_heading)
                            .font(tokens.text_heading.clone())
                            .color(tokens.fg_text),
                    );
                    if self.target_kind == TargetKind::Menu && self.selected_menu_path.contains('/')
                    {
                        let up_lbl = crate::tr!(
                            "toolbars-menu-up",
                            context: "Button to go up to parent menu"
                        );
                        if cols[1].small_button(up_lbl).clicked()
                            && let Some((parent, _)) = self.selected_menu_path.rsplit_once('/')
                        {
                            self.selected_menu_path = parent.to_string();
                            self.selected_target_idx = None;
                        }
                    }

                    egui::ScrollArea::vertical()
                        .id_salt("toolbars_dialog_right")
                        .max_height(list_max_h)
                        .show(&mut cols[1], |ui| {
                            if target_nodes.is_empty() {
                                let empty_lbl = crate::tr!(
                                    "toolbars-target-empty",
                                    context: "Empty state when selected toolbar or menu has no items"
                                );
                                ui.label(RichText::new(empty_lbl).color(tokens.fg_inactive));
                            }
                            for (idx, node) in target_nodes.iter().enumerate() {
                                let is_sel = self.selected_target_idx == Some(idx);
                                match node {
                                    Node::Command(id) => {
                                        let label = if let Some(spec) = reg.get(id) {
                                            let cmd_title = crate::i18n::command_title(spec);
                                            let entry_text = crate::tr!(
                                                "toolbars-command-entry",
                                                context: "Command entry with title and ID in Configure Toolbars",
                                                title = cmd_title.as_str(),
                                                id = id.as_str()
                                            );
                                            RichText::new(entry_text).color(tokens.fg_text)
                                        } else {
                                            let missing_text = crate::tr!(
                                                "toolbars-entry-missing",
                                                context: "Label for a missing command in Configure Toolbars",
                                                id = id.as_str()
                                            );
                                            RichText::new(missing_text).color(tokens.fg_negative)
                                        };
                                        if ui.selectable_label(is_sel, label).clicked() {
                                            self.selected_target_idx = Some(idx);
                                        }
                                    }
                                    Node::Separator => {
                                        let sep_lbl = crate::tr!(
                                            "toolbars-separator",
                                            context: "Separator entry in Configure Toolbars list"
                                        );
                                        ui.label(
                                            RichText::new(sep_lbl).color(tokens.fg_inactive),
                                        );
                                    }
                                    Node::Menu { name, .. } => {
                                        let sub_lbl = crate::tr!(
                                            "toolbars-submenu-item",
                                            context: "Submenu entry in Configure Toolbars list",
                                            name = name.as_str()
                                        );
                                        if ui.selectable_label(false, sub_lbl).clicked() {
                                            self.selected_menu_path =
                                                format!("{}/{name}", self.selected_menu_path);
                                            self.selected_target_idx = None;
                                        }
                                    }
                                }
                            }
                        });
                });

                ui.separator();

                let selected_target_cmd: Option<(usize, String)> =
                    self.selected_target_idx.and_then(|idx| {
                        target_nodes.get(idx).and_then(|n| match n {
                            Node::Command(id) => Some((idx, id.clone())),
                            _ => None,
                        })
                    });

                // Action buttons: Add, Remove, Move Up, Move Down.
                ui.horizontal(|ui| {
                    let add_lbl = crate::tr!("toolbars-btn-add", context: "Add button");
                    if ui
                        .add_enabled(self.selected_cmd.is_some(), egui::Button::new(add_lbl))
                        .clicked()
                        && let Some(id) = &self.selected_cmd
                    {
                        pending_cmd = Some(match self.target_kind {
                            TargetKind::Toolbar => (
                                "ui.toolbar_add",
                                Params::new().with("command", Value::Text(id.clone())),
                            ),
                            TargetKind::Menu => (
                                "ui.menu_add",
                                Params::new()
                                    .with("command", Value::Text(id.clone()))
                                    .with("path", Value::Text(self.selected_menu_path.clone())),
                            ),
                        });
                        pending_select_cmd = Some(id.clone());
                    }

                    let remove_lbl = crate::tr!("toolbars-btn-remove", context: "Remove button");
                    if ui
                        .add_enabled(
                            selected_target_cmd.is_some(),
                            egui::Button::new(remove_lbl),
                        )
                        .clicked()
                        && let Some((_, id)) = &selected_target_cmd
                    {
                        pending_cmd = Some(match self.target_kind {
                            TargetKind::Toolbar => (
                                "ui.toolbar_remove",
                                Params::new().with("command", Value::Text(id.clone())),
                            ),
                            TargetKind::Menu => (
                                "ui.menu_remove",
                                Params::new().with("command", Value::Text(id.clone())),
                            ),
                        });
                        self.selected_target_idx = None;
                    }

                    let up_lbl = crate::tr!("toolbars-btn-move-up", context: "Move Up button");
                    let can_up = selected_target_cmd
                        .as_ref()
                        .is_some_and(|(idx, _)| *idx > 0);
                    if ui
                        .add_enabled(can_up, egui::Button::new(up_lbl))
                        .clicked()
                        && let Some((idx, id)) = &selected_target_cmd
                    {
                        let new_idx = idx - 1;
                        pending_cmd = Some(match self.target_kind {
                            TargetKind::Toolbar => (
                                "ui.toolbar_move",
                                Params::new()
                                    .with("command", Value::Text(id.clone()))
                                    .with("index", Value::Int(new_idx as i64)),
                            ),
                            TargetKind::Menu => (
                                "ui.menu_move",
                                Params::new()
                                    .with("command", Value::Text(id.clone()))
                                    .with("path", Value::Text(self.selected_menu_path.clone()))
                                    .with("index", Value::Int(new_idx as i64)),
                            ),
                        });
                        self.selected_target_idx = Some(new_idx);
                    }

                    let down_lbl = crate::tr!("toolbars-btn-move-down", context: "Move Down button");
                    let can_down = selected_target_cmd
                        .as_ref()
                        .is_some_and(|(idx, _)| *idx + 1 < target_nodes.len());
                    if ui
                        .add_enabled(can_down, egui::Button::new(down_lbl))
                        .clicked()
                        && let Some((idx, id)) = &selected_target_cmd
                    {
                        let new_idx = idx + 1;
                        pending_cmd = Some(match self.target_kind {
                            TargetKind::Toolbar => (
                                "ui.toolbar_move",
                                Params::new()
                                    .with("command", Value::Text(id.clone()))
                                    .with("index", Value::Int(new_idx as i64)),
                            ),
                            TargetKind::Menu => (
                                "ui.menu_move",
                                Params::new()
                                    .with("command", Value::Text(id.clone()))
                                    .with("path", Value::Text(self.selected_menu_path.clone()))
                                    .with("index", Value::Int(new_idx as i64)),
                            ),
                        });
                        self.selected_target_idx = Some(new_idx);
                    }
                });

                ui.separator();

                // Bottom bar: Reset to Defaults + Close (UIG-092, UIG-093).
                ui.horizontal(|ui| {
                    let reset_lbl = crate::tr!(
                        "toolbars-btn-reset",
                        context: "Reset to Defaults button in Configure Toolbars dialog"
                    );
                    if ui.button(reset_lbl).clicked() {
                        pending_cmd = Some(match self.target_kind {
                            TargetKind::Toolbar => ("ui.toolbar_reset", Params::new()),
                            TargetKind::Menu => ("ui.menu_reset", Params::new()),
                        });
                        self.selected_target_idx = None;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let close_lbl = crate::tr!(
                            "toolbars-btn-close",
                            context: "Close button in Configure Toolbars dialog"
                        );
                        if ui.button(close_lbl).clicked() {
                            close_clicked = true;
                        }
                    });
                });
            });

        self.open = open && !close_clicked;
        if let Some((cmd, params)) = pending_cmd {
            state.send_command(cmd, params);
            menus.refresh(state);
            if let Some(sel_id) = pending_select_cmd {
                let nodes: Vec<Node> = match self.target_kind {
                    TargetKind::Toolbar => menus.toolbar_nodes().to_vec(),
                    TargetKind::Menu => {
                        menu_children_at(menus.menu_nodes(), &self.selected_menu_path)
                    }
                };
                self.selected_target_idx = nodes
                    .iter()
                    .position(|n| matches!(n, Node::Command(c) if c == &sel_id));
            }
        }
    }
}

fn menu_children_at(tree: &[Node], path: &str) -> Vec<Node> {
    let mut cur: &[Node] = tree;
    for seg in path.split('/').filter(|s| !s.is_empty()) {
        let Some(next) = cur.iter().find_map(|n| match n {
            Node::Menu { name, children } if name == seg => Some(children.as_slice()),
            _ => None,
        }) else {
            return Vec::new();
        };
        cur = next;
    }
    cur.to_vec()
}
