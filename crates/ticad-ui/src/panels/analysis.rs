//! Dockable Analysis panel (T3.114, ARCH_SIG_003, ARCH_UI_010, REQ_RUL_189, REQ_RUL_190,
//! REQ_RUL_199, UIG-089, UIG-100 to UIG-103, UIG-110): choose an analysis, set its parameters from
//! its schema, run it as a job (`analysis.run`) and read the result table. Selecting rows selects
//! and frames their items; `view.analysis_overlay` colours them on the board.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::mpsc::{self, Receiver};

use egui::RichText;
use ticad_core::Snapshot;
use ticad_edit::commands::analysis::{AnalysisHandle, StoredResult};
use ticad_edit::view::ViewportSize;
use ticad_edit::view_fit::{fit_margin_from_prefs, selection_bounds, DEFAULT_FIT_MARGIN};
use ticad_engine::command::{Params, Value};
use ticad_geom::ItemRef;
use ticad_model::{Board, Nm, Point, Rect};
use ticad_signal::analysis::{AnalysisResult, Cell, Param, ParamValue, Schema, JOB_KEY};

use crate::app::{Shell, ShellState};
use crate::icons::IconSize;
use crate::overlays::analysis::{analysis_title, format_value};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tokens::Tokens;
use crate::tr;
use crate::widgets::fields::capitalise_first;
use crate::widgets::{
    CellValue, ColumnKind, ItemTable, ItemTableState, RowId, TableColumn, TableModel, TableRow,
};

/// Stable panel identifier used in saved layouts and `panel.show analysis` (UIG-021).
pub const PANEL_ID: &str = "analysis";

/// Tables with more rows than this are built off the UI thread (UIG-107).
const SYNC_ROWS: usize = 500;
/// Smallest width and height the view frames around the items of a row.
const MIN_FRAME_NM: Nm = 5_000_000;

/// What the shown table model was built from.
#[derive(Clone, PartialEq)]
struct ModelKey {
    analysis: String,
    serial: Option<u64>,
    locale: String,
}

