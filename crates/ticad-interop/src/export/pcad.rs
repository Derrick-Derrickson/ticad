//! P-CAD ASCII PCB writer (T4.018, `REQ_LIB_174`, `ARCH_IO_008`).
//!
//! The file is the "ACCEL ASCII" form that P-CAD 200x reads: a library (pad, via and text
//! styles, patterns, components), a netlist and the PCB design. Lengths are millimetres with the
//! unit written on every value, so they are exact to the nanometre. P-CAD is y-up, so the board
//! is mirrored in y and shifted into the positive quadrant.
//!
//! Layer numbers are P-CAD's: 1 Top, 2 Bottom, 3 Board, 4/5 mask, 6/7 silk, 8/9 paste,
//! 10/11 assembly (top/bottom each), then the inner signal layers from 12, then every other
//! layer as a non-signal layer.
//!
//! A pattern holds a footprint as seen from the component side. A back-side component is that
//! pattern rotated, then mirrored about the vertical axis (`isFlipped`), then moved. The rotation
//! written is therefore the one from before the mirroring.

use crate::export::{ExportError, ExportOptions, ExportReport, Exporter};
use crate::loss::{LossEntry, LossKind, SourceLocation};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use ticad_model::annot::vars::resolved_text;
use ticad_model::annot::{HAlign, TextItem, VAlign};
use ticad_model::{
    fmt_mm, Board, Footprint, Graphic, GraphicGeom, LayerId, NetId, Nm, Pad, PadKind,
    PadShape, Point, Shape, TrackGeom, Via, Zone,
};

/// Exporter for P-CAD ASCII PCB files (`REQ_LIB_174`).
pub struct PcadExporter;

impl Exporter for PcadExporter {
    fn id(&self) -> &'static str {
        "pcad"
    }

    fn name(&self) -> &'static str {
        "P-CAD ASCII PCB"
    }

    fn export(
        &self,
        board: &Board,
        path: &Path,
        options: &ExportOptions,
    ) -> Result<ExportReport, ExportError> {
        let (bytes, report) = write_pcad_ascii(board, options)?;
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| ExportError(format!("{}: {e}", parent.display())))?;
        }
        std::fs::write(path, &bytes).map_err(|e| ExportError(format!("{}: {e}", path.display())))?;
        Ok(report.with_target(path.display().to_string()))
    }
}

/// Space between the board and the workspace origin.
const MARGIN: Nm = 10_000_000;
const MM: Nm = 1_000_000;

/// The fixed P-CAD layers, in layer-number order from 1.
const FIXED: [(LayerId, &str, &str); 11] = [
    (LayerId::F_CU, "Top", "Signal"),
    (LayerId::B_CU, "Bottom", "Signal"),
    (LayerId::EDGE_CUTS, "Board", "NonSignal"),
    (LayerId::F_MASK, "Top Mask", "NonSignal"),
    (LayerId::B_MASK, "Bot Mask", "NonSignal"),
    (LayerId::F_SILKS, "Top Silk", "NonSignal"),
    (LayerId::B_SILKS, "Bot Silk", "NonSignal"),
    (LayerId::F_PASTE, "Top Paste", "NonSignal"),
    (LayerId::B_PASTE, "Bot Paste", "NonSignal"),
    (LayerId::F_FAB, "Top Assy", "NonSignal"),
    (LayerId::B_FAB, "Bot Assy", "NonSignal"),
];

/// The layer on the other side of the board.
fn partner(l: LayerId) -> LayerId {
    const PAIRS: [(LayerId, LayerId); 7] = [
        (LayerId::F_CU, LayerId::B_CU),
        (LayerId::F_MASK, LayerId::B_MASK),
        (LayerId::F_SILKS, LayerId::B_SILKS),
        (LayerId::F_ADHES, LayerId::B_ADHES),
        (LayerId::F_PASTE, LayerId::B_PASTE),
        (LayerId::F_CRTYD, LayerId::B_CRTYD),
        (LayerId::F_FAB, LayerId::B_FAB),
    ];
    PAIRS
        .iter()
        .find_map(|&(f, b)| (l == f).then_some(b).or_else(|| (l == b).then_some(f)))
        .unwrap_or(l)
}

