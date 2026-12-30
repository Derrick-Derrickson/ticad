//! Extended Gerber (RS-274X / X2) writer (ARCH_OUT_002).
//!
//! Units: mm, format 4.6 — so a coordinate's integer value is exactly the nanometre value.
//! A large layer is split into chunks of consecutive drawing items, each chunk is turned into
//! drawing operations in parallel, and the chunks are numbered and written in order, so the
//! bytes do not depend on the thread count (ARCH_OUT_001, ARCH_CORE_009).

use super::attrs::{
    write_aper_function_end, write_aper_function_start, write_file_attributes,
    write_object_attrs_end, write_object_attrs_start, ObjectAttrs, PinAttr,
};
use super::format::GerberFormat;
use super::settings::GerberSettings;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use ticad_geom::par::{par_items, NoCtx};
use ticad_model::annot::vars::{resolved_graphic, resolved_text};
use ticad_model::geom::{arc_points, pad_polygon};
use ticad_model::*;

/// Drawing items per parallel chunk. A fixed count, so the split depends only on the board.
const CHUNK: usize = 4096;

/// A primitive inside a Gerber `%AM` aperture macro, stored in local board-relative nanometres.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum MacroPrim {
    Circle { center: Point, dia: Nm },
    Outline { pts: Vec<Point> },
    Line { a: Point, b: Point, width: Nm },
}

/// Definition of a Gerber `%AM` aperture macro (deduplicated by exact nanometre geometry).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct MacroDef {
    pub prims: Vec<MacroPrim>,
}

/// Shape of a Gerber aperture: either a standard circle or a named aperture macro.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum AperShape {
    Circle(Nm),
    Macro(MacroDef),
}

/// An aperture of a layer: its shape and the `.AperFunction` it is defined with (none for an
/// untagged aperture). Two apertures of the same shape with different functions are distinct.
type Aper = (AperShape, Option<&'static str>);

/// One drawing operation of a layer, in drawing order. An aperture is named by its shape and
/// function until the layer is written; D codes are given out in order of first use.
pub(crate) enum Op {
    /// Stroke from `a` to `b` with aperture `w`.
    Line { a: Point, b: Point, w: Nm },
    /// Stroke through `pts` (at least two points) with aperture `w`.
    Polyline { pts: Vec<Point>, w: Nm },
    /// Flash of a circular aperture of diameter `dia`.
    Flash { c: Point, dia: Nm },
    /// Flash of an aperture macro centered at `c`.
    MacroFlash { c: Point, macro_def: MacroDef },
    /// Filled region (at least three points); selects no aperture.
    Region { pts: Vec<Point> },
    /// Aperture attribute `.AperFunction` for the apertures and regions that follow: `Some(function)`
    /// sets it, `None` deletes it. Selects no aperture itself.
    Function(Option<&'static str>),
    /// Copper-layer object attributes (`.N`, `.C`, `.P`) for the drawing operations that follow.
    ObjectAttrsStart(ObjectAttrs),
    /// Clear the copper-layer object attributes set by the matching `ObjectAttrsStart`.
    ObjectAttrsEnd(ObjectAttrs),
}

impl Op {
    /// The aperture shape this operation selects, if it selects one.
    fn aperture(&self) -> Option<AperShape> {
        match self {
            Op::Line { w, .. } | Op::Polyline { w, .. } => Some(AperShape::Circle((*w).max(1))),
            Op::Flash { dia, .. } => Some(AperShape::Circle((*dia).max(1))),
            Op::MacroFlash { macro_def, .. } => Some(AperShape::Macro(macro_def.clone())),
            Op::Region { .. }
            | Op::Function(_)
            | Op::ObjectAttrsStart(_)
            | Op::ObjectAttrsEnd(_) => None,
        }
    }
}

/// Writes one operation. `cur` is the D code selected so far in the file and `func` the
/// `.AperFunction` in force.
fn emit(
    op: &Op,
    codes: &BTreeMap<Aper, u32>,
    cur: &mut Option<u32>,
    func: &mut Option<&'static str>,
    x2: bool,
    fmt: &GerberFormat,
    s: &mut String,
) -> Result<(), String> {
    match op {
        Op::Function(f) => {
            *func = *f;
            return Ok(());
        }
        Op::ObjectAttrsStart(attrs) => {
            write_object_attrs_start(s, x2, attrs);
            return Ok(());
        }
        Op::ObjectAttrsEnd(attrs) => {
            write_object_attrs_end(s, x2, attrs);
            return Ok(());
        }
        _ => {}
    }
    if let Some(d) = op.aperture() {
        let c = codes[&(d, *func)];
        if *cur != Some(c) {
            let _ = writeln!(s, "D{c}*");
            *cur = Some(c);
        }
    }
    match op {
        Op::Line { a, b, .. } => {
            let _ = writeln!(s, "{}D02*\n{}D01*", fmt.fmt_xy(*a)?, fmt.fmt_xy(*b)?);
        }
        Op::Polyline { pts, .. } => {
            let _ = writeln!(s, "{}D02*", fmt.fmt_xy(pts[0])?);
            for p in &pts[1..] {
                let _ = writeln!(s, "{}D01*", fmt.fmt_xy(*p)?);
            }
        }
        Op::Flash { c, .. } | Op::MacroFlash { c, .. } => {
            let _ = writeln!(s, "{}D03*", fmt.fmt_xy(*c)?);
        }
        Op::Region { pts } => {
            if let Some(f) = func {
                write_aper_function_start(s, x2, f);
            }
            let start = fmt.fmt_xy(pts[0])?;
            let _ = writeln!(s, "G36*\n{start}D02*");
            for p in &pts[1..] {
                let _ = writeln!(s, "{}D01*", fmt.fmt_xy(*p)?);
            }
            let _ = writeln!(s, "{start}D01*\nG37*");
            if func.is_some() {
                write_aper_function_end(s, x2);
            }
        }
        Op::Function(_) | Op::ObjectAttrsStart(_) | Op::ObjectAttrsEnd(_) => {}
    }
    Ok(())
}

fn gerber_header(
    function: &str,
    polarity: &str,
    name: &str,
    x2: bool,
    fmt: &GerberFormat,
) -> String {
    let mut header = String::new();
    write_file_attributes(
        &mut header,
        x2,
        env!("CARGO_PKG_VERSION"),
        function,
        polarity,
        name,
    );
    header.push_str(&fmt.format_spec_directive());
    header.push_str(fmt.unit_directive());
    header.push_str("%LPD*%\nG01*\nG75*\n");
    header
}

fn polyline(out: &mut Vec<Op>, pts: Vec<Point>, w: Nm) {
    if pts.len() >= 2 {
        out.push(Op::Polyline { pts, w });
    }
}

fn region(out: &mut Vec<Op>, pts: Vec<Point>) {
    if pts.len() >= 3 {
        out.push(Op::Region { pts });
    }
}

fn graphic(out: &mut Vec<Op>, gr: &Graphic) {
    let w = gr.width.max(1);
    match &gr.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => out.push(Op::Line { a: *a, b: *b, w }),
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
            polyline(out, arc_points(*start, *mid, *end, 1000.0), w)
        }
        GraphicGeom::Simple(Shape::Circle { center, radius }) => {
            if gr.filled {
                out.push(Op::Flash {
                    c: *center,
                    dia: 2 * radius + gr.width,
                });
            } else {
                let n = 72;
                let pts: Vec<Point> = (0..=n)
                    .map(|i| {
                        let t = std::f64::consts::TAU * i as f64 / n as f64;
                        Point::new(
                            center.x + (*radius as f64 * t.cos()).round() as i64,
                            center.y + (*radius as f64 * t.sin()).round() as i64,
                        )
                    })
                    .collect();
                polyline(out, pts, w);
            }
        }
        GraphicGeom::Simple(Shape::Rect { a, b }) => {
            let c = [*a, Point::new(b.x, a.y), *b, Point::new(a.x, b.y), *a];
            if gr.filled {
                region(out, c[..4].to_vec());
            }
            if gr.width > 0 || !gr.filled {
                polyline(out, c.to_vec(), w);
            }
        }
        GraphicGeom::Poly(pts) => {
            if gr.filled {
                region(out, pts.clone());
            }
            if gr.width > 0 {
                let mut p = pts.clone();
                p.push(pts[0]);
                polyline(out, p, w);
            }
        }
        GraphicGeom::Text { item, .. } => text(out, item, Point::ZERO, 0.0),
    }
}

