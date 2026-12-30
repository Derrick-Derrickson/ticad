//! Routing Settings panel: schema-driven form over the route tool's option schema,
//! `route.options` command parameters, and router preferences
//! (T2.134, REQ_RTE_044, ARCH_UI_006, UIG-089, UIG-093, UIG-104, UIG-105).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use egui::{Align, CollapsingHeader, Layout, RichText, Ui, Vec2};
use ticad_core::Snapshot;
use ticad_edit::params::{ParamSpec, ParamType, bind};
use ticad_edit::prefs::{PrefType, PrefValue};
use ticad_edit::registry::Registry;
use ticad_edit::tool::Input;
use ticad_edit::units::DisplayUnits;
use ticad_engine::command::{Params, Value};
use ticad_model::numeric::{LengthUnit, UDEG_PER_DEG};

use crate::app::{Shell, ShellState};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tokens::Tokens;
use crate::tr;
use crate::widgets::FormField;
use crate::widgets::fields::{FieldKind, FieldState, FieldValue, render_field};

/// Stable panel identifier used in saved layouts and `panel.show route_settings` (UIG-021).
pub const PANEL_ID: &str = "route_settings";

const PANEL_SALT: &str = "route_settings_panel";
const LABEL_WIDTH: f32 = 150.0;

/// Canonical options required by REQ_RTE_044 in display order.
const BEHAVIOUR_OPTIONS: [&str; 6] = [
    "mode",
    "shove_vias",
    "loop_removal",
    "pad_optimisation",
    "snapping",
    "optimiser",
];

/// Secondary routing geometry/sizing options from `route.options` (collapsed by default per UIG-104).
const GEOMETRY_OPTIONS: [&str; 6] = [
    "corner",
    "posture",
    "width",
    "via",
    "arc_radius",
    "neck_down",
];

