//! The surface-mount family generators (T3.151, ARCH_LIB_004, REQ_LIB_063): chip, SOT, SOIC,
//! SSOP, TSSOP, QFP, and QFN and DFN with an optional exposed pad.
//!
//! The parameters are the package dimensions, each toleranced one as `_min` and `_max`, and the
//! density level; every one has the value of a common package of the family or follows from the
//! others. The pads and the name come from the IPC-7351 calculator ([`super::ipc7351`]), the
//! drawing from the shared helpers.

use std::sync::Arc;

use ticad_model::footprint::MountType;
use ticad_model::pad::FabProperty;
use ticad_model::{Footprint, GraphicGeom, LayerId, LayerSet, Nm, Pad, PadKind, PadShape, Point, Rect};

use super::ipc7351::{self, Density, LandPattern, LeadFamily, PackageDims, SideRows, Toleranced, land_pattern};
use super::{
    ASSEMBLY_WIDTH, Generator, GeneratorRegistry, PadStyle, Param, ParamKind, ParamValue, Params, Schema,
    add_reference_value, assembly_outline, courtyard, courtyard_rect, new_footprint, pad_grid, pad_row, pads_extent,
    pin1_mark, silkscreen_outline,
};

/// The most pins of one part.
const MAX_PINS: i64 = 1024;
/// The most paste windows or thermal vias along one side of an exposed pad.
const MAX_PER_SIDE: i64 = 40;
/// The least copper to copper distance between an exposed pad and the pads round it.
const EXPOSED_CLEARANCE: Nm = 100_000;
/// The automatic paste windows are about this far apart at most.
const WINDOW_PITCH: Nm = 1_200_000;
/// Paste window sizes are rounded to this.
const WINDOW_STEP: f64 = 10_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family {
    Chip,
    Sot,
    Soic,
    Ssop,
    Tssop,
    Qfp,
    Qfn,
    Dfn,
}

const FAMILIES: [Family; 8] =
    [Family::Chip, Family::Sot, Family::Soic, Family::Ssop, Family::Tssop, Family::Qfp, Family::Qfn, Family::Dfn];

/// Add the surface-mount generators to `registry`.
pub(super) fn register(registry: &mut GeneratorRegistry) -> Result<(), String> {
    FAMILIES.into_iter().try_for_each(|f| registry.register(Arc::new(Smd(f))))
}

fn nm(mm: f64) -> Nm {
    (mm * 1e6).round() as Nm
}

fn length(name: &str, mm: f64, doc: &str) -> Param {
    Param::with_default(name, ParamKind::Length, ParamValue::Length(nm(mm))).doc(doc)
}

fn int(name: &str, value: i64, doc: &str) -> Param {
    Param::with_default(name, ParamKind::Int, ParamValue::Int(value)).doc(doc)
}

fn omittable(name: &str, kind: ParamKind, doc: &str) -> Param {
    Param::omittable(name, kind).doc(doc)
}

fn text(name: &str, choices: &[&str], default: &str, doc: &str) -> Param {
    Param::with_default(name, ParamKind::Text, ParamValue::Text(default.to_owned()))
        .choices(choices.iter().copied())
        .doc(doc)
}

/// `name_min` and `name_max`, with the defaults `min` and `max` in mm.
fn range(schema: Schema, name: &str, (min, max): (f64, f64), doc: &str) -> Schema {
    schema.with(length(&format!("{name}_min"), min, &format!("{doc}, smallest."))).with(length(
        &format!("{name}_max"),
        max,
        &format!("{doc}, largest."),
    ))
}

/// `name_min` and `name_max`, which may be left out.
fn open_range(schema: Schema, name: &str, doc: &str) -> Schema {
    let param =
        |end: &str, which: &str| omittable(&format!("{name}_{end}"), ParamKind::Length, &format!("{doc}, {which}."));
    schema.with(param("min", "smallest")).with(param("max", "largest"))
}

