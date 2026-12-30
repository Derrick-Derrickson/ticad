//! The Padstack Editor panel (T3.149, REQ_LIB_031, ARCH_LIB_003, ARCH_UI_010): a form, a
//! per-layer table and a live preview (top view of one layer and a cross-section through the
//! stack) of a named pad or via padstack.
//!
//! The panel edits a [`PadstackDef`] in memory. An edit that the library would refuse is shown
//! with its reason and changes nothing. `New` starts a definition; `Save` and `Save As` write it
//! with `padstack.new` and `padstack.save`, which take the whole definition as their
//! `definition` parameter. Libraries are listed and read on worker threads (UIG-107).
//!
//! The library model has one hole offset for all layers, so the offset column of the table shows
//! that value and it is edited in the Drill section.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::Duration;

use egui::{ComboBox, CornerRadius, Pos2, Rect, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind, Ui, Vec2};
use ticad_edit::appearance::{Appearance, Color};
use ticad_edit::canvas_theme::CanvasTheme;
use ticad_engine::command::Params;
use ticad_engine::Reply;
use ticad_lib::padstack_expr::is_expression;
use ticad_lib::padstack_lib::{pad_type_name, parse_pad_type, parse_via_kind};
use ticad_lib::{DrillDef, PadstackDef, PadstackError, PadstackKind, PadstackLibs, PadstackScope, ViaLayers};
use ticad_model::board::{PadKind, PadShape};
use ticad_model::layer::LayerId;
use ticad_model::numeric::{LengthUnit, UDEG_PER_DEG};
use ticad_model::padstack::{
    BackDrill, BackDrillCut, BackDrillStop, Dependent, Face, HoleSlot, LayerExtra, LayerShape, PadstackMode,
    PostMachining, PostMachiningMode, SlotShape,
};
use ticad_model::stack::{LayerStack, StackKind, ViaKind};
use ticad_model::units::{Nm, Point};
use ticad_model::Board;

use crate::app::{Shell, ShellState};
use crate::dialogs::stack_preview::{build_stack_cross_section_layout, StackCrossSectionLayout};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tokens::{self, Tokens};
use crate::tr;
use crate::widgets::{
    eval_length_expr, format_length_field, CellValue, ColumnKind, FieldKind, FieldValue, FormField, FormSection,
    ItemTable, ItemTableState, PropertyForm, PropertyFormOptions, TableColumn, TableModel, TableRow,
};

/// Stable panel identifier used in saved layouts and `panel.show padstack_editor` (UIG-021).
pub const PANEL_ID: &str = "padstack_editor";

/// Below this width the two previews are stacked.
const STACK_PREVIEWS: f32 = 300.0;
/// From this width the form sits beside the preview and table instead of below them.
const SIDE_BY_SIDE: f32 = 720.0;
const FORM_WIDTH: f32 = 340.0;
const PREVIEW_HEIGHT: f32 = 200.0;
const MM: Nm = 1_000_000;
/// The name a definition has while it is edited; saving gives it its real one.
const DRAFT_NAME: &str = "padstack";

/// Columns of the per-layer table, in order.
const COL_SHAPE: usize = 1;
const COL_WIDTH: usize = 2;
const COL_HEIGHT: usize = 3;
const COL_ANTI_PAD: usize = 5;
const COL_THERMAL: usize = 6;

struct Draft {
    /// Tells this draft from those before and after it.
    id: u64,
    def: PadstackDef,
    /// What the name field holds.
    name: String,
    /// The library definition this one was read from or last saved as.
    opened: Option<Origin>,
}

/// A definition of a library, and the board that was open when it was read or written.
struct Origin {
    scope: PadstackScope,
    name: String,
    board: Option<PathBuf>,
}

impl Origin {
    /// Another board has another project library: a later `Save` must not overwrite there.
    fn holds_on(&self, board: &Option<PathBuf>) -> bool {
        self.scope == PadstackScope::Global || self.board == *board
    }
}

enum Loaded {
    Names(Result<Vec<(PadstackScope, String)>, String>),
    Def(Origin, Result<Box<PadstackDef>, String>),
}

struct Saving {
    rx: Receiver<Reply>,
    /// The draft that was saved: the reply says nothing about one that replaced it.
    draft: u64,
    origin: Origin,
}

/// What the cross-section shows of a definition.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SectionShape {
    /// Copper layers with a pad, top to bottom.
    pub pads: Vec<LayerId>,
    /// First and last layer of the plated or unplated barrel.
    pub barrel: Option<(LayerId, LayerId)>,
    /// Back-drills as (face, depth from the top copper face at which the cut ends, diameter).
    pub back_drills: Vec<(Face, Nm, Nm)>,
    /// Counterbores and countersinks as (face, mode, depth into the board, diameter).
    pub post_machining: Vec<(Face, PostMachiningMode, Nm, Nm)>,
}

/// Dockable Padstack Editor panel (UIG-089).
pub struct PadstackEditorPanel {
    draft: Option<Draft>,
    form: PropertyForm,
    table: ItemTableState,
    revision: u64,
    preview_layer: LayerId,
    /// The library chosen; `None` follows whether a board is open.
    scope: Option<PadstackScope>,
    names: Vec<(PadstackScope, String)>,
    /// The board the names were listed for; `None` asks for a new listing.
    listed_for: Option<Option<PathBuf>>,
    tx: Sender<Loaded>,
    rx: Receiver<Loaded>,
    saving: Option<Saving>,
    /// `Save` or `Save As` (true) was pressed; done once the fields have committed their text.
    save_requested: Option<bool>,
    /// The last outcome, and whether it is an error.
    message: Option<(bool, String)>,
    panel_rect: Option<Rect>,
    top_view_rect: Option<Rect>,
    section_rect: Option<Rect>,
}

