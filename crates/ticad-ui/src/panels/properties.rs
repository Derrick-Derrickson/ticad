//! Dockable Properties panel: selection inspection/editing with mixed-value handling
//! and board-level settings & statistics when nothing is selected (T2.111, REQ_UI_147,
//! REQ_UI_148, REQ_UI_149, ARCH_UI_010, UIG-095 to UIG-099).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use egui::RichText;
use ticad_core::Snapshot;
use ticad_edit::props::{descriptors, get as get_prop, PropertyDesc};
use ticad_edit::registry::Registry;
use ticad_edit::view_fit::board_outline_bounds;
use ticad_engine::command::Params;
use ticad_model::item::ItemKind;
use ticad_model::numeric::{LengthUnit, Udeg, UDEG_PER_DEG};
use ticad_model::reflect::Value as ReflectValue;
use ticad_model::units::Nm;
use ticad_model::Board;

use crate::app::{Shell, ShellState};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tokens::Tokens;
use crate::tr;
use crate::widgets::{
    FieldKind, FieldValue, FormEdit, FormField, FormSection, PropertyForm, PropertyFormOptions,
};

/// Stable panel identifier used in saved layouts and `panel.show properties` (UIG-021).
pub const PANEL_ID: &str = "properties";

#[derive(Clone, PartialEq, Eq)]
struct SelectionKey {
    snapshot_rev: u64,
    board_ptr: usize,
    uuids: Vec<String>,
    unit: LengthUnit,
}

/// Computed form model for the current selection.
#[derive(Clone, Debug)]
pub struct ComputedSelection {
    pub sections: Vec<FormSection>,
    pub uuids: Vec<String>,
    pub item_count: usize,
}

struct ComputeRequest {
    request_gen: u64,
    snapshot: Arc<Snapshot>,
    uuids: Vec<String>,
    unit: LengthUnit,
    ctx: egui::Context,
}

struct ComputeResult {
    request_gen: u64,
    computed: ComputedSelection,
}

#[derive(Default)]
struct WorkerQueue {
    pending: Option<ComputeRequest>,
    shutdown: bool,
}

struct PropertyWorker {
    queue: Arc<(Mutex<WorkerQueue>, Condvar)>,
    active_gen: Arc<AtomicU64>,
    rx: Receiver<ComputeResult>,
    thread: Option<JoinHandle<()>>,
}

impl PropertyWorker {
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
                let computed = compute_selection_properties(&req.snapshot, &req.uuids, req.unit);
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

    fn submit(&self, snapshot: Arc<Snapshot>, uuids: Vec<String>, unit: LengthUnit, ctx: egui::Context) -> u64 {
        let request_gen = self.active_gen.fetch_add(1, Ordering::Relaxed) + 1;
        let (lock, cvar) = &*self.queue;
        {
            let mut guard = lock.lock().unwrap();
            guard.pending = Some(ComputeRequest {
                request_gen,
                snapshot,
                uuids,
                unit,
                ctx,
            });
        }
        cvar.notify_one();
        request_gen
    }

    fn poll(&self, expected_gen: u64) -> Option<ComputedSelection> {
        let mut latest = None;
        while let Ok(res) = self.rx.try_recv() {
            if res.request_gen == expected_gen {
                latest = Some(res.computed);
            }
        }
        latest
    }
}

