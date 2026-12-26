//! PADS ASCII board importer (REQ_LIB_169, REQ_LIB_172, `ARCH_IO_003`).
//!
//! Reads the ASCII design file PADS Layout (PowerPCB) exports, whose first line is like
//! `!PADS-POWERPCB-V9.4-MILS! DESIGN DATABASE ASCII FILE 1.0`. The units are `MILS`, `METRIC`,
//! `INCHES` or `BASIC` (38100 to the mil); a header without one uses `UNITS` of `*PCB*`. PADS
//! has Y up, the board model Y down. Part decals are read by [`crate::lib_pads`].
//!
//! Sections read: `*PCB*`, `*MISC*` (layers, net classes, rule sets), `*PARTDECAL*`,
//! `*PARTTYPE*`, `*PART*`, `*VIA*`, `*LINES*`, `*TEXT*`, `*NET*` and `*ROUTE*` (`*SIGNAL*`
//! records) and `*POUR*`. Other sections, and records of these sections that are not understood,
//! are listed in the [`ImportReport`] with their section and line. The part labels and the blocks
//! of `*MISC*` other than layers, net classes and rule sets get one report entry each.
//!
//! Records as read, beyond the decals:
//!
//! * A part: `REF PARTTYPE[@DECAL] X Y ORI GLUE MIRROR [ALT ...]`. A mirrored part (`M`) is on
//!   the bottom: it is mirrored left to right, then turned by `ORI` clockwise (`ORI` is as seen from
//!   the bottom).
//! * A route corner: `X Y LAYER WIDTH FLAGS [VIA] [CW|CCW]`. Layer and width are those of the
//!   segment that starts at the corner; layer 65 is unrouted. A `CW` or `CCW` corner is the
//!   centre of an arc from the corner before it to the corner after it.
//! * A pour piece has one line more for each arc, `X Y BEGIN SWEEP`, the centre of the arc.
//! * A drawing item: `NAME TYPE X Y PIECES [TEXTS] [SIGNAL]`, its pieces relative to `X Y` and
//!   followed by its texts. A
//!   pour item: `NAME TYPE X Y PIECES FLAGS [OWNER SIGNAL [HATCHGRID HATCHRAD PRIORITY]]`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;

use ticad_core::ops::{FlipAxis, flip_footprint_in_place, place_footprint_in_place};
use ticad_model::annot::{HAlign, TextItem, VAlign};
use ticad_model::read::read_footprint_file;
use ticad_model::stack::{LayerStack, StackKind, StackLayer};
use ticad_model::{
    Board, Footprint, Graphic, GraphicGeom, Keepout, LayerDef, LayerId, LayerSet, NetClass, NetId, Nm, PadKind,
    Point, Shape, Track, TrackGeom, UnusedLayers, Via, Zone, ZoneConnection,
};
use ticad_rules::model::{LayerSel, LayerValues, MinOptMax, Rule, RuleKind, RuleSet, Severity};
use ticad_rules::scope::Expr;

use super::layermap::{ForeignLayer, LayerFunction, LayerMap, auto_map};
use super::{ImportError, ImportOptions, ImportReport, Importer};
use crate::lib_pads::{MAX_FILE_BYTES, PadsDecal, decal_to_kicad_mod, decode_text, kicad_layer, parse_decals};
use crate::loss::SourceLocation;

/// The PADS ASCII board importer (`import.board format=pads`).
pub struct PadsImporter;

impl Importer for PadsImporter {
    fn id(&self) -> &'static str {
        "pads"
    }

    fn name(&self) -> &'static str {
        "PADS ASCII"
    }

    fn probe(&self, head: &[u8]) -> bool {
        let text = String::from_utf8_lossy(&head[..head.len().min(256)]).to_ascii_uppercase();
        let first = text.trim_start_matches('\u{feff}').lines().next().unwrap_or("");
        first.starts_with("!PADS-") && !first.contains("LOGIC") && !first.contains("LIBRARY")
    }

    fn import(&self, path: &Path, options: &ImportOptions) -> Result<(Board, ImportReport), ImportError> {
        let fail = |e: String| ImportError(format!("{}: {e}", path.display()));
        let len = std::fs::metadata(path).map_err(|e| fail(e.to_string()))?.len();
        if len > MAX_FILE_BYTES {
            return Err(fail(format!("file is {len} bytes, more than the {MAX_FILE_BYTES} that are read")));
        }
        let bytes = std::fs::read(path).map_err(|e| fail(e.to_string()))?;
        if !self.probe(&bytes) {
            return Err(fail("line 1: not a PADS ASCII board file (!PADS-POWERPCB-...)".into()));
        }
        let file = path.file_name().and_then(|f| f.to_str()).unwrap_or("board.asc");
        import_text(&decode_text(&bytes), file, options).map_err(fail)
    }
}

/// Unrouted segments are on this PADS layer.
const UNROUTED: i64 = 65;
/// The most copper layers a board may claim.
const MAX_COPPER: i64 = 32;
/// The deepest `{ }` nesting of `*MISC*` that is read.
const MAX_DEPTH: usize = 64;

/// The section names of a board file.
const SECTIONS: [&str; 17] = [
    "PCB", "REUSE", "TEXT", "LINES", "CLUSTER", "VIA", "PARTDECAL", "PARTTYPE", "PART", "CONN", "NET", "ROUTE",
    "POUR", "JUMPER", "TESTPOINT", "MISC", "END",
];

type Line<'a> = (usize, &'a str);

struct Section<'a> {
    name: String,
    line: usize,
    lines: Vec<Line<'a>>,
}

/// A position in the records of one section.
struct Cursor<'a, 'b> {
    lines: &'b [Line<'a>],
    at: usize,
}

impl<'a> Cursor<'a, '_> {
    fn next(&mut self) -> Option<(usize, Vec<&'a str>, &'a str)> {
        let &(ln, text) = self.lines.get(self.at)?;
        self.at += 1;
        Some((ln, text.split_whitespace().collect(), text))
    }
}

fn number(tok: &str, line: usize) -> Result<f64, String> {
    crate::lib_pads::num(tok, line).map_err(|e| e.to_string())
}

fn is_number(tok: &str) -> bool {
    tok.parse::<f64>().is_ok_and(f64::is_finite)
}

fn split_sections(src: &str) -> Vec<Section<'_>> {
    let mut out: Vec<Section<'_>> = Vec::new();
    for (i, raw) in src.lines().enumerate().skip(1) {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("*REMARK*") {
            continue;
        }
        // Only known names start a section: a board text such as `*NOTE*` does not.
        let header = line.strip_prefix('*').and_then(|l| l.split_once('*')).map(|(n, _)| n);
        match header.filter(|n| SECTIONS.contains(n)) {
            Some(name) => {
                out.push(Section { name: name.to_owned(), line: i + 1, lines: Vec::new() });
            }
            _ => {
                if let Some(s) = out.last_mut() {
                    s.lines.push((i + 1, line));
                }
            }
        }
    }
    out
}

/// A `HEAD { ... }` block of `*MISC*`.
#[derive(Default)]
struct Node<'a> {
    head: Vec<&'a str>,
    line: usize,
    leaves: Vec<(usize, Vec<&'a str>)>,
    children: Vec<Node<'a>>,
}

impl<'a> Node<'a> {
    fn child(&self, key: &str) -> Option<&Node<'a>> {
        self.children.iter().find(|c| c.head.first() == Some(&key))
    }

    fn value(&self, key: &str) -> Option<(usize, &str)> {
        self.leaves.iter().find(|(_, t)| t.first() == Some(&key)).and_then(|(l, t)| Some((*l, *t.get(1)?)))
    }
}

/// The blocks of `*MISC*`. A line followed by `{` heads a block; `:` tokens are ignored.
fn tree<'a>(lines: &[Line<'a>]) -> Result<Node<'a>, String> {
    let mut stack = vec![Node::default()];
    let mut pending: Option<(usize, Vec<&'a str>)> = None;
    for &(ln, text) in lines {
        let tok: Vec<&str> = text.split_whitespace().filter(|t| *t != ":").collect();
        if text == "{" {
            // `walk` and the drop of the tree recurse once per level.
            if stack.len() > MAX_DEPTH {
                return Err(format!("line {ln}: blocks are nested more than {MAX_DEPTH} deep"));
            }
            let (line, head) = pending.take().unwrap_or((ln, Vec::new()));
            stack.push(Node { head, line, ..Node::default() });
            continue;
        }
        if let (Some(p), Some(top)) = (pending.take(), stack.last_mut()) {
            top.leaves.push(p);
        }
        if text == "}" {
            if stack.len() > 1
                && let Some(n) = stack.pop()
                && let Some(top) = stack.last_mut()
            {
                top.children.push(n);
            }
        } else {
            pending = Some((ln, tok));
        }
    }
    while stack.len() > 1 {
        if let Some(n) = stack.pop()
            && let Some(top) = stack.last_mut()
        {
            top.children.push(n);
        }
    }
    let mut root = stack.pop().unwrap_or_default();
    root.leaves.extend(pending);
    Ok(root)
}

