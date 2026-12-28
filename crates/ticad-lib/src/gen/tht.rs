//! The through-hole and connector family generators (T3.152, ARCH_LIB_004, REQ_LIB_063): DIP,
//! SIP, pin headers, generic connectors and FPC connectors, and what the array generators
//! ([`super::array`]) share with them.
//!
//! The hole and pad of a through-hole pin come from the lead diameter by the IPC-2222 and
//! IPC-2221 allowances: the hole is the largest lead plus `hole_allowance` (0.25, 0.20 and
//! 0.15 mm at levels A, B and C), the pad that hole plus two `annular_ring` plus `fab_allowance`
//! (0.6, 0.5 and 0.4 mm). The defaults are level B. The values were entered without a copy of the
//! standards at hand.

use std::sync::Arc;

use ticad_model::units::fmt_mm;
use ticad_model::{Footprint, LayerId, LayerSet, Nm, Pad, PadKind, PadShape, Point, Rect, Shape};

use super::ipc7351;
use super::{
    ASSEMBLY_WIDTH, Generator, GeneratorRegistry, PadStyle, Param, ParamKind, ParamValue, Params, Schema,
    add_reference_value, assembly_outline, centred, courtyard, courtyard_rect, mount_from_pads, new_footprint, pads_extent,
    pin1_mark, silkscreen_outline,
};

/// The most pins of a DIP or SIP, or positions of a header or connector.
const MAX_POSITIONS: i64 = 512;
/// The most rows of a pin header.
const MAX_HEADER_ROWS: i64 = 10;
/// The longest length a parameter may give.
const MAX_LENGTH: Nm = 1_000_000_000;
/// The least copper to copper distance left between neighbouring pads.
const PAD_GAP: Nm = 200_000;
/// Holes and pads are rounded up to a multiple of this.
const SIZE_STEP: Nm = 50_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Family {
    Dip,
    Sip,
    PinHeader,
    Connector,
    Fpc,
}

/// Add the through-hole and connector generators to `registry`.
pub(super) fn register(registry: &mut GeneratorRegistry) -> Result<(), String> {
    [Family::Dip, Family::Sip, Family::PinHeader, Family::Connector, Family::Fpc]
        .into_iter()
        .try_for_each(|f| registry.register(Arc::new(Tht(f))))
}

pub(super) fn nm(mm: f64) -> Nm {
    (mm * 1e6).round() as Nm
}

pub(super) fn length(name: &str, mm: f64, doc: &str) -> Param {
    Param::with_default(name, ParamKind::Length, ParamValue::Length(nm(mm))).doc(doc)
}

pub(super) fn int(name: &str, value: i64, doc: &str) -> Param {
    Param::with_default(name, ParamKind::Int, ParamValue::Int(value)).doc(doc)
}

pub(super) fn omittable(name: &str, kind: ParamKind, doc: &str) -> Param {
    Param::omittable(name, kind).doc(doc)
}

/// The count `name`, which is from `from` to `to`.
pub(super) fn count(p: &Params, name: &str, from: i64, to: i64) -> Result<usize, String> {
    let v = p.int(name).ok_or_else(|| format!("parameter '{name}' is missing"))?;
    match usize::try_from(v) {
        Ok(n) if (from..=to).contains(&v) => Ok(n),
        _ => Err(format!("{name} is from {from} to {to}, not {v}")),
    }
}

/// The length `name` if given, else `default`; above zero, or zero too with `zero`.
fn checked(p: &Params, name: &str, default: Option<Nm>, zero: bool) -> Result<Nm, String> {
    let v = p.length(name).or(default).ok_or_else(|| format!("parameter '{name}' is missing"))?;
    if v < Nm::from(!zero) || v > MAX_LENGTH {
        let least = if zero { "zero or more" } else { "above zero" };
        return Err(format!("{name} is {least} and at most 1 m, not {}mm", fmt_mm(v)));
    }
    Ok(v)
}

/// The length `name`, above zero.
pub(super) fn positive(p: &Params, name: &str) -> Result<Nm, String> {
    checked(p, name, None, false)
}

