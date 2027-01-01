//! IPC-2581 generator, revisions B and C (`REQ_OUT_034`, `REQ_OUT_035`, `ARCH_OUT_004`).
//!
//! It serialises a [`FabModel`] into Content, LogisticHeader, HistoryRecord and Ecad. Shapes are
//! written where they are used, so the writer streams and needs no dictionary. Y points up in
//! the file, so every Y of the model is negated.
//!
//! The schema requires each component reference to be declared by a BOM, so the file holds a
//! BOM of references only. Part data, the layer stack and special attributes are not written.
//!
//! A step holds at most one profile, of one polygon and its cutouts. A board with one outline has
//! that profile in its step. A board with several disjoint outlines (`REQ_BRD_017`) has none
//! there: each body is a step of its own with a datum and a profile, and the board's step places
//! each of them once, at the origin, with a `StepRepeat`. Features, components and nets stay in
//! the board's step.
//!
//! Revision B allows fewer characters in names than C, so a net, designator, package or pin can
//! be written under a changed name. Names stay distinct, and each reference uses the changed one.
//!
//! The bytes depend only on the model and the options: the dates are fixed.

pub mod xml;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, BufWriter, Write};
use std::path::Path;

use ticad_model::geom::arc_center;
use ticad_model::{LayerId, MountType, Nm, Point};

use crate::drill::spans::SpanKind;
use crate::drill::HoleOrigin;
use crate::fabmodel::{
    Aperture, AperturePart, FabComponent, FabFeature, FabHole, FabModel, FabOptions, FeatureAttrs,
    FeatureShape, LayerFunction, LayerSide,
};
use crate::framework::{Generator, OutputSink, Schema, SettingKind, Settings, Snapshot};
use crate::variant::{add_variant_settings, NotFittedMode};
use xml::{length, Units, Xml};

/// Two outline ends closer than this join into one contour.
const JOIN: f64 = 10_000.0;
/// The date of the history record. A clock reading would change the bytes of every export.
const DATE: &str = "1970-01-01T00:00:00";

/// The revision of the standard. Every difference between the two is in this type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Revision {
    B,
    #[default]
    C,
}

impl Revision {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_uppercase().as_str() {
            "B" => Ok(Self::B),
            "" | "C" => Ok(Self::C),
            other => Err(format!("setting `revision`: unknown IPC-2581 revision `{other}` (expected B or C)")),
        }
    }

    fn code(self) -> &'static str {
        match self {
            Self::B => "B",
            Self::C => "C",
        }
    }

    /// The function mode carries a level in revision B only.
    fn function_mode(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::B => &[("mode", "USERDEF"), ("level", "1")],
            Self::C => &[("mode", "USERDEF")],
        }
    }

    /// The step has a type from revision C on.
    fn step_type(self) -> Option<&'static str> {
        match self {
            Self::B => None,
            Self::C => Some("BOARD"),
        }
    }

    /// Returns `s` as a qualified name: not empty, and without the characters the schema
    /// refuses. C refuses only the colon; B takes few characters.
    fn name(self, s: &str) -> String {
        match self {
            _ if s.is_empty() => "UNNAMED".into(),
            Self::B => s.replace(|c: char| !(c.is_ascii_alphanumeric() || "_-.+<>".contains(c)), "_"),
            Self::C => s.replace(':', "{colon}"),
        }
    }

    /// Returns `s` as the design number of a BOM item. B has a second set of characters for it.
    fn design_number(self, s: &str) -> String {
        match self {
            Self::B if !s.is_empty() => {
                s.replace(|c: char| !(c.is_ascii_alphanumeric() || "_-.+<>#/".contains(c)), "_")
            }
            _ => self.name(s),
        }
    }

    /// Revision B draws a slot as a simple feature in board coordinates. C places an outline at
    /// a location.
    fn slot_is_stroke(self) -> bool {
        self == Self::B
    }

    /// The revision B schema requires a vendor list entry for the design number of every BOM
    /// item.
    fn needs_vendor_list(self) -> bool {
        self == Self::B
    }
}

/// The settings of one export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ipc2581Options {
    pub revision: Revision,
    pub units: Units,
    /// Decimal places of every length.
    pub precision: u32,
}

impl Default for Ipc2581Options {
    fn default() -> Self {
        Self { revision: Revision::C, units: Units::Millimetre, precision: 6 }
    }
}

impl Ipc2581Options {
    pub fn from_settings(settings: &Settings) -> Result<Self, String> {
        let precision = settings.get_int("precision").unwrap_or(6);
        if !(0..=9).contains(&precision) {
            return Err(format!("setting `precision` must be 0 to 9, not {precision}"));
        }
        Ok(Self {
            revision: Revision::parse(settings.get_str("revision").unwrap_or(""))?,
            units: Units::parse(settings.get_str("units").unwrap_or(""))?,
            precision: precision as u32,
        })
    }
}

/// Builds the model of `snapshot` and streams its IPC-2581 form to `out`.
pub fn export(snapshot: &Snapshot, settings: &Settings, out: impl Write) -> Result<(), String> {
    let options = Ipc2581Options::from_settings(settings)?;
    let fab = FabOptions {
        variant: settings.get_str("variant").map(str::to_string),
        not_fitted: NotFittedMode::from_settings(settings)?.unwrap_or_default(),
        plating_allowance: 0,
    };
    let model = FabModel::from_snapshot(snapshot, &fab)?;
    write(&model, &options, out).map_err(|e| e.to_string())
}

/// Exports to `path` through a temporary file, so a failure leaves no partial file there.
pub fn export_file(snapshot: &Snapshot, settings: &Settings, path: &Path) -> Result<(), String> {
    let at = |e: io::Error| format!("{}: {e}", path.display());
    let mut name = path
        .file_name()
        .ok_or_else(|| format!("{}: the path names no file; give a file name", path.display()))?
        .to_os_string();
    name.push(format!(".{}.tmp", std::process::id()));
    let temp = path.with_file_name(name);
    let file = std::fs::File::create(&temp).map_err(at)?;
    let done = export(snapshot, settings, BufWriter::new(file))
        .map_err(|e| format!("{}: {e}", path.display()))
        .and_then(|()| std::fs::rename(&temp, path).map_err(at));
    if done.is_err() {
        // The export has already failed, and that error is the one to report.
        let _ = std::fs::remove_file(&temp);
    }
    done
}

