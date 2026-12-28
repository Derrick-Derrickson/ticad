//! Eagle XML board (`.brd`) importer (`ARCH_IO_003`, `REQ_LIB_169`, `REQ_LIB_172`).
//!
//! Packages of the embedded libraries are decoded and turned into footprints by the Eagle library
//! reader ([`crate::lib_eagle`]); this module reads the board-level elements, places the
//! footprints and translates the design rules and net classes. Eagle's Y axis points up, the
//! model's down. Every object or rule that is left out or changed is entered in the report.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use ticad_model::annot::{HAlign, TextItem, TextStyle, VAlign};
use ticad_model::defaults::ZoneDefaults;
use ticad_model::integrity::library_layers;
use ticad_model::stack::{LayerStack, StackKind};
use ticad_model::{
    Board, Field, Footprint, Graphic, GraphicGeom, Item, Keepout, LayerDef, LayerId, LayerSet, NetClass, NetId, Nm,
    PadKind, Point, Shape, Track, TrackGeom, Via, Zone, ZoneConnection,
};
use ticad_sexpr::Sexpr;

use super::layermap::LayerMap;
use super::report::ImportReport;
use super::{ImportError, ImportOptions, Importer};
use crate::lib_eagle::{
    arc_centre, decode_packages, decode_text, package_to_kicad_mod, parse_xml, rotate_about,
    EagleItem, EaglePackage, EagleRot, LocatedItem, XmlNode, SKIPPED_ELEMENTS,
};
use crate::loss::{LossKind, SourceLocation};

/// Largest board file read.
const MAX_FILE: u64 = 256 * 1024 * 1024;
/// Largest length accepted, in millimetres: far beyond any board, and small enough that no
/// coordinate arithmetic on it can overflow.
const MAX_MM: f64 = 10_000.0;
/// Largest number of package items placed on a board, so that a small hostile file cannot ask for
/// an unbounded number of copies of a large package.
const MAX_PLACED_ITEMS: usize = 5_000_000;
/// Attributes that hold a length in millimetres.
const LENGTHS: [&str; 13] =
    ["x", "y", "x1", "y1", "x2", "y2", "dx", "dy", "drill", "diameter", "radius", "width", "size"];
/// Segments per quarter turn when a curved polygon edge is flattened.
const ARC_SEGMENTS_PER_QUARTER: f64 = 18.0;

const NO_THERMALS: &str = "setting for no thermal relief not translated: the zone's connection applies";

/// Why a text with a font other than Eagle's vector font is changed, if it names one.
fn font_loss(n: &XmlNode) -> Option<String> {
    n.attr("font").filter(|f| *f != "vector").map(|f| format!("{f} font drawn in the stroke font"))
}

/// Importer for Eagle XML board files.
pub struct EagleImporter;

impl Importer for EagleImporter {
    fn id(&self) -> &'static str {
        "eagle"
    }

    fn name(&self) -> &'static str {
        "Eagle XML board"
    }

    fn probe(&self, head: &[u8]) -> bool {
        let s = String::from_utf8_lossy(head);
        s.contains("<!DOCTYPE eagle") || s.contains("<eagle ")
    }

    fn import(&self, path: &Path, options: &ImportOptions) -> Result<(Board, ImportReport), ImportError> {
        let fail = |e: &dyn std::fmt::Display| ImportError(format!("{}: {e}", path.display()));
        if std::fs::metadata(path).map_err(|e| fail(&e))?.len() > MAX_FILE {
            return Err(fail(&"file is too large for an Eagle board"));
        }
        let bytes = std::fs::read(path).map_err(|e| fail(&e))?;
        import_eagle_str(&decode_text(&bytes), Some(&path.display().to_string()), options).map_err(|e| fail(&e))
    }
}

/// Import the text of an Eagle `.brd` file.
pub fn import_eagle_str(
    text: &str,
    source_name: Option<&str>,
    options: &ImportOptions,
) -> Result<(Board, ImportReport), ImportError> {
    let root = parse_xml(text).map_err(|e| ImportError(e.to_string()))?;
    if root.name != "eagle" {
        return Err(ImportError(format!("not an Eagle file: root element is <{}>", root.name)));
    }
    let drawing = root.child("drawing").ok_or_else(|| ImportError("Eagle file has no <drawing>".into()))?;
    let brd = drawing
        .child("board")
        .ok_or_else(|| ImportError("Eagle file has no <board>: a library or schematic, not a .brd".into()))?;
    check_lengths(&root)?;

    let mut report = ImportReport::new("eagle");
    if let Some(s) = source_name {
        report = report.with_source(s);
    }
    let mut imp = Import {
        board: Board::new(),
        report,
        source: source_name,
        uuid: 0,
        layer_names: BTreeMap::new(),
        options,
        copper: BTreeMap::new(),
        rules: Params::default(),
        classes: HashMap::new(),
    };
    imp.layer_table(drawing);
    imp.design_rules(brd);
    imp.layers_and_stack(brd);
    imp.net_classes(brd)?;
    let parts = imp.elements(brd)?;
    imp.plain(brd)?;
    imp.signals(brd, parts)?;
    imp.other_sections(drawing, brd);
    Ok((imp.board, imp.report))
}

/// Refuse lengths no board can have, anywhere in the file.
fn check_lengths(node: &XmlNode) -> Result<(), ImportError> {
    for (k, v) in &node.attrs {
        if LENGTHS.contains(&k.as_str())
            && let Ok(x) = v.trim().parse::<f64>()
            && !(x.is_finite() && x.abs() <= MAX_MM)
        {
            return Err(ImportError(format!("line {}: <{}> {k}=\"{v}\" is out of range", node.line, node.name)));
        }
    }
    node.children.iter().try_for_each(check_lengths)
}

fn nm(mm: f64) -> Nm {
    (mm * 1e6).round() as Nm
}

/// A point of the file in board coordinates.
fn pt(x: f64, y: f64) -> Point {
    Point::new(nm(x), -nm(y))
}

fn num(n: &XmlNode, key: &str) -> Result<f64, ImportError> {
    let v = n.attr(key).ok_or_else(|| ImportError(format!("line {}: <{}> has no {key}", n.line, n.name)))?;
    v.trim()
        .parse::<f64>()
        .ok()
        .filter(|x| x.is_finite())
        .ok_or_else(|| ImportError(format!("line {}: <{}> {key}=\"{v}\" is not a number", n.line, n.name)))
}

fn num_or(n: &XmlNode, key: &str, default: f64) -> Result<f64, ImportError> {
    if n.attr(key).is_some() { num(n, key) } else { Ok(default) }
}

/// The `curve` of a wire or vertex, limited to one turn.
fn curve(n: &XmlNode) -> Result<f64, ImportError> {
    let c = num_or(n, "curve", 0.0)?;
    if c.abs() > 360.0 {
        return Err(ImportError(format!("line {}: <{}> curve=\"{c}\" is out of range", n.line, n.name)));
    }
    Ok(c)
}

fn layer_of(n: &XmlNode) -> Result<u32, ImportError> {
    let v = num(n, "layer")?;
    Ok(v.clamp(0.0, 65_535.0) as u32)
}

/// A rule value such as `6mil`, `0.2mm` or a bare number of millimetres.
fn length(s: &str) -> Option<Nm> {
    let s = s.trim();
    let (digits, scale) = [("mm", 1.0), ("mil", 0.0254), ("mic", 0.001), ("inch", 25.4)]
        .into_iter()
        .find_map(|(unit, k)| s.strip_suffix(unit).map(|d| (d, k)))
        .unwrap_or((s, 1.0));
    let v = digits.trim().parse::<f64>().ok()? * scale;
    (v.is_finite() && v.abs() <= MAX_MM).then(|| nm(v))
}

