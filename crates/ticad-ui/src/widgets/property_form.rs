//! Two-column generic property and settings form widget (T2.071, ARCH_UI_010,
//! UIG-030, UIG-031, UIG-095 to UIG-099).

use std::collections::BTreeMap;

use egui::{Align, CollapsingHeader, Frame, Layout, Margin, Rect, RichText, Ui, Vec2};
use ticad_edit::prefs::{PrefType, PrefValue, SettingDef};
use ticad_edit::props::PropertyDesc;
use ticad_model::numeric::LengthUnit;
use ticad_model::reflect::ValueType;

use crate::tokens::Tokens;
use crate::widgets::fields::{render_field_with_precision, FieldKind, FieldState, FieldValue};

/// A single committed edit emitted by [`PropertyForm::show`] for the caller to turn into a
/// registry command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormEdit {
    pub name: String,
    pub value: String,
}

impl FormEdit {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
        }
    }
}

/// Edge inset mode for [`PropertyFormOptions`] (UIG-031).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormInset {
    /// Panel content inset (`tokens.space_m`).
    Panel,
    /// Window/dialog content inset (`tokens.space_l`).
    Dialog,
}

/// Layout options for [`PropertyForm::show`].
#[derive(Clone, Debug)]
pub struct PropertyFormOptions {
    pub unit: LengthUnit,
    pub inset: FormInset,
    pub label_width: f32,
    pub fixed_precision_lengths: bool,
}

impl PropertyFormOptions {
    pub fn panel(unit: LengthUnit) -> Self {
        Self {
            unit,
            inset: FormInset::Panel,
            label_width: 140.0,
            fixed_precision_lengths: false,
        }
    }

    pub fn dialog(unit: LengthUnit) -> Self {
        Self {
            unit,
            inset: FormInset::Dialog,
            label_width: 160.0,
            fixed_precision_lengths: false,
        }
    }

    pub fn with_fixed_precision_lengths(mut self, fixed: bool) -> Self {
        self.fixed_precision_lengths = fixed;
        self
    }
}

/// One row descriptor and current value in a [`FormSection`].
#[derive(Clone, Debug)]
pub struct FormField {
    pub name: String,
    pub title: String,
    pub kind: FieldKind,
    pub value: FieldValue,
    pub read_only: bool,
    pub description: Option<String>,
}

impl FormField {
    pub fn new(
        name: impl Into<String>,
        title: impl Into<String>,
        kind: FieldKind,
        value: FieldValue,
    ) -> Self {
        Self {
            name: name.into(),
            title: title.into(),
            kind,
            value,
            read_only: false,
            description: None,
        }
    }

    pub fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    pub fn with_description(mut self, desc: impl Into<String>) -> Self {
        self.description = Some(desc.into());
        self
    }
}

/// A collapsible section of fields in a [`PropertyForm`].
#[derive(Clone, Debug)]
pub struct FormSection {
    pub title: String,
    pub fields: Vec<FormField>,
    pub default_open: bool,
}

impl FormSection {
    pub fn new(title: impl Into<String>, fields: Vec<FormField>) -> Self {
        Self {
            title: title.into(),
            fields,
            default_open: true,
        }
    }

    pub fn with_default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }

    /// Build form sections from [`ticad_edit::props::PropertyDesc`] descriptors and caller-supplied
    /// values (no board access inside the widget).
    ///
    /// Per UIG-096, the first two sections are expanded by default and later sections are collapsed.
    pub fn from_property_descriptors(
        descs: &[PropertyDesc],
        values: &BTreeMap<String, FieldValue>,
        unit: LengthUnit,
        layers: &[String],
        nets: &[String],
    ) -> Vec<Self> {
        let mut sections: Vec<(String, FormSection)> = Vec::new();
        for desc in descs {
            let kind = field_kind_from_value_type(desc.ty, unit, layers, nets);
            let value = values
                .get(desc.name)
                .cloned()
                .unwrap_or_else(|| default_value_for_kind(&kind));
            let field = FormField::new(
                desc.name,
                crate::i18n::property_title(desc.name, desc.title),
                kind,
                value,
            )
            .read_only(desc.read_only);
            if let Some((_, sec)) = sections.iter_mut().find(|(key, _)| key == desc.section) {
                sec.fields.push(field);
            } else {
                let idx = sections.len();
                sections.push((
                    desc.section.to_owned(),
                    FormSection::new(crate::i18n::property_section(desc.section), vec![field])
                        .with_default_open(idx < 2),
                ));
            }
        }
        sections.into_iter().map(|(_, s)| s).collect()
    }

    /// Build form sections from preference [`SettingDef`] descriptors grouped by `page`.
    pub fn from_settings(defs: &[&SettingDef], values: &BTreeMap<String, PrefValue>) -> Vec<Self> {
        let mut sections: Vec<(String, FormSection)> = Vec::new();
        for def in defs {
            let kind = field_kind_from_pref_type(&def.path, &def.ty);
            let pref_val = values.get(&def.path).unwrap_or(&def.default);
            let value = field_value_from_pref(pref_val);
            let mut field = FormField::new(
                &def.path,
                crate::i18n::setting_title(&def.path, &def.title),
                kind,
                value,
            );
            if !def.description.is_empty() {
                field = field.with_description(crate::i18n::setting_description(
                    &def.path,
                    &def.description,
                ));
            }
            if let Some((_, sec)) = sections.iter_mut().find(|(key, _)| key == &def.page) {
                sec.fields.push(field);
            } else {
                let idx = sections.len();
                sections.push((
                    def.page.clone(),
                    FormSection::new(crate::i18n::setting_page(&def.page), vec![field])
                        .with_default_open(idx < 2),
                ));
            }
        }
        sections.into_iter().map(|(_, s)| s).collect()
    }
}

