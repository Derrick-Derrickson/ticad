//! Read-only footprint library over a PADS ASCII decal library (REQ_LIB_082, ARCH_LIB_007).
//!
//! The file is the ASCII form PADS Layout writes for a PCB decal library, which starts with the
//! line `*PADS-LIBRARY-PCB-DECALS-V9*` (or another version number). It is read in place, with no
//! conversion step: [`PadsLibrary`] lists the decals of the file and builds a [`Footprint`] from
//! one on `load`. What the footprint model cannot hold is recorded per footprint in a
//! [`LossLog`] (see [`PadsLibrary::load_with_loss`]). The binary decal libraries of old PADS
//! versions are refused with a message that names the export needed.
//!
//! # The format as read
//!
//! The format is the `*PARTDECAL*` section of the PADS ASCII design file, which PADS also writes
//! for a decal library (the reader follows the layout of KiCad's PADS importer, `parseSectionPARTDECAL`,
//! and was checked against the decals of its `LCORE_2` test design). The records are counted, not
//! recognised by their form: the header of a decal says how many of each follow, in this order.
//!
//! * The decal header `NAME UNITS ORIX ORIY PIECES TERMINALS STACKS TEXT LABELS`. `UNITS` is `I`
//!   (mils), `M` (millimetres), `D` (decimils) or `B` (PADS basic units, 38100 to the mil); `INCH`,
//!   `MIL` and `MM` are accepted too. If the first line of the file contains the word `BASIC`, every
//!   length in the file is in basic units whatever `UNITS` says, as in the design files that PADS
//!   writes with `!PADS-POWERPCB-V9.4-BASIC!`. `ORIX ORIY` is where the decal sits in the drawing
//!   it was written from: the coordinates of the decal are already relative to the decal origin, so
//!   it is not subtracted.
//! * `PIECES` graphics. A piece is `TYPE CORNERS WIDTH LEVEL` or `TYPE CORNERS WIDTH LINESTYLE LEVEL`
//!   followed by `CORNERS` coordinate lines. `OPEN`, `CLOSED`, `CIRCLE` (the two ends of a
//!   diameter), `COPCLS`, `COPOPN` and `COPCIR` are read. A coordinate line is `x y`, or
//!   `x1 y1 ab aa llx lly urx ury` for an arc: `(x1, y1)` is the arc start point, `ab` the begin
//!   angle and `aa` the sweep (negative is clockwise), both in tenths of a degree, and the box is
//!   the bounding box of the arc's circle. Other piece types (keep-outs, `TAG`, copper cut-outs)
//!   are dropped and logged.
//! * `TEXT` plus `LABELS` entries. A free text is `x y ori level height width N|M LEFT|CENTER|RIGHT
//!   UP|CENTER|DOWN [rr]`; a label is the same line behind a type (`VALUE`, `NAME`, `FULL_NAME`,
//!   `BOTH`, `FULL_BOTH` or `NONE` for a hidden one). From version 9 a font line
//!   (`Regular <Romansim Stroke Font>`) follows, and then a line that is the text itself or, for a
//!   label, the attribute it shows: `Ref.Des.` is the reference and `Part Type` the value; other
//!   labels are dropped and logged.
//! * `TERMINALS` lines `Tx y nmx nmy [pin]`: the position of a pin. The pin name defaults to its
//!   index (from 1).
//! * `STACKS` pad stacks. `PAD pin lines [P|N|drill]` is followed by `lines` layer lines
//!   `LEVEL SIZE SHAPE parameters [drill [P|N [slot-orientation slot-length slot-offset]]]`. Pin 0 is
//!   the default stack for every pin, and pin `n` applies to the `n`th terminal. Level -2 is the
//!   top copper, -1 the inner layers and 0 the bottom copper (1 also counts as top); any other level
//!   (mask, paste) is not read. The shapes are `R` (round), `S` (square, `[corner]`), `A`
//!   (annular, inner diameter), `O` (oval), `OF` (oval finger) with `ori length offset`, and `RF`
//!   and `RC` (rectangular finger) with `ori length offset [corner]`; `RA`, `SA`, `RT` and `ST`
//!   (thermal and anti-pad shapes of plane layers) are skipped. The pad of a finger is `length` by
//!   `size`, turned by `ori` and shifted by `offset` along its length. The drill and the plating
//!   (`P` plated, `N` not) are on the layer line (or the `PAD` line); the first layer with a drill
//!   gives the hole. A square or rectangle with two numbers before the plating reads them as
//!   corner and drill; with one number it is the drill. A positive corner gives a rounded
//!   rectangle; a negative one (chamfer) is drawn square and logged.
//!
//! Drawing levels map to footprint layers as 0, 1 and 26 to `F.SilkS`, 27 to `B.SilkS`, 21 to
//! `F.Fab`, 22 to `B.Fab`, 25 and 28 to `F.Mask` and `B.Mask`, 29 and 30 to `F.Paste` and
//! `B.Paste`, 18 to `Dwgs.User` and 19 and 20 to `Cmts.User`; copper pieces on level 1 stay on
//! `F.Cu`. A piece on another level is dropped and logged. Y is up in PADS and down in the model,
//! and angles are counter-clockwise in both.
//!
//! Input that does not parse is an error and never a panic.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use ticad_lib::{LibError, Library};
use ticad_model::Footprint;

use crate::lib_eagle::{at, n, q, text_head, xy};
use crate::loss::{LossLog, SourceLocation};

/// The largest library file that is read; a larger one is an error, not an allocation.
pub(crate) const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;

/// The most records of one kind a decal may claim; a larger count is an error, not a loop.
const MAX_RECORDS: usize = 1_000_000;

/// The most layer lines one pad stack may claim.
const MAX_STACK_LAYERS: usize = 4096;

/// Largest magnitude of a number in the file; beyond it the file is refused (a hostile value
/// would otherwise overflow later arithmetic).
const MAX_ABS: f64 = 1e9;

fn parse_err(msg: impl std::fmt::Display) -> LibError {
    LibError::Parse(msg.to_string())
}