/// The `ipc2581` output generator: `{name}-ipc2581.xml`.
pub struct Ipc2581Generator;

impl Generator for Ipc2581Generator {
    fn id(&self) -> &str {
        "ipc2581"
    }

    fn settings(&self) -> Schema {
        add_variant_settings(
            Schema::new()
                .field("revision", SettingKind::Text, "B or C (the default)")
                .field("units", SettingKind::Text, "mm (the default), inch or micron")
                .field("precision", SettingKind::Int, "Decimal places, 6 by default"),
        )
    }

    fn generate(
        &self,
        snapshot: &Snapshot,
        settings: &Settings,
        sink: &mut OutputSink,
    ) -> Result<(), String> {
        let mut bytes = Vec::new();
        export(snapshot, settings, &mut bytes)?;
        sink.push_bytes(format!("{}-ipc2581.xml", snapshot.name), bytes);
        Ok(())
    }
}

/// Returns `base`, with a number added when `used` already holds it.
fn unique(base: String, used: &mut BTreeSet<String>) -> String {
    let mut out = base.clone();
    let mut n = 1;
    while !used.insert(out.clone()) {
        n += 1;
        out = format!("{base}_{n}");
    }
    out
}

/// Names each of `raw` as `revision` allows, all different. A name that is valid as it is goes
/// first, so a changed name does not displace it.
fn distinct(revision: Revision, raw: &[&str]) -> Vec<String> {
    let mut used = BTreeSet::new();
    let kept: Vec<bool> = raw
        .iter()
        .map(|s| revision.name(s) == *s && used.insert(s.to_string()))
        .collect();
    raw.iter()
        .zip(kept)
        .map(|(s, kept)| if kept { s.to_string() } else { unique(revision.name(s), &mut used) })
        .collect()
}

/// A shape about an origin, in model axes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum PadShape {
    Flash(Aperture),
    Region(Vec<Point>),
}

impl PadShape {
    /// Returns the corner points of the shape, turned by `angle` degrees.
    fn extent(&self, angle: f64) -> Vec<Point> {
        let disc = |c: Point, d: Nm| {
            let c = c.rotated(angle);
            [Point::new(c.x - d / 2, c.y - d / 2), Point::new(c.x + d / 2, c.y + d / 2)]
        };
        let turned = |points: &[Point]| points.iter().map(|p| p.rotated(angle)).collect();
        match self {
            Self::Flash(Aperture::Circle { diameter }) => disc(Point::ZERO, *diameter).into(),
            Self::Region(points) => turned(points),
            Self::Flash(Aperture::Composite(parts)) => parts
                .iter()
                .flat_map(|part| match part {
                    AperturePart::Circle { center, diameter } => disc(*center, *diameter).into(),
                    AperturePart::Polygon { points } => turned(points),
                    AperturePart::Stroke { a, b, width } => {
                        [disc(*a, *width), disc(*b, *width)].concat()
                    }
                })
                .collect(),
        }
    }
}

fn bounds(points: &[Point]) -> (Point, Point) {
    let mut it = points.iter();
    let first = it.next().copied().unwrap_or(Point::ZERO);
    it.fold((first, first), |(lo, hi), p| {
        (
            Point::new(lo.x.min(p.x), lo.y.min(p.y)),
            Point::new(hi.x.max(p.x), hi.y.max(p.y)),
        )
    })
}

/// Returns where a feature that is written as a pad sits, and its shape about that point. These
/// are the flashes, and the regions and strokes that draw a pad.
fn pad_of(f: &FabFeature) -> Option<(Point, PadShape)> {
    let pinned = pin_key(&f.attrs).is_some();
    let mid = |a: Point, b: Point| Point::new((a.x + b.x) / 2, (a.y + b.y) / 2);
    match &f.shape {
        FeatureShape::Flash { at, aperture } => Some((*at, PadShape::Flash(aperture.clone()))),
        FeatureShape::Region { points } if pinned && points.len() > 2 => {
            let (lo, hi) = bounds(points);
            let at = mid(lo, hi);
            Some((at, PadShape::Region(points.iter().map(|p| *p - at).collect())))
        }
        // An oval pad can be plotted as one stroke.
        FeatureShape::Line { a, b, width } if pinned => {
            let at = mid(*a, *b);
            let stroke = AperturePart::Stroke { a: *a - at, b: *b - at, width: *width };
            Some((at, PadShape::Flash(Aperture::Composite(vec![stroke]))))
        }
        _ => None,
    }
}

/// Identifies one pad or via: its component, its pin and its position.
type Site = (Option<(String, String)>, Point);

/// The padstack of one site.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct PadStack {
    /// Diameter and whether it is plated.
    hole: Option<(Nm, bool)>,
    /// Layer index in the model and the shape about the site.
    pads: Vec<(usize, PadShape)>,
}

fn pin_key(attrs: &FeatureAttrs) -> Option<(String, String)> {
    Some((attrs.component.as_deref()?.to_string(), attrs.pin.as_deref()?.to_string()))
}

/// The padstack definitions, and the definition of each site.
#[derive(Default)]
struct Stacks {
    defs: Vec<PadStack>,
    sites: BTreeMap<Site, usize>,
}

impl Stacks {
    fn build(model: &FabModel) -> Self {
        let mut sites: BTreeMap<Site, PadStack> = BTreeMap::new();
        for (i, layer) in model.layers.iter().enumerate() {
            if !matches!(
                layer.function,
                LayerFunction::Copper { .. } | LayerFunction::SolderMask(_) | LayerFunction::Paste(_)
            ) {
                continue;
            }
            for f in &layer.features {
                if let Some((at, shape)) = pad_of(f) {
                    sites.entry((pin_key(&f.attrs), at)).or_default().pads.push((i, shape));
                }
            }
        }
        // Back drills and counterbores machine a hole again; the padstack holds the first drill.
        let primary = model
            .drills
            .iter()
            .filter(|s| !matches!(s.kind, SpanKind::BackDrill | SpanKind::PostMachining));
        for tool in primary.flat_map(|s| &s.tools) {
            for hit in &tool.hits {
                let pin = match hit.origin {
                    HoleOrigin::Pad => pin_key(&hit.attrs),
                    HoleOrigin::Via => None,
                };
                let stack = sites.entry((pin, hit.at)).or_default();
                stack.hole.get_or_insert((tool.finished_size, tool.plated));
            }
        }
        let numbers: BTreeMap<&PadStack, usize> = {
            let distinct: BTreeSet<&PadStack> = sites.values().collect();
            distinct.into_iter().zip(0..).collect()
        };
        Self {
            sites: sites.iter().map(|(k, v)| (k.clone(), numbers[v])).collect(),
            defs: numbers.into_keys().cloned().collect(),
        }
    }

