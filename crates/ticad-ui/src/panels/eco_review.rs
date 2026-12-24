//! Netlist Changes review panel (T2.552, REQ_LIB_154, REQ_RUL_205, ARCH_IO_005, ARCH_UI_010).

use std::collections::HashSet;
use std::sync::Arc;

use ticad_engine::command::{Params, Value};
use ticad_engine::eco::{Change, ChangeKind, Eco, MatchBy, PlanOptions};

use crate::app::ShellState;
use crate::panels::Panel;
use crate::tr;
use crate::widgets::item_table::{
    CellValue, ColumnKind, ItemTable, ItemTableState, RowId, TableColumn, TableModel, TableRow,
};

/// Stable panel ID for the Netlist Changes review panel (UIG-021).
pub const ECO_REVIEW_PANEL_ID: &str = "netlist_changes";

#[derive(Clone, Debug, PartialEq, Eq)]
struct UiPlanOptions {
    match_by_reference: bool,
    replace_footprints: bool,
    remove_extra: bool,
    override_locks: bool,
    update_fields: bool,
    remove_extra_fields: bool,
    transfer_groups: bool,
    apply_design_blocks: bool,
}

impl Default for UiPlanOptions {
    fn default() -> Self {
        Self::from_plan_options(&PlanOptions::default())
    }
}

impl UiPlanOptions {
    fn from_plan_options(opts: &PlanOptions) -> Self {
        Self {
            match_by_reference: opts.match_by == MatchBy::Reference,
            replace_footprints: opts.replace_footprints,
            remove_extra: opts.remove_extra,
            override_locks: opts.override_locks,
            update_fields: opts.update_fields,
            remove_extra_fields: opts.remove_extra_fields,
            transfer_groups: opts.transfer_groups,
            apply_design_blocks: opts.apply_design_blocks,
        }
    }

    fn to_plan_params(&self, eco: &Eco) -> Option<Params> {
        let path = eco.source_path.as_ref()?;
        let libs = eco
            .options
            .libs
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(",");
        let mut p = Params::new()
            .text("path", path.to_string_lossy().as_ref())
            .with("match_by_reference", Value::Bool(self.match_by_reference))
            .with("replace_footprints", Value::Bool(self.replace_footprints))
            .with("remove_extra", Value::Bool(self.remove_extra))
            .with("override_locks", Value::Bool(self.override_locks))
            .with("update_fields", Value::Bool(self.update_fields))
            .with("remove_extra_fields", Value::Bool(self.remove_extra_fields))
            .with("transfer_groups", Value::Bool(self.transfer_groups))
            .with("apply_design_blocks", Value::Bool(self.apply_design_blocks))
            // No checkbox for this one: the re-plan keeps what the pending plan was made with.
            .text("group_by", eco.options.group_new_by.as_str());
        if !libs.is_empty() {
            p = p.text("libs", &libs);
        }
        Some(p)
    }
}

fn eco_table_columns() -> Vec<TableColumn> {
    vec![
        TableColumn {
            id: "include".into(),
            title: tr!("eco-col-include"),
            unit: None,
            kind: ColumnKind::Check,
            editable: true,
            default_width: 64.0,
        },
        TableColumn {
            id: "kind".into(),
            title: tr!("eco-col-kind"),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 130.0,
        },
        TableColumn {
            id: "reference".into(),
            title: tr!("eco-col-reference"),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 90.0,
        },
        TableColumn {
            id: "what".into(),
            title: tr!("eco-col-what"),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 120.0,
        },
        TableColumn {
            id: "from".into(),
            title: tr!("eco-col-from"),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 140.0,
        },
        TableColumn {
            id: "to".into(),
            title: tr!("eco-col-to"),
            unit: None,
            kind: ColumnKind::Text,
            editable: false,
            default_width: 140.0,
        },
    ]
}