impl Default for PadstackEditorPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl PadstackEditorPanel {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            draft: None,
            form: PropertyForm::new(PANEL_ID),
            table: ItemTableState::new(egui::Id::unique("padstack_editor_layers")),
            revision: 0,
            preview_layer: LayerId::F_CU,
            scope: None,
            names: Vec::new(),
            listed_for: None,
            tx,
            rx,
            saving: None,
            save_requested: None,
            message: None,
            panel_rect: None,
            top_view_rect: None,
            section_rect: None,
        }
    }

    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Trailing)
    }

    /// Register the Padstack Editor panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    /// The definition being edited.
    pub fn draft(&self) -> Option<&PadstackDef> {
        self.draft.as_ref().map(|d| &d.def)
    }

    /// The layer the top view shows.
    pub fn preview_layer(&self) -> LayerId {
        self.preview_layer
    }

    /// The last outcome or refusal shown.
    pub fn message(&self) -> Option<&str> {
        self.message.as_ref().map(|m| m.1.as_str())
    }

    pub fn panel_rect(&self) -> Option<Rect> {
        self.panel_rect
    }

    pub fn top_view_rect(&self) -> Option<Rect> {
        self.top_view_rect
    }

    pub fn section_rect(&self) -> Option<Rect> {
        self.section_rect
    }

    fn scope(&self, state: &ShellState) -> PadstackScope {
        match self.scope {
            Some(PadstackScope::Project) | None if state.board_path.is_some() => PadstackScope::Project,
            _ => PadstackScope::Global,
        }
    }

    fn set_draft(&mut self, def: PadstackDef, name: String, opened: Option<Origin>) {
        self.revision += 1;
        self.draft = Some(Draft { id: self.revision, def, name, opened });
        // A new form: what was typed into the last definition does not belong to this one.
        self.form = PropertyForm::new(PANEL_ID);
        self.table.editing = None;
        self.preview_layer = LayerId::F_CU;
        self.message = None;
    }

    fn poll(&mut self, state: &ShellState, ctx: &egui::Context) {
        while let Ok(loaded) = self.rx.try_recv() {
            match loaded {
                Loaded::Names(Ok(names)) => self.names = names,
                Loaded::Names(Err(e)) => self.message = Some((true, e)),
                Loaded::Def(origin, Ok(mut def)) => {
                    def.name = DRAFT_NAME.to_owned();
                    self.set_draft(*def, origin.name.clone(), Some(origin));
                }
                Loaded::Def(_, Err(e)) => self.message = Some((true, e)),
            }
        }
        if let Some(saving) = self.saving.take() {
            match saving.rx.try_recv() {
                Ok(reply) => {
                    let mut text = reply.text;
                    if !reply.is_error {
                        if let Some(d) = self.draft.as_mut().filter(|d| d.id == saving.draft) {
                            let typed = d.name.trim();
                            if typed.is_empty() || typed == saving.origin.name {
                                d.name = saving.origin.name.clone();
                            } else {
                                // `Save` of an opened definition keeps its name; the typed one
                                // stays in the field for `Save As`.
                                text = format!("{text}\n{}", tr!("padstack-editor-name-unused", name = typed));
                            }
                            d.opened = Some(saving.origin);
                        }
                        self.listed_for = None;
                    }
                    self.message = Some((reply.is_error, text));
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(10));
                    self.saving = Some(saving);
                }
                Err(TryRecvError::Disconnected) => {}
            }
        }
        // Also catches a definition or a save reply that arrived after the board changed.
        if let Some(d) = self.draft.as_mut() {
            d.opened = d.opened.take().filter(|o| o.holds_on(&state.board_path));
        }
        if self.listed_for.as_ref() != Some(&state.board_path) {
            let board = state.board_path.clone();
            self.listed_for = Some(board.clone());
            let (tx, ctx) = (self.tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                let names = PadstackLibs::for_board(board.as_deref())
                    .list()
                    .map(|l| l.into_iter().map(|(scope, name, _)| (scope, name)).collect())
                    .map_err(|e| e.to_string());
                if tx.send(Loaded::Names(names)).is_ok() {
                    ctx.request_repaint();
                }
            });
        }
    }

    fn open(&self, state: &ShellState, scope: PadstackScope, name: String, ctx: &egui::Context) {
        let origin = Origin { scope, name, board: state.board_path.clone() };
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let def = PadstackLibs::for_board(origin.board.as_deref())
                .library(scope)
                .and_then(|l| l.load(&origin.name))
                .map(Box::new)
                .map_err(|e| e.to_string());
            if tx.send(Loaded::Def(origin, def)).is_ok() {
                ctx.request_repaint();
            }
        });
    }

    /// `Save` writes an opened definition back where it came from; `Save As`, and `Save` of a
    /// new one, create a definition of the name in the name field.
    fn save(&mut self, state: &ShellState, save_as: bool) {
        let chosen = self.scope(state);
        let Some(draft) = &self.draft else { return };
        let (command, scope, name) = match &draft.opened {
            Some(o) if !save_as => ("padstack.save", o.scope, o.name.clone()),
            _ => ("padstack.new", chosen, draft.name.trim().to_owned()),
        };
        if name.is_empty() {
            let why = tr!("padstack-editor-name-needed", context: "Refusal to save a padstack without a name");
            self.message = Some((true, why));
            return;
        }
        let definition = draft.def.to_text().lines().map(str::trim).collect::<Vec<_>>().join(" ");
        let params = Params::new().text("name", &name).text("scope", scope.as_str()).text("definition", &definition);
        let (draft, origin) = (draft.id, Origin { scope, name, board: state.board_path.clone() });
        self.saving = Some(Saving { rx: state.handle.invoke(command, params), draft, origin });
    }

    fn toolbar(&mut self, ui: &mut Ui, state: &ShellState, tokens: &Tokens) {
        let scope = self.scope(state);
        ui.horizontal_wrapped(|ui| {
            let library = tr!("padstack-editor-library", context: "Label of the padstack library chooser");
            label(ui, tokens, &library);
            let shown = scope_title(scope);
            let resp = ComboBox::from_id_salt("padstack_editor_library").selected_text(shown.clone()).show_ui(ui, |ui| {
                for s in [PadstackScope::Project, PadstackScope::Global] {
                    let usable = s == PadstackScope::Global || state.board_path.is_some();
                    if ui.add_enabled(usable, egui::Button::selectable(s == scope, scope_title(s))).clicked() {
                        self.scope = Some(s);
                    }
                }
            });
            crate::a11y::label_response(&resp.response, egui::accesskit::Role::ComboBox, format!("{library} {shown}"));

            let open = tr!("padstack-editor-open", context: "Label of the chooser that opens a padstack");
            label(ui, tokens, &open);
            let current = self
                .draft
                .as_ref()
                .and_then(|d| d.opened.as_ref())
                .filter(|o| o.scope == scope)
                .map(|o| o.name.clone())
                .unwrap_or_else(|| tr!("padstack-editor-choose", context: "No padstack chosen yet"));
            let mut picked = None;
            let resp = ComboBox::from_id_salt("padstack_editor_open").selected_text(current.clone()).show_ui(ui, |ui| {
                for (_, name) in self.names.iter().filter(|n| n.0 == scope) {
                    if ui.selectable_label(*name == current, name).clicked() {
                        picked = Some(name.clone());
                    }
                }
            });
            crate::a11y::label_response(&resp.response, egui::accesskit::Role::ComboBox, format!("{open} {current}"));
            if resp.response.clicked() {
                // A console or agent may have changed the libraries since they were listed.
                self.listed_for = None;
            }
            if let Some(name) = picked {
                self.open(state, scope, name, ui.ctx());
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr!("btn-padstack-new-pad", context: "Start a new pad padstack")).clicked() {
                self.set_draft(new_pad(), String::new(), None);
            }
            if ui.button(tr!("btn-padstack-new-via", context: "Start a new via padstack")).clicked() {
                let copper = copper_layers(&stack_of(state));
                self.set_draft(new_via(&copper), String::new(), None);
            }
            // They act on the open definition, so they come with it.
            if self.draft.is_some() {
                let idle = self.saving.is_none();
                if ui.add_enabled(idle, egui::Button::new(tr!("btn-padstack-save", context: "Save the padstack"))).clicked() {
                    self.save_requested = Some(false);
                }
                let save_as = tr!("btn-padstack-save-as", context: "Save the padstack under the name in the name field");
                if ui.add_enabled(idle, egui::Button::new(save_as)).clicked() {
                    self.save_requested = Some(true);
                }
            }
        });
        if let Some((error, text)) = &self.message {
            let colour = if *error { tokens.fg_negative } else { tokens.fg_text };
            let resp = ui.add(egui::Label::new(RichText::new(text).font(tokens.text_small.clone()).color(colour)).wrap());
            crate::a11y::label_response(&resp, egui::accesskit::Role::Label, text);
        }
    }

    fn form_ui(&mut self, ui: &mut Ui, state: &ShellState, tokens: &Tokens, stack: &LayerStack) {
        let unit = active_unit(state);
        let copper = copper_layers(stack);
        let Some(draft) = &self.draft else { return };
        let sections = sections(&draft.def, &draft.name, unit, &copper);
        let edits = self.form.show(ui, &sections, tokens, &PropertyFormOptions::panel(unit));
        for edit in edits {
            let Some(draft) = self.draft.as_mut() else { return };
            if edit.name == "name" {
                draft.name = edit.value;
                continue;
            }
            match apply_field(&draft.def, &edit.name, &edit.value, unit, &copper) {
                Ok(def) => {
                    draft.def = def;
                    self.message = None;
                    self.revision += 1;
                }
                Err(why) => {
                    let valid = sections.iter().flat_map(|s| &s.fields).find(|f| f.name == edit.name).map(|f| edit_text(&f.value, unit));
                    self.form.reject_field(&edit.name, valid.unwrap_or_default(), why.clone());
                    self.message = Some((true, why));
                }
            }
        }
    }

    fn table_ui(&mut self, ui: &mut Ui, state: &ShellState, tokens: &Tokens, stack: &LayerStack) {
        let unit = active_unit(state);
        let copper = copper_layers(stack);
        let Some(draft) = &self.draft else { return };
        let model = layer_table(&draft.def, &copper, unit, self.revision);
        let selection: HashSet<u64> = [u64::from(self.preview_layer.0)].into();
        let rows = model.rows.len().min(8) as f32;
        let height = tokens.control + tokens.space_s + (tokens.row + ui.spacing().item_spacing.y) * (rows + 1.0) + 20.0;
        let out = ui
            .allocate_ui(Vec2::new(ui.available_width(), height), |ui| {
                ui.set_min_height(height);
                ItemTable::show(ui, tokens, &model, &mut self.table, &selection)
            })
            .inner;
        if let Some(row) = out.selection_change.and_then(|s| s.into_iter().next()) {
            self.preview_layer = LayerId(row as u8);
        }
        if let Some(cell) = out.edited_cell {
            let (layer, CellValue::Text(text)) = (LayerId(cell.row_id as u8), cell.value) else { return };
            let Some(draft) = self.draft.as_mut() else { return };
            match apply_cell(&draft.def, layer, cell.col, &text, unit, &copper) {
                Ok(def) => {
                    draft.def = def;
                    self.message = None;
                    self.revision += 1;
                }
                Err(why) => self.message = Some((true, format!("{}: {why}", layer.name()))),
            }
        }
    }

    fn preview_ui(&mut self, ui: &mut Ui, state: &ShellState, tokens: &Tokens, stack: &LayerStack) {
        let unit = active_unit(state);
        let Some(draft) = &self.draft else { return };
        let layers = table_layers(&draft.def, &copper_layers(stack));
        if !layers.contains(&self.preview_layer) {
            self.preview_layer = layers.first().copied().unwrap_or(LayerId::F_CU);
        }
        let title = tr!("padstack-editor-preview-layer", context: "Label of the chooser of the layer the preview shows");
        ui.horizontal(|ui| {
            label(ui, tokens, &title);
            let shown = self.preview_layer.name();
            let resp = ComboBox::from_id_salt("padstack_editor_preview_layer").selected_text(shown.clone()).show_ui(ui, |ui| {
                for l in &layers {
                    ui.selectable_value(&mut self.preview_layer, *l, l.name());
                }
            });
            crate::a11y::label_response(&resp.response, egui::accesskit::Role::ComboBox, format!("{title} {shown}"));
        });
        let (appearance, theme) = state.appearance_and_theme();
        let colours = Colours { appearance, theme };
        let Some(draft) = &self.draft else { return };
        let available = ui.available_width();
        let beside = available >= STACK_PREVIEWS;
        let width = if beside { (available - ui.spacing().item_spacing.x) * 0.5 } else { available.max(100.0) };
        let layout = egui::Layout::from_main_dir_and_cross_align(if beside { egui::Direction::LeftToRight } else { egui::Direction::TopDown }, egui::Align::Min);
        ui.allocate_ui_with_layout(Vec2::new(available, PREVIEW_HEIGHT), layout, |ui| {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, PREVIEW_HEIGHT), Sense::hover());
            let name = tr!("padstack-editor-top-view", layer = self.preview_layer.name().as_str());
            crate::a11y::label_response(&resp, egui::accesskit::Role::Image, &name);
            paint_top_view(&ui.painter_at(rect), rect, &draft.def, self.preview_layer, tokens, &colours);
            self.top_view_rect = Some(rect);

            let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, PREVIEW_HEIGHT), Sense::hover());
            let name = tr!("padstack-editor-cross-section", context: "Name of the cross-section preview");
            crate::a11y::label_response(&resp, egui::accesskit::Role::Image, &name);
            let mut board = Board::default();
            board.stack = stack.clone();
            let layout = build_stack_cross_section_layout(&board, &colours.theme, unit);
            paint_section(&ui.painter_at(rect), rect, &draft.def, stack, &layout, tokens, &colours);
            self.section_rect = Some(rect);
        });
        // A via span the board's stack does not have can be saved, but not applied to this board.
        if let Some(snap) = &state.snapshot
            && let Err(e) = draft.def.check_span(&snap.board)
        {
            let text = e.to_string();
            let resp = ui.add(egui::Label::new(RichText::new(&text).font(tokens.text_small.clone()).color(tokens.fg_neutral)).wrap());
            crate::a11y::label_response(&resp, egui::accesskit::Role::Label, &text);
        }
    }
}