/// The options of an exposed pad.
fn exposed_params(schema: Schema) -> Schema {
    schema
        .with(omittable("ep_x", ParamKind::Length, "Width of the exposed pad; left out, there is none."))
        .with(omittable("ep_y", ParamKind::Length, "Height of the exposed pad (default: ep_x)."))
        .with(
            Param::with_default("paste_coverage", ParamKind::Num, ParamValue::Num(65.0))
                .doc("Part of the exposed pad that gets paste, in per cent."),
        )
        .with(omittable("paste_rows", ParamKind::Int, "Rows of paste windows (default: from the pad height)."))
        .with(omittable("paste_columns", ParamKind::Int, "Columns of paste windows (default: from the pad width)."))
        .with(int("via_rows", 0, "Rows of thermal vias in the exposed pad; 0 for none."))
        .with(int("via_columns", 0, "Columns of thermal vias in the exposed pad; 0 for none."))
        .with(length("via_drill", 0.2, "Drill of a thermal via."))
        .with(length("via_size", 0.5, "Pad diameter of a thermal via."))
}

/// The dimensions of a two-row gull-wing package: pins, pitch, lead span, body width, lead
/// length and width, and height.
struct TwoRows {
    pins: i64,
    pitch: f64,
    span: (f64, f64),
    body_width: (f64, f64),
    lead_length: (f64, f64),
    lead_width: (f64, f64),
    height: f64,
}

impl TwoRows {
    /// JEDEC MS-012 AA, MO-150 AE and MO-153 AB-1.
    fn of(family: Family) -> TwoRows {
        match family {
            Family::Ssop => TwoRows {
                pins: 20,
                pitch: 0.65,
                span: (7.4, 8.2),
                body_width: (5.0, 5.6),
                lead_length: (0.55, 0.95),
                lead_width: (0.22, 0.38),
                height: 2.0,
            },
            Family::Tssop => TwoRows {
                pins: 14,
                pitch: 0.65,
                span: (6.2, 6.6),
                body_width: (4.3, 4.5),
                lead_length: (0.45, 0.75),
                lead_width: (0.19, 0.3),
                height: 1.2,
            },
            // TO-236 AB.
            Family::Sot => TwoRows {
                pins: 3,
                pitch: 0.95,
                span: (2.1, 2.64),
                body_width: (1.2, 1.4),
                lead_length: (0.4, 0.6),
                lead_width: (0.3, 0.5),
                height: 1.12,
            },
            _ => TwoRows {
                pins: 8,
                pitch: 1.27,
                span: (5.8, 6.2),
                body_width: (3.8, 4.0),
                lead_length: (0.4, 1.27),
                lead_width: (0.31, 0.51),
                height: 1.75,
            },
        }
    }

    fn schema(&self) -> Schema {
        let mut s = Schema::new().with(int("pins", self.pins, "Number of pins.")).with(length(
            "pitch",
            self.pitch,
            "Pin pitch.",
        ));
        s = range(s, "span", self.span, "Lead span, toe to toe");
        s = range(s, "body_width", self.body_width, "Body width, between the pin rows");
        s = range(s, "lead_length", self.lead_length, "Length of the lead on the board");
        s = range(s, "lead_width", self.lead_width, "Lead width");
        s.with(length("height", self.height, "Largest height."))
    }
}

/// The parameters of one run.
struct Args<'a>(&'a Params);

impl Args<'_> {
    fn length(&self, name: &str) -> Result<Nm, String> {
        self.0.length(name).ok_or_else(|| format!("parameter '{name}' is missing"))
    }

    fn range(&self, name: &str) -> Result<Toleranced, String> {
        Ok(Toleranced::new(self.length(&format!("{name}_min"))?, self.length(&format!("{name}_max"))?))
    }

    /// The range `name` if either end of it is given; an end alone stands for both.
    fn given_range(&self, name: &str) -> Option<Toleranced> {
        let (min, max) = (self.0.length(&format!("{name}_min")), self.0.length(&format!("{name}_max")));
        Some(Toleranced::new(min.or(max)?, max.or(min)?))
    }

    /// The count `name` in `from..=to`, if given.
    fn count(&self, name: &str, from: i64, to: i64) -> Result<Option<u32>, String> {
        let Some(v) = self.0.int(name) else { return Ok(None) };
        match u32::try_from(v) {
            Ok(n) if (from..=to).contains(&v) => Ok(Some(n)),
            _ => Err(format!("{name} is from {from} to {to}, not {v}")),
        }
    }

    fn pins(&self) -> Result<u32, String> {
        self.count("pins", 2, MAX_PINS)?.ok_or_else(|| "parameter 'pins' is missing".to_owned())
    }

    fn density(&self) -> Density {
        match self.0.text("density") {
            Some("most") => Density::Most,
            Some("least") => Density::Least,
            _ => Density::Nominal,
        }
    }
}

