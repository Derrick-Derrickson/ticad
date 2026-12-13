//! Selection Filter panel: persistent picking filter over object types, side, layer, and
//! locked state (T2.105, REQ_UI_114, ARCH_UI_008, ARCH_UI_010).

use egui::RichText;
use ticad_edit::pick::{Filter, LockedFilter, SideFilter};

use crate::app::{Shell, ShellState};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tokens::Tokens;
use crate::tr;

/// Stable panel identifier used in saved layouts and `panel.show select_filter` (UIG-021).
pub const PANEL_ID: &str = "select_filter";

/// Dockable Selection Filter panel (UIG-089). Holds no copy of the filter; reads and mutates
/// `EditorState::select_filter` directly.
pub struct SelectFilterPanel {
    title: String,
}

impl Default for SelectFilterPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl SelectFilterPanel {
    pub fn new() -> Self {
        Self {
            title: tr!(
                "panel-select-filter-title",
                context: "Title of the Selection Filter panel"
            ),
        }
    }

    /// Default placement: hidden on the trailing dock edge, matching Layers.
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Trailing)
    }

    /// Register the Selection Filter panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    fn draw_empty_placeholder(ui: &mut egui::Ui, tokens: &Tokens) {
        let msg = tr!(
            "panel-select-filter-empty",
            context: "Placeholder when no board is open in the Selection Filter panel"
        );
        ui.centered_and_justified(|ui| {
            let resp = ui.label(
                RichText::new(&msg)
                    .font(tokens.text_body.clone())
                    .color(tokens.fg_inactive),
            );
            crate::a11y::label_response(&resp, egui::accesskit::Role::Label, &msg);
        });
    }
}

impl Panel for SelectFilterPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> &str {
        &self.title
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();
        let Some(board_layers) = state.snapshot.as_ref().map(|s| s.board.layers.clone()) else {
            Self::draw_empty_placeholder(ui, &tokens);
            return;
        };

        let handle = state.editor.select_filter();
        let mut filter = handle.get();
        let mut changed = false;

