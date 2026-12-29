//! Tool options bar controller and renderer (T2.102, ARCH_UI_006, ARCH_UI_002, UIG-012).
//!
//! Renders the active tool's `options()` schema using the generic form field controls,
//! and dispatches committed edits as `Input::Value` events to the active tool.

use std::collections::BTreeMap;
use std::sync::Arc;

use egui::{Rect, RichText, Ui};
use ticad_core::Snapshot;
use ticad_edit::params::{ParamSpec, ParamType, bind};
use ticad_edit::tool::{Input, OptionRange};
use ticad_edit::units::DisplayUnits;
use ticad_engine::command::{Params, Value};
use ticad_model::numeric::{LengthUnit, UDEG_PER_DEG};

use crate::app::ShellState;
use crate::tokens::Tokens;
use crate::tr;
use crate::widgets::FormField;
use crate::widgets::fields::{FieldKind, FieldState, FieldValue, format_length_field, render_field};

/// Per-frame state for the active tool's option controls in the tool options bar.
#[derive(Clone, Debug, Default)]
pub struct ToolOptionsState {
    active_tool_id: Option<String>,
    fields: BTreeMap<String, FieldState>,
    values: BTreeMap<String, Value>,
    last_defaults: BTreeMap<String, Option<Value>>,
    ranges: Vec<OptionRange>,
}

