//! Fabrication outputs: Gerber X2 (RS-274X) per layer and Excellon drill files, plus a small
//! Gerber reader/rasteriser used to verify output against KiCad's.
//!
//! Units: mm, format 4.6 — so a coordinate's integer value is exactly the nanometre value.
//!
//! Every file of the set is one task ([`fab_files`]). A large layer is split into chunks of
//! consecutive drawing items, each chunk is turned into drawing operations in parallel, and the
//! chunks are numbered and written in order, so the bytes do not depend on the thread count
//! (ARCH_OUT_001, ARCH_CORE_009).

pub mod drill;
pub mod framework;
pub mod gerber_read;
pub mod legacy;
pub mod outputs;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use ticad_geom::par::{par_items, NoCtx};
use ticad_model::annot::vars::{resolved_graphic, resolved_text};
use ticad_model::geom::{arc_points, pad_polygon};
use ticad_model::pad::{resolve_mask_paste, MaskPasteValues};
use ticad_model::*;

/// Drawing items per parallel chunk. A fixed count, so the split depends only on the board.
const CHUNK: usize = 4096;

/// An aperture of a layer: its diameter and the `.AperFunction` it is defined with (none for an
/// untagged aperture). Two apertures of the same size with different functions are distinct.
type Aper = (Nm, Option<&'static str>);

/// One drawing operation of a layer, in drawing order. An aperture is named by its size and
/// function until the layer is written; D codes are given out in order of first use.
enum Op {
    /// Stroke from `a` to `b` with aperture `w`.
    Line { a: Point, b: Point, w: Nm },
    /// Stroke through `pts` (at least two points) with aperture `w`.
    Polyline { pts: Vec<Point>, w: Nm },
    /// Flash of a circular aperture of diameter `dia`.
    Flash { c: Point, dia: Nm },
    /// Filled region (at least three points); selects no aperture.
    Region { pts: Vec<Point> },
    /// Aperture attribute `.AperFunction` for the apertures and regions that follow: `Some(function)`
    /// sets it, `None` deletes it. Selects no aperture itself.
    Function(Option<&'static str>),
}

impl Op {
    /// The aperture diameter this operation selects, if it selects one.
    fn aperture(&self) -> Option<Nm> {
        match self {
            Op::Line { w, .. } | Op::Polyline { w, .. } => Some((*w).max(1)),
            Op::Flash { dia, .. } => Some((*dia).max(1)),
            Op::Region { .. } | Op::Function(_) => None,
        }
    }
}

fn xy(p: Point) -> String {
    format!("X{}Y{}", p.x, -p.y)
}

/// Writes one operation. `cur` is the D code selected so far in the file and `func` the
/// `.AperFunction` in force.
fn emit(op: &Op, codes: &BTreeMap<Aper, u32>, cur: &mut Option<u32>, func: &mut Option<&'static str>, s: &mut String) {
    if let Op::Function(f) = op {
        *func = *f;
        return;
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
            let _ = writeln!(s, "{}D02*\n{}D01*", xy(*a), xy(*b));
        }
        Op::Polyline { pts, .. } => {
            let _ = writeln!(s, "{}D02*", xy(pts[0]));
            for p in &pts[1..] {
                let _ = writeln!(s, "{}D01*", xy(*p));
            }
        }
        Op::Flash { c, .. } => {
            let _ = writeln!(s, "{}D03*", xy(*c));
        }
        Op::Region { pts } => {
            if let Some(f) = func {
                let _ = writeln!(s, "%TA.AperFunction,{f}*%");
            }
            let _ = writeln!(s, "G36*\n{}D02*", xy(pts[0]));
            for p in &pts[1..] {
                let _ = writeln!(s, "{}D01*", xy(*p));
            }
            let _ = writeln!(s, "{}D01*\nG37*", xy(pts[0]));
            if func.is_some() {
                s.push_str("%TD.AperFunction*%\n");
            }
        }
        Op::Function(_) => {}
    }
}

fn gerber_header(function: &str, polarity: &str, name: &str) -> String {
    let mut header = String::new();
    let _ = writeln!(header, "%TF.GenerationSoftware,ticad,ticad,{}*%", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(header, "%TF.FileFunction,{function}*%");
    let _ = writeln!(header, "%TF.FilePolarity,{polarity}*%");
    let _ = writeln!(header, "%TF.ProjectId,{name},00000000-0000-0000-0000-000000000000,1*%");
    header.push_str("%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\nG01*\nG75*\n");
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
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => polyline(out, arc_points(*start, *mid, *end, 1000.0), w),
        GraphicGeom::Simple(Shape::Circle { center, radius }) => {
            if gr.filled {
                out.push(Op::Flash { c: *center, dia: 2 * radius + gr.width });
            } else {
                let n = 72;
                let pts: Vec<Point> = (0..=n)
                    .map(|i| {
                        let t = std::f64::consts::TAU * i as f64 / n as f64;
                        Point::new(center.x + (*radius as f64 * t.cos()).round() as i64, center.y + (*radius as f64 * t.sin()).round() as i64)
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
fn copper_of(l: LayerId) -> LayerId {
    match l {
        LayerId::F_MASK | LayerId::F_PASTE => LayerId::F_CU,
        LayerId::B_MASK | LayerId::B_PASTE => LayerId::B_CU,
        _ => l,
    }
}

/// The pad on copper layer `layer` (its padstack's shape and size there), grown by `d` on every
/// side (a negative `d` shrinks it). Returned as is when nothing changes.
fn grow_pad(p: &Pad, layer: LayerId, d: Nm) -> Cow<'_, Pad> {
    if d == 0 && p.padstack.layer_shape(layer).is_none() {
        return Cow::Borrowed(p);
    }
    let base = p.on_layer(layer);
    let (shape, size) = grow_shape(&base.shape, base.size, d);
    Cow::Owned(Pad { shape, size, ..base })
}

/// A pad outline grown by `d`, as KiCad grows a pad for a mask or paste expansion. The size grows
/// by `2d`. A corner radius that is set grows with it (radius + `d`), so rounded corners keep
/// their round rather than scaling with the size. A chamfer leg grows by `d * (2 - sqrt 2)`, the
/// exact offset of its 45-degree cut. Sharp corners stay sharp. Custom primitives grow too.
fn grow_shape(shape: &PadShape, size: (Nm, Nm), d: Nm) -> (PadShape, (Nm, Nm)) {
    if d == 0 {
        return (shape.clone(), size);
    }
    let grown = ((size.0 + 2 * d).max(0), (size.1 + 2 * d).max(0));
    let short = size.0.min(size.1) as f64;
    let short2 = grown.0.min(grown.1) as f64;
    let df = d as f64;
    // An absolute corner length on the new short side, as a ratio of it (at most half).
    let ratio = |len: f64| if short2 > 0.0 { (len.max(0.0) / short2).min(0.5) } else { 0.0 };
    // A corner radius grows with the margin; a sharp corner (radius 0) stays sharp.
    let radius = |r: f64| if r > 0.0 { (r + df).max(0.0) } else { 0.0 };
    let shape = match shape {
        PadShape::RoundRect { rratio } => PadShape::RoundRect { rratio: ratio(radius(rratio.clamp(0.0, 0.5) * short)) },
        PadShape::ChamferedRect { rratio, chamfer_ratio, corners } => {
            let leg = chamfer_ratio * short;
            let leg = if leg > 0.0 { (leg + df * (2.0 - std::f64::consts::SQRT_2)).max(0.0) } else { 0.0 };
            PadShape::ChamferedRect { rratio: ratio(radius(rratio * short)), chamfer_ratio: ratio(leg), corners: *corners }
        }
        PadShape::RoundRectAbs { radius: r } => PadShape::RoundRectAbs { radius: (radius(*r as f64).round() as Nm).max(0) },
        PadShape::Custom { anchor_circle, prims } => {
            PadShape::Custom { anchor_circle: *anchor_circle, prims: prims.iter().flat_map(|g| grow_prim(g, d)).collect() }
        }
        other => other.clone(),
    };
    (shape, grown)
}

/// A custom pad primitive grown by `d`, as the outline it covers after the expansion. An outline
/// grows by `d` on each side (its width by `2d`). A filled circle's radius grows by `d`. A filled
/// rectangle or polygon is offset as a polygon (a filled polygon also covers half its outline
/// width, so its offset includes that half). Text is not copper and is kept.
fn grow_prim(g: &Graphic, d: Nm) -> Vec<Graphic> {
    let half = g.width.max(1) as f64 / 2.0;
    let poly = |rings: Vec<Vec<ticad_geom::prim::P>>| {
        rings
            .into_iter()
            .map(|r| {
                let pts = r.into_iter().map(|q| Point::new(q.x.round() as Nm, q.y.round() as Nm)).collect();
                Graphic { geom: GraphicGeom::Poly(pts), filled: true, width: 0, ..g.clone() }
            })
            .collect()
    };
    let stroke = |w: Nm| if w > 0 { vec![Graphic { width: w, ..g.clone() }] } else { vec![] };
    let width2d = g.width.max(1) + 2 * d;
    match &g.geom {
        GraphicGeom::Text { .. } => vec![g.clone()],
        GraphicGeom::Simple(Shape::Circle { center, radius }) if g.filled => {
            let r = radius + d;
            if r > 0 {
                vec![Graphic { geom: GraphicGeom::Simple(Shape::Circle { center: *center, radius: r }), ..g.clone() }]
            } else {
                vec![]
            }
        }
        GraphicGeom::Simple(Shape::Rect { a, b }) if g.filled => {
            let c: Vec<ticad_geom::prim::P> =
                [*a, Point::new(b.x, a.y), *b, Point::new(a.x, b.y)].into_iter().map(ticad_geom::prim::P::from).collect();
            let reach = d as f64 + if g.width > 0 { half } else { 0.0 };
            poly(ticad_geom::poly::offset_ring(&c, reach).rings())
        }
        GraphicGeom::Poly(pts) => {
            // A custom polygon is always filled (see `pad`), its outline included.
            let c: Vec<ticad_geom::prim::P> = pts.iter().copied().map(ticad_geom::prim::P::from).collect();
            let reach = d as f64 + if g.width > 0 { half } else { 0.0 };
            poly(ticad_geom::poly::offset_ring(&c, reach).rings())
        }
        _ => stroke(width2d),
    }
}

fn pad(out: &mut Vec<Op>, p: &Pad) {
    match p.shape {
        PadShape::Circle => out.push(Op::Flash { c: p.pos, dia: p.size.0 }),
        PadShape::Oval => {
            let (w, h) = p.size;
            let r = w.min(h) / 2;
            let half = Point::new(w / 2 - r, h / 2 - r).rotated(p.angle);
            out.push(Op::Line { a: p.pos - half, b: p.pos + half, w: 2 * r });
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

/// A board item that may be drawn on some layer, in the order the Gerber writer draws them.
enum Work<'a> {
    Zone(LayerId, &'a [Point]),
    /// Graphics and texts carry their variables resolved (`annot::vars`).
    Graphic(Cow<'a, Graphic>),
    Text(Cow<'a, ticad_model::annot::TextItem>, LayerId),
    /// A copper barcode or QR code (board or footprint) with its layout in board coordinates. It
    /// is plotted from the same cells the copper index uses (REQ_OUT_126).
    Barcode(ticad_model::annot::BarcodeLayout),
    /// A pad with its resolved mask and paste values (see `resolve_mask_paste`).
    Pad(&'a Pad, MaskPasteValues),
    Track(&'a Track),
    /// A via and its position in `Board::vias`, which indexes the per-mask-layer openings.
    Via(&'a Via, usize),
}

pub(crate) fn work_items(b: &Board) -> Vec<Work<'_>> {
    let mut w = Vec::new();
    for z in &b.zones {
        for (zl, pts) in z.fills.iter() {
            w.push(Work::Zone(*zl, pts));
        }
    }
    w.extend(b.graphics.iter().map(|g| Work::Graphic(resolved_graphic(b, None, g))));
    w.extend(b.texts.iter().map(|t| {
        let t = resolved_text(b, None, t);
        let layer = t.layer;
        Work::Text(t, layer)
    }));
    w.extend(b.barcodes.iter().filter(|c| c.layer.is_copper()).filter_map(|c| c.layout_in(b, None).ok()).map(Work::Barcode));
    for f in &b.footprints {
        w.extend(f.board_graphics().map(|(_, g)| Work::Graphic(resolved_graphic(b, Some(f), g))));
        w.extend(f.pads.iter().map(|p| Work::Pad(p, resolve_mask_paste(b, f, p))));
        w.extend(f.barcodes.iter().filter(|c| c.layer.is_copper()).filter_map(|c| c.layout_in(b, Some(f)).ok()).map(Work::Barcode));
    }
    w.extend(b.tracks.iter().map(Work::Track));
    w.extend(b.vias.iter().enumerate().map(|(i, v)| Work::Via(v, i)));
    w
}

/// The solder mask opening diameter of each via of `b` on mask layer `l`, indexed as
/// `Board::vias`; `None` where the via is tented or does not reach that side. An opening is
/// the via's size plus the board's mask expansion on each side.
fn via_mask_openings(b: &Board, l: LayerId) -> Vec<Option<Nm>> {
    let stored = ticad_rules::stored::stored_rules(b);
    let expansion = 2 * b.rules.pad_to_mask;
    b.vias
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let reaches = if l == LayerId::F_MASK { v.layers.0 == LayerId::F_CU } else { v.layers.1 == LayerId::B_CU };
            let open = reaches && ticad_rules::Resolver::via_mask_open(b, &stored, i as u32, l);
            open.then(|| v.size() + expansion)
        })
        .collect()
}

/// Whether a via's layer span includes `l`.
fn via_spans(v: &Via, l: LayerId, stack: &[LayerId]) -> bool {
    let i0 = stack.iter().position(|x| *x == v.layers.0).unwrap_or(0);
    let i1 = stack.iter().position(|x| *x == v.layers.1).unwrap_or(stack.len() - 1);
    stack[i0.min(i1)..=i0.max(i1)].contains(&l)
}

/// Drawing operations of one work item on layer `l`. `openings` holds the mask openings of the
/// vias of a mask layer (see `via_mask_openings`; empty on other layers).
fn work_ops(w: &Work, l: LayerId, stack: &[LayerId], openings: &[Option<Nm>], out: &mut Vec<Op>) {
    match w {
        Work::Zone(zl, pts) => {
            if *zl == l {
                region(out, pts.to_vec());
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
        Work::Pad(p, mp) => {
            // Mask and paste openings follow the resolved values: the expansion grows the pad's
            // copper on its side (per layer), and a switched-off side draws nothing. The paste
            // ratio is taken on the smaller side of that copper.
            let back = matches!(l, LayerId::B_MASK | LayerId::B_PASTE) as usize;
            let cu = copper_of(l);
            let p: Cow<Pad> = match l {
                LayerId::F_MASK | LayerId::B_MASK if mp.mask_on[back] => grow_pad(p, cu, mp.mask_margin),
                LayerId::F_PASTE | LayerId::B_PASTE if mp.paste_on[back] => {
                    let short = p.size_on(cu).0.min(p.size_on(cu).1) as f64;
                    grow_pad(p, cu, mp.paste_margin + (mp.paste_ratio * short).round() as Nm)
                }
                LayerId::F_MASK | LayerId::B_MASK | LayerId::F_PASTE | LayerId::B_PASTE => return,
                _ => Cow::Borrowed(p),
            };
            if p.layers.contains(l) && !(l.is_copper() && (p.kind == PadKind::NpThruHole || p.kind.is_aperture_only())) {
                // The pad functions are copper-layer aperture functions (as KiCad writes them).
                let function = if l.is_copper() { fab_function(p.fab_property) } else { None };
                if let Some(f) = function {
                    out.push(Op::Function(Some(f)));
                }
                pad(out, &p);
                if function.is_some() {
                    out.push(Op::Function(None));
                }
            }
        }
        Work::Track(t) => {
            if l.is_copper() && t.layer == l {
                match t.geom {
                    TrackGeom::Segment { a, b: e } => out.push(Op::Line { a, b: e, w: t.width }),
                    TrackGeom::Arc { start, mid, end } => polyline(out, arc_points(start, mid, end, 1000.0), t.width),
                }
            }
        }
        Work::Via(v, i) => {
            if l.is_copper() {
                if via_spans(v, l, stack) {
                    out.push(Op::Flash { c: v.pos, dia: v.size });
                }
            } else if let Some(Some(dia)) = openings.get(*i) {
                out.push(Op::Flash { c: v.pos, dia: *dia });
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
        v.chars().map(|c| if c.is_whitespace() || c == '*' || c == '%' { '_' } else { c }).collect()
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
        let _ = write!(s, "G04 ticad region {} kind={}", clean(&r.name), r.kind.as_str());
        let flex: Vec<&str> = r.stack.layers.iter().filter(|l| region::is_flex_kind(l.kind)).map(|l| region::kind_str(l.kind)).collect();
        if !flex.is_empty() {
            let _ = write!(s, " flex_layers={}", flex.join(","));
        }
        s.push_str("*\n");
    }
    s
}

/// Gerber for one layer, from the board's work list.
pub(crate) fn layer_gerber(b: &Board, work: &[Work], l: LayerId, name: &str) -> String {
    let stack = b.copper_stack();
    let function = if l.is_copper() {
        let i = stack.iter().position(|x| *x == l).unwrap_or(0) + 1;
        format!("Copper,L{i},{}", if l == LayerId::F_CU { "Top" } else if l == LayerId::B_CU { "Bot" } else { "Inr" })
    } else {
        match l {
            LayerId::F_MASK => "Soldermask,Top".into(),
            LayerId::B_MASK => "Soldermask,Bot".into(),
            LayerId::F_SILKS => "Legend,Top".into(),
            LayerId::B_SILKS => "Legend,Bot".into(),
            LayerId::F_PASTE => "Paste,Top".into(),
            LayerId::B_PASTE => "Paste,Bot".into(),
            LayerId::EDGE_CUTS => "Profile,NP".into(),
            _ => "Other,User".into(),
        }
    };
    let polarity = if matches!(l, LayerId::F_MASK | LayerId::B_MASK) { "Negative" } else { "Positive" };

    // 1. Each chunk of items becomes its drawing operations (in parallel, in chunk order).
    let chunks: Vec<&[Work]> = work.chunks(CHUNK).collect();
    let openings = if matches!(l, LayerId::F_MASK | LayerId::B_MASK) { via_mask_openings(b, l) } else { Vec::new() };
    let ops: Vec<Vec<Op>> = par_items(&chunks, &NoCtx, |_, c, _| {
        let mut out = Vec::new();
        for w in c.iter() {
            work_ops(w, l, &stack, &openings, &mut out);
        }
        out
    })
    .expect("no cancellation");

    // 2. Apertures get D codes in order of first use over the whole layer (serial, cheap). An
    // aperture is keyed by its size and the `.AperFunction` in force when it is selected.
    let mut codes: BTreeMap<Aper, u32> = BTreeMap::new();
    let mut next_d = 10u32;
    let mut func: Option<&'static str> = None;
    for op in ops.iter().flatten() {
        if let Op::Function(f) = op {
            func = *f;
        } else if let Some(d) = op.aperture()
            && let std::collections::btree_map::Entry::Vacant(e) = codes.entry((d, func)) {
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
            emit(op, &codes, &mut cur, &mut func, &mut s);
        }
        s
    })
    .expect("no cancellation");

    let mut s = gerber_header(&function, polarity, name);
    if l == LayerId::EDGE_CUTS {
        s.push_str(&fab_attributes(b));
    }
    // An aperture with a function is defined between `%TA` and `%TD`, which set the attribute
    // of that definition only.
    for ((dia, f), d) in &codes {
        if let Some(f) = f {
            let _ = writeln!(s, "%TA.AperFunction,{f}*%");
        }
        let _ = writeln!(s, "%ADD{d}C,{}*%", fmt_mm(*dia));
        if f.is_some() {
            s.push_str("%TD.AperFunction*%\n");
        }
    }
    for body in &bodies {
        s.push_str(body);
    }
    s.push_str("M02*\n");
    s
}

/// Gerber for one board layer.
pub fn gerber_layer(b: &Board, l: LayerId, name: &str) -> String {
    layer_gerber(b, &work_items(b), l, name)
}

/// Excellon drill file (plated or non-plated holes), reading from [`drill::DrillTable`].
pub fn excellon(b: &Board, plated: bool) -> String {
    excellon_with_allowance(b, plated, 0)
}

/// Excellon drill file (plated or non-plated holes) with a plating allowance (in nm) added to
/// finished sizes for plated tools.
///
/// Note: tools are merged and renumbered by `tool_size` (so `T` numbers here may differ from
/// `DrillTool::number` when tools differ only by tolerance or symbol), keeping corpus Excellon
/// output byte-identical. A drill-chart generator must either map by `tool_size` or use the
/// Excellon numbering when cross-referencing `.drl` tool numbers.
pub fn excellon_with_allowance(b: &Board, plated: bool, plating_allowance: Nm) -> String {
    let table = drill::DrillTable::from_board(b, plating_allowance);
    let mut by_tool_size: BTreeMap<Nm, Vec<&drill::DrillHit>> = BTreeMap::new();
    for tool in table.tools() {
        if tool.plated != plated || tool.back_drill.is_some() {
            continue;
        }
        by_tool_size.entry(tool.tool_size).or_default().extend(tool.hits.iter());
    }
    let mut s = String::new();
    s.push_str("M48\n; DRILL file {ticad} \n");
    let _ = writeln!(s, "; #@! TF.FileFunction,{},1,{},PTH", if plated { "Plated" } else { "NonPlated" }, b.copper_stack().len());
    s.push_str("FMAT,2\nMETRIC\n");
    for (idx, d) in by_tool_size.keys().enumerate() {
        let t = idx + 1;
        let _ = writeln!(s, "T{t}C{}", fmt_mm(*d));
    }
    s.push_str("%\nG90\nG05\n");
    let f = |n: Nm| fmt_mm(n);
    for (idx, mut hits) in by_tool_size.into_values().enumerate() {
        hits.sort_by_key(|h| h.order);
        let t = idx + 1;
        let _ = writeln!(s, "T{t}");
        for hit in hits {
            match hit.slot {
                None => {
                    let _ = writeln!(s, "X{}Y{}", f(hit.pos.x), f(-hit.pos.y));
                }
                Some((a, e)) => {
                    let _ = writeln!(s, "X{}Y{}G85X{}Y{}", f(a.x), f(-a.y), f(e.x), f(-e.y));
                }
            }
        }
    }
    s.push_str("M30\n");
    s
}

/// Write a full fabrication set; returns the files written.
/// Natural order for references: R2 before R10.
pub(crate) fn natural_key(s: &str) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    let mut text = String::new();
    let mut num = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            num.push(c);
        } else {
            if !num.is_empty() {
                out.push((std::mem::take(&mut text), num.parse().unwrap_or(0)));
                num.clear();
            }
            text.push(c);
        }
    }
    out.push((text, num.parse().unwrap_or(0)));
    out
}

/// Component placement (pick-and-place) file in KiCad's CSV format: millimetres, Y up,
/// bottom-side parts first, references in natural order. Footprints marked
/// `exclude_from_pos_files` are left out (KiCad keeps `board_only` ones).
pub fn position_csv(b: &Board) -> String {
    let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let active = b.active_variant().map(|v| v.uuid.clone());
    // `Board::resolved` finds a footprint by uuid with a linear search (the first of equal uuids)
    // and builds all its fields; asking it once per footprint was quadratic in the part count
    // (T1.153). The one answer needed here is read from a table of first footprints by uuid.
    let variant_found = active.as_deref().is_none_or(|id| b.variant(id).is_some());
    let mut first: std::collections::HashMap<&str, &ticad_model::Footprint> = std::collections::HashMap::with_capacity(b.footprints.len());
    for f in b.footprints.iter() {
        first.entry(f.uuid.as_str()).or_insert(f);
    }
    let placed = |f: &ticad_model::Footprint| variant_found && first.get(f.uuid.as_str()).is_some_and(|r| !r.attrs.exclude_from_pos_files);
    let mut fps: Vec<&ticad_model::Footprint> = b.footprints.iter().filter(|f| placed(f)).collect();
    fps.sort_by_cached_key(|f| (f.layer != LayerId::B_CU, natural_key(&f.reference)));
    // The rows are formatted in chunks, one task each, and joined in order.
    let chunks: Vec<&[&ticad_model::Footprint]> = fps.chunks(512).collect();
    let rows: Vec<String> = par_items(&chunks, &NoCtx, |_, c, _| {
        let mut s = String::new();
        for f in c.iter() {
            let package = f.lib_id.rsplit(':').next().unwrap_or("");
            let mut rot = f.angle % 360.0;
            if rot > 180.0 {
                rot -= 360.0;
            } else if rot <= -180.0 {
                rot += 360.0;
            }
            let side = if f.layer == LayerId::B_CU { "bottom" } else { "top" };
            s.push_str(&format!(
                "{},{},{},{:.6},{:.6},{:.6},{side}\n",
                q(&f.reference),
                q(&f.value),
                q(package),
                ticad_model::to_mm(f.pos.x),
                -ticad_model::to_mm(f.pos.y),
                rot
            ));
        }
        s
    })
    .expect("no cancellation");
    let mut s = String::from("Ref,Val,Package,PosX,PosY,Rot,Side\n");
    for r in rows {
        s.push_str(&r);
    }
    s
}


/// One file of the fabrication set, rendered in memory.
pub struct FabFile {
    pub name: String,
    pub text: String,
}

/// The whole fabrication set as text, in the order `write_fab` lists it. Each file is one task
/// on the current rayon pool; results come back in file order, so the set is the same whatever
/// the pool size.
pub fn fab_files(b: &Board, name: &str) -> Vec<FabFile> {
    enum Kind {
        Layer(LayerId),
        Drill(bool),
        Position,
    }
    let mut layers: Vec<(LayerId, String)> = b.copper_stack().into_iter().map(|l| (l, l.name().replace('.', "_"))).collect();
    for (l, n) in [
        (LayerId::F_MASK, "F_Mask"),
        (LayerId::B_MASK, "B_Mask"),
        (LayerId::F_SILKS, "F_Silkscreen"),
        (LayerId::B_SILKS, "B_Silkscreen"),
        (LayerId::F_PASTE, "F_Paste"),
        (LayerId::B_PASTE, "B_Paste"),
        (LayerId::EDGE_CUTS, "Edge_Cuts"),
    ] {
        layers.push((l, n.to_string()));
    }
    let mut jobs: Vec<(String, Kind)> = layers.into_iter().map(|(l, n)| (format!("{name}-{n}.gbr"), Kind::Layer(l))).collect();
    jobs.push((format!("{name}-PTH.drl"), Kind::Drill(true)));
    jobs.push((format!("{name}-NPTH.drl"), Kind::Drill(false)));
    jobs.push((format!("{name}-pos.csv"), Kind::Position));
    let work = work_items(b);
    par_items(&jobs, &NoCtx, |_, (file, kind), _| FabFile {
        name: file.clone(),
        text: match kind {
            Kind::Layer(l) => layer_gerber(b, &work, *l, name),
            Kind::Drill(plated) => excellon(b, *plated),
            Kind::Position => position_csv(b),
        },
    })
    .expect("no cancellation")
}

/// Gerbers, drill files and the KiCad-format position file, then the user-defined outputs of
/// `outputs` (BOMs, placement lists; see [`outputs`]).
pub fn write_fab(b: &Board, dir: &Path, name: &str) -> std::io::Result<Vec<PathBuf>> {
    write_fab_with(b, dir, name, &[]).map_err(std::io::Error::other)
}

pub fn write_fab_with(b: &Board, dir: &Path, name: &str, outputs: &[outputs::OutputSpec]) -> Result<Vec<PathBuf>, String> {
    let io = |e: std::io::Error| e.to_string();
    let mut out = write_fab_core(b, dir, name).map_err(io)?;
    for spec in outputs {
        let (file, text) = outputs::render_output(b, name, spec)?;
        let p = dir.join(file);
        write_if_changed(&p, text.as_bytes()).map_err(|e| format!("{}: {e}", p.display()))?;
        out.push(p);
    }
    Ok(out)
}

fn write_fab_core(b: &Board, dir: &Path, name: &str) -> std::io::Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    // Each file is written by its own task; the paths come back in file order, and the first
    // write error in file order is the one reported.
    let files = fab_files(b, name);
    // The concurrent writes below are only race-free when every file name is distinct: two tasks
    // writing one path would make the result depend on thread timing. Refuse rather than race.
    let mut seen = std::collections::HashSet::new();
    if let Some(dup) = files.iter().find(|f| !seen.insert(f.name.as_str())) {
        return Err(std::io::Error::other(format!("duplicate fabrication file name {}", dup.name)));
    }
    let written = par_items(&files, &NoCtx, |_, f, _| {
        let p = dir.join(&f.name);
        write_if_changed(&p, f.text.as_bytes()).map(|()| p)
    })
    .expect("no cancellation");
    written.into_iter().collect()
}

/// Writes `bytes` unless the file already holds exactly those bytes, so an unchanged output keeps
/// its timestamp and downstream tools see no change.
pub(crate) fn write_if_changed(p: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if std::fs::read(p).is_ok_and(|old| old == bytes) {
        return Ok(());
    }
    std::fs::write(p, bytes)
}

#[cfg(test)]
mod grow_tests {
    use super::*;
    use ticad_model::padstack::{LayerShape, Padstack, PadstackMode};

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
            fab_property: Default::default(),
            uuid: "p".into(),
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn rounded_corner_keeps_its_radius_plus_the_margin() {
        // 2 x 1 mm with a 0.125 mm radius (0.125 of the short side): a 0.1 mm margin makes the
        // radius 0.225 mm on a 2.2 x 1.2 mm pad, a ratio of 0.1875 (not 0.125 of the new size).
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
        // Each 45-degree cut moves out by d * sqrt 2 and its corner moves in by d, so the leg
        // grows by d * (2 - sqrt 2) on a sharp-cornered chamfer.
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
        // A stroked segment grows in width by 2d.
        let seg = outline(GraphicGeom::Simple(Shape::Segment { a: Point::new(0, 0), b: Point::new(MM, 0) }), 200_000, false);
        let g = grow_prim(&seg, 100_000);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].width, 400_000);
        // A filled rectangle is offset as a polygon: its bounding box grows by d on each side.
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
        // A filled circle's radius grows by d.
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
        // Normal rectangular pad, but the front copper is a 2 mm circle in its padstack.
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
        };
        let front = grow_pad(&pad, copper_of(LayerId::F_MASK), 0);
        assert_eq!((front.shape.clone(), front.size), (PadShape::Circle, (2 * MM, 2 * MM)));
        let grown = grow_pad(&pad, copper_of(LayerId::F_PASTE), MM / 10);
        assert_eq!((grown.shape.clone(), grown.size), (PadShape::Circle, (2_200_000, 2_200_000)));
        // The back has no entry: the pad's own shape applies.
        let back = grow_pad(&pad, copper_of(LayerId::B_MASK), 0);
        assert_eq!((back.shape.clone(), back.size), (PadShape::Rect, (MM, MM)));
    }
}

#[cfg(test)]
mod barcode_plot_tests {
    use super::*;
    use ticad_geom::prim::Prim;
    use ticad_geom::{CopperIndex, ItemRef};
    use ticad_model::annot::{Barcode, BarcodeKind};

    /// A board with one QR code on F.Cu at the origin, inverted or not.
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

    /// The regions the Gerber writer draws on F.Cu, one per ring.
    fn plotted(b: &Board) -> Vec<Vec<(i64, i64)>> {
        let stack = b.copper_stack();
        let mut ops = Vec::new();
        for w in &work_items(b) {
            work_ops(w, LayerId::F_CU, &stack, &[], &mut ops);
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

    /// The copper index's rings of the barcode items (the DRC outline), rounded to nm.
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
