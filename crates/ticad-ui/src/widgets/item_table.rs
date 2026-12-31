//! Generic virtualised item table widget (T2.072, ARCH_UI_010, UIG-034, UIG-040,
//! UIG-100 to UIG-103).
//!
//! Only visible rows are laid out per frame, so a 200,000-row table costs the same per frame as
//! a 20-row table. Selection is owned by the caller and passed in immutably; the widget emits
//! selection-change intents in [`TableOutput`].

use std::collections::{BTreeMap, HashSet};
use std::ops::Range;
use std::sync::{Arc, Mutex};

use egui::{Align2, CornerRadius, FontId, Id, Key, Pos2, Rect, Sense, Stroke, Vec2};

use crate::tokens::Tokens;
use crate::tr;

/// Stable caller-assigned identifier for a table row.
pub type RowId = u64;

const MIN_COLUMN_WIDTH: f32 = 40.0;
const SELECTION_BAR_WIDTH: f32 = 3.0;
const MARK_SIZE: f32 = 10.0;

/// Column data type, controlling alignment, typography, and editing behaviour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnKind {
    Text,
    Number,
    Check,
}

/// Column definition for [`TableModel`].
#[derive(Clone, Debug, PartialEq)]
pub struct TableColumn {
    pub id: String,
    pub title: String,
    /// Optional unit displayed in the header for numeric columns (UIG-101), e.g. `"mm"`.
    pub unit: Option<String>,
    pub kind: ColumnKind,
    pub editable: bool,
    pub default_width: f32,
}

impl TableColumn {
    /// Header label including the unit suffix when present (UIG-101).
    pub fn header_label(&self) -> String {
        match &self.unit {
            Some(unit) if !unit.is_empty() => format!("{} ({unit})", self.title),
            _ => self.title.clone(),
        }
    }
}

/// A shape drawn before the words of a status cell, so that the status is carried by more than
/// words or colour (UIG-133).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellMark {
    /// A tick.
    Ok,
    /// A cross.
    Error,
    /// A triangle.
    Warning,
    /// A ring: nothing to report yet.
    Neutral,
    /// A filled circle: under way.
    Busy,
}

/// Cell value stored in a [`TableRow`].
#[derive(Clone, Debug, PartialEq)]
pub enum CellValue {
    Text(String),
    Number { value: f64, display: String },
    Bool(bool),
    /// Words with a mark before them; filtering, sorting and copying use the words.
    Marked { mark: CellMark, text: String },
}

impl CellValue {
    /// Text representation used for filtering, grouping, and TSV export.
    pub fn display_str(&self) -> &str {
        match self {
            Self::Text(s) => s.as_str(),
            Self::Number { display, .. } => display.as_str(),
            Self::Marked { text, .. } => text.as_str(),
            Self::Bool(true) => "true",
            Self::Bool(false) => "false",
        }
    }

    fn cmp_for_sort(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (Self::Number { value: a, .. }, Self::Number { value: b, .. }) => {
                a.total_cmp(b)
            }
            (Self::Bool(a), Self::Bool(b)) => a.cmp(b),
            _ => {
                let a = self.display_str();
                let b = other.display_str();
                a.to_ascii_lowercase()
                    .cmp(&b.to_ascii_lowercase())
                    .then_with(|| a.cmp(b))
            }
        }
    }
}

/// A single row in [`TableModel`].
#[derive(Clone, Debug)]
pub struct TableRow {
    pub id: RowId,
    pub cells: Vec<CellValue>,
    /// Optional per-cell editability overrides; when `None`, column editability applies.
    pub editable_cells: Option<Vec<bool>>,
}

impl TableRow {
    fn is_cell_editable(&self, col: usize, columns: &[TableColumn]) -> bool {
        if let Some(flags) = &self.editable_cells
            && let Some(&flag) = flags.get(col)
        {
            return flag;
        }
        columns.get(col).is_some_and(|c| c.editable)
    }
}

/// Immutable snapshot of table data, computed off the UI thread and swapped in.
#[derive(Debug, Default)]
pub struct TableModel {
    pub version: u64,
    pub columns: Vec<TableColumn>,
    pub rows: Vec<TableRow>,
    /// One-line placeholder shown when `rows` is empty (UIG-103).
    pub empty_message: String,
}

impl Clone for TableModel {
    /// A copy costs time in proportion to the rows, so one made on the UI thread counts them as
    /// visited (T3.201): panels borrow or share their model instead.
    fn clone(&self) -> Self {
        crate::latency::record_ui_item_visit(self.rows.len());
        Self {
            version: self.version,
            columns: self.columns.clone(),
            rows: self.rows.clone(),
            empty_message: self.empty_message.clone(),
        }
    }
}

/// Thread-safe slot allowing a background worker to publish a new [`TableModel`] snapshot.
#[derive(Clone, Debug)]
pub struct TableModelSlot {
    inner: Arc<Mutex<Arc<TableModel>>>,
}

impl TableModelSlot {
    pub fn new(initial: TableModel) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Arc::new(initial))),
        }
    }

    /// Replace the current model snapshot with one built off the UI thread.
    pub fn swap(&self, model: TableModel) {
        *self.inner.lock().unwrap() = Arc::new(model);
    }

    /// Read the latest immutable snapshot on the UI thread.
    pub fn snapshot(&self) -> Arc<TableModel> {
        Arc::clone(&self.inner.lock().unwrap())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortDirection {
    Ascending,
    Descending,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SortSpec {
    pub col: usize,
    pub dir: SortDirection,
}

/// Entry in the projected (filtered, sorted, grouped) display list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DisplayEntry {
    Group {
        key: String,
        count: usize,
        collapsed: bool,
    },
    Row {
        row_idx: usize,
    },
}

/// Everything besides the model that decides a table's display list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ProjectionSpec {
    filter: String,
    sort: Option<SortSpec>,
    group_by: Option<usize>,
    collapsed_groups: HashSet<String>,
}

/// The display list of one model under one [`ProjectionSpec`]. Building it is work in proportion
/// to the table, so a large table builds it on a worker and installs it with
/// [`ItemTableState::install_projection`].
#[derive(Debug)]
pub(crate) struct Projection {
    version: u64,
    row_count: usize,
    spec: ProjectionSpec,
    entries: Vec<DisplayEntry>,
}

impl Projection {
    pub(crate) fn build(model: &TableModel, spec: ProjectionSpec) -> Self {
        let entries = build_projection(
            model,
            &spec.filter,
            spec.sort,
            spec.group_by,
            &spec.collapsed_groups,
        );
        Self {
            version: model.version,
            row_count: model.rows.len(),
            spec,
            entries,
        }
    }
}

/// Active inline cell edit state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveEdit {
    pub row_id: RowId,
    pub col: usize,
    pub buffer: String,
    pub just_started: bool,
}

