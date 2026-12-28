//! Footprint generator plug-ins (T3.154, ARCH_LIB_004, ARCH_API_005, REQ_LIB_065), documented in
//! `docs/api/footprint_generators.md`.
//!
//! `@ticad.footprint_generator(id, name, params=[...])` records a declaration when its plug-in
//! loads; [`PythonGenerator`] is that declaration as a [`Generator`], so `lib.generate`, forms and
//! previews treat it like a built-in one. A run calls the function on a script thread of its own
//! with a drawing object that only records what is drawn; the footprint is then built here, with
//! the helpers of [`ticad_lib::gen`] that built-in generators share. The function reaches no board.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value as Json;
use ticad_lib::r#gen::{self as fpgen, Generator, PadStyle, Param, ParamKind, ParamValue, Params, Schema};
use ticad_model::geom::graphic_bbox;
use ticad_model::units::fmt_mm;
use ticad_model::{
    Footprint, Graphic, GraphicGeom, LayerId, LayerSet, NetId, Nm, Pad, PadKind, PadShape, Point, Rect,
    Shape,
};
use ticad_sexpr::Sexpr;

use crate::plugin::{py_str, NoHost};
use crate::Scripts;

/// How long one run of a generator may take before it is stopped.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// Largest coordinate or size a generator may draw, in mm.
const MAX_MM: f64 = 1000.0;
/// Most pads one footprint may have.
const MAX_PADS: usize = 20_000;

/// Python run in the `ticad` module: the decorator, the drawing object and the call.
pub(crate) const PY_SOURCE: &str = r#"
import itertools as _itertools
import json
import math as _math
import sys as _sys
import traceback as _traceback

_generator_funcs = {}
_pending_generators = []
_GENERATOR_TYPES = ("text", "int", "number", "bool", "length", "angle", "text_list", "number_list", "point_list")
_MAX_STEPS = 20000

def _number(value, what):
    value = float(value)
    if not _math.isfinite(value):
        raise ValueError("%s must be a finite number, not %r" % (what, value))
    return value

def _point(value, what):
    x, y = value
    return [_number(x, what), _number(y, what)]

def _default(kind, value, what):
    if value is None:
        return None
    if kind == "bool":
        if not isinstance(value, bool):
            raise TypeError("%s: the default of a bool is True or False" % what)
        return value
    if kind == "int":
        if isinstance(value, bool) or not isinstance(value, int):
            raise TypeError("%s: the default of an int is a whole number" % what)
        return value
    if kind in ("number", "length", "angle"):
        return _number(value, what)
    if not isinstance(value, str):
        raise TypeError("%s: the default of a %s is a string" % (what, kind))
    return value

def footprint_generator(id, name=None, description="", params=()):
    id = str(id)
    specs = []
    for p in params:
        pname = str(p["name"])
        kind = p.get("type", "text")
        if kind not in _GENERATOR_TYPES:
            raise ValueError("parameter %r of generator %r has unknown type %r" % (pname, id, kind))
        if not pname.isidentifier():
            raise ValueError("parameter %r of generator %r is not a Python name" % (pname, id))
        specs.append({
            "name": pname,
            "type": kind,
            "default": _default(kind, p.get("default"), "parameter " + pname),
            "optional": bool(p.get("optional", False)),
            "doc": str(p.get("doc", "")),
            "choices": [str(c) for c in p.get("choices", ())],
        })

    def deco(fn):
        key = (_scan, _plugin, id)
        if key in _generator_funcs:
            raise ValueError("generator %r is declared twice" % id)
        _pending_generators.append(
            {"id": id, "name": str(name or id), "description": str(description), "params": specs})
        _generator_funcs[key] = (fn, _path)
        return fn
    return deco

