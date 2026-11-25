//! Fabrication outputs: Gerber X2 (RS-274X) per layer and Excellon drill files, plus a small
//! Gerber reader/rasteriser used to verify output against KiCad's.
//!
//! Units: mm, format 4.6 — so a coordinate's integer value is exactly the nanometre value.
//!
//! Every file of the set is one task ([`fab_files`]). A large layer is split into chunks of
//! consecutive drawing items, each chunk is turned into drawing operations in parallel, and the
//! chunks are numbered and written in order, so the bytes do not depend on the thread count
//! (ARCH_OUT_001, ARCH_CORE_009).

pub mod outputs;
pub mod gerber_read;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use ticad_geom::par::{par_items, NoCtx};
use ticad_model::annot::vars::{resolved_graphic, resolved_text};
use ticad_model::geom::{arc_points, pad_polygon};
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
    Pad(&'a Pad),
    Track(&'a Track),
    /// A via and its position in `Board::vias`, which indexes the per-mask-layer openings.
    Via(&'a Via, usize),
}

fn work_items(b: &Board) -> Vec<Work<'_>> {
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
    for f in &b.footprints {
        w.extend(f.board_graphics().map(|(_, g)| Work::Graphic(resolved_graphic(b, Some(f), g))));
        w.extend(f.pads.iter().map(Work::Pad));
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
        Work::Pad(p) => {
            // Holes and aperture-only pads have no copper; an aperture still opens paste or mask.
            if p.layers.contains(l) && !(l.is_copper() && (p.kind == PadKind::NpThruHole || p.kind.is_aperture_only())) {
                // The pad functions are copper-layer aperture functions (as KiCad writes them).
                let function = if l.is_copper() { fab_function(p.fab_property) } else { None };
                if let Some(f) = function {
                    out.push(Op::Function(Some(f)));
                }
                pad(out, p);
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
fn layer_gerber(b: &Board, work: &[Work], l: LayerId, name: &str) -> String {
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
        } else if let Some(d) = op.aperture() {
            if !codes.contains_key(&(d, func)) {
                codes.insert((d, func), next_d);
                next_d += 1;
            }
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

/// Excellon drill file (plated or non-plated holes).
pub fn excellon(b: &Board, plated: bool) -> String {
    let mut holes: Vec<(Nm, Point, Option<(Point, Point)>)> = Vec::new();
    if plated {
        for v in &b.vias {
            holes.push((v.drill, v.pos, None));
        }
    }
    for f in &b.footprints {
        for p in &f.pads {
            let Some(d) = &p.drill else { continue };
            let is_plated = p.kind != PadKind::NpThruHole;
            if is_plated != plated || d.size.0 <= 0 {
                continue;
            }
            let c = p.pos + d.offset.rotated(p.angle);
            let (w, h) = d.size;
            if w == h {
                holes.push((w, c, None));
            } else {
                let half = Point::new((w - w.min(h)) / 2, (h - h.min(w)) / 2).rotated(p.angle);
                holes.push((w.min(h), c, Some((c - half, c + half))));
            }
        }
    }
    let mut tools: BTreeMap<Nm, usize> = BTreeMap::new();
    for h in &holes {
        let n = tools.len() + 1;
        tools.entry(h.0).or_insert(n);
    }
    // Renumber in size order.
    let tools: BTreeMap<Nm, usize> = tools.keys().enumerate().map(|(i, k)| (*k, i + 1)).collect();
    let mut s = String::new();
    s.push_str("M48\n; DRILL file {ticad} \n");
    let _ = writeln!(s, "; #@! TF.FileFunction,{},1,{},PTH", if plated { "Plated" } else { "NonPlated" }, b.copper_stack().len());
    s.push_str("FMAT,2\nMETRIC\n");
    for (d, t) in &tools {
        let _ = writeln!(s, "T{t}C{}", fmt_mm(*d));
    }
    s.push_str("%\nG90\nG05\n");
    let f = |n: Nm| fmt_mm(n);
    for (d, t) in &tools {
        let _ = writeln!(s, "T{t}");
        for (_, c, slot) in holes.iter().filter(|h| h.0 == *d) {
            match slot {
                None => {
                    let _ = writeln!(s, "X{}Y{}", f(c.x), f(-c.y));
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
    let placed = |f: &ticad_model::Footprint| b.resolved(&f.uuid, active.as_deref()).is_some_and(|r| !r.exclude_from_pos_files);
    let mut fps: Vec<&ticad_model::Footprint> = b.footprints.iter().filter(|f| placed(f)).collect();
    fps.sort_by_key(|f| (f.layer != LayerId::B_CU, natural_key(&f.reference)));
    let mut s = String::from("Ref,Val,Package,PosX,PosY,Rot,Side\n");
    for f in fps {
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
    let mut out = Vec::new();
    for f in fab_files(b, name) {
        let p = dir.join(&f.name);
        write_if_changed(&p, f.text.as_bytes())?;
        out.push(p);
    }
    Ok(out)
}

/// Writes `bytes` unless the file already holds exactly those bytes, so an unchanged output keeps
/// its timestamp and downstream tools see no change.
fn write_if_changed(p: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if std::fs::read(p).is_ok_and(|old| old == bytes) {
        return Ok(());
    }
    std::fs::write(p, bytes)
}