/// MCP/auto-route parameters on `route.options` that are not interactive routing settings.
const NON_INTERACTIVE_OPTIONS: [&str; 6] = [
    "images",
    "image_tokens",
    "image_size",
    "terse",
    "terse_px",
    "auto_layers",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OptionSource {
    ToolAndCommand,
    ToolOnly,
    CommandOnly,
    PrefOnly,
    Unregistered,
}

#[derive(Clone, Debug)]
struct PrefOptionEntry {
    path: String,
    spec: ParamSpec,
    value: PrefValue,
    choices: Option<Vec<String>>,
}

#[derive(Clone, Debug)]
struct ResolvedOption {
    name: String,
    title: String,
    spec: ParamSpec,
    kind: FieldKind,
    value: FieldValue,
    default_value: Value,
    source: OptionSource,
    pref_path: Option<String>,
    disabled_reason: Option<String>,
}

/// Dockable Routing Settings panel (UIG-089).
pub struct RouteSettingsPanel {
    field_states: BTreeMap<String, FieldState>,
    tool_values: BTreeMap<String, Value>,
    pending_engine_edits: BTreeMap<String, Value>,
    last_defaults: BTreeMap<String, Option<Value>>,
    last_edited_field: Option<String>,
    last_error: Option<String>,
}

impl Default for RouteSettingsPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl RouteSettingsPanel {
    pub fn new() -> Self {
        Self {
            field_states: BTreeMap::new(),
            tool_values: BTreeMap::new(),
            pending_engine_edits: BTreeMap::new(),
            last_defaults: BTreeMap::new(),
            last_edited_field: None,
            last_error: None,
        }
    }

    /// Default placement: hidden on the trailing dock edge until opened or routing starts.
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Trailing)
    }

    /// Register the Routing Settings panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    fn collect_options(&mut self, state: &ShellState) -> Vec<ResolvedOption> {
        let unit = active_unit(state);

        // 1. Active route tool schema (if `route` tool is active).
        let tool_specs: Vec<ParamSpec> = state
            .editor
            .active_tool()
            .filter(|t| t.id() == "route")
            .map(|t| t.options().options)
            .unwrap_or_default();
        let tool_map: BTreeMap<String, ParamSpec> = tool_specs
            .iter()
            .map(|s| (s.name.clone(), s.clone()))
            .collect();

        // 2. `route.options` command schema from the registry.
        let cmd_specs: Vec<ParamSpec> = state
            .handle
            .dispatcher()
            .and_then(|d| {
                d.as_any()
                    .downcast_ref::<Registry>()
                    .and_then(|r| r.get("route.options").map(|c| c.params.clone()))
            })
            .unwrap_or_default();
        let cmd_map: BTreeMap<String, ParamSpec> = cmd_specs
            .iter()
            .map(|s| (s.name.clone(), s.clone()))
            .collect();

        // 3. Router preferences from `PrefsHandle` (page Routing/Router or path `router.*`).
        let mut pref_entries: BTreeMap<String, PrefOptionEntry> = BTreeMap::new();
        if let Some(prefs) = &state.prefs_handle {
            let (schema, vals) = prefs.snapshot();
            for def in schema.iter() {
                let is_router_pref = def.path.starts_with("router.")
                    || def.page.eq_ignore_ascii_case("Routing")
                    || def.page.eq_ignore_ascii_case("Router");
                if !is_router_pref {
                    continue;
                }
                let short_name = def
                    .path
                    .strip_prefix("router.")
                    .unwrap_or(&def.path)
                    .to_owned();
                let current_pref = vals.get(&def.path).unwrap_or(&def.default).clone();
                let (spec, choices) =
                    param_spec_from_pref(&short_name, &def.ty, &def.default, &def.description);
                pref_entries.insert(
                    short_name,
                    PrefOptionEntry {
                        path: def.path.clone(),
                        spec,
                        value: current_pref,
                        choices,
                    },
                );
            }
        }

        // Order: canonical behaviour options, geometry options, then any additional tool/pref options.
        let mut ordered_names: Vec<String> = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();

        for name in BEHAVIOUR_OPTIONS.iter().chain(GEOMETRY_OPTIONS.iter()) {
            if seen.insert((*name).to_owned()) {
                ordered_names.push((*name).to_owned());
            }
        }
        // A pair route's dimensions are shown in the tool options bar alone (UIG-012).
        for spec in tool_specs.iter().filter(|s| !s.name.starts_with("pair_")) {
            if seen.insert(spec.name.clone()) {
                ordered_names.push(spec.name.clone());
            }
        }
        for name in pref_entries.keys() {
            if seen.insert(name.clone()) {
                ordered_names.push(name.clone());
            }
        }
        for spec in &cmd_specs {
            if !NON_INTERACTIVE_OPTIONS.contains(&spec.name.as_str())
                && seen.insert(spec.name.clone())
            {
                ordered_names.push(spec.name.clone());
            }
        }

        let engine_settings = state.handle.route_settings();
        let mut out = Vec::with_capacity(ordered_names.len());
        for name in ordered_names {
            let tool_spec = tool_map.get(&name);
            let cmd_spec = cmd_map.get(&name);
            let pref_entry = pref_entries.get(&name);

            let is_canonical = BEHAVIOUR_OPTIONS.contains(&name.as_str());
            if tool_spec.is_none() && cmd_spec.is_none() && pref_entry.is_none() && !is_canonical {
                continue;
            }

            let source = match (tool_spec.is_some(), cmd_spec.is_some(), pref_entry.is_some()) {
                (true, true, _) => OptionSource::ToolAndCommand,
                (true, false, _) => OptionSource::ToolOnly,
                (false, true, _) => OptionSource::CommandOnly,
                (false, false, true) => OptionSource::PrefOnly,
                (false, false, false) => OptionSource::Unregistered,
            };

            let spec = if let Some(s) = tool_spec {
                s.clone()
            } else if let Some(s) = cmd_spec {
                s.clone()
            } else if let Some(entry) = pref_entry {
                entry.spec.clone()
            } else {
                fallback_spec(&name)
            };

            let default_val = spec
                .default
                .clone()
                .unwrap_or_else(|| fallback_default_value(&name, spec.ty));

            // Clear any cached tool-only edit when the schema default changes (e.g. a new tool is pushed).
            let default_key = Some(default_val.clone());
            if self.last_defaults.get(&name) != Some(&default_key) {
                self.last_defaults.insert(name.clone(), default_key);
                self.tool_values.remove(&name);
            }

            let current_val = if let Some(v) = self.pending_engine_edits.get(&name) {
                v.clone()
            } else if cmd_spec.is_some()
                && let Some(v) = engine_value(&engine_settings, &name)
            {
                v
            } else if let Some(entry) = pref_entry {
                value_from_pref(&entry.value)
            } else if let Some(v) = self.tool_values.get(&name) {
                v.clone()
            } else {
                default_val.clone()
            };

            let choices = pref_entry
                .and_then(|e| e.choices.clone())
                .or_else(|| extract_doc_choices(&spec.doc));
            let (kind, field_val) = field_from_spec(&spec, &current_val, choices, unit);

            let disabled_reason = if source == OptionSource::Unregistered {
                Some(tr!(
                    "route-settings-disabled-reason",
                    context: "Tooltip explaining why an unregistered routing option is disabled"
                ))
            } else {
                None
            };

            out.push(ResolvedOption {
                title: option_title(&name),
                name,
                spec,
                kind,
                value: field_val,
                default_value: default_val,
                source,
                pref_path: pref_entry.map(|e| e.path.clone()),
                disabled_reason,
            });
        }

        out
    }

    fn render_section(
        &mut self,
        ui: &mut Ui,
        title: &str,
        default_open: bool,
        options: &[&ResolvedOption],
        tokens: &Tokens,
    ) -> Vec<(String, String)> {
        let mut edits = Vec::new();
        if options.is_empty() {
            return edits;
        }

        let header = RichText::new(title)
            .font(tokens.text_heading.clone())
            .color(tokens.fg_text);

        CollapsingHeader::new(header)
            .id_salt((PANEL_SALT, title))
            .default_open(default_open)
            .show(ui, |ui| {
                ui.add_space(tokens.space_s);
                ui.spacing_mut().item_spacing.y = tokens.space_s;
                let avail_w = ui.available_width();
                let label_w = LABEL_WIDTH.min((avail_w * 0.45).max(80.0));
                let two_col = avail_w >= label_w + 105.0;
                for opt in options {
                    let label_text = if matches!(opt.kind, FieldKind::Check) {
                        crate::widgets::fields::strip_title_colon(&opt.title)
                    } else if opt.title.ends_with(':')
                        || (opt.title.starts_with('[')
                            && opt.title.ends_with(']')
                            && opt.title.contains(':'))
                    {
                        opt.title.clone()
                    } else {
                        format!("{}:", opt.title)
                    };

                    let mut form_field = FormField::new(
                        &opt.name,
                        opt.title.clone(),
                        opt.kind.clone(),
                        opt.value.clone(),
                    );
                    if !opt.spec.doc.is_empty() {
                        form_field = form_field.with_description(&opt.spec.doc);
                    }

                    let field_state = self.field_states.entry(opt.name.clone()).or_default();
                    let label_color = if opt.disabled_reason.is_some() {
                        tokens.fg_inactive
                    } else {
                        tokens.fg_text
                    };

                    let committed = if two_col {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = tokens.space_s;
                            ui.allocate_ui_with_layout(
                                Vec2::new(label_w, tokens.control),
                                Layout::right_to_left(Align::Center),
                                |ui| {
                                    let lbl = ui.add(
                                        egui::Label::new(
                                            RichText::new(&label_text)
                                                .font(tokens.text_body.clone())
                                                .color(label_color),
                                        )
                                        .wrap(),
                                    );
                                    crate::a11y::label_response(
                                        &lbl,
                                        egui::accesskit::Role::Label,
                                        &label_text,
                                    );
                                    if let Some(reason) = &opt.disabled_reason {
                                        lbl.on_hover_text(reason);
                                    } else if !opt.spec.doc.is_empty() {
                                        lbl.on_hover_text(&opt.spec.doc);
                                    }
                                },
                            );

                            if let Some(reason) = &opt.disabled_reason {
                                let disabled = ui.add_enabled_ui(false, |ui| {
                                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                        render_field(ui, PANEL_SALT, &form_field, field_state, tokens)
                                    });
                                });
                                disabled.response.on_disabled_hover_text(reason);
                                None
                            } else {
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    render_field(ui, PANEL_SALT, &form_field, field_state, tokens)
                                })
                                .inner
                            }
                        })
                        .inner
                    } else if matches!(opt.kind, FieldKind::Check) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = tokens.space_s;
                            let edit = if let Some(reason) = &opt.disabled_reason {
                                let disabled = ui.add_enabled_ui(false, |ui| {
                                    render_field(ui, PANEL_SALT, &form_field, field_state, tokens)
                                });
                                disabled.response.on_disabled_hover_text(reason);
                                None
                            } else {
                                render_field(ui, PANEL_SALT, &form_field, field_state, tokens)
                            };
                            let lbl = ui.add(
                                egui::Label::new(
                                    RichText::new(&label_text)
                                        .font(tokens.text_body.clone())
                                        .color(label_color),
                                )
                                .wrap(),
                            );
                            crate::a11y::label_response(
                                &lbl,
                                egui::accesskit::Role::Label,
                                &label_text,
                            );
                            if let Some(reason) = &opt.disabled_reason {
                                lbl.on_hover_text(reason);
                            } else if !opt.spec.doc.is_empty() {
                                lbl.on_hover_text(&opt.spec.doc);
                            }
                            edit
                        })
                        .inner
                    } else {
                        ui.vertical(|ui| {
                            let lbl = ui.add(
                                egui::Label::new(
                                    RichText::new(&label_text)
                                        .font(tokens.text_body.clone())
                                        .color(label_color),
                                )
                                .wrap(),
                            );
                            crate::a11y::label_response(
                                &lbl,
                                egui::accesskit::Role::Label,
                                &label_text,
                            );
                            if let Some(reason) = &opt.disabled_reason {
                                lbl.on_hover_text(reason);
                            } else if !opt.spec.doc.is_empty() {
                                lbl.on_hover_text(&opt.spec.doc);
                            }
                            ui.add_space(2.0);
                            if let Some(reason) = &opt.disabled_reason {
                                let disabled = ui.add_enabled_ui(false, |ui| {
                                    render_field(ui, PANEL_SALT, &form_field, field_state, tokens)
                                });
                                disabled.response.on_disabled_hover_text(reason);
                                None
                            } else {
                                render_field(ui, PANEL_SALT, &form_field, field_state, tokens)
                            }
                        })
                        .inner
                    };
                    if let Some(text) = committed {
                        let text = if crate::tool_options::uses_text_token(&opt.name) {
                            crate::tool_options::canonical_text_token(&text)
                        } else {
                            text
                        };
                        edits.push((opt.name.clone(), text));
                    }
                }
            });

        edits
    }

    fn apply_edits(
        &mut self,
        state: &mut ShellState,
        resolved: &[ResolvedOption],
        edits: Vec<(String, String)>,
    ) {
        if edits.is_empty() {
            return;
        }
        self.last_error = None;
        let unit = active_unit(state);
        let display_units = DisplayUnits::new(unit, 6);
        let snap = state
            .snapshot
            .clone()
            .unwrap_or_else(|| Arc::new(Snapshot::new(0, Arc::new(ticad_model::Board::new()))));

        let mut route_cmd_params = Params::new();
        let engine_settings = state.handle.route_settings();

        for (name, text) in edits {
            let Some(opt) = resolved.iter().find(|o| o.name == name) else {
                continue;
            };
            let mut given = Params::new();
            given.0.insert(name.clone(), Value::Text(text.clone()));
            let bound = match bind(
                "route.options",
                std::slice::from_ref(&opt.spec),
                &given,
                &display_units,
            ) {
                Ok(b) => b,
                Err(err) => {
                    let msg = err.to_string();
                    self.field_states.entry(name.clone()).or_default().error = Some(msg.clone());
                    self.last_error = Some(msg.clone());
                    state.status.set_transient(msg);
                    continue;
                }
            };
            let Some(val) = bound.0.get(&name).cloned() else {
                continue;
            };
            if let Some(fs) = self.field_states.get_mut(&name) {
                fs.error = None;
            }
            if opt.source == OptionSource::ToolOnly {
                self.tool_values.insert(name.clone(), val.clone());
            }

            // 1. Forward to active route tool if one is active.
            if state.editor.active_tool().is_some_and(|t| t.id() == "route") {
                let step = state
                    .editor
                    .on_input(&Input::Value { name: name.clone(), value: val.clone() }, &snap);
                state.sync_tool_back_handler();
                for cmd in step.commands {
                    if cmd.id == "route.options"
                        && matches!(
                            opt.source,
                            OptionSource::CommandOnly | OptionSource::ToolAndCommand
                        )
                    {
                        continue;
                    }
                    state.send_command(&cmd.id, cmd.params);
                }
            }

            // 2. Include in `route.options` command when registered in `Registry`.
            if matches!(
                opt.source,
                OptionSource::CommandOnly | OptionSource::ToolAndCommand
            ) {
                if engine_value(&engine_settings, &name).is_some() {
                    self.pending_engine_edits.insert(name.clone(), val.clone());
                }
                self.last_edited_field = Some(name.clone());
                route_cmd_params.0.insert(name.clone(), Value::Text(text.clone()));
            }

            // 3. Update router preference if backed by `PrefsHandle`.
            if let (Some(prefs), Some(path)) = (&state.prefs_handle, &opt.pref_path)
                && let Some(pv) = pref_from_value(&val)
            {
                let _ = prefs.set(path, pv);
            }
        }

        if !route_cmd_params.0.is_empty() {
            state.route_options_in_flight += 1;
            state.send_command("route.options", route_cmd_params);
        }
    }

    fn reset_to_defaults(&mut self, state: &mut ShellState, resolved: &[ResolvedOption]) {
        let snap = state
            .snapshot
            .clone()
            .unwrap_or_else(|| Arc::new(Snapshot::new(0, Arc::new(ticad_model::Board::new()))));
        let mut route_cmd_params = Params::new();
        let engine_settings = state.handle.route_settings();
        self.last_error = None;
        self.last_edited_field = None;
        self.tool_values.clear();
        self.pending_engine_edits.clear();

        for opt in resolved {
            if opt.source == OptionSource::Unregistered {
                continue;
            }
            let def = opt.default_value.clone();
            self.field_states.remove(&opt.name);

            if state.editor.active_tool().is_some_and(|t| t.id() == "route") {
                let step = state.editor.on_input(
                    &Input::Value {
                        name: opt.name.clone(),
                        value: def.clone(),
                    },
                    &snap,
                );
                state.sync_tool_back_handler();
                for cmd in step.commands {
                    if cmd.id == "route.options"
                        && matches!(
                            opt.source,
                            OptionSource::CommandOnly | OptionSource::ToolAndCommand
                        )
                    {
                        continue;
                    }
                    state.send_command(&cmd.id, cmd.params);
                }
            }

            if matches!(
                opt.source,
                OptionSource::CommandOnly | OptionSource::ToolAndCommand
            ) {
                if engine_value(&engine_settings, &opt.name).is_some() {
                    self.pending_engine_edits.insert(opt.name.clone(), def.clone());
                }
                route_cmd_params
                    .0
                    .insert(opt.name.clone(), Value::Text(value_to_text(&def)));
            }

            if let (Some(prefs), Some(path)) = (&state.prefs_handle, &opt.pref_path) {
                let _ = prefs.reset(path);
            }
        }

        if !route_cmd_params.0.is_empty() {
            state.route_options_in_flight += 1;
            state.send_command("route.options", route_cmd_params);
        }
    }
}

