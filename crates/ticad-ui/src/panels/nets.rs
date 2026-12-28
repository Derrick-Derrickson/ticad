//! Dockable Nets panel (net inspector): per-net statistics with off-UI-thread row
//! computation, virtualised sorting, filtering, and grouping by any column, net class,
//! design rule constraint, or user-defined name-pattern groups (T2.114, REQ_RUL_177,
//! ARCH_UI_010, REQ_UI_103). The counts, lengths and delay come from the net metrics (see
//! [`crate::panels::net_stats`], T3.053, REQ_UI_102).

use std::collections::{BTreeSet, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use egui::RichText;
use ticad_core::Snapshot;
use ticad_edit::inspect_report::format_length_readout;
use ticad_edit::net_rows::{
    build_net_rows, match_user_group, NetColumn, NetRow, UserNetGroup, NET_CONSTRAINT_KINDS,
};
use ticad_model::numeric::LengthUnit;
use ticad_model::{LayerId, NetId};
use ticad_rules::model::RuleKind;
use ticad_signal::NetMetrics;

use crate::app::{Shell, ShellState};
use crate::panels::net_stats::{self, NetStat, NetStatsCache};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tokens::Tokens;
use crate::tr;
use crate::widgets::{
    CellValue, ColumnKind, ItemTable, ItemTableState, RowId, SortSpec, TableColumn, TableModel,
    TableRow, TableRowTarget, TableSync,
};

/// Stable panel identifier used in saved layouts and `panel.show nets` (UIG-021).
pub const PANEL_ID: &str = "nets";

/// Grouping mode for the Nets panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum NetsGroupMode {
    #[default]
    None,
    Column(NetColumn),
    NetClass,
    Constraint(RuleKind),
    UserGroups,
    /// By one of the net statistics columns.
    Stat(NetStat),
}

impl NetsGroupMode {
    /// Identifier of the table column whose values form the groups.
    fn column_id(&self) -> Option<String> {
        let id = match self {
            Self::None => return None,
            Self::Column(NetColumn::Name) => "name",
            Self::Column(NetColumn::NetClass) | Self::NetClass => "net_class",
            Self::Column(NetColumn::PadCount) => "pads",
            Self::Column(NetColumn::ViaCount) => "vias",
            Self::Column(NetColumn::RoutedLength) => "routed_length",
            Self::Column(NetColumn::UnroutedCount) => "unrouted",
            Self::Constraint(_) | Self::UserGroups => "group_key",
            Self::Stat(stat) => return Some(stat.column_id()),
        };
        Some(id.to_owned())
    }

    /// Index of that column in `model`, if the model holds it.
    fn column_in(&self, model: &TableModel) -> Option<usize> {
        let id = self.column_id()?;
        model.columns.iter().position(|c| c.id == id)
    }
}

#[derive(Clone, PartialEq, Eq)]
struct NetsKey {
    snapshot_rev: u64,
    board_ptr: usize,
    conn_ptr: Option<usize>,
    unit: LengthUnit,
    group_mode: NetsGroupMode,
    user_groups: Vec<UserNetGroup>,
    net_class_filter: Option<String>,
    user_group_filter: Option<String>,
    shown_layers: BTreeSet<LayerId>,
    locale: String,
}

#[derive(Clone)]
struct ComputedNets {
    model: Arc<TableModel>,
    available_classes: Vec<String>,
    copper_layers: Vec<(LayerId, String)>,
}

struct ComputeRequest {
    request_gen: u64,
    snapshot: Arc<Snapshot>,
    unit: LengthUnit,
    group_mode: NetsGroupMode,
    user_groups: Vec<UserNetGroup>,
    net_class_filter: Option<String>,
    user_group_filter: Option<String>,
    shown_layers: BTreeSet<LayerId>,
    version: u64,
    ctx: egui::Context,
}

struct ComputeResult {
    request_gen: u64,
    computed: ComputedNets,
}

#[derive(Default)]
struct WorkerQueue {
    pending: Option<ComputeRequest>,
    shutdown: bool,
}

struct NetsWorker {
    queue: Arc<(Mutex<WorkerQueue>, Condvar)>,
    active_gen: Arc<AtomicU64>,
    rx: Receiver<ComputeResult>,
    thread: Option<JoinHandle<()>>,
}

