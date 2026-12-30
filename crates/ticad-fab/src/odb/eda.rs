//! The component, net and package data of an ODB++ job: `eda/data`, the two `components`
//! files and `netlists/cadnet/netlist`.
//!
//! # Placement
//!
//! A package shows its footprint as seen on the top side and unturned. A consumer mirrors the
//! package left to right for a mirrored component, turns it clockwise by the rotation, and then
//! moves it to the component position.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use ticad_model::{MountType, Nm, Point};

use super::features::{mm, xy};
use super::{distinct, token, VERSION};
use crate::drill::spans::SpanKind;
use crate::drill::HoleOrigin;
use crate::fabmodel::{
    Aperture, AperturePart, FabComponent, FabFeature, FabModel, FeatureAttrs, FeatureShape,
    LayerFunction, LayerSide,
};

const NONE_NET: &str = "$NONE$";

/// What the board holds for one pin of a component.
#[derive(Default)]
struct Pin {
    /// The copper features of its pad, as layer and feature numbers.
    copper: Vec<(usize, usize)>,
    /// The holes of its pad, as layer and feature numbers.
    holes: Vec<(usize, usize)>,
    /// The diameter of its first hole.
    hole: Option<Nm>,
    /// Whether the solder mask is open over it, on the top and on the bottom.
    open: [bool; 2],
}

/// One via position of one net.
#[derive(Default)]
struct Via {
    copper: Vec<(usize, usize)>,
    holes: Vec<(usize, usize)>,
    hole: Nm,
    open: [bool; 2],
}

/// The features of the board, sorted by the pin, via or net that owns them.
pub(super) struct Design<'a> {
    model: &'a FabModel,
    /// One entry for each pin of each component, in model order.
    pins: Vec<Vec<Pin>>,
    vias: BTreeMap<(Point, Option<u32>), Via>,
    /// The other copper of each net: strokes, then filled areas.
    traces: Vec<Vec<(usize, usize)>>,
    planes: Vec<Vec<(usize, usize)>>,
    /// The written net names; net 0 holds what has no net.
    nets: Vec<String>,
}

/// Returns where a feature sits.
fn anchor(shape: &FeatureShape) -> Point {
    match shape {
        FeatureShape::Flash { at, .. } => *at,
        FeatureShape::Line { a, b, .. } => Point::new((a.x + b.x) / 2, (a.y + b.y) / 2),
        FeatureShape::Arc { mid, .. } => *mid,
        FeatureShape::Region { points } => {
            let (lo, hi) = bounds(points);
            Point::new((lo.x + hi.x) / 2, (lo.y + hi.y) / 2)
        }
    }
}

fn bounds(points: &[Point]) -> (Point, Point) {
    let first = points.first().copied().unwrap_or(Point::ZERO);
    points.iter().fold((first, first), |(lo, hi), p| {
        (
            Point::new(lo.x.min(p.x), lo.y.min(p.y)),
            Point::new(hi.x.max(p.x), hi.y.max(p.y)),
        )
    })
}

/// The position, component index and pin index of one pin.
type Place = (Point, usize, usize);

/// Finds the pin that a pad or hole belongs to. Components can share a reference and pads a
/// number, and the nearest one owns the feature.
struct PinIndex<'a>(BTreeMap<(&'a str, &'a str), Vec<Place>>);

impl<'a> PinIndex<'a> {
    fn new(model: &'a FabModel) -> Self {
        let mut map: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (i, c) in model.components.iter().enumerate() {
            for (j, p) in c.pins.iter().enumerate() {
                let key = (c.reference.as_str(), p.number.as_str());
                map.entry(key).or_default().push((p.at, i, j));
            }
        }
        Self(map)
    }

    fn find(&self, attrs: &FeatureAttrs, at: Point) -> Option<(usize, usize)> {
        let key = (attrs.component.as_deref()?, attrs.pin.as_deref()?);
        self.0
            .get(&key)?
            .iter()
            .min_by(|a, b| a.0.dist(at).total_cmp(&b.0.dist(at)))
            .map(|&(_, i, j)| (i, j))
    }
}

fn side_index(side: LayerSide) -> usize {
    usize::from(side == LayerSide::Bottom)
}