/// A finite number of sane magnitude.
pub(crate) fn num(tok: &str, line: usize) -> Result<f64, LibError> {
    tok.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && v.abs() <= MAX_ABS)
        .ok_or_else(|| parse_err(format!("line {line}: \"{tok}\" is not a number")))
}

fn is_num(tok: &str) -> bool {
    tok.parse::<f64>().is_ok_and(f64::is_finite)
}

/// File bytes as text: UTF-8, else Latin-1.
pub(crate) fn decode_text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.trim_start_matches('\u{feff}').to_owned(),
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    }
}

// ---------------------------------------------------------------------------------------------
// Typed records
// ---------------------------------------------------------------------------------------------

/// The length unit of a decal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadsUnit {
    Mil,
    Metric,
    Decimil,
    Inch,
    Basic,
}

impl PadsUnit {
    fn from_code(code: &str) -> Option<PadsUnit> {
        match code.to_ascii_uppercase().as_str() {
            "I" | "MIL" | "MILS" => Some(PadsUnit::Mil),
            "M" | "MM" | "METRIC" => Some(PadsUnit::Metric),
            "D" => Some(PadsUnit::Decimil),
            "INCH" | "INCHES" => Some(PadsUnit::Inch),
            "B" => Some(PadsUnit::Basic),
            _ => None,
        }
    }

    /// Millimetres in one unit.
    pub fn mm_per_unit(self) -> f64 {
        match self {
            PadsUnit::Mil => 0.0254,
            PadsUnit::Metric => 1.0,
            PadsUnit::Decimil => 0.00254,
            PadsUnit::Inch => 25.4,
            PadsUnit::Basic => 0.0254 / 38100.0,
        }
    }
}

/// The arc data of a coordinate line, in degrees (counter-clockwise, Y up).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PadsArc {
    pub start_angle: f64,
    /// Positive is counter-clockwise.
    pub sweep: f64,
    pub centre: (f64, f64),
    pub radius: f64,
}

/// One coordinate line of a piece. With `arc` set the line is an arc whose start point is
/// `(x, y)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PadsCoord {
    pub x: f64,
    pub y: f64,
    pub arc: Option<PadsArc>,
}

/// A line, polygon, circle or copper shape of a decal.
#[derive(Debug, Clone, PartialEq)]
pub struct PadsPiece {
    /// `OPEN`, `CLOSED`, `CIRCLE`, `COPCLS`, ...
    pub kind: String,
    pub width: f64,
    pub layer: i32,
    pub coords: Vec<PadsCoord>,
    pub line: usize,
}

/// Horizontal justification of a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadsHJust {
    Left,
    Center,
    Right,
}

/// Vertical justification of a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadsVJust {
    Up,
    Center,
    Down,
}

/// Where and how a text or label is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct PadsPlace {
    pub x: f64,
    pub y: f64,
    pub rotation: f64,
    pub layer: i32,
    pub height: f64,
    pub width: f64,
    pub mirror: bool,
    pub hjust: PadsHJust,
    pub vjust: PadsVJust,
}

/// A free text of a decal.
#[derive(Debug, Clone, PartialEq)]
pub struct PadsText {
    pub place: PadsPlace,
    pub text: String,
    pub line: usize,
}

/// A label of a decal: the reference, the part type or another attribute.
#[derive(Debug, Clone, PartialEq)]
pub struct PadsLabel {
    /// `VALUE`, `NAME`, `FULL_NAME`, `BOTH`, `FULL_BOTH` or `NONE`.
    pub kind: String,
    /// The attribute shown: `Ref.Des.`, `Part Type`, ...
    pub name: String,
    pub place: PadsPlace,
    pub line: usize,
}

/// The place of one pin.
#[derive(Debug, Clone, PartialEq)]
pub struct PadsTerminal {
    pub x: f64,
    pub y: f64,
    pub pin: String,
    pub line: usize,
}

/// One layer line of a pad stack.
#[derive(Debug, Clone, PartialEq)]
pub struct PadsStackLayer {
    /// -2 top copper, -1 inner copper, 0 bottom copper.
    pub layer: i32,
    pub size: f64,
    /// `R`, `S`, `A`, `OF`, `RF`, ... in upper case.
    pub shape: String,
    /// The orientation of a finger, in degrees.
    pub rotation: f64,
    /// The length of a finger (the size for the other shapes).
    pub length: f64,
    /// The shift of a finger along its length.
    pub offset: f64,
    /// The corner radius of a square or rectangle; negative for a chamfer.
    pub corner: f64,
    /// The drill diameter, 0 for none.
    pub drill: f64,
    pub plated: bool,
    /// Slot orientation, length and offset of a slotted drill.
    pub slot: Option<(f64, f64, f64)>,
}

/// A pad stack.
#[derive(Debug, Clone, PartialEq)]
pub struct PadsStack {
    pub layers: Vec<PadsStackLayer>,
    pub line: usize,
}

/// One decal of a library, in the units of the file.
#[derive(Debug, Clone, PartialEq)]
pub struct PadsDecal {
    pub name: String,
    pub unit: PadsUnit,
    pub origin: (f64, f64),
    pub line: usize,
    pub labels: Vec<PadsLabel>,
    pub pieces: Vec<PadsPiece>,
    pub texts: Vec<PadsText>,
    pub terminals: Vec<PadsTerminal>,
    /// Pad stacks by pin number; 0 is the default stack.
    pub stacks: BTreeMap<i64, PadsStack>,
    /// Lines between decals that no record form matched, with their line numbers.
    pub unknown: Vec<(usize, String)>,
}

// ---------------------------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------------------------

type Lines<'a> = [(usize, &'a str)];

/// The counts of a decal header.
struct Header {
    unit: PadsUnit,
    origin: (f64, f64),
    pieces: usize,
    terminals: usize,
    stacks: usize,
    texts: usize,
    labels: usize,
}

fn count_tok(tok: &str, line: usize, what: &str) -> Result<usize, LibError> {
    tok.parse::<usize>()
        .ok()
        .filter(|c| *c <= MAX_RECORDS)
        .ok_or_else(|| parse_err(format!("line {line}: {what} count \"{tok}\" is not a number up to {MAX_RECORDS}")))
}