fn walk<'n, 'a>(n: &'n Node<'a>, out: &mut Vec<&'n Node<'a>>) {
    for c in &n.children {
        out.push(c);
        walk(c, out);
    }
}

/// A via type of `*VIA*`.
struct ViaDef {
    drill: f64,
    size: f64,
    /// PADS layer numbers of a partial via.
    span: Option<(i64, i64)>,
    uneven: bool,
}

/// One corner line of a piece, relative to the item: a point, and for an arc its begin angle and
/// sweep in degrees and its centre and radius.
#[derive(Clone, Copy)]
struct Corner {
    p: (f64, f64),
    arc: Option<(f64, f64, (f64, f64), f64)>,
}

struct Piece {
    kind: String,
    /// The numbers and letters after the corner count.
    rest: Vec<String>,
    corners: Vec<Corner>,
    line: usize,
}

impl Piece {
    fn ints(&self) -> Vec<f64> {
        self.rest.iter().map_while(|t| t.parse::<f64>().ok()).collect()
    }
    fn width(&self, pour: bool) -> f64 {
        let v = self.ints();
        // Drawing pieces: WIDTH [STYLE] LEVEL. Pour pieces: [ARCS] WIDTH LEVEL.
        let i = if pour { v.len().saturating_sub(2) } else { 0 };
        v.get(i).copied().unwrap_or(0.0)
    }
    fn level(&self) -> i64 {
        let v = self.ints();
        // The pieces of a dimension are WIDTH LEVEL FLAGS.
        let dimension = matches!(self.kind.as_str(), "BASPNT" | "ARWLN1" | "ARWLN2" | "ARWHD1" | "ARWHD2" | "EXTLN1" | "EXTLN2");
        let level = if dimension { v.get(1) } else { v.last() };
        level.map_or(0, |v| *v as i64)
    }
    fn circle(&self) -> bool {
        self.kind.ends_with("CIR") || self.kind == "CIRCLE" || self.kind == "BRDCCO"
    }
    fn closed(&self) -> bool {
        !matches!(self.kind.as_str(), "OPEN" | "COPOPN" | "SEG")
    }
}

#[derive(Clone, Copy)]
enum Seg {
    Line((f64, f64), (f64, f64)),
    Arc((f64, f64), (f64, f64), (f64, f64)),
}

fn polar(c: (f64, f64), r: f64, deg: f64) -> (f64, f64) {
    let a = deg.to_radians();
    (c.0 + r * a.cos(), c.1 + r * a.sin())
}

/// The segments of a piece placed at `at`, in file units with Y up. An arc that ends within
/// `gap` of the next corner ends on it: the file rounds its centre.
fn segments(piece: &Piece, at: (f64, f64), gap: f64) -> Vec<Seg> {
    let mv = |p: (f64, f64)| (p.0 + at.0, p.1 + at.1);
    let near = |a: (f64, f64), b: (f64, f64), r: f64| (a.0 - b.0).hypot(a.1 - b.1) <= (r.abs() * 1e-3).max(gap);
    let mut out = Vec::new();
    let mut last: Option<(f64, f64)> = None;
    for (i, c) in piece.corners.iter().enumerate() {
        if let Some(l) = last
            && l != c.p
        {
            out.push(Seg::Line(mv(l), mv(c.p)));
        }
        last = Some(c.p);
        if let Some((start, sweep, centre, r)) = c.arc {
            let mid = polar(centre, r, start + sweep / 2.0);
            let mut end = polar(centre, r, start + sweep);
            // The next corner repeats the end of the arc: take its exact value.
            if let Some(n) = piece.corners.get(i + 1).or_else(|| piece.corners.first())
                && near(n.p, end, r)
            {
                end = n.p;
            }
            out.push(Seg::Arc(mv(c.p), mv(mid), mv(end)));
            last = Some(end);
        }
    }
    if piece.closed()
        && let (Some(first), Some(l)) = (piece.corners.first(), last)
        && first.p != l
    {
        out.push(Seg::Line(mv(l), mv(first.p)));
    }
    out
}

/// A piece and its corners. A pour piece (`TYPE CORNERS ARCS WIDTH LEVEL`) has one more line for
/// each arc, `X Y BEGIN SWEEP`: the centre of an arc from the corner before it, in tenths of a
/// degree.
fn read_piece(cur: &mut Cursor<'_, '_>, pour: bool) -> Result<Piece, String> {
    let (line, t, _) = cur.next().ok_or("a piece is cut off by the end of its section")?;
    let count = t.get(1).and_then(|c| c.parse::<usize>().ok()).ok_or_else(|| format!("line {line}: expected a piece (TYPE CORNERS ...)"))?;
    let arcs = if pour { t.get(2).and_then(|a| a.parse::<usize>().ok()).unwrap_or(0) } else { 0 };
    let mut corners: Vec<Corner> = Vec::new();
    for _ in 0..count.saturating_add(arcs) {
        // A dimension's base point may come without its corner lines.
        if t[0] == "BASPNT" && !cur.lines.get(cur.at).is_some_and(|(_, l)| l.split_whitespace().next().is_some_and(is_number)) {
            break;
        }
        let (ln, c, _) = cur.next().ok_or_else(|| format!("line {line}: the piece is cut off by the end of its section"))?;
        if c.len() < 2 {
            return Err(format!("line {ln}: a corner needs x and y"));
        }
        let p = (number(c[0], ln)?, number(c[1], ln)?);
        if let Some(from) = corners.last().map(|l| l.p)
            && pour
            && c.len() == 4
        {
            let r = (from.0 - p.0).hypot(from.1 - p.1);
            let arc = Some((number(c[2], ln)? / 10.0, number(c[3], ln)? / 10.0, p, r));
            corners.push(Corner { p: from, arc });
            continue;
        }
        let arc = if c.len() >= 8 && c[2..8].iter().all(|s| is_number(s)) {
            let v = c[2..8].iter().map(|s| number(s, ln)).collect::<Result<Vec<_>, _>>()?;
            let centre = ((v[2] + v[4]) / 2.0, (v[3] + v[5]) / 2.0);
            Some((v[0] / 10.0, v[1] / 10.0, centre, (v[4] - v[2]).abs() / 2.0))
        } else {
            None
        };
        corners.push(Corner { p, arc });
    }
    Ok(Piece { kind: t[0].to_ascii_uppercase(), rest: t[2..].iter().map(|s| (*s).to_owned()).collect(), corners, line })
}

struct Ctx<'a> {
    file: &'a str,
    board: Board,
    report: ImportReport,
    /// Nanometres in one file unit.
    scale: f64,
    fonts: bool,
    uuid: u64,
    /// PADS copper layer number to board layer; `None` for a dropped layer.
    copper: BTreeMap<i64, Option<LayerId>>,
    /// The board layer of a non-copper PADS level, from its `LAYER_TYPE` and name.
    typed: BTreeMap<i64, LayerId>,
    /// Names of the non-copper PADS levels.
    names: BTreeMap<i64, String>,
    map: LayerMap,
    vias: HashMap<String, ViaDef>,
    pins: HashMap<(String, String), String>,
}