impl<'a> Design<'a> {
    pub(super) fn new(model: &'a FabModel) -> Self {
        let index = PinIndex::new(model);
        let mut pins: Vec<Vec<Pin>> = model
            .components
            .iter()
            .map(|c| c.pins.iter().map(|_| Pin::default()).collect())
            .collect();
        let mut vias: BTreeMap<(Point, Option<u32>), Via> = BTreeMap::new();
        for (i, span) in model.drills.iter().enumerate() {
            let layer = model.layers.len() + i;
            // A back drill or counterbore machines a hole again; it does not make a via.
            let primary = !matches!(span.kind, SpanKind::BackDrill | SpanKind::PostMachining);
            let hits = span.tools.iter().flat_map(|t| t.hits.iter().map(move |h| (t, h)));
            for (number, (tool, hit)) in hits.enumerate() {
                match hit.origin {
                    HoleOrigin::Pad => {
                        if let Some((c, p)) = index.find(&hit.attrs, hit.at) {
                            let pin = &mut pins[c][p];
                            pin.holes.push((layer, number));
                            if primary {
                                pin.hole.get_or_insert(tool.finished_size);
                            }
                        }
                    }
                    HoleOrigin::Via => {
                        let via = if primary {
                            let via = vias.entry((hit.at, hit.attrs.net)).or_default();
                            via.hole = tool.finished_size;
                            Some(via)
                        } else {
                            vias.get_mut(&(hit.at, hit.attrs.net))
                        };
                        if let Some(via) = via {
                            via.holes.push((layer, number));
                        }
                    }
                }
            }
        }
        // A mask opening names no net, so it finds its via by position.
        let mut via_places: BTreeMap<Point, Vec<Option<u32>>> = BTreeMap::new();
        for &(at, net) in vias.keys() {
            via_places.entry(at).or_default().push(net);
        }
        let mut traces = vec![Vec::new(); model.nets.len()];
        let mut planes = vec![Vec::new(); model.nets.len()];
        for (l, layer) in model.layers.iter().enumerate() {
            let (copper, mask) = match layer.function {
                LayerFunction::Copper { .. } => (true, None),
                LayerFunction::SolderMask(side) => (false, Some(side_index(side))),
                _ => continue,
            };
            for (n, f) in layer.features.iter().enumerate() {
                let at = anchor(&f.shape);
                if f.attrs.component.is_some() {
                    if let Some((c, p)) = index.find(&f.attrs, at) {
                        match mask {
                            Some(side) => pins[c][p].open[side] = true,
                            None => pins[c][p].copper.push((l, n)),
                        }
                        continue;
                    }
                } else if matches!(f.shape, FeatureShape::Flash { .. }) {
                    if let Some(side) = mask {
                        for net in via_places.get(&at).into_iter().flatten() {
                            if let Some(via) = vias.get_mut(&(at, *net)) {
                                via.open[side] = true;
                            }
                        }
                        continue;
                    }
                    if let Some(via) = vias.get_mut(&(at, f.attrs.net)) {
                        via.copper.push((l, n));
                        continue;
                    }
                }
                if copper && let Some(net) = f.attrs.net {
                    if matches!(f.shape, FeatureShape::Region { .. }) {
                        planes[net as usize].push((l, n));
                    } else {
                        traces[net as usize].push((l, n));
                    }
                }
            }
        }
        let raw: Vec<&str> = std::iter::once(NONE_NET)
            .chain(model.nets.iter().map(|n| n.name.as_str()))
            .collect();
        Self { model, pins, vias, traces, planes, nets: distinct(&raw, token) }
    }

    /// The position and net of every via.
    pub(super) fn via_sites(&self) -> BTreeSet<(Point, Option<u32>)> {
        self.vias.keys().copied().collect()
    }

    fn components_on(&self, side: usize) -> impl Iterator<Item = (usize, &'a FabComponent)> {
        self.model
            .components
            .iter()
            .enumerate()
            .filter(move |(_, c)| side_index(c.side) == side)
    }
}

fn net_number(net: Option<u32>) -> usize {
    net.map_or(0, |n| n as usize + 1)
}

/// Turns a point of the board into the axes of the package of `c`, with Y up.
fn to_package(c: &FabComponent, p: Point) -> Point {
    let local = (p - c.at).rotated(-c.angle);
    // A flipped footprint is mirrored top to bottom in the model, and Y is down there.
    if c.side == LayerSide::Bottom {
        local
    } else {
        Point::new(local.x, -local.y)
    }
}

