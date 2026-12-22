//! Clean Up Tracks and Vias dialog with preview list (T3.015, REQ_RTE_095, REQ_RTE_096,
//! UIG-092, UIG-100 to UIG-103).

use std::collections::HashSet;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use egui::{Align, Layout, Vec2};
use ticad_core::Snapshot;
use ticad_edit::cleanup::{
    cleanup_with_report, CleanupItem, CleanupItemKind, CleanupOptions, CleanupReason, CleanupScope,
};
use ticad_edit::view::ViewportSize;
use ticad_engine::command::{Params, Value};
use ticad_model::numeric::LengthUnit;

use crate::app::ShellState;
use crate::tr;
use crate::widgets::format_length_readout;
use crate::widgets::item_table::{
    CellValue, ColumnKind, ItemTable, ItemTableState, RowId, TableColumn, TableModel, TableRow,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScopeKind {
    Board,
    Net,
    NetClass,
    Layer,
    Selection,
}

impl ScopeKind {
    fn as_param(self) -> &'static str {
        match self {
            Self::Board => "board",
            Self::Net => "net",
            Self::NetClass => "net_class",
            Self::Layer => "layer",
            Self::Selection => "selection",
        }
    }

    fn needs_target(self) -> bool {
        matches!(self, Self::Net | Self::NetClass | Self::Layer)
    }
}

struct ComputeRequest {
    request_gen: u64,
    snapshot: Arc<Snapshot>,
    scope: CleanupScope,
    options: CleanupOptions,
    ctx: egui::Context,
}

struct ComputeResult {
    request_gen: u64,
    snap_rev: u64,
    items: Vec<CleanupItem>,
}

#[derive(Default)]
struct WorkerQueue {
    pending: Option<ComputeRequest>,
    shutdown: bool,
}

struct CleanupWorker {
    queue: Arc<(Mutex<WorkerQueue>, Condvar)>,
    active_gen: Arc<AtomicU64>,
    rx: Receiver<ComputeResult>,
    thread: Option<JoinHandle<()>>,
}