/// The centre of an edge that sweeps `curve` degrees, unless its radius is one no board can have
/// (a curve of nearly nothing or nearly a whole turn).
fn centre(a: (f64, f64), b: (f64, f64), curve: f64) -> Option<(f64, f64)> {
    arc_centre(a, b, curve).filter(|c| (c.0 - a.0).hypot(c.1 - a.1) <= MAX_MM)
}

/// The points after `a` up to and including `b` of an edge that sweeps `curve` degrees.
fn edge_points(a: (f64, f64), b: (f64, f64), curve: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    if curve.abs() > 1e-9
        && let Some(c) = centre(a, b, curve)
    {
        let steps = (curve.abs() / 90.0 * ARC_SEGMENTS_PER_QUARTER).ceil().max(2.0) as usize;
        out.extend((1..steps).map(|k| rotate_about(a, c, curve * k as f64 / steps as f64)));
    }
    out.push(b);
    out
}

/// The corners of a `<rectangle>`, turned about its centre.
fn rectangle(n: &XmlNode) -> Result<Vec<Point>, ImportError> {
    let (x1, y1, x2, y2) = (num(n, "x1")?, num(n, "y1")?, num(n, "x2")?, num(n, "y2")?);
    let angle = n.attr("rot").map(EagleRot::parse).unwrap_or_default().angle;
    let c = ((x1 + x2) / 2.0, (y1 + y2) / 2.0);
    Ok([(x1, y1), (x2, y1), (x2, y2), (x1, y2)]
        .into_iter()
        .map(|p| rotate_about(p, c, angle))
        .map(|p| pt(p.0, p.1))
        .collect())
}

fn circle_points(x: f64, y: f64, r: f64) -> Vec<Point> {
    let steps = (4.0 * ARC_SEGMENTS_PER_QUARTER) as usize;
    (0..steps)
        .map(|k| {
            let (s, c) = (k as f64 / steps as f64 * std::f64::consts::TAU).sin_cos();
            pt(x + r * c, y + r * s)
        })
        .collect()
}

/// The `<vertex>` ring of a `<polygon>`, curved edges flattened, and whether any was curved.
fn vertex_ring(n: &XmlNode) -> Result<(Vec<Point>, bool), ImportError> {
    let mut v = Vec::new();
    for x in n.children_named("vertex") {
        v.push(((num(x, "x")?, num(x, "y")?), curve(x)?));
    }
    let mut ring = Vec::new();
    let mut curved = false;
    for (i, &(a, c)) in v.iter().enumerate() {
        curved |= c.abs() > 1e-9;
        let b = v[(i + 1) % v.len()].0;
        ring.extend(edge_points(a, b, c).into_iter().map(|p| pt(p.0, p.1)));
    }
    Ok((ring, curved))
}

/// The layer of a board item that an Eagle layer number stands for, apart from inner copper.
fn default_layer(n: u32) -> Option<LayerId> {
    Some(match n {
        1 => LayerId::F_CU,
        16 => LayerId::B_CU,
        20 | 46 => LayerId::EDGE_CUTS,
        21 | 25 => LayerId::F_SILKS,
        22 | 26 => LayerId::B_SILKS,
        27 | 51 => LayerId::F_FAB,
        28 | 52 => LayerId::B_FAB,
        29 => LayerId::F_MASK,
        30 => LayerId::B_MASK,
        31 => LayerId::F_PASTE,
        32 => LayerId::B_PASTE,
        35 => LayerId::F_ADHES,
        36 => LayerId::B_ADHES,
        39 => LayerId::F_CRTYD,
        40 => LayerId::B_CRTYD,
        47 => LayerId::CMTS_USER,
        48 => LayerId::DWGS_USER,
        _ => return None,
    })
}

/// The design rule parameters of the board, by name, with the ones already translated.
#[derive(Default)]
struct Params {
    values: BTreeMap<String, (String, usize)>,
    used: BTreeSet<String>,
}

impl Params {
    fn text(&mut self, name: &str) -> Option<String> {
        let v = self.values.get(name)?.0.clone();
        self.used.insert(name.to_owned());
        Some(v)
    }

    fn length(&mut self, name: &str) -> Option<Nm> {
        let v = length(&self.values.get(name)?.0).filter(|v| *v >= 0)?;
        self.used.insert(name.to_owned());
        Some(v)
    }

    fn number(&mut self, name: &str) -> Option<f64> {
        let v = self.values.get(name)?.0.trim().parse::<f64>().ok().filter(|v| v.is_finite())?;
        self.used.insert(name.to_owned());
        Some(v)
    }

    /// The width of the ring Eagle puts round a hole: `ratio` of the drill within the limits.
    fn restring(&mut self, drill: Nm, ratio: &str, min: &str, max: &str) -> Option<Nm> {
        let r = self.number(ratio);
        let lo = self.length(min);
        let hi = self.length(max);
        if r.is_none() && lo.is_none() {
            return None;
        }
        let lo = lo.unwrap_or(0);
        let ring = (drill as f64 * r.unwrap_or(0.0)).round() as Nm;
        Some(ring.clamp(lo, hi.unwrap_or(nm(MAX_MM)).max(lo)))
    }

    fn via_size(&mut self, drill: Nm) -> Nm {
        let ring = self
            .restring(drill, "rvViaOuter", "rlMinViaOuter", "rlMaxViaOuter")
            .unwrap_or_else(|| (drill / 4).clamp(254_000, 508_000));
        drill.saturating_add(ring.saturating_mul(2))
    }
}

/// A placed element: its footprint and the pad numbers a signal has taken.
struct Part {
    footprint: Footprint,
    connected: HashSet<String>,
}

#[derive(Default)]
struct Parts {
    list: Vec<Part>,
    by_name: HashMap<String, usize>,
}

struct Import<'a> {
    board: Board,
    report: ImportReport,
    source: Option<&'a str>,
    uuid: u64,
    /// Eagle layer number to name.
    layer_names: BTreeMap<u32, String>,
    options: &'a ImportOptions,
    /// Eagle copper layer number to board layer.
    copper: BTreeMap<u32, LayerId>,
    rules: Params,
    /// Eagle class number to the index of its net class.
    classes: HashMap<String, usize>,
}

/// Eagle's number of the default net class.
const DEFAULT_CLASS: &str = "0";

