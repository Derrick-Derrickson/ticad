//! Central Board Setup dialog (T2.126, REQ_BRD_060, ARCH_UI_019, UIG-090..094).
//!
//! Provides a single modal/floating dialog with a searchable sidebar of pages.
//! Pages implement [`BoardSetupPage`] and register themselves. Edits across all
//! pages are staged in `pending_edits` and applied together as one undoable
//! commit via [`EngineHandle::invoke_batch`] when the user clicks Apply or Save.

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError};

use egui::{Align, Layout, RichText, ScrollArea, Vec2};
use ticad_edit::canvas_theme::CanvasTheme;
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::handle::BatchCommand;
use ticad_engine::setup::{
    parse_design_value, setting_get, setting_type, show_design_value,
};
use ticad_engine::Reply;
use ticad_model::numeric::{LengthUnit, UDEG_PER_DEG};
use ticad_model::{Board, Value, ValueType};

use crate::app::ShellState;
use crate::tokens::Tokens;
use crate::widgets::{FieldKind, FieldValue, FormField, FormSection, PropertyForm, PropertyFormOptions};

/// A page in the Board Setup dialog.
///
/// Pages register themselves with [`BoardSetupDialog::register_page`]. Each page
/// declares the `ARCH_EDIT_001` commands it requires; if any are not registered
/// in the active [`Registry`], the dialog renders the page read-only with the
/// reason.
pub trait BoardSetupPage: Send + Sync {
    /// Stable identifier used by `board.setup [PAGE]`.
    fn id(&self) -> &'static str;

    /// Localized title shown in the sidebar and page header.
    fn title(&self) -> String;

    /// Additional searchable keywords for sidebar filtering.
    fn keywords(&self) -> &'static [&'static str] {
        &[]
    }

    /// Registry command IDs (`ARCH_EDIT_001`) required to edit this page.
    fn required_commands(&self) -> &'static [&'static str];

    /// Build form sections for this page from `board` and staged `pending` edits.
    fn sections(
        &self,
        board: &Board,
        pending: &BTreeMap<String, String>,
        unit: LengthUnit,
    ) -> Vec<FormSection>;

    /// Build batch commands for any staged `pending` edits owned by this page.
    fn build_commands(
        &self,
        _pending: &BTreeMap<String, String>,
        _board: Option<&Board>,
        _unit: LengthUnit,
    ) -> Vec<BatchCommand> {
        Vec::new()
    }

    /// Return `(key, default_value)` pairs for "Reset to Defaults" (UIG-093).
    fn default_values(&self, _board: &Board) -> Vec<(String, String)> {
        Vec::new()
    }

    /// Optional custom preview drawn above the form (e.g., stackup cross-section).
    fn draw_preview(
        &self,
        _ui: &mut egui::Ui,
        _board: &Board,
        _tokens: &Tokens,
        _canvas_theme: &CanvasTheme,
        _unit: LengthUnit,
    ) {
    }

    /// Optional custom interactive UI (e.g., tables) drawn below `draw_preview` and above `sections`.
    #[allow(clippy::too_many_arguments)]
    fn draw_custom(
        &mut self,
        _ui: &mut egui::Ui,
        _board: &Board,
        _pending: &mut BTreeMap<String, String>,
        _tokens: &Tokens,
        _unit: LengthUnit,
        _read_only: bool,
        _validation_error: &mut Option<String>,
    ) {
    }

    /// Focus/select a specific rule by name when opening Board Setup from a violation (T2.159).
    fn focus_rule(&mut self, _rule: &str, _board: &Board) {}
}

/// Central Board Setup dialog ("Configure Board Setup").
pub struct BoardSetupDialog {
    open: bool,
    pages: Vec<Box<dyn BoardSetupPage>>,
    selected_page_id: String,
    search_query: String,
    pending_edits: BTreeMap<String, String>,
    form: PropertyForm,
    pending_batch: Option<(Receiver<Reply>, bool)>,
    last_error: Option<String>,
    focused_rule: Option<String>,
}

impl std::fmt::Debug for BoardSetupDialog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BoardSetupDialog")
            .field("open", &self.open)
            .field("page_count", &self.pages.len())
            .field("selected_page_id", &self.selected_page_id)
            .field("dirty_count", &self.pending_edits.len())
            .finish()
    }
}

impl Default for BoardSetupDialog {
    fn default() -> Self {
        Self::new()
    }
}

