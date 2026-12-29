//! Query Builder panel: rows of property, operator and value from the property table,
//! combined with all/any and nested groups, synchronized with editable expression text
//! (T2.109, REQ_UI_152, ARCH_QUERY_001, ARCH_UI_010, UIG-089, UIG-098, UIG-103).

use std::collections::HashSet;

use egui::{ComboBox, RichText, Stroke, TextEdit, Ui};
use ticad_edit::props;
use ticad_edit::query::Query;
use ticad_edit::registry::Registry;
use ticad_engine::command::Params;
use ticad_model::board::Board;
use ticad_model::item::ItemKind;
use ticad_model::layer::LayerId;
use ticad_model::numeric::LengthUnit;
use ticad_model::reflect::ValueType;
use ticad_rules::scope::{is_property, is_query_property, Expr as RuleExpr, BOARD_PROPS};

use crate::app::{Shell, ShellState};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tokens::Tokens;
use crate::tr;
use crate::widgets::fields::{
    eval_angle_expr, eval_float_expr, eval_int_expr, eval_length_expr,
};

/// Stable panel identifier used in saved layouts and `panel.show query_builder` (UIG-021).
pub const PANEL_ID: &str = "query_builder";

const MAX_HISTORY: usize = 50;

const TYPE_CHOICES: &[&str] = &[
    "Track",
    "Via",
    "Pad",
    "Footprint",
    "Zone",
    "Graphic",
    "Dimension",
    "Table",
    "Leader",
    "Region",
    "Area",
    "FabNote",
];

/// Boolean combinator for a [`QueryGroup`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupOp {
    All,
    Any,
}

impl GroupOp {
    pub fn symbol(self) -> &'static str {
        match self {
            GroupOp::All => "&&",
            GroupOp::Any => "||",
        }
    }

    fn label(self) -> String {
        match self {
            GroupOp::All => tr!(
                "query-builder-group-all",
                context: "Group combinator label meaning all conditions must match"
            ),
            GroupOp::Any => tr!(
                "query-builder-group-any",
                context: "Group combinator label meaning any condition may match"
            ),
        }
    }
}

/// Comparison operator in a [`QueryCondition`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
}

impl CmpOp {
    pub fn as_str(self) -> &'static str {
        match self {
            CmpOp::Eq => "==",
            CmpOp::Ne => "!=",
            CmpOp::Lt => "<",
            CmpOp::Gt => ">",
            CmpOp::Le => "<=",
            CmpOp::Ge => ">=",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "==" => Some(CmpOp::Eq),
            "!=" => Some(CmpOp::Ne),
            "<" => Some(CmpOp::Lt),
            ">" => Some(CmpOp::Gt),
            "<=" => Some(CmpOp::Le),
            ">=" => Some(CmpOp::Ge),
            _ => None,
        }
    }

    fn flip(self) -> Self {
        match self {
            CmpOp::Lt => CmpOp::Gt,
            CmpOp::Gt => CmpOp::Lt,
            CmpOp::Le => CmpOp::Ge,
            CmpOp::Ge => CmpOp::Le,
            other => other,
        }
    }
}

/// Value kind for a queryable property, driving operator choices and value fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryPropKind {
    TypeChoice,
    Layer,
    Net,
    NetClass,
    Str,
    Bool,
    Length,
    Area,
    Angle,
    Int,
    Float,
}

impl QueryPropKind {
    fn operators(self) -> &'static [CmpOp] {
        match self {
            QueryPropKind::Length
            | QueryPropKind::Area
            | QueryPropKind::Angle
            | QueryPropKind::Int
            | QueryPropKind::Float => &[
                CmpOp::Eq,
                CmpOp::Ne,
                CmpOp::Lt,
                CmpOp::Gt,
                CmpOp::Le,
                CmpOp::Ge,
            ],
            QueryPropKind::TypeChoice
            | QueryPropKind::Layer
            | QueryPropKind::Net
            | QueryPropKind::NetClass
            | QueryPropKind::Str
            | QueryPropKind::Bool => &[CmpOp::Eq, CmpOp::Ne],
        }
    }

    fn default_value(self) -> &'static str {
        match self {
            QueryPropKind::TypeChoice => "Track",
            QueryPropKind::Layer => "F.Cu",
            QueryPropKind::Net => "GND",
            QueryPropKind::NetClass => "Default",
            QueryPropKind::Str => "",
            QueryPropKind::Bool => "true",
            QueryPropKind::Length => "0.25mm",
            QueryPropKind::Area => "1mm2",
            QueryPropKind::Angle => "0",
            QueryPropKind::Int => "0",
            QueryPropKind::Float => "0",
        }
    }

    fn is_numeric(self) -> bool {
        matches!(
            self,
            QueryPropKind::Length
                | QueryPropKind::Area
                | QueryPropKind::Angle
                | QueryPropKind::Int
                | QueryPropKind::Float
        )
    }
}

/// Descriptor for one property offered in the Query Builder menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryProperty {
    pub name: String,
    pub title: String,
    pub kind: QueryPropKind,
}