impl ToolOptionsState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Clear all cached field state when no tool is active.
    pub fn clear(&mut self) {
        if self.active_tool_id.is_some() {
            self.active_tool_id = None;
            self.fields.clear();
            self.values.clear();
            self.last_defaults.clear();
        }
    }

    /// Reset cached field state if the active tool changed.
    pub fn sync_tool(&mut self, tool_id: &str) {
        if self.active_tool_id.as_deref() != Some(tool_id) {
            self.active_tool_id = Some(tool_id.to_owned());
            self.fields.clear();
            self.values.clear();
            self.last_defaults.clear();
        }
    }

    /// Last rendered screen rectangle of option `name`, if visible.
    pub fn field_rect(&self, name: &str) -> Option<Rect> {
        self.fields.get(name).and_then(FieldState::rect)
    }

    /// Why the field `name` shows no valid value, if it does not.
    pub fn field_error(&self, name: &str) -> Option<&str> {
        self.fields.get(name).and_then(FieldState::error)
    }

    /// The label of an option, with its range when it has one.
    fn title(&self, tool_id: &str, name: &str, unit: LengthUnit) -> String {
        let title = option_label(tool_id, name);
        match self.ranges.iter().find(|r| r.name == name) {
            Some(r) => tr!(
                "tool-opt-with-range",
                label = title.as_str(),
                range = range_text(r, unit).as_str()
            ),
            None => title,
        }
    }

    /// Sync cached defaults for all `specs` so overflowed options retain valid values.
    fn sync_defaults(&mut self, specs: &[ParamSpec]) {
        // An option that has gone takes its draft and error with it.
        let listed = |name: &String| specs.iter().any(|s| &s.name == name);
        self.fields.retain(|name, _| listed(name));
        self.values.retain(|name, _| listed(name));
        self.last_defaults.retain(|name, _| listed(name));
        for spec in specs {
            let default_changed = self.last_defaults.get(&spec.name) != Some(&spec.default);
            if default_changed {
                self.last_defaults
                    .insert(spec.name.clone(), spec.default.clone());
                if let Some(val) = &spec.default {
                    self.values.insert(spec.name.clone(), val.clone());
                } else {
                    self.values.remove(&spec.name);
                }
            }
        }
    }

    /// Render a single option (label + field) and return `(name, value)` if committed.
    #[allow(clippy::too_many_arguments)]
    fn render_option(
        &mut self,
        ui: &mut Ui,
        tool_id: &str,
        spec: &ParamSpec,
        unit: LengthUnit,
        snapshot: Option<&Snapshot>,
        tokens: &Tokens,
        bar_tokens: &Tokens,
        control_h: f32,
        display_units: &DisplayUnits,
    ) -> Option<(String, Value)> {
        let current = self.values.get(&spec.name).or(spec.default.as_ref());
        let current_length = match current {
            Some(Value::Length(nm)) => Some(*nm),
            _ => None,
        };
        let (kind, value) = field_from_spec(spec, current, unit, snapshot);
        let title = self.title(tool_id, &spec.name, unit);

        let label_resp = ui.label(
            RichText::new(&title)
                .font(tokens.text_body.clone())
                .color(tokens.fg_text),
        );
        crate::a11y::label_response(&label_resp, egui::accesskit::Role::Label, &title);
        if !spec.doc.is_empty() {
            label_resp.on_hover_text(&spec.doc);
        }

        let field_w = field_width(&kind, tokens);
        let form_field = FormField::new(&spec.name, &title, kind, value);
        let field_state = self.fields.entry(spec.name.clone()).or_default();

        let committed = ui
            .allocate_ui(egui::vec2(field_w, control_h), |ui| {
                render_field(ui, tool_id, &form_field, field_state, bar_tokens)
            })
            .inner;

        if let Some(text) = committed {
            let text = if uses_text_token(&spec.name) {
                canonical_text_token(&text)
            } else {
                text
            };
            let mut given = Params::new();
            given.0.insert(spec.name.clone(), Value::Text(text));
            if let Ok(bound) = bind(
                "tool.options",
                std::slice::from_ref(spec),
                &given,
                display_units,
            ) && let Some(val) = bound.0.get(&spec.name).cloned()
            {
                // UIG-098: a value outside the range stays in the field with the reason, and
                // nothing is sent.
                if let (Value::Length(nm), Some(range)) =
                    (&val, self.ranges.iter().find(|r| r.name == spec.name))
                    && (*nm < range.min || range.max.is_some_and(|max| *nm > max))
                    && let Some(field) = self.fields.get_mut(&spec.name)
                {
                    let valid = match current_length {
                        Some(valid) => format_length_field(valid, unit),
                        None => String::new(),
                    };
                    let why = tr!(
                        "tool-opt-out-of-range",
                        range = range_text(range, unit).as_str()
                    );
                    field.reject(valid, why);
                    ui.ctx().request_repaint();
                    return None;
                }
                self.values.insert(spec.name.clone(), val.clone());
                return Some((spec.name.clone(), val));
            }
        }
        None
    }

    /// Render `schema` controls horizontally, moving trailing options into an overflow menu if needed.
    fn render_schema(
        &mut self,
        ui: &mut Ui,
        tool_id: &str,
        specs: &[ParamSpec],
        unit: LengthUnit,
        snapshot: Option<&Snapshot>,
        tokens: &Tokens,
    ) -> Vec<(String, Value)> {
        self.sync_tool(tool_id);
        self.sync_defaults(specs);
        let display_units = DisplayUnits::new(unit, 6);
        let mut edits = Vec::new();

        ui.horizontal(|ui| {
            let control_h = ui.available_height().min(tokens.control).max(1.0);
            let mut bar_tokens = tokens.clone();
            bar_tokens.control = control_h;
            let spacing_x = tokens.space_m;
            ui.spacing_mut().item_spacing.x = spacing_x;

            let avail_w = ui.available_width();
            let item_widths: Vec<f32> = specs
                .iter()
                .map(|spec| {
                    let current = self.values.get(&spec.name).or(spec.default.as_ref());
                    let (kind, _) = field_from_spec(spec, current, unit, snapshot);
                    let title = self.title(tool_id, &spec.name, unit);
                    let label_w = ui.fonts_mut(|f| {
                        f.layout_no_wrap(title, tokens.text_body.clone(), tokens.fg_text)
                            .size()
                            .x
                    });
                    label_w + spacing_x + field_width(&kind, tokens)
                })
                .collect();

            let total_w: f32 = item_widths.iter().sum::<f32>()
                + spacing_x * specs.len().saturating_sub(1) as f32;

            let more_label = tr!(
                "tool-options-more",
                context: "Overflow menu button in the tool options bar"
            );
            let more_arrow_w = 8.0_f32;
            let inline_count = if total_w <= avail_w + 0.5 {
                specs.len()
            } else {
                let more_w = ui.fonts_mut(|f| {
                    f.layout_no_wrap(more_label.clone(), tokens.text_body.clone(), tokens.fg_text)
                        .size()
                        .x
                }) + ui.spacing().item_spacing.x
                    + more_arrow_w
                    + ui.spacing().button_padding.x * 2.0
                    + 4.0;
                let mut used = 0.0_f32;
                let mut count = 0;
                for &w in &item_widths {
                    let next_used = if count == 0 { w } else { used + spacing_x + w };
                    if next_used + spacing_x + more_w <= avail_w {
                        used = next_used;
                        count += 1;
                    } else {
                        break;
                    }
                }
                count
            };

            for spec in &specs[..inline_count] {
                if let Some(edit) = self.render_option(
                    ui,
                    tool_id,
                    spec,
                    unit,
                    snapshot,
                    tokens,
                    &bar_tokens,
                    control_h,
                    &display_units,
                ) {
                    edits.push(edit);
                }
            }

            if inline_count < specs.len() {
                let btn = egui::Button::new((
                    RichText::new(&more_label)
                        .font(tokens.text_body.clone())
                        .color(tokens.fg_text),
                    egui::Atom::custom(
                        egui::IdSalt::new("tool_options_more_arrow"),
                        egui::vec2(more_arrow_w, more_arrow_w),
                    ),
                ));
                let (btn_resp, menu) = egui::containers::menu::MenuButton::from_button(btn).ui(
                    ui,
                    |ui| {
                        ui.spacing_mut().item_spacing.y = tokens.space_s;
                        for spec in &specs[inline_count..] {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = tokens.space_m;
                                if let Some(edit) = self.render_option(
                                    ui,
                                    tool_id,
                                    spec,
                                    unit,
                                    snapshot,
                                    tokens,
                                    tokens,
                                    tokens.control,
                                    &display_units,
                                ) {
                                    edits.push(edit);
                                }
                            });
                        }
                    },
                );
                let arrow_center = egui::pos2(
                    btn_resp.rect.right() - ui.spacing().button_padding.x - more_arrow_w * 0.5,
                    btn_resp.rect.center().y,
                );
                let half_w = 3.5_f32;
                let half_h = 2.5_f32;
                let pts = vec![
                    egui::pos2(arrow_center.x - half_w, arrow_center.y - half_h),
                    egui::pos2(arrow_center.x + half_w, arrow_center.y - half_h),
                    egui::pos2(arrow_center.x, arrow_center.y + half_h),
                ];
                ui.painter().add(egui::Shape::convex_polygon(
                    pts,
                    tokens.fg_text,
                    egui::Stroke::NONE,
                ));
                crate::a11y::label_response(
                    &btn_resp,
                    egui::accesskit::Role::Button,
                    &more_label,
                );
                crate::a11y::label_menu_button(&btn_resp, menu.is_some());
            }
        });

        edits
    }
}