impl Import<'_> {
    fn next_uuid(&mut self) -> String {
        self.uuid += 1;
        format!("00000000-0000-4000-8000-{:012x}", self.uuid)
    }

    fn loc(&self, line: usize, path: &str) -> SourceLocation {
        let l = SourceLocation::line(line).with_item_path(path);
        match self.source {
            Some(s) => l.in_file(s),
            None => l,
        }
    }

    fn dropped(&mut self, n: &XmlNode, path: &str, reason: impl Into<String>) {
        let loc = self.loc(n.line, path);
        self.report.drop_object(n.name.clone(), loc, reason);
    }

    fn approximated(&mut self, n: &XmlNode, path: &str, reason: impl Into<String>) {
        let loc = self.loc(n.line, path);
        self.report.approx_object(n.name.clone(), loc, reason);
    }

    fn layer_label(&self, layer: u32) -> String {
        match self.layer_names.get(&layer) {
            Some(name) => format!("layer {layer} ({name})"),
            None => format!("layer {layer}"),
        }
    }

    fn layer_table(&mut self, drawing: &XmlNode) {
        if let Some(l) = drawing.child("layers") {
            for n in l.children_named("layer") {
                if let (Some(Ok(number)), Some(name)) = (n.attr("number").map(|v| v.trim().parse::<u32>()), n.attr("name")) {
                    self.layer_names.insert(number, name.to_owned());
                }
            }
        }
    }

    /// The board layer of Eagle layer `n`: the caller's mapping by layer name, else the standard
    /// one.
    fn layer(&self, n: u32) -> Option<LayerId> {
        let map: &LayerMap = &self.options.layer_map;
        if let Some(chosen) = self.layer_names.get(&n).and_then(|name| map.get(name)) {
            return chosen;
        }
        if !self.options.auto_map_unlisted {
            return None;
        }
        if (2..=15).contains(&n) {
            return self.copper.get(&n).copied();
        }
        default_layer(n)
    }

    /// The layer of an item, on a layer the board has, or a report entry.
    fn item_layer(&mut self, node: &XmlNode, path: &str) -> Result<Option<LayerId>, ImportError> {
        let number = layer_of(node)?;
        let layer = self.layer(number);
        match layer {
            Some(l) => self.define_layer(l),
            None => {
                let reason = format!("{} has no board layer", self.layer_label(number));
                self.dropped(node, path, reason);
            }
        }
        Ok(layer)
    }

    fn define_layer(&mut self, id: LayerId) {
        if !self.board.layers.iter().any(|l| l.id == id) {
            let kind = if id.is_copper() { "signal" } else { "user" };
            self.board.layers.push(LayerDef { id, kind: kind.to_owned(), user_name: None, function: None });
        }
    }

    fn design_rules(&mut self, brd: &XmlNode) {
        let Some(rules) = brd.child("designrules") else { return };
        for p in rules.children_named("param") {
            if let (Some(name), Some(value)) = (p.attr("name"), p.attr("value")) {
                self.rules.values.insert(name.to_owned(), (value.to_owned(), p.line));
            }
        }
    }

    /// The copper layers of the board (`layerSetup` and whatever signals use) and their stack.
    fn layers_and_stack(&mut self, brd: &XmlNode) {
        let mut used: BTreeSet<u32> = [1, 16].into();
        if let Some(setup) = self.rules.text("layerSetup") {
            used.extend(setup_layers(&setup));
        }
        if let Some(signals) = brd.child("signals") {
            for item in signals.children_named("signal").flat_map(|s| &s.children) {
                if matches!(item.name.as_str(), "wire" | "polygon")
                    && let Some(Ok(n)) = item.attr("layer").map(|v| v.trim().parse::<u32>())
                    && (1..=16).contains(&n)
                {
                    used.insert(n);
                }
            }
        }
        let used: Vec<u32> = used.into_iter().collect();
        let mut names = Vec::new();
        for (i, &number) in used.iter().enumerate() {
            let id = match number {
                1 => LayerId::F_CU,
                16 => LayerId::B_CU,
                _ => LayerId::inner(i as u8),
            };
            let user_name = self.layer_names.get(&number).cloned().unwrap_or_else(|| format!("Route{number}"));
            self.board.layers.push(LayerDef { id, kind: "signal".to_owned(), user_name: Some(user_name), function: None });
            names.push(id.name());
            self.copper.insert(number, id);
        }
        for id in library_layers() {
            self.define_layer(id);
        }

        let list = |s: Option<String>| -> Vec<Option<Nm>> {
            s.map(|s| s.split_whitespace().map(length).collect()).unwrap_or_default()
        };
        let copper = list(self.rules.text("mtCopper"));
        let isolate = list(self.rules.text("mtIsolate"));
        let mut stack = LayerStack::default_for(&names, 1_600_000);
        let (mut c, mut d) = (0, 0);
        for layer in &mut stack.layers {
            let value = match layer.kind {
                StackKind::Copper => {
                    c += 1;
                    used.get(c - 1).and_then(|&n| copper.get(n as usize - 1))
                }
                StackKind::Dielectric => {
                    d += 1;
                    used.get(d - 1).and_then(|&n| isolate.get(n as usize - 1))
                }
                _ => None,
            };
            if let Some(&Some(t)) = value
                && t > 0
            {
                layer.slab.thickness = t;
                self.report.imported_rules += 1;
            }
        }
        self.board.stack = stack;
        self.translate_rules();
    }

    fn translate_rules(&mut self) {
        let p = &mut self.rules;
        // Eagle's clearances, with the object pairs each one governs.
        let distances: [(&str, &[(&str, &str)]); 9] = [
            ("mdWireWire", &[("track", "track")]),
            ("mdWirePad", &[("track", "th_pad"), ("track", "smd_pad")]),
            ("mdWireVia", &[("track", "via")]),
            ("mdPadPad", &[("th_pad", "th_pad")]),
            ("mdPadVia", &[("th_pad", "via")]),
            ("mdViaVia", &[("via", "via")]),
            ("mdSmdPad", &[("smd_pad", "th_pad")]),
            ("mdSmdVia", &[("smd_pad", "via")]),
            ("mdSmdSmd", &[("smd_pad", "smd_pad")]),
        ];
        let values: Vec<_> = distances.iter().filter_map(|(name, pairs)| Some((p.length(name)?, *pairs))).collect();
        let mut translated = values.len();
        let mut rules = (*self.board.rules).clone();
        if let Some(&(first, _)) = values.first() {
            rules.clearance = first;
            rules.min_clearance = values.iter().map(|v| v.0).min().unwrap_or(first);
            for (value, pairs) in &values {
                if *value != first {
                    rules.clearance_pairs.extend(pairs.iter().map(|(a, b)| ((*a).to_owned(), (*b).to_owned(), *value)));
                }
            }
        }
        let mut set = |target: &mut Nm, value: Option<Nm>| {
            if let Some(v) = value {
                *target = v;
                translated += 1;
            }
        };
        set(&mut rules.min_track_width, p.length("msWidth"));
        set(&mut rules.min_through_hole, p.length("msDrill"));
        set(&mut rules.min_copper_edge_clearance, p.length("mdCopperDimension"));
        set(&mut rules.min_hole_to_hole, p.length("mdDrill"));
        set(&mut rules.min_annular_ring, p.length("rlMinViaOuter"));
        rules.track_width = rules.track_width.max(rules.min_track_width);
        rules.via_drill = rules.via_drill.max(rules.min_through_hole);
        rules.via_size = p.via_size(rules.via_drill).max(rules.via_size);
        if p.values.contains_key("msDrill") {
            rules.min_via_diameter = p.via_size(rules.min_through_hole);
        }
        let mut defaults = ZoneDefaults { clearance: rules.clearance, ..self.board.zone_defaults };
        set(&mut defaults.thermal_gap, p.length("slThermalIsolate"));
        set(&mut defaults.min_width, p.length("msWidth"));

        // Eagle scales the mask and paste margins with the pad between two limits; ticad has one
        // margin per board, so the lower limit is used.
        let mut scaled = Vec::new();
        for (min, max, target, sign) in [
            ("mlMinStopFrame", "mlMaxStopFrame", &mut rules.pad_to_mask, 1),
            ("mlMinCreamFrame", "mlMaxCreamFrame", &mut rules.pad_to_paste, -1),
        ] {
            let Some(lo) = p.length(min) else { continue };
            *target = sign * lo;
            translated += 1;
            if p.length(max).is_some_and(|hi| hi != lo) {
                scaled.push((min, p.values[min].1));
            }
        }
        self.board.rules = Arc::new(rules);
        self.board.zone_defaults = defaults;
        self.report.imported_rules += translated;
        for (name, line) in scaled {
            let loc = self.loc(line, &format!("designrules/{name}"));
            self.report.approx_rule(name, loc, "margin that scales with the pad size: the lower limit is used on every pad");
        }
    }

    fn net_classes(&mut self, brd: &XmlNode) -> Result<(), ImportError> {
        let Some(classes) = brd.child("classes") else { return Ok(()) };
        let mut names = HashSet::new();
        // Eagle keeps the larger of the design rule distance and the class clearance.
        let drc = self.board.rules.clearance;
        let widest_pair = self.board.rules.clearance_pairs.iter().map(|p| p.2).max().unwrap_or(drc).max(drc);
        for c in classes.children_named("class") {
            let number = c.attr("number").unwrap_or(DEFAULT_CLASS).trim().to_owned();
            let path = format!("class/{number}");
            let value = |key: &str| c.attr(key).and_then(length).filter(|v| *v > 0);
            let width = value("width");
            let drill = value("drill");
            let mut clearances = BTreeSet::new();
            let mut other_class = None;
            for k in c.children_named("clearance") {
                if let Some(v) = k.attr("value").and_then(length).filter(|v| *v > 0) {
                    clearances.insert(v);
                    other_class = other_class.or(k.attr("class").map(str::trim).filter(|n| *n != number));
                }
            }
            let clearance = clearances.last().copied();
            if clearances.len() > 1 {
                let loc = self.loc(c.line, &path);
                self.report.approx_rule("class clearance", loc, "clearances between pairs of classes: the largest is used for the class");
            } else if let Some(other) = other_class {
                let loc = self.loc(c.line, &path);
                let reason = format!("clearance to class {other} used for all of the class's nets");
                self.report.approx_rule("class clearance", loc, reason);
            }
            let via = drill.map(|d| self.rules.via_size(d));
            if number == DEFAULT_CLASS {
                let rules = Arc::make_mut(&mut self.board.rules);
                if let Some(v) = clearance {
                    rules.clearance = rules.clearance.max(v);
                    self.board.zone_defaults.clearance = rules.clearance;
                    let board = rules.clearance;
                    for pair in &mut rules.clearance_pairs {
                        pair.2 = pair.2.max(v);
                    }
                    rules.clearance_pairs.retain(|pair| pair.2 != board);
                }
                if let Some(v) = width {
                    rules.track_width = v;
                }
                if let (Some(d), Some(s)) = (drill, via) {
                    rules.via_drill = d;
                    rules.via_size = s;
                }
                self.report.imported_rules += usize::from(clearance.is_some() || width.is_some() || drill.is_some());
                continue;
            }
            let mut name = c.attr("name").filter(|n| !n.is_empty()).map_or_else(|| format!("class{number}"), str::to_owned);
            if name == "Default" || !names.insert(name.clone()) {
                name = format!("{name}_{number}");
                names.insert(name.clone());
            }
            // A class clearance replaces the object-pair distances in ticad.
            if clearance.is_some_and(|v| v.max(drc) < widest_pair) {
                let loc = self.loc(c.line, &path);
                let reason = "some design rule distances between objects are larger than the class clearance and do not apply to its nets";
                self.report.approx_rule("class clearance", loc, reason);
            }
            let clearance = clearance.map(|v| v.max(drc));
            self.classes.insert(number, self.board.rules.netclasses().len());
            Arc::make_mut(&mut self.board.rules).netclasses_mut().push(NetClass {
                name,
                clearance,
                track_width: width,
                via_diameter: via,
                via_drill: drill,
                diff_pair_gap: None,
                microvia_diameter: None,
                microvia_drill: None,
                diff_pair_width: None,
                diff_pair_via_gap: None,
                priority: None,
                patterns: Vec::new(),
            });
            self.report.imported_rules += 1;
        }
        Ok(())
    }

    // -----------------------------------------------------------------------------------------
    // Elements
    // -----------------------------------------------------------------------------------------

    fn elements(&mut self, brd: &XmlNode) -> Result<Parts, ImportError> {
        // Libraries are told apart by name and, for managed libraries, by URN.
        let mut packages: HashMap<(&str, &str, String), EaglePackage> = HashMap::new();
        if let Some(libs) = brd.child("libraries") {
            for lib in libs.children_named("library") {
                let name = lib.attr("name").unwrap_or("");
                let urn = lib.attr("urn").unwrap_or("");
                self.package_losses(lib);
                self.library_sections(lib);
                for p in decode_packages(lib).map_err(|e| ImportError(e.to_string()))? {
                    packages.entry((name, urn, p.name.clone())).or_insert(p);
                }
            }
        }
        let mut parts = Parts::default();
        let mut reported = HashSet::new();
        let mut placed = 0usize;
        let Some(elements) = brd.child("elements") else { return Ok(parts) };
        for e in &elements.children {
            if e.name != "element" {
                self.dropped(e, "elements", format!("element <{}> is not read", e.name));
                continue;
            }
            let name = e.attr("name").unwrap_or("");
            let library = e.attr("library").unwrap_or("");
            let urn = e.attr("library_urn").unwrap_or("");
            let package = e.attr("package").unwrap_or("").to_owned();
            let path = format!("element/{name}");
            let Some(pkg) = packages.get(&(library, urn, package.clone())) else {
                self.dropped(e, &path, format!("package \"{package}\" of library \"{library}\" is not in the board file"));
                continue;
            };
            placed = placed.saturating_add(pkg.items.len() + 1);
            if placed > MAX_PLACED_ITEMS {
                return Err(ImportError(format!("line {}: more than {MAX_PLACED_ITEMS} package items on the board", e.line)));
            }
            let first = reported.insert((library, urn, package.clone()));
            let pkg = self.prepare_package(pkg, first);
            let rot = e.attr("rot").map(EagleRot::parse).unwrap_or_default();
            let at = pt(num(e, "x")?, num(e, "y")?);
            let lib_id = format!("{library}:{package}");
            let value = e.attr("value").unwrap_or("");
            let mut texts = [Some(PartText::default()), Some(PartText::default())];
            if e.attr("smashed").is_some_and(|v| v == "yes") {
                texts = [None, None];
            }
            let mut fields = Vec::new();
            for a in &e.children {
                if a.name != "attribute" {
                    let reason = format!("element <{}> of a placed part is not read", a.name);
                    self.dropped(a, &path, reason);
                    continue;
                }
                let key = a.attr("name").unwrap_or("");
                let shown = a.attr("display") != Some("off") && a.attr("x").is_some();
                match key {
                    "NAME" | "VALUE" => {
                        if shown {
                            texts[usize::from(key == "VALUE")] = Some(PartText::read(a)?);
                            if let Some(reason) = font_loss(a) {
                                self.approximated(a, &path, reason);
                            }
                        }
                    }
                    _ => {
                        let Some(v) = a.attr("value") else {
                            self.dropped(a, &path, format!("attribute {key} has no value: no field is made"));
                            continue;
                        };
                        fields.push(Field::user(key, v));
                        if shown {
                            self.approximated(a, &path, format!("attribute {key} is kept as a hidden field"));
                        }
                    }
                }
            }
            let mut footprint = self.place(&pkg, &lib_id, at, rot, name, value, &texts, first)?;
            footprint.locked = e.attr("locked") == Some("yes");
            footprint.fields.extend(fields);
            if e.attr("populate") == Some("no") {
                footprint.attrs.dnp = true;
            }
            self.report.imported_objects += 1;
            if parts.by_name.contains_key(name) {
                self.approximated(e, &path, "a second element with this name; signals connect to the first");
            } else {
                parts.by_name.insert(name.to_owned(), parts.list.len());
            }
            parts.list.push(Part { footprint, connected: HashSet::new() });
        }
        Ok(parts)
    }

    /// Report what the package reader does not keep: a request for no thermal relief and the
    /// font of a text.
    fn package_losses(&mut self, lib: &XmlNode) {
        for p in lib.child("packages").into_iter().flat_map(|l| l.children_named("package")) {
            for n in &p.children {
                let path = format!("package/{}/{}", p.attr("name").unwrap_or(""), n.name);
                if n.attr("thermals") == Some("no") {
                    self.approximated(n, &path, NO_THERMALS);
                }
                if n.name == "text"
                    && let Some(reason) = font_loss(n)
                {
                    self.approximated(n, &path, reason);
                }
            }
        }
    }

    /// Report the sections of an embedded library other than its packages, once each.
    fn library_sections(&mut self, lib: &XmlNode) {
        let path = format!("library/{}", lib.attr("name").unwrap_or(""));
        let mut seen = HashSet::new();
        for n in &lib.children {
            if matches!(n.name.as_str(), "packages" | "description")
                // A skipped section is in the tree only if it has something in it.
                || (!SKIPPED_ELEMENTS.contains(&n.name.as_str()) && n.children.is_empty() && n.text.trim().is_empty())
                || !seen.insert(n.name.as_str())
            {
                continue;
            }
            let reason = match n.name.as_str() {
                "packages3d" => "3D package models are not translated".to_owned(),
                other => format!("<{other}> is not read"),
            };
            self.dropped(n, &path, reason);
        }
    }

    /// The package with Eagle's restring applied to its pads, and without items no pad or hole
    /// can be made from.
    fn prepare_package(&mut self, pkg: &EaglePackage, report: bool) -> EaglePackage {
        let mut out = pkg.clone();
        let mut bad = Vec::new();
        out.items.retain_mut(|li| {
            let line = li.line;
            let ok = match &mut li.item {
                EagleItem::Pad { drill, diameter, .. } => {
                    if *drill > 0.0 {
                        let d = nm(*drill);
                        let given = diameter.map(nm).filter(|v| *v > d);
                        let ring = self.rules.restring(d, "rvPadTop", "rlMinPadTop", "rlMaxPadTop").filter(|r| *r > 0);
                        let size = ring.map(|r| d.saturating_add(r.saturating_mul(2)));
                        *diameter = size.max(given).map(|v| v as f64 / 1e6);
                        true
                    } else {
                        false
                    }
                }
                EagleItem::Hole { drill, .. } => *drill > 0.0,
                EagleItem::Smd { dx, dy, .. } => *dx > 0.0 && *dy > 0.0,
                _ => true,
            };
            if !ok {
                bad.push((line, li.item.tag().to_owned()));
            }
            ok
        });
        if report {
            for (line, tag) in bad {
                let loc = self.loc(line, &format!("package/{}/{tag}", pkg.name));
                self.report.drop_object(tag, loc, "zero or negative size");
            }
        }
        out
    }

    /// The footprint of `pkg` at `at`, turned and, for a mirrored element, flipped to the back.
    #[allow(clippy::too_many_arguments)]
    fn place(
        &mut self,
        pkg: &EaglePackage,
        lib_id: &str,
        at: Point,
        rot: EagleRot,
        reference: &str,
        value: &str,
        texts: &[Option<PartText>; 2],
        report_losses: bool,
    ) -> Result<Footprint, ImportError> {
        let (text, log) = package_to_kicad_mod(pkg, &self.layer_names, self.source.unwrap_or("<memory>"));
        if report_losses {
            for entry in log.entries() {
                self.report.log_mut().push(entry.clone());
            }
        }
        let bad = |e: &dyn std::fmt::Display| ImportError(format!("package {}: {e}", pkg.name));
        let mut node = ticad_sexpr::parse(&text).map_err(|e| bad(&e))?;
        // Eagle mirrors left to right after turning; the board model flips top to bottom and
        // then turns, which is the same with half a turn added.
        let angle = if rot.mirror { 180.0 - rot.angle } else { rot.angle }.rem_euclid(360.0);
        orient(&mut node, rot.mirror, angle);
        let items = node.as_list_mut().ok_or_else(|| bad(&"not a footprint"))?;
        if let Some(name) = items.get_mut(1) {
            *name = Sexpr::string(lib_id);
        }
        items.insert(2, at_node(at, angle));
        // Every part has a Value field, whether or not its package draws one.
        if !items.iter().any(|c| c.is("fp_text") && c.arg(0).and_then(Sexpr::as_str) == Some("value")) {
            items.push(hidden_value(rot.mirror));
        }
        for child in items.iter_mut() {
            field_property(child, reference, value, at, angle, texts);
        }
        let Some(Item::Footprint(mut fp)) =
            ticad_model::read::item_from_node(&mut self.board, &node, &HashMap::new())
        else {
            return Err(bad(&"the footprint could not be read"));
        };
        fp.uuid = self.next_uuid();
        for pad in &mut fp.pads {
            pad.uuid = self.next_uuid();
        }
        for g in &mut fp.graphics {
            g.uuid = self.next_uuid();
            if let GraphicGeom::Text { item, .. } = &mut g.geom {
                item.uuid = g.uuid.clone();
            }
        }
        Ok(fp)
    }

    // -----------------------------------------------------------------------------------------
    // Free drawing items
    // -----------------------------------------------------------------------------------------

    fn graphic(&mut self, geom: GraphicGeom, layer: LayerId, width: Nm, filled: bool, net: NetId) {
        let uuid = self.next_uuid();
        self.board.graphics.push(Graphic { geom, layer, width, filled, net, uuid });
        self.report.imported_objects += 1;
    }

    fn plain(&mut self, brd: &XmlNode) -> Result<(), ImportError> {
        let Some(plain) = brd.child("plain") else { return Ok(()) };
        let mut holes = 0usize;
        for n in &plain.children {
            let path = format!("plain/{}", n.name);
            match n.name.as_str() {
                "hole" => {
                    let drill = num(n, "drill")?;
                    if drill <= 0.0 {
                        self.dropped(n, &path, "zero or negative size");
                        continue;
                    }
                    let name = format!("@HOLE{holes}");
                    holes += 1;
                    let pkg = EaglePackage {
                        name: name.clone(),
                        description: String::new(),
                        items: vec![LocatedItem { line: n.line, item: EagleItem::Hole { x: 0.0, y: 0.0, drill } }],
                    };
                    let at = pt(num(n, "x")?, num(n, "y")?);
                    let fp = self.place(&pkg, &name, at, EagleRot::default(), &name, "", &[None, None], false)?;
                    self.board.footprints.push(fp);
                    self.report.imported_objects += 1;
                }
                "wire" | "rectangle" | "circle" | "polygon" if matches!(layer_of(n)?, 41..=43) => {
                    self.restrict(n, &path)?;
                }
                "wire" => {
                    let Some(layer) = self.item_layer(n, &path)? else { continue };
                    self.drawn_wire(n, &path, layer, NetId::NONE)?;
                }
                "rectangle" => {
                    let Some(layer) = self.item_layer(n, &path)? else { continue };
                    let ring = rectangle(n)?;
                    self.graphic(GraphicGeom::Poly(ring), layer, 0, true, NetId::NONE);
                }
                "circle" => {
                    let Some(layer) = self.item_layer(n, &path)? else { continue };
                    let (x, y, r) = (num(n, "x")?, num(n, "y")?, num(n, "radius")?);
                    let width = nm(num_or(n, "width", 0.0)?).max(0);
                    let shape = Shape::Circle { center: pt(x, y), radius: nm(r) };
                    // A circle of width 0 is a disc in Eagle.
                    self.graphic(GraphicGeom::Simple(shape), layer, width, width == 0, NetId::NONE);
                }
                "polygon" => self.polygon(n, &path, NetId::NONE)?,
                "text" => self.text(n, &path)?,
                "dimension" => self.dropped(n, &path, "dimension lines are not translated"),
                "frame" => self.dropped(n, &path, "drawing frames are not translated"),
                other => {
                    let reason = format!("element <{other}> is not read");
                    self.dropped(n, &path, reason);
                }
            }
        }
        Ok(())
    }

    /// The geometry of a `<wire>`: its ends and, when curved, the middle of the arc.
    fn wire_geom(&mut self, n: &XmlNode, path: &str) -> Result<(Point, Option<Point>, Point), ImportError> {
        let a = (num(n, "x1")?, num(n, "y1")?);
        let b = (num(n, "x2")?, num(n, "y2")?);
        let c = curve(n)?;
        let mid = if c.abs() > 1e-9 {
            let m = centre(a, b, c).map(|centre| rotate_about(a, centre, c / 2.0));
            if m.is_none() {
                self.approximated(n, path, "curve that no arc fits drawn as a straight line");
            }
            if m.is_some() && n.attr("cap") == Some("flat") {
                self.approximated(n, path, "flat arc ends made round");
            }
            m.map(|m| pt(m.0, m.1))
        } else {
            None
        };
        Ok((pt(a.0, a.1), mid, pt(b.0, b.1)))
    }

    fn drawn_wire(&mut self, n: &XmlNode, path: &str, layer: LayerId, net: NetId) -> Result<(), ImportError> {
        let (a, mid, b) = self.wire_geom(n, path)?;
        let width = nm(num_or(n, "width", 0.0)?).max(0);
        let shape = match mid {
            Some(mid) => Shape::Arc { start: a, mid, end: b },
            None => Shape::Segment { a, b },
        };
        if n.attr("style").is_some_and(|s| s != "continuous") {
            self.approximated(n, path, "line style drawn as a continuous line");
        }
        self.graphic(GraphicGeom::Simple(shape), layer, width, false, net);
        Ok(())
    }

    fn text(&mut self, n: &XmlNode, path: &str) -> Result<(), ImportError> {
        let Some(layer) = self.item_layer(n, path)? else { return Ok(()) };
        if let Some(reason) = font_loss(n) {
            self.approximated(n, path, reason);
        }
        let rot = n.attr("rot").map(EagleRot::parse).unwrap_or_default();
        let size = nm(num(n, "size")?).max(10_000);
        let ratio = num_or(n, "ratio", 8.0)?.clamp(0.0, 100.0);
        let align = n.attr("align").unwrap_or("bottom-left");
        let (h, v) = alignment(align);
        let at = pt(num(n, "x")?, num(n, "y")?);
        let uuid = self.next_uuid();
        self.board.texts.push(TextItem {
            uuid,
            text: n.text.trim().to_owned(),
            at,
            angle: if rot.mirror { (-rot.angle).rem_euclid(360.0) } else { rot.angle },
            layer,
            size: (size, size),
            thickness: (size as f64 * ratio / 100.0).round() as Nm,
            h,
            v,
            style: TextStyle { mirrored: rot.mirror, keep_upright: !rot.spin, ..TextStyle::default() },
            frame: None,
            font: None,
            outline: None,
        });
        self.report.imported_objects += 1;
        Ok(())
    }

    fn zone(&mut self, net: NetId, layers: LayerSet, outline: Vec<Point>) -> Zone {
        let d = self.board.zone_defaults;
        Zone {
            net,
            layers,
            name: String::new(),
            priority: 0,
            outline: vec![outline],
            fills: Arc::new(Vec::new()),
            clearance: d.clearance,
            min_thickness: d.min_width,
            thermal_gap: d.thermal_gap,
            thermal_bridge_width: d.thermal_bridge_width,
            keepout: None,
            pad_connection: d.pad_connection,
            island_removal: 0,
            min_island_area: 0.0,
            filled: false,
            teardrop: false,
            smoothing: None,
            uuid: self.next_uuid(),
        }
    }

    fn push_zone(&mut self, zone: Zone) {
        self.board.zones.push(zone);
        self.report.imported_objects += 1;
    }

    /// An area of `tRestrict`, `bRestrict` or `vRestrict`: a keep-out.
    fn restrict(&mut self, n: &XmlNode, path: &str) -> Result<(), ImportError> {
        let number = layer_of(n)?;
        if self.layer_names.get(&number).is_some_and(|name| self.options.layer_map.is_dropped(name)) {
            let reason = format!("{} is dropped by the layer map", self.layer_label(number));
            self.dropped(n, path, reason);
            return Ok(());
        }
        let outline = match n.name.as_str() {
            "rectangle" => rectangle(n)?,
            "polygon" => vertex_ring(n)?.0,
            "circle" if num_or(n, "width", 0.0)? <= 0.0 => {
                circle_points(num(n, "x")?, num(n, "y")?, num(n, "radius")?)
            }
            _ => {
                let reason = format!("only filled areas of {} become keep-outs", self.layer_label(number));
                self.dropped(n, path, reason);
                return Ok(());
            }
        };
        if outline.len() < 3 {
            self.dropped(n, path, "fewer than three vertices");
            return Ok(());
        }
        let layers = match number {
            41 => with(LayerSet::EMPTY, LayerId::F_CU),
            42 => with(LayerSet::EMPTY, LayerId::B_CU),
            _ => self.board.copper_layers(),
        };
        let via = number == 43;
        let mut zone = self.zone(NetId::NONE, layers, outline);
        zone.keepout = Some(Keepout {
            tracks: !via,
            vias: via,
            pads: !via,
            copperpour: !via,
            ..Keepout::default()
        });
        self.push_zone(zone);
        Ok(())
    }

    /// A `<polygon>`: a zone on copper, a filled graphic elsewhere.
    fn polygon(&mut self, n: &XmlNode, path: &str, net: NetId) -> Result<(), ImportError> {
        let Some(layer) = self.item_layer(n, path)? else { return Ok(()) };
        let (ring, curved) = vertex_ring(n)?;
        if n.children_named("vertex").count() < 2 || ring.len() < 3 {
            self.dropped(n, path, "fewer than three vertices");
            return Ok(());
        }
        if curved {
            self.approximated(n, path, "curved polygon edges flattened to line segments");
        }
        let width = nm(num_or(n, "width", 0.0)?).max(0);
        if !layer.is_copper() {
            self.graphic(GraphicGeom::Poly(ring), layer, width, true, NetId::NONE);
            return Ok(());
        }
        let pour = n.attr("pour").unwrap_or("solid");
        let mut zone = self.zone(net, with(LayerSet::EMPTY, layer), ring);
        zone.filled = true;
        if width > 0 {
            zone.min_thickness = width;
        }
        if pour == "cutout" {
            zone.net = NetId::NONE;
            zone.keepout = Some(Keepout { copperpour: true, ..Keepout::default() });
            self.push_zone(zone);
            return Ok(());
        }
        if pour != "solid" {
            self.approximated(n, path, format!("{pour} pour filled solid"));
        }
        if let Some(v) = n.attr("isolate").and_then(length) {
            zone.clearance = zone.clearance.max(v);
        }
        // Rank 1 is the strongest in Eagle; the highest priority wins here.
        zone.priority = (7.0 - num_or(n, "rank", 1.0)?.clamp(1.0, 7.0)) as u32;
        if n.attr("thermals") == Some("no") {
            zone.pad_connection = ZoneConnection::Full;
        }
        zone.island_removal = u8::from(n.attr("orphans") == Some("yes"));
        self.push_zone(zone);
        Ok(())
    }

    // -----------------------------------------------------------------------------------------
    // Signals
    // -----------------------------------------------------------------------------------------

    fn signals(&mut self, brd: &XmlNode, mut parts: Parts) -> Result<(), ImportError> {
        let mut airwires = Vec::new();
        for s in brd.child("signals").into_iter().flat_map(|s| &s.children) {
            if s.name != "signal" {
                self.dropped(s, "signals", format!("element <{}> is not read", s.name));
                continue;
            }
            let name = s.attr("name").unwrap_or("");
            let path = format!("signal/{name}");
            // A net is made only when something on the board uses it.
            let mut net = None;
            for n in &s.children {
                match n.name.as_str() {
                    "contactref" => self.contact(n, &path, name, &mut net, &mut parts),
                    "wire" if layer_of(n)? == 19 => airwires.push(n.line),
                    "wire" => {
                        let Some(layer) = self.item_layer(n, &path)? else { continue };
                        if !layer.is_copper() {
                            let net = self.net(name, &mut net);
                            self.drawn_wire(n, &path, layer, net)?;
                            continue;
                        }
                        let width = nm(num_or(n, "width", 0.0)?);
                        if width <= 0 {
                            self.dropped(n, &path, "copper wire of zero width");
                            continue;
                        }
                        let (a, mid, b) = self.wire_geom(n, &path)?;
                        let geom = match mid {
                            Some(mid) => TrackGeom::Arc { start: a, mid, end: b },
                            None => TrackGeom::Segment { a, b },
                        };
                        let net = self.net(name, &mut net);
                        let uuid = self.next_uuid();
                        self.board.tracks.push(Track { geom, width, layer, net, locked: false, uuid });
                        self.report.imported_objects += 1;
                    }
                    "via" => self.via(n, &path, name, &mut net)?,
                    "polygon" => {
                        if !self.layer(layer_of(n)?).is_some_and(LayerId::is_copper) {
                            self.dropped(n, &path, "signal polygon off the copper layers");
                            continue;
                        }
                        // A cut-out has no net, and a polygon that is dropped makes none.
                        let joins = n.attr("pour") != Some("cutout") && vertex_ring(n)?.0.len() >= 3;
                        let id = if joins { self.net(name, &mut net) } else { NetId::NONE };
                        self.polygon(n, &path, id)?;
                    }
                    other => {
                        let reason = format!("element <{other}> is not read");
                        self.dropped(n, &path, reason);
                    }
                }
            }
            match net {
                Some(_) => {
                    let class = s.attr("class").unwrap_or(DEFAULT_CLASS).trim();
                    if let Some(&i) = self.classes.get(class) {
                        let rules = Arc::make_mut(&mut self.board.rules);
                        rules.net_to_class_mut().entry(name.to_owned()).or_default().push(i);
                    } else if class != DEFAULT_CLASS {
                        let reason = format!("class {class} is not defined: the net takes the default class");
                        let loc = self.loc(s.line, &path);
                        self.report.approx_rule("signal class", loc, reason);
                    }
                    self.report.imported_objects += 1;
                }
                None => self.dropped(s, &path, "signal with no pad or copper: no net is made"),
            }
        }
        if let Some(&line) = airwires.first() {
            let loc = self.loc(line, "signals");
            let reason = format!("{} unrouted airwires: connections come from the nets", airwires.len());
            self.report.drop_object("airwire", loc, reason);
        }
        for part in parts.list {
            self.board.footprints.push(part.footprint);
        }
        Ok(())
    }

    fn net(&mut self, name: &str, made: &mut Option<NetId>) -> NetId {
        *made.get_or_insert_with(|| self.board.intern_net(name))
    }

    fn contact(&mut self, n: &XmlNode, path: &str, signal: &str, net: &mut Option<NetId>, parts: &mut Parts) {
        let element = n.attr("element").unwrap_or("");
        let pad = n.attr("pad").unwrap_or("");
        let part = parts.by_name.get(element).and_then(|&i| parts.list.get_mut(i));
        let joins = |p: &ticad_model::Pad| p.number == pad && p.kind != PadKind::NpThruHole;
        let Some(part) = part.filter(|p| p.footprint.pads.iter().any(joins)) else {
            self.dropped(n, path, format!("no pad {pad} on element {element}"));
            return;
        };
        if !part.connected.insert(pad.to_owned()) {
            self.dropped(n, path, format!("pad {element}.{pad} is already on a signal"));
            return;
        }
        let id = self.net(signal, net);
        for p in part.footprint.pads.iter_mut().filter(|p| joins(p)) {
            p.net = id;
        }
    }

    fn via(&mut self, n: &XmlNode, path: &str, signal: &str, net: &mut Option<NetId>) -> Result<(), ImportError> {
        let drill = nm(num(n, "drill")?);
        if drill <= 0 {
            self.dropped(n, path, "via with no drill");
            return Ok(());
        }
        let given = nm(num_or(n, "diameter", 0.0)?);
        let extent = n.attr("extent").unwrap_or("1-16");
        let copper = |s: &str| s.trim().parse::<u32>().ok().filter(|n| (1..=16).contains(n));
        let span = extent.split_once('-').and_then(|(a, b)| Some((copper(a)?, copper(b)?)));
        let layer = |n: u32| match n {
            1 => Some(LayerId::F_CU),
            16 => Some(LayerId::B_CU),
            _ => self.copper.get(&n).copied(),
        };
        let layers = match span.and_then(|(a, b)| Some((layer(a)?, layer(b)?))) {
            Some(l) => l,
            None => {
                self.approximated(n, path, format!("via extent \"{extent}\" is not two layers of the board: made a through via"));
                (LayerId::F_CU, LayerId::B_CU)
            }
        };
        if let Some(shape) = n.attr("shape").filter(|s| *s != "round") {
            self.approximated(n, path, format!("{shape} via made round"));
        }
        if n.attr("thermals") == Some("no") {
            self.approximated(n, path, NO_THERMALS);
        }
        if n.attr("alwaysstop") == Some("yes") {
            self.approximated(n, path, "solder mask opening flag not translated");
        }
        let size = given.max(self.rules.via_size(drill));
        let net = self.net(signal, net);
        let uuid = self.next_uuid();
        self.board.vias.push(Via {
            pos: pt(num(n, "x")?, num(n, "y")?),
            size,
            drill,
            layers,
            net,
            locked: false,
            unused: Default::default(),
            padstack: Default::default(),
            uuid,
            drill_info: Default::default(),
        });
        self.report.imported_objects += 1;
        Ok(())
    }

    /// Report the sections and design rules that have no translation.
    fn other_sections(&mut self, drawing: &XmlNode, brd: &XmlNode) {
        for n in &brd.children {
            match n.name.as_str() {
                "plain" | "libraries" | "classes" | "designrules" | "elements" | "signals" => {}
                _ if n.children.is_empty() && n.text.trim().is_empty() => {}
                "autorouter" => self.dropped(n, "autorouter", "autorouter settings are not translated"),
                "errors" => self.dropped(n, "errors", "approved design rule errors are not translated"),
                "attributes" => {
                    for a in n.children_named("attribute") {
                        if let (Some(k), Some(v)) = (a.attr("name"), a.attr("value")) {
                            self.board.vars.user.insert(k.to_owned(), v.to_owned());
                        }
                    }
                }
                other => {
                    let reason = format!("<{other}> is not translated");
                    self.dropped(n, other, reason);
                }
            }
        }
        for n in &drawing.children {
            if matches!(n.name.as_str(), "settings" | "grid") {
                self.dropped(n, &n.name.clone(), "editor settings are not translated");
            }
        }
        let rest: Vec<(String, String, usize)> = self
            .rules
            .values
            .iter()
            .filter(|(k, _)| !self.rules.used.contains(*k))
            .map(|(k, (v, line))| (k.clone(), v.clone(), *line))
            .collect();
        for (name, value, line) in rest {
            let loc = self.loc(line, &format!("designrules/{name}"));
            let reason = format!("no equivalent for the value \"{value}\"");
            self.report.log_mut().record(LossKind::DroppedRule, name, loc, reason);
        }
    }
}