/// Build the deduplicated, deterministically sorted property catalog from `ticad_edit::props`
/// and `ticad_rules::scope::BOARD_PROPS`.
pub fn query_property_catalog() -> Vec<QueryProperty> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for &name in &BOARD_PROPS {
        if !seen.insert(name.to_owned()) {
            continue;
        }
        let (title, kind) = match name {
            "Type" => ("Type", QueryPropKind::TypeChoice),
            "Layer" => ("Layer", QueryPropKind::Layer),
            "NetName" => ("Net Name", QueryPropKind::Net),
            "NetClass" => ("Net Class", QueryPropKind::NetClass),
            "Via_Type" => ("Via Type", QueryPropKind::Str),
            "Component" => ("Component", QueryPropKind::Str),
            "Footprint" => ("Footprint", QueryPropKind::Str),
            "DiffPair" => ("Diff Pair", QueryPropKind::Str),
            "DiffPairClass" => ("Diff Pair Class", QueryPropKind::Str),
            "NetGroup" => ("Net Group", QueryPropKind::Str),
            "ComponentClass" => ("Component Class", QueryPropKind::Str),
            "Mechanical_Owner" => ("Mechanically Owned", QueryPropKind::Bool),
            "Model_Offset" => ("Model Offsets", QueryPropKind::Str),
            "Model_Rotation" => ("Model Rotations", QueryPropKind::Str),
            "Model_Scale" => ("Model Scales", QueryPropKind::Str),
            "Model_Opacity" => ("Model Opacities", QueryPropKind::Str),
            "Model_Visible" => ("Models Visible", QueryPropKind::Str),
            other => (other, QueryPropKind::Str),
        };
        out.push(QueryProperty {
            name: name.to_owned(),
            title: title.to_owned(),
            kind,
        });
    }

    for kind in ItemKind::ALL {
        for desc in props::descriptors(kind) {
            if !(is_property(desc.name) || is_query_property(desc.name)) {
                continue;
            }
            if !seen.insert(desc.name.to_owned()) {
                continue;
            }
            let prop_kind = match (desc.name, desc.ty) {
                ("Area", _) => QueryPropKind::Area,
                (_, ValueType::Bool) => QueryPropKind::Bool,
                (_, ValueType::Length | ValueType::OptLength) => QueryPropKind::Length,
                (_, ValueType::Angle | ValueType::OptAngle) => QueryPropKind::Angle,
                (_, ValueType::Int) => QueryPropKind::Int,
                (_, ValueType::Float | ValueType::OptFloat) => QueryPropKind::Float,
                (_, ValueType::Layer | ValueType::Layers) => QueryPropKind::Layer,
                (_, ValueType::Net) => QueryPropKind::Net,
                (_, ValueType::Str) => QueryPropKind::Str,
                (_, ValueType::Point | ValueType::Size) => {
                    seen.remove(desc.name);
                    continue;
                }
            };
            out.push(QueryProperty {
                name: desc.name.to_owned(),
                title: desc.title.to_owned(),
                kind: prop_kind,
            });
        }
    }

    let priority = |name: &str| -> usize {
        match name {
            "Type" => 0,
            "Layer" => 1,
            "NetName" => 2,
            "Net" => 3,
            "NetClass" => 4,
            "Width" => 5,
            "Length" => 6,
            "Area" => 7,
            "Diameter" => 8,
            "Drill" => 9,
            "Clearance" => 10,
            "Resolved_Clearance" => 11,
            "Locked" => 12,
            "Reference" => 13,
            "Value" => 14,
            _ => 100,
        }
    };
    out.sort_by(|a, b| priority(&a.name).cmp(&priority(&b.name)).then_with(|| a.name.cmp(&b.name)));
    out
}

fn find_prop<'a>(catalog: &'a [QueryProperty], name: &str) -> Option<&'a QueryProperty> {
    catalog.iter().find(|p| p.name == name)
}

fn format_clean_float(v: f64) -> String {
    let rounded = (v * 1_000_000.0).round() / 1_000_000.0;
    let s = format!("{rounded:.6}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn format_expr_num(prop: &str, n: f64, catalog: &[QueryProperty]) -> String {
    let kind = find_prop(catalog, prop).map(|p| p.kind);
    match kind {
        Some(QueryPropKind::Area) => format!("{}mm2", format_clean_float(n / 1e12)),
        Some(QueryPropKind::Length) => format!("{}mm", format_clean_float(n / 1_000_000.0)),
        _ => format_clean_float(n / 1_000_000.0),
    }
}

/// One `property <op> value` row in the builder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryCondition {
    pub property: String,
    pub op: CmpOp,
    pub value: String,
}

impl QueryCondition {
    pub fn default_condition() -> Self {
        Self {
            property: "Type".into(),
            op: CmpOp::Eq,
            value: "Track".into(),
        }
    }

    pub fn to_expr_string(&self, catalog: &[QueryProperty]) -> String {
        let kind = find_prop(catalog, &self.property)
            .map(|p| p.kind)
            .unwrap_or(QueryPropKind::Str);
        let formatted_val = if kind == QueryPropKind::Bool {
            match self.value.trim().to_ascii_lowercase().as_str() {
                "true" => "true".to_owned(),
                "false" => "false".to_owned(),
                _ => "true".to_owned(),
            }
        } else if kind.is_numeric() {
            let trimmed = self.value.trim();
            if trimmed.is_empty() {
                "0".to_owned()
            } else {
                trimmed.to_owned()
            }
        } else {
            let trimmed = self.value.trim();
            if (trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2)
                || (trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2)
            {
                trimmed.to_owned()
            } else if !trimmed.contains('\'') {
                format!("'{trimmed}'")
            } else if !trimmed.contains('"') {
                format!("\"{trimmed}\"")
            } else {
                format!("\"{}\"", trimmed.replace('"', ""))
            }
        };
        format!("{} {} {}", self.property, self.op.as_str(), formatted_val)
    }
}

