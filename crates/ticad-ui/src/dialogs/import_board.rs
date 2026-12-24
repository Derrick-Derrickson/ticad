//! Import Board dialog and Import Report panel (T4.084, REQ_LIB_171, ARCH_IO_003,
//! UIG-090..092, UIG-100..103, UIG-110).
//!
//! The dialog reads the file's layers in a scheduler job, shows each with its automatic match
//! in a drop-down, and sends the choice as the `map=` parameter of `import.board`. A saved
//! mapping lies beside the source file as `<file>.layermap` and is applied when it is opened.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use egui::accesskit::Role;
use egui::{Align2, RichText, Vec2};
use ticad_core::jobs::{JobClass, JobHandle};
use ticad_engine::command::{Params, Value};
use ticad_interop::import::{ImporterRegistry, LayerMap, LayerPreview};
use ticad_interop::loss::LossKind;
use ticad_model::LayerId;

use crate::a11y;
use crate::app::{Shell, ShellState};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tr;
use crate::widgets::{CellValue, ColumnKind, ItemTable, ItemTableState, RowId, TableColumn, TableModel, TableRow};

/// Stable panel identifier of the translation report (UIG-021).
pub const REPORT_PANEL_ID: &str = "import_report";

/// Extension appended to a source file's name for its saved layer mapping.
const MAPPING_SUFFIX: &str = ".layermap";

/// Where the mapping of the source file `path` is saved.
pub fn mapping_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(MAPPING_SUFFIX);
    PathBuf::from(name)
}

/// One row of the layer table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerRow {
    pub name: String,
    pub objects: usize,
    /// The importer's automatic match.
    pub matched: Option<LayerId>,
    /// The user's choice; `None` drops the layer.
    pub choice: Option<LayerId>,
}

#[derive(Debug)]
struct Probe {
    format: String,
    format_name: String,
    layers: Vec<LayerPreview>,
    saved: Option<LayerMap>,
    /// Why a saved mapping beside the file was not applied.
    saved_error: Option<String>,
}

