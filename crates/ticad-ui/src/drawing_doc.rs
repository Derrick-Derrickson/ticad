//! The drawing editor in the window (T4.049, REQ_OUT_092, ARCH_OUT_007). A drawing is a document
//! tab whose canvas holds its sheets (see `ticad_doc::commands`), so the board's tools, selection,
//! properties and undo work on it as they are. What is particular to a drawing is here: the Sheets
//! panel and the placeholder of a drawing without sheets (UIG-103).

use std::collections::HashSet;

use egui::RichText;
use ticad_doc::commands::{is_drawing, sheets, SheetInfo};
use ticad_edit::Registry;
use ticad_engine::command::Params;
use ticad_model::{Board, LayerId};

use crate::app::{Shell, ShellState};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tr;
use crate::widgets::{CellValue, ColumnKind, ItemTable, ItemTableState, RowId, TableColumn, TableModel, TableRow};

/// Stable panel identifier used in saved layouts and `panel.show sheets` (UIG-021).
pub const PANEL_ID: &str = "sheets";

const NAME_COLUMN: usize = 1;

/// Whether `board` is the canvas of a drawing that has no sheet yet.
pub fn has_no_sheets(board: &Board) -> bool {
    is_drawing(board) && sheets(board).is_empty()
}

/// The layers a drawing is written on, which a board hides until asked for. The sheets' frames and
/// names stand on the first two.
const DRAWING_LAYERS: [LayerId; 4] = [LayerId::DWGS_USER, LayerId::CMTS_USER, LayerId::ECO1_USER, LayerId::ECO2_USER];

/// Shows the drawing layers in this view. Called when a drawing is first fitted: the user may hide
/// them again.
pub fn show_layers(state: &ShellState) {
    let handle = state.appearance_handle.clone().or_else(|| {
        let dispatcher = state.handle.dispatcher()?;
        dispatcher.as_any().downcast_ref::<Registry>().map(Registry::appearance)
    });
    if let Some(handle) = handle {
        for layer in DRAWING_LAYERS {
            handle.set_layer_visible(layer, true);
        }
    }
}

/// Draws over the canvas what to do next, while the open drawing has no sheet.
pub fn draw_empty_placeholder(ui: &mut egui::Ui, rect: egui::Rect, state: &mut ShellState) {
    if !state.snapshot.as_ref().is_some_and(|s| has_no_sheets(&s.board)) {
        return;
    }
    let tokens = state.ui_tokens.clone();
    let area = egui::Rect::from_center_size(rect.center(), egui::vec2(rect.width().min(420.0), rect.height().min(96.0)));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::top_down(egui::Align::Center)));
    child.label(RichText::new(tr!("drawing-empty", context: "Placeholder on the canvas of a drawing without sheets")).color(tokens.fg_inactive));
    child.add_space(tokens.space_s);
    if child.button(tr!("drawing-add-sheet", context: "Button that adds a sheet to a drawing")).clicked() {
        state.send_command("drawing.add_sheet", Params::new());
    }
}

fn column(id: &str, title: String, kind: ColumnKind, editable: bool, default_width: f32) -> TableColumn {
    TableColumn { id: id.to_owned(), title, unit: None, kind, editable, default_width }
}

fn number(n: usize) -> CellValue {
    CellValue::Number { value: n as f64, display: n.to_string() }
}

/// The table of the sheets, left to right.
pub fn sheets_model(all: &[SheetInfo], version: u64) -> TableModel {
    let rows = all
        .iter()
        .enumerate()
        .map(|(i, s)| TableRow {
            id: i as RowId,
            cells: vec![number(i + 1), CellValue::Text(s.name.clone()), CellValue::Text(s.paper.format()), number(s.views)],
            editable_cells: None,
        })
        .collect();
    TableModel {
        version,
        columns: vec![
            // Narrow enough for a side dock of the default width.
            column("number", tr!("sheets-col-number"), ColumnKind::Number, false, 26.0),
            column("name", tr!("sheets-col-name"), ColumnKind::Text, true, 74.0),
            column("paper", tr!("sheets-col-paper"), ColumnKind::Text, false, 34.0),
            column("views", tr!("sheets-col-views"), ColumnKind::Number, false, 34.0),
        ],
        rows,
        empty_message: tr!("sheets-empty"),
    }
}

