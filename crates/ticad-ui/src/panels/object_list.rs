//! Dockable Object List panel: virtualised, sortable, editable table of selected or board
//! objects with TSV copy and atomic multi-cell paste through `object.set` (T2.112,
//! REQ_UI_154, REQ_UI_155, REQ_UI_156, ARCH_UI_010, UIG-101, UIG-102).

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use egui::RichText;
use ticad_core::Snapshot;
use ticad_edit::props::{descriptors, get as get_prop, PropertyDesc};
use ticad_edit::registry::Registry;
use ticad_engine::command::Params;
use ticad_engine::handle::BatchCommand;
use ticad_engine::Reply;
use ticad_model::item::{ItemId, ItemKind};
use ticad_model::numeric::{parse_length, LengthUnit};
use ticad_model::reflect::{Value as ReflectValue, ValueType};
use ticad_model::Board;

use crate::app::{Shell, ShellState};
use crate::panels::properties::resolve_item_id;
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tokens::Tokens;
use crate::tr;
use crate::widgets::{
    CellEdit, CellValue, ColumnKind, DisplayEntry, ItemTable, ItemTableState, RowId, TableColumn,
    TableModel, TableRow,
};

/// Stable panel identifier used in saved layouts and `panel.show object_list` (UIG-021).
pub const PANEL_ID: &str = "object_list";

#[derive(Clone, PartialEq, Eq)]
struct ListKey {
    snapshot_rev: u64,
    board_ptr: usize,
    uuids: Vec<String>,
    unit: LengthUnit,
    locale: String,
}

#[derive(Clone, Debug)]
struct ColumnMeta {
    prop_name: String,
    title: String,
    ty: ValueType,
    read_only: bool,
}

#[derive(Clone, Debug)]
struct RowTarget {
    uuid: String,
    label: String,
}

/// Off-UI-thread computed table model plus property/target metadata for editing and paste.
#[derive(Clone, Debug)]
struct ComputedList {
    model: TableModel,
    columns: Vec<ColumnMeta>,
    row_targets: Vec<RowTarget>,
}

struct ComputeRequest {
    request_gen: u64,
    snapshot: Arc<Snapshot>,
    uuids: Vec<String>,
    unit: LengthUnit,
    version: u64,
    ctx: egui::Context,
}

struct ComputeResult {
    request_gen: u64,
    computed: ComputedList,
}

#[derive(Default)]
struct WorkerQueue {
    pending: Option<ComputeRequest>,
    shutdown: bool,
}

struct ListWorker {
    queue: Arc<(Mutex<WorkerQueue>, Condvar)>,
    active_gen: Arc<AtomicU64>,
    rx: Receiver<ComputeResult>,
    thread: Option<JoinHandle<()>>,
}

impl ListWorker {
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
                let computed =
                    build_object_list(&req.snapshot, &req.uuids, req.unit, req.version);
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

    fn submit(
        &self,
        snapshot: Arc<Snapshot>,
        uuids: Vec<String>,
        unit: LengthUnit,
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
                uuids,
                unit,
                version,
                ctx,
            });
        }
        cvar.notify_one();
        request_gen
    }

    fn poll(&self, expected_gen: u64) -> Option<ComputedList> {
        let mut latest = None;
        while let Ok(res) = self.rx.try_recv() {
            if res.request_gen == expected_gen {
                latest = Some(res.computed);
            }
        }
        latest
    }
}

