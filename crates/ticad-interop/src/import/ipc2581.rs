//! IPC-2581 (revisions B and C) reader and layer stack import (`REQ_LIB_177`, `ARCH_IO_003`).
//!
//! [`read`] turns a file into an [`Ipc2581`] intermediate model: layers, stack, features,
//! drills, components and nets. [`layer_stack`] turns the model's stack into a native
//! [`LayerStack`]. The file is untrusted: a document type declaration is refused, so no entity
//! is ever declared or expanded, and depth, element count and file size are bounded. Lengths
//! are converted to nanometres with integer arithmetic from the decimal text.

use crate::import::{ImportError, ImportReport};
use crate::loss::SourceLocation;
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use ticad_model::stack::{LayerStack, LayerUid, Slab, StackKind, StackLayer};
use ticad_model::units::Nm;

const MAX_DEPTH: usize = 64;
const MAX_ELEMENTS: usize = 4_000_000;
const MAX_BYTES: u64 = 256 * 1024 * 1024;
const MAX_STACK_LAYERS: usize = 256;
/// Largest length accepted (1 km), which keeps every sum of stack thicknesses inside [`Nm`].
const MAX_NM: i128 = 1_000_000_000_000;

/// The intermediate model of one IPC-2581 file.
#[derive(Debug, Clone, Default)]
pub struct Ipc2581 {
    /// `"B"` or `"C"`, with any minor suffix the file states.
    pub revision: String,
    pub layers: Vec<Layer>,
    /// The first `Stackup` of the file.
    pub stack: Option<Stack>,
    /// Name of the first `Step`; features, drills, components and nets are read from it.
    pub step: String,
    pub profile: Vec<Shape>,
    pub features: Vec<Feature>,
    pub drills: Vec<Drill>,
    pub components: Vec<Component>,
    pub nets: Vec<Net>,
    /// `DictionaryStandard` entries by id.
    pub primitives: BTreeMap<String, Primitive>,
    /// `DictionaryUser` entries by id.
    pub user_primitives: BTreeMap<String, Vec<Shape>>,
}

/// A `Layer` element.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Layer {
    pub name: String,
    /// `layerFunction`, such as `CONDUCTOR` or `DIELCORE`.
    pub function: String,
    pub side: String,
    pub polarity: String,
    /// First and last layer of a drill span.
    pub span: Option<(String, String)>,
    spec_refs: Vec<String>,
}

/// The `Stackup` element.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Stack {
    pub name: String,
    pub overall_thickness: Option<Nm>,
    /// Top to bottom.
    pub layers: Vec<StackEntry>,
}

/// One `StackupLayer`, with the values of the specifications it refers to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StackEntry {
    pub layer: String,
    pub thickness: Nm,
    pub material: String,
    pub epsilon_r: Option<f64>,
    pub loss_tangent: Option<f64>,
    /// Copper weight in oz/ft^2.
    pub weight_oz: Option<f64>,
    pub line: usize,
    sequence: Option<f64>,
    spec_refs: Vec<String>,
}

/// Outline, line or primitive geometry. Coordinates and widths are in nanometres.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    Polyline { path: Vec<PathStep>, width: Option<Nm> },
    /// A filled outline and its holes.
    Contour { outline: Vec<PathStep>, cutouts: Vec<Vec<PathStep>> },
    Line { start: (Nm, Nm), end: (Nm, Nm), width: Option<Nm> },
    Arc { start: (Nm, Nm), end: (Nm, Nm), center: (Nm, Nm), clockwise: bool, width: Option<Nm> },
    /// Reference into [`Ipc2581::primitives`].
    Standard(String),
    /// Reference into [`Ipc2581::user_primitives`].
    User(String),
}

/// One step of a polyline or polygon. The first step of a path is a segment to its start point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathStep {
    pub to: (Nm, Nm),
    /// Arc centre and clockwise flag for a curved step.
    pub arc: Option<((Nm, Nm), bool)>,
}

/// One drawn or flashed object of a `LayerFeature`.
#[derive(Debug, Clone, PartialEq)]
pub struct Feature {
    pub layer: String,
    pub net: String,
    pub component: String,
    pub pin: String,
    /// `true` for a `Pad` element (a flash).
    pub pad: bool,
    /// `padstackDefRef` of a pad.
    pub padstack: String,
    pub at: (Nm, Nm),
    /// Degrees.
    pub rotation: f64,
    pub mirror: bool,
    pub shape: Option<Shape>,
}

/// A `Hole` or `SlotCavity`.
#[derive(Debug, Clone, PartialEq)]
pub struct Drill {
    pub name: String,
    pub layer: String,
    pub net: String,
    /// Zero for a slot, whose size is its `outline`.
    pub diameter: Nm,
    pub plating: String,
    pub at: (Nm, Nm),
    pub outline: Vec<Shape>,
}

/// A placed `Component`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Component {
    pub refdes: String,
    pub package: String,
    pub part: String,
    pub layer: String,
    pub mount: String,
    pub at: (Nm, Nm),
    /// Degrees.
    pub rotation: f64,
    pub mirror: bool,
}

