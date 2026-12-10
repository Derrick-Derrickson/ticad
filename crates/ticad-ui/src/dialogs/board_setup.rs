//! Central Board Setup dialog (T2.126, REQ_BRD_060, ARCH_UI_019, UIG-090..094).
//!
//! Provides a single modal/floating dialog with a searchable sidebar of pages.
//! Pages implement [`BoardSetupPage`] and register themselves. Edits across all
//! pages are staged in `pending_edits` and applied together as one undoable
//! commit via [`EngineHandle::invoke_batch`] when the user clicks Apply or Save.

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError};

use egui::{Align, Layout, Pos2, Rect, RichText, ScrollArea, Stroke, Vec2};
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_engine::handle::BatchCommand;
use ticad_engine::setup::{
    parse_design_value, setting_get, setting_type, show_design_value,
};
use ticad_engine::Reply;
use ticad_model::numeric::{parse_length, LengthUnit, UDEG_PER_DEG};
use ticad_model::stack::StackKind;
use ticad_model::{fmt_mm, Board, Value, ValueType};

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
    fn draw_preview(&self, _ui: &mut egui::Ui, _board: &Board, _tokens: &Tokens, _unit: LengthUnit) {
    }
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
        self.register_page(Box::new(LayerStackPage));
        self.register_page(Box::new(LayersPage));
        self.register_page(Box::new(TextGraphicsPage));
        self.register_page(Box::new(DesignRulesPage));
        self.register_page(Box::new(NetClassesPage));
        self.register_page(Box::new(MaskPastePage));
        self.register_page(Box::new(PredefinedSizesPage));
        self.register_page(Box::new(FormattingPage));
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

    pub fn close(&mut self) {
        self.open = false;
        self.pending_edits.clear();
        self.pending_batch = None;
        self.last_error = None;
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

        egui::Window::new(title)
            .id(egui::Id::unique("dialog_board_setup"))
            .collapsible(false)
            .resizable(true)
            .default_size(Vec2::new(820.0, 560.0))
            .min_width(600.0)
            .min_height(400.0)
            .open(&mut window_open)
            .show(ctx, |ui| {
                let content_height = (ui.available_height() - 44.0).max(220.0);
                ui.horizontal(|ui| {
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

                                ScrollArea::vertical()
                                    .id_salt(("board_setup_page_scroll", &self.selected_page_id))
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        if let Some(board) = board {
                                            self.pages[idx].draw_preview(ui, board, &tokens, unit);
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
                                            let opts = PropertyFormOptions::dialog(unit);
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
                });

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
fn reflected_setting_field(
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
        Some(v) => field_value_from_design(&v),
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

fn field_value_from_design(v: &Value) -> FieldValue {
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
        Value::Layer(l) => FieldValue::Layer(l.name()),
        Value::Layers(s) => FieldValue::Layers(s.iter().map(|l| l.name()).collect()),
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

fn build_setup_set_commands(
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

fn defaults_for_paths(paths: &[&str]) -> Vec<(String, String)> {
    let default_board = Board::default();
    paths
        .iter()
        .filter_map(|&p| setting_get(&default_board, p).map(|v| (p.to_owned(), show_design_value(&v))))
        .collect()
}

// ---------------------------------------------------------------------------
// Canonical Board Setup pages (REQ_BRD_060, ARCH_UI_019)
// ---------------------------------------------------------------------------

const LAYER_STACK_PATHS: &[&str] = &[
    "stack.copper_finish",
    "stack.via_plating",
    "stack.symmetric",
    "fab.plated_edge",
    "fab.castellation",
    "fab.press_fit",
    "fab.edge_connector",
    "fab.edge_bevel_deg",
];

struct LayerStackPage;

impl BoardSetupPage for LayerStackPage {
    fn id(&self) -> &'static str {
        "layer_stack"
    }

    fn title(&self) -> String {
        crate::tr!("board-setup-page-layer-stack", context: "Board Setup page title")
    }

    fn keywords(&self) -> &'static [&'static str] {
        &["stackup", "dielectric", "finish", "thickness", "via span", "fabrication"]
    }

    fn required_commands(&self) -> &'static [&'static str] {
        &["setup.set"]
    }

    fn draw_preview(&self, ui: &mut egui::Ui, board: &Board, tokens: &Tokens, _unit: LengthUnit) {
        if board.stack.layers.is_empty() {
            return;
        }
        let heading = crate::tr!(
            "board-setup-stack-preview",
            context: "Heading for stackup cross-section preview"
        );
        ui.label(
            RichText::new(heading)
                .font(tokens.text_small.clone())
                .color(tokens.fg_inactive),
        );
        let width = ui.available_width().max(220.0);
        let height = 64.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, tokens.radius, tokens.bg_view);
        painter.rect_stroke(
            rect,
            tokens.radius,
            Stroke::new(1.0, tokens.border_subtle),
            egui::StrokeKind::Inside,
        );

        let inner = rect.shrink(6.0);
        let count = board.stack.layers.len().max(1) as f32;
        let row_h = (inner.height() / count).max(2.0);
        for (i, layer) in board.stack.layers.iter().enumerate() {
            let y0 = inner.top() + i as f32 * row_h;
            let y1 = (y0 + row_h - 1.0).max(y0 + 1.0);
            let fill = match layer.kind {
                StackKind::Copper => tokens.accent,
                StackKind::Dielectric => tokens.bg_window_alt,
                StackKind::SolderMask => tokens.fg_positive,
                StackKind::Silkscreen => tokens.fg_text,
                _ => tokens.fg_inactive,
            };
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(inner.left(), y0), Pos2::new(inner.right(), y1)),
                0.0,
                fill,
            );
        }
        ui.add_space(tokens.space_s);
    }

    fn sections(
        &self,
        board: &Board,
        pending: &BTreeMap<String, String>,
        unit: LengthUnit,
    ) -> Vec<FormSection> {
        let stack_fields = vec![
            reflected_setting_field(
                board,
                pending,
                unit,
                "board.thickness",
                crate::tr!("board-setup-field-board-thickness", context: "Field label"),
                true,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "stack.copper_finish",
                crate::tr!("board-setup-field-copper-finish", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "stack.via_plating",
                crate::tr!("board-setup-field-via-plating", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "stack.symmetric",
                crate::tr!("board-setup-field-stack-symmetric", context: "Field label"),
                false,
            ),
        ];
        let fab_fields = vec![
            reflected_setting_field(
                board,
                pending,
                unit,
                "fab.plated_edge",
                crate::tr!("board-setup-field-plated-edge", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "fab.castellation",
                crate::tr!("board-setup-field-castellation", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "fab.press_fit",
                crate::tr!("board-setup-field-press-fit", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "fab.edge_connector",
                crate::tr!("board-setup-field-edge-connector", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "fab.edge_bevel_deg",
                crate::tr!("board-setup-field-edge-bevel", context: "Field label"),
                false,
            ),
        ];
        vec![
            FormSection::new(
                crate::tr!("board-setup-sec-stackup", context: "Section heading"),
                stack_fields,
            ),
            FormSection::new(
                crate::tr!("board-setup-sec-board-finish", context: "Section heading"),
                fab_fields,
            ),
        ]
    }

    fn build_commands(
        &self,
        pending: &BTreeMap<String, String>,
        _board: Option<&Board>,
        _unit: LengthUnit,
    ) -> Vec<BatchCommand> {
        build_setup_set_commands(pending, LAYER_STACK_PATHS)
    }

    fn default_values(&self, _board: &Board) -> Vec<(String, String)> {
        defaults_for_paths(&["stack.copper_finish", "stack.via_plating", "stack.symmetric"])
    }
}

struct LayersPage;

impl BoardSetupPage for LayersPage {
    fn id(&self) -> &'static str {
        "layers"
    }

    fn title(&self) -> String {
        crate::tr!("board-setup-page-layers", context: "Board Setup page title")
    }

    fn keywords(&self) -> &'static [&'static str] {
        &["copper", "technical", "extents", "board size"]
    }

    fn required_commands(&self) -> &'static [&'static str] {
        &["setup.set"]
    }

    fn sections(
        &self,
        board: &Board,
        pending: &BTreeMap<String, String>,
        unit: LengthUnit,
    ) -> Vec<FormSection> {
        let general = vec![
            reflected_setting_field(
                board,
                pending,
                unit,
                "board.extents",
                crate::tr!("board-setup-field-board-extents", context: "Field label"),
                false,
            ),
            FormField::new(
                "layers.count",
                crate::tr!("board-setup-field-layer-count", context: "Field label"),
                FieldKind::Int,
                FieldValue::Int(board.layers.len() as i64),
            )
            .read_only(true),
        ];
        let layer_fields: Vec<FormField> = board
            .layers
            .iter()
            .take(32)
            .map(|l| {
                FormField::new(
                    format!("layer.{}", l.id.name()),
                    l.id.name(),
                    FieldKind::Text,
                    FieldValue::Text(format!("{:?}", l.kind)),
                )
                .read_only(true)
            })
            .collect();
        vec![
            FormSection::new(
                crate::tr!("board-setup-sec-board-extents", context: "Section heading"),
                general,
            ),
            FormSection::new(
                crate::tr!("board-setup-sec-enabled-layers", context: "Section heading"),
                layer_fields,
            ),
        ]
    }

    fn build_commands(
        &self,
        pending: &BTreeMap<String, String>,
        _board: Option<&Board>,
        _unit: LengthUnit,
    ) -> Vec<BatchCommand> {
        build_setup_set_commands(pending, &["board.extents"])
    }

    fn default_values(&self, _board: &Board) -> Vec<(String, String)> {
        defaults_for_paths(&["board.extents"])
    }
}

const TEXT_GRAPHICS_PATHS: &[&str] = &[
    "defaults.copper.line_width",
    "defaults.copper.text_size",
    "defaults.copper.text_thickness",
    "defaults.copper.italic",
    "defaults.copper.keep_upright",
    "defaults.silk.line_width",
    "defaults.silk.text_size",
    "defaults.silk.text_thickness",
    "defaults.silk.italic",
    "defaults.silk.keep_upright",
    "defaults.fab.line_width",
    "defaults.fab.text_size",
    "defaults.fab.text_thickness",
    "defaults.other.line_width",
    "defaults.courtyard.line_width",
    "defaults.board_outline.line_width",
];

struct TextGraphicsPage;

impl BoardSetupPage for TextGraphicsPage {
    fn id(&self) -> &'static str {
        "text_graphics"
    }

    fn title(&self) -> String {
        crate::tr!("board-setup-page-text-graphics", context: "Board Setup page title")
    }

    fn keywords(&self) -> &'static [&'static str] {
        &["text", "graphics", "silk", "copper", "courtyard", "line width"]
    }

    fn required_commands(&self) -> &'static [&'static str] {
        &["setup.set"]
    }

    fn sections(
        &self,
        board: &Board,
        pending: &BTreeMap<String, String>,
        unit: LengthUnit,
    ) -> Vec<FormSection> {
        let copper = vec![
            reflected_setting_field(board, pending, unit, "defaults.copper.line_width", crate::tr!("board-setup-field-line-width", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "defaults.copper.text_size", crate::tr!("board-setup-field-text-size", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "defaults.copper.text_thickness", crate::tr!("board-setup-field-text-thickness", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "defaults.copper.italic", crate::tr!("board-setup-field-italic", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "defaults.copper.keep_upright", crate::tr!("board-setup-field-keep-upright", context: "Field label"), false),
        ];
        let silk = vec![
            reflected_setting_field(board, pending, unit, "defaults.silk.line_width", crate::tr!("board-setup-field-line-width", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "defaults.silk.text_size", crate::tr!("board-setup-field-text-size", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "defaults.silk.text_thickness", crate::tr!("board-setup-field-text-thickness", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "defaults.silk.italic", crate::tr!("board-setup-field-italic", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "defaults.silk.keep_upright", crate::tr!("board-setup-field-keep-upright", context: "Field label"), false),
        ];
        let other = vec![
            reflected_setting_field(board, pending, unit, "defaults.fab.line_width", crate::tr!("board-setup-field-fab-line-width", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "defaults.courtyard.line_width", crate::tr!("board-setup-field-courtyard-width", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "defaults.board_outline.line_width", crate::tr!("board-setup-field-outline-width", context: "Field label"), false),
        ];
        vec![
            FormSection::new(crate::tr!("board-setup-sec-copper-defaults", context: "Section heading"), copper),
            FormSection::new(crate::tr!("board-setup-sec-silk-defaults", context: "Section heading"), silk),
            FormSection::new(crate::tr!("board-setup-sec-other-defaults", context: "Section heading"), other).with_default_open(false),
        ]
    }

    fn build_commands(
        &self,
        pending: &BTreeMap<String, String>,
        _board: Option<&Board>,
        _unit: LengthUnit,
    ) -> Vec<BatchCommand> {
        build_setup_set_commands(pending, TEXT_GRAPHICS_PATHS)
    }

    fn default_values(&self, _board: &Board) -> Vec<(String, String)> {
        defaults_for_paths(TEXT_GRAPHICS_PATHS)
    }
}

const DESIGN_RULES_PATHS: &[&str] = &[
    "rules.clearance",
    "rules.track_width",
    "rules.via_size",
    "rules.via_drill",
    "rules.min_track_width",
    "rules.min_clearance",
    "rules.min_via_diameter",
    "rules.min_through_hole",
    "rules.min_hole_clearance",
    "rules.min_copper_edge_clearance",
    "rules.min_hole_to_hole",
    "rules.min_annular_ring",
    "rules.min_resolved_spokes",
    "rules.min_silk_clearance",
    "defaults.zone.clearance",
    "defaults.zone.min_width",
    "defaults.zone.pad_connection",
    "defaults.zone.thermal_gap",
    "defaults.zone.thermal_bridge_width",
    "zones.auto_refill",
];

struct DesignRulesPage;

impl BoardSetupPage for DesignRulesPage {
    fn id(&self) -> &'static str {
        "design_rules"
    }

    fn title(&self) -> String {
        crate::tr!("board-setup-page-design-rules", context: "Board Setup page title")
    }

    fn keywords(&self) -> &'static [&'static str] {
        &["constraints", "clearance", "track", "via", "annular", "zones", "drc"]
    }

    fn required_commands(&self) -> &'static [&'static str] {
        &["setup.set"]
    }

    fn sections(
        &self,
        board: &Board,
        pending: &BTreeMap<String, String>,
        unit: LengthUnit,
    ) -> Vec<FormSection> {
        let routing = vec![
            reflected_setting_field(board, pending, unit, "rules.clearance", crate::tr!("board-setup-field-clearance", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "rules.track_width", crate::tr!("board-setup-field-track-width", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "rules.via_size", crate::tr!("board-setup-field-via-size", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "rules.via_drill", crate::tr!("board-setup-field-via-drill", context: "Field label"), false),
        ];
        let constraints = vec![
            reflected_setting_field(board, pending, unit, "rules.min_track_width", crate::tr!("board-setup-field-min-track-width", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "rules.min_clearance", crate::tr!("board-setup-field-min-clearance", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "rules.min_via_diameter", crate::tr!("board-setup-field-min-via-diam", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "rules.min_through_hole", crate::tr!("board-setup-field-min-through-hole", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "rules.min_hole_clearance", crate::tr!("board-setup-field-min-hole-clear", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "rules.min_copper_edge_clearance", crate::tr!("board-setup-field-min-edge-clear", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "rules.min_hole_to_hole", crate::tr!("board-setup-field-min-hole-hole", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "rules.min_annular_ring", crate::tr!("board-setup-field-min-annular", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "rules.min_silk_clearance", crate::tr!("board-setup-field-min-silk-clear", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "rules.min_resolved_spokes", crate::tr!("board-setup-field-min-spokes", context: "Field label"), false),
        ];
        let zones = vec![
            reflected_setting_field(board, pending, unit, "defaults.zone.clearance", crate::tr!("board-setup-field-zone-clearance", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "defaults.zone.min_width", crate::tr!("board-setup-field-zone-min-width", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "defaults.zone.pad_connection", crate::tr!("board-setup-field-zone-pad-conn", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "defaults.zone.thermal_gap", crate::tr!("board-setup-field-zone-thermal-gap", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "defaults.zone.thermal_bridge_width", crate::tr!("board-setup-field-zone-bridge", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "zones.auto_refill", crate::tr!("board-setup-field-zones-auto-refill", context: "Field label"), false),
        ];
        vec![
            FormSection::new(crate::tr!("board-setup-sec-routing-defaults", context: "Section heading"), routing),
            FormSection::new(crate::tr!("board-setup-sec-constraints", context: "Section heading"), constraints),
            FormSection::new(crate::tr!("board-setup-sec-zone-defaults", context: "Section heading"), zones).with_default_open(false),
        ]
    }

    fn build_commands(
        &self,
        pending: &BTreeMap<String, String>,
        _board: Option<&Board>,
        _unit: LengthUnit,
    ) -> Vec<BatchCommand> {
        build_setup_set_commands(pending, DESIGN_RULES_PATHS)
    }

    fn default_values(&self, _board: &Board) -> Vec<(String, String)> {
        defaults_for_paths(DESIGN_RULES_PATHS)
    }
}

struct NetClassesPage;

impl BoardSetupPage for NetClassesPage {
    fn id(&self) -> &'static str {
        "net_classes"
    }

    fn title(&self) -> String {
        crate::tr!("board-setup-page-net-classes", context: "Board Setup page title")
    }

    fn keywords(&self) -> &'static [&'static str] {
        &["netclass", "clearance", "width", "via", "differential"]
    }

    fn required_commands(&self) -> &'static [&'static str] {
        &["netclass.set"]
    }

    fn sections(
        &self,
        board: &Board,
        pending: &BTreeMap<String, String>,
        unit: LengthUnit,
    ) -> Vec<FormSection> {
        let mut sections = Vec::new();
        for nc in board.rules.netclasses() {
            let prefix = format!("netclass.{}.", nc.name);
            let clearance = pending
                .get(&format!("{prefix}clearance"))
                .and_then(|s| parse_length(s, unit).ok())
                .map(Some)
                .unwrap_or(nc.clearance);
            let track_width = pending
                .get(&format!("{prefix}track_width"))
                .and_then(|s| parse_length(s, unit).ok())
                .map(Some)
                .unwrap_or(nc.track_width);
            let via_diameter = pending
                .get(&format!("{prefix}via_diameter"))
                .and_then(|s| parse_length(s, unit).ok())
                .map(Some)
                .unwrap_or(nc.via_diameter);
            let via_drill = pending
                .get(&format!("{prefix}via_drill"))
                .and_then(|s| parse_length(s, unit).ok())
                .map(Some)
                .unwrap_or(nc.via_drill);

            let kind = FieldKind::Length {
                unit,
                optional: true,
            };
            let fields = vec![
                FormField::new(
                    format!("{prefix}clearance"),
                    crate::tr!("board-setup-field-clearance", context: "Field label"),
                    kind.clone(),
                    FieldValue::OptLength(clearance),
                ),
                FormField::new(
                    format!("{prefix}track_width"),
                    crate::tr!("board-setup-field-track-width", context: "Field label"),
                    kind.clone(),
                    FieldValue::OptLength(track_width),
                ),
                FormField::new(
                    format!("{prefix}via_diameter"),
                    crate::tr!("board-setup-field-via-size", context: "Field label"),
                    kind.clone(),
                    FieldValue::OptLength(via_diameter),
                ),
                FormField::new(
                    format!("{prefix}via_drill"),
                    crate::tr!("board-setup-field-via-drill", context: "Field label"),
                    kind,
                    FieldValue::OptLength(via_drill),
                ),
            ];
            sections.push(FormSection::new(nc.name.clone(), fields));
        }
        sections
    }

    fn build_commands(
        &self,
        pending: &BTreeMap<String, String>,
        board: Option<&Board>,
        unit: LengthUnit,
    ) -> Vec<BatchCommand> {
        #[derive(Default)]
        struct ClassEdits<'a> {
            clearance: Option<&'a str>,
            track_width: Option<&'a str>,
            via_diameter: Option<&'a str>,
            via_drill: Option<&'a str>,
        }

        fn convert_len_mm(val: &str, unit: LengthUnit) -> Option<String> {
            let trimmed = val.trim();
            if trimmed == "-" || trimmed.is_empty() {
                // `netclass.set` has no syntax to clear an optional field to `None`.
                return None;
            }
            Some(match parse_length(trimmed, unit) {
                Ok(nm) => fmt_mm(nm),
                Err(_) => trimmed.to_owned(),
            })
        }

        let mut per_class: BTreeMap<&str, ClassEdits<'_>> = BTreeMap::new();
        for (key, val) in pending {
            let Some(rest) = key.strip_prefix("netclass.") else {
                continue;
            };
            let Some((class_name, prop)) = rest.rsplit_once('.') else {
                continue;
            };
            let entry = per_class.entry(class_name).or_default();
            match prop {
                "clearance" => entry.clearance = Some(val.as_str()),
                "track_width" => entry.track_width = Some(val.as_str()),
                "via_diameter" => entry.via_diameter = Some(val.as_str()),
                "via_drill" => entry.via_drill = Some(val.as_str()),
                _ => {}
            }
        }

        let default_nc = board.and_then(|b| b.rules.netclasses().iter().find(|c| c.name == "Default"));
        let mut commands = Vec::new();
        for (name, edits) in per_class {
            let mut args = Vec::new();
            if let Some(mm) = edits.clearance.and_then(|v| convert_len_mm(v, unit)) {
                args.push(format!("clearance={mm}"));
            }
            if let Some(mm) = edits.track_width.and_then(|v| convert_len_mm(v, unit)) {
                args.push(format!("width={mm}"));
            }

            let dia_mm = edits.via_diameter.and_then(|v| convert_len_mm(v, unit));
            let drill_mm = edits.via_drill.and_then(|v| convert_len_mm(v, unit));
            if dia_mm.is_some() || drill_mm.is_some() {
                let nc = board.and_then(|b| b.rules.netclasses().iter().find(|c| c.name == name));
                let cur_dia = nc
                    .and_then(|c| c.via_diameter)
                    .or_else(|| default_nc.and_then(|c| c.via_diameter))
                    .or_else(|| board.map(|b| b.rules.via_size));
                let cur_drill = nc
                    .and_then(|c| c.via_drill)
                    .or_else(|| default_nc.and_then(|c| c.via_drill))
                    .or_else(|| board.map(|b| b.rules.via_drill));
                if let (Some(d), Some(h)) = (
                    dia_mm.or_else(|| cur_dia.map(fmt_mm)),
                    drill_mm.or_else(|| cur_drill.map(fmt_mm)),
                ) {
                    args.push(format!("via={d}/{h}"));
                }
            }

            if !args.is_empty() {
                commands.push(BatchCommand {
                    id: "netclass.set".to_owned(),
                    params: Params::new()
                        .text("name", name)
                        .text("settings", &args.join(" ")),
                    error_context: Some(format!("netclass {name}")),
                });
            }
        }
        commands
    }
}

const MASK_PASTE_PATHS: &[&str] = &[
    "rules.pad_to_mask",
    "rules.min_mask_web",
    "rules.mask_to_copper_clearance",
    "rules.pad_to_paste",
    "rules.pad_to_paste_ratio",
    "rules.tent_vias_front",
    "rules.tent_vias_back",
];

struct MaskPastePage;

impl BoardSetupPage for MaskPastePage {
    fn id(&self) -> &'static str {
        "mask_paste"
    }

    fn title(&self) -> String {
        crate::tr!("board-setup-page-mask-paste", context: "Board Setup page title")
    }

    fn keywords(&self) -> &'static [&'static str] {
        &["solder mask", "solder paste", "tenting", "web"]
    }

    fn required_commands(&self) -> &'static [&'static str] {
        &["setup.set"]
    }

    fn sections(
        &self,
        board: &Board,
        pending: &BTreeMap<String, String>,
        unit: LengthUnit,
    ) -> Vec<FormSection> {
        let mask = vec![
            reflected_setting_field(board, pending, unit, "rules.pad_to_mask", crate::tr!("board-setup-field-pad-to-mask", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "rules.min_mask_web", crate::tr!("board-setup-field-min-mask-web", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "rules.mask_to_copper_clearance", crate::tr!("board-setup-field-mask-copper", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "rules.tent_vias_front", crate::tr!("board-setup-field-tent-front", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "rules.tent_vias_back", crate::tr!("board-setup-field-tent-back", context: "Field label"), false),
        ];
        let paste = vec![
            reflected_setting_field(board, pending, unit, "rules.pad_to_paste", crate::tr!("board-setup-field-pad-to-paste", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "rules.pad_to_paste_ratio", crate::tr!("board-setup-field-paste-ratio", context: "Field label"), false),
        ];
        vec![
            FormSection::new(crate::tr!("board-setup-sec-solder-mask", context: "Section heading"), mask),
            FormSection::new(crate::tr!("board-setup-sec-solder-paste", context: "Section heading"), paste),
        ]
    }

    fn build_commands(
        &self,
        pending: &BTreeMap<String, String>,
        _board: Option<&Board>,
        _unit: LengthUnit,
    ) -> Vec<BatchCommand> {
        build_setup_set_commands(pending, MASK_PASTE_PATHS)
    }

    fn default_values(&self, _board: &Board) -> Vec<(String, String)> {
        defaults_for_paths(MASK_PASTE_PATHS)
    }
}

struct PredefinedSizesPage;

impl BoardSetupPage for PredefinedSizesPage {
    fn id(&self) -> &'static str {
        "predefined_sizes"
    }

    fn title(&self) -> String {
        crate::tr!("board-setup-page-predefined-sizes", context: "Board Setup page title")
    }

    fn keywords(&self) -> &'static [&'static str] {
        &["tracks", "vias", "diff pair", "widths"]
    }

    fn required_commands(&self) -> &'static [&'static str] {
        &["setup.sizes"]
    }

    fn sections(
        &self,
        board: &Board,
        _pending: &BTreeMap<String, String>,
        unit: LengthUnit,
    ) -> Vec<FormSection> {
        let tracks: Vec<FormField> = board
            .sizes
            .track_widths
            .iter()
            .enumerate()
            .map(|(i, &w)| {
                FormField::new(
                    format!("sizes.track.{i}"),
                    format!("Track {}", i + 1),
                    FieldKind::Length {
                        unit,
                        optional: false,
                    },
                    FieldValue::Length(w),
                )
                .read_only(true)
            })
            .collect();
        let vias: Vec<FormField> = board
            .sizes
            .via_sizes
            .iter()
            .enumerate()
            .map(|(i, v)| {
                FormField::new(
                    format!("sizes.via.{i}"),
                    format!("Via {}", i + 1),
                    FieldKind::Size { unit },
                    FieldValue::Size(v.diameter, v.drill),
                )
                .read_only(true)
            })
            .collect();
        vec![
            FormSection::new(
                crate::tr!("board-setup-sec-track-widths", context: "Section heading"),
                tracks,
            ),
            FormSection::new(
                crate::tr!("board-setup-sec-via-sizes", context: "Section heading"),
                vias,
            ),
        ]
    }
}

const FORMATTING_PATHS: &[&str] = &[
    "sheet.size",
    "dimension.unit",
    "dimension.precision",
    "dimension.prefix",
    "dimension.suffix",
    "dimension.arrow",
    "dimension.arrow_size",
    "dimension.text_size",
    "dimension.text_offset",
    "dimension.text_orientation",
    "dimension.ext_offset",
];

struct FormattingPage;

impl BoardSetupPage for FormattingPage {
    fn id(&self) -> &'static str {
        "formatting"
    }

    fn title(&self) -> String {
        crate::tr!("board-setup-page-formatting", context: "Board Setup page title")
    }

    fn keywords(&self) -> &'static [&'static str] {
        &["sheet", "paper", "dimension", "units", "precision", "arrow"]
    }

    fn required_commands(&self) -> &'static [&'static str] {
        &["setup.set"]
    }

    fn sections(
        &self,
        board: &Board,
        pending: &BTreeMap<String, String>,
        unit: LengthUnit,
    ) -> Vec<FormSection> {
        let sheet = vec![reflected_setting_field(
            board,
            pending,
            unit,
            "sheet.size",
            crate::tr!("board-setup-field-sheet-size", context: "Field label"),
            false,
        )];
        let dims = vec![
            reflected_setting_field(board, pending, unit, "dimension.unit", crate::tr!("board-setup-field-dim-unit", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "dimension.precision", crate::tr!("board-setup-field-dim-precision", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "dimension.prefix", crate::tr!("board-setup-field-dim-prefix", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "dimension.suffix", crate::tr!("board-setup-field-dim-suffix", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "dimension.arrow", crate::tr!("board-setup-field-dim-arrow", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "dimension.arrow_size", crate::tr!("board-setup-field-dim-arrow-size", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "dimension.text_size", crate::tr!("board-setup-field-dim-text-size", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "dimension.text_offset", crate::tr!("board-setup-field-dim-text-offset", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "dimension.text_orientation", crate::tr!("board-setup-field-dim-text-orient", context: "Field label"), false),
            reflected_setting_field(board, pending, unit, "dimension.ext_offset", crate::tr!("board-setup-field-dim-ext-offset", context: "Field label"), false),
        ];
        vec![
            FormSection::new(
                crate::tr!("board-setup-sec-drawing-sheet", context: "Section heading"),
                sheet,
            ),
            FormSection::new(
                crate::tr!("board-setup-sec-dimensions", context: "Section heading"),
                dims,
            ),
        ]
    }

    fn build_commands(
        &self,
        pending: &BTreeMap<String, String>,
        _board: Option<&Board>,
        _unit: LengthUnit,
    ) -> Vec<BatchCommand> {
        build_setup_set_commands(pending, FORMATTING_PATHS)
    }

    fn default_values(&self, _board: &Board) -> Vec<(String, String)> {
        defaults_for_paths(FORMATTING_PATHS)
    }
}