struct Layers {
    number: BTreeMap<LayerId, u32>,
    /// `(number, name, type)` in number order.
    defs: Vec<(u32, String, &'static str)>,
    /// Copper layers from top to bottom.
    copper: Vec<LayerId>,
}

impl Layers {
    fn new(board: &Board) -> Self {
        let mut used: BTreeSet<LayerId> = board.layers.iter().map(|l| l.id).collect();
        used.extend(board.tracks.iter().map(|t| t.layer));
        used.extend(board.graphics.iter().map(|g| g.layer));
        used.extend(board.texts.iter().map(|t| t.layer));
        for z in board.zones.iter() {
            used.extend(z.layers.iter());
        }
        for f in board.footprints.iter() {
            used.extend(f.board_graphics().map(|(_, g)| g.layer));
            for z in &f.zones {
                used.extend(z.layers.iter());
            }
        }
        let partners: Vec<LayerId> = used.iter().map(|&l| partner(l)).collect();
        used.extend(partners);

        let mut number = BTreeMap::new();
        let mut defs = Vec::new();
        for (i, (id, name, kind)) in FIXED.iter().enumerate() {
            number.insert(*id, i as u32 + 1);
            defs.push((i as u32 + 1, (*name).to_owned(), *kind));
        }
        let inner: Vec<LayerId> = used
            .iter()
            .copied()
            .filter(|l| l.is_copper() && !number.contains_key(l))
            .collect();
        let others = used.iter().copied().filter(|l| !l.is_copper() && !number.contains_key(l));
        let rest: Vec<LayerId> = inner.iter().copied().chain(others).collect();
        for id in rest {
            let n = defs.len() as u32 + 1;
            let name = board
                .layers
                .iter()
                .find(|l| l.id == id)
                .map_or_else(|| id.name(), |l| l.name());
            number.insert(id, n);
            defs.push((n, name, if id.is_copper() { "Signal" } else { "NonSignal" }));
        }
        let mut copper = vec![LayerId::F_CU];
        copper.extend(inner);
        copper.push(LayerId::B_CU);
        Layers { number, defs, copper }
    }

    fn num(&self, l: LayerId) -> u32 {
        // Every layer an object uses was collected in `new`.
        self.number.get(&l).copied().unwrap_or(1)
    }
}

/// Definitions shared by content: the same body gets the same name.
#[derive(Default)]
struct Shared {
    by_body: HashMap<String, usize>,
    taken: HashSet<String>,
    list: Vec<(String, String)>,
}

impl Shared {
    fn add(&mut self, wanted: &str, body: String) -> String {
        if let Some(&i) = self.by_body.get(&body) {
            return self.list[i].0.clone();
        }
        let name = unique(&mut self.taken, wanted);
        self.by_body.insert(body.clone(), self.list.len());
        self.list.push((name.clone(), body));
        name
    }
}

/// `wanted`, or `wanted_2`, `wanted_3` ... when already used.
fn unique(taken: &mut HashSet<String>, wanted: &str) -> String {
    let mut name = wanted.to_owned();
    let mut n = 1;
    while !taken.insert(name.clone()) {
        n += 1;
        name = format!("{wanted}_{n}");
    }
    name
}

/// A string as the file can hold it: no quote (the format has no escape), no control character,
/// and only characters of the single-byte character set.
fn clean(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push('\''),
            '\u{3bc}' => out.push('\u{b5}'),
            '\u{3a9}' | '\u{2126}' => out.push_str("Ohm"),
            c if c.is_control() => out.push(' '),
            c if u32::from(c) <= 0xff => out.push(c),
            _ => out.push('?'),
        }
    }
    out
}

fn quoted(s: &str) -> String {
    format!("\"{}\"", clean(s))
}

fn len(v: Nm) -> String {
    format!("{}mm", fmt_mm(v))
}

fn pt(p: Point) -> String {
    format!("(pt {} {})", len(p.x), len(p.y))
}

/// Degrees in `[0, 360)` to four decimals.
fn degrees(a: f64) -> String {
    let t = ((a * 1e4).round() as i64).rem_euclid(3_600_000);
    format!("{}.{:04}", t / 10_000, t % 10_000)
}

/// The centre of the circle through three points, or `None` when they are in line.
fn centre(a: Point, b: Point, c: Point) -> Option<Point> {
    let (bx, by) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let (cx, cy) = ((c.x - a.x) as f64, (c.y - a.y) as f64);
    let d = 2.0 * (bx * cy - by * cx);
    if d.abs() <= 1e-9 * (bx.hypot(by) * cx.hypot(cy)) {
        return None;
    }
    let (b2, c2) = (bx * bx + by * by, cx * cx + cy * cy);
    Some(Point::new(
        a.x + ((cy * b2 - by * c2) / d).round() as Nm,
        a.y + ((bx * c2 - cx * b2) / d).round() as Nm,
    ))
}

/// A three-point arc. P-CAD arcs run counter-clockwise from start to end; points are y-up.
fn arc(start: Point, mid: Point, end: Point, tail: &str) -> Option<String> {
    let c = centre(start, mid, end)?;
    let cross = (mid.x - start.x) as f64 * (end.y - start.y) as f64
        - (mid.y - start.y) as f64 * (end.x - start.x) as f64;
    let (s, e) = if cross > 0.0 { (start, end) } else { (end, start) };
    Some(format!("(triplePointArc {} {} {}{tail})", pt(c), pt(s), pt(e)))
}

fn line(a: Point, b: Point, tail: &str) -> String {
    format!("(line {} {}{tail})", pt(a), pt(b))
}

fn points(pts: &[Point]) -> String {
    pts.iter().map(|&p| pt(p)).collect::<Vec<_>>().join(" ")
}

fn closed_lines(pts: &[Point], tail: &str, out: &mut Vec<String>) {
    for (i, &a) in pts.iter().enumerate() {
        out.push(line(a, pts[(i + 1) % pts.len()], tail));
    }
}