fn probe(path: &Path, format: Option<&str>) -> Result<Probe, String> {
    let registry = ImporterRegistry::with_builtins();
    let importer = registry.select(path, format).map_err(|e| e.0)?;
    let layers = importer.layers(path).map_err(|e| e.0)?;
    let (mut saved, mut saved_error) = (None, None);
    if let Ok(spec) = std::fs::read_to_string(mapping_path(path)) {
        match LayerMap::parse_spec(spec.trim()) {
            Ok(map) => saved = Some(map),
            Err(e) => saved_error = Some(e),
        }
    }
    Ok(Probe {
        format: importer.id().to_owned(),
        format_name: importer.name().to_owned(),
        layers,
        saved,
        saved_error,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SortColumn {
    Name,
    Objects,
    Native,
}

/// Native layers offered in the drop-down: outer copper and technical layers first, then inner
/// copper and user layers.
fn native_layers() -> Vec<LayerId> {
    let mut layers = vec![
        LayerId::F_CU,
        LayerId::B_CU,
        LayerId::EDGE_CUTS,
        LayerId::F_SILKS,
        LayerId::B_SILKS,
        LayerId::F_MASK,
        LayerId::B_MASK,
        LayerId::F_PASTE,
        LayerId::B_PASTE,
        LayerId::F_ADHES,
        LayerId::B_ADHES,
        LayerId::F_CRTYD,
        LayerId::B_CRTYD,
        LayerId::F_FAB,
        LayerId::B_FAB,
        LayerId::MARGIN,
        LayerId::DWGS_USER,
        LayerId::CMTS_USER,
        LayerId::ECO1_USER,
        LayerId::ECO2_USER,
    ];
    layers.extend((1..=30).map(LayerId::inner));
    layers.extend((1..=45).map(LayerId::user));
    layers
}

/// The drop-down's entries: "Drop layer", then every native layer.
fn choices() -> impl Iterator<Item = Option<LayerId>> {
    std::iter::once(None).chain(native_layers().into_iter().map(Some))
}

fn choice_label(choice: Option<LayerId>) -> String {
    choice.map_or_else(
        || tr!("import-drop-layer", context: "Drop-down entry that leaves a foreign layer out"),
        LayerId::name,
    )
}

/// The Import Board dialog.
#[derive(Default)]
pub struct ImportBoardDialog {
    open: bool,
    path_text: String,
    format: Option<String>,
    job: Option<JobHandle<Result<Probe, String>>>,
    /// The file the rows below were read from, with its format ID and name.
    source: Option<(PathBuf, String, String)>,
    rows: Vec<LayerRow>,
    filter: String,
    sort: Option<(SortColumn, bool)>,
    error: Option<String>,
    notice: Option<String>,
    /// The entry under the cursor of the open drop-down: row index and choice index.
    highlight: Option<(usize, usize)>,
    /// Put the keyboard focus on the path field in the next frame, so Tab starts in the dialog.
    focus_path: bool,
}

impl ImportBoardDialog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The layer table of the file last read.
    pub fn rows(&self) -> &[LayerRow] {
        &self.rows
    }

    /// Open the dialog; with a `file`, read its layers at once.
    pub fn open(&mut self, state: &ShellState, file: Option<String>, format: Option<String>) {
        *self = Self {
            open: true,
            focus_path: true,
            path_text: file.unwrap_or_default(),
            format,
            ..Self::default()
        };
        if !self.path_text.is_empty() {
            self.read_layers(state);
        }
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    fn read_layers(&mut self, state: &ShellState) {
        let path = PathBuf::from(self.path_text.trim());
        let format = self.format.clone();
        self.source = None;
        self.rows.clear();
        self.error = None;
        self.notice = None;
        self.job = Some(state.jobs().spawn_titled(
            JobClass::Foreground,
            "import.probe",
            "Reading board file",
            move |_| probe(&path, format.as_deref()),
        ));
    }

    fn poll(&mut self) {
        let Some(result) = self.job.as_ref().and_then(JobHandle::try_recv) else {
            return;
        };
        self.job = None;
        match result {
            Ok(Ok(found)) => {
                // Saved entries for layers this file does not have.
                let ignored = found.saved.as_ref().map_or(0, |m| {
                    m.entries()
                        .keys()
                        .filter(|name| !found.layers.iter().any(|l| l.name == **name))
                        .count()
                });
                self.rows = found
                    .layers
                    .into_iter()
                    .map(|l| LayerRow {
                        choice: found
                            .saved
                            .as_ref()
                            .and_then(|m| m.get(&l.name))
                            .unwrap_or(l.matched),
                        name: l.name,
                        objects: l.objects,
                        matched: l.matched,
                    })
                    .collect();
                if found.saved.is_some() {
                    self.notice = Some(if ignored == 0 {
                        tr!(
                            "import-mapping-loaded",
                            context: "Note that a saved layer mapping was applied"
                        )
                    } else {
                        tr!(
                            "import-mapping-partial",
                            context: "Note that a saved layer mapping named layers the file does not have",
                            count = ignored
                        )
                    });
                }
                self.error = found.saved_error;
                self.source = Some((
                    PathBuf::from(self.path_text.trim()),
                    found.format,
                    found.format_name,
                ));
            }
            Ok(Err(e)) => self.error = Some(e),
            Err(_) => {
                self.error = Some(tr!(
                    "import-read-failed",
                    context: "Error when reading the file to import failed unexpectedly"
                ));
            }
        }
    }

    /// The chosen mapping in the form of the `map=` parameter.
    fn map_spec(&self) -> Result<String, String> {
        let mut map = LayerMap::new();
        for row in &self.rows {
            match row.choice {
                Some(id) => map.map(row.name.clone(), id),
                None => map.drop_layer(row.name.clone()),
            }
        }
        map.to_spec()
    }

    fn save_mapping(&mut self) {
        let Some((path, ..)) = &self.source else {
            return;
        };
        let target = mapping_path(path);
        let saved = self
            .map_spec()
            .and_then(|spec| std::fs::write(&target, spec + "\n").map_err(|e| e.to_string()));
        match saved {
            Ok(()) => {
                self.error = None;
                self.notice = Some(tr!(
                    "import-mapping-saved",
                    context: "Note naming the file the layer mapping was saved to",
                    file = target.display().to_string()
                ));
            }
            Err(e) => self.error = Some(e),
        }
    }

    /// Indices of the rows that pass the filter, in the sorted order.
    fn visible_rows(&self) -> Vec<usize> {
        let needle = self.filter.to_lowercase();
        let mut shown: Vec<usize> = (0..self.rows.len())
            .filter(|&i| {
                let row = &self.rows[i];
                row.name.to_lowercase().contains(&needle)
                    || choice_label(row.choice).to_lowercase().contains(&needle)
            })
            .collect();
        if let Some((column, ascending)) = self.sort {
            shown.sort_by(|&a, &b| {
                let (a, b) = (&self.rows[a], &self.rows[b]);
                let order = match column {
                    SortColumn::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                    SortColumn::Objects => a.objects.cmp(&b.objects),
                    SortColumn::Native => choice_label(a.choice).cmp(&choice_label(b.choice)),
                };
                if ascending { order } else { order.reverse() }
            });
        }
        shown
    }

    /// The visible rows as tab-separated text, as Ctrl+C copies them.
    pub fn tsv(&self) -> String {
        self.visible_rows()
            .into_iter()
            .map(|i| {
                let r = &self.rows[i];
                format!("{}\t{}\t{}\n", r.name, r.objects, choice_label(r.choice))
            })
            .collect()
    }

    fn header(&mut self, ui: &mut egui::Ui, column: SortColumn, title: String) {
        let arrow = match self.sort {
            Some((c, true)) if c == column => " ^",
            Some((c, false)) if c == column => " v",
            _ => "",
        };
        let text = format!("{title}{arrow}");
        let response = ui.button(text);
        a11y::label_response(&response, Role::Button, title);
        if response.clicked() {
            let ascending = self.sort != Some((column, true));
            self.sort = Some((column, ascending));
        }
    }

    /// Keys of the layer table, handled before the drop-downs are drawn: Up and Down move
    /// between rows, Enter, F2 or Space open a row's drop-down, and in an open one the arrows
    /// move the cursor and Enter or Space confirm. `ids` are the drop-downs of the `shown` rows.
    fn table_keys(&mut self, ctx: &egui::Context, shown: &[usize], ids: &[egui::Id]) {
        let Some(at) = ctx
            .memory(|m| m.focused())
            .and_then(|focused| ids.iter().position(|id| *id == focused))
        else {
            return;
        };
        let pressed = |key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key));
        let popup = ids[at].with("popup");
        if !egui::ComboBox::is_open(ctx, ids[at]) {
            if pressed(egui::Key::ArrowUp) {
                ctx.memory_mut(|m| m.request_focus(ids[at.saturating_sub(1)]));
            } else if pressed(egui::Key::ArrowDown) {
                ctx.memory_mut(|m| m.request_focus(ids[(at + 1).min(ids.len() - 1)]));
            } else if pressed(egui::Key::F2) {
                // Enter and Space open it as a click on the focused button.
                egui::Popup::open_id(ctx, popup);
            }
            return;
        }
        let row = shown[at];
        let choices: Vec<Option<LayerId>> = choices().collect();
        let current = match self.highlight {
            Some((r, c)) if r == row => c,
            _ => choices.iter().position(|c| *c == self.rows[row].choice).unwrap_or(0),
        };
        if pressed(egui::Key::ArrowUp) {
            self.highlight = Some((row, current.saturating_sub(1)));
        } else if pressed(egui::Key::ArrowDown) {
            self.highlight = Some((row, (current + 1).min(choices.len() - 1)));
        } else if pressed(egui::Key::Enter) || pressed(egui::Key::Space) {
            self.rows[row].choice = choices[current];
            egui::Popup::close_id(ctx, popup);
        }
    }

    fn table(&mut self, ui: &mut egui::Ui, state: &ShellState, height: f32) {
        let tokens = &state.ui_tokens;
        let filter_label = tr!("import-filter-label", context: "Accessible name of the layer filter field");
        let filter = ui.add(
            egui::TextEdit::singleline(&mut self.filter)
                .hint_text(tr!("table-filter-hint", context: "Hint of a table filter field"))
                .desired_width(f32::INFINITY),
        );
        a11y::label_response(&filter, Role::TextInput, filter_label);
        egui::ScrollArea::vertical()
            .max_height(height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                egui::Grid::new("import_board_layers")
                    .num_columns(3)
                    .striped(true)
                    .spacing([tokens.space_l, tokens.space_s])
                    .show(ui, |ui| {
                        self.header(ui, SortColumn::Name, tr!("import-column-foreign", context: "Table header: layer in the foreign file"));
                        self.header(ui, SortColumn::Objects, tr!("import-column-objects", context: "Table header: number of objects on a layer"));
                        self.header(ui, SortColumn::Native, tr!("import-column-native", context: "Table header: native layer to import into"));
                        ui.end_row();
                        let shown = self.visible_rows();
                        let ids: Vec<egui::Id> = shown
                            .iter()
                            .map(|&i| ui.make_persistent_id(egui::IdSalt::new(("import_layer", i))))
                            .collect();
                        self.table_keys(ui.ctx(), &shown, &ids);
                        for i in shown {
                            let highlight = self.highlight;
                            let row = &mut self.rows[i];
                            let name_cell = ui.label(&row.name).rect;
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(row.objects.to_string());
                            });
                            let selected = choice_label(row.choice);
                            let combo = egui::ComboBox::from_id_salt(("import_layer", i))
                                .selected_text(selected.clone())
                                .show_ui(ui, |ui| {
                                    let cursor = highlight.filter(|(r, _)| *r == i).map(|(_, c)| c);
                                    for (index, choice) in choices().enumerate() {
                                        let label = choice_label(choice);
                                        let under_cursor = cursor.map_or(row.choice == choice, |c| c == index);
                                        let item = ui.selectable_label(under_cursor, label.clone());
                                        a11y::label_response(&item, Role::Button, label);
                                        if item.clicked() {
                                            row.choice = choice;
                                        }
                                        if cursor == Some(index) {
                                            item.scroll_to_me(None);
                                        }
                                    }
                                });
                            let open = combo.inner.is_some();
                            if !open && highlight.is_some_and(|(r, _)| r == i) {
                                self.highlight = None;
                            }
                            let name = tr!(
                                "import-native-for",
                                context: "Accessible name of a layer drop-down",
                                layer = row.name.clone(),
                                native = selected
                            );
                            a11y::label_response(&combo.response, Role::ComboBox, name);
                            if combo.response.gained_focus() {
                                combo.response.scroll_to_me(None);
                            }
                            if combo.response.has_focus() {
                                // Keep the arrows, and Escape while the drop-down is open, from
                                // moving or dropping the focus.
                                ui.memory_mut(|m| {
                                    m.set_focus_lock_filter(
                                        combo.response.id,
                                        egui::EventFilter {
                                            vertical_arrows: true,
                                            escape: open,
                                            ..Default::default()
                                        },
                                    );
                                });
                                ui.painter().rect_stroke(
                                    name_cell.union(combo.response.rect).expand(2.0),
                                    ui.visuals().widgets.hovered.corner_radius,
                                    ui.visuals().selection.stroke,
                                    egui::StrokeKind::Outside,
                                );
                            }
                            ui.end_row();
                        }
                    });
            });
        if self.rows.is_empty() {
            ui.label(tr!("import-no-layers", context: "Placeholder when the file has no layers to map"));
        }
    }

    pub fn draw(&mut self, ctx: &egui::Context, state: &mut ShellState) {
        if !self.open {
            return;
        }
        self.poll();
        // Read before drawing: an open drop-down closes itself on the Escape that must not also
        // close the dialog.
        let popup_was_open = egui::Popup::is_any_open(ctx);
        if self.job.is_some() {
            ctx.request_repaint();
        }
        let tokens = state.ui_tokens.clone();
        let title = tr!("dialog-import-board-title", context: "Import Board dialog title");
        let bounds = state.dialog_bounds.unwrap_or_else(|| ctx.content_rect());
        let avail = (bounds.size() - Vec2::splat(40.0)).max(Vec2::splat(200.0));
        let width = 520.0_f32.min(avail.x);
        let (mut open, mut read, mut save, mut import, mut cancel) = (true, false, false, false, false);
        egui::Window::new(title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .constrain_to(bounds)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .default_width(width)
            .max_size(avail)
            .show(ctx, |ui| {
                ui.set_width(width);
                let file_label = tr!("import-file-label", context: "Label of the file path field");
                ui.label(&file_label);
                ui.horizontal(|ui| {
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut self.path_text).desired_width(width * 0.7),
                    );
                    a11y::label_response(&field, Role::TextInput, file_label);
                    if std::mem::take(&mut self.focus_path) {
                        field.request_focus();
                    }
                    let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let label = tr!("import-read-layers", context: "Button that reads the chosen file's layers");
                    let button = ui.add_enabled(!self.path_text.trim().is_empty(), egui::Button::new(&label));
                    a11y::label_response(&button, Role::Button, label);
                    read = button.clicked() || (entered && !self.path_text.trim().is_empty());
                    if field.changed() {
                        // The table belongs to the file it was read from.
                        self.job = None;
                        self.format = None;
                        self.source = None;
                        self.rows.clear();
                        self.error = None;
                        self.notice = None;
                    }
                });
                if self.job.is_some() {
                    ui.label(tr!("import-reading", context: "Shown while the file is being read"));
                }
                if let Some((_, _, format_name)) = &self.source {
                    ui.label(tr!(
                        "import-format",
                        context: "Detected format of the file to import",
                        format = format_name.clone()
                    ));
                    self.table(ui, state, (avail.y - 260.0).clamp(80.0, 360.0));
                }
                if let Some(error) = &self.error {
                    ui.label(RichText::new(error).color(tokens.fg_negative));
                }
                if let Some(notice) = &self.notice {
                    let response = ui.label(notice);
                    a11y::label_response(&response, Role::Label, notice.clone());
                }
                if state.is_unsaved() {
                    ui.label(
                        RichText::new(tr!(
                            "import-replaces-unsaved",
                            context: "Warning that importing replaces a board with unsaved changes"
                        ))
                        .color(tokens.fg_neutral),
                    );
                }
                ui.add_space(tokens.space_m);
                ui.horizontal(|ui| {
                    let ready = self.source.is_some();
                    let save_label = tr!("import-save-mapping", context: "Button that saves the layer mapping");
                    let save_button = ui.add_enabled(ready, egui::Button::new(&save_label));
                    a11y::label_response(&save_button, Role::Button, save_label);
                    save = save_button.clicked();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let import_label = tr!("import-confirm", context: "Button that imports the board");
                        let import_button = ui.add_enabled(ready, egui::Button::new(&import_label));
                        a11y::label_response(&import_button, Role::Button, import_label);
                        import = import_button.clicked();
                        let cancel_label = tr!("import-cancel", context: "Cancel button of the Import Board dialog");
                        let cancel_button = ui.button(&cancel_label);
                        a11y::label_response(&cancel_button, Role::Button, cancel_label);
                        cancel = cancel_button.clicked();
                    });
                });
            });

        if !ctx.text_edit_focused() && ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy))) {
            ctx.copy_text(self.tsv());
        }
        if !popup_was_open
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            cancel = true;
        }
        if read {
            self.read_layers(state);
            ctx.request_repaint();
        }
        if save {
            self.save_mapping();
        }
        if import && let Some((path, format, _)) = &self.source {
            match self.map_spec() {
                Ok(map) => {
                    let params = Params::new()
                        .with("file", Value::Text(path.display().to_string()))
                        .with("format", Value::Text(format.clone()))
                        .with("map", Value::Text(map));
                    state.send_command("import.board", params);
                    self.close();
                }
                Err(e) => self.error = Some(e),
            }
        } else if cancel || !open {
            self.close();
        }
    }
}

