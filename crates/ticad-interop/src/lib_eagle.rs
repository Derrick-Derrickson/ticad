//! Read-only footprint library over an Eagle `.lbr` XML file (REQ_LIB_082, ARCH_LIB_007).
//!
//! The file is read in place, with no conversion step: [`EagleLibrary`] lists the packages of the
//! file and builds a [`Footprint`] from one on `load`. What the footprint model cannot hold is
//! recorded per footprint in a [`LossLog`] (see [`EagleLibrary::load_with_loss`]).
//!
//! The parser half ([`parse_lbr`], [`EaglePackage`], [`EagleItem`]) holds the geometry of a package
//! in Eagle's own terms (millimetres, Y up, layer numbers) and has no footprint knowledge, so the
//! stage 4 board importer can read the `<elements>` and `<signals>` of a `.brd` through the same
//! XML reader ([`parse_xml`]) and item decoding ([`decode_package_items`]).

use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use ticad_lib::{LibError, Library};
use ticad_model::Footprint;

use crate::loss::{LossLog, SourceLocation};

/// Elements of an Eagle library the footprint reader never needs. Their subtrees are skipped while
/// parsing so that a large library of symbols and device sets costs no memory. One that has child
/// elements stays in the tree, empty, so that a caller can tell that something was there.
pub(crate) const SKIPPED_ELEMENTS: [&str; 4] = ["symbols", "devicesets", "packages3d", "compatibility"];

/// Nesting limit of the XML reader; deeper input is an error, not a stack of unbounded size.
const MAX_DEPTH: usize = 64;

/// Segments per quarter turn when a curved polygon edge is flattened.
const ARC_SEGMENTS_PER_QUARTER: f64 = 18.0;

// ---------------------------------------------------------------------------------------------
// XML tree
// ---------------------------------------------------------------------------------------------

/// One element of an Eagle XML file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct XmlNode {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<XmlNode>,
    /// Text content directly inside the element (entities resolved, CDATA included).
    pub text: String,
    /// 1-based line of the start tag.
    pub line: usize,
}

impl XmlNode {
    /// Value of the attribute `key`.
    pub fn attr(&self, key: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    /// Children named `name`.
    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a XmlNode> {
        self.children.iter().filter(move |c| c.name == name)
    }

    /// First child named `name`.
    pub fn child(&self, name: &str) -> Option<&XmlNode> {
        self.children.iter().find(|c| c.name == name)
    }

    /// Descend through `names`, taking the first child of each name.
    pub fn path(&self, names: &[&str]) -> Option<&XmlNode> {
        names.iter().try_fold(self, |n, name| n.child(name))
    }
}

fn parse_err(msg: impl std::fmt::Display) -> LibError {
    LibError::Parse(msg.to_string())
}

fn line_at(src: &str, offset: usize) -> usize {
    let end = offset.min(src.len());
    src.as_bytes()[..end].iter().filter(|&&b| b == b'\n').count() + 1
}

fn resolve_entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        _ => {
            let num = name.strip_prefix('#')?;
            let code = match num.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => num.parse().ok()?,
            };
            char::from_u32(code)
        }
    }
}

fn start_node(e: &BytesStart<'_>, line: usize) -> Result<XmlNode, LibError> {
    let name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
    let mut attrs = Vec::new();
    for a in e.attributes() {
        let a = a.map_err(|er| parse_err(format!("line {line}: bad attribute: {er}")))?;
        let key = String::from_utf8_lossy(a.key.local_name().as_ref()).into_owned();
        let value = a
            .normalized_value(quick_xml::XmlVersion::Implicit1_0)
            .map_err(|er| parse_err(format!("line {line}: bad attribute value: {er}")))?
            .into_owned();
        attrs.push((key, value));
    }
    Ok(XmlNode { name, attrs, line, ..XmlNode::default() })
}