/// The dockable Analysis panel.
#[derive(Default)]
pub struct AnalysisPanel {
    chosen: Option<String>,
    /// Parameter values as typed, per analysis and parameter name.
    drafts: BTreeMap<(String, &'static str), String>,
    /// Sort, filter and column widths, per analysis (UIG-101).
    tables: BTreeMap<String, ItemTableState>,
    selection: HashSet<RowId>,
    key: Option<ModelKey>,
    /// The result the model shows.
    shown: Option<StoredResult>,
    model: TableModel,
    version: u64,
    building: Option<Receiver<(TableModel, StoredResult)>>,
}

impl AnalysisPanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register the panel on `shell`, hidden until `panel.show analysis` or View > Panels.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), DefaultPlacement::hidden(DockEdge::Bottom));
    }

    /// Show the table of the latest result of `analysis`, building a large one on a thread.
    fn refresh(&mut self, ctx: &egui::Context, handle: &AnalysisHandle, analysis: &str) {
        let stored = handle.stored(analysis);
        let key = ModelKey {
            analysis: analysis.to_owned(),
            serial: stored.as_ref().map(|s| s.serial),
            locale: crate::i18n::locale(),
        };
        if self.key.as_ref() != Some(&key) {
            if self.key.as_ref().is_none_or(|k| k.analysis != key.analysis || k.serial != key.serial) {
                // Row numbers of the old table mean nothing in the new one.
                self.selection.clear();
                self.shown = None;
                self.version += 1;
                self.model = empty_model(self.version, stored.is_some());
            }
            self.key = Some(key);
            self.building = None;
            if let Some(stored) = stored {
                self.version += 1;
                let version = self.version;
                if stored.result.rows.len() <= SYNC_ROWS {
                    self.model = build_model(&stored.result, version);
                    self.shown = Some(stored);
                } else {
                    let (tx, rx) = mpsc::channel();
                    let ctx = ctx.clone();
                    std::thread::spawn(move || {
                        // The panel may have moved on; then nobody receives.
                        let _ = tx.send((build_model(&stored.result, version), stored));
                        ctx.request_repaint();
                    });
                    self.building = Some(rx);
                }
            }
        }
        if let Some(rx) = &self.building {
            if let Ok((model, stored)) = rx.try_recv() {
                self.model = model;
                self.shown = Some(stored);
                self.building = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            }
        }
    }

    /// The analysis chooser, its parameters, Run, the overlay switch and the running job.
    fn controls(
        &mut self,
        ui: &mut egui::Ui,
        tokens: &Tokens,
        state: &mut ShellState,
        handle: &AnalysisHandle,
        analysis: &str,
    ) {
        let schema = handle.params(analysis).unwrap_or_default();
        let job = state.jobs().list().into_iter().find(|j| j.key == JOB_KEY);
        let running = job.is_some() || state.is_command_pending("analysis.run");
        let mut run = false;
        ui.horizontal_wrapped(|ui| {
            let label = tr!("analysis-choose", context: "Label of the analysis chooser in the Analysis panel");
            ui.label(RichText::new(&label).font(tokens.text_body.clone()));
            let combo = egui::ComboBox::from_id_salt("analysis_panel_choose")
                .selected_text(analysis_title(analysis))
                .show_ui(ui, |ui| {
                    for id in handle.ids() {
                        if ui.selectable_label(id == analysis, analysis_title(id)).clicked() {
                            self.chosen = Some(id.to_owned());
                        }
                    }
                });
            crate::a11y::label_response(&combo.response, egui::accesskit::Role::ComboBox, label);

            let invalid = self.parameters(ui, tokens, analysis, &schema);

            let run_label = tr!("analysis-run", context: "Button that runs the chosen analysis");
            let enabled = !running && invalid.is_none() && state.snapshot.is_some();
            run = ui.add_enabled(enabled, egui::Button::new(run_label)).clicked();

            let mut shown = handle.overlay().as_deref() == Some(analysis);
            let overlay_label = tr!("analysis-show-overlay", context: "Check box that colours the board by the result");
            if ui.checkbox(&mut shown, overlay_label).changed() {
                self.chosen = Some(analysis.to_owned());
                show_overlay(state, if shown { analysis } else { "off" });
            }

            if let Some(name) = invalid {
                let message = tr!(
                    "analysis-param-spaces",
                    context: "Error beside an analysis parameter that holds spaces",
                    name = name
                );
                message_label(ui, tokens, message, tokens.fg_negative);
            }
        });

        if running {
            ui.horizontal(|ui| {
                let label = tr!("analysis-progress", context: "Text of the progress bar of a running analysis");
                let fraction = job
                    .as_ref()
                    .and_then(|j| j.progress)
                    .map_or(0.0, |(done, total)| done as f32 / total.max(1) as f32);
                ui.add(egui::ProgressBar::new(fraction).desired_width(160.0).text(label));
                let cancel = tr!("analysis-cancel", context: "Button that cancels the running analysis");
                if ui.add_enabled(job.is_some(), egui::Button::new(cancel)).clicked() {
                    state.jobs().cancel(JOB_KEY);
                }
            });
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }

        if run {
            self.chosen = Some(analysis.to_owned());
            let words = self.argument_words(analysis, &schema);
            let mut params = Params::new().with("id", Value::Text(analysis.to_owned()));
            if !words.is_empty() {
                params = params.with("params", Value::Text(words));
            }
            show_overlay(state, analysis);
            state.send_command("analysis.run", params);
        }
    }

    /// The parameter fields. Returns the name of a parameter whose text cannot be passed on.
    fn parameters(
        &mut self,
        ui: &mut egui::Ui,
        tokens: &Tokens,
        analysis: &str,
        schema: &Schema,
    ) -> Option<String> {
        let mut invalid = None;
        for param in schema {
            let (name, help) = param_text(analysis, param);
            let draft = self
                .drafts
                .entry((analysis.to_owned(), param.name))
                .or_insert_with(|| default_text(&param.default));
            if matches!(param.default, ParamValue::Bool(_)) {
                let mut on = draft == "true";
                if ui.checkbox(&mut on, name).on_hover_text(help).changed() {
                    *draft = on.to_string();
                }
                continue;
            }
            // A length's text carries its own unit.
            let label = if param.unit.is_empty() || matches!(param.default, ParamValue::Length(_)) {
                name.clone()
            } else {
                tr!(
                    "analysis-param-label",
                    context: "Label of an analysis parameter and its unit",
                    name = name.clone(),
                    unit = param.unit
                )
            };
            ui.label(RichText::new(&label).font(tokens.text_body.clone()));
            let field = ui
                .add(egui::TextEdit::singleline(draft).desired_width(64.0))
                .on_hover_text(help);
            crate::a11y::label_response(&field, egui::accesskit::Role::TextInput, label);
            if matches!(param.default, ParamValue::Text(_)) && draft.trim().contains(char::is_whitespace) {
                invalid = Some(name);
            }
        }
        invalid
    }

    /// The `name=value` words of the parameters that differ from their defaults.
    fn argument_words(&self, analysis: &str, schema: &Schema) -> String {
        let words = schema.iter().filter_map(|p| {
            let draft = self.drafts.get(&(analysis.to_owned(), p.name))?;
            // Spaces carry nothing in a number or a length expression.
            let value: String = draft.split_whitespace().collect();
            (!value.is_empty() && *draft != default_text(&p.default)).then(|| format!("{}={value}", p.name))
        });
        words.collect::<Vec<_>>().join(" ")
    }

    /// Select the items of the selected rows and frame them.
    fn apply_selection(&mut self, state: &mut ShellState, snapshot: &Snapshot, next: HashSet<RowId>) {
        self.selection = next;
        let Some(stored) = &self.shown else { return };
        let mut rows: Vec<RowId> = self.selection.iter().copied().collect();
        rows.sort_unstable();
        let ids: BTreeSet<String> = rows
            .iter()
            .filter_map(|&r| stored.result.rows.get(r as usize))
            .flat_map(|r| r.items.iter())
            .filter_map(|&item| uuid_of(&stored.board, item))
            .collect();
        if state.editor.selection.replace(ids)
            && let Some(shared) = state.editor.shared_selection()
        {
            shared.replace(state.editor.selection.items().to_vec());
        }
        let Some(bounds) = selection_bounds(snapshot, &state.editor.selection) else {
            return;
        };
        let (w, h) = (bounds.width().max(MIN_FRAME_NM), bounds.height().max(MIN_FRAME_NM));
        let c = bounds.center();
        let frame = Rect::from_points(
            Point::new(c.x - w / 2, c.y - h / 2),
            Point::new(c.x + w / 2, c.y + h / 2),
        );
        let viewport = state
            .view_handle
            .as_ref()
            .map(|h| h.context().0)
            .filter(|v| v.width > 0.0 && v.height > 0.0)
            .unwrap_or_else(|| ViewportSize::new(1280.0, 800.0));
        let margin = state.prefs_handle.as_ref().map_or(DEFAULT_FIT_MARGIN, fit_margin_from_prefs);
        state.editor.view = state.editor.view.fit_rect(frame, viewport, margin);
        if let Some(handle) = &state.view_handle {
            state.last_view_rev = handle.set_state(state.editor.view.clone());
        }
    }
}

