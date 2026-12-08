//! Board regions (REQ_BRD_023, REQ_BRD_024): the board divided into named regions, each with its
//! own layer stack, rigid or flex; bend lines in flex regions; and the flex-only layer types
//! (coverlay, stiffener, adhesive, bend area, pressure-sensitive adhesive) that a region's stack
//! may hold.
//!
//! KiCad has no node for regions or bend lines, so both are stored as the extension properties
//! `regions` and `bend_lines` on the board node (see [`read`] and [`write`]). Regions are meant to
//! partition the board outline; [`Board::stack_at`] answers with the first region that holds a
//! point and with the board's own stack where no region does.

use crate::area;
use crate::board::Board;
use crate::ext::{self, ExtError, Value};
use crate::stack::{LayerStack, Roughness, RoughnessModel, Slab, StackKind, StackLayer};
use crate::units::{Nm, Point};
use std::collections::BTreeMap;
use ticad_sexpr::Sexpr;

/// Board-level extension property holding the regions.
pub const KEY_REGIONS: &str = "regions";
/// Board-level extension property holding the bend lines.
pub const KEY_BEND_LINES: &str = "bend_lines";

/// Whether a region is rigid or flex.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RegionKind {
    #[default]
    Rigid,
    Flex,
}

impl RegionKind {
    /// Stable name of the kind in the file and in the fabrication header.
    pub fn as_str(self) -> &'static str {
        match self {
            RegionKind::Rigid => "rigid",
            RegionKind::Flex => "flex",
        }
    }
}

/// A named region of the board with its own layer stack. `outline` is one closed ring.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BoardRegion {
    pub uuid: String,
    pub name: String,
    pub outline: Vec<Point>,
    pub stack: LayerStack,
    pub kind: RegionKind,
}

/// A bend line in a flex region: the line from one point to the other, the bend angle in
/// degrees, the bend radius and the fold sequence (the order in which the board folds).
#[derive(Clone, Debug, PartialEq)]
pub struct BendLine {
    /// Uuid of the flex region the line lies in.
    pub region: String,
    pub line: (Point, Point),
    pub angle: f64,
    pub radius: Nm,
    pub sequence: u32,
}

/// Why a bend line is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionError {
    /// No region has the bend line's uuid.
    NoRegion,
    /// The region is rigid; only flex regions take bend lines.
    NotFlex,
    /// The line does not lie within the region's outline.
    OutsideRegion,
}

impl std::fmt::Display for RegionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RegionError::NoRegion => write!(f, "no region has that uuid"),
            RegionError::NotFlex => write!(f, "bend lines are only allowed in flex regions"),
            RegionError::OutsideRegion => write!(f, "bend line lies outside its flex region"),
        }
    }
}

impl std::error::Error for RegionError {}

/// Every stack kind, for parsing.
const ALL_KINDS: [StackKind; 11] = [
    StackKind::Copper,
    StackKind::Dielectric,
    StackKind::SolderMask,
    StackKind::Silkscreen,
    StackKind::Paste,
    StackKind::SurfaceFinish,
    StackKind::Coverlay,
    StackKind::Stiffener,
    StackKind::Adhesive,
    StackKind::BendArea,
    StackKind::PressureSensitiveAdhesive,
];

/// The flex-only layer types: they belong to flex region stacks.
pub fn is_flex_kind(k: StackKind) -> bool {
    matches!(
        k,
        StackKind::Coverlay | StackKind::Stiffener | StackKind::Adhesive | StackKind::BendArea | StackKind::PressureSensitiveAdhesive
    )
}

/// Stable name of a stack kind in the file and in the fabrication header.
pub fn kind_str(k: StackKind) -> &'static str {
    match k {
        StackKind::Copper => "copper",
        StackKind::Dielectric => "dielectric",
        StackKind::SolderMask => "solder_mask",
        StackKind::Silkscreen => "silkscreen",
        StackKind::Paste => "paste",
        StackKind::SurfaceFinish => "surface_finish",
        StackKind::Coverlay => "coverlay",
        StackKind::Stiffener => "stiffener",
        StackKind::Adhesive => "adhesive",
        StackKind::BendArea => "bend_area",
        StackKind::PressureSensitiveAdhesive => "psa",
    }
}

