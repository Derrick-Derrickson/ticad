//! Lossless reader/writer for KiCad s-expression files (`.kicad_pcb`, `.kicad_mod`, ...).
//!
//! * [`parse`] builds a [`Sexpr`] tree. Atoms keep their exact source text, so numbers round-trip
//!   without float formatting drift.
//! * [`to_compact`] serialises to single-spaced form; [`prettify`] is a faithful port of KiCad's
//!   `KICAD_FORMAT::Prettify`, so `prettify(to_compact(parse(f)))` reproduces KiCad's own output.

use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sexpr {
    List(Vec<Sexpr>),
    /// Unquoted token, kept verbatim (symbols, numbers, `yes`/`no`, ...).
    Atom(String),
    /// Quoted string, stored *unescaped*.
    Str(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub offset: usize,
    pub msg: &'static str,
    /// 1-based line of `offset`.
    pub line: usize,
    /// Head of the innermost list that was being read; empty outside every list.
    pub construct: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "syntax error at line {}", self.line)?;
        if !self.construct.is_empty() {
            write!(f, " in ({} ...)", self.construct)?;
        }
        write!(f, ": {}", self.msg)
    }
}
impl std::error::Error for ParseError {}

impl Sexpr {
    pub fn atom(s: impl Into<String>) -> Self {
        Sexpr::Atom(s.into())
    }
    pub fn string(s: impl Into<String>) -> Self {
        Sexpr::Str(s.into())
    }
    pub fn list(items: Vec<Sexpr>) -> Self {
        Sexpr::List(items)
    }

    pub fn as_list(&self) -> Option<&[Sexpr]> {
        match self {
            Sexpr::List(v) => Some(v),
            _ => None,
        }
    }
    pub fn as_list_mut(&mut self) -> Option<&mut Vec<Sexpr>> {
        match self {
            Sexpr::List(v) => Some(v),
            _ => None,
        }
    }
    /// Text of an atom or string.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Sexpr::Atom(s) | Sexpr::Str(s) => Some(s),
            Sexpr::List(_) => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Sexpr::Atom(s) => s.parse().ok(),
            _ => None,
        }
    }
    /// Head symbol of a list: `(segment ...)` -> `"segment"`.
    pub fn head(&self) -> Option<&str> {
        match self {
            Sexpr::List(v) => match v.first() {
                Some(Sexpr::Atom(s)) => Some(s),
                _ => None,
            },
            _ => None,
        }
    }
    pub fn is(&self, head: &str) -> bool {
        self.head() == Some(head)
    }
    /// Elements after the head.
    pub fn args(&self) -> &[Sexpr] {
        match self {
            Sexpr::List(v) if !v.is_empty() => &v[1..],
            _ => &[],
        }
    }
    pub fn arg(&self, i: usize) -> Option<&Sexpr> {
        self.args().get(i)
    }
    /// First child list with the given head.
    pub fn child(&self, head: &str) -> Option<&Sexpr> {
        self.args().iter().find(|c| c.is(head))
    }
    pub fn child_mut(&mut self, head: &str) -> Option<&mut Sexpr> {
        match self {
            Sexpr::List(v) => v.iter_mut().skip(1).find(|c| c.is(head)),
            _ => None,
        }
    }
    /// All child lists with the given head.
    pub fn children<'a>(&'a self, head: &'a str) -> impl Iterator<Item = &'a Sexpr> + 'a {
        self.args().iter().filter(move |c| c.is(head))
    }
    /// `(head value)` -> value text.
    pub fn child_str(&self, head: &str) -> Option<&str> {
        self.child(head)?.arg(0)?.as_str()
    }
    pub fn child_f64(&self, head: &str) -> Option<f64> {
        self.child(head)?.arg(0)?.as_f64()
    }
    /// True if a bare atom flag (e.g. `locked`, `hide`) is present among the args.
    pub fn has_flag(&self, flag: &str) -> bool {
        self.args().iter().any(|a| matches!(a, Sexpr::Atom(s) if s == flag))
    }
}

/// Parse a single top-level expression (trailing whitespace allowed).
pub fn parse(src: &str) -> Result<Sexpr, ParseError> {
    let mut p = Parser { s: src.as_bytes(), i: 0 };
    p.ws();
    let e = p.expr()?;
    p.ws();
    if p.i != p.s.len() {
        return Err(p.err("trailing data"));
    }
    Ok(e)
}