/// A node inside a [`QueryGroup`]: either a leaf condition or a nested group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueryNode {
    Condition(QueryCondition),
    Group(QueryGroup),
}

/// A boolean group (`all` / `any`, optionally negated) of conditions and nested groups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryGroup {
    pub op: GroupOp,
    pub negated: bool,
    pub children: Vec<QueryNode>,
}

impl Default for QueryGroup {
    fn default() -> Self {
        Self {
            op: GroupOp::All,
            negated: false,
            children: vec![QueryNode::Condition(QueryCondition::default_condition())],
        }
    }
}

impl QueryGroup {
    /// Format this group into a query expression string.
    pub fn to_expr_string(&self, catalog: &[QueryProperty]) -> String {
        self.to_expr_string_inner(catalog, true)
    }

    fn to_expr_string_inner(&self, catalog: &[QueryProperty], is_root: bool) -> String {
        let parts: Vec<String> = self
            .children
            .iter()
            .filter_map(|child| {
                let s = match child {
                    QueryNode::Condition(c) => c.to_expr_string(catalog),
                    QueryNode::Group(g) => g.to_expr_string_inner(catalog, false),
                };
                (!s.is_empty()).then_some(s)
            })
            .collect();
        if parts.is_empty() {
            return String::new();
        }
        let joined = parts.join(&format!(" {} ", self.op.symbol()));
        if self.negated {
            format!("!({joined})")
        } else if !is_root && parts.len() > 1 {
            format!("({joined})")
        } else {
            joined
        }
    }

    /// Convert a parsed [`RuleExpr`] back into a [`QueryGroup`].
    /// Returns `None` if the expression uses syntax not representable as builder rows
    /// (e.g., function calls like `intersectsArea(...)`).
    pub fn from_rule_expr(expr: &RuleExpr, catalog: &[QueryProperty]) -> Option<Self> {
        match expr {
            RuleExpr::Not(inner) => {
                let mut g = Self::from_rule_expr(inner, catalog)?;
                g.negated = !g.negated;
                Some(g)
            }
            RuleExpr::Bin(l, op, r) if op == "&&" || op == "||" => {
                let group_op = if op == "&&" {
                    GroupOp::All
                } else {
                    GroupOp::Any
                };
                let mut children = Vec::new();
                collect_group_children(l, group_op, catalog, &mut children)?;
                collect_group_children(r, group_op, catalog, &mut children)?;
                Some(QueryGroup {
                    op: group_op,
                    negated: false,
                    children,
                })
            }
            other => {
                let cond = expr_to_condition(other, catalog)?;
                Some(QueryGroup {
                    op: GroupOp::All,
                    negated: false,
                    children: vec![QueryNode::Condition(cond)],
                })
            }
        }
    }
}

fn collect_group_children(
    expr: &RuleExpr,
    parent_op: GroupOp,
    catalog: &[QueryProperty],
    out: &mut Vec<QueryNode>,
) -> Option<()> {
    match expr {
        RuleExpr::Bin(l, op, r) if op == parent_op.symbol() => {
            collect_group_children(l, parent_op, catalog, out)?;
            collect_group_children(r, parent_op, catalog, out)?;
            Some(())
        }
        RuleExpr::Bin(_, op, _) if op == "&&" || op == "||" => {
            let nested = QueryGroup::from_rule_expr(expr, catalog)?;
            out.push(QueryNode::Group(nested));
            Some(())
        }
        RuleExpr::Not(inner) => {
            let mut nested = QueryGroup::from_rule_expr(inner, catalog)?;
            nested.negated = !nested.negated;
            out.push(QueryNode::Group(nested));
            Some(())
        }
        other => {
            let cond = expr_to_condition(other, catalog)?;
            out.push(QueryNode::Condition(cond));
            Some(())
        }
    }
}

fn expr_to_condition(expr: &RuleExpr, catalog: &[QueryProperty]) -> Option<QueryCondition> {
    let RuleExpr::Bin(l, op_str, r) = expr else {
        return None;
    };
    let op = CmpOp::parse(op_str)?;
    let (prop_name, lit_expr, flipped_op) = match (l.as_ref(), r.as_ref()) {
        (RuleExpr::Prop(_, name), rhs) => (name.clone(), rhs, op),
        (lhs, RuleExpr::Prop(_, name)) => (name.clone(), lhs, op.flip()),
        _ => return None,
    };
    let prop = find_prop(catalog, &prop_name)?;
    if !prop.kind.operators().contains(&flipped_op) {
        return None;
    }
    let value = match lit_expr {
        RuleExpr::Str(s) => s.clone(),
        RuleExpr::Bool(b) => b.to_string(),
        RuleExpr::Num(n) => format_expr_num(&prop_name, *n, catalog),
        _ => return None,
    };
    Some(QueryCondition {
        property: prop_name,
        op: flipped_op,
        value,
    })
}

enum RowAction {
    Changed,
    Remove,
}