fn int_tok(tok: &str, line: usize) -> Result<i64, LibError> {
    tok.parse::<i64>().map_err(|_| parse_err(format!("line {line}: \"{tok}\" is not an integer")))
}

fn level_tok(tok: &str, line: usize) -> Result<i32, LibError> {
    i32::try_from(int_tok(tok, line)?).map_err(|_| parse_err(format!("line {line}: level \"{tok}\" is out of range")))
}

/// `NAME UNITS ORIX ORIY PIECES TERMINALS STACKS TEXT LABELS`, or `None` for another line.
fn parse_header(tok: &[&str], line: usize) -> Result<Option<Header>, LibError> {
    if tok.len() < 9 || !tok[2..9].iter().all(|t| is_num(t)) {
        return Ok(None);
    }
    let Some(unit) = PadsUnit::from_code(tok[1]) else {
        return Ok(None);
    };
    let h = Header {
        unit,
        origin: (num(tok[2], line)?, num(tok[3], line)?),
        pieces: count_tok(tok[4], line, "piece")?,
        terminals: count_tok(tok[5], line, "terminal")?,
        stacks: count_tok(tok[6], line, "pad stack")?,
        texts: count_tok(tok[7], line, "text")?,
        labels: count_tok(tok[8], line, "label")?,
    };
    Ok(Some(h))
}

/// Whether the library version puts a font line in each text and label (version 9 and later, or
/// a version that does not parse).
fn has_font_lines(first: &str) -> bool {
    let major = first
        .find("DECALS-V")
        .map(|p| &first[p + "DECALS-V".len()..])
        .map(|s| s.chars().take_while(char::is_ascii_digit).collect::<String>())
        .and_then(|d| d.parse::<u32>().ok())
        .unwrap_or(0);
    major == 0 || major >= 9
}

fn next_line<'a>(lines: &Lines<'a>, i: &mut usize, what: &str, at_line: usize) -> Result<(usize, &'a str), LibError> {
    let Some(&l) = lines.get(*i) else {
        return Err(parse_err(format!("line {at_line}: {what} is cut off by the end of the file")));
    };
    *i += 1;
    Ok(l)
}

/// Count of leading numeric tokens of `t`.
fn leading_numeric(t: &[&str]) -> usize {
    t.iter().take_while(|s| is_num(s)).count()
}

fn parse_coord(text: &str, line: usize) -> Result<PadsCoord, LibError> {
    let t: Vec<&str> = text.split_whitespace().collect();
    if t.len() < 2 {
        return Err(parse_err(format!("line {line}: coordinate line has fewer than two numbers")));
    }
    let (x, y) = (num(t[0], line)?, num(t[1], line)?);
    let arc = if t.len() >= 8 && t[2..8].iter().all(|s| is_num(s)) {
        let (llx, lly, urx, ury) = (num(t[4], line)?, num(t[5], line)?, num(t[6], line)?, num(t[7], line)?);
        Some(PadsArc {
            start_angle: num(t[2], line)? / 10.0,
            sweep: num(t[3], line)? / 10.0,
            centre: ((llx + urx) / 2.0, (lly + ury) / 2.0),
            radius: ((urx - llx).abs().max((ury - lly).abs())) / 2.0,
        })
    } else {
        None
    };
    Ok(PadsCoord { x, y, arc })
}

fn parse_piece(text: &str, line: usize, lines: &Lines<'_>, i: &mut usize) -> Result<PadsPiece, LibError> {
    let t: Vec<&str> = text.split_whitespace().collect();
    if t.len() < 3 {
        return Err(parse_err(format!("line {line}: a piece needs a type, a corner count and a width")));
    }
    let kind = t[0].to_ascii_uppercase();
    let corners = count_tok(t[1], line, "corner")?;
    let width = num(t[2], line)?;
    // `LEVEL` or `LINESTYLE LEVEL`; a copper piece may carry a pin number after the level and a
    // keep-out its restrictions.
    let ints: Vec<&str> = t[3..].iter().copied().take(2).take_while(|s| s.parse::<i64>().is_ok()).collect();
    let level_tok_ = if kind.starts_with("COP") || kind.starts_with("KPT") { ints.first() } else { ints.last() };
    let layer = level_tok_.map(|s| level_tok(s, line)).transpose()?.unwrap_or(0);
    let mut coords = Vec::new();
    if kind != "TAG" {
        for _ in 0..corners {
            let (cl, ctext) = next_line(lines, i, "a piece", line)?;
            coords.push(parse_coord(ctext, cl)?);
        }
    }
    Ok(PadsPiece { kind, width, layer, coords, line })
}

/// `x y ori level height width N|M hjust vjust [rr]`.
fn parse_place(t: &[&str], line: usize) -> Result<PadsPlace, LibError> {
    if t.len() < 9 {
        return Err(parse_err(format!("line {line}: a text needs x y orientation level height width mirror hjust vjust")));
    }
    let hjust = match t[7].to_ascii_uppercase().as_str() {
        "LEFT" => PadsHJust::Left,
        "RIGHT" => PadsHJust::Right,
        _ => PadsHJust::Center,
    };
    let vjust = match t[8].to_ascii_uppercase().as_str() {
        "UP" => PadsVJust::Up,
        "DOWN" => PadsVJust::Down,
        _ => PadsVJust::Center,
    };
    Ok(PadsPlace {
        x: num(t[0], line)?,
        y: num(t[1], line)?,
        rotation: num(t[2], line)?,
        layer: level_tok(t[3], line)?,
        height: num(t[4], line)?,
        width: num(t[5], line)?,
        mirror: t[6].eq_ignore_ascii_case("M"),
        hjust,
        vjust,
    })
}

/// The defaults a `PAD pin lines [P|N|drill] [ori len off]` line gives its layer lines.
struct StackHeader {
    drill: f64,
    plated: bool,
    slot: Option<(f64, f64, f64)>,
}