/// Parse Eagle XML into a tree. Subtrees named in [`SKIPPED_ELEMENTS`] are left out, apart from
/// the element itself when it has child elements. Malformed
/// input is an error and never a panic.
pub fn parse_xml(src: &str) -> Result<XmlNode, LibError> {
    let mut reader = Reader::from_str(src);
    let mut stack: Vec<XmlNode> = Vec::new();
    let mut root: Option<XmlNode> = None;
    let mut skip_depth = 0usize;
    // The skipped element being read, until a child element shows that it is not empty.
    let mut skipped: Option<XmlNode> = None;
    loop {
        let offset = usize::try_from(reader.buffer_position()).unwrap_or(0);
        let event = reader.read_event().map_err(|e| parse_err(format!("line {}: {e}", line_at(src, offset))))?;
        match event {
            Event::Start(e) => {
                if skip_depth > 0 {
                    skip_depth += 1;
                    keep_skipped(&mut skipped, &mut stack);
                    continue;
                }
                let node = start_node(&e, line_at(src, offset))?;
                if SKIPPED_ELEMENTS.contains(&node.name.as_str()) {
                    skip_depth = 1;
                    skipped = Some(node);
                    continue;
                }
                if stack.len() >= MAX_DEPTH {
                    return Err(parse_err(format!("line {}: elements nested deeper than {MAX_DEPTH}", node.line)));
                }
                stack.push(node);
            }
            Event::Empty(e) => {
                if skip_depth > 0 {
                    keep_skipped(&mut skipped, &mut stack);
                    continue;
                }
                let node = start_node(&e, line_at(src, offset))?;
                if SKIPPED_ELEMENTS.contains(&node.name.as_str()) {
                    continue;
                }
                match stack.last_mut() {
                    Some(parent) => parent.children.push(node),
                    None if root.is_none() => root = Some(node),
                    None => return Err(parse_err("more than one root element")),
                }
            }
            Event::End(_) => {
                if skip_depth > 0 {
                    skip_depth -= 1;
                    continue;
                }
                let node = stack.pop().ok_or_else(|| parse_err("unbalanced end tag"))?;
                match stack.last_mut() {
                    Some(parent) => parent.children.push(node),
                    None if root.is_none() => root = Some(node),
                    None => return Err(parse_err("more than one root element")),
                }
            }
            Event::Text(t) if skip_depth == 0 => {
                if let Some(node) = stack.last_mut() {
                    let text = t.decode().map_err(|e| parse_err(format!("bad text: {e}")))?;
                    node.text.push_str(&text);
                }
            }
            Event::CData(t) if skip_depth == 0 => {
                if let Some(node) = stack.last_mut() {
                    let text = t.decode().map_err(|e| parse_err(format!("bad CDATA: {e}")))?;
                    node.text.push_str(&text);
                }
            }
            Event::GeneralRef(r) if skip_depth == 0 => {
                if let Some(node) = stack.last_mut() {
                    let name = r.decode().map_err(|e| parse_err(format!("bad entity: {e}")))?;
                    if let Some(c) = resolve_entity(&name) {
                        node.text.push(c);
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err(parse_err(format!("unexpected end of file inside <{}>", stack[stack.len() - 1].name)));
    }
    root.ok_or_else(|| parse_err("no XML root element"))
}

fn keep_skipped(skipped: &mut Option<XmlNode>, stack: &mut [XmlNode]) {
    if let (Some(node), Some(parent)) = (skipped.take(), stack.last_mut()) {
        parent.children.push(node);
    }
}

/// File bytes as text: UTF-8, else Latin-1 (older Eagle files).
pub(crate) fn decode_text(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.trim_start_matches('\u{feff}').to_owned(),
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    }
}

// ---------------------------------------------------------------------------------------------
// Typed package items
// ---------------------------------------------------------------------------------------------

/// Eagle `rot` attribute: `R90`, `MR180`, `SR45`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EagleRot {
    /// Counter-clockwise degrees.
    pub angle: f64,
    pub mirror: bool,
    pub spin: bool,
}

impl EagleRot {
    /// Parse a `rot` attribute; anything unreadable is no rotation.
    pub fn parse(s: &str) -> EagleRot {
        let mut rest = s.trim();
        let mut r = EagleRot::default();
        if let Some(x) = rest.strip_prefix('S') {
            r.spin = true;
            rest = x;
        }
        if let Some(x) = rest.strip_prefix('M') {
            r.mirror = true;
            rest = x;
        }
        if let Some(x) = rest.strip_prefix('R') {
            r.angle = x.parse().unwrap_or(0.0);
        }
        r
    }
}

/// One drawing or pad item of an Eagle package. Lengths are millimetres, +Y is up.
#[derive(Debug, Clone, PartialEq)]
pub enum EagleItem {
    Wire { x1: f64, y1: f64, x2: f64, y2: f64, width: f64, layer: u32, curve: f64, style: String },
    Rectangle { x1: f64, y1: f64, x2: f64, y2: f64, layer: u32, rot: EagleRot },
    Circle { x: f64, y: f64, radius: f64, width: f64, layer: u32 },
    /// Vertices carry the `curve` of the edge that leaves them.
    Polygon { width: f64, layer: u32, vertices: Vec<(f64, f64, f64)> },
    Text { x: f64, y: f64, size: f64, ratio: f64, layer: u32, rot: EagleRot, align: String, text: String },
    Smd {
        name: String,
        x: f64,
        y: f64,
        dx: f64,
        dy: f64,
        layer: u32,
        roundness: f64,
        rot: EagleRot,
        stop: bool,
        cream: bool,
    },
    Pad {
        name: String,
        x: f64,
        y: f64,
        drill: f64,
        diameter: Option<f64>,
        shape: String,
        rot: EagleRot,
        stop: bool,
    },
    Hole { x: f64, y: f64, drill: f64 },
    /// An element the footprint model has no counterpart for (`dimension`, `frame`, ...).
    Other { tag: String },
}

impl EagleItem {
    /// The element name this item was read from.
    pub fn tag(&self) -> &str {
        match self {
            EagleItem::Wire { .. } => "wire",
            EagleItem::Rectangle { .. } => "rectangle",
            EagleItem::Circle { .. } => "circle",
            EagleItem::Polygon { .. } => "polygon",
            EagleItem::Text { .. } => "text",
            EagleItem::Smd { .. } => "smd",
            EagleItem::Pad { .. } => "pad",
            EagleItem::Hole { .. } => "hole",
            EagleItem::Other { tag } => tag,
        }
    }
}

/// An item with the line it was read from.
#[derive(Debug, Clone, PartialEq)]
pub struct LocatedItem {
    pub line: usize,
    pub item: EagleItem,
}

/// One package of an Eagle library.
#[derive(Debug, Clone, PartialEq)]
pub struct EaglePackage {
    pub name: String,
    /// Description text with its HTML markup removed.
    pub description: String,
    pub items: Vec<LocatedItem>,
}

/// The packages and the layer table of a `.lbr` file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EagleLbr {
    /// Layer number to name, from `<layers>`.
    pub layers: BTreeMap<u32, String>,
    pub packages: Vec<EaglePackage>,
}

fn f64_attr(n: &XmlNode, key: &str) -> Result<f64, LibError> {
    match n.attr(key) {
        Some(v) => v
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|x| x.is_finite())
            .ok_or_else(|| parse_err(format!("line {}: <{}> {key}=\"{v}\" is not a number", n.line, n.name))),
        None => Err(parse_err(format!("line {}: <{}> has no {key}", n.line, n.name))),
    }
}