/// A `LogicalNet` and its pins as (component, pin).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Net {
    pub name: String,
    pub pins: Vec<(String, String)>,
}

/// A standard primitive: its element name and the lengths it gives.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Primitive {
    pub kind: String,
    pub lengths: BTreeMap<String, Nm>,
}

/// Read and parse the local file at `path`.
pub fn read_file(path: &Path) -> Result<(Ipc2581, ImportReport), ImportError> {
    let fail = |e: std::io::Error| ImportError(format!("{}: {e}", path.display()));
    let meta = std::fs::metadata(path).map_err(fail)?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return Err(ImportError(format!("{}: not a file of at most {MAX_BYTES} bytes", path.display())));
    }
    let bytes = std::fs::read(path).map_err(fail)?;
    let (doc, report) = read(&bytes).map_err(|e| ImportError(format!("{}: {e}", path.display())))?;
    Ok((doc, report.with_source(path.display().to_string())))
}

/// Parse IPC-2581 XML. Malformed input is an error, never a panic. Elements the reader does not
/// know or does not read are listed in the report.
pub fn read(bytes: &[u8]) -> Result<(Ipc2581, ImportReport), ImportError> {
    let text = match std::str::from_utf8(bytes) {
        Ok(s) => s.strip_prefix('\u{feff}').unwrap_or(s).to_owned(),
        Err(_) => bytes.iter().map(|&b| char::from(b)).collect(),
    };
    let root = parse_xml(&text)?;
    if root.name != "IPC-2581" {
        return Err(err(root.line, "the root element is not <IPC-2581>"));
    }
    let revision = root.attr("revision").to_owned();
    if !(revision.starts_with('B') || revision.starts_with('C')) {
        return Err(err(root.line, format!("unsupported IPC-2581 revision '{revision}' (B and C are read)")));
    }
    let mut r = Walker::default();
    r.doc.revision = revision;
    r.report = ImportReport::new("ipc2581");
    r.root(&root)?;
    let Walker { mut doc, specs, unknown, mut report, .. } = r;

    let layer_specs: BTreeMap<&str, &[String]> = doc.layers.iter().map(|l| (l.name.as_str(), l.spec_refs.as_slice())).collect();
    if let Some(stack) = doc.stack.as_mut() {
        for e in &mut stack.layers {
            let refs = e.spec_refs.iter().chain(layer_specs.get(e.layer.as_str()).into_iter().flat_map(|r| r.iter()));
            for id in refs {
                let Some(s) = specs.get(id) else {
                    report.approx_object(format!("specification {id}"), SourceLocation::line(e.line), "referenced but not defined");
                    continue;
                };
                if e.material.is_empty() {
                    e.material.clone_from(&s.material);
                }
                e.epsilon_r = e.epsilon_r.or(s.epsilon_r);
                e.loss_tangent = e.loss_tangent.or(s.loss_tangent);
                e.weight_oz = e.weight_oz.or(s.weight_oz);
            }
        }
    }
    for ((parent, name, known), (count, line)) in unknown {
        let reason = if known { "not read by the IPC-2581 reader" } else { "unknown element" };
        report.drop_object(format!("<{name}> in <{parent}> ({count} time(s))"), SourceLocation::line(line), reason);
    }
    report.imported_objects = doc.stack.as_ref().map_or(0, |s| s.layers.len()) + doc.features.len() + doc.drills.len() + doc.components.len() + doc.nets.len();
    Ok((doc, report))
}

fn err(line: usize, msg: impl std::fmt::Display) -> ImportError {
    ImportError(format!("IPC-2581 line {line}: {msg}"))
}

struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Node>,
    line: usize,
}

impl Node {
    fn attr(&self, key: &str) -> &str {
        self.attrs.iter().find(|(k, _)| k == key).map_or("", |(_, v)| v.as_str())
    }
}

fn start_node(e: &BytesStart<'_>, line: usize) -> Result<Node, ImportError> {
    let name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
    let mut attrs = Vec::new();
    for a in e.attributes() {
        let a = a.map_err(|x| err(line, format!("bad attribute: {x}")))?;
        let key = String::from_utf8_lossy(a.key.local_name().as_ref()).into_owned();
        // Only the predefined and numeric entities resolve; any other is an error.
        let value = a
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map_err(|x| err(line, format!("bad attribute value: {x}")))?
            .into_owned();
        attrs.push((key, value));
    }
    Ok(Node { name, attrs, children: Vec::new(), line })
}