    fn name_at(&self, site: &Site) -> Option<String> {
        self.sites.get(site).map(|i| format!("PADSTACK_{}", i + 1))
    }
}

/// A pin of a package, in the axes of the footprint.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct PackagePin {
    number: String,
    at: Point,
    through: bool,
    /// A circle diameter, or `None` for a rectangle of `size`.
    diameter: Option<Nm>,
    size: (Nm, Nm),
}

/// Returns the pins of `c` as its package shows them: unmirrored and unturned.
fn package_pins(c: &FabComponent, stacks: &Stacks, model: &FabModel) -> Vec<PackagePin> {
    let side = if c.side == LayerSide::Bottom { LayerId::B_CU } else { LayerId::F_CU };
    let mut seen = BTreeSet::new();
    c.pins
        .iter()
        .filter(|p| !p.number.is_empty() && seen.insert(p.number.clone()))
        .map(|p| {
            let key = (Some((c.reference.clone(), p.number.clone())), p.at);
            let stack = stacks.sites.get(&key).map(|&i| &stacks.defs[i]);
            let shape = stack.and_then(|s| {
                s.pads
                    .iter()
                    .find(|(l, _)| model.layers[*l].layer == side)
                    .or(s.pads.first())
            });
            let (diameter, size) = match shape {
                Some((_, PadShape::Flash(Aperture::Circle { diameter }))) => {
                    (Some(*diameter), (*diameter, *diameter))
                }
                Some((_, shape)) => {
                    let (lo, hi) = bounds(&shape.extent(-c.angle));
                    (None, (hi.x - lo.x, hi.y - lo.y))
                }
                None => (None, (0, 0)),
            };
            // A flipped footprint is mirrored top to bottom; the package undoes that.
            let local = (p.at - c.at).rotated(-c.angle);
            let at = if c.side == LayerSide::Bottom { Point::new(local.x, -local.y) } else { local };
            PackagePin {
                number: p.number.clone(),
                at,
                through: stack.is_some_and(|s| s.hole.is_some()),
                diameter,
                size,
            }
        })
        .collect()
}

/// One segment of a board outline.
#[derive(Clone, Copy)]
pub(crate) struct Segment {
    pub(crate) a: Point,
    pub(crate) b: Point,
    /// The centre and whether the file turns clockwise, for an arc.
    pub(crate) arc: Option<(Point, bool)>,
}

impl Segment {
    pub(crate) fn arc_through(a: Point, mid: Point, b: Point) -> Self {
        let arc = arc_center(a, mid, b).map(|(x, y, _)| {
            // Model Y points down, so this cross product has the opposite sign in the file.
            let cross = i128::from(mid.x - a.x) * i128::from(b.y - mid.y)
                - i128::from(mid.y - a.y) * i128::from(b.x - mid.x);
            (Point::new(x.round() as Nm, y.round() as Nm), cross > 0)
        });
        Self { a, b, arc }
    }

    pub(crate) fn reversed(self) -> Self {
        Self { a: self.b, b: self.a, arc: self.arc.map(|(c, cw)| (c, !cw)) }
    }
}

/// Joins the lines and arcs of the profile layer into closed contours, the largest first. It
/// drops a chain that does not close.
pub(crate) fn contours(model: &FabModel) -> Vec<Vec<Segment>> {
    let mut free = Vec::new();
    let mut out: Vec<Vec<Segment>> = Vec::new();
    let profile = model.layers.iter().filter(|l| l.function == LayerFunction::Profile);
    for f in profile.flat_map(|l| &l.features) {
        match &f.shape {
            FeatureShape::Line { a, b, .. } if a != b => {
                free.push(Segment { a: *a, b: *b, arc: None });
            }
            FeatureShape::Arc { start, mid, end, .. } => {
                free.push(Segment::arc_through(*start, *mid, *end));
            }
            FeatureShape::Region { points } if points.len() > 2 => {
                let next = points.iter().cycle().skip(1);
                out.push(points.iter().zip(next).map(|(&a, &b)| Segment { a, b, arc: None }).collect());
            }
            _ => {}
        }
    }
    while let Some(first) = free.pop() {
        let mut chain = vec![first];
        let mut end = first.b;
        while end.dist(first.a) > JOIN {
            let near = |s: &Segment| s.a.dist(end).min(s.b.dist(end));
            let best = (0..free.len()).min_by(|&i, &j| near(&free[i]).total_cmp(&near(&free[j])));
            let Some(i) = best.filter(|&i| near(&free[i]) <= JOIN) else { break };
            let mut s = free.remove(i);
            if s.b.dist(end) < s.a.dist(end) {
                s = s.reversed();
            }
            end = s.b;
            chain.push(s);
        }
        if end.dist(first.a) <= JOIN {
            out.push(chain);
        }
    }
    out.sort_by(|a, b| area(b).total_cmp(&area(a)));
    out
}

/// One board body: its outline and the cut-outs in it.
struct Body {
    outline: Vec<Segment>,
    cutouts: Vec<Vec<Segment>>,
}