impl Panel for RouteSettingsPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!(
            "panel-route-settings-title",
            context: "Title of the Routing Settings panel"
        )
    }

    fn ui(&mut self, ui: &mut Ui, state: &mut ShellState) {
        if state.route_options_in_flight == 0 {
            self.pending_engine_edits.clear();
        }
        if let Some(err) = state.last_route_options_error.take() {
            self.last_error = Some(err.clone());
            if let Some(field) = self.last_edited_field.take() {
                self.field_states.entry(field).or_default().error = Some(err);
            }
        }
        let tokens = state.ui_tokens.clone();
        let resolved = self.collect_options(state);

        let behaviour: Vec<&ResolvedOption> = resolved
            .iter()
            .filter(|o| BEHAVIOUR_OPTIONS.contains(&o.name.as_str()))
            .collect();
        let geometry: Vec<&ResolvedOption> = resolved
            .iter()
            .filter(|o| GEOMETRY_OPTIONS.contains(&o.name.as_str()))
            .collect();
        let other: Vec<&ResolvedOption> = resolved
            .iter()
            .filter(|o| {
                !BEHAVIOUR_OPTIONS.contains(&o.name.as_str())
                    && !GEOMETRY_OPTIONS.contains(&o.name.as_str())
            })
            .collect();

        let mut edits = Vec::new();
        let mut reset_clicked = false;

        egui::ScrollArea::vertical()
            .id_salt("route_settings_scroll")
            .show(ui, |ui| {
                crate::a11y::record_scroll_clip(ui);
                let sec_behaviour = tr!(
                    "route-settings-section-behaviour",
                    context: "Section heading for core routing behaviour options"
                );
                edits.extend(self.render_section(ui, &sec_behaviour, true, &behaviour, &tokens));

                if !geometry.is_empty() {
                    ui.add_space(tokens.space_l);
                    let sec_geometry = tr!(
                        "route-settings-section-geometry",
                        context: "Section heading for corner and sizing routing options"
                    );
                    edits.extend(self.render_section(
                        ui,
                        &sec_geometry,
                        false,
                        &geometry,
                        &tokens,
                    ));
                }

                if !other.is_empty() {
                    ui.add_space(tokens.space_l);
                    let sec_other = tr!(
                        "route-settings-section-other",
                        context: "Section heading for additional schema-driven routing options"
                    );
                    edits.extend(self.render_section(ui, &sec_other, false, &other, &tokens));
                }

                ui.add_space(tokens.space_l);
                if let Some(err) = &self.last_error {
                    let err_lbl = ui.label(
                        RichText::new(err)
                            .font(tokens.text_body.clone())
                            .color(tokens.fg_negative),
                    );
                    crate::a11y::label_response(
                        &err_lbl,
                        egui::accesskit::Role::Label,
                        err,
                    );
                    ui.add_space(tokens.space_s);
                }
                ui.horizontal(|ui| {
                    let reset_label = tr!(
                        "route-settings-reset",
                        context: "Button to reset routing settings to defaults"
                    );
                    let btn = ui.button(&reset_label);
                    crate::a11y::label_response(
                        &btn,
                        egui::accesskit::Role::Button,
                        &reset_label,
                    );
                    if btn.clicked() {
                        reset_clicked = true;
                    }
                });
            });

        if reset_clicked {
            self.reset_to_defaults(state, &resolved);
        } else {
            self.apply_edits(state, &resolved, edits);
        }
    }
}

