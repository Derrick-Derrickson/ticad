//! Bidirectional synchronisation between [`ItemTable`] panels and the shared [`EditorState`]
//! selection and net-highlight state (T2.154, REQ_UI_136, REQ_UI_137, REQ_UI_138, ARCH_UI_009,
//! ARCH_UI_010).
//!
//! Panels never wire directly to one another: each table reads and writes only the shared
//! [`EditorState`] (`selection` and `highlighted_nets`) and tracks the last seen revision
//! counters so neither direction triggers a feedback loop.

use std::collections::{BTreeSet, HashSet};

use ticad_core::Snapshot;
use ticad_edit::overlays::markers::{collect_markers, parse_marker_selection_id};
use ticad_edit::prefs::{PrefType, PrefValue, PrefsHandle, Schema, SettingDef};
use ticad_edit::Registry;
use ticad_edit::select_net::collect_net_items;
use ticad_edit::selection::Selection;
use ticad_edit::state::EditorState;
use ticad_edit::view::ViewportSize;
use ticad_edit::view_fit::{fit_margin_from_prefs, selection_bounds, DEFAULT_FIT_MARGIN};
use ticad_engine::command::Params;
use ticad_model::units::Nm;
use ticad_model::{NetId, Rect};

use crate::app::ShellState;
use crate::widgets::item_table::{DisplayEntry, ItemTableState, RowId, TableModel};

/// Preference path controlling whether selecting a row in a list panel zooms the canvas view to
/// that item (REQ_UI_137).
pub const PREF_ZOOM_ON_LIST_SELECTION: &str = "view.zoom_on_list_selection";

const DEFAULT_MARKER_HALF_EXTENT_NM: Nm = 1_000_000;

/// What a row in an [`ItemTable`] represents on the canvas.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TableRowTarget {
    /// A selectable board object UUID (component/footprint, track, via, pad, zone, graphic, text,
    /// group) or DRC violation marker selection ID (`"marker:<key>"`).
    Object(String),
    /// A net highlighted on the canvas when selected in a list.
    Net(NetId),
}

/// Outcome of applying a table selection change to [`EditorState`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyncOutcome {
    pub selection_changed: bool,
    pub highlight_changed: bool,
    pub zoomed: bool,
}

/// Register the `view.zoom_on_list_selection` preference in `schema` (REQ_UI_137).
pub fn register_table_sync_prefs(schema: &mut Schema) {
    if schema.get(PREF_ZOOM_ON_LIST_SELECTION).is_none() {
        let _ = schema.register(
            SettingDef::new(
                PREF_ZOOM_ON_LIST_SELECTION,
                "View",
                "Zoom to panel selection",
                "Automatically zoom the canvas to items selected in list panels.",
                PrefValue::Bool(false),
            )
            .with_type(PrefType::Bool),
        );
    }
}