/// Sorts `contours`, the largest first, into board bodies. A contour inside an even number of
/// others is the outline of a body (an island in a cut-out is a body too); one inside an odd
/// number is a cut-out of the smallest contour around it.
fn bodies(contours: Vec<Vec<Segment>>) -> Vec<Body> {
    let rings: Vec<Vec<Point>> = contours.iter().map(|c| flatten(c)).collect();
    // For each contour, the body it outlines.
    let mut body_of: Vec<Option<usize>> = Vec::with_capacity(rings.len());
    let mut out: Vec<Body> = Vec::new();
    for (i, contour) in contours.into_iter().enumerate() {
        // Only a larger contour, so an earlier one, can be around this one.
        let around: Vec<usize> = (0..i).filter(|&j| inside(contour[0].a, &rings[j])).collect();
        match around.last().and_then(|&j| body_of[j]).filter(|_| around.len() % 2 == 1) {
            Some(body) => {
                out[body].cutouts.push(contour);
                body_of.push(None);
            }
            None => {
                body_of.push(Some(out.len()));
                out.push(Body { outline: contour, cutouts: Vec::new() });
            }
        }
    }
    out
}

/// Returns the corners of a closed contour, each arc as short chords.
fn flatten(contour: &[Segment]) -> Vec<Point> {
    const CHORDS: u32 = 64;
    let mut out = Vec::new();
    for s in contour {
        out.push(s.a);
        let Some((c, clockwise)) = s.arc else { continue };
        let angle = |p: Point| ((p.y - c.y) as f64).atan2((p.x - c.x) as f64);
        let turn = if clockwise { 1.0 } else { -1.0 };
        let sweep = (turn * (angle(s.b) - angle(s.a))).rem_euclid(std::f64::consts::TAU);
        let radius = ((s.a.x - c.x) as f64).hypot((s.a.y - c.y) as f64);
        for i in 1..CHORDS {
            let t = angle(s.a) + turn * sweep * f64::from(i) / f64::from(CHORDS);
            out.push(Point::new(c.x + (radius * t.cos()).round() as Nm, c.y + (radius * t.sin()).round() as Nm));
        }
    }
    out
}

/// Whether `p` is inside the polygon `ring` (even-odd).
fn inside(p: Point, ring: &[Point]) -> bool {
    let next = ring.iter().cycle().skip(1);
    let crossings = ring.iter().zip(next).filter(|(a, b)| {
        (a.y > p.y) != (b.y > p.y)
            && (p.x as f64) < a.x as f64 + (p.y - a.y) as f64 * (b.x - a.x) as f64 / (b.y - a.y) as f64
    });
    crossings.count() % 2 == 1
}

/// Returns the area a closed contour encloses, counting the bulge of each arc: the two half
/// arcs of a circle have end points on one line, which alone enclose nothing.
fn area(contour: &[Segment]) -> f64 {
    let origin = contour[0].a;
    let from_origin = |p: Point| ((p.x - origin.x) as f64, (p.y - origin.y) as f64);
    let twice: f64 = contour
        .iter()
        .map(|s| {
            let ((ax, ay), (bx, by)) = (from_origin(s.a), from_origin(s.b));
            let bulge = s.arc.map_or(0.0, |(c, clockwise)| {
                let (cx, cy) = from_origin(c);
                // Clockwise in the file is a turn from X towards Y in model axes.
                let turn = if clockwise { 1.0 } else { -1.0 };
                let ends = (by - cy).atan2(bx - cx) - (ay - cy).atan2(ax - cx);
                let sweep = (turn * ends).rem_euclid(std::f64::consts::TAU);
                turn * (ax - cx).hypot(ay - cy).powi(2) * (sweep - sweep.sin())
            });
            ax * by - bx * ay + bulge
        })
        .sum();
    twice.abs() / 2.0
}

/// Writes elements that hold lengths.
struct Writer<W: Write> {
    x: Xml<W>,
    revision: Revision,
    units: Units,
    precision: u32,
}

impl<W: Write> Writer<W> {
    fn len(&self, nm: Nm) -> String {
        length(nm, self.units, self.precision)
    }

    /// Writes an element whose attributes are `text` followed by `lengths`. A `parent` element
    /// stays open for children.
    fn element(
        &mut self,
        parent: bool,
        tag: &'static str,
        text: &[(&str, &str)],
        lengths: &[(&str, Nm)],
    ) -> io::Result<()> {
        let values: Vec<String> = lengths.iter().map(|(_, v)| self.len(*v)).collect();
        let mut attrs = text.to_vec();
        attrs.extend(lengths.iter().zip(&values).map(|((k, _), v)| (*k, v.as_str())));
        if parent { self.x.open(tag, &attrs) } else { self.x.leaf(tag, &attrs) }
    }

    fn leaf(&mut self, tag: &'static str, text: &[(&str, &str)], lengths: &[(&str, Nm)]) -> io::Result<()> {
        self.element(false, tag, text, lengths)
    }

    /// Writes a point of the model, turning Y up.
    fn point(&mut self, tag: &'static str, p: Point) -> io::Result<()> {
        self.leaf(tag, &[], &[("x", p.x), ("y", -p.y)])
    }

    fn line_desc(&mut self, width: Nm) -> io::Result<()> {
        self.leaf("LineDesc", &[("lineEnd", "ROUND")], &[("lineWidth", width)])
    }

    fn step_to(&mut self, s: Segment) -> io::Result<()> {
        match s.arc {
            None => self.point("PolyStepSegment", s.b),
            Some((c, clockwise)) => self.leaf(
                "PolyStepCurve",
                &[("clockwise", if clockwise { "true" } else { "false" })],
                &[("x", s.b.x), ("y", -s.b.y), ("centerX", c.x), ("centerY", -c.y)],
            ),
        }
    }

    /// Writes a closed contour as `tag`, which is a `Polygon` or a `Cutout`.
    fn ring(&mut self, tag: &'static str, segments: &[Segment]) -> io::Result<()> {
        self.x.open(tag, &[])?;
        self.point("PolyBegin", segments[0].a)?;
        for &s in segments {
            self.step_to(s)?;
        }
        self.x.close()
    }

    fn profile(&mut self, body: &Body) -> io::Result<()> {
        self.x.open("Profile", &[])?;
        self.ring("Polygon", &body.outline)?;
        for c in &body.cutouts {
            self.ring("Cutout", c)?;
        }
        self.x.close()
    }