fn f64_or(n: &XmlNode, key: &str, default: f64) -> Result<f64, LibError> {
    if n.attr(key).is_some() { f64_attr(n, key) } else { Ok(default) }
}

/// The `curve` of a wire or vertex: a sweep in degrees, limited to one full turn either way so a
/// hostile value cannot ask for an unbounded number of flattened points.
fn curve_attr(n: &XmlNode) -> Result<f64, LibError> {
    let c = f64_or(n, "curve", 0.0)?;
    if c.abs() > 360.0 {
        return Err(parse_err(format!(
            "line {}: <{}> curve=\"{c}\" is outside the range of -360 to 360 degrees",
            n.line, n.name
        )));
    }
    Ok(c)
}

fn layer_attr(n: &XmlNode) -> Result<u32, LibError> {
    let v = n.attr("layer").ok_or_else(|| parse_err(format!("line {}: <{}> has no layer", n.line, n.name)))?;
    v.trim().parse().map_err(|_| parse_err(format!("line {}: <{}> layer=\"{v}\" is not a layer number", n.line, n.name)))
}

fn yes(n: &XmlNode, key: &str) -> bool {
    n.attr(key).is_none_or(|v| !v.eq_ignore_ascii_case("no"))
}

fn rot_attr(n: &XmlNode) -> EagleRot {
    n.attr("rot").map(EagleRot::parse).unwrap_or_default()
}

/// Decode the drawing and pad children of a `<package>` (or of a board `<element>` footprint).
pub fn decode_package_items(pkg: &XmlNode) -> Result<Vec<LocatedItem>, LibError> {
    let mut out = Vec::new();
    for n in &pkg.children {
        let item = match n.name.as_str() {
            "description" => continue,
            "wire" => EagleItem::Wire {
                x1: f64_attr(n, "x1")?,
                y1: f64_attr(n, "y1")?,
                x2: f64_attr(n, "x2")?,
                y2: f64_attr(n, "y2")?,
                width: f64_or(n, "width", 0.0)?,
                layer: layer_attr(n)?,
                curve: curve_attr(n)?,
                style: n.attr("style").unwrap_or("continuous").to_owned(),
            },
            "rectangle" => EagleItem::Rectangle {
                x1: f64_attr(n, "x1")?,
                y1: f64_attr(n, "y1")?,
                x2: f64_attr(n, "x2")?,
                y2: f64_attr(n, "y2")?,
                layer: layer_attr(n)?,
                rot: rot_attr(n),
            },
            "circle" => EagleItem::Circle {
                x: f64_attr(n, "x")?,
                y: f64_attr(n, "y")?,
                radius: f64_attr(n, "radius")?,
                width: f64_or(n, "width", 0.0)?,
                layer: layer_attr(n)?,
            },
            "polygon" => {
                let mut vertices = Vec::new();
                for v in n.children_named("vertex") {
                    vertices.push((f64_attr(v, "x")?, f64_attr(v, "y")?, curve_attr(v)?));
                }
                EagleItem::Polygon { width: f64_or(n, "width", 0.0)?, layer: layer_attr(n)?, vertices }
            }
            "text" => EagleItem::Text {
                x: f64_attr(n, "x")?,
                y: f64_attr(n, "y")?,
                size: f64_attr(n, "size")?,
                ratio: f64_or(n, "ratio", 8.0)?,
                layer: layer_attr(n)?,
                rot: rot_attr(n),
                align: n.attr("align").unwrap_or("bottom-left").to_owned(),
                text: n.text.trim().to_owned(),
            },
            "smd" => EagleItem::Smd {
                name: n.attr("name").unwrap_or("").to_owned(),
                x: f64_attr(n, "x")?,
                y: f64_attr(n, "y")?,
                dx: f64_attr(n, "dx")?,
                dy: f64_attr(n, "dy")?,
                layer: if n.attr("layer").is_some() { layer_attr(n)? } else { 1 },
                roundness: f64_or(n, "roundness", 0.0)?,
                rot: rot_attr(n),
                stop: yes(n, "stop"),
                cream: yes(n, "cream"),
            },
            "pad" => EagleItem::Pad {
                name: n.attr("name").unwrap_or("").to_owned(),
                x: f64_attr(n, "x")?,
                y: f64_attr(n, "y")?,
                drill: f64_attr(n, "drill")?,
                diameter: if n.attr("diameter").is_some() { Some(f64_attr(n, "diameter")?) } else { None },
                shape: n.attr("shape").unwrap_or("round").to_ascii_lowercase(),
                rot: rot_attr(n),
                stop: yes(n, "stop"),
            },
            "hole" => EagleItem::Hole { x: f64_attr(n, "x")?, y: f64_attr(n, "y")?, drill: f64_attr(n, "drill")? },
            other => EagleItem::Other { tag: other.to_owned() },
        };
        out.push(LocatedItem { line: n.line, item });
    }
    Ok(out)
}