/// Build the element tree. Text content is not kept: IPC-2581 carries its data in attributes.
fn parse_xml(src: &str) -> Result<Node, ImportError> {
    let mut reader = Reader::from_str(src);
    let mut stack: Vec<Node> = Vec::new();
    let mut root: Option<Node> = None;
    let (mut line, mut counted, mut elements) = (1usize, 0usize, 0usize);
    loop {
        let offset = usize::try_from(reader.buffer_position()).unwrap_or(usize::MAX).min(src.len());
        if offset > counted {
            line += src.as_bytes()[counted..offset].iter().filter(|&&b| b == b'\n').count();
            counted = offset;
        }
        let event = reader.read_event().map_err(|e| err(line, e))?;
        let done = match event {
            Event::DocType(_) => return Err(err(line, "a document type declaration is not allowed")),
            Event::Start(e) => {
                elements += 1;
                if stack.len() >= MAX_DEPTH {
                    return Err(err(line, format!("elements nested deeper than {MAX_DEPTH}")));
                }
                stack.push(start_node(&e, line)?);
                None
            }
            Event::Empty(e) => {
                elements += 1;
                Some(start_node(&e, line)?)
            }
            Event::End(_) => Some(stack.pop().ok_or_else(|| err(line, "unbalanced end tag"))?),
            Event::Eof => break,
            _ => None,
        };
        if elements > MAX_ELEMENTS {
            return Err(err(line, format!("more than {MAX_ELEMENTS} elements")));
        }
        if let Some(node) = done {
            match stack.last_mut() {
                Some(parent) => parent.children.push(node),
                None if root.is_none() => root = Some(node),
                None => return Err(err(line, "more than one root element")),
            }
        }
    }
    if let Some(open) = stack.last() {
        return Err(err(line, format!("unexpected end of file inside <{}>", open.name)));
    }
    root.ok_or_else(|| err(line, "no XML root element"))
}

/// Nanometres per file unit.
fn unit_nm(units: &str, line: usize) -> Result<i128, ImportError> {
    match units.to_ascii_uppercase().as_str() {
        "MILLIMETER" => Ok(1_000_000),
        "MICRON" => Ok(1_000),
        "INCH" => Ok(25_400_000),
        _ => Err(err(line, format!("unknown units '{units}'"))),
    }
}

/// Convert the decimal number `text`, in units of `scale` nanometres, to nanometres. The
/// arithmetic is on integers; a remainder below 1 nm rounds half away from zero.
fn exact_nm(text: &str, scale: i128) -> Option<Nm> {
    let t = text.trim();
    let (negative, t) = match t.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let (mantissa, exponent) = match t.split_once(['e', 'E']) {
        Some((m, e)) => (m, e.parse::<i32>().ok()?),
        None => (t, 0),
    };
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if whole.is_empty() && fraction.is_empty() {
        return None;
    }
    let mut digits: i128 = 0;
    let mut power = exponent;
    for (i, c) in whole.chars().chain(fraction.chars()).enumerate() {
        let d = i128::from(c.to_digit(10)?);
        // Digits past the 24th significant one cannot change a nanometre.
        if digits < 10_i128.pow(24) {
            digits = digits * 10 + d;
            if i >= whole.len() {
                power = power.checked_sub(1)?;
            }
        } else if i < whole.len() {
            power = power.checked_add(1)?;
        }
    }
    let scaled = digits.checked_mul(scale)?;
    let nm = if power >= 0 {
        scaled.checked_mul(10_i128.checked_pow(power.unsigned_abs())?)?
    } else {
        match 10_i128.checked_pow(power.unsigned_abs()) {
            Some(div) => scaled / div + i128::from(scaled % div >= div - scaled % div),
            None => 0,
        }
    };
    if nm > MAX_NM {
        return None;
    }
    Nm::try_from(if negative { -nm } else { nm }).ok()
}

#[derive(Default, PartialEq)]
struct Spec {
    material: String,
    epsilon_r: Option<f64>,
    loss_tangent: Option<f64>,
    weight_oz: Option<f64>,
}

/// Attributes of standard primitives that are lengths.
const PRIMITIVE_LENGTHS: [&str; 8] = ["diameter", "width", "height", "radius", "innerDiameter", "outerDiameter", "lineWidth", "length"];

#[derive(Default)]
struct Walker {
    doc: Ipc2581,
    report: ImportReport,
    specs: BTreeMap<String, Spec>,
    line_widths: BTreeMap<String, Nm>,
    /// Nanometres per unit of the `CadHeader`.
    unit: i128,
    /// (parent, element, known) to (count, first line).
    unknown: BTreeMap<(String, String, bool), (usize, usize)>,
    steps: usize,
}

impl Walker {
    fn note(&mut self, parent: &Node, child: &Node, known: bool) {
        let e = self.unknown.entry((parent.name.clone(), child.name.clone(), known)).or_insert((0, child.line));
        e.0 += 1;
    }

    fn len(&self, n: &Node, key: &str, scale: i128) -> Result<Nm, ImportError> {
        let v = n.attr(key);
        exact_nm(v, scale).ok_or_else(|| err(n.line, format!("<{}> {key}='{v}' is not a length", n.name)))
    }

    fn opt_len(&self, n: &Node, key: &str) -> Result<Option<Nm>, ImportError> {
        if n.attr(key).is_empty() {
            Ok(None)
        } else {
            self.len(n, key, self.unit).map(Some)
        }
    }

    fn point(&self, n: &Node, x: &str, y: &str) -> Result<(Nm, Nm), ImportError> {
        Ok((self.len(n, x, self.unit)?, self.len(n, y, self.unit)?))
    }

    fn number(n: &Node, key: &str) -> Result<Option<f64>, ImportError> {
        let v = n.attr(key).trim();
        if v.is_empty() {
            return Ok(None);
        }
        v.parse::<f64>()
            .ok()
            .filter(|f| f.is_finite())
            .map(Some)
            .ok_or_else(|| err(n.line, format!("<{}> {key}='{v}' is not a number", n.name)))
    }

