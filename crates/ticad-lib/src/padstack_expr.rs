//! Parametric padstack sizing (REQ_LIB_035, ARCH_LIB_003): a dependent dimension of a pad or via
//! may be an expression over the base size and drill, evaluated by the units expression
//! evaluator (ARCH_UNIT_001).
//!
//! The dimensions are the ones of [`Dependent`], set through the properties `Mask_Margin`,
//! `Paste_Margin`, `Thermal_Gap`, `Anti_Pad` and `Layer_Size`. A text that names a variable is
//! an expression; it is kept as written in [`Padstack::sizing`], and the number it gives is kept
//! where a fixed number would be, so nothing that reads a pad has to know. A plain number drops
//! the expression.
//!
//! Variables: `size` (the side being computed; for a single value the smaller side), `width`,
//! `height`, `drill` (as `size`, of the hole), and the other dimensions `mask`, `paste`,
//! `thermal_gap`, and, inside a per-layer size, `anti_pad` and `layer_size` of the same layer.
//! A per-layer size may be one expression for both sides or `WIDTHxHEIGHT`.

use std::collections::BTreeMap;
use std::fmt;
use ticad_model::board::{PadShape, Via};
use ticad_model::expr;
use ticad_model::layer::LayerId;
use ticad_model::numeric::LengthUnit;
use ticad_model::pad::Pad;
use ticad_model::padstack::{Dependent, Padstack};
use ticad_model::units::{fmt_mm, Nm};
use ticad_model::Item;

const VARIABLES: [&str; 9] = ["size", "width", "height", "drill", "mask", "paste", "thermal_gap", "anti_pad", "layer_size"];
const UNITS: [&str; 4] = ["mm", "mil", "in", "um"];

/// An expression that cannot be used, with the property (and layer) it belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SizingError {
    pub field: String,
    pub message: String,
}

impl fmt::Display for SizingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.field, self.message)
    }
}

impl std::error::Error for SizingError {}

/// What has a padstack with dependent dimensions: a pad or a via.
pub trait PadstackOwner: Clone {
    fn padstack(&self) -> &Padstack;
    fn padstack_mut(&mut self) -> &mut Padstack;
    /// The base copper size.
    fn base_size(&self) -> (Nm, Nm);
    /// The hole, when there is one.
    fn hole(&self) -> Option<(Nm, Nm)>;
    /// The fixed-number place of `Mask`, `Paste` or `ThermalGap`; `None` when the owner has no
    /// such dimension.
    fn single(&mut self, d: Dependent) -> Option<&mut Option<Nm>>;
}

impl PadstackOwner for Pad {
    fn padstack(&self) -> &Padstack {
        &self.padstack
    }
    fn padstack_mut(&mut self) -> &mut Padstack {
        &mut self.padstack
    }
    fn base_size(&self) -> (Nm, Nm) {
        self.size
    }
    fn hole(&self) -> Option<(Nm, Nm)> {
        self.drill.as_ref().map(|d| d.size).filter(|s| s.0 > 0 && s.1 > 0)
    }
    fn single(&mut self, d: Dependent) -> Option<&mut Option<Nm>> {
        match d {
            Dependent::Mask => Some(&mut self.mask_margin),
            Dependent::Paste => Some(&mut self.mask_paste.paste_margin),
            Dependent::ThermalGap => Some(&mut self.thermal_gap),
            Dependent::AntiPad(_) | Dependent::LayerSize(_) => None,
        }
    }
}

impl PadstackOwner for Via {
    fn padstack(&self) -> &Padstack {
        &self.padstack
    }
    fn padstack_mut(&mut self) -> &mut Padstack {
        &mut self.padstack
    }
    fn base_size(&self) -> (Nm, Nm) {
        (self.size, self.size)
    }
    fn hole(&self) -> Option<(Nm, Nm)> {
        (self.drill > 0).then_some((self.drill, self.drill))
    }
    fn single(&mut self, _: Dependent) -> Option<&mut Option<Nm>> {
        None
    }
}