fn with(mut set: LayerSet, layer: LayerId) -> LayerSet {
    set.insert(layer);
    set
}

/// The copper layer numbers of a `layerSetup` such as `[2:1+(2*15)+16:15]`. A number before
/// `:` after `[`, or after `:` before `]`, gives a blind via's depth and is not a layer in use
/// of its own.
fn setup_layers(setup: &str) -> Vec<u32> {
    let chars: Vec<char> = setup.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
        let before = start.checked_sub(1).map(|j| chars[j]);
        let via_depth = (chars.get(i) == Some(&':') && matches!(before, Some('[')))
            || (before == Some(':') && chars.get(i) == Some(&']'));
        if via_depth {
            continue;
        }
        if let Ok(n) = chars[start..i].iter().collect::<String>().parse::<u32>()
            && (1..=16).contains(&n)
        {
            out.push(n);
        }
    }
    out
}

/// The anchor of an Eagle `align` value such as `bottom-left`, `center` or `top-right`.
fn alignment(align: &str) -> (HAlign, VAlign) {
    let h = if align.ends_with("left") {
        HAlign::Left
    } else if align.ends_with("right") {
        HAlign::Right
    } else {
        HAlign::Center
    };
    let v = if align.starts_with("bottom") {
        VAlign::Bottom
    } else if align.starts_with("top") {
        VAlign::Top
    } else {
        VAlign::Center
    };
    (h, v)
}