    fn root(&mut self, root: &Node) -> Result<(), ImportError> {
        // The dictionaries in Content use the units of the CadHeader when they state none.
        let header = root.children.iter().filter(|c| c.name == "Ecad").flat_map(|e| &e.children).find(|c| c.name == "CadHeader");
        self.unit = match header {
            Some(h) => unit_nm(h.attr("units"), h.line)?,
            None => return Err(err(root.line, "no <CadHeader> with units")),
        };
        for c in &root.children {
            match c.name.as_str() {
                "Content" => self.content(c)?,
                "Ecad" => self.ecad(c)?,
                "LogisticHeader" | "HistoryRecord" => {}
                "Bom" | "Avl" => self.note(root, c, true),
                _ => self.note(root, c, false),
            }
        }
        Ok(())
    }

    fn content(&mut self, content: &Node) -> Result<(), ImportError> {
        for c in &content.children {
            let scale = match c.attr("units") {
                "" => self.unit,
                u => unit_nm(u, c.line)?,
            };
            match c.name.as_str() {
                "DictionaryLineDesc" => {
                    for e in &c.children {
                        if let Some(d) = e.children.iter().find(|d| d.name == "LineDesc") {
                            let w = self.len(d, "lineWidth", scale)?;
                            self.line_widths.insert(e.attr("id").to_owned(), w);
                        }
                    }
                }
                "DictionaryStandard" => {
                    for e in &c.children {
                        let Some(p) = e.children.first() else { continue };
                        let mut lengths = BTreeMap::new();
                        for (k, _) in p.attrs.iter().filter(|(k, _)| PRIMITIVE_LENGTHS.contains(&k.as_str())) {
                            lengths.insert(k.clone(), self.len(p, k, scale)?);
                        }
                        self.doc.primitives.insert(e.attr("id").to_owned(), Primitive { kind: p.name.clone(), lengths });
                    }
                }
                "DictionaryUser" => {
                    let unit = std::mem::replace(&mut self.unit, scale);
                    for e in &c.children {
                        let mut shapes = Vec::new();
                        self.shapes(e, &mut shapes)?;
                        self.doc.user_primitives.insert(e.attr("id").to_owned(), shapes);
                    }
                    self.unit = unit;
                }
                "FunctionMode" | "StepRef" | "LayerRef" | "BomRef" | "AvlRef" | "DictionaryColor" | "DictionaryFillDesc" | "DictionaryFont" => {}
                _ => self.note(content, c, false),
            }
        }
        Ok(())
    }

    fn ecad(&mut self, ecad: &Node) -> Result<(), ImportError> {
        for c in &ecad.children {
            match c.name.as_str() {
                "CadHeader" => {
                    for s in &c.children {
                        match s.name.as_str() {
                            "Spec" => self.spec(s)?,
                            _ => self.note(c, s, false),
                        }
                    }
                }
                "CadData" => {
                    for d in &c.children {
                        match d.name.as_str() {
                            "Layer" => self.layer(d),
                            "Stackup" if self.doc.stack.is_none() => self.stackup(d)?,
                            "Stackup" => self.note(c, d, true),
                            "Step" if self.steps == 0 => self.step(d)?,
                            "Step" => self.note(c, d, true),
                            _ => self.note(c, d, false),
                        }
                    }
                }
                _ => self.note(ecad, c, false),
            }
        }
        Ok(())
    }

    fn spec(&mut self, spec: &Node) -> Result<(), ImportError> {
        let mut out = Spec::default();
        for c in &spec.children {
            let kind = c.attr("type");
            for p in c.children.iter().filter(|p| p.name == "Property") {
                if p.attr("unit").to_ascii_uppercase().starts_with("OZ") {
                    out.weight_oz = out.weight_oz.or(Self::number(p, "value")?.filter(|w| *w > 0.0));
                    continue;
                }
                match (c.name.as_str(), kind) {
                    ("General", "MATERIAL") if out.material.is_empty() => p.attr("text").clone_into(&mut out.material),
                    ("Dielectric", "DIELECTRIC_CONSTANT") => out.epsilon_r = Self::number(p, "value")?.filter(|v| *v > 0.0),
                    ("Dielectric", "LOSS_TANGENT") => out.loss_tangent = Self::number(p, "value")?.filter(|v| *v >= 0.0),
                    _ => {}
                }
            }
            if !matches!(
                c.name.as_str(),
                "General" | "Dielectric" | "Conductor" | "Thermal" | "Temperature" | "Tool" | "V_Cut" | "Impedance" | "Backdrill" | "Compliance" | "Technology" | "SurfaceFinish" | "Color" | "ColorTerm"
            ) {
                self.note(spec, c, false);
            }
        }
        let name = spec.attr("name");
        if self.specs.get(name).is_some_and(|old| *old != out) {
            self.report.approx_object(format!("specification {name}"), SourceLocation::line(spec.line), "defined twice with different values; the last is used");
        }
        self.specs.insert(name.to_owned(), out);
        Ok(())
    }

