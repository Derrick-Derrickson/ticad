//! Dockable Search panel: seven object-kind tabs (`Footprints`, `Nets`, `Text`, `Zones`,
//! `Groups`, `Drills`, `Ratsnest`), each a virtualised, sortable, live-filtered [`ItemTable`]
//! computed off the UI thread from the current board snapshot (T2.113, REQ_UI_162, REQ_UI_163,
//! ARCH_UI_010, UIG-020, UIG-101, UIG-103).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use egui::RichText;
use ticad_core::Snapshot;
use ticad_model::numeric::LengthUnit;
use ticad_model::{GraphicGeom, NetId, PadKind};

use crate::app::{Shell, ShellState};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tokens::Tokens;
use crate::tr;
use crate::widgets::item_table::{Projection, ProjectionSpec};
use crate::widgets::{
    CellValue, ColumnKind, ItemTable, ItemTableState, RowId, TableColumn, TableModel, TableRow,
    TableRowTarget, TableSync,
};

/// Stable panel identifier used in saved layouts and `panel.show search` (UIG-021).
pub const PANEL_ID: &str = "search";

/// The seven object-kind tabs required by REQ_UI_162.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SearchTab {
    Footprints = 0,
    Nets = 1,
    Text = 2,
    Zones = 3,
    Groups = 4,
    Drills = 5,
    Ratsnest = 6,
}

impl SearchTab {
    /// All seven tabs in display order.
    pub const ALL: [SearchTab; 7] = [
        SearchTab::Footprints,
        SearchTab::Nets,
        SearchTab::Text,
        SearchTab::Zones,
        SearchTab::Groups,
        SearchTab::Drills,
        SearchTab::Ratsnest,
    ];

    fn label(self) -> String {
        match self {
            Self::Footprints => tr!("search-tab-footprints", context: "Search panel tab: footprints"),
            Self::Nets => tr!("search-tab-nets", context: "Search panel tab: nets"),
            Self::Text => tr!("search-tab-text", context: "Search panel tab: text"),
            Self::Zones => tr!("search-tab-zones", context: "Search panel tab: zones"),
            Self::Groups => tr!("search-tab-groups", context: "Search panel tab: groups"),
            Self::Drills => tr!("search-tab-drills", context: "Search panel tab: drills"),
            Self::Ratsnest => tr!("search-tab-ratsnest", context: "Search panel tab: ratsnest"),
        }
    }

    fn table_id_suffix(self) -> &'static str {
        match self {
            Self::Footprints => "search_table_footprints",
            Self::Nets => "search_table_nets",
            Self::Text => "search_table_text",
            Self::Zones => "search_table_zones",
            Self::Groups => "search_table_groups",
            Self::Drills => "search_table_drills",
            Self::Ratsnest => "search_table_ratsnest",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct SearchKey {
    snapshot_rev: u64,
    board_ptr: usize,
    connectivity_ptr: usize,
    tab: SearchTab,
    unit: LengthUnit,
    locale: String,
}

#[derive(Clone, Debug)]
struct ComputedSearch {
    tab: SearchTab,
    model: TableModel,
    row_uuids: Vec<Option<String>>,
    /// Row ID to row index, built off the UI thread (T3.195).
    row_index: HashMap<RowId, usize>,
    /// Object UUID to row IDs, built off the UI thread so syncing the shared selection costs
    /// time in proportion to the selection, not to the table (T3.195).
    uuid_rows: HashMap<String, Vec<RowId>>,
}

impl ComputedSearch {
    /// Rows matching the editor's selection (object tabs) or highlighted nets (Nets tab).
    fn rows_for_editor(&self, editor: &ticad_edit::state::EditorState) -> HashSet<RowId> {
        let mut out = HashSet::new();
        if self.tab == SearchTab::Nets {
            for net in editor.highlighted_nets().iter().filter(|n| !n.is_none()) {
                let row_id = RowId::from(net.0);
                if self.row_index.contains_key(&row_id) {
                    out.insert(row_id);
                }
            }
        } else {
            for item in editor.selection.items() {
                if let Some(rows) = self.uuid_rows.get(item) {
                    out.extend(rows.iter().copied());
                }
            }
        }
        out
    }
}

/// What the worker does for one request. Either way it answers with a table and its display
/// list, so the UI thread neither builds nor filters rows.
enum Work {
    /// Build the table of `tab` from the board.
    Build {
        snapshot: Arc<Snapshot>,
        tab: SearchTab,
        unit: LengthUnit,
        version: u64,
    },
    /// Filter and sort a table already built.
    Project(Arc<ComputedSearch>),
}

struct ComputeRequest {
    request_gen: u64,
    work: Work,
    spec: ProjectionSpec,
    ctx: egui::Context,
    wake: Arc<dyn Fn() + Send + Sync>,
}

struct ComputeResult {
    request_gen: u64,
    computed: Arc<ComputedSearch>,
    projection: Projection,
}

#[derive(Default)]
struct WorkerQueue {
    pending: Option<ComputeRequest>,
    shutdown: bool,
}

struct SearchWorker {
    queue: Arc<(Mutex<WorkerQueue>, Condvar)>,
    active_gen: Arc<AtomicU64>,
    /// Generation of the last request answered.
    done_gen: Arc<AtomicU64>,
    rx: Receiver<ComputeResult>,
    thread: Option<JoinHandle<()>>,
}

impl SearchWorker {
    fn new() -> Self {
        let queue = Arc::new((Mutex::new(WorkerQueue::default()), Condvar::new()));
        let active_gen = Arc::new(AtomicU64::new(0));
        let done_gen = Arc::new(AtomicU64::new(0));
        let (tx, rx) = mpsc::channel();

        let q = Arc::clone(&queue);
        let gen_ref = Arc::clone(&active_gen);
        let done_ref = Arc::clone(&done_gen);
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
                let computed = match req.work {
                    Work::Build {
                        snapshot,
                        tab,
                        unit,
                        version,
                    } => Arc::new(build_search_table(&snapshot, tab, unit, version)),
                    Work::Project(computed) => computed,
                };
                if gen_ref.load(Ordering::Relaxed) != req.request_gen {
                    continue;
                }
                let projection = Projection::build(&computed.model, req.spec);
                let _ = tx.send(ComputeResult {
                    request_gen: req.request_gen,
                    computed,
                    projection,
                });
                req.ctx.request_repaint();
                (req.wake)();
                // After the wake, so whoever sees the request answered also sees the wake.
                done_ref.store(req.request_gen, Ordering::Release);
            }
        });