fn kind_parse(s: &str) -> Option<StackKind> {
    ALL_KINDS.into_iter().find(|k| kind_str(*k) == s)
}

impl Board {
    /// The layer stack that applies at `p`: the stack of the first region whose outline holds
    /// it, else the board's own stack.
    pub fn stack_at(&self, p: Point) -> &LayerStack {
        self.regions.iter().find(|r| area::outline_contains(std::slice::from_ref(&r.outline), p)).map_or(&self.stack, |r| &r.stack)
    }

    /// Add a bend line. It is refused unless its region exists, is flex, and holds both ends
    /// of the line.
    pub fn add_bend_line(&mut self, bl: BendLine) -> Result<(), RegionError> {
        if let Some(e) = bend_line_problem(self, &bl) {
            return Err(e);
        }
        self.bend_lines.push(bl);
        Ok(())
    }
}

/// Why `bl` may not stand on `b` as it is: its region is missing, is rigid, or does not hold
/// the line. `None` when the bend line is valid. A file is not refused on load; integrity
/// reports the bend lines this returns for.
pub fn bend_line_problem(b: &Board, bl: &BendLine) -> Option<RegionError> {
    let Some(r) = b.regions.iter().find(|r| r.uuid == bl.region) else {
        return Some(RegionError::NoRegion);
    };
    if r.kind != RegionKind::Flex {
        return Some(RegionError::NotFlex);
    }
    if !area::within(std::slice::from_ref(&r.outline), &[bl.line.0, bl.line.1]) {
        return Some(RegionError::OutsideRegion);
    }
    None
}

/// True if two region outlines (single closed rings) share some area. Outlines that only touch
/// along an edge or at a point do not overlap.
pub fn outlines_overlap(a: &[Point], b: &[Point]) -> bool {
    let ring = |pts: &[Point]| -> clipper2::Path<clipper2::One> { pts.iter().map(|p| clipper2::Point::<clipper2::One>::from((p.x as f64, p.y as f64))).collect() };
    let (pa, pb) = (clipper2::Paths::<clipper2::One>::new(vec![ring(a)]), clipper2::Paths::<clipper2::One>::new(vec![ring(b)]));
    let Ok(common) = clipper2::intersect::<clipper2::One>(pa, pb, clipper2::FillRule::NonZero) else {
        return false;
    };
    // Clipper returns integer vertices; the shoelace sum is exact in i128.
    common.into_iter().any(|path| {
        let v: Vec<(i128, i128)> = path.iter().map(|q| (q.x() as i128, q.y() as i128)).collect();
        let n = v.len();
        (0..n).map(|i| v[i].0 * v[(i + 1) % n].1 - v[(i + 1) % n].0 * v[i].1).sum::<i128>() != 0
    })
}

fn map_items(vs: &[Value]) -> Option<Vec<&BTreeMap<String, Value>>> {
    vs.iter().map(|v| if let Value::Map(m) = v { Some(m) } else { None }).collect()
}

fn s_of<'a>(m: &'a BTreeMap<String, Value>, k: &str) -> Option<&'a str> {
    match m.get(k)? {
        Value::Str(s) => Some(s),
        _ => None,
    }
}

fn len_of(m: &BTreeMap<String, Value>, k: &str) -> Option<Nm> {
    match m.get(k)? {
        Value::Length(n) => Some(*n),
        _ => None,
    }
}

fn bool_of(m: &BTreeMap<String, Value>, k: &str) -> Option<bool> {
    match m.get(k)? {
        Value::Bool(b) => Some(*b),
        _ => None,
    }
}

fn f_of(m: &BTreeMap<String, Value>, k: &str) -> Option<f64> {
    s_of(m, k)?.parse().ok()
}

fn list_of<'a>(m: &'a BTreeMap<String, Value>, k: &str) -> Option<&'a [Value]> {
    match m.get(k)? {
        Value::List(v) => Some(v),
        _ => None,
    }
}

fn map_of<'a>(m: &'a BTreeMap<String, Value>, k: &str) -> Option<&'a BTreeMap<String, Value>> {
    match m.get(k)? {
        Value::Map(v) => Some(v),
        _ => None,
    }
}