impl Ctx<'_> {
    fn loc(&self, line: usize, path: &str) -> SourceLocation {
        SourceLocation::at(self.file, line).with_item_path(path.to_owned())
    }

    fn drop_object(&mut self, section: &str, line: usize, reason: impl Into<String>) {
        let loc = self.loc(line, section);
        self.report.drop_object(section.to_ascii_lowercase(), loc, reason);
    }

    fn approx_object(&mut self, section: &str, line: usize, reason: impl Into<String>) {
        let loc = self.loc(line, section);
        self.report.approx_object(section.to_ascii_lowercase(), loc, reason);
    }

    fn drop_rule(&mut self, item: &str, line: usize, reason: impl Into<String>) {
        let loc = self.loc(line, "MISC");
        self.report.drop_rule(item, loc, reason);
    }

    fn uuid(&mut self) -> String {
        self.uuid += 1;
        format!("00000000-0000-4000-8000-{:012x}", self.uuid)
    }

    fn len(&self, v: f64) -> Nm {
        (v * self.scale).round() as Nm
    }

    /// The rounding of an arc end that is closed, 20 um in file units.
    fn gap(&self) -> f64 {
        20_000.0 / self.scale
    }

    fn pt(&self, p: (f64, f64)) -> Point {
        Point::new(self.len(p.0), -self.len(p.1))
    }

    /// The copper layer of PADS layer `n`.
    fn cu(&self, n: i64) -> Option<LayerId> {
        self.copper.get(&n).copied().flatten()
    }

    /// The board layer of a PADS level of a drawing or text. Level 0 (all layers) is `all`.
    fn layer(&self, n: i64, all: LayerId) -> Option<LayerId> {
        // In the 250-layer mode the non-electrical layers are numbered from 101.
        let n = if n > 100 { n - 100 } else { n };
        if n == 0 {
            return Some(all);
        }
        if self.copper.contains_key(&n) {
            return self.cu(n);
        }
        if let Some(m) = self.names.get(&n).and_then(|name| self.map.get(name)) {
            return m;
        }
        if let Some(l) = self.typed.get(&n) {
            return Some(*l);
        }
        i32::try_from(n).ok().and_then(|n| kicad_layer("TEXT", n)).and_then(LayerId::from_name)
    }

    fn net(&mut self, name: &str) -> NetId {
        if name.is_empty() { NetId::NONE } else { self.board.intern_net(name) }
    }

    fn graphic(&mut self, geom: GraphicGeom, layer: LayerId, width: Nm, filled: bool, net: NetId) {
        let uuid = self.uuid();
        self.board.graphics.push(Graphic { geom, layer, width, filled, net, uuid });
        self.report.imported_objects += 1;
    }

    /// The outline of a piece as a polygon, arcs flattened to 10 degree steps.
    fn polygon(&mut self, piece: &Piece, at: (f64, f64), section: &str) -> Vec<Point> {
        let mut pts: Vec<(f64, f64)> = Vec::new();
        let mut curved = false;
        if piece.circle() {
            if let [a, b, ..] = piece.corners.as_slice() {
                let c = (at.0 + (a.p.0 + b.p.0) / 2.0, at.1 + (a.p.1 + b.p.1) / 2.0);
                let r = (a.p.0 - b.p.0).hypot(a.p.1 - b.p.1) / 2.0;
                pts = (0..72).map(|k| polar(c, r, f64::from(k) * 5.0)).collect();
                curved = true;
            }
        } else {
            for s in segments(piece, at, self.gap()) {
                match s {
                    Seg::Line(a, b) => pts.extend([a, b]),
                    Seg::Arc(a, m, b) => {
                        curved = true;
                        pts.extend(flatten_arc(a, m, b));
                    }
                }
            }
        }
        if curved {
            self.approx_object(section, piece.line, "curved outline flattened to line segments");
        }
        let mut out: Vec<Point> = pts.into_iter().map(|p| self.pt(p)).collect();
        out.dedup();
        if out.len() > 1 && out.first() == out.last() {
            out.pop();
        }
        out
    }
}

/// Points of the arc through `a`, `m` and `b`.
fn flatten_arc(a: (f64, f64), m: (f64, f64), b: (f64, f64)) -> Vec<(f64, f64)> {
    let d = 2.0 * (a.0 * (m.1 - b.1) + m.0 * (b.1 - a.1) + b.0 * (a.1 - m.1));
    if d.abs() < 1e-12 {
        return vec![a, m, b];
    }
    let sq = |p: (f64, f64)| p.0 * p.0 + p.1 * p.1;
    let c = (
        (sq(a) * (m.1 - b.1) + sq(m) * (b.1 - a.1) + sq(b) * (a.1 - m.1)) / d,
        (sq(a) * (b.0 - m.0) + sq(m) * (a.0 - b.0) + sq(b) * (m.0 - a.0)) / d,
    );
    let angle = |p: (f64, f64)| (p.1 - c.1).atan2(p.0 - c.0).to_degrees();
    let ccw = d > 0.0;
    let sweep = if ccw { (angle(b) - angle(a)).rem_euclid(360.0) } else { -(angle(a) - angle(b)).rem_euclid(360.0) };
    let r = (a.0 - c.0).hypot(a.1 - c.1);
    let steps = (sweep.abs() / 10.0).ceil().clamp(1.0, 36.0) as u32;
    let mut out = vec![a];
    out.extend((1..steps).map(|k| polar(c, r, angle(a) + sweep * f64::from(k) / f64::from(steps))));
    out.push(b);
    out
}