/// The length `name`, above zero, or `default` if left out.
pub(super) fn positive_or(p: &Params, name: &str, default: Nm) -> Result<Nm, String> {
    checked(p, name, Some(default), false)
}

/// The length `name`, zero or more.
pub(super) fn non_negative(p: &Params, name: &str) -> Result<Nm, String> {
    checked(p, name, None, true)
}

/// The lead diameter and the allowances of a through-hole pin.
pub(super) fn lead_params(schema: Schema, lead: Param) -> Schema {
    schema
        .with(lead)
        .with(length("hole_allowance", 0.2, "Hole over the lead diameter (IPC-2222 A 0.25, B 0.2, C 0.15 mm)."))
        .with(length("annular_ring", 0.05, "Least annular ring."))
        .with(length("fab_allowance", 0.5, "Fabrication allowance of the pad (A 0.6, B 0.5, C 0.4 mm)."))
}

fn round_up(v: Nm) -> Nm {
    (v + SIZE_STEP - 1) / SIZE_STEP * SIZE_STEP
}

/// The plated holes and pads of one part.
pub(super) struct Lands {
    drill: Nm,
    /// Across and down.
    size: (Nm, Nm),
}

impl Lands {
    /// The lands of a lead of diameter `lead` at the pitches given (None where a pad has no
    /// neighbour). A pad too wide for its pitch is narrowed, as far as the annular ring allows.
    pub(super) fn read(p: &Params, lead: Nm, pitch_x: Option<Nm>, pitch_y: Option<Nm>) -> Result<Lands, String> {
        let drill = round_up(lead + non_negative(p, "hole_allowance")?);
        let ring = non_negative(p, "annular_ring")?;
        let full = round_up(drill + 2 * ring + non_negative(p, "fab_allowance")?);
        let fit = |pitch: Option<Nm>| pitch.map_or(full, |pitch| full.min(pitch - PAD_GAP));
        let size = (fit(pitch_x), fit(pitch_y));
        if size.0.min(size.1) < drill + 2 * ring {
            return Err(format!(
                "the pads do not fit the pitch: a {}mm hole with its annular ring is too wide",
                fmt_mm(drill)
            ));
        }
        Ok(Lands { drill, size })
    }

    /// The pad `number` at `pos`; pin 1 is square so that it shows on every copper layer.
    pub(super) fn pad(&self, number: &str, pos: Point, first: bool) -> Pad {
        let shape = if first {
            PadShape::Rect
        } else if self.size.0 == self.size.1 {
            PadShape::Circle
        } else {
            PadShape::Oval
        };
        PadStyle::through_hole(shape, self.size, self.drill).at(number, pos)
    }
}

/// The box of width `x` and height `y` about the origin.
pub(super) fn centred_box(x: Nm, y: Nm) -> Rect {
    Rect { min: Point::new(-x / 2, -y / 2), max: Point::new(x / 2, y / 2) }
}

/// The footprint `name` of `pads` round or beside `body`, with its courtyard, silkscreen,
/// assembly outline, pin 1 mark at `pin1` and texts. The courtyard also holds `reach`, what
/// else the part covers ([`Rect::EMPTY`] for nothing).
pub(super) fn drawn(
    name: &str,
    pads: Vec<Pad>,
    body: Rect,
    pin1: &Pad,
    excess: Nm,
    reach: Rect,
) -> Result<Footprint, String> {
    let (grid, silk_offset, silk_clearance) = ipc7351::drawing_rules();
    let mark = pin1_mark(body, pin1, &pads, silk_clearance);
    let mut extent = pads_extent(&pads).union(&body).union(&reach);
    if let ticad_model::GraphicGeom::Simple(Shape::Circle { center, radius }) = mark.geom {
        extent = extent.union(&Rect::from_points(center, center).inflate(radius));
    }
    let mut fp = new_footprint(name)?;
    fp.graphics.push(courtyard(extent, excess, grid));
    fp.graphics.extend(silkscreen_outline(body.inflate(silk_offset), &pads, silk_clearance));
    fp.graphics.push(assembly_outline(body, pin1.pos));
    fp.graphics.push(mark);
    fp.pads = pads;
    mount_from_pads(&mut fp);
    add_reference_value(&mut fp, courtyard_rect(extent, excess, grid));
    Ok(fp)
}