impl fmt::Debug for CleanupWorker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CleanupWorker")
            .field("active_gen", &self.active_gen.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

impl CleanupWorker {
    fn new() -> Self {
        let queue = Arc::new((Mutex::new(WorkerQueue::default()), Condvar::new()));
        let active_gen = Arc::new(AtomicU64::new(0));
        let (tx, rx) = mpsc::channel();

        let q = Arc::clone(&queue);
        let gen_ref = Arc::clone(&active_gen);
        let thread = std::thread::spawn(move || {
            let (lock, cvar) = &*q;
            loop {
                let req = {
                    let mut guard = lock.lock().unwrap();
                    while guard.pending.is_none() && !guard.shutdown {
                        guard = cvar.wait(guard).unwrap();
                    }
                    if guard.shutdown {
                        return;
                    }
                    guard.pending.take()
                };
                let Some(req) = req else {
                    continue;
                };
                if gen_ref.load(Ordering::Relaxed) != req.request_gen {
                    continue;
                }
                let report = cleanup_with_report(&req.snapshot, &req.scope, &req.options);
                if gen_ref.load(Ordering::Relaxed) != req.request_gen {
                    continue;
                }
                let _ = tx.send(ComputeResult {
                    request_gen: req.request_gen,
                    snap_rev: req.snapshot.rev,
                    items: report.items,
                });
                req.ctx.request_repaint();
            }
        });

        Self {
            queue,
            active_gen,
            rx,
            thread: Some(thread),
        }
    }

    fn submit(
        &self,
        snapshot: Arc<Snapshot>,
        scope: CleanupScope,
        options: CleanupOptions,
        ctx: egui::Context,
    ) -> u64 {
        let request_gen = self.active_gen.fetch_add(1, Ordering::Relaxed) + 1;
        let (lock, cvar) = &*self.queue;
        {
            let mut guard = lock.lock().unwrap();
            guard.pending = Some(ComputeRequest {
                request_gen,
                snapshot,
                scope,
                options,
                ctx,
            });
        }
        cvar.notify_one();
        request_gen
    }

    fn cancel(&self) {
        self.active_gen.fetch_add(1, Ordering::Relaxed);
        let (lock, _) = &*self.queue;
        if let Ok(mut guard) = lock.lock() {
            guard.pending = None;
        }
    }

    fn poll(&self, expected_gen: u64) -> Option<ComputeResult> {
        let mut latest = None;
        loop {
            match self.rx.try_recv() {
                Ok(res) if res.request_gen == expected_gen => latest = Some(res),
                Ok(_) => {}
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        latest
    }
}

impl Drop for CleanupWorker {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.queue;
        if let Ok(mut guard) = lock.lock() {
            guard.shutdown = true;
        }
        cvar.notify_all();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Modal/non-modal dialog for previewing and applying track and via cleanup.
#[derive(Debug)]
pub struct CleanupDialog {
    open: bool,
    scope: ScopeKind,
    target: String,
    options: CleanupOptions,
    last_snap_rev: Option<u64>,
    last_selection: Vec<String>,
    previewed_selection_uuids: Vec<String>,
    last_unit: LengthUnit,
    dirty: bool,
    busy: bool,
    pending_gen: Option<u64>,
    worker: CleanupWorker,
    items: Vec<CleanupItem>,
    model: TableModel,
    table_state: ItemTableState,
    selected_rows: HashSet<RowId>,
}

impl Default for CleanupDialog {
    fn default() -> Self {
        Self::new()
    }
}

impl CleanupDialog {
    pub fn new() -> Self {
        Self {
            open: false,
            scope: ScopeKind::Board,
            target: String::new(),
            options: CleanupOptions::default(),
            last_snap_rev: None,
            last_selection: Vec::new(),
            previewed_selection_uuids: Vec::new(),
            last_unit: LengthUnit::Mm,
            dirty: true,
            busy: false,
            pending_gen: None,
            worker: CleanupWorker::new(),
            items: Vec::new(),
            model: TableModel::default(),
            table_state: ItemTableState::new(egui::Id::unique("cleanup_dialog_table")),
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
        self.busy = false;
        self.pending_gen = None;
        self.worker.cancel();
    }

    fn resolve_scope(&self, state: &ShellState) -> Option<CleanupScope> {
        let snap = state.snapshot.as_ref()?;
        let target = self.target.trim();
        match self.scope {
            ScopeKind::Board => Some(CleanupScope::Board),
            ScopeKind::Net => snap.board.net(target).map(CleanupScope::Net),
            ScopeKind::NetClass => {
                if !target.is_empty()
                    && snap
                        .board
                        .rules
                        .netclasses()
                        .iter()
                        .any(|nc| nc.name == target)
                {
                    Some(CleanupScope::NetClass(target.to_owned()))
                } else {
                    None
                }
            }
            ScopeKind::Layer => snap.board.layer_by_name(target).map(CleanupScope::Layer),
            ScopeKind::Selection => {
                let uuids = state.editor.selection.items().to_vec();
                Some(CleanupScope::Selection(uuids))
            }
        }
    }

    fn active_unit(state: &ShellState) -> LengthUnit {
        state
            .units_handle
            .as_ref()
            .map_or(LengthUnit::Mm, |u| u.get().unit)
    }

    fn refresh_preview(&mut self, ctx: &egui::Context, state: &ShellState) {
        let unit = Self::active_unit(state);

        if let Some(expected_gen) = self.pending_gen
            && let Some(res) = self.worker.poll(expected_gen)
        {
            self.pending_gen = None;
            self.busy = false;
            self.last_snap_rev = Some(res.snap_rev);
            self.last_unit = unit;
            self.items = res.items;
            self.selected_rows.clear();
            self.rebuild_model(res.snap_rev, unit);
        }

        if self.scope == ScopeKind::Selection
            && state.editor.selection.items() != self.last_selection.as_slice()
        {
            self.dirty = true;
        }

        let snap_rev = state.snapshot.as_ref().map(|s| s.rev);
        if self.dirty || self.last_snap_rev != snap_rev {
            self.last_snap_rev = snap_rev;
            self.dirty = false;
            self.last_unit = unit;
            self.last_selection = if self.scope == ScopeKind::Selection {
                state.editor.selection.items().to_vec()
            } else {
                Vec::new()
            };

            match (state.snapshot.as_ref(), self.resolve_scope(state)) {
                (Some(snap), Some(scope)) => {
                    if let CleanupScope::Selection(ref uuids) = scope {
                        self.previewed_selection_uuids = uuids.clone();
                    } else {
                        self.previewed_selection_uuids.clear();
                    }
                    let req_gen = self.worker.submit(
                        Arc::clone(snap),
                        scope,
                        self.options.clone(),
                        ctx.clone(),
                    );
                    self.pending_gen = Some(req_gen);
                    self.busy = true;
                }
                _ => {
                    self.worker.cancel();
                    self.pending_gen = None;
                    self.busy = false;
                    self.previewed_selection_uuids.clear();
                    self.items.clear();
                    self.selected_rows.clear();
                    self.rebuild_model(snap_rev.unwrap_or(0), unit);
                }
            }
        } else if self.last_unit != unit {
            self.last_unit = unit;
            self.rebuild_model(snap_rev.unwrap_or(0), unit);
        }
    }

    fn reason_label(reason: CleanupReason) -> String {
        match reason {
            CleanupReason::SingleLayerVia => tr!(
                "dialog-cleanup-reason-single-layer-via",
                context: "Cleanup reason: Single-layer via"
            ),
            CleanupReason::DanglingTrack => tr!(
                "dialog-cleanup-reason-dangling-track",
                context: "Cleanup reason: Dangling track"
            ),
            CleanupReason::TrackInsidePad => tr!(
                "dialog-cleanup-reason-track-inside-pad",
                context: "Cleanup reason: Track inside pad"
            ),
            CleanupReason::DuplicateSegment => tr!(
                "dialog-cleanup-reason-duplicate-segment",
                context: "Cleanup reason: Duplicate segment"
            ),
            CleanupReason::ZeroLengthSegment => tr!(
                "dialog-cleanup-reason-zero-length-segment",
                context: "Cleanup reason: Zero-length segment"
            ),
            CleanupReason::CollinearMerge => tr!(
                "dialog-cleanup-reason-collinear-merge",
                context: "Cleanup reason: Collinear merge"
            ),
            CleanupReason::ShortingNets => tr!(
                "dialog-cleanup-reason-shorting-nets",
                context: "Cleanup reason: Shorting nets"
            ),
        }
    }

    fn item_summary(item: &CleanupItem, unit: LengthUnit) -> String {
        match item.kind {
            CleanupItemKind::Track => {
                let (a, b) = item.endpoints;
                tr!(
                    "dialog-cleanup-item-track",
                    x1 = format_length_readout(a.x, unit),
                    y1 = format_length_readout(a.y, unit),
                    x2 = format_length_readout(b.x, unit),
                    y2 = format_length_readout(b.y, unit),
                )
            }
            CleanupItemKind::Via => {
                let (pos, _) = item.endpoints;
                tr!(
                    "dialog-cleanup-item-via",
                    x = format_length_readout(pos.x, unit),
                    y = format_length_readout(pos.y, unit),
                )
            }
        }
    }

    fn rebuild_model(&mut self, version: u64, unit: LengthUnit) {
        let columns = vec![
            TableColumn {
                id: "item".into(),
                title: tr!("dialog-cleanup-col-item", context: "Cleanup table Item column"),
                unit: None,
                kind: ColumnKind::Text,
                editable: false,
                default_width: 240.0,
            },
            TableColumn {
                id: "reason".into(),
                title: tr!("dialog-cleanup-col-reason", context: "Cleanup table Reason column"),
                unit: None,
                kind: ColumnKind::Text,
                editable: false,
                default_width: 170.0,
            },
            TableColumn {
                id: "net".into(),
                title: tr!("dialog-cleanup-col-net", context: "Cleanup table Net column"),
                unit: None,
                kind: ColumnKind::Text,
                editable: false,
                default_width: 100.0,
            },
            TableColumn {
                id: "layer".into(),
                title: tr!("dialog-cleanup-col-layer", context: "Cleanup table Layer column"),
                unit: None,
                kind: ColumnKind::Text,
                editable: false,
                default_width: 90.0,
            },
        ];

        let rows = self
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| TableRow {
                id: i as RowId,
                cells: vec![
                    CellValue::Text(Self::item_summary(item, unit)),
                    CellValue::Text(Self::reason_label(item.reason)),
                    CellValue::Text(item.net.clone()),
                    CellValue::Text(item.layer.clone()),
                ],
                editable_cells: None,
            })
            .collect();

        self.model = TableModel {
            version,
            columns,
            rows,
            empty_message: tr!("dialog-cleanup-empty", context: "Empty cleanup preview table message"),
        };
    }

    fn frame_row(&self, state: &mut ShellState, row_id: RowId) {
        let Some(item) = self.items.get(row_id as usize) else {
            return;
        };
        let viewport = state
            .view_handle
            .as_ref()
            .map(|vh| vh.context().0)
            .filter(|vp| vp.width > 0.0 && vp.height > 0.0)
            .unwrap_or_else(|| ViewportSize::new(1280.0, 800.0));
        state.editor.view = state.editor.view.fit_rect(item.bounds, viewport, 0.25);
        if let Some(vh) = &state.view_handle {
            state.last_view_rev = vh.set_state(state.editor.view.clone());
        }
    }

    fn build_params(&self) -> Params {
        let target = match self.scope {
            ScopeKind::Board => String::new(),
            ScopeKind::Selection => self.previewed_selection_uuids.join(","),
            ScopeKind::Net | ScopeKind::NetClass | ScopeKind::Layer => {
                self.target.trim().to_owned()
            }
        };
        Params::new()
            .text("scope", self.scope.as_param())
            .text("target", &target)
            .with("preview", Value::Bool(false))
            .with(
                "single_layer_vias",
                Value::Bool(self.options.remove_single_layer_vias),
            )
            .with(
                "dangling_tracks",
                Value::Bool(self.options.remove_dangling_tracks),
            )
            .with(
                "tracks_inside_pads",
                Value::Bool(self.options.remove_tracks_inside_pads),
            )
            .with(
                "duplicates_and_zero",
                Value::Bool(self.options.remove_duplicate_and_zero_length),
            )
            .with("collinear", Value::Bool(self.options.merge_collinear))
            .with(
                "shorting_tracks",
                Value::Bool(self.options.remove_shorting_tracks),
            )
    }

    pub fn draw(&mut self, ctx: &egui::Context, state: &mut ShellState) {
        if !self.open {
            return;
        }
        self.refresh_preview(ctx, state);

        let title = tr!("dialog-cleanup-title", context: "Clean Up Tracks and Vias dialog title");
        let mut open = self.open;
        let mut close_clicked = false;
        let mut apply_clicked = false;
        let mut frame_target: Option<RowId> = None;

        let tokens = state.ui_tokens.clone();
        let bounds = state.dialog_bounds.unwrap_or_else(|| ctx.content_rect());
        let avail = (bounds.size() - Vec2::splat(40.0)).max(Vec2::splat(200.0));
        let default_sz = Vec2::new(680.0_f32.min(avail.x), 520.0_f32.min(avail.y));

        egui::Window::new(title)
            .id(egui::Id::unique("dialog_cleanup"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .constrain_to(bounds)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .default_size(default_sz)
            .min_size(Vec2::new(480.0_f32.min(avail.x), 360.0_f32.min(avail.y)))
            .max_size(avail)
            .show(ctx, |ui| {
                // Scope and target filter row.
                ui.horizontal(|ui| {
                    ui.label(tr!("dialog-cleanup-scope-label", context: "Cleanup scope label"));
                    let scope_label = match self.scope {
                        ScopeKind::Board => tr!("dialog-cleanup-scope-board", context: "Cleanup scope: Entire Board"),
                        ScopeKind::Net => tr!("dialog-cleanup-scope-net", context: "Cleanup scope: Net"),
                        ScopeKind::NetClass => tr!("dialog-cleanup-scope-net-class", context: "Cleanup scope: Net Class"),
                        ScopeKind::Layer => tr!("dialog-cleanup-scope-layer", context: "Cleanup scope: Layer"),
                        ScopeKind::Selection => tr!("dialog-cleanup-scope-selection", context: "Cleanup scope: Selection"),
                    };
                    egui::ComboBox::from_id_salt("cleanup_scope_combo")
                        .selected_text(scope_label)
                        .show_ui(ui, |ui| {
                            for (kind, text) in [
                                (ScopeKind::Board, tr!("dialog-cleanup-scope-board", context: "Cleanup scope: Entire Board")),
                                (ScopeKind::Net, tr!("dialog-cleanup-scope-net", context: "Cleanup scope: Net")),
                                (ScopeKind::NetClass, tr!("dialog-cleanup-scope-net-class", context: "Cleanup scope: Net Class")),
                                (ScopeKind::Layer, tr!("dialog-cleanup-scope-layer", context: "Cleanup scope: Layer")),
                                (ScopeKind::Selection, tr!("dialog-cleanup-scope-selection", context: "Cleanup scope: Selection")),
                            ] {
                                if ui.selectable_value(&mut self.scope, kind, text).changed() {
                                    self.dirty = true;
                                }
                            }
                        });

                    if self.scope.needs_target() {
                        ui.label(tr!("dialog-cleanup-target-label", context: "Cleanup target label"));
                        if ui.text_edit_singleline(&mut self.target).changed() {
                            self.dirty = true;
                        }
                    }
                });

                ui.add_space(tokens.space_s);

                // Cleanup rule checkboxes.
                ui.horizontal_wrapped(|ui| {
                    let mut changed = false;
                    changed |= ui
                        .checkbox(
                            &mut self.options.remove_single_layer_vias,
                            tr!("dialog-cleanup-opt-single-layer-vias", context: "Cleanup option: Single-layer vias"),
                        )
                        .changed();
                    changed |= ui
                        .checkbox(
                            &mut self.options.remove_dangling_tracks,
                            tr!("dialog-cleanup-opt-dangling-tracks", context: "Cleanup option: Dangling tracks"),
                        )
                        .changed();
                    changed |= ui
                        .checkbox(
                            &mut self.options.remove_tracks_inside_pads,
                            tr!("dialog-cleanup-opt-tracks-inside-pads", context: "Cleanup option: Tracks inside pads"),
                        )
                        .changed();
                    changed |= ui
                        .checkbox(
                            &mut self.options.remove_duplicate_and_zero_length,
                            tr!("dialog-cleanup-opt-duplicates", context: "Cleanup option: Duplicate and zero-length segments"),
                        )
                        .changed();
                    changed |= ui
                        .checkbox(
                            &mut self.options.merge_collinear,
                            tr!("dialog-cleanup-opt-collinear", context: "Cleanup option: Merge collinear segments"),
                        )
                        .changed();
                    changed |= ui
                        .checkbox(
                            &mut self.options.remove_shorting_tracks,
                            tr!("dialog-cleanup-opt-shorts", context: "Cleanup option: Shorting tracks"),
                        )
                        .changed();
                    if changed {
                        self.dirty = true;
                    }
                });

                ui.add_space(tokens.space_s);

                // Preview table (UIG-100..103).
                let table_h = (ui.available_height() - 48.0).max(140.0);
                let out = ui
                    .allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), table_h),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ItemTable::show(
                                ui,
                                &tokens,
                                &self.model,
                                &mut self.table_state,
                                &self.selected_rows,
                            )
                        },
                    )
                    .inner;

                if let Some(new_sel) = out.selection_change {
                    frame_target = new_sel.iter().next().copied();
                    self.selected_rows = new_sel;
                } else if let Some(activated) = out.activated_row {
                    self.selected_rows.clear();
                    self.selected_rows.insert(activated);
                    frame_target = Some(activated);
                }

                ui.add_space(tokens.space_s);

                // Footer: count/busy + Close + Clean Up (UIG-092: confirming button names the action).
                ui.horizontal(|ui| {
                    if self.busy {
                        ui.spinner();
                        ui.label(tr!(
                            "dialog-cleanup-computing",
                            context: "Cleanup preview computing status"
                        ));
                    } else {
                        let count_str = tr!(
                            "dialog-cleanup-count",
                            count = self.items.len() as i64,
                        );
                        ui.label(count_str);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let apply_lbl =
                            tr!("dialog-cleanup-action", context: "Clean Up confirming button");
                        if ui
                            .add_enabled(
                                !self.busy && !self.items.is_empty(),
                                egui::Button::new(apply_lbl),
                            )
                            .clicked()
                        {
                            apply_clicked = true;
                        }
                        let close_lbl =
                            tr!("dialog-cleanup-close", context: "Cleanup dialog close button");
                        if ui.button(close_lbl).clicked() {
                            close_clicked = true;
                        }
                    });
                });
            });

        if let Some(row_id) = frame_target {
            self.frame_row(state, row_id);
        }

        if apply_clicked {
            let cur_rev = state.snapshot.as_ref().map(|s| s.rev);
            if self.busy || cur_rev != self.last_snap_rev {
                self.dirty = true;
            } else {
                let mut params = self.build_params();
                if let Some(rev) = self.last_snap_rev {
                    params = params.with("expected_rev", Value::Int(rev as i64));
                }
                state.handle.invoke("route.cleanup", params);
                self.close();
            }
        } else {
            let keep_open = open && !close_clicked;
            if !keep_open {
                self.close();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticad_model::{Point, Rect};

    #[test]
    fn build_params_clears_target_for_board_and_uses_previewed_uuids_for_selection() {
        let mut dlg = CleanupDialog::new();
        dlg.scope = ScopeKind::Net;
        dlg.target = "GND".into();
        let p_net = dlg.build_params();
        assert_eq!(p_net.str("scope"), Some("net"));
        assert_eq!(p_net.str("target"), Some("GND"));

        // Switching to Board must not send leftover "GND" target.
        dlg.scope = ScopeKind::Board;
        let p_board = dlg.build_params();
        assert_eq!(p_board.str("scope"), Some("board"));
        assert_eq!(p_board.str("target"), Some(""));

        // Switching to Selection must send previewed_selection_uuids, not "GND".
        dlg.scope = ScopeKind::Selection;
        dlg.previewed_selection_uuids = vec!["uuid-1".into(), "uuid-2".into()];
        let p_sel = dlg.build_params();
        assert_eq!(p_sel.str("scope"), Some("selection"));
        assert_eq!(p_sel.str("target"), Some("uuid-1,uuid-2"));
    }

    #[test]
    fn item_summary_respects_display_units() {
        let item = CleanupItem {
            uuid: "t1".into(),
            kind: CleanupItemKind::Track,
            reason: CleanupReason::DanglingTrack,
            layer: "F.Cu".into(),
            net: "SIG".into(),
            bounds: Rect::from_points(Point::new(0, 0), Point::new(25_400_000, 0)),
            endpoints: (Point::new(0, 0), Point::new(25_400_000, 0)),
            summary: String::new(),
        };
        let mm = CleanupDialog::item_summary(&item, LengthUnit::Mm);
        let inch = CleanupDialog::item_summary(&item, LengthUnit::In);
        assert!(mm.contains("25.4"), "expected mm value in {mm}");
        assert!(inch.contains("1.0"), "expected inch value in {inch}");
        assert_ne!(mm, inch);
    }
}