/// Nanometres per unit of the header, or of `UNITS` in `*PCB*`.
fn file_scale(header: &str, sections: &[Section<'_>]) -> Result<f64, String> {
    let tag = header.trim_start_matches('!').split('!').next().unwrap_or("");
    let named = tag.split('-').find_map(|w| match w {
        "BASIC" => Some(25_400.0 / 38_100.0),
        "MILS" | "MIL" => Some(25_400.0),
        "METRIC" | "MM" => Some(1_000_000.0),
        "INCHES" | "INCH" => Some(25_400_000.0),
        _ => None,
    });
    if let Some(s) = named {
        return Ok(s);
    }
    for s in sections.iter().filter(|s| s.name == "PCB") {
        for &(line, text) in &s.lines {
            let t: Vec<&str> = text.split_whitespace().collect();
            if t.first() == Some(&"UNITS") {
                return match t.get(1) {
                    Some(&"0") => Ok(25_400.0),
                    Some(&"1") => Ok(1_000_000.0),
                    Some(&"2") => Ok(25_400_000.0),
                    _ => Err(format!("line {line}: *PCB* UNITS must be 0 (mils), 1 (metric) or 2 (inches)")),
                };
            }
        }
    }
    Err("line 1: the header names no units and *PCB* has no UNITS".into())
}

/// The `LAYER_NAME` of a block with all its words.
fn full_name(block: &Node<'_>) -> String {
    let words = block.leaves.iter().find(|(_, t)| t.first() == Some(&"LAYER_NAME"));
    words.map_or_else(String::new, |(_, t)| t[1..].join(" "))
}

/// The board layer of a non-copper level by what it is for. PADS numbers these levels
/// differently from board to board, so the number alone does not tell.
fn level_of_type(kind: &str, name: &str) -> Option<LayerId> {
    let bottom = name.to_ascii_lowercase().split_whitespace().any(|w| matches!(w, "bottom" | "bot"));
    let side = |top: &'static str, bot: &'static str| Some(if bottom { bot } else { top });
    match kind {
        "SILK_SCREEN" => side("F.SilkS", "B.SilkS"),
        "SOLDER_MASK" => side("F.Mask", "B.Mask"),
        "PASTE_MASK" => side("F.Paste", "B.Paste"),
        "ASSEMBLY" => side("F.Fab", "B.Fab"),
        "DRILL" => Some("Dwgs.User"),
        _ => None,
    }
    .and_then(LayerId::from_name)
}

/// Layers, the layer map and the stack, from the `LAYER n` blocks of `*MISC*`.
fn layers(cx: &mut Ctx<'_>, misc: &Node<'_>, sections: &[Section<'_>], options: &ImportOptions) -> Result<(), String> {
    let mut nodes = Vec::new();
    walk(misc, &mut nodes);
    let mut blocks: BTreeMap<i64, &Node<'_>> = BTreeMap::new();
    for n in &nodes {
        if let [head, num] = n.head.as_slice()
            && *head == "LAYER"
            && let Ok(num) = num.parse::<i64>()
        {
            blocks.insert(num, n);
        }
    }
    let mut maximum = None;
    for s in sections.iter().filter(|s| s.name == "PCB") {
        for &(line, text) in &s.lines {
            let t: Vec<&str> = text.split_whitespace().collect();
            if t.first() == Some(&"MAXIMUMLAYER") {
                let n = t.get(1).and_then(|n| n.parse::<i64>().ok()).filter(|n| (1..=MAX_COPPER).contains(n));
                maximum = Some(n.ok_or_else(|| format!("line {line}: MAXIMUMLAYER must be 1 to {MAX_COPPER}"))?);
            }
        }
    }
    let electrical = |n: &Node<'_>| n.value("LAYER_TYPE").is_some_and(|(_, v)| matches!(v, "ROUTING" | "PLANE" | "SPLIT_PLANE" | "MIXED"));
    let count = maximum
        .or_else(|| blocks.iter().filter(|(k, n)| (1..=MAX_COPPER).contains(*k) && electrical(n)).map(|(k, _)| *k).max())
        .unwrap_or(2)
        .max(2);

    let mut foreign = Vec::new();
    let mut copper_names = BTreeMap::new();
    for n in 1..=count {
        let name = blocks.get(&n).map(|b| full_name(b)).filter(|v| !v.is_empty()).unwrap_or_else(|| format!("LAYER{n}"));
        let func = if n == 1 {
            LayerFunction::TopCopper
        } else if n == count {
            LayerFunction::BottomCopper
        } else {
            LayerFunction::InnerCopper((n - 1) as u8)
        };
        foreign.push(ForeignLayer::new(name.clone()).with_function(func));
        copper_names.insert(n, name);
    }
    cx.map = if options.auto_map_unlisted { auto_map(&foreign) } else { LayerMap::new() };
    cx.map.apply_overrides(&options.layer_map);
    for (n, name) in &copper_names {
        let id = cx.map.resolve(name).filter(|l| l.is_copper());
        if id.is_none() {
            cx.drop_object("LAYER", blocks.get(n).map_or(1, |b| b.line), format!("copper layer {n} ({name}) is not mapped to copper"));
        }
        cx.copper.insert(*n, id);
    }
    for (n, b) in &blocks {
        let name = full_name(b);
        if !cx.copper.contains_key(n) && !name.is_empty() {
            if let Some(l) = b.value("LAYER_TYPE").and_then(|(_, kind)| level_of_type(kind, &name)) {
                cx.typed.insert(*n, l);
            }
            cx.names.insert(*n, name);
        }
    }

    let used: BTreeSet<LayerId> = cx.copper.values().flatten().copied().collect();
    for name in [
        "F.Cu", "B.Cu", "F.Mask", "B.Mask", "F.Paste", "B.Paste", "F.SilkS", "B.SilkS", "F.Fab", "B.Fab",
        "Dwgs.User", "Cmts.User", "Edge.Cuts",
    ] {
        if let Some(id) = LayerId::from_name(name)
            && !id.is_copper()
        {
            cx.board.layers.push(LayerDef { id, kind: "user".into(), user_name: None, function: None });
        }
    }
    let mut stack = Vec::new();
    let mut guessed = false;
    for (n, name) in &copper_names {
        let Some(id) = cx.cu(*n) else { continue };
        let block = blocks.get(n);
        let plane = block.and_then(|b| b.value("LAYER_TYPE")).is_some_and(|(_, v)| v.ends_with("PLANE"))
            || block.and_then(|b| b.value("PLANE")).is_some_and(|(_, v)| v != "NONE");
        cx.board.layers.push(LayerDef {
            id,
            kind: if plane { "power" } else { "signal" }.into(),
            user_name: Some(name.clone()).filter(|u| *u != id.name() && !u.starts_with("LAYER")),
            function: None,
        });
        let thickness = |key: &str| -> Result<Option<Nm>, String> {
            match block.and_then(|b| b.value(key)) {
                Some((line, v)) => Ok(Some(cx.len(number(v, line)?)).filter(|t| *t > 0)),
                None => Ok(None),
            }
        };
        let cu = thickness("COPPER_THICKNESS")?;
        guessed |= cu.is_none();
        stack.push(StackLayer::new(&id.name(), StackKind::Copper, cu.unwrap_or(35_000)));
        if *n < count {
            // LAYER_THICKNESS is the dielectric below the layer.
            let d = thickness("LAYER_THICKNESS")?;
            guessed |= d.is_none();
            let mut layer = StackLayer::new(
                &format!("dielectric {n}"),
                StackKind::Dielectric,
                d.unwrap_or(1_600_000 / (count - 1)),
            );
            layer.sub_type = "core".into();
            if let Some((line, v)) = block.and_then(|b| b.value("DIELECTRIC")) {
                layer.slab.epsilon_r = Some(number(v, line)?).filter(|e| *e >= 1.0);
            }
            stack.push(layer);
        }
    }
    for id in [LayerId::F_CU, LayerId::B_CU] {
        if !used.contains(&id) {
            cx.board.layers.push(LayerDef { id, kind: "signal".into(), user_name: None, function: None });
        }
    }
    if guessed {
        cx.approx_object("LAYER", 1, "layer thicknesses the file does not give are assumed (35 um copper, 1.6 mm of dielectric)");
    }
    let mut s = LayerStack::default();
    s.layers = stack;
    cx.board.stack = s;
    Ok(())
}

/// A net class that sets nothing.
fn empty_class(name: &str) -> NetClass {
    NetClass {
        name: name.to_owned(),
        clearance: None,
        track_width: None,
        via_diameter: None,
        via_drill: None,
        diff_pair_gap: None,
        microvia_diameter: None,
        microvia_drill: None,
        diff_pair_width: None,
        diff_pair_via_gap: None,
        priority: None,
        patterns: Vec::new(),
    }
}

/// Net classes and rule sets of `*MISC*`.
fn rules(cx: &mut Ctx<'_>, misc: &Node<'_>) -> Result<(), String> {
    let mut nodes = Vec::new();
    walk(misc, &mut nodes);
    let mut classes: HashMap<String, usize> = HashMap::new();
    for n in &nodes {
        match n.head.as_slice() {
            ["NET_CLASS", name, ..] if n.leaves.iter().any(|(_, t)| t.first() == Some(&"NET")) => {
                let rules = Arc::make_mut(&mut cx.board.rules);
                let idx = rules.netclasses().len();
                rules.netclasses_mut().push(empty_class(name));
                for (_, t) in &n.leaves {
                    if let ["NET", net, ..] = t.as_slice() {
                        rules.net_to_class_mut().entry((*net).to_owned()).or_default().push(idx);
                    }
                }
                classes.insert((*name).to_owned(), idx);
                cx.report.imported_rules += 1;
            }
            ["DIF_PAIR" | "DIFF_PAIR", ..] => cx.drop_rule("differential pair", n.line, "differential pair rules are not translated"),
            _ => {}
        }
    }

    let mut defaults: Vec<Rule> = Vec::new();
    let mut by_class: Vec<Rule> = Vec::new();
    let mut by_net: Vec<Rule> = Vec::new();
    // The smallest values of any translated rule set: the board minimums may not be above them.
    let (mut low_clearance, mut low_width) = (None::<Nm>, None::<Nm>);
    for set in nodes.iter().filter(|n| n.head.first() == Some(&"RULE_SET")) {
        // `FOR` heads a block, or names its target on its own line.
        let target: Vec<&str> = match set.child("FOR") {
            Some(f) => f.leaves.iter().flat_map(|(_, t)| t.iter().copied()).collect(),
            None => set
                .leaves
                .iter()
                .filter(|(_, t)| t.first() == Some(&"FOR"))
                .flat_map(|(_, t)| t.iter().skip(1).copied())
                .collect(),
        };
        let (label, scope) = match target.as_slice() {
            [] | ["DEFAULT"] => ("default".to_owned(), None),
            ["NET_CLASS", name] if classes.contains_key(*name) => ((*name).to_owned(), Some(("NetClass", *name))),
            ["NET", name] => ((*name).to_owned(), Some(("NetName", *name))),
            other => {
                cx.drop_rule("rule set", set.line, format!("rule set for \"{}\" has no equivalent scope", other.join(" ")));
                continue;
            }
        };
        for other in set.children.iter().filter(|c| !matches!(c.head.first(), Some(&"FOR" | &"CLEARANCE_RULE"))) {
            let name = other.head.join(" ");
            cx.drop_rule(&format!("{name} ({label})"), other.line, "rule type is not translated");
        }
        let Some(block) = set.child("CLEARANCE_RULE") else { continue };
        let mut values: BTreeMap<&str, (usize, Nm)> = BTreeMap::new();
        for (line, t) in &block.leaves {
            if let [key, v, ..] = t.as_slice() {
                values.insert(key, (*line, cx.len(number(v, *line)?)));
            }
        }
        let get = |k: &str| values.get(k).map(|v| v.1).filter(|v| *v > 0);
        let condition = match scope {
            None => None,
            Some((_, v)) if v.contains(['\'', '*', '?']) => {
                cx.drop_rule(&format!("rule set ({label})"), set.line, "name cannot be written in a rule condition");
                continue;
            }
            Some((prop, v)) => Some(Expr::parse(&format!("A.{prop} == '{v}'")).map_err(|e| format!("line {}: {e}", set.line))?),
        };
        let rule = |kind: RuleKind, name: &str, v: MinOptMax| Rule {
            name: format!("{name} {label}"),
            kind,
            condition: condition.clone(),
            values: LayerValues(vec![(LayerSel::Any, v)]),
            choices: Vec::new(),
            message: None,
            severity: Severity::Error,
            enabled: true,
            priority: 0,
        };
        let clearance = get("TRACK_TO_TRACK");
        let (min, opt, max) = (get("MIN_TRACK_WIDTH"), get("REC_TRACK_WIDTH"), get("MAX_TRACK_WIDTH"));
        let out = match scope {
            None => &mut defaults,
            Some(("NetClass", _)) => &mut by_class,
            Some(_) => &mut by_net,
        };
        low_clearance = low_clearance.into_iter().chain(clearance).min();
        low_width = low_width.into_iter().chain(min).min();
        if min.is_some() || opt.is_some() || max.is_some() {
            out.push(rule(RuleKind::TrackWidth, "width", MinOptMax { min, opt, max }));
            cx.report.imported_rules += 1;
        }
        if let Some(c) = clearance {
            out.push(rule(RuleKind::Clearance, "clearance", MinOptMax { min: Some(c), opt: None, max: None }));
            cx.report.imported_rules += 1;
        }
        let rules = Arc::make_mut(&mut cx.board.rules);
        match scope {
            None => {
                if let Some(c) = clearance {
                    rules.clearance = c;
                }
                if let Some(w) = opt.or(min) {
                    rules.track_width = w;
                }
                if let Some(c) = get("TRACK_TO_BOARD") {
                    rules.min_copper_edge_clearance = c;
                    cx.report.imported_rules += 1;
                }
                if let Some(c) = get("DRILL_TO_DRILL") {
                    rules.min_hole_to_hole = c;
                    cx.report.imported_rules += 1;
                }
            }
            Some(("NetClass", name)) => {
                if let Some(class) = classes.get(name).and_then(|i| rules.netclasses_mut().get_mut(*i)) {
                    class.clearance = clearance;
                    class.track_width = opt.or(min);
                }
            }
            Some(_) => {}
        }
        // One clearance stands for every pair of object types.
        for (key, (line, v)) in &values {
            let handled = matches!(*key, "TRACK_TO_TRACK" | "MIN_TRACK_WIDTH" | "REC_TRACK_WIDTH" | "MAX_TRACK_WIDTH")
                || (scope.is_none() && matches!(*key, "TRACK_TO_BOARD" | "DRILL_TO_DRILL"));
            if handled || clearance == Some(*v) || *v <= 0 {
                continue;
            }
            let loc = cx.loc(*line, "MISC");
            let item = format!("{key} ({label})");
            if key.contains("_TO_") {
                cx.report.approx_rule(item, loc, "differs from TRACK_TO_TRACK, which is used for every object pair");
            } else {
                cx.report.drop_rule(item, loc, "value has no equivalent rule");
            }
        }
    }
    let has_default = |kind: RuleKind| defaults.iter().any(|r| r.kind == kind && r.values.0.iter().any(|(_, v)| v.min.is_some()));
    let (clearance_floor, width_floor) = (has_default(RuleKind::Clearance), has_default(RuleKind::TrackWidth));
    let rules = Arc::make_mut(&mut cx.board.rules);
    if let Some(c) = low_clearance.filter(|_| clearance_floor) {
        rules.min_clearance = c;
    }
    if let Some(w) = low_width.filter(|_| width_floor) {
        rules.min_track_width = w;
    }
    // A class that sets no value of its own takes it from the Default class; without one a net
    // of the class would get zero.
    if !classes.is_empty() && !classes.contains_key("Default") {
        let default = NetClass {
            clearance: Some(rules.clearance),
            track_width: Some(rules.track_width),
            ..empty_class("Default")
        };
        rules.netclasses_mut().push(default);
    }
    // Later rules win: the defaults, then net classes, then nets, as PADS ranks them.
    defaults.append(&mut by_class);
    defaults.append(&mut by_net);
    if !defaults.is_empty() {
        for (i, r) in defaults.iter_mut().enumerate() {
            r.priority = i;
        }
        cx.board.custom_rules = ticad_rules::file::write_rules(&RuleSet(defaults, Default::default()));
    }
    Ok(())
}

/// One report entry for the blocks of `*MISC*` that are not read.
fn other_blocks(cx: &mut Ctx<'_>, misc: &Node<'_>) {
    let known = |n: &&Node<'_>| {
        matches!(n.head.first(), Some(&("LAYER" | "NET_CLASS" | "RULE_SET" | "DIF_PAIR" | "DIFF_PAIR")))
            || n.children.iter().any(|c| matches!(c.head.first(), Some(&("LAYER" | "NET_CLASS" | "RULE_SET"))))
    };
    if let Some(first) = misc.children.iter().find(|n| !known(n)) {
        cx.approx_object("MISC", first.line, "settings and dictionaries other than layers, net classes and rule sets are not read");
    }
}

fn via_defs(cx: &mut Ctx<'_>, s: &Section<'_>) -> Result<(), String> {
    let mut cur = Cursor { lines: &s.lines, at: 0 };
    while let Some((line, t, _)) = cur.next() {
        let count = t.get(2).and_then(|n| n.parse::<usize>().ok());
        let (Some(count), Some(drill)) = (count, t.get(1)) else {
            cx.drop_object("VIA", line, "not a via header (NAME DRILL LINES)");
            continue;
        };
        let span = match (t.get(3).and_then(|v| v.parse().ok()), t.get(4).and_then(|v| v.parse().ok())) {
            (Some(a), Some(b)) if a > 0 && b > 0 => Some((a, b)),
            _ => None,
        };
        let mut sizes = Vec::new();
        for _ in 0..count {
            let (ln, l, _) = cur.next().ok_or_else(|| format!("line {line}: the via is cut off by the end of *VIA*"))?;
            if l.len() < 3 {
                return Err(format!("line {ln}: a via layer needs level, size and shape"));
            }
            if matches!(l[0], "-2" | "-1" | "0") {
                sizes.push(number(l[1], ln)?);
            }
        }
        let size = sizes.iter().copied().fold(0.0, f64::max);
        let uneven = sizes.iter().any(|s| *s != size);
        cx.vias.insert(t[0].to_owned(), ViaDef { drill: number(drill, line)?, size, span, uneven });
    }
    Ok(())
}

/// What makes two tracks the same copper, whichever way each is drawn.
type TrackKey = (String, String, Nm, [(Nm, Nm); 3]);

fn track_key(geom: &TrackGeom, width: Nm, layer: LayerId, net: &str) -> TrackKey {
    let (a, mid, b) = match *geom {
        TrackGeom::Segment { a, b } => (a, a, b),
        TrackGeom::Arc { start, mid, end } => (start, mid, end),
    };
    let mid = if matches!(geom, TrackGeom::Segment { .. }) { (Nm::MIN, Nm::MIN) } else { (mid.x, mid.y) };
    let (a, b) = ((a.x, a.y), (b.x, b.y));
    (net.to_owned(), layer.name().to_string(), width, [a.min(b), a.max(b), mid])
}

/// Pin to net, tracks, arcs and vias of the `*SIGNAL*` records of `*NET*` and `*ROUTE*`.
fn signals(cx: &mut Ctx<'_>, s: &Section<'_>) -> Result<(), String> {
    struct Corner<'a> {
        line: usize,
        p: (f64, f64),
        layer: i64,
        width: f64,
        via: Option<&'a str>,
        /// `Some(true)` for the centre of a counter-clockwise arc.
        centre: Option<bool>,
    }
    fn flush(cx: &mut Ctx<'_>, net: &str, run: &mut Vec<Corner<'_>>, seen: &mut BTreeSet<(Point, String)>, drawn: &mut BTreeSet<TrackKey>) {
        let corners = std::mem::take(run);
        for c in &corners {
            let Some(name) = c.via else { continue };
            let pos = cx.pt(c.p);
            if !seen.insert((pos, net.to_owned())) {
                continue;
            }
            let Some(def) = cx.vias.get(name) else {
                cx.drop_object("ROUTE", c.line, format!("via type \"{name}\" is not defined in *VIA*"));
                continue;
            };
            let (size, drill, span, uneven) = (cx.len(def.size), cx.len(def.drill), def.span, def.uneven);
            let layers = match span {
                Some((a, b)) => (cx.cu(a), cx.cu(b)),
                None => (Some(LayerId::F_CU), Some(LayerId::B_CU)),
            };
            let (Some(top), Some(bottom)) = layers else {
                cx.drop_object("ROUTE", c.line, format!("via \"{name}\" spans a layer that is not copper"));
                continue;
            };
            if size <= 0 || drill <= 0 {
                cx.drop_object("ROUTE", c.line, format!("via type \"{name}\" has no size or drill"));
                continue;
            }
            if uneven {
                cx.approx_object("ROUTE", c.line, format!("via \"{name}\": the largest pad size is used on all layers"));
            }
            let id = cx.net(net);
            let uuid = cx.uuid();
            cx.board.vias.push(Via {
                pos,
                size,
                drill,
                layers: (top, bottom),
                net: id,
                locked: false,
                unused: UnusedLayers::default(),
                padstack: Default::default(),
                uuid,
                drill_info: Default::default(),
            });
            cx.report.imported_objects += 1;
        }
        let mut i = 0;
        while i + 1 < corners.len() {
            let a = &corners[i];
            let (end, arc) = match (corners[i + 1].centre, corners.get(i + 2)) {
                (Some(ccw), Some(b)) => (i + 2, Some((corners[i + 1].p, ccw, b.p))),
                _ => (i + 1, None),
            };
            i = end;
            let b = corners[end].p;
            if a.layer == UNROUTED || a.layer == 0 {
                continue;
            }
            // Corners less than 1 um apart are one point written twice with different rounding.
            let (from, to) = (cx.pt(a.p), cx.pt(b));
            if arc.is_none() && (from.x - to.x).abs() < 1_000 && (from.y - to.y).abs() < 1_000 {
                continue;
            }
            let Some(layer) = cx.cu(a.layer) else {
                cx.drop_object("ROUTE", a.line, format!("track on layer {}, which is not copper", a.layer));
                continue;
            };
            let geom = match arc {
                None => TrackGeom::Segment { a: cx.pt(a.p), b: cx.pt(b) },
                Some((c, ccw, _)) => {
                    let angle = |p: (f64, f64)| (p.1 - c.1).atan2(p.0 - c.0).to_degrees();
                    let sweep = if ccw {
                        (angle(b) - angle(a.p)).rem_euclid(360.0)
                    } else {
                        -(angle(a.p) - angle(b)).rem_euclid(360.0)
                    };
                    let mid = polar(c, (a.p.0 - c.0).hypot(a.p.1 - c.1), angle(a.p) + sweep / 2.0);
                    TrackGeom::Arc { start: cx.pt(a.p), mid: cx.pt(mid), end: cx.pt(b) }
                }
            };
            let width = cx.len(a.width);
            // Pin pairs of a net that share copper each list it: keep one track.
            if !drawn.insert(track_key(&geom, width, layer, net)) {
                continue;
            }
            let id = cx.net(net);
            let uuid = cx.uuid();
            cx.board.tracks.push(Track { geom, width, layer, net: id, locked: false, uuid });
            cx.report.imported_objects += 1;
        }
    }

    let mut net = String::new();
    let mut run: Vec<Corner<'_>> = Vec::new();
    let mut seen = BTreeSet::new();
    let mut drawn = BTreeSet::new();
    let mut cur = Cursor { lines: &s.lines, at: 0 };
    while let Some((line, t, _)) = cur.next() {
        if t[0] == "*SIGNAL*" {
            flush(cx, &net, &mut run, &mut seen, &mut drawn);
            net = t.get(1).map_or_else(String::new, |n| (*n).to_owned());
        } else if t.len() >= 4 && t[..4].iter().all(|v| is_number(v)) {
            let flag = |w: &str| t.iter().skip(5).any(|v| *v == w);
            let via = t.get(5).copied().filter(|v| !matches!(*v, "CW" | "CCW" | "TEARDROP" | "REUSE" | "THERMAL"));
            if flag("TEARDROP") {
                cx.drop_object("ROUTE", line, "teardrop");
            }
            run.push(Corner {
                line,
                p: (number(t[0], line)?, number(t[1], line)?),
                layer: t[2].parse().map_err(|_| format!("line {line}: \"{}\" is not a layer", t[2]))?,
                width: number(t[3], line)?,
                via,
                centre: if flag("CCW") { Some(true) } else if flag("CW") { Some(false) } else { None },
            });
        } else if t.iter().take(2).any(|v| v.contains('.')) && !net.is_empty() {
            flush(cx, &net, &mut run, &mut seen, &mut drawn);
            for pin in &t {
                if let Some((part, number)) = pin.rsplit_once('.')
                    && !part.is_empty()
                    && !part.starts_with('@')
                {
                    cx.pins.insert((part.to_owned(), number.to_owned()), net.clone());
                }
            }
        } else {
            cx.drop_object(&s.name, line, "record is not understood");
        }
    }
    flush(cx, &net, &mut run, &mut seen, &mut drawn);
    Ok(())
}