        egui::ScrollArea::vertical()
            .id_salt("select_filter_scroll")
            .show(ui, |ui| {
                crate::a11y::record_scroll_clip(ui);
                ui.horizontal(|ui| {
                    let reset_label = tr!(
                        "select-filter-reset",
                        context: "Button to enable all object types and reset selection filter restrictions"
                    );
                    let btn_resp = ui.button(&reset_label);
                    crate::a11y::label_response(&btn_resp, egui::accesskit::Role::Button, &reset_label);
                    if btn_resp.clicked() {
                        handle.reset();
                        filter = handle.get();
                    }
                });

                ui.add_space(tokens.space_s);
                ui.label(
                    RichText::new(tr!(
                        "select-filter-section-types",
                        context: "Section heading for object type checkboxes in Selection Filter panel"
                    ))
                    .font(tokens.text_small.clone())
                    .color(tokens.fg_inactive),
                );
                ui.add_space(tokens.space_s * 0.5);

                let mut type_row = |label: String, val: &mut bool| {
                    let resp = ui.checkbox(val, &label);
                    crate::a11y::label_response(&resp, egui::accesskit::Role::CheckBox, &label);
                    if resp.changed() {
                        changed = true;
                    }
                };

                type_row(
                    tr!("select-filter-type-footprints", context: "Selection filter checkbox: Footprints"),
                    &mut filter.footprints,
                );
                type_row(
                    tr!("select-filter-type-tracks", context: "Selection filter checkbox: Tracks"),
                    &mut filter.tracks,
                );
                type_row(
                    tr!("select-filter-type-vias", context: "Selection filter checkbox: Vias"),
                    &mut filter.vias,
                );
                type_row(
                    tr!("select-filter-type-pads", context: "Selection filter checkbox: Pads"),
                    &mut filter.pads,
                );
                type_row(
                    tr!("select-filter-type-zones", context: "Selection filter checkbox: Zones"),
                    &mut filter.zones,
                );
                type_row(
                    tr!("select-filter-type-rule-areas", context: "Selection filter checkbox: Rule Areas"),
                    &mut filter.rule_areas,
                );
                type_row(
                    tr!("select-filter-type-text", context: "Selection filter checkbox: Text"),
                    &mut filter.text,
                );
                type_row(
                    tr!("select-filter-type-graphics", context: "Selection filter checkbox: Graphics"),
                    &mut filter.graphics,
                );
                type_row(
                    tr!("select-filter-type-dimensions", context: "Selection filter checkbox: Dimensions"),
                    &mut filter.dimensions,
                );
                type_row(
                    tr!("select-filter-type-points", context: "Selection filter checkbox: Points"),
                    &mut filter.points,
                );
                type_row(
                    tr!("select-filter-type-locked", context: "Selection filter checkbox: Locked items"),
                    &mut filter.include_locked,
                );
                let prev_other = filter.other;
                type_row(
                    tr!("select-filter-type-other", context: "Selection filter checkbox: Other"),
                    &mut filter.other,
                );
                if filter.other != prev_other {
                    filter.barcodes = filter.other;
                }

                ui.add_space(tokens.space_s);
                ui.separator();
                ui.add_space(tokens.space_s * 0.5);

                ui.label(
                    RichText::new(tr!(
                        "select-filter-section-scope",
                        context: "Section heading for side, layer, and locked scope in Selection Filter panel"
                    ))
                    .font(tokens.text_small.clone())
                    .color(tokens.fg_inactive),
                );
                ui.add_space(tokens.space_s * 0.5);

                egui::Grid::new("select_filter_scope_grid")
                    .num_columns(2)
                    .spacing([tokens.space_s, tokens.space_s * 0.5])
                    .show(ui, |ui| {
                        // Side filter
                        let side_lbl = tr!(
                            "select-filter-side-label",
                            context: "Label for side filter dropdown"
                        );
                        ui.label(&side_lbl);
                        let side_text = side_label(filter.side);
                        let side_combo = egui::ComboBox::from_id_salt("select_filter_side")
                            .selected_text(side_text)
                            .show_ui(ui, |ui| {
                                for side in [SideFilter::All, SideFilter::Front, SideFilter::Back] {
                                    if ui
                                        .selectable_value(&mut filter.side, side, side_label(side))
                                        .changed()
                                    {
                                        changed = true;
                                    }
                                }
                            });
                        crate::a11y::label_response(
                            &side_combo.response,
                            egui::accesskit::Role::ComboBox,
                            &side_lbl,
                        );
                        ui.end_row();

                        // Layer filter
                        let layer_lbl = tr!(
                            "select-filter-layer-label",
                            context: "Label for layer filter dropdown"
                        );
                        ui.label(&layer_lbl);
                        let all_layers_text = tr!(
                            "select-filter-layer-all",
                            context: "Option in layer filter dropdown for all layers"
                        );
                        let layer_text = filter
                            .layer
                            .and_then(|id| {
                                board_layers
                                    .iter()
                                    .find(|d| d.id == id)
                                    .map(|d| d.name())
                                    .or_else(|| Some(id.name()))
                            })
                            .unwrap_or_else(|| all_layers_text.clone());
                        let layer_combo = egui::ComboBox::from_id_salt("select_filter_layer")
                            .selected_text(layer_text)
                            .show_ui(ui, |ui| {
                                if ui
                                    .selectable_value(&mut filter.layer, None, &all_layers_text)
                                    .changed()
                                {
                                    changed = true;
                                }
                                for def in &board_layers {
                                    if ui
                                        .selectable_value(
                                            &mut filter.layer,
                                            Some(def.id),
                                            def.name(),
                                        )
                                        .changed()
                                    {
                                        changed = true;
                                    }
                                }
                            });
                        crate::a11y::label_response(
                            &layer_combo.response,
                            egui::accesskit::Role::ComboBox,
                            &layer_lbl,
                        );
                        ui.end_row();

                        // Locked filter
                        let locked_lbl = tr!(
                            "select-filter-locked-label",
                            context: "Label for locked-state filter dropdown"
                        );
                        ui.label(&locked_lbl);
                        let locked_text = locked_label(filter.locked);
                        let locked_combo = egui::ComboBox::from_id_salt("select_filter_locked")
                            .selected_text(locked_text)
                            .show_ui(ui, |ui| {
                                for mode in [
                                    LockedFilter::All,
                                    LockedFilter::Unlocked,
                                    LockedFilter::Locked,
                                ] {
                                    if ui
                                        .selectable_value(
                                            &mut filter.locked,
                                            mode,
                                            locked_label(mode),
                                        )
                                        .changed()
                                    {
                                        changed = true;
                                    }
                                }
                            });
                        crate::a11y::label_response(
                            &locked_combo.response,
                            egui::accesskit::Role::ComboBox,
                            &locked_lbl,
                        );
                        ui.end_row();
                    });
            });

        if changed {
            handle.set(filter);
        }
    }
}

