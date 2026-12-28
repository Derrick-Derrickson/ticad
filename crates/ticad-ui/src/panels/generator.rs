//! The Footprint Generator panel (T3.154, REQ_LIB_065, ARCH_LIB_004, ARCH_API_005,
//! ARCH_UI_010): a form made from the schema of a built-in or plug-in generator, a preview that
//! follows the values, and Save to Library.
//!
//! The UI thread only reads schemas. A preview is generated and drawn by a job, which newer
//! values stop through [`Generator::generate_cancellable`]; a generator that fails or panics
//! leaves a message in the panel. Saving runs `lib.generate` on the commit thread, with the
//! values the preview shows.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use egui::{ComboBox, RichText, Vec2};
use ticad_core::jobs::{JobClass, JobHandle};
use ticad_edit::commands::lib_gen::{bind_values, params_text};
use ticad_edit::registry::Registry;
use ticad_edit::units::DisplayUnits;
use ticad_engine::command::{Params, Value};
use ticad_engine::Reply;
use ticad_lib::r#gen::{self as fpgen, Generator, Param, ParamKind, ParamValue, Schema};
use ticad_model::numeric::LengthUnit;
use ticad_render::Gpu;

use crate::app::{Shell, ShellState};
use crate::panels::library::{message, render_preview, PREVIEW_PX};
use crate::panels::{DefaultPlacement, DockEdge, Panel};
use crate::tokens::Tokens;
use crate::tr;
use crate::widgets::{
    capitalise_first, FieldKind, FieldValue, FormEdit, FormField, FormSection, PropertyForm,
    PropertyFormOptions,
};

/// Stable panel identifier used in saved layouts and `panel.show footprint_generator` (UIG-021).
pub const PANEL_ID: &str = "footprint_generator";

/// How often a running preview or save is looked at.
const POLL: Duration = Duration::from_millis(20);
/// Tells the preview jobs of one panel from those of another.
static PANELS: AtomicUsize = AtomicUsize::new(0);
/// Names of the two fields of the destination form.
const LIBRARY_FIELD: &str = "library";
const NAME_FIELD: &str = "footprint_name";

/// What a preview run made.
struct Generated {
    name: String,
    pads: usize,
    picture: Option<egui::ColorImage>,
}

/// What the latest preview was asked for.
struct Request {
    generator: Arc<dyn Generator>,
    values: fpgen::Params,
    gpu: bool,
}

/// A preview job. Dropping it stops the generator: newer values have overtaken it.
struct Running {
    job: JobHandle<Result<Generated, String>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

/// The latest preview that finished.
enum Shown {
    Drawn {
        name: String,
        pads: usize,
        texture: Option<egui::TextureHandle>,
    },
    Failed(String),
}

/// The parameter form of one generator.
struct Form {
    generator: Arc<dyn Generator>,
    schema: Schema,
    widget: PropertyForm,
}

/// Where Save to Library is.
enum Save {
    Idle,
    Running {
        reply: Receiver<Reply>,
        params: Params,
        footprint: String,
    },
    Saved(String),
    /// A footprint of that name is there: `params` again with `overwrite` replaces it.
    Exists {
        params: Params,
        footprint: String,
        reason: String,
    },
    Failed(String),
}

/// The Footprint Generator panel.
pub struct GeneratorPanel {
    selected: Option<String>,
    /// The values set by hand, for each generator ID.
    values: BTreeMap<String, fpgen::Params>,
    form: Option<Form>,
    requested: Option<Request>,
    running: Option<Running>,
    shown: Option<Shown>,
    library: String,
    name: String,
    destination: PropertyForm,
    save: Save,
    job_key: String,
    /// A generator shown instead of the registry's, for the screen catalogue.
    fixture: Option<Arc<dyn Generator>>,
}

impl Default for GeneratorPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl GeneratorPanel {
    pub fn new() -> Self {
        Self {
            selected: None,
            values: BTreeMap::new(),
            form: None,
            requested: None,
            running: None,
            shown: None,
            library: String::new(),
            name: String::new(),
            destination: PropertyForm::new("footprint_generator_destination"),
            save: Save::Idle,
            job_key: format!("lib.generate.preview:{}", PANELS.fetch_add(1, Ordering::Relaxed)),
            fixture: None,
        }
    }