    /// Writes the step that holds the outline of one of several bodies.
    fn body_step(&mut self, name: &str, body: &Body) -> io::Result<()> {
        let mut attrs = vec![("name", name)];
        attrs.extend(self.revision.step_type().map(|t| ("type", t)));
        self.x.open("Step", &attrs)?;
        self.point("Datum", Point::ZERO)?;
        self.profile(body)?;
        self.x.close()
    }

    fn polygon(&mut self, points: &[Point], at: Point) -> io::Result<()> {
        self.x.open("Contour", &[])?;
        let next = points.iter().cycle().skip(1);
        let edges: Vec<Segment> = points
            .iter()
            .zip(next)
            .map(|(&a, &b)| Segment { a: a + at, b: b + at, arc: None })
            .collect();
        self.ring("Polygon", &edges)?;
        self.x.close()
    }

    /// Writes a stroke from `a` to `b` with round ends as a closed contour of two sides and two
    /// half circles. A circle is the stroke with `a == b`.
    fn stadium(&mut self, a: Point, b: Point, width: Nm) -> io::Result<()> {
        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let length = dx.hypot(dy);
        let r = width as f64 / 2.0;
        let (nx, ny) = if length > 0.0 { (-dy / length * r, dx / length * r) } else { (r, 0.0) };
        let n = Point::new(nx.round() as Nm, ny.round() as Nm);
        let cap = |from: Point, to: Point, center: Point| Segment {
            a: from,
            b: to,
            arc: Some((center, true)),
        };
        let side = |a: Point, b: Point| Segment { a, b, arc: None };
        let ring = if a == b {
            vec![cap(a + n, a - n, a), cap(a - n, a + n, a)]
        } else {
            vec![cap(a + n, a - n, a), side(a - n, b - n), cap(b - n, b + n, b), side(b + n, a + n)]
        };
        self.x.open("Contour", &[])?;
        self.ring("Polygon", &ring)?;
        self.x.close()
    }

    /// Writes the feature element of a shape about the location of its parent.
    fn pad_shape(&mut self, shape: &PadShape) -> io::Result<()> {
        match shape {
            PadShape::Flash(Aperture::Circle { diameter }) => {
                self.leaf("Circle", &[], &[("diameter", *diameter)])
            }
            PadShape::Region(points) => self.polygon(points, Point::ZERO),
            PadShape::Flash(Aperture::Composite(parts)) => {
                self.x.open("UserSpecial", &[])?;
                for part in parts {
                    match part {
                        AperturePart::Circle { center, diameter } => {
                            self.stadium(*center, *center, *diameter)?;
                        }
                        AperturePart::Polygon { points } if points.len() > 2 => {
                            self.polygon(points, Point::ZERO)?;
                        }
                        AperturePart::Polygon { .. } => {}
                        AperturePart::Stroke { a, b, width } => self.stadium(*a, *b, *width)?,
                    }
                }
                self.x.close()
            }
        }
    }

    /// Writes a `Line`, `Arc` or `Contour` in board coordinates.
    fn drawn(&mut self, shape: &FeatureShape) -> io::Result<()> {
        match shape {
            FeatureShape::Line { a, b, width } => {
                let ends = [("startX", a.x), ("startY", -a.y), ("endX", b.x), ("endY", -b.y)];
                self.element(true, "Line", &[], &ends)?;
                self.line_desc(*width)?;
                self.x.close()
            }
            FeatureShape::Arc { start, mid, end, width } => {
                let Some((c, clockwise)) = Segment::arc_through(*start, *mid, *end).arc else {
                    return self.drawn(&FeatureShape::Line { a: *start, b: *end, width: *width });
                };
                let turn = [("clockwise", if clockwise { "true" } else { "false" })];
                let (s, e) = (*start, *end);
                let ends = [
                    ("startX", s.x),
                    ("startY", -s.y),
                    ("endX", e.x),
                    ("endY", -e.y),
                    ("centerX", c.x),
                    ("centerY", -c.y),
                ];
                self.element(true, "Arc", &turn, &ends)?;
                self.line_desc(*width)?;
                self.x.close()
            }
            FeatureShape::Region { points } => self.polygon(points, Point::ZERO),
            FeatureShape::Flash { at, aperture } => {
                unreachable!("flash at {at:?} of {aperture:?} is written as a pad")
            }
        }
    }
}

/// The names the file uses, so that every reference matches its declaration.
struct Names<'a> {
    /// Designator of each component, in model order.
    designators: Vec<String>,
    /// Position and component index of every pin, by reference and pin number.
    pins: BTreeMap<(&'a str, &'a str), Vec<(Point, usize)>>,
    /// Written form of each pad number, one for the whole file.
    numbers: BTreeMap<&'a str, String>,
    nets: Vec<String>,
}

impl<'a> Names<'a> {
    fn new(model: &'a FabModel, revision: Revision) -> Self {
        let mut pins: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (i, c) in model.components.iter().enumerate() {
            for p in &c.pins {
                let key = (c.reference.as_str(), p.number.as_str());
                pins.entry(key).or_default().push((p.at, i));
            }
        }
        let references: Vec<&str> = model
            .components
            .iter()
            .map(|c| if c.reference.is_empty() { "UNREF" } else { c.reference.as_str() })
            .collect();
        let numbers: BTreeSet<&str> = pins
            .keys()
            .map(|&(_, number)| number)
            .filter(|n| !n.is_empty())
            .collect();
        let numbers: Vec<&str> = numbers.into_iter().collect();
        let written = distinct(revision, &numbers);
        let nets: Vec<&str> = model.nets.iter().map(|n| n.name.as_str()).collect();
        Self {
            designators: distinct(revision, &references),
            pins,
            numbers: numbers.into_iter().zip(written).collect(),
            nets: distinct(revision, &nets),
        }
    }

    /// Returns the written form of a pad number; a pad without a number stays without one.
    fn pin(&self, number: &str) -> &str {
        self.numbers.get(number).map_or("", String::as_str)
    }

    /// Returns the designator of the pad at `at`. Components can share a reference, and the
    /// nearest one owns the pad. A component that the variant omits has no designator.
    fn designator(&self, reference: &str, pin: &str, at: Point) -> Option<&str> {
        let (_, i) = self
            .pins
            .get(&(reference, pin))?
            .iter()
            .min_by(|a, b| a.0.dist(at).total_cmp(&b.0.dist(at)))?;
        Some(&self.designators[*i])
    }