/// The body size `name` if given, else `default`.
fn body(p: &Params, name: &str, default: Nm) -> Result<Nm, String> {
    positive_or(p, name, default.max(SIZE_STEP))
}

fn dip(p: &Params) -> Result<Footprint, String> {
    let pins = count(p, "pins", 2, MAX_POSITIONS)?;
    if !pins.is_multiple_of(2) {
        return Err(format!("the number of pins is even, not {pins}"));
    }
    let half = pins / 2;
    let (pitch, spacing) = (positive(p, "pitch")?, positive(p, "row_spacing")?);
    let lands = Lands::read(p, positive(p, "lead_diameter")?, Some(spacing), (half > 1).then_some(pitch))?;
    // Down the left side and back up the right.
    let pads: Vec<Pad> = (0..pins)
        .map(|i| {
            let pos = if i < half {
                Point::new(-spacing / 2, centred(i, half, pitch))
            } else {
                Point::new(spacing / 2, centred(pins - 1 - i, half, pitch))
            };
            lands.pad(&(i + 1).to_string(), pos, i == 0)
        })
        .collect();
    let outline = centred_box(
        body(p, "body_width", spacing - 1_270_000)?,
        body(p, "body_length", half as Nm * pitch)?,
    );
    let name = format!("DIP-{pins}_W{}mm_P{}mm", fmt_mm(spacing), fmt_mm(pitch));
    let pin1 = pads[0].clone();
    drawn(&name, pads, outline, &pin1, non_negative(p, "courtyard_excess")?, Rect::EMPTY)
}

fn sip(p: &Params) -> Result<Footprint, String> {
    let pins = count(p, "pins", 1, MAX_POSITIONS)?;
    let pitch = positive(p, "pitch")?;
    let lands = Lands::read(p, positive(p, "lead_diameter")?, None, (pins > 1).then_some(pitch))?;
    let pads: Vec<Pad> =
        (0..pins).map(|i| lands.pad(&(i + 1).to_string(), Point::new(0, centred(i, pins, pitch)), i == 0)).collect();
    let outline = centred_box(body(p, "body_width", 2_540_000)?, body(p, "body_length", pins as Nm * pitch)?);
    let name = format!("SIP-{pins}_P{}mm", fmt_mm(pitch));
    let pin1 = pads[0].clone();
    drawn(&name, pads, outline, &pin1, non_negative(p, "courtyard_excess")?, Rect::EMPTY)
}

/// How the pins of rows side by side are numbered.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Numbering {
    /// Across the rows, then down.
    Zigzag,
    /// Down one row, then down the next.
    ByRow,
    /// Down the first row and up the second, as a DIP.
    Circular,
}

/// The pins of `rows` rows of `positions` running downward, centred on the origin, in the order
/// of their numbers.
fn pin_rows(
    lands: &Lands,
    (rows, positions): (usize, usize),
    (row_pitch, pitch): (Nm, Nm),
    numbering: Numbering,
) -> Vec<Pad> {
    (0..rows * positions)
        .map(|n| {
            let (row, i) = match numbering {
                Numbering::Zigzag => (n % rows, n / rows),
                Numbering::ByRow => (n / positions, n % positions),
                Numbering::Circular if n < positions => (0, n),
                Numbering::Circular => (1, 2 * positions - 1 - n),
            };
            let pos = Point::new(centred(row, rows, row_pitch), centred(i, positions, pitch));
            lands.pad(&(n + 1).to_string(), pos, n == 0)
        })
        .collect()
}

