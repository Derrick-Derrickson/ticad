//! Parameter specs and typing of incoming values.

use crate::units::DisplayUnits;
use ticad_engine::command::{Params, Value};
use ticad_model::expr;
use ticad_model::numeric::{NumError, UDEG_PER_DEG};

fn with_cause(msg: String, e: &NumError) -> String {
    format!("{msg} ({e})")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamType {
    Text,
    Int,
    Num,
    Bool,
    /// Text is an arithmetic expression (`ticad_model::expr`), bare numbers are mm; stored as nanometres.
    Length,
    /// Degrees, optional `deg` suffix.
    Angle,
    /// Comma-separated text values (a JSON array over MCP), e.g. `F.Cu,B.Cu`.
    TextList,
    /// Comma-separated numbers in mm (a JSON array over MCP), e.g. `x0,y0,x1,y1`.
    NumList,
    /// Whitespace-separated `x,y` points in mm (a JSON array of pairs over MCP).
    PointList,
}

impl ParamType {
    pub fn name(self) -> &'static str {
        match self {
            ParamType::Text => "text",
            ParamType::Int => "int",
            ParamType::Num => "number",
            ParamType::Bool => "bool",
            ParamType::Length => "length",
            ParamType::Angle => "angle",
            ParamType::TextList => "list of text",
            ParamType::NumList => "list of numbers",
            ParamType::PointList => "list of points",
        }
    }
}

/// One declared parameter. Plain data; `default: None` and `keep` unset means the parameter is
/// required. `keep` marks an optional parameter with no default: left out, it is simply absent from
/// the bound params (the handler keeps the current value) and front-ends publish no default.
#[derive(Clone, Debug)]
pub struct ParamSpec {
    pub name: String,
    pub ty: ParamType,
    pub unit: Option<String>,
    pub default: Option<Value>,
    pub keep: bool,
    /// Trailing words (text only): in tl, positional values past this parameter and `name=value`
    /// words that name no declared parameter are appended to it, space-separated, so bare `k=v`
    /// settings keep working. MCP and `Params` callers pass it as one string.
    pub rest: bool,
    /// What the parameter means and the formats it takes (`.doc(..)`). Served as the parameter's
    /// description to MCP agents, so it names the accepted values and the defaults.
    pub doc: String,
    /// Allowed values for an enumerated parameter (used by UI combo boxes).
    pub choices: Vec<String>,
}

impl ParamSpec {
    pub fn required(name: &str, ty: ParamType) -> ParamSpec {
        ParamSpec { name: name.into(), ty, unit: None, default: None, keep: false, rest: false, doc: String::new(), choices: Vec::new() }
    }
    pub fn optional(name: &str, ty: ParamType, default: Value) -> ParamSpec {
        ParamSpec { name: name.into(), ty, unit: None, default: Some(default), keep: false, rest: false, doc: String::new(), choices: Vec::new() }
    }
    /// Optional with no default: absent from the bound params when not given.
    pub fn optional_keep(name: &str, ty: ParamType) -> ParamSpec {
        ParamSpec { name: name.into(), ty, unit: None, default: None, keep: true, rest: false, doc: String::new(), choices: Vec::new() }
    }
    pub fn is_required(&self) -> bool {
        self.default.is_none() && !self.keep
    }
    /// Mark this text parameter as the trailing-words parameter (see `rest`).
    pub fn rest(mut self) -> ParamSpec {
        self.rest = true;
        self
    }
    pub fn unit(mut self, unit: &str) -> ParamSpec {
        self.unit = Some(unit.into());
        self
    }
    /// Set the description (see `doc`).
    pub fn doc(mut self, doc: &str) -> ParamSpec {
        self.doc = doc.into();
        self
    }
    /// Set the allowed choice values for an enumerated parameter.
    pub fn choices<I, S>(mut self, choices: I) -> ParamSpec
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.choices = choices.into_iter().map(Into::into).collect();
        self
    }
}

fn is_relative(t: &str) -> bool {
    t.starts_with(['+', '*', '/'])
}

fn no_base(msg: String) -> String {
    format!("{msg} (relative forms such as '+x' or '*x' are not supported here: no current value is available)")
}