/// The runs of letters and underscores of `text`, with their byte positions.
fn words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let is_word = |c: char| c.is_ascii_alphabetic() || c == '_';
    let mut rest = 0;
    std::iter::from_fn(move || {
        let start = rest + text[rest..].find(is_word)?;
        let end = text[start..].find(|c| !is_word(c)).map_or(text.len(), |n| start + n);
        rest = end;
        Some((start, &text[start..end]))
    })
}

/// Whether `text` names a variable, so it is an expression and not a fixed value.
pub fn is_expression(text: &str) -> bool {
    words(text).any(|(_, w)| VARIABLES.contains(&w))
}

/// What setting one dimension property does: the text for the property itself, with each
/// expression replaced by a number that `resolve` overwrites, and the expressions to record.
pub struct PropertyChange {
    plain: String,
    /// Every expression of this kind is dropped first: the property replaces all its values.
    drop_all: Option<fn(&Dependent) -> bool>,
    /// In order: the expression of a dimension, or `None` for a fixed value.
    set: Vec<(Dependent, Option<String>)>,
}

impl PropertyChange {
    /// The change `name=text` makes; `None` when `name` is not a dimension that can follow an
    /// expression. A text without an expression is passed through unchanged.
    pub fn parse(name: &str, text: &str) -> Option<PropertyChange> {
        let single = match name {
            "Mask_Margin" => Some(Dependent::Mask),
            "Paste_Margin" => Some(Dependent::Paste),
            "Thermal_Gap" => Some(Dependent::ThermalGap),
            "Anti_Pad" | "Layer_Size" => None,
            _ => return None,
        };
        let mut change = PropertyChange { plain: text.to_owned(), drop_all: None, set: Vec::new() };
        if let Some(d) = single {
            let expr = is_expression(text).then(|| text.trim().to_owned());
            if expr.is_some() {
                change.plain = "0".to_owned();
            }
            change.set.push((d, expr));
            return Some(change);
        }
        // Per layer: `F.Cu:shape:size[:ratios],...` for anti-pads, `F.Cu:size,...` for sizes.
        let (size_at, dimension): (usize, fn(LayerId) -> Dependent) =
            if name == "Anti_Pad" { (2, Dependent::AntiPad) } else { (1, Dependent::LayerSize) };
        if name == "Anti_Pad" {
            change.drop_all = Some(|d| matches!(d, Dependent::AntiPad(_)));
        } else if text.trim().is_empty() {
            change.drop_all = Some(|d| matches!(d, Dependent::LayerSize(_)));
        }
        let mut entries = Vec::new();
        let mut replaced = false;
        for entry in text.split(',') {
            let mut parts: Vec<&str> = entry.split(':').collect();
            if let (Some(layer), Some(size)) = (LayerId::from_name(parts[0]), parts.get(size_at).copied()) {
                // `x` separates width from height, so `widthx2` names `width`.
                let expr = size.split('x').any(is_expression).then(|| size.trim().to_owned());
                if expr.is_some() {
                    parts[size_at] = "1";
                    replaced = true;
                }
                change.set.push((dimension(layer), expr));
            }
            entries.push(parts.join(":"));
        }
        if replaced {
            change.plain = entries.join(",");
        }
        Some(change)
    }

    pub fn plain(&self) -> &str {
        &self.plain
    }

    /// Record the expressions on `ps`, after the property itself has taken [`Self::plain`].
    pub fn record(&self, ps: &mut Padstack) {
        if let Some(drop) = self.drop_all {
            ps.sizing.retain(|d, _| !drop(d));
        }
        for (d, expr) in &self.set {
            match expr {
                Some(e) => ps.sizing.insert(*d, e.clone()),
                None => ps.sizing.remove(d),
            };
        }
    }
}

fn property(d: Dependent) -> String {
    match d {
        Dependent::Mask => "Mask_Margin".to_owned(),
        Dependent::Paste => "Paste_Margin".to_owned(),
        Dependent::ThermalGap => "Thermal_Gap".to_owned(),
        Dependent::AntiPad(l) => format!("Anti_Pad {}", l.name()),
        Dependent::LayerSize(l) => format!("Layer_Size {}", l.name()),
    }
}

