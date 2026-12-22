//! Dockable Unplaced Components panel: virtualised, sortable [`ItemTable`] listing components
//! outside the board outline or never moved since they were added, with bidirectional selection
//! sync (T3.026, REQ_BRD_210, ARCH_PLACE_002, UIG-101, UIG-103, UIG-107).

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use egui::RichText;
use ticad_core::Snapshot;
use ticad_engine::place_auto::unplaced::unplaced_components;

use crate::app::{Shell, ShellState};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tr;
use crate::widgets::{
    CellValue, ColumnKind, ItemTable, ItemTableState, RowId, TableColumn, TableModel, TableRow,
    TableRowTarget, TableSync,
};

/// Stable panel identifier used in saved layouts, workspace presets, and `panel.show unplaced` (UIG-021).
pub const PANEL_ID: &str = "unplaced";

#[derive(Clone, PartialEq, Eq)]
struct UnplacedKey {
    snapshot_rev: u64,
    board_ptr: usize,
    locale: String,
}

#[derive(Clone)]
struct ComputedUnplaced {
    model: TableModel,
    uuids: Vec<String>,
}

fn col_text(id: &str, title: String, default_width: f32) -> TableColumn {
    TableColumn {
        id: id.to_owned(),
        title,
        unit: None,
        kind: ColumnKind::Text,
        editable: false,
        default_width,
    }
}

pub fn build_unplaced_model(snapshot: &Snapshot, version: u64) -> (TableModel, Vec<String>) {
    let entries = unplaced_components(&snapshot.board, None);
    let mut uuids = Vec::with_capacity(entries.len());
    let mut rows = Vec::with_capacity(entries.len());
    for (idx, entry) in entries.into_iter().enumerate() {
        uuids.push(entry.uuid);
        rows.push(TableRow {
            id: idx as RowId,
            cells: vec![
                CellValue::Text(entry.reference),
                CellValue::Text(entry.value),
                CellValue::Text(entry.footprint),
                CellValue::Text(entry.sheet),
            ],
            editable_cells: None,
        });
    }
    let model = TableModel {
        version,
        columns: vec![
            col_text("reference", tr!("unplaced-col-reference"), 90.0),
            col_text("value", tr!("unplaced-col-value"), 110.0),
            col_text("footprint", tr!("unplaced-col-footprint"), 180.0),
            col_text("sheet", tr!("unplaced-col-sheet"), 120.0),
        ],
        rows,
        empty_message: tr!("unplaced-empty"),
    };
    (model, uuids)
}

struct WorkerState {
    latest: Option<(UnplacedKey, Arc<Snapshot>, u64)>,
    shutdown: bool,
}

struct UnplacedWorker {
    state: Arc<(Mutex<WorkerState>, Condvar)>,
    rx: Receiver<(UnplacedKey, ComputedUnplaced)>,
    handle: Option<JoinHandle<()>>,
    next_version: AtomicU64,
}

