//! SPECCTRA DSN design writer for external autorouters (`REQ_RTE_151`, `REQ_LIB_174`,
//! `ARCH_IO_008`).
//!
//! The layout follows the files KiCad writes. Lengths are micrometres with the y axis up, in
//! the board's absolute coordinates, and are written as exact decimals of the nanometre values.
//! The file states `(resolution um 1000)`, a grid of one nanometre, and `(unit um)` once each. A DSN string has no escape
//! sequences, so a `"` or `\` in a name is replaced and reported.

use std::collections::{BTreeMap, BTreeSet};

use ticad_fab::framework::OutputFile;
use ticad_model::geom::{arc_points, pad_polygon};
use ticad_model::{
    Board, Footprint, GraphicGeom, LayerId, NetId, Nm, Pad, PadKind, PadShape, Point, Shape,
    TrackGeom,
};
use ticad_sexpr::{to_compact, Sexpr};

use super::{ExportError, ExportOptions, ExportReport, Exporter};

/// Chord error used where an arc becomes line segments, in nanometres.
const ARC_ERR: f64 = 5_000.0;
/// The 0.1 um grid that most board coordinates lie on, in nanometres.
const GRID: f64 = 100.0;
/// Steps of the declared resolution in one micrometre: lengths are written to the nanometre.
const PER_UM: &str = "1000";
/// The line that declares the quote character. It holds a lone quote, so it is written as text
/// rather than through the s-expression writer.
const STRING_QUOTE: &str = "(string_quote \")";

/// The SPECCTRA DSN exporter.
#[derive(Debug, Clone, Copy, Default)]
pub struct DsnExporter;

impl Exporter for DsnExporter {
    fn id(&self) -> &'static str {
        "dsn"
    }

    fn name(&self) -> &'static str {
        "SPECCTRA DSN"
    }

    fn extension(&self) -> &'static str {
        "dsn"
    }

    fn files(
        &self,
        board: &Board,
        name: &str,
        _options: &ExportOptions,
    ) -> Result<(Vec<OutputFile>, ExportReport), ExportError> {
        let file = format!("{name}.dsn");
        let (text, report) = write_dsn(board, &file)?;
        Ok((vec![OutputFile { name: file, bytes: text.into_bytes() }], report))
    }
}

fn atom(s: impl Into<String>) -> Sexpr {
    Sexpr::atom(s)
}

fn list(head: &str, args: impl IntoIterator<Item = Sexpr>) -> Sexpr {
    let mut v = vec![atom(head)];
    v.extend(args);
    Sexpr::list(v)
}

/// Nanometres as micrometres, exactly.
fn um(nm: Nm) -> String {
    let a = nm.unsigned_abs();
    let mut s = String::new();
    if nm < 0 {
        s.push('-');
    }
    s.push_str(&(a / 1000).to_string());
    if !a.is_multiple_of(1000) {
        let frac = format!("{:03}", a % 1000);
        s.push('.');
        s.push_str(frac.trim_end_matches('0'));
    }
    s
}

fn um_atom(nm: Nm) -> Sexpr {
    atom(um(nm))
}

/// Round to nanometres, removing the floating-point noise of a rotation around the 0.1 um grid.
fn snap(v: f64) -> Nm {
    let g = (v / GRID).round() * GRID;
    if (v - g).abs() <= 2.0 {
        g as Nm
    } else {
        v.round() as Nm
    }
}