    fn layer(&mut self, n: &Node) {
        let mut l = Layer {
            name: n.attr("name").to_owned(),
            function: n.attr("layerFunction").to_owned(),
            side: n.attr("side").to_owned(),
            polarity: n.attr("polarity").to_owned(),
            ..Layer::default()
        };
        for c in &n.children {
            match c.name.as_str() {
                "Span" => l.span = Some((c.attr("fromLayer").to_owned(), c.attr("toLayer").to_owned())),
                "SpecRef" => l.spec_refs.push(c.attr("id").to_owned()),
                _ => self.note(n, c, false),
            }
        }
        self.doc.layers.push(l);
    }

    fn stackup(&mut self, n: &Node) -> Result<(), ImportError> {
        let mut stack = Stack {
            name: n.attr("name").to_owned(),
            overall_thickness: self.opt_len(n, "overallThickness")?,
            layers: Vec::new(),
        };
        self.stack_group(n, &mut stack.layers)?;
        // `sequence` gives the order top to bottom; without it the document order does.
        if stack.layers.iter().all(|l| l.sequence.is_some()) {
            stack.layers.sort_by(|a, b| a.sequence.unwrap_or(0.0).total_cmp(&b.sequence.unwrap_or(0.0)));
        }
        self.doc.stack = Some(stack);
        Ok(())
    }

    fn stack_group(&mut self, n: &Node, out: &mut Vec<StackEntry>) -> Result<(), ImportError> {
        for c in &n.children {
            match c.name.as_str() {
                "StackupGroup" => self.stack_group(c, out)?,
                "StackupLayer" => {
                    if out.len() >= MAX_STACK_LAYERS {
                        return Err(err(c.line, format!("more than {MAX_STACK_LAYERS} stack layers")));
                    }
                    let thickness = self.opt_len(c, "thickness")?.unwrap_or(0);
                    if thickness < 0 {
                        return Err(err(c.line, "a stack layer has a negative thickness"));
                    }
                    let mut e = StackEntry {
                        layer: c.attr("layerOrGroupRef").to_owned(),
                        thickness,
                        sequence: Self::number(c, "sequence")?,
                        line: c.line,
                        ..StackEntry::default()
                    };
                    for s in &c.children {
                        match s.name.as_str() {
                            "SpecRef" => e.spec_refs.push(s.attr("id").to_owned()),
                            _ => self.note(c, s, false),
                        }
                    }
                    out.push(e);
                }
                "SpecRef" | "MatDes" => self.note(n, c, true),
                _ => self.note(n, c, false),
            }
        }
        Ok(())
    }

    fn step(&mut self, step: &Node) -> Result<(), ImportError> {
        self.steps += 1;
        step.attr("name").clone_into(&mut self.doc.step);
        for c in &step.children {
            match c.name.as_str() {
                "Profile" => {
                    let mut shapes = Vec::new();
                    self.shapes(c, &mut shapes)?;
                    self.doc.profile.extend(shapes);
                }
                "LayerFeature" => {
                    for s in &c.children {
                        match s.name.as_str() {
                            "Set" => self.set(s, c.attr("layerRef"))?,
                            _ => self.note(c, s, false),
                        }
                    }
                }
                "Component" => self.component(c)?,
                "LogicalNet" => {
                    for other in c.children.iter().filter(|p| !matches!(p.name.as_str(), "PinRef" | "NonstandardAttribute")) {
                        self.note(c, other, false);
                    }
                    let pins = c.children.iter().filter(|p| p.name == "PinRef").map(|p| (p.attr("componentRef").to_owned(), p.attr("pin").to_owned())).collect();
                    self.doc.nets.push(Net { name: c.attr("name").to_owned(), pins });
                }
                "Datum" | "NonstandardAttribute" => {}
                "PadStackDef" | "Padstack" | "Package" | "PhyNetGroup" | "PhyNet" | "Route" | "DfxMeasurement" => self.note(step, c, true),
                _ => self.note(step, c, false),
            }
        }
        Ok(())
    }

    fn component(&mut self, n: &Node) -> Result<(), ImportError> {
        let mut out = Component {
            refdes: n.attr("refDes").to_owned(),
            package: n.attr("packageRef").to_owned(),
            part: n.attr("part").to_owned(),
            layer: n.attr("layerRef").to_owned(),
            mount: n.attr("mountType").to_owned(),
            ..Component::default()
        };
        for c in &n.children {
            match c.name.as_str() {
                "Location" => out.at = self.point(c, "x", "y")?,
                "Xform" => {
                    out.rotation = Self::number(c, "rotation")?.unwrap_or(0.0);
                    out.mirror = c.attr("mirror") == "true";
                }
                "NonstandardAttribute" => {}
                _ => self.note(n, c, false),
            }
        }
        self.doc.components.push(out);
        Ok(())
    }