fn kind_label(kind: LossKind) -> String {
    match kind {
        LossKind::DroppedObject => tr!("import-kind-dropped-object", context: "Report entry: an object was left out"),
        LossKind::ApproximatedObject => tr!("import-kind-approximated-object", context: "Report entry: an object was approximated"),
        LossKind::DroppedRule => tr!("import-kind-dropped-rule", context: "Report entry: a design rule was left out"),
        LossKind::ApproximatedRule => tr!("import-kind-approximated-rule", context: "Report entry: a design rule was approximated"),
    }
}

fn report_column(id: &str, title: String, default_width: f32) -> TableColumn {
    TableColumn {
        id: id.to_owned(),
        title,
        unit: None,
        kind: ColumnKind::Text,
        editable: false,
        default_width,
    }
}

/// Dockable panel listing what the latest import dropped or approximated.
pub struct ImportReportPanel {
    table: ItemTableState,
    selection: HashSet<RowId>,
}

impl ImportReportPanel {
    pub fn register(shell: &mut Shell) {
        let panel = Self {
            table: ItemTableState::new(egui::Id::unique(REPORT_PANEL_ID)),
            selection: HashSet::new(),
        };
        shell.add_panel_with_default(Box::new(panel), DefaultPlacement::hidden(DockEdge::Bottom));
    }

