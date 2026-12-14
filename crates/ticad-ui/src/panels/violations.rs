//! Dockable Violations panel (DRC violation browser) over [`ViolationSource`] and
//! [`ItemTable`] (T2.156, REQ_RUL_154, REQ_RUL_155, ARCH_UI_017, UIG-061, UIG-089, UIG-101,
//! UIG-103).

use std::collections::HashSet;
use std::sync::Arc;

use egui::RichText;
use ticad_core::Snapshot;
use ticad_drc::Severity;
use ticad_edit::view::ViewportSize;
use ticad_edit::view_fit::{fit_margin_from_prefs, DEFAULT_FIT_MARGIN};
use ticad_edit::violation_view::{
    effective_row_severity, filter_violations, frame_violation_view, group_key,
    select_violation_objects, SeverityFilter, SnapshotViolationSource, ViolationGroupBy,
    ViolationRow, ViolationSource,
};
use ticad_model::numeric::LengthUnit;
use ticad_model::units::Nm;

use crate::app::{Shell, ShellState};
use crate::icons::{IconCache, IconSize};
use crate::panels::violations_actions::{
    draw_context_menu, draw_nav_buttons, sync_violation_nav_bridge, ViolationContextMenu,
    ViolationNavCacheKey,
};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tokens::Tokens;
use crate::tr;
use crate::widgets::{
    CellValue, ColumnKind, ItemTable, ItemTableState, RowId, TableColumn, TableModel, TableRow,
};

/// Stable panel identifier used in saved layouts and `panel.show violations` (UIG-021).
pub const PANEL_ID: &str = "violations";

/// Bundled monochrome icon name for a DRC violation severity (UIG-036, UIG-133).
pub const fn severity_icon_name(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "status-error",
        Severity::Warning => "status-warning",
        Severity::Ignore => "status-info",
    }
}

/// Grouping mode for the Violations panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ViolationsGroupMode {
    None,
    #[default]
    TypeAndRule,
    Type,
    Rule,
    Severity,
}