    fn set(&mut self, set: &Node, layer: &str) -> Result<(), ImportError> {
        let net = set.attr("net");
        let blank = Feature {
            layer: layer.to_owned(),
            net: net.to_owned(),
            component: set.attr("componentRef").to_owned(),
            pin: String::new(),
            pad: false,
            padstack: String::new(),
            at: (0, 0),
            rotation: 0.0,
            mirror: false,
            shape: None,
        };
        for c in &set.children {
            match c.name.as_str() {
                "Pad" | "Features" => {
                    let mut f = blank.clone();
                    f.pad = c.name == "Pad";
                    c.attr("padstackDefRef").clone_into(&mut f.padstack);
                    let mut shapes = Vec::new();
                    for d in &c.children {
                        match d.name.as_str() {
                            "Location" => f.at = self.point(d, "x", "y")?,
                            "Xform" => {
                                f.rotation = Self::number(d, "rotation")?.unwrap_or(0.0);
                                f.mirror = d.attr("mirror") == "true";
                            }
                            "PinRef" => {
                                d.attr("pin").clone_into(&mut f.pin);
                                d.attr("componentRef").clone_into(&mut f.component);
                            }
                            _ => self.shape(c, d, &mut shapes)?,
                        }
                    }
                    if shapes.is_empty() {
                        self.doc.features.push(f);
                    } else {
                        for s in shapes {
                            self.doc.features.push(Feature { shape: Some(s), ..f.clone() });
                        }
                    }
                }
                "Hole" => {
                    let drill = Drill {
                        name: c.attr("name").to_owned(),
                        layer: layer.to_owned(),
                        net: net.to_owned(),
                        diameter: self.len(c, "diameter", self.unit)?,
                        plating: c.attr("platingStatus").to_owned(),
                        at: self.point(c, "x", "y")?,
                        outline: Vec::new(),
                    };
                    self.doc.drills.push(drill);
                }
                "SlotCavity" => {
                    let mut at = (0, 0);
                    let mut outline = Vec::new();
                    for d in &c.children {
                        match d.name.as_str() {
                            "Location" => at = self.point(d, "x", "y")?,
                            "Outline" => self.shapes(d, &mut outline)?,
                            "Xform" => {}
                            _ => self.shape(c, d, &mut outline)?,
                        }
                    }
                    self.doc.drills.push(Drill {
                        name: c.attr("name").to_owned(),
                        layer: layer.to_owned(),
                        net: net.to_owned(),
                        diameter: 0,
                        plating: c.attr("platingStatus").to_owned(),
                        at,
                        outline,
                    });
                }
                "NonstandardAttribute" | "ColorRef" | "SpecRef" => {}
                _ => {
                    let mut shapes = Vec::new();
                    self.shape(set, c, &mut shapes)?;
                    for s in shapes {
                        self.doc.features.push(Feature { shape: Some(s), ..blank.clone() });
                    }
                }
            }
        }
        Ok(())
    }

    /// Every child of `n` as geometry.
    fn shapes(&mut self, n: &Node, out: &mut Vec<Shape>) -> Result<(), ImportError> {
        for c in &n.children {
            self.shape(n, c, out)?;
        }
        Ok(())
    }

    fn path(&mut self, n: &Node) -> Result<Vec<PathStep>, ImportError> {
        let mut path = Vec::new();
        for c in &n.children {
            match c.name.as_str() {
                "PolyBegin" | "PolyStepSegment" => path.push(PathStep { to: self.point(c, "x", "y")?, arc: None }),
                "PolyStepCurve" => path.push(PathStep {
                    to: self.point(c, "x", "y")?,
                    arc: Some((self.point(c, "centerX", "centerY")?, c.attr("clockwise") == "true")),
                }),
                "Xform" | "LineDesc" | "LineDescRef" | "FillDesc" | "FillDescRef" => {}
                _ => self.note(n, c, false),
            }
        }
        Ok(path)
    }

    fn width(&self, n: &Node) -> Result<Option<Nm>, ImportError> {
        for c in &n.children {
            match c.name.as_str() {
                "LineDesc" => return self.len(c, "lineWidth", self.unit).map(Some),
                "LineDescRef" => return Ok(self.line_widths.get(c.attr("id")).copied()),
                _ => {}
            }
        }
        Ok(None)
    }

    /// One geometry element `c` of `parent`; one that is not geometry is reported.
    fn shape(&mut self, parent: &Node, c: &Node, out: &mut Vec<Shape>) -> Result<(), ImportError> {
        match c.name.as_str() {
            "Polyline" => {
                let width = self.width(c)?;
                out.push(Shape::Polyline { path: self.path(c)?, width });
            }
            "Polygon" => out.push(Shape::Contour { outline: self.path(c)?, cutouts: Vec::new() }),
            "Cutout" => {
                let hole = self.path(c)?;
                match out.last_mut() {
                    Some(Shape::Contour { cutouts, .. }) => cutouts.push(hole),
                    _ => self.note(parent, c, false),
                }
            }
            "Contour" | "UserSpecial" => self.shapes(c, out)?,
            "Line" => out.push(Shape::Line {
                start: self.point(c, "startX", "startY")?,
                end: self.point(c, "endX", "endY")?,
                width: self.width(c)?,
            }),
            "Arc" => out.push(Shape::Arc {
                start: self.point(c, "startX", "startY")?,
                end: self.point(c, "endX", "endY")?,
                center: self.point(c, "centerX", "centerY")?,
                clockwise: c.attr("clockwise") == "true",
                width: self.width(c)?,
            }),
            "StandardPrimitiveRef" => out.push(Shape::Standard(c.attr("id").to_owned())),
            "UserPrimitiveRef" => out.push(Shape::User(c.attr("id").to_owned())),
            "LineDesc" | "LineDescRef" | "FillDesc" | "FillDescRef" | "Xform" | "Location" => {}
            _ => self.note(parent, c, false),
        }
        Ok(())
    }
}