impl Panel for PadstackEditorPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!("panel-padstack-editor-title", context: "Title of the Padstack Editor panel")
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();
        self.poll(state, ui.ctx());
        self.panel_rect = Some(ui.max_rect());
        let stack = stack_of(state);
        ScrollArea::vertical().id_salt("padstack_editor_scroll").auto_shrink([false, false]).show(ui, |ui| {
            self.toolbar(ui, state, &tokens);
            if self.draft.is_none() {
                (self.top_view_rect, self.section_rect) = (None, None);
                let text = tr!("padstack-editor-empty", context: "Placeholder of the Padstack Editor with nothing open");
                let resp = ui.add(egui::Label::new(RichText::new(&text).color(tokens.fg_inactive)).wrap());
                crate::a11y::label_response(&resp, egui::accesskit::Role::Label, &text);
                return;
            }
            ui.separator();
            if ui.available_width() >= SIDE_BY_SIDE {
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(Vec2::new(FORM_WIDTH, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(FORM_WIDTH);
                        self.form_ui(ui, state, &tokens, &stack);
                    });
                    ui.vertical(|ui| {
                        self.preview_ui(ui, state, &tokens, &stack);
                        self.table_ui(ui, state, &tokens, &stack);
                    });
                });
            } else {
                self.preview_ui(ui, state, &tokens, &stack);
                self.table_ui(ui, state, &tokens, &stack);
                self.form_ui(ui, state, &tokens, &stack);
            }
        });
        if let Some(save_as) = self.save_requested.take() {
            self.save(state, save_as);
            ui.ctx().request_repaint();
        }
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

fn label(ui: &mut Ui, tokens: &Tokens, text: &str) {
    let resp = ui.label(RichText::new(text).font(tokens.text_body.clone()).color(tokens.fg_text));
    crate::a11y::label_response(&resp, egui::accesskit::Role::Label, text);
}

fn scope_title(scope: PadstackScope) -> String {
    match scope {
        PadstackScope::Project => tr!("padstack-editor-scope-project", context: "The padstack library beside the board"),
        PadstackScope::Global => tr!("padstack-editor-scope-global", context: "The user's padstack library"),
    }
}

fn active_unit(state: &ShellState) -> LengthUnit {
    state.units_handle.as_ref().map_or_else(|| state.editor.display_unit(), |u| u.get().unit)
}

/// The board's stack, or a two-layer one when there is no board.
fn stack_of(state: &ShellState) -> LayerStack {
    match &state.snapshot {
        Some(s) if !s.board.stack.layers.is_empty() => s.board.stack.clone(),
        _ => LayerStack::default_for(&["F.Cu".to_owned(), "B.Cu".to_owned()], 1_600_000),
    }
}

fn copper_layers(stack: &LayerStack) -> Vec<LayerId> {
    let found: Vec<LayerId> = stack.layers.iter().filter(|l| l.kind == StackKind::Copper).filter_map(|l| LayerId::from_name(&l.name)).collect();
    if found.is_empty() { vec![LayerId::F_CU, LayerId::B_CU] } else { found }
}

/// The copper layers from a via's first to its last.
fn span(v: ViaLayers, copper: &[LayerId]) -> Vec<LayerId> {
    let at = |l| copper.iter().position(|c| *c == l);
    match (at(v.start), at(v.end)) {
        (Some(a), Some(b)) => copper[a.min(b)..=a.max(b)].to_vec(),
        _ => vec![v.start, v.end],
    }
}

/// The layers of the table: the stack's (a via's span) and any other the definition names.
fn table_layers(def: &PadstackDef, copper: &[LayerId]) -> Vec<LayerId> {
    let mut out = match def.kind {
        PadstackKind::Via(v) => span(v, copper),
        PadstackKind::Pad(_) => copper.to_vec(),
    };
    for l in def.padstack.layers.iter().map(|x| x.0).chain(def.padstack.extra.iter().map(|x| x.0)) {
        if !out.contains(&l) {
            out.push(l);
        }
    }
    out
}

fn new_pad() -> PadstackDef {
    PadstackDef::pad(DRAFT_NAME, PadKind::Smd, PadShape::Rect, (3 * MM / 2, MM), None)
}

fn new_via(copper: &[LayerId]) -> PadstackDef {
    let (start, end) = (copper.first().copied().unwrap_or(LayerId::F_CU), copper.last().copied().unwrap_or(LayerId::B_CU));
    PadstackDef::via(DRAFT_NAME, ViaLayers { kind: ViaKind::Through, start, end }, 6 * MM / 10, 3 * MM / 10)
}

/// The copper shape and size on `layer`.
fn effective(def: &PadstackDef, layer: LayerId) -> LayerShape {
    def.padstack.layer_shape(layer).cloned().unwrap_or(LayerShape { shape: def.shape.clone(), size: def.size })
}

/// Give every copper layer a shape of its own, keeping what each has now.
fn expand_custom(def: &mut PadstackDef, copper: &[LayerId]) {
    let layers: Vec<(LayerId, LayerShape)> = table_layers(def, copper).into_iter().map(|l| (l, effective(def, l))).collect();
    if def.padstack.mode == PadstackMode::FrontInnerBack
        && let Some(inner) = def.padstack.sizing.get(&Dependent::LayerSize(LayerId::inner(1))).cloned()
    {
        for (l, _) in layers.iter().filter(|(l, _)| *l != LayerId::F_CU && *l != LayerId::B_CU) {
            def.padstack.sizing.insert(Dependent::LayerSize(*l), inner.clone());
        }
    }
    def.padstack.layers = layers;
    def.padstack.mode = PadstackMode::Custom;
}

/// Drop the per-layer shapes when every layer has the base shape.
fn collapse(def: &mut PadstackDef) {
    let same = def.padstack.layers.iter().all(|(_, s)| s.shape == def.shape && s.size == def.size);
    let sized = def.padstack.sizing.keys().any(|d| matches!(d, Dependent::LayerSize(_)));
    if same && !sized {
        def.padstack.layers.clear();
        def.padstack.mode = PadstackMode::Normal;
    }
}

/// Change the base shape and size; layers that had them keep following.
fn set_base(def: &mut PadstackDef, shape: PadShape, size: (Nm, Nm)) {
    let (old_shape, old_size) = (def.shape.clone(), def.size);
    for (l, s) in &mut def.padstack.layers {
        if s.shape == old_shape && s.size == old_size && !def.padstack.sizing.contains_key(&Dependent::LayerSize(*l)) {
            (s.shape, s.size) = (shape.clone(), size);
        }
    }
    (def.shape, def.size) = (shape, size);
}

fn shape_name(s: &PadShape) -> &'static str {
    match s {
        PadShape::Circle => "circle",
        PadShape::Rect => "rect",
        PadShape::Oval => "oval",
        PadShape::RoundRect { .. } | PadShape::RoundRectAbs { .. } => "roundrect",
        PadShape::Trapezoid { .. } => "trapezoid",
        PadShape::ChamferedRect { .. } => "chamfered_rect",
        PadShape::Custom { .. } => "custom",
    }
}

fn parse_shape_name(name: &str, old: &PadShape) -> Result<PadShape, String> {
    Ok(match name {
        n if n == shape_name(old) => old.clone(),
        "circle" => PadShape::Circle,
        "rect" => PadShape::Rect,
        "oval" => PadShape::Oval,
        "roundrect" => PadShape::RoundRect { rratio: 0.25 },
        other => return Err(tr!("padstack-editor-bad-shape", shape = other)),
    })
}

fn length(text: &str, current: Nm, unit: LengthUnit) -> Result<Nm, String> {
    eval_length_expr(text.trim(), current, unit)
}

/// A length in a table cell: the header names the unit, so only another one is written.
fn cell_length(v: Nm, unit: LengthUnit) -> String {
    let text = format_length_field(v, unit);
    match text.split_once(' ') {
        Some((figure, u)) if u.replace('µ', "u") == unit.suffix() => figure.to_owned(),
        _ => text,
    }
}

/// A length inside an expression, which reads a bare figure as millimetres.
fn expression_length(v: Nm, unit: LengthUnit) -> String {
    format_length_field(v, unit).replace(' ', "").replace('µ', "u")
}

/// A positive length for a size.
fn size_value(text: &str, current: Nm, unit: LengthUnit) -> Result<Nm, String> {
    let v = length(text, current, unit)?;
    if v > 0 { Ok(v) } else { Err(tr!("padstack-editor-positive", context: "A size of zero or less was entered")) }
}

/// Resolve the expressions and check the whole definition, as saving will.
fn checked(mut def: PadstackDef) -> Result<PadstackDef, String> {
    // The definition has no name of its own while it is edited, so the reason leaves it out.
    let why = |e: PadstackError| e.to_string().replace(&format!("padstack `{DRAFT_NAME}`: "), "");
    def.resolve_sizing().map_err(why)?;
    def.validate().map_err(why)?;
    Ok(def)
}

/// A table cell of one side or both, `W` or `WxH`, as written for the expression `text`.
fn sides(text: &str) -> (&str, &str) {
    text.split_once('x').unwrap_or((text, text))
}