fn slot_of(t: &[&str], line: usize) -> Result<Option<(f64, f64, f64)>, LibError> {
    if leading_numeric(t) >= 3 {
        Ok(Some((num(t[0], line)?, num(t[1], line)?, num(t[2], line)?)))
    } else {
        Ok(None)
    }
}

fn plating_flag(tok: &str) -> Option<bool> {
    match tok.to_ascii_uppercase().as_str() {
        "P" | "Y" => Some(true),
        "N" => Some(false),
        _ => None,
    }
}

fn parse_stack_layer(text: &str, line: usize, hdr: &StackHeader) -> Result<PadsStackLayer, LibError> {
    let t: Vec<&str> = text.split_whitespace().collect();
    if t.len() < 3 {
        return Err(parse_err(format!("line {line}: pad stack layer needs level, size and shape")));
    }
    let layer = level_tok(t[0], line)?;
    let size = num(t[1], line)?;
    let shape = t[2].to_ascii_uppercase();
    let mut rest: &[&str] = &t[3..];
    let (mut rotation, mut length, mut offset) = (0.0, size, 0.0);
    let mut with_corner = false;
    match shape.as_str() {
        "OF" | "RF" | "RC" if leading_numeric(rest) >= 3 => {
            rotation = num(rest[0], line)?;
            length = num(rest[1], line)?;
            offset = num(rest[2], line)?;
            rest = &rest[3..];
            with_corner = shape != "OF";
        }
        "S" => with_corner = true,
        "A" if leading_numeric(rest) >= 1 => rest = &rest[1..],
        "RT" | "ST" => rest = &rest[leading_numeric(rest).min(4)..],
        _ => {}
    }
    let k = leading_numeric(rest);
    let nums = rest[..k].iter().map(|s| num(s, line)).collect::<Result<Vec<f64>, _>>()?;
    let (corner, drill) = match nums.as_slice() {
        [c, d, ..] if with_corner => (*c, Some(*d)),
        [d, ..] => (0.0, Some(*d)),
        [] => (0.0, None),
    };
    let mut idx = k;
    let flag = rest.get(idx).and_then(|s| plating_flag(s));
    if flag.is_some() {
        idx += 1;
    }
    let slot = slot_of(&rest[idx..], line)?.or(hdr.slot);
    Ok(PadsStackLayer {
        layer,
        size,
        shape,
        rotation,
        length,
        offset,
        corner,
        drill: drill.unwrap_or(hdr.drill),
        plated: flag.unwrap_or(hdr.plated),
        slot,
    })
}

fn parse_stack(text: &str, line: usize, lines: &Lines<'_>, i: &mut usize) -> Result<(i64, PadsStack), LibError> {
    let t: Vec<&str> = text.split_whitespace().collect();
    if t.len() < 3 || t[0] != "PAD" {
        return Err(parse_err(format!("line {line}: expected a PAD line, found \"{}\"", text.chars().take(40).collect::<String>())));
    }
    let pin = int_tok(t[1], line)?;
    let count = t[2]
        .parse::<usize>()
        .ok()
        .filter(|c| *c <= MAX_STACK_LAYERS)
        .ok_or_else(|| parse_err(format!("line {line}: pad stack claims \"{}\" layers", t[2])))?;
    let mut hdr = StackHeader { drill: 0.0, plated: true, slot: None };
    let mut idx = 3;
    if let Some(tok) = t.get(3) {
        if let Some(p) = plating_flag(tok) {
            hdr.plated = p;
            idx = 4;
        } else if is_num(tok) {
            hdr.drill = num(tok, line)?;
            idx = 4;
        }
    }
    hdr.slot = slot_of(&t[idx.min(t.len())..], line)?;
    let mut layers = Vec::new();
    for _ in 0..count {
        let (cl, ctext) = next_line(lines, i, "a pad stack", line)?;
        layers.push(parse_stack_layer(ctext, cl, &hdr)?);
    }
    Ok((pin, PadsStack { layers, line }))
}

fn parse_terminal(text: &str, line: usize, index: usize) -> Result<PadsTerminal, LibError> {
    let rest = text
        .strip_prefix('T')
        .ok_or_else(|| parse_err(format!("line {line}: expected a terminal line (Tx y nx ny pin), found \"{}\"", text.chars().take(40).collect::<String>())))?;
    let t: Vec<&str> = rest.split_whitespace().collect();
    if t.len() < 4 || !t[..4].iter().all(|s| is_num(s)) {
        return Err(parse_err(format!("line {line}: a terminal needs x y and the name position")));
    }
    Ok(PadsTerminal {
        x: num(t[0], line)?,
        y: num(t[1], line)?,
        pin: t.get(4).map_or_else(|| (index + 1).to_string(), |s| (*s).to_owned()),
        line,
    })
}

/// Read the records a decal header counts.
fn parse_body(d: &mut PadsDecal, h: &Header, lines: &Lines<'_>, i: &mut usize, fonts: bool) -> Result<(), LibError> {
    while lines.get(*i).is_some_and(|(_, l)| l.starts_with("TIMESTAMP")) {
        *i += 1;
    }
    for _ in 0..h.pieces {
        let (ln, text) = next_line(lines, i, "a decal", d.line)?;
        d.pieces.push(parse_piece(text, ln, lines, i)?);
    }
    for _ in 0..h.texts + h.labels {
        let (ln, attr) = next_line(lines, i, "a decal", d.line)?;
        if fonts {
            next_line(lines, i, "a text", ln)?;
        }
        let (_, name) = next_line(lines, i, "a text", ln)?;
        let t: Vec<&str> = attr.split_whitespace().collect();
        if t.first().is_some_and(|s| is_num(s)) {
            d.texts.push(PadsText { place: parse_place(&t, ln)?, text: name.to_owned(), line: ln });
        } else if let Some(kind) = t.first() {
            d.labels.push(PadsLabel {
                kind: kind.to_ascii_uppercase(),
                name: name.to_owned(),
                place: parse_place(&t[1..], ln)?,
                line: ln,
            });
        }
    }
    for index in 0..h.terminals {
        let (ln, text) = next_line(lines, i, "a decal", d.line)?;
        d.terminals.push(parse_terminal(text, ln, index)?);
    }
    for _ in 0..h.stacks {
        let (ln, text) = next_line(lines, i, "a decal", d.line)?;
        let (pin, stack) = parse_stack(text, ln, lines, i)?;
        d.stacks.insert(pin, stack);
    }
    Ok(())
}