/// What a stack entry is, from its layer's function (or its name when the file declares no
/// such layer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Copper,
    Core,
    Prepreg,
    Mask,
    Silk,
    Paste,
    Finish,
    Other,
}

fn role(doc: &Ipc2581, e: &StackEntry) -> Role {
    let function = doc.layers.iter().find(|l| l.name == e.layer).map(|l| l.function.to_ascii_uppercase());
    match function.as_deref() {
        Some("CONDUCTOR" | "SIGNAL" | "PLANE" | "MIXED" | "CONDFOIL" | "CONDFILM" | "POWER_GROUND") => Role::Copper,
        Some("DIELCORE" | "DIELBASE" | "DIELECTRIC") => Role::Core,
        Some("DIELPREG" | "DIELADHV" | "DIELBONDPLY") => Role::Prepreg,
        Some("SOLDERMASK") => Role::Mask,
        Some("SILKSCREEN" | "LEGEND") => Role::Silk,
        Some("SOLDERPASTE" | "PASTEMASK") => Role::Paste,
        Some("COATINGCOND") => Role::Finish,
        Some(_) => Role::Other,
        None => {
            let name = e.layer.to_ascii_lowercase();
            if name.ends_with(".cu") {
                Role::Copper
            } else if name.starts_with("dielectric") {
                Role::Core
            } else if name.contains("mask") {
                Role::Mask
            } else if name.contains("silk") {
                Role::Silk
            } else if name.contains("paste") {
                Role::Paste
            } else {
                Role::Other
            }
        }
    }
}

fn stack_of(doc: &Ipc2581) -> Result<&Stack, ImportError> {
    doc.stack.as_ref().filter(|s| !s.layers.is_empty()).ok_or_else(|| ImportError("the IPC-2581 file has no layer stack-up".into()))
}

/// Number of copper layers in the file's stack-up.
pub fn copper_count(doc: &Ipc2581) -> Result<usize, ImportError> {
    let n = stack_of(doc)?.layers.iter().filter(|e| role(doc, e) == Role::Copper).count();
    if !(1..=32).contains(&n) {
        return Err(ImportError(format!("the IPC-2581 stack-up has {n} copper layers; 1 to 32 are supported")));
    }
    Ok(n)
}

/// The stack-up from the top of the board down. The file gives that order, except when the
/// declared sides of its outer copper layers say it lists the bottom first.
fn top_down<'a>(doc: &Ipc2581, entries: &'a [StackEntry], report: &mut ImportReport) -> Vec<&'a StackEntry> {
    let side = |e: &StackEntry| doc.layers.iter().find(|l| l.name == e.layer).map(|l| l.side.to_ascii_uppercase());
    let mut out: Vec<&StackEntry> = entries.iter().collect();
    let first = out.iter().find(|e| role(doc, e) == Role::Copper).and_then(|e| side(e));
    let last = out.iter().rfind(|e| role(doc, e) == Role::Copper).and_then(|e| side(e));
    if first.as_deref() == Some("BOTTOM") && last.as_deref() == Some("TOP") {
        report.approx_object("layer stack-up", SourceLocation::new(), "listed from the bottom up; reversed to match the layer sides");
        out.reverse();
    }
    out
}