class _Drawing:
    """What a footprint generator draws on. Millimetres; +x is right and +y is down."""

    def __init__(self, path, name):
        self.name = name
        self.description = ""
        self.keywords = ""
        self._path = path
        self._steps = []

    def _add(self, op, **values):
        if len(self._steps) >= _MAX_STEPS:
            raise ValueError("more than %d drawing calls" % _MAX_STEPS)
        # The line of the plug-in that drew this, for errors found when the footprint is built.
        line = None
        frame = _sys._getframe(1)
        while frame is not None:
            if frame.f_code.co_filename == self._path:
                line = frame.f_lineno
                break
            frame = frame.f_back
        values["op"] = op
        values["line"] = line
        self._steps.append(values)

    def _style(self, size, shape, drill, kind, radius_ratio, layers):
        return {
            "size": _point(size, "size"),
            "shape": str(shape),
            "drill": None if drill is None else _number(drill, "drill"),
            "kind": None if kind is None else str(kind),
            "radius_ratio": _number(radius_ratio, "radius_ratio"),
            "layers": None if layers is None else [str(l) for l in layers],
        }

    def _numbers(self, numbers):
        numbers = list(_itertools.islice(numbers, _MAX_STEPS + 1))
        if len(numbers) > _MAX_STEPS:
            raise ValueError("more than %d pads" % _MAX_STEPS)
        return [None if n is None else str(n) for n in numbers]

    def pad(self, number, at, size, shape="rect", drill=None, kind=None, angle=0.0, radius_ratio=0.25,
            layers=None):
        self._add("pad", number=str(number), at=_point(at, "at"), angle=_number(angle, "angle"),
                  **self._style(size, shape, drill, kind, radius_ratio, layers))

    def pad_row(self, numbers, at, step, size, shape="rect", drill=None, kind=None, radius_ratio=0.25,
                layers=None):
        numbers = ["" if n is None else n for n in self._numbers(numbers)]
        self._add("pad_row", numbers=numbers, at=_point(at, "at"), step=_point(step, "step"),
                  **self._style(size, shape, drill, kind, radius_ratio, layers))

    def pad_grid(self, rows, columns, at, pitch, size, numbers=None, shape="rect", drill=None, kind=None,
                 radius_ratio=0.25, layers=None):
        rows, columns = int(rows), int(columns)
        if rows < 0 or columns < 0 or rows * columns > _MAX_STEPS:
            raise ValueError("a pad grid has from 0 to %d places" % _MAX_STEPS)
        if numbers is not None:
            numbers = self._numbers(numbers)
            if len(numbers) != rows * columns:
                raise ValueError("%d pad numbers for %d places" % (len(numbers), rows * columns))
        self._add("pad_grid", rows=rows, columns=columns, numbers=numbers, at=_point(at, "at"),
                  pitch=_point(pitch, "pitch"), **self._style(size, shape, drill, kind, radius_ratio, layers))

    def line(self, start, end, layer="F.SilkS", width=0.12):
        self._add("line", start=_point(start, "start"), end=_point(end, "end"), layer=str(layer),
                  width=_number(width, "width"))

    def arc(self, start, mid, end, layer="F.SilkS", width=0.12):
        self._add("arc", start=_point(start, "start"), mid=_point(mid, "mid"), end=_point(end, "end"),
                  layer=str(layer), width=_number(width, "width"))

    def circle(self, center, radius, layer="F.SilkS", width=0.12, filled=False):
        self._add("circle", center=_point(center, "center"), radius=_number(radius, "radius"),
                  layer=str(layer), width=_number(width, "width"), filled=bool(filled))

    def rect(self, start, end, layer="F.SilkS", width=0.12, filled=False):
        self._add("rect", start=_point(start, "start"), end=_point(end, "end"), layer=str(layer),
                  width=_number(width, "width"), filled=bool(filled))

    def polygon(self, points, layer="F.Fab", width=0.1, filled=False):
        points = [_point(p, "points") for p in _itertools.islice(points, _MAX_STEPS)]
        self._add("polygon", points=points, layer=str(layer), width=_number(width, "width"),
                  filled=bool(filled))

    def text(self, text, at, layer="F.SilkS", size=1.0, thickness=0.15, angle=0.0):
        self._add("text", text=str(text), at=_point(at, "at"), layer=str(layer), size=_number(size, "size"),
                  thickness=_number(thickness, "thickness"), angle=_number(angle, "angle"))

    def courtyard(self, excess=0.25, grid=0.05):
        self._add("courtyard", excess=_number(excess, "excess"), grid=_number(grid, "grid"))

    def silkscreen_outline(self, start, end, clearance=0.2):
        self._add("silkscreen_outline", start=_point(start, "start"), end=_point(end, "end"),
                  clearance=_number(clearance, "clearance"))

    def assembly_outline(self, start, end, pin1="1"):
        self._add("assembly_outline", start=_point(start, "start"), end=_point(end, "end"), pin1=str(pin1))

    def pin1_mark(self, start, end, pad="1", clearance=0.2):
        self._add("pin1_mark", start=_point(start, "start"), end=_point(end, "end"), pad=str(pad),
                  clearance=_number(clearance, "clearance"))

    def _result(self):
        return {"name": str(self.name), "description": str(self.description), "keywords": str(self.keywords),
                "steps": self._steps}

