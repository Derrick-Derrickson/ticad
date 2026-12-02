//! Drawing sheet size (`(paper ...)`) and board extents (`ticad:extents`).
//!
//! KiCad stores the drawing sheet in a top-level `(paper "A4")` / `(paper "A3" portrait)` /
//! `(paper "User" W H)` node. Board extents have no native KiCad `.kicad_pcb` node, so they are
//! stored as an extension property when set.

use crate::board::Board;
use crate::ext::{self, ExtError, Value};
use crate::numeric::{parse_length, LengthUnit};
use crate::units::{fmt_mm, parse_mm, Nm, Point, Rect};
use ticad_sexpr::Sexpr;

const STANDARD_PAPERS: [(&str, Nm, Nm); 14] = [
    ("A0", 1_189_000_000, 841_000_000),
    ("A1", 841_000_000, 594_000_000),
    ("A2", 594_000_000, 420_000_000),
    ("A3", 420_000_000, 297_000_000),
    ("A4", 297_000_000, 210_000_000),
    ("A5", 210_000_000, 148_000_000),
    ("A", 279_400_000, 215_900_000),
    ("B", 431_800_000, 279_400_000),
    ("C", 558_800_000, 431_800_000),
    ("D", 863_600_000, 558_800_000),
    ("E", 1_117_600_000, 863_600_000),
    ("USLetter", 279_400_000, 215_900_000),
    ("USLegal", 355_600_000, 215_900_000),
    ("USLedger", 431_800_000, 279_400_000),
];

/// Drawing sheet size (KiCad's `(paper ...)`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sheet {
    /// Paper name (`"A4"`, `"A3"`, ..., `"USLetter"`, ..., or `"User"`).
    pub kind: String,
    /// Nominal landscape width in nanometres.
    pub width: Nm,
    /// Nominal landscape height in nanometres.
    pub height: Nm,
    /// Portrait orientation (`(paper "A4" portrait)`).
    pub portrait: bool,
}

impl Default for Sheet {
    fn default() -> Self {
        Sheet {
            kind: "A4".to_owned(),
            width: 297_000_000,
            height: 210_000_000,
            portrait: false,
        }
    }
}

impl Sheet {
    /// Look up a standard paper size by name (case-insensitive).
    pub fn standard(name: &str, portrait: bool) -> Option<Self> {
        STANDARD_PAPERS.iter().find(|(k, _, _)| k.eq_ignore_ascii_case(name)).map(|&(k, w, h)| Sheet {
            kind: k.to_owned(),
            width: w,
            height: h,
            portrait,
        })
    }

    /// Construct a custom `"User"` sheet size.
    pub fn custom(width: Nm, height: Nm, portrait: bool) -> Result<Self, String> {
        if width <= 0 || height <= 0 {
            return Err("sheet dimensions must be positive".to_owned());
        }
        Ok(Sheet {
            kind: "User".to_owned(),
            width,
            height,
            portrait,
        })
    }

    /// Effective `(width, height)` in nanometres, swapping when `portrait` is true.
    pub fn effective_size(&self) -> (Nm, Nm) {
        if self.portrait {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }

    /// Parse `"A4"`, `"A3 portrait"`, `"User 300 200"`, `"300x200"`, etc.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut tokens: Vec<&str> = text.split_whitespace().collect();
        if tokens.is_empty() {
            return Err("sheet size cannot be empty".to_owned());
        }
        let mut portrait = false;
        tokens.retain(|t| {
            if t.eq_ignore_ascii_case("portrait") {
                portrait = true;
                false
            } else {
                !t.eq_ignore_ascii_case("landscape")
            }
        });
        if tokens.is_empty() {
            return Err("expected a paper size name (e.g. A4, A3 portrait, User 300 200)".to_owned());
        }
        if tokens.len() == 1 {
            if let Some(s) = Sheet::standard(tokens[0], portrait) {
                return Ok(s);
            }
            if let Some((w, h)) = parse_wxh(tokens[0])? {
                return Sheet::custom(w, h, portrait);
            }
            return Err(format!("unknown sheet size '{}'", tokens[0]));
        }
        if tokens[0].eq_ignore_ascii_case("User") {
            let dims = &tokens[1..];
            if dims.len() == 1
                && let Some((w, h)) = parse_wxh(dims[0])?
            {
                return Sheet::custom(w, h, portrait);
            }
            if dims.len() == 2 {
                let w = parse_length(dims[0], LengthUnit::Mm).map_err(|e| e.to_string())?;
                let h = parse_length(dims[1], LengthUnit::Mm).map_err(|e| e.to_string())?;
                return Sheet::custom(w, h, portrait);
            }
            return Err("User sheet size expects width and height (e.g. 'User 300 200')".to_owned());
        }
        if tokens.len() == 2 {
            let w = parse_length(tokens[0], LengthUnit::Mm).map_err(|e| e.to_string())?;
            let h = parse_length(tokens[1], LengthUnit::Mm).map_err(|e| e.to_string())?;
            return Sheet::custom(w, h, portrait);
        }
        Err(format!("invalid sheet size '{text}'"))
    }

