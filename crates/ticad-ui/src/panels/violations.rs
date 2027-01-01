//! Dockable Violations panel (DRC violation browser) over [`ViolationSource`] and
//! [`ItemTable`] (T2.156, REQ_RUL_154, REQ_RUL_155, ARCH_UI_017, UIG-061, UIG-089, UIG-101,
//! UIG-103).

use std::collections::HashSet;
use std::sync::Arc;

use egui::RichText;
use ticad_core::Snapshot;
use ticad_drc::Severity;
use ticad_edit::units::{display_unit_label, readout_precision, DisplayUnits};
use ticad_edit::view::ViewportSize;
use ticad_edit::view_fit::{fit_margin_from_prefs, DEFAULT_FIT_MARGIN};
use ticad_edit::violation_view::{
    effective_row_severity, filter_violations, frame_violation_view,
    select_violation_objects, SeverityFilter, SnapshotViolationSource, ViolationGroupBy,
    ViolationRow, ViolationSource,
};
use ticad_model::numeric::LengthUnit;
use ticad_model::units::Nm;

use crate::app::{Shell, ShellState};
use crate::icons::{IconCache, IconSize};
use crate::panels::violations_actions::{
    draw_context_menu, draw_nav_buttons, open_library_differences, sync_violation_nav_bridge,
    ViolationContextMenu, ViolationNavCacheKey,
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
        table_state.hidden_columns.insert(6);
        table_state.snap_to_whole_rows = true;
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
        self.table_state.hidden_columns.clear();
        self.table_state.group_by = match mode {
            ViolationsGroupMode::None => None,
            ViolationsGroupMode::Type => {
                self.table_state.hidden_columns.insert(6);
                Some(0)
            }
            ViolationsGroupMode::Rule => {
                self.table_state.hidden_columns.insert(6);
                Some(1)
            }
            ViolationsGroupMode::Severity => {
                self.table_state.hidden_columns.insert(6);
                Some(2)
            }
            ViolationsGroupMode::TypeAndRule => {
                self.table_state.hidden_columns.insert(6);
                Some(6)
            }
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
        let compact = ui.available_height() < 120.0 && ui.available_width() > 500.0;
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
        // Hash the selection once: `Selection::contains` scans it per row (T3.195).
        let selected: HashSet<&str> =
            state.editor.selection.items().iter().map(String::as_str).collect();
        for (idx, row) in self.rows.iter().enumerate() {
            if selected.contains(row.selection_id.as_str()) {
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

    fn min_bottom_dock_height(&self) -> Option<f32> {
        // Reserve enough height in the short bottom dock for tab bar, filter/chip controls,
        // table header, and at least one whole violation row.
        Some(128.0)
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
        if ui.available_height() < 120.0 {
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

        if let Some(row) = output.activated_row.and_then(|id| self.rows.get(id as usize)) {
            open_library_differences(state, &row.kind, &row.object_uuids);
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

/// Return `(background_fill, foreground_color)` for a severity filter chip (UIG-128).
pub fn severity_chip_colors(
    tokens: &Tokens,
    active: bool,
    active_color: egui::Color32,
) -> (egui::Color32, egui::Color32) {
    if active {
        (tokens.bg_button, active_color)
    } else {
        (tokens.bg_window, tokens.fg_inactive)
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
    let (fill, color) = severity_chip_colors(tokens, active, active_color);
    let text = RichText::new(label)
        .font(tokens.text_body.clone())
        .color(color);
    let mut btn = match icons.image(ui, icon_name, IconSize::Menu, color) {
        Some(img) => egui::Button::image_and_text(img, text),
        None => egui::Button::new(text),
    }
    .frame(active)
    .selected(active);
    if active {
        btn = btn
            .fill(fill)
            .stroke(egui::Stroke::new(1.0, active_color));
    }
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
    display_unit_label(unit)
}

fn format_coord_pair(x: Nm, y: Nm, unit: LengthUnit) -> String {
    let du = DisplayUnits::new(unit, readout_precision(unit));
    let fmt = |nm: Nm| -> String {
        let s = du.format_readout(nm);
        s.split_once(' ').map_or(s.clone(), |(num, _)| num.to_owned())
    };
    format!("{}, {}", fmt(x), fmt(y))
}

/// Format an item description string from `ticad-drc` for UI display without mutating `ticad-drc`.
pub fn format_violation_object_display(raw: &str) -> String {
    // Use an en dash (U+2013) rather than "→" (U+2192): the bundled proportional font
    // (Ubuntu-Light) includes U+2013 but lacks U+2192, so the arrow would render as a missing glyph.
    raw.replace("->", "–")
}

/// Human-facing display title for a DRC rule string from `ticad-drc`.
pub fn drc_rule_display_title(rule: &str, kind_title: &str, kind: &str) -> String {
    if rule == kind || rule.is_empty() {
        return kind_title.to_owned();
    }
    if let Some(nets) = rule
        .strip_prefix("shorting items (")
        .and_then(|s| s.strip_suffix(')'))
    {
        return format!(
            "{} ({nets})",
            tr!("drc-check-shorting-items", context: "DRC check display title")
        );
    }
    match rule {
        "shorting items" => tr!("drc-check-shorting-items", context: "DRC check display title"),
        "footprint has no courtyard" => tr!(
            "drc-rule-footprint-missing-courtyard",
            context: "DRC rule display title for a footprint without a courtyard"
        ),
        "footprint courtyard is not a simple closed outline" => tr!(
            "drc-rule-footprint-malformed-courtyard",
            context: "DRC rule display title for a malformed footprint courtyard"
        ),
        "footprint shorts pads with different numbers" => tr!(
            "drc-rule-footprint-shorting-pads",
            context: "DRC rule display title for footprint pads shorted together"
        ),
        "drill is larger than its pad" => tr!(
            "drc-rule-footprint-drill-larger-than-pad",
            context: "DRC rule display title for a drill larger than its pad"
        ),
        "through-hole pad has no hole" => tr!(
            "drc-rule-footprint-pad-without-hole",
            context: "DRC rule display title for a through-hole pad without a hole"
        ),
        "footprint SMD pad has no mask opening" => tr!(
            "drc-rule-footprint-missing-mask",
            context: "DRC rule display title for a footprint SMD pad without mask opening"
        ),
        "footprint SMD pad has no paste" => tr!(
            "drc-rule-footprint-missing-paste",
            context: "DRC rule display title for a footprint SMD pad without paste"
        ),
        "SMD pad on an inner layer" => tr!(
            "drc-rule-footprint-smd-on-inner-layer",
            context: "DRC rule display title for an SMD pad on an inner layer"
        ),
        "silkscreen over a pad or mask opening" => tr!(
            "drc-rule-footprint-silk-over-pad",
            context: "DRC rule display title for footprint silkscreen over a pad or mask opening"
        ),
        "invalid net-tie pad group" => tr!(
            "drc-rule-footprint-invalid-net-tie",
            context: "DRC rule display title for an invalid net-tie pad group"
        ),
        "footprint attribute does not match its pads" => tr!(
            "drc-rule-footprint-attribute-mismatch",
            context: "DRC rule display title for a footprint attribute that does not match the pads"
        ),
        "via is not connected or connected on only one layer" => tr!(
            "drc-rule-via-dangling",
            context: "DRC rule display title for dangling via"
        ),
        "track has unconnected end" => tr!(
            "drc-rule-track-dangling",
            context: "DRC rule display title for dangling track"
        ),
        _ => rule.to_owned(),
    }
}

/// Human-facing display title for a DRC check identifier (falls back to title-casing snake_case).
pub fn drc_check_display_title(id: &str) -> String {
    match id {
        "shorting_items" => tr!("drc-check-shorting-items", context: "DRC check display title"),
        "clearance" => tr!("drc-check-clearance", context: "DRC check display title"),
        "copper_clearance" => tr!("drc-check-copper-clearance", context: "DRC check display title"),
        "tracks_crossing" => tr!("drc-check-tracks-crossing", context: "DRC check display title"),
        "copper_edge_clearance" => tr!("drc-check-copper-edge-clearance", context: "DRC check display title"),
        "track_width" => tr!("drc-check-track-width", context: "DRC check display title"),
        "unconnected_items" => tr!("drc-check-unconnected-items", context: "DRC check display title"),
        "unconnected_pin" => tr!("drc-check-unconnected-pin", context: "DRC check display title"),
        "hole_clearance" => tr!("drc-check-hole-clearance", context: "DRC check display title"),
        "hole_to_hole" => tr!("drc-check-hole-to-hole", context: "DRC check display title"),
        "annular_width" => tr!("drc-check-annular-width", context: "DRC check display title"),
        "silk_over_copper" => tr!("drc-check-silk-over-copper", context: "DRC check display title"),
        "silk_edge_clearance" => tr!("drc-check-silk-edge-clearance", context: "DRC check display title"),
        "silk_overlap" => tr!("drc-check-silk-overlap", context: "DRC check display title"),
        "solder_mask_bridge" => tr!("drc-check-solder-mask-bridge", context: "DRC check display title"),
        "starved_thermal" => tr!("drc-check-starved-thermal", context: "DRC check display title"),
        "overlapping_pads" => tr!("drc-check-overlapping-pads", context: "DRC check display title"),
        "track_dangling" => tr!("drc-check-track-dangling", context: "DRC check display title"),
        "via_dangling" => tr!("drc-check-via-dangling", context: "DRC check display title"),
        "copper_sliver" => tr!("drc-check-copper-sliver", context: "DRC check display title"),
        "isolated_copper" => tr!("drc-check-isolated-copper", context: "DRC check display title"),
        "zones_intersect" => tr!("drc-check-zones-intersect", context: "DRC check display title"),
        "invalid_outline" => tr!("drc-check-invalid-outline", context: "DRC check display title"),
        "schematic_parity" => tr!("drc-check-schematic-parity", context: "DRC check display title"),
        "drill_out_of_range" => tr!("drc-check-drill-out-of-range", context: "DRC check display title"),
        "aspect_ratio" => tr!("drc-check-aspect-ratio", context: "DRC check display title"),
        "microvia_stack" => tr!("drc-check-microvia-stack", context: "DRC check display title"),
        "via_span" => tr!("drc-check-via-span", context: "DRC check display title"),
        "via_style" => tr!("drc-check-via-style", context: "DRC check display title"),
        "vias_under_smd" => tr!("drc-check-vias-under-smd", context: "DRC check display title"),
        "creepage" => tr!("drc-check-creepage", context: "DRC check display title"),
        "same_net_spacing" => tr!("drc-check-same-net-spacing", context: "DRC check display title"),
        "inter_layer_clearance" => tr!("drc-check-inter-layer-clearance", context: "DRC check display title"),
        "physical_clearance" => tr!("drc-check-physical-clearance", context: "DRC check display title"),
        "connection_width" => tr!("drc-check-connection-width", context: "DRC check display title"),
        "track_angle" => tr!("drc-check-track-angle", context: "DRC check display title"),
        "track_segment_length" => tr!("drc-check-track-segment-length", context: "DRC check display title"),
        "track_not_centered_on_via" => tr!("drc-check-track-not-centered-on-via", context: "DRC check display title"),
        "smd_entry" => tr!("drc-check-smd-entry", context: "DRC check display title"),
        "smd_fanout" => tr!("drc-check-smd-fanout", context: "DRC check display title"),
        "assembly_spacing" => tr!("drc-check-assembly-spacing", context: "DRC check display title"),
        "component_outside_board" => tr!("drc-check-component-outside-board", context: "DRC check display title"),
        "component_over_cutout" => tr!("drc-check-component-over-cutout", context: "DRC check display title"),
        "component_in_keepout" => tr!("drc-check-component-in-keepout", context: "DRC check display title"),
        "component_outside_keepin" => tr!("drc-check-component-outside-keepin", context: "DRC check display title"),
        "component_outside_room" => tr!("drc-check-component-outside-room", context: "DRC check display title"),
        "text_height" => tr!("drc-check-text-height", context: "DRC check display title"),
        "text_thickness" => tr!("drc-check-text-thickness", context: "DRC check display title"),
        "text_on_edge_cuts" => tr!("drc-check-text-on-edge-cuts", context: "DRC check display title"),
        "unresolved_variable" => tr!("drc-check-unresolved-variable", context: "DRC check display title"),
        "footprint_net" => tr!("drc-check-footprint-net", context: "DRC check display title"),
        "footprint_type_mismatch" => tr!("drc-check-footprint-type-mismatch", context: "DRC check display title"),
        "footprint_definition" => tr!("drc-check-footprint-definition", context: "DRC check display title"),
        "lib_footprint_issues" => tr!("drc-check-lib-footprint-issues", context: "DRC check display title"),
        "lib_footprint_mismatch" => tr!("drc-check-lib-footprint-mismatch", context: "DRC check display title"),
        "item_on_disabled_layer" => tr!("drc-check-item-on-disabled-layer", context: "DRC check display title"),
        "items_not_allowed" => tr!("drc-check-items-not-allowed", context: "DRC check display title"),
        "routing_layers" => tr!("drc-check-routing-layers", context: "DRC check display title"),
        "fiducial_count" => tr!("drc-check-fiducial-count", context: "DRC check display title"),
        "fiducial_clearance" => tr!("drc-check-fiducial-clearance", context: "DRC check display title"),
        "tooling_hole_clearance" => tr!("drc-check-tooling-hole-clearance", context: "DRC check display title"),
        "missing_mask_opening" => tr!("drc-check-missing-mask-opening", context: "DRC check display title"),
        "missing_paste_opening" => tr!("drc-check-missing-paste-opening", context: "DRC check display title"),
        "mask_web" => tr!("drc-check-mask-web", context: "DRC check display title"),
        "through_hole_paste" => tr!("drc-check-through-hole-paste", context: "DRC check display title"),
        "padstack" => tr!("drc-check-padstack", context: "DRC check display title"),
        "sizes" => tr!("drc-check-sizes", context: "DRC check display title"),
        "assertion" => tr!("drc-check-assertion", context: "DRC check display title"),
        _ => id
            .split('_')
            .filter(|w| !w.is_empty())
            .map(|w| {
                let mut c = w.chars();
                match c.next() {
                    Some(first) => format!("{}{}", first.to_uppercase(), c.as_str()),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
    }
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
            default_width: 220.0,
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
            default_width: 340.0,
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
            let kind_title = drc_check_display_title(&row.kind);
            let rule_title = drc_rule_display_title(&row.rule, &kind_title, &row.kind);
            let grp = match edit_mode {
                ViolationGroupBy::None => String::new(),
                ViolationGroupBy::TypeAndRule => {
                    if row.rule == row.kind || row.rule.is_empty() {
                        kind_title.clone()
                    } else {
                        format!("{kind_title} — {rule_title}")
                    }
                }
                ViolationGroupBy::Type => kind_title.clone(),
                ViolationGroupBy::Rule => rule_title.clone(),
                ViolationGroupBy::Severity => severity_cell_text(row.severity),
            };
            let objects_text = if row.objects.is_empty() {
                row.object_uuids.join(", ")
            } else {
                format_violation_object_display(&row.objects.join(", "))
            };
            TableRow {
                id: idx as RowId,
                cells: vec![
                    CellValue::Text(kind_title),
                    CellValue::Text(rule_title),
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