fn degrees(a: f64) -> String {
    let mut a = a.rem_euclid(360.0);
    if 360.0 - a < 5e-7 {
        a = 0.0;
    }
    let s = format!("{a:.6}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A board point in DSN coordinates (y up).
fn xy(p: Point) -> [Sexpr; 2] {
    [um_atom(p.x), um_atom(-p.y)]
}

/// Quoting of names, remembering which names had to be changed.
#[derive(Default)]
struct Names {
    changed: BTreeSet<String>,
    /// The written form of each name, so that two different names stay different.
    written: BTreeMap<String, String>,
    taken: BTreeSet<String>,
}

impl Names {
    fn token(&mut self, s: &str) -> String {
        let replaced: String = s
            .chars()
            .map(|c| match c {
                '"' => '\'',
                '\\' => '/',
                c if c.is_control() => ' ',
                c => c,
            })
            .collect();
        let clean = match self.written.get(s) {
            Some(c) => c.clone(),
            None => {
                let c = unique(&replaced, "_", &mut self.taken);
                self.written.insert(s.to_owned(), c.clone());
                c
            }
        };
        if clean != s {
            self.changed.insert(s.to_owned());
        }
        // `-` separates reference and pin in a pin reference.
        let quote = clean.is_empty()
            || clean.chars().any(|c| c.is_whitespace() || "()-{}#;".contains(c));
        if quote {
            format!("\"{clean}\"")
        } else {
            clean
        }
    }

    fn atom(&mut self, s: &str) -> Sexpr {
        atom(self.token(s))
    }
}

/// `base`, or `base::1`, `base::2` ... when `taken` already holds it.
fn unique(base: &str, sep: &str, taken: &mut BTreeSet<String>) -> String {
    let mut name = base.to_owned();
    let mut i = 0;
    while !taken.insert(name.clone()) {
        i += 1;
        name = format!("{base}{sep}{i}");
    }
    name
}

/// Padstacks of the library, each distinct geometry once.
#[derive(Default)]
struct Padstacks {
    by_key: BTreeMap<(String, String), String>,
    names: BTreeSet<String>,
    nodes: Vec<Sexpr>,
}

impl Padstacks {
    /// The name of the padstack with these `shapes`. `kind` keeps apart padstacks that must not
    /// be merged although their geometry is the same: pads from vias, and vias by drill.
    fn add(&mut self, kind: &str, base: &str, shapes: Vec<Sexpr>, names: &mut Names) -> String {
        let geometry: String = shapes.iter().map(to_compact).collect();
        if let Some(n) = self.by_key.get(&(kind.to_owned(), geometry.clone())) {
            return n.clone();
        }
        let name = unique(base, "_", &mut self.names);
        let mut node = vec![names.atom(&name)];
        node.extend(shapes.into_iter().map(|s| list("shape", [s])));
        node.push(list("attach", [atom("off")]));
        self.nodes.push(list("padstack", node));
        self.by_key.insert((kind.to_owned(), geometry), name.clone());
        name
    }
}

struct Writer<'a> {
    board: &'a Board,
    copper: Vec<LayerId>,
    layer_names: BTreeMap<LayerId, String>,
    names: Names,
    padstacks: Padstacks,
    report: ExportReport,
}

impl Writer<'_> {
    fn layer_name(&mut self, l: LayerId) -> Sexpr {
        let n = self.layer_names.get(&l).cloned().unwrap_or_else(|| l.name());
        self.names.atom(&n)
    }

    /// The via padstack spanning copper layers `from..=to` (indices into the copper stack).
    fn via(&mut self, from: usize, to: usize, size: Nm, drill: Nm) -> String {
        let mut shapes = Vec::new();
        let span: Vec<LayerId> = self.copper[from..=to].to_vec();
        for l in span {
            let layer = self.layer_name(l);
            shapes.push(list("circle", [layer, um_atom(size)]));
        }
        let base = format!("Via[{from}-{to}]_{}:{}_um", um(size), um(drill));
        self.padstacks.add(&base, &base, shapes, &mut self.names)
    }

    /// The geometry of a pad's copper on one layer, in the image frame (y up, front side).
    /// `shift` moves the shape away from the pin, in the pad's own frame.
    fn pad_shape(&mut self, pad: &Pad, layer: Sexpr, shift: Point, back: bool) -> (Sexpr, String) {
        // Pad-local coordinates are y down. A back-side image is mirrored, which cancels the
        // change of axis.
        let flip = |p: Point| {
            let p = p + shift;
            if back {
                p
            } else {
                Point::new(p.x, -p.y)
            }
        };
        let (w, h) = pad.size;
        let pts = |v: &[Point]| -> Vec<Sexpr> {
            v.iter().flat_map(|&p| {
                let p = flip(p);
                [um_atom(p.x), um_atom(p.y)]
            }).collect()
        };
        // A mirrored outline runs the other way round. One vertex order per outline lets equal
        // shapes share a padstack.
        let ring = |v: &[Point]| -> Vec<Sexpr> {
            let placed: Vec<Point> = v.iter().map(|&p| flip(p)).collect();
            canonical_ring(placed).iter().flat_map(|p| [um_atom(p.x), um_atom(p.y)]).collect()
        };
        match &pad.shape {
            PadShape::Circle => {
                let c = flip(Point::ZERO);
                let mut args = vec![layer, um_atom(w)];
                if c != Point::ZERO {
                    args.extend([um_atom(c.x), um_atom(c.y)]);
                }
                (list("circle", args), format!("Round_{}", um(w)))
            }
            PadShape::Rect => {
                let a = flip(Point::new(-w / 2, -h / 2));
                let b = flip(Point::new(w / 2, h / 2));
                let args = [
                    layer,
                    um_atom(a.x.min(b.x)),
                    um_atom(a.y.min(b.y)),
                    um_atom(a.x.max(b.x)),
                    um_atom(a.y.max(b.y)),
                ];
                (list("rect", args), format!("Rect_{}x{}", um(w), um(h)))
            }
            PadShape::Oval => {
                let half = (w - h).abs() / 2;
                let end = if w >= h { Point::new(half, 0) } else { Point::new(0, half) };
                let mut args = vec![layer, um_atom(w.min(h))];
                args.extend(pts(&[-end, end]));
                (list("path", args), format!("Oval_{}x{}", um(w), um(h)))
            }
            PadShape::Custom { .. } => {
                let hull = custom_hull(pad);
                let mut args = vec![layer, atom("0")];
                args.extend(ring(&hull));
                (list("polygon", args), format!("Custom_{}x{}", um(w), um(h)))
            }
            shape => {
                let kind = match shape {
                    PadShape::Trapezoid { .. } => "Trapz",
                    PadShape::ChamferedRect { .. } => "Chamfered",
                    _ => "RoundRect",
                };
                let local = Pad { pos: Point::ZERO, angle: 0.0, ..pad.clone() };
                let mut args = vec![layer, atom("0")];
                args.extend(ring(&pad_polygon(&local, ARC_ERR)));
                (list("polygon", args), format!("{kind}_{}x{}", um(w), um(h)))
            }
        }
    }

    /// The image of one footprint: its pins and drill keep-outs, in its own unrotated,
    /// front-side frame.
    fn image(&mut self, fp: &Footprint, back: bool) -> Vec<Sexpr> {
        let mut nodes = Vec::new();
        let layers = self.copper.len();
        let mut used = BTreeSet::new();
        for pad in &fp.pads {
            let on: Vec<usize> =
                (0..layers).filter(|&i| pad.layers.contains(self.copper[i])).collect();
            let offset = pad.drill.as_ref().map_or(Point::ZERO, |d| d.offset);
            let anchor = pad.pos + offset.rotated(pad.angle);
            let at = local_point(fp, back, anchor);

            // A round hole with no ring around it is an obstacle, not a pin.
            let hole = pad.drill.as_ref().map_or(0, |d| d.size.0);
            if matches!(pad.shape, PadShape::Circle) && (on.is_empty() || hole >= pad.size.0) {
                let d = hole.max(pad.size.0);
                for l in self.copper.clone() {
                    let layer = self.layer_name(l);
                    let circle = list("circle", [layer, um_atom(d), um_atom(at.x), um_atom(at.y)]);
                    nodes.push(list("keepout", [atom("\"\""), circle]));
                }
                continue;
            }
            // Paste and mask openings have nothing to route to.
            if on.is_empty() || pad.kind == PadKind::Aperture {
                continue;
            }

            let mut shapes = Vec::new();
            let mut base = String::new();
            let mut custom = false;
            let mut image_layers: Vec<usize> =
                on.iter().map(|&i| if back { layers - 1 - i } else { i }).collect();
            image_layers.sort_unstable();
            for i in image_layers {
                let board_layer = self.copper[if back { layers - 1 - i } else { i }];
                let seen = pad.on_layer(board_layer);
                let layer = self.layer_name(self.copper[i]);
                let (shape, desc) = self.pad_shape(&seen, layer, -offset, back);
                shapes.push(shape);
                if base.is_empty() {
                    base = desc;
                }
                custom |= matches!(seen.shape, PadShape::Custom { .. });
            }
            if custom {
                self.report.approx_object(
                    format!("pad {}.{}", fp.reference, pad.number),
                    "custom pad shape written as its convex hull",
                );
            }
            let top = on.contains(&if back { layers - 1 } else { 0 });
            let bottom = on.contains(&if back { 0 } else { layers - 1 });
            let side = match (top, bottom) {
                (true, true) => "A",
                (true, false) => "T",
                (false, true) => "B",
                (false, false) => "I",
            };
            let base = base.replacen('_', &format!("[{side}]Pad_"), 1) + "_um";
            let stack = self.padstacks.add("pad", &base, shapes, &mut self.names);

            let number = unique(&pad.number, "@", &mut used);
            let rotate = if back { fp.angle - pad.angle } else { pad.angle - fp.angle };
            let mut pin = vec![self.names.atom(&stack)];
            if degrees(rotate) != "0" {
                pin.push(list("rotate", [atom(degrees(rotate))]));
            }
            pin.extend([self.names.atom(&number), um_atom(at.x), um_atom(at.y)]);
            nodes.push(list("pin", pin));
        }
        nodes
    }
}

