//! Local version history panel (T2.554, REQ_UI_184, ARCH_IO_006, ARCH_UI_010).
//!
//! Displays saved and autosaved versions from [`ticad_project::History`] in a virtualised,
//! filterable, sortable [`ItemTable`], computes board diffs off the UI thread, and invokes
//! `file.history_restore` on user request.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use ticad_engine::command::Params;
use ticad_model::Board;
use ticad_project::{History, HistoryEntry, HistoryKind};

use crate::app::{Shell, ShellState};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tr;
use crate::widgets::item_table::{
    CellValue, ColumnKind, DisplayEntry, ItemTable, ItemTableState, RowId, TableColumn, TableModel,
    TableModelSlot, TableRow,
};

/// Stable panel identifier used in layouts and `panel.show versions` (UIG-021).
pub const PANEL_ID: &str = "versions";

/// Kind of item change between two consecutive history versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Modified,
    Removed,
}

/// One changed board item between a version and its predecessor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffEntry {
    pub kind: ChangeKind,
    pub description: String,
}

/// Difference summary between a version and the previous version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VersionDiff {
    Initial,
    Items(Vec<DiffEntry>),
}

/// One loaded row in the Versions panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionRow {
    pub id: String,
    pub timestamp_ms: u64,
    pub formatted_time: String,
    pub kind: HistoryKind,
    pub size_bytes: u64,
    pub summary: String,
    pub diff: VersionDiff,
}

/// Dockable Versions panel browsing local history (REQ_UI_184, UIG-021, UIG-100 to UIG-103).
pub struct VersionsPanel {
    title: String,
    slot: TableModelSlot,
    rows: Arc<Mutex<Vec<VersionRow>>>,
    visible_rows: Arc<Mutex<Vec<usize>>>,
    table_state: ItemTableState,
    selection: HashSet<RowId>,
    show_diff: bool,
    last_board_path: Option<PathBuf>,
    last_snapshot_rev: Option<u64>,
    last_log_len: usize,
    has_loaded_once: bool,
    model_version: Arc<AtomicU64>,
    active_load_gen: Arc<AtomicU64>,
}

impl Default for VersionsPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl VersionsPanel {
    /// Create a new Versions panel.
    pub fn new() -> Self {
        let initial_model = build_table_model(&[], false, 0);
        Self {
            title: tr!(
                "panel-versions-title",
                context: "Dockable panel title for local version history"
            ),
            slot: TableModelSlot::new(initial_model),
            rows: Arc::new(Mutex::new(Vec::new())),
            visible_rows: Arc::new(Mutex::new(Vec::new())),
            table_state: ItemTableState::new(egui::Id::unique("versions_history_table")),
            selection: HashSet::new(),
            show_diff: false,
            last_board_path: None,
            last_snapshot_rev: None,
            last_log_len: 0,
            has_loaded_once: false,
            model_version: Arc::new(AtomicU64::new(0)),
            active_load_gen: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Default dock placement for the Versions panel (hidden on the trailing edge).
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Trailing)
    }

    /// Register the Versions panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    /// Shared handle to the most recently loaded rows (newest first).
    pub fn rows_handle(&self) -> Arc<Mutex<Vec<VersionRow>>> {
        Arc::clone(&self.rows)
    }

    /// Shared handle to the current [`TableModelSlot`].
    pub fn slot_handle(&self) -> TableModelSlot {
        self.slot.clone()
    }

    /// Shared handle to the currently visible (filtered and sorted) row indices into `rows`.
    pub fn visible_rows_handle(&self) -> Arc<Mutex<Vec<usize>>> {
        Arc::clone(&self.visible_rows)
    }

    fn trigger_reload(&mut self, board_path: Option<PathBuf>, ctx: &egui::Context) {
        let load_gen = self.active_load_gen.fetch_add(1, Ordering::Relaxed) + 1;
        let active_gen = Arc::clone(&self.active_load_gen);
        let model_ver = Arc::clone(&self.model_version);
        let slot = self.slot.clone();
        let rows_out = Arc::clone(&self.rows);
        let ctx = ctx.clone();

        std::thread::spawn(move || {
            let has_board = board_path.is_some();
            let loaded_rows = match board_path {
                Some(path) => load_history_rows(&path),
                None => Vec::new(),
            };
            if active_gen.load(Ordering::Relaxed) != load_gen {
                return;
            }
            let ver = model_ver.fetch_add(1, Ordering::Relaxed) + 1;
            let model = build_table_model(&loaded_rows, has_board, ver);
            *rows_out.lock().unwrap() = loaded_rows;
            slot.swap(model);
            ctx.request_repaint();
        });
    }