fn active_unit(state: &ShellState) -> LengthUnit {
    state
        .units_handle
        .as_ref()
        .map_or_else(|| state.editor.display_unit(), |u| u.get().unit)
}

fn option_title(name: &str) -> String {
    match name {
        "mode" => tr!("route-settings-opt-mode", context: "Routing setting: Router mode"),
        "pair" => tr!("route-settings-opt-pair", context: "Routing setting: Differential pair"),
        "shove_vias" => tr!(
            "route-settings-opt-shove-vias",
            context: "Routing setting: Via shoving"
        ),
        "loop_removal" => tr!(
            "route-settings-opt-loop-removal",
            context: "Routing setting: Loop removal"
        ),
        "pad_optimisation" => tr!(
            "route-settings-opt-pad-optimisation",
            context: "Routing setting: Pad optimisation"
        ),
        "snapping" => tr!("route-settings-opt-snapping", context: "Routing setting: Snapping"),
        "optimiser" => tr!(
            "route-settings-opt-optimiser",
            context: "Routing setting: Optimisation effort"
        ),
        "corner" => tr!("route-settings-opt-corner", context: "Routing setting: Corner style"),
        "posture" => tr!("route-settings-opt-posture", context: "Routing setting: Posture"),
        "width" => tr!("route-settings-opt-width", context: "Routing setting: Track width"),
        "via" => tr!("route-settings-opt-via", context: "Routing setting: Via size"),
        "arc_radius" => tr!(
            "route-settings-opt-arc-radius",
            context: "Routing setting: Arc radius"
        ),
        "neck_down" => tr!("route-settings-opt-neck-down", context: "Routing setting: Neck-down"),
        "return_via" => tr!("route-settings-opt-return-via", context: "Routing setting: Return vias"),
        "return_via_distance" => tr!(
            "route-settings-opt-return-via-distance",
            context: "Routing setting: Furthest return via from its signal via"
        ),
        "return_via_capacitor" => tr!(
            "route-settings-opt-return-via-capacitor",
            context: "Routing setting: Stitching capacitor footprint"
        ),
        other => other.to_owned(),
    }
}

