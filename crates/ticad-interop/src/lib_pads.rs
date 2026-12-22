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
//! A decal starts with a header line `name unit origin-x origin-y ...` (the counts that follow are
//! not needed: the records are recognised by their form). The unit is `I` (mils), `M` (millimetres),
//! `D` (decimils) or `B` (PADS basic units, 38100 to the mil). The decal origin is subtracted
//! from every coordinate. Records, one per line, with the lines of a record following it:
//!
//! * `"Ref.Des." x y rotation layer height width ...` and `"Part Type" ...`: the reference and the
//!   value labels. Other labels are dropped and logged.
//! * `OPEN n width layer`, `CLOSED n width layer`, `CIRCLE n width layer`, `COPCLS`, `COPOPN`,
//!   `COPCIR`, each followed by `n` coordinate lines. A coordinate line is `x y`, or
//!   `x y angle1 angle2 llx lly urx ury` for an arc that ends at `x y`: the arc runs
//!   counter-clockwise from `angle1` to `angle2` about the centre of the box. `CIRCLE` gives
//!   the two ends of a diameter. Other piece types (keep-outs, tagged pieces) are dropped and
//!   logged.
//! * `x y rotation layer height width mirror hjust vjust ...` followed by a line of text.
//! * `Tx y nx ny pin`: a terminal, the position of pad `pin`.
//! * `PAD pin layers drill plating ...` followed by one `layer size shape [params]` line per
//!   layer: the pad stack of pin `pin` (pin 0 is the default for every pin). Layer 1 is the top,
//!   -1 the bottom and -2 the inner layers. Shapes `R` (round), `S` (square), `OF` (oval finger,
//!   `ori length offset`) and `RF` (rectangular finger, `corner ori length offset`) are
//!   read; annular and other shapes are approximated by a round or square pad and logged.
//!
//! Drawing layers map to footprint layers as 0 and 26 to `F.SilkS`, 27 to `B.SilkS`, 28 to
//! `F.Fab`, 29 to `B.Fab`, 1 to `F.Cu` and -1 to `B.Cu`; a piece on another layer is dropped and
//! logged. Y is up in PADS and down in the model, and angles are counter-clockwise in both.
//!
//! Input that does not parse is an error and never a panic.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use ticad_lib::{LibError, Library};
use ticad_model::Footprint;

use crate::lib_eagle::{at, n, q, xy};
use crate::loss::{LossLog, SourceLocation};

/// The largest library file that is read; a larger one is an error, not an allocation.
pub(crate) const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;

/// The most coordinate lines one piece may claim; a larger count is an error, not a loop.
const MAX_PIECE_COORDS: usize = 1_000_000;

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
    Basic,
}

impl PadsUnit {
    fn from_code(code: &str) -> Option<PadsUnit> {
        match code {
            "I" | "i" => Some(PadsUnit::Mil),
            "M" | "m" => Some(PadsUnit::Metric),
            "D" | "d" => Some(PadsUnit::Decimil),
            "B" | "b" => Some(PadsUnit::Basic),
            _ => None,
        }
    }

    /// Millimetres in one unit.
    pub fn mm_per_unit(self) -> f64 {
        match self {
            PadsUnit::Mil => 0.0254,
            PadsUnit::Metric => 1.0,
            PadsUnit::Decimil => 0.00254,
            PadsUnit::Basic => 0.0254 / 38100.0,
        }
    }
}

/// The arc data of a coordinate line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PadsArc {
    pub start_angle: f64,
    pub end_angle: f64,
    pub centre: (f64, f64),
    pub radius: f64,
}

/// One point of a piece; with `arc` set, the piece reaches the point along an arc.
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

/// A text of a decal.
#[derive(Debug, Clone, PartialEq)]
pub struct PadsText {
    pub x: f64,
    pub y: f64,
    pub rotation: f64,
    pub layer: i32,
    pub height: f64,
    pub width: f64,
    pub mirror: bool,
    pub hjust: i32,
    pub vjust: i32,
    pub text: String,
    pub line: usize,
}