    fn net_attr(&self, net: Option<u32>) -> Vec<(&'static str, &str)> {
        net.map(|n| ("net", self.nets[n as usize].as_str())).into_iter().collect()
    }
}

impl<W: Write> Writer<W> {
    fn pin_ref(&mut self, names: &Names, attrs: &FeatureAttrs, at: Point) -> io::Result<()> {
        if let (Some(component), Some(pin)) = (&attrs.component, &attrs.pin)
            && let Some(designator) = names.designator(component, pin, at)
        {
            self.x.leaf("PinRef", &[("componentRef", designator), ("pin", names.pin(pin))])?;
        }
        Ok(())
    }

    fn packages(&mut self, model: &FabModel, names: &Names, stacks: &Stacks) -> io::Result<Vec<String>> {
        let mut used = BTreeSet::new();
        let mut seen: BTreeMap<(&str, Vec<PackagePin>), String> = BTreeMap::new();
        let mut out = Vec::with_capacity(model.components.len());
        for c in &model.components {
            let pins = package_pins(c, stacks, model);
            let key = (c.footprint.as_str(), pins);
            if let Some(n) = seen.get(&key) {
                out.push(n.clone());
                continue;
            }
            let package = unique(self.revision.name(&c.footprint.replace(':', "_")), &mut used);
            self.package(&package, &key.1, names)?;
            out.push(package.clone());
            seen.insert(key, package);
        }
        Ok(out)
    }

    fn package(&mut self, package: &str, pins: &[PackagePin], names: &Names) -> io::Result<()> {
        self.x.open(
            "Package",
            &[("name", package), ("type", "OTHER"), ("pinOneOrientation", "OTHER")],
        )?;
        // The model holds no package body, so the outline bounds the pins.
        let corners: Vec<Point> = pins
            .iter()
            .flat_map(|p| {
                let half = Point::new(p.size.0 / 2, p.size.1 / 2);
                [p.at - half, p.at + half]
            })
            .collect();
        let (lo, hi) = bounds(&corners);
        self.x.open("Outline", &[])?;
        let square = [lo, Point::new(hi.x, lo.y), hi, Point::new(lo.x, hi.y)];
        let edges: Vec<Segment> = (0..4)
            .map(|i| Segment { a: square[i], b: square[(i + 1) % 4], arc: None })
            .collect();
        self.ring("Polygon", &edges)?;
        self.line_desc(0)?;
        self.x.close()?;
        for p in pins {
            let kind = if p.through { "THRU" } else { "SURFACE" };
            self.x.open("Pin", &[("number", names.pin(&p.number)), ("type", kind)])?;
            self.point("Location", p.at)?;
            match p.diameter {
                Some(d) => self.leaf("Circle", &[], &[("diameter", d)])?,
                None => self.leaf("RectCenter", &[], &[("width", p.size.0), ("height", p.size.1)])?,
            }
            self.x.close()?;
        }
        self.x.close()
    }

    fn components(&mut self, model: &FabModel, names: &Names, packages: &[String]) -> io::Result<()> {
        let rows = model.components.iter().zip(&names.designators).zip(packages);
        for ((c, designator), package) in rows {
            let bottom = c.side == LayerSide::Bottom;
            let mount = match c.mount {
                MountType::Smd => "SMT",
                MountType::ThroughHole => "THMT",
                MountType::Other => "OTHER",
            };
            let layer = if bottom { "B.Cu" } else { "F.Cu" };
            self.x.open(
                "Component",
                &[
                    ("refDes", designator),
                    ("packageRef", package),
                    ("part", &c.value),
                    ("layerRef", layer),
                    ("mountType", mount),
                ],
            )?;
            // The file turns the package and then mirrors it left to right for the bottom side.
            let angle = if bottom { 180.0 - c.angle } else { c.angle };
            let angle = (angle.rem_euclid(360.0) * 1e4).round() % 3_600_000.0 / 1e4;
            let angle = format!("{angle:.4}");
            let mirror = if bottom { "true" } else { "false" };
            self.x.leaf("Xform", &[("rotation", &angle), ("mirror", mirror)])?;
            self.point("Location", c.at)?;
            self.x.close()?;
        }
        Ok(())
    }

    fn layer_features(&mut self, model: &FabModel, names: &Names, stacks: &Stacks) -> io::Result<()> {
        for layer in &model.layers {
            if layer.features.is_empty() {
                continue;
            }
            self.x.open("LayerFeature", &[("layerRef", &layer.name)])?;
            // Consecutive features of one net share a set.
            for set in layer.features.chunk_by(|a, b| a.attrs.net == b.attrs.net) {
                self.x.open("Set", &names.net_attr(set[0].attrs.net))?;
                for f in set {
                    match pad_of(f) {
                        Some((at, shape)) => {
                            match stacks.name_at(&(pin_key(&f.attrs), at)) {
                                Some(def) => self.x.open("Pad", &[("padstackDefRef", &def)])?,
                                None => self.x.open("Pad", &[])?,
                            }
                            self.point("Location", at)?;
                            self.pad_shape(&shape)?;
                            self.pin_ref(names, &f.attrs, at)?;
                        }
                        // A region of two points or fewer covers no area.
                        None if matches!(&f.shape, FeatureShape::Region { points } if points.len() < 3) => {
                            continue;
                        }
                        None => {
                            self.x.open("Features", &[])?;
                            self.drawn(&f.shape)?;
                        }
                    }
                    self.x.close()?;
                }
                self.x.close()?;
            }
            self.x.close()?;
        }
        Ok(())
    }