/// Emitted when the user commits an in-cell edit or toggles a check cell.
#[derive(Clone, Debug, PartialEq)]
pub struct CellEdit {
    pub row_id: RowId,
    pub col: usize,
    pub value: CellValue,
}

/// Events produced by [`ItemTable::show`] for the caller to apply.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableOutput {
    pub selection_change: Option<HashSet<RowId>>,
    pub edited_cell: Option<CellEdit>,
    pub copied_tsv: Option<String>,
    pub activated_row: Option<RowId>,
    pub context_menu_row: Option<(RowId, Pos2)>,
}

/// Persistent UI state and cached projection for an [`ItemTable`].
#[derive(Clone, Debug)]
pub struct ItemTableState {
    pub id: Id,
    pub filter: String,
    pub sort: Option<SortSpec>,
    pub group_by: Option<usize>,
    pub collapsed_groups: HashSet<String>,
    pub hidden_columns: HashSet<usize>,
    pub snap_to_whole_rows: bool,
    pub column_widths: Vec<f32>,
    pub focused_row: Option<usize>,
    pub focused_col: usize,
    pub editing: Option<ActiveEdit>,
    anchor_row: Option<RowId>,
    last_rendered_range: Range<usize>,
    last_viewport_rect: Option<Rect>,
    last_chrome_height: Option<f32>,
    pending_scroll_to_row: Option<RowId>,
    /// The caller builds projections off the UI thread: [`ItemTable::show`] keeps showing the
    /// installed one until the next is installed (UIG-108).
    pub(crate) off_thread_projection: bool,
    // What `entries` was built from:
    cached_version: Option<u64>,
    cached_row_count: usize,
    projected: ProjectionSpec,
    cached_headers: Vec<String>,
    entries: Vec<DisplayEntry>,
}

impl ItemTableState {
    pub fn new(id: Id) -> Self {
        Self {
            id,
            filter: String::new(),
            sort: None,
            group_by: None,
            collapsed_groups: HashSet::new(),
            hidden_columns: HashSet::new(),
            snap_to_whole_rows: false,
            column_widths: Vec::new(),
            focused_row: None,
            focused_col: 0,
            editing: None,
            anchor_row: None,
            last_rendered_range: 0..0,
            last_viewport_rect: None,
            last_chrome_height: None,
            pending_scroll_to_row: None,
            off_thread_projection: false,
            cached_version: None,
            cached_row_count: 0,
            projected: ProjectionSpec::default(),
            cached_headers: Vec::new(),
            entries: Vec::new(),
        }
    }

    /// Scroll viewport rectangle from the most recent rendered frame, if any.
    pub fn last_viewport_rect(&self) -> Option<Rect> {
        self.last_viewport_rect
    }

    /// Measured height of the filter bar and header row above the scroll viewport, if any.
    pub fn last_chrome_height(&self) -> Option<f32> {
        self.last_chrome_height
    }

    /// Widget ID used for keyboard focus on the table body.
    pub fn body_id(&self) -> Id {
        self.id.with("body")
    }

    /// Current projected entries (group headers and visible row indices).
    pub fn entries(&self) -> &[DisplayEntry] {
        &self.entries
    }

    /// Range of `entries` laid out in the most recent frame.
    pub fn last_rendered_range(&self) -> Range<usize> {
        self.last_rendered_range.clone()
    }

    /// Request that the table scroll to bring `row_id` into view on the next render.
    pub fn scroll_to_row(&mut self, row_id: RowId) {
        self.pending_scroll_to_row = Some(row_id);
    }

    /// Pending row scroll target, if any.
    pub fn pending_scroll_to_row(&self) -> Option<RowId> {
        self.pending_scroll_to_row
    }

    /// Return the index in `self.entries()` corresponding to `row_id`, if currently visible
    /// under the active filter and group expansion.
    pub fn entry_index_for_row(&self, model: &TableModel, row_id: RowId) -> Option<usize> {
        self.entries.iter().position(|entry| match entry {
            DisplayEntry::Row { row_idx } => {
                model.rows.get(*row_idx).is_some_and(|r| r.id == row_id)
            }
            DisplayEntry::Group { .. } => false,
        })
    }

    /// Toggle whether a group header is collapsed.
    pub fn toggle_group(&mut self, key: &str) {
        if !self.collapsed_groups.remove(key) {
            self.collapsed_groups.insert(key.to_owned());
        }
    }

    fn sync_column_widths(&mut self, ui: &egui::Ui, tokens: &Tokens, columns: &[TableColumn]) {
        let current_headers: Vec<String> = columns.iter().map(TableColumn::header_label).collect();
        if self.column_widths.len() != columns.len() {
            self.column_widths = columns
                .iter()
                .map(|c| c.default_width.max(header_min_width(ui, tokens, c)))
                .collect();
            self.cached_headers = current_headers;
        } else if self.cached_headers != current_headers {
            for (w, col) in self.column_widths.iter_mut().zip(columns.iter()) {
                *w = (*w).max(header_min_width(ui, tokens, col));
            }
            self.cached_headers = current_headers;
        }
    }

    /// The filter, sort and grouping the table is asked to show now.
    pub(crate) fn projection_spec(&self) -> ProjectionSpec {
        ProjectionSpec {
            filter: self.filter.clone(),
            sort: self.sort,
            group_by: self.group_by,
            collapsed_groups: self.collapsed_groups.clone(),
        }
    }

    /// Whether the entries on show were built for the current filter, sort and grouping.
    pub(crate) fn projection_is_current(&self) -> bool {
        self.projected.filter == self.filter
            && self.projected.sort == self.sort
            && self.projected.group_by == self.group_by
            && self.projected.collapsed_groups == self.collapsed_groups
    }

    /// Show `projection`, which must be of the model passed to the next [`ItemTable::show`].
    pub(crate) fn install_projection(&mut self, projection: Projection) {
        self.cached_version = Some(projection.version);
        self.cached_row_count = projection.row_count;
        self.projected = projection.spec;
        self.entries = projection.entries;

        if let Some(idx) = self.focused_row {
            if self.entries.is_empty() {
                self.focused_row = None;
            } else if idx >= self.entries.len() {
                self.focused_row = Some(self.entries.len() - 1);
            }
        }
    }

    fn ensure_projected(&mut self, model: &TableModel) {
        let same_model = self.cached_version == Some(model.version)
            && self.cached_row_count == model.rows.len();
        if self.off_thread_projection {
            // Entries of another model would index the wrong rows.
            if !same_model {
                self.entries.clear();
            }
            return;
        }
        if same_model && self.projection_is_current() {
            return;
        }
        self.install_projection(Projection::build(model, self.projection_spec()));
    }
}

fn contains_ascii_case_insensitive(haystack: &str, needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    let h = haystack.as_bytes();
    if h.len() < needle.len() {
        return false;
    }
    h.windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle))
}