/// A reference or attribute label of a decal.
#[derive(Debug, Clone, PartialEq)]
pub struct PadsLabel {
    pub name: String,
    pub x: f64,
    pub y: f64,
    pub rotation: f64,
    pub height: f64,
    pub width: f64,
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
    pub layer: i32,
    pub size: f64,
    pub shape: String,
    pub params: Vec<f64>,
}

/// A pad stack.
#[derive(Debug, Clone, PartialEq)]
pub struct PadsStack {
    pub drill: f64,
    pub plated: bool,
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
    /// Lines that no record form matched, with their line numbers.
    pub unknown: Vec<(usize, String)>,
}

// ---------------------------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------------------------

const PIECE_KINDS: [&str; 9] = ["OPEN", "CLOSED", "CIRCLE", "COPCLS", "COPOPN", "COPCIR", "KPTCLS", "KPTCIR", "TAGGED"];

fn is_decal_header(tok: &[&str]) -> bool {
    tok.len() >= 4 && tok[1].len() == 1 && PadsUnit::from_code(tok[1]).is_some() && is_num(tok[2]) && is_num(tok[3])
}

fn int_tok(tok: &str, line: usize) -> Result<i64, LibError> {
    tok.parse::<i64>().map_err(|_| parse_err(format!("line {line}: \"{tok}\" is not an integer")))
}

fn parse_coord(text: &str, line: usize) -> Result<PadsCoord, LibError> {
    let t: Vec<&str> = text.split_whitespace().collect();
    if t.len() < 2 {
        return Err(parse_err(format!("line {line}: coordinate line has fewer than two numbers")));
    }
    let (x, y) = (num(t[0], line)?, num(t[1], line)?);
    let arc = if t.len() >= 8 {
        let (llx, lly, urx, ury) = (num(t[4], line)?, num(t[5], line)?, num(t[6], line)?, num(t[7], line)?);
        Some(PadsArc {
            start_angle: num(t[2], line)?,
            end_angle: num(t[3], line)?,
            centre: ((llx + urx) / 2.0, (lly + ury) / 2.0),
            radius: ((urx - llx).abs().max((ury - lly).abs())) / 2.0,
        })
    } else {
        None
    };
    Ok(PadsCoord { x, y, arc })
}

fn parse_label(text: &str, line: usize) -> Result<PadsLabel, LibError> {
    let rest = &text[1..];
    let end = rest.find('"').ok_or_else(|| parse_err(format!("line {line}: label name has no closing quote")))?;
    let name = rest[..end].to_owned();
    let t: Vec<&str> = rest[end + 1..].split_whitespace().collect();
    if t.len() < 6 {
        return Err(parse_err(format!("line {line}: label \"{name}\" needs x y rotation layer height width")));
    }
    Ok(PadsLabel {
        name,
        x: num(t[0], line)?,
        y: num(t[1], line)?,
        rotation: num(t[2], line)?,
        height: num(t[4], line)?,
        width: num(t[5], line)?,
        line,
    })
}