fn change_uuid(kind: &ChangeKind) -> Option<&str> {
    match kind {
        ChangeKind::AddFootprint { footprint, .. } => Some(&footprint.uuid),
        ChangeKind::RemoveFootprint { uuid, .. }
        | ChangeKind::ReplaceFootprint { uuid, .. }
        | ChangeKind::ChangeReference { uuid, .. }
        | ChangeKind::ChangeValue { uuid, .. }
        | ChangeKind::ChangeField { uuid, .. }
        | ChangeKind::RemoveField { uuid, .. }
        | ChangeKind::ApplyDesignBlockLayout { uuid, .. }
        | ChangeKind::LinkSymbolPath { uuid, .. }
        | ChangeKind::ChangeNet { uuid, .. }
        | ChangeKind::ChangePinInfo { uuid, .. } => Some(uuid),
        ChangeKind::TransferGroup { footprint_uuid, .. } => Some(footprint_uuid),
        ChangeKind::ChangeNetClass { .. }
        | ChangeKind::ImportNetClass { .. }
        | ChangeKind::ImportDiffPair { .. }
        | ChangeKind::ImportRuleDirective { .. }
        | ChangeKind::ImportLengthGroup { .. } => None,
    }
}

struct RowFields {
    kind: String,
    reference: String,
    what: String,
    from: String,
    to: String,
}

fn describe_change_row(change: &Change) -> RowFields {
    match &change.kind {
        ChangeKind::AddFootprint { reference, lib_id, .. } => RowFields {
            kind: tr!("eco-kind-add-footprint"),
            reference: reference.clone(),
            what: tr!("eco-what-footprint"),
            from: String::new(),
            to: lib_id.clone(),
        },
        ChangeKind::RemoveFootprint { reference, .. } => RowFields {
            kind: tr!("eco-kind-remove-footprint"),
            reference: reference.clone(),
            what: tr!("eco-what-footprint"),
            from: tr!("eco-state-present"),
            to: String::new(),
        },
        ChangeKind::ReplaceFootprint {
            reference,
            old_lib_id,
            new_lib_id,
            ..
        } => RowFields {
            kind: tr!("eco-kind-replace-footprint"),
            reference: reference.clone(),
            what: tr!("eco-what-footprint"),
            from: old_lib_id.clone(),
            to: new_lib_id.clone(),
        },
        ChangeKind::ChangeReference { old_ref, new_ref, .. } => RowFields {
            kind: tr!("eco-kind-rename-reference"),
            reference: old_ref.clone(),
            what: tr!("eco-what-reference"),
            from: old_ref.clone(),
            to: new_ref.clone(),
        },
        ChangeKind::ChangeValue {
            reference,
            old_value,
            new_value,
            ..
        } => RowFields {
            kind: tr!("eco-kind-change-value"),
            reference: reference.clone(),
            what: tr!("eco-what-value"),
            from: old_value.clone(),
            to: new_value.clone(),
        },
        ChangeKind::ChangeField {
            reference,
            name,
            old_value,
            new_value,
            ..
        } => RowFields {
            kind: tr!("eco-kind-change-field"),
            reference: reference.clone(),
            what: name.clone(),
            from: old_value.clone().unwrap_or_default(),
            to: new_value.clone(),
        },
        ChangeKind::RemoveField {
            reference,
            name,
            old_value,
            ..
        } => RowFields {
            kind: tr!("eco-kind-remove-field"),
            reference: reference.clone(),
            what: name.clone(),
            from: old_value.clone(),
            to: String::new(),
        },
        ChangeKind::TransferGroup {
            reference,
            group_name,
            ..
        } => RowFields {
            kind: tr!("eco-kind-transfer-group"),
            reference: reference.clone(),
            what: tr!("eco-what-group"),
            from: String::new(),
            to: group_name.clone(),
        },
        ChangeKind::ApplyDesignBlockLayout {
            reference,
            block_name,
            ..
        } => RowFields {
            kind: tr!("eco-kind-apply-design-block"),
            reference: reference.clone(),
            what: tr!("eco-what-layout"),
            from: String::new(),
            to: block_name.clone(),
        },
        ChangeKind::LinkSymbolPath {
            reference,
            symbol_path,
            ..
        } => RowFields {
            kind: tr!("eco-kind-link-symbol-path"),
            reference: reference.clone(),
            what: tr!("eco-what-symbol-path"),
            from: String::new(),
            to: symbol_path.clone(),
        },
        ChangeKind::ChangeNet {
            reference,
            pad,
            old_net,
            new_net,
            ..
        } => RowFields {
            kind: tr!("eco-kind-change-net"),
            reference: reference.clone(),
            what: tr!("eco-what-pad", pad = pad.as_str()),
            from: old_net.clone(),
            to: new_net.clone(),
        },
        ChangeKind::ChangePinInfo {
            reference,
            pad,
            function,
            pin_type,
            ..
        } => RowFields {
            kind: tr!("eco-kind-change-pin-info"),
            reference: reference.clone(),
            what: tr!("eco-what-pad", pad = pad.as_str()),
            from: String::new(),
            to: format!(
                "{}/{}",
                function.as_deref().unwrap_or("-"),
                pin_type.as_deref().unwrap_or("-")
            ),
        },
        ChangeKind::ChangeNetClass {
            net,
            old_class,
            new_class,
        } => RowFields {
            kind: tr!("eco-kind-change-net-class"),
            reference: net.clone(),
            what: tr!("eco-what-net-class"),
            from: old_class
                .clone()
                .unwrap_or_else(|| tr!("eco-state-default")),
            to: new_class.clone(),
        },
        ChangeKind::ImportNetClass { name, old, new, .. } => RowFields {
            kind: tr!("eco-kind-import-net-class"),
            reference: name.clone(),
            what: tr!("eco-what-net-class"),
            from: if old.is_some() {
                tr!("eco-state-defined")
            } else {
                String::new()
            },
            to: if new.is_some() {
                tr!("eco-state-updated")
            } else {
                tr!("eco-state-removed")
            },
        },
        ChangeKind::ImportDiffPair { name, old, new } => RowFields {
            kind: tr!("eco-kind-import-diff-pair"),
            reference: name.clone(),
            what: tr!("eco-what-diff-pair"),
            from: if old.is_some() {
                tr!("eco-state-defined")
            } else {
                String::new()
            },
            to: if new.is_some() {
                tr!("eco-state-updated")
            } else {
                tr!("eco-state-removed")
            },
        },
        ChangeKind::ImportRuleDirective {
            name,
            old_text,
            new_text,
        } => RowFields {
            kind: tr!("eco-kind-import-rule-directive"),
            reference: name.clone(),
            what: tr!("eco-what-rule-directive"),
            from: old_text.clone().unwrap_or_default(),
            to: new_text.clone().unwrap_or_default(),
        },
        ChangeKind::ImportLengthGroup { name, old, new } => RowFields {
            kind: tr!("eco-kind-import-length-group"),
            reference: name.clone(),
            what: tr!("eco-what-length-group"),
            from: if old.is_some() {
                tr!("eco-state-defined")
            } else {
                String::new()
            },
            to: if new.is_some() {
                tr!("eco-state-updated")
            } else {
                tr!("eco-state-removed")
            },
        },
    }
}

