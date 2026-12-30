//! Features files, symbols, surfaces and drill tools of an ODB++ job.
//!
//! The job uses metric units: coordinates are millimetres with Y up, and the dimensions in
//! symbol names and drill tools are micrometres. A round symbol is `r<d>`, a rectangle
//! `rect<w>x<h>` and an oval `oval<w>x<h>`. Every other pad shape is a user symbol under
//! `symbols/`.
//!
//! Each feature of the model becomes exactly one record, in model order, so the number of a
//! record is the index of its feature.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use ticad_model::geom::arc_center;
use ticad_model::{Nm, Point};

use crate::drill::HoleOrigin;
use crate::fabmodel::{
    Aperture, AperturePart, FabDrillSpan, FabFeature, FabModel, FeatureShape,
};
use crate::ipc2581::{contours, Segment};

/// The `.pad_usage` values of the specification.
const TOEPRINT: u32 = 0;
const VIA: u32 = 1;
const GLOBAL_FIDUCIAL: u32 = 2;
const LOCAL_FIDUCIAL: u32 = 3;

/// Formats `v / 10^places` without trailing zeros.
fn fixed(v: Nm, places: u32) -> String {
    let scale = 10u64.pow(places);
    let sign = if v < 0 { "-" } else { "" };
    let (whole, part) = (v.unsigned_abs() / scale, v.unsigned_abs() % scale);
    if part == 0 {
        return format!("{sign}{whole}");
    }
    let part = format!("{part:0width$}", width = places as usize);
    format!("{sign}{whole}.{}", part.trim_end_matches('0'))
}

/// Formats a length in millimetres.
pub(super) fn mm(nm: Nm) -> String {
    fixed(nm, 6)
}

/// Formats a length in micrometres.
pub(super) fn um(nm: Nm) -> String {
    fixed(nm, 3)
}

/// Formats a point of the model as `x y` in the file, turning Y up.
pub(super) fn xy(p: Point) -> String {
    format!("{} {}", mm(p.x), mm(-p.y))
}

pub(super) fn round_symbol(diameter: Nm) -> String {
    format!("r{}", um(diameter))
}

/// Returns the standard symbol that draws `aperture` about its flash position, if one does.
fn standard(aperture: &Aperture) -> Option<String> {
    let parts = match aperture {
        Aperture::Circle { diameter } => return Some(round_symbol(*diameter)),
        Aperture::Composite(parts) => parts,
    };
    match parts.as_slice() {
        [AperturePart::Circle { center, diameter }] if *center == Point::ZERO => {
            Some(round_symbol(*diameter))
        }
        [AperturePart::Polygon { points }] if points.len() == 4 => {
            let (w, h) = points.iter().fold((0, 0), |(w, h): (Nm, Nm), p| {
                (w.max(p.x.abs()), h.max(p.y.abs()))
            });
            // The four corners of a centred rectangle, each once.
            let corners: BTreeSet<Point> = points.iter().copied().collect();
            let rect = corners.len() == 4 && points.iter().all(|p| p.x.abs() == w && p.y.abs() == h);
            (rect && w > 0 && h > 0).then(|| format!("rect{}x{}", um(2 * w), um(2 * h)))
        }
        [AperturePart::Stroke { a, b, width }] if *a == Point::ZERO - *b => {
            (a.x == 0 || a.y == 0).then(|| {
                format!("oval{}x{}", um(2 * a.x.abs() + width), um(2 * a.y.abs() + width))
            })
        }
        _ => None,
    }
}

/// The symbol names of the flashed apertures of a model.
pub(super) struct Symbols {
    names: BTreeMap<Aperture, String>,
    /// The apertures that no standard symbol draws, in name order.
    user: Vec<(String, Aperture)>,
}

impl Symbols {
    pub(super) fn collect(model: &FabModel) -> Self {
        let apertures: BTreeSet<&Aperture> = model
            .layers
            .iter()
            .flat_map(|l| &l.features)
            .filter_map(|f| match &f.shape {
                FeatureShape::Flash { aperture, .. } => Some(aperture),
                _ => None,
            })
            .collect();
        let mut names = BTreeMap::new();
        let mut user = Vec::new();
        for a in apertures {
            let name = standard(a).unwrap_or_else(|| {
                let name = format!("pad{}", user.len() + 1);
                user.push((name.clone(), a.clone()));
                name
            });
            names.insert(a.clone(), name);
        }
        Self { names, user }
    }

