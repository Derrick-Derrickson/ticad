//! IDF 3.0 board (`.emn`) and library (`.emp`) files (REQ_LIB_141, REQ_LIB_142,
//! ARCH_MCAD_001).
//!
//! IDF coordinates are relative to the auxiliary (drill and placement) origin, with Y up. The
//! top side placement angle is the footprint angle.
//!
//! For the bottom side, the IDF library outline is rotated and then mirrored about the Y axis, so
//! the angle is counter-clockwise seen from the bottom. ticad and KiCad store a bottom footprint
//! mirrored about the X axis. Therefore the IDF angle is 180 degrees minus the footprint angle, as
//! the IDF exporter of KiCad writes it.
//!
//! [`write`] and [`read`] convert between a board and file text. [`plan_placements`] and
//! [`plan_outline`] return the changes of an import, which the engine applies as one commit.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fmt::Write as _;

use ticad_geom::contour::chain;
use ticad_model::area::RuleArea;
use ticad_model::board::{Board, Footprint, Graphic, GraphicGeom, Shape};
use ticad_model::geom::{arc_center, arc_points, pad_polygon};
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::units::{Nm, Point};

/// Joining tolerance for outline pieces (the DRC's chaining tolerance).
const JOIN_EPS: f64 = 10_000.0;
/// Two outlines or positions closer than this are the same.
const SAME_EPS: f64 = 1_000.0;
/// Angles are equal if the difference in degrees is at most this value.
const SAME_DEG: f64 = 0.001;
/// Two package outlines share one library entry if the point distances are at most this value.
/// Rotating a footprint back to the library frame rounds to the nanometre.
const PACKAGE_EPS: f64 = 2_000.0;
/// The largest length that is read, in nanometres. It keeps the geometry inside the range of `Nm`.
const MAX_LEN: f64 = 1e11;
/// IDF header dates are fixed so that the same board gives the same bytes.
const DATE: &str = "1970/01/01.00:00:00";

/// This error reports a failure to read or write IDF.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdfError(pub String);

impl fmt::Display for IdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for IdfError {}

fn err<T>(m: impl Into<String>) -> Result<T, IdfError> {
    Err(IdfError(m.into()))
}

/// This is the length unit of a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Units {
    #[default]
    Mm,
    Thou,
}

impl Units {
    /// This function accepts `mm` and `thou`, in any case.
    pub fn parse(s: &str) -> Option<Units> {
        match s.to_ascii_lowercase().as_str() {
            "mm" => Some(Units::Mm),
            "thou" => Some(Units::Thou),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Units::Mm => "MM",
            Units::Thou => "THOU",
        }
    }

    fn nm(self) -> f64 {
        match self {
            Units::Mm => 1e6,
            Units::Thou => 25_400.0,
        }
    }

    fn fmt(self, v: Nm) -> String {
        let decimals = match self {
            Units::Mm => 6,
            Units::Thou => 4,
        };
        number(v as f64 / self.nm(), decimals)
    }
}

fn number(v: f64, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    if s.starts_with('-') && s.bytes().all(|b| matches!(b, b'-' | b'0' | b'.')) {
        s[1..].to_owned()
    } else {
        s
    }
}

/// One record of an outline loop. `angle` is the included angle of the arc from the previous
/// point, counter-clockwise positive; 0 is a straight line. A full circle is two records: the
/// centre, then a point on the circle with angle 360.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub pos: Point,
    pub angle: f64,
}

/// A closed loop, in IDF coordinates.
pub type Loop = Vec<Vertex>;

/// This is one drilled hole.
#[derive(Clone, Debug, PartialEq)]
pub struct Hole {
    pub diameter: Nm,
    pub pos: Point,
    pub plated: bool,
    /// This is a reference designator, `BOARD`, `NOREFDES`, or `PANEL`.
    pub part: String,
    /// The values are `PIN`, `VIA`, `MTG`, `TOOL`, and free text.
    pub kind: String,
    pub owner: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum KeepoutKind {
    /// The string is the layer set: `TOP`, `BOTTOM`, `BOTH`, `INNER`, or `ALL`.
    Route(String),
    Via,
    /// The side is `TOP`, `BOTTOM`, or `BOTH`. The height is the maximum allowed part height.
    Place { side: String, height: Nm },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Keepout {
    pub kind: KeepoutKind,
    pub outline: Loop,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    #[default]
    Top,
    Bottom,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub package: String,
    pub part: String,
    pub refdes: String,
    pub pos: Point,
    /// Mounting offset above the board surface.
    pub offset: Nm,
    pub angle: f64,
    pub side: Side,
    /// The status is `PLACED`, `UNPLACED`, `ECAD`, or `MCAD`.
    pub status: String,
}

/// This is a library entry for a component outline and height.
#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub name: String,
    pub part: String,
    pub height: Nm,
    pub outline: Vec<Loop>,
    pub mechanical: bool,
}

/// This is the content of an `.emn` and `.emp` pair.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IdfBoard {
    pub name: String,
    pub units: Units,
    pub thickness: Nm,
    /// The board outline first (loop label 0), then the cut-outs.
    pub outline: Vec<Loop>,
    pub holes: Vec<Hole>,
    pub keepouts: Vec<Keepout>,
    pub placements: Vec<Placement>,
    pub packages: Vec<Package>,
}

// ----- board-frame geometry -----------------------------------------------------------------

/// This is one edge of a closed outline in board coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edge {
    Line(Point, Point),
    Arc(Point, Point, Point),
    Circle(Point, Nm),
}

impl Edge {
    fn ends(&self) -> (Point, Point) {
        match *self {
            Edge::Line(a, b) | Edge::Arc(a, _, b) => (a, b),
            Edge::Circle(c, r) => (Point::new(c.x + r, c.y), Point::new(c.x + r, c.y)),
        }
    }

    fn reversed(self) -> Edge {
        match self {
            Edge::Line(a, b) => Edge::Line(b, a),
            Edge::Arc(a, m, b) => Edge::Arc(b, m, a),
            c => c,
        }
    }

