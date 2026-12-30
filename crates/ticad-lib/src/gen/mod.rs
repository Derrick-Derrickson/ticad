//! Footprint generators (ARCH_LIB_004, T3.096): the [`Generator`] trait, its parameter [`Schema`],
//! the [`GeneratorRegistry`] and the drawing helpers every generator shares.
//!
//! A [`Param`] holds what a command parameter holds (name, type, default, choices, text), so the
//! command layer turns a schema into the parameter specs the palette and forms render. A
//! generator builds a footprint at the origin, unrotated, on the front side, named by its
//! `lib_id`. The helpers are pure and give items without uuids, so the same parameters give the
//! same file.

mod array;
pub mod ipc7351;
mod smd;
mod tht;
mod touch;

/// The row letters of a ball grid, for whatever else numbers pads that way.
pub use array::row_letters;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ticad_model::footprint::{Field, FieldStyle, MountType};
use ticad_model::geom::pad_bbox;
use ticad_model::pad::{FabProperty, MaskPaste};
use ticad_model::padstack::Padstack;
use ticad_model::{
    Drill, Footprint, Graphic, GraphicGeom, LayerId, LayerSet, NetId, Nm, Pad, PadKind, PadShape, Point, Rect, Shape,
    UnusedLayers,
};
use ticad_sexpr::Sexpr;

use crate::library::LibError;
use crate::ops;
use crate::pretty::{self, PrettyLibrary};

/// Parameter names a schema may not use: `lib.generate` takes these itself.
pub const RESERVED_PARAMS: [&str; 4] = ["id", "params", "to", "overwrite"];

/// Courtyard line width.
pub const COURTYARD_WIDTH: Nm = 50_000;
/// Silkscreen line width.
pub const SILK_WIDTH: Nm = 120_000;
/// Assembly (fabrication layer) line width.
pub const ASSEMBLY_WIDTH: Nm = 100_000;

/// The type of a generator parameter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamKind {
    Text,
    Int,
    Num,
    Bool,
    /// Nanometres.
    Length,
    /// Degrees.
    Angle,
    /// Comma-separated text values, held as text.
    TextList,
    /// Comma-separated numbers in mm, held as text.
    NumList,
    /// Whitespace-separated `x,y` points in mm, held as text.
    PointList,
}

impl ParamKind {
    pub fn name(self) -> &'static str {
        match self {
            ParamKind::Text => "text",
            ParamKind::Int => "int",
            ParamKind::Num => "number",
            ParamKind::Bool => "bool",
            ParamKind::Length => "length",
            ParamKind::Angle => "angle",
            ParamKind::TextList => "list of text",
            ParamKind::NumList => "list of numbers",
            ParamKind::PointList => "list of points",
        }
    }
}

/// The value of a generator parameter.
#[derive(Clone, Debug, PartialEq)]
pub enum ParamValue {
    Text(String),
    Int(i64),
    Num(f64),
    Bool(bool),
    Length(Nm),
    Angle(f64),
}

/// One declared parameter. With neither a default nor `optional` it is required.
#[derive(Clone, Debug, PartialEq)]
pub struct Param {
    pub name: String,
    pub kind: ParamKind,
    pub default: Option<ParamValue>,
    /// May be left out although it has no default: it is then absent from the [`Params`].
    pub optional: bool,
    pub doc: String,
    /// Allowed values of a text parameter; empty for any.
    pub choices: Vec<String>,
}

impl Param {
    fn make(name: &str, kind: ParamKind, default: Option<ParamValue>, optional: bool) -> Param {
        Param { name: name.into(), kind, default, optional, doc: String::new(), choices: Vec::new() }
    }
    pub fn required(name: &str, kind: ParamKind) -> Param {
        Param::make(name, kind, None, false)
    }
    pub fn with_default(name: &str, kind: ParamKind, default: ParamValue) -> Param {
        Param::make(name, kind, Some(default), false)
    }
    pub fn omittable(name: &str, kind: ParamKind) -> Param {
        Param::make(name, kind, None, true)
    }
    pub fn doc(mut self, doc: &str) -> Param {
        self.doc = doc.into();
        self
    }
    pub fn choices<I: IntoIterator<Item = S>, S: Into<String>>(mut self, choices: I) -> Param {
        self.choices = choices.into_iter().map(Into::into).collect();
        self
    }