fn pin_header(p: &Params) -> Result<Footprint, String> {
    let rows = count(p, "rows", 1, MAX_HEADER_ROWS)?;
    let positions = count(p, "positions", 1, MAX_POSITIONS)?;
    let pitch = positive(p, "pitch")?;
    let row_pitch = positive_or(p, "row_pitch", pitch)?;
    // The diagonal of the square pin usual at the pitch: 0.64, 0.5 and 0.4 mm.
    let usual = match pitch {
        2_500_000.. => 900_000,
        2_000_000.. => 700_000,
        _ => 550_000,
    };
    let lands = Lands::read(
        p,
        positive_or(p, "lead_diameter", usual)?,
        (rows > 1).then_some(row_pitch),
        (positions > 1).then_some(pitch),
    )?;
    let pads = pin_rows(&lands, (rows, positions), (row_pitch, pitch), Numbering::Zigzag);
    let pin1 = pads[0].clone();
    let height = positions as Nm * pitch;
    let angled = p.bool("angled").unwrap_or(false);
    let (outline, tip) = if angled {
        let depth = positive_or(p, "body_depth", pitch)?;
        let offset = positive_or(p, "body_offset", pitch * 3 / 5)?;
        let near = centred(rows - 1, rows, row_pitch) + offset;
        let outline = Rect { min: Point::new(near, -height / 2), max: Point::new(near + depth, height / 2) };
        (outline, outline.max.x + positive(p, "mating_length")?)
    } else {
        let outline = centred_box(rows as Nm * row_pitch, height);
        (outline, outline.max.x)
    };
    let reach = Rect { min: outline.min, max: Point::new(tip, outline.max.y) };
    let way = if angled { "Horizontal" } else { "Vertical" };
    let name = format!("PinHeader_{rows}x{positions:02}_P{}mm_{way}", fmt_mm(pitch));
    let excess = non_negative(p, "courtyard_excess")?;
    let mut fp = drawn(&name, pads, outline, &pin1, excess, reach)?;
    if angled {
        // The mating pins, seen from above.
        for i in 0..positions {
            let y = centred(i, positions, pitch);
            let (a, b) = (Point::new(outline.max.x, y), Point::new(tip, y));
            let geom = ticad_model::GraphicGeom::Simple(Shape::Segment { a, b });
            fp.graphics.push(super::graphic(geom, LayerId::F_FAB, ASSEMBLY_WIDTH, false));
        }
    }
    Ok(fp)
}

fn connector(p: &Params) -> Result<Footprint, String> {
    let rows = count(p, "rows", 1, 2)?;
    let positions = count(p, "positions", 1, MAX_POSITIONS)?;
    let pitch = positive(p, "pitch")?;
    let row_pitch = positive_or(p, "row_pitch", pitch)?;
    let numbering = match p.text("numbering") {
        _ if rows == 1 => Numbering::Zigzag,
        Some("by_row") => Numbering::ByRow,
        Some("circular") => Numbering::Circular,
        _ => Numbering::Zigzag,
    };
    let lands = Lands::read(
        p,
        positive(p, "lead_diameter")?,
        (rows > 1).then_some(row_pitch),
        (positions > 1).then_some(pitch),
    )?;
    let mut pads = pin_rows(&lands, (rows, positions), (row_pitch, pitch), numbering);
    let pin1 = pads[0].clone();
    let span = (positions as Nm - 1) * pitch;
    let mut height = span + 2 * pitch;

    if p.length("mount_drill").is_some() {
        let drill = positive(p, "mount_drill")?;
        let spacing = positive_or(p, "mount_spacing", span + lands.size.1 + drill + 2_000_000)?;
        let hole = PadStyle {
            kind: PadKind::NpThruHole,
            shape: PadShape::Circle,
            size: (drill, drill),
            drill: Some(drill),
            layers: {
                let mut layers = LayerSet::all_copper();
                layers.insert(LayerId::F_MASK);
                layers.insert(LayerId::B_MASK);
                layers
            },
        };
        let pins = pads_extent(&pads).inflate(PAD_GAP);
        for y in [-spacing / 2, spacing / 2] {
            let pad = hole.at("", Point::new(0, y));
            if pads_extent(std::slice::from_ref(&pad)).intersects(&pins) {
                return Err("a mounting hole reaches the pins: make mount_spacing larger".into());
            }
            pads.push(pad);
        }
        height = height.max(spacing + drill + 1_000_000);
    } else if p.length("mount_spacing").is_some() {
        return Err("mounting holes need mount_drill".into());
    }

    let width = (rows as Nm - 1) * row_pitch + lands.size.0 + 2_000_000;
    let outline = centred_box(body(p, "body_width", width)?, body(p, "body_length", height)?);
    let name = format!("Connector_{rows}x{positions:02}_P{}mm", fmt_mm(pitch));
    drawn(&name, pads, outline, &pin1, non_negative(p, "courtyard_excess")?, Rect::EMPTY)
}