/// Remove HTML tags and collapse white space (Eagle descriptions are HTML).
fn strip_markup(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' if in_tag => in_tag = false,
            _ if in_tag => {}
            _ => out.push(c),
        }
    }
    decode_html_entities(&out.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Decode the HTML character references left in a description once the XML layer has been
/// decoded (`&amp;amp;` in the file is `&amp;` in the HTML, which means `&`). Unknown references
/// are kept as written.
fn decode_html_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let decoded = rest[1..].find(';').filter(|&j| j <= 8).and_then(|j| {
            let name = &rest[1..1 + j];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ => name
                    .strip_prefix('#')
                    .and_then(|d| match d.strip_prefix(['x', 'X']) {
                        Some(h) => u32::from_str_radix(h, 16).ok(),
                        None => d.parse().ok(),
                    })
                    .and_then(char::from_u32),
            };
            c.map(|c| (c, j + 2))
        });
        match decoded {
            Some((c, len)) => {
                out.push(c);
                rest = &rest[len..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The packages of a `<library>` element, of a `.lbr` file or embedded in a `.brd`. Of two
/// packages with one name only the first is kept.
pub(crate) fn decode_packages(lib: &XmlNode) -> Result<Vec<EaglePackage>, LibError> {
    let mut packages = Vec::new();
    let mut seen = HashSet::new();
    if let Some(pk) = lib.child("packages") {
        for p in pk.children_named("package") {
            let name = p.attr("name").ok_or_else(|| parse_err(format!("line {}: <package> has no name", p.line)))?;
            if !seen.insert(name.to_owned()) {
                continue;
            }
            let description = p.child("description").map(|d| strip_markup(&d.text)).unwrap_or_default();
            packages.push(EaglePackage { name: name.to_owned(), description, items: decode_package_items(p)? });
        }
    }
    Ok(packages)
}

/// Parse the text of an Eagle `.lbr` file.
pub fn parse_lbr(src: &str) -> Result<EagleLbr, LibError> {
    let root = parse_xml(src)?;
    if root.name != "eagle" {
        return Err(parse_err(format!("not an Eagle file: root element is <{}>", root.name)));
    }
    let lib = root
        .path(&["drawing", "library"])
        .ok_or_else(|| parse_err("Eagle file has no <library>: a board or schematic file, not a .lbr"))?;
    let mut layers = BTreeMap::new();
    if let Some(l) = root.path(&["drawing", "layers"]) {
        for n in l.children_named("layer") {
            if let (Some(num), Some(name)) = (n.attr("number").and_then(|v| v.trim().parse::<u32>().ok()), n.attr("name")) {
                layers.insert(num, name.to_owned());
            }
        }
    }
    let packages = decode_packages(lib)?;
    Ok(EagleLbr { layers, packages })
}

// ---------------------------------------------------------------------------------------------
// Package to footprint
// ---------------------------------------------------------------------------------------------

/// KiCad layer name for an Eagle drawing layer number, or `None` when the footprint has no
/// counterpart.
fn kicad_layer(n: u32) -> Option<&'static str> {
    Some(match n {
        1 => "F.Cu",
        16 => "B.Cu",
        20 | 46 => "Edge.Cuts",
        21 | 25 => "F.SilkS",
        22 | 26 => "B.SilkS",
        27 | 51 | 49 => "F.Fab",
        28 | 52 => "B.Fab",
        29 => "F.Mask",
        30 => "B.Mask",
        31 => "F.Paste",
        32 => "B.Paste",
        35 => "F.Adhes",
        36 => "B.Adhes",
        39 => "F.CrtYd",
        40 => "B.CrtYd",
        48 => "Dwgs.User",
        _ => return None,
    })
}

pub(crate) fn is_bottom(layer: &str) -> bool {
    layer.starts_with("B.")
}

pub(crate) fn q(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            _ => o.push(c),
        }
    }
    o.push('"');
    o
}