/// Dockable Query Builder panel (UIG-089).
///
/// Invariant: `expr_text` is always the source of truth; `group` is a view synchronized
/// from `expr_text` whenever `expr_text` parses into builder rows, and edits to `group`
/// immediately re-serialize `expr_text`.
pub struct QueryBuilderPanel {
    catalog: Vec<QueryProperty>,
    expr_text: String,
    group: QueryGroup,
    rows_synced: bool,
    parse_error: Option<String>,
    history: Vec<String>,
    save_name: String,
}

impl Default for QueryBuilderPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl QueryBuilderPanel {
    pub fn new() -> Self {
        let catalog = query_property_catalog();
        let group = QueryGroup::default();
        let expr_text = group.to_expr_string(&catalog);
        Self {
            catalog,
            expr_text,
            group,
            rows_synced: true,
            parse_error: None,
            history: Vec::new(),
            save_name: String::new(),
        }
    }

    /// Default placement: hidden on the trailing dock edge until opened.
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Trailing)
    }

    /// Register the Query panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    /// Current editable expression text (single source of truth).
    pub fn expr_text(&self) -> &str {
        &self.expr_text
    }

    /// Current builder group view.
    pub fn group(&self) -> &QueryGroup {
        &self.group
    }

    /// Whether the builder rows currently represent `expr_text`.
    pub fn rows_synced(&self) -> bool {
        self.rows_synced
    }

    /// Current parse error on `expr_text`, if any.
    pub fn parse_error(&self) -> Option<&str> {
        self.parse_error.as_deref()
    }

    /// Recorded query history (most recent first, deduplicated).
    pub fn history(&self) -> &[String] {
        &self.history
    }

    /// Replace the builder group and re-serialize `expr_text` from it.
    pub fn set_group(&mut self, group: QueryGroup) {
        self.group = group;
        self.sync_text_from_group();
    }

    /// Replace `expr_text` (the truth) and parse it back into `group` when valid.
    pub fn set_expr_text(&mut self, text: String) {
        self.expr_text = text;
        self.sync_group_from_text();
    }

    fn sync_text_from_group(&mut self) {
        self.expr_text = self.group.to_expr_string(&self.catalog);
        self.rows_synced = true;
        self.parse_error = if self.expr_text.trim().is_empty() {
            None
        } else {
            Query::parse(&self.expr_text).err().map(|e| e.to_string())
        };
    }

    fn sync_group_from_text(&mut self) {
        let trimmed = self.expr_text.trim();
        if trimmed.is_empty() {
            self.parse_error = Some(tr!(
                "query-builder-empty-expr",
                context: "Validation error when the query expression is empty"
            ));
            self.rows_synced = false;
            return;
        }
        match RuleExpr::parse_query_located(trimmed) {
            Ok(ast) => {
                self.parse_error = None;
                if let Some(parsed) = QueryGroup::from_rule_expr(&ast, &self.catalog) {
                    self.group = parsed;
                    self.rows_synced = true;
                } else {
                    self.rows_synced = false;
                }
            }
            Err(err) => {
                self.parse_error = Some(err.to_string());
                self.rows_synced = false;
            }
        }
    }

    fn record_history(&mut self, expr: &str) {
        let trimmed = expr.trim();
        if trimmed.is_empty() {
            return;
        }
        self.history.retain(|item| item != trimmed);
        self.history.insert(0, trimmed.to_owned());
        if self.history.len() > MAX_HISTORY {
            self.history.truncate(MAX_HISTORY);
        }
    }

    fn draw_empty_placeholder(ui: &mut Ui, tokens: &Tokens) {
        let msg = tr!(
            "panel-query-builder-empty",
            context: "Placeholder when no board is open in the Query panel"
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

    fn draw_group(
        &self,
        ui: &mut Ui,
        tokens: &Tokens,
        board: &Board,
        group: &mut QueryGroup,
        id_prefix: &str,
        is_root: bool,
    ) -> RowAction {
        let mut action = RowAction::Changed;
        let mut changed = false;

        let frame = egui::Frame::new()
            .stroke(Stroke::new(1.0, tokens.border_subtle))
            .corner_radius(tokens.radius)
            .inner_margin(tokens.space_s);

        let mut remove_self = false;

        frame.show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let match_label = tr!(
                    "query-builder-match-label",
                    context: "Label before the all/any combinator menu in a query group"
                );
                ui.label(
                    RichText::new(&match_label)
                        .font(tokens.text_small.clone())
                        .color(tokens.fg_inactive),
                );

                let op_resp = ComboBox::from_id_salt(format!("{id_prefix}_op"))
                    .selected_text(group.op.label())
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_value(&mut group.op, GroupOp::All, GroupOp::All.label())
                            .changed()
                        {
                            changed = true;
                        }
                        if ui
                            .selectable_value(&mut group.op, GroupOp::Any, GroupOp::Any.label())
                            .changed()
                        {
                            changed = true;
                        }
                    });
                crate::a11y::label_response(
                    &op_resp.response,
                    egui::accesskit::Role::ComboBox,
                    &match_label,
                );

                let add_cond_label = tr!(
                    "query-builder-add-condition",
                    context: "Button to add a condition row to a query group"
                );
                let add_cond_btn = ui.button(&add_cond_label);
                crate::a11y::label_response(
                    &add_cond_btn,
                    egui::accesskit::Role::Button,
                    &add_cond_label,
                );
                if add_cond_btn.clicked() {
                    group
                        .children
                        .push(QueryNode::Condition(QueryCondition::default_condition()));
                    changed = true;
                }

                let add_group_label = tr!(
                    "query-builder-add-group",
                    context: "Button to add a nested all/any group to a query group"
                );
                let add_group_btn = ui.button(&add_group_label);
                crate::a11y::label_response(
                    &add_group_btn,
                    egui::accesskit::Role::Button,
                    &add_group_label,
                );
                if add_group_btn.clicked() {
                    group.children.push(QueryNode::Group(QueryGroup {
                        op: if group.op == GroupOp::All {
                            GroupOp::Any
                        } else {
                            GroupOp::All
                        },
                        negated: false,
                        children: vec![QueryNode::Condition(QueryCondition::default_condition())],
                    }));
                    changed = true;
                }

                if !is_root {
                    let remove_group_label = tr!(
                        "query-builder-remove-row",
                        context: "Button to remove a condition row or nested group"
                    );
                    let rm_btn = ui.button(&remove_group_label);
                    crate::a11y::label_response(
                        &rm_btn,
                        egui::accesskit::Role::Button,
                        &remove_group_label,
                    );
                    if rm_btn.clicked() {
                        remove_self = true;
                    }
                }
            });

            ui.add_space(tokens.space_s * 0.5);

            let mut remove_idx: Option<usize> = None;
            for (idx, child) in group.children.iter_mut().enumerate() {
                let child_id = format!("{id_prefix}_{idx}");
                match child {
                    QueryNode::Condition(cond) => {
                        let (row_changed, row_removed) =
                            self.draw_condition(ui, tokens, board, cond, &child_id);
                        if row_changed {
                            changed = true;
                        }
                        if row_removed {
                            remove_idx = Some(idx);
                        }
                    }
                    QueryNode::Group(sub) => {
                        match self.draw_group(ui, tokens, board, sub, &child_id, false) {
                            RowAction::Changed => changed = true,
                            RowAction::Remove => remove_idx = Some(idx),
                        }
                    }
                }
            }
            if let Some(idx) = remove_idx
                && (!is_root || group.children.len() > 1)
            {
                group.children.remove(idx);
                changed = true;
            }
        });

        if remove_self {
            return RowAction::Remove;
        }
        if !changed {
            // Keep caller informed only when a mutation occurred.
            return action;
        }
        action = RowAction::Changed;
        action
    }

    fn draw_condition(
        &self,
        ui: &mut Ui,
        tokens: &Tokens,
        board: &Board,
        cond: &mut QueryCondition,
        id_prefix: &str,
    ) -> (bool, bool) {
        let mut changed = false;
        let mut removed = false;

        let prop_info = find_prop(&self.catalog, &cond.property);
        let prop_kind = prop_info.map(|p| p.kind).unwrap_or(QueryPropKind::Str);
        let prop_title = prop_info
            .map(|p| crate::i18n::property_title(&p.name, &p.title))
            .unwrap_or_else(|| crate::i18n::property_title(&cond.property, &cond.property));

        ui.horizontal_wrapped(|ui| {
            // 1. Property menu
            let prop_a11y = tr!(
                "query-builder-property-label",
                context: "Accessible label for property selector in a query row"
            );
            let prop_resp = ComboBox::from_id_salt(format!("{id_prefix}_prop"))
                .selected_text(&prop_title)
                .width(120.0)
                .show_ui(ui, |ui| {
                    for p in &self.catalog {
                        let item_title = crate::i18n::property_title(&p.name, &p.title);
                        if ui
                            .selectable_label(cond.property == p.name, item_title)
                            .clicked()
                        {
                            cond.property = p.name.clone();
                            let ops = p.kind.operators();
                            if !ops.contains(&cond.op) {
                                cond.op = ops[0];
                            }
                            if cond.value.is_empty() || p.kind == QueryPropKind::Bool {
                                cond.value = p.kind.default_value().to_owned();
                            }
                            changed = true;
                        }
                    }
                });
            crate::a11y::label_response(
                &prop_resp.response,
                egui::accesskit::Role::ComboBox,
                &prop_a11y,
            );

            // 2. Operator menu
            let op_a11y = tr!(
                "query-builder-operator-label",
                context: "Accessible label for comparison operator selector in a query row"
            );
            let ops = prop_kind.operators();
            let op_resp = ComboBox::from_id_salt(format!("{id_prefix}_op"))
                .selected_text(cond.op.as_str())
                .width(56.0)
                .show_ui(ui, |ui| {
                    for &op in ops {
                        if ui.selectable_value(&mut cond.op, op, op.as_str()).changed() {
                            changed = true;
                        }
                    }
                });
            crate::a11y::label_response(
                &op_resp.response,
                egui::accesskit::Role::ComboBox,
                &op_a11y,
            );

            // 3. Value field or menu
            let val_changed = self.draw_value_widget(ui, tokens, board, prop_kind, &mut cond.value, id_prefix);
            if val_changed {
                changed = true;
            }

            // 4. Remove row button
            let rm_label = tr!(
                "query-builder-remove-row",
                context: "Button to remove a condition row or nested group"
            );
            let rm_btn = ui.button(&rm_label);
            crate::a11y::label_response(&rm_btn, egui::accesskit::Role::Button, &rm_label);
            if rm_btn.clicked() {
                removed = true;
            }
        });

        (changed, removed)
    }

    fn draw_value_widget(
        &self,
        ui: &mut Ui,
        tokens: &Tokens,
        board: &Board,
        kind: QueryPropKind,
        value: &mut String,
        id_prefix: &str,
    ) -> bool {
        let mut changed = false;
        let val_a11y = tr!(
            "query-builder-value-label",
            context: "Accessible label for value field in a query row"
        );

        match kind {
            QueryPropKind::TypeChoice => {
                let cur_raw = if value.is_empty() { "Track" } else { value.as_str() };
                let resp = ComboBox::from_id_salt(format!("{id_prefix}_val"))
                    .selected_text(crate::i18n::object_kind(cur_raw))
                    .width(120.0)
                    .show_ui(ui, |ui| {
                        for &ty in TYPE_CHOICES {
                            if ui
                                .selectable_label(value == ty, crate::i18n::object_kind(ty))
                                .clicked()
                            {
                                *value = ty.to_owned();
                                changed = true;
                            }
                        }
                    });
                crate::a11y::label_response(
                    &resp.response,
                    egui::accesskit::Role::ComboBox,
                    &val_a11y,
                );
            }
            QueryPropKind::Bool => {
                let cur = value.trim().eq_ignore_ascii_case("true");
                let true_label = tr!(
                    "query-builder-bool-true",
                    context: "Boolean true value option in query builder"
                );
                let false_label = tr!(
                    "query-builder-bool-false",
                    context: "Boolean false value option in query builder"
                );
                let mut next = cur;
                let resp = ComboBox::from_id_salt(format!("{id_prefix}_val"))
                    .selected_text(if cur { &true_label } else { &false_label })
                    .width(80.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut next, true, &true_label);
                        ui.selectable_value(&mut next, false, &false_label);
                    });
                crate::a11y::label_response(
                    &resp.response,
                    egui::accesskit::Role::ComboBox,
                    &val_a11y,
                );
                if next != cur {
                    *value = if next { "true" } else { "false" }.to_owned();
                    changed = true;
                }
            }
            QueryPropKind::Layer => {
                // Show the Layers-panel display name in the combo while keeping the canonical
                // file-format name (`layer.id.name()`) as the stored query value.
                let selected_canonical = if value.is_empty() { "F.Cu" } else { value.as_str() };
                let selected_display = LayerId::from_name(selected_canonical)
                    .map(|id| crate::panels::layers::layer_display_name(board, id))
                    .unwrap_or_else(|| selected_canonical.to_owned());
                let resp = ComboBox::from_id_salt(format!("{id_prefix}_val"))
                    .selected_text(selected_display)
                    .width(120.0)
                    .show_ui(ui, |ui| {
                        for layer in &board.layers {
                            let canonical = layer.id.name();
                            let display = crate::panels::layers::layer_def_display_name(layer);
                            if ui.selectable_label(value == &canonical, &display).clicked() {
                                *value = canonical;
                                changed = true;
                            }
                        }
                    });
                crate::a11y::label_response(
                    &resp.response,
                    egui::accesskit::Role::ComboBox,
                    &val_a11y,
                );
            }
            QueryPropKind::Net => {
                let edit = TextEdit::singleline(value).desired_width(90.0);
                let resp = ui.add(edit);
                crate::a11y::label_response(&resp, egui::accesskit::Role::TextInput, &val_a11y);
                if resp.changed() {
                    changed = true;
                }
                let menu = ComboBox::from_id_salt(format!("{id_prefix}_net_pick"))
                    .selected_text("")
                    .width(24.0)
                    .show_ui(ui, |ui| {
                        let nets: Vec<&str> = board
                            .nets
                            .iter()
                            .map(String::as_str)
                            .filter(|n| !n.is_empty())
                            .collect();
                        changed |= net_pick_rows(ui, &nets, value);
                    });
                crate::a11y::label_response(
                    &menu.response,
                    egui::accesskit::Role::ComboBox,
                    &val_a11y,
                );
            }
            QueryPropKind::NetClass => {
                let edit = TextEdit::singleline(value).desired_width(90.0);
                let resp = ui.add(edit);
                crate::a11y::label_response(&resp, egui::accesskit::Role::TextInput, &val_a11y);
                if resp.changed() {
                    changed = true;
                }
                let menu = ComboBox::from_id_salt(format!("{id_prefix}_nc_pick"))
                    .selected_text("")
                    .width(24.0)
                    .show_ui(ui, |ui| {
                        for nc in board.rules.netclasses() {
                            if ui.selectable_label(value == &nc.name, &nc.name).clicked() {
                                *value = nc.name.clone();
                                changed = true;
                            }
                        }
                    });
                crate::a11y::label_response(
                    &menu.response,
                    egui::accesskit::Role::ComboBox,
                    &val_a11y,
                );
            }
            QueryPropKind::Length
            | QueryPropKind::Angle
            | QueryPropKind::Int
            | QueryPropKind::Float
            | QueryPropKind::Area => {
                let err = validate_numeric_value(kind, value);
                let resp = ui
                    .scope(|ui| {
                        if err.is_some() {
                            ui.visuals_mut().widgets.inactive.bg_stroke =
                                Stroke::new(1.0, tokens.fg_negative);
                            ui.visuals_mut().widgets.active.bg_stroke =
                                Stroke::new(1.0, tokens.fg_negative);
                        }
                        ui.add(TextEdit::singleline(value).desired_width(100.0))
                    })
                    .inner;
                crate::a11y::label_response(&resp, egui::accesskit::Role::TextInput, &val_a11y);
                if resp.changed() {
                    changed = true;
                }
                if let Some(msg) = err {
                    ui.label(
                        RichText::new(msg)
                            .font(tokens.text_small.clone())
                            .color(tokens.fg_negative),
                    );
                }
            }
            QueryPropKind::Str => {
                let resp = ui.add(TextEdit::singleline(value).desired_width(120.0));
                crate::a11y::label_response(&resp, egui::accesskit::Role::TextInput, &val_a11y);
                if resp.changed() {
                    changed = true;
                }
            }
        }
        changed
    }
}

