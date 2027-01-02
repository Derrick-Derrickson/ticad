//! Update Matching Footprints dialog (T3.183, REQ_UI_161, UIG-090, UIG-092): filter fields above
//! the options of the update dialog, and the count and list of the matching components. The fields
//! make a query; the preview and the change are both the `footprint.update_matching` command.

use std::collections::HashSet;
use std::sync::mpsc::{Receiver, TryRecvError};

use egui::accesskit::Role;
use egui::{Align, Layout, Vec2};
use ticad_edit::commands::lib_update::{MATCH_HEADER, MATCH_SUMMARY, MATCH_TRUNCATED, PREVIEW_SUMMARY, PREVIEW_TRUNCATED};
use ticad_engine::command::{Params, Value};
use ticad_engine::Reply;
use ticad_lib::update::Keep;

use super::update_footprints::{form_row, option_params, option_rows};
use crate::a11y;
use crate::app::ShellState;
use crate::tr;
use crate::widgets::item_table::{
    CellValue, ColumnKind, ItemTable, ItemTableState, RowId, TableColumn, TableModel, TableRow,
};

/// The most components the dialog lists.
const PREVIEW_LIMIT: i64 = 2000;
const LABEL_WIDTH: f32 = 120.0;
/// The height the list, the notes and the buttons keep when the form has to scroll.
const LIST_HEIGHT: f32 = 200.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Side {
    #[default]
    Both,
    Front,
    Back,
}

impl Side {
    const ALL: [Side; 3] = [Self::Both, Self::Front, Self::Back];

    fn layer(self) -> Option<&'static str> {
        match self {
            Self::Both => None,
            Self::Front => Some("F.Cu"),
            Self::Back => Some("B.Cu"),
        }
    }

    fn label(self) -> String {
        match self {
            Self::Both => tr!("dialog-fpglobal-side-both", context: "Footprint filter side: front and back"),
            Self::Front => tr!("dialog-fpglobal-side-front", context: "Footprint filter side: front"),
            Self::Back => tr!("dialog-fpglobal-side-back", context: "Footprint filter side: back"),
        }
    }
}

/// What the preview shown was computed from.
type Shown = (Option<u64>, Vec<String>);

/// The dialog's filter and options, the list it shows and the request that is out for the next one.
#[derive(Debug)]
pub struct GlobalFootprintsDialog {
    open: bool,
    reference: String,
    value: String,
    library_id: String,
    name: String,
    side: Side,
    selected: bool,
    change_to: String,
    keep: Keep,
    remove_missing: bool,
    dirty: bool,
    shown: Shown,
    pending: Option<Receiver<Reply>>,
    rows: Vec<[String; 4]>,
    /// The components the filter matches, also those the rows left out.
    matching: usize,
    to_change: usize,
    /// Skipped footprints, lost pads and errors, as the command words them.
    notes: Vec<String>,
    model: TableModel,
    table_state: ItemTableState,
    selected_rows: HashSet<RowId>,
}

impl Default for GlobalFootprintsDialog {
    fn default() -> Self {
        Self {
            open: false,
            reference: String::new(),
            value: String::new(),
            library_id: String::new(),
            name: String::new(),
            side: Side::Both,
            selected: false,
            change_to: String::new(),
            keep: Keep::default(),
            remove_missing: false,
            dirty: true,
            shown: (None, Vec::new()),
            pending: None,
            rows: Vec::new(),
            matching: 0,
            to_change: 0,
            notes: Vec::new(),
            model: TableModel::default(),
            table_state: ItemTableState::new(egui::Id::unique("global_footprints_table")),
            selected_rows: HashSet::new(),
        }
    }
}

/// A pattern as a query string. The language has no escapes, so a quote that cannot be written
/// matches as any one character.
fn literal(pattern: &str) -> String {
    if pattern.contains('\'') && !pattern.contains('"') {
        format!("\"{pattern}\"")
    } else {
        format!("'{}'", pattern.replace('\'', "?"))
    }
}