impl BoardSetupDialog {
    pub fn new() -> Self {
        let mut dialog = Self {
            open: false,
            pages: Vec::new(),
            selected_page_id: String::new(),
            search_query: String::new(),
            pending_edits: BTreeMap::new(),
            form: PropertyForm::new("board_setup_dialog"),
            pending_batch: None,
            last_error: None,
            focused_rule: None,
        };
        dialog.register_default_pages();
        if let Some(first) = dialog.pages.first() {
            dialog.selected_page_id = first.id().to_owned();
        }
        dialog
    }

    /// Register a page in the Board Setup dialog.
    pub fn register_page(&mut self, page: Box<dyn BoardSetupPage>) {
        let id = page.id();
        if let Some(slot) = self.pages.iter_mut().find(|p| p.id() == id) {
            *slot = page;
        } else {
            self.pages.push(page);
        }
        if self.selected_page_id.is_empty() {
            self.selected_page_id = id.to_owned();
        }
    }

    fn register_default_pages(&mut self) {
        self.register_page(Box::new(super::board_setup_stack::LayerStackPage::new()));
        self.register_page(Box::new(super::board_setup_stack::LayersPage::new()));
        self.register_page(Box::new(super::board_setup_pages::TextGraphicsPage::new()));
        self.register_page(Box::new(super::board_setup_pages::DesignRulesPage::new()));
        self.register_page(Box::new(super::board_setup_pages::NetClassesPage::new()));
        self.register_page(Box::new(super::board_setup_pages::MaskPastePage::new()));
        self.register_page(Box::new(super::board_setup_pages::PredefinedSizesPage::new()));
        self.register_page(Box::new(super::board_setup_pages::FormattingPage::new()));
    }

    pub fn pages(&self) -> &[Box<dyn BoardSetupPage>] {
        &self.pages
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn selected_page_id(&self) -> &str {
        &self.selected_page_id
    }

    /// Rule name focused by [`Self::open_rule`], if any.
    pub fn focused_rule(&self) -> Option<&str> {
        self.focused_rule.as_deref()
    }

    pub fn search_query(&self) -> &str {
        &self.search_query
    }

    pub fn is_dirty(&self) -> bool {
        !self.pending_edits.is_empty()
    }

    pub fn clear_search(&mut self) {
        self.search_query.clear();
    }

    pub fn open(&mut self) {
        self.open = true;
        self.last_error = None;
        if self.selected_page_id.is_empty()
            && let Some(first) = self.pages.first()
        {
            self.selected_page_id = first.id().to_owned();
        }
    }

    /// Open the dialog at a specific page (matching `id` or `title`, case-insensitive).
    pub fn open_page(&mut self, page: &str) {
        self.open();
        let needle = page.trim().to_ascii_lowercase();
        if needle.is_empty() {
            return;
        }
        if let Some(found) = self.pages.iter().find(|p| {
            p.id().eq_ignore_ascii_case(&needle) || p.title().to_ascii_lowercase() == needle
        }) {
            self.selected_page_id = found.id().to_owned();
        } else if let Some(found) = self.pages.iter().find(|p| {
            p.id().to_ascii_lowercase().contains(&needle)
                || p.title().to_ascii_lowercase().contains(&needle)
        }) {
            self.selected_page_id = found.id().to_owned();
        }
    }

    /// Open the dialog at the Design Rules page and focus `rule` (T2.159, REQ_RUL_165).
    pub fn open_rule(&mut self, rule: &str, board: Option<&Board>) {
        self.open_page("design_rules");
        let trimmed = rule.trim();
        self.focused_rule = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        if let Some(b) = board
            && !trimmed.is_empty()
            && let Some(page) = self.pages.iter_mut().find(|p| p.id() == "design_rules")
        {
            page.focus_rule(trimmed, b);
        }
    }

    pub fn close(&mut self) {
        self.open = false;
        self.pending_edits.clear();
        self.pending_batch = None;
        self.last_error = None;
        self.focused_rule = None;
        self.form = PropertyForm::new("board_setup_dialog");
    }

    /// Stage an edit for `key` without committing to the board yet.
    pub fn stage_edit(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.pending_edits.insert(key.into(), value.into());
        self.last_error = None;
    }

    /// Return the staged edit value for `key`, if any.
    pub fn pending_edit(&self, key: &str) -> Option<&str> {
        self.pending_edits.get(key).map(String::as_str)
    }

    /// Return whether any edits are currently staged.
    pub fn has_pending_edits(&self) -> bool {
        !self.pending_edits.is_empty()
    }

    /// Return the missing `ARCH_EDIT_001` command IDs for `page` against `state`'s registry.
    pub fn missing_commands_for(&self, page: &dyn BoardSetupPage, state: &ShellState) -> Vec<&'static str> {
        let Some(dispatcher) = state.handle.dispatcher() else {
            return page.required_commands().to_vec();
        };
        let Some(reg) = dispatcher.as_any().downcast_ref::<Registry>() else {
            return page.required_commands().to_vec();
        };
        page.required_commands()
            .iter()
            .copied()
            .filter(|cmd| reg.get(cmd).is_none())
            .collect()
    }