/// Parse a PADS ASCII decal library. Malformed input is an error and never a panic.
pub fn parse_decals(src: &str) -> Result<Vec<PadsDecal>, LibError> {
    if src.contains('\0') {
        return Err(parse_err(
            "this is a binary PADS library; in PADS Layout use File > Export (ASCII) with the decal library selected, then use the exported .d ASCII file",
        ));
    }
    let lines: Vec<(usize, &str)> =
        src.lines().enumerate().map(|(i, l)| (i + 1, l.trim())).filter(|(_, l)| !l.is_empty()).collect();
    let first = match lines.first() {
        Some((_, first)) if first.starts_with("*PADS-LIBRARY-PCB-DECALS") => *first,
        Some((l, first)) if first.starts_with("*PADS") => {
            return Err(parse_err(format!("line {l}: {first} is not a PCB decal library")));
        }
        _ => return Err(parse_err("not a PADS ASCII decal library (the first line must be *PADS-LIBRARY-PCB-DECALS-V9*)")),
    };
    let basic = first.to_ascii_uppercase().contains("BASIC");
    let fonts = has_font_lines(first);
    let mut decals: Vec<PadsDecal> = Vec::new();
    let mut i = 1;
    while i < lines.len() {
        let (ln, text) = lines[i];
        i += 1;
        if text.starts_with("*END") || text.starts_with("*PADS-LIBRARY") {
            break;
        }
        if text.starts_with('*') || text.starts_with("TIMESTAMP") {
            continue;
        }
        let tok: Vec<&str> = text.split_whitespace().collect();
        if let Some(h) = parse_header(&tok, ln)? {
            let mut d = PadsDecal {
                name: tok[0].to_owned(),
                unit: if basic { PadsUnit::Basic } else { h.unit },
                origin: h.origin,
                line: ln,
                labels: Vec::new(),
                pieces: Vec::new(),
                texts: Vec::new(),
                terminals: Vec::new(),
                stacks: BTreeMap::new(),
                unknown: Vec::new(),
            };
            parse_body(&mut d, &h, &lines, &mut i, fonts)?;
            decals.push(d);
        } else if let Some(d) = decals.last_mut() {
            d.unknown.push((ln, text.chars().take(80).collect()));
        } else {
            return Err(parse_err(format!("line {ln}: record before the first decal header")));
        }
    }
    if decals.is_empty() {
        return Err(parse_err("the library holds no decal"));
    }
    Ok(decals)
}

// ---------------------------------------------------------------------------------------------
// Footprint
// ---------------------------------------------------------------------------------------------

/// The footprint layer of a drawing level of a piece or free text.
pub(crate) fn kicad_layer(kind: &str, level: i32) -> Option<&'static str> {
    if kind.starts_with("COP") && level == 1 {
        return Some("F.Cu");
    }
    Some(match level {
        0 | 1 | 26 => "F.SilkS",
        27 => "B.SilkS",
        21 => "F.Fab",
        22 => "B.Fab",
        25 => "F.Mask",
        28 => "B.Mask",
        29 => "F.Paste",
        30 => "B.Paste",
        18 => "Dwgs.User",
        19 | 20 => "Cmts.User",
        _ => return None,
    })
}

struct Ctx<'a> {
    file: &'a str,
    decal: &'a str,
    log: LossLog,
}

impl Ctx<'_> {
    fn loc(&self, line: usize, tag: &str) -> SourceLocation {
        SourceLocation::at(self.file, line).with_item_path(format!("{}/{tag}", self.decal))
    }
}

type P2 = (f64, f64);

/// A point of a decal in millimetres (Y still up).
fn pt(d: &PadsDecal, x: f64, y: f64) -> P2 {
    let f = d.unit.mm_per_unit();
    (x * f, y * f)
}

fn on_circle(c: P2, r: f64, deg: f64) -> P2 {
    let a = deg.to_radians();
    (c.0 + r * a.cos(), c.1 + r * a.sin())
}

/// An arc in millimetres.
#[derive(Clone, Copy)]
struct ArcMm {
    centre: P2,
    radius: f64,
    start_angle: f64,
    sweep: f64,
}

impl ArcMm {
    fn start(&self) -> P2 {
        on_circle(self.centre, self.radius, self.start_angle)
    }
    fn mid(&self) -> P2 {
        on_circle(self.centre, self.radius, self.start_angle + self.sweep / 2.0)
    }
    fn end(&self) -> P2 {
        on_circle(self.centre, self.radius, self.start_angle + self.sweep)
    }
    fn full_circle(&self) -> bool {
        self.sweep.abs() >= 359.99
    }
    /// Points along the arc, at most 10 degrees apart.
    fn flatten(&self) -> Vec<P2> {
        let steps = ((self.sweep.abs() / 10.0).ceil() as usize).clamp(1, 72);
        (0..=steps).map(|k| on_circle(self.centre, self.radius, self.start_angle + self.sweep * k as f64 / steps as f64)).collect()
    }
}

/// A vertex of a piece: a point, reached along an arc when `arc` is set.
struct Vertex {
    p: P2,
    arc: Option<ArcMm>,
}

fn vertices(d: &PadsDecal, p: &PadsPiece) -> Vec<Vertex> {
    let f = d.unit.mm_per_unit();
    let mut v = Vec::with_capacity(p.coords.len());
    for c in &p.coords {
        v.push(Vertex { p: pt(d, c.x, c.y), arc: None });
        if let Some(a) = c.arc.filter(|a| a.radius * f > 1e-9) {
            let arc = ArcMm { centre: pt(d, a.centre.0, a.centre.1), radius: a.radius * f, start_angle: a.start_angle, sweep: a.sweep };
            v.push(Vertex { p: arc.end(), arc: Some(arc) });
        }
    }
    v
}