/// Read whether selecting a row in a list panel should zoom the canvas to the item (REQ_UI_137).
pub fn zoom_on_list_selection_from_prefs(prefs: Option<&PrefsHandle>) -> bool {
    prefs
        .and_then(|p| p.get(PREF_ZOOM_ON_LIST_SELECTION))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// Per-table synchronisation tracker preventing panel-to-panel wiring and feedback loops.
#[derive(Clone, Debug, Default)]
pub struct TableSync {
    last_selection_rev: u64,
    last_highlight_rev: u64,
    last_model_version: Option<u64>,
    initialized: bool,
}

impl TableSync {
    /// Create a new tracker.
    pub fn new() -> Self {
        Self::default()
    }

    /// Pull changes from `editor` (`selection` and `highlighted_nets`) into `table_selection`.
    ///
    /// When the shared state has changed since the last sync (or the table's `model.version`
    /// changed), updates `table_selection` to match and queues a scroll to the first newly
    /// matching row in `table_state` (REQ_UI_138). Returns `true` if `table_selection` changed.
    pub fn sync_from_editor<F>(
        &mut self,
        editor: &EditorState,
        model: &TableModel,
        table_state: &mut ItemTableState,
        table_selection: &mut HashSet<RowId>,
        target_for_row: F,
    ) -> bool
    where
        F: Fn(RowId) -> Option<TableRowTarget>,
    {
        if !self.take_change(editor, model) {
            return false;
        }

        let mut next_sel = HashSet::new();
        if !editor.selection.is_empty() || !editor.highlighted_nets().is_empty() {
            // `Selection::contains` scans the selection; hash it once so a large selection
            // against a large table stays linear (T3.195).
            let selected: HashSet<&str> =
                editor.selection.items().iter().map(String::as_str).collect();
            for row in &model.rows {
                crate::latency::record_ui_item_visit(1);
                let matched = match target_for_row(row.id) {
                    Some(TableRowTarget::Object(id)) => selected.contains(id.as_str()),
                    Some(TableRowTarget::Net(net_id)) => editor.is_net_highlighted(net_id),
                    None => false,
                };
                if matched {
                    next_sel.insert(row.id);
                }
            }
        }
        Self::apply_next(model, table_state, table_selection, next_sel)
    }

    /// [`Self::sync_from_editor`] for tables that can map the shared selection straight to row
    /// IDs: `rows_for_editor` receives the editor and returns the matching rows, so a selection
    /// change costs time in proportion to the selection, not to the table (T3.195).
    pub fn sync_from_editor_rows<F>(
        &mut self,
        editor: &EditorState,
        model: &TableModel,
        table_state: &mut ItemTableState,
        table_selection: &mut HashSet<RowId>,
        rows_for_editor: F,
    ) -> bool
    where
        F: FnOnce(&EditorState) -> HashSet<RowId>,
    {
        if !self.take_change(editor, model) {
            return false;
        }
        let next_sel = if editor.selection.is_empty() && editor.highlighted_nets().is_empty() {
            HashSet::new()
        } else {
            rows_for_editor(editor)
        };
        Self::apply_next(model, table_state, table_selection, next_sel)
    }

    /// Record the current revisions; `false` when nothing changed since the last sync.
    fn take_change(&mut self, editor: &EditorState, model: &TableModel) -> bool {
        let sel_rev = editor.selection.revision();
        let hl_rev = editor.highlight_revision();
        let model_ver = Some(model.version);

        if self.initialized
            && self.last_selection_rev == sel_rev
            && self.last_highlight_rev == hl_rev
            && self.last_model_version == model_ver
        {
            return false;
        }

        self.initialized = true;
        self.last_selection_rev = sel_rev;
        self.last_highlight_rev = hl_rev;
        self.last_model_version = model_ver;
        true
    }

    /// Store `next_sel` and queue a scroll to its first newly matching row; `true` if it changed.
    fn apply_next(
        model: &TableModel,
        table_state: &mut ItemTableState,
        table_selection: &mut HashSet<RowId>,
        next_sel: HashSet<RowId>,
    ) -> bool {
        if next_sel == *table_selection {
            return false;
        }

        if !next_sel.is_empty()
            && let Some(scroll_id) = first_matching_row(model, table_state, &next_sel, table_selection)
        {
            table_state.scroll_to_row(scroll_id);
        }

        *table_selection = next_sel;
        true
    }

    /// Push a user selection change from an [`ItemTable`] into `editor` (REQ_UI_136) and
    /// optionally zoom `editor.view` to the selected items (REQ_UI_137).
    #[allow(clippy::too_many_arguments)]
    pub fn apply_to_editor<F>(
        &mut self,
        editor: &mut EditorState,
        snapshot: Option<&Snapshot>,
        prefs: Option<&PrefsHandle>,
        viewport: ViewportSize,
        next_selection: HashSet<RowId>,
        table_selection: &mut HashSet<RowId>,
        has_object_rows: bool,
        has_net_rows: bool,
        target_for_row: F,
    ) -> SyncOutcome
    where
        F: Fn(RowId) -> Option<TableRowTarget>,
    {
        *table_selection = next_selection;

        let mut sorted_ids: Vec<RowId> = table_selection.iter().copied().collect();
        sorted_ids.sort_unstable();

        let mut objects = Vec::new();
        let mut nets = BTreeSet::new();
        for row_id in sorted_ids {
            match target_for_row(row_id) {
                Some(TableRowTarget::Object(id)) => objects.push(id),
                Some(TableRowTarget::Net(net_id)) if !net_id.is_none() => {
                    nets.insert(net_id);
                }
                _ => {}
            }
        }

        let mut outcome = SyncOutcome::default();

        if has_object_rows || !objects.is_empty() {
            outcome.selection_changed = editor.selection.replace(objects.clone());
            if outcome.selection_changed
                && let Some(sh) = editor.shared_selection()
            {
                sh.replace(editor.selection.items().to_vec());
            }
            self.last_selection_rev = editor.selection.revision();
        }

        if has_net_rows || !nets.is_empty() {
            outcome.highlight_changed = editor.set_highlighted_nets(nets.iter().copied());
            self.last_highlight_rev = editor.highlight_revision();
        }

        self.initialized = true;

        if zoom_on_list_selection_from_prefs(prefs)
            && let Some(snap) = snapshot
            && let Some(rect) = bounds_for_targets(snap, &objects, &nets)
        {
            let margin = prefs.map(fit_margin_from_prefs).unwrap_or(DEFAULT_FIT_MARGIN);
            editor.view = editor.view.fit_rect(rect, viewport, margin);
            outcome.zoomed = true;
        }

        outcome
    }

    /// Convenience wrapper for [`ShellState`] that also syncs [`ShellState::view_handle`] when
    /// the view zooms and the registry's highlight when the highlighted nets change.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_to_shell<F>(
        &mut self,
        state: &mut ShellState,
        next_selection: HashSet<RowId>,
        table_selection: &mut HashSet<RowId>,
        has_object_rows: bool,
        has_net_rows: bool,
        target_for_row: F,
    ) -> SyncOutcome
    where
        F: Fn(RowId) -> Option<TableRowTarget>,
    {
        let viewport = shell_viewport(state);
        let outcome = self.apply_to_editor(
            &mut state.editor,
            state.snapshot.as_deref(),
            state.prefs_handle.as_ref(),
            viewport,
            next_selection,
            table_selection,
            has_object_rows,
            has_net_rows,
            target_for_row,
        );
        if outcome.zoomed
            && let Some(vh) = &state.view_handle
        {
            state.last_view_rev = vh.set_state(state.editor.view.clone());
        }
        if outcome.highlight_changed {
            publish_highlighted_nets(state);
        }
        outcome
    }
}