    /// Whether the currently selected page is read-only due to missing commands.
    pub fn is_selected_page_read_only(&self, state: &ShellState) -> bool {
        self.pages
            .iter()
            .find(|p| p.id() == self.selected_page_id)
            .is_some_and(|p| !self.missing_commands_for(p.as_ref(), state).is_empty())
    }

    fn poll_pending_batch(&mut self, ctx: &egui::Context) {
        let Some((rx, close_on_success)) = self.pending_batch.take() else {
            return;
        };
        match rx.try_recv() {
            Ok(reply) => {
                if reply.is_error {
                    self.last_error = Some(reply.text);
                } else {
                    self.pending_edits.clear();
                    self.last_error = None;
                    self.form = PropertyForm::new("board_setup_dialog");
                    if close_on_success {
                        self.open = false;
                    }
                }
            }
            Err(TryRecvError::Empty) => {
                self.pending_batch = Some((rx, close_on_success));
                ctx.request_repaint();
            }
            Err(TryRecvError::Disconnected) => {
                self.last_error = Some(crate::tr!(
                    "board-setup-commit-disconnected",
                    context: "Error when Board Setup commit channel disconnects"
                ));
            }
        }
    }

    fn start_apply(&mut self, state: &ShellState, close_on_success: bool) {
        if self.pending_edits.is_empty() {
            if close_on_success {
                self.close();
            }
            return;
        }
        let board = state.snapshot.as_ref().map(|s| s.board.as_ref());
        let unit = state.editor.display_unit();
        let mut commands = Vec::new();
        for page in &self.pages {
            commands.extend(page.build_commands(&self.pending_edits, board, unit));
        }
        if commands.is_empty() {
            self.pending_edits.clear();
            if close_on_success {
                self.open = false;
            }
            return;
        }
        let title = crate::tr!(
            "dialog-board-setup-title",
            context: "Commit title for Board Setup batch"
        );
        let rx = state.handle.invoke_batch(title, commands);
        self.pending_batch = Some((rx, close_on_success));
        self.last_error = None;
    }

    /// Draw the Board Setup dialog.
    pub fn draw(&mut self, ctx: &egui::Context, state: &mut ShellState) {
        if !self.open {
            return;
        }
        self.poll_pending_batch(ctx);
        if !self.open {
            return;
        }

        let applying = self.pending_batch.is_some();
        if !applying && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.close();
            return;
        }

        let tokens = state.ui_tokens.clone();
        let (_, canvas_theme) = state.appearance_and_theme();
        let unit = state.editor.display_unit();
        let board = state.snapshot.as_ref().map(|s| s.board.as_ref());

        let query = self.search_query.trim().to_ascii_lowercase();
        let visible_indices: Vec<usize> = self
            .pages
            .iter()
            .enumerate()
            .filter(|(_, page)| page_matches_query(page.as_ref(), board, &self.pending_edits, unit, &query))
            .map(|(idx, _)| idx)
            .collect();

        if !visible_indices.is_empty()
            && !visible_indices
                .iter()
                .any(|&i| self.pages[i].id() == self.selected_page_id)
        {
            self.selected_page_id = self.pages[visible_indices[0]].id().to_owned();
            self.last_error = None;
        }

        let selected_idx = self
            .pages
            .iter()
            .position(|p| p.id() == self.selected_page_id)
            .or_else(|| visible_indices.first().copied());

        let missing_cmds: Vec<&'static str> = selected_idx
            .map(|idx| self.missing_commands_for(self.pages[idx].as_ref(), state))
            .unwrap_or_default();
        let page_read_only = !missing_cmds.is_empty();

        let title = crate::tr!(
            "dialog-board-setup-title",
            context: "Title of the Configure Board Setup dialog"
        );
        let mut window_open = self.open;
        let mut action_cancel = false;
        let mut action_apply = false;
        let mut action_save = false;
        let mut action_reset = false;