impl Panel for AnalysisPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!("panel-analysis-title", context: "Title of the Analysis panel")
    }

    fn min_bottom_dock_height(&self) -> Option<f32> {
        // The parameters, the filter, the header and a few rows.
        Some(220.0)
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();
        let handle = state.analysis();
        let ids = handle.as_ref().map_or_else(Vec::new, AnalysisHandle::ids);
        let analysis = self
            .chosen
            .clone()
            .filter(|c| ids.contains(&c.as_str()))
            .or_else(|| {
                let shown = handle.as_ref().and_then(AnalysisHandle::overlay);
                shown.or_else(|| ids.first().map(|&id| id.to_owned()))
            });
        let (Some(handle), Some(analysis)) = (handle, analysis) else {
            let none = tr!("analysis-none", context: "Placeholder of the Analysis panel without analyses");
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(none).font(tokens.text_body.clone()).color(tokens.fg_inactive));
            });
            return;
        };

        self.controls(ui, &tokens, state, &handle, &analysis);
        // The chooser may have changed it just now.
        let analysis = self.chosen.clone().unwrap_or(analysis);
        self.refresh(ui.ctx(), &handle, &analysis);

        let stale = self
            .shown
            .as_ref()
            .zip(state.snapshot.as_ref())
            .is_some_and(|(s, snap)| s.result.revision != snap.rev);
        if stale {
            ui.horizontal(|ui| {
                if let Some(icon) = state.icons.image(ui, "status-warning", IconSize::Menu, tokens.fg_neutral) {
                    ui.add(icon);
                }
                let message = tr!("analysis-stale", context: "Mark on an analysis result older than the board");
                message_label(ui, &tokens, message, tokens.fg_neutral);
            });
        }

        let table = self.tables.entry(analysis).or_insert_with_key(|id| {
            let mut table = ItemTableState::new(egui::Id::unique(("analysis_panel_table", id)));
            table.snap_to_whole_rows = true;
            table
        });
        let output = ItemTable::show(ui, &tokens, &self.model, table, &self.selection);
        if let Some(tsv) = output.copied_tsv {
            ui.ctx().copy_text(tsv);
        }
        let next = output.selection_change.or_else(|| output.activated_row.map(|r| HashSet::from([r])));
        if let (Some(next), Some(snapshot)) = (next, state.snapshot.clone()) {
            self.apply_selection(state, &snapshot, next);
        }
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

