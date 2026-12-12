//! Tool options bar controller and renderer (T2.102, ARCH_UI_006, ARCH_UI_002, UIG-012).
//!
//! Renders the active tool's `options()` schema using the generic form field controls,
//! and dispatches committed edits as `Input::Value` events to the active tool.

use std::collections::BTreeMap;
use std::sync::Arc;

use egui::{Rect, RichText, Ui};
use ticad_core::Snapshot;
use ticad_edit::params::{ParamSpec, ParamType, bind};
use ticad_edit::tool::Input;
use ticad_edit::units::DisplayUnits;
use ticad_engine::command::{Params, Value};
use ticad_model::numeric::{LengthUnit, UDEG_PER_DEG};

use crate::app::ShellState;
use crate::tokens::Tokens;
use crate::widgets::FormField;
use crate::widgets::fields::{FieldKind, FieldState, FieldValue, render_field};

/// Per-frame state for the active tool's option controls in the tool options bar.
#[derive(Clone, Debug, Default)]
pub struct ToolOptionsState {
    active_tool_id: Option<String>,
    fields: BTreeMap<String, FieldState>,
    values: BTreeMap<String, Value>,
    last_defaults: BTreeMap<String, Option<Value>>,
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

    /// Render `schema` controls horizontally and return `(name, value)` pairs committed this frame.
    fn render_schema(
        &mut self,
        ui: &mut Ui,
        tool_id: &str,
        specs: &[ParamSpec],
        unit: LengthUnit,
        tokens: &Tokens,
    ) -> Vec<(String, Value)> {
        self.sync_tool(tool_id);
        let display_units = DisplayUnits::new(unit, 6);
        let mut edits = Vec::new();

        ui.horizontal(|ui| {
            let control_h = ui.available_height().min(tokens.control).max(1.0);
            let mut bar_tokens = tokens.clone();
            bar_tokens.control = control_h;
            ui.spacing_mut().item_spacing.x = tokens.space_m;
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

                let current = self.values.get(&spec.name).or(spec.default.as_ref());
                let (kind, value) = field_from_spec(spec, current, unit);

                let label_resp = ui.label(
                    RichText::new(&spec.name)
                        .font(tokens.text_body.clone())
                        .color(tokens.fg_text),
                );
                crate::a11y::label_response(&label_resp, egui::accesskit::Role::Label, &spec.name);
                if !spec.doc.is_empty() {
                    label_resp.on_hover_text(&spec.doc);
                }

                let field_w = field_width(&kind, tokens);
                let form_field = FormField::new(&spec.name, &spec.name, kind, value);
                let field_state = self.fields.entry(spec.name.clone()).or_default();

                let committed = ui
                    .allocate_ui(egui::vec2(field_w, control_h), |ui| {
                        render_field(ui, tool_id, &form_field, field_state, &bar_tokens)
                    })
                    .inner;

                if let Some(text) = committed {
                    let mut given = Params::new();
                    given.0.insert(spec.name.clone(), Value::Text(text));
                    if let Ok(bound) = bind(
                        "tool.options",
                        std::slice::from_ref(spec),
                        &given,
                        &display_units,
                    ) && let Some(val) = bound.0.get(&spec.name).cloned()
                    {
                        self.values.insert(spec.name.clone(), val.clone());
                        edits.push((spec.name.clone(), val));
                    }
                }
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
    if schema.is_empty() {
        state.tool_options.sync_tool(&tool_id);
        return;
    }

    let unit = state.editor.display_unit();
    let tokens = state.ui_tokens.clone();
    let edits = state
        .tool_options
        .render_schema(ui, &tool_id, &schema.options, unit, &tokens);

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

fn field_from_spec(
    spec: &ParamSpec,
    current: Option<&Value>,
    unit: LengthUnit,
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
            (FieldKind::Text, FieldValue::Text(s))
        }
    }
}