impl ViolationsGroupMode {
    fn to_edit(self) -> ViolationGroupBy {
        match self {
            Self::None => ViolationGroupBy::None,
            Self::TypeAndRule => ViolationGroupBy::TypeAndRule,
            Self::Type => ViolationGroupBy::Type,
            Self::Rule => ViolationGroupBy::Rule,
            Self::Severity => ViolationGroupBy::Severity,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ViolationsCacheKey {
    board_ptr: usize,
    snapshot_rev: u64,
    markers_ptr: usize,
    violations_ptr: usize,
    unit: LengthUnit,
    group_mode: ViolationsGroupMode,
    severity_filter: SeverityFilter,
    locale: String,
}

/// Dockable Violations panel (DRC violation browser).
pub struct ViolationsPanel {
    source: Box<dyn ViolationSource>,
    table_state: ItemTableState,
    table_selection: HashSet<RowId>,
    group_mode: ViolationsGroupMode,
    severity_filter: SeverityFilter,
    cached_key: Option<ViolationsCacheKey>,
    model_version: u64,
    model: TableModel,
    rows: Vec<ViolationRow>,
    last_selection_rev: u64,
    nav_cache_key: Option<ViolationNavCacheKey>,
    context_menu: Option<ViolationContextMenu>,
}

impl Default for ViolationsPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl ViolationsPanel {
    /// Create the default Violations panel backed by [`SnapshotViolationSource`].
    pub fn new() -> Self {
        Self::with_source(Box::new(SnapshotViolationSource))
    }

    /// Create a Violations panel backed by a custom [`ViolationSource`].
    pub fn with_source(source: Box<dyn ViolationSource>) -> Self {
        let mut table_state = ItemTableState::new(egui::Id::unique("violations_panel_table"));
        table_state.group_by = Some(6);
        Self {
            source,
            table_state,
            table_selection: HashSet::new(),
            group_mode: ViolationsGroupMode::TypeAndRule,
            severity_filter: SeverityFilter::default(),
            cached_key: None,
            model_version: 0,
            model: TableModel::default(),
            rows: Vec::new(),
            last_selection_rev: 0,
            nav_cache_key: None,
            context_menu: None,
        }
    }

    /// Default placement: hidden on the bottom dock edge (Routing and Review presets show it).
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Bottom)
    }

    /// Register the Violations panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    /// Current grouping mode.
    pub fn group_mode(&self) -> &ViolationsGroupMode {
        &self.group_mode
    }

    /// Set the active grouping mode and sync `ItemTableState::group_by`.
    pub fn set_group_mode(&mut self, mode: ViolationsGroupMode) {
        self.group_mode = mode;
        self.table_state.group_by = match mode {
            ViolationsGroupMode::None => None,
            ViolationsGroupMode::Type => Some(0),
            ViolationsGroupMode::Rule => Some(1),
            ViolationsGroupMode::Severity => Some(2),
            ViolationsGroupMode::TypeAndRule => Some(6),
        };
        self.cached_key = None;
    }

    /// Current severity filter.
    pub fn severity_filter(&self) -> &SeverityFilter {
        &self.severity_filter
    }

    /// Replace the active severity and waiver filter and mark the table cache dirty.
    pub fn set_severity_filter(&mut self, filter: SeverityFilter) {
        self.severity_filter = filter;
        self.cached_key = None;
    }

    /// Current table UI state.
    pub fn table_state(&self) -> &ItemTableState {
        &self.table_state
    }

    /// Currently selected table row IDs.
    pub fn table_selection(&self) -> &HashSet<RowId> {
        &self.table_selection
    }

    fn rebuild_if_needed(&mut self, snapshot: &Snapshot, unit: LengthUnit) -> bool {
        let markers_store = ticad_engine::markers::any_from_snapshot(snapshot);
        let violations_arc = snapshot.violations();
        let drc_has_run = markers_store.is_some() || violations_arc.is_some();
        let key = ViolationsCacheKey {
            board_ptr: Arc::as_ptr(&snapshot.board) as usize,
            snapshot_rev: snapshot.rev,
            markers_ptr: markers_store.as_ref().map_or(0, |a| Arc::as_ptr(a) as usize),
            violations_ptr: violations_arc.map_or(0, |a| Arc::as_ptr(a) as usize),
            unit,
            group_mode: self.group_mode,
            severity_filter: self.severity_filter,
            locale: crate::i18n::locale(),
        };
        if self.cached_key.as_ref() == Some(&key) {
            return false;
        }
        self.cached_key = Some(key);
        self.model_version = self.model_version.wrapping_add(1);

        let all_rows: Vec<ViolationRow> = self
            .source
            .violations(snapshot)
            .into_iter()
            .filter_map(|mut row| {
                let sev = effective_row_severity(&row, &snapshot.board)?;
                row.severity = sev;
                Some(row)
            })
            .collect();
        let total_count = all_rows.len();
        let filtered = filter_violations(&all_rows, &self.severity_filter, "");
        self.rows = filtered;
        self.model = build_table_model(
            &self.rows,
            total_count,
            drc_has_run,
            unit,
            self.group_mode,
            self.model_version,
        );
        true
    }

    fn draw_controls(&mut self, ui: &mut egui::Ui, tokens: &Tokens, state: &mut ShellState) {
        let compact = ui.available_height() < 100.0 && ui.available_width() > 500.0;
        let inner = |ui: &mut egui::Ui| {
            let err_lbl = tr!(
                "violations-filter-errors",
                context: "Severity filter button for errors in Violations panel"
            );
            let warn_lbl = tr!(
                "violations-filter-warnings",
                context: "Severity filter button for warnings in Violations panel"
            );
            let ign_lbl = tr!(
                "violations-filter-ignored",
                context: "Severity filter button for ignored violations in Violations panel"
            );
            let waived_lbl = tr!(
                "violations-filter-waived",
                context: "Filter toggle for waived violations in Violations panel"
            );

            if draw_severity_chip(
                ui,
                tokens,
                &mut state.icons,
                self.severity_filter.show_errors,
                tokens.fg_negative,
                severity_icon_name(Severity::Error),
                err_lbl,
            ) {
                self.severity_filter.show_errors = !self.severity_filter.show_errors;
            }

            if draw_severity_chip(
                ui,
                tokens,
                &mut state.icons,
                self.severity_filter.show_warnings,
                tokens.fg_neutral,
                severity_icon_name(Severity::Warning),
                warn_lbl,
            ) {
                self.severity_filter.show_warnings = !self.severity_filter.show_warnings;
            }

            if draw_severity_chip(
                ui,
                tokens,
                &mut state.icons,
                self.severity_filter.show_ignored,
                tokens.fg_text,
                severity_icon_name(Severity::Ignore),
                ign_lbl,
            ) {
                self.severity_filter.show_ignored = !self.severity_filter.show_ignored;
            }

            if ui
                .selectable_label(
                    self.severity_filter.show_waived,
                    RichText::new(waived_lbl).font(tokens.text_body.clone()),
                )
                .clicked()
            {
                self.severity_filter.show_waived = !self.severity_filter.show_waived;
            }

            ui.separator();

            let group_lbl = tr!(
                "violations-group-label",
                context: "Grouping selector label in Violations panel"
            );
            ui.label(RichText::new(group_lbl).font(tokens.text_body.clone()));
            let current_lbl = group_mode_label(self.group_mode);
            let mut next_mode: Option<ViolationsGroupMode> = None;
            let combo = egui::ComboBox::from_id_salt(self.table_state.id.with("group_mode"))
                .selected_text(current_lbl)
                .show_ui(ui, |ui| {
                    for mode in [
                        ViolationsGroupMode::TypeAndRule,
                        ViolationsGroupMode::Type,
                        ViolationsGroupMode::Rule,
                        ViolationsGroupMode::Severity,
                        ViolationsGroupMode::None,
                    ] {
                        let lbl = group_mode_label(mode);
                        if ui.selectable_label(self.group_mode == mode, lbl).clicked() {
                            next_mode = Some(mode);
                        }
                    }
                });
            let a11y_lbl = tr!(
                "violations-a11y-group",
                context: "Accessible label for grouping combo box in Violations panel"
            );
            crate::a11y::label_response(&combo.response, egui::accesskit::Role::ComboBox, a11y_lbl);
            if let Some(mode) = next_mode {
                self.set_group_mode(mode);
            }

            ui.separator();
            draw_nav_buttons(ui, tokens, state);
        };
        if compact {
            ui.horizontal(inner);
        } else {
            ui.horizontal_wrapped(inner);
        }
    }

    fn sync_from_editor(&mut self, state: &ShellState, force: bool) {
        let sel_rev = state.editor.selection.revision();
        if !force && sel_rev == self.last_selection_rev {
            return;
        }
        self.last_selection_rev = sel_rev;

        let mut next_sel = HashSet::new();
        for (idx, row) in self.rows.iter().enumerate() {
            if state.editor.selection.contains(&row.selection_id) {
                next_sel.insert(idx as RowId);
            }
        }
        if next_sel != self.table_selection {
            if let Some(&first_id) = next_sel.iter().min() {
                self.table_state.scroll_to_row(first_id);
            }
            self.table_selection = next_sel;
        }
    }

    fn apply_selection_to_shell(
        &mut self,
        state: &mut ShellState,
        snapshot: &Snapshot,
        next_selection: HashSet<RowId>,
    ) {
        self.table_selection = next_selection;

        let mut sorted_ids: Vec<RowId> = self.table_selection.iter().copied().collect();
        sorted_ids.sort_unstable();
        let selected_rows: Vec<&ViolationRow> = sorted_ids
            .iter()
            .filter_map(|&id| self.rows.get(id as usize))
            .collect();

        select_violation_objects(&mut state.editor, &selected_rows);
        self.last_selection_rev = state.editor.selection.revision();

        if !selected_rows.is_empty() {
            let viewport = shell_viewport(state);
            let margin = state
                .prefs_handle
                .as_ref()
                .map(fit_margin_from_prefs)
                .unwrap_or(DEFAULT_FIT_MARGIN);
            if let Some(next_view) = frame_violation_view(
                &state.editor.view,
                &selected_rows,
                snapshot,
                viewport,
                margin,
            ) {
                state.editor.view = next_view;
                if let Some(vh) = &state.view_handle {
                    state.last_view_rev = vh.set_state(state.editor.view.clone());
                }
            }
        }
    }
}

impl Panel for ViolationsPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!(
            "panel-violations-title",
            context: "Title of the Violations panel"
        )
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();
        let unit = state
            .units_handle
            .as_ref()
            .map_or(LengthUnit::Mm, |h| h.get().unit);