/// An exposed pad and what goes in it.
struct Exposed {
    size: (Nm, Nm),
    /// Part of the pad that gets paste, 0 to 1.
    coverage: f64,
    /// Rows and columns of paste windows.
    windows: (u32, u32),
    /// Rows and columns of thermal vias.
    vias: Option<(u32, u32)>,
    via_drill: Nm,
    via_size: Nm,
}

impl Exposed {
    fn read(args: &Args) -> Result<Option<Exposed>, String> {
        let rows = args.count("via_rows", 0, MAX_PER_SIDE)?.unwrap_or(0);
        let columns = args.count("via_columns", 0, MAX_PER_SIDE)?.unwrap_or(0);
        if (rows == 0) != (columns == 0) {
            return Err("give both via_rows and via_columns".into());
        }
        let Some(x) = args.0.length("ep_x") else {
            if args.0.length("ep_y").is_some() || rows > 0 {
                return Err("an exposed pad needs ep_x".into());
            }
            return Ok(None);
        };
        let y = args.0.length("ep_y").unwrap_or(x);
        if x <= 0 || y <= 0 {
            return Err("ep_x and ep_y of the exposed pad are above zero".into());
        }
        let coverage = args.0.num("paste_coverage").unwrap_or(65.0);
        if !(coverage > 0.0 && coverage <= 100.0) {
            return Err(format!("paste_coverage is above 0 and at most 100 per cent, not {coverage}"));
        }
        let automatic =
            |side: Nm| u32::try_from(((side + WINDOW_PITCH - 1) / WINDOW_PITCH).min(MAX_PER_SIDE)).unwrap_or(1);
        let windows = (
            args.count("paste_rows", 1, MAX_PER_SIDE)?.unwrap_or_else(|| automatic(y)),
            args.count("paste_columns", 1, MAX_PER_SIDE)?.unwrap_or_else(|| automatic(x)),
        );
        let (via_drill, via_size) = (args.length("via_drill")?, args.length("via_size")?);
        let vias = (rows > 0).then_some((rows, columns));
        if vias.is_some() {
            if via_drill <= 0 || via_drill >= via_size {
                return Err("the via drill is above zero and smaller than via_size".into());
            }
            if via_size > x / Nm::from(columns) || via_size > y / Nm::from(rows) {
                return Err("the thermal vias would overlap or reach past the exposed pad".into());
            }
        }
        Ok(Some(Exposed { size: (x, y), coverage: coverage / 100.0, windows, vias, via_drill, via_size }))
    }

    /// The pad `number` in the middle, its paste windows and its thermal vias.
    fn pads(&self, number: &str) -> Vec<Pad> {
        let (width, height) = self.size;
        let mut land = PadStyle::smd(PadShape::Rect, self.size);
        land.layers = LayerSet::single(LayerId::F_CU);
        land.layers.insert(LayerId::F_MASK);
        let mut pads = vec![land.at(number, Point::ZERO)];

        let (rows, columns) = self.windows;
        let step = (width / Nm::from(columns), height / Nm::from(rows));
        let side = self.coverage.sqrt();
        let window = |step: Nm| (((step as f64 * side / WINDOW_STEP).round() * WINDOW_STEP) as Nm).min(step);
        let paste = PadStyle {
            kind: PadKind::Aperture,
            shape: PadShape::Rect,
            size: (window(step.0), window(step.1)),
            drill: None,
            layers: LayerSet::single(LayerId::F_PASTE),
        };
        pads.extend(pad_grid(&paste, Point::ZERO, (rows as usize, columns as usize), step, |_, _| Some(String::new())));

        if let Some((rows, columns)) = self.vias {
            let mut via = PadStyle::through_hole(PadShape::Circle, (self.via_size, self.via_size), self.via_drill);
            // Covered by the mask on both sides.
            via.layers = LayerSet::all_copper();
            let step = (width / Nm::from(columns), height / Nm::from(rows));
            pads.extend(pad_grid(&via, Point::ZERO, (rows as usize, columns as usize), step, |_, _| {
                Some(number.to_owned())
            }));
        }
        for p in pads.iter_mut().filter(|p| p.kind != PadKind::Aperture) {
            p.fab_property = FabProperty::Heatsink;
        }
        pads
    }
}