impl Drop for ListWorker {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.queue;
        {
            let mut guard = lock.lock().unwrap();
            guard.shutdown = true;
            guard.pending = None;
        }
        cvar.notify_all();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

fn column_kind_for(ty: ValueType) -> ColumnKind {
    match ty {
        ValueType::Bool => ColumnKind::Check,
        ValueType::Int | ValueType::Float | ValueType::Length | ValueType::Angle => {
            ColumnKind::Number
        }
        ValueType::Str
        | ValueType::OptLength
        | ValueType::OptAngle
        | ValueType::OptFloat
        | ValueType::Point
        | ValueType::Size
        | ValueType::Net
        | ValueType::Layer
        | ValueType::Layers => ColumnKind::Text,
    }
}

fn column_unit_for(desc: &PropertyDesc, unit: LengthUnit) -> Option<String> {
    match desc.ty {
        ValueType::Length | ValueType::OptLength => Some(unit.suffix().to_owned()),
        ValueType::Angle | ValueType::OptAngle => Some("°".to_owned()),
        _ => None,
    }
}

fn default_width_for(desc: &PropertyDesc) -> f32 {
    match desc.ty {
        ValueType::Bool => 64.0,
        ValueType::Int => 68.0,
        ValueType::Float | ValueType::OptFloat | ValueType::Angle | ValueType::OptAngle => 84.0,
        ValueType::Length | ValueType::OptLength => 92.0,
        ValueType::Point | ValueType::Size | ValueType::Layers => 120.0,
        ValueType::Str if desc.name == "UUID" => 180.0,
        ValueType::Str | ValueType::Net | ValueType::Layer => 96.0,
    }
}

fn format_number_clean(v: f64) -> String {
    if !v.is_finite() {
        return String::new();
    }
    let s = format!("{v:.4}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn reflect_to_cell(board: &Board, val: &ReflectValue, unit: LengthUnit) -> CellValue {
    let unit_nm = unit.nm() as f64;
    match val {
        ReflectValue::Bool(b) => CellValue::Bool(*b),
        ReflectValue::Int(i) => CellValue::Number {
            value: *i as f64,
            display: i.to_string(),
        },
        ReflectValue::Float(f) => CellValue::Number {
            value: *f,
            display: format_number_clean(*f),
        },
        ReflectValue::OptFloat(o) => {
            CellValue::Text(o.map_or_else(|| "-".to_owned(), format_number_clean))
        }
        ReflectValue::Str(s) => CellValue::Text(s.clone()),
        ReflectValue::Length(nm) => {
            let v = *nm as f64 / unit_nm;
            CellValue::Number {
                value: v,
                display: format_number_clean(v),
            }
        }
        ReflectValue::OptLength(o) => CellValue::Text(o.map_or_else(
            || "-".to_owned(),
            |nm| format_number_clean(nm as f64 / unit_nm),
        )),
        ReflectValue::Angle(deg) => CellValue::Number {
            value: *deg,
            display: format_number_clean(*deg),
        },
        ReflectValue::OptAngle(o) => {
            CellValue::Text(o.map_or_else(|| "-".to_owned(), format_number_clean))
        }
        ReflectValue::Point(p) => CellValue::Text(format!(
            "{} {}",
            format_number_clean(p.x as f64 / unit_nm),
            format_number_clean(p.y as f64 / unit_nm)
        )),
        ReflectValue::Size(w, h) => CellValue::Text(format!(
            "{} {}",
            format_number_clean(*w as f64 / unit_nm),
            format_number_clean(*h as f64 / unit_nm)
        )),
        ReflectValue::Net(id) => {
            CellValue::Text(board.nets.get(id.0 as usize).cloned().unwrap_or_default())
        }
        ReflectValue::Layer(l) => {
            CellValue::Text(crate::panels::layers::layer_display_name(board, *l))
        }
        ReflectValue::Layers(s) => CellValue::Text(
            s.iter()
                .map(|l| crate::panels::layers::layer_display_name(board, l))
                .collect::<Vec<_>>()
                .join(","),
        ),
    }
}

fn item_display_label(board: &Board, id: ItemId, uuid: &str) -> String {
    match id.kind {
        ItemKind::Footprint => board
            .footprints
            .iter()
            .nth(id.index as usize)
            .map(|fp| fp.reference.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| uuid.to_owned()),
        ItemKind::Pad => board
            .footprints
            .iter()
            .nth(id.index as usize)
            .and_then(|fp| {
                fp.pads
                    .get(id.sub as usize)
                    .map(|p| format!("{}.{}", fp.reference, p.number))
            })
            .unwrap_or_else(|| uuid.to_owned()),
        _ => tr!(
            "object-list-item-label",
            context: "Fallback display label for an object in the Object List panel",
            kind = crate::i18n::object_kind(id.kind.name()),
            id = &uuid[..uuid.len().min(8)]
        ),
    }
}

fn shared_descriptors(kinds: &[ItemKind]) -> Vec<PropertyDesc> {
    if kinds.is_empty() {
        return Vec::new();
    }
    let mut shared = descriptors(kinds[0]);
    for &other in &kinds[1..] {
        let other_descs = descriptors(other);
        shared.retain_mut(|d| {
            if let Some(m) = other_descs.iter().find(|o| o.name == d.name && o.ty == d.ty) {
                if m.read_only {
                    d.read_only = true;
                }
                true
            } else {
                false
            }
        });
    }
    shared
}

fn collect_all_board_items(board: &Board) -> Vec<(String, ItemId)> {
    let mut out = Vec::new();
    macro_rules! push_store {
        ($store:expr, $kind:expr) => {
            for (idx, item) in $store.iter().enumerate() {
                out.push((item.uuid.clone(), ItemId::new($kind, idx as u32)));
            }
        };
    }
    push_store!(board.footprints, ItemKind::Footprint);
    push_store!(board.tracks, ItemKind::Track);
    push_store!(board.vias, ItemKind::Via);
    push_store!(board.zones, ItemKind::Zone);
    push_store!(board.texts, ItemKind::Text);
    push_store!(board.graphics, ItemKind::Graphic);
    push_store!(board.dimensions, ItemKind::Dimension);
    push_store!(board.groups, ItemKind::Group);
    push_store!(board.areas, ItemKind::Area);
    for (fp_idx, fp) in board.footprints.iter().enumerate() {
        for (pad_idx, pad) in fp.pads.iter().enumerate() {
            out.push((pad.uuid.clone(), ItemId::pad(fp_idx as u32, pad_idx as u32)));
        }
    }
    out
}

fn build_all_items_list(snapshot: &Snapshot, unit: LengthUnit, version: u64) -> ComputedList {
    let board = &snapshot.board;
    let items = collect_all_board_items(board);
    let columns_meta = vec![
        ColumnMeta {
            prop_name: "Kind".to_owned(),
            title: tr!("object-list-col-kind", context: "Object list column: object kind"),
            ty: ValueType::Str,
            read_only: true,
        },
        ColumnMeta {
            prop_name: "Name".to_owned(),
            title: tr!("object-list-col-summary", context: "Object list column: object name or reference"),
            ty: ValueType::Str,
            read_only: true,
        },
        ColumnMeta {
            prop_name: "Layer".to_owned(),
            title: tr!("object-list-col-layer", context: "Object list column: layer"),
            ty: ValueType::Layer,
            read_only: false,
        },
        ColumnMeta {
            prop_name: "Net".to_owned(),
            title: tr!("object-list-col-net", context: "Object list column: net"),
            ty: ValueType::Net,
            read_only: false,
        },
        ColumnMeta {
            prop_name: "Locked".to_owned(),
            title: tr!("object-list-col-locked", context: "Object list column: locked"),
            ty: ValueType::Bool,
            read_only: false,
        },
        ColumnMeta {
            prop_name: "UUID".to_owned(),
            title: tr!("object-list-col-uuid", context: "Object list column: UUID"),
            ty: ValueType::Str,
            read_only: true,
        },
    ];
    let columns = vec![
        TableColumn {
            id: "Kind".to_owned(),
            title: columns_meta[0].title.clone(),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 90.0,
        },
        TableColumn {
            id: "Name".to_owned(),
            title: columns_meta[1].title.clone(),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 130.0,
        },
        TableColumn {
            id: "Layer".to_owned(),
            title: columns_meta[2].title.clone(),
            unit: None,
            kind: ColumnKind::Text,
            editable: true,
            default_width: 100.0,
        },
        TableColumn {
            id: "Net".to_owned(),
            title: columns_meta[3].title.clone(),
            unit: None,
            kind: ColumnKind::Text,
            editable: true,
            default_width: 110.0,
        },
        TableColumn {
            id: "Locked".to_owned(),
            title: columns_meta[4].title.clone(),
            unit: None,
            kind: ColumnKind::Check,
            editable: true,
            default_width: 72.0,
        },
        TableColumn {
            id: "UUID".to_owned(),
            title: columns_meta[5].title.clone(),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 220.0,
        },
    ];

    let mut rows = Vec::with_capacity(items.len());
    let mut row_targets = Vec::with_capacity(items.len());
    for (idx, (uuid, id)) in items.into_iter().enumerate() {
        let label = item_display_label(board, id, &uuid);
        let layer_val = get_prop(snapshot, id, "Layer")
            .ok()
            .map(|v| reflect_to_cell(board, &v, unit));
        let net_val = get_prop(snapshot, id, "Net")
            .ok()
            .map(|v| reflect_to_cell(board, &v, unit));
        let locked_val = get_prop(snapshot, id, "Locked")
            .ok()
            .and_then(|v| match v {
                ReflectValue::Bool(b) => Some(b),
                _ => None,
            });
        let editable_cells = vec![
            false,
            false,
            layer_val.is_some(),
            net_val.is_some(),
            locked_val.is_some(),
            false,
        ];
        rows.push(TableRow {
            id: (idx as RowId) + 1,
            cells: vec![
                CellValue::Text(crate::i18n::object_kind(id.kind.name())),
                CellValue::Text(label.clone()),
                layer_val.unwrap_or_else(|| CellValue::Text(String::new())),
                net_val.unwrap_or_else(|| CellValue::Text(String::new())),
                CellValue::Bool(locked_val.unwrap_or(false)),
                CellValue::Text(uuid.clone()),
            ],
            editable_cells: Some(editable_cells),
        });
        row_targets.push(RowTarget { uuid, label });
    }

    ComputedList {
        model: TableModel {
            version,
            columns,
            rows,
            empty_message: tr!(
                "object-list-empty-rows",
                context: "Empty message when the board has no objects"
            ),
        },
        columns: columns_meta,
        row_targets,
    }
}

fn build_object_list(
    snapshot: &Snapshot,
    uuids: &[String],
    unit: LengthUnit,
    version: u64,
) -> ComputedList {
    if uuids.is_empty() {
        return build_all_items_list(snapshot, unit, version);
    }

    let board = &snapshot.board;
    let mut resolved = Vec::with_capacity(uuids.len());
    let mut kinds = Vec::new();
    for uuid in uuids {
        if let Some(id) = resolve_item_id(board, uuid) {
            if !kinds.contains(&id.kind) {
                kinds.push(id.kind);
            }
            resolved.push((uuid.clone(), id));
        }
    }

    if resolved.is_empty() {
        return build_all_items_list(snapshot, unit, version);
    }

    let mut descs = shared_descriptors(&kinds);
    // Keep UUID at the end so primary editable columns fit in the viewport without clipping.
    descs.sort_by_key(|d| d.name == "UUID");
    let mut columns = Vec::with_capacity(descs.len());
    let mut columns_meta = Vec::with_capacity(descs.len());
    for desc in &descs {
        columns.push(TableColumn {
            id: desc.name.to_owned(),
            title: crate::i18n::property_title(desc.name, desc.title),
            unit: column_unit_for(desc, unit),
            kind: column_kind_for(desc.ty),
            editable: !desc.read_only,
            default_width: default_width_for(desc),
        });
        columns_meta.push(ColumnMeta {
            prop_name: desc.name.to_owned(),
            title: crate::i18n::property_title(desc.name, desc.title),
            ty: desc.ty,
            read_only: desc.read_only,
        });
    }

    let mut rows = Vec::with_capacity(resolved.len());
    let mut row_targets = Vec::with_capacity(resolved.len());
    for (idx, (uuid, id)) in resolved.into_iter().enumerate() {
        let mut cells = Vec::with_capacity(descs.len());
        for desc in &descs {
            let cell = match get_prop(snapshot, id, desc.name) {
                Ok(v) => reflect_to_cell(board, &v, unit),
                Err(_) => CellValue::Text(String::new()),
            };
            cells.push(cell);
        }
        rows.push(TableRow {
            id: (idx as RowId) + 1,
            cells,
            editable_cells: None,
        });
        row_targets.push(RowTarget {
            label: item_display_label(board, id, &uuid),
            uuid,
        });
    }

    ComputedList {
        model: TableModel {
            version,
            columns,
            rows,
            empty_message: tr!(
                "object-list-empty-rows",
                context: "Empty message when the board has no objects"
            ),
        },
        columns: columns_meta,
        row_targets,
    }
}

fn format_cell_for_object_set(value: &CellValue, ty: ValueType, unit: LengthUnit) -> String {
    match (value, ty) {
        (CellValue::Bool(b), _) => b.to_string(),
        (CellValue::Number { value: n, .. }, ValueType::Length) => {
            format!("{n}{}", unit.suffix())
        }
        (CellValue::Number { value: n, .. }, ValueType::Angle) => format!("{n}deg"),
        (CellValue::Number { value: n, .. }, ValueType::Int) => {
            format!("{}", n.round() as i64)
        }
        (CellValue::Number { value: n, .. }, _) => format_number_clean(*n),
        (CellValue::Text(s), ValueType::OptLength) => {
            let t = s.trim();
            if t != "-" && t.parse::<f64>().is_ok() {
                format!("{t}{}", unit.suffix())
            } else {
                t.to_owned()
            }
        }
        (CellValue::Text(s), _) | (CellValue::Marked { text: s, .. }, _) => s.clone(),
    }
}

fn validate_and_format_paste_value(
    raw: &str,
    ty: ValueType,
    unit: LengthUnit,
) -> Result<String, ()> {
    let trimmed = raw.trim();
    match ty {
        ValueType::Bool => match trimmed.to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" => Ok("true".to_owned()),
            "false" | "0" | "no" => Ok("false".to_owned()),
            _ => Err(()),
        },
        ValueType::Int => trimmed.parse::<i64>().map(|v| v.to_string()).map_err(|_| ()),
        ValueType::Float => trimmed
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(format_number_clean)
            .ok_or(()),
        ValueType::OptFloat => {
            if trimmed == "-" || trimmed.is_empty() {
                Ok("-".to_owned())
            } else {
                trimmed
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .map(format_number_clean)
                    .ok_or(())
            }
        }
        ValueType::Length => {
            if let Ok(v) = trimmed.parse::<f64>()
                && v.is_finite()
            {
                return Ok(format!("{v}{}", unit.suffix()));
            }
            if parse_length(trimmed, unit).is_ok() {
                Ok(trimmed.to_owned())
            } else {
                Err(())
            }
        }
        ValueType::OptLength => {
            if trimmed == "-" || trimmed.is_empty() {
                Ok("-".to_owned())
            } else if let Ok(v) = trimmed.parse::<f64>()
                && v.is_finite()
            {
                Ok(format!("{v}{}", unit.suffix()))
            } else if parse_length(trimmed, unit).is_ok() {
                Ok(trimmed.to_owned())
            } else {
                Err(())
            }
        }
        ValueType::Angle => trimmed
            .strip_suffix("deg")
            .unwrap_or(trimmed)
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| format!("{v}deg"))
            .ok_or(()),
        ValueType::OptAngle => {
            if trimmed == "-" || trimmed.is_empty() {
                Ok("-".to_owned())
            } else {
                trimmed
                    .strip_suffix("deg")
                    .unwrap_or(trimmed)
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .map(|v| format!("{v}deg"))
                    .ok_or(())
            }
        }
        ValueType::Str
        | ValueType::Point
        | ValueType::Size
        | ValueType::Net
        | ValueType::Layer
        | ValueType::Layers => Ok(trimmed.to_owned()),
    }
}

