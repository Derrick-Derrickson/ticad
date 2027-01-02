//! Update Footprints from Library dialog with preview list (T3.155, REQ_BRD_178 to REQ_BRD_180,
//! REQ_LIB_107, UIG-090, UIG-092, UIG-095). The preview and the update are both the
//! `footprint.update` command, so the list shows what the confirming button does.

use std::collections::HashSet;
use std::sync::mpsc::{Receiver, TryRecvError};

use egui::{Align, Layout, Vec2};
use ticad_edit::commands::lib_update::{PREVIEW_SUMMARY, PREVIEW_TRUNCATED};
use ticad_engine::command::{Params, Value};
use ticad_engine::Reply;
use ticad_lib::update::Keep;

use crate::app::ShellState;
use crate::tr;
use crate::widgets::item_table::{
    CellValue, ColumnKind, ItemTable, ItemTableState, RowId, TableColumn, TableModel, TableRow,
};

/// The most differences the preview lists.
const PREVIEW_LIMIT: i64 = 2000;
const LABEL_WIDTH: f32 = 90.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScopeKind {
    All,
    Selection,
    Reference,
    Value,
    LibraryId,
}

impl ScopeKind {
    const ALL: [ScopeKind; 5] = [Self::All, Self::Selection, Self::Reference, Self::Value, Self::LibraryId];

    fn as_param(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Selection => "selection",
            Self::Reference => "reference",
            Self::Value => "value",
            Self::LibraryId => "library_id",
        }
    }

    fn needs_pattern(self) -> bool {
        matches!(self, Self::Reference | Self::Value | Self::LibraryId)
    }

    fn label(self) -> String {
        match self {
            Self::All => tr!("dialog-fpupdate-scope-all", context: "Footprint update scope: every footprint"),
            Self::Selection => tr!("dialog-fpupdate-scope-selection", context: "Footprint update scope: selected footprints"),
            Self::Reference => tr!("dialog-fpupdate-scope-reference", context: "Footprint update scope: by reference designator"),
            Self::Value => tr!("dialog-fpupdate-scope-value", context: "Footprint update scope: by value"),
            Self::LibraryId => tr!("dialog-fpupdate-scope-library", context: "Footprint update scope: by library identifier"),
        }
    }
}

/// The parameters that both footprint update commands take, added to `params`.
pub(crate) fn option_params(params: Params, preview: bool, keep: &Keep, remove_missing: bool) -> Params {
    let flags = [
        ("preview", preview),
        ("keep_text_positions", keep.text_positions),
        ("keep_text_content", keep.text_content),
        ("keep_text_effects", keep.text_effects),
        ("keep_fabrication", keep.fabrication),
        ("keep_overrides", keep.overrides),
        ("keep_models", keep.models),
        ("remove_missing", remove_missing),
    ];
    flags.iter().fold(params, |p, (name, on)| p.with(name, Value::Bool(*on)))
}

/// One row of a two-column form (UIG-095): a right-aligned label of size `label_size`, then `field`.
pub(crate) fn form_row(ui: &mut egui::Ui, label_size: Vec2, label: String, field: &mut dyn FnMut(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(label_size, Layout::right_to_left(Align::Center), |ui| {
            ui.label(label);
        });
        field(ui);
    });
}

/// The rows of what to keep, `per_row` to a row, and what to remove; whether a choice changed.
pub(crate) fn option_rows(ui: &mut egui::Ui, label_size: Vec2, per_row: usize, keep: &mut Keep, remove_missing: &mut bool) -> bool {
    let mut changed = false;
    let mut kept = [
        (&mut keep.text_positions, tr!("dialog-fpupdate-keep-positions", context: "Footprint update keep option")),
        (&mut keep.text_content, tr!("dialog-fpupdate-keep-content", context: "Footprint update keep option")),
        (&mut keep.text_effects, tr!("dialog-fpupdate-keep-effects", context: "Footprint update keep option")),
        (&mut keep.fabrication, tr!("dialog-fpupdate-keep-fabrication", context: "Footprint update keep option")),
        (&mut keep.overrides, tr!("dialog-fpupdate-keep-overrides", context: "Footprint update keep option")),
        (&mut keep.models, tr!("dialog-fpupdate-keep-models", context: "Footprint update keep option")),
    ];
    for (i, row) in kept.chunks_mut(per_row).enumerate() {
        let label = if i == 0 { tr!("dialog-fpupdate-keep-label", context: "Label of the footprint update keep options") } else { String::new() };
        form_row(ui, label_size, label, &mut |ui| {
            for (on, text) in row.iter_mut() {
                changed |= ui.checkbox(on, text.as_str()).changed();
            }
        });
    }
    let label = tr!("dialog-fpupdate-remove-label", context: "Label of the footprint update remove option");
    form_row(ui, label_size, label, &mut |ui| {
        let text = tr!("dialog-fpupdate-remove-missing", context: "Footprint update option");
        changed |= ui.checkbox(&mut *remove_missing, text).changed();
    });
    changed
}