fn fallback_spec(name: &str) -> ParamSpec {
    match name {
        "shove_vias" | "loop_removal" | "pad_optimisation" | "snapping" | "neck_down" => {
            ParamSpec::optional(name, ParamType::Bool, Value::Bool(true))
        }
        _ => ParamSpec::optional(name, ParamType::Text, Value::Text(String::new())),
    }
}

fn fallback_default_value(name: &str, ty: ParamType) -> Value {
    match name {
        "mode" => Value::Text("reject".into()),
        "optimiser" => Value::Text("medium".into()),
        "corner" => Value::Text("45".into()),
        "posture" => Value::Text("auto".into()),
        "width" | "via" => Value::Text("rule".into()),
        "arc_radius" => Value::Text("auto".into()),
        "return_via_distance" => Value::Text("2mm".into()),
        "return_via_capacitor" => Value::Text("none".into()),
        "shove_vias" | "loop_removal" | "neck_down" | "pad_optimisation" | "snapping" => {
            Value::Bool(true)
        }
        _ => match ty {
            ParamType::Bool => Value::Bool(false),
            ParamType::Int => Value::Int(0),
            ParamType::Num => Value::Num(0.0),
            ParamType::Length => Value::Length(0),
            ParamType::Angle => Value::Angle(0.0),
            _ => Value::Text(String::new()),
        },
    }
}