/// Byte ranges of the elements of the top-level list of `src` (its head included), in order.
///
/// Used to parse a file's top-level elements independently: parsing each range with
/// [`parse_range`] and collecting the results gives the tree [`parse`] builds. Returns `None`
/// when `src` is not one well-formed list; the caller then uses [`parse`], which reports the error.
pub fn split_top(src: &str) -> Option<Vec<std::ops::Range<usize>>> {
    let s = src.as_bytes();
    let mut i = skip_ws(s, 0);
    if s.get(i) != Some(&b'(') {
        return None;
    }
    i += 1;
    let mut out = Vec::new();
    loop {
        i = skip_ws(s, i);
        match *s.get(i)? {
            b')' => {
                i += 1;
                break;
            }
            _ => {
                let start = i;
                i = skip_element(s, i)?;
                out.push(start..i);
            }
        }
    }
    let end = skip_ws(s, i);
    (end == s.len()).then_some(out)
}

/// 1-based line of the element at `path` in `src`, a well-formed list. Each step of the path is an
/// index into the arguments of a list, the head excluded.
pub fn line_of_arg(src: &str, path: &[usize]) -> Option<usize> {
    let mut range = 0..src.len();
    for &i in path {
        let part = split_top(&src[range.clone()])?.get(i + 1)?.clone();
        range = range.start + part.start..range.start + part.end;
    }
    Some(line_at(src.as_bytes(), range.start))
}

fn line_at(s: &[u8], offset: usize) -> usize {
    s[..offset].iter().filter(|&&b| b == b'\n').count() + 1
}

/// Head of the innermost list that is still open at `offset`.
fn open_head(s: &[u8], offset: usize) -> String {
    let mut open = Vec::new();
    let mut i = 0;
    while i < offset {
        match s[i] {
            b'(' => open.push(i + 1),
            b')' => {
                open.pop();
            }
            b'"' => match skip_string(s, i) {
                Some(end) => {
                    i = end;
                    continue;
                }
                None => break,
            },
            _ => {}
        }
        i += 1;
    }
    let Some(&start) = open.last() else { return String::new() };
    let head = s[start..].split(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'(' | b')' | b'"')).next();
    String::from_utf8_lossy(head.unwrap_or_default()).into_owned()
}

/// Parse the element at `range` of `src`, as found by [`split_top`]. Error offsets are positions
/// in `src`, not in the range.
pub fn parse_range(src: &str, range: std::ops::Range<usize>) -> Result<Sexpr, ParseError> {
    let mut p = Parser { s: &src.as_bytes()[..range.end], i: range.start };
    let e = p.expr()?;
    if p.i != range.end {
        return Err(p.err("trailing data"));
    }
    Ok(e)
}

fn skip_ws(s: &[u8], mut i: usize) -> usize {
    while i < s.len() && matches!(s[i], b' ' | b'\t' | b'\n' | b'\r') {
        i += 1;
    }
    i
}