fn side_label(side: SideFilter) -> String {
    match side {
        SideFilter::All => tr!("select-filter-side-all", context: "Side filter option: All"),
        SideFilter::Front => tr!("select-filter-side-front", context: "Side filter option: Front"),
        SideFilter::Back => tr!("select-filter-side-back", context: "Side filter option: Back"),
    }
}

fn locked_label(locked: LockedFilter) -> String {
    match locked {
        LockedFilter::All => tr!("select-filter-locked-all", context: "Locked filter option: All"),
        LockedFilter::Unlocked => {
            tr!("select-filter-locked-unlocked", context: "Locked filter option: Unlocked")
        }
        LockedFilter::Locked => {
            tr!("select-filter-locked-locked", context: "Locked filter option: Locked only")
        }
    }
}

/// Summarize `filter` for the status bar when it is not the default (`Filter::all()`).
/// Returns `None` when the filter is at its default permissive state.
pub fn summarize_filter(filter: &Filter) -> Option<String> {
    summarize_filter_with_layers(filter, &[])
}

/// Summarize `filter` for the status bar using `board_layers` to resolve user layer names.
/// Returns `None` when the filter is at its default permissive state (`Filter::all()`).
pub fn summarize_filter_with_layers(
    filter: &Filter,
    board_layers: &[ticad_model::LayerDef],
) -> Option<String> {
    if *filter == Filter::all() {
        return None;
    }

    let type_flags = [
        (
            filter.footprints,
            tr!("select-filter-type-footprints", context: "Selection filter checkbox: Footprints"),
        ),
        (
            filter.tracks,
            tr!("select-filter-type-tracks", context: "Selection filter checkbox: Tracks"),
        ),
        (
            filter.vias,
            tr!("select-filter-type-vias", context: "Selection filter checkbox: Vias"),
        ),
        (
            filter.pads,
            tr!("select-filter-type-pads", context: "Selection filter checkbox: Pads"),
        ),
        (
            filter.zones,
            tr!("select-filter-type-zones", context: "Selection filter checkbox: Zones"),
        ),
        (
            filter.rule_areas,
            tr!("select-filter-type-rule-areas", context: "Selection filter checkbox: Rule Areas"),
        ),
        (
            filter.text,
            tr!("select-filter-type-text", context: "Selection filter checkbox: Text"),
        ),
        (
            filter.graphics,
            tr!("select-filter-type-graphics", context: "Selection filter checkbox: Graphics"),
        ),
        (
            filter.dimensions,
            tr!("select-filter-type-dimensions", context: "Selection filter checkbox: Dimensions"),
        ),
        (
            filter.points,
            tr!("select-filter-type-points", context: "Selection filter checkbox: Points"),
        ),
        (
            filter.other,
            tr!("select-filter-type-other", context: "Selection filter checkbox: Other"),
        ),
    ];

    let total = type_flags.len();
    let enabled: Vec<String> = type_flags
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect();

    let mut parts = Vec::new();
    if enabled.is_empty() {
        parts.push(tr!(
            "status-select-filter-none",
            context: "Status bar summary when all object types are disabled in selection filter"
        ));
    } else if enabled.len() < total {
        if enabled.len() <= 2 {
            parts.push(enabled.join(", "));
        } else {
            parts.push(tr!(
                "status-select-filter-types-count",
                context: "Status bar summary count of enabled object types",
                count = enabled.len(),
                total = total
            ));
        }
    }

    if filter.side != SideFilter::All {
        parts.push(tr!(
            "status-select-filter-side",
            context: "Status bar summary for active side filter",
            side = side_label(filter.side)
        ));
    }

    if let Some(layer) = filter.layer {
        let layer_name = board_layers
            .iter()
            .find(|d| d.id == layer)
            .map(crate::panels::layers::layer_def_display_name)
            .unwrap_or_else(|| crate::panels::layers::layer_display_name_for_id(layer));
        parts.push(tr!(
            "status-select-filter-layer",
            context: "Status bar summary for active layer filter",
            layer = layer_name
        ));
    }

    if filter.locked != LockedFilter::All {
        parts.push(locked_label(filter.locked));
    } else if !filter.include_locked {
        parts.push(tr!(
            "status-select-filter-no-locked",
            context: "Status bar summary when locked items are excluded from selection"
        ));
    }

    if parts.is_empty() {
        return None;
    }

    Some(tr!(
        "status-select-filter",
        context: "Status bar indicator summarizing non-default selection filter",
        summary = parts.join(", ")
    ))
}