        let Some(snapshot) = state.snapshot.clone() else {
            let empty_msg = tr!(
                "violations-empty-no-board",
                context: "Empty state placeholder in Violations panel when no board is open"
            );
            ui.centered_and_justified(|ui| {
                ui.label(
                    RichText::new(empty_msg)
                        .font(tokens.text_body.clone())
                        .color(tokens.fg_inactive),
                );
            });
            return;
        };

        let rebuilt = self.rebuild_if_needed(&snapshot, unit);
        self.sync_from_editor(state, rebuilt);
        if ui.available_height() < 100.0 {
            ui.spacing_mut().item_spacing.y = 0.0;
        }
        self.draw_controls(ui, &tokens, state);

        let output = ItemTable::show(
            ui,
            &tokens,
            &self.model,
            &mut self.table_state,
            &self.table_selection,
        );

        if let Some(next_sel) = output.selection_change {
            self.apply_selection_to_shell(state, &snapshot, next_sel);
        } else if let Some(activated) = output.activated_row {
            let mut sel = HashSet::new();
            sel.insert(activated);
            self.apply_selection_to_shell(state, &snapshot, sel);
        }

        if let Some((row_id, pos)) = output.context_menu_row
            && let Some(row) = self.rows.get(row_id as usize).cloned()
        {
            self.context_menu = Some(ViolationContextMenu { row, pos });
            state.panel_context_menu_handled = true;
        }