/// Dockable Object List panel (ARCH_UI_010, UIG-101, UIG-102).
pub struct ObjectListPanel {
    table_state: ItemTableState,
    table_selection: HashSet<RowId>,
    worker: Option<ListWorker>,
    cached_key: Option<ListKey>,
    pending_gen: Option<u64>,
    model_version: u64,
    sized_columns: Vec<(String, String)>,
    computed: Option<ComputedList>,
    last_copied_tsv: Option<String>,
    pending_paste_rx: Option<Receiver<Reply>>,
    error_message: Option<String>,
}

impl Default for ObjectListPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl ObjectListPanel {
    pub fn new() -> Self {
        let mut table_state = ItemTableState::new(egui::Id::unique("object_list_table"));
        table_state.snap_to_whole_rows = true;
        Self {
            table_state,
            table_selection: HashSet::new(),
            worker: None,
            cached_key: None,
            pending_gen: None,
            model_version: 0,
            sized_columns: Vec::new(),
            computed: None,
            last_copied_tsv: None,
            pending_paste_rx: None,
            error_message: None,
        }
    }

    /// Default placement: hidden on the bottom dock edge.
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Bottom)
    }

    /// Register the Object List panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    fn selection_uuids(state: &ShellState) -> Vec<String> {
        state
            .handle
            .dispatcher()
            .and_then(|d| {
                d.as_any()
                    .downcast_ref::<Registry>()
                    .map(|r| r.selection().items())
            })
            .unwrap_or_else(|| state.editor.selection.items().to_vec())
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

    fn apply_cell_edit(&mut self, state: &mut ShellState, edit: CellEdit, unit: LengthUnit) {
        let Some(computed) = &self.computed else {
            return;
        };
        let Some(col_meta) = computed.columns.get(edit.col) else {
            return;
        };
        if col_meta.read_only {
            return;
        }
        let Some(row_idx) = computed.model.rows.iter().position(|r| r.id == edit.row_id) else {
            return;
        };
        let Some(target) = computed.row_targets.get(row_idx) else {
            return;
        };
        let raw_val = format_cell_for_object_set(&edit.value, col_meta.ty, unit);
        let val_str = state.snapshot.as_ref().map_or(raw_val.clone(), |snap| {
            crate::panels::layers::map_layer_edit_value(&snap.board, &col_meta.prop_name, &raw_val)
        });
        let props = format!("{}={val_str}", col_meta.prop_name);
        self.error_message = None;
        state.send_command(
            "object.set",
            Params::new()
                .text("target", &target.uuid)
                .text("props", &props),
        );
    }

    fn selected_display_rows(&self) -> Vec<(usize, usize)> {
        let Some(computed) = &self.computed else {
            return Vec::new();
        };
        let mut selected = Vec::new();
        for (entry_idx, entry) in self.table_state.entries().iter().enumerate() {
            if let DisplayEntry::Row { row_idx } = entry {
                let row_id = computed.model.rows[*row_idx].id;
                if self.table_selection.contains(&row_id) {
                    selected.push((entry_idx, *row_idx));
                }
            }
        }
        if selected.is_empty()
            && let Some(focused_entry) = self.table_state.focused_row
            && let Some(DisplayEntry::Row { row_idx }) =
                self.table_state.entries().get(focused_entry)
        {
            selected.push((focused_entry, *row_idx));
        }
        selected
    }

    fn copy_selected_to_clipboard(&mut self, ctx: &egui::Context) {
        let Some(computed) = &self.computed else {
            return;
        };
        let rows = self.selected_display_rows();
        if rows.is_empty() {
            return;
        }
        let tsv: String = rows
            .into_iter()
            .map(|(_, row_idx)| {
                computed.model.rows[row_idx]
                    .cells
                    .iter()
                    .map(|c| c.display_str().replace(['\t', '\n', '\r'], " "))
                    .collect::<Vec<_>>()
                    .join("\t")
            })
            .collect::<Vec<_>>()
            .join("\n");
        ctx.copy_text(tsv.clone());
        self.last_copied_tsv = Some(tsv);
    }

    fn apply_paste(&mut self, state: &mut ShellState, raw_text: &str, unit: LengthUnit) {
        let Some(computed) = &self.computed else {
            return;
        };
        let grid: Vec<Vec<&str>> = raw_text
            .lines()
            .filter(|l| !l.is_empty())
            .map(|l| l.split('\t').collect())
            .collect();
        if grid.is_empty() {
            self.error_message = Some(tr!(
                "object-list-paste-empty",
                context: "Error when pasting empty clipboard text into Object List"
            ));
            return;
        }

        let selected = self.selected_display_rows();
        if selected.is_empty() {
            self.error_message = Some(tr!(
                "object-list-paste-no-target",
                context: "Error when pasting into Object List with no selected or focused row"
            ));
            return;
        }

        let visible_rows: Vec<usize> = self
            .table_state
            .entries()
            .iter()
            .filter_map(|e| match e {
                DisplayEntry::Row { row_idx } => Some(*row_idx),
                DisplayEntry::Group { .. } => None,
            })
            .collect();

        let paste_rows = grid.len();
        let paste_cols = grid[0].len();
        let is_full_row_paste = paste_cols > 1 && paste_cols == computed.model.columns.len();
        let anchor_col = if is_full_row_paste {
            0
        } else {
            self.table_state
                .focused_col
                .min(computed.model.columns.len().saturating_sub(1))
        };

        // Resolve target (row_idx, col_idx, raw_cell_text, display_row_num) triples.
        let mut assignments: Vec<(usize, usize, &str, usize)> = Vec::new();
        if paste_rows == 1 && paste_cols == 1 {
            let val = grid[0][0];
            for (pos, &(_, row_idx)) in selected.iter().enumerate() {
                assignments.push((row_idx, anchor_col, val, pos + 1));
            }
        } else if paste_rows == 1 {
            for (pos, &(_, row_idx)) in selected.iter().enumerate() {
                for (dc, &val) in grid[0].iter().enumerate() {
                    assignments.push((row_idx, anchor_col + dc, val, pos + 1));
                }
            }
        } else if selected.len() > 1 {
            for (r_off, line) in grid.iter().enumerate() {
                let Some(&(_, row_idx)) = selected.get(r_off) else {
                    break;
                };
                for (dc, &val) in line.iter().enumerate() {
                    assignments.push((row_idx, anchor_col + dc, val, r_off + 1));
                }
            }
        } else {
            let start_row_idx = selected[0].1;
            let start_vis = visible_rows
                .iter()
                .position(|&r| r == start_row_idx)
                .unwrap_or(0);
            for (r_off, line) in grid.iter().enumerate() {
                let Some(&row_idx) = visible_rows.get(start_vis + r_off) else {
                    break;
                };
                for (dc, &val) in line.iter().enumerate() {
                    assignments.push((row_idx, anchor_col + dc, val, r_off + 1));
                }
            }
        }

        let mut batch = Vec::with_capacity(assignments.len());
        for (row_idx, col_idx, raw_cell, display_row_num) in assignments {
            let target = &computed.row_targets[row_idx];
            let Some(col_meta) = computed.columns.get(col_idx) else {
                let cell = tr!(
                    "object-list-cell-column-fallback",
                    context: "Fallback cell coordinate label when column is out of range",
                    row = display_row_num,
                    label = target.label.as_str(),
                    column = col_idx + 1
                );
                self.error_message = Some(tr!(
                    "object-list-paste-out-of-range",
                    context: "Error when paste exceeds table columns",
                    cell = cell
                ));
                return;
            };
            let cell_name = tr!(
                "object-list-cell-name",
                context: "Cell coordinate label in Object List error messages",
                row = display_row_num,
                label = target.label.as_str(),
                column = col_meta.title.as_str()
            );

            let editable = computed.model.rows[row_idx]
                .editable_cells
                .as_ref()
                .and_then(|flags| flags.get(col_idx).copied())
                .unwrap_or(!col_meta.read_only);
            if !editable {
                if is_full_row_paste {
                    continue;
                }
                self.error_message = Some(tr!(
                    "object-list-paste-readonly",
                    context: "Error when pasting into a read-only cell",
                    cell = cell_name
                ));
                return;
            }

            let Ok(formatted) = validate_and_format_paste_value(raw_cell, col_meta.ty, unit) else {
                self.error_message = Some(tr!(
                    "object-list-paste-invalid",
                    context: "Error when a pasted cell value fails validation",
                    cell = cell_name,
                    value = raw_cell.trim()
                ));
                return;
            };
            let formatted = state.snapshot.as_ref().map_or(formatted.clone(), |snap| {
                crate::panels::layers::map_layer_edit_value(
                    &snap.board,
                    &col_meta.prop_name,
                    &formatted,
                )
            });

            batch.push(BatchCommand {
                id: "object.set".to_owned(),
                params: Params::new()
                    .text("target", &target.uuid)
                    .text("props", &format!("{}={formatted}", col_meta.prop_name)),
                error_context: Some(cell_name),
            });
        }

        if batch.is_empty() {
            return;
        }

        self.error_message = None;
        let commit_title = tr!(
            "object-list-paste-commit-title",
            context: "Undo history title for pasting cells in Object List"
        );
        self.pending_paste_rx = Some(state.handle.invoke_batch(commit_title, batch));
    }
}

