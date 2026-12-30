//! Local version history panel (T2.554, REQ_UI_184, ARCH_IO_006, ARCH_UI_010).
//!
//! Displays saved and autosaved versions from [`ticad_project::History`] in a virtualised,
//! filterable, sortable [`ItemTable`], computes board diffs off the UI thread, and invokes
//! `file.history_restore` on user request.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime};

use ticad_doc::commands::is_drawing_path;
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
    /// Shared: the panel copies its rows every frame, and a diff can list the whole board.
    Items(Arc<[DiffEntry]>),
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

/// The changed items of one version, laying out only the rows in view (T3.201).
fn draw_diff(ui: &mut egui::Ui, diff: &VersionDiff) {
    let scroll = egui::ScrollArea::vertical()
        .id_salt("versions_diff_scroll")
        .max_height(160.0);
    let message = match diff {
        VersionDiff::Initial => tr!(
            "versions-diff-initial",
            context: "Message shown when comparing the oldest history version"
        ),
        VersionDiff::Items(items) if items.is_empty() => tr!(
            "versions-diff-none",
            context: "Message shown when a history version has no item changes"
        ),
        VersionDiff::Items(items) => {
            let row_height = ui.spacing().interact_size.y;
            scroll.show_rows(ui, row_height, items.len(), |ui, range| {
                crate::a11y::record_scroll_clip(ui);
                for item in &items[range] {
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
                    // One line per item, so every row has the height the list assumes.
                    let _ = ui.add(egui::Button::selectable(false, line).truncate());
                }
            });
            return;
        }
    };
    scroll.show(ui, |ui| {
        crate::a11y::record_scroll_clip(ui);
        ui.label(message);
    });
}

/// Stable `RowId` derived from a [`HistoryEntry::id`] so selection survives reloads and pruning.
pub fn row_id_for_entry(entry_id: &str) -> RowId {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in entry_id.as_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash | 1
}

struct ReloadRequest {
    load_gen: u64,
    board_path: Option<PathBuf>,
    ctx: egui::Context,
}

#[derive(Default)]
struct WorkerQueue {
    pending: Option<ReloadRequest>,
    shutdown: bool,
}

type BoardCache = HashMap<String, Option<Board>>;
type DiffCache = HashMap<(String, String), (String, VersionDiff)>;

/// Dockable Versions panel browsing local history (REQ_UI_184, UIG-021, UIG-100 to UIG-103).
pub struct VersionsPanel {
    slot: TableModelSlot,
    rows: Arc<Mutex<Vec<VersionRow>>>,
    visible_rows: Arc<Mutex<Vec<usize>>>,
    table_state: ItemTableState,
    selection: HashSet<RowId>,
    show_diff: bool,
    last_board_path: Option<PathBuf>,
    last_entries_stamp: Option<(SystemTime, usize)>,
    last_stamp_check: Option<Instant>,
    last_log_len: usize,
    last_locale: String,
    has_loaded_once: bool,
    model_version: Arc<AtomicU64>,
    active_load_gen: Arc<AtomicU64>,
    /// The newest load generation whose rows and table model are in place.
    delivered_load_gen: Arc<AtomicU64>,
    worker_state: Arc<(Mutex<WorkerQueue>, Condvar)>,
    worker_started: bool,
}

impl Default for VersionsPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for VersionsPanel {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.worker_state;
        if let Ok(mut queue) = lock.lock() {
            queue.shutdown = true;
            queue.pending = None;
            cvar.notify_all();
        }
    }
}