    fn selected_row<'a>(&self, rows: &'a [VersionRow]) -> Option<&'a VersionRow> {
        let id = self.selection.iter().copied().next()?;
        let idx = usize::try_from(id.saturating_sub(1)).ok()?;
        rows.get(idx)
    }
}

impl Panel for VersionsPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> &str {
        &self.title
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let snap_rev = state.snapshot.as_ref().map(|s| s.rev);
        let log_len = state.log.len();
        let needs_reload = !self.has_loaded_once
            || self.last_board_path != state.board_path
            || self.last_snapshot_rev != snap_rev
            || self.last_log_len != log_len;

        if needs_reload {
            self.has_loaded_once = true;
            self.last_board_path = state.board_path.clone();
            self.last_snapshot_rev = snap_rev;
            self.last_log_len = log_len;
            self.trigger_reload(state.board_path.clone(), ui.ctx());
        }

        let rows_snapshot = self.rows.lock().unwrap().clone();
        let selected = self.selected_row(&rows_snapshot).cloned();

        ui.horizontal(|ui| {
            let restore_label = tr!(
                "versions-btn-restore",
                context: "Button to restore the selected local history version"
            );
            if ui
                .add_enabled(selected.is_some(), egui::Button::new(restore_label))
                .clicked()
                && let Some(row) = &selected
            {
                state.send_command(
                    "file.history_restore",
                    Params::new().text("id", &row.id),
                );
            }

            let diff_label = if self.show_diff {
                tr!(
                    "versions-btn-hide-diff",
                    context: "Button to hide item differences for the selected version"
                )
            } else {
                tr!(
                    "versions-btn-diff",
                    context: "Button to show item differences for the selected version"
                )
            };
            if ui
                .add_enabled(selected.is_some(), egui::Button::new(diff_label))
                .clicked()
            {
                self.show_diff = !self.show_diff;
            }

            let refresh_label = tr!(
                "versions-btn-refresh",
                context: "Button to reload the local history list"
            );
            if ui.button(refresh_label).clicked() {
                self.trigger_reload(state.board_path.clone(), ui.ctx());
            }
        });

        ui.add_space(state.ui_tokens.space_s);

        if self.show_diff
            && let Some(row) = self.selected_row(&rows_snapshot)
        {
            ui.strong(tr!(
                "versions-diff-heading",
                context: "Heading above the list of changed items for a history version",
                time = row.formatted_time.as_str()
            ));
            egui::ScrollArea::vertical()
                .id_salt("versions_diff_scroll")
                .max_height(160.0)
                .show(ui, |ui| match &row.diff {
                    VersionDiff::Initial => {
                        ui.label(tr!(
                            "versions-diff-initial",
                            context: "Message shown when comparing the oldest history version"
                        ));
                    }
                    VersionDiff::Items(items) if items.is_empty() => {
                        ui.label(tr!(
                            "versions-diff-none",
                            context: "Message shown when a history version has no item changes"
                        ));
                    }
                    VersionDiff::Items(items) => {
                        for item in items {
                            let tag = match item.kind {
                                ChangeKind::Added => tr!(
                                    "versions-diff-added",
                                    context: "Diff label for an added board item"
                                ),
                                ChangeKind::Modified => tr!(
                                    "versions-diff-modified",
                                    context: "Diff label for a modified board item"
                                ),
                                ChangeKind::Removed => tr!(
                                    "versions-diff-removed",
                                    context: "Diff label for a removed board item"
                                ),
                            };
                            let line = format!("{tag}: {}", item.description);
                            let _ = ui.selectable_label(false, &line);
                        }
                    }
                });
            ui.separator();
            ui.add_space(state.ui_tokens.space_s);
        }

        let model = self.slot.snapshot();
        let output = ItemTable::show(
            ui,
            &state.ui_tokens,
            &model,
            &mut self.table_state,
            &self.selection,
        );

        let vis: Vec<usize> = self
            .table_state
            .entries()
            .iter()
            .filter_map(|e| match e {
                DisplayEntry::Row { row_idx } => Some(*row_idx),
                DisplayEntry::Group { .. } => None,
            })
            .collect();
        *self.visible_rows.lock().unwrap() = vis;

        if let Some(new_sel) = output.selection_change {
            self.selection = new_sel.into_iter().take(1).collect();
        }
        if let Some(activated) = output.activated_row {
            self.selection.clear();
            self.selection.insert(activated);
            self.show_diff = true;
        }
    }
}