    fn holes(&mut self, model: &FabModel, names: &Names, stacks: &Stacks) -> io::Result<()> {
        let mut number = 0usize;
        for (i, span) in model.drills.iter().enumerate() {
            if span.tools.iter().all(|t| t.hits.is_empty()) {
                continue;
            }
            self.x.open("LayerFeature", &[("layerRef", &drill_layer(model, i))])?;
            for tool in &span.tools {
                let (plus, minus) = tool.tolerance.unwrap_or_default();
                let (plus, minus) = (self.len(plus.abs()), self.len(minus.abs()));
                for hit in &tool.hits {
                    number += 1;
                    let status = match (tool.plated, hit.origin) {
                        (false, _) => "NONPLATED",
                        (true, HoleOrigin::Via) => "VIA",
                        (true, HoleOrigin::Pad) => "PLATED",
                    };
                    let pin = match hit.origin {
                        HoleOrigin::Pad => pin_key(&hit.attrs),
                        HoleOrigin::Via => None,
                    };
                    let def = stacks.name_at(&(pin, hit.at));
                    let mut attrs = names.net_attr(hit.attrs.net);
                    if let Some(def) = &def {
                        attrs.push(("geometry", def));
                    }
                    self.x.open("Set", &attrs)?;
                    let tolerance = [("platingStatus", status), ("plusTol", &plus), ("minusTol", &minus)];
                    self.hole(hit, number, tool.finished_size, &tolerance)?;
                    self.x.close()?;
                }
            }
            self.x.close()?;
        }
        Ok(())
    }

    fn hole(
        &mut self,
        hit: &FabHole,
        number: usize,
        size: Nm,
        common: &[(&str, &str)],
    ) -> io::Result<()> {
        let Some((a, b)) = hit.slot else {
            let id = format!("H{number}");
            let mut text = vec![("name", id.as_str())];
            text.extend_from_slice(common);
            return self.leaf("Hole", &text, &[("diameter", size), ("x", hit.at.x), ("y", -hit.at.y)]);
        };
        let id = format!("S{number}");
        let mut attrs = vec![("name", id.as_str())];
        attrs.extend_from_slice(common);
        self.x.open("SlotCavity", &attrs)?;
        if self.revision.slot_is_stroke() {
            self.drawn(&FeatureShape::Line { a, b, width: size })?;
        } else {
            self.point("Location", hit.at)?;
            self.stadium(a - hit.at, b - hit.at, size)?;
        }
        self.x.close()
    }
}

fn drill_layer(model: &FabModel, span: usize) -> String {
    let s = model.drills[span].span;
    format!("Drill_{}_{}-{}", span + 1, s.start.name(), s.end.name())
}

/// Returns `layerFunction` and `side`.
fn layer_function(function: LayerFunction) -> (&'static str, &'static str) {
    let side = |s| match s {
        LayerSide::Top => "TOP",
        LayerSide::Inner => "INTERNAL",
        LayerSide::Bottom => "BOTTOM",
    };
    match function {
        LayerFunction::Copper { side: s, .. } => ("CONDUCTOR", side(s)),
        LayerFunction::SolderMask(s) => ("SOLDERMASK", side(s)),
        LayerFunction::Legend(s) => ("SILKSCREEN", side(s)),
        LayerFunction::Paste(s) => ("SOLDERPASTE", side(s)),
        LayerFunction::Profile => ("BOARD_OUTLINE", "ALL"),
        LayerFunction::Assembly(s) => ("ASSEMBLY", side(s)),
        LayerFunction::Courtyard(s) => ("COURTYARD", side(s)),
        LayerFunction::Drawing => ("DOCUMENT", "NONE"),
    }
}