    /// This function returns true for equal edges in either direction.
    fn same(&self, other: &Edge, eps: f64) -> bool {
        let near = |a: Point, b: Point| a.dist(b) <= eps;
        match (*self, *other) {
            (Edge::Line(a, b), Edge::Line(c, d)) => (near(a, c) && near(b, d)) || (near(a, d) && near(b, c)),
            // The stored mid point may be anywhere on the arc, so compare the half-way points.
            (Edge::Arc(a, m, b), Edge::Arc(c, n, d)) => {
                near(arc_mid(a, b, sweep(a, m, b)), arc_mid(c, d, sweep(c, n, d)))
                    && ((near(a, c) && near(b, d)) || (near(a, d) && near(b, c)))
            }
            (Edge::Circle(a, r), Edge::Circle(b, s)) => near(a, b) && ((r - s).abs() as f64) <= eps,
            _ => false,
        }
    }

    fn sample(&self, out: &mut Vec<Point>) {
        match *self {
            Edge::Line(a, _) => out.push(a),
            Edge::Arc(a, m, b) => {
                let mut p = arc_points(a, m, b, 1_000.0);
                p.pop();
                out.extend(p);
            }
            Edge::Circle(c, r) => out.extend((0..64).map(|i| {
                let t = std::f64::consts::TAU * f64::from(i) / 64.0;
                Point::new(c.x + (r as f64 * t.cos()).round() as Nm, c.y + (r as f64 * t.sin()).round() as Nm)
            })),
        }
    }
}

/// This is a closed outline in board coordinates, with the source objects.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BoardLoop {
    pub edges: Vec<Edge>,
    /// These are the identifiers of the board-level `Edge.Cuts` graphics in the loop.
    pub graphics: Vec<String>,
    /// This flag is set if footprint graphics or a slotted hole form part of the loop.
    pub footprint: bool,
}

impl BoardLoop {
    fn points(&self) -> Vec<Point> {
        let mut v = Vec::new();
        for e in &self.edges {
            e.sample(&mut v);
        }
        v
    }

    fn matches(&self, other: &BoardLoop, eps: f64) -> bool {
        self.edges.len() == other.edges.len()
            && self.edges.iter().all(|e| other.edges.iter().any(|f| e.same(f, eps)))
            && other.edges.iter().all(|e| self.edges.iter().any(|f| e.same(f, eps)))
    }
}

fn signed_area(p: &[Point]) -> f64 {
    let mut a = 0.0;
    for i in 0..p.len() {
        let (u, v) = (p[i], p[(i + 1) % p.len()]);
        a += u.x as f64 * v.y as f64 - v.x as f64 * u.y as f64;
    }
    a / 2.0
}

fn inside(p: Point, poly: &[Point]) -> bool {
    let mut within = false;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x as f64 + (p.y - a.y) as f64 / (b.y - a.y) as f64 * (b.x - a.x) as f64;
            if (p.x as f64) < x {
                within = !within;
            }
        }
    }
    within
}

/// Where a piece of an outline came from: a board graphic, or nothing replaceable.
type Source<'a> = Option<&'a str>;

/// This function joins outline graphics into closed loops. Lines, arcs, and circles stay exact.
fn join<'a>(graphics: impl IntoIterator<Item = (&'a Graphic, Source<'a>)>) -> Result<Vec<BoardLoop>, IdfError> {
    let mut loops = Vec::new();
    let mut open: Vec<(Edge, Source)> = Vec::new();
    for (g, src) in graphics {
        let ring = |edges: Vec<Edge>| BoardLoop {
            edges,
            graphics: src.iter().map(|s| (*s).to_owned()).collect(),
            footprint: src.is_none(),
        };
        let polygon = |p: &[Point]| (0..p.len()).map(|i| Edge::Line(p[i], p[(i + 1) % p.len()])).filter(|e| e.ends().0 != e.ends().1).collect();
        match &g.geom {
            GraphicGeom::Simple(Shape::Segment { a, b }) if a != b => open.push((Edge::Line(*a, *b), src)),
            GraphicGeom::Simple(Shape::Segment { .. }) => {}
            GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
                let e = if arc_center(*start, *mid, *end).is_some() { Edge::Arc(*start, *mid, *end) } else { Edge::Line(*start, *end) };
                open.push((e, src));
            }
            GraphicGeom::Simple(Shape::Circle { center, radius }) => loops.push(ring(vec![Edge::Circle(*center, *radius)])),
            GraphicGeom::Simple(Shape::Rect { a, b }) => loops.push(ring(polygon(&[*a, Point::new(b.x, a.y), *b, Point::new(a.x, b.y)]))),
            GraphicGeom::Poly(p) => loops.push(ring(polygon(p))),
            GraphicGeom::Text { .. } => {}
        }
    }
    let mut used = vec![false; open.len()];
    for first in 0..open.len() {
        if used[first] {
            continue;
        }
        used[first] = true;
        let mut chain = vec![open[first]];
        let start = open[first].0.ends().0;
        let mut at = open[first].0.ends().1;
        while at.dist(start) > JOIN_EPS || (chain.len() == 1 && !matches!(chain[0].0, Edge::Arc(..))) {
            let next = (0..open.len())
                .filter(|&i| !used[i])
                .map(|i| {
                    let (a, b) = open[i].0.ends();
                    if at.dist(a) <= at.dist(b) { (i, at.dist(a), false) } else { (i, at.dist(b), true) }
                })
                .filter(|&(_, d, _)| d <= JOIN_EPS)
                .min_by(|x, y| x.1.total_cmp(&y.1));
            let Some((i, _, reverse)) = next else {
                return err(format!("the outline is not closed at ({:.3}, {:.3}) mm", at.x as f64 / 1e6, at.y as f64 / 1e6));
            };
            used[i] = true;
            let edge = if reverse { open[i].0.reversed() } else { open[i].0 };
            at = edge.ends().1;
            chain.push((edge, open[i].1));
        }
        loops.push(BoardLoop {
            edges: chain.iter().map(|c| c.0).collect(),
            graphics: chain.iter().filter_map(|c| c.1.map(str::to_owned)).collect(),
            footprint: chain.iter().any(|c| c.1.is_none()),
        });
    }
    Ok(loops)
}

