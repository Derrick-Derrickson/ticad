//! The drawing's file, `<name>.ticad_dwg`, an s-expression in the project directory.
//!
//! The same drawing always gives the same bytes. Texts and tables are KiCad's own nodes, with
//! what KiCad has no place for beside them. Nothing is dropped on reading: an unknown node of the
//! drawing or of a sheet is kept and written back, and an entry (view, annotation, table) that
//! holds anything this version would not write again is an error.

use crate::drawing::{Annotation, DocError, Drawing, DrawingSheet, Scale, ViewRef};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use ticad_model::annot::dimstyle::{
    arrow_from_name, arrow_name, orientation_from_name, orientation_name, parse_tolerance, tolerance_text,
};
use ticad_model::annot::{Anchor, Barcode, BarcodeKind, DimKind, DimStyle, Dimension, Leader, QrEcc, Table, TableSource, TextItem};
use ticad_model::guides::SnapPoint;
use ticad_model::numeric::LengthUnit;
use ticad_model::sheet::Sheet as Paper;
use ticad_model::{LayerId, Nm, Point, Rect, fmt_mm, parse_mm};
use ticad_project::{Project, write_atomic};
use ticad_sexpr::{FormatMode, Sexpr, prettify, to_compact};

pub const EXTENSION: &str = "ticad_dwg";
const HEAD: &str = "ticad_dwg";
const VERSION: &str = "1";
/// The largest number a file may hold: a length of 10 km, in millimetres.
const MAX_NUMBER: f64 = 1e7;

const DIM_KINDS: [(DimKind, &str); 9] = [
    (DimKind::Aligned, "aligned"),
    (DimKind::Horizontal, "horizontal"),
    (DimKind::Vertical, "vertical"),
    (DimKind::OrdinateX, "ordinate_x"),
    (DimKind::OrdinateY, "ordinate_y"),
    (DimKind::Angular, "angular"),
    (DimKind::Radius, "radius"),
    (DimKind::Diameter, "diameter"),
    (DimKind::CentreMark, "centre_mark"),
];
const UNITS: [LengthUnit; 4] = [LengthUnit::Mm, LengthUnit::Mil, LengthUnit::In, LengthUnit::Um];

/// The path of the project's drawing `name`, which must be a plain file name.
pub fn drawing_path(project: &Project, name: &str) -> Result<PathBuf, DocError> {
    if name.is_empty() || name.starts_with('.') || name.contains(['/', '\\', ':']) {
        return Err(DocError(format!("{name:?} is not a drawing name")));
    }
    Ok(project.dir().join(format!("{name}.{EXTENSION}")))
}

/// Reads the project's drawing `name`.
pub fn load(project: &Project, name: &str) -> Result<Drawing, DocError> {
    let path = drawing_path(project, name)?;
    let text = std::fs::read_to_string(&path).map_err(|e| DocError(format!("{}: {e}", path.display())))?;
    parse(&text).map_err(|e| DocError(format!("{}: {e}", path.display())))
}