    /// Default placement: hidden on the trailing dock edge.
    pub fn default_placement() -> DefaultPlacement {
        DefaultPlacement::hidden(DockEdge::Trailing)
    }

    /// Register the panel on `shell` with its default placement.
    pub fn register(shell: &mut Shell) {
        shell.add_panel_with_default(Box::new(Self::new()), Self::default_placement());
    }

    /// Show `generator` instead of the registered ones, so that the screen catalogue has the
    /// same form and preview on every machine.
    pub fn show_fixture(&mut self, generator: Arc<dyn Generator>) {
        *self = Self::new();
        self.fixture = Some(generator);
    }

    /// Whether a preview or a save is still being worked out off the UI thread.
    pub fn is_pending_fetch(&self) -> bool {
        self.running.is_some() || matches!(self.save, Save::Running { .. })
    }

    fn generators(&self, state: &ShellState) -> Vec<Arc<dyn Generator>> {
        if let Some(fixture) = &self.fixture {
            return vec![fixture.clone()];
        }
        state
            .handle
            .dispatcher()
            .and_then(|d| d.as_any().downcast_ref::<Registry>().map(|r| r.generators().all()))
            .unwrap_or_default()
    }

    fn chooser(&mut self, ui: &mut egui::Ui, generators: &[Arc<dyn Generator>], current: &Arc<dyn Generator>) {
        ui.horizontal_wrapped(|ui| {
            let label = tr!("generator-label", context: "Label of the footprint generator choice");
            let response = ui.label(&label);
            crate::a11y::label_response(&response, egui::accesskit::Role::Label, label);
            let mut chosen = current.id().to_owned();
            let combo = ComboBox::from_id_salt("footprint_generator_choice")
                .selected_text(current.name())
                .truncate()
                .width(ui.available_width().min(220.0))
                .show_ui(ui, |ui| {
                    for generator in generators {
                        ui.selectable_value(&mut chosen, generator.id().to_owned(), generator.name());
                    }
                });
            let name = tr!("generator-choice", context: "Accessible name of the generator choice", name = current.name());
            crate::a11y::label_response(&combo.response, egui::accesskit::Role::ComboBox, name);
            if chosen != current.id() {
                self.selected = Some(chosen);
                self.save = Save::Idle;
                ui.ctx().request_repaint();
            }
        });
    }

    /// Make the form of `generator` unless it is there, keeping the values that still fit: a
    /// reloaded plug-in may have changed its parameters.
    fn ensure_form(&mut self, generator: &Arc<dyn Generator>) {
        if self.form.as_ref().is_some_and(|f| Arc::ptr_eq(&f.generator, generator)) {
            return;
        }
        let schema = generator.params();
        let values = self.values.entry(generator.id().to_owned()).or_default();
        values.0.retain(|name, value| {
            schema.params.iter().find(|p| &p.name == name).is_some_and(|p| {
                let alone = Schema::new().with(p.clone());
                alone.resolve(&fpgen::Params::new().with(name, value.clone())).is_ok()
            })
        });
        // A check box shows a value, so a required one starts with it.
        for p in &schema.params {
            if p.kind == ParamKind::Bool && p.default.is_none() && !p.optional {
                values.0.entry(p.name.clone()).or_insert(ParamValue::Bool(false));
            }
        }
        self.form = Some(Form {
            generator: generator.clone(),
            widget: PropertyForm::new(format!("footprint_generator_{}", generator.id())),
            schema,
        });
        self.shown = None;
        if !matches!(self.save, Save::Running { .. }) {
            self.save = Save::Idle;
        }
    }