impl Drop for PropertyWorker {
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

pub(crate) fn resolve_item_id(board: &Board, uuid: &str) -> Option<ticad_model::item::ItemId> {
    use ticad_model::item::ItemId;
    macro_rules! check_store {
        ($store:expr, $kind:expr) => {
            if let Some(slot) = $store.by_uuid(uuid)
                && let Some(pos) = $store.position_of(slot)
            {
                return Some(ItemId::new($kind, pos as u32));
            }
        };
    }
    check_store!(board.tracks, ItemKind::Track);
    check_store!(board.vias, ItemKind::Via);
    check_store!(board.footprints, ItemKind::Footprint);
    check_store!(board.zones, ItemKind::Zone);
    check_store!(board.graphics, ItemKind::Graphic);
    check_store!(board.stackups, ItemKind::Stackup);
    check_store!(board.padstacks, ItemKind::Padstack);
    check_store!(board.pad_shapes, ItemKind::PadShape);
    check_store!(board.areas, ItemKind::Area);
    check_store!(board.variants, ItemKind::Variant);
    check_store!(board.groups, ItemKind::Group);
    check_store!(board.generated, ItemKind::Generated);
    check_store!(board.fab_notes, ItemKind::FabNote);
    check_store!(board.regions, ItemKind::Region);
    check_store!(board.texts, ItemKind::Text);
    check_store!(board.dimensions, ItemKind::Dimension);
    check_store!(board.tables, ItemKind::Table);
    check_store!(board.barcodes, ItemKind::Barcode);
    check_store!(board.leaders, ItemKind::Leader);
    for (fp_idx, fp) in board.footprints.iter().enumerate() {
        for (pad_idx, pad) in fp.pads.iter().enumerate() {
            if pad.uuid == uuid {
                return Some(ItemId::pad(fp_idx as u32, pad_idx as u32));
            }
        }
    }
    None
}

/// Compute shared property descriptors and merged/mixed values for `uuids` on `snapshot`.
pub fn compute_selection_properties(
    snapshot: &Snapshot,
    uuids: &[String],
    unit: LengthUnit,
) -> ComputedSelection {
    let board = &snapshot.board;
    let mut resolved = Vec::with_capacity(uuids.len());
    let mut kinds: Vec<ItemKind> = Vec::new();
    for uuid in uuids {
        if let Some(id) = resolve_item_id(board, uuid) {
            if !kinds.contains(&id.kind) {
                kinds.push(id.kind);
            }
            resolved.push((uuid.clone(), id));
        }
    }

    if resolved.is_empty() {
        return ComputedSelection {
            sections: Vec::new(),
            uuids: Vec::new(),
            item_count: 0,
        };
    }

    let mut shared_descs: Vec<PropertyDesc> = descriptors(kinds[0]);
    for &other_kind in &kinds[1..] {
        let other_descs = descriptors(other_kind);
        shared_descs.retain_mut(|d| {
            if let Some(match_desc) = other_descs
                .iter()
                .find(|o| o.name == d.name && o.ty == d.ty)
            {
                if match_desc.read_only {
                    d.read_only = true;
                }
                true
            } else {
                false
            }
        });
    }

    let mut values = BTreeMap::new();
    for desc in &shared_descs {
        let mut iter = resolved.iter();
        let Some((_, first_id)) = iter.next() else {
            continue;
        };
        let Ok(first_val) = get_prop(snapshot, *first_id, desc.name) else {
            values.insert(desc.name.to_owned(), FieldValue::Mixed);
            continue;
        };
        let mut all_equal = true;
        for (_, id) in iter {
            match get_prop(snapshot, *id, desc.name) {
                Ok(v) if v == first_val => {}
                _ => {
                    all_equal = false;
                    break;
                }
            }
        }
        let field_val = if all_equal {
            reflect_value_to_field_value(board, &first_val)
        } else {
            FieldValue::Mixed
        };
        values.insert(desc.name.to_owned(), field_val);
    }

    let layers: Vec<String> = board
        .layers
        .iter()
        .map(crate::panels::layers::layer_def_display_name)
        .collect();
    let nets: Vec<String> = board.nets.as_ref().clone();
    let sections =
        FormSection::from_property_descriptors(&shared_descs, &values, unit, &layers, &nets);
    let resolved_uuids: Vec<String> = resolved.into_iter().map(|(u, _)| u).collect();
    let item_count = resolved_uuids.len();

    ComputedSelection {
        sections,
        uuids: resolved_uuids,
        item_count,
    }
}

fn reflect_value_to_field_value(board: &Board, val: &ReflectValue) -> FieldValue {
    match val {
        ReflectValue::Bool(b) => FieldValue::Bool(*b),
        ReflectValue::Int(i) => FieldValue::Int(*i),
        ReflectValue::Float(f) => FieldValue::Float(*f),
        ReflectValue::OptFloat(o) => FieldValue::OptFloat(*o),
        ReflectValue::Str(s) => FieldValue::Text(s.clone()),
        ReflectValue::Length(nm) => FieldValue::Length(*nm),
        ReflectValue::OptLength(o) => FieldValue::OptLength(*o),
        ReflectValue::Angle(deg) => FieldValue::Angle(deg_to_udeg(*deg)),
        ReflectValue::OptAngle(o) => FieldValue::OptAngle(o.map(deg_to_udeg)),
        ReflectValue::Point(p) => FieldValue::Point(p.x, p.y),
        ReflectValue::Size(w, h) => FieldValue::Size(*w, *h),
        ReflectValue::Net(id) => {
            FieldValue::Net(board.nets.get(id.0 as usize).cloned().unwrap_or_default())
        }
        ReflectValue::Layer(l) => FieldValue::Layer(crate::panels::layers::layer_display_name(board, *l)),
        ReflectValue::Layers(s) => FieldValue::Layers(
            s.iter()
                .map(|l| crate::panels::layers::layer_display_name(board, l))
                .collect(),
        ),
    }
}

fn deg_to_udeg(deg: f64) -> Udeg {
    (deg * UDEG_PER_DEG as f64).round() as Udeg
}

fn unit_choice_str(unit: LengthUnit) -> Option<&'static str> {
    match unit {
        LengthUnit::Mm => Some("mm"),
        LengthUnit::Mil => Some("mil"),
        LengthUnit::In => Some("in"),
        LengthUnit::Um => None,
    }
}