/// The outline of a slotted (oval) drill, as two sides and two half circles.
fn slot_loops(f: &Footprint) -> impl Iterator<Item = BoardLoop> + '_ {
    f.pads.iter().filter_map(|p| {
        let d = p.drill.as_ref()?;
        let (w, h) = d.size;
        if w == h || w <= 0 || h <= 0 {
            return None;
        }
        let c = p.pos + d.offset.rotated(p.angle);
        let (long, r) = (w.max(h), w.min(h) / 2);
        let half = (long - 2 * r) / 2;
        let at = |along: Nm, across: Nm| {
            let local = if w > h { Point::new(along, across) } else { Point::new(-across, along) };
            c + local.rotated(p.angle)
        };
        Some(BoardLoop {
            edges: vec![
                Edge::Line(at(-half, -r), at(half, -r)),
                Edge::Arc(at(half, -r), at(half + r, 0), at(half, r)),
                Edge::Line(at(half, r), at(-half, r)),
                Edge::Arc(at(-half, r), at(-half - r, 0), at(-half, -r)),
            ],
            graphics: Vec::new(),
            footprint: true,
        })
    })
}

/// This function returns the loops that a footprint forms alone: its closed `Edge.Cuts` shapes
/// and its slots.
fn own_loops(f: &Footprint) -> Vec<BoardLoop> {
    let edge = || f.board_graphics().map(|(_, g)| g).filter(|g| g.layer == LayerId::EDGE_CUTS);
    let open = |g: &&Graphic| matches!(g.geom, GraphicGeom::Simple(Shape::Segment { .. } | Shape::Arc { .. }));
    let mut out = join(edge().filter(|g| !open(g)).map(|g| (g, None))).unwrap_or_default();
    // Pieces that stay open here belong to a loop with board graphics.
    out.extend(join(edge().filter(open).map(|g| (g, None))).unwrap_or_default());
    out.extend(slot_loops(f));
    out
}

/// This struct separates the exported loops from the loops with no IDF form.
struct Outlines {
    /// The outline, then the cut-outs.
    written: Vec<BoardLoop>,
    /// Further board bodies and islands inside cut-outs.
    dropped: usize,
}

fn outlines(b: &Board) -> Result<Outlines, IdfError> {
    if let Some(d) = chain(b).defects.first() {
        return err(format!("invalid board outline at ({:.3}, {:.3}) mm", d.pos.x / 1e6, d.pos.y / 1e6));
    }
    let mut pieces: Vec<(&Graphic, Source)> = b.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS).map(|g| (g, Some(g.uuid.as_str()))).collect();
    for f in b.footprints.iter() {
        pieces.extend(f.board_graphics().filter(|(_, g)| g.layer == LayerId::EDGE_CUTS).map(|(_, g)| (g, None)));
    }
    let mut loops = join(pieces)?;
    if loops.is_empty() {
        return err("the board has no outline on Edge.Cuts");
    }
    let shapes: Vec<Vec<Point>> = loops.iter().map(BoardLoop::points).collect();
    let areas: Vec<f64> = shapes.iter().map(|s| signed_area(s).abs()).collect();
    let outer = (0..loops.len()).max_by(|&i, &j| areas[i].total_cmp(&areas[j]).then(j.cmp(&i))).unwrap_or(0);
    let mut cutouts = Vec::new();
    let mut dropped = 0;
    for i in (0..loops.len()).filter(|&i| i != outer) {
        let p = shapes[i][0];
        let in_outer = inside(p, &shapes[outer]);
        let in_cutout = (0..loops.len()).any(|j| j != i && j != outer && areas[j] > areas[i] && inside(p, &shapes[j]));
        if in_outer && !in_cutout {
            cutouts.push(i);
        } else {
            dropped += 1;
        }
    }
    cutouts.sort_by_key(|&i| shapes[i].iter().map(|p| (p.x, p.y)).min());
    let mut written = vec![std::mem::take(&mut loops[outer])];
    written.extend(cutouts.into_iter().map(|i| std::mem::take(&mut loops[i])));
    written.extend(b.footprints.iter().flat_map(slot_loops));
    Ok(Outlines { written, dropped })
}

// ----- IDF frame -----------------------------------------------------------------------------

fn to_idf(p: Point, origin: Point) -> Point {
    Point::new(p.x - origin.x, origin.y - p.y)
}

fn to_board(p: Point, origin: Point) -> Point {
    Point::new(p.x + origin.x, origin.y - p.y)
}

/// This function returns the included angle of the arc a-m-b, in degrees, in a Y-up frame.
fn sweep(a: Point, m: Point, b: Point) -> f64 {
    let Some((cx, cy, _)) = arc_center(a, m, b) else { return 0.0 };
    let angle = |p: Point| (p.y as f64 - cy).atan2(p.x as f64 - cx).to_degrees();
    let to_end = (angle(b) - angle(a)).rem_euclid(360.0);
    let to_mid = (angle(m) - angle(a)).rem_euclid(360.0);
    if to_mid <= to_end {
        to_end
    } else {
        to_end - 360.0
    }
}

/// This function returns the midpoint of the arc from `a` to `b` in a Y-up frame.
fn arc_mid(a: Point, b: Point, deg: f64) -> Point {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let k = 0.5 / (deg.to_radians() / 2.0).tan();
    let (cx, cy) = (a.x as f64 + dx / 2.0 - dy * k, a.y as f64 + dy / 2.0 + dx * k);
    let (s, c) = (deg.to_radians() / 2.0).sin_cos();
    let (rx, ry) = (a.x as f64 - cx, a.y as f64 - cy);
    Point::new((cx + rx * c - ry * s).round() as Nm, (cy + rx * s + ry * c).round() as Nm)
}