/// What the preview shown was computed from.
type Shown = (Option<u64>, Vec<String>);

/// The dialog's choices, the preview it shows and the request that is out for the next one.
#[derive(Debug)]
pub struct UpdateFootprintsDialog {
    open: bool,
    scope: ScopeKind,
    pattern: String,
    keep: Keep,
    remove_missing: bool,
    dirty: bool,
    shown: Shown,
    pending: Option<Receiver<Reply>>,
    rows: Vec<[String; 6]>,
    /// The footprints the update changes, also those whose differences the rows left out.
    to_change: usize,
    /// Skipped footprints, lost pads and errors, as the command words them.
    notes: Vec<String>,
    model: TableModel,
    table_state: ItemTableState,
    selected_rows: HashSet<RowId>,
}

impl Default for UpdateFootprintsDialog {
    fn default() -> Self {
        Self::new()
    }
}

impl UpdateFootprintsDialog {
    pub fn new() -> Self {
        Self {
            open: false,
            scope: ScopeKind::All,
            pattern: String::new(),
            keep: Keep::default(),
            remove_missing: false,
            dirty: true,
            shown: (None, Vec::new()),
            pending: None,
            rows: Vec::new(),
            to_change: 0,
            notes: Vec::new(),
            model: TableModel::default(),
            table_state: ItemTableState::new(egui::Id::unique("update_footprints_table")),
            selected_rows: HashSet::new(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
        self.dirty = true;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.pending = None;
    }

    /// Whether the choices make a command: a pattern scope needs its pattern.
    fn complete(&self) -> bool {
        !self.scope.needs_pattern() || !self.pattern.trim().is_empty()
    }

    fn build_params(&self, preview: bool) -> Params {
        let pattern = if self.scope.needs_pattern() { self.pattern.trim() } else { "" };
        let params = Params::new().text("scope", self.scope.as_param()).text("match", pattern);
        option_params(params, preview, &self.keep, self.remove_missing)
    }

    fn clear_preview(&mut self) {
        self.rows.clear();
        self.to_change = 0;
        self.notes.clear();
    }

    /// Take the count, rows and notes from a preview reply.
    fn take_reply(&mut self, reply: &Reply) {
        self.clear_preview();
        if reply.is_error {
            self.notes.push(reply.text.clone());
        } else {
            // The first line counts and the second names the columns.
            let mut lines = reply.text.lines();
            self.to_change = lines
                .next()
                .and_then(|l| l.strip_prefix(PREVIEW_SUMMARY)?.split_once(" to change")?.0.parse().ok())
                .unwrap_or(0);
            for line in lines.filter(|l| !l.starts_with("reference\tlibrary item\t")) {
                match <[&str; 6]>::try_from(line.split('\t').collect::<Vec<_>>()) {
                    Ok(cells) => self.rows.push(cells.map(str::to_owned)),
                    // The command's advice to raise `limit` is nothing the dialog can do.
                    Err(_) => self.notes.push(match line.strip_suffix(PREVIEW_TRUNCATED).and_then(|n| n.parse::<i64>().ok()) {
                        Some(count) => tr!("dialog-fpupdate-truncated", count = count),
                        None => line.to_owned(),
                    }),
                }
            }
        }
        self.rebuild_model();
    }

    fn rebuild_model(&mut self) {
        let column = |id: &str, title: String, width: f32| TableColumn {
            id: id.into(),
            title,
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: width,
        };
        let columns = vec![
            column("reference", tr!("dialog-fpupdate-col-reference", context: "Footprint update table Reference column"), 80.0),
            column("library", tr!("dialog-fpupdate-col-library", context: "Footprint update table Library Item column"), 160.0),
            column("item", tr!("dialog-fpupdate-col-item", context: "Footprint update table Item column"), 110.0),
            column("property", tr!("dialog-fpupdate-col-property", context: "Footprint update table Property column"), 90.0),
            column("current", tr!("dialog-fpupdate-col-current", context: "Footprint update table column: value on the board now"), 150.0),
            column("new", tr!("dialog-fpupdate-col-new", context: "Footprint update table column: value after the update"), 150.0),
        ];
        let rows = self
            .rows
            .iter()
            .enumerate()
            .map(|(i, cells)| TableRow {
                id: i as RowId,
                cells: cells.iter().map(|c| CellValue::Text(c.clone())).collect(),
                editable_cells: None,
            })
            .collect();
        self.selected_rows.clear();
        self.model = TableModel {
            version: self.model.version + 1,
            columns,
            rows,
            empty_message: tr!("dialog-fpupdate-empty", context: "Empty footprint update preview table message"),
        };
    }

    fn refresh_preview(&mut self, ctx: &egui::Context, state: &ShellState) {
        let selection = if self.scope == ScopeKind::Selection { state.editor.selection.items().to_vec() } else { Vec::new() };
        let now = (state.snapshot.as_ref().map(|s| s.rev), selection);
        if self.dirty || self.shown != now {
            self.dirty = false;
            self.shown = now;
            if self.complete() {
                let params = self.build_params(true).with("limit", Value::Int(PREVIEW_LIMIT));
                self.pending = Some(state.handle.invoke("footprint.update", params));
            } else {
                self.pending = None;
                self.clear_preview();
                self.rebuild_model();
            }
        }
        match self.pending.as_ref().map(Receiver::try_recv) {
            Some(Ok(reply)) => {
                self.pending = None;
                self.take_reply(&reply);
            }
            Some(Err(TryRecvError::Disconnected)) => self.pending = None,
            Some(Err(TryRecvError::Empty)) => ctx.request_repaint_after(std::time::Duration::from_millis(50)),
            None => {}
        }
    }

    /// The two-column form (UIG-095): scope, pattern and what to keep or remove.
    fn form(&mut self, ui: &mut egui::Ui, control: f32) {
        let row = |ui: &mut egui::Ui, label: String, field: &mut dyn FnMut(&mut egui::Ui)| {
            form_row(ui, Vec2::new(LABEL_WIDTH, control), label, field);
        };
        let mut changed = false;
        row(ui, tr!("dialog-fpupdate-scope-label", context: "Footprint update scope label"), &mut |ui| {
            egui::ComboBox::from_id_salt("update_footprints_scope")
                .selected_text(self.scope.label())
                .show_ui(ui, |ui| {
                    for kind in ScopeKind::ALL {
                        changed |= ui.selectable_value(&mut self.scope, kind, kind.label()).changed();
                    }
                });
        });
        row(ui, tr!("dialog-fpupdate-match-label", context: "Footprint update pattern field label"), &mut |ui| {
            ui.add_enabled_ui(self.scope.needs_pattern(), |ui| {
                changed |= ui.text_edit_singleline(&mut self.pattern).changed();
            });
        });
        changed |= option_rows(ui, Vec2::new(LABEL_WIDTH, control), 1, &mut self.keep, &mut self.remove_missing);
        if changed {
            self.dirty = true;
            ui.ctx().request_repaint();
        }
    }

    pub fn draw(&mut self, ctx: &egui::Context, state: &mut ShellState) {
        if !self.open {
            return;
        }
        self.refresh_preview(ctx, state);

        let title = tr!("dialog-fpupdate-title", context: "Update Footprints from Library dialog title");
        let mut open = self.open;
        let mut close_clicked = false;
        let mut apply_clicked = false;

        let tokens = state.ui_tokens.clone();
        let bounds = state.dialog_bounds.unwrap_or_else(|| ctx.content_rect());
        let avail = (bounds.size() - Vec2::splat(40.0)).max(Vec2::splat(200.0));
        let default_size = Vec2::new(800.0_f32.min(avail.x), 620.0_f32.min(avail.y));

        egui::Window::new(title)
            .id(egui::Id::unique("dialog_update_footprints"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .constrain_to(bounds)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_size(default_size)
            .min_size(Vec2::new(520.0_f32.min(avail.x), 440.0_f32.min(avail.y)))
            .max_size(avail)
            .show(ctx, |ui| {
                self.form(ui, tokens.control);
                ui.add_space(tokens.space_s);
                if !self.notes.is_empty() {
                    egui::ScrollArea::vertical().id_salt("update_footprints_notes").max_height(60.0).show(ui, |ui| {
                        for note in &self.notes {
                            ui.label(note);
                        }
                    });
                }
                let table_height = (ui.available_height() - 48.0).max(120.0);
                let out = ui
                    .allocate_ui_with_layout(Vec2::new(ui.available_width(), table_height), Layout::top_down(Align::Min), |ui| {
                        ItemTable::show(ui, &tokens, &self.model, &mut self.table_state, &self.selected_rows)
                    })
                    .inner;
                if let Some(selected) = out.selection_change {
                    self.selected_rows = selected;
                }
                ui.add_space(tokens.space_s);
                ui.horizontal(|ui| {
                    if self.pending.is_some() {
                        ui.spinner();
                        ui.label(tr!("dialog-fpupdate-computing", context: "Footprint update preview computing status"));
                    } else {
                        ui.label(tr!("dialog-fpupdate-count", count = self.to_change as i64));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let action = tr!("dialog-fpupdate-action", context: "Update Footprints confirming button");
                        let ready = self.pending.is_none() && !self.rows.is_empty();
                        apply_clicked = ui.add_enabled(ready, egui::Button::new(action)).clicked();
                        close_clicked = ui.button(tr!("dialog-fpupdate-close", context: "Footprint update dialog close button")).clicked();
                    });
                });
            });

        if apply_clicked {
            let rev = self.shown.0;
            // A change since the preview, or a choice made this frame, asks for a new preview.
            if !self.dirty && rev == state.snapshot.as_ref().map(|s| s.rev) {
                let mut params = self.build_params(false);
                if let Some(rev) = rev {
                    params = params.with("expected_rev", Value::Int(rev as i64));
                }
                state.send_command("footprint.update", params);
                self.close();
            }
        } else if !open || close_clicked {
            self.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_params_sends_the_pattern_only_with_a_pattern_scope() {
        let mut dialog = UpdateFootprintsDialog::new();
        dialog.scope = ScopeKind::Reference;
        dialog.pattern = " R* ".into();
        let p = dialog.build_params(true);
        assert_eq!((p.str("scope"), p.str("match"), p.bool("preview")), (Some("reference"), Some("R*"), Some(true)));
        dialog.scope = ScopeKind::All;
        dialog.keep.models = true;
        let p = dialog.build_params(false);
        assert_eq!((p.str("scope"), p.str("match"), p.bool("preview")), (Some("all"), Some(""), Some(false)));
        assert_eq!(p.bool("keep_models"), Some(true));
        dialog.scope = ScopeKind::Value;
        dialog.pattern.clear();
        assert!(!dialog.complete());
    }

    #[test]
    fn preview_reply_is_split_into_rows_and_notes() {
        let mut dialog = UpdateFootprintsDialog::new();
        let text = "footprint update preview: 1 to change, 0 up to date, 1 skipped\n\
            reference\tlibrary item\titem\tproperty\tnow\tafter\n\
            R1\tLib:R\tpad 1\tsize\t1 x 1 mm\t2 x 1 mm\n\
            R1\tLib:R\tpad 3\titem\tsmd rect\t\n\
            skipped R2: locked";
        dialog.take_reply(&Reply::text(text));
        assert_eq!(dialog.rows.len(), 2);
        assert_eq!(dialog.to_change, 1);
        assert_eq!(dialog.notes, ["skipped R2: locked"]);
        dialog.take_reply(&Reply::error("no board open"));
        assert!(dialog.rows.is_empty());
        assert_eq!(dialog.to_change, 0);
        assert_eq!(dialog.notes, ["no board open"]);
    }

    #[test]
    fn truncated_preview_counts_every_footprint_to_change() {
        let mut dialog = UpdateFootprintsDialog::new();
        // Two REF** holes share a reference and library item; the other footprints are past the limit.
        let text = format!(
            "{PREVIEW_SUMMARY}1497 to change, 3 up to date, 0 skipped\n\
            reference\tlibrary item\titem\tproperty\tnow\tafter\n\
            REF**\tLib:Hole\tpad 1\tsize\t1 x 1 mm\t2 x 1 mm\n\
            REF**\tLib:Hole\tpad 1\tsize\t1 x 1 mm\t2 x 1 mm\n\
            60000{PREVIEW_TRUNCATED}"
        );
        dialog.take_reply(&Reply::text(text));
        assert_eq!((dialog.to_change, dialog.rows.len()), (1497, 2));
        assert_eq!(dialog.notes.len(), 1, "{:?}", dialog.notes);
        assert!(dialog.notes[0].contains("60000") && !dialog.notes[0].contains("limit"), "{:?}", dialog.notes);
    }
}