/// Build a [`TableModel`] representing all proposed changes in `eco`.
pub fn build_eco_table_model(eco: &Eco) -> TableModel {
    build_eco_table_model_with_exclusions(eco, &HashSet::new(), 1)
}

fn build_eco_table_model_with_exclusions(
    eco: &Eco,
    excluded_ids: &HashSet<String>,
    version: u64,
) -> TableModel {
    let rows = eco
        .changes
        .iter()
        .enumerate()
        .map(|(idx, change)| {
            let fields = describe_change_row(change);
            let included = change.included && !excluded_ids.contains(&change.id.0);
            TableRow {
                id: idx as RowId,
                cells: vec![
                    CellValue::Bool(included),
                    CellValue::Text(fields.kind),
                    CellValue::Text(fields.reference),
                    CellValue::Text(fields.what),
                    CellValue::Text(fields.from),
                    CellValue::Text(fields.to),
                ],
                editable_cells: None,
            }
        })
        .collect();

    TableModel {
        version,
        columns: eco_table_columns(),
        rows,
        empty_message: tr!("eco-empty-plan"),
    }
}

/// Dockable Netlist Changes review panel (T2.552).
pub struct EcoReviewPanel {
    table_state: ItemTableState,
    selected_rows: HashSet<RowId>,
    excluded_ids: HashSet<String>,
    last_eco_gen: u64,
    last_locale: String,
    model_version: u64,
    cached_model: TableModel,
    options: UiPlanOptions,
}