/// A text as the strokes of its model layout (a knockout is written as its ink for now).
fn text(out: &mut Vec<Op>, t: &ticad_model::annot::TextItem, parent_pos: Point, parent_angle: f64) {
    let l = t.layout(parent_pos, parent_angle);
    for s in l.strokes {
        if s.len() == 1 {
            out.push(Op::Flash { c: s[0], dia: l.pen });
        } else {
            polyline(out, s, l.pen);
        }
    }
}

/// The X2 `AperFunction` value of a pad's fabrication property (none for `None`, and for the
/// properties the Gerber specification has no value for).
fn fab_function(f: FabProperty) -> Option<&'static str> {
    match f {
        FabProperty::None | FabProperty::Mechanical | FabProperty::PressFit => None,
        FabProperty::Bga => Some("BGAPad,CuDef"),
        FabProperty::GlobalFiducial => Some("FiducialPad,Global"),
        FabProperty::LocalFiducial => Some("FiducialPad,Local"),
        FabProperty::TestPoint => Some("TestPad"),
        FabProperty::Heatsink => Some("HeatsinkPad"),
        FabProperty::Castellated => Some("CastellatedPad"),
    }
}

/// The copper layer whose shape a mask or paste opening follows: the outer copper of its side.
pub(crate) fn copper_of(l: LayerId) -> LayerId {
    match l {
        LayerId::F_MASK | LayerId::F_PASTE => LayerId::F_CU,
        LayerId::B_MASK | LayerId::B_PASTE => LayerId::B_CU,
        _ => l,
    }
}

fn is_axis_aligned(angle: f64) -> bool {
    let r = angle.rem_euclid(90.0);
    r < 1e-6 || (90.0 - r) < 1e-6
}

fn local_pad_polygon(p: &Pad) -> Vec<Point> {
    let mut local = p.clone();
    local.pos = Point::ZERO;
    pad_polygon(&local, 1000.0)
}

fn push_macro_graphic(prims: &mut Vec<MacroPrim>, gr: &Graphic, origin: Point) {
    let sub = |pt: Point| Point::new(pt.x - origin.x, pt.y - origin.y);
    let w = gr.width.max(1);
    match &gr.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => prims.push(MacroPrim::Line {
            a: sub(*a),
            b: sub(*b),
            width: w,
        }),
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
            let pts = arc_points(*start, *mid, *end, 1000.0);
            for pair in pts.windows(2) {
                prims.push(MacroPrim::Line {
                    a: sub(pair[0]),
                    b: sub(pair[1]),
                    width: w,
                });
            }
        }
        GraphicGeom::Simple(Shape::Circle { center, radius }) => {
            if gr.filled {
                prims.push(MacroPrim::Circle {
                    center: sub(*center),
                    dia: 2 * radius + gr.width,
                });
            } else {
                let n = 72;
                let pts: Vec<Point> = (0..=n)
                    .map(|i| {
                        let t = std::f64::consts::TAU * i as f64 / n as f64;
                        Point::new(
                            center.x - origin.x + (*radius as f64 * t.cos()).round() as i64,
                            center.y - origin.y + (*radius as f64 * t.sin()).round() as i64,
                        )
                    })
                    .collect();
                for pair in pts.windows(2) {
                    prims.push(MacroPrim::Line {
                        a: pair[0],
                        b: pair[1],
                        width: w,
                    });
                }
            }
        }
        GraphicGeom::Simple(Shape::Rect { a, b }) => {
            let c = [sub(*a), sub(Point::new(b.x, a.y)), sub(*b), sub(Point::new(a.x, b.y))];
            if gr.filled {
                prims.push(MacroPrim::Outline { pts: c.to_vec() });
            }
            if gr.width > 0 || !gr.filled {
                for i in 0..4 {
                    prims.push(MacroPrim::Line {
                        a: c[i],
                        b: c[(i + 1) % 4],
                        width: w,
                    });
                }
            }
        }
        GraphicGeom::Poly(pts) => {
            let local: Vec<Point> = pts.iter().map(|pt| sub(*pt)).collect();
            if gr.filled && local.len() >= 3 {
                prims.push(MacroPrim::Outline { pts: local.clone() });
            }
            if gr.width > 0 && local.len() >= 2 {
                for i in 0..local.len() {
                    prims.push(MacroPrim::Line {
                        a: local[i],
                        b: local[(i + 1) % local.len()],
                        width: w,
                    });
                }
            }
        }
        GraphicGeom::Text { .. } => {}
    }
}