fn dist(a: P2, b: P2) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// The label or text layer and `justify` of a place; labels and free texts differ in how `UP` and
/// `DOWN` anchor (as in KiCad's PADS importer).
fn justify(pl: &PadsPlace, label: bool, back: bool) -> String {
    let mut j: Vec<&str> = Vec::new();
    match pl.hjust {
        PadsHJust::Left => j.push("left"),
        PadsHJust::Right => j.push("right"),
        PadsHJust::Center => {}
    }
    match (pl.vjust, label) {
        (PadsVJust::Up, true) | (PadsVJust::Down, false) => j.push("bottom"),
        (PadsVJust::Down, true) | (PadsVJust::Up, false) => j.push("top"),
        _ => {}
    }
    if back || pl.mirror {
        j.push("mirror");
    }
    if j.is_empty() { String::new() } else { format!(" (justify {})", j.join(" ")) }
}

/// The `fp_text` line of a free text, or the `property` of the reference or the value.
fn text_line(d: &PadsDecal, kind: &str, content: &str, pl: &PadsPlace, layer: &str, label: bool, hide: bool) -> String {
    let f = d.unit.mm_per_unit();
    let (x, y) = pt(d, pl.x, pl.y);
    let size = if pl.height > 0.0 { pl.height * f } else { 1.0 };
    let rot = if pl.rotation.rem_euclid(360.0) == 0.0 { String::new() } else { format!(" {}", n(pl.rotation)) };
    let just = justify(pl, label, layer.starts_with("B."));
    let head = text_head(kind, content);
    let hide = if hide { " (hide yes)" } else { "" };
    format!(
        "\t{head} (at {} {}{rot}) (layer {}){hide} (effects (font (size {} {}) (thickness {})){just}))\n",
        n(x),
        n(-y),
        q(layer),
        n(size),
        n(size),
        n(pl.width * f)
    )
}