impl Default for EcoReviewPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl EcoReviewPanel {
    pub fn new() -> Self {
        let empty_model = TableModel {
            version: 1,
            columns: eco_table_columns(),
            rows: Vec::new(),
            empty_message: tr!("eco-no-plan"),
        };
        Self {
            table_state: ItemTableState::new(egui::Id::unique("eco_review_table")),
            selected_rows: HashSet::new(),
            excluded_ids: HashSet::new(),
            last_eco_gen: 0,
            last_locale: crate::i18n::locale(),
            model_version: 1,
            cached_model: empty_model,
            options: UiPlanOptions::default(),
        }
    }

    fn sync_model(&mut self, eco: Option<&Arc<Eco>>, eco_gen: u64) {
        let cur_locale = crate::i18n::locale();
        let locale_changed = self.last_locale != cur_locale;
        let eco_changed = eco_gen != self.last_eco_gen || (eco.is_some() && self.last_eco_gen == 0);
        if !locale_changed && !eco_changed {
            return;
        }
        self.last_locale = cur_locale;
        if eco_changed {
            self.last_eco_gen = eco_gen;
            self.selected_rows.clear();
            self.excluded_ids.clear();
            if let Some(eco) = eco {
                self.options = UiPlanOptions::from_plan_options(&eco.options);
                for c in &eco.changes {
                    if !c.included {
                        self.excluded_ids.insert(c.id.0.clone());
                    }
                }
            }
        }
        self.model_version += 1;

        self.cached_model = match eco {
            Some(eco) => build_eco_table_model_with_exclusions(
                eco,
                &self.excluded_ids,
                self.model_version,
            ),
            None => TableModel {
                version: self.model_version,
                columns: eco_table_columns(),
                rows: Vec::new(),
                empty_message: tr!("eco-no-plan"),
            },
        };
    }

    fn rebuild_model(&mut self, eco: &Eco) {
        self.model_version += 1;
        self.cached_model =
            build_eco_table_model_with_exclusions(eco, &self.excluded_ids, self.model_version);
    }

    fn draw_options(&mut self, ui: &mut egui::Ui, eco: Option<&Arc<Eco>>, state: &mut ShellState) {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            changed |= ui
                .checkbox(&mut self.options.match_by_reference, tr!("eco-opt-match-ref"))
                .changed();
            changed |= ui
                .checkbox(&mut self.options.replace_footprints, tr!("eco-opt-replace-fp"))
                .changed();
            changed |= ui
                .checkbox(&mut self.options.remove_extra, tr!("eco-opt-remove-extra"))
                .changed();
            changed |= ui
                .checkbox(&mut self.options.override_locks, tr!("eco-opt-override-locks"))
                .changed();
            changed |= ui
                .checkbox(&mut self.options.update_fields, tr!("eco-opt-update-fields"))
                .changed();
            changed |= ui
                .checkbox(
                    &mut self.options.remove_extra_fields,
                    tr!("eco-opt-remove-extra-fields"),
                )
                .changed();
            changed |= ui
                .checkbox(
                    &mut self.options.transfer_groups,
                    tr!("eco-opt-transfer-groups"),
                )
                .changed();
            changed |= ui
                .checkbox(
                    &mut self.options.apply_design_blocks,
                    tr!("eco-opt-apply-design-blocks"),
                )
                .changed();
        });
        if changed
            && let Some(eco) = eco
            && let Some(params) = self.options.to_plan_params(eco)
        {
            state.send_command("netlist.plan", params);
        }
    }
}

impl Panel for EcoReviewPanel {
    fn id(&self) -> &str {
        ECO_REVIEW_PANEL_ID
    }

    fn title(&self) -> String {
        tr!("eco-panel-title")
    }