    /// Format as `"A4"`, `"A3 portrait"`, or `"User 300 200"`.
    pub fn format(&self) -> String {
        let mut s = if self.kind.eq_ignore_ascii_case("User") {
            format!("User {} {}", fmt_mm(self.width), fmt_mm(self.height))
        } else {
            self.kind.clone()
        };
        if self.portrait {
            s.push_str(" portrait");
        }
        s
    }
}

fn parse_wxh(s: &str) -> Result<Option<(Nm, Nm)>, String> {
    let Some((a, b)) = s.split_once(['x', 'X']) else {
        return Ok(None);
    };
    let w = parse_length(a, LengthUnit::Mm).map_err(|e| e.to_string())?;
    let h = parse_length(b, LengthUnit::Mm).map_err(|e| e.to_string())?;
    Ok(Some((w, h)))
}

/// Parse board extents (`"-"` / `"none"` / empty for unset, or 4 lengths `min_x min_y max_x max_y`).
pub fn parse_extents(text: &str) -> Result<Option<Rect>, String> {
    let t = text.trim();
    if t.is_empty() || t == "-" || t.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    let parts: Vec<&str> = t.split(|c: char| c.is_whitespace() || c == ',').filter(|s| !s.is_empty()).collect();
    if parts.len() != 4 {
        return Err("extents expect 4 lengths: min_x min_y max_x max_y (or '-' to clear)".to_owned());
    }
    let x0 = parse_length(parts[0], LengthUnit::Mm).map_err(|e| e.to_string())?;
    let y0 = parse_length(parts[1], LengthUnit::Mm).map_err(|e| e.to_string())?;
    let x1 = parse_length(parts[2], LengthUnit::Mm).map_err(|e| e.to_string())?;
    let y1 = parse_length(parts[3], LengthUnit::Mm).map_err(|e| e.to_string())?;
    if x0 >= x1 || y0 >= y1 {
        return Err("extents require min_x < max_x and min_y < max_y".to_owned());
    }
    Ok(Some(Rect::from_points(Point::new(x0, y0), Point::new(x1, y1))))
}

/// Format board extents as `"min_x min_y max_x max_y"` in mm, or `"-"` when unset.
pub fn format_extents(extents: Option<Rect>) -> String {
    match extents {
        None => "-".to_owned(),
        Some(r) => format!("{} {} {} {}", fmt_mm(r.min.x), fmt_mm(r.min.y), fmt_mm(r.max.x), fmt_mm(r.max.y)),
    }
}

/// Read `(paper ...)` and `ticad:extents` into `b`.
pub fn read(b: &mut Board, root: &Sexpr) {
    if let Some(p) = root.child("paper")
        && let Some(kind) = p.arg(0).and_then(|x| x.as_str())
    {
        let portrait = p.args().iter().any(|x| x.as_str() == Some("portrait"));
        if kind.eq_ignore_ascii_case("User") {
            if let (Some(w), Some(h)) = (
                p.arg(1).and_then(|x| x.as_str()).and_then(parse_mm),
                p.arg(2).and_then(|x| x.as_str()).and_then(parse_mm),
            ) && w > 0
                && h > 0
            {
                b.sheet = Sheet { kind: "User".to_owned(), width: w, height: h, portrait };
            }
        } else if let Some(s) = Sheet::standard(kind, portrait) {
            b.sheet = s;
        }
    }
    if let Some(Value::List(v)) = ext::get_value(root, "extents")
        && let [Value::Length(x0), Value::Length(y0), Value::Length(x1), Value::Length(y1)] = v.as_slice()
        && x0 < x1
        && y0 < y1
    {
        b.extents = Some(Rect::from_points(Point::new(*x0, *y0), Point::new(*x1, *y1)));
    }
}

/// True if sheet size or board extents differ between `a` and `b`.
pub fn changed(a: &Board, b: &Board) -> bool {
    a.sheet != b.sheet || a.extents != b.extents
}

/// Write `(paper ...)` and `ticad:extents` into `root`.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    let mut paper = vec![Sexpr::atom("paper"), Sexpr::Str(b.sheet.kind.clone())];
    if b.sheet.kind.eq_ignore_ascii_case("User") {
        paper.push(Sexpr::atom(fmt_mm(b.sheet.width)));
        paper.push(Sexpr::atom(fmt_mm(b.sheet.height)));
    }
    if b.sheet.portrait {
        paper.push(Sexpr::atom("portrait"));
    }
    let node = Sexpr::List(paper);
    let items = root.as_list_mut().ok_or(ExtError::NotAList)?;
    if let Some(pos) = items.iter().position(|c| c.is("paper")) {
        items[pos] = node;
    } else {
        let pos = items.iter().position(|c| c.is("layers")).unwrap_or_else(|| items.len().min(3));
        items.insert(pos, node);
    }
    match b.extents {
        Some(r) => ext::set_value(
            root,
            "extents",
            &Value::List(vec![
                Value::Length(r.min.x),
                Value::Length(r.min.y),
                Value::Length(r.max.x),
                Value::Length(r.max.y),
            ]),
        )?,
        None => {
            ext::remove(root, "extents");
        }
    }
    Ok(())
}