/// Fill the tool options bar from the active tool's `options()` schema (UIG-012).
/// Shows nothing when there is no active tool or its schema is empty.
pub fn show(ui: &mut Ui, state: &mut ShellState) {
    let Some(tool) = state.editor.active_tool() else {
        state.tool_options.clear();
        return;
    };
    let tool_id = tool.id().to_owned();
    let schema = tool.options();
    let ranges = tool.option_ranges();
    state.tool_options.ranges = ranges;
    if schema.is_empty() {
        state.tool_options.sync_tool(&tool_id);
        return;
    }

    let unit = state.editor.display_unit();
    let tokens = state.ui_tokens.clone();
    let snap_ref = state.snapshot.as_deref();
    let edits = state.tool_options.render_schema(
        ui,
        &tool_id,
        &schema.options,
        unit,
        snap_ref,
        &tokens,
    );

    if !edits.is_empty() {
        let snap = state
            .snapshot
            .clone()
            .unwrap_or_else(|| Arc::new(Snapshot::new(0, Arc::new(ticad_model::Board::new()))));
        for (name, value) in edits {
            let step = state.editor.on_input(&Input::Value { name, value }, &snap);
            state.sync_tool_back_handler();
            for cmd in step.commands {
                state.send_command(&cmd.id, cmd.params);
            }
        }
    }
}

fn field_width(kind: &FieldKind, tokens: &Tokens) -> f32 {
    match kind {
        FieldKind::Check => tokens.control,
        FieldKind::Length { .. }
        | FieldKind::Angle { .. }
        | FieldKind::Int
        | FieldKind::Float { .. } => tokens.control * 3.5,
        _ => tokens.control * 4.5,
    }
}