fn build_projection(
    model: &TableModel,
    filter: &str,
    sort: Option<SortSpec>,
    group_by: Option<usize>,
    collapsed_groups: &HashSet<String>,
) -> Vec<DisplayEntry> {
    let query = filter.trim();
    let query_bytes = query.as_bytes();
    let mut matching: Vec<usize> = if query_bytes.is_empty() {
        (0..model.rows.len()).collect()
    } else {
        model
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                crate::latency::record_ui_item_visit(1);
                row.cells
                    .iter()
                    .any(|c| contains_ascii_case_insensitive(c.display_str(), query_bytes))
            })
            .map(|(i, _)| i)
            .collect()
    };

    if let Some(SortSpec { col, dir }) = sort
        && col < model.columns.len()
    {
        matching.sort_by(|&a, &b| {
            let ord = match (model.rows[a].cells.get(col), model.rows[b].cells.get(col)) {
                (Some(ca), Some(cb)) => ca.cmp_for_sort(cb),
                (Some(_), None) => std::cmp::Ordering::Greater,
                (None, Some(_)) => std::cmp::Ordering::Less,
                (None, None) => std::cmp::Ordering::Equal,
            };
            match dir {
                SortDirection::Ascending => ord,
                SortDirection::Descending => ord.reverse(),
            }
        });
    }

    if let Some(group_col) = group_by
        && group_col < model.columns.len()
    {
        let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for idx in matching {
            let key = model.rows[idx]
                .cells
                .get(group_col)
                .map(|c| c.display_str().to_owned())
                .unwrap_or_default();
            groups.entry(key).or_default().push(idx);
        }

        let mut entries = Vec::with_capacity(groups.len() + model.rows.len().min(1024));
        for (key, indices) in groups {
            let collapsed = collapsed_groups.contains(&key);
            let count = indices.len();
            entries.push(DisplayEntry::Group {
                key,
                count,
                collapsed,
            });
            if !collapsed {
                for row_idx in indices {
                    entries.push(DisplayEntry::Row { row_idx });
                }
            }
        }
        return entries;
    }

    matching
        .into_iter()
        .map(|row_idx| DisplayEntry::Row { row_idx })
        .collect()
}

/// Virtualised generic table widget.
pub struct ItemTable;

impl ItemTable {
    /// Draw the filter bar, sticky header, and virtualised rows.
    pub fn show(
        ui: &mut egui::Ui,
        tokens: &Tokens,
        model: &TableModel,
        state: &mut ItemTableState,
        selection: &HashSet<RowId>,
    ) -> TableOutput {
        let table_top_y = ui.cursor().min.y;
        let mut output = TableOutput::default();
        state.sync_column_widths(ui, tokens, &model.columns);
        state.ensure_projected(model);

        let filter_has_focus = draw_filter_bar(ui, tokens, state);
        if !(state.snap_to_whole_rows && ui.available_height() < 120.0) {
            ui.add_space(tokens.space_s);
        }

        // Re-ensure in case filter was cleared/edited this frame.
        state.ensure_projected(model);

        let total_width = state
            .column_widths
            .iter()
            .enumerate()
            .filter(|(idx, _)| !state.hidden_columns.contains(idx))
            .map(|(_, &w)| w)
            .sum::<f32>()
            .max(ui.available_width());

        let body_id = state.body_id();
        let has_focus = ui.ctx().memory(|m| m.has_focus(body_id));

        if !filter_has_focus && has_focus {
            handle_keyboard(ui, model, state, selection, &mut output);
            // Re-ensure if Enter/Space toggled a group.
            state.ensure_projected(model);
        }

        if state.entries.is_empty() {
            egui::ScrollArea::horizontal()
                .id_salt(state.id.with("empty_hscroll"))
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    draw_header_row(ui, tokens, model, state, total_width);
                });
            let empty_rect = draw_empty_state(ui, tokens, model, state);
            ui.interact(empty_rect, body_id, Sense::focusable_noninteractive());
            state.last_rendered_range = 0..0;
            return output;
        }

        let row_height = tokens.row;
        let total_entries = state.entries.len();

        let mut focus_body = false;
        let h_scroll_out = egui::ScrollArea::horizontal()
            .id_salt(state.id.with("hscroll"))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                draw_header_row(ui, tokens, model, state, total_width);

                let clip_h = (ui.clip_rect().max.y - ui.cursor().min.y).max(0.0);
                let avail_h = ui.available_height().min(clip_h).max(0.0);
                let spacing_y = ui.spacing().item_spacing.y;
                let step = row_height + spacing_y;
                let whole_rows = if state.snap_to_whole_rows && avail_h >= row_height {
                    ((avail_h + spacing_y) / step).floor().max(1.0)
                } else {
                    0.0
                };
                let mut scroll_area = egui::ScrollArea::vertical()
                    .id_salt(state.id.with("scroll"))
                    .min_scrolled_height(if state.snap_to_whole_rows {
                        row_height.min(avail_h)
                    } else {
                        row_height
                    })
                    .auto_shrink([false, false]);
                if state.snap_to_whole_rows {
                    let snapped_h = if whole_rows >= 1.0 {
                        (whole_rows * step - spacing_y).min(avail_h)
                    } else {
                        0.0
                    };
                    scroll_area = scroll_area.max_height(snapped_h);
                }
                if let Some(target_row) = state.pending_scroll_to_row.take()
                    && let Some(entry_idx) = state.entry_index_for_row(model, target_row)
                {
                    let already_visible = !state.last_rendered_range.is_empty()
                        && entry_idx >= state.last_rendered_range.start
                        && entry_idx < state.last_rendered_range.end;
                    if !already_visible {
                        let viewport_h = ui.available_height().max(row_height);
                        let step = row_height + ui.spacing().item_spacing.y;
                        let target_y = entry_idx as f32 * step;
                        let offset = (target_y - (viewport_h - row_height) * 0.5).max(0.0);
                        scroll_area = scroll_area.vertical_scroll_offset(offset);
                    }
                }

                let scroll_out = scroll_area
                    .show_rows(ui, row_height, total_entries, |ui, mut row_range| {
                        crate::a11y::record_scroll_clip(ui);
                        if state.snap_to_whole_rows {
                            let max_rows = whole_rows as usize;
                            if row_range.len() > max_rows {
                                row_range.end = row_range.start + max_rows;
                            }
                        }
                        state.last_rendered_range = row_range.clone();
                        let mut toggle_group_key: Option<String> = None;

                        for entry_idx in row_range {
                            let entry = state.entries[entry_idx].clone();
                            match entry {
                                DisplayEntry::Group {
                                    key,
                                    count,
                                    collapsed,
                                } => {
                                    let toggled = draw_group_row(
                                        ui,
                                        tokens,
                                        &key,
                                        count,
                                        collapsed,
                                        total_width,
                                        row_height,
                                        state.focused_row == Some(entry_idx) && has_focus,
                                    );
                                    if toggled {
                                        ui.ctx().memory_mut(|m| m.request_focus(body_id));
                                        state.focused_row = Some(entry_idx);
                                        toggle_group_key = Some(key);
                                    }
                                }
                                DisplayEntry::Row { row_idx } => {
                                    draw_item_row(
                                        ui,
                                        tokens,
                                        model,
                                        state,
                                        selection,
                                        entry_idx,
                                        row_idx,
                                        total_width,
                                        row_height,
                                        has_focus,
                                        &mut output,
                                    );
                                }
                            }
                        }

                        if let Some(key) = toggle_group_key {
                            state.toggle_group(&key);
                            focus_body = true;
                        }
                    });
                scroll_out.inner_rect
            });

        state.last_viewport_rect = Some(h_scroll_out.inner);
        state.last_chrome_height = Some((h_scroll_out.inner.min.y - table_top_y).max(0.0));
        ui.interact(h_scroll_out.inner, body_id, Sense::focusable_noninteractive());
        if focus_body || output.selection_change.is_some() {
            ui.ctx().memory_mut(|m| m.request_focus(body_id));
        }

        output
    }
}