fn format_macro(name: &str, def: &MacroDef, fmt: &GerberFormat) -> String {
    let mut s = format!("%AM{name}*\n");
    for prim in &def.prims {
        match prim {
            MacroPrim::Circle { center, dia } => {
                let _ = writeln!(
                    s,
                    "1,1,{},{},{}*",
                    fmt.fmt_nm_dim(*dia),
                    fmt.fmt_nm_dim(center.x),
                    fmt.fmt_nm_dim(-center.y),
                );
            }
            MacroPrim::Outline { pts } if pts.len() >= 3 => {
                let _ = write!(s, "4,1,{},", pts.len());
                for pt in pts {
                    let _ = write!(s, "{},{},", fmt.fmt_nm_dim(pt.x), fmt.fmt_nm_dim(-pt.y));
                }
                let _ = writeln!(
                    s,
                    "{},{},0*",
                    fmt.fmt_nm_dim(pts[0].x),
                    fmt.fmt_nm_dim(-pts[0].y),
                );
            }
            MacroPrim::Line { a, b, width } => {
                if a == b {
                    let _ = writeln!(
                        s,
                        "1,1,{},{},{}*",
                        fmt.fmt_nm_dim(*width),
                        fmt.fmt_nm_dim(a.x),
                        fmt.fmt_nm_dim(-a.y),
                    );
                } else {
                    let _ = writeln!(
                        s,
                        "20,1,{},{},{},{},{},0*",
                        fmt.fmt_nm_dim(*width),
                        fmt.fmt_nm_dim(a.x),
                        fmt.fmt_nm_dim(-a.y),
                        fmt.fmt_nm_dim(b.x),
                        fmt.fmt_nm_dim(-b.y),
                    );
                    let _ = writeln!(
                        s,
                        "1,1,{},{},{}*",
                        fmt.fmt_nm_dim(*width),
                        fmt.fmt_nm_dim(a.x),
                        fmt.fmt_nm_dim(-a.y),
                    );
                    let _ = writeln!(
                        s,
                        "1,1,{},{},{}*",
                        fmt.fmt_nm_dim(*width),
                        fmt.fmt_nm_dim(b.x),
                        fmt.fmt_nm_dim(-b.y),
                    );
                }
            }
            MacroPrim::Outline { .. } => {}
        }
    }
    s.push_str("%\n");
    s
}

fn pad(out: &mut Vec<Op>, p: &Pad, aperture_macros: bool) {
    match &p.shape {
        PadShape::Circle => out.push(Op::Flash {
            c: p.pos,
            dia: p.size.0,
        }),
        PadShape::Oval => {
            let (w, h) = p.size;
            let r = w.min(h) / 2;
            let half = Point::new(w / 2 - r, h / 2 - r).rotated(p.angle);
            out.push(Op::Line {
                a: p.pos - half,
                b: p.pos + half,
                w: 2 * r,
            });
        }
        PadShape::Rect if is_axis_aligned(p.angle) => {
            region(out, pad_polygon(p, 1000.0));
        }
        PadShape::Custom { anchor_circle, prims } if aperture_macros => {
            let mut macro_prims = Vec::new();
            if *anchor_circle {
                macro_prims.push(MacroPrim::Circle {
                    center: Point::ZERO,
                    dia: p.size.0,
                });
            } else {
                let pts = local_pad_polygon(p);
                if pts.len() >= 3 {
                    macro_prims.push(MacroPrim::Outline { pts });
                }
            }
            for pr in prims {
                let mut pr = pr.clone();
                if matches!(pr.geom, GraphicGeom::Poly(_)) {
                    pr.filled = true;
                }
                push_macro_graphic(&mut macro_prims, &pr, p.pos);
            }
            out.push(Op::MacroFlash {
                c: p.pos,
                macro_def: MacroDef { prims: macro_prims },
            });
        }
        PadShape::Rect
        | PadShape::RoundRect { .. }
        | PadShape::RoundRectAbs { .. }
        | PadShape::Trapezoid { .. }
        | PadShape::ChamferedRect { .. }
            if aperture_macros =>
        {
            let pts = local_pad_polygon(p);
            if pts.len() >= 3 {
                out.push(Op::MacroFlash {
                    c: p.pos,
                    macro_def: MacroDef {
                        prims: vec![MacroPrim::Outline { pts }],
                    },
                });
            }
        }
        _ => {
            region(out, pad_polygon(p, 1000.0));
            if let PadShape::Custom { prims, .. } = &p.shape {
                for pr in prims {
                    let mut pr = pr.clone();
                    if matches!(pr.geom, GraphicGeom::Poly(_)) {
                        pr.filled = true;
                    }
                    graphic(out, &pr);
                }
            }
        }
    }
}

/// Resolved mask and paste expansions (in nm) on front (index 0) and back (index 1) for a pad.
pub(crate) struct PadOpenings {
    mask: [Option<Nm>; 2],
    paste: [Option<Nm>; 2],
}