fn option_label(tool_id: &str, name: &str) -> String {
    match (tool_id, name) {
        ("route", "width") => tr!("tool-opt-route-width", context: "Tool option: Track width"),
        ("route", "pair") => tr!("tool-opt-route-pair", context: "Tool option: route a differential pair"),
        ("route", "single_leg") => tr!("tool-opt-route-single-leg", context: "Tool option: route one leg of a differential pair alone"),
        (_, "width") => tr!("tool-opt-width", context: "Tool option: Width"),
        ("sketch_route", "tolerance") => {
            tr!("tool-opt-sketch-tolerance", context: "Tool option: how far tracks may stray from the sketch")
        }
        ("sketch_route", "connections") => {
            tr!("tool-opt-sketch-connections", context: "Tool option: the connections to route along the sketch")
        }
        ("wire_bond", "diameter") => {
            tr!("tool-opt-bond-diameter", context: "Tool option: bond wire diameter")
        }
        ("wire_bond", "material") => {
            tr!("tool-opt-bond-material", context: "Tool option: bond wire material")
        }
        ("wire_bond", "loop") => {
            tr!("tool-opt-bond-loop", context: "Tool option: bond wire loop profile")
        }
        (_, "pair_width") => tr!("tool-opt-pair-width", context: "Tool option: pair track width"),
        (_, "pair_gap") => tr!("tool-opt-pair-gap", context: "Tool option: pair gap"),
        (_, "pair_via_gap") => {
            tr!("tool-opt-pair-via-gap", context: "Tool option: gap between the vias of a pair")
        }
        (_, "via_size") => tr!("tool-opt-via-size", context: "Tool option: Via size"),
        (_, "layer_pair") => tr!("tool-opt-layer-pair", context: "Tool option: Layer pair"),
        (_, "mode") => tr!("tool-opt-mode", context: "Tool option: Mode"),
        (_, "corner") => tr!("tool-opt-corner", context: "Tool option: Corner style"),
        (_, "posture") => tr!("tool-opt-posture", context: "Tool option: Posture"),
        (_, "shove_vias") => tr!("tool-opt-shove-vias", context: "Tool option: Shove vias"),
        (_, "free_angle_modifier") => tr!(
            "tool-opt-free-angle-modifier",
            context: "Tool option: Free-angle modifier"
        ),
        (_, "free_angle") => tr!("tool-opt-free-angle", context: "Tool option: Free angle"),
        ("drag", "coupled") => tr!("tool-opt-drag-coupled", context: "Tool option: drag both legs of a differential pair together"),
        (_, "arc") => tr!("tool-opt-arc", context: "Tool option: Arc"),
        (_, "pick_radius") => tr!("tool-opt-pick-radius", context: "Tool option: Pick radius"),
        (_, "pick_anchor") => tr!("tool-opt-pick-anchor", context: "Tool option: Pick anchor"),
        (_, "move_each") => tr!("tool-opt-move-each", context: "Tool option: Move each"),
        (_, "shape") => tr!("tool-opt-shape", context: "Tool option: Shape"),
        (_, "target") => tr!("tool-opt-target", context: "Tool option: Target"),
        (_, "layer") => tr!("tool-opt-layer", context: "Tool option: Layer"),
        (_, "net") => tr!("tool-opt-net", context: "Tool option: Net"),
        (_, "layers") => tr!("tool-opt-layers", context: "Tool option: Layers"),
        (_, "settings") => tr!("tool-opt-settings", context: "Tool option: Settings"),
        _ => title_case_key(name),
    }
}

/// A range as the options bar states it, in the display unit.
fn range_text(range: &OptionRange, unit: LengthUnit) -> String {
    let min = format_length_field(range.min, unit);
    match range.max {
        Some(max) => tr!(
            "tool-opt-range",
            min = min.as_str(),
            max = format_length_field(max, unit).as_str()
        ),
        None => tr!("tool-opt-range-min", min = min.as_str()),
    }
}

fn title_case_key(name: &str) -> String {
    let replaced = name.replace('_', " ");
    let mut chars = replaced.chars();
    match chars.next() {
        None => String::new(),
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
    }
}

