//! Typed form fields with unit/expression parsing, mixed-value placeholders,
//! Enter/focus-loss commit, Escape revert, and inline validation (T2.071, ARCH_UI_010,
//! UIG-097 to UIG-099, UIG-124 to UIG-126).

use egui::{ComboBox, Rect, RichText, Stroke, TextEdit, Ui, Vec2};
use ticad_model::expr::{eval as eval_len, eval_angle, eval_ratio};
use ticad_model::numeric::{
    format_length, parse_length, LengthUnit, Udeg, UDEG_PER_DEG,
};
use ticad_model::units::Nm;

use crate::tokens::Tokens;

/// Placeholder displayed when a multi-selection has differing values (UIG-097).
pub const MIXED_PLACEHOLDER: &str = "(mixed)";

/// Kind of a typed field in a [`PropertyForm`](super::PropertyForm).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Length {
        unit: LengthUnit,
        optional: bool,
    },
    Angle {
        optional: bool,
    },
    Int,
    Float {
        optional: bool,
    },
    Point {
        unit: LengthUnit,
    },
    Size {
        unit: LengthUnit,
    },
    Text,
    Choice {
        options: Vec<String>,
    },
    /// Enumerated choices with `(raw_value, translated_label)` pairs.
    TranslatedChoice {
        options: Vec<(String, String)>,
    },
    Check,
    Colour,
    Layer {
        options: Vec<String>,
    },
    Layers {
        options: Vec<String>,
    },
    Net {
        options: Vec<String>,
    },
}

/// Typed value displayed by a form field.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldValue {
    /// Differing values across a multi-selection (UIG-097).
    Mixed,
    Bool(bool),
    Int(i64),
    Float(f64),
    OptFloat(Option<f64>),
    Length(Nm),
    OptLength(Option<Nm>),
    Angle(Udeg),
    OptAngle(Option<Udeg>),
    Point(Nm, Nm),
    Size(Nm, Nm),
    Text(String),
    Colour([u8; 4]),
    Layer(String),
    Layers(Vec<String>),
    Net(String),
}

/// Per-field editing state persisted across frames inside [`PropertyForm`](super::PropertyForm).
#[derive(Clone, Debug, Default)]
pub struct FieldState {
    pub(crate) draft: String,
    pub(crate) draft2: String,
    pub(crate) last_committed: String,
    pub(crate) last_committed2: String,
    pub(crate) dirty: bool,
    pub(crate) error: Option<String>,
    pub(crate) rect: Option<Rect>,
    fixed_precision_lengths: bool,
    focused1: bool,
    focused2: bool,
    initialized: bool,
}

impl FieldState {
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn draft(&self) -> &str {
        &self.draft
    }

    pub fn rect(&self) -> Option<Rect> {
        self.rect
    }

    fn sync_from_value(
        &mut self,
        kind: &FieldKind,
        value: &FieldValue,
        read_only: bool,
        fixed_precision_lengths: bool,
    ) {
        self.fixed_precision_lengths = fixed_precision_lengths;
        let fixed1 = read_only || (fixed_precision_lengths && !self.focused1);
        let fixed2 = read_only || (fixed_precision_lengths && !self.focused2);
        let (s1, s2) = format_for_edit(kind, value, read_only, fixed1, fixed2);
        if !self.initialized || (!self.dirty && self.last_committed != s1) || (!self.dirty && self.last_committed2 != s2) {
            self.draft = s1.clone();
            self.draft2 = s2.clone();
            self.last_committed = s1;
            self.last_committed2 = s2;
            self.error = None;
            self.initialized = true;
        }
    }

    /// Keep the committed draft on show as invalid, saying why: Escape goes back to `valid`.
    pub(crate) fn reject(&mut self, valid: String, why: String) {
        self.last_committed = valid;
        self.dirty = true;
        self.error = Some(why);
    }

    fn revert(&mut self) {
        self.draft = self.last_committed.clone();
        self.draft2 = self.last_committed2.clone();
        self.dirty = false;
        self.error = None;
    }
}

fn display_unit_label(unit: LengthUnit) -> &'static str {
    match unit {
        LengthUnit::Mm => "mm",
        LengthUnit::Mil => "mil",
        LengthUnit::In => "in",
        LengthUnit::Um => "µm",
    }
}

fn trim_decimal(raw: &str) -> String {
    if let Some((int_part, frac_part)) = raw.split_once('.') {
        let trimmed = frac_part.trim_end_matches('0');
        if trimmed.is_empty() {
            int_part.to_owned()
        } else {
            format!("{int_part}.{trimmed}")
        }
    } else {
        raw.to_owned()
    }
}

