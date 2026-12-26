//! Dockable Model Paths panel: every 3D model reference of the board with whether it resolves,
//! the ones that do not first (T4.034, REQ_LIB_119, UIG-101, UIG-103, UIG-107). Selecting a row
//! selects its footprint. The paths are rewritten with `model.remap_paths`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

use egui::RichText;
use ticad_core::Snapshot;
use ticad_lib::model_paths::{board_refs, ModelPathResolver, Status};

use crate::app::{Shell, ShellState};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tr;
use crate::widgets::{CellValue, ColumnKind, ItemTable, ItemTableState, RowId, TableColumn, TableModel, TableRow, TableRowTarget, TableSync};

/// Stable panel identifier used in saved layouts and `panel.show model_paths` (UIG-021).
pub const PANEL_ID: &str = "model_paths";

#[derive(Clone, PartialEq, Eq)]
struct Key {
    snapshot_rev: u64,
    board_ptr: usize,
    board_path: Option<PathBuf>,
    locale: String,
}

struct Computed {
    model: TableModel,
    uuids: Vec<String>,
}

fn column(id: &str, title: String, default_width: f32) -> TableColumn {
    TableColumn { id: id.to_owned(), title, unit: None, kind: ColumnKind::Text, editable: false, default_width }
}

/// The table and each row's footprint uuid. It tests the model files on disk, so the panel calls
/// it off the UI thread.
pub fn build_model_paths_model(snapshot: &Snapshot, board_path: Option<&Path>, version: u64) -> (TableModel, Vec<String>) {
    let resolver = ModelPathResolver::for_board(board_path);
    let mut refs = board_refs(&snapshot.board, &resolver);
    refs.sort_by_key(|r| r.status.resolves());
    let mut uuids = Vec::with_capacity(refs.len());
    let mut rows = Vec::with_capacity(refs.len());
    for (idx, r) in refs.into_iter().enumerate() {
        let status = match r.status {
            Status::Found(_) => tr!("model-paths-found"),
            Status::Embedded => tr!("model-paths-embedded"),
            Status::Missing(_) => tr!("model-paths-missing"),
            Status::Unresolved(_) => tr!("model-paths-unresolved"),
        };
        uuids.push(r.key);
        rows.push(TableRow {
            id: idx as RowId,
            cells: vec![CellValue::Text(r.owner), CellValue::Text(status), CellValue::Text(r.path)],
            editable_cells: None,
        });
    }
    let model = TableModel {
        version,
        columns: vec![
            column("reference", tr!("model-paths-col-reference"), 90.0),
            column("status", tr!("model-paths-col-status"), 130.0),
            column("path", tr!("model-paths-col-path"), 420.0),
        ],
        rows,
        empty_message: tr!("model-paths-empty"),
    };
    (model, uuids)
}

/// Dockable Model Paths panel.
pub struct ModelPathsPanel {
    table_state: ItemTableState,
    table_selection: HashSet<RowId>,
    table_sync: TableSync,
    last_key: Option<Key>,
    version: u64,
    pending: Option<Receiver<Computed>>,
    computed: Option<Computed>,
}

impl Default for ModelPathsPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl ModelPathsPanel {
    pub fn new() -> Self {
        Self {
            table_state: ItemTableState::new(egui::Id::unique("model_paths_panel_table")),
            table_selection: HashSet::new(),
            table_sync: TableSync::new(),
            last_key: None,
            version: 0,
            pending: None,
            computed: None,
        }
    }

    /// Register the panel on `shell`, hidden on the trailing dock edge by default.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), DefaultPlacement::hidden(DockEdge::Trailing));
    }

    fn target(computed: &Computed, row: RowId) -> Option<TableRowTarget> {
        computed.uuids.get(row as usize).map(|uuid| TableRowTarget::Object(uuid.clone()))
    }
}

impl Panel for ModelPathsPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!("panel-model-paths-title")
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();
        let placeholder = |ui: &mut egui::Ui, msg: String| {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(msg).color(tokens.fg_inactive));
            });
        };
        let Some(snapshot) = state.snapshot.clone() else {
            placeholder(ui, tr!("panel-model-paths-no-board"));
            return;
        };

        let key = Key {
            snapshot_rev: snapshot.rev,
            board_ptr: Arc::as_ptr(&snapshot.board) as usize,
            board_path: state.board_path.clone(),
            locale: crate::i18n::locale(),
        };
        if self.last_key.as_ref() != Some(&key) {
            self.last_key = Some(key.clone());
            self.version += 1;
            let (version, ctx) = (self.version, ui.ctx().clone());
            let (tx, rx) = mpsc::channel();
            // Replacing the receiver drops the result of an older board.
            self.pending = std::thread::Builder::new()
                .name("ticad-model-paths-panel".to_owned())
                .spawn(move || {
                    let (model, uuids) = build_model_paths_model(&snapshot, key.board_path.as_deref(), version);
                    let _ = tx.send(Computed { model, uuids });
                    ctx.request_repaint();
                })
                .ok()
                .map(|_| rx);
        }
        if let Some(next) = self.pending.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.pending = None;
            self.table_selection.clear();
            self.computed = Some(next);
        }

        let Some(computed) = self.computed.as_ref() else {
            placeholder(ui, tr!("model-paths-loading"));
            return;
        };

        self.table_sync.sync_from_editor(&state.editor, &computed.model, &mut self.table_state, &mut self.table_selection, |row| Self::target(computed, row));
        let out = ItemTable::show(ui, &tokens, &computed.model, &mut self.table_state, &self.table_selection);
        if let Some(next) = out.selection_change {
            self.table_sync.apply_to_shell(state, next, &mut self.table_selection, true, false, |row| Self::target(computed, row));
        }
    }
}
