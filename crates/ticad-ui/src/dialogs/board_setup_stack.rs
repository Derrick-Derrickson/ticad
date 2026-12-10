//! Board Setup pages for Layer Stack and Layers (T2.148, REQ_BRD_060, ARCH_UI_019).
//!
//! Reads [`LayerStack`] and [`Board::layers`] from the board snapshot, displays
//! them in virtualised [`ItemTable`]s with unit-aware formatting (UIG-101, UIG-124),
//! validates inline edits (UIG-098), and emits `ARCH_EDIT_001` batch commands on
//! Apply / Save.

use std::collections::{BTreeMap, HashSet};

use egui::{Align, Layout, Pos2, Rect, RichText, Stroke, Vec2};
use ticad_engine::command::{Params, Value};
use ticad_engine::handle::BatchCommand;
use ticad_model::numeric::{format_length, parse_length, LengthUnit};
use ticad_model::stack::{StackKind, StackLayer};
use ticad_model::units::Nm;
use ticad_model::Board;

use super::board_setup::{
    build_setup_set_commands, defaults_for_paths, reflected_setting_field, BoardSetupPage,
};
use crate::tokens::Tokens;
use crate::widgets::{
    eval_float_expr, eval_length_expr, format_length_field, CellEdit, CellValue, ColumnKind,
    FieldKind, FieldValue, FormField, FormSection, ItemTable, ItemTableState, RowId, TableColumn,
    TableModel, TableRow,
};

const LAYER_STACK_PATHS: &[&str] = &[
    "stack.copper_finish",
    "stack.via_plating",
    "stack.symmetric",
    "fab.plated_edge",
    "fab.castellation",
    "fab.press_fit",
    "fab.edge_connector",
    "fab.edge_bevel_deg",
];

fn unit_label(unit: LengthUnit) -> &'static str {
    match unit {
        LengthUnit::Mm => "mm",
        LengthUnit::Mil => "mil",
        LengthUnit::In => "in",
        LengthUnit::Um => "µm",
    }
}

fn nm_to_unit_f64(nm: Nm, unit: LengthUnit) -> f64 {
    match unit {
        LengthUnit::Mm => nm as f64 / 1_000_000.0,
        LengthUnit::Um => nm as f64 / 1_000.0,
        LengthUnit::Mil => nm as f64 / 25_400.0,
        LengthUnit::In => nm as f64 / 25_400_000.0,
    }
}

fn trim_decimal(s: &str) -> String {
    if let Some((int_part, frac_part)) = s.split_once('.') {
        let trimmed = frac_part.trim_end_matches('0');
        if trimmed.is_empty() {
            int_part.to_owned()
        } else {
            format!("{int_part}.{trimmed}")
        }
    } else {
        s.to_owned()
    }
}

fn format_length_cmd(nm: Nm, unit: LengthUnit) -> String {
    for p in 0..=9 {
        let raw = format_length(nm, unit, p);
        if parse_length(&raw, unit) == Ok(nm) {
            let num = raw.strip_suffix(unit.suffix()).unwrap_or(&raw);
            return format!("{}{}", trim_decimal(num), unit.suffix());
        }
    }
    let raw = format_length(nm, LengthUnit::Mm, 6);
    let num = raw.strip_suffix("mm").unwrap_or(&raw);
    format!("{}mm", trim_decimal(num))
}

fn stack_layer_type_label(layer: &StackLayer) -> String {
    match layer.kind {
        StackKind::Copper => {
            crate::tr!("board-setup-stack-type-copper", context: "Stack layer type")
        }
        StackKind::Dielectric => match layer.sub_type.as_str() {
            "core" => crate::tr!("board-setup-stack-type-core", context: "Dielectric subtype"),
            "prepreg" => {
                crate::tr!("board-setup-stack-type-prepreg", context: "Dielectric subtype")
            }
            _ => crate::tr!("board-setup-stack-type-dielectric", context: "Stack layer type"),
        },
        StackKind::SolderMask => {
            crate::tr!("board-setup-stack-type-mask", context: "Stack layer type")
        }
        StackKind::Silkscreen => {
            crate::tr!("board-setup-stack-type-silk", context: "Stack layer type")
        }
        StackKind::Paste => {
            crate::tr!("board-setup-stack-type-paste", context: "Stack layer type")
        }
        StackKind::SurfaceFinish => {
            crate::tr!("board-setup-stack-type-finish", context: "Stack layer type")
        }
        StackKind::Coverlay
        | StackKind::Stiffener
        | StackKind::Adhesive
        | StackKind::BendArea
        | StackKind::PressureSensitiveAdhesive => {
            crate::tr!("board-setup-stack-type-flex", context: "Flex stack layer type")
        }
    }
}