/// Format a length for a read-only readout using fixed precision per UIG-124, UIG-125, UIG-126:
/// mm 4 decimals, mil 2, inch 5, µm 1, with a space before the unit.
pub fn format_length_readout(nm: Nm, unit: LengthUnit) -> String {
    ticad_edit::units::DisplayUnits::new(unit, 0).format_readout(nm)
}

/// Format a length for an editable field using the shortest form that round-trips exactly
/// (UIG-124, UIG-125, UIG-126).
pub fn format_length_field(nm: Nm, unit: LengthUnit) -> String {
    for p in 0..=9 {
        let raw = format_length(nm, unit, p);
        if parse_length(&raw, unit) == Ok(nm) {
            let num = raw.strip_suffix(unit.suffix()).unwrap_or(&raw);
            let short = trim_decimal(num);
            return format!("{short} {}", display_unit_label(unit));
        }
    }
    // Fallback to mm if exact nm is not representable in `unit` within 9 decimals.
    let raw = format_length(nm, LengthUnit::Mm, 6);
    let num = raw.strip_suffix("mm").unwrap_or(&raw);
    format!("{} mm", trim_decimal(num))
}

/// Format a length for a registry command argument (no space, ASCII `"um"`).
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

/// Format an angle for a read-only readout: 1 decimal place, no space before `°` (UIG-124, UIG-126).
pub fn format_angle_readout(udeg: Udeg) -> String {
    let deg = udeg as f64 / UDEG_PER_DEG as f64;
    let rounded = if deg == 0.0 { 0.0 } else { deg };
    format!("{rounded:.1}°")
}

/// Format an angle for an editable field: shortest form that round-trips (UIG-124, UIG-126).
pub fn format_angle_field(udeg: Udeg) -> String {
    let short = format_angle_number(udeg);
    format!("{short}°")
}

fn format_angle_number(udeg: Udeg) -> String {
    let neg = if udeg < 0 { "-" } else { "" };
    let abs = udeg.unsigned_abs();
    let int = abs / (UDEG_PER_DEG as u64);
    let frac = abs % (UDEG_PER_DEG as u64);
    if frac == 0 {
        format!("{neg}{int}")
    } else {
        let full = format!("{neg}{int}.{frac:06}");
        trim_decimal(&full)
    }
}

/// Format a 2D dimension for a read-only readout using `×` and fixed readout precision (UIG-124,
/// UIG-126): e.g. `"50.0000 × 30.0000 mm"`.
pub fn format_size_readout(w: Nm, h: Nm, unit: LengthUnit) -> String {
    let w_s = format_length_readout(w, unit);
    let h_s = format_length_readout(h, unit);
    let suffix = format!(" {}", display_unit_label(unit));
    match (w_s.strip_suffix(&suffix), h_s.strip_suffix(&suffix)) {
        (Some(wn), Some(hn)) => format!("{wn} × {hn}{suffix}"),
        _ => format!("{w_s} × {h_s}"),
    }
}

/// Format an RGBA colour as `#RRGGBB` or `#RRGGBBAA`.
pub fn format_colour(rgba: [u8; 4]) -> String {
    if rgba[3] == 0xFF {
        format!("#{:02X}{:02X}{:02X}", rgba[0], rgba[1], rgba[2])
    } else {
        format!("#{:02X}{:02X}{:02X}{:02X}", rgba[0], rgba[1], rgba[2], rgba[3])
    }
}

/// Parse `#RRGGBB` or `#RRGGBBAA` into `[r, g, b, a]`.
pub fn parse_colour(text: &str) -> Result<[u8; 4], String> {
    let t = text.trim();
    let hex = t
        .strip_prefix('#')
        .ok_or_else(|| "colour must start with '#' (#RRGGBB or #RRGGBBAA)".to_owned())?;
    match hex.len() {
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).map_err(|_| "invalid hex colour".to_owned())?;
            let g = u8::from_str_radix(&hex[2..4], 16).map_err(|_| "invalid hex colour".to_owned())?;
            let b = u8::from_str_radix(&hex[4..6], 16).map_err(|_| "invalid hex colour".to_owned())?;
            Ok([r, g, b, 255])
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).map_err(|_| "invalid hex colour".to_owned())?;
            let g = u8::from_str_radix(&hex[2..4], 16).map_err(|_| "invalid hex colour".to_owned())?;
            let b = u8::from_str_radix(&hex[4..6], 16).map_err(|_| "invalid hex colour".to_owned())?;
            let a = u8::from_str_radix(&hex[6..8], 16).map_err(|_| "invalid hex colour".to_owned())?;
            Ok([r, g, b, a])
        }
        _ => Err("colour must be #RRGGBB or #RRGGBBAA".to_owned()),
    }
}