/// Build board-level settings and statistics sections shown when nothing is selected (REQ_UI_149).
pub fn build_board_sections(snapshot: &Snapshot, unit: LengthUnit) -> Vec<FormSection> {
    let board = &snapshot.board;
    let none_label = tr!("properties-board-none", context: "Fallback when no grid or board outline is present");

    let units_field = match unit_choice_str(unit) {
        Some(choice) => FormField::new(
            "board.units",
            tr!("properties-board-units", context: "Board settings label: display units"),
            FieldKind::Choice {
                options: vec!["mm".into(), "mil".into(), "in".into()],
            },
            FieldValue::Text(choice.to_owned()),
        ),
        None => FormField::new(
            "board.units",
            tr!("properties-board-units", context: "Board settings label: display units"),
            FieldKind::Text,
            FieldValue::Text("µm".to_owned()),
        )
        .read_only(true),
    };

    let grid_names: Vec<String> = board.grids.grids.iter().map(|g| g.name.clone()).collect();
    let active_grid = board.grids.active_grid();
    let active_grid_field = if grid_names.is_empty() {
        FormField::new(
            "board.active_grid",
            tr!("properties-board-active-grid", context: "Board settings label: active grid"),
            FieldKind::Text,
            FieldValue::Text(none_label.clone()),
        )
        .read_only(true)
    } else {
        let cur = active_grid
            .map(|g| g.name.clone())
            .unwrap_or_else(|| grid_names[0].clone());
        FormField::new(
            "board.active_grid",
            tr!("properties-board-active-grid", context: "Board settings label: active grid"),
            FieldKind::Choice {
                options: grid_names,
            },
            FieldValue::Text(cur),
        )
    };

    let grid_spacing_field = match active_grid {
        Some(g) => FormField::new(
            "board.grid_spacing",
            tr!("properties-board-grid-spacing", context: "Board settings label: active grid spacing"),
            FieldKind::Size { unit },
            FieldValue::Size(g.spacing_x, g.spacing_y),
        )
        .read_only(true),
        None => FormField::new(
            "board.grid_spacing",
            tr!("properties-board-grid-spacing", context: "Board settings label: active grid spacing"),
            FieldKind::Text,
            FieldValue::Text(none_label.clone()),
        )
        .read_only(true),
    };

    let board_size_field = match board_outline_bounds(snapshot) {
        Some(rect) => {
            let w: Nm = (rect.max.x - rect.min.x).max(0);
            let h: Nm = (rect.max.y - rect.min.y).max(0);
            FormField::new(
                "board.size",
                tr!("properties-board-size", context: "Board settings label: board outline size"),
                FieldKind::Size { unit },
                FieldValue::Size(w, h),
            )
            .read_only(true)
        }
        None => FormField::new(
            "board.size",
            tr!("properties-board-size", context: "Board settings label: board outline size"),
            FieldKind::Text,
            FieldValue::Text(none_label),
        )
        .read_only(true),
    };

    let layers_field = FormField::new(
        "board.layers",
        tr!("properties-board-layers", context: "Board settings label: number of layers"),
        FieldKind::Int,
        FieldValue::Int(board.layers.len() as i64),
    )
    .read_only(true);

    let settings_section = FormSection::new(
        tr!("properties-section-board-settings", context: "Section heading for board settings in Properties panel"),
        vec![
            units_field,
            active_grid_field,
            grid_spacing_field,
            board_size_field,
            layers_field,
        ],
    )
    .with_default_open(true);

    let pad_count: usize = board.footprints.iter().map(|fp| fp.pads.len()).sum();
    let stat_field = |name: &str, title: String, count: usize| {
        FormField::new(name, title, FieldKind::Int, FieldValue::Int(count as i64)).read_only(true)
    };

    let stats_section = FormSection::new(
        tr!("properties-section-board-stats", context: "Section heading for board object counts in Properties panel"),
        vec![
            stat_field("stat.footprints", tr!("properties-stat-footprints", context: "Board statistics: footprints count"), board.footprints.len()),
            stat_field("stat.tracks", tr!("properties-stat-tracks", context: "Board statistics: tracks count"), board.tracks.len()),
            stat_field("stat.vias", tr!("properties-stat-vias", context: "Board statistics: vias count"), board.vias.len()),
            stat_field("stat.pads", tr!("properties-stat-pads", context: "Board statistics: pads count"), pad_count),
            stat_field("stat.zones", tr!("properties-stat-zones", context: "Board statistics: zones count"), board.zones.len()),
            stat_field("stat.nets", tr!("properties-stat-nets", context: "Board statistics: nets count"), board.nets.len()),
            stat_field("stat.graphics", tr!("properties-stat-graphics", context: "Board statistics: graphics count"), board.graphics.len()),
            stat_field("stat.texts", tr!("properties-stat-texts", context: "Board statistics: text items count"), board.texts.len()),
            stat_field("stat.dimensions", tr!("properties-stat-dimensions", context: "Board statistics: dimensions count"), board.dimensions.len()),
        ],
    )
    .with_default_open(true);

    vec![settings_section, stats_section]
}

