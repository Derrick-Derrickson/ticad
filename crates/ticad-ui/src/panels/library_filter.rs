//! Library browser panel: the parts of the footprint libraries, narrowed by component parameter
//! filters as the user types (T4.033, REQ_LIB_102, UIG-098, UIG-101, UIG-103, UIG-107).
//!
//! Reading the libraries and filtering them run on a worker thread; the UI thread only submits the
//! filters and draws the latest table it was given.

use std::collections::{BTreeMap, HashSet};
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use egui::{ComboBox, RichText, TextEdit};
use ticad_lib::param_filter::{matching, scan, sources, Op, ParamFilter, PartRecord};
use ticad_lib::Resolver;

use crate::app::{Shell, ShellState};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tr;
use crate::widgets::{CellValue, ColumnKind, ItemTable, ItemTableState, RowId, TableColumn, TableModel, TableRow};

/// Stable panel identifier used in saved layouts and `panel.show library_browser` (UIG-021).
pub const PANEL_ID: &str = "library_browser";

const BATCH: usize = 256;

/// One filter row as typed.
#[derive(Clone)]
struct FilterRow {
    id: u64,
    name: String,
    op: Op,
    value: String,
}

/// What the table should show. A change of `board` or `reload` reads the libraries again.
#[derive(Clone, PartialEq)]
struct Query {
    board: Option<PathBuf>,
    reload: u64,
    filters: Vec<ParamFilter>,
    locale: String,
}

#[derive(Default)]
struct Listing {
    model: TableModel,
    /// Every parameter name of the parts read so far.
    names: Vec<String>,
    /// Entries and files that could not be read.
    problems: usize,
    loading: bool,
}

/// The parts read for one `(board, reload)`.
#[derive(Default)]
struct Catalogue {
    records: Vec<PartRecord>,
    /// Lower-case name to the name as first written.
    names: BTreeMap<String, String>,
    libraries: usize,
    problems: usize,
}

impl Catalogue {
    fn extend(&mut self, batch: Vec<PartRecord>) {
        for part in &batch {
            for (name, _) in &part.params {
                self.names.entry(name.to_lowercase()).or_insert_with(|| name.clone());
            }
        }
        self.records.extend(batch);
    }

    fn listing(&self, query: &Query, version: u64, loading: bool) -> Listing {
        // One column for each filtered parameter, beside the part and its value.
        let mut extra: Vec<&str> = Vec::new();
        for f in &query.filters {
            let name = f.name();
            let fixed = ["name", "library", "value"].iter().any(|n| name.eq_ignore_ascii_case(n));
            if !fixed && !extra.iter().any(|e| e.eq_ignore_ascii_case(name)) {
                extra.push(name);
            }
        }
        let column = |id: String, title: String, default_width: f32| TableColumn {
            id,
            title,
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width,
        };
        let mut columns = vec![
            column("part".into(), tr!("library-col-part", context: "Library browser column: library and part name"), 180.0),
            column("value".into(), tr!("library-col-value", context: "Library browser column: value"), 90.0),
        ];
        columns.extend(extra.iter().map(|n| column(format!("param:{}", n.to_lowercase()), (*n).to_owned(), 90.0)));
        let rows = matching(&self.records, &query.filters)
            .enumerate()
            .map(|(i, part)| {
                let mut cells = vec![CellValue::Text(part.id()), CellValue::Text(part.get("value").unwrap_or_default().to_owned())];
                cells.extend(extra.iter().map(|n| CellValue::Text(part.get(n).unwrap_or_default().to_owned())));
                TableRow { id: i as RowId, cells, editable_cells: None }
            })
            .collect();
        let empty_message = if loading {
            tr!("library-loading", context: "Library browser while the libraries are read")
        } else if self.libraries == 0 {
            tr!("library-empty-no-libraries", context: "Library browser placeholder: no library table entries")
        } else if self.records.is_empty() {
            tr!("library-empty-no-parts", context: "Library browser placeholder: libraries without footprints")
        } else {
            tr!("library-empty-no-match", context: "Library browser placeholder: the filters match nothing")
        };
        Listing {
            model: TableModel { version, columns, rows, empty_message },
            names: self.names.values().cloned().collect(),
            problems: self.problems,
            loading,
        }
    }
}

type Request = (u64, Query, egui::Context);

struct Worker {
    tx: Option<Sender<Request>>,
    rx: Receiver<(u64, Listing)>,
    thread: Option<JoinHandle<()>>,
}