    fn parameters(&mut self, ui: &mut egui::Ui, state: &ShellState) {
        let tokens = &state.ui_tokens;
        let units = units(state);
        let Some(form) = &mut self.form else { return };
        let description = form.generator.description();
        if !description.is_empty() {
            message(ui, tokens, description);
        }
        if form.schema.params.is_empty() {
            message(ui, tokens, &tr!("generator-no-parameters", context: "A generator without parameters"));
            return;
        }
        let values = self.values.entry(form.generator.id().to_owned()).or_default();
        let fields = form
            .schema
            .params
            .iter()
            .map(|p| field(p, values.0.get(&p.name), units.unit))
            .collect();
        let title = tr!("generator-parameters", context: "Section of the generator's parameters");
        let sections = [FormSection::new(title, fields)];
        for edit in form.widget.show(ui, &sections, tokens, &PropertyFormOptions::panel(units.unit)) {
            if let Some(p) = form.schema.params.iter().find(|p| p.name == edit.name) {
                apply(values, p, &edit, &units, &mut form.widget);
                if !matches!(self.save, Save::Running { .. }) {
                    self.save = Save::Idle;
                }
                ui.ctx().request_repaint();
            }
        }
    }

    fn current_values(&self) -> fpgen::Params {
        self.form
            .as_ref()
            .and_then(|f| self.values.get(f.generator.id()))
            .cloned()
            .unwrap_or_default()
    }

    /// Whether the latest request is for the generator and values of the form.
    fn is_current(&self, gpu: bool) -> bool {
        let (Some(form), Some(request)) = (&self.form, &self.requested) else {
            return false;
        };
        Arc::ptr_eq(&request.generator, &form.generator)
            && request.values == self.current_values()
            && request.gpu == gpu
    }

    /// Start a preview when the values have changed, stopping the one they overtake, and take
    /// the result of a finished one.
    fn update_preview(&mut self, ctx: &egui::Context, state: &ShellState) {
        let gpu = state.gpu.clone();
        if !self.is_current(gpu.is_some()) {
            let Some(form) = &self.form else { return };
            let generator = form.generator.clone();
            let values = self.current_values();
            self.requested = Some(Request {
                generator: generator.clone(),
                values: values.clone(),
                gpu: gpu.is_some(),
            });
            let cancel = Arc::new(AtomicBool::new(false));
            let stop = cancel.clone();
            let title = tr!("generator-job", context: "Progress title while a footprint preview is made");
            let job = state.jobs().spawn_titled(JobClass::Foreground, self.job_key.clone(), title, move |job| {
                let cancelled = || stop.load(Ordering::Acquire) || job.cancelled();
                generate(generator.as_ref(), &values, gpu, &cancelled)
            });
            // Replacing the running job cancels it.
            self.running = Some(Running { job, cancel });
        }
        let Some(running) = &self.running else { return };
        let Some(result) = running.job.try_recv() else {
            ctx.request_repaint_after(POLL);
            return;
        };
        let result = result.unwrap_or_else(|_| {
            Err(tr!("generator-crashed", context: "A footprint generator panicked"))
        });
        self.shown = Some(match result {
            Ok(made) => Shown::Drawn {
                name: made.name,
                pads: made.pads,
                texture: made
                    .picture
                    .map(|i| ctx.load_texture("footprint-generator-preview", i, egui::TextureOptions::LINEAR)),
            },
            Err(why) => Shown::Failed(why),
        });
        self.running = None;
        ctx.request_repaint();
    }

    fn preview(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let tokens = state.ui_tokens.clone();
        if self.running.is_some() {
            message(ui, &tokens, &tr!("generator-drawing", context: "While the generator preview is made"));
        }
        match &self.shown {
            Some(Shown::Drawn { name, pads, texture }) => {
                if let Some(texture) = texture {
                    let aspect = PREVIEW_PX.1 as f32 / PREVIEW_PX.0 as f32;
                    let width = ui.available_width().min(PREVIEW_PX.0 as f32);
                    let size = Vec2::new(width, width * aspect);
                    let image = ui.add(egui::Image::new((texture.id(), size)).tint(tokens.image_tint));
                    let label = tr!("generator-preview", context: "Accessible name of the preview picture", name = name.as_str());
                    crate::a11y::label_response(&image, egui::accesskit::Role::Image, label);
                } else if state.gpu.is_none() {
                    message(ui, &tokens, &tr!("generator-no-gpu", context: "Why there is no preview picture"));
                }
                let summary = tr!("generator-summary", context: "The previewed footprint and its number of pads", name = name.as_str(), count = *pads);
                message(ui, &tokens, &summary);
            }
            Some(Shown::Failed(why)) if self.running.is_none() => {
                let text = tr!("generator-failed", context: "The generator preview failed", reason = why.as_str());
                error(ui, &tokens, &text);
                if button(ui, true, &tr!("generator-reload", context: "Button: load the plug-ins again")) {
                    state.send_command("plugin.reload", Params::new());
                }
            }
            _ => {}
        }
    }