fn fpc(p: &Params) -> Result<Footprint, String> {
    let pins = count(p, "pins", 2, MAX_POSITIONS)?;
    let pitch = positive(p, "pitch")?;
    let size = (positive_or(p, "pad_width", pitch * 3 / 5)?, positive(p, "pad_length")?);
    if size.0 >= pitch {
        return Err("the contact pads touch: pad_width is smaller than the pitch".into());
    }
    let mount = (positive(p, "mount_x")?, positive(p, "mount_y")?);
    let gap = positive(p, "mount_gap")?;
    let offset = positive(p, "mount_offset")?;
    let half_span = (pins as Nm - 1) * pitch / 2;
    let (top, bottom) = (-offset / 2, offset - offset / 2);

    let contact = PadStyle::smd(PadShape::Rect, size);
    let mut pads: Vec<Pad> =
        (0..pins).map(|i| contact.at(&(i + 1).to_string(), Point::new(centred(i, pins, pitch), top))).collect();
    let pin1 = pads[0].clone();
    let contacts = pads_extent(&pads).inflate(PAD_GAP / 2);
    let land = PadStyle::smd(PadShape::Rect, mount);
    for x in [-half_span - gap, half_span + gap] {
        let pad = land.at("MP", Point::new(x, bottom));
        if pads_extent(std::slice::from_ref(&pad)).intersects(&contacts) {
            return Err("a mounting pad reaches the contacts: make mount_gap or mount_offset larger".into());
        }
        pads.push(pad);
    }

    let width = body(p, "body_width", 2 * (half_span + gap))?;
    let height = body(p, "body_length", offset + mount.1 / 2 + 500_000)?;
    let outline = Rect { min: Point::new(-width / 2, top), max: Point::new(width / 2, top + height) };
    let name = format!("FPC-{pins}_P{}mm", fmt_mm(pitch));
    drawn(&name, pads, outline, &pin1, non_negative(p, "courtyard_excess")?, Rect::EMPTY)
}

/// The generator of one family.
struct Tht(Family);

impl Generator for Tht {
    fn id(&self) -> &str {
        match self.0 {
            Family::Dip => "dip",
            Family::Sip => "sip",
            Family::PinHeader => "pin_header",
            Family::Connector => "connector",
            Family::Fpc => "fpc",
        }
    }

    fn description(&self) -> &str {
        match self.0 {
            Family::Dip => "DIP dual in-line through-hole package",
            Family::Sip => "SIP single in-line through-hole package",
            Family::PinHeader => "Pin header, straight or angled",
            Family::Connector => "Generic single-row or two-row through-hole connector",
            Family::Fpc => "FPC connector with surface-mount contacts and mounting pads",
        }
    }