fn run_worker(requests: Receiver<Request>, results: Sender<(u64, Listing)>) {
    let mut catalogue: Option<(Option<PathBuf>, u64, Catalogue)> = None;
    let mut version = 0;
    let mut next: Option<Request> = None;
    loop {
        let Some(mut request) = next.take().or_else(|| requests.recv().ok()) else { return };
        while let Ok(newer) = requests.try_recv() {
            request = newer;
        }
        let mut publish = |request: &Request, catalogue: &Catalogue, loading: bool| {
            version += 1;
            let _ = results.send((request.0, catalogue.listing(&request.1, version, loading)));
            request.2.request_repaint();
        };
        if let Some((board, reload, parts)) = &catalogue
            && *board == request.1.board
            && *reload == request.1.reload
        {
            publish(&request, parts, false);
            continue;
        }
        catalogue = None;
        let (resolver, table_problems) = Resolver::for_board(request.1.board.as_deref());
        let (libraries, unreadable) = sources(&resolver);
        let mut parts = Catalogue {
            libraries: libraries.len(),
            problems: table_problems.len() + unreadable.len(),
            ..Catalogue::default()
        };
        let mut publish_at = BATCH;
        let mut disconnected = false;
        let failed = scan(&libraries, BATCH, |batch| {
            parts.extend(batch);
            // A newer filter over the same libraries takes over without reading them again.
            loop {
                match requests.try_recv() {
                    Ok(newer) if newer.1.board == request.1.board && newer.1.reload == request.1.reload => {
                        request = newer;
                        publish(&request, &parts, true);
                    }
                    Ok(newer) => {
                        next = Some(newer);
                        return ControlFlow::Break(());
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        disconnected = true;
                        return ControlFlow::Break(());
                    }
                }
            }
            // Partial tables at doubling sizes keep the total work linear.
            if parts.records.len() >= publish_at {
                publish_at = parts.records.len() * 2;
                publish(&request, &parts, true);
            }
            ControlFlow::Continue(())
        });
        if disconnected {
            return;
        }
        if next.is_none() {
            parts.problems += failed.len();
            publish(&request, &parts, false);
            catalogue = Some((request.1.board.clone(), request.1.reload, parts));
        }
    }
}

impl Worker {
    fn new() -> Self {
        let (tx, requests) = mpsc::channel();
        let (results, rx) = mpsc::channel();
        let thread = std::thread::spawn(move || run_worker(requests, results));
        Self { tx: Some(tx), rx, thread: Some(thread) }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        drop(self.tx.take());
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

/// The library browser.
pub struct LibraryFilterPanel {
    rows: Vec<FilterRow>,
    next_row: u64,
    reload: u64,
    submitted: Option<Query>,
    generation: u64,
    listing: Option<Listing>,
    table_state: ItemTableState,
    selection: HashSet<RowId>,
    /// The generation of the query whose rows `selection` numbers.
    selection_generation: u64,
    worker: Worker,
}

impl Default for LibraryFilterPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl LibraryFilterPanel {
    pub fn new() -> Self {
        Self {
            rows: vec![FilterRow { id: 0, name: String::new(), op: Op::Eq, value: String::new() }],
            next_row: 1,
            reload: 0,
            submitted: None,
            generation: 0,
            listing: None,
            table_state: ItemTableState::new(egui::Id::unique("library_browser_table")),
            selection: HashSet::new(),
            selection_generation: 0,
            worker: Worker::new(),
        }
    }

    /// Default placement: hidden on the trailing dock edge (shown by `panel.show library_browser`).
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Trailing)
    }

    /// Register the library browser on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    /// The parts listed (`library:name`), once the libraries are read and the latest filters applied.
    pub fn listed_parts(&self) -> Option<Vec<String>> {
        let listing = self.listing.as_ref().filter(|l| !l.loading)?;
        Some(listing.model.rows.iter().map(|r| r.cells[0].display_str().to_owned()).collect())
    }

    /// Whether the worker thread still owes the listing of the latest filters.
    pub(crate) fn is_pending_fetch(&self) -> bool {
        self.submitted.is_some() && self.listing.as_ref().is_none_or(|l| l.loading)
    }