/// Normalize display unit glyphs (`µm`/`μm` -> `um`, `°` -> `deg`) before calling `ticad_model::expr`.
pub fn normalize_unit_aliases(text: &str) -> String {
    text.replace(['µ', 'μ'], "u").replace('°', "deg")
}

/// Evaluate a length expression (with units and relative forms `+`, `*`, `/`) to nanometres.
pub fn eval_length_expr(text: &str, current: Nm, default_unit: LengthUnit) -> Result<Nm, String> {
    let norm = normalize_unit_aliases(text);
    eval_len(&norm, current, default_unit).map_err(|e| e.message)
}

/// Evaluate an angle expression (in degrees, with `°` or `deg` and relative forms) to `Udeg`.
pub fn eval_angle_expr(text: &str, current: Udeg) -> Result<Udeg, String> {
    let norm = normalize_unit_aliases(text);
    eval_angle(&norm, current).map_err(|e| e.message)
}

/// Evaluate an integer or exact integer ratio expression.
pub fn eval_int_expr(text: &str) -> Result<i64, String> {
    let t = text.trim();
    if let Ok(v) = t.parse::<i64>() {
        return Ok(v);
    }
    let (n, d) = eval_ratio(t).map_err(|e| e.message)?;
    if n % d != 0 {
        return Err("expected a whole number".to_owned());
    }
    i64::try_from(n / d).map_err(|_| "number too large".to_owned())
}

/// Evaluate a finite float or ratio expression.
pub fn eval_float_expr(text: &str) -> Result<f64, String> {
    let t = text.trim();
    if let Ok(v) = t.parse::<f64>() {
        if v.is_finite() {
            return Ok(v);
        }
        return Err("number must be finite".to_owned());
    }
    let (n, d) = eval_ratio(t).map_err(|e| e.message)?;
    let v = (n as f64) / (d as f64);
    if v.is_finite() {
        Ok(v)
    } else {
        Err("number must be finite".to_owned())
    }
}

/// Capitalise the first ASCII lowercase character of `s`, leaving other strings unchanged.
pub fn capitalise_first(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {
            format!("{}{}", first.to_ascii_uppercase(), chars.as_str())
        }
        _ => s.to_owned(),
    }
}

fn format_choice_display(opt: &str) -> String {
    if matches!(opt, "mm" | "mil" | "in" | "µm" | "um") {
        return opt.to_owned();
    }
    capitalise_first(opt)
}

fn format_length_by_mode(nm: Nm, unit: LengthUnit, fixed: bool) -> String {
    if fixed {
        format_length_readout(nm, unit)
    } else {
        format_length_field(nm, unit)
    }
}

fn format_for_edit(
    kind: &FieldKind,
    value: &FieldValue,
    read_only: bool,
    fixed1: bool,
    fixed2: bool,
) -> (String, String) {
    if matches!(value, FieldValue::Mixed) {
        return (String::new(), String::new());
    }
    match (kind, value) {
        (FieldKind::Length { unit, .. }, FieldValue::Length(nm)) => {
            (format_length_by_mode(*nm, *unit, fixed1), String::new())
        }
        (FieldKind::Length { unit, .. }, FieldValue::OptLength(opt)) => (
            match opt {
                Some(nm) => format_length_by_mode(*nm, *unit, fixed1),
                None => String::new(),
            },
            String::new(),
        ),
        (FieldKind::Angle { .. }, FieldValue::Angle(u)) => (
            if read_only {
                format_angle_readout(*u)
            } else {
                format_angle_field(*u)
            },
            String::new(),
        ),
        (FieldKind::Angle { .. }, FieldValue::OptAngle(opt)) => (
            match opt {
                Some(u) => {
                    if read_only {
                        format_angle_readout(*u)
                    } else {
                        format_angle_field(*u)
                    }
                }
                None => String::new(),
            },
            String::new(),
        ),
        (FieldKind::Int, FieldValue::Int(i)) => (format!("{i}"), String::new()),
        (FieldKind::Float { .. }, FieldValue::Float(f)) => (format!("{f}"), String::new()),
        (FieldKind::Float { .. }, FieldValue::OptFloat(opt)) => (
            opt.map_or_else(String::new, |f| format!("{f}")),
            String::new(),
        ),
        (FieldKind::Point { unit }, FieldValue::Point(x, y)) => (
            format_length_by_mode(*x, *unit, fixed1),
            format_length_by_mode(*y, *unit, fixed2),
        ),
        (FieldKind::Size { unit }, FieldValue::Size(w, h)) => {
            if read_only {
                (format_size_readout(*w, *h, *unit), String::new())
            } else {
                (
                    format_length_by_mode(*w, *unit, fixed1),
                    format_length_by_mode(*h, *unit, fixed2),
                )
            }
        }
        (_, FieldValue::Bool(b)) => (b.to_string(), String::new()),
        (_, FieldValue::Text(s)) => (s.clone(), String::new()),
        (_, FieldValue::Colour(rgba)) => (format_colour(*rgba), String::new()),
        (_, FieldValue::Layer(s)) => (s.clone(), String::new()),
        (_, FieldValue::Layers(list)) => (list.join(", "), String::new()),
        (_, FieldValue::Net(s)) => (s.clone(), String::new()),
        _ => (String::new(), String::new()),
    }
}