/// The head of the node of a footprint text: the reference and the value are properties, which
/// the native writer keeps (it drops the legacy `fp_text reference` and `fp_text value` forms).
pub(crate) fn text_head(kind: &str, content: &str) -> String {
    match kind {
        "reference" => format!("(property \"Reference\" {}", q(content)),
        "value" => format!("(property \"Value\" {}", q(content)),
        _ => format!("(fp_text {kind} {}", q(content)),
    }
}

/// A number in millimetres with at most nanometre resolution and no trailing zeros.
pub(crate) fn n(v: f64) -> String {
    let s = format!("{v:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() || s == "-0" { "0".to_owned() } else { s.to_owned() }
}

/// A point in the footprint frame: Eagle is Y up, the model Y down.
pub(crate) fn xy(x: f64, y: f64) -> String {
    format!("(xy {} {})", n(x), n(-y))
}

pub(crate) fn at(x: f64, y: f64) -> String {
    format!("{} {}", n(x), n(-y))
}

/// The circle through the ends of a chord that sweeps `curve` degrees (CCW positive, Y up).
pub(crate) fn arc_centre(p1: (f64, f64), p2: (f64, f64), curve: f64) -> Option<(f64, f64)> {
    let (dx, dy) = (p2.0 - p1.0, p2.1 - p1.1);
    let l = dx.hypot(dy);
    let half = (curve / 2.0).to_radians();
    if l < 1e-9 || half.sin().abs() < 1e-9 {
        return None;
    }
    let off = (l / 2.0) / half.tan();
    Some(((p1.0 + p2.0) / 2.0 - dy / l * off, (p1.1 + p2.1) / 2.0 + dx / l * off))
}

pub(crate) fn rotate_about(p: (f64, f64), c: (f64, f64), deg: f64) -> (f64, f64) {
    let (s, co) = deg.to_radians().sin_cos();
    let (rx, ry) = (p.0 - c.0, p.1 - c.1);
    (c.0 + rx * co - ry * s, c.1 + rx * s + ry * co)
}

pub(crate) fn is_multiple_of_90(deg: f64) -> bool {
    let r = deg.rem_euclid(90.0);
    r < 1e-9 || 90.0 - r < 1e-9
}

/// Where a footprint comes from and where its losses are written.
struct Ctx<'a> {
    file: &'a str,
    package: &'a str,
    layers: &'a BTreeMap<u32, String>,
    log: LossLog,
}

impl Ctx<'_> {
    fn loc(&self, line: usize, tag: &str) -> SourceLocation {
        SourceLocation::at(self.file, line).with_item_path(format!("{}/{tag}", self.package))
    }

    fn layer_label(&self, layer: u32) -> String {
        match self.layers.get(&layer) {
            Some(name) => format!("layer {layer} ({name})"),
            None => format!("layer {layer}"),
        }
    }

    fn dropped_layer(&mut self, line: usize, tag: &str, layer: u32) {
        let reason = format!("{} has no footprint layer", self.layer_label(layer));
        let loc = self.loc(line, tag);
        self.log.drop_object(tag, loc, reason);
    }
}