pub fn choice_label(choice: &str) -> String {
    match choice {
        "reject" => tr!("tool-choice-reject", context: "Tool choice: Reject"),
        "stop" => tr!("tool-choice-stop", context: "Tool choice: Stop"),
        "ignore" => tr!("tool-choice-ignore", context: "Tool choice: Ignore"),
        "walkaround" => tr!("tool-choice-walkaround", context: "Tool choice: Walkaround"),
        "shove" => tr!("tool-choice-shove", context: "Tool choice: Shove"),
        "hug" => tr!("tool-choice-hug", context: "Tool choice: Hug"),
        "45" => tr!("tool-choice-45", context: "Tool choice: 45 degrees"),
        "90" => tr!("tool-choice-90", context: "Tool choice: 90 degrees"),
        "any" => tr!("tool-choice-any", context: "Tool choice: Any angle"),
        "arc45" => tr!("tool-choice-arc45", context: "Tool choice: Arc 45 degrees"),
        "arc90" => tr!("tool-choice-arc90", context: "Tool choice: Arc 90 degrees"),
        "auto" => tr!("tool-choice-auto", context: "Tool choice: Auto"),
        "diagonal_first" => {
            tr!("tool-choice-diagonal-first", context: "Tool choice: Diagonal first")
        }
        "straight_first" => {
            tr!("tool-choice-straight-first", context: "Tool choice: Straight first")
        }
        "free" => tr!("tool-choice-free", context: "Tool choice: Free"),
        "off" => tr!("tool-choice-off", context: "Tool choice: Off"),
        "low" => tr!("tool-choice-low", context: "Tool choice: Low"),
        "medium" => tr!("tool-choice-medium", context: "Tool choice: Medium"),
        "high" => tr!("tool-choice-high", context: "Tool choice: High"),
        "push" => tr!("tool-choice-push", context: "Tool choice: Push"),
        "avoid" => tr!("tool-choice-avoid", context: "Tool choice: Avoid"),
        "ctrl" => tr!("tool-choice-ctrl", context: "Tool choice: Ctrl"),
        "shift" => tr!("tool-choice-shift", context: "Tool choice: Shift"),
        "ctrl+shift" => tr!("tool-choice-ctrl-shift", context: "Tool choice: Ctrl+Shift"),
        "none" => tr!("tool-choice-none", context: "Tool choice: None"),
        "rule" => tr!("tool-choice-rule", context: "Tool choice: Rule"),
        "line" => tr!("tool-choice-line", context: "Tool choice: Line"),
        "arc" => tr!("tool-choice-arc", context: "Tool choice: Arc"),
        "circle" => tr!("tool-choice-circle", context: "Tool choice: Circle"),
        "rect" => tr!("tool-choice-rect", context: "Tool choice: Rectangle"),
        "polygon" => tr!("tool-choice-polygon", context: "Tool choice: Polygon"),
        "bezier" => tr!("tool-choice-bezier", context: "Tool choice: Bezier"),
        "graphic" => tr!("tool-choice-graphic", context: "Tool choice: Graphic"),
        "zone" => tr!("tool-choice-zone", context: "Tool choice: Zone"),
        "rule_area" => tr!("tool-choice-rule-area", context: "Tool choice: Rule area"),
        "point" => tr!("tool-choice-point", context: "Tool choice: Point"),
        "object" => tr!("tool-choice-object", context: "Tool choice: Object"),
        other => other.to_owned(),
    }
}

pub(crate) fn uses_text_token(param_name: &str) -> bool {
    matches!(param_name, "width" | "via_size" | "via" | "layer_pair")
}

pub(crate) fn display_text_token(s: &str) -> String {
    match s.trim() {
        "rule" => choice_label("rule"),
        "none" => choice_label("none"),
        _ => s.to_owned(),
    }
}

pub(crate) fn canonical_text_token(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed == choice_label("rule") {
        "rule".to_owned()
    } else if trimmed == choice_label("none") {
        "none".to_owned()
    } else {
        s.to_owned()
    }
}