/// Make the registry's highlight the nets now highlighted on the canvas, so that `highlight.*`
/// and API clients see the highlight a panel made and can change it.
fn publish_highlighted_nets(state: &mut ShellState) {
    let Some(snapshot) = state.snapshot.clone() else {
        return;
    };
    let names: Vec<&str> = state
        .editor
        .highlighted_nets()
        .iter()
        .filter_map(|net_id| snapshot.board.nets.get(net_id.0 as usize))
        .filter(|name| !name.is_empty())
        .map(String::as_str)
        .collect();
    if names.is_empty() {
        state.send_command("highlight.clear", Params::new());
        return;
    }
    // `highlight.net` splits its names on spaces and commas, so other names are set directly.
    if !names.iter().any(|n| n.contains(|c: char| c.is_whitespace() || c == ',')) {
        state.send_command("highlight.net", Params::new().text("names", &names.join(" ")));
    } else if let Some(dispatcher) = state.handle.dispatcher()
        && let Some(registry) = dispatcher.as_any().downcast_ref::<Registry>()
    {
        registry.highlight().with(|h| {
            h.clear();
            names.iter().for_each(|name| h.add_net(*name));
        });
    }
}

fn shell_viewport(state: &ShellState) -> ViewportSize {
    state
        .view_handle
        .as_ref()
        .map(|vh| vh.context().0)
        .filter(|vp| vp.width > 0.0 && vp.height > 0.0)
        .unwrap_or_else(|| ViewportSize::new(1280.0, 800.0))
}

fn first_matching_row(
    model: &TableModel,
    table_state: &ItemTableState,
    next_sel: &HashSet<RowId>,
    prev_sel: &HashSet<RowId>,
) -> Option<RowId> {
    // Prefer a newly added row in display order so incremental additions scroll to the new item.
    for entry in table_state.entries() {
        if let DisplayEntry::Row { row_idx } = entry
            && let Some(row) = model.rows.get(*row_idx)
            && next_sel.contains(&row.id)
            && !prev_sel.contains(&row.id)
        {
            return Some(row.id);
        }
    }
    for entry in table_state.entries() {
        if let DisplayEntry::Row { row_idx } = entry
            && let Some(row) = model.rows.get(*row_idx)
            && next_sel.contains(&row.id)
        {
            return Some(row.id);
        }
    }
    model
        .rows
        .iter()
        .find(|r| next_sel.contains(&r.id) && !prev_sel.contains(&r.id))
        .or_else(|| model.rows.iter().find(|r| next_sel.contains(&r.id)))
        .map(|r| r.id)
}

fn bounds_for_targets(
    snapshot: &Snapshot,
    objects: &[String],
    nets: &BTreeSet<NetId>,
) -> Option<Rect> {
    let mut rect = Rect::EMPTY;

    if !objects.is_empty() {
        let mut temp_sel = Selection::new();
        temp_sel.replace(objects.iter().cloned());
        if let Some(obj_rect) = selection_bounds(snapshot, &temp_sel) {
            rect = rect.union(&obj_rect);
        }

        // Also resolve any DRC violation marker IDs (`marker:<key>`).
        let marker_keys: HashSet<&str> = objects
            .iter()
            .filter_map(|id| parse_marker_selection_id(id))
            .collect();
        if !marker_keys.is_empty() {
            let markers = collect_markers(snapshot);
            let half = DEFAULT_MARKER_HALF_EXTENT_NM;
            for m in markers.iter() {
                let key_str = m.key.to_string();
                if marker_keys.contains(key_str.as_str()) {
                    rect = rect.union(&Rect::from_points(m.pos, m.pos).inflate(half));
                }
            }
        }
    }

    if !nets.is_empty() {
        let net_ids: Vec<NetId> = nets.iter().copied().collect();
        let net_uuids = collect_net_items(&snapshot.board, &net_ids);
        if !net_uuids.is_empty() {
            let mut temp_sel = Selection::new();
            temp_sel.replace(net_uuids);
            if let Some(net_rect) = selection_bounds(snapshot, &temp_sel) {
                rect = rect.union(&net_rect);
            }
        }
    }

    (!rect.is_empty()).then_some(rect)
}