    /// `value` as this parameter's type; an integer is also a number or an angle.
    fn typed(&self, value: &ParamValue) -> Result<ParamValue, String> {
        use ParamKind as K;
        use ParamValue as V;
        let typed = match (self.kind, value) {
            (K::Text | K::TextList | K::NumList | K::PointList, V::Text(t)) => {
                if !self.choices.is_empty() && !self.choices.contains(t) {
                    return Err(format!("parameter '{}' is one of {}, not '{t}'", self.name, self.choices.join(", ")));
                }
                value.clone()
            }
            (K::Int, V::Int(_)) | (K::Num, V::Num(_)) | (K::Bool, V::Bool(_)) => value.clone(),
            (K::Length, V::Length(_)) | (K::Angle, V::Angle(_)) => value.clone(),
            (K::Num, V::Int(i)) => V::Num(*i as f64),
            (K::Angle, V::Int(i)) => V::Angle(*i as f64),
            (K::Angle, V::Num(n)) => V::Angle(*n),
            _ => return Err(format!("parameter '{}' expects {}", self.name, self.kind.name())),
        };
        Ok(typed)
    }
}

/// The parameters of a generator, in the order a form shows them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Schema {
    pub params: Vec<Param>,
}

impl Schema {
    pub fn new() -> Schema {
        Schema::default()
    }

    pub fn with(mut self, param: Param) -> Schema {
        self.params.push(param);
        self
    }

    /// Check `given` against the schema and fill in the defaults.
    pub fn resolve(&self, given: &Params) -> Result<Params, String> {
        if let Some(name) = given.0.keys().find(|n| !self.params.iter().any(|p| &p.name == *n)) {
            let known: Vec<&str> = self.params.iter().map(|p| p.name.as_str()).collect();
            let known = if known.is_empty() { "none".to_owned() } else { known.join(", ") };
            return Err(format!("unknown parameter '{name}' (known: {known})"));
        }
        let mut out = Params::new();
        for p in &self.params {
            match given.0.get(&p.name).or(p.default.as_ref()) {
                Some(v) => out = out.with(&p.name, p.typed(v)?),
                None if p.optional => {}
                None => return Err(format!("missing required parameter '{}' ({})", p.name, p.kind.name())),
            }
        }
        Ok(out)
    }
}

/// Named parameter values of one generator run.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Params(pub BTreeMap<String, ParamValue>);

impl Params {
    pub fn new() -> Params {
        Params::default()
    }
    pub fn with(mut self, name: &str, value: ParamValue) -> Params {
        self.0.insert(name.to_owned(), value);
        self
    }
    pub fn text(&self, name: &str) -> Option<&str> {
        match self.0.get(name)? {
            ParamValue::Text(v) => Some(v),
            _ => None,
        }
    }
    pub fn int(&self, name: &str) -> Option<i64> {
        match self.0.get(name)? {
            ParamValue::Int(v) => Some(*v),
            _ => None,
        }
    }
    pub fn num(&self, name: &str) -> Option<f64> {
        match self.0.get(name)? {
            ParamValue::Num(v) => Some(*v),
            _ => None,
        }
    }
    pub fn bool(&self, name: &str) -> Option<bool> {
        match self.0.get(name)? {
            ParamValue::Bool(v) => Some(*v),
            _ => None,
        }
    }
    pub fn length(&self, name: &str) -> Option<Nm> {
        match self.0.get(name)? {
            ParamValue::Length(v) => Some(*v),
            _ => None,
        }
    }
    pub fn angle(&self, name: &str) -> Option<f64> {
        match self.0.get(name)? {
            ParamValue::Angle(v) => Some(*v),
            _ => None,
        }
    }
}

/// A footprint generator, built in or from a plug-in.
pub trait Generator: Send + Sync {
    /// Unique ID, one word.
    fn id(&self) -> &str;
    /// One line saying what it makes.
    fn description(&self) -> &str {
        ""
    }
    fn params(&self) -> Schema;
    /// Build the footprint from parameters that [`Schema::resolve`] has checked and completed.
    fn generate(&self, params: &Params) -> Result<Footprint, String>;
}