/// Build the `.kicad_mod` text of one package, and the log of what it could not hold.
pub fn package_to_kicad_mod(pkg: &EaglePackage, layers: &BTreeMap<u32, String>, file: &str) -> (String, LossLog) {
    let mut c = Ctx { file, package: &pkg.name, layers, log: LossLog::new() };
    let (mut fields, mut body) = (String::new(), String::new());
    let mut has_smd = false;
    let mut has_thru = false;
    let mut reference_done = false;
    let mut value_done = false;
    for li in &pkg.items {
        let line = li.line;
        match &li.item {
            EagleItem::Wire { x1, y1, x2, y2, width, layer, curve, style } => {
                let Some(kl) = kicad_layer(*layer) else {
                    c.dropped_layer(line, "wire", *layer);
                    continue;
                };
                if !style.eq_ignore_ascii_case("continuous") {
                    let loc = c.loc(line, "wire");
                    c.log.approx_object("wire", loc, format!("line style \"{style}\" drawn as a continuous line"));
                }
                let stroke = format!("(stroke (width {}) (type solid))", n(*width));
                if curve.abs() < 1e-9 {
                    let _ = writeln!(body, "\t(fp_line (start {}) (end {}) {stroke} (layer {}))", at(*x1, *y1), at(*x2, *y2), q(kl));
                } else if let Some(ctr) = arc_centre((*x1, *y1), (*x2, *y2), *curve) {
                    let mid = rotate_about((*x1, *y1), ctr, curve / 2.0);
                    let _ = writeln!(
                        body,
                        "\t(fp_arc (start {}) (mid {}) (end {}) {stroke} (layer {}))",
                        at(*x1, *y1),
                        at(mid.0, mid.1),
                        at(*x2, *y2),
                        q(kl)
                    );
                } else {
                    let loc = c.loc(line, "wire");
                    c.log.drop_object("wire", loc, "curved wire with coincident end points");
                }
            }
            EagleItem::Rectangle { x1, y1, x2, y2, layer, rot } => {
                let Some(kl) = kicad_layer(*layer) else {
                    c.dropped_layer(line, "rectangle", *layer);
                    continue;
                };
                let centre = ((x1 + x2) / 2.0, (y1 + y2) / 2.0);
                let corners: Vec<(f64, f64)> = [(*x1, *y1), (*x2, *y1), (*x2, *y2), (*x1, *y2)]
                    .into_iter()
                    .map(|p| rotate_about(p, centre, rot.angle))
                    .collect();
                if is_multiple_of_90(rot.angle) {
                    let (minx, maxx) = corners.iter().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p.0), a.1.max(p.0)));
                    let (miny, maxy) = corners.iter().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p.1), a.1.max(p.1)));
                    let _ = writeln!(
                        body,
                        "\t(fp_rect (start {}) (end {}) (stroke (width 0) (type solid)) (fill solid) (layer {}))",
                        at(minx, miny),
                        at(maxx, maxy),
                        q(kl)
                    );
                } else {
                    let pts: Vec<String> = corners.iter().map(|p| xy(p.0, p.1)).collect();
                    let _ = writeln!(
                        body,
                        "\t(fp_poly (pts {}) (stroke (width 0) (type solid)) (fill solid) (layer {}))",
                        pts.join(" "),
                        q(kl)
                    );
                }
            }
            EagleItem::Circle { x, y, radius, width, layer } => {
                let Some(kl) = kicad_layer(*layer) else {
                    c.dropped_layer(line, "circle", *layer);
                    continue;
                };
                // A circle of width 0 is a disc in Eagle.
                let (w, fill) = if *width <= 0.0 { (0.0, "solid") } else { (*width, "none") };
                let _ = writeln!(
                    body,
                    "\t(fp_circle (center {}) (end {}) (stroke (width {}) (type solid)) (fill {fill}) (layer {}))",
                    at(*x, *y),
                    at(x + radius, *y),
                    n(w),
                    q(kl)
                );
            }
            EagleItem::Polygon { width, layer, vertices } => {
                let Some(kl) = kicad_layer(*layer) else {
                    c.dropped_layer(line, "polygon", *layer);
                    continue;
                };
                if vertices.len() < 3 {
                    let loc = c.loc(line, "polygon");
                    c.log.drop_object("polygon", loc, "fewer than three vertices");
                    continue;
                }
                let mut pts = Vec::new();
                let mut curved = false;
                for (i, v) in vertices.iter().enumerate() {
                    pts.push((v.0, v.1));
                    let next = vertices[(i + 1) % vertices.len()];
                    if v.2.abs() > 1e-9
                        && let Some(ctr) = arc_centre((v.0, v.1), (next.0, next.1), v.2)
                    {
                        curved = true;
                        let steps = (v.2.abs() / 90.0 * ARC_SEGMENTS_PER_QUARTER).ceil().max(2.0) as usize;
                        for k in 1..steps {
                            pts.push(rotate_about((v.0, v.1), ctr, v.2 * k as f64 / steps as f64));
                        }
                    }
                }
                if curved {
                    let loc = c.loc(line, "polygon");
                    c.log.approx_object("polygon", loc, "curved polygon edges flattened to line segments");
                }
                let list: Vec<String> = pts.iter().map(|p| xy(p.0, p.1)).collect();
                let _ = writeln!(
                    body,
                    "\t(fp_poly (pts {}) (stroke (width {})(type solid)) (fill solid) (layer {}))",
                    list.join(" "),
                    n(*width),
                    q(kl)
                );
            }
            EagleItem::Text { x, y, size, ratio, layer, rot, align, text } => {
                let Some(kl) = kicad_layer(*layer) else {
                    c.dropped_layer(line, "text", *layer);
                    continue;
                };
                let mut justify: Vec<&str> = match align.as_str() {
                    "bottom-left" => vec!["left", "bottom"],
                    "bottom-center" => vec!["bottom"],
                    "bottom-right" => vec!["right", "bottom"],
                    "center-left" => vec!["left"],
                    "center" => vec![],
                    "center-right" => vec!["right"],
                    "top-left" => vec!["left", "top"],
                    "top-center" => vec!["top"],
                    "top-right" => vec!["right", "top"],
                    _ => vec!["left", "bottom"],
                };
                if is_bottom(kl) {
                    justify.push("mirror");
                }
                let just = if justify.is_empty() { String::new() } else { format!(" (justify {})", justify.join(" ")) };
                let (kind, content) = match text.to_ascii_uppercase().as_str() {
                    ">NAME" if !reference_done => {
                        reference_done = true;
                        ("reference", "REF**".to_owned())
                    }
                    ">VALUE" if !value_done => {
                        value_done = true;
                        ("value", pkg.name.clone())
                    }
                    ">NAME" => ("user", "${REFERENCE}".to_owned()),
                    ">VALUE" => ("user", "${VALUE}".to_owned()),
                    _ => ("user", text.clone()),
                };
                if rot.mirror {
                    let loc = c.loc(line, "text");
                    c.log.approx_object("text", loc, "mirror flag of the text rotation not applied");
                }
                let angle = if rot.angle.rem_euclid(360.0) == 0.0 { String::new() } else { format!(" {}", n(rot.angle)) };
                // The fields go ahead of the drawing, where the native writer puts them.
                let sink = if kind == "user" { &mut body } else { &mut fields };
                let _ = writeln!(
                    sink,
                    "\t{} (at {}{angle}) (layer {}) (effects (font (size {} {}) (thickness {})){just}))",
                    text_head(kind, &content),
                    at(*x, *y),
                    q(kl),
                    n(*size),
                    n(*size),
                    n(size * ratio / 100.0)
                );
            }
            EagleItem::Smd { name, x, y, dx, dy, layer, roundness, rot, stop, cream } => {
                let side = match layer {
                    1 => "F",
                    16 => "B",
                    other => {
                        c.dropped_layer(line, "smd", *other);
                        continue;
                    }
                };
                has_smd = true;
                let (shape, extra) = if *roundness >= 99.999 {
                    if (dx - dy).abs() < 1e-9 { ("circle", String::new()) } else { ("oval", String::new()) }
                } else if *roundness > 0.0 {
                    ("roundrect", format!(" (roundrect_rratio {})", n(roundness / 200.0)))
                } else {
                    ("rect", String::new())
                };
                let mut lay = vec![format!("\"{side}.Cu\"")];
                if *stop {
                    lay.push(format!("\"{side}.Mask\""));
                }
                if *cream {
                    lay.push(format!("\"{side}.Paste\""));
                }
                let angle = if rot.angle.rem_euclid(360.0) == 0.0 { String::new() } else { format!(" {}", n(rot.angle)) };
                let _ = writeln!(
                    body,
                    "\t(pad {} smd {shape} (at {}{angle}) (size {} {}) (layers {}){extra})",
                    q(name),
                    at(*x, *y),
                    n(*dx),
                    n(*dy),
                    lay.join(" ")
                );
            }
            EagleItem::Pad { name, x, y, drill, diameter, shape, rot, stop } => {
                has_thru = true;
                let dia = match diameter {
                    Some(d) if *d > 0.0 => *d,
                    _ => {
                        let loc = c.loc(line, "pad");
                        c.log.approx_object(
                            "pad",
                            loc,
                            "no diameter in the file: the default restring (25% of the drill, 0.254 to 0.508 mm) is used",
                        );
                        drill + 2.0 * (drill * 0.25).clamp(0.254, 0.508)
                    }
                };
                let (kshape, size, offset, chamfer) = match shape.as_str() {
                    "square" => ("rect", (dia, dia), None, ""),
                    "octagon" => (
                        "chamfered_rect",
                        (dia, dia),
                        None,
                        " (chamfer_ratio 0.292893) (chamfer top_left top_right bottom_left bottom_right)",
                    ),
                    "long" => ("oval", (dia * 2.0, dia), None, ""),
                    "offset" => ("oval", (dia * 2.0, dia), Some(dia / 2.0), ""),
                    _ => ("circle", (dia, dia), None, ""),
                };
                let drill_node = match offset {
                    Some(o) => format!("(drill {} (offset {} 0))", n(*drill), n(o)),
                    None => format!("(drill {})", n(*drill)),
                };
                let lay = if *stop { "\"*.Cu\" \"*.Mask\"" } else { "\"*.Cu\"" };
                let angle = if rot.angle.rem_euclid(360.0) == 0.0 { String::new() } else { format!(" {}", n(rot.angle)) };
                let _ = writeln!(
                    body,
                    "\t(pad {} thru_hole {kshape} (at {}{angle}) (size {} {}) {drill_node} (layers {lay}){chamfer})",
                    q(name),
                    at(*x, *y),
                    n(size.0),
                    n(size.1)
                );
            }
            EagleItem::Hole { x, y, drill } => {
                let _ = writeln!(
                    body,
                    "\t(pad \"\" np_thru_hole circle (at {}) (size {} {}) (drill {}) (layers \"*.Cu\" \"*.Mask\"))",
                    at(*x, *y),
                    n(*drill),
                    n(*drill),
                    n(*drill)
                );
            }
            EagleItem::Other { tag } => {
                let loc = c.loc(line, tag);
                let reason = match tag.as_str() {
                    "dimension" => "dimension lines have no counterpart in a footprint".to_owned(),
                    "frame" => "drawing frames have no counterpart in a footprint".to_owned(),
                    other => format!("element <{other}> is not read"),
                };
                c.log.drop_object(tag.clone(), loc, reason);
            }
        }
    }
    let mut out = String::new();
    let _ = writeln!(out, "(footprint {}", q(&pkg.name));
    let _ = writeln!(out, "\t(version 20241229)");
    let _ = writeln!(out, "\t(generator \"ticad-eagle\")");
    let _ = writeln!(out, "\t(layer \"F.Cu\")");
    if !pkg.description.is_empty() {
        let _ = writeln!(out, "\t(descr {})", q(&pkg.description));
    }
    if has_thru {
        let _ = writeln!(out, "\t(attr through_hole)");
    } else if has_smd {
        let _ = writeln!(out, "\t(attr smd)");
    }
    if !reference_done {
        let _ = writeln!(out, "\t(property \"Reference\" \"REF**\" (at 0 0) (layer \"F.SilkS\") (hide yes) (effects (font (size 1 1) (thickness 0.15))))");
    }
    out.push_str(&fields);
    out.push_str(&body);
    out.push_str(")\n");
    (out, c.log)
}