/// Dockable Properties panel (ARCH_UI_010, UIG-095 to UIG-099).
pub struct PropertiesPanel {
    title: String,
    form: PropertyForm,
    board_form: PropertyForm,
    worker: Option<PropertyWorker>,
    cached_key: Option<SelectionKey>,
    pending_gen: Option<u64>,
    cached_selection: Option<ComputedSelection>,
    cached_board_key: Option<(u64, usize, LengthUnit)>,
    cached_board_sections: Vec<FormSection>,
}

impl Default for PropertiesPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl PropertiesPanel {
    pub fn new() -> Self {
        Self {
            title: tr!("panel-properties-title", context: "Title of the Properties panel"),
            form: PropertyForm::new("properties_panel"),
            board_form: PropertyForm::new("properties_panel_board"),
            worker: None,
            cached_key: None,
            pending_gen: None,
            cached_selection: None,
            cached_board_key: None,
            cached_board_sections: Vec::new(),
        }
    }

    /// Default placement: hidden on the trailing dock edge, matching other trailing panels.
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Trailing)
    }

    /// Register the Properties panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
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

    fn has_edit_set(state: &ShellState) -> bool {
        state
            .handle
            .dispatcher()
            .and_then(|d| {
                d.as_any()
                    .downcast_ref::<Registry>()
                    .map(|r| r.get("edit.set").is_some())
            })
            .unwrap_or(false)
    }

    fn active_unit(state: &ShellState) -> LengthUnit {
        state
            .units_handle
            .as_ref()
            .map_or(LengthUnit::Mm, |u| u.get().unit)
    }

    fn map_layer_edit_value(state: &ShellState, prop_name: &str, value: &str) -> String {
        let lower = prop_name.to_ascii_lowercase();
        let is_layers = lower == "layers";
        let is_single_layer = matches!(lower.as_str(), "layer" | "start_layer" | "end_layer");
        if !is_layers && !is_single_layer {
            return value.to_owned();
        }
        let Some(snap) = state.snapshot.as_ref() else {
            return value.to_owned();
        };
        let resolve_one = |tok: &str| -> String {
            snap.board
                .layer_by_name(tok)
                .map(|id| id.name())
                .unwrap_or_else(|| tok.to_owned())
        };
        if is_layers {
            value
                .split(',')
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(resolve_one)
                .collect::<Vec<_>>()
                .join(",")
        } else {
            resolve_one(value.trim())
        }
    }

    fn dispatch_selection_edits(state: &mut ShellState, uuids: &[String], edits: Vec<FormEdit>) {
        if edits.is_empty() || uuids.is_empty() {
            return;
        }
        if uuids.len() == 1 {
            let target = &uuids[0];
            for edit in edits {
                let val = Self::map_layer_edit_value(state, &edit.name, &edit.value);
                let props = format!("{}={val}", edit.name);
                state.send_command(
                    "object.set",
                    Params::new().text("target", target).text("props", &props),
                );
            }
        } else if Self::has_edit_set(state) {
            let items = uuids.join(" ");
            for edit in edits {
                let val = Self::map_layer_edit_value(state, &edit.name, &edit.value);
                state.send_command(
                    "edit.set",
                    Params::new()
                        .text("name", &edit.name)
                        .text("value", &val)
                        .text("items", &items),
                );
            }
        }
    }

    fn dispatch_board_edits(state: &mut ShellState, edits: Vec<FormEdit>) {
        for edit in edits {
            match edit.name.as_str() {
                "board.units" => {
                    state.send_command("view.units", Params::new().text("unit", &edit.value));
                }
                "board.active_grid" => {
                    state.send_command("grid.set", Params::new().text("name", &edit.value));
                }
                _ => {}
            }
        }
    }
}