/// How a footprint's board coordinates map into its pattern.
struct Frame {
    origin: Point,
    /// The turn from the pattern (mirrored first on the back side) to the board.
    rotation: f64,
    flipped: bool,
}

impl Frame {
    fn new(fp: &Footprint) -> Self {
        let flipped = fp.layer == LayerId::B_CU;
        // KiCad's back side is the library part mirrored top to bottom, which is a left to right
        // mirror and half a turn.
        let rotation = if flipped { fp.angle + 180.0 } else { fp.angle };
        Frame { origin: fp.pos, rotation, flipped }
    }

    /// The rotation of the placement record. P-CAD rotates a pattern and then mirrors it, so a
    /// mirrored part has the opposite of the turn that follows the mirroring.
    fn placement_rotation(&self) -> f64 {
        if self.flipped {
            -self.rotation
        } else {
            self.rotation
        }
    }

    /// A board point in pattern coordinates (y-up).
    fn local(&self, p: Point) -> Point {
        let d = (p - self.origin).rotated(-self.rotation);
        let x = if self.flipped { -d.x } else { d.x };
        let mut q = Point::new(x, -d.y);
        if self.rotation.rem_euclid(90.0) != 0.0 {
            // Round off the rotation's noise so that equal parts share a pattern.
            let r = |v: Nm| (v + 50).div_euclid(100) * 100;
            q = Point::new(r(q.x), r(q.y));
        }
        q
    }

    /// The layer a footprint item has in the pattern.
    fn layer(&self, l: LayerId) -> LayerId {
        if self.flipped {
            partner(l)
        } else {
            l
        }
    }
}

struct Writer<'a> {
    board: &'a Board,
    layers: Layers,
    report: ExportReport,
    /// Board to file: `x + offset.x`, `offset.y - y`.
    offset: Point,
    net_names: Vec<String>,
    pad_styles: Shared,
    via_styles: Shared,
    text_styles: Shared,
    patterns: Shared,
    /// Approximated pads, by what was approximated.
    pad_notes: BTreeMap<&'static str, Vec<String>>,
    /// Design layer contents by layer number.
    contents: BTreeMap<u32, Vec<String>>,
}