fn fstr(f: f64) -> Value {
    Value::Str(f.to_string())
}

fn put(m: &mut BTreeMap<String, Value>, k: &str, v: Value) {
    m.insert(k.to_owned(), v);
}

fn point_value(p: Point) -> Value {
    Value::List(vec![Value::Length(p.x), Value::Length(p.y)])
}

fn point_of(v: &Value) -> Option<Point> {
    match v {
        Value::List(xy) => match xy.as_slice() {
            [Value::Length(x), Value::Length(y)] => Some(Point { x: *x, y: *y }),
            _ => None,
        },
        _ => None,
    }
}

fn slab_value(s: &Slab) -> Value {
    let mut m = BTreeMap::new();
    put(&mut m, "thickness", Value::Length(s.thickness));
    put(&mut m, "locked", Value::Bool(s.thickness_locked));
    put(&mut m, "material", Value::Str(s.material.clone()));
    put(&mut m, "color", Value::Str(s.color.clone()));
    if let Some(e) = s.epsilon_r {
        put(&mut m, "epsilon_r", fstr(e));
    }
    if let Some(e) = s.loss_tangent {
        put(&mut m, "loss_tangent", fstr(e));
    }
    Value::Map(m)
}

fn slab_of(m: &BTreeMap<String, Value>) -> Option<Slab> {
    Some(Slab {
        thickness: len_of(m, "thickness")?,
        thickness_locked: bool_of(m, "locked")?,
        material: s_of(m, "material")?.to_owned(),
        color: s_of(m, "color")?.to_owned(),
        epsilon_r: f_of(m, "epsilon_r"),
        loss_tangent: f_of(m, "loss_tangent"),
    })
}

fn layer_value(l: &StackLayer) -> Value {
    let mut m = BTreeMap::new();
    put(&mut m, "name", Value::Str(l.name.clone()));
    put(&mut m, "kind", Value::Str(kind_str(l.kind).into()));
    put(&mut m, "sub_type", Value::Str(l.sub_type.clone()));
    put(&mut m, "slab", slab_value(&l.slab));
    put(&mut m, "sublayers", Value::List(l.sublayers.iter().map(slab_value).collect()));
    if let Some(w) = l.weight {
        put(&mut m, "weight", fstr(w));
    }
    put(&mut m, "roughness", Value::Str(l.roughness.model.as_str().into()));
    put(&mut m, "roughness_factor", fstr(l.roughness.factor));
    if let Some(c) = l.cavity_height {
        put(&mut m, "cavity_height", Value::Length(c));
    }
    Value::Map(m)
}

fn layer_of(m: &BTreeMap<String, Value>) -> Option<StackLayer> {
    let mut l = StackLayer::new(s_of(m, "name")?, kind_parse(s_of(m, "kind")?)?, 0);
    l.sub_type = s_of(m, "sub_type")?.to_owned();
    l.slab = slab_of(map_of(m, "slab")?)?;
    l.sublayers = map_items(list_of(m, "sublayers")?)?.into_iter().map(slab_of).collect::<Option<Vec<_>>>()?;
    l.weight = f_of(m, "weight");
    l.roughness = Roughness { model: RoughnessModel::parse(s_of(m, "roughness")?)?, factor: f_of(m, "roughness_factor")? };
    l.cavity_height = m.get("cavity_height").and_then(|v| match v { Value::Length(c) => Some(*c), _ => None });
    Some(l)
}

fn stack_value(st: &LayerStack) -> Value {
    let mut m = BTreeMap::new();
    put(&mut m, "via_plating", Value::Length(st.via_plating));
    put(&mut m, "copper_finish", Value::Str(st.copper_finish.clone()));
    put(&mut m, "dielectric_constraints", Value::Bool(st.dielectric_constraints));
    if st.symmetric {
        put(&mut m, "symmetric", Value::Bool(true));
    }
    put(&mut m, "layers", Value::List(st.layers.iter().map(layer_value).collect()));
    Value::Map(m)
}