/// End (exclusive) of the list, string or atom that starts at `i`; `None` if it is unterminated.
fn skip_element(s: &[u8], mut i: usize) -> Option<usize> {
    if s[i] == b'"' {
        return skip_string(s, i);
    }
    if s[i] != b'(' {
        while i < s.len() && !matches!(s[i], b' ' | b'\t' | b'\n' | b'\r' | b'(' | b')' | b'"') {
            i += 1;
        }
        return Some(i);
    }
    let mut depth = 0usize;
    loop {
        match *s.get(i)? {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            b'"' => {
                i = skip_string(s, i)?;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
}

/// End (exclusive) of the quoted string that starts at `i`.
fn skip_string(s: &[u8], mut i: usize) -> Option<usize> {
    i += 1;
    loop {
        match *s.get(i)? {
            b'"' => return Some(i + 1),
            b'\\' => i += 2,
            _ => i += 1,
        }
    }
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }
    fn err(&self, msg: &'static str) -> ParseError {
        // At the end of the text, name the last line that holds something.
        let at = if self.i == self.s.len() { self.s.trim_ascii_end().len() } else { self.i };
        ParseError { offset: self.i, msg, line: line_at(self.s, at), construct: open_head(self.s, self.i) }
    }
    fn expr(&mut self) -> Result<Sexpr, ParseError> {
        // Iterative to survive deeply nested files without blowing the stack.
        let mut stack: Vec<Vec<Sexpr>> = Vec::new();
        loop {
            self.ws();
            let Some(&c) = self.s.get(self.i) else {
                return Err(self.err("unexpected end of input"));
            };
            let item = match c {
                b'(' => {
                    self.i += 1;
                    stack.push(Vec::new());
                    continue;
                }
                b')' => {
                    self.i += 1;
                    match stack.pop() {
                        Some(v) => Sexpr::List(v),
                        None => return Err(self.err("unbalanced ')'")),
                    }
                }
                b'"' => self.string()?,
                _ => self.atom()?,
            };
            match stack.last_mut() {
                Some(top) => top.push(item),
                None => return Ok(item),
            }
        }
    }
    fn string(&mut self) -> Result<Sexpr, ParseError> {
        self.i += 1; // opening quote
        let mut out = Vec::new();
        loop {
            let Some(&c) = self.s.get(self.i) else {
                return Err(self.err("unterminated string"));
            };
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let Some(&e) = self.s.get(self.i) else {
                        return Err(self.err("unterminated escape"));
                    };
                    self.i += 1;
                    out.push(match e {
                        b'n' => b'\n',
                        b't' => b'\t',
                        b'r' => b'\r',
                        other => other, // \" \\ and anything else literal
                    });
                }
                _ => out.push(c),
            }
        }
        String::from_utf8(out).map(Sexpr::Str).map_err(|_| self.err("invalid utf-8 in string"))
    }
    fn atom(&mut self) -> Result<Sexpr, ParseError> {
        let start = self.i;
        while self.i < self.s.len()
            && !matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r' | b'(' | b')' | b'"')
        {
            self.i += 1;
        }
        let t = std::str::from_utf8(&self.s[start..self.i]).map_err(|_| self.err("invalid utf-8"))?;
        Ok(Sexpr::Atom(t.to_owned()))
    }
}

/// Escape a string the way KiCad's `OUTPUTFORMATTER::Quotew` does.
fn write_quoted(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(ch),
        }
    }
    out.push('"');
}

/// Single-spaced serialisation: `(a b (c "d"))`.
pub fn to_compact(e: &Sexpr) -> String {
    let mut out = String::new();
    write_compact(&mut out, e);
    out
}

