//! Extension properties: the one convention for data KiCad's format has no node for.
//!
//! Data is stored as `(property "ticad:<key>" "<value>")` on the board node (`kicad_pcb`) or a
//! footprint node. Those are the only node kinds KiCad accepts a `property` child on (it
//! rejects the file on a segment, gr_line, zone and others), so [`set`] refuses every other
//! kind with [`ExtError::Unsupported`]. Data for other items belongs in a board-level property
//! keyed by the item's uuid. On a footprint the property is written `(hide yes)`, otherwise
//! KiCad shows it as a text field. Keys are namespaced by the `ticad:` prefix; ticad
//! properties are kept sorted by key after any other properties (this assumes [`set`] is the
//! only writer of `ticad:` properties).
//! Structured values use [`Value`], whose text encoding is canonical: object keys sorted,
//! no whitespace, lengths as exact integer nanometres with an `nm` suffix.

use std::collections::BTreeMap;
use ticad_sexpr::Sexpr;

use crate::units::Nm;

pub const PREFIX: &str = "ticad:";

/// Deepest list/map nesting [`Value::decode`] accepts.
pub const MAX_DEPTH: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExtError {
    /// The node is not a list.
    NotAList,
    /// KiCad does not accept a `property` child on this node kind.
    Unsupported(String),
}

impl std::fmt::Display for ExtError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExtError::NotAList => write!(f, "extension property target is not a list node"),
            ExtError::Unsupported(h) => write!(f, "KiCad does not accept properties on `{h}` nodes"),
        }
    }
}

impl std::error::Error for ExtError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Bool(bool),
    Int(i64),
    /// Exact length in nanometres.
    Length(Nm),
    Str(String),
    List(Vec<Value>),
    Map(BTreeMap<String, Value>),
}

impl Value {
    /// Canonical compact text form.
    pub fn encode(&self) -> String {
        let mut s = String::new();
        self.write(&mut s);
        s
    }

    fn write(&self, o: &mut String) {
        match self {
            Value::Bool(b) => o.push_str(if *b { "true" } else { "false" }),
            Value::Int(i) => o.push_str(&i.to_string()),
            Value::Length(n) => {
                o.push_str(&n.to_string());
                o.push_str("nm");
            }
            Value::Str(s) => write_str(o, s),
            Value::List(v) => {
                o.push('[');
                for (i, x) in v.iter().enumerate() {
                    if i > 0 {
                        o.push(',');
                    }
                    x.write(o);
                }
                o.push(']');
            }
            Value::Map(m) => {
                o.push('{');
                for (i, (k, x)) in m.iter().enumerate() {
                    if i > 0 {
                        o.push(',');
                    }
                    write_str(o, k);
                    o.push(':');
                    x.write(o);
                }
                o.push('}');
            }
        }
    }

    /// Parse the canonical form; `None` if `s` is not exactly one encoded value in canonical
    /// form (no `+`, leading zeros or `-0`, keys sorted and unique, nesting at most
    /// [`MAX_DEPTH`]), so `encode(decode(s)) == s` always holds.
    pub fn decode(s: &str) -> Option<Value> {
        let mut p = Parser { b: s.as_bytes(), i: 0 };
        let v = p.value(0)?;
        (p.i == p.b.len() && v.encode() == s).then_some(v)
    }
}

fn write_str(o: &mut String, s: &str) {
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c => o.push(c),
        }
    }
    o.push('"');
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn eat(&mut self, c: u8) -> bool {
        if self.b.get(self.i) == Some(&c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        if depth > MAX_DEPTH {
            return None;
        }
        match *self.b.get(self.i)? {
            b'"' => self.string().map(Value::Str),
            b'[' => {
                self.i += 1;
                let mut v = Vec::new();
                if self.eat(b']') {
                    return Some(Value::List(v));
                }
                loop {
                    v.push(self.value(depth + 1)?);
                    if self.eat(b']') {
                        return Some(Value::List(v));
                    }
                    if !self.eat(b',') {
                        return None;
                    }
                }
            }
            b'{' => {
                self.i += 1;
                let mut m = BTreeMap::new();
                if self.eat(b'}') {
                    return Some(Value::Map(m));
                }
                loop {
                    let k = self.string()?;
                    if !self.eat(b':') {
                        return None;
                    }
                    m.insert(k, self.value(depth + 1)?);
                    if self.eat(b'}') {
                        return Some(Value::Map(m));
                    }
                    if !self.eat(b',') {
                        return None;
                    }
                }
            }
            _ => {
                let st = self.i;
                while self.i < self.b.len() && !matches!(self.b[self.i], b',' | b']' | b'}') {
                    self.i += 1;
                }
                let t = std::str::from_utf8(&self.b[st..self.i]).ok()?;
                match t {
                    "true" => Some(Value::Bool(true)),
                    "false" => Some(Value::Bool(false)),
                    _ => match t.strip_suffix("nm") {
                        Some(n) => n.parse().ok().map(Value::Length),
                        None => t.parse().ok().map(Value::Int),
                    },
                }
            }
        }
    }

    fn string(&mut self) -> Option<String> {
        if !self.eat(b'"') {
            return None;
        }
        let mut out = Vec::new();
        loop {
            let c = *self.b.get(self.i)?;
            self.i += 1;
            match c {
                b'"' => return String::from_utf8(out).ok(),
                b'\\' => {
                    let e = *self.b.get(self.i)?;
                    self.i += 1;
                    out.push(match e {
                        b'"' => b'"',
                        b'\\' => b'\\',
                        b'n' => b'\n',
                        b'r' => b'\r',
                        b't' => b'\t',
                        _ => return None,
                    });
                }
                c => out.push(c),
            }
        }
    }
}