fn stack_of(m: &BTreeMap<String, Value>) -> Option<LayerStack> {
    let mut st = LayerStack::default();
    st.layers = map_items(list_of(m, "layers")?)?.into_iter().map(layer_of).collect::<Option<Vec<_>>>()?;
    st.via_plating = len_of(m, "via_plating")?;
    st.copper_finish = s_of(m, "copper_finish")?.to_owned();
    st.dielectric_constraints = bool_of(m, "dielectric_constraints")?;
    st.symmetric = bool_of(m, "symmetric").unwrap_or(false);
    st.assign_uids();
    Some(st)
}

fn region_value(r: &BoardRegion) -> Value {
    let mut m = BTreeMap::new();
    put(&mut m, "uuid", Value::Str(r.uuid.clone()));
    put(&mut m, "name", Value::Str(r.name.clone()));
    put(&mut m, "kind", Value::Str(r.kind.as_str().into()));
    put(&mut m, "outline", Value::List(r.outline.iter().copied().map(point_value).collect()));
    put(&mut m, "stack", stack_value(&r.stack));
    Value::Map(m)
}

fn region_of(m: &BTreeMap<String, Value>) -> Option<BoardRegion> {
    let kind = match s_of(m, "kind")? {
        "rigid" => RegionKind::Rigid,
        "flex" => RegionKind::Flex,
        _ => return None,
    };
    Some(BoardRegion {
        uuid: s_of(m, "uuid")?.to_owned(),
        name: s_of(m, "name")?.to_owned(),
        outline: list_of(m, "outline")?.iter().map(point_of).collect::<Option<Vec<_>>>()?,
        stack: stack_of(map_of(m, "stack")?)?,
        kind,
    })
}

fn bend_value(bl: &BendLine) -> Value {
    let mut m = BTreeMap::new();
    put(&mut m, "region", Value::Str(bl.region.clone()));
    put(&mut m, "line", Value::List(vec![point_value(bl.line.0), point_value(bl.line.1)]));
    put(&mut m, "angle", fstr(bl.angle));
    put(&mut m, "radius", Value::Length(bl.radius));
    put(&mut m, "sequence", Value::Int(i64::from(bl.sequence)));
    Value::Map(m)
}

fn bend_of(m: &BTreeMap<String, Value>) -> Option<BendLine> {
    let line = match list_of(m, "line")? {
        [a, b] => (point_of(a)?, point_of(b)?),
        _ => return None,
    };
    let sequence = match m.get("sequence")? {
        Value::Int(i) => u32::try_from(*i).ok()?,
        _ => return None,
    };
    Some(BendLine { region: s_of(m, "region")?.to_owned(), line, angle: f_of(m, "angle")?, radius: len_of(m, "radius")?, sequence })
}

/// Read the regions and bend lines of `root` (the `kicad_pcb` node) into `b`. An entry that
/// does not decode is skipped. Bend lines are loaded as written, whether or not they are valid
/// (see [`bend_line_problem`]).
pub fn read(b: &mut Board, root: &Sexpr) {
    if let Some(Value::List(rs)) = ext::get_value(root, KEY_REGIONS) {
        b.regions = rs.iter().filter_map(|v| if let Value::Map(m) = v { region_of(m) } else { None }).collect();
    }
    if let Some(Value::List(bs)) = ext::get_value(root, KEY_BEND_LINES) {
        b.bend_lines = bs.iter().filter_map(|v| if let Value::Map(m) = v { bend_of(m) } else { None }).collect();
    }
}

/// Write the regions and bend lines of `b` into `root` (the `kicad_pcb` node). An empty list
/// removes its property.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    if b.regions.is_empty() {
        ext::remove(root, KEY_REGIONS);
    } else {
        ext::set_value(root, KEY_REGIONS, &Value::List(b.regions.iter().map(region_value).collect()))?;
    }
    if b.bend_lines.is_empty() {
        ext::remove(root, KEY_BEND_LINES);
    } else {
        ext::set_value(root, KEY_BEND_LINES, &Value::List(b.bend_lines.iter().map(bend_value).collect()))?;
    }
    Ok(())
}

/// True if the regions or bend lines differ between `a` and `b`.
pub fn changed(a: &Board, b: &Board) -> bool {
    a.regions != b.regions || a.bend_lines != b.bend_lines
}