/// Validate `state.draft` (and `draft2` for 2D fields) against `kind`, returning the canonical
/// command value string on success or an inline error message on failure.
fn validate_and_format_cmd(
    kind: &FieldKind,
    current: &FieldValue,
    state: &FieldState,
) -> Result<(String, String, String), String> {
    let draft = state.draft.as_str();
    let draft2 = state.draft2.as_str();
    let last_committed = state.last_committed.as_str();
    let last_committed2 = state.last_committed2.as_str();
    let fixed1 = state.fixed_precision_lengths && !state.focused1;
    let fixed2 = state.fixed_precision_lengths && !state.focused2;
    let t = draft.trim();
    match kind {
        FieldKind::Length { unit, optional } => {
            if *optional && (t.is_empty() || t == "-") {
                return Ok(("-".to_owned(), String::new(), String::new()));
            }
            let nm = match current {
                FieldValue::Length(nm) | FieldValue::OptLength(Some(nm)) if draft == last_committed => {
                    *nm
                }
                FieldValue::Length(nm) | FieldValue::OptLength(Some(nm)) => {
                    eval_length_expr(t, *nm, *unit)?
                }
                _ => eval_length_expr(t, 0, *unit)?,
            };
            Ok((
                format_length_cmd(nm, *unit),
                format_length_by_mode(nm, *unit, fixed1),
                String::new(),
            ))
        }
        FieldKind::Angle { optional } => {
            if *optional && (t.is_empty() || t == "-") {
                return Ok(("-".to_owned(), String::new(), String::new()));
            }
            let seed = match current {
                FieldValue::Angle(u) | FieldValue::OptAngle(Some(u)) => *u,
                _ => 0,
            };
            let udeg = eval_angle_expr(t, seed)?;
            Ok((
                format_angle_number(udeg),
                format_angle_field(udeg),
                String::new(),
            ))
        }
        FieldKind::Int => {
            let v = eval_int_expr(t)?;
            let s = format!("{v}");
            Ok((s.clone(), s, String::new()))
        }
        FieldKind::Float { optional } => {
            if *optional && (t.is_empty() || t == "-") {
                return Ok(("-".to_owned(), String::new(), String::new()));
            }
            let v = eval_float_expr(t)?;
            let s = format!("{v}");
            Ok((s.clone(), s, String::new()))
        }
        FieldKind::Point { unit } => {
            let (sx, sy, has_exact) = match current {
                FieldValue::Point(x, y) => (*x, *y, true),
                _ => (0, 0, false),
            };
            let x = if has_exact && draft == last_committed {
                sx
            } else {
                eval_length_expr(draft.trim(), sx, *unit)?
            };
            let y = if has_exact && draft2 == last_committed2 {
                sy
            } else {
                eval_length_expr(draft2.trim(), sy, *unit)?
            };
            let cmd = format!("{} {}", format_length_cmd(x, *unit), format_length_cmd(y, *unit));
            Ok((
                cmd,
                format_length_by_mode(x, *unit, fixed1),
                format_length_by_mode(y, *unit, fixed2),
            ))
        }
        FieldKind::Size { unit } => {
            let (sw, sh, has_exact) = match current {
                FieldValue::Size(w, h) => (*w, *h, true),
                _ => (0, 0, false),
            };
            let w = if has_exact && draft == last_committed {
                sw
            } else {
                eval_length_expr(draft.trim(), sw, *unit)?
            };
            let h = if has_exact && draft2 == last_committed2 {
                sh
            } else {
                eval_length_expr(draft2.trim(), sh, *unit)?
            };
            let cmd = format!("{} {}", format_length_cmd(w, *unit), format_length_cmd(h, *unit));
            Ok((
                cmd,
                format_length_by_mode(w, *unit, fixed1),
                format_length_by_mode(h, *unit, fixed2),
            ))
        }
        FieldKind::Text => Ok((draft.to_owned(), draft.to_owned(), String::new())),
        FieldKind::Colour => {
            let rgba = parse_colour(t)?;
            let hex = format_colour(rgba);
            Ok((hex.clone(), hex, String::new()))
        }
        FieldKind::Choice { options } | FieldKind::Layer { options } | FieldKind::Net { options } => {
            if !options.is_empty() && !options.iter().any(|o| o == t) {
                return Err(format!("unknown option '{t}'"));
            }
            Ok((t.to_owned(), t.to_owned(), String::new()))
        }
        FieldKind::TranslatedChoice { options } => {
            if !options.is_empty() && !options.iter().any(|(v, _)| v == t) {
                return Err(format!("unknown option '{t}'"));
            }
            Ok((t.to_owned(), t.to_owned(), String::new()))
        }
        FieldKind::Layers { options } => {
            let mut chosen = Vec::new();
            for part in t.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                if !options.is_empty() && !options.iter().any(|o| o == part) {
                    return Err(format!("unknown layer '{part}'"));
                }
                chosen.push(part.to_owned());
            }
            let joined_cmd = chosen.join(",");
            let joined_disp = chosen.join(", ");
            Ok((joined_cmd, joined_disp, String::new()))
        }
        FieldKind::Check => {
            let b = match t.to_ascii_lowercase().as_str() {
                "true" | "yes" | "on" | "1" => true,
                "false" | "no" | "off" | "0" => false,
                _ => return Err("expected true or false".to_owned()),
            };
            Ok((b.to_string(), b.to_string(), String::new()))
        }
    }
}