fn draw_filter_bar(ui: &mut egui::Ui, tokens: &Tokens, state: &mut ItemTableState) -> bool {
    let mut filter_focused = false;
    ui.horizontal(|ui| {
        let hint = tr!(
            "table-filter-hint",
            context: "Placeholder in table filter input"
        );
        let clear_reserve = if state.filter.is_empty() {
            0.0
        } else {
            tokens.control + tokens.space_s
        };
        let target_w = (ui.available_width() - clear_reserve).max(32.0);
        let edit = egui::TextEdit::singleline(&mut state.filter)
            .id(state.id.with("filter"))
            .hint_text(hint.clone())
            .desired_width(target_w);
        let resp = ui.add_sized([target_w, ui.spacing().interact_size.y], edit);
        crate::a11y::label_response(&resp, egui::accesskit::Role::TextInput, &hint);
        filter_focused = resp.has_focus();

        if !state.filter.is_empty() {
            let clear_tip = tr!(
                "table-filter-clear",
                context: "Tooltip for clearing table filter"
            );
            if ui
                .add_sized(Vec2::splat(tokens.control), egui::Button::new(tr!(
                    "table-filter-clear-glyph",
                    context: "Glyph on the button that clears the table filter"
                )))
                .on_hover_text(clear_tip)
                .clicked()
            {
                state.filter.clear();
            }
        }
    });
    filter_focused
}

fn draw_header_row(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    model: &TableModel,
    state: &mut ItemTableState,
    total_width: f32,
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(total_width, tokens.row), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, tokens.bg_window_alt);
    painter.line_segment(
        [
            Pos2::new(rect.left(), rect.bottom()),
            Pos2::new(rect.right(), rect.bottom()),
        ],
        Stroke::new(1.0, tokens.border_subtle),
    );

    let mut x = rect.left();
    for (col_idx, col) in model.columns.iter().enumerate() {
        if state.hidden_columns.contains(&col_idx) {
            continue;
        }
        let width = state
            .column_widths
            .get(col_idx)
            .copied()
            .unwrap_or(col.default_width);
        let cell_rect = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(width, tokens.row));
        let click_rect = Rect::from_min_size(
            cell_rect.min,
            Vec2::new((width - 6.0).max(16.0), tokens.row),
        );
        let resp = ui.interact(
            click_rect,
            state.id.with(("hdr", col_idx)),
            Sense::click(),
        );
        if resp.clicked() {
            state.sort = match state.sort {
                Some(SortSpec {
                    col: c,
                    dir: SortDirection::Ascending,
                }) if c == col_idx => Some(SortSpec {
                    col: col_idx,
                    dir: SortDirection::Descending,
                }),
                Some(SortSpec {
                    col: c,
                    dir: SortDirection::Descending,
                }) if c == col_idx => None,
                _ => Some(SortSpec {
                    col: col_idx,
                    dir: SortDirection::Ascending,
                }),
            };
        }

        let sort_dir = match state.sort {
            Some(SortSpec {
                col: c,
                dir,
            }) if c == col_idx => Some(dir),
            _ => None,
        };
        let sort_a11y = match sort_dir {
            Some(SortDirection::Ascending) => " (ascending)",
            Some(SortDirection::Descending) => " (descending)",
            None => "",
        };
        let label = col.header_label();
        let a11y_label = format!("{label}{sort_a11y}");
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), a11y_label.clone())
        });
        let cell_text_rect = cell_rect.shrink2(Vec2::new(tokens.space_m, 0.0));
        let mut text_rect = cell_text_rect;
        if sort_dir.is_some() {
            text_rect.max.x = (text_rect.right() - 12.0).max(text_rect.left());
        }
        let align = match col.kind {
            ColumnKind::Number => Align2::RIGHT_CENTER,
            ColumnKind::Text | ColumnKind::Check => Align2::LEFT_CENTER,
        };
        paint_truncated_text(
            ui,
            cell_rect,
            text_rect,
            align,
            &label,
            tokens.text_heading.clone(),
            tokens.fg_text,
        );
        if let Some(dir) = sort_dir {
            let tri_dir = match dir {
                SortDirection::Ascending => TriangleDir::Up,
                SortDirection::Descending => TriangleDir::Down,
            };
            let tri_center = Pos2::new(cell_text_rect.right() - 4.0, cell_text_rect.center().y);
            let cell_painter = ui.painter_at(cell_rect);
            paint_triangle(&cell_painter, tri_center, tri_dir, tokens.fg_text);
        }

        // Column divider & resize handle.
        let div_x = cell_rect.right();
        painter.line_segment(
            [
                Pos2::new(div_x, rect.top() + tokens.space_s),
                Pos2::new(div_x, rect.bottom() - tokens.space_s),
            ],
            Stroke::new(1.0, tokens.border_subtle),
        );
        let handle_rect = Rect::from_center_size(
            Pos2::new(div_x, rect.center().y),
            Vec2::new(6.0, tokens.row),
        );
        let drag = ui.interact(
            handle_rect,
            state.id.with(("resize", col_idx)),
            Sense::drag(),
        );
        if drag.dragged()
            && let Some(w) = state.column_widths.get_mut(col_idx)
        {
            *w = (*w + drag.drag_delta().x).max(header_min_width(ui, tokens, col));
        }

        x += width;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_group_row(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    key: &str,
    count: usize,
    collapsed: bool,
    total_width: f32,
    row_height: f32,
    focused: bool,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(total_width, row_height), Sense::click());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::ZERO, tokens.bg_window_alt);
    painter.line_segment(
        [
            Pos2::new(rect.left(), rect.bottom()),
            Pos2::new(rect.right(), rect.bottom()),
        ],
        Stroke::new(1.0, tokens.border_subtle),
    );
    if focused {
        painter.rect_stroke(
            rect.shrink(1.0),
            CornerRadius::ZERO,
            Stroke::new(1.0, tokens.focus),
            egui::StrokeKind::Inside,
        );
    }

    let tri_dir = if collapsed {
        TriangleDir::Right
    } else {
        TriangleDir::Down
    };
    let tri_center = Pos2::new(rect.left() + tokens.space_l + 4.0, rect.center().y);
    paint_triangle(&painter, tri_center, tri_dir, tokens.fg_text);

    let text = format!("{key} ({count})");
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text.clone()));
    let text_left = rect.left() + tokens.space_l + 14.0;
    let text_rect = Rect::from_min_max(
        Pos2::new(text_left, rect.top()),
        Pos2::new((rect.right() - tokens.space_l).max(text_left), rect.bottom()),
    );
    paint_truncated_text(
        ui,
        rect,
        text_rect,
        Align2::LEFT_CENTER,
        &text,
        tokens.text_heading.clone(),
        tokens.fg_text,
    );

    resp.clicked()
}