def _call_generator(key, values_json):
    entry = _generator_funcs.get(key)
    if entry is None:
        return json.dumps({"error": "the plug-in is no longer loaded", "line": None})
    fn, path = entry
    try:
        values = {}
        for name, value in json.loads(values_json).items():
            if isinstance(value, list):
                value = [tuple(v) if isinstance(v, list) else v for v in value]
            values[name] = value
        drawing = _Drawing(path, key[2])
        fn(drawing, **values)
        return json.dumps({"ok": drawing._result()}, allow_nan=False)
    except KeyboardInterrupt:
        raise
    except BaseException as e:
        # The innermost line of the plug-in's own file.
        line = None
        for frame in _traceback.extract_tb(e.__traceback__):
            if frame.filename == path:
                line = frame.lineno
        if line is None:
            line = getattr(getattr(fn, "__code__", None), "co_firstlineno", None)
        why = "".join(_traceback.format_exception_only(type(e), e)).strip()
        return json.dumps({"error": why, "line": line})
"#;

/// A generator a plug-in declares.
#[derive(Clone, Debug, PartialEq)]
pub struct GeneratorDecl {
    pub id: String,
    /// The title forms show.
    pub name: String,
    pub description: String,
    pub schema: Schema,
}

/// Read one declaration as `@ticad.footprint_generator` records it.
pub(crate) fn parse_declaration(v: &Json) -> Result<GeneratorDecl, String> {
    #[derive(Deserialize)]
    struct RawParam {
        name: String,
        #[serde(rename = "type")]
        kind: String,
        default: Option<Json>,
        optional: bool,
        doc: String,
        choices: Vec<String>,
    }
    #[derive(Deserialize)]
    struct Raw {
        id: String,
        name: String,
        description: String,
        params: Vec<RawParam>,
    }
    let raw = Raw::deserialize(v).map_err(|e| format!("bad generator declaration: {e}"))?;
    let mut schema = Schema::new();
    for p in raw.params {
        let kind = match p.kind.as_str() {
            "text" => ParamKind::Text,
            "int" => ParamKind::Int,
            "number" => ParamKind::Num,
            "bool" => ParamKind::Bool,
            "length" => ParamKind::Length,
            "angle" => ParamKind::Angle,
            "text_list" => ParamKind::TextList,
            "number_list" => ParamKind::NumList,
            "point_list" => ParamKind::PointList,
            other => return Err(format!("generator '{}': unknown parameter type '{other}'", raw.id)),
        };
        let bad = || format!("generator '{}': the default of '{}' does not fit its type", raw.id, p.name);
        let default = match &p.default {
            None | Some(Json::Null) => None,
            Some(d) => Some(match kind {
                ParamKind::Int => ParamValue::Int(d.as_i64().ok_or_else(bad)?),
                ParamKind::Num => ParamValue::Num(d.as_f64().ok_or_else(bad)?),
                ParamKind::Bool => ParamValue::Bool(d.as_bool().ok_or_else(bad)?),
                ParamKind::Length => ParamValue::Length((d.as_f64().ok_or_else(bad)? * 1e6).round() as Nm),
                ParamKind::Angle => ParamValue::Angle(d.as_f64().ok_or_else(bad)?),
                _ => ParamValue::Text(d.as_str().ok_or_else(bad)?.to_owned()),
            }),
        };
        let mut param = match default {
            Some(d) => Param::with_default(&p.name, kind, d),
            None if p.optional => Param::omittable(&p.name, kind),
            None => Param::required(&p.name, kind),
        };
        param = param.doc(&p.doc).choices(p.choices);
        schema = schema.with(param);
    }
    Ok(GeneratorDecl { id: raw.id, name: raw.name, description: raw.description, schema })
}

/// A plug-in's generator: the function scan `scan` loaded from `file`.
pub struct PythonGenerator {
    scan: u64,
    plugin: String,
    file: PathBuf,
    decl: GeneratorDecl,
    timeout: Duration,
}

/// What a run printed last.
#[derive(Deserialize)]
struct Outcome {
    ok: Option<Drawn>,
    error: Option<String>,
    line: Option<u32>,
}