/// The definition with one cell of the per-layer table changed.
fn apply_cell(def: &PadstackDef, layer: LayerId, col: usize, text: &str, unit: LengthUnit, copper: &[LayerId]) -> Result<PadstackDef, String> {
    let mut d = def.clone();
    let text = text.trim();
    let via = matches!(d.kind, PadstackKind::Via(_));
    match col {
        COL_SHAPE | COL_WIDTH | COL_HEIGHT => {
            let old = effective(&d, layer);
            let mut next = old.clone();
            let key = Dependent::LayerSize(layer);
            if col == COL_SHAPE {
                next.shape = parse_shape_name(text, &old.shape)?;
                if via && next.shape != PadShape::Circle {
                    return Err(tr!("padstack-editor-via-round", context: "A via pad was given a shape that is not round"));
                }
                if next.shape == PadShape::Circle && next.size.0 != next.size.1 {
                    next.size.1 = next.size.0;
                    d.padstack.sizing.remove(&key);
                }
            } else {
                let both = next.shape == PadShape::Circle;
                let before = d.padstack.sizing.get(&key).cloned();
                let fixed = (expression_length(old.size.0, unit), expression_length(old.size.1, unit));
                let (mut w, mut h) = before.as_deref().map_or((fixed.0.as_str(), fixed.1.as_str()), sides);
                if col == COL_WIDTH || both {
                    w = text;
                }
                if col == COL_HEIGHT || both {
                    h = text;
                }
                if !is_expression(text) {
                    let v = size_value(text, if col == COL_WIDTH { old.size.0 } else { old.size.1 }, unit)?;
                    if col == COL_WIDTH || both {
                        next.size.0 = v;
                    }
                    if col == COL_HEIGHT || both {
                        next.size.1 = v;
                    }
                }
                if is_expression(w) || is_expression(h) {
                    let joined = if w == h { w.to_owned() } else { format!("{w}x{h}") };
                    d.padstack.sizing.insert(key, joined);
                } else {
                    d.padstack.sizing.remove(&key);
                }
            }
            expand_custom(&mut d, copper);
            if let Some(entry) = d.padstack.layers.iter_mut().find(|(l, _)| *l == layer) {
                entry.1 = next.clone();
            }
            // The front layer's shape is the base one, as in a KiCad pad.
            if layer == LayerId::F_CU && !d.padstack.sizing.contains_key(&key) {
                (d.shape, d.size) = (next.shape, next.size);
            }
            collapse(&mut d);
        }
        COL_ANTI_PAD | COL_THERMAL => set_extra(&mut d, layer, col, text, unit)?,
        _ => {}
    }
    checked(d)
}

/// Set or clear the anti-pad or thermal shape of `layer`: `[shape] W[xH]`, an anti-pad's size
/// also as an expression.
fn set_extra(d: &mut PadstackDef, layer: LayerId, col: usize, text: &str, unit: LengthUnit) -> Result<(), String> {
    let anti = col == COL_ANTI_PAD;
    let at = d.padstack.extra.iter().position(|(l, _)| *l == layer);
    let mut extra = at.map_or_else(LayerExtra::default, |i| d.padstack.extra[i].1.clone());
    let slot = if anti { &mut extra.anti_pad } else { &mut extra.thermal };
    if anti {
        d.padstack.sizing.remove(&Dependent::AntiPad(layer));
    }
    if text.is_empty() {
        *slot = None;
    } else {
        let (word, size) = match text.split_once(char::is_whitespace) {
            Some((w, rest)) if matches!(w, "circle" | "rect" | "oval" | "roundrect") => (Some(w), rest.trim()),
            _ => (None, text),
        };
        let old = slot.clone();
        let current = old.as_ref().map_or((0, 0), |s| s.size);
        let expression = is_expression(size);
        let new_size = if expression && anti {
            (MM, MM)
        } else {
            let (w, h) = sides(size);
            (size_value(w, current.0, unit)?, size_value(h, current.1, unit)?)
        };
        // A shape that is not named stays; a new one is round when its sides are equal.
        let shape = match (word, &old) {
            (Some(w), _) => parse_shape_name(w, old.as_ref().map_or(&PadShape::Circle, |s| &s.shape))?,
            (None, Some(s)) if s.shape != PadShape::Circle || new_size.0 == new_size.1 => s.shape.clone(),
            _ if new_size.0 == new_size.1 => PadShape::Circle,
            _ => PadShape::Oval,
        };
        *slot = Some(LayerShape { shape, size: new_size });
        if expression && anti {
            d.padstack.sizing.insert(Dependent::AntiPad(layer), size.to_owned());
        }
    }
    let empty = extra == LayerExtra::default();
    match at {
        Some(i) if empty => {
            d.padstack.extra.remove(i);
        }
        Some(i) => d.padstack.extra[i].1 = extra,
        None if !empty => {
            d.padstack.extra.push((layer, extra));
            d.padstack.extra.sort_by_key(|x| x.0);
        }
        None => {}
    }
    Ok(())
}

/// An optional dimension that may follow an expression.
fn set_dependent(d: &mut PadstackDef, dependent: Dependent, text: &str, unit: LengthUnit) -> Result<(), String> {
    let text = text.trim();
    let field = match dependent {
        Dependent::Mask => &mut d.mask_margin,
        Dependent::Paste => &mut d.paste_margin,
        _ => &mut d.thermal_gap,
    };
    d.padstack.sizing.remove(&dependent);
    if text.is_empty() {
        *field = None;
    } else if is_expression(text) {
        // Resolving replaces the number.
        *field = Some(0);
        d.padstack.sizing.insert(dependent, text.to_owned());
    } else {
        *field = Some(length(text, field.unwrap_or(0), unit)?);
    }
    Ok(())
}

/// The layers of a via of `kind`: those it has when they suit it, else the outermost that do.
fn via_layers(kind: ViaKind, now: ViaLayers, copper: &[LayerId]) -> Result<ViaLayers, String> {
    let outer = |l| l == LayerId::F_CU || l == LayerId::B_CU;
    let wanted = match kind {
        ViaKind::Through => 2,
        ViaKind::Buried => 0,
        _ => 1,
    };
    if now.start != now.end && u8::from(outer(now.start)) + u8::from(outer(now.end)) == wanted {
        return Ok(ViaLayers { kind, ..now });
    }
    let pair = match kind {
        ViaKind::Through if copper.len() >= 2 => Some((0, copper.len() - 1)),
        ViaKind::Buried if copper.len() >= 4 => Some((1, 2)),
        ViaKind::Blind | ViaKind::Micro | ViaKind::StackedMicro | ViaKind::StaggeredMicro if copper.len() >= 3 => Some((0, 1)),
        _ => None,
    };
    let (a, b) = pair.ok_or_else(|| tr!("padstack-editor-few-layers", context: "The stack has too few layers for the via type"))?;
    Ok(ViaLayers { kind, start: copper[a], end: copper[b] })
}

fn face_of(name: &str) -> Face {
    if name.contains("_top_") { Face::Top } else { Face::Bottom }
}

/// The hole's width, or a default for a definition without one.
fn hole_width(d: &PadstackDef) -> Nm {
    d.drill.as_ref().map_or(d.size.0.min(d.size.1) / 2, |h| h.size.0)
}

fn stub_cut(d: &mut PadstackDef, face: Face) -> &mut Option<BackDrillCut> {
    match face {
        Face::Top => &mut d.padstack.back_drill.top,
        Face::Bottom => &mut d.padstack.back_drill.bottom,
    }
}

/// Post-machining and back-drill fields (`pm_top_size`, `bd_bottom_layer`, ...).
fn set_machining(d: &mut PadstackDef, name: &str, value: &str, unit: LengthUnit, copper: &[LayerId]) -> Result<(), String> {
    let face = face_of(name);
    let hole = hole_width(d);
    let what = name.rsplit('_').next().unwrap_or_default();
    if name.starts_with("pm_") {
        let at = d.padstack.post_machining.iter().position(|m| m.face == face);
        if what == "mode" {
            let mode = match value {
                "counterbore" => Some(PostMachiningMode::Counterbore),
                "countersink" => Some(PostMachiningMode::Countersink),
                _ => None,
            };
            match (at, mode) {
                (Some(i), None) => {
                    d.padstack.post_machining.remove(i);
                }
                (at, Some(mode)) => {
                    let cone = mode == PostMachiningMode::Countersink;
                    let size = at.map_or(2 * hole, |i| d.padstack.post_machining[i].size);
                    let m = PostMachining { face, mode, size, depth: if cone { 0 } else { MM / 2 }, angle: if cone { 90.0 } else { 0.0 } };
                    match at {
                        Some(i) => d.padstack.post_machining[i] = m,
                        None => d.padstack.post_machining.push(m),
                    }
                    d.padstack.post_machining.sort_by_key(|m| m.face != Face::Top);
                }
                (None, None) => {}
            }
            return Ok(());
        }
        let Some(m) = at.map(|i| &mut d.padstack.post_machining[i]) else { return Ok(()) };
        match what {
            "size" => m.size = size_value(value, m.size, unit)?,
            "depth" => m.depth = length(value, m.depth, unit)?,
            _ => {
                let angle: f64 = value.parse().map_err(|_| tr!("padstack-editor-bad-angle", context: "Not an angle"))?;
                m.angle = angle;
            }
        }
        if m.depth < 0 || !(0.0..180.0).contains(&m.angle) || m.machined_depth(hole).is_none() {
            return Err(tr!("padstack-editor-bad-machining", context: "Counterbore or countersink measures give no cut"));
        }
        return Ok(());
    }
    let to = d.backdrill_to.iter().position(|b| b.0 == face);
    let stub = stub_cut(d, face).clone();
    let size = to.map(|i| d.backdrill_to[i].1).or_else(|| stub.as_ref().map(|c| c.size)).unwrap_or(hole + MM / 5);
    // Where a new layer stop goes: the layer next to the cut's face.
    let next = match face {
        Face::Top => copper.get(1).copied(),
        Face::Bottom => copper.len().checked_sub(2).map(|i| copper[i]),
    }
    .unwrap_or(LayerId::B_CU);
    match what {
        "mode" => {
            d.backdrill_to.retain(|b| b.0 != face);
            *stub_cut(d, face) = None;
            match value {
                "layer" => d.backdrill_to.push((face, size, next)),
                "stub" => *stub_cut(d, face) = Some(BackDrillCut { stop: BackDrillStop::Stub(MM / 5), size }),
                _ => {}
            }
        }
        "size" => {
            let v = size_value(value, size, unit)?;
            if v <= hole {
                return Err(tr!("padstack-editor-backdrill-size", context: "A back-drill not wider than the hole"));
            }
            if let Some(i) = to {
                d.backdrill_to[i].1 = v;
            }
            if let Some(c) = stub_cut(d, face) {
                c.size = v;
            }
        }
        "layer" => {
            if let (Some(i), Some(layer)) = (to, LayerId::from_name(value)) {
                d.backdrill_to[i].2 = layer;
            }
        }
        _ => {
            if let Some(c) = stub_cut(d, face)
                && let BackDrillStop::Stub(old) = c.stop
            {
                c.stop = BackDrillStop::Stub(size_value(value, old, unit)?);
            }
        }
    }
    Ok(())
}