impl NetsWorker {
    fn new() -> Self {
        let queue = Arc::new((Mutex::new(WorkerQueue::default()), Condvar::new()));
        let active_gen = Arc::new(AtomicU64::new(0));
        let (tx, rx) = mpsc::channel();

        let q = Arc::clone(&queue);
        let gen_ref = Arc::clone(&active_gen);
        let thread = std::thread::spawn(move || {
            let (lock, cvar) = &*q;
            let mut stats = NetStatsCache::default();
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
                let computed = build_nets_table(&req, &mut stats);
                if gen_ref.load(Ordering::Relaxed) != req.request_gen {
                    continue;
                }
                let _ = tx.send(ComputeResult {
                    request_gen: req.request_gen,
                    computed,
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

    #[allow(clippy::too_many_arguments)]
    fn submit(
        &self,
        snapshot: Arc<Snapshot>,
        unit: LengthUnit,
        group_mode: NetsGroupMode,
        user_groups: Vec<UserNetGroup>,
        net_class_filter: Option<String>,
        user_group_filter: Option<String>,
        shown_layers: BTreeSet<LayerId>,
        version: u64,
        ctx: egui::Context,
    ) -> u64 {
        let request_gen = self.active_gen.fetch_add(1, Ordering::Relaxed) + 1;
        let (lock, cvar) = &*self.queue;
        {
            let mut guard = lock.lock().unwrap();
            guard.pending = Some(ComputeRequest {
                request_gen,
                snapshot,
                unit,
                group_mode,
                user_groups,
                net_class_filter,
                user_group_filter,
                shown_layers,
                version,
                ctx,
            });
        }
        cvar.notify_one();
        request_gen
    }

    fn poll(&self, expected_gen: u64) -> Option<ComputedNets> {
        let mut latest = None;
        loop {
            match self.rx.try_recv() {
                Ok(res) if res.request_gen == expected_gen => latest = Some(res.computed),
                Ok(_) => {}
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        latest
    }
}

impl Drop for NetsWorker {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.queue;
        {
            let mut guard = lock.lock().unwrap();
            guard.shutdown = true;
        }
        cvar.notify_all();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

pub(crate) fn unit_label(unit: LengthUnit) -> &'static str {
    match unit {
        LengthUnit::Mm => "mm",
        LengthUnit::Mil => "mil",
        LengthUnit::In => "in",
        LengthUnit::Um => "µm",
    }
}

pub(crate) fn nm_to_unit_f64(nm: i64, unit: LengthUnit) -> f64 {
    match unit {
        LengthUnit::Mm => nm as f64 / 1_000_000.0,
        LengthUnit::Mil => nm as f64 / 25_400.0,
        LengthUnit::In => nm as f64 / 25_400_000.0,
        LengthUnit::Um => nm as f64 / 1_000.0,
    }
}

fn build_nets_table(req: &ComputeRequest, stats: &mut NetStatsCache) -> ComputedNets {
    let constraint = match &req.group_mode {
        NetsGroupMode::Constraint(kind) => Some(kind),
        _ => None,
    };
    let mut net_rows = build_net_rows(
        &req.snapshot.board,
        req.snapshot.resolved_connectivity(),
        constraint,
        req.unit,
    );
    let metrics = stats.metrics(&req.snapshot);
    for r in &mut net_rows {
        if let Some(m) = metrics.get(r.net_id) {
            net_stats::apply_metrics(r, m);
        }
    }
    let copper_layers = net_stats::copper_layers(&req.snapshot.board);
    let stat_columns = net_stats::stat_columns(&copper_layers, &req.shown_layers);

    let mut class_set = BTreeSet::new();
    for r in &net_rows {
        class_set.insert(r.net_class.clone());
    }
    let available_classes: Vec<String> = class_set.into_iter().collect();

    let mut columns = vec![
        TableColumn {
            id: "name".into(),
            title: tr!("nets-col-name", context: "Net name column header in Nets panel"),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 150.0,
        },
        TableColumn {
            id: "net_class".into(),
            title: tr!("nets-col-class", context: "Net class column header in Nets panel"),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 110.0,
        },
        TableColumn {
            id: "pads".into(),
            title: tr!("nets-col-pads", context: "Pad count column header in Nets panel"),
            unit: None,
            kind: ColumnKind::Number,
            editable: false,
            default_width: 65.0,
        },
        TableColumn {
            id: "vias".into(),
            title: tr!("nets-col-vias", context: "Via count column header in Nets panel"),
            unit: None,
            kind: ColumnKind::Number,
            editable: false,
            default_width: 65.0,
        },
        TableColumn {
            id: "routed_length".into(),
            title: tr!("nets-col-routed-length", context: "Routed length column header in Nets panel"),
            unit: Some(unit_label(req.unit).to_owned()),
            kind: ColumnKind::Number,
            editable: false,
            default_width: 110.0,
        },
        TableColumn {
            id: "unrouted".into(),
            title: tr!("nets-col-unrouted", context: "Unrouted count column header in Nets panel"),
            unit: None,
            kind: ColumnKind::Number,
            editable: false,
            default_width: 80.0,
        },
    ];
    columns.extend(
        stat_columns
            .iter()
            .map(|stat| stat.table_column(&copper_layers, req.unit)),
    );

    let has_extra_group_col = matches!(
        req.group_mode,
        NetsGroupMode::Constraint(_) | NetsGroupMode::UserGroups
    );
    if has_extra_group_col {
        let title = match &req.group_mode {
            NetsGroupMode::Constraint(kind) => constraint_label(kind),
            NetsGroupMode::UserGroups => {
                tr!("nets-col-user-group", context: "User group column header in Nets panel")
            }
            _ => String::new(),
        };
        columns.push(TableColumn {
            id: "group_key".into(),
            title,
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 120.0,
        });
    }

    let rows: Vec<TableRow> = net_rows
        .iter()
        .filter(|r| {
            if let Some(nc) = &req.net_class_filter
                && !r.net_class.eq_ignore_ascii_case(nc)
            {
                return false;
            }
            if let Some(ug) = &req.user_group_filter
                && !match_user_group(&r.name, &req.user_groups).eq_ignore_ascii_case(ug)
            {
                return false;
            }
            true
        })
        .map(|r| {
            let no_metrics = NetMetrics::default();
            let m = metrics.get(r.net_id).unwrap_or(&no_metrics);
            let stat_cells = stat_columns.iter().map(|stat| stat.cell(m, req.unit));
            row_to_table_row(r, stat_cells, req.unit, &req.group_mode, &req.user_groups)
        })
        .collect();

    let empty_message = if net_rows.is_empty() {
        tr!("nets-panel-no-nets", context: "Placeholder when the open board has no nets")
    } else {
        tr!("nets-panel-no-matches", context: "Placeholder when filters match no nets")
    };

    ComputedNets {
        model: Arc::new(TableModel {
            version: req.version,
            columns,
            rows,
            empty_message,
        }),
        available_classes,
        copper_layers,
    }
}

fn row_to_table_row(
    r: &NetRow,
    stat_cells: impl Iterator<Item = CellValue>,
    unit: LengthUnit,
    group_mode: &NetsGroupMode,
    user_groups: &[UserNetGroup],
) -> TableRow {
    let mut cells = vec![
        CellValue::Text(r.name.clone()),
        CellValue::Text(r.net_class.clone()),
        CellValue::Number {
            value: r.pad_count as f64,
            display: r.pad_count.to_string(),
        },
        CellValue::Number {
            value: r.via_count as f64,
            display: r.via_count.to_string(),
        },
        CellValue::Number {
            value: nm_to_unit_f64(r.routed_length_nm, unit),
            display: format_length_readout(r.routed_length_nm, unit),
        },
        CellValue::Number {
            value: r.unrouted_count as f64,
            display: r.unrouted_count.to_string(),
        },
    ];
    cells.extend(stat_cells);
    match group_mode {
        NetsGroupMode::Constraint(_) => {
            let text = r
                .constraint_value
                .clone()
                .unwrap_or_else(|| {
                tr!(
                    "nets-class-unconstrained",
                    context: "Fallback net class label when a net has no class assigned"
                )
            });
            cells.push(CellValue::Text(text));
        }
        NetsGroupMode::UserGroups => {
            let text = match_user_group(&r.name, user_groups).to_owned();
            cells.push(CellValue::Text(text));
        }
        _ => {}
    }
    TableRow {
        id: RowId::from(r.net_id.0),
        cells,
        editable_cells: None,
    }
}

fn constraint_label(kind: &RuleKind) -> String {
    match kind {
        RuleKind::Clearance => tr!("nets-constraint-clearance", context: "Clearance rule constraint"),
        RuleKind::TrackWidth => tr!("nets-constraint-track-width", context: "Track width rule constraint"),
        RuleKind::ViaDiameter => tr!("nets-constraint-via-diameter", context: "Via diameter rule constraint"),
        RuleKind::HoleSize => tr!("nets-constraint-hole-size", context: "Hole size rule constraint"),
        RuleKind::DiffPairWidth => tr!("nets-constraint-diff-width", context: "Diff pair width rule constraint"),
        RuleKind::DiffPairGap => tr!("nets-constraint-diff-gap", context: "Diff pair gap rule constraint"),
        RuleKind::Length => tr!("nets-constraint-length", context: "Length rule constraint"),
        RuleKind::Delay => tr!("nets-constraint-delay", context: "Delay rule constraint"),
        other => other.as_str().to_owned(),
    }
}

/// Dockable Nets panel (net inspector) with virtualised table, sorting, filtering, and grouping.
pub struct NetsPanel {
    table_state: ItemTableState,
    table_selection: HashSet<RowId>,
    table_sync: TableSync,
    worker: Option<NetsWorker>,
    cached_key: Option<NetsKey>,
    pending_gen: Option<u64>,
    model_version: u64,
    computed: Option<ComputedNets>,
    report_cache_key: Option<crate::panels::nets_actions::NetReportCacheKey>,
    group_mode: NetsGroupMode,
    selected_constraint: RuleKind,
    user_groups: Vec<UserNetGroup>,
    net_class_filter: Option<String>,
    user_group_filter: Option<String>,
    /// Copper layers whose length column the user has shown.
    shown_layers: BTreeSet<LayerId>,
    show_group_editor: bool,
    draft_group_name: String,
    draft_group_patterns: String,
}

impl Default for NetsPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl NetsPanel {
    pub fn new() -> Self {
        Self {
            table_state: ItemTableState::new(egui::Id::unique("nets_panel_table")),
            table_selection: HashSet::new(),
            table_sync: TableSync::new(),
            worker: None,
            cached_key: None,
            pending_gen: None,
            model_version: 0,
            computed: None,
            report_cache_key: None,
            group_mode: NetsGroupMode::None,
            selected_constraint: RuleKind::Clearance,
            user_groups: Vec::new(),
            net_class_filter: None,
            user_group_filter: None,
            shown_layers: BTreeSet::new(),
            show_group_editor: false,
            draft_group_name: String::new(),
            draft_group_patterns: String::new(),
        }
    }

    /// Default placement: hidden on the trailing dock edge (Routing preset shows it there).
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Trailing)
    }

    /// Register the Nets panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    /// Current grouping mode.
    pub fn group_mode(&self) -> &NetsGroupMode {
        &self.group_mode
    }

    /// Set the active grouping mode and sync `ItemTableState::group_by`.
    pub fn set_group_mode(&mut self, mode: NetsGroupMode) {
        self.table_state.group_by = self
            .computed
            .as_ref()
            .and_then(|c| mode.column_in(&c.model));
        if let NetsGroupMode::Constraint(kind) = &mode {
            self.selected_constraint = kind.clone();
        }
        self.group_mode = mode;
    }

    /// Configured user-defined net groups.
    pub fn user_groups(&self) -> &[UserNetGroup] {
        &self.user_groups
    }

    /// Replace the user-defined net groups.
    pub fn set_user_groups(&mut self, groups: Vec<UserNetGroup>) {
        self.user_groups = groups;
    }

    /// Show or hide the routed length column of one copper layer (hidden by default). Hiding
    /// the column the rows are grouped by ends the grouping.
    pub fn set_layer_column_shown(&mut self, layer: LayerId, shown: bool) {
        if shown {
            self.shown_layers.insert(layer);
        } else {
            self.shown_layers.remove(&layer);
            if self.group_mode == NetsGroupMode::Stat(NetStat::LayerLength(layer)) {
                self.set_group_mode(NetsGroupMode::None);
            }
        }
    }

    /// Put a newly computed table in place, keeping the sort and the grouping on their columns
    /// when columns were added or removed.
    fn adopt(&mut self, computed: ComputedNets) {
        if let (Some(old), Some(sort)) = (&self.computed, self.table_state.sort) {
            let id = old.model.columns.get(sort.col).map(|c| c.id.as_str());
            self.table_state.sort = id
                .and_then(|id| computed.model.columns.iter().position(|c| c.id == id))
                .map(|col| SortSpec { col, ..sort });
        }
        self.table_state.group_by = self.group_mode.column_in(&computed.model);
        self.computed = Some(computed);
    }

    /// Set the table filter text (used by tests and programmatic filtering).
    pub fn set_filter_text(&mut self, text: impl Into<String>) {
        self.table_state.filter = text.into();
    }

    /// Current computed table model, if available.
    pub fn current_model(&self) -> Option<Arc<TableModel>> {
        self.computed.as_ref().map(|c| Arc::clone(&c.model))
    }

    /// Current table UI state (sort, filter, group_by, projected entries).
    pub fn table_state(&self) -> &ItemTableState {
        &self.table_state
    }

    fn active_unit(state: &ShellState) -> LengthUnit {
        state
            .units_handle
            .as_ref()
            .map_or(LengthUnit::Mm, |u| u.get().unit)
    }

    fn draw_placeholder(ui: &mut egui::Ui, tokens: &Tokens, msg: &str) {
        ui.centered_and_justified(|ui| {
            let resp = ui.label(
                RichText::new(msg)
                    .font(tokens.text_body.clone())
                    .color(tokens.fg_inactive),
            );
            crate::a11y::label_response(&resp, egui::accesskit::Role::Label, msg);
        });
    }

    fn group_mode_label(&self, mode: &NetsGroupMode) -> String {
        match mode {
            NetsGroupMode::None => tr!("nets-group-none", context: "No grouping option"),
            NetsGroupMode::Column(NetColumn::Name) => {
                tr!("nets-col-name", context: "Net name column header in Nets panel")
            }
            NetsGroupMode::Column(NetColumn::NetClass) | NetsGroupMode::NetClass => {
                tr!("nets-col-class", context: "Net class column header in Nets panel")
            }
            NetsGroupMode::Column(NetColumn::PadCount) => {
                tr!("nets-col-pads", context: "Pad count column header in Nets panel")
            }
            NetsGroupMode::Column(NetColumn::ViaCount) => {
                tr!("nets-col-vias", context: "Via count column header in Nets panel")
            }
            NetsGroupMode::Column(NetColumn::RoutedLength) => {
                tr!("nets-col-routed-length", context: "Routed length column header in Nets panel")
            }
            NetsGroupMode::Column(NetColumn::UnroutedCount) => {
                tr!("nets-col-unrouted", context: "Unrouted count column header in Nets panel")
            }
            NetsGroupMode::Constraint(_) => {
                tr!("nets-group-constraint", context: "Group by design rule constraint")
            }
            NetsGroupMode::UserGroups => {
                tr!("nets-group-user", context: "Group by user-defined name pattern groups")
            }
            NetsGroupMode::Stat(stat) => stat.title(self.copper_layers()),
        }
    }

    fn copper_layers(&self) -> &[(LayerId, String)] {
        self.computed
            .as_ref()
            .map_or(&[], |c| c.copper_layers.as_slice())
    }

    fn draw_controls(&mut self, ui: &mut egui::Ui, tokens: &Tokens, available_classes: &[String], net_count: usize) {
        let count_text = tr!(
            "nets-panel-count",
            context: "Total net count displayed in Nets panel header",
            count = net_count
        );
        let resp = ui.label(
            RichText::new(&count_text)
                .font(tokens.text_small.clone())
                .color(tokens.fg_inactive),
        );
        crate::a11y::label_response(&resp, egui::accesskit::Role::Label, &count_text);

        let group_lbl = tr!("nets-panel-group-label", context: "Label before group-by selector");
        let mut next_mode: Option<NetsGroupMode> = None;
        ui.horizontal(|ui| {
            let group_lbl_resp =
                ui.label(RichText::new(group_lbl.clone()).font(tokens.text_small.clone()));
            crate::a11y::label_response(
                &group_lbl_resp,
                egui::accesskit::Role::Label,
                &group_lbl,
            );

            let current_label = self.group_mode_label(&self.group_mode);
            let group_combo = egui::ComboBox::from_id_salt(self.table_state.id.with("group_mode"))
                .selected_text(current_label)
                .show_ui(ui, |ui| {
                    let mut candidates = vec![
                        NetsGroupMode::None,
                        NetsGroupMode::NetClass,
                        NetsGroupMode::Constraint(self.selected_constraint.clone()),
                        NetsGroupMode::UserGroups,
                        NetsGroupMode::Column(NetColumn::Name),
                        NetsGroupMode::Column(NetColumn::PadCount),
                        NetsGroupMode::Column(NetColumn::ViaCount),
                        NetsGroupMode::Column(NetColumn::RoutedLength),
                        NetsGroupMode::Column(NetColumn::UnroutedCount),
                    ];
                    candidates.extend(
                        net_stats::stat_columns(self.copper_layers(), &self.shown_layers)
                            .into_iter()
                            .map(NetsGroupMode::Stat),
                    );
                    for cand in candidates {
                        let lbl = self.group_mode_label(&cand);
                        let selected = self.group_mode == cand;
                        if ui.selectable_label(selected, lbl).clicked() {
                            next_mode = Some(cand);
                        }
                    }
                });
            crate::a11y::label_response(
                &group_combo.response,
                egui::accesskit::Role::ComboBox,
                &group_lbl,
            );
        });
        if let Some(m) = next_mode {
            self.set_group_mode(m);
        }

        ui.horizontal_wrapped(|ui| {

            if let NetsGroupMode::Constraint(active_kind) = &self.group_mode {
                let mut next_kind: Option<RuleKind> = None;
                let constraint_combo =
                    egui::ComboBox::from_id_salt(self.table_state.id.with("constraint_kind"))
                        .selected_text(constraint_label(active_kind))
                        .show_ui(ui, |ui| {
                            for kind in NET_CONSTRAINT_KINDS {
                                let lbl = constraint_label(kind);
                                if ui.selectable_label(active_kind == kind, lbl).clicked() {
                                    next_kind = Some(kind.clone());
                                }
                            }
                        });
                let constraint_a11y_lbl = tr!(
                    "nets-a11y-constraint-kind",
                    context: "Accessible label for the constraint kind combo box"
                );
                crate::a11y::label_response(
                    &constraint_combo.response,
                    egui::accesskit::Role::ComboBox,
                    constraint_a11y_lbl,
                );
                if let Some(k) = next_kind {
                    self.set_group_mode(NetsGroupMode::Constraint(k));
                }
            }

            let all_classes_lbl = tr!("nets-filter-all-classes", context: "All net classes filter option");
            let selected_class = self
                .net_class_filter
                .as_deref()
                .unwrap_or(all_classes_lbl.as_str())
                .to_owned();
            let class_combo = egui::ComboBox::from_id_salt(self.table_state.id.with("class_filter"))
                .selected_text(selected_class)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(self.net_class_filter.is_none(), &all_classes_lbl)
                        .clicked()
                    {
                        self.net_class_filter = None;
                    }
                    for cls in available_classes {
                        let selected = self.net_class_filter.as_deref() == Some(cls.as_str());
                        if ui.selectable_label(selected, cls).clicked() {
                            self.net_class_filter = Some(cls.clone());
                        }
                    }
                });
            let class_a11y_lbl = tr!(
                "nets-a11y-class-filter",
                context: "Accessible label for the net class filter combo box"
            );
            crate::a11y::label_response(
                &class_combo.response,
                egui::accesskit::Role::ComboBox,
                class_a11y_lbl,
            );

            if !self.user_groups.is_empty() {
                let all_groups_lbl =
                    tr!("nets-filter-all-groups", context: "All user groups filter option");
                let selected_grp = self
                    .user_group_filter
                    .as_deref()
                    .unwrap_or(all_groups_lbl.as_str())
                    .to_owned();
                let grp_combo =
                    egui::ComboBox::from_id_salt(self.table_state.id.with("user_group_filter"))
                        .selected_text(selected_grp)
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(self.user_group_filter.is_none(), &all_groups_lbl)
                                .clicked()
                            {
                                self.user_group_filter = None;
                            }
                            for grp in &self.user_groups {
                                let selected =
                                    self.user_group_filter.as_deref() == Some(grp.name.as_str());
                                if ui.selectable_label(selected, &grp.name).clicked() {
                                    self.user_group_filter = Some(grp.name.clone());
                                }
                            }
                        });
                let grp_a11y_lbl = tr!(
                    "nets-a11y-group-filter",
                    context: "Accessible label for the user group filter combo box"
                );
                crate::a11y::label_response(
                    &grp_combo.response,
                    egui::accesskit::Role::ComboBox,
                    grp_a11y_lbl,
                );
            }

            let edit_groups_lbl =
                tr!("nets-user-groups-btn", context: "Toggle user-defined net groups editor");
            if ui
                .add(egui::Button::new(edit_groups_lbl).selected(self.show_group_editor))
                .clicked()
            {
                self.show_group_editor = !self.show_group_editor;
            }

            if let Some((layer, shown)) =
                net_stats::layer_columns_menu(ui, self.copper_layers(), &self.shown_layers)
            {
                self.set_layer_column_shown(layer, shown);
            }
        });

        if self.show_group_editor {
            self.draw_user_group_editor(ui, tokens);
        }
    }

    fn draw_user_group_editor(&mut self, ui: &mut egui::Ui, tokens: &Tokens) {
        ui.group(|ui| {
            ui.horizontal(|ui| {
                let name_hint = tr!("nets-group-name-hint", context: "Hint for user group name input");
                ui.add(
                    egui::TextEdit::singleline(&mut self.draft_group_name)
                        .hint_text(name_hint)
                        .desired_width(100.0),
                );
                let pat_hint =
                    tr!("nets-group-patterns-hint", context: "Hint for user group glob patterns");
                ui.add(
                    egui::TextEdit::singleline(&mut self.draft_group_patterns)
                        .hint_text(pat_hint)
                        .desired_width(150.0),
                );
                let add_lbl = tr!("nets-group-add", context: "Button to add a user-defined net group");
                let can_add = !self.draft_group_name.trim().is_empty()
                    && !self.draft_group_patterns.trim().is_empty();
                if ui.add_enabled(can_add, egui::Button::new(add_lbl)).clicked() {
                    let name = self.draft_group_name.trim().to_owned();
                    let patterns: Vec<String> = self
                        .draft_group_patterns
                        .split(',')
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                        .collect();
                    if !patterns.is_empty() {
                        if let Some(existing) = self.user_groups.iter_mut().find(|g| g.name == name)
                        {
                            existing.patterns = patterns;
                        } else {
                            self.user_groups.push(UserNetGroup { name, patterns });
                        }
                        self.draft_group_name.clear();
                        self.draft_group_patterns.clear();
                    }
                }
            });

            let mut remove_idx: Option<usize> = None;
            for (idx, grp) in self.user_groups.iter().enumerate() {
                ui.horizontal(|ui| {
                    let summary = format!("{}: {}", grp.name, grp.patterns.join(", "));
                    ui.label(RichText::new(summary).font(tokens.text_small.clone()));
                    let rm_lbl = tr!("nets-group-remove", context: "Button to remove a user-defined net group");
                    if ui.small_button(rm_lbl).clicked() {
                        remove_idx = Some(idx);
                    }
                });
            }
            if let Some(idx) = remove_idx {
                let removed = self.user_groups.remove(idx);
                if self.user_group_filter.as_deref() == Some(removed.name.as_str()) {
                    self.user_group_filter = None;
                }
            }
        });
    }
}

impl Panel for NetsPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!("panel-nets-title", context: "Title of the Nets panel")
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();