/// The net names of a picker's popup, laying out only the rows in view (T3.201): the list grows
/// with the board. `true` when a net was picked into `value`.
fn net_pick_rows(ui: &mut Ui, nets: &[&str], value: &mut String) -> bool {
    let mut changed = false;
    let row_height = ui.spacing().interact_size.y;
    egui::ScrollArea::vertical()
        .id_salt("qb_net_pick_rows")
        .max_height(ui.spacing().combo_height)
        .show_rows(ui, row_height, nets.len(), |ui, range| {
            for &net in &nets[range] {
                if ui.selectable_label(value == net, net).clicked() {
                    *value = net.to_owned();
                    changed = true;
                }
            }
        });
    changed
}

fn validate_numeric_value(kind: QueryPropKind, raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Some(tr!(
            "query-builder-value-required",
            context: "Inline validation error when a numeric query value is empty"
        ));
    }
    match kind {
        QueryPropKind::Length => eval_length_expr(trimmed, 0, LengthUnit::Mm).err(),
        QueryPropKind::Angle => eval_angle_expr(trimmed, 0).err(),
        QueryPropKind::Int => eval_int_expr(trimmed).err(),
        QueryPropKind::Float => eval_float_expr(trimmed).err(),
        QueryPropKind::Area => {
            let probe = format!("Area == {trimmed}");
            RuleExpr::parse_query_located(&probe)
                .err()
                .map(|e| e.message)
        }
        _ => None,
    }
}