impl Writer<'_> {
    fn at(&self, p: Point) -> Point {
        Point::new(p.x + self.offset.x, self.offset.y - p.y)
    }

    fn net_ref(&self, net: NetId) -> String {
        match self.net_names.get(net.0 as usize) {
            Some(n) if !n.is_empty() => format!(" (netNameRef \"{n}\")"),
            _ => String::new(),
        }
    }

    fn push(&mut self, layer: LayerId, item: String) {
        self.contents.entry(self.layers.num(layer)).or_default().push(item);
    }

    /// The items of a non-text graphic, with `map` giving file or pattern coordinates.
    fn shape(&mut self, g: &Graphic, map: &dyn Fn(Point) -> Point) -> Vec<String> {
        let net = if g.layer.is_copper() { self.net_ref(g.net) } else { String::new() };
        let width = format!(" (width {})", len(g.width));
        let tail = format!("{width}{net}");
        let mut out = Vec::new();
        match &g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) => out.push(line(map(*a), map(*b), &tail)),
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
                match arc(map(*start), map(*mid), map(*end), &tail) {
                    Some(a) => out.push(a),
                    None => {
                        out.push(line(map(*start), map(*end), &tail));
                        self.report.approx_object(format!("arc:{}", g.uuid), "collinear arc written as a line");
                    }
                }
            }
            GraphicGeom::Simple(Shape::Circle { center, radius }) => {
                out.push(format!(
                    "(arc {} (radius {}) (startAngle 0.0) (sweepAngle 360.0){tail})",
                    pt(map(*center)),
                    len(*radius)
                ));
                if g.filled {
                    self.report.approx_object(format!("circle:{}", g.uuid), "filled circle written as its outline");
                }
            }
            GraphicGeom::Simple(Shape::Rect { a, b }) => {
                let c = [*a, Point::new(b.x, a.y), *b, Point::new(a.x, b.y)].map(map);
                if g.filled {
                    out.push(format!("(pcbPoly {}{net})", points(&c)));
                }
                if !g.filled || g.width > 0 {
                    closed_lines(&c, &tail, &mut out);
                }
            }
            GraphicGeom::Poly(pts) => {
                let c: Vec<Point> = pts.iter().map(|&p| map(p)).collect();
                if g.filled {
                    out.push(format!("(pcbPoly {}{net})", points(&c)));
                }
                if !g.filled || g.width > 0 {
                    closed_lines(&c, &tail, &mut out);
                }
            }
            GraphicGeom::Text { .. } => {}
        }
        out
    }

    fn text(&mut self, item: &TextItem, fp: Option<&Footprint>) {
        let item = resolved_text(self.board, fp, item);
        if item.text.is_empty() {
            return;
        }
        let id = format!("text:{}", item.uuid);
        if clean(&item.text) != item.text {
            self.report.approx_object(&id, "line breaks, quotes or characters outside Latin-1 were replaced");
        }
        if item.font.is_some() || item.style.italic || item.style.knockout || item.frame.is_some() {
            self.report.approx_object(
                &id,
                "outline font, italic, knockout or text box written as plain stroke text",
            );
        }
        let (h, w) = item.size;
        let pen = if item.thickness > 0 {
            item.thickness
        } else if item.style.bold {
            w / 5
        } else {
            w / 8
        }
        .min(h.min(w).max(0) / 4);
        let body = format!(
            "(font (fontType Stroke) (fontFamily SanSerif) (fontFace \"QUALITY\") (fontHeight {}) (strokeWidth {}))\n    \
             (textStyleAllowTType False) (textStyleDisplayTType False)",
            len(h),
            len(pen)
        );
        let wanted = format!("T{}", self.text_styles.list.len() + 1);
        let style = self.text_styles.add(&wanted, body);
        let justify = match (item.frame.is_some(), item.v, item.h) {
            (true, ..) | (_, VAlign::Top, HAlign::Left) => "UpperLeft",
            (_, VAlign::Top, HAlign::Center) => "UpperCenter",
            (_, VAlign::Top, HAlign::Right) => "UpperRight",
            (_, VAlign::Center, HAlign::Left) => "Left",
            (_, VAlign::Center, HAlign::Center) => "Center",
            (_, VAlign::Center, HAlign::Right) => "Right",
            (_, VAlign::Bottom, HAlign::Left) => "LowerLeft",
            (_, VAlign::Bottom, HAlign::Center) => "LowerCenter",
            (_, VAlign::Bottom, HAlign::Right) => "LowerRight",
        };
        // Keep-upright turns the drawn text by half a turn, as `TextItem::layout` does.
        let a = item.angle.rem_euclid(360.0);
        let angle = if item.style.keep_upright && a > 90.0 && a <= 270.0 { a + 180.0 } else { a };
        let flipped = if item.style.mirrored { " (isFlipped True)" } else { "" };
        let s = format!(
            "(text {} {} (textStyleRef \"{style}\") (rotation {}){flipped} (justify {justify}))",
            pt(self.at(item.at)),
            quoted(&item.text),
            degrees(angle)
        );
        self.push(item.layer, s);
        self.report.exported_objects += 1;
    }

    /// Note an approximated pad; the report has one entry for each reason.
    fn pad_note(&mut self, id: &str, reason: &'static str) {
        let pads = self.pad_notes.entry(reason).or_default();
        if pads.last().is_none_or(|p| p != id) {
            pads.push(id.to_owned());
        }
    }

    /// The pad style of `pad`; `frame` mirrors the layers of a back-side footprint.
    fn pad_style(&mut self, pad: &Pad, frame: &Frame, id: &str) -> String {
        let mut shapes = Vec::new();
        let copper = self.layers.copper.clone();
        for &l in &copper {
            // The board layer that becomes layer `l` of the pattern.
            let from = frame.layer(l);
            let (shape, size) = pad
                .padstack
                .layer_shape(from)
                .map_or((&pad.shape, pad.size), |s| (&s.shape, s.size));
            shapes.push(if pad.layers.contains(from) {
                let (kind, exact) = match shape {
                    PadShape::Circle => ("Ellipse", true),
                    PadShape::Oval => ("Oval", true),
                    PadShape::Rect => ("Rect", true),
                    PadShape::RoundRect { .. } | PadShape::RoundRectAbs { .. } => ("RndRect", false),
                    PadShape::Trapezoid { .. } | PadShape::ChamferedRect { .. } => ("Rect", false),
                    PadShape::Custom { anchor_circle: true, .. } => ("Ellipse", false),
                    PadShape::Custom { .. } => ("Rect", false),
                };
                if !exact {
                    self.pad_note(
                        id,
                        "rounded, chamfered, trapezoid or custom pad shape written with a standard P-CAD shape",
                    );
                }
                let height = if matches!(shape, PadShape::Circle) { size.0 } else { size.1 };
                shape_entry("padShapeType", kind, size.0, height)
            } else {
                shape_entry("padShapeType", "Ellipse", 0, 0)
            });
        }

        let mut hole = 0;
        let mut plated = true;
        if let Some(d) = &pad.drill {
            hole = d.size.0.min(d.size.1);
            plated = pad.kind != PadKind::NpThruHole;
            if d.size.0 != d.size.1 {
                self.pad_note(id, "slot written as a round hole of the slot width");
            }
            if d.offset != Point::ZERO {
                self.pad_note(id, "hole offset from the pad centre is not written");
            }
        }
        let mut body = format!("(holeDiam {})", len(hole));
        if !plated {
            body.push_str("\n    (isHolePlated False)");
        }
        let last = shapes.len() - 1;
        body.push_str(&format!("\n    (padShape (layerNumRef 1) {})", shapes[0]));
        body.push_str(&format!("\n    (padShape (layerNumRef 2) {})", shapes[last]));
        let inner = &shapes[1..last];
        let same = inner.windows(2).all(|w| w[0] == w[1]);
        let none = shape_entry("padShapeType", "Ellipse", 0, 0);
        if same {
            let s = inner.first().unwrap_or(&none);
            body.push_str(&format!("\n    (padShape (layerType Signal) {s})"));
        } else {
            for (l, s) in self.layers.copper[1..last].iter().zip(inner) {
                body.push_str(&format!("\n    (padShape (layerNumRef {}) {s})", self.layers.num(*l)));
            }
        }
        let wanted = format!("P{}", self.pad_styles.list.len() + 1);
        self.pad_styles.add(&wanted, body)
    }

    fn via_style(&mut self, via: &Via) -> String {
        let copper = &self.layers.copper;
        let index = |l: LayerId, default: usize| copper.iter().position(|&c| c == l).unwrap_or(default);
        let a = index(via.layers.0, 0);
        let b = index(via.layers.1, copper.len() - 1);
        let (top, bottom) = (a.min(b), a.max(b));
        let (first, second) = (self.layers.num(copper[top]), self.layers.num(copper[bottom]));
        let through = top == 0 && bottom == copper.len() - 1;
        let shape = |l: LayerId| {
            let d = via.size_on(l);
            let kind = match via.shape_on(l) {
                PadShape::Circle => "Ellipse",
                PadShape::Oval => "Oval",
                _ => "Rect",
            };
            shape_entry("viaShapeType", kind, d, d)
        };
        let mut body = format!("(holeDiam {})", len(via.drill));
        if !through {
            body.push_str(&format!("\n    (startRange {first}) (endRange {second})"));
        }
        let span = &copper[top..=bottom];
        if through && span[1..span.len() - 1].windows(2).all(|w| shape(w[0]) == shape(w[1])) {
            body.push_str(&format!("\n    (viaShape (layerNumRef 1) {})", shape(LayerId::F_CU)));
            body.push_str(&format!("\n    (viaShape (layerNumRef 2) {})", shape(LayerId::B_CU)));
            if span.len() > 2 {
                body.push_str(&format!("\n    (viaShape (layerType Signal) {})", shape(span[1])));
            }
        } else {
            for &l in span {
                body.push_str(&format!("\n    (viaShape (layerNumRef {}) {})", self.layers.num(l), shape(l)));
            }
        }
        let wanted = format!("V{}", self.via_styles.list.len() + 1);
        self.via_styles.add(&wanted, body)
    }

    /// The pattern of `fp` and the pin name of each pad that is written.
    fn pattern<'p>(&mut self, fp: &'p Footprint, reference: &str) -> (String, Vec<(&'p Pad, String)>) {
        let frame = Frame::new(fp);
        let mut pins = Vec::new();
        let mut taken = HashSet::new();
        let mut renamed = false;
        let mut pads = String::new();
        for pad in &fp.pads {
            let id = format!("{reference}.{}", pad.number);
            if pad.kind == PadKind::Aperture {
                self.report.drop_object(format!("pad:{id}"), "aperture-only pad (paste or mask opening without copper)");
                continue;
            }
            let number = clean(&pad.number);
            let pin = unique(&mut taken, if number.is_empty() { "MP" } else { &number });
            renamed |= pin != pad.number;
            let style = self.pad_style(pad, &frame, &id);
            // Mirroring turns a symmetric shape the other way.
            let angle = if frame.flipped { frame.rotation - pad.angle } else { pad.angle - frame.rotation };
            pins.push((pad, pin.clone()));
            pads.push_str(&format!(
                "\n        (pad (padNum {}) (padStyleRef \"{style}\") {} (rotation {}) (defaultPinDes \"{pin}\"))",
                pins.len(),
                pt(frame.local(pad.pos)),
                degrees(angle)
            ));
        }
        if renamed {
            self.report.approx_object(
                format!("component:{reference}"),
                "repeated or empty pad numbers made unique",
            );
        }
        let mut layers: BTreeMap<u32, Vec<String>> = BTreeMap::new();
        for (_, g) in fp.board_graphics() {
            let items = self.shape(g, &|p| frame.local(p));
            if !items.is_empty() {
                layers.entry(self.layers.num(frame.layer(g.layer))).or_default().extend(items);
            }
        }
        let mut body = format!("(patternGraphicsNameRef \"Primary\")\n    (patternGraphicsDef\n      (patternGraphicsNameDef \"Primary\")\n      (multiLayer{pads}\n      )");
        for (n, mut items) in layers {
            // Instances of one part may store their graphics in different orders.
            items.sort();
            body.push_str(&format!("\n      (layerContents (layerNumRef {n})"));
            for i in items {
                body.push_str("\n        ");
                body.push_str(&i);
            }
            body.push_str("\n      )");
        }
        body.push_str("\n    )");
        let wanted = clean(&fp.lib_id);
        let wanted = if wanted.is_empty() { "PATTERN" } else { &wanted };
        (self.patterns.add(wanted, body), pins)
    }

    fn zone(&mut self, z: &Zone) {
        let id = format!("zone:{}", z.uuid);
        let Some(outline) = z.outline.first().filter(|r| r.len() >= 3) else {
            self.report.drop_object(id, "zone without an outline");
            return;
        };
        let ring = |w: &Self, r: &[Point]| points(&r.iter().map(|&p| w.at(p)).collect::<Vec<_>>());
        if let Some(k) = &z.keepout {
            if k.keep_in.is_some() || !(k.tracks || k.vias || k.pads || k.copperpour) {
                self.report.drop_object(id, "keep-in, height and placement areas have no P-CAD object");
                return;
            }
            self.report.approx_object(&id, "keep-out written without its list of kept-out object types");
        }
        let cutouts = self.board.zone_cutouts.get(&z.uuid);
        for l in z.layers.iter() {
            let outline = ring(self, outline);
            if z.keepout.is_some() {
                self.push(l, format!("(polyKeepOut (pcbPoly {outline}))"));
            } else if l.is_copper() {
                self.push(
                    l,
                    format!(
                        "(copperPour95 (pourType SolidPour){} (width {}) (pcbPoly {outline}))",
                        self.net_ref(z.net),
                        len(z.min_thickness)
                    ),
                );
            } else {
                self.push(l, format!("(pcbPoly {outline})"));
            }
            let holes = z.outline.iter().skip(1).map(Vec::as_slice);
            let more = cutouts.into_iter().flatten().filter(|(cl, _)| *cl == l).map(|(_, r)| r.as_slice());
            for hole in holes.chain(more).filter(|r| r.len() >= 3) {
                let hole = ring(self, hole);
                self.push(l, format!("(polyCutOut (pcbPoly {hole}))"));
            }
        }
        if z.keepout.is_none() {
            self.report.approx_object(
                id,
                "pour written as its outline; fill, clearance, thermals and priority are not: repour in P-CAD",
            );
        }
        self.report.exported_objects += 1;
    }

    /// Report the kinds of object this writer has no record for.
    fn report_unsupported(&mut self) {
        let b = self.board;
        let r = &mut self.report;
        for d in b.dimensions.iter() {
            r.drop_object(format!("dimension:{}", d.uuid), "dimensions are not written");
        }
        for l in b.leaders.iter() {
            r.drop_object(format!("leader:{}", l.uuid), "leaders are not written");
        }
        for t in b.tables.iter() {
            r.drop_object(format!("table:{}", t.uuid), "tables are not written");
        }
        for c in b.barcodes.iter().chain(b.footprints.iter().flat_map(|f| &f.barcodes)) {
            r.drop_object(format!("barcode:{}", c.content), "barcodes are not written");
        }
        let mut whole = |count: usize, item: &str, reason: &str| {
            if count > 0 {
                r.drop_object(format!("{item} ({count})"), reason);
            }
        };
        whole(b.wire_bonds.iter().count(), "wire bonds", "wire bonds are not written");
        whole(b.regions.iter().count(), "board regions", "board regions are not written");
        whole(b.bend_lines.len(), "bend lines", "bend lines are not written");
        whole(b.variants.iter().count(), "variants", "only the base design is written");
        whole(
            b.footprints.iter().filter(|f| f.user_fields().next().is_some()).count(),
            "component fields",
            "user fields of components are not written as attributes",
        );
        whole(
            b.footprints.iter().filter(|f| f.attrs.dnp).count(),
            "do-not-populate components",
            "the do-not-populate mark is not written",
        );
        let locked = b.tracks.iter().filter(|t| t.locked).count()
            + b.vias.iter().filter(|v| v.locked).count()
            + b.footprints.iter().filter(|f| f.locked).count();
        if locked > 0 {
            r.approx_object(format!("locked objects ({locked})"), "locks are not written");
        }
        r.losses.push(LossEntry {
            kind: LossKind::DroppedRule,
            item: "design rules".into(),
            location: SourceLocation::new(),
            reason: "design rules, net classes, stack data and mask, paste and via protection settings are not written".into(),
        });
    }
}