/// An absolute board point in the image frame of `fp`.
fn local_point(fp: &Footprint, back: bool, p: Point) -> Point {
    let (x, y) = ((p.x - fp.pos.x) as f64, (fp.pos.y - p.y) as f64);
    let (s, c) = fp.angle.to_radians().sin_cos();
    let (u, v) = (x * c + y * s, -x * s + y * c);
    Point::new(snap(u), snap(if back { -v } else { v }))
}

/// Convex hull, in the pad's own frame, of a custom pad's anchor and primitives.
fn custom_hull(pad: &Pad) -> Vec<Point> {
    let local = Pad { pos: Point::ZERO, angle: 0.0, ..pad.clone() };
    let mut pts = pad_polygon(&local, ARC_ERR);
    if let PadShape::Custom { prims, .. } = &pad.shape {
        for g in prims {
            let mut own: Vec<Point> = Vec::new();
            match &g.geom {
                GraphicGeom::Simple(Shape::Segment { a, b }) => own.extend([*a, *b]),
                GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
                    own.extend(arc_points(*start, *mid, *end, ARC_ERR))
                }
                GraphicGeom::Simple(Shape::Rect { a, b }) => {
                    own.extend([*a, Point::new(b.x, a.y), *b, Point::new(a.x, b.y)])
                }
                GraphicGeom::Simple(Shape::Circle { center, radius }) => {
                    for d in [(-1, -1), (-1, 1), (1, -1), (1, 1)] {
                        own.push(*center + Point::new(radius * d.0, radius * d.1));
                    }
                }
                GraphicGeom::Poly(p) => own.extend(p),
                GraphicGeom::Text { .. } => {}
            }
            let r = g.width / 2;
            for p in own {
                let p = (p - pad.pos).rotated(-pad.angle);
                for d in [(-1, -1), (-1, 1), (1, -1), (1, 1)] {
                    pts.push(p + Point::new(r * d.0, r * d.1));
                }
            }
        }
    }
    convex_hull(pts)
}