fn stack_layer_key(layer_name: &str, prop: &str) -> String {
    format!("stack_layer.{layer_name}.{prop}")
}

fn layer_prop_key(layer_name: &str, prop: &str) -> String {
    format!("layer.{layer_name}.{prop}")
}

/// Board Setup "Layer Stack" page: cross-section preview, editable layer stack table,
/// and physical stackup / board finish properties.
pub struct LayerStackPage {
    table_state: ItemTableState,
    selection: HashSet<RowId>,
}

impl Default for LayerStackPage {
    fn default() -> Self {
        Self::new()
    }
}

impl LayerStackPage {
    pub fn new() -> Self {
        Self {
            table_state: ItemTableState::new(egui::Id::unique("board_setup_layer_stack_table")),
            selection: HashSet::new(),
        }
    }

    pub fn build_table_model(
        board: &Board,
        pending: &BTreeMap<String, String>,
        unit: LengthUnit,
        read_only: bool,
    ) -> TableModel {
        let columns = vec![
            TableColumn {
                id: "layer".to_owned(),
                title: crate::tr!("board-setup-col-layer", context: "Layer stack table column"),
                unit: None,
                kind: ColumnKind::Text,
                editable: false,
                default_width: 130.0,
            },
            TableColumn {
                id: "type".to_owned(),
                title: crate::tr!("board-setup-col-type", context: "Layer stack table column"),
                unit: None,
                kind: ColumnKind::Text,
                editable: false,
                default_width: 110.0,
            },
            TableColumn {
                id: "material".to_owned(),
                title: crate::tr!("board-setup-col-material", context: "Layer stack table column"),
                unit: None,
                kind: ColumnKind::Text,
                editable: false,
                default_width: 150.0,
            },
            TableColumn {
                id: "thickness".to_owned(),
                title: crate::tr!("board-setup-col-thickness", context: "Layer stack table column"),
                unit: Some(unit_label(unit).to_owned()),
                kind: ColumnKind::Number,
                editable: !read_only,
                default_width: 115.0,
            },
            TableColumn {
                id: "epsilon_r".to_owned(),
                title: crate::tr!("board-setup-col-epsilon-r", context: "Layer stack table column"),
                unit: None,
                kind: ColumnKind::Number,
                editable: !read_only,
                default_width: 75.0,
            },
            TableColumn {
                id: "loss_tangent".to_owned(),
                title: crate::tr!("board-setup-col-loss-tangent", context: "Layer stack table column"),
                unit: None,
                kind: ColumnKind::Number,
                editable: !read_only,
                default_width: 85.0,
            },
        ];

        let rows = board
            .stack
            .layers
            .iter()
            .enumerate()
            .map(|(idx, layer)| {
                let thickness_nm = pending
                    .get(&stack_layer_key(&layer.name, "thickness"))
                    .and_then(|raw| eval_length_expr(raw, layer.thickness(), unit).ok())
                    .unwrap_or_else(|| layer.thickness());

                let is_dielectric = layer.kind == StackKind::Dielectric;
                let eps_val = if let Some(raw) = pending.get(&stack_layer_key(&layer.name, "epsilon_r")) {
                    if raw == "-" { None } else { eval_float_expr(raw).ok() }
                } else {
                    layer.slab.epsilon_r
                };
                let loss_val = if let Some(raw) = pending.get(&stack_layer_key(&layer.name, "loss_tangent")) {
                    if raw == "-" { None } else { eval_float_expr(raw).ok() }
                } else {
                    layer.slab.loss_tangent
                };

                let eps_cell = match eps_val {
                    Some(v) => CellValue::Number {
                        value: v,
                        display: trim_decimal(&format!("{v:.4}")),
                    },
                    None => CellValue::Text("-".to_owned()),
                };
                let loss_cell = match loss_val {
                    Some(v) => CellValue::Number {
                        value: v,
                        display: trim_decimal(&format!("{v:.5}")),
                    },
                    None => CellValue::Text("-".to_owned()),
                };

                TableRow {
                    id: idx as RowId,
                    cells: vec![
                        CellValue::Text(layer.name.clone()),
                        CellValue::Text(stack_layer_type_label(layer)),
                        CellValue::Text(layer.slab.material.clone()),
                        CellValue::Number {
                            value: nm_to_unit_f64(thickness_nm, unit),
                            display: format_length_field(thickness_nm, unit),
                        },
                        eps_cell,
                        loss_cell,
                    ],
                    editable_cells: Some(vec![
                        false,
                        false,
                        false,
                        !read_only && !layer.slab.thickness_locked,
                        !read_only && is_dielectric,
                        !read_only && is_dielectric,
                    ]),
                }
            })
            .collect();

        TableModel {
            version: board.stack.layers.len() as u64 + pending.len() as u64,
            columns,
            rows,
            empty_message: crate::tr!(
                "board-setup-stack-empty",
                context: "Empty state in Layer Stack table"
            ),
        }
    }