    fn name(&self, aperture: &Aperture) -> &str {
        &self.names[aperture]
    }

    /// Returns the name and features file of every user symbol.
    pub(super) fn files(&self) -> impl Iterator<Item = (&str, String)> {
        self.user.iter().map(|(name, aperture)| {
            let mut f = FeatureFile::default();
            let Aperture::Composite(parts) = aperture else {
                unreachable!("a circle is a standard symbol")
            };
            for part in parts {
                match part {
                    AperturePart::Circle { center, diameter } => {
                        f.pad(*center, &round_symbol(*diameter), &[]);
                    }
                    AperturePart::Polygon { points } => f.surface(&[ring(points, false)], &[]),
                    AperturePart::Stroke { a, b, width } => f.line(*a, *b, *width, &[]),
                }
            }
            (name.as_str(), f.finish())
        })
    }
}

/// An attribute name and, for an option attribute, its value. A boolean attribute has none.
pub(super) type Attr = (&'static str, Option<u32>);

/// One features file under construction.
#[derive(Default)]
pub(super) struct FeatureFile {
    symbols: Vec<String>,
    symbol_numbers: BTreeMap<String, usize>,
    attributes: Vec<&'static str>,
    body: String,
    count: usize,
}

impl FeatureFile {
    fn symbol(&mut self, name: &str) -> usize {
        if let Some(n) = self.symbol_numbers.get(name) {
            return *n;
        }
        self.symbols.push(name.to_string());
        self.symbol_numbers.insert(name.to_string(), self.symbols.len() - 1);
        self.symbols.len() - 1
    }

    fn attrs(&mut self, attrs: &[Attr]) -> String {
        let mut out = String::new();
        for (i, (name, value)) in attrs.iter().enumerate() {
            let n = self.attributes.iter().position(|a| a == name).unwrap_or_else(|| {
                self.attributes.push(name);
                self.attributes.len() - 1
            });
            out.push(if i == 0 { ';' } else { ',' });
            let _ = write!(out, "{n}");
            if let Some(v) = value {
                let _ = write!(out, "={v}");
            }
        }
        out
    }

    pub(super) fn line(&mut self, a: Point, b: Point, width: Nm, attrs: &[Attr]) {
        let symbol = self.symbol(&round_symbol(width));
        let attrs = self.attrs(attrs);
        let _ = writeln!(self.body, "L {} {} {symbol} P 0{attrs}", xy(a), xy(b));
        self.count += 1;
    }

    fn arc(&mut self, start: Point, mid: Point, end: Point, width: Nm, attrs: &[Attr]) {
        let Some((center, clockwise)) = Segment::arc_through(start, mid, end).arc else {
            return self.line(start, end, width, attrs);
        };
        let symbol = self.symbol(&round_symbol(width));
        let attrs = self.attrs(attrs);
        let turn = if clockwise { 'Y' } else { 'N' };
        let _ = writeln!(
            self.body,
            "A {} {} {} {symbol} P 0 {turn}{attrs}",
            xy(start),
            xy(end),
            xy(center)
        );
        self.count += 1;
    }

    pub(super) fn pad(&mut self, at: Point, symbol: &str, attrs: &[Attr]) {
        let symbol = self.symbol(symbol);
        let attrs = self.attrs(attrs);
        let _ = writeln!(self.body, "P {} {symbol} P 0 0{attrs}", xy(at));
        self.count += 1;
    }

    /// Writes one surface of `rings`. Each ring is its segments and whether it is a hole; a
    /// hole follows its island.
    fn surface(&mut self, rings: &[(Vec<Segment>, bool)], attrs: &[Attr]) {
        let attrs = self.attrs(attrs);
        let _ = writeln!(self.body, "S P 0{attrs}");
        for (ring, hole) in rings {
            let Some(first) = ring.first() else { continue };
            let kind = if *hole { 'H' } else { 'I' };
            let _ = writeln!(self.body, "OB {} {kind}", xy(first.a));
            for s in ring {
                match s.arc {
                    None => {
                        let _ = writeln!(self.body, "OS {}", xy(s.b));
                    }
                    Some((center, clockwise)) => {
                        let turn = if clockwise { 'Y' } else { 'N' };
                        let _ = writeln!(self.body, "OC {} {} {turn}", xy(s.b), xy(center));
                    }
                }
            }
            self.body.push_str("OE\n");
        }
        self.body.push_str("SE\n");
        self.count += 1;
    }

    pub(super) fn finish(self) -> String {
        let mut out = format!("UNITS=MM\n#\n#Num Features\n#\nF {}\n", self.count);
        out.push_str("#\n#Feature symbol names\n#\n");
        for (i, s) in self.symbols.iter().enumerate() {
            let _ = writeln!(out, "${i} {s}");
        }
        out.push_str("#\n#Feature attribute names\n#\n");
        for (i, a) in self.attributes.iter().enumerate() {
            let _ = writeln!(out, "@{i} {a}");
        }
        out.push_str("#\n#Layer features\n#\n");
        out.push_str(&self.body);
        out
    }
}

/// Returns the points of a ring, with the middle of each arc, so that they follow its bulge.
fn outline(ring: &[Segment]) -> Vec<(f64, f64)> {
    use std::f64::consts::TAU;
    let mut out = Vec::new();
    for s in ring {
        out.push((s.a.x as f64, s.a.y as f64));
        let Some((c, clockwise)) = s.arc else { continue };
        let (cx, cy) = (c.x as f64, c.y as f64);
        let angle = |p: Point| (p.y as f64 - cy).atan2(p.x as f64 - cx);
        // With Y down, a clockwise turn on screen increases the angle.
        let turn = if clockwise { 1.0 } else { -1.0 };
        let sweep = (turn * (angle(s.b) - angle(s.a))).rem_euclid(TAU);
        let sweep = if sweep == 0.0 { TAU } else { sweep };
        let mid = angle(s.a) + turn * sweep / 2.0;
        let r = (s.a.x as f64 - cx).hypot(s.a.y as f64 - cy);
        out.push((cx + r * mid.cos(), cy + r * mid.sin()));
    }
    out
}

/// Turns a ring so that an island is clockwise on screen and a hole anticlockwise.
fn oriented(mut ring: Vec<Segment>, hole: bool) -> (Vec<Segment>, bool) {
    let points = outline(&ring);
    let twice: f64 = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| {
            let o = points[0];
            (a.0 - o.0) * (b.1 - o.1) - (b.0 - o.0) * (a.1 - o.1)
        })
        .sum();
    // With Y down, a positive sum is clockwise on screen.
    if (twice > 0.0) == hole {
        ring.reverse();
        ring.iter_mut().for_each(|s| *s = s.reversed());
    }
    (ring, hole)
}