/// A board item that may be drawn on some layer, in the order the Gerber writer draws them.
pub(crate) enum Work<'a> {
    Zone(LayerId, NetId, &'a [Point]),
    /// Graphics and texts carry their variables resolved (`annot::vars`).
    Graphic(Cow<'a, Graphic>),
    Text(Cow<'a, ticad_model::annot::TextItem>, LayerId),
    /// A copper barcode or QR code (board or footprint) with its layout in board coordinates. It
    /// is plotted from the same cells the copper index uses (REQ_OUT_126).
    Barcode(ticad_model::annot::BarcodeLayout),
    /// A pad with its resolved mask and paste expansions from `ticad_rules::openings` and item ref.
    Pad(&'a Pad, PadOpenings, ticad_geom::ItemRef),
    Track(&'a Track),
    /// A via and its position in `Board::vias`, which indexes the per-mask-layer openings.
    Via(&'a Via, usize),
}

pub(crate) fn work_items(b: &Board) -> Vec<Work<'_>> {
    let mut w = Vec::new();
    for z in &b.zones {
        for (zl, pts) in z.fills.iter() {
            w.push(Work::Zone(*zl, z.net, pts));
        }
    }
    w.extend(
        b.graphics
            .iter()
            .map(|g| Work::Graphic(resolved_graphic(b, None, g))),
    );
    w.extend(b.texts.iter().map(|t| {
        let t = resolved_text(b, None, t);
        let layer = t.layer;
        Work::Text(t, layer)
    }));
    w.extend(
        b.barcodes
            .iter()
            .filter(|c| c.layer.is_copper())
            .filter_map(|c| c.layout_in(b, None).ok())
            .map(Work::Barcode),
    );
    let res = ticad_rules::Resolver::new(b);
    let stored = ticad_rules::stored::stored_rules(b);
    for (fi, f) in b.footprints.iter().enumerate() {
        w.extend(
            f.board_graphics()
                .map(|(_, g)| Work::Graphic(resolved_graphic(b, Some(f), g))),
        );
        w.extend(f.pads.iter().enumerate().map(|(pi, p)| {
            let item = ticad_geom::ItemRef::Pad {
                fp: fi as u32,
                pad: pi as u32,
            };
            Work::Pad(
                p,
                PadOpenings {
                    mask: [
                        res.mask_expansion_for(b, item, ticad_rules::Side::Top, &stored),
                        res.mask_expansion_for(b, item, ticad_rules::Side::Bottom, &stored),
                    ],
                    paste: [
                        res.paste_expansion_for(b, item, ticad_rules::Side::Top),
                        res.paste_expansion_for(b, item, ticad_rules::Side::Bottom),
                    ],
                },
                item,
            )
        }));
        w.extend(
            f.barcodes
                .iter()
                .filter(|c| c.layer.is_copper())
                .filter_map(|c| c.layout_in(b, Some(f)).ok())
                .map(Work::Barcode),
        );
    }
    w.extend(b.tracks.iter().map(Work::Track));
    w.extend(b.vias.iter().enumerate().map(|(i, v)| Work::Via(v, i)));
    w
}

fn net_attr(b: &Board, net: NetId) -> Option<String> {
    let name = b.net_name(net);
    (!name.is_empty()).then(|| name.to_string())
}

fn with_object_attrs(out: &mut Vec<Op>, attrs: Option<ObjectAttrs>, f: impl FnOnce(&mut Vec<Op>)) {
    if let Some(attrs) = attrs.filter(|a| !a.is_empty()) {
        out.push(Op::ObjectAttrsStart(attrs.clone()));
        f(out);
        out.push(Op::ObjectAttrsEnd(attrs));
    } else {
        f(out);
    }
}

/// Drawing operations of one work item on layer `l`. `openings` holds the mask openings of the
/// vias of a mask layer (see `via_mask_openings`; empty on other layers).
pub(crate) fn work_ops(
    w: &Work,
    b: &Board,
    conn: Option<&ticad_conn::Connectivity>,
    l: LayerId,
    openings: &[Option<Nm>],
    settings: &GerberSettings,
    out: &mut Vec<Op>,
) {
    let emit_net_attrs = settings.net_attributes && l.is_copper();
    match w {
        Work::Zone(zl, net, pts) => {
            if *zl == l {
                let attrs = emit_net_attrs.then(|| ObjectAttrs {
                    net: net_attr(b, *net),
                    component: None,
                    pin: None,
                });
                with_object_attrs(out, attrs, |out| region(out, pts.to_vec()));
            }
        }
        Work::Graphic(gr) => {
            if gr.layer == l {
                graphic(out, gr);
            }
        }
        Work::Text(t, tl) => {
            if *tl == l {
                text(out, t, Point::ZERO, 0.0);
            }
        }
        Work::Barcode(bl) => {
            if bl.layer == l {
                for cell in &bl.cells {
                    region(out, cell.clone());
                }
            }
        }
        Work::Pad(p, op, item) => {
            if p.kind == PadKind::NpThruHole && !super::options::include_npth_on(settings, l) {
                return;
            }
            // Mask and paste openings follow the resolved expansions from `ticad_rules::openings`.
            let back = matches!(l, LayerId::B_MASK | LayerId::B_PASTE) as usize;
            let cu = copper_of(l);
            let p: Cow<Pad> = match l {
                LayerId::F_MASK | LayerId::B_MASK => match op.mask[back] {
                    Some(exp) => match ticad_rules::openings::grow_pad_checked(p, cu, exp) {
                        Some(g) => g,
                        None => return,
                    },
                    None => return,
                },
                LayerId::F_PASTE | LayerId::B_PASTE => match op.paste[back] {
                    Some(exp) => match ticad_rules::openings::grow_pad_checked(p, cu, exp) {
                        Some(g) => g,
                        None => return,
                    },
                    None => return,
                },
                _ => Cow::Borrowed(p),
            };
            let draw = if l.is_copper() {
                ticad_conn::copper_on(b, *item, l, conn)
            } else {
                p.layers.contains(l)
            };
            if draw {
                // The pad functions are copper-layer aperture functions (as KiCad writes them).
                let function = if l.is_copper() {
                    fab_function(p.fab_property)
                } else {
                    None
                };
                let attrs = emit_net_attrs.then(|| {
                    let refdes = match *item {
                        ticad_geom::ItemRef::Pad { fp, .. } => {
                            let i = fp as usize;
                            (i < b.footprints.len())
                                .then(|| b.footprints[i].reference.clone())
                                .filter(|r| !r.is_empty())
                        }
                        _ => None,
                    };
                    let pin = refdes.as_ref().map(|r| PinAttr {
                        refdes: r.clone(),
                        number: p.number.clone(),
                        function: p.pin_function.clone().filter(|s| !s.is_empty()),
                    });
                    ObjectAttrs {
                        net: net_attr(b, p.net),
                        component: refdes,
                        pin,
                    }
                });
                with_object_attrs(out, attrs, |out| {
                    if let Some(f) = function {
                        out.push(Op::Function(Some(f)));
                    }
                    pad(out, &p, settings.aperture_macros);
                    if function.is_some() {
                        out.push(Op::Function(None));
                    }
                });
            }
        }
        Work::Track(t) => {
            if l.is_copper() && t.layer == l {
                let attrs = emit_net_attrs.then(|| ObjectAttrs {
                    net: net_attr(b, t.net),
                    component: None,
                    pin: None,
                });
                with_object_attrs(out, attrs, |out| match t.geom {
                    TrackGeom::Segment { a, b: e } => out.push(Op::Line { a, b: e, w: t.width }),
                    TrackGeom::Arc { start, mid, end } => {
                        polyline(out, arc_points(start, mid, end, 1000.0), t.width)
                    }
                });
            }
        }
        Work::Via(v, i) => {
            if !super::options::include_vias_on(settings, l) {
                return;
            }
            if l.is_copper() {
                if ticad_conn::copper_on(b, ticad_geom::ItemRef::Via(*i as u32), l, conn) {
                    let attrs = emit_net_attrs.then(|| ObjectAttrs {
                        net: net_attr(b, v.net),
                        component: None,
                        pin: None,
                    });
                    with_object_attrs(out, attrs, |out| {
                        out.push(Op::Flash {
                            c: v.pos,
                            dia: v.size_on(l),
                        });
                    });
                }
            } else if let Some(Some(dia)) = openings.get(*i) {
                out.push(Op::Flash {
                    c: v.pos,
                    dia: *dia,
                });
            }
        }
    }
}

/// Board fabrication parameters as Gerber comment lines (`G04 ticad fab <key>=<value>*`) for the
/// outline file. An unset parameter writes nothing.
fn fab_attributes(b: &Board) -> String {
    use ticad_model::fab::{self, EdgeConnector};
    use ticad_model::region;
    fn clean(v: &str) -> String {
        v.chars()
            .map(|c| {
                if c.is_whitespace() || c == '*' || c == '%' {
                    '_'
                } else {
                    c
                }
            })
            .collect()
    }
    let yn = |v: bool| if v { "yes" } else { "no" };
    let p = &b.fab;
    let mut s = String::new();
    let mut put = |key: &str, value: Option<&str>| {
        if let Some(v) = value {
            let _ = writeln!(s, "G04 ticad fab {key}={}*", clean(v));
        }
    };
    put("surface_finish", fab::surface_finish(b));
    put("mask_colour", fab::mask_colour(b));
    put("legend_colour", fab::legend_colour(b));
    put("plated_edge", p.plated_edge.map(yn));
    put("castellation", p.castellation.map(yn));
    put("press_fit", p.press_fit.map(yn));
    put(
        "edge_connector",
        p.edge_connector.as_ref().map(|c| match c {
            EdgeConnector::Plain => "yes",
            EdgeConnector::Bevelled { .. } => "bevelled",
        }),
    );
    let angle = match p.edge_connector {
        Some(EdgeConnector::Bevelled { angle_deg: Some(d) }) => Some(d.to_string()),
        _ => None,
    };
    put("edge_bevel_deg", angle.as_deref());
    // Board regions (REQ_BRD_023): one line per region, with the flex layer types of its stack.
    for r in &b.regions {
        let _ = write!(
            s,
            "G04 ticad region {} kind={}",
            clean(&r.name),
            r.kind.as_str()
        );
        let flex: Vec<&str> = r
            .stack
            .layers
            .iter()
            .filter(|l| region::is_flex_kind(l.kind))
            .map(|l| region::kind_str(l.kind))
            .collect();
        if !flex.is_empty() {
            let _ = write!(s, " flex_layers={}", flex.join(","));
        }
        s.push_str("*\n");
    }
    s
}

/// Gerber for one layer, from the board's work list.
pub(crate) fn layer_gerber(b: &Board, work: &[Work], l: LayerId, name: &str) -> String {
    layers_gerber(b, work, &[l], name)
}

pub(crate) fn fab_conn(b: &Board) -> Option<ticad_conn::Connectivity> {
    ticad_conn::any_unused_pad_removal(b).then(|| {
        let idx = ticad_geom::CopperIndex::build(b);
        ticad_conn::compute(b, &idx)
    })
}

/// Fallible [`layers_gerber`] using default settings.
pub(crate) fn try_layers_gerber(
    b: &Board,
    work: &[Work],
    layers: &[LayerId],
    name: &str,
) -> Result<String, String> {
    let conn = layers
        .iter()
        .any(|l| l.is_copper())
        .then(|| fab_conn(b))
        .flatten();
    try_layers_gerber_with_conn(b, work, layers, name, conn.as_ref())
}

/// Gerber combining an ordered list of board layers into one file.
///
/// Layers are drawn in slice order; within each layer, items are drawn in `work` order.
/// When `layers` has one element, header attributes and output bytes match [`layer_gerber`]
/// identically.
pub(crate) fn layers_gerber(b: &Board, work: &[Work], layers: &[LayerId], name: &str) -> String {
    try_layers_gerber(b, work, layers, name).unwrap_or_else(|e| panic!("{e}"))
}

/// Fallible [`layers_gerber`] using a precomputed [`ticad_conn::Connectivity`] and default settings.
pub(crate) fn try_layers_gerber_with_conn(
    b: &Board,
    work: &[Work],
    layers: &[LayerId],
    name: &str,
    conn: Option<&ticad_conn::Connectivity>,
) -> Result<String, String> {
    layers_gerber_with_settings(b, work, layers, name, conn, &GerberSettings::default())
}

/// [`layers_gerber`] using a precomputed [`ticad_conn::Connectivity`] and [`GerberSettings`].
pub(crate) fn layers_gerber_with_settings(
    b: &Board,
    work: &[Work],
    layers: &[LayerId],
    name: &str,
    conn: Option<&ticad_conn::Connectivity>,
    settings: &GerberSettings,
) -> Result<String, String> {
    // Review markup is not manufacturing data: no file plots it, even when asked (REQ_RUL_202).
    let layers: Vec<LayerId> = layers.iter().copied().filter(|&l| !b.is_review_markup(l)).collect();
    let layers = layers.as_slice();
    let fmt = GerberFormat::from_settings(settings)?;
    let stack = b.copper_stack();
    let layer_fn = |l: LayerId| -> String {
        if l.is_copper() {
            let i = stack.iter().position(|x| *x == l).unwrap_or(0) + 1;
            format!(
                "Copper,L{i},{}",
                if l == LayerId::F_CU {
                    "Top"
                } else if l == LayerId::B_CU {
                    "Bot"
                } else {
                    "Inr"
                }
            )
        } else {
            match l {
                LayerId::F_MASK => "Soldermask,Top".into(),
                LayerId::B_MASK => "Soldermask,Bot".into(),
                LayerId::F_SILKS => "Legend,Top".into(),
                LayerId::B_SILKS => "Legend,Bot".into(),
                LayerId::F_PASTE => "Paste,Top".into(),
                LayerId::B_PASTE => "Paste,Bot".into(),
                LayerId::EDGE_CUTS => "Profile,NP".into(),
                LayerId::F_FAB => "AssemblyDrawing,Top".into(),
                LayerId::B_FAB => "AssemblyDrawing,Bot".into(),
                LayerId::DWGS_USER => "OtherDrawing,Comment".into(),
                _ => "Other,User".into(),
            }
        }
    };
    let (function, polarity) = match layers.first().copied() {
        Some(l) => {
            let pol = if matches!(l, LayerId::F_MASK | LayerId::B_MASK) {
                "Negative"
            } else {
                "Positive"
            };
            (layer_fn(l), pol)
        }
        None => ("Other,User".to_string(), "Positive"),
    };

    // 1. Each layer's chunks become drawing operations in parallel, preserving layer then chunk order.
    let chunks: Vec<&[Work]> = work.chunks(CHUNK).collect();
    let mut ops: Vec<Vec<Op>> = Vec::new();
    for &l in layers {
        let openings = if matches!(l, LayerId::F_MASK | LayerId::B_MASK) {
            super::options::via_mask_openings(b, l, settings)
        } else {
            Vec::new()
        };
        let legend_mask = if settings.subtract_mask_from_legend
            && matches!(l, LayerId::F_SILKS | LayerId::B_SILKS)
        {
            let mask = super::options::legend_mask_openings(b, l, settings);
            (!mask.is_empty()).then_some(mask)
        } else {
            None
        };
        let layer_ops: Vec<Vec<Op>> = par_items(&chunks, &NoCtx, |_, c, _| {
            let mut out = Vec::new();
            for w in c.iter() {
                work_ops(w, b, conn, l, &openings, settings, &mut out);
            }
            if let Some(mask) = &legend_mask {
                super::options::subtract_mask_from_ops(out, mask)
            } else {
                out
            }
        })
        .expect("no cancellation");
        ops.extend(layer_ops);
    }

    // 2. Apertures get D codes in order of first use over the whole file (serial, cheap). An
    // aperture is keyed by its size and the `.AperFunction` in force when it is selected.
    let mut codes: BTreeMap<Aper, u32> = BTreeMap::new();
    let mut next_d = 10u32;
    let mut func: Option<&'static str> = None;
    for op in ops.iter().flatten() {
        if let Op::Function(f) = op {
            func = *f;
        } else if let Some(d) = op.aperture()
            && let std::collections::btree_map::Entry::Vacant(e) = codes.entry((d, func))
        {
            e.insert(next_d);
            next_d += 1;
        }
    }
    // The aperture and function a chunk starts with are the last ones in force before it.
    let mut entry = Vec::with_capacity(ops.len());
    let mut cur: Option<u32> = None;
    let mut func: Option<&'static str> = None;
    for chunk in &ops {
        entry.push((cur, func));
        for op in chunk {
            if let Op::Function(f) = op {
                func = *f;
            } else if let Some(d) = op.aperture() {
                cur = Some(codes[&(d, func)]);
            }
        }
    }

    // 3. Each chunk is serialised to text in parallel; the texts are joined in chunk order.
    let idx: Vec<usize> = (0..ops.len()).collect();
    let bodies: Vec<String> = par_items(&idx, &NoCtx, |_, &i, _| {
        let (mut cur, mut func) = entry[i];
        let mut s = String::new();
        for op in &ops[i] {
            emit(op, &codes, &mut cur, &mut func, settings.x2, &fmt, &mut s)?;
        }
        Ok::<_, String>(s)
    })
    .expect("no cancellation")
    .into_iter()
    .collect::<Result<Vec<_>, String>>()?;

    let mut s = gerber_header(&function, polarity, name, settings.x2, &fmt);
    if layers.first() == Some(&LayerId::EDGE_CUTS) {
        s.push_str(&fab_attributes(b));
    }
    // An aperture with a function is defined between `%TA` and `%TD`, which set the attribute
    // of that definition only. Aperture macros are emitted before their `%ADD` definitions.
    for ((shape, f), d) in &codes {
        if let AperShape::Macro(def) = shape {
            let macro_name = format!("M{d}");
            s.push_str(&format_macro(&macro_name, def, &fmt));
        }
        if let Some(f) = f {
            write_aper_function_start(&mut s, settings.x2, f);
        }
        match shape {
            AperShape::Circle(dia) => {
                let _ = writeln!(s, "%ADD{d}C,{}*%", fmt.fmt_nm_dim(*dia));
            }
            AperShape::Macro(_) => {
                let _ = writeln!(s, "%ADD{d}M{d}*%");
            }
        }
        if f.is_some() {
            write_aper_function_end(&mut s, settings.x2);
        }
    }
    for body in &bodies {
        s.push_str(body);
    }
    s.push_str("M02*\n");
    Ok(s)
}

/// Gerber for one board layer, returning an error if any coordinate overflows the default 4.6 mm format.
pub fn try_gerber_layer(b: &Board, l: LayerId, name: &str) -> Result<String, String> {
    try_layers_gerber(b, &work_items(b), &[l], name)
}

/// Gerber combining an ordered list of board layers into one file (REQ_OUT_010), returning an
/// error if any coordinate overflows the default 4.6 mm format.
pub fn try_gerber_layers(b: &Board, layers: &[LayerId], name: &str) -> Result<String, String> {
    try_layers_gerber(b, &work_items(b), layers, name)
}

/// Gerber for one board layer.
///
/// # Panics
/// Panics if any coordinate overflows the default 4.6 mm format (>= 10 m). Use [`try_gerber_layer`]
/// to handle overflow as an error.
pub fn gerber_layer(b: &Board, l: LayerId, name: &str) -> String {
    layer_gerber(b, &work_items(b), l, name)
}

/// Gerber combining an ordered list of board layers into one file (REQ_OUT_010).
///
/// # Panics
/// Panics if any coordinate overflows the default 4.6 mm format (>= 10 m). Use [`try_gerber_layers`]
/// to handle overflow as an error.
pub fn gerber_layers(b: &Board, layers: &[LayerId], name: &str) -> String {
    layers_gerber(b, &work_items(b), layers, name)
}

/// Write a pre-built list of [`Op`]s as a single Gerber X2 file using the standard 4.6 mm writer.
pub(crate) fn write_ops_gerber(
    ops: &[Op],
    function: &str,
    polarity: &str,
    name: &str,
    settings: &GerberSettings,
) -> Result<String, String> {
    let fmt = GerberFormat::from_settings(settings)?;
    let mut codes: BTreeMap<Aper, u32> = BTreeMap::new();
    let mut next_d = 10u32;
    let mut func: Option<&'static str> = None;
    for op in ops {
        if let Op::Function(f) = op {
            func = *f;
        } else if let Some(d) = op.aperture()
            && let std::collections::btree_map::Entry::Vacant(e) = codes.entry((d, func))
        {
            e.insert(next_d);
            next_d += 1;
        }
    }
    let mut cur: Option<u32> = None;
    let mut func: Option<&'static str> = None;
    let mut body = String::new();
    for op in ops {
        emit(op, &codes, &mut cur, &mut func, settings.x2, &fmt, &mut body)?;
    }

    let mut s = gerber_header(function, polarity, name, settings.x2, &fmt);
    for ((shape, f), d) in &codes {
        if let AperShape::Macro(def) = shape {
            let macro_name = format!("M{d}");
            s.push_str(&format_macro(&macro_name, def, &fmt));
        }
        if let Some(f) = f {
            write_aper_function_start(&mut s, settings.x2, f);
        }
        match shape {
            AperShape::Circle(dia) => {
                let _ = writeln!(s, "%ADD{d}C,{}*%", fmt.fmt_nm_dim(*dia));
            }
            AperShape::Macro(_) => {
                let _ = writeln!(s, "%ADD{d}M{d}*%");
            }
        }
        if f.is_some() {
            write_aper_function_end(&mut s, settings.x2);
        }
    }
    s.push_str(&body);
    s.push_str("M02*\n");
    Ok(s)
}

#[cfg(test)]
mod grow_tests {
    use super::*;
    use std::borrow::Cow;
    use ticad_model::padstack::{LayerShape, Padstack, PadstackMode};
    use ticad_rules::openings::{grow_pad_checked, grow_prim, grow_shape};

    const MM: Nm = 1_000_000;

    fn square_pad(shape: PadShape, size: (Nm, Nm)) -> Pad {
        Pad {
            mask_paste: Default::default(),
            number: "1".into(),
            kind: PadKind::Smd,
            shape,
            pos: Point::new(0, 0),
            angle: 0.0,
            size,
            drill: None,
            layers: LayerSet::EMPTY,
            net: NetId(1),
            clearance: None,
            mask_margin: None,
            unused: UnusedLayers::default(),
            padstack: Default::default(),
            zone_connect: None,
            thermal_gap: None,
            thermal_bridge_width: None,
            thermal_bridge_angle: None,
            pin_function: None,
            pin_type: None,
            pad_to_die: None,
            pad_to_die_delay: None,
            fab_property: Default::default(),
            uuid: "p".into(),
        }
    }

    fn grow_pad<'a>(p: &'a Pad, layer: LayerId, d: Nm) -> Cow<'a, Pad> {
        grow_pad_checked(p, layer, d).expect("non-empty pad in test")
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn rounded_corner_keeps_its_radius_plus_the_margin() {
        let (shape, size) = grow_shape(&PadShape::RoundRect { rratio: 0.125 }, (2 * MM, MM), MM / 10);
        assert_eq!(size, (2_200_000, 1_200_000));
        let PadShape::RoundRect { rratio } = shape else { panic!("shape kept") };
        assert!(close(rratio, 0.225 / 1.2), "{rratio}");
    }

    #[test]
    fn sharp_corners_stay_sharp_and_absolute_radius_grows() {
        let (shape, size) = grow_shape(&PadShape::Rect, (MM, MM), MM / 10);
        assert_eq!((shape, size), (PadShape::Rect, (1_200_000, 1_200_000)));
        let (shape, _) = grow_shape(&PadShape::RoundRectAbs { radius: 100_000 }, (MM, MM), 50_000);
        assert_eq!(shape, PadShape::RoundRectAbs { radius: 150_000 });
        let (shape, _) = grow_shape(&PadShape::RoundRectAbs { radius: 100_000 }, (MM, MM), -200_000);
        assert_eq!(shape, PadShape::RoundRectAbs { radius: 0 }, "a shrink below zero is sharp");
    }

    #[test]
    fn chamfer_leg_grows_by_the_offset_of_its_cut() {
        let (shape, size) = grow_shape(&PadShape::ChamferedRect { rratio: 0.0, chamfer_ratio: 0.2, corners: 15 }, (MM, MM), MM / 10);
        assert_eq!(size, (1_200_000, 1_200_000));
        let PadShape::ChamferedRect { rratio, chamfer_ratio, corners } = shape else { panic!("shape kept") };
        assert_eq!((rratio, corners), (0.0, 15));
        let leg = 200_000.0 + 100_000.0 * (2.0 - std::f64::consts::SQRT_2);
        assert!(close(chamfer_ratio, leg / 1.2e6), "{chamfer_ratio}");
    }

    #[test]
    fn custom_outline_and_polygon_grow_as_their_offset() {
        let outline = |geom: GraphicGeom, width: Nm, filled: bool| Graphic {
            geom,
            layer: LayerId::F_CU,
            width,
            filled,
            net: NetId::NONE,
            uuid: "g".into(),
        };
        let seg = outline(GraphicGeom::Simple(Shape::Segment { a: Point::new(0, 0), b: Point::new(MM, 0) }), 200_000, false);
        let g = grow_prim(&seg, 100_000);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].width, 400_000);
        let rect = outline(GraphicGeom::Simple(Shape::Rect { a: Point::new(0, 0), b: Point::new(MM, MM) }), 0, true);
        let g = grow_prim(&rect, 100_000);
        assert!(!g.is_empty());
        let pts: Vec<Point> = g.iter().flat_map(|x| match &x.geom {
            GraphicGeom::Poly(p) => p.clone(),
            _ => vec![],
        }).collect();
        let minx = pts.iter().map(|p| p.x).min().unwrap();
        let maxy = pts.iter().map(|p| p.y).max().unwrap();
        assert_eq!((minx, maxy), (-100_000, MM + 100_000));
        let circle = outline(GraphicGeom::Simple(Shape::Circle { center: Point::new(0, 0), radius: 500_000 }), 0, true);
        match &grow_prim(&circle, 100_000)[0].geom {
            GraphicGeom::Simple(Shape::Circle { radius, .. }) => assert_eq!(*radius, 600_000),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn custom_pad_outline_grows_in_the_shape_and_its_primitives() {
        let prim = Graphic {
            geom: GraphicGeom::Simple(Shape::Segment { a: Point::new(0, 0), b: Point::new(MM, 0) }),
            layer: LayerId::F_CU,
            width: 200_000,
            filled: false,
            net: NetId::NONE,
            uuid: "g".into(),
        };
        let pad = square_pad(PadShape::Custom { anchor_circle: false, prims: vec![prim] }, (MM, MM));
        let grown = grow_pad(&pad, LayerId::F_MASK, MM / 10);
        assert_eq!(grown.size, (1_200_000, 1_200_000), "the anchor grows");
        let PadShape::Custom { prims, .. } = &grown.shape else { panic!("custom kept") };
        assert_eq!(prims[0].width, 400_000, "the primitive grows too");
    }

    #[test]
    fn mask_and_paste_follow_the_shape_of_their_copper_layer() {
        let mut pad = square_pad(PadShape::Rect, (MM, MM));
        pad.padstack = Padstack {
            uuid: String::new(),
            mode: PadstackMode::Custom,
            layers: vec![(LayerId::F_CU, LayerShape { shape: PadShape::Circle, size: (2 * MM, 2 * MM) })],
            extra: vec![],
            back_drill: Default::default(),
            post_machining: vec![],
            protection: Default::default(),
            test_point: None,
            library: String::new(),
            applied: String::new(),
            slot: None,
            sizing: Default::default(),
        };
        let front = grow_pad(&pad, copper_of(LayerId::F_MASK), 0);
        assert_eq!((front.shape.clone(), front.size), (PadShape::Circle, (2 * MM, 2 * MM)));
        let grown = grow_pad(&pad, copper_of(LayerId::F_PASTE), MM / 10);
        assert_eq!((grown.shape.clone(), grown.size), (PadShape::Circle, (2_200_000, 2_200_000)));
        let back = grow_pad(&pad, copper_of(LayerId::B_MASK), 0);
        assert_eq!((back.shape.clone(), back.size), (PadShape::Rect, (MM, MM)));
    }
}

#[cfg(test)]
mod barcode_plot_tests {
    use super::*;
    use crate::gerber::gerber_layer;
    use ticad_geom::prim::Prim;
    use ticad_geom::{CopperIndex, ItemRef};
    use ticad_model::annot::{Barcode, BarcodeKind};

    fn board(inverted: bool) -> Board {
        let mut b = Board::new();
        b.layers.push(LayerDef { id: LayerId::F_CU, kind: "signal".into(), user_name: None, function: None });
        b.barcodes.push(Barcode {
            uuid: "bc".into(),
            kind: BarcodeKind::QrCode,
            content: "SN-1".into(),
            layer: LayerId::F_CU,
            inverted,
            ..Default::default()
        });
        b
    }

    fn plotted(b: &Board) -> Vec<Vec<(i64, i64)>> {
        let mut ops = Vec::new();
        for w in &work_items(b) {
            work_ops(
                w,
                b,
                None,
                LayerId::F_CU,
                &[],
                &crate::gerber::GerberSettings::default(),
                &mut ops,
            );
        }
        let mut rings: Vec<Vec<(i64, i64)>> = ops
            .iter()
            .filter_map(|op| match op {
                Op::Region { pts } => Some(pts.iter().map(|p| (p.x, p.y)).collect()),
                _ => None,
            })
            .collect();
        rings.sort();
        rings
    }

    fn drc_rings(b: &Board) -> Vec<Vec<(i64, i64)>> {
        let idx = CopperIndex::build(b);
        let mut rings: Vec<Vec<(i64, i64)>> = idx
            .items
            .iter()
            .filter(|it| matches!(it.item, ItemRef::Barcode(_) | ItemRef::FpBarcode { .. }))
            .flat_map(|it| it.prims.iter())
            .filter_map(|p| match p {
                Prim::Poly { pts } => Some(pts.iter().map(|q| (q.x.round() as i64, q.y.round() as i64)).collect()),
                _ => None,
            })
            .collect();
        rings.sort();
        rings
    }

    // req: REQ_OUT_126
    #[test]
    fn copper_qr_plotted_regions_are_the_drc_cells() {
        for inverted in [false, true] {
            let b = board(inverted);
            let plot = plotted(&b);
            let drc = drc_rings(&b);
            assert!(!drc.is_empty(), "the copper index holds the barcode (inverted {inverted})");
            assert_eq!(plot, drc, "plotted regions equal the DRC cells (inverted {inverted})");
            let gbr = gerber_layer(&b, LayerId::F_CU, "b");
            assert_eq!(gbr.matches("G36*").count(), drc.len(), "one Gerber region per DRC cell (inverted {inverted})");
        }
    }
}