        let bounds = state.dialog_bounds.unwrap_or_else(|| ctx.content_rect());
        let margin = Vec2::splat(16.0).min(bounds.size() * 0.1);
        let avail = (bounds.size() - margin).max(Vec2::splat(80.0));
        let max_inner = (avail - Vec2::new(0.0, 30.0)).max(Vec2::splat(80.0));
        let default_sz = Vec2::new(820.0_f32.min(max_inner.x), 560.0_f32.min(max_inner.y));
        egui::Window::new(title)
            .id(egui::Id::unique("dialog_board_setup"))
            .collapsible(false)
            .resizable(true)
            .constrain_to(bounds)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_size(default_sz)
            .min_width(600.0_f32.min(max_inner.x))
            .min_height(400.0_f32.min(max_inner.y))
            .max_size(max_inner)
            .open(&mut window_open)
            .show(ctx, |ui| {
                let footer_h = tokens.control + tokens.space_s * 2.0 + 6.0;
                let content_size = ui.available_size();
                let content_height = (content_size.y - footer_h).max(40.0);
                ui.allocate_ui_with_layout(
                    Vec2::new(content_size.x, content_height),
                    Layout::left_to_right(Align::Min),
                    |ui| {
                    // Left: searchable sidebar of pages (UIG-094).
                    ui.allocate_ui_with_layout(
                        Vec2::new(200.0, content_height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            let hint = crate::tr!(
                                "board-setup-search-hint",
                                context: "Placeholder text in the Board Setup search box"
                            );
                            let search_resp = ui.add(
                                egui::TextEdit::singleline(&mut self.search_query)
                                    .desired_width(f32::INFINITY)
                                    .hint_text(hint),
                            );
                            crate::a11y::label_response(
                                &search_resp,
                                egui::accesskit::Role::Search,
                                crate::tr!(
                                    "board-setup-search-label",
                                    context: "Accessible name for the Board Setup search input"
                                ),
                            );
                            ui.add_space(tokens.space_s);

                            ScrollArea::vertical()
                                .id_salt("board_setup_sidebar_scroll")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    if visible_indices.is_empty() {
                                        ui.label(
                                            RichText::new(crate::tr!(
                                                "board-setup-search-no-matches",
                                                context: "Shown when Board Setup search matches nothing"
                                            ))
                                            .font(tokens.text_body.clone())
                                            .color(tokens.fg_inactive),
                                        );
                                    } else {
                                        for &idx in &visible_indices {
                                            let page = &self.pages[idx];
                                            let selected = page.id() == self.selected_page_id;
                                            let resp = ui.selectable_label(selected, page.title());
                                            if resp.clicked() {
                                                self.selected_page_id = page.id().to_owned();
                                                self.last_error = None;
                                            }
                                        }
                                    }
                                });
                        },
                    );

                    ui.separator();

                    // Right: selected page content.
                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), content_height),
                        Layout::top_down(Align::Min),
                        |ui| {
                            if let Some(idx) = selected_idx {
                                let page_title = self.pages[idx].title();
                                ui.label(
                                    RichText::new(page_title)
                                        .font(tokens.text_heading.clone())
                                        .color(tokens.fg_text),
                                );
                                ui.add_space(tokens.space_s);

                                if page_read_only {
                                    let cmds = missing_cmds.join(", ");
                                    let reason = crate::tr!(
                                        "board-setup-readonly-reason",
                                        count = missing_cmds.len(),
                                        cmds = cmds
                                    );
                                    let resp = ui.label(
                                        RichText::new(&reason)
                                            .font(tokens.text_body.clone())
                                            .color(tokens.fg_neutral),
                                    );
                                    crate::a11y::label_response(
                                        &resp,
                                        egui::accesskit::Role::Label,
                                        reason,
                                    );
                                    ui.add_space(tokens.space_s);
                                }

                                ScrollArea::both()
                                    .id_salt(("board_setup_page_scroll", &self.selected_page_id))
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        if let Some(board) = board {
                                            self.pages[idx].draw_preview(
                                                ui,
                                                board,
                                                &tokens,
                                                &canvas_theme,
                                                unit,
                                            );
                                            self.pages[idx].draw_custom(
                                                ui,
                                                board,
                                                &mut self.pending_edits,
                                                &tokens,
                                                unit,
                                                page_read_only,
                                                &mut self.last_error,
                                            );
                                            let mut sections = self.pages[idx].sections(
                                                board,
                                                &self.pending_edits,
                                                unit,
                                            );
                                            if page_read_only {
                                                for sec in &mut sections {
                                                    for field in &mut sec.fields {
                                                        field.read_only = true;
                                                    }
                                                }
                                            }
                                            let opts = PropertyFormOptions::dialog(unit)
                                                .with_fixed_precision_lengths(true);
                                            let edits =
                                                self.form.show(ui, &sections, &tokens, &opts);
                                            if !page_read_only {
                                                for edit in edits {
                                                    self.pending_edits.insert(edit.name, edit.value);
                                                    self.last_error = None;
                                                }
                                            }
                                        } else {
                                            ui.label(
                                                RichText::new(crate::tr!(
                                                    "board-setup-no-board",
                                                    context: "Shown in Board Setup when no board is open"
                                                ))
                                                .font(tokens.text_body.clone())
                                                .color(tokens.fg_inactive),
                                            );
                                        }

                                        if let Some(err) = &self.last_error {
                                            ui.add_space(tokens.space_s);
                                            ui.label(
                                                RichText::new(err)
                                                    .font(tokens.text_body.clone())
                                                    .color(tokens.fg_negative),
                                            );
                                        }
                                    });
                            }
                        },
                    );
                },
                    );
                ui.separator();
                ui.horizontal(|ui| {
                    let can_reset = !applying
                        && !page_read_only
                        && board.is_some()
                        && selected_idx.is_some_and(|idx| {
                            !self.pages[idx]
                                .default_values(board.expect("checked"))
                                .is_empty()
                        });
                    let reset_label = crate::tr!(
                        "btn-board-setup-reset-page",
                        context: "Button to reset active Board Setup page to defaults"
                    );
                    if ui
                        .add_enabled(can_reset, egui::Button::new(reset_label))
                        .clicked()
                    {
                        action_reset = true;
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let save_label = crate::tr!(
                            "btn-board-setup-save",
                            context: "Confirming button in Board Setup dialog"
                        );
                        if ui
                            .add_enabled(!applying && board.is_some(), egui::Button::new(save_label))
                            .clicked()
                        {
                            action_save = true;
                        }

                        // UIG-093: Apply is retained here because Board Setup stages changes across
                        // layer stack, design rules, and zones and commits them as one atomic
                        // `invoke_batch` that can trigger expensive zone refills / DRC checks.
                        let apply_label = crate::tr!(
                            "btn-board-setup-apply",
                            context: "Apply button in Board Setup dialog"
                        );
                        if ui
                            .add_enabled(
                                !applying && board.is_some() && self.is_dirty(),
                                egui::Button::new(apply_label),
                            )
                            .clicked()
                        {
                            action_apply = true;
                        }

                        let cancel_label = crate::tr!(
                            "btn-board-setup-cancel",
                            context: "Cancel button in Board Setup dialog"
                        );
                        if ui
                            .add_enabled(!applying, egui::Button::new(cancel_label))
                            .clicked()
                        {
                            action_cancel = true;
                        }
                    });
                });
            });

        if action_reset
            && let (Some(idx), Some(b)) = (selected_idx, board)
        {
            for (k, v) in self.pages[idx].default_values(b) {
                self.pending_edits.insert(k, v);
            }
            self.form = PropertyForm::new("board_setup_dialog");
            self.last_error = None;
        }
        if action_cancel || !window_open {
            self.close();
            return;
        }
        if action_apply {
            self.start_apply(state, false);
        } else if action_save {
            self.start_apply(state, true);
        }
    }
}