fn table_columns() -> Vec<TableColumn> {
    vec![
        TableColumn {
            id: "time".into(),
            title: tr!("versions-col-time", context: "Versions table column header for timestamp"),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 155.0,
        },
        TableColumn {
            id: "kind".into(),
            title: tr!("versions-col-kind", context: "Versions table column header for save kind"),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 80.0,
        },
        TableColumn {
            id: "size".into(),
            title: tr!("versions-col-size", context: "Versions table column header for board size"),
            unit: Some("B".into()),
            kind: ColumnKind::Number,
            editable: false,
            default_width: 90.0,
        },
        TableColumn {
            id: "summary".into(),
            title: tr!("versions-col-summary", context: "Versions table column header for change summary"),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 200.0,
        },
    ]
}

fn build_table_model(rows: &[VersionRow], has_board: bool, version: u64) -> TableModel {
    let empty_message = if has_board {
        tr!(
            "versions-empty-no-history",
            context: "Empty placeholder when no local history versions exist"
        )
    } else {
        tr!(
            "versions-empty-no-board",
            context: "Empty placeholder when no board is open"
        )
    };

    let table_rows = rows
        .iter()
        .enumerate()
        .map(|(i, row)| {
            let kind_label = match row.kind {
                HistoryKind::Save => tr!("versions-kind-save", context: "History entry kind: manual save"),
                HistoryKind::Autosave => {
                    tr!("versions-kind-autosave", context: "History entry kind: automatic save")
                }
            };
            TableRow {
                id: (i + 1) as RowId,
                cells: vec![
                    // Use numeric value for sorting by stored timestamp while displaying locale text.
                    CellValue::Number {
                        value: row.timestamp_ms as f64,
                        display: row.formatted_time.clone(),
                    },
                    CellValue::Text(kind_label),
                    CellValue::Number {
                        value: row.size_bytes as f64,
                        display: row.size_bytes.to_string(),
                    },
                    CellValue::Text(row.summary.clone()),
                ],
                editable_cells: None,
            }
        })
        .collect();

    TableModel {
        version,
        columns: table_columns(),
        rows: table_rows,
        empty_message,
    }
}

fn load_history_rows(board_path: &Path) -> Vec<VersionRow> {
    let Ok(history) = History::open(board_path) else {
        return Vec::new();
    };
    let Ok(entries) = history.list() else {
        return Vec::new();
    };

    let mut board_cache: HashMap<String, Option<Board>> = HashMap::new();
    let mut out = Vec::with_capacity(entries.len());

    for (i, entry) in entries.iter().enumerate() {
        let formatted_time = ticad_platform::format_local_timestamp(entry.timestamp_ms);
        let (summary, diff) = if i + 1 >= entries.len() {
            (
                tr!(
                    "versions-summary-initial",
                    context: "Summary for the oldest version in local history"
                ),
                VersionDiff::Initial,
            )
        } else {
            let prev = &entries[i + 1];
            summarize_pair(&history, board_path, prev, entry, &mut board_cache)
        };

        out.push(VersionRow {
            id: entry.id.clone(),
            timestamp_ms: entry.timestamp_ms,
            formatted_time,
            kind: entry.kind,
            size_bytes: entry.uncompressed_bytes,
            summary,
            diff,
        });
    }

    out
}

fn summarize_pair(
    history: &History,
    board_path: &Path,
    older: &HistoryEntry,
    newer: &HistoryEntry,
    cache: &mut HashMap<String, Option<Board>>,
) -> (String, VersionDiff) {
    if older.blob == newer.blob {
        return (
            tr!(
                "versions-summary-none",
                context: "Summary when a version has no changes from the previous version"
            ),
            VersionDiff::Items(Vec::new()),
        );
    }

    let older_board = load_cached_board(history, board_path, older, cache);
    let newer_board = load_cached_board(history, board_path, newer, cache);
    match (older_board, newer_board) {
        (Some(old_b), Some(new_b)) => {
            let items = diff_boards(&old_b, &new_b);
            let summary = if items.is_empty() {
                tr!(
                    "versions-summary-none",
                    context: "Summary when a version has no item changes from the previous version"
                )
            } else {
                format_diff_summary(&items)
            };
            (summary, VersionDiff::Items(items))
        }
        _ => (
            tr!(
                "versions-summary-unavailable",
                context: "Summary when a history version could not be parsed for comparison"
            ),
            VersionDiff::Items(Vec::new()),
        ),
    }
}