/// This function converts a loop to IDF records with the requested winding. The `map` closure
/// converts each point to a Y-up frame.
fn idf_loop(edges: &[Edge], map: &dyn Fn(Point) -> Point, ccw: bool) -> Loop {
    if let [Edge::Circle(c, r)] = edges {
        let c = map(*c);
        return vec![Vertex { pos: c, angle: 0.0 }, Vertex { pos: Point::new(c.x + r, c.y), angle: 360.0 }];
    }
    let mut mapped: Vec<Edge> = edges
        .iter()
        .map(|e| match *e {
            Edge::Line(a, b) => Edge::Line(map(a), map(b)),
            Edge::Arc(a, m, b) => Edge::Arc(map(a), map(m), map(b)),
            Edge::Circle(c, r) => Edge::Circle(map(c), r),
        })
        .collect();
    let mut points = Vec::new();
    for e in &mapped {
        e.sample(&mut points);
    }
    if (signed_area(&points) > 0.0) != ccw {
        mapped.reverse();
        for e in &mut mapped {
            *e = e.reversed();
        }
    }
    // Start at the lowest (x, y) so that the same shape is always written the same way.
    let first = (0..mapped.len()).min_by_key(|&i| (mapped[i].ends().0.x, mapped[i].ends().0.y)).unwrap_or(0);
    mapped.rotate_left(first);
    let mut out: Loop = mapped.first().map(|e| Vertex { pos: e.ends().0, angle: 0.0 }).into_iter().collect();
    for e in &mapped {
        let angle = match *e {
            Edge::Arc(a, m, b) => sweep(a, m, b),
            _ => 0.0,
        };
        out.push(Vertex { pos: e.ends().1, angle });
    }
    // The last point copies the first point, so a gap within the joining tolerance closes.
    if let (Some(start), Some(last)) = (out.first().map(|v| v.pos), out.last_mut()) {
        last.pos = start;
    }
    out
}

/// This function converts an IDF loop to edges in board coordinates.
fn board_edges(l: &Loop, origin: Point) -> Result<Vec<Edge>, IdfError> {
    if let [c, p] = l.as_slice()
        && (p.angle.abs() - 360.0).abs() < SAME_DEG
    {
        return Ok(vec![Edge::Circle(to_board(c.pos, origin), c.pos.dist(p.pos).round() as Nm)]);
    }
    let mut out = Vec::new();
    for w in l.windows(2) {
        let (a, b) = (w[0].pos, w[1].pos);
        if a == b {
            continue;
        }
        if (w[1].angle.abs() - 360.0).abs() < SAME_DEG {
            return err("an outline loop in the file has a full circle among other points");
        }
        out.push(if w[1].angle.abs() < SAME_DEG {
            Edge::Line(to_board(a, origin), to_board(b, origin))
        } else {
            Edge::Arc(to_board(a, origin), to_board(arc_mid(a, b, w[1].angle), origin), to_board(b, origin))
        });
    }
    match (l.first(), l.last()) {
        (Some(a), Some(b)) if out.len() >= 2 && a.pos.dist(b.pos) <= JOIN_EPS => Ok(out),
        _ => err("an outline loop in the file is not closed"),
    }
}

fn norm_deg(a: f64) -> f64 {
    let a = (a.rem_euclid(360.0) * 1e6).round() / 1e6;
    if a >= 360.0 { 0.0 } else { a }
}

// ----- export --------------------------------------------------------------------------------

/// This function removes quotes and line breaks from a name, and replaces an empty name.
fn clean(s: &str, or: &str) -> String {
    let s: String = s.chars().map(|c| if c == '"' || c.is_control() { '\'' } else { c }).collect();
    if s.is_empty() { or.to_owned() } else { s }
}

fn route_layers(b: &Board, set: LayerSet) -> Vec<String> {
    let copper: Vec<LayerId> = b.layers.iter().map(|l| l.id).filter(|l| l.is_copper()).collect();
    if !copper.is_empty() && copper.iter().all(|l| set.contains(*l)) {
        return vec!["ALL".into()];
    }
    let (top, bottom) = (set.contains(LayerId::F_CU), set.contains(LayerId::B_CU));
    let inner = copper.iter().any(|l| *l != LayerId::F_CU && *l != LayerId::B_CU && set.contains(*l));
    let mut out = Vec::new();
    match (top, bottom) {
        (true, true) => out.push("BOTH".to_owned()),
        (true, false) => out.push("TOP".to_owned()),
        (false, true) => out.push("BOTTOM".to_owned()),
        (false, false) => {}
    }
    if inner {
        out.push("INNER".to_owned());
    }
    out
}

fn keepouts(b: &Board, origin: Point, notes: &mut Vec<String>) -> Vec<Keepout> {
    let mut out = Vec::new();
    for a in b.areas() {
        let Some(out_ring) = a.outline.first().filter(|r| r.len() >= 3) else { continue };
        let edges: Vec<Edge> = (0..out_ring.len()).map(|i| Edge::Line(out_ring[i], out_ring[(i + 1) % out_ring.len()])).collect();
        let outline = idf_loop(&edges, &|p| to_idf(p, origin), true);
        let before = out.len();
        keepouts_of(b, &a, &outline, &mut out);
        let label = if a.name.is_empty() { a.uuid.as_str() } else { a.name.as_str() };
        if out.len() > before && a.outline.len() > 1 {
            notes.push(format!("keep-out {label}: holes in its outline are not written"));
        }
        if a.keep_in.is_some() || a.height.is_some_and(|h| h.top.min.is_some() || h.bottom.min.is_some()) {
            notes.push(format!("area {label}: keep-ins and minimum heights have no IDF keep-out"));
        }
    }
    out
}

fn keepouts_of(b: &Board, a: &RuleArea, outline: &Loop, out: &mut Vec<Keepout>) {
    let mut push = |kind| out.push(Keepout { kind, outline: outline.clone() });
    if a.forbids.track {
        for layers in route_layers(b, a.layers) {
            push(KeepoutKind::Route(layers));
        }
    }
    if a.forbids.via {
        push(KeepoutKind::Via);
    }
    if a.forbids.footprint {
        let side = match (a.layers.contains(LayerId::F_CU), a.layers.contains(LayerId::B_CU)) {
            (true, false) => "TOP",
            (false, true) => "BOTTOM",
            _ => "BOTH",
        };
        push(KeepoutKind::Place { side: side.into(), height: 0 });
    }
    if let Some(h) = a.height {
        for (side, max) in [("TOP", h.top.max), ("BOTTOM", h.bottom.max)] {
            if let Some(height) = max {
                push(KeepoutKind::Place { side: side.into(), height });
            }
        }
    }
}