/// Writes the project's drawing `name` atomically. A file that already holds the same bytes is
/// left alone.
pub fn save(project: &Project, name: &str, drawing: &Drawing) -> Result<(), DocError> {
    let path = drawing_path(project, name)?;
    let text = to_text(drawing);
    if std::fs::read_to_string(&path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    write_atomic(&path, &text).map_err(|e| DocError(format!("drawing not saved: {e}")))
}

fn node(name: &str, args: Vec<Sexpr>) -> Sexpr {
    let mut v = vec![Sexpr::atom(name)];
    v.extend(args);
    Sexpr::list(v)
}
fn atom(name: &str, value: impl ToString) -> Sexpr {
    node(name, vec![Sexpr::atom(value.to_string())])
}
fn string(name: &str, value: &str) -> Sexpr {
    node(name, vec![Sexpr::string(value)])
}
fn length(name: &str, v: Nm) -> Sexpr {
    atom(name, fmt_mm(v))
}
fn yes(name: &str, v: bool) -> Sexpr {
    atom(name, if v { "yes" } else { "no" })
}
fn xy(p: Point) -> Sexpr {
    node("xy", vec![Sexpr::atom(fmt_mm(p.x)), Sexpr::atom(fmt_mm(p.y))])
}

/// The file text of a drawing.
pub fn to_text(d: &Drawing) -> String {
    let mut top = vec![atom("version", VERSION)];
    if let Some(r) = &d.board_revision {
        top.push(string("board_revision", r));
    }
    top.extend(d.sheets.iter().map(|s| sheet_node(s)));
    top.extend(d.extra.iter().cloned());
    prettify(&to_compact(&node(HEAD, top)), FormatMode::Normal)
}

fn sheet_node(s: &DrawingSheet) -> Sexpr {
    let mut v = vec![string("uuid", &s.uuid), string("name", &s.name), string("paper", &s.paper.format())];
    v.extend(s.views.iter().map(view_node));
    v.extend(s.annotations.iter().map(annotation_node));
    v.extend(s.tables.iter().map(table_node));
    v.extend(s.extra.iter().cloned());
    node("sheet", v)
}

fn view_node(view: &ViewRef) -> Sexpr {
    let mut v = vec![string("uuid", &view.uuid), node("at", vec![xy(view.at)])];
    if let Some(r) = view.region {
        v.push(node("region", vec![xy(r.min), xy(r.max)]));
    }
    v.push(node("layers", view.layers.iter().map(|l| Sexpr::string(l.name())).collect()));
    v.push(string("appearance", &view.appearance));
    v.push(node("scale", vec![Sexpr::atom(view.scale.paper.to_string()), Sexpr::atom(view.scale.board.to_string())]));
    node("view", v)
}

fn text_nodes(t: &TextItem) -> Vec<Sexpr> {
    vec![yes("keep_upright", t.style.keep_upright), t.to_node()]
}

fn annotation_node(a: &Annotation) -> Sexpr {
    match a {
        Annotation::Text(t) => node("text", text_nodes(t)),
        Annotation::Dimension(d) => dimension_node(d),
        Annotation::Leader(l) => {
            let mut v = vec![string("uuid", &l.uuid)];
            if let Some(t) = &l.target {
                v.push(string("target", &t.encode()));
            }
            v.push(node("last", vec![xy(l.last)]));
            v.push(node("callout", text_nodes(&l.callout)));
            node("leader", v)
        }
        Annotation::Barcode(b) => node(
            "barcode",
            vec![
                string("uuid", &b.uuid),
                atom("kind", b.kind.name()),
                string("content", &b.content),
                node("at", vec![xy(b.at)]),
                atom("angle", b.angle),
                string("layer", &b.layer.name()),
                length("module", b.module),
                length("height", b.height),
                length("quiet", b.quiet),
                atom("ecc", b.ecc.name()),
                yes("inverted", b.inverted),
            ],
        ),
        Annotation::RefPoint(p) => {
            let mut v = vec![string("name", &p.name), node("at", vec![xy(p.pos)])];
            if let Some(c) = &p.color {
                v.push(string("color", c));
            }
            node("ref_point", v)
        }
    }
}

fn dimension_node(d: &Dimension) -> Sexpr {
    let kind = DIM_KINDS.iter().find(|(k, _)| *k == d.kind).map_or("aligned", |(_, n)| n);
    let mut v = vec![string("uuid", &d.uuid), atom("kind", kind), string("layer", &d.layer.name())];
    for (name, anchor) in [("a", &d.a), ("b", &d.b), ("c", &d.c)] {
        if let Some(a) = anchor {
            v.push(string(name, &a.encode()));
        }
    }
    v.push(yes("reflex", d.reflex));
    v.push(length("height", d.height));
    v.push(node("last", vec![xy(d.last[0]), xy(d.last[1]), xy(d.last_c)]));
    let st = &d.style;
    let mut s = vec![atom("unit", st.unit.suffix())];
    if let Some(p) = st.precision {
        s.push(atom("precision", p));
    }
    s.extend([string("prefix", &st.prefix), string("suffix", &st.suffix), string("tolerance", &tolerance_text(st.tolerance))]);
    if let Some(u) = st.second_unit {
        s.push(atom("second_unit", u.suffix()));
    }
    s.extend([
        atom("arrow", arrow_name(st.arrow)),
        length("arrow_size", st.arrow_size),
        length("text_size", st.text_size),
        length("text_offset", st.text_offset),
        atom("orientation", orientation_name(st.text_orientation)),
        length("ext_offset", st.ext_offset),
    ]);
    v.push(node("style", s));
    node("dimension", v)
}

fn table_node(t: &Table) -> Sexpr {
    node("drawing_table", vec![atom("source", t.source.name()), t.to_node()])
}

fn bad(what: &str) -> DocError {
    DocError(format!("missing or invalid `{what}`"))
}
fn get<'a>(e: &'a Sexpr, name: &str) -> Result<&'a str, DocError> {
    e.child_str(name).ok_or_else(|| bad(name))
}
fn get_len(e: &Sexpr, name: &str) -> Result<Nm, DocError> {
    parse_mm(get(e, name)?).ok_or_else(|| bad(name))
}
fn point(e: Option<&Sexpr>) -> Result<Point, DocError> {
    let coord = |i| e.and_then(|e| e.arg(i)).and_then(Sexpr::as_str).and_then(parse_mm);
    Ok(Point::new(coord(0).ok_or_else(|| bad("point"))?, coord(1).ok_or_else(|| bad("point"))?))
}
fn get_point(e: &Sexpr, name: &str) -> Result<Point, DocError> {
    point(e.child(name).and_then(|c| c.arg(0)))
}
fn layer(name: &str) -> Result<LayerId, DocError> {
    LayerId::from_name(name).ok_or_else(|| bad("layer"))
}
fn get_angle(e: &Sexpr) -> Result<f64, DocError> {
    get(e, "angle")?.parse::<f64>().ok().filter(|a| a.is_finite()).ok_or_else(|| bad("angle"))
}