        if let Some(tsv) = output.copied_tsv {
            ui.ctx().copy_text(tsv);
        }

        sync_violation_nav_bridge(
            state,
            &snapshot,
            self.model_version,
            &self.rows,
            &self.table_state,
            &mut self.nav_cache_key,
        );
        draw_context_menu(ui.ctx(), &tokens, state, &snapshot, &mut self.context_menu);
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

fn draw_severity_chip(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    icons: &mut IconCache,
    active: bool,
    active_color: egui::Color32,
    icon_name: &str,
    label: String,
) -> bool {
    let color = if active {
        active_color
    } else {
        tokens.fg_inactive
    };
    let text = RichText::new(label)
        .font(tokens.text_body.clone())
        .color(color);
    let btn = match icons.image(ui, icon_name, IconSize::Menu, color) {
        Some(img) => egui::Button::image_and_text(img, text),
        None => egui::Button::new(text),
    }
    .selected(active)
    .frame(active);
    ui.add(btn).clicked()
}

fn shell_viewport(state: &ShellState) -> ViewportSize {
    state
        .view_handle
        .as_ref()
        .map(|vh| vh.context().0)
        .filter(|vp| vp.width > 0.0 && vp.height > 0.0)
        .unwrap_or_else(|| ViewportSize::new(1280.0, 800.0))
}

fn unit_label(unit: LengthUnit) -> &'static str {
    match unit {
        LengthUnit::Mm => "mm",
        LengthUnit::Mil => "mil",
        LengthUnit::In => "in",
        LengthUnit::Um => "µm",
    }
}

fn format_coord_pair(x: Nm, y: Nm, unit: LengthUnit) -> String {
    let scale = match unit {
        LengthUnit::Mm => 1_000_000.0,
        LengthUnit::Mil => 25_400.0,
        LengthUnit::In => 25_400_000.0,
        LengthUnit::Um => 1_000.0,
    };
    let decimals = match unit {
        LengthUnit::Mm => 2,
        LengthUnit::Mil => 1,
        LengthUnit::In => 3,
        LengthUnit::Um => 1,
    };
    format!(
        "{:.prec$}, {:.prec$}",
        x as f64 / scale,
        y as f64 / scale,
        prec = decimals
    )
}