/// What a family makes of its parameters.
struct Package {
    /// For the calculator; `dims.pins` counts the places round the package, filled or not.
    dims: PackageDims,
    level: Density,
    /// Which places hold a pin, counter-clockwise from the top left; all of them if empty.
    filled: Vec<bool>,
    /// Width of a tab that takes the whole right side.
    tab: Option<Toleranced>,
    exposed: Option<Exposed>,
}

impl Package {
    fn plain(dims: PackageDims, level: Density) -> Package {
        Package { dims, level, filled: Vec::new(), tab: None, exposed: None }
    }
}

/// The dimensions common to every family; the rest is filled in by the caller.
fn dims(prefix: &str, family: LeadFamily, pins: u32) -> PackageDims {
    let none = Toleranced::new(0, 0);
    PackageDims {
        prefix: prefix.to_owned(),
        family,
        body_x: none,
        body_y: none,
        height: 0,
        lead_span: none,
        terminal_length: none,
        terminal_width: none,
        pins,
        pitch: 0,
        top_bottom: None,
        fabrication_tolerance: None,
        placement_tolerance: None,
    }
}

fn chip(args: &Args) -> Result<Package, String> {
    let prefix = match args.0.text("type") {
        Some("capacitor") => "CAPC",
        Some("inductor") => "INDC",
        _ => "RESC",
    };
    let mut d = dims(prefix, LeadFamily::Chip, 2);
    d.body_x = args.range("length")?;
    d.lead_span = d.body_x;
    d.body_y = args.range("width")?;
    d.terminal_width = d.body_y;
    d.terminal_length = args.range("terminal")?;
    d.height = args.length("height")?;
    Ok(Package::plain(d, args.density()))
}

/// The dimensions of a two-row gull-wing package with `places` pin places. The body length, if
/// not given, is `pitches` pitches plus `excess`, within 0.1 mm.
fn two_rows(args: &Args, prefix: &str, places: u32, (pitches, excess): (u32, Nm)) -> Result<PackageDims, String> {
    let mut d = dims(prefix, LeadFamily::GullWing, places);
    d.pitch = args.length("pitch")?;
    d.lead_span = args.range("span")?;
    d.body_x = args.range("body_width")?;
    let usual = Nm::from(pitches).saturating_mul(d.pitch).saturating_add(excess);
    d.body_y = args.given_range("body_length").unwrap_or_else(|| Toleranced::new(usual - 100_000, usual + 100_000));
    d.terminal_length = args.range("lead_length")?;
    d.terminal_width = args.range("lead_width")?;
    d.height = args.length("height")?;
    Ok(d)
}

fn sot(args: &Args) -> Result<Package, String> {
    let pins = args.pins()?;
    let tab = args.given_range("tab_width");
    let (places, filled) = match (tab, pins) {
        // The leads fill the left side; the tab is the last pin.
        (Some(_), 3..) => {
            let leads = pins - 1;
            (2 * leads, (0..2 * leads).map(|i| i < leads).collect())
        }
        (None, 3) => (6, vec![true, false, true, false, true, false]),
        (None, 5) => (6, vec![true, true, true, true, false, true]),
        (None, 6 | 8) => (pins, Vec::new()),
        _ => return Err(format!("a SOT has 3, 5, 6 or 8 pins, or 3 or more with a tab (tab_width_min), not {pins}")),
    };
    // The body reaches about 0.5 mm past the outer pins of a side.
    let mut package = Package::plain(two_rows(args, "SOT", places, (places / 2 - 1, 1_000_000))?, args.density());
    package.filled = filled;
    package.tab = tab;
    Ok(package)
}