/// Whether two nodes say the same: numbers by value, everything else exactly.
fn same(a: &Sexpr, b: &Sexpr) -> bool {
    match (a, b) {
        (Sexpr::List(a), Sexpr::List(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
        (Sexpr::Atom(a), Sexpr::Atom(b)) => a == b || a.parse::<f64>().is_ok_and(|x| b.parse() == Ok(x)),
        _ => a == b,
    }
}

/// `value` if writing it again gives `e`, so nothing of the entry is lost.
fn whole<T>(e: &Sexpr, value: T, write: impl Fn(&T) -> Sexpr) -> Result<T, DocError> {
    if same(e, &write(&value)) {
        Ok(value)
    } else {
        Err(DocError(format!("a {} entry holds something this version cannot keep", e.head().unwrap_or("?"))))
    }
}

/// Refuses a second header node, which would not be written back.
fn once<'a>(seen: &mut HashSet<&'a str>, e: &'a Sexpr) -> Result<(), DocError> {
    let name = e.head().unwrap_or("?");
    if seen.insert(name) { Ok(()) } else { Err(DocError(format!("repeated {name}"))) }
}

/// Refuses a number no drawing can mean: the geometry code adds lengths without overflow checks.
fn check_numbers(e: &Sexpr) -> Result<(), DocError> {
    match e {
        Sexpr::List(items) => items.iter().try_for_each(check_numbers),
        Sexpr::Atom(a) if a.parse::<f64>().is_ok_and(|v| v.is_nan() || v.abs() > MAX_NUMBER) => {
            Err(DocError(format!("number {a} is out of range")))
        }
        _ => Ok(()),
    }
}

/// `err` with the line and kind of the entry at `path` (indices of arguments, see
/// [`ticad_sexpr::line_of_arg`]).
pub(crate) fn at_entry(text: &str, path: &[usize], entry: &Sexpr, err: &str) -> String {
    let line = ticad_sexpr::line_of_arg(text, path).map(|n| format!("line {n}: ")).unwrap_or_default();
    format!("{line}{} entry: {err}", entry.head().unwrap_or("?"))
}

/// Reads the text of a drawing file.
pub fn parse(text: &str) -> Result<Drawing, DocError> {
    let root = ticad_sexpr::parse(text).map_err(|e| DocError(e.to_string()))?;
    if !root.is(HEAD) {
        return Err(DocError("not a ticad drawing".to_owned()));
    }
    let version = get(&root, "version")?;
    if version != VERSION {
        return Err(DocError(format!("drawing format version {version} is not supported")));
    }
    check_numbers(&root)?;
    let mut d = Drawing::default();
    let mut seen = HashSet::new();
    for (i, e) in root.args().iter().enumerate() {
        match e.head() {
            Some("version") => {
                once(&mut seen, e)?;
                whole(e, (), |()| atom("version", VERSION))?;
            }
            Some("board_revision") => {
                once(&mut seen, e)?;
                let r = get(&root, "board_revision")?.to_owned();
                d.board_revision = Some(whole(e, r, |r| string("board_revision", r))?);
            }
            Some("sheet") => d.sheets.push(Arc::new(parse_sheet(e).map_err(|(j, err)| {
                let entry = j.and_then(|j| e.args().get(j)).unwrap_or(e);
                let path: Vec<usize> = [Some(i), j].into_iter().flatten().collect();
                DocError(at_entry(text, &path, entry, &err.0))
            })?)),
            _ => d.extra.push(e.clone()),
        }
    }
    d.validate()?;
    Ok(d)
}

/// The sheet, or the error and the index of the argument of `e` that it is about.
fn parse_sheet(e: &Sexpr) -> Result<DrawingSheet, (Option<usize>, DocError)> {
    let mut s = sheet_head(e).map_err(|err| (None, err))?;
    let mut seen = HashSet::new();
    for (j, c) in e.args().iter().enumerate() {
        parse_sheet_entry(c, &mut s, &mut seen).map_err(|err| (Some(j), err))?;
    }
    Ok(s)
}

fn sheet_head(e: &Sexpr) -> Result<DrawingSheet, DocError> {
    Ok(DrawingSheet {
        uuid: get(e, "uuid")?.to_owned(),
        name: get(e, "name")?.to_owned(),
        paper: Paper::parse(get(e, "paper")?).map_err(DocError)?,
        ..Default::default()
    })
}

fn parse_sheet_entry<'a>(c: &'a Sexpr, s: &mut DrawingSheet, seen: &mut HashSet<&'a str>) -> Result<(), DocError> {
    match c.head() {
        Some("uuid") => {
            once(seen, c)?;
            whole(c, (), |()| string("uuid", &s.uuid))?;
        }
        Some("name") => {
            once(seen, c)?;
            whole(c, (), |()| string("name", &s.name))?;
        }
        Some("paper") => {
            once(seen, c)?;
            whole(c, (), |()| string("paper", &s.paper.format()))?;
        }
        Some("view") => s.views.push(whole(c, parse_view(c)?, view_node)?),
        Some("text" | "dimension" | "leader" | "barcode" | "ref_point") => {
            s.annotations.push(whole(c, parse_annotation(c)?, annotation_node)?);
        }
        Some("drawing_table") => s.tables.push(whole(c, parse_table(c)?, table_node)?),
        _ => s.extra.push(c.clone()),
    }
    Ok(())
}

