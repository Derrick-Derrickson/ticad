//! The HPGL plot format (ARCH_OUT_005), for pen plotters: one pen of a chosen number and
//! diameter, filled areas as outlines and hatched strokes, 1:1 with the board.
//!
//! A plotter unit is 0.025 mm and y is up from the bottom left of the page. A stroke no wider than
//! the pen is one pass along its centre line; anything wider is an area. The strokes of a page are
//! joined where their ends meet, into the fewest pen-down sequences those ends allow. A multi-page
//! plot is one file with `PG` between the layers.

use crate::generator::{FormatPlotter, PlotFormat};
use crate::pdf::{page_window, PdfPage};
use crate::plotter::{Page, PlotLayer, Plotter};
use crate::ps::{mm, page_setting};
use std::collections::BTreeMap;
use std::f64::consts::TAU;
use std::fmt::Write as _;
use ticad_fab::framework::Settings;
use ticad_geom::poly::{self, End, Join, Polys};
use ticad_geom::text::knockout;
use ticad_geom::P;
use ticad_model::annot::TextItem;
use ticad_model::font::{outline_for, FontDb, TextOutline};
use ticad_model::{Nm, Point, Rect};

/// Nanometres of one plotter unit.
pub const PLOTTER_UNIT: Nm = 25_000;
/// The pen selected when the plot does not say.
pub const DEFAULT_PEN: u8 = 1;
/// The pen diameter, in millimetres, when the plot does not say.
pub const DEFAULT_PEN_DIAMETER: f64 = 0.3;
/// The pen diameters accepted, in millimetres.
const PEN_DIAMETERS: std::ops::RangeInclusive<f64> = 0.025..=10.0;
/// Distance a chord may lie from its arc, nm.
const CHORD_ERROR: f64 = 5_000.0;
/// Spacing of hatch lines, per pen diameter: less than one, so neighbours overlap.
const HATCH_SPACING: f64 = 0.9;

/// The options of the HPGL format.
#[derive(Clone, Copy, Debug)]
pub struct HpglOptions {
    /// Pen number, from 1.
    pub pen: u8,
    /// Width of the line the pen draws.
    pub pen_diameter: Nm,
    pub page: PdfPage,
}

/// The `hpgl` plot format: settings `pen` (number, 1 to 255), `pen_diameter` (mm) and `page`
/// (`auto`, `sheet` or `board`).
pub struct HpglFormat;

impl PlotFormat for HpglFormat {
    fn id(&self) -> &str {
        "hpgl"
    }

    fn extension(&self) -> &str {
        "plt"
    }

    fn plotter(&self, settings: &Settings) -> Result<Box<dyn FormatPlotter>, String> {
        let pen = settings.get_int("pen").unwrap_or(i64::from(DEFAULT_PEN));
        let pen = u8::try_from(pen).ok().filter(|&p| p > 0).ok_or_else(|| format!("setting `pen`: HPGL pen {pen} is not between 1 and 255"))?;
        let diameter = settings.get_float("pen_diameter").unwrap_or(DEFAULT_PEN_DIAMETER);
        if !PEN_DIAMETERS.contains(&diameter) {
            let (min, max) = PEN_DIAMETERS.into_inner();
            return Err(format!("setting `pen_diameter`: HPGL pen diameter {diameter} mm is not between {min} and {max} mm"));
        }
        let pen_diameter = (diameter * 1e6).round() as Nm;
        let page = page_setting(settings, "HPGL")?;
        Ok(Box::new(HpglPlotter::new(HpglOptions { pen, pen_diameter, page })))
    }
}

/// A position of the pen in plotter units.
type Unit = (i64, i64);

/// Draws [`Plotter`] calls into HPGL documents, one for each call of `end`.
pub struct HpglPlotter {
    options: HpglOptions,
    fonts: &'static FontDb,
    /// The part of the board the page shows.
    window: Rect,
    /// The strokes of the page being drawn, none empty.
    strokes: Vec<Vec<Unit>>,
    /// A page is being drawn.
    open: bool,
    /// The finished pages of the document.
    pages: Vec<String>,
    documents: Vec<Vec<u8>>,
}

impl HpglPlotter {
    /// A plotter whose outline-font texts use the system's fonts, as the canvas does.
    pub fn new(options: HpglOptions) -> HpglPlotter {
        HpglPlotter {
            options,
            fonts: FontDb::system(),
            window: Rect::EMPTY,
            strokes: Vec::new(),
            open: false,
            pages: Vec::new(),
            documents: Vec::new(),
        }
    }