        let Some(snapshot) = state.snapshot.as_ref().map(Arc::clone) else {
            if let Some(h) = &state.net_report_handle {
                h.clear();
            }
            self.report_cache_key = None;
            let msg = tr!(
                "panel-nets-no-board",
                context: "Placeholder when no board is open in the Nets panel"
            );
            Self::draw_placeholder(ui, &tokens, &msg);
            return;
        };

        let unit = Self::active_unit(state);
        let conn_ptr = snapshot
            .resolved_connectivity()
            .map(|c| c as *const _ as usize);
        let key = NetsKey {
            snapshot_rev: snapshot.rev,
            board_ptr: Arc::as_ptr(&snapshot.board) as usize,
            conn_ptr,
            unit,
            group_mode: self.group_mode.clone(),
            user_groups: self.user_groups.clone(),
            net_class_filter: self.net_class_filter.clone(),
            user_group_filter: self.user_group_filter.clone(),
            shown_layers: self.shown_layers.clone(),
            locale: crate::i18n::locale(),
        };

        if self.cached_key.as_ref() != Some(&key) {
            self.model_version += 1;
            let worker = self.worker.get_or_insert_with(NetsWorker::new);
            let req_gen = worker.submit(
                Arc::clone(&snapshot),
                unit,
                self.group_mode.clone(),
                self.user_groups.clone(),
                self.net_class_filter.clone(),
                self.user_group_filter.clone(),
                self.shown_layers.clone(),
                self.model_version,
                ui.ctx().clone(),
            );
            self.cached_key = Some(key);
            self.pending_gen = Some(req_gen);
        }