impl GlobalFootprintsDialog {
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

    /// The query the filter fields make; empty when none is set.
    fn filter(&self) -> String {
        let fields = [
            ("Reference", &self.reference),
            ("Value", &self.value),
            ("Library_Id", &self.library_id),
        ];
        let mut terms: Vec<String> = fields
            .iter()
            .filter(|(_, pattern)| !pattern.trim().is_empty())
            .map(|(property, pattern)| format!("{property} == {}", literal(pattern.trim())))
            .collect();
        let name = self.name.trim();
        if !name.is_empty() {
            // The name follows the library's colon; an identifier without one is all name.
            let (qualified, bare) = (literal(&format!("*:{name}")), literal(name));
            terms.push(format!("(Library_Id == {qualified} || Library_Id == {bare} && Library_Id != '*:*')"));
        }
        terms.extend(self.side.layer().map(|layer| format!("Layer == '{layer}'")));
        terms.join(" && ")
    }

    fn build_params(&self, preview: bool) -> Params {
        let params = Params::new()
            .text("filter", &self.filter())
            .text("change_to", self.change_to.trim())
            .with("selected", Value::Bool(self.selected));
        option_params(params, preview, &self.keep, self.remove_missing)
    }

    /// Take the counts, rows and notes from a preview reply.
    fn take_reply(&mut self, reply: &Reply) {
        self.rows.clear();
        self.notes.clear();
        (self.matching, self.to_change) = (0, 0);
        if reply.is_error {
            self.notes.push(reply.text.clone());
        } else {
            let mut lines = reply.text.lines();
            self.matching = lines.next().and_then(|l| l.strip_prefix(MATCH_SUMMARY)?.parse().ok()).unwrap_or(0);
            // The list of components, then the differences the update dialog would show.
            let mut differences = false;
            for line in lines.filter(|l| *l != MATCH_HEADER) {
                if let Some(summary) = line.strip_prefix(PREVIEW_SUMMARY) {
                    differences = true;
                    self.to_change = summary.split_once(" to change").and_then(|(n, _)| n.parse().ok()).unwrap_or(0);
                    continue;
                }
                let cells: Vec<&str> = line.split('\t').collect();
                if differences && (cells.len() == 6 || line.ends_with(PREVIEW_TRUNCATED)) {
                    continue;
                }
                match <[&str; 4]>::try_from(cells) {
                    Ok(cells) if !differences => self.rows.push(cells.map(str::to_owned)),
                    _ => self.notes.push(match line.strip_suffix(MATCH_TRUNCATED).and_then(|n| n.parse::<i64>().ok()) {
                        Some(count) => tr!("dialog-fpglobal-truncated", count = count),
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
            column("reference", tr!("dialog-fpupdate-col-reference", context: "Footprint update table Reference column"), 100.0),
            column("value", tr!("dialog-fpglobal-col-value", context: "Matching components table Value column"), 140.0),
            column("library", tr!("dialog-fpupdate-col-library", context: "Footprint update table Library Item column"), 320.0),
            column("side", tr!("dialog-fpglobal-col-side", context: "Matching components table Side column"), 80.0),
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
            empty_message: tr!("dialog-fpglobal-empty", context: "Empty matching components table message"),
        };
    }

    /// Ask for a new list when the choices, the board or the selection changed. One request is out
    /// at a time, so typing does not queue a preview for every key.
    fn refresh_preview(&mut self, ctx: &egui::Context, state: &ShellState) {
        match self.pending.as_ref().map(Receiver::try_recv) {
            Some(Ok(reply)) => {
                self.pending = None;
                self.take_reply(&reply);
            }
            Some(Err(TryRecvError::Disconnected)) => self.pending = None,
            Some(Err(TryRecvError::Empty)) | None => {}
        }
        let selection = if self.selected { state.editor.selection.items().to_vec() } else { Vec::new() };
        let now = (state.snapshot.as_ref().map(|s| s.rev), selection);
        if self.pending.is_none() && (self.dirty || self.shown != now) {
            self.dirty = false;
            self.shown = now;
            let params = self.build_params(true).with("limit", Value::Int(PREVIEW_LIMIT));
            self.pending = Some(state.handle.invoke("footprint.update_matching", params));
        }
        if self.pending.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }

    /// The two-column form: the filter, then what to change to, keep and remove.
    fn form(&mut self, ui: &mut egui::Ui, control: f32) {
        let size = Vec2::new(LABEL_WIDTH, control);
        let mut changed = false;
        let texts = [
            (tr!("dialog-fpglobal-reference-label", context: "Footprint filter field label"), &mut self.reference),
            (tr!("dialog-fpglobal-value-label", context: "Footprint filter field label"), &mut self.value),
            (tr!("dialog-fpglobal-library-label", context: "Footprint filter field label"), &mut self.library_id),
            (tr!("dialog-fpglobal-name-label", context: "Footprint filter field label"), &mut self.name),
        ];
        // Two columns of fields, so that the list below keeps its place.
        ui.columns(2, |columns| {
            for (i, (label, text)) in texts.into_iter().enumerate() {
                form_row(&mut columns[i % 2], size, label.clone(), &mut |ui| {
                    let field = ui.add(egui::TextEdit::singleline(&mut *text).desired_width(f32::INFINITY));
                    a11y::label_response(&field, Role::TextInput, label.clone());
                    changed |= field.changed();
                });
            }
            form_row(&mut columns[0], size, tr!("dialog-fpglobal-side-label", context: "Footprint filter side label"), &mut |ui| {
                egui::ComboBox::from_id_salt("global_footprints_side")
                    .selected_text(self.side.label())
                    .show_ui(ui, |ui| {
                        for side in Side::ALL {
                            changed |= ui.selectable_value(&mut self.side, side, side.label()).changed();
                        }
                    });
            });
            form_row(&mut columns[1], size, tr!("dialog-fpglobal-selected-label", context: "Footprint filter selection label"), &mut |ui| {
                let text = tr!("dialog-fpglobal-selected", context: "Footprint filter option");
                changed |= ui.checkbox(&mut self.selected, text).changed();
            });
        });
        ui.separator();
        let label = tr!("dialog-fpglobal-change-label", context: "Field for the footprint to change to");
        form_row(ui, size, label.clone(), &mut |ui| {
            let hint = tr!("dialog-fpglobal-change-hint", context: "Placeholder of the field for the footprint to change to");
            let field = ui.add(egui::TextEdit::singleline(&mut self.change_to).hint_text(hint));
            a11y::label_response(&field, Role::TextInput, label.clone());
            changed |= field.changed();
        });
        changed |= option_rows(ui, size, 2, &mut self.keep, &mut self.remove_missing);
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

        let title = tr!("dialog-fpglobal-title", context: "Update Matching Footprints dialog title");
        let mut open = self.open;
        let mut close_clicked = false;
        let mut apply_clicked = false;

        let tokens = state.ui_tokens.clone();
        let bounds = state.dialog_bounds.unwrap_or_else(|| ctx.content_rect());
        let avail = (bounds.size() - Vec2::splat(40.0)).max(Vec2::splat(200.0));
        let default_size = Vec2::new(720.0_f32.min(avail.x), 720.0_f32.min(avail.y));

        egui::Window::new(title)
            .id(egui::Id::unique("dialog_global_footprints"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .constrain_to(bounds)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_size(default_size)
            .min_size(Vec2::new(520.0_f32.min(avail.x), 440.0_f32.min(avail.y)))
            .max_size(avail)
            .show(ctx, |ui| {
                let form_height = (ui.available_height() - LIST_HEIGHT).max(120.0);
                egui::ScrollArea::vertical().id_salt("global_footprints_form").max_height(form_height).show(ui, |ui| {
                    self.form(ui, tokens.control);
                });
                ui.add_space(tokens.space_s);
                if !self.notes.is_empty() {
                    egui::ScrollArea::vertical().id_salt("global_footprints_notes").max_height(60.0).show(ui, |ui| {
                        for note in &self.notes {
                            ui.label(note);
                        }
                    });
                }
                ui.label(tr!("dialog-fpglobal-matching", count = self.matching as i64));
                let table_height = (ui.available_height() - 48.0).max(80.0);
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
                    let changing = !self.change_to.trim().is_empty();
                    if self.pending.is_some() {
                        ui.spinner();
                        ui.label(tr!("dialog-fpupdate-computing", context: "Footprint update preview computing status"));
                    } else if changing {
                        ui.label(tr!("dialog-fpglobal-to-change", count = self.to_change as i64));
                    } else {
                        ui.label(tr!("dialog-fpupdate-count", count = self.to_change as i64));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let action = if changing {
                            tr!("dialog-fpglobal-action-change", context: "Change Footprints confirming button")
                        } else {
                            tr!("dialog-fpupdate-action", context: "Update Footprints confirming button")
                        };
                        let ready = !self.dirty && self.pending.is_none() && self.to_change > 0;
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
                state.send_command("footprint.update_matching", params);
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
    use ticad_edit::query::Query;

    #[test]
    fn filter_fields_make_a_query() {
        let mut dialog = GlobalFootprintsDialog::default();
        assert_eq!(dialog.filter(), "");
        dialog.reference = " R* ".into();
        dialog.value = "5' cable".into();
        dialog.library_id = "Lib:*".into();
        dialog.name = "R_0603*".into();
        dialog.side = Side::Back;
        let filter = dialog.filter();
        assert_eq!(filter, "Reference == 'R*' && Value == \"5' cable\" && Library_Id == 'Lib:*' && (Library_Id == '*:R_0603*' || Library_Id == 'R_0603*' && Library_Id != '*:*') && Layer == 'B.Cu'");
        assert!(Query::parse(&filter).is_ok());
        // Both kinds of quote cannot be written.
        assert_eq!(literal("5' \"x\""), "'5? \"x\"'");
    }

    #[test]
    fn preview_reply_is_split_into_components_and_notes() {
        let mut dialog = GlobalFootprintsDialog::default();
        let text = format!(
            "{MATCH_SUMMARY}5\n{MATCH_HEADER}\nR1\t4k7\tLib:R\tF.Cu\nR2\t\tLib:R\tB.Cu\n3{MATCH_TRUNCATED}\n\
            {PREVIEW_SUMMARY}4 to change, 0 up to date, 1 skipped\n\
            reference\tlibrary item\titem\tproperty\tnow\tafter\n\
            R1\tLib:R\tpad 1\tsize\t1 x 1 mm\t2 x 1 mm\n\
            7{PREVIEW_TRUNCATED}\nskipped R5: locked"
        );
        dialog.take_reply(&Reply::text(text));
        assert_eq!((dialog.matching, dialog.to_change, dialog.rows.len()), (5, 4, 2));
        assert_eq!(dialog.notes.len(), 2, "{:?}", dialog.notes);
        assert!(dialog.notes[0].contains('3') && !dialog.notes[0].contains("limit"), "{:?}", dialog.notes);
        assert_eq!(dialog.notes[1], "skipped R5: locked");

        // A footprint to change to that cannot be had still lists the matches.
        let text = format!("{MATCH_SUMMARY}1\n{MATCH_HEADER}\nR1\t4k7\tLib:R\tF.Cu\n`Lib:X`: library item not found");
        dialog.take_reply(&Reply::text(text));
        assert_eq!((dialog.matching, dialog.to_change, dialog.rows.len()), (1, 0, 1));
        assert_eq!(dialog.notes, ["`Lib:X`: library item not found"]);
        dialog.take_reply(&Reply::error("no board open"));
        assert_eq!((dialog.matching, dialog.rows.len()), (0, 0));
        assert_eq!(dialog.notes, ["no board open"]);
    }
}
