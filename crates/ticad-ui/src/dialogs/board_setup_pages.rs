//! Remaining Board Setup pages (T2.149, REQ_BRD_060, ARCH_UI_019):
//! - Text & Graphics defaults
//! - Design Rules (custom rule set table + routing/constraint/zone forms)
//! - Net Classes (net class table + per-class forms)
//! - Mask & Paste
//! - Predefined Sizes (editable track width, via size, and diff-pair tables)
//! - Formatting (drawing sheet + dimension defaults)

use std::collections::{BTreeMap, HashSet};

use egui::{Align, Layout, RichText, Vec2};
use ticad_engine::command::Params;
use ticad_engine::handle::BatchCommand;
use ticad_model::numeric::{format_length, parse_length, LengthUnit};
use ticad_model::units::Nm;
use ticad_model::{fmt_mm, Board};
use ticad_rules::model::{Rule, RuleKind, RuleSet};
use ticad_rules::scope::Expr;

use super::board_setup::{
    build_setup_set_commands, defaults_for_paths, reflected_setting_field, BoardSetupPage,
};
use crate::tokens::Tokens;
use crate::widgets::{
    eval_length_expr, format_length_readout, CellEdit, CellValue, ColumnKind, FieldKind,
    FieldValue, FormField, FormSection, ItemTable, ItemTableState, RowId, TableColumn, TableModel,
    TableRow,
};

fn table_version(rows: &[TableRow], pending: &BTreeMap<String, String>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    rows.len().hash(&mut hasher);
    for row in rows {
        row.id.hash(&mut hasher);
        for cell in &row.cells {
            cell.display_str().hash(&mut hasher);
        }
    }
    pending.hash(&mut hasher);
    hasher.finish()
}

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

fn format_scope_expr(e: &Expr) -> String {
    match e {
        Expr::Str(s) => {
            if s.contains('\'') {
                format!("\"{s}\"")
            } else {
                format!("'{s}'")
            }
        }
        Expr::Num(v) => {
            if v.fract() == 0.0 && v.abs() < 9.0e15 {
                format!("{}mm", fmt_mm(*v as Nm))
            } else {
                format!("{v}")
            }
        }
        Expr::Bool(b) => b.to_string(),
        Expr::Prop(t, n) => {
            let prefix = match t {
                'A' => "A.",
                'B' => "B.",
                'X' => "AB.",
                _ => "",
            };
            format!("{prefix}{n}")
        }
        Expr::Call(t, n, args) => {
            let prefix = match t {
                'A' => "A.",
                'B' => "B.",
                'X' => "AB.",
                _ => "",
            };
            let rendered: Vec<String> = args.iter().map(format_scope_expr).collect();
            format!("{prefix}{n}({})", rendered.join(", "))
        }
        Expr::Not(x) => format!("!{}", format_scope_expr(x)),
        Expr::Bin(a, op, b) => format!(
            "({} {op} {})",
            format_scope_expr(a),
            format_scope_expr(b)
        ),
    }
}

fn format_rule_value(kind: &RuleKind, n: Nm, unit: LengthUnit) -> String {
    if let Some(s) = ticad_rules::si_limits::format_value(kind, n) {
        return s;
    }
    if *kind == RuleKind::Delay {
        return format!("{n} ps");
    }
    if *kind == RuleKind::SolderPasteRelMargin {
        return format!("{}%", n as f64 / 10_000.0);
    }
    if matches!(*kind, RuleKind::ThermalSpokeCount | RuleKind::ViaCount)
        || matches!(kind, RuleKind::Other(k) if k == "microvia_stack_height")
    {
        return format!("{n}");
    }
    if *kind == RuleKind::ThermalSpokeAngle
        || matches!(
            kind,
            RuleKind::Other(k)
                if matches!(k.as_str(), "track_angle" | "smd_entry_angle" | "bend_track_angle")
        )
    {
        return format!("{} deg", n as f64 / 1000.0);
    }
    format_length_readout(n, unit)
}

#[cfg(test)]
fn format_rule_values(rule: &Rule, unit: LengthUnit) -> String {
    format_rule_values_for_board(None, rule, unit)
}

fn format_rule_values_for_board(board: Option<&Board>, rule: &Rule, unit: LengthUnit) -> String {
    if !rule.choices.is_empty() {
        return rule.choices.join(", ");
    }
    if rule.values.0.is_empty() {
        return "-".to_owned();
    }
    let fmt_val = |n: Nm| -> String { format_rule_value(&rule.kind, n, unit) };
    let mut parts = Vec::new();
    for (sel, v) in &rule.values.0 {
        let mut items = Vec::new();
        if let Some(m) = v.min {
            items.push(format!("min {}", fmt_val(m)));
        }
        if let Some(o) = v.opt {
            items.push(format!("opt {}", fmt_val(o)));
        }
        if let Some(m) = v.max {
            items.push(format!("max {}", fmt_val(m)));
        }
        let val_str = if items.is_empty() {
            "-".to_owned()
        } else {
            items.join(", ")
        };
        let sel_prefix = match sel {
            ticad_rules::model::LayerSel::Any => String::new(),
            ticad_rules::model::LayerSel::Outer => "outer: ".to_owned(),
            ticad_rules::model::LayerSel::Inner => "inner: ".to_owned(),
            ticad_rules::model::LayerSel::One(id) => {
                let name = board.map_or_else(
                    || crate::panels::layers::layer_display_name_for_id(*id),
                    |b| crate::panels::layers::layer_display_name(b, *id),
                );
                format!("{name}: ")
            }
        };
        parts.push(format!("{sel_prefix}{val_str}"));
    }
    parts.join("; ")
}

// ---------------------------------------------------------------------------
// Text & Graphics Defaults
// ---------------------------------------------------------------------------

const TEXT_GRAPHICS_PATHS: &[&str] = &[
    "defaults.copper.line_width",
    "defaults.copper.text_size",
    "defaults.copper.text_thickness",
    "defaults.copper.italic",
    "defaults.copper.keep_upright",
    "defaults.silk.line_width",
    "defaults.silk.text_size",
    "defaults.silk.text_thickness",
    "defaults.silk.italic",
    "defaults.silk.keep_upright",
    "defaults.fab.line_width",
    "defaults.fab.text_size",
    "defaults.fab.text_thickness",
    "defaults.other.line_width",
    "defaults.courtyard.line_width",
    "defaults.board_outline.line_width",
];

/// Board Setup "Text & Graphics" page: per-layer-class text and graphic defaults.
pub struct TextGraphicsPage;

impl Default for TextGraphicsPage {
    fn default() -> Self {
        Self::new()
    }
}

impl TextGraphicsPage {
    pub fn new() -> Self {
        Self
    }
}