fn write_compact(out: &mut String, e: &Sexpr) {
    match e {
        Sexpr::Atom(a) => out.push_str(a),
        Sexpr::Str(s) => write_quoted(out, s),
        Sexpr::List(v) => {
            out.push('(');
            for (i, c) in v.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                write_compact(out, c);
            }
            out.push(')');
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FormatMode {
    #[default]
    Normal,
    CompactTextProperties,
    LibraryTable,
}

/// Faithful port of KiCad's `KICAD_FORMAT::Prettify` (common/io/kicad/kicad_io_utils.cpp).
pub fn prettify(src: &str, mode: FormatMode) -> String {
    const XY_LIMIT: usize = 99;
    const WRAP: usize = 72;
    let s = src.as_bytes();
    let text_special = mode == FormatMode::CompactTextProperties;
    let lib_special = mode == FormatMode::LibraryTable;

    let mut f: Vec<u8> = Vec::with_capacity(s.len() + s.len() / 4);
    let mut list_depth: usize = 0;
    let mut lib_depth: usize = 0;
    let mut last_nws: u8 = 0;
    let mut in_quote = false;
    let mut inserted_space = false;
    let mut in_multiline = false;
    let mut in_xy = false;
    let mut in_short = false;
    let mut in_lib = false;
    let mut short_depth: usize = 0;
    let mut column: usize = 0;
    let mut backslashes = 0usize;

    let is_ws = |c: u8| matches!(c, b' ' | b'\t' | b'\n' | b'\r');
    let next_nws = |i: usize| -> u8 {
        let mut j = i;
        while j < s.len() && is_ws(s[j]) {
            j += 1;
        }
        if j < s.len() { s[j] } else { 0 }
    };
    let word_after = |i: usize| -> &[u8] {
        let mut j = i + 1;
        while j < s.len() && s[j].is_ascii_alphabetic() {
            j += 1;
        }
        &s[i + 1..j]
    };
    let is_xy = |i: usize| s.get(i + 1) == Some(&b'x') && s.get(i + 2) == Some(&b'y') && s.get(i + 3) == Some(&b' ');
    let indent = |f: &mut Vec<u8>, d: usize| {
        f.push(b'\n');
        f.extend(std::iter::repeat_n(b'\t', d));
    };

    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        let next = next_nws(i);
        if is_ws(c) && !in_quote {
            if !inserted_space && list_depth > 0 && last_nws != b'(' && next != b')' && next != b'(' {
                if in_xy || column < WRAP {
                    f.push(b' ');
                    column += 1;
                } else if in_short || in_lib {
                    f.push(b' ');
                } else {
                    indent(&mut f, list_depth);
                    column = list_depth;
                    in_multiline = true;
                }
                inserted_space = true;
            }
        } else {
            inserted_space = false;
            if c == b'(' && !in_quote {
                let cur_xy = is_xy(i);
                let w = word_after(i);
                let cur_short = text_special
                    && matches!(w, b"font" | b"stroke" | b"fill" | b"teardrop" | b"offset" | b"rotate" | b"scale");
                let cur_lib = lib_special && w == b"lib";
                if f.is_empty() {
                    f.push(b'(');
                    column += 1;
                } else if (in_xy && cur_xy && column < XY_LIMIT) || in_short || in_lib {
                    f.extend_from_slice(b" (");
                    column += 2;
                } else {
                    indent(&mut f, list_depth);
                    f.push(b'(');
                    column = list_depth + 1;
                }
                in_xy = cur_xy;
                if cur_short {
                    in_short = true;
                    short_depth = list_depth;
                } else if cur_lib {
                    in_lib = true;
                    lib_depth = list_depth;
                }
                list_depth += 1;
            } else if c == b')' && !in_quote {
                list_depth = list_depth.saturating_sub(1);
                if in_short {
                    f.push(b')');
                    column += 1;
                } else if in_lib && list_depth == lib_depth {
                    f.push(b')');
                    in_lib = false;
                } else if last_nws == b')' || in_multiline {
                    indent(&mut f, list_depth);
                    f.push(b')');
                    column = list_depth + 1;
                    in_multiline = false;
                } else {
                    f.push(b')');
                    column += 1;
                }
                if short_depth == list_depth {
                    in_short = false;
                    short_depth = 0;
                }
            } else {
                if c == b'\\' {
                    backslashes += 1;
                } else if c == b'"' && backslashes & 1 == 0 {
                    in_quote = !in_quote;
                }
                if c != b'\\' {
                    backslashes = 0;
                }
                f.push(c);
                column += 1;
            }
            last_nws = c;
        }
        i += 1;
    }
    f.push(b'\n');
    // Input is valid UTF-8 and we only insert ASCII at ASCII boundaries.
    String::from_utf8(f).expect("prettify preserves utf-8")
}

/// Serialise exactly as KiCad would write it.
pub fn to_kicad_string(e: &Sexpr, mode: FormatMode) -> String {
    prettify(&to_compact(e), mode)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_basic() {
        let e = parse(r#"(a 1.50 "x \"y\"" (b) (c d))"#).unwrap();
        assert_eq!(e.head(), Some("a"));
        assert_eq!(e.arg(0).unwrap().as_str(), Some("1.50"));
        assert_eq!(e.arg(1).unwrap().as_str(), Some("x \"y\""));
        assert!(e.child("b").is_some());
        assert_eq!(e.child_str("c"), Some("d"));
    }

    #[test]
    fn compact_round_trip() {
        let src = r#"(a 1.50 "x \"y\" \\ z" (b) (c d))"#;
        assert_eq!(to_compact(&parse(src).unwrap()), src);
    }

    #[test]
    fn prettify_matches_kicad_shape() {
        let e = parse("(kicad_pcb (version 1) (segment (start 1 2) (end 3 4) (net \"A\")))").unwrap();
        let out = to_kicad_string(&e, FormatMode::Normal);
        assert_eq!(
            out,
            "(kicad_pcb\n\t(version 1)\n\t(segment\n\t\t(start 1 2)\n\t\t(end 3 4)\n\t\t(net \"A\")\n\t)\n)\n"
        );
    }
}
