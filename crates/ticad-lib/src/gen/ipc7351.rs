//! The IPC-7351 land pattern calculator (T3.097, ARCH_LIB_004, REQ_LIB_062).
//!
//! All functions are pure. From the package dimensions, for each pair of opposite sides:
//!
//! - `Z = Lmin + 2 toe + rss(CL, F, P)`, the outer span of the pads,
//! - `G = Smax - 2 heel - rss(CS, F, P)`, their inner span,
//! - `X = Wmin + 2 side + rss(CW, F, P)`, the pad width,
//!
//! with L the lead span, W the terminal width, F and P the fabrication and placement tolerances
//! and `rss` the root sum of squares. The distance between the heels is `S = L - 2 T` (T the
//! terminal length); its tolerance is taken as `CS = rss(CL, CT, CT)`, about the middle of the
//! worst-case range of S. Z, G and X are each rounded to the nearest multiple of the data file's
//! `round_off`. The fillet goals are data: `data/ipc7351_goals.toml`.
//!
//! A footprint is at the origin on the front side, pin 1 at the top of the left side and the pins
//! counted counter-clockwise. The drawing here is minimal; the family generators use the shared
//! helpers instead.

use std::sync::OnceLock;

use serde::Deserialize;
use ticad_model::footprint::{Field, FieldStyle, MountType};
use ticad_model::{Footprint, Graphic, GraphicGeom, LayerId, NetId, Nm, Pad, PadShape, Point, Rect, Shape};

use super::{PadStyle, ASSEMBLY_WIDTH, COURTYARD_WIDTH, SILK_WIDTH};

/// The density level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Density {
    /// Level A: most material.
    Most,
    /// Level B.
    Nominal,
    /// Level C: least material.
    Least,
}

/// The shape of the terminals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeadFamily {
    GullWing,
    /// Rectangular end caps of a two-terminal chip.
    Chip,
    /// Flat terminals under the body (QFN, DFN, SON).
    NoLead,
}

/// A dimension with its tolerance, as its smallest and largest value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Toleranced {
    pub min: Nm,
    pub max: Nm,
}

impl Toleranced {
    pub fn new(min: Nm, max: Nm) -> Toleranced {
        Toleranced { min, max }
    }

    pub fn nominal(self) -> Nm {
        (self.min + self.max) / 2
    }

    fn range(self) -> f64 {
        (self.max - self.min) as f64
    }
}

/// The top and bottom sides of a package with terminals on all four.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SideRows {
    /// Toe to toe, from top to bottom.
    pub lead_span: Toleranced,
    /// Pins on the top side, and as many on the bottom.
    pub pins_per_side: u32,
}

/// The dimensions of a package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageDims {
    /// Start of the land pattern name: SOIC, SOP, QFP, QFN, DFN, RESC, CAPC, ...
    pub prefix: String,
    pub family: LeadFamily,
    /// Body size from left to right; the length of a chip.
    pub body_x: Toleranced,
    /// Body size from top to bottom.
    pub body_y: Toleranced,
    /// Largest height, for the name.
    pub height: Nm,
    /// Toe to toe, from the left terminals to the right ones. For a chip or a no-lead package
    /// this is the body size in that direction.
    pub lead_span: Toleranced,
    /// Length of the terminal along the lead.
    pub terminal_length: Toleranced,
    pub terminal_width: Toleranced,
    /// All the pins.
    pub pins: u32,
    /// Between neighbouring pins on a side; not used with one pin on a side.
    pub pitch: Nm,
    /// Some pins are on the top and bottom sides.
    pub top_bottom: Option<SideRows>,
    /// F; the data file's value if not given.
    pub fabrication_tolerance: Option<Nm>,
    /// P; the data file's value if not given.
    pub placement_tolerance: Option<Nm>,
}

/// The fillet goals and courtyard excess of one family at one density level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilletGoals {
    pub toe: Nm,
    pub heel: Nm,
    pub side: Nm,
    pub courtyard: Nm,
    /// The table they come from.
    pub source: &'static str,
}

/// The pads of two opposite sides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PadPair {
    /// Z.
    pub outer: Nm,
    /// G.
    pub inner: Nm,
    pub pad_length: Nm,
    /// X.
    pub pad_width: Nm,
    /// Between the centres of the pads of the two sides.
    pub spacing: Nm,
}