/// Dockable Sheets panel: selecting a sheet goes to it, and its name is edited in place.
pub struct SheetsPanel {
    table_state: ItemTableState,
    selection: HashSet<RowId>,
    /// The sheet that is selected, kept by UUID while sheets come and go.
    selected: Option<String>,
    version: u64,
    shown: Vec<SheetInfo>,
    locale: String,
    model: Option<TableModel>,
    fixture: Option<Vec<SheetInfo>>,
}

impl Default for SheetsPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl SheetsPanel {
    pub fn new() -> Self {
        Self {
            table_state: ItemTableState::new(egui::Id::unique("sheets_panel_table")),
            selection: HashSet::new(),
            selected: None,
            version: 0,
            shown: Vec::new(),
            locale: String::new(),
            model: None,
            fixture: None,
        }
    }

    /// Show `sheets`, the first one selected, instead of those of the open document, so that the
    /// screen catalogue has the table and its buttons without opening a drawing.
    pub fn show_fixture(&mut self, sheets: Vec<SheetInfo>) {
        *self = Self::new();
        self.selected = sheets.first().map(|s| s.uuid.clone());
        self.fixture = Some(sheets);
    }

    /// Show the open drawing's sheets again.
    pub fn clear_fixture(&mut self) {
        *self = Self::new();
    }

    /// Register the panel on `shell`, hidden on the leading dock edge by default.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), DefaultPlacement::hidden(DockEdge::Leading));
    }
}

impl Panel for SheetsPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!("panel-sheets-title")
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();
        let open = state.snapshot.as_ref().filter(|s| is_drawing(&s.board));
        let Some(all) = self.fixture.clone().or_else(|| open.map(|s| sheets(&s.board))) else {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(tr!("panel-sheets-no-drawing")).color(tokens.fg_inactive));
            });
            return;
        };

        let locale = crate::i18n::locale();
        if self.model.is_none() || all != self.shown || locale != self.locale {
            self.version += 1;
            self.model = Some(sheets_model(&all, self.version));
            self.selection = all.iter().position(|s| Some(&s.uuid) == self.selected.as_ref()).map(|i| i as RowId).into_iter().collect();
            self.shown = all;
            self.locale = locale;
        }
        let Some(model) = self.model.as_ref() else { return };
        let selected = self.selection.iter().next().map(|row| (*row as usize + 1).to_string());

        ui.horizontal_wrapped(|ui| {
            if ui.button(tr!("drawing-add-sheet", context: "Button that adds a sheet to a drawing")).clicked() {
                state.send_command("drawing.add_sheet", Params::new());
            }
            let remove = egui::Button::new(tr!("drawing-remove-sheet", context: "Button that removes the selected sheet"));
            if ui.add_enabled(selected.is_some(), remove).clicked()
                && let Some(sheet) = &selected
            {
                state.send_command("drawing.remove_sheet", Params::new().text("sheet", sheet));
            }
        });

        let out = ItemTable::show(ui, &tokens, model, &mut self.table_state, &self.selection);
        if let Some(next) = out.selection_change {
            self.selection = next;
            let row = self.selection.iter().min().copied();
            self.selected = row.and_then(|row| self.shown.get(row as usize)).map(|s| s.uuid.clone());
            if let Some(row) = row {
                state.send_command("drawing.goto_sheet", Params::new().text("sheet", &(row + 1).to_string()));
            }
        }
        if let Some(edit) = out.edited_cell
            && edit.col == NAME_COLUMN
            && let CellValue::Text(name) = &edit.value
        {
            let sheet = (edit.row_id + 1).to_string();
            state.send_command("drawing.rename_sheet", Params::new().text("sheet", &sheet).text("name", name.trim()));
        }
    }
}