fn parse_text(cmd: &str, p: &ParamSpec, s: &str, units: &DisplayUnits) -> Result<Value, String> {
    let bad = || format!("{cmd}: parameter '{}' expects {}, got '{s}'", p.name, p.ty.name());
    let t = s.trim();
    match p.ty {
        // Lists stay text here; the handler splits them as it always has.
        ParamType::Text | ParamType::TextList | ParamType::NumList | ParamType::PointList => Ok(Value::Text(s.to_string())),
        // Dimensionless arithmetic (`2*3`, `(1+2)/2`) via the shared evaluator; an Int must come out
        // integral.
        ParamType::Int => {
            let (n, d) = expr::eval_ratio(t).map_err(|e| with_cause(bad(), &e))?;
            if d != 1 {
                return Err(format!("{} (the result is not a whole number)", bad()));
            }
            i64::try_from(n).map(Value::Int).map_err(|_| format!("{} (number too large)", bad()))
        }
        ParamType::Num => {
            let (n, d) = expr::eval_ratio(t).map_err(|e| with_cause(bad(), &e))?;
            Ok(Value::Num(n as f64 / d as f64))
        }
        ParamType::Bool => match t {
            "true" | "yes" | "on" | "1" => Ok(Value::Bool(true)),
            "false" | "no" | "off" | "0" => Ok(Value::Bool(false)),
            _ => Err(bad()),
        },
        // Arithmetic and unit suffixes via the shared evaluator; a bare number is in the display unit. Relative forms (`+0.5`, `*2`) are
        // rejected: the spec default is not the edited object's current value, so applying them to
        // it would silently give a wrong result. Revisit once callers can supply the current value.
        ParamType::Length => {
            if is_relative(t) {
                return Err(no_base(bad()));
            }
            expr::eval(t, 0, units.unit).map(Value::Length).map_err(|e| with_cause(bad(), &e))
        }
        ParamType::Angle => {
            if is_relative(t) {
                return Err(no_base(bad()));
            }
            expr::eval_angle(t, 0).map(|u| Value::Angle(u as f64 / UDEG_PER_DEG as f64)).map_err(|e| with_cause(bad(), &e))
        }
    }
}

fn matches_type(ty: ParamType, v: &Value) -> bool {
    matches!(
        (ty, v),
        (ParamType::Text | ParamType::TextList | ParamType::NumList | ParamType::PointList, Value::Text(_))
            | (ParamType::Int, Value::Int(_))
            | (ParamType::Num, Value::Num(_) | Value::Int(_))
            | (ParamType::Bool, Value::Bool(_))
            | (ParamType::Length, Value::Length(_))
            | (ParamType::Angle, Value::Angle(_) | Value::Num(_) | Value::Int(_))
    )
}

/// Check `given` against `specs`: unknown names and missing required ones are errors, text values
/// are parsed to the declared type, defaults fill the rest. Errors are one clear sentence.
pub fn bind(cmd: &str, specs: &[ParamSpec], given: &Params, units: &DisplayUnits) -> Result<Params, String> {
    for name in given.0.keys() {
        if !specs.iter().any(|s| &s.name == name) {
            let known: Vec<&str> = specs.iter().map(|s| s.name.as_str()).collect();
            return Err(format!("{cmd}: unknown parameter '{name}' (known: {})", if known.is_empty() { "none".into() } else { known.join(", ") }));
        }
    }
    let mut out = Params::new();
    for s in specs {
        let v = match given.get(&s.name) {
            Some(Value::Text(t)) if s.ty != ParamType::Text => parse_text(cmd, s, t, units)?,
            Some(v) if matches_type(s.ty, v) => match (s.ty, v) {
                (ParamType::Num, Value::Int(i)) => Value::Num(*i as f64),
                (ParamType::Angle, Value::Int(i)) => Value::Angle(*i as f64),
                (ParamType::Angle, Value::Num(n)) => Value::Angle(*n),
                _ => v.clone(),
            },
            Some(_) => return Err(format!("{cmd}: parameter '{}' expects {}, got a value of another type", s.name, s.ty.name())),
            None => match &s.default {
                Some(d) => d.clone(),
                None if s.keep => continue,
                None => return Err(format!("{cmd}: missing required parameter '{}' ({})", s.name, s.ty.name())),
            },
        };
        out.0.insert(s.name.clone(), v);
    }
    Ok(out)
}