/// The result of the calculation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LandPattern {
    /// The left and right sides.
    pub x: PadPair,
    /// The top and bottom sides.
    pub y: Option<PadPair>,
    pub courtyard_excess: Nm,
    /// The standard land pattern name, e.g. `SOIC127P600X175-8N`.
    pub name: String,
}

#[derive(Deserialize)]
struct Goals {
    fabrication_tolerance: f64,
    placement_tolerance: f64,
    round_off: f64,
    courtyard_grid: f64,
    silk_offset: f64,
    silk_clearance: f64,
    fine_pitch_max: f64,
    chip_small_below: f64,
    gull_wing: Table,
    gull_wing_fine_pitch: Table,
    chip: Table,
    chip_small: Table,
    no_lead: Table,
}

#[derive(Deserialize)]
struct Table {
    source: String,
    most: Level,
    nominal: Level,
    least: Level,
}

#[derive(Deserialize)]
struct Level {
    toe: f64,
    heel: f64,
    side: f64,
    courtyard: f64,
}

fn data() -> &'static Goals {
    static DATA: OnceLock<Goals> = OnceLock::new();
    DATA.get_or_init(|| {
        toml::from_str(include_str!("../../data/ipc7351_goals.toml")).expect("the built-in IPC-7351 goals parse")
    })
}

fn nm(mm: f64) -> Nm {
    (mm * 1e6).round() as Nm
}

/// The courtyard grid, and the silkscreen's distance outside the body and from the pads.
pub(super) fn drawing_rules() -> (Nm, Nm, Nm) {
    let data = data();
    (nm(data.courtyard_grid), nm(data.silk_offset), nm(data.silk_clearance))
}

/// Check the dimensions that do not depend on the density level.
fn check(dims: &PackageDims) -> Result<(), String> {
    if dims.prefix.is_empty() || !dims.prefix.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(format!("name prefix '{}' is letters, digits and '_'", dims.prefix));
    }
    let named = [
        ("body x", Some(dims.body_x)),
        ("body y", Some(dims.body_y)),
        ("lead span", Some(dims.lead_span)),
        ("top to bottom lead span", dims.top_bottom.map(|s| s.lead_span)),
        ("terminal length", Some(dims.terminal_length)),
        ("terminal width", Some(dims.terminal_width)),
    ];
    for (name, d) in named {
        if d.is_some_and(|d| d.min <= 0 || d.max < d.min) {
            return Err(format!("{name}: the smallest value is above zero and not above the largest"));
        }
    }
    if dims.height <= 0 {
        return Err("height is above zero".into());
    }
    if dims.fabrication_tolerance.is_some_and(|t| t < 0) || dims.placement_tolerance.is_some_and(|t| t < 0) {
        return Err("a fabrication or placement tolerance is not negative".into());
    }
    let pins_fit = match (dims.family, dims.top_bottom) {
        (LeadFamily::Chip, None) => dims.pins == 2,
        (LeadFamily::Chip, Some(_)) => false,
        (_, None) => dims.pins >= 2 && dims.pins.is_multiple_of(2),
        (_, Some(s)) => {
            let across = 2 * u64::from(s.pins_per_side);
            let pins = u64::from(dims.pins);
            s.pins_per_side >= 1 && pins >= across + 2 && (pins - across).is_multiple_of(2)
        }
    };
    if !pins_fit {
        return Err(format!("{} pins do not fit the sides of this package", dims.pins));
    }
    Ok(())
}

/// Pins on the left side (and on the right), and on the top (and bottom).
fn per_side(dims: &PackageDims) -> (u32, u32) {
    let top = dims.top_bottom.map_or(0, |s| s.pins_per_side);
    ((dims.pins - 2 * top) / 2, top)
}

/// The goals that apply to `dims` at `level`.
pub fn fillet_goals(dims: &PackageDims, level: Density) -> Result<FilletGoals, String> {
    check(dims)?;
    let data = data();
    let table = match dims.family {
        LeadFamily::GullWing if dims.pitch <= nm(data.fine_pitch_max) && dims.pins > 2 => &data.gull_wing_fine_pitch,
        LeadFamily::GullWing => &data.gull_wing,
        LeadFamily::Chip if dims.body_x.nominal() < nm(data.chip_small_below) => &data.chip_small,
        LeadFamily::Chip => &data.chip,
        LeadFamily::NoLead => &data.no_lead,
    };
    let g = match level {
        Density::Most => &table.most,
        Density::Nominal => &table.nominal,
        Density::Least => &table.least,
    };
    Ok(FilletGoals { toe: nm(g.toe), heel: nm(g.heel), side: nm(g.side), courtyard: nm(g.courtyard), source: &table.source })
}