/// Monotone-chain convex hull.
fn convex_hull(mut pts: Vec<Point>) -> Vec<Point> {
    pts.sort_unstable();
    pts.dedup();
    if pts.len() < 3 {
        return pts;
    }
    let cross = |o: Point, a: Point, b: Point| {
        i128::from(a.x - o.x) * i128::from(b.y - o.y)
            - i128::from(a.y - o.y) * i128::from(b.x - o.x)
    };
    let mut hull: Vec<Point> = Vec::with_capacity(pts.len() + 1);
    for upper in [false, true] {
        let start = hull.len();
        for i in 0..pts.len() {
            let p = if upper { pts[pts.len() - 1 - i] } else { pts[i] };
            while hull.len() >= start + 2
                && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0
            {
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
    }
    hull
}

/// A closed `(path pcb 0 ...)` or `(polygon layer 0 ...)` point list.
/// The closed outline `v`, counter-clockwise from its lowest (x, y) vertex.
fn canonical_ring(mut v: Vec<Point>) -> Vec<Point> {
    if v.len() > 1 && v.first() == v.last() {
        v.pop();
    }
    let twice_area: i128 = (0..v.len())
        .map(|i| {
            let (a, b) = (v[i], v[(i + 1) % v.len()]);
            i128::from(a.x) * i128::from(b.y) - i128::from(b.x) * i128::from(a.y)
        })
        .sum();
    if twice_area < 0 {
        v.reverse();
    }
    if let Some(start) = (0..v.len()).min_by_key(|&i| (v[i].x, v[i].y)) {
        v.rotate_left(start);
    }
    v
}

fn closed(points: &[Point]) -> Vec<Sexpr> {
    points.iter().chain(points.first()).flat_map(|&p| xy(p)).collect()
}

/// The `boundary` node and the cut-outs inside the board.
fn boundary(board: &Board, report: &mut ExportReport) -> (Sexpr, Vec<Vec<Point>>) {
    let round = |ring: &[ticad_geom::prim::P]| -> Vec<Point> {
        ring.iter().map(|p| Point::new(p.x.round() as Nm, p.y.round() as Nm)).collect()
    };
    let bodies = ticad_geom::contour::chain(board).bodies;
    let mut outers: Vec<Vec<Point>> = bodies.iter().map(|b| round(&b.outer)).collect();
    let holes = bodies.iter().flat_map(|b| b.holes.iter().map(|h| round(h))).collect();
    if outers.is_empty() {
        report.approx_object(
            "board outline",
            "no closed Edge.Cuts outline: the bounding box of the board is the boundary",
        );
        let r = board.bbox();
        if !r.is_empty() {
            let (a, b) = (r.min, r.max);
            outers.push(vec![a, Point::new(b.x, a.y), b, Point::new(a.x, b.y)]);
        }
    }
    let paths = outers.iter().map(|o| {
        let mut args = vec![atom("pcb"), atom("0")];
        args.extend(closed(o));
        list("path", args)
    });
    (list("boundary", paths), holes)
}

/// Indented text of `e`: a list without nested lists stays on one line.
fn write_node(out: &mut String, e: &Sexpr, depth: usize) {
    out.extend(std::iter::repeat_n(' ', depth * 2));
    let nested = |x: &Sexpr| matches!(x, Sexpr::List(_));
    match e {
        Sexpr::List(items) if items.iter().any(nested) => {
            out.push('(');
            let head = items.iter().position(nested).unwrap_or(items.len());
            out.push_str(&items[..head].iter().map(to_compact).collect::<Vec<_>>().join(" "));
            out.push('\n');
            for item in &items[head..] {
                write_node(out, item, depth + 1);
            }
            out.extend(std::iter::repeat_n(' ', depth * 2));
            out.push(')');
        }
        Sexpr::Atom(a) if a == STRING_QUOTE => out.push_str(a),
        other => out.push_str(&to_compact(other)),
    }
    out.push('\n');
}

/// Component images: name, content, and the placements that use it.
type Images = Vec<(String, Vec<Sexpr>, Vec<Sexpr>)>;

/// Write `board` as a DSN design named `design`.
pub fn write_dsn(board: &Board, design: &str) -> Result<(String, ExportReport), ExportError> {
    let copper = board.copper_stack();
    if copper.is_empty() {
        return Err(ExportError("the board has no copper layer".into()));
    }
    let layer_names = board.layers.iter().map(|l| (l.id, l.name())).collect();
    let mut w = Writer {
        board,
        copper,
        layer_names,
        names: Names::default(),
        padstacks: Padstacks::default(),
        report: ExportReport::new("dsn"),
    };
    let board = w.board;
    let last = w.copper.len() - 1;

    // Images and placement.
    let mut images: Images = Vec::new();
    let mut image_index: BTreeMap<String, usize> = BTreeMap::new();
    let mut image_names = BTreeSet::new();
    let mut references = BTreeSet::new();
    // Pin references per net.
    let mut pins: BTreeMap<NetId, Vec<String>> = BTreeMap::new();
    for fp in &board.footprints {
        let back = fp.layer == LayerId::B_CU;
        let wanted = if fp.reference.is_empty() { "NOREF" } else { &fp.reference };
        let reference = unique(wanted, "_", &mut references);
        if reference != fp.reference {
            w.report.approx_object(
                format!("footprint {}", fp.reference),
                format!("duplicate or empty reference written as `{reference}`"),
            );
        }
        let content = w.image(fp, back);
        let base = if fp.lib_id.is_empty() { &fp.reference } else { &fp.lib_id };
        let key = std::iter::once(base.clone())
            .chain(content.iter().map(to_compact))
            .collect::<Vec<_>>()
            .join("\n");
        let index = *image_index.entry(key).or_insert_with(|| {
            let name = unique(base, "::", &mut image_names);
            images.push((name, content, Vec::new()));
            images.len() - 1
        });

        // The same duplicate-number suffixes as in the image.
        let mut used = BTreeSet::new();
        for pad in &fp.pads {
            let hole = pad.drill.as_ref().map_or(0, |d| d.size.0);
            let on_copper = w.copper.iter().any(|&l| pad.layers.contains(l));
            let keepout =
                matches!(pad.shape, PadShape::Circle) && (!on_copper || hole >= pad.size.0);
            if keepout || !on_copper || pad.kind == PadKind::Aperture {
                continue;
            }
            let number = unique(&pad.number, "@", &mut used);
            if !pad.net.is_none() {
                let pin = format!("{}-{}", w.names.token(&reference), w.names.token(&number));
                pins.entry(pad.net).or_default().push(pin);
            }
        }

        let mut place = vec![w.names.atom(&reference)];
        place.extend(xy(fp.pos));
        place.push(atom(if back { "back" } else { "front" }));
        // Specctra mirrors a back-side image left to right; ours is mirrored top to bottom.
        place.push(atom(degrees(if back { fp.angle + 180.0 } else { fp.angle })));
        if fp.locked {
            place.push(list("lock_type", [atom("position")]));
        }
        place.push(list("PN", [w.names.atom(&fp.value)]));
        images[index].2.push(list("place", place));
        w.report.exported_objects += 1;
    }

    // Net classes: one DSN class per distinct set of values actually applied.
    let default_via = (board.rules.via_size, board.rules.via_drill);
    let mut declared_vias = Vec::new();
    for c in board.rules.netclasses() {
        let size = c.via_diameter.unwrap_or(default_via.0);
        let drill = c.via_drill.unwrap_or(default_via.1);
        let name = w.via(0, last, size, drill);
        if c.name == "Default" {
            declared_vias.retain(|n| *n != name);
            declared_vias.insert(0, name);
        } else if !declared_vias.contains(&name) {
            declared_vias.push(name);
        }
    }
    if declared_vias.is_empty() {
        declared_vias.push(w.via(0, last, default_via.0, default_via.1));
    }

    // Existing wiring.
    let mut wiring = Vec::new();
    let kind = |locked: bool| list("type", [atom(if locked { "protect" } else { "route" })]);
    for t in &board.tracks {
        if !w.copper.contains(&t.layer) {
            continue;
        }
        let points = match t.geom {
            TrackGeom::Segment { a, b } => vec![a, b],
            TrackGeom::Arc { start, mid, end } => arc_points(start, mid, end, ARC_ERR),
        };
        let mut path = vec![w.layer_name(t.layer), um_atom(t.width)];
        path.extend(points.into_iter().flat_map(xy));
        let mut wire = vec![list("path", path)];
        if !t.net.is_none() {
            wire.push(list("net", [w.names.atom(board.net_name(t.net))]));
        }
        wire.push(kind(t.locked));
        wiring.push(list("wire", wire));
        w.report.exported_objects += 1;
    }
    for v in &board.vias {
        let index = |l: LayerId| w.copper.iter().position(|&c| c == l);
        let (Some(a), Some(b)) = (index(v.layers.0), index(v.layers.1)) else {
            w.report.drop_object(format!("via {}", v.uuid), "spans a layer that is not copper");
            continue;
        };
        let stack = w.via(a.min(b), a.max(b), v.size, v.drill);
        let mut via = vec![w.names.atom(&stack)];
        via.extend(xy(v.pos));
        if !v.net.is_none() {
            via.push(list("net", [w.names.atom(board.net_name(v.net))]));
        }
        via.push(kind(v.locked));
        wiring.push(list("via", via));
        w.report.exported_objects += 1;
    }

    // Structure.
    let mut structure = Vec::new();
    for (index, l) in w.copper.clone().into_iter().enumerate() {
        let power = board.layers.iter().any(|d| d.id == l && d.kind == "power");
        structure.push(list(
            "layer",
            [
                w.layer_name(l),
                list("type", [atom(if power { "power" } else { "signal" })]),
                list("property", [list("index", [atom(index.to_string())])]),
            ],
        ));
    }
    let (bounds, holes) = boundary(board, &mut w.report);
    structure.push(bounds);
    for hole in holes {
        let mut polygon = vec![atom("signal"), atom("0")];
        polygon.extend(closed(&hole));
        structure.push(list("keepout", [atom("\"\""), list("polygon", polygon)]));
    }
    let mut zones: Vec<_> = board.zones.iter().cloned().collect();
    zones.extend(board.footprint_zones());
    for z in &zones {
        // A teardrop is a fillet on existing copper; as a plane it would mislead the router.
        if z.teardrop {
            continue;
        }
        let Some(outline) = z.outline.first() else {
            continue;
        };
        let (head, net) = match z.keepout() {
            Some(k) => {
                let head = match (k.tracks, k.vias, k.footprints) {
                    (true, true, _) => "keepout",
                    (true, false, _) => "wire_keepout",
                    (false, true, _) => "via_keepout",
                    (false, false, true) => "place_keepout",
                    (false, false, false) => continue,
                };
                (head, atom("\"\""))
            }
            None if !z.net.is_none() => ("plane", w.names.atom(board.net_name(z.net))),
            None => continue,
        };
        for l in w.copper.clone() {
            if !z.layers.contains(l) {
                continue;
            }
            let mut polygon = vec![w.layer_name(l), atom("0")];
            polygon.extend(closed(outline));
            structure.push(list(head, [net.clone(), list("polygon", polygon)]));
        }
    }
    let rule = |width: Nm, clearance: Nm| {
        list("rule", [list("width", [um_atom(width)]), list("clearance", [um_atom(clearance)])])
    };

    // Network.
    type Values = (String, Nm, Nm, Nm, Nm);
    let mut nets = Vec::new();
    let mut classes: BTreeMap<Values, Vec<NetId>> = BTreeMap::new();
    for (net, refs) in &pins {
        let name = w.names.atom(board.net_name(*net));
        nets.push(list("net", [name, list("pins", refs.iter().map(atom))]));
        let p = board.net_params(*net);
        let pick = |v: Option<Nm>, d: Nm| v.filter(|&v| v > 0).unwrap_or(d);
        let values = (
            p.as_ref().map_or_else(|| "Default".to_owned(), |p| p.name.to_owned()),
            pick(p.as_ref().map(|p| p.track_width), board.rules.track_width),
            pick(p.as_ref().map(|p| p.clearance), board.rules.clearance),
            pick(p.as_ref().map(|p| p.via_diameter), default_via.0),
            pick(p.as_ref().map(|p| p.via_drill), default_via.1),
        );
        classes.entry(values).or_default().push(*net);
    }
    let mut class_names = BTreeSet::new();
    for ((class, width, clearance, size, drill), members) in classes {
        let via = w.via(0, last, size, drill);
        // A net in several classes can combine values that no single class has.
        if !declared_vias.contains(&via) {
            declared_vias.push(via.clone());
        }
        let name = unique(&class, "_", &mut class_names);
        let mut node = vec![w.names.atom(&name)];
        node.extend(members.iter().map(|&n| w.names.atom(board.net_name(n))));
        node.push(list("circuit", [list("use_via", [w.names.atom(&via)])]));
        node.push(rule(width, clearance));
        nets.push(list("class", node));
    }

    let vias: Vec<Sexpr> = declared_vias.iter().map(|n| w.names.atom(n)).collect();
    structure.push(list("via", vias));
    structure.push(rule(board.rules.track_width, board.rules.clearance));

    let copper_art = board
        .graphics
        .iter()
        .chain(board.footprints.iter().flat_map(|f| f.board_graphics().map(|(_, g)| g)))
        .filter(|g| w.copper.contains(&g.layer))
        .count();
    if copper_art > 0 {
        w.report.drop_object(
            format!("{copper_art} copper graphic(s) and text(s)"),
            "not written: the router does not see this copper",
        );
    }
    for name in std::mem::take(&mut w.names.changed) {
        w.report.approx_object(
            format!("name {name}"),
            "DSN strings cannot hold quotes, backslashes or line breaks: replaced",
        );
    }

    let mut placement = Vec::new();
    let mut library = Vec::new();
    for (name, content, places) in images {
        let mut component = vec![w.names.atom(&name)];
        component.extend(places);
        placement.push(list("component", component));
        let mut image = vec![w.names.atom(&name)];
        image.extend(content);
        library.push(list("image", image));
    }
    library.append(&mut w.padstacks.nodes);

    let design = w.names.atom(design);
    let pcb = list(
        "pcb",
        [
            design,
            list(
                "parser",
                [
                    atom(STRING_QUOTE),
                    list("space_in_quoted_tokens", [atom("on")]),
                    list("host_cad", [atom("\"ticad\"")]),
                    list("host_version", [atom(env!("CARGO_PKG_VERSION"))]),
                ],
            ),
            list("resolution", [atom("um"), atom(PER_UM)]),
            list("unit", [atom("um")]),
            list("structure", structure),
            list("placement", placement),
            list("library", library),
            list("network", nets),
            list("wiring", wiring),
        ],
    );
    let mut out = String::new();
    write_node(&mut out, &pcb, 0);
    Ok((out, w.report))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_are_exact_micrometres() {
        assert_eq!(um(0), "0");
        assert_eq!(um(1), "0.001");
        assert_eq!(um(-1_500), "-1.5");
        assert_eq!(um(123_456_789), "123456.789");
    }

    #[test]
    fn names_with_spaces_and_parentheses_are_quoted() {
        let mut n = Names::default();
        assert_eq!(n.token("GND"), "GND");
        assert_eq!(n.token("a b"), "\"a b\"");
        assert_eq!(n.token("Net-(C1)"), "\"Net-(C1)\"");
        assert_eq!(n.token(""), "\"\"");
        assert_eq!(n.token("5\" x"), "\"5' x\"");
        assert_eq!(n.changed.len(), 1);
    }

    #[test]
    fn mirrored_outlines_get_one_vertex_order() {
        let ring = |v: &[(Nm, Nm)]| canonical_ring(v.iter().map(|&(x, y)| Point::new(x, y)).collect());
        let square = ring(&[(0, 0), (10, 0), (10, 10), (0, 10)]);
        assert_eq!(ring(&[(10, 10), (10, 0), (0, 0), (0, 10)]), square);
        assert_eq!(ring(&[(0, 10), (10, 10), (10, 0), (0, 0), (0, 10)]), square);
    }

    #[test]
    fn hull_drops_inner_points() {
        let p = Point::new;
        let hull = convex_hull(vec![p(0, 0), p(4, 0), p(4, 4), p(0, 4), p(2, 2)]);
        assert_eq!(hull.len(), 4);
        assert!(!hull.contains(&p(2, 2)));
    }
}