fn field_from_spec(
    spec: &ParamSpec,
    current: Option<&Value>,
    unit: LengthUnit,
    snapshot: Option<&Snapshot>,
) -> (FieldKind, FieldValue) {
    match spec.ty {
        ParamType::Bool => {
            let b = matches!(current, Some(Value::Bool(true)));
            (FieldKind::Check, FieldValue::Bool(b))
        }
        ParamType::Int => {
            let v = match current {
                Some(Value::Int(i)) => *i,
                _ => 0,
            };
            (FieldKind::Int, FieldValue::Int(v))
        }
        ParamType::Num => {
            let v = match current {
                Some(Value::Num(n)) => *n,
                Some(Value::Int(i)) => *i as f64,
                _ => 0.0,
            };
            (FieldKind::Float { optional: false }, FieldValue::Float(v))
        }
        ParamType::Length => {
            let nm = match current {
                Some(Value::Length(nm)) => *nm,
                _ => 0,
            };
            (
                FieldKind::Length {
                    unit,
                    optional: false,
                },
                FieldValue::Length(nm),
            )
        }
        ParamType::Angle => {
            let deg = match current {
                Some(Value::Angle(d)) => *d,
                Some(Value::Num(d)) => *d,
                Some(Value::Int(i)) => *i as f64,
                _ => 0.0,
            };
            let udeg = (deg * UDEG_PER_DEG as f64).round() as i64;
            (
                FieldKind::Angle { optional: false },
                FieldValue::Angle(udeg),
            )
        }
        ParamType::Text | ParamType::TextList | ParamType::NumList | ParamType::PointList => {
            let s = match current {
                Some(Value::Text(t)) => t.clone(),
                _ => String::new(),
            };
            if !spec.choices.is_empty() {
                let options = spec
                    .choices
                    .iter()
                    .map(|c| (c.clone(), choice_label(c)))
                    .collect();
                (FieldKind::TranslatedChoice { options }, FieldValue::Text(s))
            } else if spec.name == "layer_pair" {
                let mut options = vec![("none".to_owned(), choice_label("none"))];
                if let Some(snap) = snapshot {
                    for pair in &snap.board.route_layer_pairs.pairs {
                        options.push((pair.name.clone(), pair.name.clone()));
                    }
                }
                let active = snapshot
                    .and_then(|snap| snap.board.route_layer_pairs.active.clone())
                    .unwrap_or_else(|| "none".to_owned());
                (
                    FieldKind::TranslatedChoice { options },
                    FieldValue::Text(active),
                )
            } else if uses_text_token(&spec.name) {
                (FieldKind::Text, FieldValue::Text(display_text_token(&s)))
            } else {
                (FieldKind::Text, FieldValue::Text(s))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticad_model::Board;
    use ticad_model::layerdefs::{NamedLayerPair, RouteLayerPairs};
    use ticad_model::LayerId;

    #[test]
    fn layer_pair_field_reads_active_pair_from_snapshot() {
        let mut board = Board::new();
        board.route_layer_pairs = RouteLayerPairs {
            pairs: vec![NamedLayerPair {
                name: "sig".into(),
                a: LayerId::F_CU,
                b: LayerId::B_CU,
            }],
            active: Some("sig".into()),
        };
        let snap = Snapshot::new(1, Arc::new(board));
        let spec = ParamSpec::optional("layer_pair", ParamType::Text, Value::Text("none".into()));

        let (kind, val) = field_from_spec(
            &spec,
            Some(&Value::Text("none".into())),
            LengthUnit::Mm,
            Some(&snap),
        );
        assert!(matches!(kind, FieldKind::TranslatedChoice { .. }));
        assert_eq!(val, FieldValue::Text("sig".into()));
    }

    #[test]
    fn hug_choice_is_translated() {
        assert_eq!(choice_label("hug"), "Hug");
    }

    #[test]
    fn text_token_mapping_only_applies_to_token_params() {
        assert!(uses_text_token("width"));
        assert!(uses_text_token("via_size"));
        assert!(uses_text_token("via"));
        assert!(uses_text_token("layer_pair"));
        assert!(!uses_text_token("net"));

        let net_spec = ParamSpec::optional("net", ParamType::Text, Value::Text(String::new()));
        let (_, val) = field_from_spec(
            &net_spec,
            Some(&Value::Text("none".into())),
            LengthUnit::Mm,
            None,
        );
        assert_eq!(val, FieldValue::Text("none".into()));

        let width_spec = ParamSpec::optional("width", ParamType::Text, Value::Text("rule".into()));
        let (_, val) = field_from_spec(
            &width_spec,
            Some(&Value::Text("rule".into())),
            LengthUnit::Mm,
            None,
        );
        assert_eq!(val, FieldValue::Text(display_text_token("rule")));
    }
}