/// This function returns the courtyard in the library frame (top view, Y up). The pad bounding
/// box replaces a missing or open courtyard.
fn package_outline(f: &Footprint) -> Loop {
    let bottom = f.layer == LayerId::B_CU;
    let local = |p: Point| {
        let l = (p - f.pos).rotated(-f.angle);
        Point::new(l.x, if bottom { l.y } else { -l.y })
    };
    let side = if bottom { LayerId::B_CRTYD } else { LayerId::F_CRTYD };
    let courtyard = join(f.graphics.iter().filter(|g| g.layer == side).map(|g| (g, None)))
        .ok()
        .and_then(|loops| loops.into_iter().max_by(|a, b| signed_area(&a.points()).abs().total_cmp(&signed_area(&b.points()).abs())));
    if let Some(c) = courtyard.filter(|c| !c.edges.is_empty()) {
        return idf_loop(&c.edges, &local, true);
    }
    // The pad corners are turned into the library frame first, so a turned part is not enlarged.
    let corners: Vec<Point> = f.pads.iter().flat_map(|p| pad_polygon(p, 5_000.0)).map(local).collect();
    let (mut min, mut max) = (Point::new(Nm::MAX, Nm::MAX), Point::new(Nm::MIN, Nm::MIN));
    for p in &corners {
        min = Point::new(min.x.min(p.x), min.y.min(p.y));
        max = Point::new(max.x.max(p.x), max.y.max(p.y));
    }
    if corners.is_empty() {
        // Nothing to measure: a 1 mm square at the origin.
        (min, max) = (Point::new(-500_000, -500_000), Point::new(500_000, 500_000));
    }
    let ring = [min, Point::new(max.x, min.y), max, Point::new(min.x, max.y), min];
    ring.iter().map(|&pos| Vertex { pos, angle: 0.0 }).collect()
}

fn same_outline(a: &[Loop], b: &[Loop]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.len() == b.len() && a.iter().zip(b).all(|(u, v)| u.pos.dist(v.pos) <= PACKAGE_EPS && (u.angle - v.angle).abs() < 0.1)
        })
}

/// This function returns the IDF content of `board`, with notes on omitted or approximated data.
pub fn from_board(board: &Board, name: &str, units: Units) -> Result<(IdfBoard, Vec<String>), IdfError> {
    let origin = board.origins.aux;
    let frame = |p: Point| to_idf(p, origin);
    let mut notes = Vec::new();
    let loops = outlines(board)?;
    if loops.dropped > 0 {
        notes.push(format!("{} outline(s) outside the board body or inside a cut-out are not written", loops.dropped));
    }
    let mut out = IdfBoard {
        name: clean(name, "board"),
        units,
        thickness: board.stack.total_thickness(),
        outline: loops.written.iter().enumerate().map(|(i, l)| idf_loop(&l.edges, &frame, i == 0)).collect(),
        keepouts: keepouts(board, origin, &mut notes),
        ..IdfBoard::default()
    };
    let mut no_height = Vec::new();
    for f in board.footprints.iter() {
        let refdes = clean(&f.reference, "NOREFDES");
        for p in f.pads.iter() {
            // Slotted holes are cut-outs: IDF holes are round.
            let Some(d) = p.drill.as_ref().filter(|d| d.size.0 == d.size.1 && d.size.0 > 0) else { continue };
            let plated = p.is_plated();
            out.holes.push(Hole {
                diameter: d.size.0,
                pos: frame(p.pos + d.offset.rotated(p.angle)),
                plated,
                part: refdes.clone(),
                kind: if plated && !p.number.is_empty() { "PIN" } else { "MTG" }.into(),
                owner: "ECAD".into(),
            });
        }
        let side = if f.layer == LayerId::B_CU { Side::Bottom } else { Side::Top };
        let base = clean(f.lib_id.rsplit(':').next().unwrap_or_default(), "NOGEOM");
        let part = clean(&f.value, &base);
        let height = f.heights.footprint.map_or(0, |h| h.max);
        if f.heights.footprint.is_none() {
            no_height.push(refdes.as_str().to_owned());
        }
        let outline = vec![package_outline(f)];
        let mut package = base.clone();
        let mut n = 1;
        loop {
            match out.packages.iter().find(|p| p.name == package && p.part == part) {
                None => {
                    out.packages.push(Package { name: package.clone(), part: part.clone(), height, outline, mechanical: false });
                    break;
                }
                Some(p) if p.height == height && same_outline(&p.outline, &outline) => break,
                Some(_) => {
                    n += 1;
                    package = format!("{base}_{n}");
                }
            }
        }
        out.placements.push(Placement {
            package,
            part,
            refdes,
            pos: frame(f.pos),
            offset: 0,
            angle: norm_deg(if side == Side::Bottom { 180.0 - f.angle } else { f.angle }),
            side,
            status: if is_locked(board, f) { "ECAD" } else { "PLACED" }.into(),
        });
    }
    if !no_height.is_empty() {
        notes.push(format!("no component height, written as 0: {}", no_height.join(", ")));
    }
    Ok((out, notes))
}

/// This function returns true for a locked footprint.
fn is_locked(b: &Board, f: &Footprint) -> bool {
    f.locked || b.locks.contains(&f.uuid)
}

fn write_loop(out: &mut String, label: usize, l: &Loop, u: Units) {
    for v in l {
        let _ = writeln!(out, "{label} {} {} {}", u.fmt(v.pos.x), u.fmt(v.pos.y), number(v.angle, 6));
    }
}