// ---------------------------------------------------------------------------------------------
// The library
// ---------------------------------------------------------------------------------------------

struct Cached {
    modified: Option<SystemTime>,
    len: u64,
    lbr: Arc<EagleLbr>,
}

/// A read-only footprint library over an Eagle `.lbr` file, read in place.
///
/// The file is parsed on first use and again when its modification time or size changes, so the
/// library always reflects the file on disk. `save` and `delete` refuse.
pub struct EagleLibrary {
    path: PathBuf,
    cache: Mutex<Option<Cached>>,
}

impl EagleLibrary {
    /// Library over the `.lbr` file at `path`. The file is not read until the first call.
    pub fn open(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), cache: Mutex::new(None) }
    }

    /// Library for a library table entry of type `eagle` (compared without regard to case) with
    /// the resolved file `uri`. Another type is an error: the caller picks the reader by type.
    pub fn from_table_entry(format: &str, uri: impl Into<PathBuf>) -> Result<Self, LibError> {
        if format.eq_ignore_ascii_case("eagle") {
            Ok(Self::open(uri))
        } else {
            Err(LibError::InvalidId(format!("library format \"{format}\" is not eagle")))
        }
    }

    /// Path of the `.lbr` file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn data(&self) -> Result<Arc<EagleLbr>, LibError> {
        let read = |e| LibError::Io(e).in_file(&self.path);
        let meta = std::fs::metadata(&self.path).map_err(read)?;
        let modified = meta.modified().ok();
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = cache.as_ref()
            && c.modified == modified
            && c.len == meta.len()
        {
            return Ok(c.lbr.clone());
        }
        let bytes = std::fs::read(&self.path).map_err(read)?;
        let lbr = Arc::new(parse_lbr(&decode_text(&bytes)).map_err(|e| e.in_file(&self.path))?);
        *cache = Some(Cached { modified, len: meta.len(), lbr: lbr.clone() });
        Ok(lbr)
    }

    /// The footprint of package `name` and the log of what it could not hold.
    pub fn load_with_loss(&self, name: &str) -> Result<(Footprint, LossLog), LibError> {
        let lbr = self.data()?;
        let pkg = lbr.packages.iter().find(|p| p.name == name).ok_or_else(|| LibError::NotFound(name.to_owned()))?;
        let file = self.path.file_name().and_then(|f| f.to_str()).unwrap_or("library.lbr");
        let (text, log) = package_to_kicad_mod(pkg, &lbr.layers, file);
        let (fp, _) = ticad_model::read::read_footprint_file(&text).map_err(|e| parse_err(format!("package {name}: {e}")))?;
        Ok((fp, log))
    }

    /// The loss log of package `name`.
    pub fn loss_log(&self, name: &str) -> Result<LossLog, LibError> {
        self.load_with_loss(name).map(|(_, log)| log)
    }
}

impl Library<Footprint> for EagleLibrary {
    fn list(&self) -> Result<Vec<String>, LibError> {
        let mut names: Vec<String> = self.data()?.packages.iter().map(|p| p.name.clone()).collect();
        names.sort();
        Ok(names)
    }

    fn load(&self, name: &str) -> Result<Footprint, LibError> {
        self.load_with_loss(name).map(|(fp, _)| fp)
    }

    fn save(&self, name: &str, _item: &Footprint) -> Result<(), LibError> {
        Err(LibError::ReadOnly(format!("Eagle library {} cannot be written (saving {name})", self.path.display())))
    }

    fn delete(&self, name: &str) -> Result<(), LibError> {
        Err(LibError::ReadOnly(format!("Eagle library {} cannot be written (deleting {name})", self.path.display())))
    }

    fn is_read_only(&self) -> bool {
        true
    }
}