/// A message label that is named in the accessibility tree (UIG-131).
fn message_label(ui: &mut egui::Ui, tokens: &Tokens, text: String, colour: egui::Color32) {
    let label = ui.label(RichText::new(&text).font(tokens.text_body.clone()).color(colour));
    crate::a11y::label_response(&label, egui::accesskit::Role::Label, text);
}

fn show_overlay(state: &mut ShellState, id: &str) {
    state.send_command("view.analysis_overlay", Params::new().with("id", Value::Text(id.to_owned())));
}

/// The name and tooltip of a parameter: a shipped analysis' in the locale, any other's as declared.
fn param_text(analysis: &str, param: &Param) -> (String, String) {
    match (analysis, param.name) {
        ("decoupling", "components") => (
            tr!("analysis-decoupling-components", context: "Decoupling analysis parameter: parts analysed"),
            tr!("analysis-decoupling-components-help", context: "Tooltip of the decoupling parts analysed"),
        ),
        ("decoupling", "capacitor_prefix") => (
            tr!("analysis-decoupling-prefix", context: "Decoupling analysis parameter: capacitor references"),
            tr!("analysis-decoupling-prefix-help", context: "Tooltip of the decoupling capacitor references"),
        ),
        ("decoupling", "capacitor_class") => (
            tr!("analysis-decoupling-class", context: "Decoupling analysis parameter: capacitor classes"),
            tr!("analysis-decoupling-class-help", context: "Tooltip of the decoupling capacitor classes"),
        ),
        ("decoupling", "ground_nets") => (
            tr!("analysis-decoupling-grounds", context: "Decoupling analysis parameter: ground nets"),
            tr!("analysis-decoupling-grounds-help", context: "Tooltip of the decoupling ground nets"),
        ),
        ("decoupling", "max_distance") => (
            tr!("analysis-decoupling-distance", context: "Decoupling analysis parameter: farthest capacitor"),
            tr!("analysis-decoupling-distance-help", context: "Tooltip of the decoupling farthest capacitor"),
        ),
        ("quality", "manhattan") => (
            tr!("analysis-quality-manhattan", context: "Route quality parameter: measure lengths with right angles"),
            tr!("analysis-quality-manhattan-help", context: "Tooltip of the route quality right-angle option"),
        ),
        _ => (analysis == "quality")
            .then(|| quality_limit_text(param.name))
            .flatten()
            .unwrap_or_else(|| (capitalise_first(&param.name.replace('_', " ")), param.doc.to_owned())),
    }
}