fn severity_cell_text(severity: Severity) -> String {
    match severity {
        Severity::Error => tr!(
            "violations-sev-error",
            context: "Error severity label in Violations panel"
        ),
        Severity::Warning => tr!(
            "violations-sev-warning",
            context: "Warning severity label in Violations panel"
        ),
        Severity::Ignore => tr!(
            "violations-sev-ignore",
            context: "Ignore severity label in Violations panel"
        ),
    }
}

fn group_mode_label(mode: ViolationsGroupMode) -> String {
    match mode {
        ViolationsGroupMode::None => tr!(
            "violations-group-none",
            context: "No grouping option in Violations panel"
        ),
        ViolationsGroupMode::TypeAndRule => tr!(
            "violations-group-type-rule",
            context: "Group by type and rule option in Violations panel"
        ),
        ViolationsGroupMode::Type => tr!(
            "violations-group-type",
            context: "Group by type option in Violations panel"
        ),
        ViolationsGroupMode::Rule => tr!(
            "violations-group-rule",
            context: "Group by rule option in Violations panel"
        ),
        ViolationsGroupMode::Severity => tr!(
            "violations-group-severity",
            context: "Group by severity option in Violations panel"
        ),
    }
}

fn build_table_model(
    rows: &[ViolationRow],
    total_count: usize,
    drc_has_run: bool,
    unit: LengthUnit,
    group_mode: ViolationsGroupMode,
    version: u64,
) -> TableModel {
    let columns = vec![
        TableColumn {
            id: "type".into(),
            title: tr!(
                "violations-col-type",
                context: "Type column header in Violations panel"
            ),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 110.0,
        },
        TableColumn {
            id: "rule".into(),
            title: tr!(
                "violations-col-rule",
                context: "Rule column header in Violations panel"
            ),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 140.0,
        },
        TableColumn {
            id: "severity".into(),
            title: tr!(
                "violations-col-severity",
                context: "Severity column header in Violations panel"
            ),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 96.0,
        },
        TableColumn {
            id: "objects".into(),
            title: tr!(
                "violations-col-objects",
                context: "Objects column header in Violations panel"
            ),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 220.0,
        },
        TableColumn {
            id: "location".into(),
            title: tr!(
                "violations-col-location",
                context: "Location column header in Violations panel"
            ),
            unit: Some(unit_label(unit).to_owned()),
            kind: ColumnKind::Text,
            editable: false,
            default_width: 120.0,
        },
        TableColumn {
            id: "waived".into(),
            title: tr!(
                "violations-col-waived",
                context: "Waived column header in Violations panel"
            ),
            unit: None,
            kind: ColumnKind::Check,
            editable: false,
            default_width: 64.0,
        },
        TableColumn {
            id: "group".into(),
            title: tr!(
                "violations-col-group",
                context: "Group column header in Violations panel"
            ),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 160.0,
        },
    ];

    let edit_mode = group_mode.to_edit();
    let table_rows = rows
        .iter()
        .enumerate()
        .map(|(idx, row)| {
            let grp = group_key(row, edit_mode);
            let objects_text = if row.objects.is_empty() {
                row.object_uuids.join(", ")
            } else {
                row.objects.join(", ")
            };
            TableRow {
                id: idx as RowId,
                cells: vec![
                    CellValue::Text(row.kind.clone()),
                    CellValue::Text(row.rule.clone()),
                    CellValue::Text(severity_cell_text(row.severity)),
                    CellValue::Text(objects_text),
                    CellValue::Text(format_coord_pair(row.location.x, row.location.y, unit)),
                    CellValue::Bool(row.waived),
                    CellValue::Text(grp),
                ],
                editable_cells: None,
            }
        })
        .collect();

    let empty_message = if total_count == 0 {
        if !drc_has_run {
            tr!(
                "violations-empty-not-run",
                context: "Empty state placeholder in Violations panel when DRC has not been run yet"
            )
        } else {
            tr!(
                "violations-empty-none",
                context: "Empty state placeholder in Violations panel when DRC ran and found no violations"
            )
        }
    } else {
        tr!(
            "violations-empty-filtered",
            context: "Empty state placeholder in Violations panel when severity filter hides all rows"
        )
    };

    TableModel {
        version,
        columns,
        rows: table_rows,
        empty_message,
    }
}