/// This function returns the text of the `.emn` and `.emp` files of `idf`.
pub fn format(idf: &IdfBoard) -> (String, String) {
    let u = idf.units;
    let mut o = String::new();
    let _ = writeln!(o, ".HEADER\nBOARD_FILE 3.0 \"ticad\" {DATE} 1\n\"{}\" {}\n.END_HEADER", idf.name, u.name());
    let _ = writeln!(o, ".BOARD_OUTLINE ECAD\n{}", u.fmt(idf.thickness));
    for (label, l) in idf.outline.iter().enumerate() {
        write_loop(&mut o, label, l, u);
    }
    o.push_str(".END_BOARD_OUTLINE\n.DRILLED_HOLES\n");
    for h in &idf.holes {
        let part = if matches!(h.part.as_str(), "BOARD" | "NOREFDES" | "PANEL") { h.part.clone() } else { format!("\"{}\"", h.part) };
        let plating = if h.plated { "PTH" } else { "NPTH" };
        let _ = writeln!(o, "{} {} {} {plating} {part} {} {}", u.fmt(h.diameter), u.fmt(h.pos.x), u.fmt(h.pos.y), h.kind, h.owner);
    }
    o.push_str(".END_DRILLED_HOLES\n");
    for k in &idf.keepouts {
        let section = match &k.kind {
            KeepoutKind::Route(layers) => {
                let _ = writeln!(o, ".ROUTE_KEEPOUT ECAD\n{layers}");
                "ROUTE_KEEPOUT"
            }
            KeepoutKind::Via => {
                o.push_str(".VIA_KEEPOUT ECAD\n");
                "VIA_KEEPOUT"
            }
            KeepoutKind::Place { side, height } => {
                let _ = writeln!(o, ".PLACE_KEEPOUT ECAD\n{side} {}", u.fmt(*height));
                "PLACE_KEEPOUT"
            }
        };
        write_loop(&mut o, 0, &k.outline, u);
        let _ = writeln!(o, ".END_{section}");
    }
    o.push_str(".PLACEMENT\n");
    for p in &idf.placements {
        let side = if p.side == Side::Top { "TOP" } else { "BOTTOM" };
        let _ = writeln!(o, "\"{}\" \"{}\" \"{}\"", p.package, p.part, p.refdes);
        let _ = writeln!(o, "{} {} {} {} {side} {}", u.fmt(p.pos.x), u.fmt(p.pos.y), u.fmt(p.offset), number(p.angle, 6), p.status);
    }
    o.push_str(".END_PLACEMENT\n");
    let mut lib = String::new();
    let _ = writeln!(lib, ".HEADER\nLIBRARY_FILE 3.0 \"ticad\" {DATE} 1\n.END_HEADER");
    for p in &idf.packages {
        let section = if p.mechanical { "MECHANICAL" } else { "ELECTRICAL" };
        let _ = writeln!(lib, ".{section}\n\"{}\" \"{}\" {} {}", p.name, p.part, u.name(), u.fmt(p.height));
        for (label, l) in p.outline.iter().enumerate() {
            write_loop(&mut lib, label, l, u);
        }
        let _ = writeln!(lib, ".END_{section}");
    }
    (o, lib)
}

/// This function returns the `.emn` and `.emp` text of `board`, in millimetres.
pub fn write(board: &Board) -> Result<(String, String), IdfError> {
    Ok(format(&from_board(board, "board", Units::Mm)?.0))
}

// ----- reading -------------------------------------------------------------------------------

/// This function splits a line into words. Quoted words may contain spaces.
fn words(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_whitespace() {
            chars.next();
        } else if c == '"' {
            chars.next();
            out.push(chars.by_ref().take_while(|&c| c != '"').collect());
        } else {
            let mut w = String::new();
            while let Some(&c) = chars.peek().filter(|c| !c.is_whitespace()) {
                w.push(c);
                chars.next();
            }
            out.push(w);
        }
    }
    out
}

struct Section {
    name: String,
    /// Line of the section's first record.
    line: usize,
    /// (line number, words)
    records: Vec<(usize, Vec<String>)>,
}

fn sections(text: &str, file: &str) -> Result<Vec<Section>, IdfError> {
    let mut out = Vec::new();
    let mut open: Option<Section> = None;
    // Some Windows tools start the file with a byte order mark.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix('.') {
            let mut w = words(rest);
            if w.is_empty() {
                return err(format!("{file}:{}: empty section name", i + 1));
            }
            let name = w.remove(0).to_ascii_uppercase();
            match open.take() {
                None => open = Some(Section { name, line: i + 1, records: Vec::new() }),
                Some(s) if name == format!("END_{}", s.name) => out.push(s),
                Some(s) => return err(format!("{file}:{}: .{name} inside .{}", i + 1, s.name)),
            }
        } else if let Some(s) = open.as_mut() {
            s.records.push((i + 1, words(line)));
        } else {
            return err(format!("{file}:{}: a record outside any section", i + 1));
        }
    }
    match open {
        Some(s) => err(format!("{file}: .{} has no end", s.name)),
        None => Ok(out),
    }
}

/// This is the current record, with the file name and line number for error messages.
struct Rec<'a> {
    file: &'a str,
    line: usize,
    words: &'a [String],
}

impl Rec<'_> {
    fn word(&self, i: usize) -> Result<&str, IdfError> {
        self.words.get(i).map(String::as_str).ok_or_else(|| IdfError(format!("{}:{}: too few fields", self.file, self.line)))
    }

    fn num(&self, i: usize) -> Result<f64, IdfError> {
        let w = self.word(i)?;
        w.parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && v.abs() < 1e9)
            .ok_or_else(|| IdfError(format!("{}:{}: '{w}' is not a number", self.file, self.line)))
    }

    fn len(&self, i: usize, u: Units) -> Result<Nm, IdfError> {
        let v = self.num(i)? * u.nm();
        if v.abs() > MAX_LEN {
            return err(format!("{}:{}: a length is more than 100 m", self.file, self.line));
        }
        Ok(v.round() as Nm)
    }
}

fn units(r: &Rec, i: usize) -> Result<Units, IdfError> {
    let w = r.word(i)?;
    Units::parse(w).ok_or_else(|| IdfError(format!("{}:{}: unsupported units '{w}'", r.file, r.line)))
}