fn is_ext(n: &Sexpr, full: Option<&str>) -> bool {
    n.is("property")
        && match (n.arg(0).and_then(Sexpr::as_str), full) {
            (Some(k), Some(f)) => k == f,
            (Some(k), None) => k.starts_with(PREFIX),
            _ => false,
        }
}

/// Value of `(property "ticad:<key>" "<value>")` on `node`.
pub fn get(node: &Sexpr, key: &str) -> Option<String> {
    let full = format!("{PREFIX}{key}");
    node.args()
        .iter()
        .find(|c| is_ext(c, Some(&full)))
        .and_then(|c| c.arg(1))
        .and_then(Sexpr::as_str)
        .map(str::to_string)
}

/// Set an extension property on a `kicad_pcb` or `footprint` node; other node kinds are
/// refused because KiCad cannot open a file with a `property` there. An existing property has
/// only its value replaced (children KiCad added are kept). A new one goes among the ticad
/// properties in key order, after other properties (or at the end of the node); on a
/// footprint it is written `(hide yes)`.
pub fn set(node: &mut Sexpr, key: &str, value: &str) -> Result<(), ExtError> {
    let full = format!("{PREFIX}{key}");
    let head = node.head().map(str::to_string);
    let is_fp = match head.as_deref() {
        Some("kicad_pcb") => false,
        Some("footprint") => true,
        Some(h) => return Err(ExtError::Unsupported(h.to_string())),
        None => return Err(if node.as_list().is_some() { ExtError::Unsupported(String::new()) } else { ExtError::NotAList }),
    };
    let items = node.as_list_mut().ok_or(ExtError::NotAList)?;
    if let Some(i) = items.iter().position(|c| is_ext(c, Some(&full))) {
        if let Some(l) = items[i].as_list_mut() {
            if l.len() > 2 {
                l[2] = Sexpr::string(value);
            } else {
                l.push(Sexpr::string(value));
            }
        }
        return Ok(());
    }
    let mut parts = vec![Sexpr::atom("property"), Sexpr::string(full.clone()), Sexpr::string(value)];
    if is_fp {
        parts.push(Sexpr::list(vec![Sexpr::atom("hide"), Sexpr::atom("yes")]));
    }
    let prop = Sexpr::list(parts);
    let pos = items
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, c)| is_ext(c, None))
        .find(|(_, c)| c.arg(0).and_then(Sexpr::as_str).is_some_and(|k| k > full.as_str()))
        .map(|(i, _)| i)
        .or_else(|| items.iter().rposition(|c| c.is("property")).map(|i| i + 1))
        .unwrap_or(items.len());
    items.insert(pos, prop);
    Ok(())
}

/// Remove an extension property; true if it existed.
pub fn remove(node: &mut Sexpr, key: &str) -> bool {
    let full = format!("{PREFIX}{key}");
    let Some(items) = node.as_list_mut() else { return false };
    let n = items.len();
    items.retain(|c| !is_ext(c, Some(&full)));
    items.len() != n
}

/// Keys (without prefix) of all extension properties on `node`, in file order.
pub fn keys(node: &Sexpr) -> Vec<String> {
    node.args()
        .iter()
        .filter(|c| is_ext(c, None))
        .filter_map(|c| c.arg(0).and_then(Sexpr::as_str))
        .map(|k| k[PREFIX.len()..].to_string())
        .collect()
}

pub fn get_value(node: &Sexpr, key: &str) -> Option<Value> {
    get(node, key).and_then(|s| Value::decode(&s))
}

pub fn set_value(node: &mut Sexpr, key: &str, v: &Value) -> Result<(), ExtError> {
    set(node, key, &v.encode())
}