#[derive(Deserialize)]
struct Drawn {
    name: String,
    description: String,
    keywords: String,
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct Step {
    line: Option<u32>,
    #[serde(flatten)]
    op: Op,
}

#[derive(Deserialize)]
struct Style {
    size: [f64; 2],
    shape: String,
    drill: Option<f64>,
    kind: Option<String>,
    radius_ratio: f64,
    layers: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Op {
    Pad { number: String, at: [f64; 2], angle: f64, #[serde(flatten)] style: Style },
    PadRow { numbers: Vec<String>, at: [f64; 2], step: [f64; 2], #[serde(flatten)] style: Style },
    PadGrid {
        rows: usize,
        columns: usize,
        numbers: Option<Vec<Option<String>>>,
        at: [f64; 2],
        pitch: [f64; 2],
        #[serde(flatten)]
        style: Style,
    },
    Line { start: [f64; 2], end: [f64; 2], layer: String, width: f64 },
    Arc { start: [f64; 2], mid: [f64; 2], end: [f64; 2], layer: String, width: f64 },
    Circle { center: [f64; 2], radius: f64, layer: String, width: f64, filled: bool },
    Rect { start: [f64; 2], end: [f64; 2], layer: String, width: f64, filled: bool },
    Polygon { points: Vec<[f64; 2]>, layer: String, width: f64, filled: bool },
    Text { text: String, at: [f64; 2], layer: String, size: f64, thickness: f64, angle: f64 },
    Courtyard { excess: f64, grid: f64 },
    SilkscreenOutline { start: [f64; 2], end: [f64; 2], clearance: f64 },
    AssemblyOutline { start: [f64; 2], end: [f64; 2], pin1: String },
    Pin1Mark { start: [f64; 2], end: [f64; 2], pad: String, clearance: f64 },
}

fn nm(mm: f64) -> Result<Nm, String> {
    if !mm.is_finite() || mm.abs() > MAX_MM {
        return Err(format!("{mm} mm is outside -{MAX_MM} to {MAX_MM} mm"));
    }
    Ok((mm * 1e6).round() as Nm)
}

/// A width, excess or clearance: not negative.
fn distance(mm: f64) -> Result<Nm, String> {
    if mm < 0.0 {
        return Err(format!("a width or distance is not negative, not {mm} mm"));
    }
    nm(mm)
}

/// A size, diameter or radius: more than zero.
fn size(mm: f64) -> Result<Nm, String> {
    match nm(mm)? {
        v if v > 0 => Ok(v),
        _ => Err(format!("a size is more than zero, not {mm} mm")),
    }
}

fn point([x, y]: [f64; 2]) -> Result<Point, String> {
    Ok(Point::new(nm(x)?, nm(y)?))
}

fn corners(start: [f64; 2], end: [f64; 2]) -> Result<Rect, String> {
    Ok(Rect::from_points(point(start)?, point(end)?))
}

fn layer(name: &str) -> Result<LayerId, String> {
    LayerId::from_name(name).ok_or_else(|| format!("unknown layer '{name}'"))
}

fn pad_style(style: &Style) -> Result<PadStyle, String> {
    let extent = (size(style.size[0])?, size(style.size[1])?);
    let shape = match style.shape.as_str() {
        "rect" => PadShape::Rect,
        "oval" => PadShape::Oval,
        "circle" if extent.0 == extent.1 => PadShape::Circle,
        "circle" => return Err("a round pad has equal width and height".to_owned()),
        "roundrect" if (0.0..=0.5).contains(&style.radius_ratio) => PadShape::RoundRect { rratio: style.radius_ratio },
        "roundrect" => return Err(format!("radius_ratio is from 0 to 0.5, not {}", style.radius_ratio)),
        other => return Err(format!("unknown pad shape '{other}' (rect, roundrect, circle, oval)")),
    };
    let kind = match style.kind.as_deref() {
        None if style.drill.is_some() => PadKind::ThruHole,
        None | Some("smd") => PadKind::Smd,
        Some("thru_hole") => PadKind::ThruHole,
        Some("np_thru_hole") => PadKind::NpThruHole,
        Some("connect") => PadKind::Connect,
        Some(other) => return Err(format!("unknown pad kind '{other}' (smd, thru_hole, np_thru_hole, connect)")),
    };
    let drill = style.drill.map(size).transpose()?;
    let holed = matches!(kind, PadKind::ThruHole | PadKind::NpThruHole);
    let mut made = match (holed, drill) {
        (true, Some(d)) => PadStyle::through_hole(shape, extent, d),
        (false, None) => PadStyle::smd(shape, extent),
        (true, None) => return Err("a through-hole pad needs a drill".to_owned()),
        (false, Some(_)) => return Err("a surface-mount or edge pad has no drill".to_owned()),
    };
    made.kind = kind;
    if kind == PadKind::Connect {
        made.layers = LayerSet::single(LayerId::F_CU);
        made.layers.insert(LayerId::F_MASK);
    }
    if let Some(names) = &style.layers {
        let mut layers = LayerSet::EMPTY;
        for name in names {
            match name.as_str() {
                "*.Cu" => LayerSet::all_copper().iter().for_each(|l| layers.insert(l)),
                "*.Mask" => [LayerId::F_MASK, LayerId::B_MASK].into_iter().for_each(|l| layers.insert(l)),
                name => layers.insert(layer(name)?),
            }
        }
        made.layers = layers;
    }
    Ok(made)
}

/// The pads of a pad step; None for any other step.
fn pads_of(op: &Op) -> Option<Result<Vec<Pad>, String>> {
    let pads = || -> Result<Vec<Pad>, String> {
        Ok(match op {
            Op::Pad { number, at, angle, style } => {
                let mut pad = pad_style(style)?.at(number, point(*at)?);
                pad.angle = *angle;
                vec![pad]
            }
            Op::PadRow { numbers, at, step, style } => {
                // The ends of the row, checked before the helper multiplies the step up.
                let reach = numbers.len() as f64 / 2.0;
                point([at[0].abs() + reach * step[0].abs(), at[1].abs() + reach * step[1].abs()])?;
                fpgen::pad_row(&pad_style(style)?, point(*at)?, point(*step)?, numbers)
            }
            Op::PadGrid { rows, columns, numbers, at, pitch, style } => {
                let across = [*columns as f64 / 2.0 * pitch[0].abs(), *rows as f64 / 2.0 * pitch[1].abs()];
                point([at[0].abs() + across[0], at[1].abs() + across[1]])?;
                let pitch = point(*pitch)?;
                let number = |row: usize, column: usize| match numbers {
                    Some(n) => n.get(row * columns + column).cloned().flatten(),
                    None => Some((row * columns + column + 1).to_string()),
                };
                fpgen::pad_grid(&pad_style(style)?, point(*at)?, (*rows, *columns), (pitch.x, pitch.y), number)
            }
            _ => Vec::new(),
        })
    };
    matches!(op, Op::Pad { .. } | Op::PadRow { .. } | Op::PadGrid { .. }).then(pads)
}

fn graphic(geom: GraphicGeom, layer: LayerId, width: Nm, filled: bool) -> Graphic {
    Graphic { geom, layer, width, filled, net: NetId(0), uuid: String::new() }
}

fn simple(shape: Shape, name: &str, width: f64, filled: bool) -> Result<Graphic, String> {
    let width = distance(width)?;
    if width == 0 && !filled {
        return Err("an outline needs a width".to_owned());
    }
    Ok(graphic(GraphicGeom::Simple(shape), layer(name)?, width, filled))
}

/// A user text, read as the model reads a footprint file's.
fn text_graphic(text: &str, at: Point, name: &str, height: Nm, thickness: Nm, angle: f64) -> Result<Graphic, String> {
    let quoted = |s: &str| ticad_sexpr::to_compact(&Sexpr::Str(s.to_owned()));
    let h = fmt_mm(height);
    let source = format!(
        "(footprint \"t\" (layer \"F.Cu\") (fp_text user {} (at {} {} {angle}) (layer {}) \
         (effects (font (size {h} {h}) (thickness {})))))",
        quoted(text),
        fmt_mm(at.x),
        fmt_mm(at.y),
        quoted(&layer(name)?.name()),
        fmt_mm(thickness),
    );
    let (footprint, _) = ticad_model::read::read_footprint_file(&source).map_err(|e| e.to_string())?;
    let drawn = footprint.graphics.into_iter().find(|g| matches!(g.geom, GraphicGeom::Text { .. }));
    drawn.ok_or_else(|| "a text is not empty".to_owned())
}

/// The graphics of a step other than pads and the courtyard.
fn graphics_of(op: &Op, pads: &[Pad]) -> Result<Vec<Graphic>, String> {
    let pad = |number: &str| {
        pads.iter().find(|p| p.number == number).ok_or_else(|| format!("there is no pad numbered '{number}'"))
    };
    Ok(match op {
        Op::Line { start, end, layer, width } => {
            vec![simple(Shape::Segment { a: point(*start)?, b: point(*end)? }, layer, *width, false)?]
        }
        Op::Arc { start, mid, end, layer, width } => {
            let shape = Shape::Arc { start: point(*start)?, mid: point(*mid)?, end: point(*end)? };
            vec![simple(shape, layer, *width, false)?]
        }
        Op::Circle { center, radius, layer, width, filled } => {
            let shape = Shape::Circle { center: point(*center)?, radius: size(*radius)? };
            vec![simple(shape, layer, *width, *filled)?]
        }
        Op::Rect { start, end, layer, width, filled } => {
            vec![simple(Shape::Rect { a: point(*start)?, b: point(*end)? }, layer, *width, *filled)?]
        }
        Op::Polygon { points, layer: name, width, filled } => {
            if points.len() < 3 {
                return Err("a polygon has at least three points".to_owned());
            }
            let points = points.iter().map(|p| point(*p)).collect::<Result<Vec<_>, _>>()?;
            vec![graphic(GraphicGeom::Poly(points), layer(name)?, distance(*width)?, *filled)]
        }
        Op::Text { text, at, layer, size: height, thickness, angle } => {
            vec![text_graphic(text, point(*at)?, layer, size(*height)?, size(*thickness)?, *angle)?]
        }
        Op::SilkscreenOutline { start, end, clearance } => {
            fpgen::silkscreen_outline(corners(*start, *end)?, pads, distance(*clearance)?)
        }
        Op::AssemblyOutline { start, end, pin1 } => {
            vec![fpgen::assembly_outline(corners(*start, *end)?, pad(pin1)?.pos)]
        }
        Op::Pin1Mark { start, end, pad: number, clearance } => {
            vec![fpgen::pin1_mark(corners(*start, *end)?, pad(number)?, pads, distance(*clearance)?)]
        }
        Op::Pad { .. } | Op::PadRow { .. } | Op::PadGrid { .. } | Op::Courtyard { .. } => Vec::new(),
    })
}

fn extent_of<'a>(pads: &[Pad], graphics: impl Iterator<Item = &'a Graphic>) -> Rect {
    graphics
        .filter(|g| !matches!(g.geom, GraphicGeom::Text { .. }))
        .fold(fpgen::pads_extent(pads), |r, g| r.union(&graphic_bbox(g)))
}

/// The footprint of what was drawn. Pads come first, so the helpers see them all, and courtyards
/// last, so they surround the pads and the assembly drawing. An error carries the plug-in line.
fn build(drawn: Drawn) -> Result<Footprint, (Option<u32>, String)> {
    let mut footprint = fpgen::new_footprint(&drawn.name).map_err(|e| (None, e))?;
    if drawn.name.trim().is_empty() {
        return Err((None, "the footprint name is empty".to_owned()));
    }
    for step in &drawn.steps {
        if let Some(pads) = pads_of(&step.op) {
            footprint.pads.extend(pads.map_err(|e| (step.line, e))?);
            if footprint.pads.len() > MAX_PADS {
                return Err((step.line, format!("more than {MAX_PADS} pads")));
            }
        }
    }
    for step in &drawn.steps {
        let graphics = graphics_of(&step.op, &footprint.pads).map_err(|e| (step.line, e))?;
        footprint.graphics.extend(graphics);
    }
    for step in &drawn.steps {
        let Op::Courtyard { excess, grid } = step.op else { continue };
        let body = footprint.graphics.iter().filter(|g| g.layer == LayerId::F_FAB);
        let extent = extent_of(&footprint.pads, body);
        if extent.is_empty() {
            return Err((step.line, "a courtyard needs pads or an assembly drawing".to_owned()));
        }
        let excess = distance(excess).map_err(|e| (step.line, e))?;
        let grid = distance(grid).map_err(|e| (step.line, e))?;
        footprint.graphics.push(fpgen::courtyard(extent, excess, grid));
    }
    footprint.description = drawn.description;
    footprint.keywords = drawn.keywords;
    fpgen::mount_from_pads(&mut footprint);
    let extent = extent_of(&footprint.pads, footprint.graphics.iter());
    let extent = if extent.is_empty() { Rect::from_points(Point::ZERO, Point::ZERO) } else { extent };
    fpgen::add_reference_value(&mut footprint, extent);
    Ok(footprint)
}

impl PythonGenerator {
    pub fn new(scan: u64, plugin: &str, file: PathBuf, decl: GeneratorDecl) -> PythonGenerator {
        PythonGenerator { scan, plugin: plugin.to_owned(), file, decl, timeout: DEFAULT_TIMEOUT }
    }

    /// The parameter values as the JSON the function's keyword arguments are read from: lengths
    /// in mm, lists as lists.
    fn arguments(&self, params: &Params) -> Result<String, String> {
        let mut out = serde_json::Map::new();
        for (name, value) in &params.0 {
            let kind = self.decl.schema.params.iter().find(|p| &p.name == name).map(|p| p.kind);
            let number = |text: &str| {
                text.trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite())
                    .ok_or_else(|| format!("generator '{}': parameter '{name}': '{text}' is not a number", self.decl.id))
            };
            let items = |text: &str| text.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect::<Vec<_>>();
            let json = match value {
                ParamValue::Text(t) => match kind {
                    Some(ParamKind::TextList) => Json::from(items(t)),
                    Some(ParamKind::NumList) => Json::from(items(t).iter().map(|s| number(s)).collect::<Result<Vec<_>, _>>()?),
                    Some(ParamKind::PointList) => {
                        let points = t.split_whitespace().map(|word| {
                            let (x, y) = word.split_once(',').unwrap_or((word, ""));
                            Ok::<_, String>(Json::from(vec![number(x)?, number(y)?]))
                        });
                        Json::Array(points.collect::<Result<_, _>>()?)
                    }
                    _ => Json::from(t.as_str()),
                },
                ParamValue::Int(v) => Json::from(*v),
                ParamValue::Num(v) | ParamValue::Angle(v) => Json::from(*v),
                ParamValue::Bool(v) => Json::from(*v),
                ParamValue::Length(v) => Json::from(*v as f64 / 1e6),
            };
            out.insert(name.clone(), json);
        }
        Ok(Json::Object(out).to_string())
    }

    /// What failed, where in the plug-in, and what to do about it (UIG-114).
    fn failure(&self, line: Option<u32>, why: &str) -> String {
        let at = match line {
            Some(line) => format!("at {}, line {line}", self.file.display()),
            None => format!("in {}", self.file.display()),
        };
        format!(
            "generator '{}' failed {at}: {}. Change the parameter values, or correct the plug-in and run plugin.reload.",
            self.decl.id,
            why.trim_end().trim_end_matches('.'),
        )
    }
}

impl Generator for PythonGenerator {
    fn id(&self) -> &str {
        &self.decl.id
    }