fn parse_view(e: &Sexpr) -> Result<ViewRef, DocError> {
    let region = match e.child("region") {
        Some(r) => Some(Rect { min: point(r.arg(0))?, max: point(r.arg(1))? }),
        None => None,
    };
    let scale = e.child("scale").ok_or_else(|| bad("scale"))?;
    let ratio = |i| scale.arg(i).and_then(Sexpr::as_str).and_then(|v| v.parse::<u32>().ok()).filter(|v| *v > 0).ok_or_else(|| bad("scale"));
    Ok(ViewRef {
        uuid: get(e, "uuid")?.to_owned(),
        at: get_point(e, "at")?,
        region,
        layers: e.child("layers").ok_or_else(|| bad("layers"))?.args().iter().map(|a| layer(a.as_str().unwrap_or(""))).collect::<Result<_, _>>()?,
        appearance: get(e, "appearance")?.to_owned(),
        scale: Scale { paper: ratio(0)?, board: ratio(1)? },
    })
}

fn parse_text(e: &Sexpr) -> Result<TextItem, DocError> {
    let n = e.child("gr_text").or_else(|| e.child("gr_text_box")).ok_or_else(|| bad("text"))?;
    let mut t = TextItem::from_node(n).ok_or_else(|| bad("text"))?;
    t.style.keep_upright = get(e, "keep_upright")? == "yes";
    if !t.angle.is_finite() {
        return Err(bad("angle"));
    }
    Ok(t)
}