fn ring(points: &[Point], hole: bool) -> (Vec<Segment>, bool) {
    let next = points.iter().cycle().skip(1);
    let segments = points.iter().zip(next).map(|(&a, &b)| Segment { a, b, arc: None }).collect();
    oriented(segments, hole)
}

fn contains(polygon: &[(f64, f64)], p: (f64, f64)) -> bool {
    let edges = polygon.iter().zip(polygon.iter().cycle().skip(1));
    edges
        .filter(|(a, b)| {
            (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (p.1 - a.1) * (b.0 - a.0) / (b.1 - a.1)
        })
        .count()
        % 2
        == 1
}

/// Returns the `profile` file of the step: one surface with the board outlines as islands and
/// the cut-outs as holes.
pub(super) fn profile(model: &FabModel) -> String {
    // The contours are sorted by area, largest first, so a contour is only inside earlier ones.
    let contours = contours(model);
    let polygons: Vec<Vec<(f64, f64)>> = contours.iter().map(|c| outline(c)).collect();
    let mut depth = Vec::with_capacity(contours.len());
    let mut parent = Vec::with_capacity(contours.len());
    for i in 0..contours.len() {
        let inside = (0..i).rev().find(|&j| contains(&polygons[j], polygons[i][0]));
        depth.push(inside.map_or(0, |j| depth[j] + 1));
        parent.push(inside);
    }
    let mut rings = Vec::new();
    for i in (0..contours.len()).filter(|&i| depth[i] % 2 == 0) {
        rings.push(oriented(contours[i].clone(), false));
        let holes = (0..contours.len()).filter(|&h| depth[h] % 2 == 1 && parent[h] == Some(i));
        rings.extend(holes.map(|h| oriented(contours[h].clone(), true)));
    }
    let mut f = FeatureFile::default();
    if !rings.is_empty() {
        f.surface(&rings, &[]);
    }
    f.finish()
}

/// Returns the features file of the layer at `index` of the model. `vias` holds the position
/// and net of every via.
pub(super) fn layer(
    model: &FabModel,
    index: usize,
    symbols: &Symbols,
    vias: &BTreeSet<(Point, Option<u32>)>,
) -> String {
    let mut f = FeatureFile::default();
    for feature in &model.layers[index].features {
        let attrs = attributes(feature, vias);
        match &feature.shape {
            FeatureShape::Line { a, b, width } => f.line(*a, *b, *width, &attrs),
            FeatureShape::Arc { start, mid, end, width } => {
                if arc_center(*start, *mid, *end).is_some() {
                    f.arc(*start, *mid, *end, *width, &attrs);
                } else {
                    f.line(*start, *end, *width, &attrs);
                }
            }
            FeatureShape::Flash { at, aperture } => f.pad(*at, symbols.name(aperture), &attrs),
            FeatureShape::Region { points } => f.surface(&[ring(points, false)], &attrs),
        }
    }
    f.finish()
}

fn attributes(f: &FabFeature, vias: &BTreeSet<(Point, Option<u32>)>) -> Vec<Attr> {
    use ticad_model::FabProperty;
    let mut out = Vec::new();
    if f.attrs.component.is_some() {
        let usage = match f.attrs.property {
            FabProperty::GlobalFiducial => GLOBAL_FIDUCIAL,
            FabProperty::LocalFiducial => LOCAL_FIDUCIAL,
            _ => TOEPRINT,
        };
        out.push((".pad_usage", Some(usage)));
        if f.attrs.property == FabProperty::TestPoint {
            out.push((".test_point", None));
        }
    } else if let FeatureShape::Flash { at, .. } = &f.shape
        && vias.contains(&(*at, f.attrs.net))
    {
        out.push((".pad_usage", Some(VIA)));
    }
    out
}

/// Returns the features file of a drill layer: a pad for each hole and a line for each slot.
pub(super) fn drill_layer(span: &FabDrillSpan) -> String {
    let mut f = FeatureFile::default();
    for tool in &span.tools {
        for hit in &tool.hits {
            // The options of `.drill`: plated, non-plated and via.
            let kind = match (tool.plated, hit.origin) {
                (false, _) => 1,
                (true, HoleOrigin::Via) => 2,
                (true, HoleOrigin::Pad) => 0,
            };
            let attrs = [(".drill", Some(kind))];
            match hit.slot {
                Some((a, b)) => f.line(a, b, tool.finished_size, &attrs),
                None => f.pad(hit.at, &round_symbol(tool.finished_size), &attrs),
            }
        }
    }
    f.finish()
}

/// Returns the `tools` file of a drill layer.
pub(super) fn tools(span: &FabDrillSpan) -> String {
    let mut out = String::from("UNITS=MM\nTHICKNESS=0\nUSER_PARAMS=\n");
    for t in &span.tools {
        let kind = if !t.plated {
            "NON_PLATED"
        } else if t.hits.iter().all(|h| h.origin == HoleOrigin::Via) {
            "VIA"
        } else {
            "PLATED"
        };
        let (plus, minus) = t.tolerance.unwrap_or_default();
        let _ = write!(
            out,
            "TOOLS {{\n    NUM={}\n    TYPE={kind}\n    TYPE2=STANDARD\n    MIN_TOL={}\n    MAX_TOL={}\n    BIT=\n    FINISH_SIZE={}\n    DRILL_SIZE={}\n}}\n",
            t.number,
            um(minus.abs()),
            um(plus.abs()),
            um(t.finished_size),
            um(t.tool_size),
        );
    }
    out
}