    fn radius(&self) -> f64 {
        self.options.pen_diameter as f64 / 2.0
    }

    fn unit(&self, p: P) -> Unit {
        let scale = |v: f64| (v / PLOTTER_UNIT as f64).round() as i64;
        (scale(p.x - self.window.min.x as f64), scale(self.window.max.y as f64 - p.y))
    }

    /// One stroke of the pen along `points`.
    fn pen_along(&mut self, points: &[P]) {
        let mut stroke: Vec<Unit> = points.iter().map(|&p| self.unit(p)).collect();
        stroke.dedup();
        if !stroke.is_empty() {
            self.strokes.push(stroke);
        }
    }

    fn pen_around(&mut self, ring: &[P]) {
        let mut closed = ring.to_vec();
        closed.extend(ring.first());
        self.pen_along(&closed);
    }

    /// Draw `lines` with round-ended strokes `width` wide.
    fn stroke(&mut self, lines: &[Vec<P>], width: Nm) {
        if width <= self.options.pen_diameter {
            lines.iter().for_each(|l| self.pen_along(l));
        } else {
            let area = stroked(lines, width);
            self.fill(area);
        }
    }

    /// Cover `area` (rings as `poly::union` returns them) with the pen without going outside it,
    /// except where it is narrower than the pen.
    fn fill(&mut self, area: Polys) {
        let (r, d) = (self.radius(), 2.0 * self.radius());
        for (outer, holes) in poly::islands(&area) {
            let island = rings_of(&outer, &holes);
            // Where the centre of the pen may go.
            let inner = poly::offset(island.clone(), -r, Join::Round);
            if inner.is_empty() {
                std::iter::once(&outer).chain(&holes).for_each(|ring| self.pen_around(ring));
                continue;
            }
            for (outer, holes) in poly::islands(&inner) {
                self.hatch(&outer, &holes);
            }
            // Parts too narrow for the pen's centre are drawn around.
            let reached = poly::offset(inner, r + d / 20.0, Join::Round);
            for (lost, _) in poly::islands(&poly::difference(island, reached, poly::Rule::NonZero)) {
                if poly::ring_area(&lost).abs() > d * d / 4.0 {
                    self.pen_around(&lost);
                }
            }
        }
    }

    /// The boundary of an island of pen positions and, where that leaves a gap, horizontal lines
    /// across it, run back and forth without lifting the pen where the island allows.
    fn hatch(&mut self, outer: &[P], holes: &[Vec<P>]) {
        let rings: Vec<&[P]> = std::iter::once(outer).chain(holes.iter().map(Vec::as_slice)).collect();
        let core = !poly::offset(rings_of(outer, holes), -self.radius(), Join::Round).is_empty();
        let trails = if core { hatch_lines(&rings, HATCH_SPACING * 2.0 * self.radius()) } else { Vec::new() };
        for (i, ring) in rings.iter().enumerate() {
            // Start the boundary where a hatch trail touches it, so the two are one stroke.
            let touch = trails.iter().flat_map(|t| [t.first(), t.last()]).flatten().find(|h| h.ring == i);
            match touch {
                Some(h) => {
                    let mut closed = vec![h.at];
                    closed.extend((1..=ring.len()).map(|k| ring[(h.edge + k) % ring.len()]));
                    closed.push(h.at);
                    self.pen_along(&closed);
                }
                None => self.pen_around(ring),
            }
        }
        for trail in trails {
            let points: Vec<P> = trail.iter().map(|h| h.at).collect();
            self.pen_along(&points);
        }
    }

    fn end_page(&mut self) {
        if !std::mem::take(&mut self.open) {
            return;
        }
        let strokes = std::mem::take(&mut self.strokes);
        let mut out = String::new();
        for stroke in join(&strokes) {
            let Some(((x, y), rest)) = stroke.split_first() else { continue };
            let points: Vec<String> = rest.iter().map(|(x, y)| format!("{x},{y}")).collect();
            let _ = writeln!(out, "PU{x},{y};PD{};", points.join(","));
        }
        self.pages.push(out);
    }
}

impl Plotter for HpglPlotter {
    fn begin_page(&mut self, page: &Page) {
        self.end_page();
        self.window = page_window(page, self.options.page);
        self.open = true;
    }