fn variable(d: Dependent) -> &'static str {
    match d {
        Dependent::Mask => "mask",
        Dependent::Paste => "paste",
        Dependent::ThermalGap => "thermal_gap",
        Dependent::AntiPad(_) => "anti_pad",
        Dependent::LayerSize(_) => "layer_size",
    }
}

fn layer_of(d: Dependent) -> Option<LayerId> {
    match d {
        Dependent::AntiPad(l) | Dependent::LayerSize(l) => Some(l),
        _ => None,
    }
}

/// The side of a size: 0 is the width, 1 the height.
fn side(size: (Nm, Nm), axis: usize) -> Nm {
    if axis == 0 {
        size.0
    } else {
        size.1
    }
}

struct Evaluator<'a, T> {
    owner: &'a mut T,
    done: BTreeMap<(Dependent, usize), Nm>,
    active: Vec<Dependent>,
}

impl<T: PadstackOwner> Evaluator<'_, T> {
    /// The value of `d`: its expression's, or else its fixed number. `axis` is the side of a
    /// per-layer size and 0 for a single value.
    fn value(&mut self, d: Dependent, axis: usize) -> Result<Nm, SizingError> {
        if let Some(v) = self.done.get(&(d, axis)) {
            return Ok(*v);
        }
        let Some(text) = self.owner.padstack().sizing.get(&d).cloned() else { return self.fixed(d, axis) };
        let fail = |message: String| SizingError { field: property(d), message };
        if self.active.contains(&d) {
            let mut chain: Vec<&str> = self.active.iter().map(|a| variable(*a)).collect();
            chain.push(variable(d));
            return Err(fail(format!("cyclic reference: {}", chain.join(" -> "))));
        }
        self.active.push(d);
        let per_layer = layer_of(d).is_some();
        let part = match text.split_once('x') {
            Some((w, h)) if per_layer => [w, h][axis],
            _ => text.as_str(),
        };
        let v = self.evaluate(part, d, axis)?;
        self.active.pop();
        if per_layer && v <= 0 {
            return Err(fail(format!("the size must be greater than zero, not {} mm", fmt_mm(v))));
        }
        if d == Dependent::ThermalGap && v < 0 {
            return Err(fail(format!("the gap cannot be negative ({} mm)", fmt_mm(v))));
        }
        self.done.insert((d, axis), v);
        Ok(v)
    }

    fn evaluate(&mut self, text: &str, d: Dependent, axis: usize) -> Result<Nm, SizingError> {
        let fail = |message: String| SizingError { field: property(d), message };
        let text = text.trim();
        // These forms apply to a current value, so each recomputation would build on the last.
        if text.starts_with(['+', '*', '/']) {
            return Err(fail("an expression cannot start with '+', '*' or '/'".to_owned()));
        }
        let mut out = String::new();
        let mut copied = 0;
        for (at, word) in words(text) {
            if UNITS.iter().any(|u| word.eq_ignore_ascii_case(u)) {
                continue;
            }
            let v = self.variable(word, d, axis)?;
            out.push_str(&text[copied..at]);
            out.push_str(&format!("({}mm)", fmt_mm(v)));
            copied = at + word.len();
        }
        out.push_str(&text[copied..]);
        expr::eval(&out, 0, LengthUnit::Mm).map_err(|e| fail(format!("{} in '{text}'", e.message)))
    }

    /// The value of the name `word` in the expression of `d`.
    fn variable(&mut self, word: &str, d: Dependent, axis: usize) -> Result<Nm, SizingError> {
        let fail = |message: String| SizingError { field: property(d), message };
        let layer = layer_of(d);
        let base = self.owner.base_size();
        // A single value takes the smaller side, as a paste ratio does.
        let along = |size: (Nm, Nm)| if layer.is_some() { side(size, axis) } else { size.0.min(size.1) };
        let other = match word {
            "size" => return Ok(along(base)),
            "width" => return Ok(base.0),
            "height" => return Ok(base.1),
            "drill" => return self.owner.hole().map(along).ok_or_else(|| fail("drill: there is no hole".to_owned())),
            "mask" => Dependent::Mask,
            "paste" => Dependent::Paste,
            "thermal_gap" => Dependent::ThermalGap,
            "anti_pad" | "layer_size" => {
                let Some(l) = layer else { return Err(fail(format!("{word} is per layer and cannot be used here"))) };
                if word == "anti_pad" {
                    Dependent::AntiPad(l)
                } else {
                    Dependent::LayerSize(l)
                }
            }
            _ => return Err(fail(format!("unknown name '{word}' (use {})", VARIABLES.join(", ")))),
        };
        self.value(other, if layer_of(other).is_some() { axis } else { 0 })
    }

    fn fixed(&mut self, d: Dependent, axis: usize) -> Result<Nm, SizingError> {
        let v = match d {
            Dependent::AntiPad(l) => self.owner.padstack().anti_pad_on(l).map(|s| side(s.size, axis)),
            Dependent::LayerSize(l) => {
                let own = self.owner.padstack().layer_shape(l).map(|s| s.size);
                Some(side(own.unwrap_or(self.owner.base_size()), axis))
            }
            _ => self.owner.single(d).and_then(|v| *v),
        };
        v.ok_or_else(|| {
            let field = property(self.active.last().copied().unwrap_or(d));
            SizingError { field, message: format!("{} is not set", variable(d)) }
        })
    }
}