/// A pin of a package.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct PackagePin {
    name: String,
    at: Point,
    hole: Nm,
    electrical: bool,
    /// Whether the pad is a circle of the size of the box.
    round: bool,
    lo: Point,
    hi: Point,
}

/// Returns the box of a pad feature in the axes of the package, and whether it is a circle.
fn pad_box(c: &FabComponent, f: &FabFeature) -> (Point, Point, bool) {
    let disc = |center: Point, d: Nm| {
        let p = to_package(c, center);
        [Point::new(p.x - d / 2, p.y - d / 2), Point::new(p.x + d / 2, p.y + d / 2)]
    };
    let mut round = false;
    let points: Vec<Point> = match &f.shape {
        FeatureShape::Flash { at, aperture: Aperture::Circle { diameter } } => {
            round = true;
            disc(*at, *diameter).into()
        }
        FeatureShape::Flash { at, aperture: Aperture::Composite(parts) } => parts
            .iter()
            .flat_map(|part| match part {
                AperturePart::Circle { center, diameter } => {
                    disc(*at + *center, *diameter).to_vec()
                }
                AperturePart::Polygon { points } => {
                    points.iter().map(|p| to_package(c, *at + *p)).collect()
                }
                AperturePart::Stroke { a, b, width } => {
                    [disc(*at + *a, *width), disc(*at + *b, *width)].concat()
                }
            })
            .collect(),
        FeatureShape::Line { a, b, width } => [disc(*a, *width), disc(*b, *width)].concat(),
        FeatureShape::Arc { start, mid, end, width } => {
            [disc(*start, *width), disc(*mid, *width), disc(*end, *width)].concat()
        }
        FeatureShape::Region { points } => points.iter().map(|p| to_package(c, *p)).collect(),
    };
    let (lo, hi) = bounds(&points);
    (lo, hi, round)
}

/// The packages of a job, and the package of each component.
pub(super) struct Packages {
    defs: Vec<(String, Vec<PackagePin>)>,
    of: Vec<usize>,
}