fn small_outline(args: &Args, family: Family) -> Result<Package, String> {
    // The excess gives the JEDEC body length of the family's default pin count.
    let (prefix, excess) = match family {
        Family::Ssop => ("SOP", 700_000),
        Family::Tssop => ("SOP", 450_000),
        _ => ("SOIC", -180_000),
    };
    let pins = args.pins()?;
    if !pins.is_multiple_of(2) {
        return Err(format!("the number of pins is even, not {pins}"));
    }
    Ok(Package::plain(two_rows(args, prefix, pins, (pins / 2, excess))?, args.density()))
}

/// Pins on each of the top and bottom sides of a four-sided part.
fn pins_top(args: &Args, pins: u32) -> Result<u32, String> {
    if let Some(top) = args.count("pins_top", 1, MAX_PINS / 2)? {
        return Ok(top);
    }
    if pins.is_multiple_of(4) {
        Ok(pins / 4)
    } else {
        Err(format!("{pins} pins do not divide over four sides: give pins_top"))
    }
}

fn qfp(args: &Args) -> Result<Package, String> {
    let pins = args.pins()?;
    let mut d = dims("QFP", LeadFamily::GullWing, pins);
    d.pitch = args.length("pitch")?;
    d.body_x = args.range("body_x")?;
    d.body_y = args.given_range("body_y").unwrap_or(d.body_x);
    d.lead_span = args.range("span_x")?;
    let span_y = args.given_range("span_y").unwrap_or(d.lead_span);
    d.top_bottom = Some(SideRows { lead_span: span_y, pins_per_side: pins_top(args, pins)? });
    d.terminal_length = args.range("lead_length")?;
    d.terminal_width = args.range("lead_width")?;
    d.height = args.length("height")?;
    Ok(Package::plain(d, args.density()))
}

/// A QFN or, with pins on two sides only, a DFN.
fn no_lead(args: &Args, family: Family) -> Result<Package, String> {
    let pins = args.pins()?;
    // IPC-7351 calls a DFN a small outline no-lead.
    let prefix = if family == Family::Qfn { "QFN" } else { "SON" };
    let mut d = dims(prefix, LeadFamily::NoLead, pins);
    d.pitch = args.length("pitch")?;
    d.body_x = args.range("body_x")?;
    d.body_y = args.given_range("body_y").unwrap_or(d.body_x);
    d.lead_span = d.body_x;
    if family == Family::Qfn {
        d.top_bottom = Some(SideRows { lead_span: d.body_y, pins_per_side: pins_top(args, pins)? });
    } else if !pins.is_multiple_of(2) {
        return Err(format!("the number of pins is even, not {pins}"));
    }
    d.terminal_length = args.range("lead_length")?;
    d.terminal_width = args.range("lead_width")?;
    d.height = args.length("height")?;
    let mut package = Package::plain(d, args.density());
    package.exposed = Exposed::read(args)?;
    Ok(package)
}

/// The pads round the package, counter-clockwise from pin 1 at the top of the left side.
fn pads(package: &Package, pattern: &LandPattern) -> Result<Vec<Pad>, String> {
    let dims = &package.dims;
    let top = dims.top_bottom.map_or(0, |s| s.pins_per_side);
    let left = (dims.pins - 2 * top) / 2;
    let numbers = |n: u32| vec![String::new(); n as usize];
    let x = &pattern.x;
    let flat = PadStyle::smd(PadShape::Rect, (x.pad_length, x.pad_width));
    let upright = pattern.y.map(|y| (PadStyle::smd(PadShape::Rect, (y.pad_width, y.pad_length)), y.spacing / 2));

    let mut pads = pad_row(&flat, Point::new(-x.spacing / 2, 0), Point::new(0, dims.pitch), &numbers(left));
    if let Some((style, out)) = &upright {
        pads.extend(pad_row(style, Point::new(0, *out), Point::new(dims.pitch, 0), &numbers(top)));
    }
    pads.extend(pad_row(&flat, Point::new(x.spacing / 2, 0), Point::new(0, -dims.pitch), &numbers(left)));
    if let Some((style, out)) = &upright {
        pads.extend(pad_row(style, Point::new(0, -*out), Point::new(-dims.pitch, 0), &numbers(top)));
    }
    if !package.filled.is_empty() {
        let mut filled = package.filled.iter();
        pads.retain(|_| filled.next() == Some(&true));
    }
    if let Some(tab) = package.tab {
        // One wide terminal a side, for the calculator's width of the tab's pad.
        let wide = PackageDims { pins: 2, terminal_width: tab, ..dims.clone() };
        let width = land_pattern(&wide, package.level)?.x.pad_width;
        let style = PadStyle::smd(PadShape::Rect, (x.pad_length, width));
        pads.push(style.at("", Point::new(x.spacing / 2, 0)));
    }
    for (i, p) in pads.iter_mut().enumerate() {
        p.number = (i + 1).to_string();
    }
    Ok(pads)
}