/// `owner` with every expression recomputed from its base size and drill. An expression whose
/// shape is gone is dropped. Fails, naming the field, on an expression that cannot be evaluated,
/// a cyclic reference, or a result the dimension cannot take.
pub fn resolve<T: PadstackOwner>(owner: &T) -> Result<T, SizingError> {
    let mut out = owner.clone();
    if owner.padstack().sizing.is_empty() {
        return Ok(out);
    }
    let ps = out.padstack_mut();
    let (layers, extra) = (&ps.layers, &ps.extra);
    ps.sizing.retain(|d, _| match d {
        Dependent::AntiPad(l) => extra.iter().any(|(x, e)| x == l && e.anti_pad.is_some()),
        Dependent::LayerSize(l) => layers.iter().any(|(x, _)| x == l),
        _ => true,
    });
    let dimensions: Vec<Dependent> = ps.sizing.keys().copied().collect();
    let mut source = out.clone();
    let mut eval = Evaluator { owner: &mut source, done: BTreeMap::new(), active: Vec::new() };
    for d in dimensions {
        let Some(layer) = layer_of(d) else {
            let v = eval.value(d, 0)?;
            let slot = out.single(d).ok_or_else(|| SizingError { field: property(d), message: "a via has no such dimension".to_owned() })?;
            *slot = Some(v);
            continue;
        };
        let size = (eval.value(d, 0)?, eval.value(d, 1)?);
        let ps = out.padstack_mut();
        let shape = match d {
            Dependent::AntiPad(_) => ps.extra.iter_mut().find(|(l, _)| *l == layer).and_then(|(_, e)| e.anti_pad.as_mut()),
            _ => ps.layers.iter_mut().find(|(l, _)| *l == layer).map(|(_, s)| s),
        };
        if let Some(shape) = shape {
            if shape.shape == PadShape::Circle && size.0 != size.1 {
                let message = format!("a circle needs equal sides, not {} x {} mm", fmt_mm(size.0), fmt_mm(size.1));
                return Err(SizingError { field: property(d), message });
            }
            shape.size = size;
        }
    }
    Ok(out)
}

/// [`PropertyChange::parse`] for setting `name` on `item`: only a pad or a via has dimensions.
pub fn change_for(item: &Item, name: &str, text: &str) -> Option<PropertyChange> {
    matches!(item, Item::Pad(_) | Item::Via(_)).then(|| PropertyChange::parse(name, text)).flatten()
}

/// [`PropertyChange::record`] on the padstack of `item`.
pub fn record_item(item: &mut Item, change: &PropertyChange) {
    match item {
        Item::Pad(p) => change.record(&mut p.padstack),
        Item::Via(v) => change.record(&mut v.padstack),
        _ => {}
    }
}

/// [`resolve`] in place, after any property of `item` has changed; other items are left alone.
pub fn resolve_item(item: &mut Item) -> Result<(), SizingError> {
    match item {
        Item::Pad(p) => *p = resolve(p)?,
        Item::Via(v) => *v = resolve(v)?,
        _ => {}
    }
    Ok(())
}