fn page_matches_query(
    page: &dyn BoardSetupPage,
    board: Option<&Board>,
    pending: &BTreeMap<String, String>,
    unit: LengthUnit,
    query: &str,
) -> bool {
    if query.is_empty() {
        return true;
    }
    if page.id().to_ascii_lowercase().contains(query)
        || page.title().to_ascii_lowercase().contains(query)
        || page
            .keywords()
            .iter()
            .any(|k| k.to_ascii_lowercase().contains(query))
    {
        return true;
    }
    if let Some(board) = board {
        for sec in page.sections(board, pending, unit) {
            if sec.title.to_ascii_lowercase().contains(query) {
                return true;
            }
            for f in &sec.fields {
                if f.title.to_ascii_lowercase().contains(query)
                    || f.name.to_ascii_lowercase().contains(query)
                {
                    return true;
                }
            }
        }
    }
    false
}

/// Build a [`FormField`] for a reflected design setting from `ticad_engine::setup::SETTINGS`.
pub(super) fn reflected_setting_field(
    board: &Board,
    pending: &BTreeMap<String, String>,
    unit: LengthUnit,
    path: &str,
    title: String,
    read_only: bool,
) -> FormField {
    let ty = setting_type(path).unwrap_or(ValueType::Str);
    let value_opt = pending
        .get(path)
        .and_then(|raw| parse_design_value(ty, raw).ok())
        .or_else(|| setting_get(board, path));

    let kind = field_kind_for_design_type(ty, unit);
    let value = match value_opt {
        Some(v) => field_value_from_design(board, &v),
        None => default_field_value(&kind),
    };
    FormField::new(path, title, kind, value).read_only(read_only)
}