/// Writes `model` as one IPC-2581 document.
pub fn write(model: &FabModel, options: &Ipc2581Options, out: impl Write) -> io::Result<()> {
    let mut w = Writer {
        x: Xml::new(out)?,
        revision: options.revision,
        units: options.units,
        precision: options.precision,
    };
    let step = options.revision.name(&model.name);
    let bom = format!("BOM_{step}");
    let stacks = Stacks::build(model);
    let names = Names::new(model, options.revision);
    let layers: Vec<String> = model
        .layers
        .iter()
        .map(|l| l.name.clone())
        .chain((0..model.drills.len()).map(|i| drill_layer(model, i)))
        .collect();

    let bodies = bodies(contours(model));
    // With several bodies, each has a step of its own.
    let body_steps: Vec<String> =
        if bodies.len() > 1 { (1..=bodies.len()).map(|n| format!("{step}_BODY_{n}")).collect() } else { Vec::new() };

    w.x.open(
        "IPC-2581",
        &[("revision", options.revision.code()), ("xmlns", "http://webstds.ipc.org/2581")],
    )?;
    w.x.open("Content", &[("roleRef", "Owner")])?;
    w.x.leaf("FunctionMode", options.revision.function_mode())?;
    for name in std::iter::once(&step).chain(&body_steps) {
        w.x.leaf("StepRef", &[("name", name)])?;
    }
    for l in &layers {
        w.x.leaf("LayerRef", &[("name", l)])?;
    }
    if !model.components.is_empty() {
        w.x.leaf("BomRef", &[("name", &bom)])?;
    }
    w.x.close()?;

    w.x.open("LogisticHeader", &[])?;
    w.x.leaf("Role", &[("id", "Owner"), ("roleFunction", "SENDER")])?;
    w.x.leaf("Enterprise", &[("id", "UNKNOWN"), ("code", "NONE")])?;
    w.x.leaf("Person", &[("name", "UNKNOWN"), ("enterpriseRef", "UNKNOWN"), ("roleRef", "Owner")])?;
    w.x.close()?;

    let version = env!("CARGO_PKG_VERSION");
    w.x.open(
        "HistoryRecord",
        &[("number", "1"), ("origination", DATE), ("software", "ticad"), ("lastChange", DATE)],
    )?;
    w.x.open("FileRevision", &[("fileRevisionId", "1"), ("comment", "")])?;
    w.x.open("SoftwarePackage", &[("name", "ticad"), ("vendor", "ticad"), ("revision", version)])?;
    w.x.leaf("Certification", &[("certificationStatus", "SELFTEST")])?;
    w.x.close()?;
    w.x.close()?;
    w.x.close()?;

    let items = if model.components.is_empty() {
        Vec::new()
    } else {
        write_bom(&mut w.x, options.revision, model, &names, &bom, &step)?
    };

    w.x.open("Ecad", &[("name", &step)])?;
    w.x.leaf("CadHeader", &[("units", options.units.name())])?;
    w.x.open("CadData", &[])?;
    for l in &model.layers {
        let (function, side) = layer_function(l.function);
        w.x.leaf(
            "Layer",
            &[("name", &l.name), ("layerFunction", function), ("side", side), ("polarity", "POSITIVE")],
        )?;
    }
    for (i, span) in model.drills.iter().enumerate() {
        let (from, to) = (span.span.start, span.span.end);
        let side = match (from == LayerId::F_CU, to == LayerId::B_CU) {
            (true, true) => "ALL",
            (true, false) => "TOP",
            (false, true) => "BOTTOM",
            (false, false) => "INTERNAL",
        };
        w.x.open(
            "Layer",
            &[("name", &drill_layer(model, i)), ("layerFunction", "DRILL"), ("side", side), ("polarity", "POSITIVE")],
        )?;
        w.x.leaf("Span", &[("fromLayer", &from.name()), ("toLayer", &to.name())])?;
        w.x.close()?;
    }

    let mut attrs = vec![("name", step.as_str())];
    attrs.extend(options.revision.step_type().map(|t| ("type", t)));
    w.x.open("Step", &attrs)?;
    for (i, stack) in stacks.defs.iter().enumerate() {
        let def = format!("PADSTACK_{}", i + 1);
        w.x.open("PadStackDef", &[("name", &def)])?;
        if let Some((diameter, plated)) = stack.hole {
            let status = if plated { "PLATED" } else { "NONPLATED" };
            let hole = format!("{def}_HOLE");
            w.leaf(
                "PadstackHoleDef",
                &[("name", &hole), ("platingStatus", status)],
                &[("diameter", diameter), ("plusTol", 0), ("minusTol", 0), ("x", 0), ("y", 0)],
            )?;
        }
        for (layer, shape) in &stack.pads {
            let layer = &model.layers[*layer].name;
            w.x.open("PadstackPadDef", &[("layerRef", layer), ("padUse", "REGULAR")])?;
            w.point("Location", Point::ZERO)?;
            w.pad_shape(shape)?;
            w.x.close()?;
        }
        w.x.close()?;
    }
    w.point("Datum", Point::ZERO)?;
    if let [body] = bodies.as_slice() {
        w.profile(body)?;
    }
    for name in &body_steps {
        w.x.leaf(
            "StepRepeat",
            &[
                ("stepRef", name.as_str()),
                ("x", "0"),
                ("y", "0"),
                ("nx", "1"),
                ("ny", "1"),
                ("dx", "0"),
                ("dy", "0"),
                ("angle", "0"),
                ("mirror", "false"),
            ],
        )?;
    }
    let packages = w.packages(model, &names, &stacks)?;
    w.components(model, &names, &packages)?;
    // The pins come from the listed components, so each has a declaration to refer to.
    let mut nets: Vec<Vec<(&str, &str)>> = vec![Vec::new(); names.nets.len()];
    let mut seen = BTreeSet::new();
    for (c, designator) in model.components.iter().zip(&names.designators) {
        for p in &c.pins {
            if let Some(n) = p.net
                && seen.insert((designator, p.number.as_str()))
            {
                nets[n as usize].push((designator, &p.number));
            }
        }
    }
    for (pins, id) in nets.iter().zip(&names.nets) {
        if pins.is_empty() {
            continue;
        }
        w.x.open("LogicalNet", &[("name", id)])?;
        for (component, pin) in pins {
            w.x.leaf("PinRef", &[("componentRef", component), ("pin", names.pin(pin))])?;
        }
        w.x.close()?;
    }
    w.layer_features(model, &names, &stacks)?;
    w.holes(model, &names, &stacks)?;
    w.x.close()?; // Step
    for (name, body) in body_steps.iter().zip(&bodies) {
        w.body_step(name, body)?;
    }
    for _ in ["CadData", "Ecad"] {
        w.x.close()?;
    }
    if options.revision.needs_vendor_list() && !items.is_empty() {
        write_vendor_list(&mut w.x, &items, &format!("AVL_{step}"))?;
    }
    w.x.close()?;
    w.x.finish()
}

/// Writes a vendor list that names no vendor for any of the BOM items.
fn write_vendor_list<W: Write>(x: &mut Xml<W>, items: &[String], name: &str) -> io::Result<()> {
    x.open("Avl", &[("name", name)])?;
    x.leaf(
        "AvlHeader",
        &[("title", name), ("source", "ticad"), ("author", "UNKNOWN"), ("datetime", DATE), ("version", "1")],
    )?;
    for item in items {
        x.leaf("AvlItem", &[("OEMDesignNumber", item)])?;
    }
    x.close()
}

/// Writes one BOM item for each footprint and value, and returns their design numbers.
fn write_bom<W: Write>(
    x: &mut Xml<W>,
    revision: Revision,
    model: &FabModel,
    names: &Names,
    bom: &str,
    step: &str,
) -> io::Result<Vec<String>> {
    let mut items: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (c, d) in model.components.iter().zip(&names.designators) {
        items.entry((&c.footprint, &c.value, c.exclude_from_bom)).or_default().push((c, d));
    }
    x.open("Bom", &[("name", bom)])?;
    x.open("BomHeader", &[("assembly", step), ("revision", "1")])?;
    x.leaf("StepRef", &[("name", step)])?;
    x.close()?;
    let mut used = BTreeSet::new();
    let mut ids = Vec::with_capacity(items.len());
    for ((footprint, value, excluded), parts) in items {
        let id = unique(revision.design_number(&format!("{footprint}_{value}")), &mut used);
        let category = if excluded { "DOCUMENT" } else { "ELECTRICAL" };
        let quantity = parts.len().to_string();
        let pins = parts[0].0.pins.len().to_string();
        x.open(
            "BomItem",
            &[("OEMDesignNumberRef", &id), ("quantity", &quantity), ("pinCount", &pins), ("category", category)],
        )?;
        for (c, designator) in parts {
            let layer = if c.side == LayerSide::Bottom { "B.Cu" } else { "F.Cu" };
            let populate = if c.fitted { "true" } else { "false" };
            x.leaf("RefDes", &[("name", designator), ("populate", populate), ("layerRef", layer)])?;
        }
        x.leaf("Characteristics", &[("category", category)])?;
        x.close()?;
        ids.push(id);
    }
    x.close()?;
    Ok(ids)
}