fn rss(a: f64, b: f64, c: f64) -> f64 {
    (a * a + b * b + c * c).sqrt()
}

fn round_to(value: f64, step: Nm) -> Nm {
    (value / step as f64 + 0.5).floor() as Nm * step
}

/// Z, G and X for the two sides that are `span` apart.
fn pad_pair(dims: &PackageDims, goals: &FilletGoals, span: Toleranced) -> Result<PadPair, String> {
    let data = data();
    let f = dims.fabrication_tolerance.unwrap_or(nm(data.fabrication_tolerance)) as f64;
    let p = dims.placement_tolerance.unwrap_or(nm(data.placement_tolerance)) as f64;
    let (length, width) = (dims.terminal_length, dims.terminal_width);

    let s_middle = (span.min + span.max - 2 * (length.min + length.max)) as f64 / 2.0;
    let cs = rss(span.range(), length.range(), length.range());
    let z = span.min as f64 + 2.0 * goals.toe as f64 + rss(span.range(), f, p);
    let g = s_middle + cs / 2.0 - 2.0 * goals.heel as f64 - rss(cs, f, p);
    let x = width.min as f64 + 2.0 * goals.side as f64 + rss(width.range(), f, p);

    let step = nm(data.round_off);
    let (outer, inner, pad_width) = (round_to(z, step), round_to(g, step), round_to(x, step));
    if inner <= 0 {
        return Err("the pads of opposite sides would overlap: check the lead span and terminal length".into());
    }
    if outer <= inner || pad_width <= 0 {
        return Err("the terminal is too small for a pad".into());
    }
    Ok(PadPair { outer, inner, pad_length: (outer - inner) / 2, pad_width, spacing: (outer + inner) / 2 })
}

/// The offset from the middle of a side to the first of its `n` pins.
fn first_pin(n: u32, pitch: Nm) -> Nm {
    (Nm::from(n) - 1) * pitch / 2
}

/// Calculate the land pattern of `dims` at `level`.
pub fn land_pattern(dims: &PackageDims, level: Density) -> Result<LandPattern, String> {
    let goals = fillet_goals(dims, level)?;
    let x = pad_pair(dims, &goals, dims.lead_span)?;
    let y = dims.top_bottom.map(|s| pad_pair(dims, &goals, s.lead_span)).transpose()?;
    let (left, top) = per_side(dims);
    if (left > 1 || top > 1) && x.pad_width >= dims.pitch {
        return Err(format!("the pads of neighbouring pins would overlap at a pitch of {} nm", dims.pitch));
    }
    // The corner pads of two sides.
    if let Some(y) = y {
        let reach = |n| first_pin(n, dims.pitch) + x.pad_width / 2;
        if reach(top) >= x.inner / 2 && reach(left) >= y.inner / 2 {
            return Err("the corner pads would overlap".into());
        }
    }
    Ok(LandPattern { x, y, courtyard_excess: goals.courtyard, name: pattern_name(dims, level) })
}

/// `nm` in units of `unit` nm, to the nearest.
fn in_units(value: Nm, unit: Nm) -> Nm {
    (value + unit / 2) / unit
}

/// The IPC-7351 land pattern name from the nominal dimensions (the largest height).
fn pattern_name(dims: &PackageDims, level: Density) -> String {
    let level = match level {
        Density::Most => 'M',
        Density::Nominal => 'N',
        Density::Least => 'L',
    };
    let hundredths = |v| in_units(v, 10_000);
    let (prefix, height) = (&dims.prefix, hundredths(dims.height));
    let pitch = hundredths(dims.pitch);
    let pins = dims.pins;
    match dims.family {
        // Body length and width in tenths of a millimetre.
        LeadFamily::Chip => {
            let (l, w) = (in_units(dims.body_x.nominal(), 100_000), in_units(dims.body_y.nominal(), 100_000));
            format!("{prefix}{l:02}{w:02}X{height}{level}")
        }
        LeadFamily::NoLead => {
            let (x, y) = (hundredths(dims.body_x.nominal()), hundredths(dims.body_y.nominal()));
            format!("{prefix}{pitch}P{x}X{y}X{height}-{pins}{level}")
        }
        LeadFamily::GullWing => {
            let span = hundredths(dims.lead_span.nominal());
            let span = match dims.top_bottom {
                Some(s) => format!("{span}X{}", hundredths(s.lead_span.nominal())),
                None => span.to_string(),
            };
            format!("{prefix}{pitch}P{span}X{height}-{pins}{level}")
        }
    }
}