    fn model(state: &ShellState) -> TableModel {
        let rows = state.import_report.as_ref().map_or_else(Vec::new, |report| {
            report
                .entries()
                .iter()
                .enumerate()
                .map(|(i, e)| TableRow {
                    id: i as RowId,
                    cells: vec![
                        CellValue::Text(kind_label(e.kind)),
                        CellValue::Text(e.item.clone()),
                        CellValue::Text(e.location.to_string()),
                        CellValue::Text(e.reason.clone()),
                    ],
                    editable_cells: None,
                })
                .collect()
        });
        let empty_message = if state.import_report.is_some() {
            tr!("import-report-clean", context: "Placeholder when an import lost nothing")
        } else {
            tr!("import-report-empty", context: "Placeholder before any board was imported")
        };
        TableModel {
            version: state.import_report_gen,
            columns: vec![
                report_column("kind", tr!("import-report-kind", context: "Report header: what happened"), 140.0),
                report_column("item", tr!("import-report-item", context: "Report header: the item"), 160.0),
                report_column("location", tr!("import-report-location", context: "Report header: place in the source file"), 200.0),
                report_column("reason", tr!("import-report-reason", context: "Report header: why"), 360.0),
            ],
            rows,
            empty_message,
        }
    }
}

impl Panel for ImportReportPanel {
    fn id(&self) -> &str {
        REPORT_PANEL_ID
    }

    fn title(&self) -> String {
        tr!("panel-import-report", context: "Title of the import translation report panel")
    }

    fn min_bottom_dock_height(&self) -> Option<f32> {
        // The default band height leaves no room for rows under the summary, filter and header.
        Some(190.0)
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        if let Some(report) = &state.import_report {
            ui.label(tr!(
                "import-report-summary",
                context: "Totals above the import report table",
                objects = report.imported_objects,
                rules = report.imported_rules,
                losses = report.loss_count()
            ));
        }
        let model = Self::model(state);
        let out = ItemTable::show(ui, &state.ui_tokens, &model, &mut self.table, &self.selection);
        if let Some(selection) = out.selection_change {
            self.selection = selection;
        }
        if let Some(tsv) = out.copied_tsv {
            ui.ctx().copy_text(tsv);
        }
    }
}