/// The decals, read by the decal library parser with the line numbers of the board file.
fn decals(sections: &[Section<'_>], basic: bool, version: u32) -> Result<HashMap<String, PadsDecal>, String> {
    let mut out = HashMap::new();
    for s in sections.iter().filter(|s| s.name == "PARTDECAL" && !s.lines.is_empty()) {
        let mut src = format!("*PADS-LIBRARY-PCB-DECALS-V{version}*{}", if basic { " BASIC" } else { "" });
        let mut at = 1;
        for &(line, text) in &s.lines {
            while at < line {
                src.push('\n');
                at += 1;
            }
            src.push_str(text);
        }
        for mut d in parse_decals(&src).map_err(|e| format!("*PARTDECAL*: {e}"))? {
            // In the 250-layer mode the non-electrical layers are numbered from 101.
            let levels = d.pieces.iter_mut().map(|p| &mut p.layer);
            let places = d.texts.iter_mut().map(|t| &mut t.place).chain(d.labels.iter_mut().map(|l| &mut l.place));
            for level in levels.chain(places.map(|p| &mut p.layer)) {
                if *level > 100 && *level <= 200 {
                    *level -= 100;
                }
            }
            out.insert(d.name.clone(), d);
        }
    }
    Ok(out)
}

/// Part type name to its decals, from the header line of each `*PARTTYPE*` entry.
fn part_types<'a>(sections: &[Section<'a>], decals: &HashMap<String, PadsDecal>) -> HashMap<&'a str, Vec<&'a str>> {
    let mut out = HashMap::new();
    for s in sections.iter().filter(|s| s.name == "PARTTYPE") {
        let mut depth = 0usize;
        for &(_, text) in &s.lines {
            match text {
                "{" => depth += 1,
                "}" => depth = depth.saturating_sub(1),
                _ if depth == 0 => {
                    let t: Vec<&str> = text.split_whitespace().collect();
                    // `NAME DECALS [UNITS] TYPE GATES SIGPINS UNUSED FLAGS ECO`: the units
                    // are absent from version 9.4.
                    if t.len() >= 7 {
                        let list: Vec<&str> = t[1].split(':').collect();
                        if list.iter().any(|d| decals.contains_key(*d)) {
                            out.insert(t[0], list);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// The footprint of a decal at the origin, with the losses of the decal added to the report.
fn decal_footprint(cx: &mut Ctx<'_>, d: &PadsDecal) -> Result<Footprint, String> {
    let (text, log) = decal_to_kicad_mod(d, cx.file);
    for e in log.entries() {
        cx.report.losses.push(e.clone());
    }
    read_footprint_file(&text).map(|(f, _)| f).map_err(|e| format!("line {}: decal {}: {e}", d.line, d.name))
}

fn parts(cx: &mut Ctx<'_>, sections: &[Section<'_>], decals: &HashMap<String, PadsDecal>) -> Result<(), String> {
    let types = part_types(sections, decals);
    let mut cache: HashMap<&str, Footprint> = HashMap::new();
    let pairs = cx.board.layer_pairs.clone();
    let mut labels = None;
    for s in sections.iter().filter(|s| s.name == "PART") {
        for &(line, text) in &s.lines {
            let t: Vec<&str> = text.split_whitespace().collect();
            // Everything else in the section is a label or an attribute of the part before.
            if t.len() < 7 || !t[2..5].iter().all(|v| is_number(v)) || !matches!(t[5], "U" | "G") {
                // A label line has a number where a part has its mirror flag.
                if t.len() >= 7 && t[2..5].iter().all(|v| is_number(v)) && matches!(t[6], "N" | "M") {
                    cx.drop_object("PART", line, format!("part {}: glue flag \"{}\" is not understood", t[0], t[5]));
                } else {
                    labels.get_or_insert(line);
                }
                continue;
            }
            let reference = t[0];
            let (kind, named) = t[1].split_once('@').map_or((t[1], None), |(a, b)| (a, Some(b)));
            let alternate = t.get(7).and_then(|a| a.parse::<usize>().ok()).unwrap_or(0);
            let decal = named
                .or_else(|| types.get(kind).and_then(|l| l.get(alternate).or_else(|| l.first())).copied())
                .unwrap_or(kind);
            let Some((key, d)) = decals.get_key_value(decal) else {
                cx.drop_object("PART", line, format!("part {reference}: decal \"{decal}\" is not in *PARTDECAL*"));
                continue;
            };
            if !cache.contains_key(key.as_str()) {
                let fp = decal_footprint(cx, d)?;
                cache.insert(&d.name, fp);
            }
            let Some(mut f) = cache.get(d.name.as_str()).cloned() else { continue };
            f.lib_id = format!("pads:{}", d.name);
            for g in &mut f.graphics {
                if let GraphicGeom::Text { item, .. } = &mut g.geom {
                    if item.text == "REF**" {
                        item.text = reference.to_owned();
                    } else if item.layer == LayerId::F_FAB && item.text == d.name {
                        item.text = kind.to_owned();
                    }
                }
            }
            for field in &mut f.fields {
                match field.name.as_str() {
                    "Reference" => field.text = reference.to_owned(),
                    "Value" => field.text = kind.to_owned(),
                    _ => {}
                }
            }
            f.reference = reference.to_owned();
            f.value = kind.to_owned();
            // Through-hole pads reach every copper layer of this board.
            let all: Vec<LayerId> = cx.copper.values().flatten().copied().collect();
            for p in &mut f.pads {
                if matches!(p.kind, PadKind::ThruHole | PadKind::NpThruHole) {
                    for l in &all {
                        p.layers.insert(*l);
                    }
                }
                if let Some(net) = cx.pins.remove(&(reference.to_owned(), p.number.clone())) {
                    p.net = cx.net(&net);
                    // Pads that share a number share the net.
                    cx.pins.insert((reference.to_owned(), p.number.clone()), net);
                }
            }
            if t[6] == "M" {
                flip_footprint_in_place(&mut f, FlipAxis::LeftRight, &pairs);
            }
            let pos = cx.pt((number(t[2], line)?, number(t[3], line)?));
            // A part on the bottom turns the other way: its `ORI` is as seen from the bottom.
            let turn = number(t[4], line)?;
            let angle = f.angle + if t[6] == "M" { -turn } else { turn };
            place_footprint_in_place(&mut f, pos, angle);
            f.locked = t[5] == "G";
            f.uuid = cx.uuid();
            for p in &mut f.pads {
                p.uuid = cx.uuid();
                p.padstack.uuid = cx.uuid();
            }
            for g in &mut f.graphics {
                g.uuid = cx.uuid();
                if let GraphicGeom::Text { item, .. } = &mut g.geom {
                    item.uuid = g.uuid.clone();
                }
            }
            cx.board.footprints.push(f);
            cx.report.imported_objects += 1;
        }
    }
    if let Some(line) = labels {
        cx.approx_object("PART", line, "part labels and attributes are not read; the decal places the reference and value");
    }
    // Pins whose part or pad is not on the board.
    let placed: BTreeSet<(String, String)> = cx
        .board
        .footprints
        .iter()
        .flat_map(|f| f.pads.iter().map(|p| (f.reference.clone(), p.number.clone())))
        .collect();
    let mut missing: Vec<String> =
        cx.pins.keys().filter(|k| !placed.contains(*k)).map(|(part, pin)| format!("{part}.{pin}")).collect();
    missing.sort();
    for pin in missing {
        cx.drop_object("NET", 1, format!("pin {pin} of the netlist has no pad"));
    }
    Ok(())
}

/// A text record: the place line, the font line from version 9, and the text.
fn board_text(cx: &mut Ctx<'_>, cur: &mut Cursor<'_, '_>, line: usize, t: &[&str], at: (f64, f64), section: &str) -> Result<(), String> {
    if cx.fonts {
        cur.next();
    }
    let (_, _, content) = cur.next().ok_or_else(|| format!("line {line}: the text is cut off"))?;
    if t.len() < 9 {
        return Err(format!("line {line}: a text needs x y orientation level height width mirror hjust vjust"));
    }
    let p = (number(t[0], line)? + at.0, number(t[1], line)? + at.1);
    let level = number(t[3], line)? as i64;
    let Some(layer) = cx.layer(level, LayerId::DWGS_USER) else {
        cx.drop_object(section, line, format!("text on layer {level}, which has no board layer"));
        return Ok(());
    };
    let mut item = TextItem {
        uuid: cx.uuid(),
        text: content.to_owned(),
        at: cx.pt(p),
        angle: number(t[2], line)?,
        layer,
        ..TextItem::default()
    };
    let height = cx.len(number(t[4], line)?);
    if height > 0 {
        item.size = (height, height);
    }
    item.thickness = cx.len(number(t[5], line)?);
    item.style.mirrored = t[6] == "M";
    item.h = match t[7] {
        "LEFT" => HAlign::Left,
        "RIGHT" => HAlign::Right,
        _ => HAlign::Center,
    };
    item.v = match t[8] {
        "UP" => VAlign::Top,
        "DOWN" => VAlign::Bottom,
        _ => VAlign::Center,
    };
    cx.board.texts.push(item);
    cx.report.imported_objects += 1;
    Ok(())
}

fn texts(cx: &mut Ctx<'_>, s: &Section<'_>) -> Result<(), String> {
    let mut cur = Cursor { lines: &s.lines, at: 0 };
    while let Some((line, t, _)) = cur.next() {
        if t.len() >= 9 && t[..6].iter().all(|v| is_number(v)) {
            board_text(cx, &mut cur, line, &t, (0.0, 0.0), "TEXT")?;
        } else {
            cx.drop_object("TEXT", line, "record is not understood");
        }
    }
    Ok(())
}

fn zone(cx: &mut Ctx<'_>, net: NetId, layers: LayerSet, name: &str, outline: Vec<Vec<Point>>) -> Zone {
    Zone {
        net,
        layers,
        name: name.to_owned(),
        priority: 0,
        outline,
        fills: Default::default(),
        clearance: cx.board.rules.clearance,
        min_thickness: 100_000,
        thermal_gap: 250_000,
        thermal_bridge_width: 250_000,
        keepout: None,
        pad_connection: ZoneConnection::Thermal,
        island_removal: 0,
        min_island_area: 0.0,
        filled: true,
        teardrop: false,
        smoothing: None,
        uuid: cx.uuid(),
    }
}

/// Whether the next line is the place line of a text.
fn text_follows(cur: &Cursor<'_, '_>) -> bool {
    cur.lines.get(cur.at).is_some_and(|(_, l)| {
        let t: Vec<&str> = l.split_whitespace().collect();
        t.len() >= 9 && t[..6].iter().all(|v| is_number(v))
    })
}

/// `*LINES*`: the board outline, 2D lines, copper shapes and keep-outs.
fn drawings(cx: &mut Ctx<'_>, s: &Section<'_>) -> Result<(), String> {
    let mut cur = Cursor { lines: &s.lines, at: 0 };
    while let Some((line, t, _)) = cur.next() {
        if t[0].starts_with('.') {
            continue;
        }
        if t.len() < 5 || !t[2..5].iter().all(|v| is_number(v)) {
            cx.drop_object("LINES", line, "record is not understood");
            continue;
        }
        let kind = t[1];
        let at = (number(t[2], line)?, number(t[3], line)?);
        let count: usize = t[4].parse().map_err(|_| format!("line {line}: \"{}\" is not a piece count", t[4]))?;
        // `NAME TYPE X Y PIECES [TEXTS] [SIGNAL]`.
        let counted = t.get(5).is_some_and(|v| v.parse::<usize>().is_ok());
        let mut signal = t.get(if counted { 6 } else { 5 }).copied().unwrap_or("");
        let mut pieces = Vec::new();
        for _ in 0..count {
            pieces.push(read_piece(&mut cur, false)?);
        }
        // A copper item may have only a signal name that is a number, where the text count is.
        if kind == "COPPER" && signal.is_empty() && counted && cx.board.nets.iter().any(|n| n == t[5]) && !text_follows(&cur) {
            signal = t[5];
        }
        for piece in pieces {
            let level = piece.level();
            let width = cx.len(piece.width(false));
            match kind {
                "BOARD" => outline(cx, &piece, at, LayerId::EDGE_CUTS, width.max(50_000), NetId::NONE),
                "LINES" | "COPPER" => {
                    let all = if kind == "COPPER" { LayerId::F_CU } else { LayerId::DWGS_USER };
                    let Some(layer) = cx.layer(level, all) else {
                        cx.drop_object("LINES", piece.line, format!("layer {level} has no board layer"));
                        continue;
                    };
                    let net = if layer.is_copper() { cx.net(signal) } else { NetId::NONE };
                    if matches!(piece.kind.as_str(), "COPCLS" | "COPCIR") {
                        let poly = cx.polygon(&piece, at, "LINES");
                        cx.graphic(GraphicGeom::Poly(poly), layer, width, true, net);
                    } else {
                        outline(cx, &piece, at, layer, width, net);
                    }
                }
                "KEEPOUT" => {
                    let flags = piece.rest.iter().rev().find(|w| w.chars().all(|c| c.is_ascii_alphabetic())).cloned();
                    let flags = flags.unwrap_or_default();
                    let keepout = Keepout {
                        tracks: flags.contains('R'),
                        vias: flags.contains('V'),
                        copperpour: flags.contains('C'),
                        footprints: flags.contains('P'),
                        ..Keepout::default()
                    };
                    if flags.contains(['H', 'T', 'A']) {
                        cx.approx_object("LINES", piece.line, "height, test point and accordion restrictions are not kept");
                    }
                    let mut set = LayerSet::EMPTY;
                    let layer_no = piece.level();
                    if layer_no == 0 {
                        for l in cx.copper.values().flatten() {
                            set.insert(*l);
                        }
                    } else if let Some(l) = cx.layer(layer_no, LayerId::F_CU) {
                        set.insert(l);
                    }
                    if set == LayerSet::EMPTY || keepout == Keepout::default() {
                        cx.drop_object("LINES", piece.line, "keep-out restricts nothing the board can hold");
                        continue;
                    }
                    let ring = cx.polygon(&piece, at, "LINES");
                    let mut z = zone(cx, NetId::NONE, set, t[0], vec![ring]);
                    z.keepout = Some(keepout);
                    z.filled = false;
                    cx.board.zones.push(z);
                    cx.report.imported_objects += 1;
                }
                other => cx.drop_object("LINES", piece.line, format!("drawing item type {other} is not imported")),
            }
        }
        // The texts that follow are the item's, whatever its count says: a dimension's text is
        // not counted.
        while text_follows(&cur)
            && let Some((ln, t, _)) = cur.next()
        {
            board_text(cx, &mut cur, ln, &t, at, "LINES")?;
        }
    }
    Ok(())
}

/// A piece as line, arc and circle graphics.
fn outline(cx: &mut Ctx<'_>, piece: &Piece, at: (f64, f64), layer: LayerId, width: Nm, net: NetId) {
    if piece.circle() {
        if let [a, b, ..] = piece.corners.as_slice() {
            let center = cx.pt((at.0 + (a.p.0 + b.p.0) / 2.0, at.1 + (a.p.1 + b.p.1) / 2.0));
            let radius = cx.len((a.p.0 - b.p.0).hypot(a.p.1 - b.p.1) / 2.0);
            cx.graphic(GraphicGeom::Simple(Shape::Circle { center, radius }), layer, width, false, net);
        }
        return;
    }
    for s in segments(piece, at, cx.gap()) {
        let shape = match s {
            Seg::Line(a, b) => Shape::Segment { a: cx.pt(a), b: cx.pt(b) },
            Seg::Arc(a, m, b) => Shape::Arc { start: cx.pt(a), mid: cx.pt(m), end: cx.pt(b) },
        };
        cx.graphic(GraphicGeom::Simple(shape), layer, width, false, net);
    }
}

/// `*POUR*`: each pour outline becomes a zone; the hatch and void results are left to a refill.
fn pours(cx: &mut Ctx<'_>, s: &Section<'_>) -> Result<(), String> {
    let mut cur = Cursor { lines: &s.lines, at: 0 };
    let mut zones: Vec<(i64, Zone)> = Vec::new();
    let mut filled_at = None;
    while let Some((line, t, _)) = cur.next() {
        if t[0].starts_with('.') {
            continue;
        }
        if t.len() < 6 || !t[2..6].iter().all(|v| is_number(v)) {
            cx.drop_object("POUR", line, "record is not understood");
            continue;
        }
        let at = (number(t[2], line)?, number(t[3], line)?);
        let count: usize = t[4].parse().map_err(|_| format!("line {line}: \"{}\" is not a piece count", t[4]))?;
        let mut pieces = Vec::new();
        for _ in 0..count {
            pieces.push(read_piece(&mut cur, true)?);
        }
        if t[1] != "POUROUT" {
            filled_at.get_or_insert(line);
            continue;
        }
        let Some(first) = pieces.first() else { continue };
        let Some(layer) = cx.layer(first.level(), LayerId::F_CU).filter(|l| l.is_copper()) else {
            cx.drop_object("POUR", line, format!("pour on layer {}, which is not copper", first.level()));
            continue;
        };
        let width = cx.len(first.width(true));
        let rings: Vec<Vec<Point>> = pieces.iter().map(|p| cx.polygon(p, at, "POUR")).collect();
        if rings[0].len() < 3 {
            cx.drop_object("POUR", line, "pour outline has fewer than three corners");
            continue;
        }
        let net = cx.net(t.get(7).copied().unwrap_or(""));
        let mut set = LayerSet::EMPTY;
        set.insert(layer);
        let mut z = zone(cx, net, set, t[0], rings);
        if width > 0 {
            z.min_thickness = width;
        }
        let priority = t.get(10).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0).clamp(0, 1_000_000);
        zones.push((priority, z));
    }
    if let Some(line) = filled_at {
        cx.approx_object("POUR", line, "poured copper is not read; refill the zones");
    }
    // PADS pours the lowest priority number first; the board model the highest.
    let max = zones.iter().map(|(p, _)| *p).max().unwrap_or(0);
    for (p, mut z) in zones {
        z.priority = u32::try_from(max - p).unwrap_or(0);
        cx.board.zones.push(z);
        cx.report.imported_objects += 1;
    }
    Ok(())
}

fn import_text(src: &str, file: &str, options: &ImportOptions) -> Result<(Board, ImportReport), String> {
    let header = src.lines().next().unwrap_or("").trim().to_ascii_uppercase();
    let sections = split_sections(src);
    let version = header
        .split('!')
        .nth(1)
        .and_then(|tag| tag.split('-').find_map(|w| w.strip_prefix('V')?.split('.').next()?.parse::<u32>().ok()));
    if !sections.iter().any(|s| s.name == "END") {
        return Err("the file has no *END* line: it is cut off".into());
    }
    let scale = file_scale(&header, &sections)?;
    let mut cx = Ctx {
        file,
        board: Board::new(),
        report: ImportReport::new("pads").with_source(file),
        scale,
        // Year-numbered versions (2005, 2007) are after 9 and have font lines too.
        fonts: version.is_none_or(|v| v >= 9),
        uuid: 0,
        copper: BTreeMap::new(),
        typed: BTreeMap::new(),
        names: BTreeMap::new(),
        map: LayerMap::new(),
        vias: HashMap::new(),
        pins: HashMap::new(),
    };
    if !version.is_some_and(|v| (3..=10).contains(&v) || v == 2005 || v == 2007) {
        cx.approx_object("HEADER", 1, format!("format version of \"{header}\" is not a known one; read as version 9"));
    }
    let misc_lines: Vec<Line<'_>> = sections.iter().filter(|s| s.name == "MISC").flat_map(|s| s.lines.clone()).collect();
    let misc = tree(&misc_lines).map_err(|e| format!("*MISC*: {e}"))?;
    let in_section = |name: &str, e: String| format!("*{name}*: {e}");
    layers(&mut cx, &misc, &sections, options).map_err(|e| in_section("MISC", e))?;
    rules(&mut cx, &misc).map_err(|e| in_section("MISC", e))?;
    other_blocks(&mut cx, &misc);
    for s in &sections {
        match s.name.as_str() {
            "VIA" => via_defs(&mut cx, s).map_err(|e| in_section("VIA", e))?,
            "PCB" | "MISC" | "PARTDECAL" | "PARTTYPE" | "PART" | "NET" | "ROUTE" | "LINES" | "TEXT" | "POUR" | "END" => {}
            name => {
                if !s.lines.is_empty() {
                    cx.drop_object(name, s.line, format!("section *{name}* is not imported"));
                }
            }
        }
    }
    // Vias and the netlist come before the parts that use them.
    for s in sections.iter().filter(|s| s.name == "NET" || s.name == "ROUTE") {
        signals(&mut cx, s).map_err(|e| in_section(&s.name, e))?;
    }
    let basic = header.contains("BASIC");
    let decals = decals(&sections, basic, version.unwrap_or(9))?;
    parts(&mut cx, &sections, &decals).map_err(|e| in_section("PART", e))?;
    for s in &sections {
        match s.name.as_str() {
            "LINES" => drawings(&mut cx, s),
            "TEXT" => texts(&mut cx, s),
            "POUR" => pours(&mut cx, s),
            _ => Ok(()),
        }
        .map_err(|e| in_section(&s.name, e))?;
    }
    Ok((cx.board, cx.report))
}