    fn begin_layer(&mut self, _: &PlotLayer) {}

    fn line(&mut self, a: Point, b: Point, width: Nm) {
        self.stroke(&[vec![to_p(a), to_p(b)]], width);
    }

    fn arc(&mut self, start: Point, mid: Point, end: Point, width: Nm) {
        let (s, m, e) = (to_p(start), to_p(mid), to_p(end));
        if start == end {
            let radius = m.sub(s).len() / 2.0;
            if radius == 0.0 {
                return self.line(start, start, width);
            }
            let center = s.add(m).mul(0.5);
            let from = (s.y - center.y).atan2(s.x - center.x);
            let mut points = arc_points(center, radius, from, TAU);
            points.push(s);
            return self.stroke(&[points], width);
        }
        // The centre of the circle through the three points, relative to the start.
        let (b, c) = (m.sub(s), e.sub(s));
        let d = 2.0 * b.cross(c);
        if d.abs() <= 1e-9 * b.len() * c.len() {
            return self.stroke(&[vec![s, m, e]], width);
        }
        let (bb, cc) = (b.dot(b), c.dot(c));
        let center = s.add(P::new((c.y * bb - b.y * cc) / d, (b.x * cc - c.x * bb) / d));
        let angle = |p: P| (p.y - center.y).atan2(p.x - center.x);
        let turn = |p: P| (angle(p) - angle(s)).rem_euclid(TAU);
        // The way round that passes through `mid`.
        let sweep = if turn(m) <= turn(e) { turn(e) } else { turn(e) - TAU };
        let mut points = arc_points(center, s.sub(center).len(), angle(s), sweep);
        // The ends are the arc's own, so what joins them stays joined.
        points[0] = s;
        points.push(e);
        self.stroke(&[points], width);
    }

    fn polygon(&mut self, rings: &[Vec<Point>], filled: bool, width: Nm) {
        let rings: Vec<Vec<P>> = rings.iter().filter(|r| !r.is_empty()).map(|r| r.iter().map(|&p| to_p(p)).collect()).collect();
        let closed: Vec<Vec<P>> = rings.iter().map(|r| r.iter().chain(r.first()).copied().collect()).collect();
        if !filled {
            return self.stroke(&closed, width);
        }
        let mut area = Polys::new();
        rings.iter().for_each(|r| area.push_ring(r));
        // Normalised first: the outline's strokes must add to the area, whichever way it winds.
        let mut area = poly::union_all(area);
        if width > 0 {
            area = poly::union(area, stroked(&closed, width), poly::Rule::NonZero);
        }
        self.fill(area);
    }

    fn text(&mut self, text: &TextItem) {
        match outline_for(self.fonts, text, Point::ZERO, 0.0) {
            TextOutline::Outline(polys) => self.polygon(&polys, true, 0),
            TextOutline::Stroke { .. } => {
                // The frame of a text box comes from the traversal as lines.
                let layout = text.layout(Point::ZERO, 0.0);
                if layout.knockout {
                    self.fill(poly::union_all(knockout(&layout)));
                } else {
                    let strokes: Vec<Vec<P>> = layout.strokes.iter().map(|s| s.iter().map(|&p| to_p(p)).collect()).collect();
                    self.stroke(&strokes, layout.pen);
                }
            }
        }
    }

    fn end(&mut self) {
        self.end_page();
        let pen = self.options.pen;
        let thickness = mm(self.options.pen_diameter);
        let pages = std::mem::take(&mut self.pages).join("PG;\n");
        self.documents.push(format!("IN;\nSP{pen};\nPT{thickness};\nPA;\n{pages}PU;SP0;\n").into_bytes());
    }
}

impl FormatPlotter for HpglPlotter {
    fn finish(self: Box<Self>) -> Result<Vec<Vec<u8>>, String> {
        Ok(self.documents)
    }
}

fn to_p(p: Point) -> P {
    P::new(p.x as f64, p.y as f64)
}

/// The points of an arc from angle `from` through `sweep`, without its last one.
fn arc_points(center: P, radius: f64, from: f64, sweep: f64) -> Vec<P> {
    let step = 2.0 * (1.0 - CHORD_ERROR / radius).max(0.0).acos();
    let pieces = (sweep.abs() / step).ceil().clamp(8.0, 4096.0) as u32;
    (0..pieces)
        .map(|i| {
            let (sin, cos) = (from + sweep * f64::from(i) / f64::from(pieces)).sin_cos();
            center.add(P::new(radius * cos, radius * sin))
        })
        .collect()
}