    fn params(&self) -> Schema {
        let size = |name: &str, default: &str| {
            omittable(name, ParamKind::Length, &format!("Size of the body (default: {default})."))
        };
        let excess = |mm: f64| length("courtyard_excess", mm, "Courtyard distance round the part.");
        let lead = |mm: f64| length("lead_diameter", mm, "Largest lead diameter (the diagonal of a square lead).");
        match self.0 {
            Family::Dip => {
                let s = Schema::new()
                    .with(int("pins", 8, "Number of pins."))
                    .with(length("pitch", 2.54, "Pin pitch."))
                    .with(length("row_spacing", 7.62, "Distance between the two pin rows."));
                lead_params(s, lead(0.6))
                    .with(size("body_width", "row spacing less 1.27 mm"))
                    .with(size("body_length", "half the pins times the pitch"))
                    .with(excess(0.25))
            }
            Family::Sip => {
                let s = Schema::new().with(int("pins", 4, "Number of pins.")).with(length("pitch", 2.54, "Pin pitch."));
                lead_params(s, lead(0.6))
                    .with(size("body_width", "2.54 mm"))
                    .with(size("body_length", "the pins times the pitch"))
                    .with(excess(0.25))
            }
            Family::PinHeader => {
                let s = Schema::new()
                    .with(int("rows", 1, "Number of rows of pins."))
                    .with(int("positions", 5, "Pins in each row."))
                    .with(length("pitch", 2.54, "Pin pitch along a row."))
                    .with(omittable("row_pitch", ParamKind::Length, "Distance between rows (default: the pitch)."));
                let lead = omittable(
                    "lead_diameter",
                    ParamKind::Length,
                    "Diagonal of the pin (default 0.9 mm from 2.5 mm pitch, 0.7 from 2 mm, else 0.55).",
                );
                lead_params(s, lead)
                    .with(
                        Param::with_default("angled", ParamKind::Bool, ParamValue::Bool(false))
                            .doc("Right-angle pins, mating to the right."),
                    )
                    .with(omittable("body_depth", ParamKind::Length, "Angled body depth (default: the pitch)."))
                    .with(omittable(
                        "body_offset",
                        ParamKind::Length,
                        "From the last row to the angled body (default: 0.6 pitch).",
                    ))
                    .with(length("mating_length", 6.0, "Length of the angled pins past the body."))
                    .with(excess(0.5))
            }
            Family::Connector => {
                let s = Schema::new()
                    .with(int("rows", 1, "Number of rows of pins, 1 or 2."))
                    .with(int("positions", 10, "Pins in each row."))
                    .with(length("pitch", 2.54, "Pin pitch along a row."))
                    .with(omittable("row_pitch", ParamKind::Length, "Distance between rows (default: the pitch)."))
                    .with(
                        Param::with_default("numbering", ParamKind::Text, ParamValue::Text("zigzag".into()))
                            .choices(["zigzag", "by_row", "circular"])
                            .doc("Numbering of two rows."),
                    );
                lead_params(s, lead(1.0))
                    .with(size("body_width", "from the pads"))
                    .with(size("body_length", "from the pins and mounting holes"))
                    .with(omittable(
                        "mount_drill",
                        ParamKind::Length,
                        "Drill of a mounting hole at each end; left out, there are none.",
                    ))
                    .with(omittable("mount_spacing", ParamKind::Length, "Distance between the mounting holes."))
                    .with(excess(0.5))
            }
            Family::Fpc => Schema::new()
                .with(int("pins", 10, "Number of contacts."))
                .with(length("pitch", 0.5, "Contact pitch."))
                .with(omittable("pad_width", ParamKind::Length, "Contact pad width (default: 0.6 pitch)."))
                .with(length("pad_length", 1.3, "Contact pad length."))
                .with(length("mount_x", 1.8, "Width of a mounting pad."))
                .with(length("mount_y", 2.2, "Height of a mounting pad."))
                .with(length("mount_gap", 1.9, "From the outer contact across to a mounting pad's centre."))
                .with(length("mount_offset", 2.75, "From the contacts down to the mounting pad centres."))
                .with(size("body_width", "to the mounting pad centres"))
                .with(size("body_length", "past the mounting pads"))
                .with(excess(0.5)),
        }
    }

    fn generate(&self, params: &Params) -> Result<Footprint, String> {
        match self.0 {
            Family::Dip => dip(params),
            Family::Sip => sip(params),
            Family::PinHeader => pin_header(params),
            Family::Connector => connector(params),
            Family::Fpc => fpc(params),
        }
    }
}