impl UnplacedWorker {
    fn new() -> Self {
        let state = Arc::new((
            Mutex::new(WorkerState {
                latest: None,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let worker_state = Arc::clone(&state);
        let (tx, rx) = mpsc::channel();
        let handle = std::thread::Builder::new()
            .name("ticad-unplaced-panel".to_owned())
            .spawn(move || loop {
                let (key, snapshot, version) = {
                    let (lock, cvar) = &*worker_state;
                    let mut guard = lock.lock().unwrap();
                    loop {
                        if guard.shutdown {
                            return;
                        }
                        if let Some(job) = guard.latest.take() {
                            break job;
                        }
                        guard = cvar.wait(guard).unwrap();
                    }
                };
                let (model, uuids) = build_unplaced_model(&snapshot, version);
                if tx.send((key, ComputedUnplaced { model, uuids })).is_err() {
                    return;
                }
            })
            .ok();
        Self {
            state,
            rx,
            handle,
            next_version: AtomicU64::new(1),
        }
    }

    fn request(&self, key: UnplacedKey, snapshot: Arc<Snapshot>) {
        let version = self.next_version.fetch_add(1, Ordering::Relaxed);
        let (lock, cvar) = &*self.state;
        let mut guard = lock.lock().unwrap();
        guard.latest = Some((key, snapshot, version));
        cvar.notify_one();
    }

    fn poll(&self) -> Option<(UnplacedKey, ComputedUnplaced)> {
        let mut latest = None;
        while let Ok(res) = self.rx.try_recv() {
            latest = Some(res);
        }
        latest
    }
}

impl Drop for UnplacedWorker {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.state;
        {
            let mut guard = lock.lock().unwrap();
            guard.shutdown = true;
            cvar.notify_all();
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Dockable Unplaced Components panel (`REQ_BRD_210`).
pub struct UnplacedPanel {
    table_state: ItemTableState,
    table_selection: HashSet<RowId>,
    table_sync: TableSync,
    last_key: Option<UnplacedKey>,
    computed: Option<ComputedUnplaced>,
    worker: UnplacedWorker,
}

impl Default for UnplacedPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl UnplacedPanel {
    pub fn new() -> Self {
        Self {
            table_state: ItemTableState::new(egui::Id::unique("unplaced_panel_table")),
            table_selection: HashSet::new(),
            table_sync: TableSync::new(),
            last_key: None,
            computed: None,
            worker: UnplacedWorker::new(),
        }
    }

    /// Default placement: hidden on the trailing dock edge (shown by the `Placement` preset or `panel.show unplaced`).
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Trailing)
    }

    /// Register the Unplaced Components panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    fn target_for_row(computed: &ComputedUnplaced, row_id: RowId) -> Option<TableRowTarget> {
        computed
            .uuids
            .get(row_id as usize)
            .filter(|u| !u.is_empty())
            .map(|uuid| TableRowTarget::Object(uuid.clone()))
    }
}

impl Panel for UnplacedPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!("panel-unplaced-title")
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();
        let Some(snapshot) = state.snapshot.clone() else {
            let msg = tr!("panel-unplaced-no-board");
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(msg).color(tokens.fg_inactive));
            });
            return;
        };

        let key = UnplacedKey {
            snapshot_rev: snapshot.rev,
            board_ptr: Arc::as_ptr(&snapshot.board) as usize,
            locale: crate::i18n::locale(),
        };
        if self.last_key.as_ref() != Some(&key) {
            self.last_key = Some(key.clone());
            self.worker.request(key, snapshot);
        }
        if let Some((_, next)) = self.worker.poll() {
            self.computed = Some(next);
        }

        let Some(computed) = self.computed.as_ref() else {
            let msg = tr!("unplaced-loading");
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new(msg).color(tokens.fg_inactive));
            });
            return;
        };

        self.table_sync.sync_from_editor(
            &state.editor,
            &computed.model,
            &mut self.table_state,
            &mut self.table_selection,
            |row_id| Self::target_for_row(computed, row_id),
        );

        let out = ItemTable::show(
            ui,
            &tokens,
            &computed.model,
            &mut self.table_state,
            &self.table_selection,
        );

        if let Some(next_sel) = out.selection_change {
            self.table_sync.apply_to_shell(
                state,
                next_sel,
                &mut self.table_selection,
                true,
                false,
                |row_id| Self::target_for_row(computed, row_id),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticad_core::Snapshot;
    use ticad_model::board::{Graphic, GraphicGeom, NetId, Shape};
    use ticad_model::footprint::{
        Attrs, Footprint, FootprintOverrides, Heights, MountType,
    };
    use ticad_model::layer::LayerId;
    use ticad_model::pad::MaskPaste;
    use ticad_model::units::Point;
    use ticad_model::Board;

    #[test]
    fn unplaced_panel_row_target_selects_component_uuid() {
        let mut board = Board::new();
        board.graphics.push(Graphic {
            geom: GraphicGeom::Simple(Shape::Rect {
                a: Point::mm(0.0, 0.0),
                b: Point::mm(80.0, 80.0),
            }),
            layer: LayerId::EDGE_CUTS,
            width: 150_000,
            filled: false,
            net: NetId::NONE,
            uuid: "outline".into(),
        });
        board.footprints.push(Footprint {
            lib_id: "Resistor_SMD:R_0603".into(),
            reference: "R1".into(),
            value: "10k".into(),
            pos: Point::mm(100.0, 20.0),
            angle: 0.0,
            layer: LayerId::F_CU,
            locked: false,
            pads: Vec::new(),
            graphics: Vec::new(),
            barcodes: Vec::new(),
            mask_paste: MaskPaste::default(),
            zones: Vec::new(),
            private_layers: Vec::new(),
            net_tie_groups: Vec::new(),
            jumper_groups: Vec::new(),
            attrs: Attrs {
                mount: MountType::Smd,
                ..Default::default()
            },
            description: String::new(),
            keywords: String::new(),
            datasheet: String::new(),
            fields: Vec::new(),
            component_class: Vec::new(),
            heights: Heights::default(),
            embed_orientation: None,
            overrides: FootprintOverrides::default(),
            sheet_path: "/Power/".into(),
            symbol_path: String::new(),
            uuid: "uuid_r1".into(),
        });
        let snap = Snapshot::new(1, Arc::new(board));
        let (model, uuids) = build_unplaced_model(&snap, 1);
        assert_eq!(model.rows.len(), 1);
        assert_eq!(model.columns.len(), 4);
        let computed = ComputedUnplaced { model, uuids };
        assert_eq!(
            UnplacedPanel::target_for_row(&computed, 0),
            Some(TableRowTarget::Object("uuid_r1".to_owned()))
        );
    }
}