impl Panel for PropertiesPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> &str {
        &self.title
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();
        let Some(snapshot) = state.snapshot.as_ref().map(Arc::clone) else {
            let msg = tr!(
                "panel-properties-empty",
                context: "Placeholder when no board is open in the Properties panel"
            );
            Self::draw_placeholder(ui, &tokens, &msg);
            return;
        };

        let unit = Self::active_unit(state);
        let uuids = Self::selection_uuids(state);

        if uuids.is_empty() {
            self.cached_key = None;
            self.pending_gen = None;
            self.cached_selection = None;

            let board_key = (snapshot.rev, Arc::as_ptr(&snapshot.board) as usize, unit);
            if self.cached_board_key != Some(board_key) {
                self.cached_board_sections = build_board_sections(&snapshot, unit);
                self.cached_board_key = Some(board_key);
            }

            let mut opts = PropertyFormOptions::panel(unit).with_fixed_precision_lengths(true);
            opts.label_width = (ui.available_width() * 0.42).clamp(80.0, 140.0);
            let mut edits = Vec::new();
            egui::ScrollArea::vertical()
                .id_salt("properties_panel_scroll")
                .show(ui, |ui| {
                    crate::a11y::record_scroll_clip(ui);
                    edits = self
                        .board_form
                        .show(ui, &self.cached_board_sections, &tokens, &opts);
                });
            Self::dispatch_board_edits(state, edits);
            return;
        }

        let key = SelectionKey {
            snapshot_rev: snapshot.rev,
            board_ptr: Arc::as_ptr(&snapshot.board) as usize,
            uuids: uuids.clone(),
            unit,
        };

        if self.cached_key.as_ref() != Some(&key) {
            if self
                .cached_key
                .as_ref()
                .is_some_and(|prev| prev.uuids != key.uuids || prev.unit != key.unit)
            {
                self.cached_selection = None;
            }
            let worker = self.worker.get_or_insert_with(PropertyWorker::new);
            let req_gen = worker.submit(snapshot, uuids, unit, ui.ctx().clone());
            self.cached_key = Some(key);
            self.pending_gen = Some(req_gen);
        }

        if let (Some(worker), Some(req_gen)) = (&self.worker, self.pending_gen)
            && let Some(computed) = worker.poll(req_gen)
        {
            self.cached_selection = Some(computed);
            self.pending_gen = None;
        }

        let Some(computed) = self.cached_selection.clone() else {
            let msg = tr!(
                "properties-computing",
                context: "Status shown while selection properties are computed off the UI thread"
            );
            Self::draw_placeholder(ui, &tokens, &msg);
            return;
        };

        if computed.sections.is_empty() {
            let msg = tr!(
                "properties-no-shared",
                context: "Placeholder when selected objects share no properties"
            );
            Self::draw_placeholder(ui, &tokens, &msg);
            return;
        }

        let multi_disabled = computed.item_count > 1 && !Self::has_edit_set(state);
        let mut opts = PropertyFormOptions::panel(unit).with_fixed_precision_lengths(true);
        opts.label_width = (ui.available_width() * 0.42).clamp(80.0, 140.0);
        let mut edits = Vec::new();

        egui::ScrollArea::vertical()
            .id_salt("properties_panel_scroll")
            .show(ui, |ui| {
                crate::a11y::record_scroll_clip(ui);
                if computed.item_count > 1 {
                    let count_str = computed.item_count.to_string();
                    let summary = tr!(
                        "properties-selection-count",
                        context: "Header showing number of selected objects in Properties panel",
                        count = count_str
                    );
                    ui.add_space(tokens.space_s * 0.5);
                    ui.horizontal(|ui| {
                        ui.add_space(tokens.space_m);
                        ui.label(
                            RichText::new(summary)
                                .font(tokens.text_small.clone())
                                .color(tokens.fg_inactive),
                        );
                    });
                }

                if multi_disabled {
                    let reason = tr!(
                        "properties-multi-edit-disabled",
                        context: "Reason shown when multi-object editing is unavailable because edit.set is not registered"
                    );
                    ui.add_space(tokens.space_s * 0.5);
                    ui.horizontal(|ui| {
                        ui.add_space(tokens.space_m);
                        ui.label(
                            RichText::new(&reason)
                                .font(tokens.text_small.clone())
                                .color(tokens.fg_inactive),
                        );
                    });
                    ui.add_enabled_ui(false, |ui| {
                        let _ = self.form.show(ui, &computed.sections, &tokens, &opts);
                    });
                } else {
                    edits = self.form.show(ui, &computed.sections, &tokens, &opts);
                }
            });