    fn min_bottom_dock_height(&self) -> Option<f32> {
        // Reserve enough height in the bottom dock for tab bar, table header,
        // empty-state / change rows, and the Apply/Discard action row (UIG-121).
        Some(190.0)
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let eco_gen = state.handle.pending_eco_gen();
        let eco = state.handle.pending_eco();
        self.sync_model(eco.as_ref(), eco_gen);

        let space_s = state.ui_tokens.space_s;
        let apply_label = tr!("eco-btn-apply");
        let discard_label = tr!("eco-btn-discard");
        let btn_pad = ui.spacing().button_padding.x * 2.0;
        let (apply_w, discard_w) = ui.fonts_mut(|f| {
            let aw = f
                .layout_no_wrap(
                    apply_label.clone(),
                    state.ui_tokens.text_body.clone(),
                    state.ui_tokens.fg_text,
                )
                .size()
                .x
                + btn_pad;
            let dw = f
                .layout_no_wrap(
                    discard_label.clone(),
                    state.ui_tokens.text_body.clone(),
                    state.ui_tokens.fg_text,
                )
                .size()
                .x
                + btn_pad;
            (aw, dw)
        });
        let wraps = apply_w + discard_w + ui.spacing().item_spacing.x > ui.available_width();
        let footer_rows = if wraps { 2.0 } else { 1.0 };
        let footer_height = state.ui_tokens.control * footer_rows
            + if wraps { space_s } else { 0.0 }
            + state.ui_tokens.space_m;

        // Keep the bottom action row visible and scroll the options + list above it (UIG-121).
        let scroll_height = (ui.available_height() - footer_height - space_s).max(0.0);
        let table_out = egui::ScrollArea::vertical()
            .id_salt("eco_review_content_scroll")
            .max_height(scroll_height)
            .min_scrolled_height(scroll_height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                crate::a11y::record_scroll_clip(ui);
                if eco.is_some() {
                    self.draw_options(ui, eco.as_ref(), state);
                    ui.add_space(space_s);
                }
                let inner_table_h = ui.available_height().max(120.0);
                ui.allocate_ui(egui::vec2(ui.available_width(), inner_table_h), |ui| {
                    ItemTable::show(
                        ui,
                        &state.ui_tokens,
                        &self.cached_model,
                        &mut self.table_state,
                        &self.selected_rows,
                    )
                })
                .inner
            })
            .inner;

        if let Some(eco_ref) = eco.as_ref() {
            if let Some(edit) = table_out.edited_cell
                && edit.col == 0
                && let CellValue::Bool(included) = edit.value
                && let Some(change) = eco_ref.changes.get(edit.row_id as usize)
            {
                if included {
                    self.excluded_ids.remove(&change.id.0);
                } else {
                    self.excluded_ids.insert(change.id.0.clone());
                }
                self.rebuild_model(eco_ref);
            }

            if let Some(new_sel) = table_out.selection_change {
                self.selected_rows = new_sel;
                let uuids: Vec<String> = self
                    .selected_rows
                    .iter()
                    .filter_map(|&row_id| {
                        eco_ref
                            .changes
                            .get(row_id as usize)
                            .and_then(|c| change_uuid(&c.kind))
                            .map(str::to_owned)
                    })
                    .collect();
                // Write the shared selection too: synchronised views copy it over the editor's
                // own selection on every poll, which would otherwise undo this.
                if let Some(shared) = state.editor.shared_selection() {
                    shared.replace(uuids.clone());
                }
                state.editor.selection.replace(uuids);
            }
        }

        ui.add_space(space_s);
        ui.horizontal_wrapped(|ui| {
            let has_plan = eco.is_some();
            let has_changes = eco.as_ref().is_some_and(|e| !e.changes.is_empty());

            if ui
                .add_enabled(has_changes, egui::Button::new(tr!("eco-btn-apply")))
                .clicked()
            {
                let mut excluded: Vec<&str> =
                    self.excluded_ids.iter().map(String::as_str).collect();
                excluded.sort_unstable();
                let params = if excluded.is_empty() {
                    Params::new()
                } else {
                    Params::new().text("exclude", &excluded.join(","))
                };
                state.send_command("netlist.apply", params);
            }

            if ui
                .add_enabled(has_plan, egui::Button::new(tr!("eco-btn-discard")))
                .clicked()
            {
                state.handle.clear_pending_eco();
                self.excluded_ids.clear();
                self.selected_rows.clear();
            }
        });
    }
}
