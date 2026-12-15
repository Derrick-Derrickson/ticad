//! Clearance Matrix panel: net class against net class, for one object pair type and one layer
//! (T3.039, REQ_RUL_030, ARCH_UI_016, ARCH_RULE_001, UIG-098, UIG-100, UIG-101).
//!
//! The matrix keeps nothing of its own. Each cell is read from the board's custom rules through
//! [`ticad_rules::class_matrix`], so a clearance rule written by hand whose scope names one net
//! class on each side (and optionally one object type on each side) shows in it, and an edit runs
//! `clearance.set_class_pair`, which changes the rule that holds the cell or adds one. A cell no
//! rule holds shows the value the net classes give, in parentheses.

use std::collections::{BTreeMap, HashSet};

use egui::{RichText, Ui};
use ticad_engine::command::{Params, Value};
use ticad_model::numeric::LengthUnit;
use ticad_model::{Board, LayerId, Nm};
use ticad_rules::class_matrix::{self, Cell, CellKey, PairType};
use ticad_rules::RuleSet;

use crate::app::{Shell, ShellState};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tr;
use crate::widgets::fields::{eval_length_expr, format_length_field};
use crate::widgets::item_table::{CellValue, ColumnKind, ItemTable, ItemTableState, RowId, TableColumn, TableModel, TableRow};

/// Stable panel identifier used in saved layouts and `panel.show clearance_matrix` (UIG-021).
pub const PANEL_ID: &str = "clearance_matrix";

/// The command a cell edit runs.
pub const SET_COMMAND: &str = "clearance.set_class_pair";

/// One cell as the matrix shows it: the clearance and the rule that sets it, or `None` when the
/// net classes give the value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownCell {
    pub clearance: Nm,
    pub rule: Option<String>,
}

pub struct ClearanceMatrixPanel {
    pair: PairType,
    layer: Option<LayerId>,
    table_state: ItemTableState,
    selection: HashSet<RowId>,
    error: Option<String>,
}

impl Default for ClearanceMatrixPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl ClearanceMatrixPanel {
    pub fn new() -> Self {
        Self {
            pair: PairType::Any,
            layer: None,
            table_state: ItemTableState::new(egui::Id::unique("clearance_matrix_table")),
            selection: HashSet::new(),
            error: None,
        }
    }

    /// Default placement: hidden in the centre until opened.
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Center)
    }

    /// Register the Clearance Matrix panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    /// The object pair type shown.
    pub fn pair(&self) -> PairType {
        self.pair
    }

    /// Show the cells for the object pair type `pair`.
    pub fn set_pair(&mut self, pair: PairType) {
        self.pair = pair;
        self.error = None;
    }

    /// The layer shown: `None` for the rules of every layer.
    pub fn layer(&self) -> Option<LayerId> {
        self.layer
    }

    /// Show the cells for `layer` (`None` for every layer).
    pub fn set_layer(&mut self, layer: Option<LayerId>) {
        self.layer = layer;
        self.error = None;
    }

    /// The reason the last edit was refused, shown below the table (UIG-098).
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The net classes in the order of the rows and the columns: Default first.
    pub fn classes(board: &Board) -> Vec<String> {
        let mut v = vec!["Default".to_owned()];
        for c in board.rules.netclasses() {
            if !v.contains(&c.name) {
                v.push(c.name.clone());
            }
        }
        v
    }

    /// The cell of the row class `row` and the column class `col` for the pair type and layer
    /// shown. For a pair of two types, `row` is the class of the first type.
    pub fn cell(&self, board: &Board, row: &str, col: &str) -> ShownCell {
        let cells = class_matrix::cells(&RuleSet::parse(&board.custom_rules));
        self.shown(board, &cells, row, col)
    }

    fn shown(&self, board: &Board, cells: &BTreeMap<CellKey, Cell>, row: &str, col: &str) -> ShownCell {
        let key = CellKey::new(row, col, self.pair, self.layer);
        match class_matrix::resolved(cells, &key) {
            Some(c) => ShownCell { clearance: c.clearance, rule: Some(c.rule.clone()) },
            None => ShownCell {
                clearance: class_clearance(board, row).max(class_clearance(board, col)).max(board.rules.min_clearance),
                rule: None,
            },
        }
    }

    /// The table: one row per net class, a first column with the class name and one column per
    /// net class holding the clearances (UIG-100, UIG-101).
    pub fn model(&self, board: &Board, unit: LengthUnit) -> TableModel {
        let classes = Self::classes(board);
        let cells = class_matrix::cells(&RuleSet::parse(&board.custom_rules));
        let mut columns = vec![TableColumn {
            id: "class".to_owned(),
            title: tr!("clearance-matrix-col-class", context: "Clearance matrix column: the net class of the row"),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 120.0,
        }];
        for c in &classes {
            columns.push(TableColumn {
                id: format!("class:{c}"),
                title: c.clone(),
                unit: Some(unit_label(unit).to_owned()),
                kind: ColumnKind::Text,
                editable: true,
                default_width: 90.0,
            });
        }
        let rows = classes
            .iter()
            .enumerate()
            .map(|(i, row)| {
                let mut cells_out = vec![CellValue::Text(row.clone())];
                for col in &classes {
                    let s = self.shown(board, &cells, row, col);
                    // The unit is in the column header (UIG-101), so the cell holds the number.
                    let text = format_length_field(s.clearance, unit);
                    let text = text.trim_end_matches(unit_label(unit)).trim_end().to_owned();
                    cells_out.push(CellValue::Text(if s.rule.is_some() { text } else { format!("({text})") }));
                }
                TableRow { id: i as RowId, cells: cells_out, editable_cells: None }
            })
            .collect();
        TableModel {
            version: 0,
            columns,
            rows,
            empty_message: tr!("clearance-matrix-empty", context: "Clearance matrix with no board open"),
        }
    }

    /// Set the cell of `row` and `col` to the length `text` (an expression with an optional unit,
    /// in `unit` when it has none) by running `clearance.set_class_pair`. A value that is not a
    /// length, or is negative, is refused with its reason and the board is not changed (UIG-098).
    pub fn edit_cell(&mut self, state: &mut ShellState, row: &str, col: &str, text: &str) -> Result<(), String> {
        let Some(snapshot) = state.snapshot.clone() else {
            return Err("no board is open".to_owned());
        };
        let unit = active_unit(state);
        let current = self.cell(&snapshot.board, row, col).clearance;
        let text = text.trim().trim_start_matches('(').trim_end_matches(')');
        let result = match eval_length_expr(text, current, unit) {
            Ok(v) if v < 0 => Err(tr!("clearance-matrix-negative", context: "Clearance matrix: an edit was refused because the value is negative")),
            Ok(v) => Ok(v),
            Err(e) => Err(e),
        };
        let nm = match result {
            Ok(v) => v,
            Err(e) => {
                state.status.set_transient(e.clone());
                self.error = Some(e.clone());
                return Err(e);
            }
        };
        self.error = None;
        let mut p = Params::new().text("row", row).text("col", col);
        p.0.insert("mm".to_owned(), Value::Length(nm));
        let p = p.text("pair", &self.pair.name()).text("layer", &self.layer.map_or("any".to_owned(), |l| l.name()));
        state.send_command(SET_COMMAND, p);
        Ok(())
    }

    fn draw_selectors(&mut self, ui: &mut Ui, board: &Board) {
        ui.horizontal(|ui| {
            ui.label(tr!("clearance-matrix-pair", context: "Clearance matrix: label of the object pair type selector"));
            egui::ComboBox::from_id_salt("clearance_matrix_pair")
                .selected_text(pair_title(self.pair))
                .show_ui(ui, |ui| {
                    for p in PairType::all() {
                        if ui.selectable_label(self.pair == p, pair_title(p)).clicked() {
                            self.set_pair(p);
                        }
                    }
                });
            ui.label(tr!("clearance-matrix-layer", context: "Clearance matrix: label of the layer selector"));
            let every = tr!("clearance-matrix-every-layer", context: "Clearance matrix: layer selector entry for rules of every layer");
            egui::ComboBox::from_id_salt("clearance_matrix_layer")
                .selected_text(self.layer.map_or(every.clone(), |l| board.layer_name(l).to_owned()))
                .show_ui(ui, |ui| {
                    if ui.selectable_label(self.layer.is_none(), every.clone()).clicked() {
                        self.set_layer(None);
                    }
                    for l in board.copper_layers().iter() {
                        if ui.selectable_label(self.layer == Some(l), board.layer_name(l)).clicked() {
                            self.set_layer(Some(l));
                        }
                    }
                });
        });
    }
}