/// Render one field control in the right column of a form, returning `Some(new_command_value)`
/// when the user commits an edit.
pub fn render_field(
    ui: &mut Ui,
    id_salt: &str,
    field: &super::FormField,
    state: &mut FieldState,
    tokens: &Tokens,
) -> Option<String> {
    render_field_with_precision(ui, id_salt, field, state, tokens, false)
}

pub fn render_field_with_precision(
    ui: &mut Ui,
    id_salt: &str,
    field: &super::FormField,
    state: &mut FieldState,
    tokens: &Tokens,
    fixed_precision_lengths: bool,
) -> Option<String> {
    let kind = &field.kind;
    let value = &field.value;
    let read_only = field.read_only;
    state.sync_from_value(kind, value, read_only, fixed_precision_lengths);
    let is_mixed = matches!(value, FieldValue::Mixed);

    // UIG-099: a read-only value shall be selectable text, not a disabled field.
    if read_only {
        let text = if is_mixed {
            MIXED_PLACEHOLDER.to_owned()
        } else {
            state.draft.clone()
        };
        let resp = ui.add(
            egui::Label::new(
                RichText::new(&text)
                    .font(tokens.text_body.clone())
                    .color(if is_mixed {
                        tokens.fg_inactive
                    } else {
                        tokens.fg_text
                    }),
            )
            .selectable(true)
            .wrap(),
        );
        crate::a11y::label_response(&resp, egui::accesskit::Role::Label, &text);
        state.rect = Some(resp.rect);
        return None;
    }

    match kind {
        FieldKind::Check => {
            let mut checked = matches!(value, FieldValue::Bool(true));
            let resp = ui.add(
                egui::Checkbox::without_text(&mut checked).indeterminate(is_mixed),
            );
            let a11y_title = strip_title_colon(&field.title);
            crate::a11y::label_response(&resp, egui::accesskit::Role::CheckBox, &a11y_title);
            state.rect = Some(resp.rect);
            if resp.changed() {
                return Some(checked.to_string());
            }
            None
        }
        FieldKind::TranslatedChoice { options } if !options.is_empty() => {
            let selected_text = if is_mixed {
                MIXED_PLACEHOLDER.to_owned()
            } else {
                options
                    .iter()
                    .find(|(v, _)| v == &state.draft)
                    .map(|(_, label)| label.clone())
                    .unwrap_or_else(|| state.draft.clone())
            };
            let mut committed = None;
            let combo_w = ui.available_width().clamp(48.0, 140.0);
            let combo_resp = ComboBox::from_id_salt((id_salt, &field.name))
                .width(combo_w)
                .selected_text(
                    RichText::new(&selected_text)
                        .font(tokens.text_body.clone())
                        .color(if is_mixed {
                            tokens.fg_inactive
                        } else {
                            tokens.fg_text
                        }),
                )
                .height(tokens.control * 8.0)
                .show_ui(ui, |ui| {
                    for (val, label) in options {
                        let is_sel = !is_mixed && state.draft == *val;
                        if ui.selectable_label(is_sel, label).clicked() {
                            state.draft = val.clone();
                            state.last_committed = val.clone();
                            state.dirty = false;
                            state.error = None;
                            committed = Some(val.clone());
                        }
                    }
                });
            let base_title = strip_title_colon(&field.title);
            let combo_label = if is_mixed {
                format!("{base_title}: {MIXED_PLACEHOLDER}")
            } else {
                format!("{base_title}: {selected_text}")
            };
            crate::a11y::label_response(
                &combo_resp.response,
                egui::accesskit::Role::ComboBox,
                &combo_label,
            );
            state.rect = Some(combo_resp.response.rect);
            committed
        }
        FieldKind::Choice { options } | FieldKind::Layer { options } | FieldKind::Net { options }
            if !options.is_empty() =>
        {
            let capitalise_choice = matches!(kind, FieldKind::Choice { .. });
            let selected_text = if is_mixed {
                MIXED_PLACEHOLDER.to_owned()
            } else if capitalise_choice {
                format_choice_display(&state.draft)
            } else {
                state.draft.clone()
            };
            let mut committed = None;
            let combo_w = ui.available_width().clamp(48.0, 140.0);
            let combo_resp = ComboBox::from_id_salt((id_salt, &field.name))
                .width(combo_w)
                .selected_text(RichText::new(&selected_text).font(tokens.text_body.clone()).color(
                    if is_mixed {
                        tokens.fg_inactive
                    } else {
                        tokens.fg_text
                    },
                ))
                .height(tokens.control * 8.0)
                .show_ui(ui, |ui| {
                    for opt in options {
                        let is_sel = !is_mixed && state.draft == *opt;
                        let label = if capitalise_choice {
                            format_choice_display(opt)
                        } else {
                            opt.clone()
                        };
                        if ui.selectable_label(is_sel, label).clicked() {
                            state.draft = opt.clone();
                            state.last_committed = opt.clone();
                            state.dirty = false;
                            state.error = None;
                            committed = Some(opt.clone());
                        }
                    }
                });
            let base_title = strip_title_colon(&field.title);
            let combo_label = if is_mixed {
                format!("{base_title}: {MIXED_PLACEHOLDER}")
            } else {
                format!("{base_title}: {selected_text}")
            };
            crate::a11y::label_response(
                &combo_resp.response,
                egui::accesskit::Role::ComboBox,
                &combo_label,
            );
            state.rect = Some(combo_resp.response.rect);
            committed
        }
        FieldKind::Colour => render_colour_field(ui, kind, value, is_mixed, state, tokens),
        FieldKind::Point { .. } | FieldKind::Size { .. } => {
            render_pair_field(ui, kind, value, is_mixed, state, tokens)
        }
        _ => {
            let a11y_title = strip_title_colon(&field.title);
            render_text_field(ui, &a11y_title, kind, value, is_mixed, state, tokens)
        }
    }
}