impl VersionsPanel {
    /// Create a new Versions panel.
    pub fn new() -> Self {
        let initial_model = build_table_model(&[], None, 0);
        Self {
            slot: TableModelSlot::new(initial_model),
            rows: Arc::new(Mutex::new(Vec::new())),
            visible_rows: Arc::new(Mutex::new(Vec::new())),
            table_state: ItemTableState::new(egui::Id::unique("versions_history_table")),
            selection: HashSet::new(),
            show_diff: false,
            last_board_path: None,
            last_entries_stamp: None,
            last_stamp_check: None,
            last_log_len: 0,
            last_locale: crate::i18n::locale(),
            has_loaded_once: false,
            model_version: Arc::new(AtomicU64::new(0)),
            active_load_gen: Arc::new(AtomicU64::new(0)),
            delivered_load_gen: Arc::new(AtomicU64::new(0)),
            worker_state: Arc::new((Mutex::new(WorkerQueue::default()), Condvar::new())),
            worker_started: false,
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

    /// Whether a background load of the history entries is still in flight.
    pub(crate) fn is_pending_fetch(&self) -> bool {
        self.delivered_load_gen.load(Ordering::Acquire)
            != self.active_load_gen.load(Ordering::Relaxed)
    }

    fn ensure_worker_started(&mut self) {
        if self.worker_started {
            return;
        }
        self.worker_started = true;
        let worker_state = Arc::clone(&self.worker_state);
        let active_gen = Arc::clone(&self.active_load_gen);
        let model_ver = Arc::clone(&self.model_version);
        let delivered_gen = Arc::clone(&self.delivered_load_gen);
        let slot = self.slot.clone();
        let rows_out = Arc::clone(&self.rows);

        std::thread::spawn(move || {
            let mut board_cache: BoardCache = HashMap::new();
            let mut diff_cache: DiffCache = HashMap::new();
            let (lock, cvar) = &*worker_state;

            loop {
                let req = {
                    let mut queue = lock.lock().unwrap();
                    while queue.pending.is_none() && !queue.shutdown {
                        queue = cvar.wait(queue).unwrap();
                    }
                    if queue.shutdown {
                        return;
                    }
                    queue.pending.take()
                };

                let Some(req) = req else {
                    continue;
                };
                if active_gen.load(Ordering::Relaxed) != req.load_gen {
                    continue;
                }

                let loaded_rows = match history_source(req.board_path.as_deref()) {
                    Some(path) => load_history_rows(
                        path,
                        req.load_gen,
                        &active_gen,
                        &mut board_cache,
                        &mut diff_cache,
                    ),
                    None => Some(Vec::new()),
                };

                let Some(loaded_rows) = loaded_rows else {
                    continue;
                };
                if active_gen.load(Ordering::Relaxed) != req.load_gen {
                    continue;
                }

                let ver = model_ver.fetch_add(1, Ordering::Relaxed) + 1;
                let model = build_table_model(&loaded_rows, req.board_path.as_deref(), ver);
                *rows_out.lock().unwrap() = loaded_rows;
                slot.swap(model);
                delivered_gen.store(req.load_gen, Ordering::Release);
                // Last, so the frame it wakes sees the delivered rows.
                req.ctx.request_repaint();
            }
        });
    }

    fn trigger_reload(&mut self, board_path: Option<PathBuf>, ctx: &egui::Context) {
        self.ensure_worker_started();
        let load_gen = self.active_load_gen.fetch_add(1, Ordering::Relaxed) + 1;
        let (lock, cvar) = &*self.worker_state;
        let mut queue = lock.lock().unwrap();
        queue.pending = Some(ReloadRequest {
            load_gen,
            board_path,
            ctx: ctx.clone(),
        });
        cvar.notify_one();
    }

    fn selected_row<'a>(&self, rows: &'a [VersionRow]) -> Option<&'a VersionRow> {
        let id = self.selection.iter().copied().next()?;
        rows.iter().find(|row| row_id_for_entry(&row.id) == id)
    }
}