impl Panel for ObjectListPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!(
            "panel-object-list-title",
            context: "Title of the Object List panel"
        )
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();

        if let Some(rx) = self.pending_paste_rx.take() {
            match rx.try_recv() {
                Ok(reply) => {
                    if reply.is_error {
                        self.error_message = Some(reply.text.clone());
                        state.status.set_transient(reply.text.clone());
                    }
                    if !reply.text.is_empty() {
                        state.log.push(reply.text);
                    }
                }
                Err(TryRecvError::Empty) => {
                    self.pending_paste_rx = Some(rx);
                }
                Err(TryRecvError::Disconnected) => {}
            }
        }

        let Some(snapshot) = state.snapshot.as_ref().map(Arc::clone) else {
            let msg = tr!(
                "panel-object-list-empty",
                context: "Placeholder when no board is open in the Object List panel"
            );
            Self::draw_placeholder(ui, &tokens, &msg);
            return;
        };

        let unit = Self::active_unit(state);
        let uuids = Self::selection_uuids(state);

        let key = ListKey {
            snapshot_rev: snapshot.rev,
            board_ptr: Arc::as_ptr(&snapshot.board) as usize,
            uuids: uuids.clone(),
            unit,
            locale: crate::i18n::locale(),
        };

        if self.cached_key.as_ref() != Some(&key) {
            if self
                .cached_key
                .as_ref()
                .is_some_and(|prev| prev.uuids != key.uuids)
            {
                self.table_selection.clear();
                self.table_state.editing = None;
            }
            self.model_version += 1;
            let worker = self.worker.get_or_insert_with(ListWorker::new);
            let req_gen =
                worker.submit(snapshot, uuids.clone(), unit, self.model_version, ui.ctx().clone());
            self.cached_key = Some(key);
            self.pending_gen = Some(req_gen);
        }

        if let (Some(worker), Some(expected)) = (&self.worker, self.pending_gen)
            && let Some(computed) = worker.poll(expected)
        {
            self.computed = Some(computed);
            self.pending_gen = None;
        }

        let Some(computed) = self.computed.as_ref() else {
            let msg = tr!(
                "object-list-loading",
                context: "Status text while object list table is computing"
            );
            Self::draw_placeholder(ui, &tokens, &msg);
            return;
        };

        let mut copy_clicked = false;
        let mut paste_clicked = false;
        ui.horizontal(|ui| {
            let scope_text = if uuids.is_empty() {
                tr!(
                    "object-list-scope-all",
                    context: "Object list header showing total board object count",
                    count = computed.model.rows.len()
                )
            } else {
                tr!(
                    "object-list-scope-selected",
                    context: "Object list header showing selected object count",
                    count = computed.model.rows.len()
                )
            };
            ui.label(
                RichText::new(scope_text)
                    .font(tokens.text_small.clone())
                    .color(tokens.fg_inactive),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let paste_lbl = tr!("object-list-paste", context: "Paste cells button in Object List");
                if ui
                    .add_enabled(self.last_copied_tsv.is_some(), egui::Button::new(paste_lbl))
                    .clicked()
                {
                    paste_clicked = true;
                }
                let copy_lbl = tr!("object-list-copy", context: "Copy rows button in Object List");
                if ui.button(copy_lbl).clicked() {
                    copy_clicked = true;
                }
            });
        });

        if let Some(err) = &self.error_message {
            let resp = ui.label(
                RichText::new(err)
                    .font(tokens.text_small.clone())
                    .color(tokens.fg_negative),
            );
            crate::a11y::label_response(&resp, egui::accesskit::Role::Label, err);
        }

        // Borrowed, never copied: the table lists the whole board and only its visible rows are
        // laid out (T3.201).
        let table_model = &computed.model;
        let col_sig: Vec<(String, String)> = table_model
            .columns
            .iter()
            .map(|c| (c.id.clone(), c.header_label()))
            .collect();
        if self.sized_columns != col_sig
            || self.table_state.column_widths.len() != table_model.columns.len()
        {
            size_columns_to_content(ui, &tokens, table_model, &mut self.table_state);
            self.sized_columns = col_sig;
        }
        let out = ItemTable::show(
            ui,
            &tokens,
            table_model,
            &mut self.table_state,
            &self.table_selection,
        );

        let (body_has_focus, filter_has_focus) = ui.ctx().memory(|m| {
            (
                m.has_focus(self.table_state.body_id()),
                m.has_focus(self.table_state.id.with("filter")),
            )
        });
        let pasted_event = if self.table_state.editing.is_none() && body_has_focus && !filter_has_focus {
            ui.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Paste(text) => Some(text.clone()),
                    _ => None,
                })
            })
        } else {
            None
        };

        if let Some(next_sel) = out.selection_change {
            self.table_selection = next_sel;
        }
        if let Some(tsv) = out.copied_tsv {
            self.last_copied_tsv = Some(tsv);
        }
        if copy_clicked {
            self.copy_selected_to_clipboard(ui.ctx());
        }
        if let Some(edit) = out.edited_cell {
            self.apply_cell_edit(state, edit, unit);
        }
        if let Some(text) = pasted_event {
            self.apply_paste(state, &text, unit);
        } else if paste_clicked
            && let Some(text) = self.last_copied_tsv.clone()
        {
            self.apply_paste(state, &text, unit);
        }
    }
}