fn parse_anchor(e: &Sexpr, name: &str) -> Result<Option<Anchor>, DocError> {
    e.child_str(name).map(|a| Anchor::decode(a).ok_or_else(|| bad("anchor"))).transpose()
}

fn parse_annotation(e: &Sexpr) -> Result<Annotation, DocError> {
    Ok(match e.head() {
        Some("text") => Annotation::Text(parse_text(e)?),
        Some("dimension") => Annotation::Dimension(parse_dimension(e)?),
        Some("leader") => Annotation::Leader(Leader {
            uuid: get(e, "uuid")?.to_owned(),
            target: parse_anchor(e, "target")?,
            callout: parse_text(e.child("callout").ok_or_else(|| bad("callout"))?)?,
            last: get_point(e, "last")?,
        }),
        Some("barcode") => Annotation::Barcode(Barcode {
            uuid: get(e, "uuid")?.to_owned(),
            kind: BarcodeKind::from_name(get(e, "kind")?).ok_or_else(|| bad("kind"))?,
            content: get(e, "content")?.to_owned(),
            at: get_point(e, "at")?,
            angle: get_angle(e)?,
            layer: layer(get(e, "layer")?)?,
            module: get_len(e, "module")?,
            height: get_len(e, "height")?,
            quiet: get_len(e, "quiet")?,
            ecc: QrEcc::from_name(get(e, "ecc")?).ok_or_else(|| bad("ecc"))?,
            inverted: get(e, "inverted")? == "yes",
        }),
        _ => Annotation::RefPoint(SnapPoint {
            name: get(e, "name")?.to_owned(),
            pos: get_point(e, "at")?,
            color: e.child_str("color").map(str::to_owned),
        }),
    })
}

fn unit(name: &str) -> Result<LengthUnit, DocError> {
    UNITS.into_iter().find(|u| u.suffix() == name).ok_or_else(|| bad("unit"))
}

fn parse_dimension(e: &Sexpr) -> Result<Dimension, DocError> {
    let kind = get(e, "kind")?;
    let s = e.child("style").ok_or_else(|| bad("style"))?;
    let last = e.child("last").ok_or_else(|| bad("last"))?;
    Ok(Dimension {
        uuid: get(e, "uuid")?.to_owned(),
        kind: DIM_KINDS.iter().find(|(_, n)| *n == kind).ok_or_else(|| bad("kind"))?.0,
        layer: layer(get(e, "layer")?)?,
        a: parse_anchor(e, "a")?,
        b: parse_anchor(e, "b")?,
        c: parse_anchor(e, "c")?,
        reflex: get(e, "reflex")? == "yes",
        height: get_len(e, "height")?,
        last: [point(last.arg(0))?, point(last.arg(1))?],
        last_c: point(last.arg(2))?,
        style: DimStyle {
            unit: unit(get(s, "unit")?)?,
            precision: s.child_str("precision").map(|p| p.parse().map_err(|_| bad("precision"))).transpose()?,
            prefix: get(s, "prefix")?.to_owned(),
            suffix: get(s, "suffix")?.to_owned(),
            tolerance: parse_tolerance(get(s, "tolerance")?).ok_or_else(|| bad("tolerance"))?,
            second_unit: s.child_str("second_unit").map(unit).transpose()?,
            arrow: arrow_from_name(get(s, "arrow")?).ok_or_else(|| bad("arrow"))?,
            arrow_size: get_len(s, "arrow_size")?,
            text_size: get_len(s, "text_size")?,
            text_offset: get_len(s, "text_offset")?,
            text_orientation: orientation_from_name(get(s, "orientation")?).ok_or_else(|| bad("orientation"))?,
            ext_offset: get_len(s, "ext_offset")?,
        },
    })
}

fn parse_table(e: &Sexpr) -> Result<Table, DocError> {
    let mut t = e.child("table").and_then(Table::from_node).ok_or_else(|| bad("table"))?;
    t.source = TableSource::from_name(get(e, "source")?).ok_or_else(|| bad("source"))?;
    Ok(t)
}