    pub fn apply_cell_edit(
        board: &Board,
        edit: &CellEdit,
        pending: &mut BTreeMap<String, String>,
        unit: LengthUnit,
        validation_error: &mut Option<String>,
    ) {
        let Some(layer) = board.stack.layers.get(edit.row_id as usize) else {
            return;
        };
        let raw = edit.value.display_str().trim();
        match edit.col {
            3 => match eval_length_expr(raw, layer.thickness(), unit) {
                Ok(nm) if nm >= 0 => {
                    pending.insert(
                        stack_layer_key(&layer.name, "thickness"),
                        format_length_cmd(nm, unit),
                    );
                    *validation_error = None;
                }
                Ok(_) => {
                    *validation_error = Some(crate::tr!(
                        "board-setup-err-negative-thickness",
                        context: "Validation error for negative layer thickness"
                    ));
                }
                Err(err) => {
                    *validation_error = Some(err);
                }
            },
            4 => {
                if raw.is_empty() || raw == "-" {
                    pending.insert(stack_layer_key(&layer.name, "epsilon_r"), "-".to_owned());
                    *validation_error = None;
                } else {
                    match eval_float_expr(raw) {
                        Ok(v) if v > 0.0 => {
                            pending.insert(stack_layer_key(&layer.name, "epsilon_r"), format!("{v}"));
                            *validation_error = None;
                        }
                        Ok(_) => {
                            *validation_error = Some(crate::tr!(
                                "board-setup-err-positive-number",
                                context: "Validation error when a positive number is required"
                            ));
                        }
                        Err(err) => {
                            *validation_error = Some(err);
                        }
                    }
                }
            }
            5 => {
                if raw.is_empty() || raw == "-" {
                    pending.insert(stack_layer_key(&layer.name, "loss_tangent"), "-".to_owned());
                    *validation_error = None;
                } else {
                    match eval_float_expr(raw) {
                        Ok(v) if v >= 0.0 => {
                            pending.insert(
                                stack_layer_key(&layer.name, "loss_tangent"),
                                format!("{v}"),
                            );
                            *validation_error = None;
                        }
                        Ok(_) => {
                            *validation_error = Some(crate::tr!(
                                "board-setup-err-nonnegative-number",
                                context: "Validation error when a non-negative number is required"
                            ));
                        }
                        Err(err) => {
                            *validation_error = Some(err);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

impl BoardSetupPage for LayerStackPage {
    fn id(&self) -> &'static str {
        "layer_stack"
    }

    fn title(&self) -> String {
        crate::tr!("board-setup-page-layer-stack", context: "Board Setup page title")
    }

    fn keywords(&self) -> &'static [&'static str] {
        &[
            "stackup",
            "dielectric",
            "finish",
            "thickness",
            "via span",
            "fabrication",
            "material",
        ]
    }

    fn required_commands(&self) -> &'static [&'static str] {
        &["setup.set", "object.set"]
    }

    fn draw_preview(&self, ui: &mut egui::Ui, board: &Board, tokens: &Tokens, _unit: LengthUnit) {
        if board.stack.layers.is_empty() {
            return;
        }
        let heading = crate::tr!(
            "board-setup-stack-preview",
            context: "Heading for stackup cross-section preview"
        );
        ui.label(
            RichText::new(heading)
                .font(tokens.text_small.clone())
                .color(tokens.fg_inactive),
        );
        let width = ui.available_width().max(220.0);
        let height = 56.0;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, tokens.radius, tokens.bg_view);
        painter.rect_stroke(
            rect,
            tokens.radius,
            Stroke::new(1.0, tokens.border_subtle),
            egui::StrokeKind::Inside,
        );

        let inner = rect.shrink(6.0);
        let count = board.stack.layers.len().max(1) as f32;
        let row_h = (inner.height() / count).max(2.0);
        for (i, layer) in board.stack.layers.iter().enumerate() {
            let y0 = inner.top() + i as f32 * row_h;
            let y1 = (y0 + row_h - 1.0).max(y0 + 1.0);
            let fill = match layer.kind {
                StackKind::Copper => tokens.accent,
                StackKind::Dielectric => tokens.bg_window_alt,
                StackKind::SolderMask => tokens.fg_positive,
                StackKind::Silkscreen => tokens.fg_text,
                _ => tokens.fg_inactive,
            };
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(inner.left(), y0), Pos2::new(inner.right(), y1)),
                0.0,
                fill,
            );
        }
        ui.add_space(tokens.space_s);
    }

    fn draw_custom(
        &mut self,
        ui: &mut egui::Ui,
        board: &Board,
        pending: &mut BTreeMap<String, String>,
        tokens: &Tokens,
        unit: LengthUnit,
        read_only: bool,
        validation_error: &mut Option<String>,
    ) {
        let model = Self::build_table_model(board, pending, unit, read_only);
        let table_height = (board.stack.layers.len() as f32 * 24.0 + 72.0).clamp(160.0, 280.0);
        let out = ui
            .allocate_ui_with_layout(
                Vec2::new(ui.available_width(), table_height),
                Layout::top_down(Align::Min),
                |ui| ItemTable::show(ui, tokens, &model, &mut self.table_state, &self.selection),
            )
            .inner;

        if let Some(sel) = out.selection_change {
            self.selection = sel;
        }
        if !read_only && let Some(edit) = out.edited_cell {
            Self::apply_cell_edit(board, &edit, pending, unit, validation_error);
        }
        ui.add_space(tokens.space_s);
    }

    fn sections(
        &self,
        board: &Board,
        pending: &BTreeMap<String, String>,
        unit: LengthUnit,
    ) -> Vec<FormSection> {
        let stack_fields = vec![
            reflected_setting_field(
                board,
                pending,
                unit,
                "board.thickness",
                crate::tr!("board-setup-field-board-thickness", context: "Field label"),
                true,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "stack.copper_finish",
                crate::tr!("board-setup-field-copper-finish", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "stack.via_plating",
                crate::tr!("board-setup-field-via-plating", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "stack.symmetric",
                crate::tr!("board-setup-field-stack-symmetric", context: "Field label"),
                false,
            ),
        ];
        let fab_fields = vec![
            reflected_setting_field(
                board,
                pending,
                unit,
                "fab.plated_edge",
                crate::tr!("board-setup-field-plated-edge", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "fab.castellation",
                crate::tr!("board-setup-field-castellation", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "fab.press_fit",
                crate::tr!("board-setup-field-press-fit", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "fab.edge_connector",
                crate::tr!("board-setup-field-edge-connector", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "fab.edge_bevel_deg",
                crate::tr!("board-setup-field-edge-bevel", context: "Field label"),
                false,
            ),
        ];
        vec![
            FormSection::new(
                crate::tr!("board-setup-sec-stackup", context: "Section heading"),
                stack_fields,
            ),
            FormSection::new(
                crate::tr!("board-setup-sec-board-finish", context: "Section heading"),
                fab_fields,
            ),
        ]
    }

    fn build_commands(
        &self,
        pending: &BTreeMap<String, String>,
        _board: Option<&Board>,
        _unit: LengthUnit,
    ) -> Vec<BatchCommand> {
        let mut cmds = build_setup_set_commands(pending, LAYER_STACK_PATHS);
        let mut per_layer: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for (key, value) in pending {
            let Some(rest) = key.strip_prefix("stack_layer.") else {
                continue;
            };
            if let Some((layer_name, prop)) = rest.rsplit_once('.') {
                per_layer
                    .entry(layer_name)
                    .or_default()
                    .push(format!("{prop}={value}"));
            }
        }
        for (layer_name, props) in per_layer {
            cmds.push(BatchCommand {
                id: "object.set".to_owned(),
                params: Params::new()
                    .text("target", &format!("stack:{layer_name}"))
                    .text("props", &props.join(" ")),
                error_context: Some(format!("stack:{layer_name}")),
            });
        }
        cmds
    }

    fn default_values(&self, _board: &Board) -> Vec<(String, String)> {
        defaults_for_paths(&["stack.copper_finish", "stack.via_plating", "stack.symmetric"])
    }
}

/// Board Setup "Layers" page: board extents, copper layer count, and table of enabled layers
/// with canonical IDs, editable user names, copper layer types, and mechanical functions.
pub struct LayersPage {
    table_state: ItemTableState,
    selection: HashSet<RowId>,
}

impl Default for LayersPage {
    fn default() -> Self {
        Self::new()
    }
}

impl LayersPage {
    pub fn new() -> Self {
        Self {
            table_state: ItemTableState::new(egui::Id::unique("board_setup_layers_table")),
            selection: HashSet::new(),
        }
    }

    pub fn build_table_model(
        board: &Board,
        pending: &BTreeMap<String, String>,
        read_only: bool,
    ) -> TableModel {
        let columns = vec![
            TableColumn {
                id: "layer".to_owned(),
                title: crate::tr!("board-setup-col-layer", context: "Layers table column"),
                unit: None,
                kind: ColumnKind::Text,
                editable: false,
                default_width: 130.0,
            },
            TableColumn {
                id: "user_name".to_owned(),
                title: crate::tr!("board-setup-col-user-name", context: "Layers table column"),
                unit: None,
                kind: ColumnKind::Text,
                editable: !read_only,
                default_width: 180.0,
            },
            TableColumn {
                id: "type".to_owned(),
                title: crate::tr!("board-setup-col-type", context: "Layers table column"),
                unit: None,
                kind: ColumnKind::Text,
                editable: !read_only,
                default_width: 110.0,
            },
            TableColumn {
                id: "function".to_owned(),
                title: crate::tr!("board-setup-col-function", context: "Layers table column"),
                unit: None,
                kind: ColumnKind::Text,
                editable: false,
                default_width: 160.0,
            },
        ];

        let rows = board
            .layers
            .iter()
            .enumerate()
            .map(|(idx, def)| {
                let canonical = def.id.name();
                let user_name = pending
                    .get(&layer_prop_key(&canonical, "user_name"))
                    .cloned()
                    .unwrap_or_else(|| def.user_name.clone().unwrap_or_default());
                let kind = pending
                    .get(&layer_prop_key(&canonical, "type"))
                    .cloned()
                    .unwrap_or_else(|| def.kind.clone());
                let function = def.function.clone().unwrap_or_default();

                TableRow {
                    id: idx as RowId,
                    cells: vec![
                        CellValue::Text(canonical),
                        CellValue::Text(user_name),
                        CellValue::Text(kind),
                        CellValue::Text(function),
                    ],
                    editable_cells: Some(vec![
                        false,
                        !read_only,
                        !read_only && def.id.is_copper(),
                        false,
                    ]),
                }
            })
            .collect();

        TableModel {
            version: board.layers.len() as u64 + pending.len() as u64,
            columns,
            rows,
            empty_message: crate::tr!(
                "board-setup-layers-empty",
                context: "Empty state in Layers table"
            ),
        }
    }

    pub fn apply_cell_edit(
        board: &Board,
        edit: &CellEdit,
        pending: &mut BTreeMap<String, String>,
        validation_error: &mut Option<String>,
    ) {
        let Some(def) = board.layers.get(edit.row_id as usize) else {
            return;
        };
        let canonical = def.id.name();
        let raw = edit.value.display_str().trim();
        match edit.col {
            1 => {
                pending.insert(layer_prop_key(&canonical, "user_name"), raw.to_owned());
                *validation_error = None;
            }
            2 if def.id.is_copper() => {
                let lower = raw.to_ascii_lowercase();
                let cmd_kind = if lower == "power" { "plane" } else { lower.as_str() };
                if matches!(cmd_kind, "signal" | "plane" | "mixed" | "jumper") {
                    pending.insert(layer_prop_key(&canonical, "type"), cmd_kind.to_owned());
                    *validation_error = None;
                } else {
                    *validation_error = Some(crate::tr!(
                        "board-setup-err-layer-type",
                        context: "Validation error for invalid copper layer type"
                    ));
                }
            }
            _ => {}
        }
    }
}

impl BoardSetupPage for LayersPage {
    fn id(&self) -> &'static str {
        "layers"
    }

    fn title(&self) -> String {
        crate::tr!("board-setup-page-layers", context: "Board Setup page title")
    }

    fn keywords(&self) -> &'static [&'static str] {
        &["copper", "technical", "extents", "board size", "user name", "rename"]
    }

    fn required_commands(&self) -> &'static [&'static str] {
        &[
            "setup.set",
            "layer.rename",
            "stack.set_layer_type",
            "stack.set_copper_count",
        ]
    }

    fn draw_custom(
        &mut self,
        ui: &mut egui::Ui,
        board: &Board,
        pending: &mut BTreeMap<String, String>,
        tokens: &Tokens,
        _unit: LengthUnit,
        read_only: bool,
        validation_error: &mut Option<String>,
    ) {
        let model = Self::build_table_model(board, pending, read_only);
        let table_height = (board.layers.len() as f32 * 24.0 + 72.0).clamp(180.0, 300.0);
        let out = ui
            .allocate_ui_with_layout(
                Vec2::new(ui.available_width(), table_height),
                Layout::top_down(Align::Min),
                |ui| ItemTable::show(ui, tokens, &model, &mut self.table_state, &self.selection),
            )
            .inner;

        if let Some(sel) = out.selection_change {
            self.selection = sel;
        }
        if !read_only && let Some(edit) = out.edited_cell {
            Self::apply_cell_edit(board, &edit, pending, validation_error);
        }
        ui.add_space(tokens.space_s);
    }

    fn sections(
        &self,
        board: &Board,
        pending: &BTreeMap<String, String>,
        unit: LengthUnit,
    ) -> Vec<FormSection> {
        let copper_count = pending
            .get("layers.copper_count")
            .and_then(|s| s.trim().parse::<i64>().ok())
            .unwrap_or(board.copper_stack().len() as i64);
        let general = vec![
            reflected_setting_field(
                board,
                pending,
                unit,
                "board.extents",
                crate::tr!("board-setup-field-board-extents", context: "Field label"),
                false,
            ),
            FormField::new(
                "layers.copper_count",
                crate::tr!("board-setup-field-copper-count", context: "Field label"),
                FieldKind::Int,
                FieldValue::Int(copper_count),
            ),
            FormField::new(
                "layers.count",
                crate::tr!("board-setup-field-layer-count", context: "Field label"),
                FieldKind::Int,
                FieldValue::Int(board.layers.len() as i64),
            )
            .read_only(true),
        ];
        vec![FormSection::new(
            crate::tr!("board-setup-sec-board-extents", context: "Section heading"),
            general,
        )]
    }

    fn build_commands(
        &self,
        pending: &BTreeMap<String, String>,
        _board: Option<&Board>,
        _unit: LengthUnit,
    ) -> Vec<BatchCommand> {
        let mut cmds = build_setup_set_commands(pending, &["board.extents"]);
        if let Some(raw_count) = pending.get("layers.copper_count")
            && let Ok(count) = raw_count.trim().parse::<i64>()
        {
            cmds.push(BatchCommand {
                id: "stack.set_copper_count".to_owned(),
                params: Params::new().with("count", Value::Int(count)),
                error_context: Some("layers.copper_count".to_owned()),
            });
        }
        for (key, value) in pending {
            if let Some(layer_name) = key
                .strip_prefix("layer.")
                .and_then(|s| s.strip_suffix(".user_name"))
            {
                cmds.push(BatchCommand {
                    id: "layer.rename".to_owned(),
                    params: Params::new().text("layer", layer_name).text("name", value),
                    error_context: Some(format!("layer:{layer_name}")),
                });
            } else if let Some(layer_name) = key
                .strip_prefix("layer.")
                .and_then(|s| s.strip_suffix(".type"))
            {
                cmds.push(BatchCommand {
                    id: "stack.set_layer_type".to_owned(),
                    params: Params::new().text("layer", layer_name).text("kind", value),
                    error_context: Some(format!("layer:{layer_name}")),
                });
            }
        }
        cmds
    }

    fn default_values(&self, _board: &Board) -> Vec<(String, String)> {
        defaults_for_paths(&["board.extents"])
    }
}