/// The area of round-ended strokes `width` wide along `lines`.
fn stroked(lines: &[Vec<P>], width: Nm) -> Polys {
    let half = width as f64 / 2.0;
    let mut area = Polys::new();
    for line in lines {
        match line.first() {
            Some(&first) if line.iter().all(|&p| p == first) => area.push_ring(&arc_points(first, half, 0.0, TAU)),
            Some(_) => area.extend(poly::stroke(line, half, Join::Round, End::Round)),
            None => {}
        }
    }
    poly::union_all(area)
}

fn rings_of(outer: &[P], holes: &[Vec<P>]) -> Polys {
    let mut polys = Polys::ring(outer);
    holes.iter().for_each(|h| polys.push_ring(h));
    polys
}

// ---- Hatching. ----

/// A point of a hatch trail, on edge `edge` of ring `ring`.
#[derive(Clone, Copy)]
struct Hit {
    at: P,
    ring: usize,
    edge: usize,
}

#[derive(Clone, Copy)]
struct Edge {
    a: P,
    b: P,
    ring: usize,
    edge: usize,
}

/// Horizontal lines at most `spacing` apart across `rings` (even-odd), as zigzag trails: the line
/// ends of neighbouring rows are joined where the join stays inside.
fn hatch_lines(rings: &[&[P]], spacing: f64) -> Vec<Vec<Hit>> {
    let points = rings.iter().flat_map(|r| r.iter());
    let (low, high) = points.fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), p| (l.min(p.y), h.max(p.y)));
    let rows = ((high - low) / spacing).ceil();
    if rows < 2.0 || !rows.is_finite() {
        return Vec::new();
    }
    let rows = rows as usize;
    let dy = (high - low) / rows as f64;
    // The edges that reach into the band above each row.
    let mut bands: Vec<Vec<Edge>> = vec![Vec::new(); rows + 1];
    for (ring, points) in rings.iter().enumerate() {
        for (edge, &a) in points.iter().enumerate() {
            let b = points[(edge + 1) % points.len()];
            let band = |y: f64| (((y - low) / dy).floor().max(0.0) as usize).min(rows);
            // One row more at the bottom, for an edge that ends on a row.
            let (first, last) = (band(a.y.min(b.y)).saturating_sub(1), band(a.y.max(b.y)));
            bands[first..=last].iter_mut().for_each(|edges| edges.push(Edge { a, b, ring, edge }));
        }
    }
    let mut done = Vec::new();
    let mut open: Vec<Vec<Hit>> = Vec::new();
    for row in 1..rows {
        let y = low + dy * row as f64;
        let mut hits: Vec<Hit> = bands[row]
            .iter()
            .filter(|e| (e.a.y <= y) != (e.b.y <= y))
            .map(|e| Hit { at: P::new(e.a.x + (y - e.a.y) * (e.b.x - e.a.x) / (e.b.y - e.a.y), y), ring: e.ring, edge: e.edge })
            .collect();
        hits.sort_by(|a, b| a.at.x.total_cmp(&b.at.x));
        let mut next = Vec::new();
        for pair in hits.as_chunks::<2>().0 {
            // The nearest trail of the row below that can run on into this line, and from which end.
            let mut joins: Vec<(f64, usize, [Hit; 2])> = open
                .iter()
                .enumerate()
                .flat_map(|(i, trail)| {
                    let last = trail[trail.len() - 1].at;
                    [[pair[0], pair[1]], [pair[1], pair[0]]].map(|line| (line[0].at.sub(last).len(), i, line))
                })
                .collect();
            joins.sort_by(|a, b| a.0.total_cmp(&b.0));
            let best = joins.into_iter().find(|&(_, i, line)| inside(&bands[row - 1], open[i][open[i].len() - 1].at, line[0].at));
            match best {
                Some((_, i, line)) => {
                    let mut trail = open.remove(i);
                    trail.extend(line);
                    next.push(trail);
                }
                None => next.push(pair.to_vec()),
            }
        }
        done.append(&mut open);
        open = next;
    }
    done.append(&mut open);
    done
}