        if let (Some(worker), Some(expected)) = (&self.worker, self.pending_gen)
            && let Some(computed) = worker.poll(expected)
        {
            self.adopt(computed);
            self.pending_gen = None;
        }

        let Some(computed) = self.computed.as_ref() else {
            let msg = tr!(
                "nets-panel-loading",
                context: "Status text while net table is computing"
            );
            Self::draw_placeholder(ui, &tokens, &msg);
            return;
        };

        let model = Arc::clone(&computed.model);
        let available_classes = computed.available_classes.clone();

        self.table_sync.sync_from_editor(
            &state.editor,
            &model,
            &mut self.table_state,
            &mut self.table_selection,
            |row_id| {
                u32::try_from(row_id)
                    .ok()
                    .map(|id| TableRowTarget::Net(NetId(id)))
            },
        );

        let out = if ui.available_height() < 180.0 {
            egui::ScrollArea::vertical()
                .id_salt("nets_compact_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    self.draw_controls(ui, &tokens, &available_classes, model.rows.len());
                    ItemTable::show(
                        ui,
                        &tokens,
                        &model,
                        &mut self.table_state,
                        &self.table_selection,
                    )
                })
                .inner
        } else {
            self.draw_controls(ui, &tokens, &available_classes, model.rows.len());
            ItemTable::show(
                ui,
                &tokens,
                &model,
                &mut self.table_state,
                &self.table_selection,
            )
        };
        if self.pending_gen.is_some() {
            // Do not publish a stale model tagged with the new snapshot while the worker
            // is still computing the updated table.
            if let Some(h) = &state.net_report_handle {
                h.clear();
            }
            self.report_cache_key = None;
        } else {
            crate::panels::nets_actions::sync_net_report_bridge(
                state,
                &model,
                &self.table_state,
                &snapshot,
                &mut self.report_cache_key,
            );
        }
        if let Some(next_sel) = out.selection_change {
            let outcome = self.table_sync.apply_to_shell(
                state,
                next_sel,
                &mut self.table_selection,
                false,
                true,
                |row_id| {
                    u32::try_from(row_id)
                        .ok()
                        .map(|id| TableRowTarget::Net(NetId(id)))
                },
            );
            if outcome.highlight_changed {
                let names: Vec<String> = state
                    .editor
                    .highlighted_nets()
                    .iter()
                    .filter_map(|net_id| snapshot.board.nets.get(net_id.0 as usize))
                    .filter(|name| !name.is_empty())
                    .cloned()
                    .collect();
                if names.is_empty() {
                    state.send_command("highlight.clear", ticad_engine::command::Params::new());
                } else {
                    state.send_command(
                        "highlight.net",
                        ticad_engine::command::Params::new().text("names", &names.join(" ")),
                    );
                }
            }
        }
    }
}