fn shape_entry(key: &str, kind: &str, w: Nm, h: Nm) -> String {
    format!("({key} {kind}) (shapeWidth {}) (shapeHeight {})", len(w), len(h))
}

/// The smallest and largest board coordinates of anything written.
fn bounds(board: &Board) -> (Point, Point) {
    let mut pts: Vec<(Point, Nm)> = Vec::new();
    let graphic = |g: &Graphic, pts: &mut Vec<(Point, Nm)>| match &g.geom {
        GraphicGeom::Simple(Shape::Segment { a, b } | Shape::Rect { a, b }) => pts.extend([(*a, 0), (*b, 0)]),
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
            pts.extend([(*start, 0), (*mid, 0), (*end, 0)]);
        }
        GraphicGeom::Simple(Shape::Circle { center, radius }) => pts.push((*center, *radius)),
        GraphicGeom::Poly(p) => pts.extend(p.iter().map(|&p| (p, 0))),
        GraphicGeom::Text { item, .. } => pts.push((item.at, 0)),
    };
    for f in board.footprints.iter() {
        pts.push((f.pos, 0));
        pts.extend(f.pads.iter().map(|p| (p.pos, p.size.0.max(p.size.1))));
        for (_, g) in f.board_graphics() {
            graphic(g, &mut pts);
        }
        for z in &f.zones {
            pts.extend(f.zone_on_board(z).outline.iter().flatten().map(|&p| (p, 0)));
        }
    }
    for g in board.graphics.iter() {
        graphic(g, &mut pts);
    }
    for t in board.tracks.iter() {
        match t.geom {
            TrackGeom::Segment { a, b } => pts.extend([(a, t.width), (b, t.width)]),
            TrackGeom::Arc { start, mid, end } => pts.extend([(start, t.width), (mid, t.width), (end, t.width)]),
        }
    }
    pts.extend(board.vias.iter().map(|v| (v.pos, v.size)));
    pts.extend(board.texts.iter().map(|t| (t.at, 0)));
    pts.extend(board.zones.iter().flat_map(|z| z.outline.iter().flatten()).map(|&p| (p, 0)));
    let Some(&(first, _)) = pts.first() else {
        return (Point::ZERO, Point::ZERO);
    };
    pts.iter().fold((first, first), |(lo, hi), &(p, r)| {
        (
            Point::new(lo.x.min(p.x - r), lo.y.min(p.y - r)),
            Point::new(hi.x.max(p.x + r), hi.y.max(p.y + r)),
        )
    })
}