fn field_kind_for_design_type(ty: ValueType, unit: LengthUnit) -> FieldKind {
    match ty {
        ValueType::Bool => FieldKind::Check,
        ValueType::Int => FieldKind::Int,
        ValueType::Float => FieldKind::Float { optional: false },
        ValueType::OptFloat => FieldKind::Float { optional: true },
        ValueType::Length => FieldKind::Length {
            unit,
            optional: false,
        },
        ValueType::OptLength => FieldKind::Length {
            unit,
            optional: true,
        },
        ValueType::Angle => FieldKind::Angle { optional: false },
        ValueType::OptAngle => FieldKind::Angle { optional: true },
        ValueType::Point => FieldKind::Point { unit },
        ValueType::Size => FieldKind::Size { unit },
        _ => FieldKind::Text,
    }
}

fn field_value_from_design(board: &Board, v: &Value) -> FieldValue {
    match v {
        Value::Bool(b) => FieldValue::Bool(*b),
        Value::Int(i) => FieldValue::Int(*i),
        Value::Float(f) => FieldValue::Float(*f),
        Value::OptFloat(o) => FieldValue::OptFloat(*o),
        Value::Str(s) => FieldValue::Text(s.clone()),
        Value::Length(nm) => FieldValue::Length(*nm),
        Value::OptLength(o) => FieldValue::OptLength(*o),
        Value::Angle(deg) => FieldValue::Angle((*deg * UDEG_PER_DEG as f64).round() as i64),
        Value::OptAngle(o) => {
            FieldValue::OptAngle(o.map(|d| (d * UDEG_PER_DEG as f64).round() as i64))
        }
        Value::Point(p) => FieldValue::Point(p.x, p.y),
        Value::Size(w, h) => FieldValue::Size(*w, *h),
        Value::Net(id) => FieldValue::Net(format!("{}", id.0)),
        Value::Layer(l) => FieldValue::Layer(crate::panels::layers::layer_display_name(board, *l)),
        Value::Layers(s) => FieldValue::Layers(
            s.iter()
                .map(|l| crate::panels::layers::layer_display_name(board, l))
                .collect(),
        ),
    }
}

fn default_field_value(kind: &FieldKind) -> FieldValue {
    match kind {
        FieldKind::Check => FieldValue::Bool(false),
        FieldKind::Int => FieldValue::Int(0),
        FieldKind::Float { optional: false } => FieldValue::Float(0.0),
        FieldKind::Float { optional: true } => FieldValue::OptFloat(None),
        FieldKind::Length {
            optional: false, ..
        } => FieldValue::Length(0),
        FieldKind::Length { optional: true, .. } => FieldValue::OptLength(None),
        FieldKind::Angle { optional: false } => FieldValue::Angle(0),
        FieldKind::Angle { optional: true } => FieldValue::OptAngle(None),
        FieldKind::Point { .. } => FieldValue::Point(0, 0),
        FieldKind::Size { .. } => FieldValue::Size(0, 0),
        _ => FieldValue::Text(String::new()),
    }
}

pub(super) fn build_setup_set_commands(
    pending: &BTreeMap<String, String>,
    paths: &[&str],
) -> Vec<BatchCommand> {
    let mut cmds = Vec::new();
    for &path in paths {
        if let Some(value) = pending.get(path) {
            cmds.push(BatchCommand {
                id: "setup.set".to_owned(),
                params: Params::new().text("name", path).text("value", value),
                error_context: Some(path.to_owned()),
            });
        }
    }
    cmds
}

pub(super) fn defaults_for_paths(paths: &[&str]) -> Vec<(String, String)> {
    let default_board = Board::default();
    paths
        .iter()
        .filter_map(|&p| setting_get(&default_board, p).map(|v| (p.to_owned(), show_design_value(&v))))
        .collect()
}