fn extract_doc_choices(doc: &str) -> Option<Vec<String>> {
    let mut choices = Vec::new();
    let mut rest = doc;
    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('"') else {
            break;
        };
        let token = &after[..end];
        if !token.is_empty()
            && token
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            && !choices.iter().any(|c| c == token)
        {
            choices.push(token.to_owned());
        }
        rest = &after[end + 1..];
    }
    (choices.len() >= 2).then_some(choices)
}

fn field_from_spec(
    spec: &ParamSpec,
    current: &Value,
    choices: Option<Vec<String>>,
    unit: LengthUnit,
) -> (FieldKind, FieldValue) {
    match spec.ty {
        ParamType::Bool => (
            FieldKind::Check,
            FieldValue::Bool(matches!(current, Value::Bool(true))),
        ),
        ParamType::Int => {
            let v = match current {
                Value::Int(i) => *i,
                _ => 0,
            };
            (FieldKind::Int, FieldValue::Int(v))
        }
        ParamType::Num => {
            let v = match current {
                Value::Num(n) => *n,
                Value::Int(i) => *i as f64,
                _ => 0.0,
            };
            (FieldKind::Float { optional: false }, FieldValue::Float(v))
        }
        ParamType::Length => {
            let nm = match current {
                Value::Length(nm) => *nm,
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
                Value::Angle(d) => *d,
                Value::Num(d) => *d,
                Value::Int(i) => *i as f64,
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
                Value::Text(t) => t.clone(),
                _ => String::new(),
            };
            if let Some(options) = choices {
                (
                    FieldKind::TranslatedChoice {
                        options: options
                            .into_iter()
                            .map(|opt| {
                                let disp = crate::tool_options::choice_label(&opt);
                                (opt, disp)
                            })
                            .collect(),
                    },
                    FieldValue::Text(s),
                )
            } else if crate::tool_options::uses_text_token(&spec.name) {
                (
                    FieldKind::Text,
                    FieldValue::Text(crate::tool_options::display_text_token(&s)),
                )
            } else {
                (FieldKind::Text, FieldValue::Text(s))
            }
        }
    }
}

