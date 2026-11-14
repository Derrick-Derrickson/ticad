//! Parameter specs and typing of incoming values.

use ticad_engine::command::{Params, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamType {
    Text,
    Int,
    Num,
    Bool,
    /// Millimetres in text (exact, via `parse_mm`), stored as nanometres.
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

fn parse_text(cmd: &str, p: &ParamSpec, s: &str) -> Result<Value, String> {
    let bad = || format!("{cmd}: parameter '{}' expects {}, got '{s}'", p.name, p.ty.name());
    let t = s.trim();
    match p.ty {
        ParamType::Text => Ok(Value::Text(s.to_string())),
        ParamType::Int => t.parse().map(Value::Int).map_err(|_| bad()),
        ParamType::Num => t.parse().map(Value::Num).map_err(|_| bad()),
        ParamType::Bool => match t {
            "true" | "yes" | "on" | "1" => Ok(Value::Bool(true)),
            "false" | "no" | "off" | "0" => Ok(Value::Bool(false)),
            _ => Err(bad()),
        },
        // Unit suffixes beyond `mm` arrive with the shared length parser (T1.004).
        ParamType::Length => ticad_model::units::parse_mm(t.strip_suffix("mm").unwrap_or(t).trim())
            .filter(|_| t.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'+' | b'm')))
            .map(Value::Length)
            .ok_or_else(bad),
        ParamType::Angle => t.strip_suffix("deg").unwrap_or(t).trim().parse().map(Value::Angle).map_err(|_| bad()),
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