/// The available generators, in ID order.
#[derive(Default)]
pub struct GeneratorRegistry {
    generators: BTreeMap<String, Arc<dyn Generator>>,
}

fn is_word(s: &str) -> bool {
    !s.is_empty() && !s.contains(|c: char| c.is_whitespace() || c == '=')
}

impl GeneratorRegistry {
    /// An empty registry.
    pub fn new() -> GeneratorRegistry {
        GeneratorRegistry::default()
    }

    /// The registry of the built-in generators; the package families register here.
    pub fn builtin() -> GeneratorRegistry {
        let mut registry = GeneratorRegistry::new();
        smd::register(&mut registry)
            .and_then(|()| array::register(&mut registry))
            .and_then(|()| tht::register(&mut registry))
            .and_then(|()| touch::register(&mut registry))
            .expect("the built-in generators have distinct IDs and parameters");
        registry
    }

    /// Add a generator; a taken ID or an unusable parameter name is refused.
    pub fn register(&mut self, generator: Arc<dyn Generator>) -> Result<(), String> {
        let id = generator.id().to_owned();
        if !is_word(&id) {
            return Err(format!("generator ID '{id}' is not one word"));
        }
        if self.generators.contains_key(&id) {
            return Err(format!("generator '{id}' is registered already"));
        }
        let mut seen = BTreeSet::new();
        for p in generator.params().params {
            if !is_word(&p.name) || RESERVED_PARAMS.contains(&p.name.as_str()) || !seen.insert(p.name.clone()) {
                return Err(format!("generator '{id}': parameter name '{}' is taken or not one word", p.name));
            }
        }
        self.generators.insert(id, generator);
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<Arc<dyn Generator>> {
        self.generators.get(id).cloned()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Arc<dyn Generator>> {
        self.generators.values()
    }

    /// The generator `id`, or why there is none.
    pub fn find(&self, id: &str) -> Result<Arc<dyn Generator>, String> {
        self.get(id).ok_or_else(|| {
            let known: Vec<&str> = self.generators.keys().map(String::as_str).collect();
            let known = if known.is_empty() { "none".to_owned() } else { known.join(", ") };
            format!("unknown generator '{id}' (known: {known})")
        })
    }

    /// Run generator `id` with `params`, checked and completed from its schema.
    pub fn generate(&self, id: &str, params: &Params) -> Result<Footprint, String> {
        let generator = self.find(id)?;
        generator.generate(&generator.params().resolve(params)?)
    }
}

/// The `.kicad_mod` text of a generated footprint, as the library writer writes it.
pub fn footprint_text(footprint: &Footprint) -> Result<String, LibError> {
    pretty::new_footprint_text(&footprint.lib_id, footprint)
}

/// Write a generated footprint into an existing library as `name`; one of that name is replaced
/// only with `overwrite`.
pub fn save_footprint(library: &PrettyLibrary, name: &str, footprint: &Footprint, overwrite: bool) -> Result<(), LibError> {
    ops::check_name(name)?;
    ops::check_editable(library)?;
    let file = library.dir().join(format!("{name}.kicad_mod"));
    if !overwrite && file.exists() {
        return Err(LibError::Io(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("footprint {name} exists already in {}", library.dir().display()),
        )));
    }
    let text = pretty::new_footprint_text(name, footprint)?;
    ops::write_files(&[(file, text.into_bytes())])
}

/// A front-side footprint named `name` with only its Reference and Value texts, the start of a
/// generator; [`add_reference_value`] moves those clear of what is drawn later.
pub fn new_footprint(name: &str) -> Result<Footprint, String> {
    let quoted = ticad_sexpr::to_compact(&Sexpr::Str(name.to_owned()));
    let source = format!("(footprint {quoted} (layer \"F.Cu\"))");
    let (mut fp, _) = ticad_model::read::read_footprint_file(&source).map_err(|e| e.to_string())?;
    fp.lib_id = name.to_owned();
    fp.reference = "REF**".to_owned();
    fp.value = name.to_owned();
    add_reference_value(&mut fp, Rect::from_points(Point::ZERO, Point::ZERO));
    Ok(fp)
}

/// What the pads of a row or grid have in common.
#[derive(Clone, Debug, PartialEq)]
pub struct PadStyle {
    pub kind: PadKind,
    pub shape: PadShape,
    pub size: (Nm, Nm),
    /// Diameter of a round hole.
    pub drill: Option<Nm>,
    pub layers: LayerSet,
}

impl PadStyle {
    /// A front-side surface-mount pad with its paste and mask openings.
    pub fn smd(shape: PadShape, size: (Nm, Nm)) -> PadStyle {
        let mut layers = LayerSet::single(LayerId::F_CU);
        layers.insert(LayerId::F_PASTE);
        layers.insert(LayerId::F_MASK);
        PadStyle { kind: PadKind::Smd, shape, size, drill: None, layers }
    }