        Self::dispatch_selection_edits(state, &computed.uuids, edits);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticad_core::Snapshot;
    use ticad_model::board::{DrillInfo, LayerDef, NetId, Track, TrackGeom, UnusedLayers, Via};
    use ticad_model::layer::LayerId;
    use ticad_model::padstack::Padstack;
    use ticad_model::units::Point;

    fn sample_snapshot() -> Snapshot {
        let mut board = Board::default();
        board.layers = vec![
            LayerDef {
                id: LayerId::F_CU,
                kind: "signal".to_owned(),
                user_name: None,
                function: None,
            },
            LayerDef {
                id: LayerId::B_CU,
                kind: "signal".to_owned(),
                user_name: None,
                function: None,
            },
        ];
        board.nets = Arc::new(vec!["".to_owned(), "GND".to_owned(), "VCC".to_owned()]);
        board.tracks.push(Track {
            geom: TrackGeom::Segment {
                a: Point::ZERO,
                b: Point::new(10_000_000, 0),
            },
            width: 250_000,
            layer: LayerId::F_CU,
            net: NetId(1),
            locked: false,
            uuid: "t-1".to_owned(),
        });
        board.tracks.push(Track {
            geom: TrackGeom::Segment {
                a: Point::ZERO,
                b: Point::new(0, 5_000_000),
            },
            width: 400_000,
            layer: LayerId::B_CU,
            net: NetId(2),
            locked: true,
            uuid: "t-2".to_owned(),
        });
        board.vias.push(Via {
            pos: Point::new(1_000_000, 1_000_000),
            size: 800_000,
            drill: 400_000,
            layers: (LayerId::F_CU, LayerId::B_CU),
            net: NetId(2),
            locked: false,
            unused: UnusedLayers::default(),
            padstack: Padstack::default(),
            uuid: "v-1".to_owned(),
            drill_info: DrillInfo::default(),
        });
        Snapshot::new(1, Arc::new(board))
    }

    #[test]
    fn shared_properties_intersect_across_types_and_mark_mixed() {
        let snap = sample_snapshot();
        let computed = compute_selection_properties(
            &snap,
            &["t-1".to_owned(), "v-1".to_owned()],
            LengthUnit::Mm,
        );
        assert_eq!(computed.item_count, 2);

        let field_names: Vec<&str> = computed
            .sections
            .iter()
            .flat_map(|s| s.fields.iter().map(|f| f.name.as_str()))
            .collect();
        assert!(field_names.contains(&"Net"));
        assert!(field_names.contains(&"Locked"));
        assert!(!field_names.contains(&"Start"));
        assert!(!field_names.contains(&"Drill"));

        let net_field = computed
            .sections
            .iter()
            .flat_map(|s| s.fields.iter())
            .find(|f| f.name == "Net")
            .unwrap();
        assert_eq!(net_field.value, FieldValue::Mixed);
    }

    #[test]
    fn board_sections_include_units_grids_size_and_counts() {
        let snap = sample_snapshot();
        let sections = build_board_sections(&snap, LengthUnit::Mm);
        assert_eq!(sections.len(), 2);
        let names: Vec<&str> = sections
            .iter()
            .flat_map(|s| s.fields.iter().map(|f| f.name.as_str()))
            .collect();
        assert!(names.contains(&"board.units"));
        assert!(names.contains(&"board.active_grid"));
        assert!(names.contains(&"board.size"));
        assert!(names.contains(&"stat.tracks"));
        assert!(names.contains(&"stat.vias"));
    }

    #[test]
    fn board_units_um_shows_real_unit_read_only() {
        let snap = sample_snapshot();
        let sections = build_board_sections(&snap, LengthUnit::Um);
        let units = sections[0]
            .fields
            .iter()
            .find(|f| f.name == "board.units")
            .unwrap();
        assert!(units.read_only);
        assert_eq!(units.value, FieldValue::Text("µm".to_owned()));
    }
}