    fn name(&self) -> &str {
        &self.decl.name
    }

    fn description(&self) -> &str {
        &self.decl.description
    }

    fn params(&self) -> Schema {
        self.decl.schema.clone()
    }

    fn generate(&self, params: &Params) -> Result<Footprint, String> {
        self.generate_cancellable(params, &|| false)
    }

    fn generate_cancellable(&self, params: &Params, cancelled: &dyn Fn() -> bool) -> Result<Footprint, String> {
        let key = format!("({}, {}, {})", self.scan, py_str(&self.plugin), py_str(&self.decl.id));
        let source = format!(
            "import ticad\nprint('\\n' + ticad._call_generator({key}, {}))\n",
            py_str(&self.arguments(params)?)
        );
        let result = Scripts::new(Arc::new(NoHost)).run(&source).wait_with_cancel(self.timeout, cancelled);
        if cancelled() {
            return Err(format!("generator '{}' was cancelled", self.decl.id));
        }
        if result.cancelled {
            let why = format!("it ran longer than {} s and was stopped", self.timeout.as_secs());
            return Err(self.failure(None, &why));
        }
        if let Some(error) = result.error {
            return Err(self.failure(None, &error));
        }
        let last = result.output.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or_default();
        let outcome: Outcome = serde_json::from_str(last)
            .map_err(|e| self.failure(None, &format!("unreadable result: {e}")))?;
        match outcome.ok {
            Some(drawn) => build(drawn).map_err(|(line, why)| self.failure(line, &why)),
            None => Err(self.failure(outcome.line, outcome.error.as_deref().unwrap_or("no footprint"))),
        }
    }
}