    /// A plated through-hole pad on every copper layer, open in both masks.
    pub fn through_hole(shape: PadShape, size: (Nm, Nm), drill: Nm) -> PadStyle {
        let mut layers = LayerSet::all_copper();
        layers.insert(LayerId::F_MASK);
        layers.insert(LayerId::B_MASK);
        PadStyle { kind: PadKind::ThruHole, shape, size, drill: Some(drill), layers }
    }

    /// The pad `number` centred at `pos`.
    pub fn at(&self, number: &str, pos: Point) -> Pad {
        Pad {
            number: number.to_owned(),
            kind: self.kind,
            shape: self.shape.clone(),
            pos,
            angle: 0.0,
            size: self.size,
            drill: self.drill.map(|d| Drill { size: (d, d), offset: Point::ZERO, info: Default::default() }),
            layers: self.layers,
            net: NetId(0),
            clearance: None,
            mask_margin: None,
            mask_paste: MaskPaste::default(),
            unused: UnusedLayers::default(),
            padstack: Padstack::default(),
            zone_connect: None,
            thermal_gap: None,
            thermal_bridge_width: None,
            thermal_bridge_angle: None,
            pin_function: None,
            pin_type: None,
            pad_to_die: None,
            pad_to_die_delay: None,
            fab_property: FabProperty::None,
            uuid: String::new(),
        }
    }
}

/// The offset of place `i` of `n` places `step` apart, centred on zero.
fn centred(i: usize, n: usize, step: Nm) -> Nm {
    (2 * i as Nm - (n as Nm - 1)) * step / 2
}

/// Pads with `numbers` in a row centred on `centre`, each `step` from the one before.
pub fn pad_row(style: &PadStyle, centre: Point, step: Point, numbers: &[String]) -> Vec<Pad> {
    let n = numbers.len();
    numbers
        .iter()
        .enumerate()
        .map(|(i, number)| style.at(number, centre + Point::new(centred(i, n, step.x), centred(i, n, step.y))))
        .collect()
}

/// A grid of pads centred on `centre`, listed row by row from the top left. `number` names the
/// pad at (row, column), or gives None to leave the place empty.
pub fn pad_grid(
    style: &PadStyle,
    centre: Point,
    (rows, columns): (usize, usize),
    (pitch_x, pitch_y): (Nm, Nm),
    number: impl Fn(usize, usize) -> Option<String>,
) -> Vec<Pad> {
    let mut pads = Vec::new();
    for row in 0..rows {
        for column in 0..columns {
            if let Some(n) = number(row, column) {
                let offset = Point::new(centred(column, columns, pitch_x), centred(row, rows, pitch_y));
                pads.push(style.at(&n, centre + offset));
            }
        }
    }
    pads
}

/// The box of a pad's copper and hole.
fn pad_extent(pad: &Pad) -> Rect {
    // The model's outline of a circle is a polygon, a little inside it.
    let mut r = if matches!(pad.shape, PadShape::Circle) {
        Rect::from_points(pad.pos, pad.pos).inflate((pad.size.0 + 1) / 2)
    } else {
        pad_bbox(pad)
    };
    if let Some(d) = &pad.drill {
        let hole = pad.pos + d.offset.rotated(pad.angle);
        r = r.union(&Rect::from_points(hole, hole).inflate((d.size.0.max(d.size.1) + 1) / 2));
    }
    r
}

/// The box around all the pads ([`Rect::EMPTY`] for none).
pub fn pads_extent(pads: &[Pad]) -> Rect {
    pads.iter().fold(Rect::EMPTY, |r, p| r.union(&pad_extent(p)))
}

/// `extent` grown by `excess`, each side then moved outward to a multiple of `grid` (no
/// rounding for a `grid` of zero or less).
pub fn courtyard_rect(extent: Rect, excess: Nm, grid: Nm) -> Rect {
    let r = extent.inflate(excess);
    if grid <= 0 {
        return r;
    }
    let down = |v: Nm| v.div_euclid(grid) * grid;
    let up = |v: Nm| -down(-v);
    Rect { min: Point::new(down(r.min.x), down(r.min.y)), max: Point::new(up(r.max.x), up(r.max.y)) }
}

fn graphic(geom: GraphicGeom, layer: LayerId, width: Nm, filled: bool) -> Graphic {
    Graphic { geom, layer, width, filled, net: NetId(0), uuid: String::new() }
}

/// The courtyard rectangle around `extent` (see [`courtyard_rect`]).
pub fn courtyard(extent: Rect, excess: Nm, grid: Nm) -> Graphic {
    let r = courtyard_rect(extent, excess, grid);
    let shape = Shape::Rect { a: r.min, b: r.max };
    graphic(GraphicGeom::Simple(shape), LayerId::F_CRTYD, COURTYARD_WIDTH, false)
}

/// The parts of the segment `a` to `b` that do not pass through the inside of any box of
/// `keep_out`, in order from `a`.
pub fn clip_segment(a: Point, b: Point, keep_out: &[Rect]) -> Vec<(Point, Point)> {
    // The stretch of the segment's parameter strictly between two sides of a box.
    let slab = |from: Nm, delta: Nm, min: Nm, max: Nm| -> Option<(f64, f64)> {
        if delta == 0 {
            return (from > min && from < max).then_some((0.0, 1.0));
        }
        let at = |side: Nm| (side - from) as f64 / delta as f64;
        Some((at(min).min(at(max)), at(min).max(at(max))))
    };
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let mut blocked: Vec<(f64, f64)> = keep_out
        .iter()
        .filter_map(|r| {
            let x = slab(a.x, dx, r.min.x, r.max.x)?;
            let y = slab(a.y, dy, r.min.y, r.max.y)?;
            let (lo, hi) = (x.0.max(y.0).max(0.0), x.1.min(y.1).min(1.0));
            (lo < hi).then_some((lo, hi))
        })
        .collect();
    blocked.sort_by(|p, q| p.0.total_cmp(&q.0));
    let point = |t: f64| a + Point::new((dx as f64 * t).round() as Nm, (dy as f64 * t).round() as Nm);
    let mut parts = Vec::new();
    let mut from = 0.0;
    for (lo, hi) in blocked.into_iter().chain([(1.0, 1.0)]) {
        if lo > from {
            parts.push((point(from), point(lo)));
        }
        from = f64::max(from, hi);
    }
    parts
}

/// The boxes a silkscreen stroke's centre line must stay out of.
fn keep_out(pads: &[Pad], distance: Nm) -> Vec<Rect> {
    pads.iter().map(|p| pad_extent(p).inflate(distance)).collect()
}

/// The silkscreen lines of the rectangle `outline`, cut so that their strokes stay `clearance`
/// from every pad. Pieces shorter than the line width are left out.
pub fn silkscreen_outline(outline: Rect, pads: &[Pad], clearance: Nm) -> Vec<Graphic> {
    let keep_out = keep_out(pads, clearance + (SILK_WIDTH + 1) / 2);
    let Rect { min, max } = outline;
    let corners = [min, Point::new(max.x, min.y), max, Point::new(min.x, max.y), min];
    corners
        .windows(2)
        .flat_map(|c| clip_segment(c[0], c[1], &keep_out))
        .filter(|(a, b)| a.dist(*b) >= SILK_WIDTH as f64)
        .map(|(a, b)| graphic(GraphicGeom::Simple(Shape::Segment { a, b }), LayerId::F_SILKS, SILK_WIDTH, false))
        .collect()
}

/// The body outline on the assembly layer, its corner nearest `pin1` cut off.
pub fn assembly_outline(body: Rect, pin1: Point) -> Graphic {
    let Rect { min, max } = body;
    let cut = (body.width().min(body.height()) / 4).min(1_000_000);
    let centre = body.center();
    let marked = (pin1.x > centre.x, pin1.y > centre.y);
    let mut points = Vec::new();
    // Clockwise from the top left; each corner with the ways back along its two edges.
    for (corner, at, before, after) in [
        ((false, false), min, (0, cut), (cut, 0)),
        ((true, false), Point::new(max.x, min.y), (-cut, 0), (0, cut)),
        ((true, true), max, (0, -cut), (-cut, 0)),
        ((false, true), Point::new(min.x, max.y), (cut, 0), (0, -cut)),
    ] {
        if corner == marked {
            points.push(at + Point::new(before.0, before.1));
            points.push(at + Point::new(after.0, after.1));
        } else {
            points.push(at);
        }
    }
    graphic(GraphicGeom::Poly(points), LayerId::F_FAB, ASSEMBLY_WIDTH, false)
}

/// The pin 1 dot on the silkscreen: outside the body and `clearance` from every pad, on the side
/// of the body that pin 1 is nearest.
pub fn pin1_mark(body: Rect, pin1: &Pad, pads: &[Pad], clearance: Nm) -> Graphic {
    let radius = SILK_WIDTH;
    let reach = radius + SILK_WIDTH / 2;
    let offset = pin1.pos - body.center();
    let sideways = i128::from(offset.x.abs()) * i128::from(body.height()) >= i128::from(offset.y.abs()) * i128::from(body.width());
    let after = if sideways { offset.x > 0 } else { offset.y > 0 };
    let outer = body.union(&pad_extent(pin1)).inflate(clearance + reach);
    let mut centre = match (sideways, after) {
        (true, false) => Point::new(outer.min.x, pin1.pos.y),
        (true, true) => Point::new(outer.max.x, pin1.pos.y),
        (false, false) => Point::new(pin1.pos.x, outer.min.y),
        (false, true) => Point::new(pin1.pos.x, outer.max.y),
    };
    let keep_out = keep_out(pads, clearance + reach);
    // Move outward past each pad in the way; every step leaves one behind for good.
    while let Some(r) = keep_out.iter().find(|r| centre.x > r.min.x && centre.x < r.max.x && centre.y > r.min.y && centre.y < r.max.y) {
        match (sideways, after) {
            (true, false) => centre.x = r.min.x,
            (true, true) => centre.x = r.max.x,
            (false, false) => centre.y = r.min.y,
            (false, true) => centre.y = r.max.y,
        }
    }
    let shape = Shape::Circle { center: centre, radius };
    graphic(GraphicGeom::Simple(shape), LayerId::F_SILKS, SILK_WIDTH, true)
}

/// The footprint's mounting attribute: through-hole if any pad is, else surface mount if any is.
pub fn mount_from_pads(footprint: &mut Footprint) {
    let has = |kind| footprint.pads.iter().any(|p| p.kind == kind);
    footprint.attrs.mount = if has(PadKind::ThruHole) {
        MountType::ThroughHole
    } else if has(PadKind::Smd) {
        MountType::Smd
    } else {
        MountType::Other
    };
}

/// The visible Reference (silkscreen, above `extent`) and Value (assembly layer, below it) texts.
pub fn add_reference_value(footprint: &mut Footprint, extent: Rect) {
    let x = extent.center().x;
    let fields = [
        ("Reference", footprint.reference.clone(), LayerId::F_SILKS, extent.min.y - 1_000_000),
        ("Value", footprint.value.clone(), LayerId::F_FAB, extent.max.y + 1_000_000),
    ];
    footprint.fields.retain(|f| !f.is_fixed());
    for (i, (name, text, layer, y)) in fields.into_iter().enumerate() {
        let field = Field {
            name: name.to_owned(),
            text,
            layer,
            position: Point::new(x, y),
            size: (1_000_000, 1_000_000),
            style: FieldStyle::default(),
            visible: true,
        };
        footprint.fields.insert(i, field);
    }
}