fn render_text_field(
    ui: &mut Ui,
    title: &str,
    kind: &FieldKind,
    value: &FieldValue,
    is_mixed: bool,
    state: &mut FieldState,
    tokens: &Tokens,
) -> Option<String> {
    let escape_pressed = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));

    ui.vertical(|ui| {
        let hint = if is_mixed && !state.dirty {
            MIXED_PLACEHOLDER
        } else {
            ""
        };
        let had_error = state.error.is_some();
        let te_resp = draw_validated_text_edit(
            ui,
            &mut state.draft,
            hint,
            had_error,
            tokens,
            ui.available_width(),
        );
        crate::a11y::label_response(&te_resp, egui::accesskit::Role::TextInput, title);
        state.rect = Some(te_resp.rect);

        if te_resp.changed() {
            state.dirty = true;
        }
        state.focused1 = te_resp.has_focus();
        if te_resp.gained_focus()
            && !state.dirty
            && state.fixed_precision_lengths
            && let (
                FieldKind::Length { unit, .. },
                FieldValue::Length(nm) | FieldValue::OptLength(Some(nm)),
            ) = (kind, value)
        {
            let exact = format_length_field(*nm, *unit);
            state.draft = exact.clone();
            state.last_committed = exact;
        }

        let committed = handle_commit_or_revert(&te_resp, enter_pressed, escape_pressed, kind, value, state);
        if state.error.is_some() && !had_error {
            ui.ctx().request_repaint();
        }
        if let Some(err) = &state.error {
            ui.add_space(tokens.space_s * 0.5);
            ui.label(
                RichText::new(err)
                    .font(tokens.text_small.clone())
                    .color(tokens.fg_negative),
            );
        }
        committed
    })
    .inner
}