    /// Run `lib.generate` with `params`; the reply is taken on a later frame.
    fn send(&mut self, state: &ShellState, params: Params, footprint: String) {
        let reply = state.handle.invoke("lib.generate", params.clone());
        self.save = Save::Running { reply, params, footprint };
    }

    fn start_save(&mut self, state: &ShellState, preview_name: &str) {
        let Some(form) = &self.form else { return };
        let text = match params_text(&form.schema, &self.current_values(), &units(state)) {
            Ok(text) => text,
            Err(name) => {
                self.save = Save::Failed(tr!("generator-unsaveable", context: "A text value the command cannot carry", name = title(&name)));
                return;
            }
        };
        let (library, name) = (self.library.trim(), self.name.trim());
        let to = if name.is_empty() { library.to_owned() } else { format!("{library}:{name}") };
        // The library field may itself say `library:name`, as `lib.generate` takes it.
        let footprint = match (name.is_empty(), library.contains(':')) {
            (true, true) => library.to_owned(),
            (true, false) => format!("{library}:{preview_name}"),
            (false, _) => to.clone(),
        };
        let mut params = Params::new().text("id", form.generator.id()).text("to", &to);
        if !text.is_empty() {
            params = params.text("params", &text);
        }
        self.send(state, params, footprint);
    }

    fn poll_save(&mut self, ctx: &egui::Context, state: &mut ShellState) {
        let Save::Running { reply, params, footprint } = &self.save else {
            return;
        };
        self.save = match reply.try_recv() {
            Ok(reply) => {
                state.log.push(reply.text.clone());
                if !reply.is_error {
                    Save::Saved(footprint.clone())
                } else if reply.text.contains("overwrite=true") {
                    Save::Exists { params: params.clone(), footprint: footprint.clone(), reason: reply.text }
                } else {
                    Save::Failed(tr!("generator-save-failed", context: "Saving the generated footprint failed", reason = reply.text))
                }
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(POLL);
                return;
            }
            Err(TryRecvError::Disconnected) => {
                Save::Failed(tr!("generator-save-stopped", context: "The command thread stopped while saving"))
            }
        };
        ctx.request_repaint();
    }