#[derive(Clone, Copy)]
enum TriangleDir {
    Up,
    Down,
    Right,
}

fn paint_triangle(
    painter: &egui::Painter,
    center: Pos2,
    dir: TriangleDir,
    color: egui::Color32,
) {
    let points = match dir {
        TriangleDir::Up => vec![
            Pos2::new(center.x, center.y - 3.0),
            Pos2::new(center.x + 3.5, center.y + 2.5),
            Pos2::new(center.x - 3.5, center.y + 2.5),
        ],
        TriangleDir::Down => vec![
            Pos2::new(center.x - 3.5, center.y - 2.5),
            Pos2::new(center.x + 3.5, center.y - 2.5),
            Pos2::new(center.x, center.y + 3.0),
        ],
        TriangleDir::Right => vec![
            Pos2::new(center.x - 2.5, center.y - 3.5),
            Pos2::new(center.x + 3.0, center.y),
            Pos2::new(center.x - 2.5, center.y + 3.5),
        ],
    };
    painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
}

#[allow(clippy::too_many_arguments)]
fn draw_item_row(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    model: &TableModel,
    state: &mut ItemTableState,
    selection: &HashSet<RowId>,
    entry_idx: usize,
    row_idx: usize,
    total_width: f32,
    row_height: f32,
    has_focus: bool,
    output: &mut TableOutput,
) {
    let row = &model.rows[row_idx];
    let selected = selection.contains(&row.id);

    let (rect, resp) = ui.allocate_exact_size(Vec2::new(total_width, row_height), Sense::click());
    resp.widget_info(|| {
        let label: String = row
            .cells
            .iter()
            .enumerate()
            .filter(|(col_idx, _)| !state.hidden_columns.contains(col_idx))
            .map(|(_, c)| c.display_str())
            .collect::<Vec<_>>()
            .join(" | ");
        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label)
    });
    let painter = ui.painter_at(rect);

    // Background (UIG-040 selection vs UIG-101 alternate row backgrounds).
    let bg = if selected {
        if has_focus {
            tokens.sel_bg
        } else {
            tokens.bg_window_alt
        }
    } else if entry_idx % 2 == 1 {
        tokens.bg_view_alt
    } else {
        tokens.bg_view
    };
    painter.rect_filled(rect, CornerRadius::ZERO, bg);

    // UIG-040: 3 px accent bar on leading edge of selected rows regardless of focus.
    if selected {
        let bar = Rect::from_min_size(rect.min, Vec2::new(SELECTION_BAR_WIDTH, row_height));
        painter.rect_filled(bar, CornerRadius::ZERO, tokens.accent);
    }

    let text_color = if selected && has_focus {
        tokens.sel_fg
    } else {
        tokens.fg_text
    };

    let mut x = rect.left();
    let mut clicked_col: Option<usize> = None;
    let mut double_clicked_col: Option<usize> = None;

    for (col_idx, col) in model.columns.iter().enumerate() {
        if state.hidden_columns.contains(&col_idx) {
            continue;
        }
        let width = state
            .column_widths
            .get(col_idx)
            .copied()
            .unwrap_or(col.default_width);
        let cell_rect = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(width, row_height));
        let is_focused_cell =
            has_focus && state.focused_row == Some(entry_idx) && state.focused_col == col_idx;

        if is_focused_cell {
            painter.rect_stroke(
                cell_rect.shrink(1.0),
                CornerRadius::ZERO,
                Stroke::new(1.0, tokens.focus),
                egui::StrokeKind::Inside,
            );
        }

        let is_editing = state
            .editing
            .as_ref()
            .is_some_and(|e| e.row_id == row.id && e.col == col_idx);

        if is_editing {
            draw_inline_editor(ui, model, state, row, col_idx, cell_rect, output);
        } else if let Some(cell) = row.cells.get(col_idx) {
            match (col.kind, cell) {
                (ColumnKind::Check, CellValue::Bool(checked)) => {
                    let editable = row.is_cell_editable(col_idx, &model.columns);
                    let mut val = *checked;
                    let cb_rect = Rect::from_center_size(
                        cell_rect.center(),
                        Vec2::splat(tokens.grid),
                    );
                    let mut child_ui = ui.new_child(egui::UiBuilder::new().max_rect(cell_rect));
                    let cb_resp = child_ui.put(
                        cb_rect,
                        egui::Checkbox::without_text(&mut val),
                    );
                    crate::a11y::label_response(
                        &cb_resp,
                        egui::accesskit::Role::CheckBox,
                        &col.title,
                    );
                    if editable && cb_resp.changed() {
                        output.edited_cell = Some(CellEdit {
                            row_id: row.id,
                            col: col_idx,
                            value: CellValue::Bool(val),
                        });
                    }
                }
                (ColumnKind::Number, _) => {
                    // UIG-034 & UIG-101: right-aligned tabular digits.
                    let text_rect = cell_rect.shrink2(Vec2::new(tokens.space_m, 0.0));
                    paint_truncated_text(
                        ui,
                        cell_rect,
                        text_rect,
                        Align2::RIGHT_CENTER,
                        cell.display_str(),
                        tokens.text_mono.clone(),
                        text_color,
                    );
                }
                _ => {
                    let mut text_rect = cell_rect.shrink2(Vec2::new(tokens.space_m, 0.0));
                    if let CellValue::Marked { mark, .. } = cell {
                        paint_mark(ui, tokens, cell_rect, text_rect.left_center(), *mark);
                        text_rect.min.x += MARK_SIZE + tokens.space_s;
                    }
                    let font: FontId = tokens.text_body.clone();
                    paint_truncated_text(
                        ui,
                        cell_rect,
                        text_rect,
                        Align2::LEFT_CENTER,
                        cell.display_str(),
                        font,
                        text_color,
                    );
                }
            }
        }

        if resp.clicked()
            && let Some(pos) = resp.interact_pointer_pos()
            && cell_rect.contains(pos)
        {
            clicked_col = Some(col_idx);
        }
        if resp.double_clicked()
            && let Some(pos) = resp.interact_pointer_pos()
            && cell_rect.contains(pos)
        {
            double_clicked_col = Some(col_idx);
        }

        x += width;
    }

    if resp.clicked() {
        ui.ctx().memory_mut(|m| m.request_focus(state.body_id()));
        state.focused_row = Some(entry_idx);
        if let Some(col) = clicked_col {
            state.focused_col = col;
        }
        let modifiers = ui.input(|i| i.modifiers);
        let new_sel = compute_click_selection(model, state, selection, entry_idx, row.id, modifiers);
        output.selection_change = Some(new_sel);
    }

    if resp.double_clicked() {
        let col = double_clicked_col.unwrap_or(state.focused_col);
        if row.is_cell_editable(col, &model.columns)
            && !matches!(model.columns.get(col).map(|c| c.kind), Some(ColumnKind::Check))
        {
            start_cell_edit(model, state, row, col);
        } else {
            output.activated_row = Some(row.id);
        }
    }

    if resp.secondary_clicked() {
        ui.ctx().memory_mut(|m| m.request_focus(state.body_id()));
        state.focused_row = Some(entry_idx);
        let pos = resp.interact_pointer_pos().unwrap_or(rect.center());
        output.context_menu_row = Some((row.id, pos));
    }
}