/// The box of width `x` and height `y` about the origin.
fn centred_box(x: Nm, y: Nm) -> Rect {
    Rect { min: Point::new(-x / 2, -y / 2), max: Point::new(x / 2, y / 2) }
}

fn build(package: &Package) -> Result<Footprint, String> {
    let dims = &package.dims;
    let pattern = land_pattern(dims, package.level)?;
    let mut pads = pads(package, &pattern)?;
    let pins = pads.len();

    if let Some(ep) = &package.exposed {
        let past = |size: Nm, inner: Nm| size + 2 * EXPOSED_CLEARANCE > inner;
        let tall = match pattern.y {
            Some(y) => past(ep.size.1, y.inner),
            None => ep.size.1 > dims.body_y.max,
        };
        if past(ep.size.0, pattern.x.inner) || tall {
            return Err("the exposed pad is too large: it reaches the pads or past the body".into());
        }
        pads.extend(ep.pads(&(pins + 1).to_string()));
    }

    // The calculator's name counts places; the part's counts pins, an exposed pad among them.
    let count = pins + usize::from(package.exposed.is_some());
    let name = match (dims.family, pattern.name.rsplit_once('-')) {
        (LeadFamily::GullWing | LeadFamily::NoLead, Some((stem, last))) => {
            let level = last.trim_start_matches(|c: char| c.is_ascii_digit());
            format!("{stem}-{count}{level}")
        }
        _ => pattern.name.clone(),
    };

    // The body, the leads and the pads.
    let mut extent = pads_extent(&pads)
        .union(&centred_box(dims.body_x.max, dims.body_y.max))
        .union(&centred_box(dims.lead_span.max, dims.body_y.max));
    if let Some(s) = dims.top_bottom {
        extent = extent.union(&centred_box(dims.body_x.max, s.lead_span.max));
    }
    let (grid, silk_offset, silk_clearance) = ipc7351::drawing_rules();
    let body = centred_box(dims.body_x.nominal(), dims.body_y.nominal());

    let mut fp = new_footprint(&name)?;
    fp.graphics.push(courtyard(extent, pattern.courtyard_excess, grid));
    fp.graphics.extend(silkscreen_outline(body.inflate(silk_offset), &pads, silk_clearance));
    if dims.family == LeadFamily::Chip {
        // Not polarised: no pin 1 mark and no cut corner.
        let Rect { min, max } = body;
        let outline = vec![min, Point::new(max.x, min.y), max, Point::new(min.x, max.y)];
        fp.graphics.push(super::graphic(GraphicGeom::Poly(outline), LayerId::F_FAB, ASSEMBLY_WIDTH, false));
    } else {
        fp.graphics.push(assembly_outline(body, pads[0].pos));
        fp.graphics.push(pin1_mark(body, &pads[0], &pads, silk_clearance));
    }
    fp.pads = pads;
    fp.attrs.mount = MountType::Smd;
    add_reference_value(&mut fp, courtyard_rect(extent, pattern.courtyard_excess, grid));
    Ok(fp)
}

/// The generator of one family.
struct Smd(Family);

impl Generator for Smd {
    fn id(&self) -> &str {
        match self.0 {
            Family::Chip => "chip",
            Family::Sot => "sot",
            Family::Soic => "soic",
            Family::Ssop => "ssop",
            Family::Tssop => "tssop",
            Family::Qfp => "qfp",
            Family::Qfn => "qfn",
            Family::Dfn => "dfn",
        }
    }