/// The native stack for the file's stack-up, to replace `current`.
///
/// Copper layers take the names in `copper` (the board's, top to bottom, one per file copper
/// layer): their order from the top, checked against their sides, is what maps them. Mask, silkscreen and paste map by function and by the
/// side of the copper they lie on. Dielectrics between the same two coppers become one layer
/// with sublayers, as KiCad stores them. A layer keeps the identity, colour, roughness, cavity
/// height and, if the thickness is unchanged, thickness lock of the current layer of the same name; the board settings that the
/// stack-up does not carry (finish name, via plating, spans) are kept.
pub fn layer_stack(doc: &Ipc2581, current: &LayerStack, copper: &[String], report: &mut ImportReport) -> Result<LayerStack, ImportError> {
    let entries = &stack_of(doc)?.layers;
    let count = copper_count(doc)?;
    if copper.len() != count {
        return Err(ImportError(format!("{} board copper names for {count} copper layers", copper.len())));
    }
    let mut layers: Vec<StackLayer> = Vec::new();
    let mut names = BTreeSet::new();
    let (mut coppers, mut dielectrics) = (0, 0);
    for e in top_down(doc, entries, report) {
        let role = role(doc, e);
        let at = SourceLocation::line(e.line).with_item_path(format!("stack layer {}", e.layer));
        let side = if coppers == 0 {
            Some("F")
        } else if coppers == count {
            Some("B")
        } else {
            None
        };
        if e.thickness == 0 && matches!(role, Role::Copper | Role::Core | Role::Prepreg) {
            report.approx_object(format!("layer {}", e.layer), at.clone(), "its thickness is zero or not given");
        }
        let slab = Slab {
            thickness: e.thickness,
            material: e.material.clone(),
            epsilon_r: e.epsilon_r,
            loss_tangent: e.loss_tangent,
            ..Slab::default()
        };
        let (name, kind) = match role {
            Role::Copper => {
                let name = copper[coppers].clone();
                coppers += 1;
                if name != e.layer {
                    report.approx_object(format!("copper layer {}", e.layer), at.clone(), format!("mapped by position to {name}"));
                }
                (name, StackKind::Copper)
            }
            Role::Core | Role::Prepreg => {
                if let Some(last) = layers.last_mut().filter(|l| l.kind == StackKind::Dielectric) {
                    if (role == Role::Prepreg) != (last.sub_type == "prepreg") {
                        report.approx_object(format!("layer {}", e.layer), at, format!("a sublayer of {}, which is {}", last.name, last.sub_type));
                    }
                    last.sublayers.push(slab);
                    continue;
                }
                dielectrics += 1;
                (format!("dielectric {dielectrics}"), StackKind::Dielectric)
            }
            Role::Mask | Role::Silk | Role::Paste => {
                let (suffix, kind) = match role {
                    Role::Mask => ("Mask", StackKind::SolderMask),
                    Role::Silk => ("SilkS", StackKind::Silkscreen),
                    _ => ("Paste", StackKind::Paste),
                };
                let Some(side) = side else {
                    report.drop_object(format!("layer {}", e.layer), at, "an outer layer type between two copper layers");
                    continue;
                };
                (format!("{side}.{suffix}"), kind)
            }
            Role::Finish => (e.layer.clone(), StackKind::SurfaceFinish),
            Role::Other => {
                report.drop_object(format!("layer {}", e.layer), at, "not a layer type of the board stack");
                continue;
            }
        };
        if name.is_empty() || !names.insert(name.clone()) {
            report.drop_object(format!("layer {}", e.layer), at, format!("the stack already has a layer named '{name}'"));
            continue;
        }
        let mut layer = StackLayer::new(&name, kind, 0);
        layer.slab = slab;
        match kind {
            StackKind::Dielectric => layer.sub_type = if role == Role::Prepreg { "prepreg" } else { "core" }.to_owned(),
            StackKind::Copper => {
                // KiCad names every copper layer's material "COPPER"; that is the layer type.
                if layer.slab.material.eq_ignore_ascii_case("copper") {
                    layer.slab.material.clear();
                }
                layer.weight = e.weight_oz;
            }
            _ => {}
        }
        layers.push(layer);
    }

    for l in &mut layers {
        l.uid = LayerUid(0);
        let Some(old) = current.layer(&l.name).filter(|o| o.kind == l.kind) else { continue };
        l.uid = old.uid;
        l.roughness = old.roughness;
        l.cavity_height = old.cavity_height;
        l.slab.color.clone_from(&old.slab.color);
        // A lock holds the thickness it was set on, not one the file has replaced.
        if l.slab.thickness == old.slab.thickness {
            l.slab.thickness_locked = old.slab.thickness_locked;
        } else if old.slab.thickness_locked {
            report.approx_object(format!("board stack layer {}", old.name), SourceLocation::new(), "its thickness changed, so its thickness lock is cleared");
        }
    }
    for old in &current.layers {
        if !layers.iter().any(|l| l.name == old.name && l.kind == old.kind) {
            report.approx_object(format!("board stack layer {}", old.name), SourceLocation::new(), "not in the file's stack-up; removed");
        }
    }
    let mut next = current.clone();
    next.layers = layers;
    next.assign_uids();
    let was: Vec<&str> = current.invalid_spans().iter().map(|(s, _)| s.name.as_str()).collect();
    let broken: Vec<String> = next.invalid_spans().iter().map(|(s, _)| s.name.clone()).filter(|n| !was.contains(&n.as_str())).collect();
    for name in &broken {
        report.drop_rule(format!("via span {name}"), SourceLocation::new(), "its layers do not fit the imported stack");
    }
    next.spans.retain(|s| !broken.contains(&s.name));
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::exact_nm;

    #[test]
    fn lengths_convert_exactly() {
        assert_eq!(exact_nm("0.035", 1_000_000), Some(35_000));
        assert_eq!(exact_nm("1.6", 1_000_000), Some(1_600_000));
        assert_eq!(exact_nm("0.0014", 25_400_000), Some(35_560));
        assert_eq!(exact_nm("17.5", 1_000), Some(17_500));
        assert_eq!(exact_nm("-2.5E-2", 1_000_000), Some(-25_000));
        assert_eq!(exact_nm("0.0000005", 1_000_000), Some(1));
        assert_eq!(exact_nm("0.00000049999999999999999999999999999", 1_000_000), Some(0));
        assert_eq!(exact_nm("1e-99999", 1_000_000), Some(0));
        for bad in ["", ".", "1.2.3", "nan", "inf", "1e99999", "99999999999999999999999999999999"] {
            assert_eq!(exact_nm(bad, 1_000_000), None, "{bad}");
        }
    }
}