    /// The filter rows. Returns the complete filters, or None while a value is invalid, so the
    /// table keeps the last valid result.
    fn filter_rows(&mut self, ui: &mut egui::Ui, state: &ShellState) -> Option<Vec<ParamFilter>> {
        let tokens = &state.ui_tokens;
        let mut filters = Vec::new();
        let mut valid = true;
        let mut remove = None;
        let mut names: Vec<&str> = vec!["name"];
        if let Some(listing) = &self.listing {
            names.extend(listing.names.iter().map(String::as_str));
        }
        let removable = self.rows.len() > 1;
        for (index, row) in self.rows.iter_mut().enumerate() {
            let filter = (!row.name.is_empty() && !row.value.trim().is_empty()).then(|| ParamFilter::new(&row.name, row.op, &row.value));
            let invalid = matches!(filter, Some(Err(_)));
            ui.horizontal_wrapped(|ui| {
                let label = tr!("library-filter-parameter", context: "Name of the parameter choice of a filter row");
                let selected = if row.name.is_empty() {
                    tr!("library-filter-parameter-none", context: "Shown before a filter's parameter is chosen")
                } else {
                    row.name.clone()
                };
                let resp = ComboBox::from_id_salt(("library_param", row.id)).selected_text(selected).show_ui(ui, |ui| {
                    for name in &names {
                        ui.selectable_value(&mut row.name, (*name).to_owned(), *name);
                    }
                });
                crate::a11y::label_response(&resp.response, egui::accesskit::Role::ComboBox, &label);

                let label = tr!("library-filter-operator", context: "Name of the operator choice of a filter row");
                let resp = ComboBox::from_id_salt(("library_op", row.id))
                    .width(tokens.control)
                    .selected_text(row.op.symbol())
                    .show_ui(ui, |ui| {
                        for op in Op::ALL {
                            ui.selectable_value(&mut row.op, op, op.symbol());
                        }
                    });
                crate::a11y::label_response(&resp.response, egui::accesskit::Role::ComboBox, &label);

                let label = tr!("library-filter-value", context: "Name of the value field of a filter row");
                let resp = ui
                    .scope(|ui| {
                        if invalid {
                            let stroke = egui::Stroke::new(1.0, tokens.fg_negative);
                            let visuals = ui.visuals_mut();
                            visuals.widgets.inactive.bg_stroke = stroke;
                            visuals.widgets.hovered.bg_stroke = stroke;
                            visuals.selection.stroke = stroke;
                        }
                        let hint = tr!("library-filter-value-hint", context: "Placeholder of a filter value: a number with a unit, or text");
                        ui.add(TextEdit::singleline(&mut row.value).id_salt(("library_value", row.id)).hint_text(hint).desired_width(96.0))
                    })
                    .inner;
                crate::a11y::label_response(&resp, egui::accesskit::Role::TextInput, &label);

                if removable {
                    let label = tr!("library-filter-remove", context: "Button removing a filter row");
                    let button = ui.button(&label);
                    crate::a11y::label_response(&button, egui::accesskit::Role::Button, &label);
                    if button.clicked() {
                        remove = Some(index);
                    }
                }
            });
            match filter {
                Some(Ok(f)) => filters.push(f),
                Some(Err(_)) => {
                    valid = false;
                    let reason = tr!("library-filter-not-number", context: "Why a filter value is invalid for <, <=, > and >=");
                    let resp = ui.label(RichText::new(&reason).color(tokens.fg_negative));
                    crate::a11y::label_response(&resp, egui::accesskit::Role::Label, &reason);
                }
                None => {}
            }
        }
        if let Some(index) = remove {
            self.rows.remove(index);
            ui.ctx().request_repaint();
        }
        ui.horizontal_wrapped(|ui| {
            let label = tr!("library-filter-add", context: "Button adding a filter row");
            let button = ui.button(&label);
            crate::a11y::label_response(&button, egui::accesskit::Role::Button, &label);
            if button.clicked() {
                self.rows.push(FilterRow { id: self.next_row, name: String::new(), op: Op::Eq, value: String::new() });
                self.next_row += 1;
            }
            let label = tr!("library-reload", context: "Button reading the libraries again");
            let button = ui.button(&label);
            crate::a11y::label_response(&button, egui::accesskit::Role::Button, &label);
            if button.clicked() {
                self.reload += 1;
                ui.ctx().request_repaint();
            }
        });
        valid.then_some(filters)
    }
}

impl Panel for LibraryFilterPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!("panel-library-browser-title")
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();
        let filters = self.filter_rows(ui, state);
        let filters = filters.or_else(|| self.submitted.as_ref().map(|q| q.filters.clone())).unwrap_or_default();
        let query = Query { board: state.board_path.clone(), reload: self.reload, filters, locale: crate::i18n::locale() };
        if self.submitted.as_ref() != Some(&query) {
            self.generation += 1;
            if let Some(tx) = &self.worker.tx {
                let _ = tx.send((self.generation, query.clone(), ui.ctx().clone()));
            }
            self.submitted = Some(query);
            if let Some(listing) = &mut self.listing {
                listing.loading = true;
            }
        }
        while let Ok((generation, listing)) = self.worker.rx.try_recv() {
            if generation == self.generation {
                // Later listings of one query only append rows, so the selection stays valid.
                if self.selection_generation != generation {
                    self.selection.clear();
                    self.selection_generation = generation;
                }
                self.listing = Some(listing);
            }
        }
        let Some(listing) = &self.listing else {
            ui.label(RichText::new(tr!("library-loading", context: "Library browser while the libraries are read")).color(tokens.fg_inactive));
            return;
        };
        if listing.problems > 0 {
            let note = tr!("library-problems", context: "Library browser: entries or files not read", count = listing.problems);
            ui.label(RichText::new(note).color(tokens.fg_inactive));
        }
        let out = ItemTable::show(ui, &tokens, &listing.model, &mut self.table_state, &self.selection);
        if let Some(next) = out.selection_change {
            self.selection = next;
        }
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Infrastructure test, no requirement: screenshots wait for the worker's listing.
    #[test]
    fn a_submitted_query_is_pending_until_its_listing_has_loaded() {
        let mut panel = LibraryFilterPanel::new();
        assert!(!panel.is_pending_fetch());
        panel.submitted = Some(Query { board: None, reload: 0, filters: Vec::new(), locale: "en".into() });
        assert!(panel.is_pending_fetch());
        panel.listing = Some(Listing { loading: true, ..Listing::default() });
        assert!(panel.is_pending_fetch());
        panel.listing = Some(Listing::default());
        assert!(!panel.is_pending_fetch());
    }
}