fn draw_inline_editor(
    ui: &mut egui::Ui,
    model: &TableModel,
    state: &mut ItemTableState,
    row: &TableRow,
    col_idx: usize,
    cell_rect: Rect,
    output: &mut TableOutput,
) {
    let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
    let escape_pressed = ui.input(|i| i.key_pressed(Key::Escape));

    if escape_pressed {
        state.editing = None;
        ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
        ui.ctx().memory_mut(|m| m.request_focus(state.body_id()));
        return;
    }

    let mut commit = false;
    if let Some(edit) = state.editing.as_mut() {
        let was_just_started = edit.just_started;
        let edit_id = state.id.with(("cell_edit", row.id, col_idx));
        let align = match model.columns.get(col_idx).map(|c| c.kind) {
            Some(ColumnKind::Number) => Align2::RIGHT_CENTER,
            _ => Align2::LEFT_CENTER,
        };
        let widget = egui::TextEdit::singleline(&mut edit.buffer)
            .id(edit_id)
            .align(align)
            .desired_width(cell_rect.width());
        let resp = ui.put(cell_rect.shrink(1.0), widget);
        if edit.just_started {
            resp.request_focus();
            edit.just_started = false;
        }
        if enter_pressed && !was_just_started {
            commit = true;
        }
    }

    if commit && let Some(edit) = state.editing.take() {
        if let Some(val) = parse_edited_value(model, edit.col, &edit.buffer) {
            output.edited_cell = Some(CellEdit {
                row_id: edit.row_id,
                col: edit.col,
                value: val,
            });
        }
        ui.ctx().memory_mut(|m| m.request_focus(state.body_id()));
    }
}

fn parse_edited_value(model: &TableModel, col: usize, buffer: &str) -> Option<CellValue> {
    match model.columns.get(col).map(|c| c.kind)? {
        ColumnKind::Text => Some(CellValue::Text(buffer.to_owned())),
        ColumnKind::Number => {
            let trimmed = buffer.trim();
            let value = trimmed.parse::<f64>().ok()?;
            Some(CellValue::Number {
                value,
                display: trimmed.to_owned(),
            })
        }
        ColumnKind::Check => match buffer.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" => Some(CellValue::Bool(true)),
            "false" | "0" | "no" => Some(CellValue::Bool(false)),
            _ => None,
        },
    }
}

fn compute_click_selection(
    model: &TableModel,
    state: &mut ItemTableState,
    current: &HashSet<RowId>,
    entry_idx: usize,
    row_id: RowId,
    modifiers: egui::Modifiers,
) -> HashSet<RowId> {
    if modifiers.shift
        && let Some(anchor_id) = state.anchor_row
        && let Some(anchor_idx) = state.entries.iter().position(|e| {
            matches!(e, DisplayEntry::Row { row_idx } if model.rows[*row_idx].id == anchor_id)
        })
    {
        let (lo, hi) = if anchor_idx <= entry_idx {
            (anchor_idx, entry_idx)
        } else {
            (entry_idx, anchor_idx)
        };
        let mut next = if modifiers.command {
            current.clone()
        } else {
            HashSet::new()
        };
        for e in &state.entries[lo..=hi] {
            if let DisplayEntry::Row { row_idx } = e {
                next.insert(model.rows[*row_idx].id);
            }
        }
        return next;
    }

    state.anchor_row = Some(row_id);
    if modifiers.command {
        let mut next = current.clone();
        if !next.remove(&row_id) {
            next.insert(row_id);
        }
        next
    } else {
        HashSet::from([row_id])
    }
}