/// This function reads `label x y angle` records and returns the loops in label order.
fn read_loops<'a>(records: impl Iterator<Item = Rec<'a>>, u: Units) -> Result<Vec<Loop>, IdfError> {
    let mut loops: BTreeMap<i64, Loop> = BTreeMap::new();
    for r in records {
        // Property records may follow a library outline.
        if r.word(0)?.eq_ignore_ascii_case("PROP") {
            continue;
        }
        let v = Vertex { pos: Point::new(r.len(1, u)?, r.len(2, u)?), angle: r.num(3)? };
        if v.angle.abs() > 360.0 {
            return err(format!("{}:{}: an arc angle is more than 360 degrees", r.file, r.line));
        }
        loops.entry(r.num(0)? as i64).or_default().push(v);
    }
    Ok(loops.into_values().collect())
}

/// This function reads the text of an `.emn` board file and an `.emp` library file. The `emp`
/// text may be empty.
pub fn read(emn: &str, emp: &str) -> Result<IdfBoard, IdfError> {
    let mut out = IdfBoard::default();
    let mut header = false;
    for s in sections(emn, "emn")? {
        let recs: Vec<Rec> = s.records.iter().map(|(line, words)| Rec { file: "emn", line: *line, words }).collect();
        let rec = |i: usize| recs.get(i).ok_or_else(|| IdfError(format!("emn:{}: .{} is too short", s.line, s.name)));
        let u = out.units;
        if !header && s.name != "HEADER" {
            return err("emn: the file does not start with .HEADER");
        }
        match s.name.as_str() {
            "HEADER" => {
                let first = rec(0)?;
                if !first.word(0)?.eq_ignore_ascii_case("BOARD_FILE") || !first.word(1)?.starts_with("3.") && first.word(1)? != "3" {
                    return err("emn: not an IDF 3.0 board file");
                }
                out.name = rec(1)?.word(0)?.to_owned();
                out.units = units(rec(1)?, 1)?;
                header = true;
            }
            "BOARD_OUTLINE" => {
                out.thickness = rec(0)?.len(0, u)?;
                out.outline = read_loops(recs.into_iter().skip(1), u)?;
            }
            "DRILLED_HOLES" => {
                for r in &recs {
                    out.holes.push(Hole {
                        diameter: r.len(0, u)?,
                        pos: Point::new(r.len(1, u)?, r.len(2, u)?),
                        plated: r.word(3)?.eq_ignore_ascii_case("PTH"),
                        part: r.word(4)?.to_owned(),
                        kind: r.word(5)?.to_owned(),
                        owner: r.words.get(6).cloned().unwrap_or_else(|| "UNOWNED".into()),
                    });
                }
            }
            "VIA_KEEPOUT" => {
                for outline in read_loops(recs.into_iter(), u)? {
                    out.keepouts.push(Keepout { kind: KeepoutKind::Via, outline });
                }
            }
            "ROUTE_KEEPOUT" | "PLACE_KEEPOUT" => {
                let first = rec(0)?;
                let kind = if s.name == "ROUTE_KEEPOUT" {
                    KeepoutKind::Route(first.word(0)?.to_ascii_uppercase())
                } else {
                    let height = if first.words.len() > 1 { first.len(1, u)? } else { 0 };
                    KeepoutKind::Place { side: first.word(0)?.to_ascii_uppercase(), height }
                };
                for outline in read_loops(recs.into_iter().skip(1), u)? {
                    out.keepouts.push(Keepout { kind: kind.clone(), outline });
                }
            }
            "PLACEMENT" => {
                for pair in recs.chunks(2) {
                    let [name, at] = pair else {
                        let line = pair.first().map_or(s.line, |r| r.line);
                        return err(format!("emn:{line}: a placement has only one of its two records"));
                    };
                    let side = match at.word(4)?.to_ascii_uppercase().as_str() {
                        "TOP" => Side::Top,
                        "BOTTOM" => Side::Bottom,
                        other => return err(format!("emn:{}: unknown board side '{other}'", at.line)),
                    };
                    out.placements.push(Placement {
                        package: name.word(0)?.to_owned(),
                        part: name.word(1)?.to_owned(),
                        refdes: name.word(2)?.to_owned(),
                        pos: Point::new(at.len(0, u)?, at.len(1, u)?),
                        offset: at.len(2, u)?,
                        angle: at.num(3)?,
                        side,
                        status: at.word(5)?.to_ascii_uppercase(),
                    });
                }
            }
            _ => {}
        }
    }
    if !header {
        return err("emn: not an IDF file");
    }
    for s in sections(emp, "emp")? {
        if s.name != "ELECTRICAL" && s.name != "MECHANICAL" {
            continue;
        }
        let mut recs = s.records.iter().map(|(line, words)| Rec { file: "emp", line: *line, words });
        let Some(first) = recs.next() else { continue };
        let u = units(&first, 2)?;
        out.packages.push(Package {
            name: first.word(0)?.to_owned(),
            part: first.word(1)?.to_owned(),
            height: first.len(3, u)?,
            outline: read_loops(recs, u)?,
            mechanical: s.name == "MECHANICAL",
        });
    }
    Ok(out)
}

// ----- import --------------------------------------------------------------------------------

/// A footprint an import moves.
#[derive(Clone, Debug, PartialEq)]
pub struct Move {
    pub reference: String,
    /// Whether it changes board side.
    pub flip: bool,
    pub pos: Point,
    pub angle: f64,
}

/// This plan lists the component changes of an import and the rejected placements.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlacementPlan {
    pub moves: Vec<Move>,
    /// These file references match no footprint.
    pub unmatched_file: Vec<String>,
    /// These board references are absent from the file.
    pub unmatched_board: Vec<String>,
    /// These footprints are locked, so the import keeps the current position.
    pub locked: Vec<String>,
    /// References that name more than one footprint or placement: they stay.
    pub ambiguous: Vec<String>,
}