/// The pads, pin 1 first and counter-clockwise: down the left, along the bottom, up the right and
/// back along the top.
fn pads(dims: &PackageDims, pattern: &LandPattern) -> Vec<Pad> {
    let (left, top) = per_side(dims);
    let x = &pattern.x;
    let along = |i: u32, n: u32| Nm::from(i) * dims.pitch - first_pin(n, dims.pitch);
    let mut places = Vec::new();
    let flat = (x.pad_length, x.pad_width);
    places.extend((0..left).map(|i| (Point::new(-x.spacing / 2, along(i, left)), flat)));
    let upright = pattern.y.map(|y| ((y.pad_width, y.pad_length), y.spacing / 2));
    if let Some((size, out)) = upright {
        places.extend((0..top).map(|i| (Point::new(along(i, top), out), size)));
    }
    places.extend((0..left).map(|i| (Point::new(x.spacing / 2, -along(i, left)), flat)));
    if let Some((size, out)) = upright {
        places.extend((0..top).map(|i| (Point::new(-along(i, top), -out), size)));
    }
    places
        .into_iter()
        .enumerate()
        .map(|(i, (pos, size))| PadStyle::smd(PadShape::Rect, size).at(&(i + 1).to_string(), pos))
        .collect()
}

/// The box of width `w` and height `h` about the origin.
fn centred_box(w: Nm, h: Nm) -> Rect {
    Rect { min: Point::new(-w / 2, -h / 2), max: Point::new(w / 2, h / 2) }
}

fn graphic(geom: GraphicGeom, layer: LayerId, width: Nm, filled: bool) -> Graphic {
    Graphic { geom, layer, width, filled, net: NetId(0), uuid: String::new() }
}

/// The body, the leads and the pads, grown by the excess and rounded outward to the grid.
fn courtyard(dims: &PackageDims, pads: &[Pad], excess: Nm) -> Rect {
    let body = centred_box(dims.body_x.max, dims.body_y.max);
    let mut all = body.union(&centred_box(dims.lead_span.max, dims.body_y.max));
    if let Some(s) = dims.top_bottom {
        all = all.union(&centred_box(dims.body_x.max, s.lead_span.max));
    }
    for p in pads {
        let half = Point::new(p.size.0 / 2, p.size.1 / 2);
        all = all.union(&Rect::from_points(p.pos - half, p.pos + half));
    }
    let r = all.inflate(excess);
    let grid = nm(data().courtyard_grid);
    let down = |v: Nm| v.div_euclid(grid) * grid;
    let up = |v: Nm| -down(-v);
    Rect { min: Point::new(down(r.min.x), down(r.min.y)), max: Point::new(up(r.max.x), up(r.max.y)) }
}

/// The parts of `from..to` outside every one of the `blocked` ranges.
fn gaps(from: Nm, to: Nm, mut blocked: Vec<(Nm, Nm)>) -> Vec<(Nm, Nm)> {
    blocked.sort_unstable();
    let mut parts = Vec::new();
    let mut at = from;
    for (lo, hi) in blocked.into_iter().chain([(to, to)]) {
        if lo.min(to) > at {
            parts.push((at, lo.min(to)));
        }
        at = at.max(hi);
    }
    parts
}