fn format_number_for_edit(v: f64) -> String {
    if !v.is_finite() {
        return String::new();
    }
    let s = format!("{v:.9}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// The mark of a status cell, its left edge at `left`, clipped to the cell.
fn paint_mark(ui: &egui::Ui, tokens: &Tokens, cell: Rect, left: Pos2, mark: CellMark) {
    let painter = ui.painter_at(cell);
    let r = MARK_SIZE * 0.5;
    let c = Pos2::new(left.x + r, left.y);
    let at = |x: f32, y: f32| Pos2::new(c.x + x * r, c.y + y * r);
    let stroke = |colour| Stroke::new(1.5, colour);
    match mark {
        CellMark::Ok => {
            let s = stroke(tokens.fg_positive);
            painter.line_segment([at(-0.9, 0.0), at(-0.25, 0.65)], s);
            painter.line_segment([at(-0.25, 0.65), at(0.9, -0.65)], s);
        }
        CellMark::Error => {
            let s = stroke(tokens.fg_negative);
            painter.line_segment([at(-0.7, -0.7), at(0.7, 0.7)], s);
            painter.line_segment([at(-0.7, 0.7), at(0.7, -0.7)], s);
        }
        CellMark::Warning => {
            let s = stroke(tokens.fg_neutral);
            painter.line_segment([at(0.0, -0.9), at(1.0, 0.8)], s);
            painter.line_segment([at(1.0, 0.8), at(-1.0, 0.8)], s);
            painter.line_segment([at(-1.0, 0.8), at(0.0, -0.9)], s);
            painter.line_segment([at(0.0, -0.3), at(0.0, 0.3)], s);
        }
        CellMark::Neutral => {
            painter.circle_stroke(c, r * 0.7, stroke(tokens.fg_inactive));
        }
        CellMark::Busy => {
            painter.circle_filled(c, r * 0.7, tokens.accent);
        }
    }
}

fn start_cell_edit(model: &TableModel, state: &mut ItemTableState, row: &TableRow, col: usize) {
    let initial = row
        .cells
        .get(col)
        .map(|c| match c {
            CellValue::Number { value, .. } => format_number_for_edit(*value),
            _ => c.display_str().to_owned(),
        })
        .unwrap_or_default();
    let _ = model;
    state.editing = Some(ActiveEdit {
        row_id: row.id,
        col,
        buffer: initial,
        just_started: true,
    });
}

fn handle_keyboard(
    ui: &mut egui::Ui,
    model: &TableModel,
    state: &mut ItemTableState,
    selection: &HashSet<RowId>,
    output: &mut TableOutput,
) {
    if state.editing.is_some() {
        return;
    }

    let total = state.entries.len();
    let col_count = model.columns.len();

    let (down, up, left, right, home, end, page_up, page_down, enter, f2, space, copy) =
        ui.input(|i| {
            (
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
                i.key_pressed(Key::Home),
                i.key_pressed(Key::End),
                i.key_pressed(Key::PageUp),
                i.key_pressed(Key::PageDown),
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::F2),
                i.key_pressed(Key::Space),
                i.events.iter().any(|e| match e {
                    egui::Event::Copy => true,
                    egui::Event::Key {
                        key: Key::C,
                        pressed: true,
                        modifiers,
                        ..
                    } => modifiers.ctrl || modifiers.command,
                    _ => false,
                }) || ((i.modifiers.command || i.modifiers.ctrl) && i.key_pressed(Key::C)),
            )
        });

    if col_count > 0 {
        if left
            && let Some(prev) = (0..state.focused_col.min(col_count))
                .rfind(|c| !state.hidden_columns.contains(c))
        {
            state.focused_col = prev;
        }
        if right
            && let Some(next) = ((state.focused_col + 1)..col_count)
                .find(|c| !state.hidden_columns.contains(c))
        {
            state.focused_col = next;
        }
    }

    if total > 0 {
        let page = state.last_rendered_range.len().max(10);
        let next_row = if down {
            Some(state.focused_row.map_or(0, |r| (r + 1).min(total - 1)))
        } else if up {
            Some(state.focused_row.map_or(0, |r| r.saturating_sub(1)))
        } else if home {
            Some(0)
        } else if end {
            Some(total - 1)
        } else if page_down {
            Some(state.focused_row.map_or(0, |r| (r + page).min(total - 1)))
        } else if page_up {
            Some(state.focused_row.map_or(0, |r| r.saturating_sub(page)))
        } else {
            None
        };

        if let Some(idx) = next_row {
            state.focused_row = Some(idx);
            if let DisplayEntry::Row { row_idx } = state.entries[idx] {
                let row_id = model.rows[row_idx].id;
                state.anchor_row = Some(row_id);
                output.selection_change = Some(HashSet::from([row_id]));
            }
        }
    }

    if (enter || f2 || space)
        && let Some(entry_idx) = state.focused_row
        && let Some(entry) = state.entries.get(entry_idx).cloned()
    {
        match entry {
            DisplayEntry::Group { key, .. } if enter || space => {
                state.toggle_group(&key);
            }
            DisplayEntry::Row { row_idx } => {
                let row = &model.rows[row_idx];
                let col = state.focused_col;
                let kind = model.columns.get(col).map(|c| c.kind);
                let editable = row.is_cell_editable(col, &model.columns);
                if space && kind == Some(ColumnKind::Check) && editable {
                    if let Some(CellValue::Bool(v)) = row.cells.get(col) {
                        output.edited_cell = Some(CellEdit {
                            row_id: row.id,
                            col,
                            value: CellValue::Bool(!v),
                        });
                    }
                } else if enter || f2 {
                    if editable && kind != Some(ColumnKind::Check) {
                        start_cell_edit(model, state, row, col);
                    } else if enter {
                        output.activated_row = Some(row.id);
                    }
                }
            }
            _ => {}
        }
    }

    if copy && let Some(tsv) = format_selection_as_tsv(model, state, selection) {
        ui.ctx().copy_text(tsv.clone());
        output.copied_tsv = Some(tsv);
    }
}

fn format_selection_as_tsv(
    model: &TableModel,
    state: &ItemTableState,
    selection: &HashSet<RowId>,
) -> Option<String> {
    let mut lines = Vec::new();
    for entry in &state.entries {
        if let DisplayEntry::Row { row_idx } = entry {
            let row = &model.rows[*row_idx];
            if selection.contains(&row.id) {
                lines.push(row_to_tsv(row));
            }
        }
    }
    if lines.is_empty()
        && let Some(idx) = state.focused_row
        && let Some(DisplayEntry::Row { row_idx }) = state.entries.get(idx)
    {
        lines.push(row_to_tsv(&model.rows[*row_idx]));
    }
    if lines.is_empty() {
        None
    } else {
        Some(lines.join("\n"))
    }
}

fn row_to_tsv(row: &TableRow) -> String {
    row.cells
        .iter()
        .map(|cell| {
            cell.display_str()
                .replace(['\t', '\n', '\r'], " ")
        })
        .collect::<Vec<_>>()
        .join("\t")
}

fn draw_empty_state(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    model: &TableModel,
    state: &ItemTableState,
) -> Rect {
    let msg = if model.rows.is_empty() {
        if model.empty_message.is_empty() {
            tr!(
                "table-empty-default",
                context: "Default empty table message"
            )
        } else {
            model.empty_message.clone()
        }
    } else {
        tr!(
            "table-filter-empty",
            context: "Empty table message when filter matches nothing",
            query = state.projected.filter.as_str()
        )
    };

    let avail = ui.available_size();
    let min_h = (tokens.row * 3.0).max(avail.y.min(tokens.row * 4.0));
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(avail.x.max(1.0), min_h.max(tokens.row)),
        Sense::hover(),
    );
    crate::a11y::label_response(&resp, egui::accesskit::Role::Label, msg.clone());
    let inner = rect.shrink2(Vec2::new(tokens.space_m, tokens.space_s));
    if inner.width() > 4.0 && inner.height() > 4.0 {
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(inner)
                .layout(egui::Layout::top_down(egui::Align::Min)),
            |ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(msg)
                            .font(tokens.text_body.clone())
                            .color(tokens.fg_inactive),
                    )
                    .wrap(),
                );
            },
        );
    }
    rect
}