        Self {
            queue,
            active_gen,
            done_gen,
            rx,
            thread: Some(thread),
        }
    }

    /// Queue `work`, replacing any request not yet started, and return its generation.
    fn submit(
        &self,
        work: Work,
        spec: ProjectionSpec,
        ctx: egui::Context,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> u64 {
        let request_gen = self.active_gen.fetch_add(1, Ordering::Relaxed) + 1;
        let (lock, cvar) = &*self.queue;
        let mut guard = lock.lock().unwrap();
        guard.pending = Some(ComputeRequest {
            request_gen,
            work,
            spec,
            ctx,
            wake,
        });
        cvar.notify_one();
        request_gen
    }

    /// Whether the newest request is still unanswered.
    fn is_busy(&self) -> bool {
        self.done_gen.load(Ordering::Acquire) != self.active_gen.load(Ordering::Relaxed)
    }

    fn poll(&self, expected_gen: u64) -> Option<ComputeResult> {
        let mut latest = None;
        loop {
            match self.rx.try_recv() {
                Ok(res) if res.request_gen == expected_gen => {
                    latest = Some(res);
                }
                Ok(_) => {}
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
        latest
    }
}

impl Drop for SearchWorker {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.queue;
        if let Ok(mut guard) = lock.lock() {
            guard.shutdown = true;
            guard.pending = None;
            cvar.notify_all();
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

fn format_number_clean(v: f64) -> String {
    if !v.is_finite() {
        return "-".to_owned();
    }
    let rounded = (v * 10_000.0).round() / 10_000.0;
    let s = format!("{rounded:.4}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" || trimmed.is_empty() {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn length_cell(nm: i64, unit: LengthUnit) -> CellValue {
    let v = nm as f64 / unit.nm() as f64;
    CellValue::Number {
        value: v,
        display: format_number_clean(v),
    }
}

fn int_cell(n: usize) -> CellValue {
    CellValue::Number {
        value: n as f64,
        display: n.to_string(),
    }
}

fn float_cell(v: f64) -> CellValue {
    CellValue::Number {
        value: v,
        display: format_number_clean(v),
    }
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

fn col_number(id: &str, title: String, unit: Option<String>, default_width: f32) -> TableColumn {
    TableColumn {
        id: id.to_owned(),
        title,
        unit,
        kind: ColumnKind::Number,
        editable: false,
        default_width,
    }
}

fn col_check(id: &str, title: String, default_width: f32) -> TableColumn {
    TableColumn {
        id: id.to_owned(),
        title,
        unit: None,
        kind: ColumnKind::Check,
        editable: false,
        default_width,
    }
}

fn build_search_table(
    snapshot: &Snapshot,
    tab: SearchTab,
    unit: LengthUnit,
    version: u64,
) -> ComputedSearch {
    let mut computed = match tab {
        SearchTab::Footprints => build_footprints(snapshot, unit, version),
        SearchTab::Nets => build_nets(snapshot, version),
        SearchTab::Text => build_text(snapshot, unit, version),
        SearchTab::Zones => build_zones(snapshot, version),
        SearchTab::Groups => build_groups(snapshot, version),
        SearchTab::Drills => build_drills(snapshot, unit, version),
        SearchTab::Ratsnest => build_ratsnest(snapshot, unit, version),
    };
    computed.row_index =
        computed.model.rows.iter().enumerate().map(|(idx, r)| (r.id, idx)).collect();
    for (row, uuid) in computed.model.rows.iter().zip(&computed.row_uuids) {
        if let Some(uuid) = uuid {
            computed.uuid_rows.entry(uuid.clone()).or_default().push(row.id);
        }
    }
    computed
}

fn build_footprints(snapshot: &Snapshot, unit: LengthUnit, version: u64) -> ComputedSearch {
    let board = &snapshot.board;
    let u = Some(unit.suffix().to_owned());
    let columns = vec![
        col_text("reference", tr!("search-col-reference", context: "Search column: reference"), 90.0),
        col_text("value", tr!("search-col-value", context: "Search column: value"), 120.0),
        col_text("footprint", tr!("search-col-footprint", context: "Search column: footprint library id"), 180.0),
        col_text("layer", tr!("search-col-layer", context: "Search column: layer"), 75.0),
        col_number("x", tr!("search-col-x", context: "Search column: X coordinate"), u.clone(), 85.0),
        col_number("y", tr!("search-col-y", context: "Search column: Y coordinate"), u, 85.0),
        col_number("rotation", tr!("search-col-rotation", context: "Search column: rotation angle"), Some("°".to_owned()), 75.0),
        col_number("pads", tr!("search-col-pads", context: "Search column: pad count"), None, 60.0),
    ];

    let mut rows = Vec::with_capacity(board.footprints.len());
    let mut row_uuids = Vec::with_capacity(board.footprints.len());
    for (idx, fp) in board.footprints.iter().enumerate() {
        rows.push(TableRow {
            id: idx as u64 + 1,
            cells: vec![
                CellValue::Text(fp.reference.clone()),
                CellValue::Text(fp.value.clone()),
                CellValue::Text(fp.lib_id.clone()),
                CellValue::Text(board.layer_name(fp.layer)),
                length_cell(fp.pos.x, unit),
                length_cell(fp.pos.y, unit),
                float_cell(fp.angle),
                int_cell(fp.pads.len()),
            ],
            editable_cells: None,
        });
        row_uuids.push(Some(fp.uuid.clone()));
    }

    ComputedSearch {
        tab: SearchTab::Footprints,
        model: TableModel {
            version,
            columns,
            rows,
            empty_message: tr!("search-empty-footprints", context: "Placeholder when no footprints exist"),
        },
        row_uuids,
        row_index: HashMap::new(),
        uuid_rows: HashMap::new(),
    }
}

fn build_nets(snapshot: &Snapshot, version: u64) -> ComputedSearch {
    let board = &snapshot.board;
    let columns = vec![
        col_text("name", tr!("search-col-name", context: "Search column: name"), 160.0),
        col_text("netclass", tr!("search-col-netclass", context: "Search column: net class"), 110.0),
        col_number("pads", tr!("search-col-pads", context: "Search column: pad count"), None, 65.0),
        col_number("vias", tr!("search-col-vias", context: "Search column: via count"), None, 65.0),
        col_number("tracks", tr!("search-col-tracks", context: "Search column: track count"), None, 70.0),
        col_number("unrouted", tr!("search-col-unrouted", context: "Search column: unrouted count"), None, 75.0),
    ];

    let mut pad_counts: HashMap<u32, usize> = HashMap::new();
    for fp in &board.footprints {
        for pad in &fp.pads {
            if pad.net.0 != 0 {
                *pad_counts.entry(pad.net.0).or_default() += 1;
            }
        }
    }
    let mut via_counts: HashMap<u32, usize> = HashMap::new();
    for via in &board.vias {
        if via.net.0 != 0 {
            *via_counts.entry(via.net.0).or_default() += 1;
        }
    }
    let mut track_counts: HashMap<u32, usize> = HashMap::new();
    for track in &board.tracks {
        if track.net.0 != 0 {
            *track_counts.entry(track.net.0).or_default() += 1;
        }
    }
    let mut unrouted_counts: HashMap<u32, usize> = HashMap::new();
    if let Some(conn) = snapshot.resolved_connectivity() {
        for edge in &conn.ratsnest {
            *unrouted_counts.entry(edge.net.0).or_default() += 1;
        }
    }

    let mut rows = Vec::new();
    let mut row_uuids = Vec::new();
    for (idx, net_name) in board.nets.iter().enumerate().skip(1) {
        if net_name.is_empty() {
            continue;
        }
        let net_id = NetId(idx as u32);
        let class_name = board
            .netclass_for(net_id)
            .map_or_else(String::new, |c| c.name.clone());
        rows.push(TableRow {
            id: idx as u64,
            cells: vec![
                CellValue::Text(net_name.clone()),
                CellValue::Text(class_name),
                int_cell(pad_counts.get(&net_id.0).copied().unwrap_or(0)),
                int_cell(via_counts.get(&net_id.0).copied().unwrap_or(0)),
                int_cell(track_counts.get(&net_id.0).copied().unwrap_or(0)),
                int_cell(unrouted_counts.get(&net_id.0).copied().unwrap_or(0)),
            ],
            editable_cells: None,
        });
        row_uuids.push(None);
    }

    ComputedSearch {
        tab: SearchTab::Nets,
        model: TableModel {
            version,
            columns,
            rows,
            empty_message: tr!("search-empty-nets", context: "Placeholder when no nets exist"),
        },
        row_uuids,
        row_index: HashMap::new(),
        uuid_rows: HashMap::new(),
    }
}

fn build_text(snapshot: &Snapshot, unit: LengthUnit, version: u64) -> ComputedSearch {
    let board = &snapshot.board;
    let u = Some(unit.suffix().to_owned());
    let columns = vec![
        col_text("text", tr!("search-col-text", context: "Search column: text content"), 200.0),
        col_text("owner", tr!("search-col-owner", context: "Search column: text owner"), 100.0),
        col_text("layer", tr!("search-col-layer", context: "Search column: layer"), 80.0),
        col_number("x", tr!("search-col-x", context: "Search column: X coordinate"), u.clone(), 85.0),
        col_number("y", tr!("search-col-y", context: "Search column: Y coordinate"), u.clone(), 85.0),
        col_number("height", tr!("search-col-height", context: "Search column: text height"), u, 80.0),
    ];

    let board_owner = tr!("search-text-owner-board", context: "Owner label for board-level text");
    let mut rows = Vec::new();
    let mut row_uuids = Vec::new();
    let mut next_id = 1u64;

    for t in &board.texts {
        rows.push(TableRow {
            id: next_id,
            cells: vec![
                CellValue::Text(t.text.clone()),
                CellValue::Text(board_owner.clone()),
                CellValue::Text(board.layer_name(t.layer)),
                length_cell(t.at.x, unit),
                length_cell(t.at.y, unit),
                length_cell(t.size.0, unit),
            ],
            editable_cells: None,
        });
        row_uuids.push((!t.uuid.is_empty()).then(|| t.uuid.clone()));
        next_id += 1;
    }

    for fp in &board.footprints {
        for g in &fp.graphics {
            if let GraphicGeom::Text { item, .. } = &g.geom {
                rows.push(TableRow {
                    id: next_id,
                    cells: vec![
                        CellValue::Text(item.text.clone()),
                        CellValue::Text(fp.reference.clone()),
                        CellValue::Text(board.layer_name(item.layer)),
                        length_cell(item.at.x, unit),
                        length_cell(item.at.y, unit),
                        length_cell(item.size.0, unit),
                    ],
                    editable_cells: None,
                });
                let uuid = if !item.uuid.is_empty() {
                    Some(item.uuid.clone())
                } else {
                    Some(fp.uuid.clone())
                };
                row_uuids.push(uuid);
                next_id += 1;
            }
        }
    }

    ComputedSearch {
        tab: SearchTab::Text,
        model: TableModel {
            version,
            columns,
            rows,
            empty_message: tr!("search-empty-text", context: "Placeholder when no text items exist"),
        },
        row_uuids,
        row_index: HashMap::new(),
        uuid_rows: HashMap::new(),
    }
}

fn build_zones(snapshot: &Snapshot, version: u64) -> ComputedSearch {
    let board = &snapshot.board;
    let columns = vec![
        col_text("name", tr!("search-col-name", context: "Search column: name"), 140.0),
        col_text("net", tr!("search-col-net", context: "Search column: net"), 120.0),
        col_text("layers", tr!("search-col-layers", context: "Search column: layers"), 110.0),
        col_number("priority", tr!("search-col-priority", context: "Search column: zone priority"), None, 70.0),
        col_check("keepout", tr!("search-col-keepout", context: "Search column: keepout flag"), 70.0),
        col_check("filled", tr!("search-col-filled", context: "Search column: filled flag"), 65.0),
    ];

    let mut rows = Vec::with_capacity(board.zones.len());
    let mut row_uuids = Vec::with_capacity(board.zones.len());
    for (idx, zone) in board.zones.iter().enumerate() {
        let layers_str = zone
            .layers
            .iter()
            .map(|l| board.layer_name(l))
            .collect::<Vec<_>>()
            .join(", ");
        rows.push(TableRow {
            id: idx as u64 + 1,
            cells: vec![
                CellValue::Text(zone.name.clone()),
                CellValue::Text(board.net_name(zone.net).to_owned()),
                CellValue::Text(layers_str),
                int_cell(zone.priority as usize),
                CellValue::Bool(zone.keepout.is_some()),
                CellValue::Bool(zone.filled),
            ],
            editable_cells: None,
        });
        row_uuids.push(Some(zone.uuid.clone()));
    }

    ComputedSearch {
        tab: SearchTab::Zones,
        model: TableModel {
            version,
            columns,
            rows,
            empty_message: tr!("search-empty-zones", context: "Placeholder when no zones exist"),
        },
        row_uuids,
        row_index: HashMap::new(),
        uuid_rows: HashMap::new(),
    }
}

fn build_groups(snapshot: &Snapshot, version: u64) -> ComputedSearch {
    let board = &snapshot.board;
    let columns = vec![
        col_text("name", tr!("search-col-name", context: "Search column: name"), 180.0),
        col_number("members", tr!("search-col-members", context: "Search column: group member count"), None, 80.0),
        col_text("uuid", tr!("search-col-uuid", context: "Search column: UUID"), 220.0),
    ];

    let mut rows = Vec::with_capacity(board.groups.len());
    let mut row_uuids = Vec::with_capacity(board.groups.len());
    for (idx, group) in board.groups.iter().enumerate() {
        rows.push(TableRow {
            id: idx as u64 + 1,
            cells: vec![
                CellValue::Text(group.name.clone()),
                int_cell(group.members.len()),
                CellValue::Text(group.uuid.clone()),
            ],
            editable_cells: None,
        });
        row_uuids.push(Some(group.uuid.clone()));
    }

    ComputedSearch {
        tab: SearchTab::Groups,
        model: TableModel {
            version,
            columns,
            rows,
            empty_message: tr!("search-empty-groups", context: "Placeholder when no groups exist"),
        },
        row_uuids,
        row_index: HashMap::new(),
        uuid_rows: HashMap::new(),
    }
}

fn build_drills(snapshot: &Snapshot, unit: LengthUnit, version: u64) -> ComputedSearch {
    let board = &snapshot.board;
    let u = Some(unit.suffix().to_owned());
    let columns = vec![
        col_text("source", tr!("search-col-source", context: "Search column: drill source"), 110.0),
        col_text("kind", tr!("search-col-kind", context: "Search column: drill kind"), 110.0),
        col_number("diameter", tr!("search-col-diameter", context: "Search column: drill diameter"), u.clone(), 90.0),
        col_check("plated", tr!("search-col-plated", context: "Search column: plated flag"), 65.0),
        col_text("net", tr!("search-col-net", context: "Search column: net"), 110.0),
        col_number("x", tr!("search-col-x", context: "Search column: X coordinate"), u.clone(), 85.0),
        col_number("y", tr!("search-col-y", context: "Search column: Y coordinate"), u, 85.0),
    ];

    let via_label = tr!("search-drill-via", context: "Drill kind/source label for a via");
    let mut rows = Vec::new();
    let mut row_uuids = Vec::new();
    let mut next_id = 1u64;

    for via in &board.vias {
        rows.push(TableRow {
            id: next_id,
            cells: vec![
                CellValue::Text(via_label.clone()),
                CellValue::Text(via_label.clone()),
                length_cell(via.drill, unit),
                CellValue::Bool(true),
                CellValue::Text(board.net_name(via.net).to_owned()),
                length_cell(via.pos.x, unit),
                length_cell(via.pos.y, unit),
            ],
            editable_cells: None,
        });
        row_uuids.push(Some(via.uuid.clone()));
        next_id += 1;
    }

    for fp in &board.footprints {
        for pad in &fp.pads {
            let Some(drill) = &pad.drill else {
                continue;
            };
            let source = if fp.reference.is_empty() {
                pad.number.clone()
            } else if pad.number.is_empty() {
                fp.reference.clone()
            } else {
                format!("{}.{}", fp.reference, pad.number)
            };
            rows.push(TableRow {
                id: next_id,
                cells: vec![
                    CellValue::Text(source),
                    CellValue::Text(pad.kind.label().to_owned()),
                    length_cell(drill.size.0, unit),
                    CellValue::Bool(pad.kind != PadKind::NpThruHole),
                    CellValue::Text(board.net_name(pad.net).to_owned()),
                    length_cell(pad.pos.x, unit),
                    length_cell(pad.pos.y, unit),
                ],
                editable_cells: None,
            });
            row_uuids.push(Some(pad.uuid.clone()));
            next_id += 1;
        }
    }

    ComputedSearch {
        tab: SearchTab::Drills,
        model: TableModel {
            version,
            columns,
            rows,
            empty_message: tr!("search-empty-drills", context: "Placeholder when no drills exist"),
        },
        row_uuids,
        row_index: HashMap::new(),
        uuid_rows: HashMap::new(),
    }
}

fn build_ratsnest(snapshot: &Snapshot, unit: LengthUnit, version: u64) -> ComputedSearch {
    let board = &snapshot.board;
    let u = Some(unit.suffix().to_owned());
    let unit_nm = unit.nm() as f64;
    let columns = vec![
        col_text("net", tr!("search-col-net", context: "Search column: net"), 130.0),
        col_number("length", tr!("search-col-length", context: "Search column: ratsnest edge length"), u.clone(), 90.0),
        col_number("from_x", tr!("search-col-from-x", context: "Search column: start X"), u.clone(), 85.0),
        col_number("from_y", tr!("search-col-from-y", context: "Search column: start Y"), u.clone(), 85.0),
        col_number("to_x", tr!("search-col-to-x", context: "Search column: end X"), u.clone(), 85.0),
        col_number("to_y", tr!("search-col-to-y", context: "Search column: end Y"), u, 85.0),
    ];

    let mut rows = Vec::new();
    let mut row_uuids = Vec::new();
    if let Some(conn) = snapshot.resolved_connectivity() {
        rows.reserve(conn.ratsnest.len());
        row_uuids.reserve(conn.ratsnest.len());
        for (idx, edge) in conn.ratsnest.iter().enumerate() {
            rows.push(TableRow {
                id: idx as u64 + 1,
                cells: vec![
                    CellValue::Text(board.net_name(edge.net).to_owned()),
                    float_cell(edge.length / unit_nm),
                    length_cell(edge.a.x, unit),
                    length_cell(edge.a.y, unit),
                    length_cell(edge.b.x, unit),
                    length_cell(edge.b.y, unit),
                ],
                editable_cells: None,
            });
            row_uuids.push(None);
        }
    }

    ComputedSearch {
        tab: SearchTab::Ratsnest,
        model: TableModel {
            version,
            columns,
            rows,
            empty_message: tr!("search-empty-ratsnest", context: "Placeholder when no unrouted connections exist"),
        },
        row_uuids,
        row_index: HashMap::new(),
        uuid_rows: HashMap::new(),
    }
}

/// Dockable Search panel with seven object-kind tabs and live filtering (T2.113).
pub struct SearchPanel {
    active_tab: SearchTab,
    table_states: [ItemTableState; 7],
    table_selection: HashSet<u64>,
    table_sync: TableSync,
    worker: Option<SearchWorker>,
    cached_key: Option<SearchKey>,
    pending: Option<Pending>,
    model_version: u64,
    computed: Option<Arc<ComputedSearch>>,
}

/// The request the panel is waiting for.
struct Pending {
    generation: u64,
    /// The filter and sort it was asked to apply.
    spec: ProjectionSpec,
    /// It builds a new table, so a later filter change waits for it rather than replacing it.
    builds: bool,
}

impl Default for SearchPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchPanel {
    pub fn new() -> Self {
        let table_states = SearchTab::ALL.map(|tab| {
            let mut state = ItemTableState::new(egui::Id::unique(tab.table_id_suffix()));
            state.off_thread_projection = true;
            state
        });
        Self {
            active_tab: SearchTab::Footprints,
            table_states,
            table_selection: HashSet::new(),
            table_sync: TableSync::new(),
            worker: None,
            cached_key: None,
            pending: None,
            model_version: 0,
            computed: None,
        }
    }

    /// Default placement: hidden on the leading dock edge.
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Leading)
    }

    /// Register the Search panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    /// True once the active tab's table model has finished computing.
    pub fn is_loaded(&self) -> bool {
        self.computed
            .as_ref()
            .is_some_and(|c| c.tab == self.active_tab)
    }

    /// True while a table or a filtered view of it is still being computed off the UI thread; the
    /// previous rows stay on show meanwhile (UIG-108).
    pub fn is_pending(&self) -> bool {
        self.worker.as_ref().is_some_and(SearchWorker::is_busy)
    }

    /// Rows in the active tab's table as last filtered.
    pub fn shown_rows(&self) -> usize {
        if !self.is_loaded() {
            return 0;
        }
        self.table_states[self.active_tab as usize].entries().len()
    }

    /// Current filter text in the active tab's table.
    pub fn active_filter(&self) -> &str {
        &self.table_states[self.active_tab as usize].filter
    }

    /// egui widget ID of the active tab's filter input box.
    pub fn filter_input_id(&self) -> egui::Id {
        self.table_states[self.active_tab as usize].id.with("filter")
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

    fn submit(&mut self, work: Work, ctx: &egui::Context, state: &ShellState) {
        let spec = self.table_states[self.active_tab as usize].projection_spec();
        let builds = matches!(work, Work::Build { .. });
        let worker = self.worker.get_or_insert_with(SearchWorker::new);
        let generation = worker.submit(work, spec.clone(), ctx.clone(), state.async_wake());
        self.pending = Some(Pending {
            generation,
            spec,
            builds,
        });
    }

    /// Ask the worker to filter or sort again when the table's controls no longer match its rows.
    fn request_projection(&mut self, ctx: &egui::Context, state: &ShellState) {
        let table_state = &self.table_states[self.active_tab as usize];
        let asked_for = match &self.pending {
            Some(pending) => pending.builds || pending.spec == table_state.projection_spec(),
            None => table_state.projection_is_current(),
        };
        if asked_for {
            return;
        }
        let Some(computed) = self.computed.as_ref().filter(|c| c.tab == self.active_tab) else {
            return;
        };
        let work = Work::Project(Arc::clone(computed));
        self.submit(work, ctx, state);
    }

    fn target_for_row(computed: &ComputedSearch, row_id: RowId) -> Option<TableRowTarget> {
        if computed.tab == SearchTab::Nets {
            return u32::try_from(row_id)
                .ok()
                .map(|id| TableRowTarget::Net(NetId(id)));
        }
        computed
            .row_index
            .get(&row_id)
            .and_then(|&idx| computed.row_uuids.get(idx))
            .and_then(|uuid| uuid.as_ref())
            .map(|uuid| TableRowTarget::Object(uuid.clone()))
    }
}

impl Panel for SearchPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!("panel-search-title", context: "Title of the Search panel")
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();

        // Tab bar: wraps cleanly so all 7 tabs remain visible and clickable at 200% scale (UIG-020).
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = tokens.space_s;
            ui.spacing_mut().item_spacing.y = tokens.space_s;
            for tab in SearchTab::ALL {
                let label = tab.label();
                let selected = self.active_tab == tab;
                let resp = ui.selectable_label(selected, &label);
                crate::a11y::label_response(&resp, egui::accesskit::Role::Tab, &label);
                if resp.clicked() && !selected {
                    self.active_tab = tab;
                    self.table_selection.clear();
                }
            }
        });
        ui.add_space(tokens.space_s);

        let Some(snapshot) = state.snapshot.as_ref().map(Arc::clone) else {
            let msg = tr!(
                "panel-search-empty",
                context: "Placeholder when no board is open in the Search panel"
            );
            Self::draw_placeholder(ui, &tokens, &msg);
            return;
        };

        let unit = Self::active_unit(state);
        let connectivity_ptr = snapshot
            .resolved_connectivity()
            .map_or(0, |c| c as *const _ as usize);
        let key = SearchKey {
            snapshot_rev: snapshot.rev,
            board_ptr: Arc::as_ptr(&snapshot.board) as usize,
            connectivity_ptr,
            tab: self.active_tab,
            unit,
            locale: crate::i18n::locale(),
        };

        if self.cached_key.as_ref() != Some(&key) {
            self.model_version += 1;
            let work = Work::Build {
                snapshot,
                tab: self.active_tab,
                unit,
                version: self.model_version,
            };
            self.submit(work, ui.ctx(), state);
            self.cached_key = Some(key);
        }

        if let (Some(worker), Some(pending)) = (&self.worker, &self.pending)
            && let Some(result) = worker.poll(pending.generation)
        {
            // The table and its display list change together, so the rows on show always belong
            // to the table on show.
            self.table_states[result.computed.tab as usize].install_projection(result.projection);
            self.computed = Some(result.computed);
            self.pending = None;
        }

        let Some(computed) = self.computed.as_ref().filter(|c| c.tab == self.active_tab) else {
            let msg = tr!(
                "search-loading",
                context: "Status text while search table is computing"
            );
            Self::draw_placeholder(ui, &tokens, &msg);
            return;
        };

        let table_state = &mut self.table_states[self.active_tab as usize];
        self.table_sync.sync_from_editor_rows(
            &state.editor,
            &computed.model,
            table_state,
            &mut self.table_selection,
            |editor| computed.rows_for_editor(editor),
        );

        let out = ItemTable::show(
            ui,
            &tokens,
            &computed.model,
            table_state,
            &self.table_selection,
        );

        if let Some(next_sel) = out.selection_change {
            let is_nets = computed.tab == SearchTab::Nets;
            self.table_sync.apply_to_shell(
                state,
                next_sel,
                &mut self.table_selection,
                !is_nets,
                is_nets,
                |row_id| Self::target_for_row(computed, row_id),
            );
        }

        // The filter box or a header click may have changed what the table should show.
        self.request_projection(ui.ctx(), state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticad_model::annot::TextItem;
    use ticad_model::footprint::{Attrs, FootprintOverrides, Heights, MountType};
    use ticad_model::group::Group;
    use ticad_model::pad::{FabProperty, MaskPaste};
    use ticad_model::padstack::Padstack;
    use ticad_model::{
        Board, Drill, Footprint, Graphic, LayerId, LayerSet, Pad, PadShape, Point, UnusedLayers,
        Via, Zone, ZoneConnection,
    };

    fn sample_snapshot() -> Snapshot {
        let mut board = Board::new();
        let gnd = board.intern_net("GND");
        let vcc = board.intern_net("VCC");

        let mut fp = Footprint {
            lib_id: "Package_QFP:LQFP-48".to_owned(),
            reference: "U1".to_owned(),
            value: "MCU".to_owned(),
            pos: Point {
                x: 10_000_000,
                y: 20_000_000,
            },
            angle: 90.0,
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
                ..Attrs::default()
            },
            description: String::new(),
            keywords: String::new(),
            datasheet: String::new(),
            fields: Vec::new(),
            component_class: Vec::new(),
            heights: Heights::default(),
            embed_orientation: None,
            overrides: FootprintOverrides::default(),
            sheet_path: String::new(),
            symbol_path: String::new(),
            uuid: "fp-u1".to_owned(),
        };
        fp.pads.push(Pad {
            number: "1".to_owned(),
            kind: PadKind::ThruHole,
            shape: PadShape::Circle,
            pos: Point {
                x: 11_000_000,
                y: 21_000_000,
            },
            angle: 0.0,
            size: (1_500_000, 1_500_000),
            drill: Some(Drill {
                size: (800_000, 800_000),
                offset: Point::ZERO,
                info: Default::default(),
            }),
            layers: LayerSet::all_copper(),
            net: gnd,
            clearance: None,
            mask_margin: None,
            mask_paste: MaskPaste::default(),
            unused: UnusedLayers::default(),
            padstack: Padstack::default(),
            zone_connect: None,
            thermal_gap: None,
            thermal_bridge_width: None,
            thermal_bridge_angle: None,
            pin_function: None,
            pin_type: None,
            pad_to_die: None,
            pad_to_die_delay: None,
            fab_property: FabProperty::None,
            uuid: "pad-u1-1".to_owned(),
        });
        fp.graphics.push(Graphic {
            geom: GraphicGeom::Text {
                item: TextItem {
                    uuid: "fp-txt-1".to_owned(),
                    text: "U1".to_owned(),
                    at: Point {
                        x: 10_000_000,
                        y: 18_000_000,
                    },
                    layer: LayerId::F_SILKS,
                    ..TextItem::default()
                },
                face: None,
            },
            layer: LayerId::F_SILKS,
            width: 150_000,
            filled: false,
            net: NetId::NONE,
            uuid: "fp-g-1".to_owned(),
        });
        board.footprints.push(fp);

        board.vias.push(Via {
            pos: Point {
                x: 5_000_000,
                y: 6_000_000,
            },
            size: 600_000,
            drill: 300_000,
            layers: (LayerId::F_CU, LayerId::B_CU),
            net: vcc,
            locked: false,
            unused: UnusedLayers::default(),
            padstack: Padstack::default(),
            uuid: "via-1".to_owned(),
            drill_info: Default::default(),
        });

        board.texts.push(TextItem {
            uuid: "txt-1".to_owned(),
            text: "REV A".to_owned(),
            at: Point {
                x: 1_000_000,
                y: 2_000_000,
            },
            layer: LayerId::F_SILKS,
            ..TextItem::default()
        });

        board.zones.push(Zone {
            net: gnd,
            layers: LayerSet::single(LayerId::B_CU),
            name: "GND_POUR".to_owned(),
            priority: 1,
            outline: Vec::new(),
            fills: Default::default(),
            clearance: 0,
            min_thickness: 0,
            thermal_gap: 0,
            thermal_bridge_width: 0,
            keepout: None,
            pad_connection: ZoneConnection::default(),
            island_removal: 0,
            min_island_area: 0.0,
            filled: true,
            teardrop: false,
            smoothing: None,
            uuid: "zone-1".to_owned(),
        });

        board.groups.push(Group {
            name: "POWER".to_owned(),
            uuid: "grp-1".to_owned(),
            members: vec!["fp-u1".to_owned(), "via-1".to_owned()],
        });

        Snapshot::new(1, Arc::new(board))
    }

    #[test]
    fn builds_all_seven_search_tabs_from_snapshot() {
        let snap = sample_snapshot();

        let fp = build_search_table(&snap, SearchTab::Footprints, LengthUnit::Mm, 1);
        assert_eq!(fp.model.rows.len(), 1);
        assert_eq!(fp.model.rows[0].cells[0].display_str(), "U1");

        let nets = build_search_table(&snap, SearchTab::Nets, LengthUnit::Mm, 1);
        assert_eq!(nets.model.rows.len(), 2);

        let text = build_search_table(&snap, SearchTab::Text, LengthUnit::Mm, 1);
        assert_eq!(text.model.rows.len(), 2);

        let zones = build_search_table(&snap, SearchTab::Zones, LengthUnit::Mm, 1);
        assert_eq!(zones.model.rows.len(), 1);
        assert_eq!(zones.model.rows[0].cells[0].display_str(), "GND_POUR");

        let groups = build_search_table(&snap, SearchTab::Groups, LengthUnit::Mm, 1);
        assert_eq!(groups.model.rows.len(), 1);
        assert_eq!(groups.model.rows[0].cells[0].display_str(), "POWER");

        let drills = build_search_table(&snap, SearchTab::Drills, LengthUnit::Mm, 1);
        assert_eq!(drills.model.rows.len(), 2);

        let ratsnest = build_search_table(&snap, SearchTab::Ratsnest, LengthUnit::Mm, 1);
        assert_eq!(ratsnest.model.rows.len(), 0);
        assert!(!ratsnest.model.empty_message.is_empty());
    }

    /// T3.195: the indexed selection lookup gives the same rows as scanning every row with
    /// `target_for_row`, on every tab, so the O(selection) path changes no behaviour.
    #[test]
    fn rows_for_editor_matches_full_row_scan() {
        let snap = sample_snapshot();
        let mut editor = ticad_edit::state::EditorState::new();
        let uuids = ["fp-u1", "via-1", "zone-1", "grp-1", "missing"];
        editor.selection.replace(uuids.iter().map(|u| (*u).to_owned()));
        let nets: Vec<NetId> = (0..snap.board.nets.len() as u32).map(NetId).collect();
        editor.set_highlighted_nets(nets.iter().copied());
        let mut nonempty = 0;
        for tab in SearchTab::ALL {
            let computed = build_search_table(&snap, tab, LengthUnit::Mm, 1);
            let scanned: HashSet<RowId> = computed
                .model
                .rows
                .iter()
                .filter(|r| match SearchPanel::target_for_row(&computed, r.id) {
                    Some(TableRowTarget::Object(id)) => editor.selection.contains(&id),
                    Some(TableRowTarget::Net(net)) => editor.is_net_highlighted(net),
                    None => false,
                })
                .map(|r| r.id)
                .collect();
            let indexed = computed.rows_for_editor(&editor);
            assert_eq!(indexed, scanned, "tab {tab:?}");
            nonempty += usize::from(!indexed.is_empty());
        }
        assert!(nonempty >= 3, "the sample selects rows on several tabs");
    }
}