fn field_kind_from_value_type(
    ty: ValueType,
    unit: LengthUnit,
    layers: &[String],
    nets: &[String],
) -> FieldKind {
    match ty {
        ValueType::Bool => FieldKind::Check,
        ValueType::Int => FieldKind::Int,
        ValueType::Float => FieldKind::Float { optional: false },
        ValueType::OptFloat => FieldKind::Float { optional: true },
        ValueType::Str => FieldKind::Text,
        ValueType::Length => FieldKind::Length {
            unit,
            optional: false,
        },
        ValueType::OptLength => FieldKind::Length {
            unit,
            optional: true,
        },
        ValueType::Angle => FieldKind::Angle { optional: false },
        ValueType::OptAngle => FieldKind::Angle { optional: true },
        ValueType::Point => FieldKind::Point { unit },
        ValueType::Size => FieldKind::Size { unit },
        ValueType::Layer => FieldKind::Layer {
            options: layers.to_vec(),
        },
        ValueType::Layers => FieldKind::Layers {
            options: layers.to_vec(),
        },
        ValueType::Net => FieldKind::Net {
            options: nets.to_vec(),
        },
    }
}

fn field_kind_from_pref_type(path: &str, ty: &PrefType) -> FieldKind {
    match ty {
        PrefType::Bool => FieldKind::Check,
        PrefType::Int => FieldKind::Int,
        PrefType::Float => FieldKind::Float { optional: false },
        PrefType::String | PrefType::StringList => FieldKind::Text,
        PrefType::Enum(options) => FieldKind::TranslatedChoice {
            options: options
                .iter()
                .map(|opt| (opt.clone(), crate::i18n::setting_choice(path, opt)))
                .collect(),
        },
    }
}

fn field_value_from_pref(v: &PrefValue) -> FieldValue {
    match v {
        PrefValue::Bool(b) => FieldValue::Bool(*b),
        PrefValue::Int(i) => FieldValue::Int(*i),
        PrefValue::Float(f) => FieldValue::Float(*f),
        PrefValue::String(s) => FieldValue::Text(s.clone()),
        PrefValue::StringList(list) => FieldValue::Text(list.join(", ")),
    }
}

fn default_value_for_kind(kind: &FieldKind) -> FieldValue {
    match kind {
        FieldKind::Check => FieldValue::Bool(false),
        FieldKind::Int => FieldValue::Int(0),
        FieldKind::Float { optional: false } => FieldValue::Float(0.0),
        FieldKind::Float { optional: true } => FieldValue::OptFloat(None),
        FieldKind::Length { optional: false, .. } => FieldValue::Length(0),
        FieldKind::Length { optional: true, .. } => FieldValue::OptLength(None),
        FieldKind::Angle { optional: false } => FieldValue::Angle(0),
        FieldKind::Angle { optional: true } => FieldValue::OptAngle(None),
        FieldKind::Point { .. } => FieldValue::Point(0, 0),
        FieldKind::Size { .. } => FieldValue::Size(0, 0),
        FieldKind::Colour => FieldValue::Colour([0, 0, 0, 255]),
        FieldKind::Layer { .. } => FieldValue::Layer(String::new()),
        FieldKind::Layers { .. } => FieldValue::Layers(Vec::new()),
        FieldKind::Net { .. } => FieldValue::Net(String::new()),
        FieldKind::Text | FieldKind::Choice { .. } | FieldKind::TranslatedChoice { .. } => {
            FieldValue::Text(String::new())
        }
    }
}

/// Generic two-column form widget driven by [`FormSection`] descriptors.
#[derive(Debug)]
pub struct PropertyForm {
    id: String,
    states: BTreeMap<String, FieldState>,
}