impl Panel for QueryBuilderPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!(
            "panel-query-builder-title",
            context: "Title of the Query Builder panel"
        )
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();
        let Some(board) = state.snapshot.as_ref().map(|s| s.board.clone()) else {
            Self::draw_empty_placeholder(ui, &tokens);
            return;
        };

        let save_cmd_registered = state
            .handle
            .dispatcher()
            .and_then(|d| {
                d.as_any()
                    .downcast_ref::<Registry>()
                    .map(|r| r.get("query.save").is_some())
            })
            .unwrap_or(false);

        let filter_handle = state
            .handle
            .dispatcher()
            .and_then(|d| {
                d.as_any()
                    .downcast_ref::<Registry>()
                    .map(|r| r.query_filter())
            });

        egui::ScrollArea::vertical()
            .id_salt("query_builder_scroll")
            .show(ui, |ui| {
                crate::a11y::record_scroll_clip(ui);
                // 1. Builder rows (view of expr_text)
                if self.rows_synced {
                    let mut group_copy = self.group.clone();
                    let before = group_copy.clone();
                    self.draw_group(ui, &tokens, &board, &mut group_copy, "qb_root", true);
                    if group_copy != before {
                        self.set_group(group_copy);
                    }
                } else {
                    let note = tr!(
                        "query-builder-advanced-text-note",
                        context: "Note shown when expression text uses syntax not represented in builder rows"
                    );
                    let note_resp = ui.label(
                        RichText::new(&note)
                            .font(tokens.text_small.clone())
                            .color(tokens.fg_inactive),
                    );
                    crate::a11y::label_response(&note_resp, egui::accesskit::Role::Label, &note);
                }

                ui.add_space(tokens.space_s);

                // 2. Editable expression text (always the truth)
                let expr_label = tr!(
                    "query-builder-expression-label",
                    context: "Label and accessible name for the editable query expression text field"
                );
                ui.label(
                    RichText::new(&expr_label)
                        .font(tokens.text_small.clone())
                        .color(tokens.fg_inactive),
                );
                let expr_w = (ui.available_width() - tokens.space_s).max(120.0);
                let expr_resp = ui
                    .scope(|ui| {
                        if self.parse_error.is_some() {
                            ui.visuals_mut().widgets.inactive.bg_stroke =
                                Stroke::new(1.0, tokens.fg_negative);
                            ui.visuals_mut().widgets.active.bg_stroke =
                                Stroke::new(1.0, tokens.fg_negative);
                        }
                        ui.add(
                            TextEdit::multiline(&mut self.expr_text)
                                .desired_rows(2)
                                .desired_width(expr_w),
                        )
                    })
                    .inner;
                crate::a11y::label_response(
                    &expr_resp,
                    egui::accesskit::Role::TextInput,
                    &expr_label,
                );
                if expr_resp.changed() {
                    self.sync_group_from_text();
                }

                // UIG-098: invalid expression shows fg.negative border and one-line reason below.
                if let Some(err) = &self.parse_error {
                    ui.label(
                        RichText::new(err)
                            .font(tokens.text_small.clone())
                            .color(tokens.fg_negative),
                    );
                }

                ui.add_space(tokens.space_s);

                // 3. Action buttons: Select, Filter, Clear Filter, Save
                let expr_valid = self.parse_error.is_none() && !self.expr_text.trim().is_empty();
                let mut run_select = false;
                let mut run_filter = false;
                let mut run_save = false;

                ui.horizontal_wrapped(|ui| {
                    let select_label = tr!(
                        "query-builder-action-select",
                        context: "Button to select board objects matching the query"
                    );
                    let select_btn = ui.add_enabled(expr_valid, egui::Button::new(&select_label));
                    crate::a11y::label_response(
                        &select_btn,
                        egui::accesskit::Role::Button,
                        &select_label,
                    );
                    if select_btn.clicked() {
                        run_select = true;
                    }

                    let filter_label = tr!(
                        "query-builder-action-filter",
                        context: "Button to filter board objects using the query"
                    );
                    let filter_btn = ui.add_enabled(expr_valid, egui::Button::new(&filter_label));
                    crate::a11y::label_response(
                        &filter_btn,
                        egui::accesskit::Role::Button,
                        &filter_label,
                    );
                    if filter_btn.clicked() {
                        run_filter = true;
                    }

                    if let Some(fh) = &filter_handle
                        && fh.get().is_some()
                    {
                        let clear_label = tr!(
                            "query-builder-action-clear-filter",
                            context: "Button to clear the active query filter"
                        );
                        let clear_btn = ui.button(&clear_label);
                        crate::a11y::label_response(
                            &clear_btn,
                            egui::accesskit::Role::Button,
                            &clear_label,
                        );
                        if clear_btn.clicked() {
                            fh.clear();
                        }
                    }

                    let save_label = tr!(
                        "query-builder-action-save",
                        context: "Button to save the current query expression"
                    );
                    let save_enabled = expr_valid && save_cmd_registered;
                    let save_btn = ui.add_enabled(save_enabled, egui::Button::new(&save_label));
                    crate::a11y::label_response(
                        &save_btn,
                        egui::accesskit::Role::Button,
                        &save_label,
                    );
                    if !save_cmd_registered {
                        save_btn.on_disabled_hover_text(tr!(
                            "query-builder-save-unavailable",
                            context: "Disabled reason when query.save command is not registered yet"
                        ));
                    } else if save_btn.clicked() {
                        run_save = true;
                    }
                });

                if save_cmd_registered {
                    ui.horizontal_wrapped(|ui| {
                        let name_label = tr!(
                            "query-builder-save-name-label",
                            context: "Label for saved query name field"
                        );
                        ui.label(
                            RichText::new(&name_label)
                                .font(tokens.text_small.clone())
                                .color(tokens.fg_inactive),
                        );
                        let field_w = 140.0_f32.min(ui.available_width().max(48.0));
                        let name_resp = ui.add(TextEdit::singleline(&mut self.save_name).desired_width(field_w));
                        crate::a11y::label_response(
                            &name_resp,
                            egui::accesskit::Role::TextInput,
                            &name_label,
                        );
                    });
                }

                if run_select {
                    let expr = self.expr_text.trim().to_owned();
                    self.record_history(&expr);
                    state.send_command("select.query", Params::new().text("expr", &expr));
                }
                if run_filter {
                    let expr = self.expr_text.trim().to_owned();
                    self.record_history(&expr);
                    state.send_command("filter.query", Params::new().text("expr", &expr));
                }
                if run_save && !self.save_name.trim().is_empty() {
                    let expr = self.expr_text.trim().to_owned();
                    let name = self.save_name.trim().to_owned();
                    state.send_command(
                        "query.save",
                        Params::new().text("name", &name).text("expr", &expr),
                    );
                }

                ui.add_space(tokens.space_m);
                ui.separator();
                ui.add_space(tokens.space_s);

                // 4. History list
                ui.label(
                    RichText::new(tr!(
                        "query-builder-history-heading",
                        context: "Heading for the query history list in the Query panel"
                    ))
                    .font(tokens.text_small.clone())
                    .color(tokens.fg_inactive),
                );
                ui.add_space(tokens.space_s * 0.5);

                if self.history.is_empty() {
                    let empty_hist = tr!(
                        "query-builder-history-empty",
                        context: "Placeholder when no queries have been run yet"
                    );
                    let resp = ui.label(
                        RichText::new(&empty_hist)
                            .font(tokens.text_body.clone())
                            .color(tokens.fg_inactive),
                    );
                    crate::a11y::label_response(&resp, egui::accesskit::Role::Label, &empty_hist);
                } else {
                    let mut picked: Option<String> = None;
                    for item in &self.history {
                        let resp = ui.selectable_label(self.expr_text.trim() == item, item);
                        crate::a11y::label_response(&resp, egui::accesskit::Role::Button, item);
                        if resp.clicked() {
                            picked = Some(item.clone());
                        }
                    }
                    if let Some(expr) = picked {
                        self.set_expr_text(expr);
                    }
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Infrastructure test, no requirement (T3.201: the net picker of a large board lays out only
    // the rows in view).
    #[test]
    fn net_picker_lays_out_visible_rows_only() {
        let names: Vec<String> = (0..20_000).map(|i| format!("N{i}")).collect();
        let nets: Vec<&str> = names.iter().map(String::as_str).collect();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut value = String::new();
        let out = ctx.run_ui(egui::RawInput::default(), |ui| {
            net_pick_rows(ui, &nets, &mut value);
        });
        let nodes = out.platform_output.accesskit_update.expect("accesskit").nodes.len();
        assert!((3..100).contains(&nodes), "the net picker laid out {nodes} widgets");
    }
}