impl Panel for VersionsPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!(
            "panel-versions-title",
            context: "Dockable panel title for local version history"
        )
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        const STAMP_POLL_INTERVAL: Duration = Duration::from_millis(200);

        let log_len = state.log.len();
        let log_changed_history = log_len > self.last_log_len
            && state.log[self.last_log_len..].iter().any(|line| {
                let lower = line.to_ascii_lowercase();
                lower.contains("board.save")
                    || lower.contains("file.")
                    || lower.contains("autosave")
                    || lower.contains("history")
            });
        self.last_log_len = log_len;

        let path_changed = self.last_board_path != state.board_path;
        let should_poll_stamp = !self.has_loaded_once
            || path_changed
            || log_changed_history
            || self
                .last_stamp_check
                .is_none_or(|t| t.elapsed() >= STAMP_POLL_INTERVAL);

        let mut stamp_changed = false;
        if should_poll_stamp {
            let entries_stamp = history_source(state.board_path.as_deref()).and_then(history_entries_stamp);
            self.last_stamp_check = Some(Instant::now());
            if self.last_entries_stamp != entries_stamp {
                self.last_entries_stamp = entries_stamp;
                stamp_changed = true;
            }
        }

        let loc = crate::i18n::locale();
        let locale_changed = self.last_locale != loc;
        if locale_changed {
            self.last_locale = loc;
            let rows_snapshot = self.rows.lock().unwrap().clone();
            let next_ver = self.model_version.fetch_add(1, Ordering::Relaxed) + 1;
            let model = build_table_model(&rows_snapshot, state.board_path.as_deref(), next_ver);
            self.slot.swap(model);
        }

        let needs_reload =
            !self.has_loaded_once || path_changed || stamp_changed || log_changed_history;
        // Keep polling while the panel is shown, so entries written by other processes or by
        // autosave appear without user input.
        ui.ctx().request_repaint_after(STAMP_POLL_INTERVAL);

        if needs_reload {
            self.has_loaded_once = true;
            self.last_board_path = state.board_path.clone();
            self.trigger_reload(state.board_path.clone(), ui.ctx());
        }

        let rows_snapshot = self.rows.lock().unwrap().clone();
        let selected = self.selected_row(&rows_snapshot).cloned();

        ui.horizontal_wrapped(|ui| {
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
            draw_diff(ui, &row.diff);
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
            default_width: 185.0,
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

/// The open document when it has a local history. A drawing has none, and a history is named by
/// file stem, so asking for a drawing's would find that of the board beside it.
fn history_source(open: Option<&Path>) -> Option<&Path> {
    open.filter(|p| !is_drawing_path(p))
}

fn build_table_model(rows: &[VersionRow], open: Option<&Path>, version: u64) -> TableModel {
    let empty_message = match open {
        None => tr!(
            "versions-empty-no-board",
            context: "Empty placeholder when no board is open"
        ),
        Some(p) if is_drawing_path(p) => tr!(
            "versions-empty-drawing",
            context: "Empty placeholder of the Versions panel while a drawing is open"
        ),
        Some(_) => tr!(
            "versions-empty-no-history",
            context: "Empty placeholder when no local history versions exist"
        ),
    };

    let table_rows = rows
        .iter()
        .map(|row| {
            let kind_label = match row.kind {
                HistoryKind::Save => tr!("versions-kind-save", context: "History entry kind: manual save"),
                HistoryKind::Autosave => {
                    tr!("versions-kind-autosave", context: "History entry kind: automatic save")
                }
            };
            TableRow {
                id: row_id_for_entry(&row.id),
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

/// Change stamp of the history entries directory: its modification time plus the number of
/// entries. The count catches an entry added within the same coarse file-system clock tick as
/// the previous check, when the directory's modification time does not change.
fn history_entries_stamp(board_path: &Path) -> Option<(SystemTime, usize)> {
    let entries_dir = History::dir_for_board(board_path).join("entries");
    let modified = std::fs::metadata(&entries_dir).ok()?.modified().ok()?;
    let count = std::fs::read_dir(&entries_dir).ok()?.count();
    Some((modified, count))
}

fn load_history_rows(
    board_path: &Path,
    load_gen: u64,
    active_gen: &AtomicU64,
    board_cache: &mut BoardCache,
    diff_cache: &mut DiffCache,
) -> Option<Vec<VersionRow>> {
    let Ok(history) = History::open(board_path) else {
        return Some(Vec::new());
    };
    let Ok(entries) = history.list() else {
        return Some(Vec::new());
    };

    if board_cache.len() > 256 {
        board_cache.clear();
    }
    if diff_cache.len() > 512 {
        diff_cache.clear();
    }

    let mut out = Vec::with_capacity(entries.len());

    for (i, entry) in entries.iter().enumerate() {
        if active_gen.load(Ordering::Relaxed) != load_gen {
            return None;
        }
        let formatted_time = crate::recovery::format_record_time(entry.timestamp_ms);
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
            summarize_pair(
                &history,
                board_path,
                prev,
                entry,
                load_gen,
                active_gen,
                board_cache,
                diff_cache,
            )?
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

    Some(out)
}

#[allow(clippy::too_many_arguments)]
fn summarize_pair(
    history: &History,
    board_path: &Path,
    older: &HistoryEntry,
    newer: &HistoryEntry,
    load_gen: u64,
    active_gen: &AtomicU64,
    board_cache: &mut BoardCache,
    diff_cache: &mut DiffCache,
) -> Option<(String, VersionDiff)> {
    if older.blob == newer.blob {
        return Some((
            tr!(
                "versions-summary-none",
                context: "Summary when a version has no changes from the previous version"
            ),
            VersionDiff::Items(Vec::new().into()),
        ));
    }

    let cache_key = (older.blob.clone(), newer.blob.clone());
    if let Some(cached) = diff_cache.get(&cache_key) {
        return Some(cached.clone());
    }

    if active_gen.load(Ordering::Relaxed) != load_gen {
        return None;
    }
    let older_board = load_cached_board(history, board_path, older, board_cache);
    if active_gen.load(Ordering::Relaxed) != load_gen {
        return None;
    }
    let newer_board = load_cached_board(history, board_path, newer, board_cache);

    let result = match (older_board, newer_board) {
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
            (summary, VersionDiff::Items(items.into()))
        }
        _ => (
            tr!(
                "versions-summary-unavailable",
                context: "Summary when a history version could not be parsed for comparison"
            ),
            VersionDiff::Items(Vec::new().into()),
        ),
    };
    diff_cache.insert(cache_key, result.clone());
    Some(result)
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

    diffs.sort_by(|a, b| {
        let rank = |k: ChangeKind| match k {
            ChangeKind::Added => 0_u8,
            ChangeKind::Modified => 1_u8,
            ChangeKind::Removed => 2_u8,
        };
        rank(a.kind)
            .cmp(&rank(b.kind))
            .then_with(|| a.description.cmp(&b.description))
    });
    diffs
}

fn diff_store<'a, T: PartialEq + 'a>(
    old_iter: impl Iterator<Item = &'a T>,
    new_iter: impl Iterator<Item = &'a T>,
    uuid_of: impl Fn(&T) -> &str,
    label_of: impl Fn(&T) -> String,
    out: &mut Vec<DiffEntry>,
) {
    let mut old_items: Vec<&T> = old_iter.collect();
    let mut new_items: Vec<&T> = new_iter.collect();
    old_items.sort_by(|a, b| uuid_of(a).cmp(uuid_of(b)));
    new_items.sort_by(|a, b| uuid_of(a).cmp(uuid_of(b)));

    let old_map: HashMap<&str, &T> = old_items.iter().map(|&item| (uuid_of(item), item)).collect();
    let new_map: HashMap<&str, &T> = new_items.iter().map(|&item| (uuid_of(item), item)).collect();

    for &new_item in &new_items {
        let id = uuid_of(new_item);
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
    for &old_item in &old_items {
        let id = uuid_of(old_item);
        if !new_map.contains_key(id) {
            out.push(DiffEntry {
                kind: ChangeKind::Removed,
                description: label_of(old_item),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Infrastructure test, no requirement (T3.201: a version that changed the whole board lays
    // out only the diff rows in view).
    #[test]
    fn diff_list_lays_out_visible_rows_only() {
        let items: Vec<DiffEntry> = (0..20_000)
            .map(|i| DiffEntry {
                kind: ChangeKind::Modified,
                description: format!("R{i}"),
            })
            .collect();
        let diff = VersionDiff::Items(items.into());
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let out = ctx.run_ui(egui::RawInput::default(), |ui| draw_diff(ui, &diff));
        let nodes = out.platform_output.accesskit_update.expect("accesskit").nodes.len();
        assert!((3..100).contains(&nodes), "the diff list laid out {nodes} widgets");
    }

    // Infrastructure test, no requirement (screenshots wait for the panel's background load).
    #[test]
    fn fetch_is_pending_until_rows_and_model_are_delivered() {
        let dir = std::env::temp_dir().join(format!("ticad-versions-{}", std::process::id()));
        let mut panel = VersionsPanel::new();
        assert!(!panel.is_pending_fetch());

        // Holding the rows stops the worker just before it delivers.
        let rows = panel.rows_handle();
        let held = rows.lock().unwrap();
        panel.trigger_reload(Some(dir.join("board.kicad_pcb")), &egui::Context::default());
        std::thread::sleep(Duration::from_millis(50));
        assert!(panel.is_pending_fetch());
        drop(held);

        let deadline = Instant::now() + Duration::from_secs(30);
        while panel.is_pending_fetch() {
            assert!(Instant::now() < deadline, "the load never finished");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(
            panel.slot_handle().snapshot().empty_message,
            build_table_model(&[], Some(Path::new("board.kicad_pcb")), 0).empty_message
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