fn size_columns_to_content(
    ui: &egui::Ui,
    tokens: &Tokens,
    model: &TableModel,
    state: &mut ItemTableState,
) {
    let pad = tokens.space_m * 2.0;
    let sort_triangle_reserve = 12.0;
    let mut widths = Vec::with_capacity(model.columns.len());
    let mut uuid_idx = None;
    let mut uuid_min_w = 0.0_f32;
    let mut other_sum = 0.0_f32;

    for (col_idx, col) in model.columns.iter().enumerate() {
        let hdr_label = col.header_label();
        let hdr_w = ui.fonts_mut(|f| {
            f.layout_no_wrap(hdr_label, tokens.text_heading.clone(), tokens.fg_text)
                .size()
                .x
        }) + pad
            + sort_triangle_reserve;

        if col.id == "UUID" {
            uuid_idx = Some(col_idx);
            uuid_min_w = hdr_w.ceil().max(48.0);
            widths.push(uuid_min_w);
            continue;
        }

        let content_w = match col.kind {
            ColumnKind::Check => 24.0 + pad,
            ColumnKind::Text | ColumnKind::Number => {
                // Find the longest cell text by byte length first to stay < 1 ms (UIG-107).
                let mut longest = String::new();
                for row in &model.rows {
                    if let Some(cell) = row.cells.get(col_idx) {
                        let s = cell.display_str();
                        if s.len() > longest.len() {
                            longest = s.to_owned();
                        }
                    }
                }
                if longest.is_empty() {
                    0.0
                } else {
                    ui.fonts_mut(|f| {
                        f.layout_no_wrap(longest, tokens.text_body.clone(), tokens.fg_text)
                            .size()
                            .x
                    }) + pad
                        + 2.0
                }
            }
        };

        let w = hdr_w.max(content_w).ceil().max(36.0);
        other_sum += w;
        widths.push(w);
    }

    if let Some(idx) = uuid_idx {
        let avail_w = ui.available_width();
        widths[idx] = (avail_w - other_sum).max(uuid_min_w);
    }

    state.column_widths = widths;
}