fn param_spec_from_pref(
    name: &str,
    ty: &PrefType,
    default: &PrefValue,
    doc: &str,
) -> (ParamSpec, Option<Vec<String>>) {
    let def_val = value_from_pref(default);
    let (param_ty, choices) = match ty {
        PrefType::Bool => (ParamType::Bool, None),
        PrefType::Int => (ParamType::Int, None),
        PrefType::Float => (ParamType::Num, None),
        PrefType::String | PrefType::StringList => (ParamType::Text, None),
        PrefType::Enum(opts) => (ParamType::Text, Some(opts.clone())),
    };
    (
        ParamSpec::optional(name, param_ty, def_val).doc(doc),
        choices,
    )
}

fn value_from_pref(v: &PrefValue) -> Value {
    match v {
        PrefValue::Bool(b) => Value::Bool(*b),
        PrefValue::Int(i) => Value::Int(*i),
        PrefValue::Float(f) => Value::Num(*f),
        PrefValue::String(s) => Value::Text(s.clone()),
        PrefValue::StringList(list) => Value::Text(list.join(", ")),
    }
}

fn pref_from_value(v: &Value) -> Option<PrefValue> {
    match v {
        Value::Bool(b) => Some(PrefValue::Bool(*b)),
        Value::Int(i) => Some(PrefValue::Int(*i)),
        Value::Num(n) => Some(PrefValue::Float(*n)),
        Value::Text(s) => Some(PrefValue::String(s.clone())),
        _ => None,
    }
}