impl Packages {
    pub(super) fn new(design: &Design) -> Self {
        let model = design.model;
        let mut seen: BTreeMap<(&str, Vec<PackagePin>), usize> = BTreeMap::new();
        let mut names = Vec::new();
        let mut defs = Vec::new();
        let mut of = Vec::with_capacity(model.components.len());
        for (c, pins) in model.components.iter().zip(&design.pins) {
            let numbers: Vec<&str> = c.pins.iter().map(|p| p.number.as_str()).collect();
            let pins: Vec<PackagePin> = c
                .pins
                .iter()
                .zip(pins)
                .zip(distinct(&numbers, token))
                .map(|((p, data), name)| {
                    let at = to_package(c, p.at);
                    // The pad on the side of the component shows the package best.
                    let pad = data
                        .copper
                        .iter()
                        .max_by_key(|(l, _)| {
                            matches!(model.layers[*l].function,
                                LayerFunction::Copper { side, .. } if side == c.side)
                        })
                        .map(|&(l, n)| pad_box(c, &model.layers[l].features[n]));
                    let (lo, hi, round) = pad.unwrap_or_else(|| {
                        let half = Point::new(data.hole.unwrap_or(0) / 2, data.hole.unwrap_or(0) / 2);
                        (at - half, at + half, true)
                    });
                    PackagePin {
                        name,
                        at,
                        hole: data.hole.unwrap_or(0),
                        electrical: p.net.is_some(),
                        round,
                        lo,
                        hi,
                    }
                })
                .collect();
            let next = defs.len();
            let index = *seen.entry((c.footprint.as_str(), pins.clone())).or_insert(next);
            if index == next {
                names.push(c.footprint.as_str());
                defs.push(pins);
            }
            of.push(index);
        }
        let names: Vec<String> = names.iter().map(|n| n.replace(':', "_")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        Self { defs: distinct(&names, token).into_iter().zip(defs).collect(), of }
    }

    fn write(&self, out: &mut String) {
        for (i, (name, pins)) in self.defs.iter().enumerate() {
            let pitch = pins
                .iter()
                .enumerate()
                .flat_map(|(i, a)| pins[i + 1..].iter().map(|b| a.at.dist(b.at)))
                .filter(|d| *d > 0.0)
                .fold(None, |best: Option<f64>, d| Some(best.map_or(d, |b| b.min(d))))
                .map_or(0, |d| d.round() as Nm);
            let corners: Vec<Point> = pins.iter().flat_map(|p| [p.lo, p.hi]).collect();
            let (lo, hi) = bounds(&corners);
            let _ = writeln!(
                out,
                "# PKG {i}\nPKG {name} {} {} {} {} {}",
                mm(pitch),
                mm(lo.x),
                mm(lo.y),
                mm(hi.x),
                mm(hi.y)
            );
            // Package data is already Y up, so it is written as it is.
            let rect = |lo: Point, hi: Point| {
                format!("RC {} {} {} {}", mm(lo.x), mm(lo.y), mm(hi.x - lo.x), mm(hi.y - lo.y))
            };
            let _ = writeln!(out, "{}", rect(lo, hi));
            for p in pins {
                let (kind, mount) = if p.hole > 0 { ('T', 'T') } else { ('S', 'S') };
                let electrical = if p.electrical { 'E' } else { 'U' };
                let _ = writeln!(
                    out,
                    "PIN {} {kind} {} {} {} {electrical} {mount}",
                    p.name,
                    mm(p.at.x),
                    mm(p.at.y),
                    mm(p.hole)
                );
                if p.round {
                    let r = (p.hi.x - p.lo.x) / 2;
                    let _ = writeln!(out, "CR {} {} {}", mm(p.at.x), mm(p.at.y), mm(r));
                } else {
                    let _ = writeln!(out, "{}", rect(p.lo, p.hi));
                }
            }
        }
    }
}

/// The subnets of one net as they are written.
type Subnets<'a> = Vec<(String, Vec<&'a (usize, usize)>, Vec<&'a (usize, usize)>)>;

/// Returns `eda/data` and the `components` files of the top and bottom sides. `layers` names
/// the layers in the order that the feature references count them.
pub(super) fn files(design: &Design, layers: &[String]) -> (String, [String; 2]) {
    let model = design.model;
    let packages = Packages::new(design);
    let mut nets: Vec<Subnets> = vec![Vec::new(); design.nets.len()];
    let references: Vec<&str> = model
        .components
        .iter()
        .map(|c| if c.reference.is_empty() { "UNREF" } else { c.reference.as_str() })
        .collect();
    let references = distinct(&references, token);

    let components = [0, 1].map(|side| {
        let mut out = String::from(
            "UNITS=MM\n#\n#Feature attribute names\n#\n@0 .comp_mount_type\n@1 .no_pop\n",
        );
        for (number, (i, c)) in design.components_on(side).enumerate() {
            let bottom = c.side == LayerSide::Bottom;
            let mirror = if bottom { 'M' } else { 'N' };
            // Clockwise in the file is the reverse of the board angle. A mirrored package is
            // also turned half a turn, because a flip on the board is top to bottom.
            let angle = if bottom { 180.0 - c.angle } else { -c.angle };
            // Adding zero turns a negative zero into zero.
            let angle = (angle.rem_euclid(360.0) * 1e4).round() % 3_600_000.0 / 1e4 + 0.0;
            let mount = match c.mount {
                MountType::Smd => 1,
                MountType::ThroughHole => 2,
                MountType::Other => 0,
            };
            let populate = if c.fitted { "" } else { ",1" };
            let part = if c.value.is_empty() { &c.footprint } else { &c.value };
            let _ = writeln!(
                out,
                "# CMP {number}\nCMP {} {} {angle} {mirror} {} {} ;0={mount}{populate}",
                packages.of[i],
                xy(c.at),
                references[i],
                token(part),
            );
            let mut fields = BTreeMap::from([("Value", c.value.as_str())]);
            fields.extend(c.fields.iter().map(|(k, v)| (k.as_str(), v.as_str())));
            for (name, value) in fields {
                let value = value.replace('\'', "\u{2019}").replace(char::is_control, " ");
                let _ = writeln!(out, "PRP {} '{value}'", token(name));
            }
            let names = &packages.defs[packages.of[i]].1;
            for (j, (p, data)) in c.pins.iter().zip(&design.pins[i]).enumerate() {
                let net = net_number(p.net);
                let subnet = nets[net].len();
                let side_code = if bottom { 'B' } else { 'T' };
                nets[net].push((
                    format!("TOP {side_code} {number} {j}"),
                    data.copper.iter().collect(),
                    data.holes.iter().collect(),
                ));
                let _ = writeln!(
                    out,
                    "TOP {j} {} {angle} {mirror} {net} {subnet} {}",
                    xy(p.at),
                    names[j].name
                );
            }
            out.push_str("#\n");
        }
        out
    });

    for ((_, net), via) in &design.vias {
        nets[net_number(*net)].push((
            "VIA".into(),
            via.copper.iter().collect(),
            via.holes.iter().collect(),
        ));
    }
    for (net, (traces, planes)) in design.traces.iter().zip(&design.planes).enumerate() {
        if !traces.is_empty() {
            nets[net + 1].push(("TRC".into(), traces.iter().collect(), Vec::new()));
        }
        if !planes.is_empty() {
            nets[net + 1].push(("PLN S C 0".into(), planes.iter().collect(), Vec::new()));
        }
    }

    let mut eda = format!("HDR ticad {VERSION}\nUNITS=MM\nLYR {}\n", layers.join(" "));
    for (i, (name, subnets)) in design.nets.iter().zip(&nets).enumerate() {
        let _ = writeln!(eda, "#NET {i}\nNET {name}");
        for (head, copper, holes) in subnets {
            let _ = writeln!(eda, "SNT {head}");
            for (layer, feature) in copper {
                let _ = writeln!(eda, "FID C {layer} {feature}");
            }
            for (layer, feature) in holes {
                let _ = writeln!(eda, "FID H {layer} {feature}");
            }
        }
    }
    packages.write(&mut eda);
    (eda, components)
}

/// Returns the letter of the exposure of a point from the mask openings on the two sides.
fn exposure(open: [bool; 2]) -> char {
    match open {
        [true, true] => 'e',
        [false, false] => 'c',
        // Covered on the secondary or on the primary side only.
        [true, false] => 's',
        [false, true] => 'p',
    }
}

/// Returns `netlists/cadnet/netlist`: a point for each pin with a pad or hole, and for each via.
pub(super) fn netlist(design: &Design) -> String {
    let model = design.model;
    let mut out = String::from("H optimize n staggered n\n");
    for (i, name) in design.nets.iter().enumerate() {
        let _ = writeln!(out, "${i} {name}");
    }
    out.push_str("#\n#Netlist points\n#\n");
    for (c, pins) in model.components.iter().zip(&design.pins) {
        for (p, data) in c.pins.iter().zip(pins) {
            let net = net_number(p.net);
            if let Some(hole) = data.hole {
                let exp = exposure(data.open);
                let _ = writeln!(out, "{net} {} {} B e {exp}", mm(hole / 2), xy(p.at));
                continue;
            }
            let Some(&(l, n)) = data.copper.first() else { continue };
            let (lo, hi, _) = pad_box(c, &model.layers[l].features[n]);
            // The box is in the axes of the package; a quarter turn swaps its sides.
            let (mut w, mut h) = (hi.x - lo.x, hi.y - lo.y);
            if (c.angle.rem_euclid(180.0) - 90.0).abs() < 45.0 {
                std::mem::swap(&mut w, &mut h);
            }
            let bottom = matches!(
                model.layers[l].function,
                LayerFunction::Copper { side: LayerSide::Bottom, .. }
            );
            let (side, exp) = if bottom {
                ('D', if data.open[1] { 'e' } else { 'c' })
            } else {
                ('T', if data.open[0] { 'e' } else { 'c' })
            };
            let _ = writeln!(out, "{net} 0 {} {side} {} {} e {exp}", xy(p.at), mm(w), mm(h));
        }
    }
    for ((at, net), via) in &design.vias {
        // The side follows from the copper pads of the via.
        let reaches = |side: LayerSide| {
            via.copper.iter().any(|(l, _)| matches!(model.layers[*l].function,
                LayerFunction::Copper { side: s, .. } if s == side))
        };
        let side = match (reaches(LayerSide::Top), reaches(LayerSide::Bottom)) {
            (true, true) => 'B',
            (true, false) => 'T',
            (false, true) => 'D',
            (false, false) => 'I',
        };
        let _ = writeln!(
            out,
            "{} {} {} {side} m {}",
            net_number(*net),
            mm(via.hole / 2),
            xy(*at),
            exposure(via.open)
        );
    }
    out
}