fn render_pair_field(
    ui: &mut Ui,
    kind: &FieldKind,
    value: &FieldValue,
    is_mixed: bool,
    state: &mut FieldState,
    tokens: &Tokens,
) -> Option<String> {
    let escape_pressed = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));
    let sep = match kind {
        FieldKind::Size { .. } => "×",
        _ => ",",
    };

    ui.vertical(|ui| {
        let had_error = state.error.is_some();
        let (r1, r2) = ui
            .horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = tokens.space_s;
                let half = ((ui.available_width() - tokens.space_s * 2.0 - 12.0) * 0.5).max(48.0);
                let hint = if is_mixed && !state.dirty {
                    MIXED_PLACEHOLDER
                } else {
                    ""
                };
                let r1 = draw_validated_text_edit(ui, &mut state.draft, hint, had_error, tokens, half);
                ui.label(RichText::new(sep).font(tokens.text_body.clone()).color(tokens.fg_inactive));
                let r2 = draw_validated_text_edit(ui, &mut state.draft2, hint, had_error, tokens, half);
                (r1, r2)
            })
            .inner;

        state.rect = Some(r1.rect.union(r2.rect));
        if r1.changed() || r2.changed() {
            state.dirty = true;
        }
        state.focused1 = r1.has_focus();
        state.focused2 = r2.has_focus();
        if !state.dirty && state.fixed_precision_lengths {
            if r1.gained_focus()
                && let Some((nm, unit)) = pair_coord_value(kind, value, 0)
            {
                let exact = format_length_field(nm, unit);
                state.draft = exact.clone();
                state.last_committed = exact;
            }
            if r2.gained_focus()
                && let Some((nm, unit)) = pair_coord_value(kind, value, 1)
            {
                let exact = format_length_field(nm, unit);
                state.draft2 = exact.clone();
                state.last_committed2 = exact;
            }
        }

        let committed = if escape_pressed
            && (r1.has_focus() || r2.has_focus() || r1.lost_focus() || r2.lost_focus())
        {
            state.revert();
            r1.surrender_focus();
            r2.surrender_focus();
            None
        } else {
            let focused = r1.has_focus() || r2.has_focus();
            let lost_focus_outside = (r1.lost_focus() || r2.lost_focus()) && !focused;
            let should_commit = state.dirty && ((enter_pressed && focused) || lost_focus_outside);
            if should_commit {
                try_commit_state(kind, value, state)
            } else {
                None
            }
        };

        if state.error.is_some() && !had_error {
            ui.ctx().request_repaint();
        }
        if let Some(err) = &state.error {
            ui.add_space(tokens.space_s * 0.5);
            ui.label(
                RichText::new(err)
                    .font(tokens.text_small.clone())
                    .color(tokens.fg_negative),
            );
        }
        committed
    })
    .inner
}

fn render_colour_field(
    ui: &mut Ui,
    kind: &FieldKind,
    value: &FieldValue,
    is_mixed: bool,
    state: &mut FieldState,
    tokens: &Tokens,
) -> Option<String> {
    let escape_pressed = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));

    ui.vertical(|ui| {
        let had_error = state.error.is_some();
        let te_resp = ui
            .horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = tokens.space_s;
                let swatch_size = Vec2::splat(tokens.control);
                let (swatch_rect, _) = ui.allocate_exact_size(swatch_size, egui::Sense::hover());
                let fill = parse_colour(&state.draft)
                    .map(crate::tokens::user_colour)
                    .unwrap_or(tokens.bg_view);
                ui.painter().rect_filled(swatch_rect, tokens.radius, fill);
                ui.painter().rect_stroke(
                    swatch_rect,
                    tokens.radius,
                    Stroke::new(1.0, tokens.border_control),
                    egui::StrokeKind::Inside,
                );

                let hint = if is_mixed && !state.dirty {
                    MIXED_PLACEHOLDER
                } else {
                    "#RRGGBB"
                };
                let width = ui.available_width().max(64.0);
                draw_validated_text_edit(ui, &mut state.draft, hint, had_error, tokens, width)
            })
            .inner;

        state.rect = Some(te_resp.rect);
        if te_resp.changed() {
            state.dirty = true;
        }
        let committed = handle_commit_or_revert(&te_resp, enter_pressed, escape_pressed, kind, value, state);
        if state.error.is_some() && !had_error {
            ui.ctx().request_repaint();
        }
        if let Some(err) = &state.error {
            ui.add_space(tokens.space_s * 0.5);
            ui.label(
                RichText::new(err)
                    .font(tokens.text_small.clone())
                    .color(tokens.fg_negative),
            );
        }
        committed
    })
    .inner
}