fn paint_truncated_text(
    ui: &egui::Ui,
    cell_rect: Rect,
    text_rect: Rect,
    align: Align2,
    text: &str,
    font: FontId,
    color: egui::Color32,
) {
    if text.is_empty() {
        return;
    }
    let visible_rect = text_rect.intersect(ui.clip_rect());
    if visible_rect.width() < 12.0 || visible_rect.height() < 4.0 {
        return;
    }
    let mut job = egui::text::LayoutJob::single_section(
        text.to_owned(),
        egui::TextFormat {
            font_id: font,
            color,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
        ..Default::default()
    };
    job.wrap.max_width = visible_rect.width();
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let galley_size = galley.size();
    let x = match align {
        Align2::RIGHT_CENTER | Align2::RIGHT_TOP | Align2::RIGHT_BOTTOM => {
            visible_rect.right() - galley_size.x
        }
        Align2::CENTER_CENTER | Align2::CENTER_TOP | Align2::CENTER_BOTTOM => {
            visible_rect.center().x - galley_size.x * 0.5
        }
        _ => visible_rect.left(),
    };
    let y = visible_rect.center().y - galley_size.y * 0.5;
    ui.painter_at(cell_rect.intersect(ui.clip_rect()))
        .galley(Pos2::new(x, y), galley, color);
}

fn header_min_width(ui: &egui::Ui, tokens: &Tokens, col: &TableColumn) -> f32 {
    let label = col.header_label();
    let text_w = ui.fonts_mut(|f| {
        f.layout_no_wrap(label, tokens.text_heading.clone(), tokens.fg_text)
            .size()
            .x
    });
    // Header cell reserves `tokens.space_m` padding on both sides plus 12 px for the sort triangle.
    (text_w + tokens.space_m * 2.0 + 12.0)
        .ceil()
        .max(MIN_COLUMN_WIDTH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_left_right_skips_hidden_columns() {
        let col = |id: &str| TableColumn {
            id: id.to_owned(),
            title: id.to_owned(),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 80.0,
        };
        let model = TableModel {
            columns: vec![col("c0"), col("c1"), col("c2"), col("c3")],
            ..Default::default()
        };
        let mut state = ItemTableState::new(Id::unique("item_table_hidden_nav_test"));
        state.hidden_columns.insert(0);
        state.hidden_columns.insert(2);
        state.focused_col = 1;

        let selection = HashSet::new();
        let ctx = egui::Context::default();

        let press = |key: egui::Key, state: &mut ItemTableState| {
            let mut input = egui::RawInput::default();
            input.events.push(egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            });
            let mut full_output = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let mut output = TableOutput::default();
                    handle_keyboard(ui, &model, state, &selection, &mut output);
                });
            });
            full_output.textures_delta.clear();
        };

        // Right from col 1 skips hidden col 2 and lands on col 3.
        press(Key::ArrowRight, &mut state);
        assert_eq!(state.focused_col, 3);

        // Left from col 3 skips hidden col 2 and lands on col 1.
        press(Key::ArrowLeft, &mut state);
        assert_eq!(state.focused_col, 1);

        // Left from col 1 does not land on hidden col 0.
        press(Key::ArrowLeft, &mut state);
        assert_eq!(state.focused_col, 1);
    }

    #[test]
    fn off_thread_projection_keeps_previous_rows_until_installed() {
        let row = |id: RowId, text: &str| TableRow {
            id,
            cells: vec![CellValue::Text(text.to_owned())],
            editable_cells: None,
        };
        let mut model = TableModel {
            version: 1,
            columns: vec![TableColumn {
                id: "c".to_owned(),
                title: "c".to_owned(),
                unit: None,
                kind: ColumnKind::Text,
                editable: false,
                default_width: 80.0,
            }],
            rows: vec![row(1, "b"), row(2, "a"), row(3, "ab")],
            ..Default::default()
        };
        let mut state = ItemTableState::new(Id::unique("item_table_off_thread_test"));
        state.off_thread_projection = true;
        state.install_projection(Projection::build(&model, state.projection_spec()));
        let order = |state: &ItemTableState| -> Vec<usize> {
            state
                .entries()
                .iter()
                .filter_map(|e| match e {
                    DisplayEntry::Row { row_idx } => Some(*row_idx),
                    DisplayEntry::Group { .. } => None,
                })
                .collect()
        };

        // A filter and a sort change nothing until their projection is installed.
        state.filter = "a".to_owned();
        state.sort = Some(SortSpec {
            col: 0,
            dir: SortDirection::Ascending,
        });
        state.focused_row = Some(2);
        state.ensure_projected(&model);
        assert!(!state.projection_is_current());
        assert_eq!(order(&state), [0, 1, 2]);

        state.install_projection(Projection::build(&model, state.projection_spec()));
        assert!(state.projection_is_current());
        assert_eq!(order(&state), [1, 2]);
        assert_eq!(state.focused_row, Some(1), "focus stays inside the rows");

        // Entries never outlive the model they index.
        model.version = 2;
        model.rows.truncate(1);
        state.ensure_projected(&model);
        assert!(state.entries().is_empty());
    }

    #[test]
    fn resize_drag_clamps_to_header_min_width() {
        let col = TableColumn {
            id: "reference".to_owned(),
            title: "Reference (wide header)".to_owned(),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 140.0,
        };
        let model = TableModel {
            columns: vec![col.clone()],
            ..Default::default()
        };
        let mut state = ItemTableState::new(Id::unique("item_table_resize_clamp_test"));
        let selection = HashSet::new();
        let tokens = Tokens::for_theme(crate::tokens::ThemeMode::Dark);
        let ctx = egui::Context::default();

        // First frame: initialize column width and record header divider position.
        let mut min_w = 0.0;
        let mut div_x = 0.0;
        let mut div_y = 0.0;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| {
                min_w = header_min_width(ui, &tokens, &col);
                let top = ui.cursor().top();
                ItemTable::show(ui, &tokens, &model, &mut state, &selection);
                div_x = ui.max_rect().left() + state.column_widths[0];
                div_y = top + tokens.row * 0.5;
            });
        });
        out.textures_delta.clear();
        assert!(min_w > MIN_COLUMN_WIDTH);

        // Press and drag the divider 200 px to the left; width must clamp to header_min_width.
        let drag_events = [
            vec![
                egui::Event::PointerMoved(Pos2::new(div_x, div_y)),
                egui::Event::PointerButton {
                    pos: Pos2::new(div_x, div_y),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            vec![egui::Event::PointerMoved(Pos2::new(div_x - 200.0, div_y))],
            vec![egui::Event::PointerButton {
                pos: Pos2::new(div_x - 200.0, div_y),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        ];
        for events in drag_events {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    ItemTable::show(ui, &tokens, &model, &mut state, &selection);
                });
            });
            out.textures_delta.clear();
        }

        assert!(
            (state.column_widths[0] - min_w).abs() < 0.01,
            "column width {} should clamp to header_min_width {}",
            state.column_widths[0],
            min_w
        );
    }
}