fn load_cached_board(
    history: &History,
    board_path: &Path,
    entry: &HistoryEntry,
    cache: &mut HashMap<String, Option<Board>>,
) -> Option<Board> {
    if let Some(cached) = cache.get(&entry.blob) {
        return cached.clone();
    }
    let parsed = history.read(&entry.id).ok().and_then(|text| {
        let mut tree = ticad_model::read::parse_parallel(&text).ok()?;
        ticad_model::read::dedup_uuids(&mut tree);
        ticad_model::read::board_from_tree(&tree, Some(board_path)).ok()
    });
    cache.insert(entry.blob.clone(), parsed.clone());
    parsed
}

fn format_diff_summary(items: &[DiffEntry]) -> String {
    let mut added = 0_usize;
    let mut modified = 0_usize;
    let mut removed = 0_usize;
    for item in items {
        match item.kind {
            ChangeKind::Added => added += 1,
            ChangeKind::Modified => modified += 1,
            ChangeKind::Removed => removed += 1,
        }
    }
    let mut parts = Vec::new();
    if added > 0 {
        parts.push(format!("+{added}"));
    }
    if modified > 0 {
        parts.push(format!("~{modified}"));
    }
    if removed > 0 {
        parts.push(format!("-{removed}"));
    }
    parts.join(", ")
}

fn diff_boards(older: &Board, newer: &Board) -> Vec<DiffEntry> {
    let mut diffs = Vec::new();

    diff_store(
        older.footprints.iter(),
        newer.footprints.iter(),
        |fp| fp.uuid.as_str(),
        |fp| {
            tr!(
                "versions-diff-item-footprint",
                context: "Changed footprint label in version diff",
                name = fp.reference.as_str()
            )
        },
        &mut diffs,
    );
    diff_store(
        older.tracks.iter(),
        newer.tracks.iter(),
        |t| t.uuid.as_str(),
        |t| {
            let net = newer.net_name(t.net);
            tr!(
                "versions-diff-item-track",
                context: "Changed track label in version diff",
                net = net
            )
        },
        &mut diffs,
    );
    diff_store(
        older.vias.iter(),
        newer.vias.iter(),
        |v| v.uuid.as_str(),
        |v| {
            let net = newer.net_name(v.net);
            tr!(
                "versions-diff-item-via",
                context: "Changed via label in version diff",
                net = net
            )
        },
        &mut diffs,
    );
    diff_store(
        older.zones.iter(),
        newer.zones.iter(),
        |z| z.uuid.as_str(),
        |z| {
            let net = newer.net_name(z.net);
            tr!(
                "versions-diff-item-zone",
                context: "Changed zone label in version diff",
                net = net
            )
        },
        &mut diffs,
    );
    diff_store(
        older.graphics.iter(),
        newer.graphics.iter(),
        |g| g.uuid.as_str(),
        |g| {
            let geom_debug = format!("{:?}", g.geom);
            let kind = geom_debug
                .split(['{', '('])
                .next()
                .unwrap_or("Shape")
                .trim()
                .to_owned();
            tr!(
                "versions-diff-item-graphic",
                context: "Changed graphic label in version diff",
                kind = kind.as_str()
            )
        },
        &mut diffs,
    );
    diff_store(
        older.texts.iter(),
        newer.texts.iter(),
        |t| t.uuid.as_str(),
        |t| {
            tr!(
                "versions-diff-item-text",
                context: "Changed text item label in version diff",
                text = t.text.as_str()
            )
        },
        &mut diffs,
    );

    diffs
}

fn diff_store<'a, T: PartialEq + 'a>(
    old_iter: impl Iterator<Item = &'a T>,
    new_iter: impl Iterator<Item = &'a T>,
    uuid_of: impl Fn(&T) -> &str,
    label_of: impl Fn(&T) -> String,
    out: &mut Vec<DiffEntry>,
) {
    let old_map: HashMap<&str, &T> = old_iter.map(|item| (uuid_of(item), item)).collect();
    let new_map: HashMap<&str, &T> = new_iter.map(|item| (uuid_of(item), item)).collect();

    for (id, &new_item) in &new_map {
        match old_map.get(id) {
            None => out.push(DiffEntry {
                kind: ChangeKind::Added,
                description: label_of(new_item),
            }),
            Some(&old_item) if old_item != new_item => out.push(DiffEntry {
                kind: ChangeKind::Modified,
                description: label_of(new_item),
            }),
            Some(_) => {}
        }
    }
    for (id, &old_item) in &old_map {
        if !new_map.contains_key(id) {
            out.push(DiffEntry {
                kind: ChangeKind::Removed,
                description: label_of(old_item),
            });
        }
    }
}