/// The name and tooltip of a route quality grade threshold, `measure_grade`.
fn quality_limit_text(name: &str) -> Option<(String, String)> {
    let (measure, letter) = name.rsplit_once('_')?;
    let grade = letter.to_ascii_uppercase();
    Some(match measure {
        "detour" => (
            tr!("analysis-quality-detour", context: "Route quality parameter: detour ratio threshold", grade = grade.clone()),
            tr!("analysis-quality-detour-help", context: "Tooltip of a detour ratio threshold", grade = grade),
        ),
        "via" => (
            tr!("analysis-quality-via", context: "Route quality parameter: excess via threshold", grade = grade.clone()),
            tr!("analysis-quality-via-help", context: "Tooltip of an excess via threshold", grade = grade),
        ),
        "segment" => (
            tr!("analysis-quality-segment", context: "Route quality parameter: segment ratio threshold", grade = grade.clone()),
            tr!("analysis-quality-segment-help", context: "Tooltip of a segment ratio threshold", grade = grade),
        ),
        "phase" => (
            tr!("analysis-quality-phase", context: "Route quality parameter: pair length mismatch threshold", grade = grade.clone()),
            tr!("analysis-quality-phase-help", context: "Tooltip of a pair length mismatch threshold", grade = grade),
        ),
        _ => return None,
    })
}

/// A parameter's default as its field shows it.
fn default_text(value: &ParamValue) -> String {
    match value {
        ParamValue::Text(v) => v.clone(),
        ParamValue::Int(v) => v.to_string(),
        ParamValue::Num(v) => v.to_string(),
        ParamValue::Bool(v) => v.to_string(),
        ParamValue::Length(v) => format!("{}mm", ticad_model::fmt_mm(*v)),
    }
}

/// The selection ID of `item`, an index into `board`.
fn uuid_of(board: &Board, item: ItemRef) -> Option<String> {
    let uuid = match item {
        ItemRef::Track(i) => &board.tracks.nth(i as usize)?.uuid,
        ItemRef::Via(i) => &board.vias.nth(i as usize)?.uuid,
        ItemRef::Pad { fp, pad } => &board.footprints.nth(fp as usize)?.pads.get(pad as usize)?.uuid,
        ItemRef::Footprint(i) => &board.footprints.nth(i as usize)?.uuid,
        _ => return None,
    };
    (!uuid.is_empty()).then(|| uuid.clone())
}

fn empty_model(version: u64, has_result: bool) -> TableModel {
    let empty_message = if has_result {
        String::new()
    } else {
        tr!("analysis-empty-not-run", context: "Placeholder of the Analysis table before a run")
    };
    TableModel { version, columns: Vec::new(), rows: Vec::new(), empty_message }
}

/// The result as a table: a column of numbers only is a number column (right-aligned, UIG-101).
fn build_model(result: &AnalysisResult, version: u64) -> TableModel {
    let numeric = |column: usize| {
        let mut cells = result.rows.iter().filter_map(|r| r.cells.get(column));
        !result.rows.is_empty() && cells.all(|c| matches!(c, Cell::Int(_) | Cell::Num(_) | Cell::Empty))
    };
    let columns: Vec<TableColumn> = result
        .columns
        .iter()
        .enumerate()
        .map(|(i, c)| TableColumn {
            id: c.name.clone(),
            title: capitalise_first(&c.name.replace('_', " ")),
            unit: c.unit.clone(),
            kind: if numeric(i) { ColumnKind::Number } else { ColumnKind::Text },
            editable: false,
            default_width: 110.0,
        })
        .collect();
    let rows = result
        .rows
        .iter()
        .enumerate()
        .map(|(id, r)| TableRow {
            id: id as RowId,
            cells: r
                .cells
                .iter()
                .map(|c| match c {
                    Cell::Empty => CellValue::Text(String::new()),
                    Cell::Text(v) => CellValue::Text(v.clone()),
                    Cell::Int(v) => CellValue::Number { value: *v as f64, display: v.to_string() },
                    Cell::Num(v) => CellValue::Number { value: *v, display: format_value(*v) },
                })
                .collect(),
            editable_cells: None,
        })
        .collect();
    let empty_message = tr!("analysis-empty-found-none", context: "Placeholder of the Analysis table after a run");
    TableModel { version, columns, rows, empty_message }
}