/// The definition with one form field changed, or why it cannot be.
fn apply_field(def: &PadstackDef, name: &str, value: &str, unit: LengthUnit, copper: &[LayerId]) -> Result<PadstackDef, String> {
    let mut d = def.clone();
    let value = value.trim();
    let via = matches!(d.kind, PadstackKind::Via(_));
    // An optional length is committed as `-` when empty.
    let value = if value == "-" { "" } else { value };
    match name {
        "pad_type" | "plated" => {
            let PadstackKind::Pad(kind) = d.kind else { return Ok(d) };
            let next = match name {
                "plated" if value == "true" => PadKind::ThruHole,
                "plated" => PadKind::NpThruHole,
                _ => parse_pad_type(value).map_err(|e| e.to_string())?,
            };
            d.kind = PadstackKind::Pad(next);
            if matches!(next, PadKind::Smd | PadKind::Connect) {
                d.drill = None;
                d.padstack.post_machining.clear();
                d.padstack.back_drill = BackDrill::default();
                d.backdrill_to.clear();
            } else if d.drill.is_none() && kind != next {
                d.drill = Some(DrillDef::round(d.size.0.min(d.size.1) / 2));
            }
        }
        "via_type" => {
            let PadstackKind::Via(v) = d.kind else { return Ok(d) };
            d.kind = PadstackKind::Via(via_layers(parse_via_kind(value).map_err(|e| e.to_string())?, v, copper)?);
        }
        "start" | "end" => {
            if let PadstackKind::Via(v) = &mut d.kind
                && let Some(l) = LayerId::from_name(value)
            {
                if name == "start" {
                    v.start = l;
                } else {
                    v.end = l;
                }
            }
        }
        "shape" => {
            let shape = parse_shape_name(value, &d.shape)?;
            let size = if shape == PadShape::Circle { (d.size.0, d.size.0) } else { d.size };
            set_base(&mut d, shape, size);
        }
        "width" | "height" | "diameter" => {
            let mut size = d.size;
            let side = if name == "height" { &mut size.1 } else { &mut size.0 };
            *side = size_value(value, *side, unit)?;
            if name == "diameter" || d.shape == PadShape::Circle {
                size = if name == "height" { (size.1, size.1) } else { (size.0, size.0) };
            }
            let shape = d.shape.clone();
            set_base(&mut d, shape, size);
        }
        "corner_ratio" => {
            let r: f64 = value.parse().ok().filter(|r| (0.0..=0.5).contains(r)).ok_or_else(|| tr!("padstack-editor-corner-range", context: "Corner ratio out of range"))?;
            let size = d.size;
            set_base(&mut d, PadShape::RoundRect { rratio: r }, size);
        }
        "hole" => {
            if let Some(h) = &mut d.drill {
                h.size.1 = if value == "slot" { h.size.0 * 2 } else { h.size.0 };
            }
        }
        "drill" | "drill_height" => {
            if let Some(h) = &mut d.drill {
                let round = h.size.0 == h.size.1;
                if name == "drill" {
                    h.size.0 = size_value(value, h.size.0, unit)?;
                    if via || round {
                        h.size.1 = h.size.0;
                    }
                } else {
                    h.size.1 = size_value(value, h.size.1, unit)?;
                }
            }
        }
        "offset_x" | "offset_y" => {
            if let Some(h) = &mut d.drill {
                let side = if name == "offset_x" { &mut h.offset.x } else { &mut h.offset.y };
                *side = length(value, *side, unit)?;
            }
        }
        "tol_plus" | "tol_minus" => {
            if let Some(h) = &mut d.drill {
                let mut t = h.tolerance.unwrap_or_default();
                let side = if name == "tol_plus" { &mut t.0 } else { &mut t.1 };
                *side = if value.is_empty() { 0 } else { length(value, *side, unit)? };
                h.tolerance = (t != (0, 0)).then_some(t);
            }
        }
        "slot" => match SlotShape::from_name(value) {
            Some(shape) => {
                let width = d.padstack.slot.map_or_else(|| hole_width(&d), |s| s.width);
                let old = d.padstack.slot.unwrap_or(HoleSlot { shape, length: width * 3 / 2, width, rotation: 0.0 });
                d.set_slot(HoleSlot { shape, ..old });
            }
            None => d.padstack.slot = None,
        },
        "slot_length" | "slot_width" | "slot_rotation" => {
            if let Some(mut s) = d.padstack.slot {
                match name {
                    "slot_length" => s.length = size_value(value, s.length, unit)?,
                    "slot_width" => s.width = size_value(value, s.width, unit)?,
                    _ => s.rotation = value.parse().map_err(|_| tr!("padstack-editor-bad-angle", context: "Not an angle"))?,
                }
                d.set_slot(s);
            }
        }
        "mask_margin" => set_dependent(&mut d, Dependent::Mask, value, unit)?,
        "paste_margin" => set_dependent(&mut d, Dependent::Paste, value, unit)?,
        "thermal_gap" => set_dependent(&mut d, Dependent::ThermalGap, value, unit)?,
        "thermal_width" => {
            d.thermal_bridge_width = if value.is_empty() { None } else { Some(size_value(value, d.thermal_bridge_width.unwrap_or(0), unit)?) };
        }
        "paste_ratio" => {
            d.paste_ratio = if value.is_empty() {
                None
            } else {
                Some(value.parse().map_err(|_| tr!("padstack-editor-bad-number", context: "Not a number"))?)
            };
        }
        _ => set_machining(&mut d, name, value, unit, copper)?,
    }
    checked(d)
}