/// Compare the placements of `idf` with `board`.
pub fn plan_placements(board: &Board, idf: &IdfBoard) -> PlacementPlan {
    let origin = board.origins.aux;
    let mut plan = PlacementPlan::default();
    let mut by_ref: BTreeMap<&str, Vec<&Footprint>> = BTreeMap::new();
    for f in board.footprints.iter() {
        by_ref.entry(f.reference.as_str()).or_default().push(f);
    }
    let mut times: BTreeMap<&str, usize> = BTreeMap::new();
    for p in &idf.placements {
        *times.entry(p.refdes.as_str()).or_default() += 1;
    }
    let mut seen = HashSet::new();
    for p in &idf.placements {
        let r = p.refdes.as_str();
        if matches!(r, "NOREFDES" | "BOARD") || !seen.insert(r) {
            continue;
        }
        let Some(found) = by_ref.get(r) else {
            plan.unmatched_file.push(r.to_owned());
            continue;
        };
        if found.len() > 1 || times[r] > 1 {
            plan.ambiguous.push(r.to_owned());
            continue;
        }
        if p.status == "UNPLACED" {
            continue;
        }
        let f = found[0];
        let bottom = p.side == Side::Bottom;
        let pos = to_board(p.pos, origin);
        let angle = norm_deg(if bottom { 180.0 - p.angle } else { p.angle });
        let flip = bottom != (f.layer == LayerId::B_CU);
        let turned = (angle - f.angle + 180.0).rem_euclid(360.0) - 180.0;
        let moved = pos.dist(f.pos) > SAME_EPS;
        if !flip && !moved && turned.abs() <= SAME_DEG {
            continue;
        }
        if is_locked(board, f) {
            plan.locked.push(r.to_owned());
            continue;
        }
        // We copy the exact current number for an unchanged value.
        plan.moves.push(Move {
            reference: r.to_owned(),
            flip,
            pos: if moved { pos } else { f.pos },
            angle: if turned.abs() > SAME_DEG { angle } else { f.angle },
        });
    }
    plan.unmatched_board = by_ref.keys().filter(|r| !r.is_empty() && !times.contains_key(**r)).map(|r| (*r).to_owned()).collect();
    plan
}

/// This plan lists the outline changes of an import.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OutlinePlan {
    /// Board `Edge.Cuts` graphics to remove.
    pub remove: Vec<String>,
    /// Outline edges to add on `Edge.Cuts`.
    pub add: Vec<Edge>,
    pub notes: Vec<String>,
}

/// This function compares the outline of `idf` with the board. The `before` argument is the
/// current board, and `after` is a copy with the new placements.
///
/// Cut-outs of a footprint are matched at both positions and are never edited. If the file has
/// a cut-out at neither position, the outline stays as it is.
pub fn plan_outline(before: &Board, after: &Board, idf: &IdfBoard) -> Result<OutlinePlan, IdfError> {
    let mut plan = OutlinePlan::default();
    if idf.outline.is_empty() {
        plan.notes.push("the file has no board outline: the outline is unchanged".into());
        return Ok(plan);
    }
    let origin = before.origins.aux;
    let wanted: Vec<BoardLoop> = idf
        .outline
        .iter()
        .map(|l| Ok(BoardLoop { edges: board_edges(l, origin)?, ..BoardLoop::default() }))
        .collect::<Result<_, IdfError>>()?;
    let (current, broken) = match outlines(before) {
        Ok(o) => (o.written, false),
        Err(_) => (Vec::new(), true),
    };
    let moved = outlines(after).map(|o| o.written).unwrap_or_default();
    // Slots come from pads, also on a board whose outline cannot be read.
    let slots: Vec<BoardLoop> = before.footprints.iter().chain(after.footprints.iter()).flat_map(slot_loops).collect();
    let owned: Vec<&BoardLoop> = current.iter().chain(&moved).filter(|l| l.footprint).chain(&slots).collect();
    // A cut-out of a footprint alone cannot be edited. A file that changes or omits one would
    // otherwise get a second cut-out, so the reply names the footprint.
    let in_file = |l: &BoardLoop| wanted.iter().any(|w| l.matches(w, 2.0 * SAME_EPS));
    let changed: Vec<&str> = before
        .footprints
        .iter()
        .zip(after.footprints.iter())
        .filter(|(b, a)| {
            let new = own_loops(a);
            own_loops(b).iter().enumerate().any(|(i, old)| {
                current.iter().any(|c| c.graphics.is_empty() && c.matches(old, SAME_EPS)) && !in_file(old) && !new.get(i).is_some_and(in_file)
            })
        })
        .map(|(b, _)| b.reference.as_str())
        .collect();
    if !changed.is_empty() {
        plan.notes.push(format!("the cut-out of {} differs from the file: the outline is unchanged", changed.join(", ")));
        return Ok(plan);
    }
    let add: Vec<&BoardLoop> = wanted
        .iter()
        .filter(|w| !current.iter().any(|c| c.matches(w, 2.0 * SAME_EPS)) && !owned.iter().any(|c| c.matches(w, 2.0 * SAME_EPS)))
        .collect();
    let gone: Vec<&BoardLoop> = current
        .iter()
        .filter(|c| !c.graphics.is_empty() && !wanted.iter().any(|w| c.matches(w, 2.0 * SAME_EPS)))
        .collect();
    if broken {
        // An open outline cannot be compared: the file's outline replaces the board's own.
        plan.remove = before.graphics.iter().filter(|g| g.layer == LayerId::EDGE_CUTS).map(|g| g.uuid.clone()).collect();
        if !plan.remove.is_empty() {
            plan.notes.push("the board outline is not closed: the file's outline replaces it".into());
        }
    } else if gone.iter().any(|c| c.footprint) {
        plan.notes.push("the outline includes footprint graphics and differs from the file: the outline is unchanged".into());
        return Ok(plan);
    } else {
        plan.remove = gone.iter().flat_map(|c| c.graphics.iter().cloned()).collect();
    }
    plan.add = add.iter().flat_map(|l| l.edges.iter().copied()).collect();
    Ok(plan)
}