/// Append `(head "name" body)` for each shared definition.
fn definitions(out: &mut String, head: &str, shared: &Shared) {
    for (name, body) in &shared.list {
        out.push_str(&format!("  ({head} \"{name}\"\n    {body}\n  )\n"));
    }
}

/// Serialize `board` into P-CAD ASCII PCB bytes and an [`ExportReport`].
pub fn write_pcad_ascii(
    board: &Board,
    _options: &ExportOptions,
) -> Result<(Vec<u8>, ExportReport), ExportError> {
    let (lo, hi) = bounds(board);
    // Whole millimetres, so that coordinates stay readable.
    let up = |v: Nm| (v + MM - 1).div_euclid(MM) * MM;
    let offset = Point::new(up(MARGIN - lo.x), up(MARGIN + hi.y));
    let mut taken_nets = HashSet::new();
    let net_names: Vec<String> = board
        .nets
        .iter()
        .map(|n| if n.is_empty() { String::new() } else { unique(&mut taken_nets, &clean(n)) })
        .collect();
    let mut w = Writer {
        board,
        layers: Layers::new(board),
        report: ExportReport::new("pcad"),
        offset,
        net_names,
        pad_styles: Shared::default(),
        via_styles: Shared::default(),
        text_styles: Shared::default(),
        patterns: Shared::default(),
        pad_notes: BTreeMap::new(),
        contents: BTreeMap::new(),
    };
    for (name, written) in board.nets.iter().zip(&w.net_names) {
        if written != name {
            w.report.approx_object(format!("net:{name}"), format!("renamed to {written}"));
        }
    }

    // Components: patterns, component definitions, instances and placements.
    let mut taken_refs = HashSet::new();
    let mut comp_defs: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut instances = String::new();
    let mut placements = String::new();
    let mut nodes: Vec<Vec<String>> = vec![Vec::new(); board.nets.len()];
    let mut footprint_texts = 0usize;
    for fp in board.footprints.iter() {
        let cleaned = clean(&fp.reference);
        let reference = unique(&mut taken_refs, if cleaned.is_empty() { "U?" } else { &cleaned });
        if reference != fp.reference {
            w.report.approx_object(
                format!("component:{reference}"),
                "empty, repeated or unwritable reference designator changed",
            );
        }
        let (pattern, pins) = w.pattern(fp, &reference);
        comp_defs
            .entry(pattern.clone())
            .or_insert_with(|| pins.iter().map(|(_, p)| p.clone()).collect());
        for (pad, pin) in &pins {
            if let Some(list) = nodes.get_mut(pad.net.0 as usize) {
                list.push(format!("(node \"{reference}\" \"{pin}\")"));
            }
        }
        instances.push_str(&format!(
            "  (compInst \"{reference}\" (compRef \"{pattern}\") (originalName \"{pattern}\") (compValue {}) (patternName \"{pattern}\"))\n",
            quoted(&fp.value)
        ));
        let frame = Frame::new(fp);
        let flipped = if frame.flipped { " (isFlipped True)" } else { "" };
        placements.push_str(&format!(
            "    (pattern (patternRef \"{pattern}\") (refDesRef \"{reference}\") {} (rotation {}){flipped})\n",
            pt(w.at(fp.pos)),
            degrees(frame.placement_rotation())
        ));
        w.report.exported_objects += 1;
        for (_, g) in fp.board_graphics() {
            if let GraphicGeom::Text { item, .. } = &g.geom {
                w.text(item, Some(fp));
                footprint_texts += 1;
            }
        }
    }
    if footprint_texts > 0 {
        w.report.approx_object(
            format!("footprint texts ({footprint_texts})"),
            "written as free board text: they do not move with their component",
        );
    }

    // Routing, graphics, pours and text.
    for t in board.tracks.iter() {
        let tail = format!(" (width {}){}", len(t.width), w.net_ref(t.net));
        let item = match t.geom {
            TrackGeom::Segment { a, b } => line(w.at(a), w.at(b), &tail),
            TrackGeom::Arc { start, mid, end } => arc(w.at(start), w.at(mid), w.at(end), &tail)
                .unwrap_or_else(|| {
                    w.report.approx_object(format!("track:{}", t.uuid), "collinear arc written as a line");
                    line(w.at(start), w.at(end), &tail)
                }),
        };
        w.push(t.layer, item);
        w.report.exported_objects += 1;
    }
    for g in board.graphics.iter() {
        if let GraphicGeom::Text { item, .. } = &g.geom {
            w.text(item, None);
            continue;
        }
        let offset = w.offset;
        let items = w.shape(g, &|p| Point::new(p.x + offset.x, offset.y - p.y));
        for i in items {
            w.push(g.layer, i);
        }
        w.report.exported_objects += 1;
    }
    for t in board.texts.iter() {
        w.text(t, None);
    }
    for z in board.zones.iter() {
        w.zone(z);
    }
    for fp in board.footprints.iter() {
        for z in &fp.zones {
            w.report.approx_object(
                format!("footprint_zone:{}", z.uuid),
                format!("zone of {} written on the board, not in its pattern", fp.reference),
            );
            w.zone(&fp.zone_on_board(z));
        }
    }
    let mut vias = String::new();
    for v in board.vias.iter() {
        let style = w.via_style(v);
        vias.push_str(&format!(
            "    (via (viaStyleRef \"{style}\") {}{})\n",
            pt(w.at(v.pos)),
            w.net_ref(v.net)
        ));
        w.report.exported_objects += 1;
    }
    for (reason, pads) in std::mem::take(&mut w.pad_notes) {
        let shown = pads.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
        let more = if pads.len() > 5 { ", ..." } else { "" };
        w.report
            .approx_object(format!("{} pad(s): {shown}{more}", pads.len()), reason);
    }
    w.report_unsupported();

    let mut out = String::from(
        "ACCEL_ASCII \"board.pcb\"\n\n\
         (asciiHeader\n  (asciiVersion 3 0)\n  (timeStamp 2000 1 1 0 0 0)\n  (program \"ticad\" \"1\")\n  (fileUnits mm)\n)\n\n\
         (library \"Library_1\"\n",
    );
    definitions(&mut out, "padStyleDef", &w.pad_styles);
    definitions(&mut out, "viaStyleDef", &w.via_styles);
    definitions(&mut out, "textStyleDef", &w.text_styles);
    for (name, body) in &w.patterns.list {
        out.push_str(&format!(
            "  (patternDefExtended \"{name}\"\n    (originalName \"{name}\")\n    {body}\n  )\n"
        ));
    }
    for (name, pins) in &comp_defs {
        out.push_str(&format!(
            "  (compDef \"{name}\"\n    (originalName \"{name}\")\n    (compHeader (numPins {}) (numParts 1))\n",
            pins.len()
        ));
        for (i, pin) in pins.iter().enumerate() {
            out.push_str(&format!(
                "    (compPin \"{pin}\" (partNum 1) (symPinNum {}) (gateEq 0) (pinEq 0))\n",
                i + 1
            ));
        }
        out.push_str(&format!(
            "    (attachedPattern (patternNum 1) (patternName \"{name}\") (numPads {})\n      (padPinMap\n",
            pins.len()
        ));
        for (i, pin) in pins.iter().enumerate() {
            out.push_str(&format!("        (padNum {}) (compPinRef \"{pin}\")\n", i + 1));
        }
        out.push_str("      )\n    )\n  )\n");
    }
    out.push_str(")\n\n(netlist \"Netlist_1\"\n");
    out.push_str(&instances);
    for (name, list) in w.net_names.iter().zip(&nodes) {
        if name.is_empty() {
            continue;
        }
        out.push_str(&format!("  (net \"{name}\"\n"));
        for n in list {
            out.push_str(&format!("    {n}\n"));
        }
        out.push_str("  )\n");
        w.report.exported_objects += 1;
    }
    let size = Point::new(up(hi.x - lo.x + 2 * MARGIN), up(hi.y - lo.y + 2 * MARGIN));
    out.push_str(&format!(
        ")\n\n(pcbDesign \"board\"\n  (pcbDesignHeader (workspaceSize {} {}))\n",
        len(size.x),
        len(size.y)
    ));
    for (n, name, kind) in &w.layers.defs {
        out.push_str(&format!(
            "  (layerDef {} (layerNum {n}) (layerType {kind}))\n",
            quoted(name)
        ));
    }
    out.push_str("  (multiLayer\n");
    out.push_str(&placements);
    out.push_str(&vias);
    out.push_str("  )\n");
    for (n, items) in &w.contents {
        out.push_str(&format!("  (layerContents (layerNumRef {n})\n"));
        for i in items {
            out.push_str("    ");
            out.push_str(i);
            out.push('\n');
        }
        out.push_str("  )\n");
    }
    out.push_str(")\n");
    // `clean` keeps every string within Latin-1, so each character is one byte.
    let bytes = out.chars().map(|c| u8::try_from(c).unwrap_or(b'?')).collect();
    Ok((bytes, w.report))
}