/// Build the `.kicad_mod` text of one decal, and the log of what it could not hold.
pub fn decal_to_kicad_mod(d: &PadsDecal, file: &str) -> (String, LossLog) {
    let mut c = Ctx { file, decal: &d.name, log: LossLog::new() };
    let f = d.unit.mm_per_unit();
    let (mut fields, mut body) = (String::new(), String::new());
    let mut has_smd = false;
    let mut has_thru = false;
    let mut reference_done = false;
    let mut value_done = false;

    for (ln, text) in &d.unknown {
        let loc = c.loc(*ln, "record");
        c.log.drop_object("record", loc, format!("line \"{text}\" is not a decal record"));
    }

    // Pieces.
    for p in &d.pieces {
        let kind = p.kind.as_str();
        let Some(kl) = kicad_layer(kind, p.layer) else {
            let loc = c.loc(p.line, kind);
            c.log.drop_object(kind, loc, format!("layer {} has no footprint layer", p.layer));
            continue;
        };
        let stroke = format!("(stroke (width {}) (type solid))", n(p.width * f));
        match kind {
            "OPEN" | "CLOSED" | "COPOPN" | "COPCLS" if p.coords.len() >= 2 => {
                let filled = kind == "COPCLS";
                let closed = kind == "CLOSED" || filled;
                let vs = vertices(d, p);
                if filled {
                    let mut pts: Vec<P2> = Vec::new();
                    let mut arcs = false;
                    for v in &vs {
                        let new: Vec<P2> = match &v.arc {
                            Some(a) => {
                                arcs = true;
                                a.flatten()
                            }
                            None => vec![v.p],
                        };
                        for np in new {
                            if pts.last().is_none_or(|l| dist(*l, np) > 1e-9) {
                                pts.push(np);
                            }
                        }
                    }
                    if arcs {
                        let loc = c.loc(p.line, kind);
                        c.log.approx_object(kind, loc, "arcs of a filled copper shape flattened to line segments");
                    }
                    let list: Vec<String> = pts.iter().map(|v| xy(v.0, v.1)).collect();
                    let _ = writeln!(body, "\t(fp_poly (pts {}) {stroke} (fill solid) (layer {}))", list.join(" "), q(kl));
                    continue;
                }
                let line_seg = |a: P2, b: P2| {
                    format!("\t(fp_line (start {}) (end {}) {stroke} (layer {}))\n", at(a.0, a.1), at(b.0, b.1), q(kl))
                };
                for k in 1..vs.len() {
                    if let Some(a) = &vs[k].arc {
                        if a.full_circle() {
                            let _ = writeln!(
                                body,
                                "\t(fp_circle (center {}) (end {}) {stroke} (fill none) (layer {}))",
                                at(a.centre.0, a.centre.1),
                                at(a.centre.0 + a.radius, a.centre.1),
                                q(kl)
                            );
                        } else {
                            let (s, m, e) = (a.start(), a.mid(), a.end());
                            let _ = writeln!(
                                body,
                                "\t(fp_arc (start {}) (mid {}) (end {}) {stroke} (layer {}))",
                                at(s.0, s.1),
                                at(m.0, m.1),
                                at(e.0, e.1),
                                q(kl)
                            );
                        }
                    } else if dist(vs[k - 1].p, vs[k].p) > 1e-9 {
                        body.push_str(&line_seg(vs[k - 1].p, vs[k].p));
                    }
                }
                if closed && let (Some(first), Some(last)) = (vs.first(), vs.last()) && dist(first.p, last.p) > 1e-9 {
                    body.push_str(&line_seg(last.p, first.p));
                }
            }
            "CIRCLE" | "COPCIR" if p.coords.len() >= 2 => {
                let a = pt(d, p.coords[0].x, p.coords[0].y);
                let b = pt(d, p.coords[1].x, p.coords[1].y);
                let centre = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                let r = dist(a, b) / 2.0;
                let fill = if kind == "COPCIR" { "solid" } else { "none" };
                let _ = writeln!(
                    body,
                    "\t(fp_circle (center {}) (end {}) {stroke} (fill {fill}) (layer {}))",
                    at(centre.0, centre.1),
                    at(centre.0 + r, centre.1),
                    q(kl)
                );
            }
            "OPEN" | "CLOSED" | "COPOPN" | "COPCLS" | "CIRCLE" | "COPCIR" => {
                let loc = c.loc(p.line, kind);
                c.log.drop_object(kind, loc, "fewer than two coordinates");
            }
            other => {
                let loc = c.loc(p.line, other);
                c.log.drop_object(other, loc, format!("piece type {other} has no counterpart in a footprint"));
            }
        }
    }

    // Labels and texts.
    for l in &d.labels {
        let (kind, content, layer) = match l.name.to_ascii_lowercase().as_str() {
            "ref.des." if !reference_done => {
                reference_done = true;
                ("reference", "REF**".to_owned(), "F.SilkS")
            }
            "part type" if !value_done => {
                value_done = true;
                ("value", d.name.clone(), "F.Fab")
            }
            _ => {
                let loc = c.loc(l.line, "label");
                c.log.drop_object("label", loc, format!("attribute label \"{}\" is not read", l.name));
                continue;
            }
        };
        // The fields go ahead of the drawing, where the native writer puts them.
        let sink = if kind == "user" { &mut body } else { &mut fields };
        sink.push_str(&text_line(d, kind, &content, &l.place, layer, true, l.kind == "NONE"));
    }
    for t in &d.texts {
        let Some(kl) = kicad_layer("TEXT", t.place.layer) else {
            let loc = c.loc(t.line, "text");
            c.log.drop_object("text", loc, format!("layer {} has no footprint layer", t.place.layer));
            continue;
        };
        body.push_str(&text_line(d, "user", &t.text, &t.place, kl, false, false));
    }

    // Terminals.
    for (index, t) in d.terminals.iter().enumerate() {
        let stack = i64::try_from(index + 1).ok().and_then(|p| d.stacks.get(&p)).or_else(|| d.stacks.get(&0));
        let Some(stack) = stack else {
            let loc = c.loc(t.line, "pad");
            c.log.drop_object("pad", loc, format!("pin {} has no pad stack", t.pin));
            continue;
        };
        // Thermal and anti-pad shapes belong to plane layers; a size of 0 is "no pad here".
        let copper = |layers: &[i32]| {
            stack
                .layers
                .iter()
                .find(|l| layers.contains(&l.layer) && l.size > 0.0 && !matches!(l.shape.as_str(), "RT" | "ST" | "RA" | "SA"))
        };
        let (top, inner, bottom) = (copper(&[-2, 1]), copper(&[-1]), copper(&[0]));
        let hole = stack.layers.iter().find(|l| l.drill > 0.0);
        let primary = top.or(inner).or(bottom);
        if primary.is_none() && hole.is_none() {
            let loc = c.loc(t.line, "pad");
            c.log.drop_object("pad", loc, format!("the pad stack of pin {} has no copper layer and no hole", t.pin));
            continue;
        }
        if let (Some(a), Some(b)) = (top, bottom)
            && (a.shape != b.shape || (a.size - b.size).abs() > 1e-9)
        {
            let loc = c.loc(t.line, "pad");
            c.log.approx_object("pad", loc, "the bottom layer differs from the top layer: the top layer shape is used on all layers");
        }
        let (px, py) = pt(d, t.x, t.y);
        let mut notes: Vec<String> = Vec::new();
        // The copper shape: shape name, width and height, rotation, shift along the length and
        // the corner ratio of a rounded rectangle.
        let (kshape, w, h, angle, shift, rratio) = match primary {
            None => {
                let dr = hole.map_or(0.0, |l| l.drill * f);
                notes.push("the stack has no copper size: the pad is as large as the hole".to_owned());
                ("circle", dr, dr, 0.0, 0.0, None)
            }
            Some(pl) => {
                let size = pl.size * f;
                let length = pl.length * f;
                let ratio = |w: f64, h: f64| {
                    let r = pl.corner * f / w.min(h).max(1e-9);
                    Some(r.min(0.5))
                };
                let corner_ratio = |w: f64, h: f64, notes: &mut Vec<String>| {
                    if pl.corner < 0.0 {
                        notes.push("the chamfered corner of the pad is drawn square".to_owned());
                        None
                    } else if pl.corner > 0.0 {
                        ratio(w, h)
                    } else {
                        None
                    }
                };
                match pl.shape.as_str() {
                    "R" | "A" | "C" | "O" | "OT" => ("circle", size, size, 0.0, 0.0, None),
                    "S" => ("rect", size, size, 0.0, 0.0, corner_ratio(size, size, &mut notes)),
                    "OF" => ("oval", length, size, pl.rotation, pl.offset * f, None),
                    "RF" => ("rect", length, size, pl.rotation, pl.offset * f, corner_ratio(length, size, &mut notes)),
                    "RC" => {
                        let r = corner_ratio(length, size, &mut notes).or(Some(0.25));
                        ("rect", length, size, pl.rotation, pl.offset * f, r)
                    }
                    "OC" => ("rect", size, size, 0.0, 0.0, Some(0.25)),
                    other => {
                        notes.push(format!("pad shape {other} drawn as a round pad"));
                        ("circle", size, size, 0.0, 0.0, None)
                    }
                }
            }
        };
        for note in notes {
            let loc = c.loc(t.line, "pad");
            c.log.approx_object("pad", loc, note);
        }
        let kshape_name = match (kshape, rratio) {
            ("rect", Some(_)) => "roundrect",
            (s, _) => s,
        };
        let rr = rratio.map_or(String::new(), |r| format!(" (roundrect_rratio {})", n(r)));
        let ang = if angle.rem_euclid(360.0) == 0.0 { String::new() } else { format!(" {}", n(angle)) };
        if let Some(hl) = hole {
            has_thru = true;
            let dr = hl.drill * f;
            let kind = if hl.plated { "thru_hole" } else { "np_thru_hole" };
            let slot = hl.slot.filter(|s| s.1 * f > dr * 1.0001);
            let mut drill = match slot {
                Some((ori, len, _)) => {
                    let rel = (ori - angle).rem_euclid(360.0);
                    let vertical = (rel > 45.0 && rel < 135.0) || (rel > 225.0 && rel < 315.0);
                    if vertical { format!("(drill oval {} {}", n(dr), n(len * f)) } else { format!("(drill oval {} {}", n(len * f), n(dr)) }
                }
                None => format!("(drill {}", n(dr)),
            };
            if shift != 0.0 {
                let _ = write!(drill, " (offset {} 0)", n(shift));
            }
            drill.push(')');
            let _ = writeln!(
                body,
                "\t(pad {} {kind} {kshape_name} (at {}{ang}) (size {} {}){rr} {drill} (layers \"*.Cu\" \"*.Mask\"))",
                q(&t.pin),
                at(px, py),
                n(w),
                n(h)
            );
        } else {
            has_smd = true;
            let side = if top.is_none() && inner.is_none() && bottom.is_some() { "B" } else { "F" };
            let rad = angle.to_radians();
            let (px, py) = (px + shift * rad.cos(), py + shift * rad.sin());
            let _ = writeln!(
                body,
                "\t(pad {} smd {kshape_name} (at {}{ang}) (size {} {}){rr} (layers \"{side}.Cu\" \"{side}.Mask\" \"{side}.Paste\"))",
                q(&t.pin),
                at(px, py),
                n(w),
                n(h)
            );
        }
    }

    let mut out = String::new();
    let _ = writeln!(out, "(footprint {}", q(&d.name));
    let _ = writeln!(out, "\t(version 20241229)");
    let _ = writeln!(out, "\t(generator \"ticad-pads\")");
    let _ = writeln!(out, "\t(layer \"F.Cu\")");
    if has_thru {
        let _ = writeln!(out, "\t(attr through_hole)");
    } else if has_smd {
        let _ = writeln!(out, "\t(attr smd)");
    }
    if !reference_done {
        let _ = writeln!(out, "\t(property \"Reference\" \"REF**\" (at 0 0) (layer \"F.SilkS\") (hide yes) (effects (font (size 1 1) (thickness 0.15))))");
    }
    if !value_done {
        let _ = writeln!(out, "\t(property \"Value\" {} (at 0 0) (layer \"F.Fab\") (hide yes) (effects (font (size 1 1) (thickness 0.15))))", q(&d.name));
    }
    out.push_str(&fields);
    out.push_str(&body);
    out.push_str(")\n");
    (out, c.log)
}