/// Does the segment from `p` to `q`, both on the boundary within one band of `edges`, stay inside
/// or on the boundary?
fn inside(edges: &[Edge], p: P, q: P) -> bool {
    let d = q.sub(p);
    let crosses = edges.iter().any(|e| {
        let f = e.b.sub(e.a);
        let across = d.cross(f);
        if across == 0.0 {
            return false;
        }
        let (t, u) = (e.a.sub(p).cross(f) / across, e.a.sub(p).cross(d) / across);
        t > 1e-6 && t < 1.0 - 1e-6 && (0.0..=1.0).contains(&u)
    });
    if crosses {
        return false;
    }
    let m = p.add(q).mul(0.5);
    let on_boundary = edges.iter().any(|e| {
        let f = e.b.sub(e.a);
        let t = if f.dot(f) == 0.0 { 0.0 } else { (m.sub(e.a).dot(f) / f.dot(f)).clamp(0.0, 1.0) };
        m.sub(e.a.add(f.mul(t))).len() < 2.0
    });
    let left = edges
        .iter()
        .filter(|e| (e.a.y <= m.y) != (e.b.y <= m.y))
        .filter(|e| e.a.x + (m.y - e.a.y) * (e.b.x - e.a.x) / (e.b.y - e.a.y) < m.x)
        .count();
    on_boundary || left % 2 == 1
}

// ---- Joining strokes. ----

/// `strokes` (none empty) redrawn in the fewest pen-down sequences their ends allow: for each set
/// of strokes connected end to end, one for every two ends where an odd number meet, and at least
/// one. The order depends only on the order of the strokes.
fn join(strokes: &[Vec<Unit>]) -> Vec<Vec<Unit>> {
    let mut vertices: BTreeMap<Unit, usize> = BTreeMap::new();
    // The edges at each vertex: the edge and its other end.
    let mut at: Vec<Vec<(usize, usize)>> = Vec::new();
    let mut ends: Vec<(usize, usize)> = Vec::new();
    for (edge, stroke) in strokes.iter().enumerate() {
        let [a, b] = [stroke[0], stroke[stroke.len() - 1]].map(|p| {
            *vertices.entry(p).or_insert_with(|| {
                at.push(Vec::new());
                at.len() - 1
            })
        });
        at[a].push((edge, b));
        at[b].push((edge, a));
        ends.push((a, b));
    }
    let mut used = vec![false; strokes.len()];
    let mut next = vec![0; at.len()];
    let mut seen = vec![false; at.len()];
    let mut out = Vec::new();
    for first in 0..strokes.len() {
        let start = ends[first].0;
        if seen[start] {
            continue;
        }
        // The connected vertices, and a made-up edge between each pair of odd ones, which makes a
        // closed walk over everything possible; the walk is then cut at those edges.
        seen[start] = true;
        let mut component = vec![start];
        let mut i = 0;
        while i < component.len() {
            for &(_, other) in &at[component[i]] {
                if !std::mem::replace(&mut seen[other], true) {
                    component.push(other);
                }
            }
            i += 1;
        }
        component.sort_unstable();
        let odd: Vec<usize> = component.into_iter().filter(|&v| at[v].len() % 2 == 1).collect();
        for &[a, b] in odd.as_chunks::<2>().0 {
            let edge = used.len();
            used.push(false);
            ends.push((a, b));
            at[a].push((edge, b));
            at[b].push((edge, a));
        }
        // Hierholzer: the walk as (edge, vertex it is entered from), found back to front.
        let mut walk: Vec<(usize, usize)> = Vec::new();
        let mut path: Vec<(usize, Option<(usize, usize)>)> = vec![(start, None)];
        while let Some(&(v, entered)) = path.last() {
            while next[v] < at[v].len() && used[at[v][next[v]].0] {
                next[v] += 1;
            }
            match at[v].get(next[v]) {
                Some(&(edge, other)) => {
                    used[edge] = true;
                    path.push((other, Some((edge, v))));
                }
                None => {
                    walk.extend(entered);
                    path.pop();
                }
            }
        }
        walk.reverse();
        if let Some(cut) = walk.iter().position(|&(edge, _)| edge >= strokes.len()) {
            walk.rotate_left(cut);
        }
        for run in walk.split(|&(edge, _)| edge >= strokes.len()).filter(|r| !r.is_empty()) {
            let mut trail: Vec<Unit> = Vec::new();
            for &(edge, from) in run {
                if ends[edge].0 == from {
                    trail.extend(&strokes[edge]);
                } else {
                    trail.extend(strokes[edge].iter().rev());
                }
            }
            trail.dedup();
            out.push(trail);
        }
    }
    out
}