/// The lines of the rectangle `outline`, cut clear of the pads. A small chip may have no room
/// for any.
fn silk_lines(outline: Rect, pads: &[Pad]) -> Vec<Graphic> {
    let distance = nm(data().silk_clearance) + SILK_WIDTH / 2;
    let keep_out: Vec<Rect> = pads
        .iter()
        .map(|p| {
            let half = Point::new(p.size.0 / 2, p.size.1 / 2);
            Rect::from_points(p.pos - half, p.pos + half).inflate(distance)
        })
        .collect();
    let Rect { min, max } = outline;
    let mut lines = Vec::new();
    for y in [min.y, max.y] {
        let blocked = keep_out.iter().filter(|r| y > r.min.y && y < r.max.y).map(|r| (r.min.x, r.max.x)).collect();
        lines.extend(gaps(min.x, max.x, blocked).into_iter().map(|(a, b)| (Point::new(a, y), Point::new(b, y))));
    }
    for x in [min.x, max.x] {
        let blocked = keep_out.iter().filter(|r| x > r.min.x && x < r.max.x).map(|r| (r.min.y, r.max.y)).collect();
        lines.extend(gaps(min.y, max.y, blocked).into_iter().map(|(a, b)| (Point::new(x, a), Point::new(x, b))));
    }
    lines
        .into_iter()
        .filter(|(a, b)| (b.x - a.x) + (b.y - a.y) >= SILK_WIDTH)
        .map(|(a, b)| graphic(GraphicGeom::Simple(Shape::Segment { a, b }), LayerId::F_SILKS, SILK_WIDTH, false))
        .collect()
}

/// The silkscreen dot above pin 1, outside the silkscreen outline.
fn pin1_dot(pin1: &Pad, outline: Rect) -> Graphic {
    let radius = SILK_WIDTH;
    let x = pin1.pos.x.min(outline.min.x - radius - SILK_WIDTH);
    let y = pin1.pos.y - pin1.size.1 / 2 - nm(data().silk_clearance) - radius - SILK_WIDTH / 2;
    let shape = Shape::Circle { center: Point::new(x, y), radius };
    graphic(GraphicGeom::Simple(shape), LayerId::F_SILKS, SILK_WIDTH, true)
}

/// The body on the assembly layer, with the pin 1 (top left) corner cut off if `marked`.
fn assembly(body: Rect, marked: bool) -> Graphic {
    let Rect { min, max } = body;
    let cut = (body.width().min(body.height()) / 4).min(1_000_000);
    let mut points = if marked {
        vec![Point::new(min.x, min.y + cut), Point::new(min.x + cut, min.y)]
    } else {
        vec![min]
    };
    points.extend([Point::new(max.x, min.y), max, Point::new(min.x, max.y)]);
    graphic(GraphicGeom::Poly(points), LayerId::F_FAB, ASSEMBLY_WIDTH, false)
}

fn text_field(name: &str, text: &str, layer: LayerId, y: Nm) -> Field {
    Field {
        name: name.to_owned(),
        text: text.to_owned(),
        layer,
        position: Point::new(0, y),
        size: (1_000_000, 1_000_000),
        style: FieldStyle::default(),
        visible: true,
    }
}

/// The footprint of `dims` at `level`: pads, courtyard, silkscreen, assembly outline, the
/// Reference and Value texts, named by the land pattern name.
pub fn ipc_footprint(dims: &PackageDims, level: Density) -> Result<Footprint, String> {
    let pattern = land_pattern(dims, level)?;
    let name = &pattern.name;
    // The prefix is checked, so the name needs no escaping.
    let source = format!("(footprint \"{name}\" (layer \"F.Cu\"))");
    let (mut fp, _) = ticad_model::read::read_footprint_file(&source).map_err(|e| e.to_string())?;
    fp.lib_id = name.clone();
    fp.reference = "REF**".to_owned();
    fp.value = name.clone();
    fp.attrs.mount = MountType::Smd;
    fp.pads = pads(dims, &pattern);

    let court = courtyard(dims, &fp.pads, pattern.courtyard_excess);
    let court_shape = Shape::Rect { a: court.min, b: court.max };
    fp.graphics.push(graphic(GraphicGeom::Simple(court_shape), LayerId::F_CRTYD, COURTYARD_WIDTH, false));
    let body = centred_box(dims.body_x.nominal(), dims.body_y.nominal());
    let outline = body.inflate(nm(data().silk_offset));
    fp.graphics.extend(silk_lines(outline, &fp.pads));
    let polarised = dims.family != LeadFamily::Chip;
    if polarised {
        let dot = pin1_dot(&fp.pads[0], outline);
        fp.graphics.push(dot);
    }
    fp.graphics.push(assembly(body, polarised));

    fp.fields.retain(|f| !f.is_fixed());
    fp.fields.insert(0, text_field("Reference", &fp.reference, LayerId::F_SILKS, court.min.y - 1_000_000));
    fp.fields.insert(1, text_field("Value", &fp.value, LayerId::F_FAB, court.max.y + 1_000_000));
    Ok(fp)
}