// ---------------------------------------------------------------------------------------------
// The library
// ---------------------------------------------------------------------------------------------

struct Cached {
    modified: Option<SystemTime>,
    len: u64,
    decals: Arc<Vec<PadsDecal>>,
}

/// A read-only footprint library over a PADS ASCII decal library, read in place.
///
/// The file is parsed on first use and again when its modification time or size changes, so the
/// library always reflects the file on disk. `save` and `delete` refuse.
pub struct PadsLibrary {
    path: PathBuf,
    cache: Mutex<Option<Cached>>,
}

impl PadsLibrary {
    /// Library over the decal file at `path`. The file is not read until the first call.
    pub fn open(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), cache: Mutex::new(None) }
    }

    /// Library for a library table entry of type `pads` (compared without regard to case) with
    /// the resolved file `uri`. Another type is an error: the caller picks the reader by type.
    pub fn from_table_entry(format: &str, uri: impl Into<PathBuf>) -> Result<Self, LibError> {
        if format.eq_ignore_ascii_case("pads") {
            Ok(Self::open(uri))
        } else {
            Err(LibError::InvalidId(format!("library format \"{format}\" is not pads")))
        }
    }

    /// Path of the decal file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn data(&self) -> Result<Arc<Vec<PadsDecal>>, LibError> {
        let read = |e| LibError::Io(e).in_file(&self.path);
        let meta = std::fs::metadata(&self.path).map_err(read)?;
        let modified = meta.modified().ok();
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = cache.as_ref()
            && c.modified == modified
            && c.len == meta.len()
        {
            return Ok(c.decals.clone());
        }
        if meta.len() > MAX_FILE_BYTES {
            return Err(parse_err(format!("library file is {} bytes, more than the {MAX_FILE_BYTES} that are read", meta.len())).in_file(&self.path));
        }
        let bytes = std::fs::read(&self.path).map_err(read)?;
        let decals = Arc::new(parse_decals(&decode_text(&bytes)).map_err(|e| e.in_file(&self.path))?);
        *cache = Some(Cached { modified, len: meta.len(), decals: decals.clone() });
        Ok(decals)
    }

    /// The footprint of decal `name` and the log of what it could not hold.
    pub fn load_with_loss(&self, name: &str) -> Result<(Footprint, LossLog), LibError> {
        let decals = self.data()?;
        let d = decals.iter().find(|d| d.name == name).ok_or_else(|| LibError::NotFound(name.to_owned()))?;
        let file = self.path.file_name().and_then(|f| f.to_str()).unwrap_or("library.d");
        let (text, log) = decal_to_kicad_mod(d, file);
        let (fp, _) = ticad_model::read::read_footprint_file(&text).map_err(|e| parse_err(format!("decal {name}: {e}")))?;
        Ok((fp, log))
    }

    /// The loss log of decal `name`.
    pub fn loss_log(&self, name: &str) -> Result<LossLog, LibError> {
        self.load_with_loss(name).map(|(_, log)| log)
    }
}

impl Library<Footprint> for PadsLibrary {
    fn list(&self) -> Result<Vec<String>, LibError> {
        let names: BTreeSet<String> = self.data()?.iter().map(|d| d.name.clone()).collect();
        Ok(names.into_iter().collect())
    }

    fn load(&self, name: &str) -> Result<Footprint, LibError> {
        self.load_with_loss(name).map(|(fp, _)| fp)
    }

    fn save(&self, name: &str, _item: &Footprint) -> Result<(), LibError> {
        Err(LibError::ReadOnly(format!("PADS library {} cannot be written (saving {name})", self.path.display())))
    }

    fn delete(&self, name: &str) -> Result<(), LibError> {
        Err(LibError::ReadOnly(format!("PADS library {} cannot be written (deleting {name})", self.path.display())))
    }

    fn is_read_only(&self) -> bool {
        true
    }
}