fn take_lines<'a>(
    lines: &[(usize, &'a str)],
    i: &mut usize,
    count: usize,
    what: &str,
    at_line: usize,
) -> Result<Vec<(usize, &'a str)>, LibError> {
    if count > lines.len().saturating_sub(*i) {
        return Err(parse_err(format!("line {at_line}: {what} claims {count} lines but the file ends first")));
    }
    let out = lines[*i..*i + count].to_vec();
    *i += count;
    Ok(out)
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
    match lines.first() {
        Some((_, first)) if first.starts_with("*PADS-LIBRARY-PCB-DECALS") => {}
        Some((l, first)) if first.starts_with("*PADS") => {
            return Err(parse_err(format!("line {l}: {first} is not a PCB decal library")));
        }
        _ => return Err(parse_err("not a PADS ASCII decal library (the first line must be *PADS-LIBRARY-PCB-DECALS-V9*)")),
    }
    let mut decals: Vec<PadsDecal> = Vec::new();
    let mut i = 1;
    while i < lines.len() {
        let (ln, text) = lines[i];
        i += 1;
        let tok: Vec<&str> = text.split_whitespace().collect();
        if text.starts_with("*END") {
            break;
        }
        if text.starts_with('*') {
            continue;
        }
        if is_decal_header(&tok) {
            decals.push(PadsDecal {
                name: tok[0].to_owned(),
                unit: PadsUnit::from_code(tok[1]).unwrap_or(PadsUnit::Mil),
                origin: (num(tok[2], ln)?, num(tok[3], ln)?),
                line: ln,
                labels: Vec::new(),
                pieces: Vec::new(),
                texts: Vec::new(),
                terminals: Vec::new(),
                stacks: BTreeMap::new(),
                unknown: Vec::new(),
            });
            continue;
        }
        let Some(d) = decals.last_mut() else {
            return Err(parse_err(format!("line {ln}: record before the first decal header")));
        };
        if tok[0] == "TIMESTAMP" {
            continue;
        }
        if text.starts_with('"') {
            d.labels.push(parse_label(text, ln)?);
        } else if PIECE_KINDS.contains(&tok[0]) && tok.len() >= 2 && is_num(tok[1]) {
            let count = int_tok(tok[1], ln)?;
            let count = usize::try_from(count).ok().filter(|c| *c <= MAX_PIECE_COORDS).ok_or_else(|| {
                parse_err(format!("line {ln}: piece claims {count} coordinates (at most {MAX_PIECE_COORDS})"))
            })?;
            let width = tok.get(2).map(|t| num(t, ln)).transpose()?.unwrap_or(0.0);
            let layer = tok.get(3).map(|t| int_tok(t, ln)).transpose()?.unwrap_or(0);
            let layer = i32::try_from(layer).map_err(|_| parse_err(format!("line {ln}: layer {layer} is out of range")))?;
            let mut coords = Vec::new();
            for (cl, ctext) in take_lines(&lines, &mut i, count, "piece", ln)? {
                coords.push(parse_coord(ctext, cl)?);
            }
            d.pieces.push(PadsPiece { kind: tok[0].to_owned(), width, layer, coords, line: ln });
        } else if tok[0] == "PAD" && tok.len() >= 3 && is_num(tok[1]) {
            let pin = int_tok(tok[1], ln)?;
            let count = int_tok(tok[2], ln)?;
            let count = usize::try_from(count)
                .ok()
                .filter(|c| *c <= MAX_STACK_LAYERS)
                .ok_or_else(|| parse_err(format!("line {ln}: pad stack claims {count} layers")))?;
            let drill = tok.get(3).map(|t| num(t, ln)).transpose()?.unwrap_or(0.0);
            let plated = tok.get(4).is_none_or(|p| !p.eq_ignore_ascii_case("N"));
            let mut layers = Vec::new();
            for (cl, ctext) in take_lines(&lines, &mut i, count, "pad stack", ln)? {
                let t: Vec<&str> = ctext.split_whitespace().collect();
                if t.len() < 3 {
                    return Err(parse_err(format!("line {cl}: pad stack layer needs layer, size and shape")));
                }
                let layer = i32::try_from(int_tok(t[0], cl)?)
                    .map_err(|_| parse_err(format!("line {cl}: layer \"{}\" is out of range", t[0])))?;
                let params = t[3..].iter().filter(|p| is_num(p)).map(|p| num(p, cl)).collect::<Result<Vec<_>, _>>()?;
                layers.push(PadsStackLayer { layer, size: num(t[1], cl)?, shape: t[2].to_ascii_uppercase(), params });
            }
            d.stacks.insert(pin, PadsStack { drill, plated, layers, line: ln });
        } else if tok[0].starts_with('T')
            && (tok[0] == "T" || is_num(&tok[0][1..]))
            && (if tok[0] == "T" { tok.len() >= 6 } else { tok.len() >= 5 })
        {
            let mut v: Vec<&str> = Vec::new();
            if tok[0] != "T" {
                v.push(&tok[0][1..]);
            }
            v.extend(&tok[1..]);
            d.terminals.push(PadsTerminal { x: num(v[0], ln)?, y: num(v[1], ln)?, pin: v[4].to_owned(), line: ln });
        } else if tok.len() >= 8 && tok[..8].iter().all(|t| is_num(t)) {
            let Some(&(_, body)) = lines.get(i) else {
                return Err(parse_err(format!("line {ln}: text record has no text line")));
            };
            i += 1;
            let layer = i32::try_from(int_tok(tok[3], ln)?)
                .map_err(|_| parse_err(format!("line {ln}: layer \"{}\" is out of range", tok[3])))?;
            d.texts.push(PadsText {
                x: num(tok[0], ln)?,
                y: num(tok[1], ln)?,
                rotation: num(tok[2], ln)?,
                layer,
                height: num(tok[4], ln)?,
                width: num(tok[5], ln)?,
                mirror: num(tok[6], ln)? != 0.0,
                hjust: num(tok[7], ln)? as i32,
                vjust: tok.get(8).map(|t| num(t, ln)).transpose()?.unwrap_or(0.0) as i32,
                text: body.to_owned(),
                line: ln,
            });
        } else {
            d.unknown.push((ln, text.chars().take(80).collect()));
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

fn kicad_layer(layer: i32) -> Option<&'static str> {
    Some(match layer {
        0 | 26 => "F.SilkS",
        27 => "B.SilkS",
        28 => "F.Fab",
        29 => "B.Fab",
        1 => "F.Cu",
        -1 => "B.Cu",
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

/// Point in decal coordinates to millimetres from the decal origin.
fn pt(d: &PadsDecal, x: f64, y: f64) -> (f64, f64) {
    let f = d.unit.mm_per_unit();
    ((x - d.origin.0) * f, (y - d.origin.1) * f)
}

fn arc_mid(prev: (f64, f64), end: (f64, f64), a: &PadsArc) -> Option<(f64, f64)> {
    if a.radius < 1e-12 || (prev.0 - end.0).hypot(prev.1 - end.1) < 1e-12 {
        return None;
    }
    let mut sweep = (a.end_angle - a.start_angle).rem_euclid(360.0);
    if sweep < 1e-9 {
        sweep = 360.0;
    }
    let mid = (a.start_angle + sweep / 2.0).to_radians();
    Some((a.centre.0 + a.radius * mid.cos(), a.centre.1 + a.radius * mid.sin()))
}

/// Build the `.kicad_mod` text of one decal, and the log of what it could not hold.
pub fn decal_to_kicad_mod(d: &PadsDecal, file: &str) -> (String, LossLog) {
    let mut c = Ctx { file, decal: &d.name, log: LossLog::new() };
    let f = d.unit.mm_per_unit();
    let mut body = String::new();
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
        let Some(kl) = kicad_layer(p.layer) else {
            let loc = c.loc(p.line, kind);
            c.log.drop_object(kind, loc, format!("layer {} has no footprint layer", p.layer));
            continue;
        };
        let stroke = format!("(stroke (width {}) (type solid))", n(p.width * f));
        match kind {
            "OPEN" | "CLOSED" | "COPOPN" | "COPCLS" if p.coords.len() >= 2 => {
                let filled = kind == "COPCLS";
                let closed = kind == "CLOSED" || filled;
                let mut pts: Vec<(f64, f64)> = Vec::new();
                let mut arcs = false;
                let mut segs = String::new();
                let mut prev: Option<(f64, f64)> = None;
                for co in &p.coords {
                    let cur = pt(d, co.x, co.y);
                    if let Some(pv) = prev {
                        let mid = co.arc.as_ref().and_then(|a| {
                            let a = PadsArc {
                                centre: pt(d, a.centre.0, a.centre.1),
                                radius: a.radius * f,
                                ..*a
                            };
                            arc_mid(pv, cur, &a)
                        });
                        if let Some(m) = mid {
                            arcs = true;
                            let _ = writeln!(
                                segs,
                                "\t(fp_arc (start {}) (mid {}) (end {}) {stroke} (layer {}))",
                                at(pv.0, pv.1),
                                at(m.0, m.1),
                                at(cur.0, cur.1),
                                q(kl)
                            );
                            pts.push(m);
                        } else {
                            let _ = writeln!(
                                segs,
                                "\t(fp_line (start {}) (end {}) {stroke} (layer {}))",
                                at(pv.0, pv.1),
                                at(cur.0, cur.1),
                                q(kl)
                            );
                        }
                    }
                    pts.push(cur);
                    prev = Some(cur);
                }
                if filled {
                    if arcs {
                        let loc = c.loc(p.line, kind);
                        c.log.approx_object(kind, loc, "arcs of a filled copper shape flattened to two line segments");
                    }
                    let list: Vec<String> = pts.iter().map(|v| xy(v.0, v.1)).collect();
                    let _ = writeln!(
                        body,
                        "\t(fp_poly (pts {}) {stroke} (fill solid) (layer {}))",
                        list.join(" "),
                        q(kl)
                    );
                } else {
                    body.push_str(&segs);
                    if closed && let (Some(first), Some(last)) = (pts.first(), prev) {
                        let _ = writeln!(
                            body,
                            "\t(fp_line (start {}) (end {}) {stroke} (layer {}))",
                            at(last.0, last.1),
                            at(first.0, first.1),
                            q(kl)
                        );
                    }
                }
            }
            "CIRCLE" | "COPCIR" if p.coords.len() >= 2 => {
                let a = pt(d, p.coords[0].x, p.coords[0].y);
                let b = pt(d, p.coords[1].x, p.coords[1].y);
                let centre = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                let r = (a.0 - b.0).hypot(a.1 - b.1) / 2.0;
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
        let (x, y) = pt(d, l.x, l.y);
        let size = if l.height > 0.0 { l.height * f } else { 1.0 };
        let rot = if l.rotation.rem_euclid(360.0) == 0.0 { String::new() } else { format!(" {}", n(l.rotation)) };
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
        let _ = writeln!(
            body,
            "\t(fp_text {kind} {} (at {} {}{rot}) (layer {}) (effects (font (size {} {}) (thickness {}))))",
            q(&content),
            n(x),
            n(-y),
            q(layer),
            n(size),
            n(size),
            n(l.width * f)
        );
    }
    for t in &d.texts {
        let Some(kl) = kicad_layer(t.layer) else {
            let loc = c.loc(t.line, "text");
            c.log.drop_object("text", loc, format!("layer {} has no footprint layer", t.layer));
            continue;
        };
        let (x, y) = pt(d, t.x, t.y);
        let size = if t.height > 0.0 { t.height * f } else { 1.0 };
        let mut justify: Vec<&str> = Vec::new();
        match t.hjust {
            0 => justify.push("left"),
            2 => justify.push("right"),
            _ => {}
        }
        match t.vjust {
            0 => justify.push("bottom"),
            2 => justify.push("top"),
            _ => {}
        }
        if kl.starts_with("B.") {
            justify.push("mirror");
        }
        if t.mirror {
            let loc = c.loc(t.line, "text");
            c.log.approx_object("text", loc, "mirror flag of the text not applied");
        }
        let just = if justify.is_empty() { String::new() } else { format!(" (justify {})", justify.join(" ")) };
        let rot = if t.rotation.rem_euclid(360.0) == 0.0 { String::new() } else { format!(" {}", n(t.rotation)) };
        let _ = writeln!(
            body,
            "\t(fp_text user {} (at {} {}{rot}) (layer {}) (effects (font (size {} {}) (thickness {})){just}))",
            q(&t.text),
            n(x),
            n(-y),
            q(kl),
            n(size),
            n(size),
            n(t.width * f)
        );
    }

    // Terminals.
    for t in &d.terminals {
        let stack = t.pin.parse::<i64>().ok().and_then(|p| d.stacks.get(&p)).or_else(|| d.stacks.get(&0));
        let Some(stack) = stack else {
            let loc = c.loc(t.line, "pad");
            c.log.drop_object("pad", loc, format!("pin {} has no pad stack", t.pin));
            continue;
        };
        let top = stack.layers.iter().find(|l| l.layer == 1);
        let bottom = stack.layers.iter().find(|l| l.layer == -1);
        let inner = stack.layers.iter().find(|l| l.layer == -2);
        let Some(primary) = top.or(inner).or(bottom) else {
            let loc = c.loc(t.line, "pad");
            c.log.drop_object("pad", loc, format!("the pad stack of pin {} has no copper layer", t.pin));
            continue;
        };
        if let (Some(a), Some(b)) = (top, bottom)
            && (a.shape != b.shape || (a.size - b.size).abs() > 1e-9)
        {
            let loc = c.loc(t.line, "pad");
            c.log.approx_object("pad", loc, "the bottom layer differs from the top layer: the top layer shape is used on all layers");
        }
        let size = primary.size * f;
        let mut shape_note: Option<String> = None;
        let (kshape, w, h, angle, shift) = match primary.shape.as_str() {
            "R" => ("circle", size, size, 0.0, 0.0),
            "S" => ("rect", size, size, 0.0, 0.0),
            "OF" | "RF" => {
                let skip = usize::from(primary.shape == "RF");
                let ori = primary.params.get(skip).copied().unwrap_or(0.0);
                let length = primary.params.get(skip + 1).copied().unwrap_or(primary.size) * f;
                let offset = primary.params.get(skip + 2).copied().unwrap_or(0.0) * f;
                let ks = if primary.shape == "OF" { "oval" } else { "rect" };
                (ks, length.max(size), size, ori, offset)
            }
            "SA" => {
                shape_note = Some("annular square pad drawn as a solid square".to_owned());
                ("rect", size, size, 0.0, 0.0)
            }
            other => {
                shape_note = Some(format!("pad shape {other} drawn as a round pad"));
                ("circle", size, size, 0.0, 0.0)
            }
        };
        if let Some(note) = shape_note {
            let loc = c.loc(t.line, "pad");
            c.log.approx_object("pad", loc, note);
        }
        let (px, py) = pt(d, t.x, t.y);
        let rad = angle.to_radians();
        let (px, py) = (px + shift * rad.cos(), py + shift * rad.sin());
        let ang = if angle.rem_euclid(360.0) == 0.0 { String::new() } else { format!(" {}", n(angle)) };
        let drill = stack.drill * f;
        if drill > 0.0 {
            has_thru = true;
            let kind = if stack.plated { "thru_hole" } else { "np_thru_hole" };
            let _ = writeln!(
                body,
                "\t(pad {} {kind} {kshape} (at {}{ang}) (size {} {}) (drill {}) (layers \"*.Cu\" \"*.Mask\"))",
                q(&t.pin),
                at(px, py),
                n(w),
                n(h),
                n(drill)
            );
        } else {
            has_smd = true;
            let side = if top.is_none() && inner.is_none() && bottom.is_some() { "B" } else { "F" };
            let _ = writeln!(
                body,
                "\t(pad {} smd {kshape} (at {}{ang}) (size {} {}) (layers \"{side}.Cu\" \"{side}.Mask\" \"{side}.Paste\"))",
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
        let _ = writeln!(out, "\t(fp_text reference \"REF**\" (at 0 0) (layer \"F.SilkS\") (effects (font (size 1 1) (thickness 0.15))) hide)");
    }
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
        let meta = std::fs::metadata(&self.path)?;
        let modified = meta.modified().ok();
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = cache.as_ref()
            && c.modified == modified
            && c.len == meta.len()
        {
            return Ok(c.decals.clone());
        }
        if meta.len() > MAX_FILE_BYTES {
            return Err(parse_err(format!("library file is {} bytes, more than the {MAX_FILE_BYTES} that are read", meta.len())));
        }
        let bytes = std::fs::read(&self.path)?;
        let decals = Arc::new(parse_decals(&decode_text(&bytes))?);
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