/// Where a smashed NAME or VALUE text is; the default is where the package has it.
#[derive(Debug, Clone, Default)]
struct PartText {
    placed: Option<(Point, f64, Nm, f64, bool, LayerSide)>,
    align: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum LayerSide {
    Silk(bool),
    Fab(bool),
}

impl PartText {
    fn read(a: &XmlNode) -> Result<PartText, ImportError> {
        let rot = a.attr("rot").map(EagleRot::parse).unwrap_or_default();
        let layer = num_or(a, "layer", 25.0)? as u32;
        let side = match layer {
            26 | 22 => LayerSide::Silk(true),
            27 | 51 => LayerSide::Fab(false),
            28 | 52 => LayerSide::Fab(true),
            _ => LayerSide::Silk(false),
        };
        let angle = if rot.mirror { -rot.angle } else { rot.angle }.rem_euclid(360.0);
        let size = nm(num_or(a, "size", 1.27)?).max(10_000);
        let ratio = num_or(a, "ratio", 8.0)?.clamp(0.0, 100.0);
        let align = a.attr("align").unwrap_or("bottom-left").to_owned();
        Ok(PartText { placed: Some((pt(num(a, "x")?, num(a, "y")?), angle, size, ratio, rot.mirror, side)), align })
    }
}

fn mm_atom(v: Nm) -> Sexpr {
    Sexpr::atom(ticad_model::fmt_mm(v))
}

fn at_node(p: Point, angle: f64) -> Sexpr {
    Sexpr::list(vec![Sexpr::atom("at"), mm_atom(p.x), mm_atom(p.y), Sexpr::atom(format!("{angle}"))])
}

fn swap_side(s: &mut Sexpr) {
    if let Sexpr::Str(name) | Sexpr::Atom(name) = s {
        if let Some(rest) = name.strip_prefix("F.") {
            *name = format!("B.{rest}");
        } else if let Some(rest) = name.strip_prefix("B.") {
            *name = format!("F.{rest}");
        }
    }
}

fn negate(s: &mut Sexpr) {
    if let Some(v) = s.as_f64() {
        *s = Sexpr::atom(format!("{}", if v == 0.0 { 0.0 } else { -v }));
    }
}

/// Turn a footprint-local node into the form a board file holds for a footprint at `angle`:
/// pad and text angles are absolute, and a footprint on the back is mirrored top to bottom.
fn orient(node: &mut Sexpr, flip: bool, angle: f64) {
    let head = node.head().map(str::to_owned);
    let Some(items) = node.as_list_mut() else { return };
    match head.as_deref() {
        Some("at") => {
            let local = items.get(3).and_then(Sexpr::as_f64).unwrap_or(0.0);
            if flip && let Some(y) = items.get_mut(2) {
                negate(y);
            }
            let absolute = (if flip { -local } else { local } + angle).rem_euclid(360.0);
            items.truncate(3);
            items.push(Sexpr::atom(format!("{absolute}")));
        }
        Some("start" | "end" | "mid" | "center" | "xy" | "offset") if flip => {
            if let Some(y) = items.get_mut(2) {
                negate(y);
            }
        }
        Some("layer" | "layers") if flip => items.iter_mut().skip(1).for_each(swap_side),
        Some("effects") if flip => {
            match items.iter_mut().find(|c| c.is("justify")).and_then(Sexpr::as_list_mut) {
                Some(j) => {
                    let had = j.len();
                    j.retain(|a| a.as_str() != Some("mirror"));
                    if j.len() == had {
                        j.push(Sexpr::atom("mirror"));
                    }
                }
                None => items.push(Sexpr::list(vec![Sexpr::atom("justify"), Sexpr::atom("mirror")])),
            }
        }
        _ => items.iter_mut().for_each(|c| orient(c, flip, angle)),
    }
}

/// The `fp_text value` of a package that has none.
fn hidden_value(back: bool) -> Sexpr {
    Sexpr::list(vec![
        Sexpr::atom("fp_text"),
        Sexpr::atom("value"),
        Sexpr::string(""),
        Sexpr::list(vec![Sexpr::atom("at"), Sexpr::atom("0"), Sexpr::atom("0")]),
        Sexpr::list(vec![Sexpr::atom("layer"), Sexpr::string(if back { "B.Fab" } else { "F.Fab" })]),
        Sexpr::atom("hide"),
    ])
}

/// Turn the reference and value `fp_text` of a package into the fields of the placed part, with
/// its name and value, at the smashed position if it has one.
fn field_property(
    child: &mut Sexpr,
    reference: &str,
    value: &str,
    origin: Point,
    angle: f64,
    texts: &[Option<PartText>; 2],
) {
    if !child.is("fp_text") {
        return;
    }
    let (name, text, part) = match child.arg(0).and_then(Sexpr::as_str) {
        Some("reference") => ("Reference", reference, &texts[0]),
        Some("value") => ("Value", value, &texts[1]),
        _ => return,
    };
    let Some(items) = child.as_list_mut() else { return };
    items[0] = Sexpr::atom("property");
    items[1] = Sexpr::string(name);
    items[2] = Sexpr::string(text);
    let hidden = Sexpr::list(vec![Sexpr::atom("hide"), Sexpr::atom("yes")]);
    let Some(part) = part else {
        items.retain(|c| c.as_str() != Some("hide"));
        items.push(hidden);
        return;
    };
    if items.iter().any(|c| c.as_str() == Some("hide")) {
        items.retain(|c| c.as_str() != Some("hide"));
        items.push(hidden);
    }
    let Some((pos, text_angle, size, ratio, mirrored, side)) = part.placed else { return };
    // The field's anchor is held in the footprint's own frame.
    let local = Point::new(pos.x - origin.x, pos.y - origin.y).rotated(-angle);
    let layer = match side {
        LayerSide::Silk(false) => "F.SilkS",
        LayerSide::Silk(true) => "B.SilkS",
        LayerSide::Fab(false) => "F.Fab",
        LayerSide::Fab(true) => "B.Fab",
    };
    let thickness = (size as f64 * ratio / 100.0).round() as Nm;
    let (h, v) = alignment(&part.align);
    let mut justify = vec![Sexpr::atom("justify")];
    match h {
        HAlign::Left => justify.push(Sexpr::atom("left")),
        HAlign::Right => justify.push(Sexpr::atom("right")),
        HAlign::Center => {}
    }
    match v {
        VAlign::Bottom => justify.push(Sexpr::atom("bottom")),
        VAlign::Top => justify.push(Sexpr::atom("top")),
        VAlign::Center => {}
    }
    if mirrored {
        justify.push(Sexpr::atom("mirror"));
    }
    let font = Sexpr::list(vec![
        Sexpr::atom("font"),
        Sexpr::list(vec![Sexpr::atom("size"), mm_atom(size), mm_atom(size)]),
        Sexpr::list(vec![Sexpr::atom("thickness"), mm_atom(thickness)]),
    ]);
    items.truncate(3);
    items.push(at_node(local, text_angle));
    items.push(Sexpr::list(vec![Sexpr::atom("layer"), Sexpr::string(layer)]));
    items.push(Sexpr::list(vec![Sexpr::atom("effects"), font, Sexpr::list(justify)]));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_setup_names_the_copper_layers() {
        assert_eq!(setup_layers("(1*16)"), [1, 16]);
        assert_eq!(setup_layers("(1*2+3*14+15*16)"), [1, 2, 3, 14, 15, 16]);
        assert_eq!(setup_layers("[2:1+(2*15)+16:15]"), [1, 2, 15, 16]);
    }

    #[test]
    fn rule_lengths_have_units() {
        assert_eq!(length("10mil"), Some(254_000));
        assert_eq!(length("0.2mm"), Some(200_000));
        assert_eq!(length("35mic"), Some(35_000));
        assert_eq!(length("0.1inch"), Some(2_540_000));
        assert_eq!(length("1.5"), Some(1_500_000));
        assert_eq!(length("1e99mm"), None);
        assert_eq!(length("abc"), None);
    }
}