impl BoardSetupPage for TextGraphicsPage {
    fn id(&self) -> &'static str {
        "text_graphics"
    }

    fn title(&self) -> String {
        crate::tr!("board-setup-page-text-graphics", context: "Board Setup page title")
    }

    fn keywords(&self) -> &'static [&'static str] {
        &["text", "graphics", "silk", "copper", "courtyard", "line width"]
    }

    fn required_commands(&self) -> &'static [&'static str] {
        &["setup.set"]
    }

    fn sections(
        &self,
        board: &Board,
        pending: &BTreeMap<String, String>,
        unit: LengthUnit,
    ) -> Vec<FormSection> {
        let copper = vec![
            reflected_setting_field(
                board,
                pending,
                unit,
                "defaults.copper.line_width",
                crate::tr!("board-setup-field-line-width", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "defaults.copper.text_size",
                crate::tr!("board-setup-field-text-size", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "defaults.copper.text_thickness",
                crate::tr!("board-setup-field-text-thickness", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "defaults.copper.italic",
                crate::tr!("board-setup-field-italic", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "defaults.copper.keep_upright",
                crate::tr!("board-setup-field-keep-upright", context: "Field label"),
                false,
            ),
        ];
        let silk = vec![
            reflected_setting_field(
                board,
                pending,
                unit,
                "defaults.silk.line_width",
                crate::tr!("board-setup-field-line-width", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "defaults.silk.text_size",
                crate::tr!("board-setup-field-text-size", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "defaults.silk.text_thickness",
                crate::tr!("board-setup-field-text-thickness", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "defaults.silk.italic",
                crate::tr!("board-setup-field-italic", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "defaults.silk.keep_upright",
                crate::tr!("board-setup-field-keep-upright", context: "Field label"),
                false,
            ),
        ];
        let other = vec![
            reflected_setting_field(
                board,
                pending,
                unit,
                "defaults.fab.line_width",
                crate::tr!("board-setup-field-fab-line-width", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "defaults.courtyard.line_width",
                crate::tr!("board-setup-field-courtyard-width", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "defaults.board_outline.line_width",
                crate::tr!("board-setup-field-outline-width", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "defaults.other.line_width",
                crate::tr!("board-setup-field-other-line-width", context: "Field label"),
                false,
            ),
        ];
        vec![
            FormSection::new(
                crate::tr!("board-setup-sec-copper-defaults", context: "Section heading"),
                copper,
            ),
            FormSection::new(
                crate::tr!("board-setup-sec-silk-defaults", context: "Section heading"),
                silk,
            ),
            FormSection::new(
                crate::tr!("board-setup-sec-other-defaults", context: "Section heading"),
                other,
            )
            .with_default_open(false),
        ]
    }

    fn build_commands(
        &self,
        pending: &BTreeMap<String, String>,
        _board: Option<&Board>,
        _unit: LengthUnit,
    ) -> Vec<BatchCommand> {
        build_setup_set_commands(pending, TEXT_GRAPHICS_PATHS)
    }

    fn default_values(&self, _board: &Board) -> Vec<(String, String)> {
        defaults_for_paths(TEXT_GRAPHICS_PATHS)
    }
}

// ---------------------------------------------------------------------------
// Design Rules
// ---------------------------------------------------------------------------

const DESIGN_RULES_PATHS: &[&str] = &[
    "rules.clearance",
    "rules.track_width",
    "rules.via_size",
    "rules.via_drill",
    "rules.min_track_width",
    "rules.min_clearance",
    "rules.min_via_diameter",
    "rules.min_through_hole",
    "rules.min_hole_clearance",
    "rules.min_copper_edge_clearance",
    "rules.min_hole_to_hole",
    "rules.min_annular_ring",
    "rules.min_resolved_spokes",
    "rules.min_silk_clearance",
    "defaults.zone.clearance",
    "defaults.zone.min_width",
    "defaults.zone.pad_connection",
    "defaults.zone.thermal_gap",
    "defaults.zone.thermal_bridge_width",
    "zones.auto_refill",
    "teardrops.auto_update",
];

fn custom_rule_enabled_key(name: &str) -> String {
    format!("custom_rule.{name}.enabled")
}

/// Board Setup "Design Rules" page: table of the custom rule set with scope and values,
/// plus routing defaults, minimum constraints, and zone defaults.
pub struct DesignRulesPage {
    table_state: ItemTableState,
    selection: HashSet<RowId>,
}

impl Default for DesignRulesPage {
    fn default() -> Self {
        Self::new()
    }
}

impl DesignRulesPage {
    pub fn new() -> Self {
        Self {
            table_state: ItemTableState::new(egui::Id::unique("board_setup_design_rules_table")),
            selection: HashSet::new(),
        }
    }

    pub fn build_table_model(
        board: &Board,
        pending: &BTreeMap<String, String>,
        unit: LengthUnit,
        read_only: bool,
    ) -> TableModel {
        let rules = RuleSet::parse(&board.custom_rules);
        let columns = vec![
            TableColumn {
                id: "enabled".to_owned(),
                title: crate::tr!("board-setup-col-enabled", context: "Design rules table column"),
                unit: None,
                kind: ColumnKind::Check,
                editable: !read_only,
                default_width: 64.0,
            },
            TableColumn {
                id: "rule".to_owned(),
                title: crate::tr!("board-setup-col-rule", context: "Design rules table column"),
                unit: None,
                kind: ColumnKind::Text,
                editable: false,
                default_width: 140.0,
            },
            TableColumn {
                id: "kind".to_owned(),
                title: crate::tr!("board-setup-col-kind", context: "Design rules table column"),
                unit: None,
                kind: ColumnKind::Text,
                editable: false,
                default_width: 110.0,
            },
            TableColumn {
                id: "scope".to_owned(),
                title: crate::tr!("board-setup-col-scope", context: "Design rules table column"),
                unit: None,
                kind: ColumnKind::Text,
                editable: false,
                default_width: 190.0,
            },
            TableColumn {
                id: "values".to_owned(),
                title: crate::tr!("board-setup-col-values", context: "Design rules table column"),
                unit: None,
                kind: ColumnKind::Text,
                editable: false,
                default_width: 150.0,
            },
        ];

        let rows: Vec<TableRow> = rules
            .iter()
            .enumerate()
            .map(|(idx, rule)| {
                let enabled = pending
                    .get(&custom_rule_enabled_key(&rule.name))
                    .map(|v| v == "on")
                    .unwrap_or(rule.enabled);
                let scope = rule
                    .condition
                    .as_ref()
                    .map(format_scope_expr)
                    .unwrap_or_else(|| crate::tr!("board-setup-scope-all", context: "Default rule scope"));
                let values = format_rule_values_for_board(Some(board), rule, unit);
                TableRow {
                    id: idx as RowId,
                    cells: vec![
                        CellValue::Bool(enabled),
                        CellValue::Text(rule.name.clone()),
                        CellValue::Text(rule.kind.as_str().to_owned()),
                        CellValue::Text(scope),
                        CellValue::Text(values),
                    ],
                    editable_cells: Some(vec![!read_only, false, false, false, false]),
                }
            })
            .collect();

        let version = table_version(&rows, pending);
        TableModel {
            version,
            columns,
            rows,
            empty_message: crate::tr!(
                "board-setup-rules-empty",
                context: "Empty state in Design Rules table"
            ),
        }
    }

    pub fn apply_cell_edit(
        board: &Board,
        edit: &CellEdit,
        pending: &mut BTreeMap<String, String>,
    ) {
        if edit.col != 0 {
            return;
        }
        let rules = RuleSet::parse(&board.custom_rules);
        let Some(rule) = rules.get(edit.row_id as usize) else {
            return;
        };
        if let CellValue::Bool(on) = edit.value {
            let key = custom_rule_enabled_key(&rule.name);
            if on == rule.enabled {
                pending.remove(&key);
            } else {
                pending.insert(key, if on { "on" } else { "off" }.to_owned());
            }
        }
    }
}

impl BoardSetupPage for DesignRulesPage {
    fn id(&self) -> &'static str {
        "design_rules"
    }

    fn title(&self) -> String {
        crate::tr!("board-setup-page-design-rules", context: "Board Setup page title")
    }

    fn keywords(&self) -> &'static [&'static str] {
        &["constraints", "clearance", "track", "via", "annular", "zones", "drc", "scope"]
    }

    fn required_commands(&self) -> &'static [&'static str] {
        &["setup.set", "rule.enable"]
    }

    fn draw_custom(
        &mut self,
        ui: &mut egui::Ui,
        board: &Board,
        pending: &mut BTreeMap<String, String>,
        tokens: &Tokens,
        unit: LengthUnit,
        read_only: bool,
        _validation_error: &mut Option<String>,
    ) {
        ui.label(
            RichText::new(crate::tr!(
                "board-setup-sec-custom-rules",
                context: "Heading for Design Rules table"
            ))
            .font(tokens.text_heading.clone())
            .color(tokens.fg_text),
        );
        ui.add_space(tokens.space_s);

        let model = Self::build_table_model(board, pending, unit, read_only);
        let table_height = (model.rows.len() as f32 * 24.0 + 72.0).clamp(110.0, 220.0);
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
            Self::apply_cell_edit(board, &edit, pending);
        }
        ui.add_space(tokens.space_s);
    }

    fn focus_rule(&mut self, rule: &str, board: &Board) {
        let rules = RuleSet::parse(&board.custom_rules);
        let idx = rules
            .iter()
            .position(|r| r.name == rule)
            .or_else(|| rules.iter().position(|r| r.name.eq_ignore_ascii_case(rule)));
        if let Some(i) = idx {
            let row_id = i as RowId;
            self.selection = HashSet::from([row_id]);
            self.table_state.scroll_to_row(row_id);
        }
    }

    fn sections(
        &self,
        board: &Board,
        pending: &BTreeMap<String, String>,
        unit: LengthUnit,
    ) -> Vec<FormSection> {
        let routing = vec![
            reflected_setting_field(
                board,
                pending,
                unit,
                "rules.clearance",
                crate::tr!("board-setup-field-clearance", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "rules.track_width",
                crate::tr!("board-setup-field-track-width", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "rules.via_size",
                crate::tr!("board-setup-field-via-size", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "rules.via_drill",
                crate::tr!("board-setup-field-via-drill", context: "Field label"),
                false,
            ),
        ];
        let constraints = vec![
            reflected_setting_field(
                board,
                pending,
                unit,
                "rules.min_track_width",
                crate::tr!("board-setup-field-min-track-width", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "rules.min_clearance",
                crate::tr!("board-setup-field-min-clearance", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "rules.min_via_diameter",
                crate::tr!("board-setup-field-min-via-diam", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "rules.min_through_hole",
                crate::tr!("board-setup-field-min-through-hole", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "rules.min_hole_clearance",
                crate::tr!("board-setup-field-min-hole-clear", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "rules.min_copper_edge_clearance",
                crate::tr!("board-setup-field-min-edge-clear", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "rules.min_hole_to_hole",
                crate::tr!("board-setup-field-min-hole-hole", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "rules.min_annular_ring",
                crate::tr!("board-setup-field-min-annular", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "rules.min_silk_clearance",
                crate::tr!("board-setup-field-min-silk-clear", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "rules.min_resolved_spokes",
                crate::tr!("board-setup-field-min-spokes", context: "Field label"),
                false,
            ),
        ];
        let zones = vec![
            reflected_setting_field(
                board,
                pending,
                unit,
                "defaults.zone.clearance",
                crate::tr!("board-setup-field-zone-clearance", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "defaults.zone.min_width",
                crate::tr!("board-setup-field-zone-min-width", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "defaults.zone.pad_connection",
                crate::tr!("board-setup-field-zone-pad-conn", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "defaults.zone.thermal_gap",
                crate::tr!("board-setup-field-zone-thermal-gap", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "defaults.zone.thermal_bridge_width",
                crate::tr!("board-setup-field-zone-bridge", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "zones.auto_refill",
                crate::tr!("board-setup-field-zones-auto-refill", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "teardrops.auto_update",
                crate::tr!("board-setup-field-teardrops-auto-update", context: "Field label"),
                false,
            ),
        ];
        vec![
            FormSection::new(
                crate::tr!("board-setup-sec-routing-defaults", context: "Section heading"),
                routing,
            ),
            FormSection::new(
                crate::tr!("board-setup-sec-constraints", context: "Section heading"),
                constraints,
            ),
            FormSection::new(
                crate::tr!("board-setup-sec-zone-defaults", context: "Section heading"),
                zones,
            )
            .with_default_open(false),
        ]
    }

    fn build_commands(
        &self,
        pending: &BTreeMap<String, String>,
        _board: Option<&Board>,
        _unit: LengthUnit,
    ) -> Vec<BatchCommand> {
        let mut cmds = build_setup_set_commands(pending, DESIGN_RULES_PATHS);
        for (key, value) in pending {
            let Some(rest) = key.strip_prefix("custom_rule.") else {
                continue;
            };
            let Some(name) = rest.strip_suffix(".enabled") else {
                continue;
            };
            cmds.push(BatchCommand {
                id: "rule.enable".to_owned(),
                params: Params::new().text("name", name).text("state", value),
                error_context: Some(format!("rule {name}")),
            });
        }
        cmds
    }

    fn default_values(&self, _board: &Board) -> Vec<(String, String)> {
        defaults_for_paths(DESIGN_RULES_PATHS)
    }
}

// ---------------------------------------------------------------------------
// Net Classes
// ---------------------------------------------------------------------------

fn netclass_key(name: &str, prop: &str) -> String {
    format!("netclass.{name}.{prop}")
}

fn effective_netclasses(board: &Board) -> Vec<ticad_model::NetClass> {
    let mut classes = board.rules.netclasses().to_vec();
    if !classes.iter().any(|c| c.name == "Default") {
        classes.insert(
            0,
            ticad_model::NetClass {
                name: "Default".to_owned(),
                clearance: Some(board.rules.clearance),
                track_width: Some(board.rules.track_width),
                via_diameter: Some(board.rules.via_size),
                via_drill: Some(board.rules.via_drill),
                diff_pair_gap: None,
                microvia_diameter: None,
                microvia_drill: None,
                diff_pair_width: None,
                diff_pair_via_gap: None,
                priority: Some(i64::from(i32::MAX)),
                patterns: Vec::new(),
            },
        );
    }
    classes
}

/// Board Setup "Net Classes" page: summary table and per-class parameter forms.
pub struct NetClassesPage {
    table_state: ItemTableState,
    selection: HashSet<RowId>,
}

impl Default for NetClassesPage {
    fn default() -> Self {
        Self::new()
    }
}

impl NetClassesPage {
    pub fn new() -> Self {
        Self {
            table_state: ItemTableState::new(egui::Id::unique("board_setup_net_classes_table")),
            selection: HashSet::new(),
        }
    }

    pub fn build_table_model(
        board: &Board,
        pending: &BTreeMap<String, String>,
        unit: LengthUnit,
        read_only: bool,
    ) -> TableModel {
        let u = Some(unit_label(unit).to_owned());
        let columns = vec![
            TableColumn {
                id: "name".to_owned(),
                title: crate::tr!("board-setup-col-netclass", context: "Net classes table column"),
                unit: None,
                kind: ColumnKind::Text,
                editable: false,
                default_width: 110.0,
            },
            TableColumn {
                id: "clearance".to_owned(),
                title: crate::tr!("board-setup-field-clearance", context: "Net classes table column"),
                unit: u.clone(),
                kind: ColumnKind::Number,
                editable: !read_only,
                default_width: 95.0,
            },
            TableColumn {
                id: "track_width".to_owned(),
                title: crate::tr!("board-setup-field-track-width", context: "Net classes table column"),
                unit: u.clone(),
                kind: ColumnKind::Number,
                editable: !read_only,
                default_width: 95.0,
            },
            TableColumn {
                id: "via_diameter".to_owned(),
                title: crate::tr!("board-setup-field-via-size", context: "Net classes table column"),
                unit: u.clone(),
                kind: ColumnKind::Number,
                editable: !read_only,
                default_width: 95.0,
            },
            TableColumn {
                id: "via_drill".to_owned(),
                title: crate::tr!("board-setup-field-via-drill", context: "Net classes table column"),
                unit: u,
                kind: ColumnKind::Number,
                editable: !read_only,
                default_width: 95.0,
            },
            TableColumn {
                id: "patterns".to_owned(),
                title: crate::tr!("board-setup-col-patterns", context: "Net classes table column"),
                unit: None,
                kind: ColumnKind::Text,
                editable: false,
                default_width: 140.0,
            },
        ];

        let opt_cell = |name: &str, prop: &str, cur: Option<Nm>| -> CellValue {
            let effective = pending
                .get(&netclass_key(name, prop))
                .and_then(|s| parse_length(s, unit).ok())
                .or(cur);
            match effective {
                Some(nm) => CellValue::Number {
                    value: nm_to_unit_f64(nm, unit),
                    display: format_length_readout(nm, unit),
                },
                None => CellValue::Text("-".to_owned()),
            }
        };

        let classes = effective_netclasses(board);
        let rows: Vec<TableRow> = classes
            .iter()
            .enumerate()
            .map(|(idx, nc)| TableRow {
                id: idx as RowId,
                cells: vec![
                    CellValue::Text(nc.name.clone()),
                    opt_cell(&nc.name, "clearance", nc.clearance),
                    opt_cell(&nc.name, "track_width", nc.track_width),
                    opt_cell(&nc.name, "via_diameter", nc.via_diameter),
                    opt_cell(&nc.name, "via_drill", nc.via_drill),
                    CellValue::Text(if nc.patterns.is_empty() {
                        "-".to_owned()
                    } else {
                        nc.patterns.join(", ")
                    }),
                ],
                editable_cells: Some(vec![
                    false,
                    !read_only,
                    !read_only,
                    !read_only,
                    !read_only,
                    false,
                ]),
            })
            .collect();

        let version = table_version(&rows, pending);
        TableModel {
            version,
            columns,
            rows,
            empty_message: crate::tr!(
                "board-setup-netclasses-empty",
                context: "Empty state in Net Classes table"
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
        let classes = effective_netclasses(board);
        let Some(nc) = classes.get(edit.row_id as usize) else {
            return;
        };
        let (prop, current) = match edit.col {
            1 => ("clearance", nc.clearance.unwrap_or(board.rules.clearance)),
            2 => ("track_width", nc.track_width.unwrap_or(board.rules.track_width)),
            3 => ("via_diameter", nc.via_diameter.unwrap_or(board.rules.via_size)),
            4 => ("via_drill", nc.via_drill.unwrap_or(board.rules.via_drill)),
            _ => return,
        };
        let raw = edit.value.display_str().trim();
        match eval_length_expr(raw, current, unit) {
            Ok(nm) if nm > 0 => {
                pending.insert(netclass_key(&nc.name, prop), format_length_cmd(nm, unit));
                *validation_error = None;
            }
            Ok(_) => {
                *validation_error = Some(crate::tr!(
                    "board-setup-err-positive-number",
                    context: "Validation error when a positive length is required"
                ));
            }
            Err(err) => {
                *validation_error = Some(err);
            }
        }
    }
}

impl BoardSetupPage for NetClassesPage {
    fn id(&self) -> &'static str {
        "net_classes"
    }

    fn title(&self) -> String {
        crate::tr!("board-setup-page-net-classes", context: "Board Setup page title")
    }

    fn keywords(&self) -> &'static [&'static str] {
        &["netclass", "clearance", "width", "via", "differential"]
    }

    fn required_commands(&self) -> &'static [&'static str] {
        &["netclass.set"]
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
        let table_height = (model.rows.len() as f32 * 24.0 + 72.0).clamp(120.0, 220.0);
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
        let mut sections = Vec::new();
        for nc in effective_netclasses(board) {
            let opt_len = |prop: &str, cur: Option<Nm>| {
                pending
                    .get(&netclass_key(&nc.name, prop))
                    .and_then(|s| parse_length(s, unit).ok())
                    .map(Some)
                    .unwrap_or(cur)
            };

            let kind = FieldKind::Length {
                unit,
                optional: true,
            };
            let fields = vec![
                FormField::new(
                    netclass_key(&nc.name, "clearance"),
                    crate::tr!("board-setup-field-clearance", context: "Field label"),
                    kind.clone(),
                    FieldValue::OptLength(opt_len("clearance", nc.clearance)),
                ),
                FormField::new(
                    netclass_key(&nc.name, "track_width"),
                    crate::tr!("board-setup-field-track-width", context: "Field label"),
                    kind.clone(),
                    FieldValue::OptLength(opt_len("track_width", nc.track_width)),
                ),
                FormField::new(
                    netclass_key(&nc.name, "via_diameter"),
                    crate::tr!("board-setup-field-via-size", context: "Field label"),
                    kind.clone(),
                    FieldValue::OptLength(opt_len("via_diameter", nc.via_diameter)),
                ),
                FormField::new(
                    netclass_key(&nc.name, "via_drill"),
                    crate::tr!("board-setup-field-via-drill", context: "Field label"),
                    kind.clone(),
                    FieldValue::OptLength(opt_len("via_drill", nc.via_drill)),
                ),
                FormField::new(
                    netclass_key(&nc.name, "diff_pair_width"),
                    crate::tr!("board-setup-field-dp-width", context: "Field label"),
                    kind.clone(),
                    FieldValue::OptLength(opt_len("diff_pair_width", nc.diff_pair_width)),
                ),
                FormField::new(
                    netclass_key(&nc.name, "diff_pair_gap"),
                    crate::tr!("board-setup-field-dp-gap", context: "Field label"),
                    kind.clone(),
                    FieldValue::OptLength(opt_len("diff_pair_gap", nc.diff_pair_gap)),
                ),
                FormField::new(
                    netclass_key(&nc.name, "diff_pair_via_gap"),
                    crate::tr!("board-setup-field-dp-via-gap", context: "Field label"),
                    kind,
                    FieldValue::OptLength(opt_len("diff_pair_via_gap", nc.diff_pair_via_gap)),
                ),
            ];
            sections.push(FormSection::new(nc.name.clone(), fields));
        }
        sections
    }

    fn build_commands(
        &self,
        pending: &BTreeMap<String, String>,
        board: Option<&Board>,
        unit: LengthUnit,
    ) -> Vec<BatchCommand> {
        #[derive(Default)]
        struct ClassEdits<'a> {
            clearance: Option<&'a str>,
            track_width: Option<&'a str>,
            via_diameter: Option<&'a str>,
            via_drill: Option<&'a str>,
            diff_pair_width: Option<&'a str>,
            diff_pair_gap: Option<&'a str>,
            diff_pair_via_gap: Option<&'a str>,
        }

        fn convert_len_mm(val: &str, unit: LengthUnit) -> Option<String> {
            let trimmed = val.trim();
            if trimmed == "-" || trimmed.is_empty() {
                return None;
            }
            Some(match parse_length(trimmed, unit) {
                Ok(nm) => fmt_mm(nm),
                Err(_) => trimmed.to_owned(),
            })
        }

        let mut per_class: BTreeMap<&str, ClassEdits<'_>> = BTreeMap::new();
        for (key, val) in pending {
            let Some(rest) = key.strip_prefix("netclass.") else {
                continue;
            };
            let Some((class_name, prop)) = rest.rsplit_once('.') else {
                continue;
            };
            let entry = per_class.entry(class_name).or_default();
            match prop {
                "clearance" => entry.clearance = Some(val.as_str()),
                "track_width" => entry.track_width = Some(val.as_str()),
                "via_diameter" => entry.via_diameter = Some(val.as_str()),
                "via_drill" => entry.via_drill = Some(val.as_str()),
                "diff_pair_width" => entry.diff_pair_width = Some(val.as_str()),
                "diff_pair_gap" => entry.diff_pair_gap = Some(val.as_str()),
                "diff_pair_via_gap" => entry.diff_pair_via_gap = Some(val.as_str()),
                _ => {}
            }
        }

        let default_nc =
            board.and_then(|b| b.rules.netclasses().iter().find(|c| c.name == "Default"));
        let mut commands = Vec::new();
        for (name, edits) in per_class {
            let mut args = Vec::new();
            if let Some(mm) = edits.clearance.and_then(|v| convert_len_mm(v, unit)) {
                args.push(format!("clearance={mm}"));
            }
            if let Some(mm) = edits.track_width.and_then(|v| convert_len_mm(v, unit)) {
                args.push(format!("width={mm}"));
            }
            if let Some(mm) = edits.diff_pair_width.and_then(|v| convert_len_mm(v, unit)) {
                args.push(format!("diffwidth={mm}"));
            }
            if let Some(mm) = edits.diff_pair_gap.and_then(|v| convert_len_mm(v, unit)) {
                args.push(format!("diffgap={mm}"));
            }
            if let Some(mm) = edits.diff_pair_via_gap.and_then(|v| convert_len_mm(v, unit)) {
                args.push(format!("viagap={mm}"));
            }

            let dia_mm = edits.via_diameter.and_then(|v| convert_len_mm(v, unit));
            let drill_mm = edits.via_drill.and_then(|v| convert_len_mm(v, unit));
            if dia_mm.is_some() || drill_mm.is_some() {
                let nc = board.and_then(|b| b.rules.netclasses().iter().find(|c| c.name == name));
                let cur_dia = nc
                    .and_then(|c| c.via_diameter)
                    .or_else(|| default_nc.and_then(|c| c.via_diameter))
                    .or_else(|| board.map(|b| b.rules.via_size));
                let cur_drill = nc
                    .and_then(|c| c.via_drill)
                    .or_else(|| default_nc.and_then(|c| c.via_drill))
                    .or_else(|| board.map(|b| b.rules.via_drill));
                if let (Some(d), Some(h)) = (
                    dia_mm.or_else(|| cur_dia.map(fmt_mm)),
                    drill_mm.or_else(|| cur_drill.map(fmt_mm)),
                ) {
                    args.push(format!("via={d}/{h}"));
                }
            }

            if !args.is_empty() {
                commands.push(BatchCommand {
                    id: "netclass.set".to_owned(),
                    params: Params::new()
                        .text("name", name)
                        .text("settings", &args.join(" ")),
                    error_context: Some(format!("netclass {name}")),
                });
            }
        }
        commands
    }
}

// ---------------------------------------------------------------------------
// Mask & Paste
// ---------------------------------------------------------------------------

const MASK_PASTE_PATHS: &[&str] = &[
    "rules.pad_to_mask",
    "rules.min_mask_web",
    "rules.mask_to_copper_clearance",
    "rules.pad_to_paste",
    "rules.pad_to_paste_ratio",
    "rules.tent_vias_front",
    "rules.tent_vias_back",
];

/// Board Setup "Mask & Paste" page: solder mask expansion/tenting and solder paste clearance.
pub struct MaskPastePage;

impl Default for MaskPastePage {
    fn default() -> Self {
        Self::new()
    }
}

impl MaskPastePage {
    pub fn new() -> Self {
        Self
    }
}

impl BoardSetupPage for MaskPastePage {
    fn id(&self) -> &'static str {
        "mask_paste"
    }

    fn title(&self) -> String {
        crate::tr!("board-setup-page-mask-paste", context: "Board Setup page title")
    }

    fn keywords(&self) -> &'static [&'static str] {
        &["solder mask", "solder paste", "tenting", "web"]
    }

    fn required_commands(&self) -> &'static [&'static str] {
        &["setup.set"]
    }

    fn sections(
        &self,
        board: &Board,
        pending: &BTreeMap<String, String>,
        unit: LengthUnit,
    ) -> Vec<FormSection> {
        let mask = vec![
            reflected_setting_field(
                board,
                pending,
                unit,
                "rules.pad_to_mask",
                crate::tr!("board-setup-field-pad-to-mask", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "rules.min_mask_web",
                crate::tr!("board-setup-field-min-mask-web", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "rules.mask_to_copper_clearance",
                crate::tr!("board-setup-field-mask-copper", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "rules.tent_vias_front",
                crate::tr!("board-setup-field-tent-front", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "rules.tent_vias_back",
                crate::tr!("board-setup-field-tent-back", context: "Field label"),
                false,
            ),
        ];
        let paste = vec![
            reflected_setting_field(
                board,
                pending,
                unit,
                "rules.pad_to_paste",
                crate::tr!("board-setup-field-pad-to-paste", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "rules.pad_to_paste_ratio",
                crate::tr!("board-setup-field-paste-ratio", context: "Field label"),
                false,
            ),
        ];
        vec![
            FormSection::new(
                crate::tr!("board-setup-sec-solder-mask", context: "Section heading"),
                mask,
            ),
            FormSection::new(
                crate::tr!("board-setup-sec-solder-paste", context: "Section heading"),
                paste,
            ),
        ]
    }

    fn build_commands(
        &self,
        pending: &BTreeMap<String, String>,
        _board: Option<&Board>,
        _unit: LengthUnit,
    ) -> Vec<BatchCommand> {
        build_setup_set_commands(pending, MASK_PASTE_PATHS)
    }

    fn default_values(&self, _board: &Board) -> Vec<(String, String)> {
        defaults_for_paths(MASK_PASTE_PATHS)
    }
}

// ---------------------------------------------------------------------------
// Predefined Sizes
// ---------------------------------------------------------------------------

fn track_size_key(idx: usize) -> String {
    format!("sizes.track.{idx}")
}

fn via_size_key(idx: usize, prop: &str) -> String {
    format!("sizes.via.{idx}.{prop}")
}

fn diffpair_size_key(idx: usize, prop: &str) -> String {
    format!("sizes.diffpair.{idx}.{prop}")
}

/// Board Setup "Predefined Sizes" page: editable tables for track widths, via sizes,
/// and differential-pair dimensions committed via `setup.sizes`.
pub struct PredefinedSizesPage {
    track_table: ItemTableState,
    track_sel: HashSet<RowId>,
    via_table: ItemTableState,
    via_sel: HashSet<RowId>,
    diffpair_table: ItemTableState,
    diffpair_sel: HashSet<RowId>,
}

impl Default for PredefinedSizesPage {
    fn default() -> Self {
        Self::new()
    }
}

impl PredefinedSizesPage {
    pub fn new() -> Self {
        Self {
            track_table: ItemTableState::new(egui::Id::unique("board_setup_sizes_track_table")),
            track_sel: HashSet::new(),
            via_table: ItemTableState::new(egui::Id::unique("board_setup_sizes_via_table")),
            via_sel: HashSet::new(),
            diffpair_table: ItemTableState::new(egui::Id::unique("board_setup_sizes_dp_table")),
            diffpair_sel: HashSet::new(),
        }
    }

    pub fn build_track_table_model(
        board: &Board,
        pending: &BTreeMap<String, String>,
        unit: LengthUnit,
        read_only: bool,
    ) -> TableModel {
        let columns = vec![TableColumn {
            id: "width".to_owned(),
            title: crate::tr!("board-setup-field-track-width", context: "Track widths table column"),
            unit: Some(unit_label(unit).to_owned()),
            kind: ColumnKind::Number,
            editable: !read_only,
            default_width: 180.0,
        }];
        let rows: Vec<TableRow> = board
            .sizes
            .track_widths
            .iter()
            .enumerate()
            .map(|(idx, &w)| {
                let effective = pending
                    .get(&track_size_key(idx))
                    .and_then(|s| parse_length(s, unit).ok())
                    .unwrap_or(w);
                TableRow {
                    id: idx as RowId,
                    cells: vec![CellValue::Number {
                        value: nm_to_unit_f64(effective, unit),
                        display: format_length_readout(effective, unit),
                    }],
                    editable_cells: Some(vec![!read_only]),
                }
            })
            .collect();
        let version = table_version(&rows, pending);
        TableModel {
            version,
            columns,
            rows,
            empty_message: crate::tr!(
                "board-setup-sizes-tracks-empty",
                context: "Empty state in track widths table"
            ),
        }
    }

    pub fn build_via_table_model(
        board: &Board,
        pending: &BTreeMap<String, String>,
        unit: LengthUnit,
        read_only: bool,
    ) -> TableModel {
        let u = Some(unit_label(unit).to_owned());
        let columns = vec![
            TableColumn {
                id: "diameter".to_owned(),
                title: crate::tr!("board-setup-field-via-size", context: "Via sizes table column"),
                unit: u.clone(),
                kind: ColumnKind::Number,
                editable: !read_only,
                default_width: 150.0,
            },
            TableColumn {
                id: "drill".to_owned(),
                title: crate::tr!("board-setup-field-via-drill", context: "Via sizes table column"),
                unit: u,
                kind: ColumnKind::Number,
                editable: !read_only,
                default_width: 150.0,
            },
        ];
        let rows: Vec<TableRow> = board
            .sizes
            .via_sizes
            .iter()
            .enumerate()
            .map(|(idx, v)| {
                let dia = pending
                    .get(&via_size_key(idx, "diameter"))
                    .and_then(|s| parse_length(s, unit).ok())
                    .unwrap_or(v.diameter);
                let drill = pending
                    .get(&via_size_key(idx, "drill"))
                    .and_then(|s| parse_length(s, unit).ok())
                    .unwrap_or(v.drill);
                TableRow {
                    id: idx as RowId,
                    cells: vec![
                        CellValue::Number {
                            value: nm_to_unit_f64(dia, unit),
                            display: format_length_readout(dia, unit),
                        },
                        CellValue::Number {
                            value: nm_to_unit_f64(drill, unit),
                            display: format_length_readout(drill, unit),
                        },
                    ],
                    editable_cells: Some(vec![!read_only, !read_only]),
                }
            })
            .collect();
        let version = table_version(&rows, pending);
        TableModel {
            version,
            columns,
            rows,
            empty_message: crate::tr!(
                "board-setup-sizes-vias-empty",
                context: "Empty state in via sizes table"
            ),
        }
    }

    pub fn build_diffpair_table_model(
        board: &Board,
        pending: &BTreeMap<String, String>,
        unit: LengthUnit,
        read_only: bool,
    ) -> TableModel {
        let u = Some(unit_label(unit).to_owned());
        let columns = vec![
            TableColumn {
                id: "width".to_owned(),
                title: crate::tr!("board-setup-field-dp-width", context: "Diff pair table column"),
                unit: u.clone(),
                kind: ColumnKind::Number,
                editable: !read_only,
                default_width: 130.0,
            },
            TableColumn {
                id: "gap".to_owned(),
                title: crate::tr!("board-setup-field-dp-gap", context: "Diff pair table column"),
                unit: u.clone(),
                kind: ColumnKind::Number,
                editable: !read_only,
                default_width: 130.0,
            },
            TableColumn {
                id: "via_gap".to_owned(),
                title: crate::tr!("board-setup-field-dp-via-gap", context: "Diff pair table column"),
                unit: u,
                kind: ColumnKind::Number,
                editable: !read_only,
                default_width: 130.0,
            },
        ];
        let rows: Vec<TableRow> = board
            .sizes
            .diff_pair_dimensions
            .iter()
            .enumerate()
            .map(|(idx, dp)| {
                let w = pending
                    .get(&diffpair_size_key(idx, "width"))
                    .and_then(|s| parse_length(s, unit).ok())
                    .unwrap_or(dp.width);
                let g = pending
                    .get(&diffpair_size_key(idx, "gap"))
                    .and_then(|s| parse_length(s, unit).ok())
                    .unwrap_or(dp.gap);
                let vg = pending
                    .get(&diffpair_size_key(idx, "via_gap"))
                    .and_then(|s| parse_length(s, unit).ok())
                    .unwrap_or(dp.via_gap);
                TableRow {
                    id: idx as RowId,
                    cells: vec![
                        CellValue::Number {
                            value: nm_to_unit_f64(w, unit),
                            display: format_length_readout(w, unit),
                        },
                        CellValue::Number {
                            value: nm_to_unit_f64(g, unit),
                            display: format_length_readout(g, unit),
                        },
                        CellValue::Number {
                            value: nm_to_unit_f64(vg, unit),
                            display: format_length_readout(vg, unit),
                        },
                    ],
                    editable_cells: Some(vec![!read_only, !read_only, !read_only]),
                }
            })
            .collect();
        let version = table_version(&rows, pending);
        TableModel {
            version,
            columns,
            rows,
            empty_message: crate::tr!(
                "board-setup-sizes-dp-empty",
                context: "Empty state in differential pair dimensions table"
            ),
        }
    }

    pub fn apply_track_edit(
        board: &Board,
        edit: &CellEdit,
        pending: &mut BTreeMap<String, String>,
        unit: LengthUnit,
        validation_error: &mut Option<String>,
    ) {
        let idx = edit.row_id as usize;
        let Some(&current) = board.sizes.track_widths.get(idx) else {
            return;
        };
        let raw = edit.value.display_str().trim();
        match eval_length_expr(raw, current, unit) {
            Ok(nm) if nm > 0 => {
                pending.insert(track_size_key(idx), format_length_cmd(nm, unit));
                *validation_error = None;
            }
            Ok(_) => {
                *validation_error = Some(crate::tr!(
                    "board-setup-err-positive-number",
                    context: "Validation error when a positive width is required"
                ));
            }
            Err(err) => {
                *validation_error = Some(err);
            }
        }
    }

    pub fn apply_via_edit(
        board: &Board,
        edit: &CellEdit,
        pending: &mut BTreeMap<String, String>,
        unit: LengthUnit,
        validation_error: &mut Option<String>,
    ) {
        let idx = edit.row_id as usize;
        let Some(&cur) = board.sizes.via_sizes.get(idx) else {
            return;
        };
        let cur_dia = pending
            .get(&via_size_key(idx, "diameter"))
            .and_then(|s| parse_length(s, unit).ok())
            .unwrap_or(cur.diameter);
        let cur_drill = pending
            .get(&via_size_key(idx, "drill"))
            .and_then(|s| parse_length(s, unit).ok())
            .unwrap_or(cur.drill);
        let raw = edit.value.display_str().trim();
        let (prop, base) = match edit.col {
            0 => ("diameter", cur_dia),
            1 => ("drill", cur_drill),
            _ => return,
        };
        match eval_length_expr(raw, base, unit) {
            Ok(nm) if nm > 0 => {
                let (next_dia, next_drill) = if edit.col == 0 {
                    (nm, cur_drill)
                } else {
                    (cur_dia, nm)
                };
                if next_drill >= next_dia {
                    *validation_error = Some(crate::tr!(
                        "board-setup-err-via-drill-smaller",
                        context: "Validation error when via drill >= diameter"
                    ));
                    return;
                }
                pending.insert(via_size_key(idx, prop), format_length_cmd(nm, unit));
                *validation_error = None;
            }
            Ok(_) => {
                *validation_error = Some(crate::tr!(
                    "board-setup-err-positive-number",
                    context: "Validation error when a positive size is required"
                ));
            }
            Err(err) => {
                *validation_error = Some(err);
            }
        }
    }

    pub fn apply_diffpair_edit(
        board: &Board,
        edit: &CellEdit,
        pending: &mut BTreeMap<String, String>,
        unit: LengthUnit,
        validation_error: &mut Option<String>,
    ) {
        let idx = edit.row_id as usize;
        let Some(&cur) = board.sizes.diff_pair_dimensions.get(idx) else {
            return;
        };
        let (prop, base, allow_zero) = match edit.col {
            0 => ("width", cur.width, false),
            1 => ("gap", cur.gap, false),
            2 => ("via_gap", cur.via_gap, true),
            _ => return,
        };
        let raw = edit.value.display_str().trim();
        match eval_length_expr(raw, base, unit) {
            Ok(nm) if (allow_zero && nm >= 0) || (!allow_zero && nm > 0) => {
                pending.insert(diffpair_size_key(idx, prop), format_length_cmd(nm, unit));
                *validation_error = None;
            }
            Ok(_) => {
                *validation_error = Some(if allow_zero {
                    crate::tr!(
                        "board-setup-err-nonnegative-number",
                        context: "Validation error when a non-negative value is required"
                    )
                } else {
                    crate::tr!(
                        "board-setup-err-positive-number",
                        context: "Validation error when a positive value is required"
                    )
                });
            }
            Err(err) => {
                *validation_error = Some(err);
            }
        }
    }
}

impl BoardSetupPage for PredefinedSizesPage {
    fn id(&self) -> &'static str {
        "predefined_sizes"
    }

    fn title(&self) -> String {
        crate::tr!("board-setup-page-predefined-sizes", context: "Board Setup page title")
    }

    fn keywords(&self) -> &'static [&'static str] {
        &["tracks", "vias", "diff pair", "widths"]
    }

    fn required_commands(&self) -> &'static [&'static str] {
        &["setup.sizes"]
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
        ui.label(
            RichText::new(crate::tr!(
                "board-setup-sec-track-widths",
                context: "Section heading"
            ))
            .font(tokens.text_heading.clone())
            .color(tokens.fg_text),
        );
        ui.add_space(tokens.space_s);
        let track_model = Self::build_track_table_model(board, pending, unit, read_only);
        let track_h = (track_model.rows.len() as f32 * 24.0 + 68.0).clamp(100.0, 180.0);
        let track_out = ui
            .allocate_ui_with_layout(
                Vec2::new(ui.available_width(), track_h),
                Layout::top_down(Align::Min),
                |ui| ItemTable::show(ui, tokens, &track_model, &mut self.track_table, &self.track_sel),
            )
            .inner;
        if let Some(sel) = track_out.selection_change {
            self.track_sel = sel;
        }
        if !read_only && let Some(edit) = track_out.edited_cell {
            Self::apply_track_edit(board, &edit, pending, unit, validation_error);
        }

        ui.add_space(tokens.space_s);
        ui.label(
            RichText::new(crate::tr!(
                "board-setup-sec-via-sizes",
                context: "Section heading"
            ))
            .font(tokens.text_heading.clone())
            .color(tokens.fg_text),
        );
        ui.add_space(tokens.space_s);
        let via_model = Self::build_via_table_model(board, pending, unit, read_only);
        let via_h = (via_model.rows.len() as f32 * 24.0 + 68.0).clamp(100.0, 180.0);
        let via_out = ui
            .allocate_ui_with_layout(
                Vec2::new(ui.available_width(), via_h),
                Layout::top_down(Align::Min),
                |ui| ItemTable::show(ui, tokens, &via_model, &mut self.via_table, &self.via_sel),
            )
            .inner;
        if let Some(sel) = via_out.selection_change {
            self.via_sel = sel;
        }
        if !read_only && let Some(edit) = via_out.edited_cell {
            Self::apply_via_edit(board, &edit, pending, unit, validation_error);
        }

        ui.add_space(tokens.space_s);
        ui.label(
            RichText::new(crate::tr!(
                "board-setup-sec-diffpair-sizes",
                context: "Section heading"
            ))
            .font(tokens.text_heading.clone())
            .color(tokens.fg_text),
        );
        ui.add_space(tokens.space_s);
        let dp_model = Self::build_diffpair_table_model(board, pending, unit, read_only);
        let dp_h = (dp_model.rows.len() as f32 * 24.0 + 68.0).clamp(100.0, 180.0);
        let dp_out = ui
            .allocate_ui_with_layout(
                Vec2::new(ui.available_width(), dp_h),
                Layout::top_down(Align::Min),
                |ui| ItemTable::show(ui, tokens, &dp_model, &mut self.diffpair_table, &self.diffpair_sel),
            )
            .inner;
        if let Some(sel) = dp_out.selection_change {
            self.diffpair_sel = sel;
        }
        if !read_only && let Some(edit) = dp_out.edited_cell {
            Self::apply_diffpair_edit(board, &edit, pending, unit, validation_error);
        }
    }

    fn sections(
        &self,
        _board: &Board,
        _pending: &BTreeMap<String, String>,
        _unit: LengthUnit,
    ) -> Vec<FormSection> {
        Vec::new()
    }

    fn build_commands(
        &self,
        pending: &BTreeMap<String, String>,
        board: Option<&Board>,
        unit: LengthUnit,
    ) -> Vec<BatchCommand> {
        let Some(board) = board else {
            return Vec::new();
        };
        let size_cmd = |action: &str, kind: &str, value: String| BatchCommand {
            id: "setup.sizes".to_owned(),
            params: Params::new()
                .text("action", action)
                .text("kind", kind)
                .text("value", &value),
            error_context: Some(format!("{action} {kind} {value}")),
        };
        let mut removes = Vec::new();
        let mut adds = Vec::new();

        for (idx, &old_w) in board.sizes.track_widths.iter().enumerate() {
            if let Some(raw) = pending.get(&track_size_key(idx))
                && let Ok(new_w) = parse_length(raw, unit)
                && new_w != old_w
            {
                removes.push(size_cmd("remove", "track", format!("{}mm", fmt_mm(old_w))));
                adds.push(size_cmd("add", "track", format!("{}mm", fmt_mm(new_w))));
            }
        }

        for (idx, &old_v) in board.sizes.via_sizes.iter().enumerate() {
            let new_d = pending
                .get(&via_size_key(idx, "diameter"))
                .and_then(|s| parse_length(s, unit).ok())
                .unwrap_or(old_v.diameter);
            let new_h = pending
                .get(&via_size_key(idx, "drill"))
                .and_then(|s| parse_length(s, unit).ok())
                .unwrap_or(old_v.drill);
            if new_d != old_v.diameter || new_h != old_v.drill {
                let old_val = format!("{}/{}mm", fmt_mm(old_v.diameter), fmt_mm(old_v.drill));
                let new_val = format!("{}/{}mm", fmt_mm(new_d), fmt_mm(new_h));
                removes.push(size_cmd("remove", "via", old_val));
                adds.push(size_cmd("add", "via", new_val));
            }
        }

        for (idx, &old_dp) in board.sizes.diff_pair_dimensions.iter().enumerate() {
            let new_w = pending
                .get(&diffpair_size_key(idx, "width"))
                .and_then(|s| parse_length(s, unit).ok())
                .unwrap_or(old_dp.width);
            let new_g = pending
                .get(&diffpair_size_key(idx, "gap"))
                .and_then(|s| parse_length(s, unit).ok())
                .unwrap_or(old_dp.gap);
            let new_vg = pending
                .get(&diffpair_size_key(idx, "via_gap"))
                .and_then(|s| parse_length(s, unit).ok())
                .unwrap_or(old_dp.via_gap);
            if new_w != old_dp.width || new_g != old_dp.gap || new_vg != old_dp.via_gap {
                let old_val = format!(
                    "{}/{}/{}mm",
                    fmt_mm(old_dp.width),
                    fmt_mm(old_dp.gap),
                    fmt_mm(old_dp.via_gap)
                );
                let new_val = format!(
                    "{}/{}/{}mm",
                    fmt_mm(new_w),
                    fmt_mm(new_g),
                    fmt_mm(new_vg)
                );
                removes.push(size_cmd("remove", "diffpair", old_val));
                adds.push(size_cmd("add", "diffpair", new_val));
            }
        }

        // Emit all removes before any add so editing a row to another row's
        // previous value (or swapping two rows) does not hit add's no-op
        // duplicate check before the old value is removed.
        removes.extend(adds);
        removes
    }
}

// ---------------------------------------------------------------------------
// Formatting
// ---------------------------------------------------------------------------

const FORMATTING_PATHS: &[&str] = &[
    "sheet.size",
    "dimension.unit",
    "dimension.precision",
    "dimension.prefix",
    "dimension.suffix",
    "dimension.arrow",
    "dimension.arrow_size",
    "dimension.text_size",
    "dimension.text_offset",
    "dimension.text_orientation",
    "dimension.ext_offset",
];

/// Board Setup "Formatting" page: drawing sheet size and dimension formatting defaults.
pub struct FormattingPage;

impl Default for FormattingPage {
    fn default() -> Self {
        Self::new()
    }
}

impl FormattingPage {
    pub fn new() -> Self {
        Self
    }
}

impl BoardSetupPage for FormattingPage {
    fn id(&self) -> &'static str {
        "formatting"
    }

    fn title(&self) -> String {
        crate::tr!("board-setup-page-formatting", context: "Board Setup page title")
    }

    fn keywords(&self) -> &'static [&'static str] {
        &["sheet", "paper", "dimension", "units", "precision", "arrow"]
    }

    fn required_commands(&self) -> &'static [&'static str] {
        &["setup.set"]
    }

    fn sections(
        &self,
        board: &Board,
        pending: &BTreeMap<String, String>,
        unit: LengthUnit,
    ) -> Vec<FormSection> {
        let sheet = vec![reflected_setting_field(
            board,
            pending,
            unit,
            "sheet.size",
            crate::tr!("board-setup-field-sheet-size", context: "Field label"),
            false,
        )];
        let dims = vec![
            reflected_setting_field(
                board,
                pending,
                unit,
                "dimension.unit",
                crate::tr!("board-setup-field-dim-unit", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "dimension.precision",
                crate::tr!("board-setup-field-dim-precision", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "dimension.prefix",
                crate::tr!("board-setup-field-dim-prefix", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "dimension.suffix",
                crate::tr!("board-setup-field-dim-suffix", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "dimension.arrow",
                crate::tr!("board-setup-field-dim-arrow", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "dimension.arrow_size",
                crate::tr!("board-setup-field-dim-arrow-size", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "dimension.text_size",
                crate::tr!("board-setup-field-dim-text-size", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "dimension.text_offset",
                crate::tr!("board-setup-field-dim-text-offset", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "dimension.text_orientation",
                crate::tr!("board-setup-field-dim-text-orient", context: "Field label"),
                false,
            ),
            reflected_setting_field(
                board,
                pending,
                unit,
                "dimension.ext_offset",
                crate::tr!("board-setup-field-dim-ext-offset", context: "Field label"),
                false,
            ),
        ];
        vec![
            FormSection::new(
                crate::tr!("board-setup-sec-drawing-sheet", context: "Section heading"),
                sheet,
            ),
            FormSection::new(
                crate::tr!("board-setup-sec-dimensions", context: "Section heading"),
                dims,
            ),
        ]
    }

    fn build_commands(
        &self,
        pending: &BTreeMap<String, String>,
        _board: Option<&Board>,
        _unit: LengthUnit,
    ) -> Vec<BatchCommand> {
        build_setup_set_commands(pending, FORMATTING_PATHS)
    }

    fn default_values(&self, _board: &Board) -> Vec<(String, String)> {
        defaults_for_paths(FORMATTING_PATHS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticad_rules::model::{LayerSel, LayerValues, MinOptMax};

    fn make_rule(kind: RuleKind, opt: Nm) -> Rule {
        Rule {
            name: "r".to_owned(),
            kind,
            enabled: true,
            priority: 0,
            condition: None,
            values: LayerValues(vec![(
                LayerSel::Any,
                MinOptMax {
                    min: None,
                    opt: Some(opt),
                    max: None,
                },
            )]),
            choices: Vec::new(),
            message: None,
            severity: Default::default(),
        }
    }

    #[test]
    fn format_rule_values_uses_per_kind_units() {
        assert_eq!(
            format_rule_values(&make_rule(RuleKind::ThermalSpokeAngle, 45_000), LengthUnit::Mm),
            "opt 45 deg"
        );
        assert_eq!(
            format_rule_values(
                &make_rule(RuleKind::Other("track_angle".to_owned()), 22_500),
                LengthUnit::Mm
            ),
            "opt 22.5 deg"
        );
        assert_eq!(
            format_rule_values(&make_rule(RuleKind::Delay, 150), LengthUnit::Mm),
            "opt 150 ps"
        );
        assert_eq!(
            format_rule_values(&make_rule(RuleKind::SolderPasteRelMargin, -100_000), LengthUnit::Mm),
            "opt -10%"
        );
        assert_eq!(
            format_rule_values(&make_rule(RuleKind::ThermalSpokeCount, 4), LengthUnit::Mm),
            "opt 4"
        );
        assert_eq!(
            format_rule_values(
                &make_rule(RuleKind::Other("microvia_stack_height".to_owned()), 2),
                LengthUnit::Mm
            ),
            "opt 2"
        );
        assert_eq!(
            format_rule_values(&make_rule(RuleKind::Clearance, 250_000), LengthUnit::Mm),
            "opt 0.2500 mm"
        );
        assert_eq!(
            format_rule_values(&make_rule(RuleKind::Slope, 4_500_000), LengthUnit::Mm),
            "opt 4.5V/ns"
        );
    }

    #[test]
    fn predefined_sizes_colliding_edits_emit_removes_before_adds() {
        let mut board = Board::default();
        board.sizes.track_widths = vec![200_000, 300_000];

        // Case 1: [0.2, 0.3] -> edit row 0 to 0.3, row 1 to 0.4.
        let mut pending = BTreeMap::new();
        pending.insert(track_size_key(0), "0.3mm".to_owned());
        pending.insert(track_size_key(1), "0.4mm".to_owned());

        let page = PredefinedSizesPage::default();
        let cmds = page.build_commands(&pending, Some(&board), LengthUnit::Mm);
        let actions: Vec<(&str, &str)> = cmds
            .iter()
            .map(|c| {
                (
                    c.params.str("action").unwrap_or(""),
                    c.params.str("value").unwrap_or(""),
                )
            })
            .collect();
        assert_eq!(
            actions,
            vec![
                ("remove", "0.2mm"),
                ("remove", "0.3mm"),
                ("add", "0.3mm"),
                ("add", "0.4mm"),
            ]
        );

        let mut sizes = board.sizes.clone();
        for (_, val) in actions.iter().filter(|(a, _)| *a == "remove") {
            let nm = parse_length(val, LengthUnit::Mm).unwrap();
            sizes.remove_track_width(nm);
        }
        for (_, val) in actions.iter().filter(|(a, _)| *a == "add") {
            let nm = parse_length(val, LengthUnit::Mm).unwrap();
            sizes.add_track_width(nm).unwrap();
        }
        assert_eq!(sizes.track_widths, vec![300_000, 400_000]);

        // Case 2: swap 0.2 <-> 0.3.
        let mut swap_pending = BTreeMap::new();
        swap_pending.insert(track_size_key(0), "0.3mm".to_owned());
        swap_pending.insert(track_size_key(1), "0.2mm".to_owned());
        let swap_cmds = page.build_commands(&swap_pending, Some(&board), LengthUnit::Mm);
        let mut swapped = board.sizes.clone();
        for cmd in &swap_cmds {
            let nm = parse_length(cmd.params.str("value").unwrap(), LengthUnit::Mm).unwrap();
            match cmd.params.str("action").unwrap() {
                "remove" => {
                    swapped.remove_track_width(nm);
                }
                "add" => {
                    swapped.add_track_width(nm).unwrap();
                }
                _ => unreachable!(),
            }
        }
        assert_eq!(swapped.track_widths, vec![300_000, 200_000]);
    }

    #[test]
    fn table_version_tracks_pending_value_and_toggle_back_clears_pending() {
        let mut board = Board::default();
        board.sizes.track_widths = vec![200_000];
        let mut pending = BTreeMap::new();
        let v0 = PredefinedSizesPage::build_track_table_model(&board, &pending, LengthUnit::Mm, false)
            .version;

        pending.insert(track_size_key(0), "0.3mm".to_owned());
        let v1 = PredefinedSizesPage::build_track_table_model(&board, &pending, LengthUnit::Mm, false)
            .version;

        pending.insert(track_size_key(0), "0.4mm".to_owned());
        let v2 = PredefinedSizesPage::build_track_table_model(&board, &pending, LengthUnit::Mm, false)
            .version;

        assert_ne!(v0, v1);
        assert_ne!(v1, v2);

        board.custom_rules = "(version 1)\n(rule r\n  (constraint clearance (min 0.2mm)))".to_owned();
        let mut rule_pending = BTreeMap::new();
        DesignRulesPage::apply_cell_edit(
            &board,
            &CellEdit {
                row_id: 0,
                col: 0,
                value: CellValue::Bool(false),
            },
            &mut rule_pending,
        );
        assert_eq!(
            rule_pending.get(&custom_rule_enabled_key("r")).map(String::as_str),
            Some("off")
        );
        DesignRulesPage::apply_cell_edit(
            &board,
            &CellEdit {
                row_id: 0,
                col: 0,
                value: CellValue::Bool(true),
            },
            &mut rule_pending,
        );
        assert!(rule_pending.is_empty());
    }
}