fn value_to_text(v: &Value) -> String {
    match v {
        Value::Bool(b) => b.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Num(n) => n.to_string(),
        Value::Text(s) => s.clone(),
        Value::Length(nm) => format!("{:.6}mm", *nm as f64 / 1_000_000.0),
        Value::Angle(deg) => deg.to_string(),
    }
}

fn format_mm_num(nm: i64) -> String {
    let s = format!("{:.6}", nm as f64 / 1_000_000.0);
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn format_mm(nm: i64) -> String {
    format!("{}mm", format_mm_num(nm))
}

fn engine_value(settings: &ticad_engine::RouteSettings, name: &str) -> Option<Value> {
    match name {
        "mode" => Some(Value::Text(settings.conflict_mode.as_str().to_owned())),
        "corner" => Some(Value::Text(settings.corner_style.as_str().to_owned())),
        "posture" => Some(Value::Text(settings.posture.as_str().to_owned())),
        "optimiser" => Some(Value::Text(settings.optimiser_effort.as_str().to_owned())),
        "shove_vias" => Some(Value::Bool(settings.shove_vias)),
        "loop_removal" => Some(Value::Bool(settings.loop_removal)),
        "neck_down" => Some(Value::Bool(settings.neck_down)),
        "return_via" => Some(Value::Bool(settings.return_via)),
        "return_via_distance" => Some(Value::Text(format_mm(settings.return_via_distance))),
        "return_via_capacitor" => Some(Value::Text(
            settings.return_via_capacitor.clone().unwrap_or_else(|| "none".to_owned()),
        )),
        "width" => Some(Value::Text(match settings.width_choice {
            ticad_engine::WidthChoice::Rule => "rule".to_owned(),
            ticad_engine::WidthChoice::Fixed(w) => format_mm(w),
        })),
        "via" => Some(Value::Text(match settings.via_choice {
            ticad_engine::ViaChoice::Rule => "rule".to_owned(),
            ticad_engine::ViaChoice::Fixed { size, drill } => {
                format!("{}/{}", format_mm_num(size), format_mm(drill))
            }
        })),
        "arc_radius" => Some(Value::Text(match settings.arc_radius {
            None => "auto".to_owned(),
            Some(r) => format_mm(r),
        })),
        _ => None,
    }
}