    fn destination(&mut self, ui: &mut egui::Ui, state: &ShellState) {
        let tokens = &state.ui_tokens;
        let fields = vec![
            FormField::new(
                LIBRARY_FIELD,
                tr!("generator-library", context: "Label of the library to save to"),
                FieldKind::Text,
                FieldValue::Text(self.library.clone()),
            )
            .with_description(tr!("generator-library-hint", context: "What the library field takes")),
            FormField::new(
                NAME_FIELD,
                tr!("generator-name", context: "Label of the name to save the footprint as"),
                FieldKind::Text,
                FieldValue::Text(self.name.clone()),
            )
            .with_description(tr!("generator-name-hint", context: "What the footprint name field takes")),
        ];
        let title = tr!("generator-destination", context: "Section saying where to save the footprint");
        let sections = [FormSection::new(title, fields)];
        let options = PropertyFormOptions::panel(units(state).unit);
        for edit in self.destination.show(ui, &sections, tokens, &options) {
            match edit.name.as_str() {
                LIBRARY_FIELD => self.library = edit.value,
                _ => self.name = edit.value,
            }
            if !matches!(self.save, Save::Running { .. }) {
                self.save = Save::Idle;
            }
            ui.ctx().request_repaint();
        }

        // Only what the preview shows is saved.
        let shown = match &self.shown {
            Some(Shown::Drawn { name, .. }) if self.running.is_none() && self.is_current(state.gpu.is_some()) => {
                Some(name.clone())
            }
            _ => None,
        };
        let invalid = self.form.as_ref().is_some_and(|f| {
            f.schema.params.iter().any(|p| f.widget.field_error(&p.name).is_some())
        });
        let idle = !matches!(self.save, Save::Running { .. });
        let ready = idle && shown.is_some() && !invalid && !self.library.trim().is_empty();
        if self.library.trim().is_empty() {
            message(ui, tokens, &tr!("generator-needs-library", context: "Why Save to Library is disabled"));
        }
        if button(ui, ready, &tr!("generator-save", context: "Button: write the generated footprint into the library"))
            && let Some(name) = &shown
        {
            self.start_save(state, name);
            ui.ctx().request_repaint();
        }
        let mut replace = None;
        match &self.save {
            Save::Idle => {}
            Save::Running { .. } => {
                message(ui, tokens, &tr!("generator-saving", context: "While the footprint is saved"));
            }
            Save::Saved(footprint) => {
                message(ui, tokens, &tr!("generator-saved", context: "The footprint was saved", name = footprint.as_str()));
            }
            Save::Exists { params, footprint, reason } => {
                error(ui, tokens, &tr!("generator-save-failed", context: "Saving the generated footprint failed", reason = reason.as_str()));
                if button(ui, idle, &tr!("generator-replace", context: "Button: overwrite the footprint of that name")) {
                    replace = Some((params.clone(), footprint.clone()));
                }
            }
            Save::Failed(why) => error(ui, tokens, why),
        }
        if let Some((params, footprint)) = replace {
            self.send(state, params.with("overwrite", Value::Bool(true)), footprint);
            ui.ctx().request_repaint();
        }
    }
}

/// Generate and, with a GPU, draw the footprint; runs in a job.
fn generate(
    generator: &dyn Generator,
    values: &fpgen::Params,
    gpu: Option<Gpu>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Generated, String> {
    if cancelled() {
        return Err(tr!("generator-cancelled", context: "A preview that was stopped"));
    }
    let params = generator.params().resolve(values)?;
    let footprint = generator.generate_cancellable(&params, cancelled)?;
    Ok(Generated {
        name: footprint.lib_id.clone(),
        pads: footprint.pads.len(),
        picture: gpu.filter(|_| !cancelled()).map(|gpu| render_preview(&gpu, footprint)),
    })
}

fn units(state: &ShellState) -> DisplayUnits {
    state.units_handle.as_ref().map(|u| u.get()).unwrap_or_default()
}

/// A parameter name as a sentence-case label.
fn title(name: &str) -> String {
    capitalise_first(&name.replace('_', " "))
}

fn is_text(kind: ParamKind) -> bool {
    matches!(kind, ParamKind::Text | ParamKind::TextList | ParamKind::NumList | ParamKind::PointList)
}

fn plain_text(value: &ParamValue) -> String {
    match value {
        ParamValue::Text(v) => v.clone(),
        ParamValue::Int(v) => v.to_string(),
        _ => String::new(),
    }
}

/// The form field of one parameter, showing `value` or else the default. The kind follows the
/// declaration only, so that a field without a default can be emptied again.
fn field(p: &Param, value: Option<&ParamValue>, unit: LengthUnit) -> FormField {
    let value = value.or(p.default.as_ref());
    let optional = p.default.is_none();
    let text = || FieldValue::Text(value.map(plain_text).unwrap_or_default());
    let (kind, shown) = match p.kind {
        kind if is_text(kind) && !p.choices.is_empty() => {
            let options = p.choices.iter().map(|c| (c.clone(), c.clone())).collect();
            (FieldKind::TranslatedChoice { options }, text())
        }
        ParamKind::Bool => (FieldKind::Check, FieldValue::Bool(matches!(value, Some(ParamValue::Bool(true))))),
        ParamKind::Int if !optional => {
            let shown = match value {
                Some(ParamValue::Int(v)) => *v,
                _ => 0,
            };
            (FieldKind::Int, FieldValue::Int(shown))
        }
        ParamKind::Num => {
            let shown = match value {
                Some(ParamValue::Num(v)) => Some(*v),
                _ => None,
            };
            let shown = match shown {
                Some(v) if !optional => FieldValue::Float(v),
                shown => FieldValue::OptFloat(shown),
            };
            (FieldKind::Float { optional }, shown)
        }
        ParamKind::Length => {
            let shown = match value {
                Some(ParamValue::Length(v)) if !optional => FieldValue::Length(*v),
                Some(ParamValue::Length(v)) => FieldValue::OptLength(Some(*v)),
                _ => FieldValue::OptLength(None),
            };
            (FieldKind::Length { unit, optional }, shown)
        }
        ParamKind::Angle => {
            let udeg = match value {
                Some(ParamValue::Angle(v)) => Some((v * 1e6).round() as i64),
                _ => None,
            };
            let shown = match udeg {
                Some(v) if !optional => FieldValue::Angle(v),
                udeg => FieldValue::OptAngle(udeg),
            };
            (FieldKind::Angle { optional }, shown)
        }
        ParamKind::Int | ParamKind::Text | ParamKind::TextList | ParamKind::NumList | ParamKind::PointList => {
            (FieldKind::Text, text())
        }
    };
    let field = FormField::new(&p.name, title(&p.name), kind, shown);
    if p.doc.is_empty() {
        field
    } else {
        field.with_description(&p.doc)
    }
}

/// Put a committed edit into `values`, typed as the command line types it. A refused value
/// leaves `values` and marks the field (UIG-098).
fn apply(values: &mut fpgen::Params, p: &Param, edit: &FormEdit, units: &DisplayUnits, form: &mut PropertyForm) {
    // An emptied field of a parameter without a default leaves it out; "-" is how an optional
    // number field says it is empty.
    let cleared = p.default.is_none()
        && (edit.value.is_empty()
            || (edit.value == "-" && matches!(p.kind, ParamKind::Num | ParamKind::Length | ParamKind::Angle)));
    if cleared {
        values.0.remove(&p.name);
    } else if is_text(p.kind) {
        values.0.insert(p.name.clone(), ParamValue::Text(edit.value.clone()));
    } else {
        let alone = Schema::new().with(p.clone());
        let given = Params::new().text(&p.name, &edit.value);
        match bind_values("lib.generate", &alone, &given, units) {
            Ok(mut typed) => match typed.0.remove(&p.name) {
                Some(value) => {
                    values.0.insert(p.name.clone(), value);
                }
                None => {
                    values.0.remove(&p.name);
                }
            },
            Err(why) => {
                let valid = values.0.get(&p.name).map(plain_text).unwrap_or_default();
                form.reject(&p.name, valid, why);
            }
        }
    }
}

fn button(ui: &mut egui::Ui, enabled: bool, label: &str) -> bool {
    let response = ui.add_enabled(enabled, egui::Button::new(label));
    crate::a11y::label_response(&response, egui::accesskit::Role::Button, label);
    response.clicked()
}

/// A wrapped error message (UIG-114).
fn error(ui: &mut egui::Ui, tokens: &Tokens, text: &str) {
    let response = ui.add(egui::Label::new(RichText::new(text).color(tokens.fg_negative)).wrap());
    crate::a11y::label_response(&response, egui::accesskit::Role::Label, text);
}

impl Panel for GeneratorPanel {
    fn id(&self) -> &str {
        PANEL_ID
    }

    fn title(&self) -> String {
        tr!("panel-footprint-generator-title", context: "Title of the Footprint Generator dockable panel")
    }

    fn ui(&mut self, ui: &mut egui::Ui, state: &mut ShellState) {
        let generators = self.generators(state);
        self.poll_save(ui.ctx(), state);
        egui::ScrollArea::vertical()
            .id_salt("footprint_generator_panel")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                crate::a11y::record_scroll_clip(ui);
                let selected = generators.iter().find(|g| Some(g.id()) == self.selected.as_deref());
                let Some(current) = selected.or(generators.first()) else {
                    let tokens = &state.ui_tokens;
                    message(ui, tokens, &tr!("generator-none", context: "Placeholder: no footprint generators"));
                    if button(ui, true, &tr!("generator-reload", context: "Button: load the plug-ins again")) {
                        state.send_command("plugin.reload", Params::new());
                    }
                    self.form = None;
                    self.requested = None;
                    self.running = None;
                    self.shown = None;
                    return;
                };
                self.selected = Some(current.id().to_owned());
                self.chooser(ui, &generators, current);
                self.ensure_form(current);
                self.parameters(ui, state);
                self.update_preview(ui.ctx(), state);
                ui.separator();
                self.preview(ui, state);
                ui.separator();
                self.destination(ui, state);
            });
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}