fn draw_validated_text_edit(
    ui: &mut Ui,
    buf: &mut String,
    hint: &str,
    has_error: bool,
    tokens: &Tokens,
    width: f32,
) -> egui::Response {
    ui.scope(|ui| {
        if has_error {
            let err_stroke = Stroke::new(1.5, tokens.fg_negative);
            let visuals = &mut ui.style_mut().visuals;
            visuals.widgets.inactive.bg_stroke = err_stroke;
            visuals.widgets.hovered.bg_stroke = err_stroke;
            visuals.widgets.active.bg_stroke = err_stroke;
        }
        let mut te = TextEdit::singleline(buf)
            .font(tokens.text_body.clone())
            .desired_width(width)
            .min_size(Vec2::new(48.0, tokens.control));
        if !hint.is_empty() {
            te = te.hint_text(RichText::new(hint).color(tokens.fg_inactive));
        }
        ui.add(te)
    })
    .inner
}

fn handle_commit_or_revert(
    resp: &egui::Response,
    enter_pressed: bool,
    escape_pressed: bool,
    kind: &FieldKind,
    value: &FieldValue,
    state: &mut FieldState,
) -> Option<String> {
    if escape_pressed && (resp.has_focus() || resp.lost_focus()) {
        state.revert();
        resp.surrender_focus();
        return None;
    }

    let commit_on_enter = enter_pressed && (resp.has_focus() || resp.lost_focus());
    let commit_on_blur = resp.lost_focus();
    if state.dirty && (commit_on_enter || commit_on_blur) {
        return try_commit_state(kind, value, state);
    }
    None
}

fn pair_coord_value(kind: &FieldKind, value: &FieldValue, idx: usize) -> Option<(Nm, LengthUnit)> {
    match (kind, value) {
        (FieldKind::Point { unit }, FieldValue::Point(x, y)) => {
            Some((if idx == 0 { *x } else { *y }, *unit))
        }
        (FieldKind::Size { unit }, FieldValue::Size(w, h)) => {
            Some((if idx == 0 { *w } else { *h }, *unit))
        }
        _ => None,
    }
}

fn try_commit_state(
    kind: &FieldKind,
    value: &FieldValue,
    state: &mut FieldState,
) -> Option<String> {
    match validate_and_format_cmd(kind, value, state) {
        Ok((cmd_val, disp1, disp2)) => {
            state.draft = disp1.clone();
            state.draft2 = disp2.clone();
            state.last_committed = disp1;
            state.last_committed2 = disp2;
            state.dirty = false;
            state.error = None;
            Some(cmd_val)
        }
        Err(msg) => {
            state.error = Some(msg);
            None
        }
    }
}

/// Strip a trailing label colon from a field title (including inside qps `[...: ···]` brackets).
pub(crate) fn strip_title_colon(title: &str) -> String {
    if let Some(inner) = title.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let trimmed_dots = inner.trim_end_matches('·');
        let dots_suffix = &inner[trimmed_dots.len()..];
        let trimmed_ws = trimmed_dots.trim_end();
        let ws_suffix = &trimmed_dots[trimmed_ws.len()..];
        if let Some(without_colon) = trimmed_ws.strip_suffix(':') {
            return format!("[{without_colon}{ws_suffix}{dots_suffix}]");
        }
        return title.to_owned();
    }
    title.trim_end_matches(':').to_owned()
}

#[cfg(test)]
mod tests {
    use super::strip_title_colon;

    #[test]
    fn strip_title_colon_handles_plain_and_qps() {
        assert_eq!(strip_title_colon("Via shoving:"), "Via shoving");
        assert_eq!(strip_title_colon("Via shoving"), "Via shoving");
        assert_eq!(
            strip_title_colon("[Vīå şħøvīñğ: ····]"),
            "[Vīå şħøvīñğ ····]"
        );
        assert_eq!(strip_title_colon("[Vīå şħøvīñğ:]"), "[Vīå şħøvīñğ]");
        assert_eq!(
            strip_title_colon("[Vīå şħøvīñğ ····]"),
            "[Vīå şħøvīñğ ····]"
        );
    }
}