/// The text a field with `value` is edited as, to revert to after a refusal.
fn edit_text(value: &FieldValue, unit: LengthUnit) -> String {
    match value {
        FieldValue::Length(v) | FieldValue::OptLength(Some(v)) => format_length_field(*v, unit),
        FieldValue::Text(s) | FieldValue::Layer(s) => s.clone(),
        FieldValue::OptFloat(Some(f)) | FieldValue::Float(f) => f.to_string(),
        FieldValue::Angle(a) => (*a as f64 / UDEG_PER_DEG as f64).to_string(),
        FieldValue::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

/// The text of an optional dimension that may follow an expression.
fn dependent_text(def: &PadstackDef, d: Dependent, fixed: Option<Nm>, unit: LengthUnit) -> String {
    def.padstack.sizing.get(&d).cloned().unwrap_or_else(|| fixed.map_or_else(String::new, |v| format_length_field(v, unit)))
}

fn choice(name: &str, title: String, value: &str, options: Vec<(&str, String)>) -> FormField {
    let options = options.into_iter().map(|(v, l)| (v.to_owned(), l)).collect();
    FormField::new(name, title, FieldKind::TranslatedChoice { options }, FieldValue::Text(value.to_owned()))
}

fn length_field(name: &str, title: String, v: Nm, unit: LengthUnit) -> FormField {
    FormField::new(name, title, FieldKind::Length { unit, optional: false }, FieldValue::Length(v))
}

fn angle_field(name: &str, title: String, degrees: f64) -> FormField {
    let udeg = (degrees * UDEG_PER_DEG as f64).round() as _;
    FormField::new(name, title, FieldKind::Angle { optional: false }, FieldValue::Angle(udeg))
}

fn text_field(name: &str, title: String, value: String) -> FormField {
    FormField::new(name, title, FieldKind::Text, FieldValue::Text(value))
}

fn layer_field(name: &str, title: String, layer: LayerId, copper: &[LayerId]) -> FormField {
    let options = copper.iter().map(|l| l.name()).collect();
    FormField::new(name, title, FieldKind::Layer { options }, FieldValue::Layer(layer.name()))
}

fn identity_section(def: &PadstackDef, name: &str, copper: &[LayerId]) -> FormSection {
    let mut fields = vec![text_field("name", tr!("padstack-editor-field-name", context: "Padstack name"), name.to_owned())];
    match def.kind {
        PadstackKind::Pad(kind) => fields.push(choice(
            "pad_type",
            tr!("padstack-editor-field-type", context: "Pad type"),
            pad_type_name(kind),
            vec![
                ("smd", tr!("padstack-editor-type-smd", context: "Surface mount pad type")),
                ("thru_hole", tr!("padstack-editor-type-thru", context: "Plated through-hole pad type")),
                ("np_thru_hole", tr!("padstack-editor-type-npth", context: "Unplated hole pad type")),
                ("connect", tr!("padstack-editor-type-connect", context: "Edge connector pad type")),
            ],
        )),
        PadstackKind::Via(v) => {
            fields.push(choice(
                "via_type",
                tr!("padstack-editor-field-via-type", context: "Via type"),
                v.kind.as_str(),
                vec![
                    ("through", tr!("padstack-editor-via-through", context: "Through via")),
                    ("blind", tr!("padstack-editor-via-blind", context: "Blind via")),
                    ("buried", tr!("padstack-editor-via-buried", context: "Buried via")),
                    ("micro", tr!("padstack-editor-via-micro", context: "Micro via")),
                    ("stacked_micro", tr!("padstack-editor-via-stacked", context: "Stacked micro via")),
                    ("staggered_micro", tr!("padstack-editor-via-staggered", context: "Staggered micro via")),
                ],
            ));
            fields.push(layer_field("start", tr!("padstack-editor-field-start", context: "First layer of a via"), v.start, copper));
            fields.push(layer_field("end", tr!("padstack-editor-field-end", context: "Last layer of a via"), v.end, copper));
        }
    }
    FormSection::new(tr!("padstack-editor-section-identity", context: "Form section"), fields)
}

fn geometry_section(def: &PadstackDef, unit: LengthUnit) -> FormSection {
    let mut fields = Vec::new();
    if matches!(def.kind, PadstackKind::Via(_)) {
        fields.push(length_field("diameter", tr!("padstack-editor-field-diameter", context: "Via pad diameter"), def.size.0, unit));
    } else {
        let shapes = vec![
            ("circle", tr!("padstack-editor-shape-circle", context: "Pad shape")),
            ("rect", tr!("padstack-editor-shape-rect", context: "Pad shape")),
            ("oval", tr!("padstack-editor-shape-oval", context: "Pad shape")),
            ("roundrect", tr!("padstack-editor-shape-roundrect", context: "Pad shape")),
        ];
        fields.push(choice("shape", tr!("padstack-editor-field-shape", context: "Pad shape"), shape_name(&def.shape), shapes));
        fields.push(length_field("width", tr!("padstack-editor-field-width", context: "Pad width"), def.size.0, unit));
        fields.push(length_field("height", tr!("padstack-editor-field-height", context: "Pad height"), def.size.1, unit));
        if let PadShape::RoundRect { rratio } = def.shape {
            let title = tr!("padstack-editor-field-corner", context: "Corner radius as a part of the shorter side");
            fields.push(FormField::new("corner_ratio", title, FieldKind::Float { optional: false }, FieldValue::Float(rratio)));
        }
    }
    FormSection::new(tr!("padstack-editor-section-geometry", context: "Form section"), fields)
}

fn drill_section(def: &PadstackDef, unit: LengthUnit) -> Option<FormSection> {
    let h = def.drill.as_ref()?;
    let via = matches!(def.kind, PadstackKind::Via(_));
    let mut fields = Vec::new();
    let slot = def.padstack.slot;
    if via {
        let options = vec![
            ("none", tr!("padstack-editor-slot-none", context: "Round via hole")),
            ("oval", tr!("padstack-editor-slot-oval", context: "Slot with round ends")),
            ("rect", tr!("padstack-editor-slot-rect", context: "Slot with square ends")),
        ];
        fields.push(choice("slot", tr!("padstack-editor-field-slot", context: "Slot of a via hole"), slot.map_or("none", |s| s.shape.name()), options));
    } else {
        let options = vec![
            ("round", tr!("padstack-editor-hole-round", context: "Round hole")),
            ("slot", tr!("padstack-editor-hole-slot", context: "Slotted hole")),
        ];
        let now = if h.size.0 == h.size.1 { "round" } else { "slot" };
        fields.push(choice("hole", tr!("padstack-editor-field-hole", context: "Round or slotted hole"), now, options));
        let plated = def.kind == PadstackKind::Pad(PadKind::ThruHole);
        let title = tr!("padstack-editor-field-plated", context: "Whether the hole is plated");
        fields.push(FormField::new("plated", title, FieldKind::Check, FieldValue::Bool(plated)));
    }
    if let Some(s) = slot {
        fields.push(length_field("slot_length", tr!("padstack-editor-field-slot-length", context: "Slot length"), s.length, unit));
        fields.push(length_field("slot_width", tr!("padstack-editor-field-slot-width", context: "Slot width"), s.width, unit));
        fields.push(angle_field("slot_rotation", tr!("padstack-editor-field-rotation", context: "Slot rotation"), s.rotation));
    } else if h.size.0 == h.size.1 {
        fields.push(length_field("drill", tr!("padstack-editor-field-drill", context: "Hole diameter"), h.size.0, unit));
    } else {
        fields.push(length_field("drill", tr!("padstack-editor-field-slot-width", context: "Slot width"), h.size.0, unit));
        fields.push(length_field("drill_height", tr!("padstack-editor-field-slot-height", context: "Slot height"), h.size.1, unit));
    }
    if !via {
        fields.push(length_field("offset_x", tr!("padstack-editor-field-offset-x", context: "Hole offset from the copper centre"), h.offset.x, unit));
        fields.push(length_field("offset_y", tr!("padstack-editor-field-offset-y", context: "Hole offset from the copper centre"), h.offset.y, unit));
    }
    let tolerance = |name: &str, title: String, v: Option<Nm>| {
        FormField::new(name, title, FieldKind::Length { unit, optional: true }, FieldValue::OptLength(v))
    };
    fields.push(tolerance("tol_plus", tr!("padstack-editor-field-tol-plus", context: "Upper hole tolerance"), h.tolerance.map(|t| t.0)));
    fields.push(tolerance("tol_minus", tr!("padstack-editor-field-tol-minus", context: "Lower hole tolerance"), h.tolerance.map(|t| t.1)));
    Some(FormSection::new(tr!("padstack-editor-section-drill", context: "Form section"), fields).with_default_open(false))
}

fn mask_section(def: &PadstackDef, unit: LengthUnit) -> FormSection {
    let dependent = |name: &str, title: String, d: Dependent, v: Option<Nm>| text_field(name, title, dependent_text(def, d, v, unit));
    let ratio = FormField::new(
        "paste_ratio",
        tr!("padstack-editor-field-paste-ratio", context: "Paste expansion as a part of the pad size"),
        FieldKind::Float { optional: true },
        FieldValue::OptFloat(def.paste_ratio),
    );
    let width = FormField::new(
        "thermal_width",
        tr!("padstack-editor-field-spoke", context: "Thermal relief spoke width"),
        FieldKind::Length { unit, optional: true },
        FieldValue::OptLength(def.thermal_bridge_width),
    );
    let fields = vec![
        dependent("mask_margin", tr!("padstack-editor-field-mask", context: "Solder mask expansion"), Dependent::Mask, def.mask_margin),
        dependent("paste_margin", tr!("padstack-editor-field-paste", context: "Solder paste expansion"), Dependent::Paste, def.paste_margin),
        ratio,
        dependent("thermal_gap", tr!("padstack-editor-field-thermal-gap", context: "Thermal relief gap"), Dependent::ThermalGap, def.thermal_gap),
        width,
    ];
    FormSection::new(tr!("padstack-editor-section-mask", context: "Form section"), fields).with_default_open(false)
}

fn post_machining_section(def: &PadstackDef, unit: LengthUnit) -> FormSection {
    let mut fields = Vec::new();
    for (face, mode_name, size_name, depth_name, angle_name) in [
        (Face::Top, "pm_top_mode", "pm_top_size", "pm_top_depth", "pm_top_angle"),
        (Face::Bottom, "pm_bottom_mode", "pm_bottom_size", "pm_bottom_depth", "pm_bottom_angle"),
    ] {
        let m = def.padstack.post_machining.iter().find(|m| m.face == face);
        let now = match m.map(|m| m.mode) {
            None => "none",
            Some(PostMachiningMode::Counterbore) => "counterbore",
            Some(PostMachiningMode::Countersink) => "countersink",
        };
        let options = vec![
            ("none", tr!("padstack-editor-none", context: "No machining or back-drill")),
            ("counterbore", tr!("padstack-editor-counterbore", context: "Counterbore")),
            ("countersink", tr!("padstack-editor-countersink", context: "Countersink")),
        ];
        let top = face == Face::Top;
        let title = if top {
            tr!("padstack-editor-field-pm-top", context: "Machining of the top face")
        } else {
            tr!("padstack-editor-field-pm-bottom", context: "Machining of the bottom face")
        };
        fields.push(choice(mode_name, title, now, options));
        let Some(m) = m else { continue };
        let size = if top { tr!("padstack-editor-field-pm-top-size", context: "Machining diameter") } else { tr!("padstack-editor-field-pm-bottom-size", context: "Machining diameter") };
        let depth = if top { tr!("padstack-editor-field-pm-top-depth", context: "Machining depth") } else { tr!("padstack-editor-field-pm-bottom-depth", context: "Machining depth") };
        fields.push(length_field(size_name, size, m.size, unit));
        fields.push(length_field(depth_name, depth, m.depth, unit));
        if m.mode == PostMachiningMode::Countersink {
            let angle = if top { tr!("padstack-editor-field-pm-top-angle", context: "Countersink angle") } else { tr!("padstack-editor-field-pm-bottom-angle", context: "Countersink angle") };
            fields.push(angle_field(angle_name, angle, m.angle));
        }
    }
    FormSection::new(tr!("padstack-editor-section-post", context: "Form section"), fields).with_default_open(false)
}

fn back_drill_section(def: &PadstackDef, unit: LengthUnit, copper: &[LayerId]) -> FormSection {
    let mut fields = Vec::new();
    for (face, mode_name, size_name, layer_name, stub_name) in [
        (Face::Top, "bd_top_mode", "bd_top_size", "bd_top_layer", "bd_top_stub"),
        (Face::Bottom, "bd_bottom_mode", "bd_bottom_size", "bd_bottom_layer", "bd_bottom_stub"),
    ] {
        let to = def.backdrill_to.iter().find(|b| b.0 == face);
        let stub = match face {
            Face::Top => def.padstack.back_drill.top.as_ref(),
            Face::Bottom => def.padstack.back_drill.bottom.as_ref(),
        };
        let now = if to.is_some() { "layer" } else if stub.is_some() { "stub" } else { "none" };
        let options = vec![
            ("none", tr!("padstack-editor-none", context: "No machining or back-drill")),
            ("layer", tr!("padstack-editor-to-layer", context: "Back-drill that stops at a layer")),
            ("stub", tr!("padstack-editor-to-stub", context: "Back-drill that leaves a stub")),
        ];
        let top = face == Face::Top;
        let title = if top {
            tr!("padstack-editor-field-bd-top", context: "Back-drill from the top")
        } else {
            tr!("padstack-editor-field-bd-bottom", context: "Back-drill from the bottom")
        };
        fields.push(choice(mode_name, title, now, options));
        let Some(size) = to.map(|b| b.1).or_else(|| stub.map(|c| c.size)) else { continue };
        let size_title = if top { tr!("padstack-editor-field-bd-top-size", context: "Back-drill diameter") } else { tr!("padstack-editor-field-bd-bottom-size", context: "Back-drill diameter") };
        fields.push(length_field(size_name, size_title, size, unit));
        if let Some(b) = to {
            let title = if top { tr!("padstack-editor-field-bd-top-layer", context: "Layer the back-drill stops at") } else { tr!("padstack-editor-field-bd-bottom-layer", context: "Layer the back-drill stops at") };
            fields.push(layer_field(layer_name, title, b.2, copper));
        } else if let Some(BackDrillCut { stop: BackDrillStop::Stub(length), .. }) = stub {
            let title = if top { tr!("padstack-editor-field-bd-top-stub", context: "Stub the back-drill leaves") } else { tr!("padstack-editor-field-bd-bottom-stub", context: "Stub the back-drill leaves") };
            fields.push(length_field(stub_name, title, *length, unit));
        }
    }
    FormSection::new(tr!("padstack-editor-section-backdrill", context: "Form section"), fields).with_default_open(false)
}

/// The form, most used sections first (UIG-096).
fn sections(def: &PadstackDef, name: &str, unit: LengthUnit, copper: &[LayerId]) -> Vec<FormSection> {
    let mut out = vec![identity_section(def, name, copper), geometry_section(def, unit)];
    let drill = drill_section(def, unit);
    let holed = drill.is_some();
    out.extend(drill);
    if matches!(def.kind, PadstackKind::Pad(_)) {
        out.push(mask_section(def, unit));
    }
    if holed {
        out.push(post_machining_section(def, unit));
        out.push(back_drill_section(def, unit, copper));
    }
    out
}

/// An anti-pad or thermal cell: the size or expression, with the shape when it is not implied.
fn extra_text(def: &PadstackDef, shape: Option<&LayerShape>, sizing: Option<Dependent>, unit: LengthUnit) -> String {
    let Some(s) = shape else { return String::new() };
    let size = sizing.and_then(|d| def.padstack.sizing.get(&d).cloned()).unwrap_or_else(|| {
        let (w, h) = s.size;
        let width = cell_length(w, unit);
        if w == h { width } else { format!("{width}x{}", cell_length(h, unit)) }
    });
    let implied = if s.size.0 == s.size.1 { PadShape::Circle } else { PadShape::Oval };
    if s.shape == implied { size } else { format!("{} {size}", shape_name(&s.shape)) }
}

/// One row per copper layer, one field per column (UIG-100).
fn layer_table(def: &PadstackDef, copper: &[LayerId], unit: LengthUnit, version: u64) -> TableModel {
    let column = |id: &str, title: String, unit: Option<&str>, editable: bool, width: f32| TableColumn {
        id: id.to_owned(),
        title,
        unit: unit.map(str::to_owned),
        kind: ColumnKind::Text,
        editable,
        default_width: width,
    };
    let u = Some(unit.suffix());
    let columns = vec![
        column("layer", tr!("padstack-editor-col-layer", context: "Table column"), None, false, 64.0),
        column("shape", tr!("padstack-editor-col-shape", context: "Table column"), None, true, 80.0),
        column("width", tr!("padstack-editor-col-width", context: "Table column"), u, true, 80.0),
        column("height", tr!("padstack-editor-col-height", context: "Table column"), u, true, 80.0),
        column("offset", tr!("padstack-editor-col-offset", context: "Table column"), u, false, 80.0),
        column("anti_pad", tr!("padstack-editor-col-anti-pad", context: "Table column"), u, true, 96.0),
        column("thermal", tr!("padstack-editor-col-thermal", context: "Table column"), u, true, 96.0),
    ];
    // The model has one hole offset for every layer.
    let offset = def.drill.as_ref().map_or_else(String::new, |h| {
        format!("{}, {}", cell_length(h.offset.x, unit), cell_length(h.offset.y, unit))
    });
    let rows = table_layers(def, copper)
        .into_iter()
        .map(|l| {
            let s = effective(def, l);
            let sizing = def.padstack.sizing.get(&Dependent::LayerSize(l)).map(|t| sides(t));
            let side = |fixed: Nm, expr: Option<&str>| expr.map_or_else(|| cell_length(fixed, unit), str::to_owned);
            let cells = [
                l.name(),
                shape_name(&s.shape).to_owned(),
                side(s.size.0, sizing.map(|x| x.0)),
                side(s.size.1, sizing.map(|x| x.1)),
                offset.clone(),
                extra_text(def, def.padstack.anti_pad_on(l), Some(Dependent::AntiPad(l)), unit),
                extra_text(def, def.padstack.thermal_on(l), None, unit),
            ];
            TableRow { id: u64::from(l.0), cells: cells.into_iter().map(CellValue::Text).collect(), editable_cells: None }
        })
        .collect();
    let empty_message = tr!("padstack-editor-no-layers", context: "Placeholder of the empty layer table");
    TableModel { version, columns, rows, empty_message }
}

/// What the cross-section of `def` through `stack` shows.
pub fn section_of(def: &PadstackDef, stack: &LayerStack) -> SectionShape {
    let copper = copper_layers(stack);
    let pads = match def.kind {
        PadstackKind::Via(v) => span(v, &copper),
        PadstackKind::Pad(_) if def.drill.is_some() => copper.clone(),
        PadstackKind::Pad(_) => vec![copper[0]],
    };
    let Some(hole) = def.drill.as_ref().map(|h| h.size.0) else {
        return SectionShape { pads, ..SectionShape::default() };
    };
    let barrel = pads.first().copied().zip(pads.last().copied());
    let uid = |layer: LayerId| stack.layers.iter().find(|l| l.kind == StackKind::Copper && LayerId::from_name(&l.name) == Some(layer)).map(|l| l.uid);
    let mut drills = def.padstack.back_drill.clone();
    for &(face, size, stop) in &def.backdrill_to {
        let cut = uid(stop).map(|u| BackDrillCut { stop: BackDrillStop::Layer(u), size });
        match face {
            Face::Top => drills.top = cut,
            Face::Bottom => drills.bottom = cut,
        }
    }
    let (top, bottom) = drills.ends(stack);
    let mut back_drills = Vec::new();
    for (face, end, cut) in [(Face::Top, top, &drills.top), (Face::Bottom, bottom, &drills.bottom)] {
        if let (Some(end), Some(cut)) = (end, cut) {
            back_drills.push((face, end, cut.size));
        }
    }
    let post_machining = def.padstack.post_machining.iter().filter_map(|m| Some((m.face, m.mode, m.machined_depth(hole)?, m.size))).collect();
    SectionShape { pads, barrel, back_drills, post_machining }
}

struct Colours {
    appearance: Appearance,
    theme: CanvasTheme,
}

fn colour(c: Color) -> egui::Color32 {
    tokens::overlay_colour([c.r, c.g, c.b, c.a])
}

impl Colours {
    fn layer(&self, l: LayerId) -> egui::Color32 {
        colour(self.appearance.layer_color_override(l).unwrap_or_else(|| self.theme.layer_color(l)))
    }
}

/// The outline of a pad shape of `w` by `h` pixels about the origin.
fn outline(shape: &PadShape, w: f32, h: f32, px_per_mm: f32) -> Vec<Vec2> {
    let (a, b) = (w * 0.5, h * 0.5);
    let px = |nm: Nm| nm as f32 / MM as f32 * px_per_mm;
    let rounded = |r: f32| {
        let r = r.clamp(0.0, a.min(b));
        let mut out = Vec::with_capacity(36);
        for (i, (cx, cy)) in [(a - r, b - r), (r - a, b - r), (r - a, r - b), (a - r, r - b)].into_iter().enumerate() {
            for step in 0..=8 {
                let t = (i as f32 + step as f32 / 8.0) * std::f32::consts::FRAC_PI_2;
                out.push(Vec2::new(cx + r * t.cos(), cy + r * t.sin()));
            }
        }
        out
    };
    match shape {
        PadShape::Circle | PadShape::Oval => rounded(a.min(b)),
        PadShape::RoundRect { rratio } => rounded(w.min(h) * *rratio as f32),
        PadShape::RoundRectAbs { radius } => rounded(px(*radius)),
        PadShape::Trapezoid { delta } => {
            let (dx, dy) = (px(delta.x) * 0.5, px(delta.y) * 0.5);
            vec![Vec2::new(-a - dy, b + dx), Vec2::new(a + dy, b - dx), Vec2::new(a - dy, -b + dx), Vec2::new(-a + dy, -b - dx)]
        }
        PadShape::ChamferedRect { chamfer_ratio, corners, .. } => {
            let c = (w.min(h) * *chamfer_ratio as f32).clamp(0.0, a.min(b));
            // Corner bits as KiCad's: top left, top right, bottom left, bottom right.
            let cut = |bit: u8| if corners & bit != 0 { c } else { 0.0 };
            let (tl, tr, bl, br) = (cut(1), cut(2), cut(4), cut(8));
            vec![
                Vec2::new(-a + tl, -b),
                Vec2::new(a - tr, -b),
                Vec2::new(a, -b + tr),
                Vec2::new(a, b - br),
                Vec2::new(a - br, b),
                Vec2::new(-a + bl, b),
                Vec2::new(-a, b - bl),
                Vec2::new(-a, -b + tl),
            ]
        }
        _ => vec![Vec2::new(-a, -b), Vec2::new(a, -b), Vec2::new(a, b), Vec2::new(-a, b)],
    }
}

/// Paint `shape` of `size` centred on `at`.
fn paint_shape(painter: &egui::Painter, at: Pos2, shape: &PadShape, size: (Nm, Nm), scale: f32, fill: Option<egui::Color32>, stroke: Stroke) {
    let px = |nm: Nm| (nm.max(0) as f32 / MM as f32) * scale;
    let points: Vec<Pos2> = outline(shape, px(size.0), px(size.1), scale).into_iter().map(|v| at + v).collect();
    if let Some(fill) = fill {
        painter.add(Shape::convex_polygon(points.clone(), fill, Stroke::NONE));
    }
    if stroke != Stroke::NONE {
        painter.add(Shape::closed_line(points, stroke));
    }
}

/// The top view of `layer`: copper, hole, and the anti-pad, thermal, mask and paste outlines.
fn paint_top_view(painter: &egui::Painter, rect: Rect, def: &PadstackDef, layer: LayerId, tokens: &Tokens, colours: &Colours) {
    let background = colour(colours.theme.background);
    painter.rect_filled(rect, CornerRadius::ZERO, background);
    painter.rect_stroke(rect, CornerRadius::ZERO, Stroke::new(1.0, tokens.border_subtle), StrokeKind::Inside);
    let copper = effective(def, layer);
    let anti = def.padstack.anti_pad_on(layer);
    let thermal = def.padstack.thermal_on(layer);
    let grow = |margin: Nm, ratio: f64, side: Nm| side + 2 * margin + (2.0 * ratio * side as f64) as Nm;
    let pad = matches!(def.kind, PadstackKind::Pad(_));
    let outer = layer == LayerId::F_CU || layer == LayerId::B_CU;
    let mask = (pad && outer).then(|| {
        let m = def.mask_margin.unwrap_or(0);
        (grow(m, 0.0, copper.size.0), grow(m, 0.0, copper.size.1))
    });
    let paste = (def.kind == PadstackKind::Pad(PadKind::Smd) && outer).then(|| {
        let (m, r) = (def.paste_margin.unwrap_or(0), def.paste_ratio.unwrap_or(0.0));
        (grow(m, r, copper.size.0), grow(m, r, copper.size.1))
    });
    let offset = def.drill.as_ref().map_or(Point::ZERO, |h| h.offset);
    let sizes = [Some(copper.size), anti.map(|s| s.size), thermal.map(|s| s.size), mask, paste];
    let widest = sizes.into_iter().flatten().fold((1, 1), |a, s| (a.0.max(s.0), a.1.max(s.1)));
    let scale = (rect.width() * 0.8 / (widest.0 as f32 / MM as f32)).min(rect.height() * 0.8 / (widest.1 as f32 / MM as f32));
    let centre = rect.center();
    let front = layer != LayerId::B_CU;

    paint_shape(painter, centre, &copper.shape, copper.size, scale, Some(colours.layer(layer)), Stroke::NONE);
    if let Some(s) = anti {
        paint_shape(painter, centre, &s.shape, s.size, scale, None, Stroke::new(1.5, tokens.fg_inactive));
    }
    if let Some(s) = thermal {
        paint_shape(painter, centre, &s.shape, s.size, scale, None, Stroke::new(1.5, colours.layer(layer)));
    }
    if let Some(size) = mask {
        let l = if front { LayerId::F_MASK } else { LayerId::B_MASK };
        paint_shape(painter, centre, &copper.shape, size, scale, None, Stroke::new(1.0, colours.layer(l)));
    }
    if let Some(size) = paste {
        let l = if front { LayerId::F_PASTE } else { LayerId::B_PASTE };
        paint_shape(painter, centre, &copper.shape, size, scale, None, Stroke::new(1.0, colours.layer(l)));
    }
    if let Some(h) = &def.drill {
        let at = centre + Vec2::new(offset.x as f32, offset.y as f32) / MM as f32 * scale;
        let ring = if def.kind == PadstackKind::Pad(PadKind::NpThruHole) {
            colours.theme.system.non_plated_holes
        } else {
            colours.theme.system.plated_holes
        };
        let stroke = Stroke::new(1.5, colour(ring));
        match def.padstack.slot {
            Some(s) => {
                let shape = if s.shape == SlotShape::Oval { PadShape::Oval } else { PadShape::Rect };
                let (sin, cos) = (-s.rotation.to_radians() as f32).sin_cos();
                let px = |nm: Nm| nm as f32 / MM as f32 * scale;
                let points: Vec<Pos2> = outline(&shape, px(s.length), px(s.width), scale)
                    .into_iter()
                    .map(|v| at + Vec2::new(v.x * cos - v.y * sin, v.x * sin + v.y * cos))
                    .collect();
                painter.add(Shape::convex_polygon(points, background, stroke));
            }
            None => paint_shape(painter, at, &PadShape::Oval, h.size, scale, Some(background), stroke),
        }
    }
}

/// The height in the layout at `depth` below the top copper face.
fn depth_y(layout: &StackCrossSectionLayout, depth: Nm) -> f32 {
    let mut left = depth.max(0);
    let mut last = 0.0;
    for row in layout.layers.iter().skip_while(|r| r.kind != StackKind::Copper) {
        if left <= row.thickness_nm && row.thickness_nm > 0 {
            return row.y_top + row.height * (left as f32 / row.thickness_nm as f32);
        }
        left -= row.thickness_nm;
        last = row.y_bot;
    }
    last
}

/// The cross-section through the stack: pads, barrel, back-drills and post-machining.
fn paint_section(
    painter: &egui::Painter,
    rect: Rect,
    def: &PadstackDef,
    stack: &LayerStack,
    layout: &StackCrossSectionLayout,
    tokens: &Tokens,
    colours: &Colours,
) {
    let background = colour(colours.theme.background);
    painter.rect_filled(rect, CornerRadius::ZERO, background);
    painter.rect_stroke(rect, CornerRadius::ZERO, Stroke::new(1.0, tokens.border_subtle), StrokeKind::Inside);
    if layout.layers.is_empty() || layout.total_height <= 0.0 {
        return;
    }
    let shape = section_of(def, stack);
    let squeeze = ((rect.height() - 8.0) / layout.total_height).min(2.0);
    let top = rect.center().y - layout.total_height * squeeze * 0.5;
    let y = |v: f32| top + v * squeeze;
    let cx = rect.center().x;
    let layer_of = |i: usize| stack.layers.get(i).and_then(|l| LayerId::from_name(&l.name));
    for row in &layout.layers {
        let band = Rect::from_min_max(Pos2::new(rect.left() + 1.0, y(row.y_top)), Pos2::new(rect.right() - 1.0, y(row.y_bot)));
        if row.kind == StackKind::Dielectric {
            painter.rect_filled(band, CornerRadius::ZERO, tokens::overlay_colour(row.color));
        } else if row.kind == StackKind::Copper {
            painter.line_segment([band.left_center(), band.right_center()], Stroke::new(1.0, tokens.border_subtle));
        }
    }
    let hole = def.drill.as_ref().map_or(0, |h| def.padstack.slot.map_or(h.size.0, |s| s.length));
    let widest = shape
        .pads
        .iter()
        .map(|l| effective(def, *l).size.0)
        .chain(shape.back_drills.iter().map(|c| c.2))
        .chain(shape.post_machining.iter().map(|c| c.3))
        .fold(1, Nm::max);
    let scale = rect.width() * 0.75 / widest as f32;
    let column = |w: Nm, from: f32, to: f32| {
        let half = w as f32 * scale * 0.5;
        Rect::from_min_max(Pos2::new(cx - half, from), Pos2::new(cx + half, to))
    };
    let copper_rows = |l: LayerId| layout.layers.iter().find(|r| r.kind == StackKind::Copper && layer_of(r.index) == Some(l));
    for l in &shape.pads {
        if let Some(row) = copper_rows(*l) {
            painter.rect_filled(column(effective(def, *l).size.0, y(row.y_top), y(row.y_bot)), CornerRadius::ZERO, colours.layer(*l));
        }
    }
    let Some((first, last)) = shape.barrel else { return };
    let (Some(a), Some(b)) = (copper_rows(first), copper_rows(last)) else { return };
    let (from, to) = (y(a.y_top), y(b.y_bot));
    let wall = if def.kind == PadstackKind::Pad(PadKind::NpThruHole) { 0.0 } else { 3.0 };
    if wall > 0.0 {
        let barrel = column(hole, from, to).expand2(Vec2::new(wall, 0.0));
        painter.rect_filled(barrel, CornerRadius::ZERO, tokens::overlay_colour(layout.via_barrel_color));
    }
    painter.rect_filled(column(hole, from, to), CornerRadius::ZERO, background);

    let face_copper = |face: Face| if face == Face::Top { from } else { to };
    for &(face, end, size) in &shape.back_drills {
        let end = y(depth_y(layout, end));
        let (lo, hi) = if face == Face::Top { (from, end) } else { (end, to) };
        let cut = column(size, lo, hi);
        painter.rect_filled(cut, CornerRadius::ZERO, background);
        painter.rect_stroke(cut, CornerRadius::ZERO, Stroke::new(1.0, tokens.fg_inactive), StrokeKind::Inside);
    }
    let total = ticad_model::padstack::barrel_length(stack);
    for &(face, mode, depth, size) in &shape.post_machining {
        let end = match face {
            Face::Top => y(depth_y(layout, depth)),
            Face::Bottom => y(depth_y(layout, total - depth)),
        };
        let at = face_copper(face);
        let (outer, inner) = (size as f32 * scale * 0.5, hole as f32 * scale * 0.5);
        // A countersink narrows to the hole; a counterbore keeps its width.
        let inner = if mode == PostMachiningMode::Countersink { inner } else { outer };
        let points = vec![Pos2::new(cx - outer, at), Pos2::new(cx + outer, at), Pos2::new(cx + inner, end), Pos2::new(cx - inner, end)];
        painter.add(Shape::convex_polygon(points, background, Stroke::new(1.0, tokens.fg_inactive)));
    }
}
