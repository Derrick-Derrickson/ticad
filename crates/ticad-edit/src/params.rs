//! Parameter specs and typing of incoming values.

use ticad_engine::command::{Params, Value};
use ticad_model::expr;
use ticad_model::numeric::{LengthUnit, NumError, UDEG_PER_DEG};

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
        }
    }
}

/// One declared parameter. Plain data; `default: None` means the parameter is required.
#[derive(Clone, Debug)]
pub struct ParamSpec {
    pub name: String,
    pub ty: ParamType,
    pub unit: Option<String>,
    pub default: Option<Value>,
}

impl ParamSpec {
    pub fn required(name: &str, ty: ParamType) -> ParamSpec {
        ParamSpec { name: name.into(), ty, unit: None, default: None }
    }
    pub fn optional(name: &str, ty: ParamType, default: Value) -> ParamSpec {
        ParamSpec { name: name.into(), ty, unit: None, default: Some(default) }
    }
    pub fn unit(mut self, unit: &str) -> ParamSpec {
        self.unit = Some(unit.into());
        self
    }
}

fn is_relative(t: &str) -> bool {
    t.starts_with(['+', '*', '/'])
}

fn no_base(msg: String) -> String {
    format!("{msg} (a relative form such as '+x' or '*x' needs a default value to apply to)")
}

fn parse_text(cmd: &str, p: &ParamSpec, s: &str) -> Result<Value, String> {
    let bad = || format!("{cmd}: parameter '{}' expects {}, got '{s}'", p.name, p.ty.name());
    let t = s.trim();
    match p.ty {
        ParamType::Text => Ok(Value::Text(s.to_string())),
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
        // Arithmetic, unit suffixes and relative forms (`+0.5`) via the shared evaluator. Relative
        // forms need a base: for now the spec default stands in for it (a placeholder until callers
        // can supply the edited object's current value). Without a default they are rejected.
        ParamType::Length => {
            let cur = match p.default {
                Some(Value::Length(n)) => n,
                _ if is_relative(t) => return Err(no_base(bad())),
                _ => 0,
            };
            expr::eval(t, cur, LengthUnit::Mm).map(Value::Length).map_err(|e| with_cause(bad(), &e))
        }
        ParamType::Angle => {
            let cur = match p.default {
                Some(Value::Angle(a) | Value::Num(a)) => (a * UDEG_PER_DEG as f64).round() as i64,
                Some(Value::Int(i)) => i * UDEG_PER_DEG,
                _ if is_relative(t) => return Err(no_base(bad())),
                _ => 0,
            };
            expr::eval_angle(t, cur).map(|u| Value::Angle(u as f64 / UDEG_PER_DEG as f64)).map_err(|e| with_cause(bad(), &e))
        }
    }
}

fn matches_type(ty: ParamType, v: &Value) -> bool {
    matches!(
        (ty, v),
        (ParamType::Text, Value::Text(_))
            | (ParamType::Int, Value::Int(_))
            | (ParamType::Num, Value::Num(_) | Value::Int(_))
            | (ParamType::Bool, Value::Bool(_))
            | (ParamType::Length, Value::Length(_))
            | (ParamType::Angle, Value::Angle(_) | Value::Num(_) | Value::Int(_))
    )
}

/// Check `given` against `specs`: unknown names and missing required ones are errors, text values
/// are parsed to the declared type, defaults fill the rest. Errors are one clear sentence.
pub fn bind(cmd: &str, specs: &[ParamSpec], given: &Params) -> Result<Params, String> {
    for name in given.0.keys() {
        if !specs.iter().any(|s| &s.name == name) {
            let known: Vec<&str> = specs.iter().map(|s| s.name.as_str()).collect();
            return Err(format!("{cmd}: unknown parameter '{name}' (known: {})", if known.is_empty() { "none".into() } else { known.join(", ") }));
        }
    }
    let mut out = Params::new();
    for s in specs {
        let v = match given.get(&s.name) {
            Some(Value::Text(t)) if s.ty != ParamType::Text => parse_text(cmd, s, t)?,
            Some(v) if matches_type(s.ty, v) => match (s.ty, v) {
                (ParamType::Num, Value::Int(i)) => Value::Num(*i as f64),
                (ParamType::Angle, Value::Int(i)) => Value::Angle(*i as f64),
                (ParamType::Angle, Value::Num(n)) => Value::Angle(*n),
                _ => v.clone(),
            },
            Some(_) => return Err(format!("{cmd}: parameter '{}' expects {}, got a value of another type", s.name, s.ty.name())),
            None => match &s.default {
                Some(d) => d.clone(),
                None => return Err(format!("{cmd}: missing required parameter '{}' ({})", s.name, s.ty.name())),
            },
        };
        out.0.insert(s.name.clone(), v);
    }
    Ok(out)
}