impl Panel for ClearanceMatrixPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!("panel-clearance-matrix-title", context: "Title of the Clearance Matrix panel")
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();
        let Some(snapshot) = state.snapshot.clone() else {
            ui.label(
                RichText::new(tr!("clearance-matrix-empty", context: "Clearance matrix with no board open"))
                    .font(tokens.text_body.clone())
                    .color(tokens.fg_inactive),
            );
            return;
        };
        let board = snapshot.board.clone();
        self.draw_selectors(ui, &board);
        ui.add_space(tokens.space_s);
        let model = self.model(&board, active_unit(state));
        let out = ItemTable::show(ui, &tokens, &model, &mut self.table_state, &self.selection);
        if let Some(sel) = out.selection_change {
            self.selection = sel;
        }
        if let Some(edit) = out.edited_cell
            && let Some(row) = model.rows.get(edit.row_id as usize)
            && let Some(CellValue::Text(row_class)) = row.cells.first()
            && let Some(col_class) = model.columns.get(edit.col).and_then(|c| c.id.strip_prefix("class:"))
        {
            let text = edit.value.display_str().to_owned();
            let _ = self.edit_cell(state, &row_class.clone(), col_class, &text);
        }
        if let Some(e) = &self.error {
            ui.label(RichText::new(e).color(tokens.fg_negative));
        }
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

/// The clearance a net class sets: its own, else the Default class's, else the board's.
fn class_clearance(board: &Board, name: &str) -> Nm {
    let find = |n: &str| board.rules.netclasses().iter().find(|c| c.name == n).and_then(|c| c.clearance);
    find(name).or_else(|| find("Default")).unwrap_or(board.rules.clearance)
}

fn pair_title(p: PairType) -> String {
    match p {
        PairType::Any => tr!("clearance-matrix-any-pair", context: "Clearance matrix: pair selector entry for any objects"),
        p => p.name(),
    }
}

fn unit_label(unit: LengthUnit) -> &'static str {
    match unit {
        LengthUnit::Mm => "mm",
        LengthUnit::Mil => "mil",
        LengthUnit::In => "in",
        LengthUnit::Um => "µm",
    }
}

fn active_unit(state: &ShellState) -> LengthUnit {
    state.units_handle.as_ref().map_or_else(|| state.editor.display_unit(), |u| u.get().unit)
}