    fn description(&self) -> &str {
        match self.0 {
            Family::Chip => "Chip resistor, capacitor or inductor (IPC-7351)",
            Family::Sot => "SOT small outline transistor, with or without a tab (IPC-7351)",
            Family::Soic => "SOIC small outline integrated circuit (IPC-7351)",
            Family::Ssop => "SSOP shrink small outline package (IPC-7351)",
            Family::Tssop => "TSSOP thin shrink small outline package (IPC-7351)",
            Family::Qfp => "QFP quad flat package (IPC-7351)",
            Family::Qfn => "QFN quad flat no-lead package with an optional exposed pad (IPC-7351)",
            Family::Dfn => "DFN dual flat no-lead package with an optional exposed pad (IPC-7351)",
        }
    }

    fn params(&self) -> Schema {
        let schema = match self.0 {
            Family::Chip => {
                let types = ["resistor", "capacitor", "inductor"];
                let mut s = Schema::new().with(text("type", &types, "resistor", "What the chip is."));
                s = range(s, "length", (1.45, 1.75), "Body length");
                s = range(s, "width", (0.65, 0.95), "Body and terminal width");
                s = range(s, "terminal", (0.15, 0.45), "Length of a terminal");
                s.with(length("height", 0.55, "Largest height."))
            }
            Family::Sot => {
                let s = open_range(TwoRows::of(self.0).schema(), "body_length", "Body length, along the pin rows");
                open_range(s, "tab_width", "Width of a tab that is the last pin")
            }
            Family::Soic | Family::Ssop | Family::Tssop => {
                open_range(TwoRows::of(self.0).schema(), "body_length", "Body length, along the pin rows")
            }
            Family::Qfp => {
                let mut s = Schema::new()
                    .with(int("pins", 48, "Number of pins."))
                    .with(omittable("pins_top", ParamKind::Int, "Pins on the top side (default: a quarter)."))
                    .with(length("pitch", 0.5, "Pin pitch."));
                s = range(s, "span_x", (8.8, 9.2), "Lead span from left to right");
                s = open_range(s, "span_y", "Lead span from top to bottom (default: as span_x)");
                s = range(s, "body_x", (6.8, 7.2), "Body width");
                s = open_range(s, "body_y", "Body height (default: as body_x)");
                s = range(s, "lead_length", (0.45, 0.75), "Length of the lead on the board");
                s = range(s, "lead_width", (0.17, 0.27), "Lead width");
                s.with(length("height", 1.6, "Largest height."))
            }
            Family::Qfn | Family::Dfn => {
                let quad = self.0 == Family::Qfn;
                let mut s = Schema::new().with(int(
                    "pins",
                    if quad { 32 } else { 8 },
                    "Number of pins, without an exposed pad.",
                ));
                if quad {
                    s = s.with(omittable("pins_top", ParamKind::Int, "Pins on the top side (default: a quarter)."));
                }
                s = s.with(length("pitch", if quad { 0.5 } else { 0.65 }, "Pin pitch."));
                let body = if quad { (4.9, 5.1) } else { (2.9, 3.1) };
                s = range(s, "body_x", body, "Body width");
                s = open_range(s, "body_y", "Body height (default: as body_x)");
                s = range(s, "lead_length", (0.3, 0.5), "Length of a terminal");
                s = range(s, "lead_width", if quad { (0.18, 0.3) } else { (0.25, 0.35) }, "Terminal width");
                exposed_params(s.with(length("height", 0.8, "Largest height.")))
            }
        };
        schema.with(text("density", &["most", "nominal", "least"], "nominal", "IPC-7351 density level A, B or C."))
    }

    fn generate(&self, params: &Params) -> Result<Footprint, String> {
        let args = Args(params);
        let package = match self.0 {
            Family::Chip => chip(&args),
            Family::Sot => sot(&args),
            Family::Soic | Family::Ssop | Family::Tssop => small_outline(&args, self.0),
            Family::Qfp => qfp(&args),
            Family::Qfn | Family::Dfn => no_lead(&args, self.0),
        }?;
        build(&package)
    }
}