impl PropertyForm {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            states: BTreeMap::new(),
        }
    }

    /// Render the form and return any edits committed in this frame as `(name, value_text)`.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        sections: &[FormSection],
        tokens: &Tokens,
        opts: &PropertyFormOptions,
    ) -> Vec<FormEdit> {
        let mut edits = Vec::new();
        let pad = match opts.inset {
            FormInset::Panel => tokens.space_m,
            FormInset::Dialog => tokens.space_l,
        };
        let margin = Margin::same(pad.round() as i8);

        Frame::new().inner_margin(margin).show(ui, |ui| {
            let total = sections.len();
            for (idx, section) in sections.iter().enumerate() {
                let header = RichText::new(&section.title)
                    .font(tokens.text_heading.clone())
                    .color(tokens.fg_text);

                CollapsingHeader::new(header)
                    .id_salt((&self.id, &section.title))
                    .default_open(section.default_open)
                    .show(ui, |ui| {
                        ui.add_space(tokens.space_s);
                        let avail_w = ui.available_width();
                        let label_w = opts.label_width.min((avail_w * 0.45).max(60.0));
                        let two_col = avail_w >= label_w + 105.0;
                        for (f_idx, field) in section.fields.iter().enumerate() {
                            // Left column: sentence-case label ending in ':', right-aligned (UIG-095).
                            let label_text = if field.title.ends_with(':') {
                                field.title.clone()
                            } else if field.title.starts_with('[') && field.title.ends_with(']') {
                                if field.title.contains(':') {
                                    field.title.clone()
                                } else {
                                    format!("{}:]", &field.title[..field.title.len() - 1])
                                }
                            } else {
                                format!("{}:", field.title)
                            };
                            let state = self.states.entry(field.name.clone()).or_default();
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
                                                        .color(tokens.fg_text),
                                                )
                                                .wrap(),
                                            );
                                            crate::a11y::label_response(
                                                &lbl,
                                                egui::accesskit::Role::Label,
                                                &label_text,
                                            );
                                            if let Some(desc) = &field.description {
                                                lbl.on_hover_text(desc);
                                            }
                                        },
                                    );

                                    // Right column: left-aligned control.
                                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                        render_field_with_precision(
                                            ui,
                                            &self.id,
                                            field,
                                            state,
                                            tokens,
                                            opts.fixed_precision_lengths,
                                        )
                                    })
                                    .inner
                                })
                                .inner
                            } else {
                                ui.vertical(|ui| {
                                    let lbl = ui.add(
                                        egui::Label::new(
                                            RichText::new(&label_text)
                                                .font(tokens.text_body.clone())
                                                .color(tokens.fg_text),
                                        )
                                        .wrap(),
                                    );
                                    crate::a11y::label_response(
                                        &lbl,
                                        egui::accesskit::Role::Label,
                                        &label_text,
                                    );
                                    if let Some(desc) = &field.description {
                                        lbl.on_hover_text(desc);
                                    }
                                    ui.add_space(2.0);
                                    render_field_with_precision(
                                        ui,
                                        &self.id,
                                        field,
                                        state,
                                        tokens,
                                        opts.fixed_precision_lengths,
                                    )
                                })
                                .inner
                            };
                            if let Some(val) = committed {
                                edits.push(FormEdit::new(&field.name, val));
                            }
                            if f_idx + 1 < section.fields.len() {
                                ui.add_space(tokens.space_s);
                            }
                        }
                    });

                if idx + 1 < total {
                    ui.add_space(tokens.space_l);
                }
            }
        });

        edits
    }

    /// Screen rectangle of the named field's primary control from the last frame.
    pub fn field_rect(&self, name: &str) -> Option<Rect> {
        self.states.get(name).and_then(FieldState::rect)
    }

    /// Current inline validation error for the named field, if any.
    pub fn field_error(&self, name: &str) -> Option<&str> {
        self.states.get(name).and_then(FieldState::error)
    }

    /// Current draft text for the named field.
    pub fn field_draft(&self, name: &str) -> Option<&str> {
        self.states.get(name).map(FieldState::draft)
    }

    /// Show the named field's committed text as invalid, saying why below it (UIG-098), for a
    /// value the caller refused; Escape goes back to `valid`.
    pub(crate) fn reject(&mut self, name: &str, valid: String, why: String) {
        if let Some(state) = self.states.get_mut(name) {
            state.reject(valid, why);
        }
    }

    /// Replace the draft text of a field (for headless tests driving text input).
    pub fn set_draft_for_test(&mut self, name: &str, text: &str) {
        let state = self.states.entry(name.to_owned()).or_default();
        state.draft = text.to_owned();
        state.dirty = true;
    }
}
