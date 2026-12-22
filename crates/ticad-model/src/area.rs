//! Named area (rule area, room) and the rule areas of the board: keep-outs that forbid chosen
//! object types on chosen layers, keep-in areas that restrict placement or routing, and height
//! areas that limit component height per board side.
//!
//! Every rule area is a zone flagged with `Zone::keepout`: its object-type flags are the
//! keep-out, its `keep_in` mark makes it a placement or routing keep-in as well, and its
//! `height` makes it a height area. A keep-in or height area is therefore the same object as a
//! keep-out, not a separate list. A step-stencil zone is a rule area with a stencil thickness,
//! kept in `Board::stencil_steps` and stored as `ticad:stencil_step`. KiCad has no node for the keep-in mark or the height limits,
//! so they are stored on the board as extension properties keyed by zone uuid: `ticad:keep_in`
//! maps to `placement` or `routing`, and `ticad:height_limit` maps to the top and bottom
//! ranges (see [`read`] and [`write`]). The zone's outline stays in the KiCad zone node.

use std::collections::BTreeMap;

use crate::board::{Board, Zone};
use crate::footprint::Footprint;
use crate::ext::{self, ExtError, Value};
use crate::layer::{LayerId, LayerSet};
use crate::units::{Nm, Point};
use ticad_sexpr::Sexpr;

/// Board-level extension property holding the keep-in marks, keyed by zone uuid.
pub const KEY: &str = "keep_in";
/// Board-level extension property holding the height limits, keyed by zone uuid.
pub const HEIGHT_KEY: &str = "height_limit";
/// Board-level extension property holding the step-stencil thicknesses, keyed by zone uuid.
pub const STENCIL_KEY: &str = "stencil_step";
/// Board-level extension property holding per-layer zone cut-outs, keyed by zone uuid.
pub const CUTOUTS_KEY: &str = "zone_cutouts";

/// Named area (rule area, room). Empty for now; later tasks add the fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Area {
    pub uuid: String,
}

/// What an object is, for the purpose of a rule area's `forbids` and `keep_in`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ObjectKind {
    Track,
    Via,
    Pad,
    Zone,
    Footprint,
}

/// The object types a rule area forbids.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Forbids {
    pub track: bool,
    pub via: bool,
    pub pad: bool,
    pub zone: bool,
    pub footprint: bool,
}

impl Forbids {
    pub fn forbids(&self, kind: ObjectKind) -> bool {
        match kind {
            ObjectKind::Track => self.track,
            ObjectKind::Via => self.via,
            ObjectKind::Pad => self.pad,
            ObjectKind::Zone => self.zone,
            ObjectKind::Footprint => self.footprint,
        }
    }
}

/// A keep-in area: placement of footprints, or routing of tracks and vias, must stay inside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeepIn {
    Placement,
    Routing,
}

impl KeepIn {
    fn as_str(self) -> &'static str {
        match self {
            KeepIn::Placement => "placement",
            KeepIn::Routing => "routing",
        }
    }

    fn parse(s: &str) -> Option<KeepIn> {
        match s {
            "placement" => Some(KeepIn::Placement),
            "routing" => Some(KeepIn::Routing),
            _ => None,
        }
    }
}

/// A rule area: an outline on some layers that forbids chosen object types and/or keeps
/// placement or routing inside it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RuleArea {
    /// Uuid of the zone the area is read from.
    pub uuid: String,
    pub name: String,
    /// Outline rings: the first is the boundary, the others are holes.
    pub outline: Vec<Vec<Point>>,
    pub layers: LayerSet,
    pub forbids: Forbids,
    pub keep_in: Option<KeepIn>,
    /// Height limits per board side inside the outline; `None` when the area is not a height area.
    pub height: Option<HeightLimit>,
    /// The room binding, when the area is a room (REQ_BRD_140). Set from the board's bindings by
    /// [`crate::board::Board::areas`]; `None` for an ordinary rule area.
    pub room: Option<RoomBinding>,
}

impl RuleArea {
    /// The rule area a zone flagged as keep-out stands for; `None` for a copper zone.
    pub fn from_zone(z: &Zone) -> Option<RuleArea> {
        let k = z.keepout.as_ref()?;
        Some(RuleArea {
            uuid: z.uuid.clone(),
            name: z.name.clone(),
            outline: z.outline.clone(),
            layers: z.layers,
            forbids: Forbids {
                track: k.tracks,
                via: k.vias,
                pad: k.pads,
                zone: k.copperpour,
                footprint: k.footprints,
            },
            keep_in: k.keep_in,
            height: k.height,
            room: None,
        })
    }

    /// Uuids of the footprints this area's room binding selects on `b`, in board order; empty
    /// when the area is not a room. Evaluated on every call, so parts added later belong to the room.
    pub fn components(&self, b: &Board) -> Vec<String> {
        let Some(binding) = &self.room else { return Vec::new() };
        let select = |pred: &dyn Fn(&Footprint) -> bool| -> Vec<String> {
            b.footprints.iter().filter(|f| pred(f)).map(|f| f.uuid.clone()).collect()
        };
        match binding {
            RoomBinding::Sheet(path) => {
                select(&|f| f.sheet_path().is_some_and(|p| p == *path))
            }
            RoomBinding::Class(class) => select(&|f| f.component_class.iter().any(|c| c == class)),
            RoomBinding::Group(uuid) => {
                let Some(gi) = b.groups.iter().position(|g| g.uuid == *uuid) else { return Vec::new() };
                let members: std::collections::HashSet<String> = b.members_deep(gi).into_iter().collect();
                select(&|f| members.contains(&f.uuid))
            }
        }
    }

    /// Whether an object of `kind` whose geometry is `shape` (a polygon, or a single point)
    /// may sit on `layer`. A keep-out forbids the object when it overlaps the outline; a
    /// keep-in requires the shape to lie inside it. Layers the area does not cover permit
    /// everything.
    pub fn permits(&self, kind: ObjectKind, shape: &[Point], layer: LayerId) -> bool {
        if !self.layers.contains(layer) {
            return true;
        }
        if self.forbids.forbids(kind) && overlaps(&self.outline, shape) {
            return false;
        }
        let restricted = matches!(
            (self.keep_in, kind),
            (Some(KeepIn::Placement), ObjectKind::Footprint)
                | (Some(KeepIn::Routing), ObjectKind::Track | ObjectKind::Via)
        );
        !restricted || within(&self.outline, shape)
    }
}

/// A board side, the side a height limit applies to. Limits are by side, not by copper layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoardSide {
    Top,
    Bottom,
}

/// Minimum and maximum component height; `None` on either end is no limit on that end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeightRange {
    pub min: Option<Nm>,
    pub max: Option<Nm>,
}

/// The height data of a height area: the limits per board side. The outline is the zone's, and
/// the area's uuid and name are the zone's; only this data is stored in `ticad:height_limit`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeightLimit {
    pub top: HeightRange,
    pub bottom: HeightRange,
}

impl Board {
    /// The step-stencil zones of the board, in zone order: each rule area with a stencil
    /// thickness, and that thickness.
    pub fn step_stencil_zones(&self) -> Vec<(RuleArea, Nm)> {
        self.zones
            .iter()
            .filter_map(|z| Some((RuleArea::from_zone(z)?, *self.stencil_steps.get(&z.uuid)?)))
            .collect()
    }

    /// The height limit that applies to a component at `p` on `side`: the largest minimum and
    /// the smallest maximum of the height areas whose outline contains `p`. No limit is the
    /// default.
    pub fn height_limits_at(&self, p: Point, side: BoardSide) -> HeightRange {
        let mut r = HeightRange::default();
        for z in &self.zones {
            let Some(a) = RuleArea::from_zone(z) else { continue };
            let Some(h) = a.height else { continue };
            if !outline_contains(&a.outline, p) {
                continue;
            }
            let s = match side {
                BoardSide::Top => h.top,
                BoardSide::Bottom => h.bottom,
            };
            if let Some(min) = s.min {
                r.min = Some(r.min.map_or(min, |m| m.max(min)));
            }
            if let Some(max) = s.max {
                r.max = Some(r.max.map_or(max, |m| m.min(max)));
            }
        }
        r
    }
}

fn encode_range(r: &HeightRange) -> Value {
    let mut m = BTreeMap::new();
    if let Some(min) = r.min {
        m.insert("min".to_string(), Value::Length(min));
    }
    if let Some(max) = r.max {
        m.insert("max".to_string(), Value::Length(max));
    }
    Value::Map(m)
}

fn decode_range(v: &Value) -> Option<HeightRange> {
    let Value::Map(m) = v else { return None };
    let len = |k: &str| match m.get(k) {
        None => Ok(None),
        Some(Value::Length(n)) => Ok(Some(*n)),
        Some(_) => Err(()),
    };
    Some(HeightRange { min: len("min").ok()?, max: len("max").ok()? })
}

fn encode_height(h: &HeightLimit) -> Value {
    let mut m = BTreeMap::new();
    m.insert("top".to_string(), encode_range(&h.top));
    m.insert("bottom".to_string(), encode_range(&h.bottom));
    Value::Map(m)
}

/// Height data from its stored form; `None` for malformed data, which is skipped.
fn decode_height(m: &BTreeMap<String, Value>) -> Option<HeightLimit> {
    Some(HeightLimit { top: decode_range(m.get("top")?)?, bottom: decode_range(m.get("bottom")?)? })
}

/// Extension property holding the room bindings, keyed by the uuid of the room's keep-out zone.
pub const ROOMS_KEY: &str = "rooms";

/// What a room's components are chosen by. The binding is what is stored; the components
/// follow the board when they are asked for ([`RuleArea::components`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RoomBinding {
    /// Footprints on this hierarchical sheet path, written `/Ch1/`. The path is the
    /// footprint's `(sheetname "/Ch1/")` token as KiCad 8 and later write it: the full
    /// hierarchical path, so a nested sheet is `/Top/Ch1/`. Old files have only a `Sheetname`
    /// property with the instance name; then the path is `/` plus that name plus `/`. Two
    /// instances of one sheet file have different paths, so each instance is its own room.
    Sheet(String),
    /// Footprints that belong to this component class.
    Class(String),
    /// Members of the group with this uuid, nested groups included. The uuid is the key, not the
    /// name, so renaming the group keeps the room and names need not be unique.
    Group(String),
}

fn binding_parts(b: &RoomBinding) -> (&'static str, &str) {
    match b {
        RoomBinding::Sheet(s) => ("sheet", s),
        RoomBinding::Class(s) => ("class", s),
        RoomBinding::Group(s) => ("group", s),
    }
}

fn binding_from(kind: &str, value: &str) -> Option<RoomBinding> {
    match kind {
        "sheet" => Some(RoomBinding::Sheet(value.to_owned())),
        "class" => Some(RoomBinding::Class(value.to_owned())),
        "group" => Some(RoomBinding::Group(value.to_owned())),
        _ => None,
    }
}

fn rooms_value(rooms: &BTreeMap<String, RoomBinding>) -> Value {
    let s = |x: &str| Value::Str(x.to_owned());
    Value::Map(
        rooms
            .iter()
            .map(|(uuid, b)| {
                let (kind, value) = binding_parts(b);
                (uuid.clone(), Value::List(vec![s(kind), s(value)]))
            })
            .collect(),
    )
}

fn rooms_from(v: &Value) -> BTreeMap<String, RoomBinding> {
    let Value::Map(m) = v else { return BTreeMap::new() };
    m.iter()
        .filter_map(|(uuid, it)| {
            let Value::List(f) = it else { return None };
            let [Value::Str(kind), Value::Str(value)] = f.as_slice() else { return None };
            Some((uuid.clone(), binding_from(kind, value)?))
        })
        .collect()
}

/// Height data of the board's zones, by zone uuid.
fn heights(b: &Board) -> BTreeMap<String, HeightLimit> {
    b.zones.iter().filter_map(|z| Some((z.uuid.clone(), z.keepout.as_ref()?.height?))).collect()
}

/// Keep-in marks of the board's zones, by zone uuid.
fn marks(b: &Board) -> BTreeMap<String, KeepIn> {
    b.zones.iter().filter_map(|z| z.keepout.as_ref()?.keep_in.map(|k| (z.uuid.clone(), k))).collect()
}

/// Step-stencil thicknesses of the board's zones; an entry whose zone is gone is left out.
fn stencils(b: &Board) -> BTreeMap<String, Nm> {
    b.zones
        .iter()
        .filter_map(|z| Some((z.uuid.clone(), *b.stencil_steps.get(&z.uuid)?)))
        .collect()
}

fn read_stencils(b: &mut Board, root: &Sexpr) {
    let Some(Value::Map(m)) = ext::get_value(root, STENCIL_KEY) else { return };
    for z in b.zones.iter_mut() {
        let Some(Value::Length(t)) = m.get(&z.uuid) else { continue };
        b.stencil_steps.insert(z.uuid.clone(), *t);
        z.keepout.get_or_insert_with(Default::default);
    }
}

/// Read the keep-in marks, the height data and the room bindings into the zones of `b`, which must
/// already be read. A mark or height on a zone that has no keepout flags starts a keepout with no
/// flags set, so it survives a save. Absent data leaves the zones and the rooms as they are.
pub fn read(b: &mut Board, root: &Sexpr) {
    read_marks(b, root);
    read_heights(b, root);
    read_stencils(b, root);
    if let Some(v) = ext::get_value(root, ROOMS_KEY) {
        b.rooms = rooms_from(&v);
    }
    read_cutouts(b, root);
}

fn read_cutouts(b: &mut Board, root: &Sexpr) {
    let Some(Value::Map(m)) = ext::get_value(root, CUTOUTS_KEY) else { return };
    for (uuid, val) in m {
        let Value::List(items) = val else { continue };
        let mut list = Vec::new();
        for item in items {
            let Value::Map(entry) = item else { continue };
            let Some(Value::Str(lname)) = entry.get("layer") else { continue };
            let Some(lid) = LayerId::from_name(lname) else { continue };
            let Some(Value::List(pts_val)) = entry.get("pts") else { continue };
            let mut pts = Vec::new();
            for pv in pts_val {
                if let Value::List(xy) = pv
                    && xy.len() == 2
                    && let (Value::Length(x), Value::Length(y)) = (&xy[0], &xy[1])
                {
                    pts.push(Point::new(*x, *y));
                }
            }
            if pts.len() >= 3 {
                list.push((lid, pts));
            }
        }
        if !list.is_empty() {
            b.zone_cutouts.insert(uuid, list);
        }
    }
}

fn read_heights(b: &mut Board, root: &Sexpr) {
    let Some(Value::Map(m)) = ext::get_value(root, HEIGHT_KEY) else { return };
    for z in b.zones.iter_mut() {
        let Some(Value::Map(h)) = m.get(&z.uuid) else { continue };
        let Some(height) = decode_height(h) else { continue };
        match z.keepout.as_mut() {
            Some(k) => k.height = Some(height),
            None => z.keepout = Some(crate::board::Keepout { height: Some(height), ..Default::default() }),
        }
    }
}

fn read_marks(b: &mut Board, root: &Sexpr) {
    let Some(Value::Map(m)) = ext::get_value(root, KEY) else { return };
    for z in b.zones.iter_mut() {
        let parsed = match m.get(&z.uuid) {
            Some(Value::Str(s)) => KeepIn::parse(s),
            _ => continue,
        };
        match (z.keepout.as_mut(), parsed) {
            (Some(k), _) => k.keep_in = parsed,
            (None, Some(_)) => z.keepout = Some(crate::board::Keepout { keep_in: parsed, ..Default::default() }),
            (None, None) => {}
        }
    }
}

/// Write the keep-in marks, the height data and the room bindings into `root` (the `kicad_pcb`
/// node). A room binding is written only for a keep-out zone of the board. With none of a kind the
/// property is removed, so data whose zone was deleted does not survive.
pub fn write(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    write_marks(b, root)?;
    write_cutouts(b, root)?;
    write_stencils(b, root)?;
    let rule_zones: std::collections::HashSet<&str> =
        b.zones.iter().filter(|z| z.keepout.is_some()).map(|z| z.uuid.as_str()).collect();
    let rooms: BTreeMap<String, RoomBinding> = b
        .rooms
        .iter()
        .filter(|(uuid, _)| rule_zones.contains(uuid.as_str()))
        .map(|(uuid, r)| (uuid.clone(), r.clone()))
        .collect();
    if rooms.is_empty() {
        ext::remove(root, ROOMS_KEY);
        return Ok(());
    }
    ext::set_value(root, ROOMS_KEY, &rooms_value(&rooms))
}

fn write_stencils(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    let m = stencils(b);
    if m.is_empty() {
        ext::remove(root, STENCIL_KEY);
        return Ok(());
    }
    let m = m.into_iter().map(|(u, t)| (u, Value::Length(t))).collect();
    ext::set_value(root, STENCIL_KEY, &Value::Map(m))
}

fn write_cutouts(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    let live_zones: std::collections::HashSet<&str> =
        b.zones.iter().map(|z| z.uuid.as_str()).collect();
    let mut m = BTreeMap::new();
    for (uuid, list) in &b.zone_cutouts {
        if !live_zones.contains(uuid.as_str()) || list.is_empty() {
            continue;
        }
        let entries: Vec<Value> = list
            .iter()
            .map(|(lid, pts)| {
                let mut e = BTreeMap::new();
                e.insert("layer".into(), Value::Str(lid.name()));
                let pts_val = pts
                    .iter()
                    .map(|p| Value::List(vec![Value::Length(p.x), Value::Length(p.y)]))
                    .collect();
                e.insert("pts".into(), Value::List(pts_val));
                Value::Map(e)
            })
            .collect();
        m.insert(uuid.clone(), Value::List(entries));
    }
    if m.is_empty() {
        ext::remove(root, CUTOUTS_KEY);
        return Ok(());
    }
    ext::set_value(root, CUTOUTS_KEY, &Value::Map(m))
}

fn write_marks(b: &Board, root: &mut Sexpr) -> Result<(), ExtError> {
    let m = marks(b);
    if m.is_empty() {
        ext::remove(root, KEY);
    } else {
        let m = m.iter().map(|(u, k)| (u.clone(), Value::Str(k.as_str().to_string()))).collect();
        ext::set_value(root, KEY, &Value::Map(m))?;
    }
    let h = heights(b);
    if h.is_empty() {
        ext::remove(root, HEIGHT_KEY);
        return Ok(());
    }
    let h = h.iter().map(|(u, d)| (u.clone(), encode_height(d))).collect();
    ext::set_value(root, HEIGHT_KEY, &Value::Map(h))
}

/// True if the keep-in marks, the height data, the rooms, the step-stencil
/// thicknesses or the zone cut-outs differ between `a` and `b`.
pub fn changed(a: &Board, b: &Board) -> bool {
    marks(a) != marks(b)
        || heights(a) != heights(b)
        || stencils(a) != stencils(b)
        || a.rooms != b.rooms
        || a.zone_cutouts != b.zone_cutouts
}

// Integer geometry in i128, so coordinates in nanometres cannot overflow the products.

type P = (i128, i128);

fn q(p: Point) -> P {
    (p.x as i128, p.y as i128)
}

fn cross(o: P, a: P, b: P) -> i128 {
    (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
}

/// `p` lies on the closed segment `a`-`b`.
fn on_segment(p: P, a: P, b: P) -> bool {
    cross(a, b, p) == 0
        && p.0 >= a.0.min(b.0)
        && p.0 <= a.0.max(b.0)
        && p.1 >= a.1.min(b.1)
        && p.1 <= a.1.max(b.1)
}

/// Closed segments `a`-`b` and `c`-`d` share a point.
fn segments_touch(a: P, b: P, c: P, d: P) -> bool {
    let (o1, o2) = (cross(a, b, c).signum(), cross(a, b, d).signum());
    let (o3, o4) = (cross(c, d, a).signum(), cross(c, d, b).signum());
    if o1 * o2 < 0 && o3 * o4 < 0 {
        return true;
    }
    on_segment(c, a, b) || on_segment(d, a, b) || on_segment(a, c, d) || on_segment(b, c, d)
}

/// Segments cross at a point interior to both (no touching at the ends).
fn segments_cross(a: P, b: P, c: P, d: P) -> bool {
    let (o1, o2) = (cross(a, b, c).signum(), cross(a, b, d).signum());
    let (o3, o4) = (cross(c, d, a).signum(), cross(c, d, b).signum());
    o1 * o2 < 0 && o3 * o4 < 0
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Side {
    Outside,
    Boundary,
    Inside,
}

/// Position of `p` against one closed ring (even-odd rule).
fn ring_side(p: P, ring: &[P]) -> Side {
    let n = ring.len();
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        if on_segment(p, a, b) {
            return Side::Boundary;
        }
        if (a.1 > p.1) != (b.1 > p.1) {
            // p.x < x of the edge at p.y, written without division.
            let lhs = (p.0 - a.0) * (b.1 - a.1);
            let rhs = (p.1 - a.1) * (b.0 - a.0);
            if (b.1 > a.1 && lhs < rhs) || (b.1 < a.1 && lhs > rhs) {
                inside = !inside;
            }
        }
    }
    if inside {
        Side::Inside
    } else {
        Side::Outside
    }
}

/// The region bounded by the first ring, minus the holes; boundary points count as inside.
fn region_side(p: P, rings: &[Vec<P>]) -> Side {
    let Some((outer, holes)) = rings.split_first() else { return Side::Outside };
    match ring_side(p, outer) {
        Side::Outside => Side::Outside,
        Side::Boundary => Side::Boundary,
        Side::Inside => {
            for h in holes {
                match ring_side(p, h) {
                    Side::Inside => return Side::Outside,
                    Side::Boundary => return Side::Boundary,
                    Side::Outside => {}
                }
            }
            Side::Inside
        }
    }
}

fn to_rings(outline: &[Vec<Point>]) -> Vec<Vec<P>> {
    outline.iter().map(|r| r.iter().map(|&p| q(p)).collect()).collect()
}

/// Every edge (a closed loop; a single point gives one degenerate edge).
fn edges(ring: &[P]) -> impl Iterator<Item = (P, P)> + '_ {
    (0..ring.len()).map(move |i| (ring[i], ring[(i + 1) % ring.len()]))
}

/// A shape overlaps the region: one of its points is inside, or an edge touches the outline.
pub fn overlaps(outline: &[Vec<Point>], shape: &[Point]) -> bool {
    let rings = to_rings(outline);
    let s: Vec<P> = shape.iter().map(|&p| q(p)).collect();
    if s.is_empty() || rings.is_empty() {
        return false;
    }
    if s.iter().any(|&p| region_side(p, &rings) != Side::Outside) {
        return true;
    }
    // Every ring vertex inside the shape (a shape with a hole-like cut-out, or an outline
    // wholly inside a shape), or any edge pair touching.
    let outer = &rings[0];
    if outer.iter().any(|&p| ring_side(p, &s) != Side::Outside) {
        return true;
    }
    edges(&s).any(|(a, b)| rings.iter().any(|r| edges(r).any(|(c, d)| segments_touch(a, b, c, d))))
}

/// A shape overlaps the interior of the region: mere boundary touching (shared edges or
/// vertices without entering the interior) does not count.
pub fn interior_overlaps(outline: &[Vec<Point>], shape: &[Point]) -> bool {
    let rings = to_rings(outline);
    let s: Vec<P> = shape.iter().map(|&p| q(p)).collect();
    if s.is_empty() || rings.is_empty() {
        return false;
    }
    if s.len() == 1 {
        return region_side(s[0], &rings) != Side::Outside;
    }
    if s.iter().any(|&p| region_side(p, &rings) == Side::Inside) {
        return true;
    }
    if rings.iter().any(|r| r.iter().any(|&p| ring_side(p, &s) == Side::Inside)) {
        return true;
    }
    if edges(&s).any(|(a, b)| rings.iter().any(|r| edges(r).any(|(c, d)| segments_cross(a, b, c, d)))) {
        return true;
    }
    let doubled: Vec<Vec<P>> = rings.iter().map(|r| r.iter().map(|&(x, y)| (2 * x, 2 * y)).collect()).collect();
    for (a, b) in edges(&s) {
        let dir = (b.0 - a.0, b.1 - a.1);
        let mut ts = vec![a, b];
        for r in &rings {
            ts.extend(r.iter().copied().filter(|&v| on_segment(v, a, b)));
        }
        ts.sort_by_key(|p| (p.0 - a.0) * dir.0 + (p.1 - a.1) * dir.1);
        for w in ts.windows(2) {
            if w[0] == w[1] {
                continue;
            }
            let mid = (w[0].0 + w[1].0, w[0].1 + w[1].1);
            if region_side(mid, &doubled) == Side::Inside {
                return true;
            }
        }
    }
    if s.len() >= 3
        && let Some(pt4) = polygon_interior_point_4x(&s)
    {
        let quad: Vec<Vec<P>> = rings.iter().map(|r| r.iter().map(|&(x, y)| (4 * x, 4 * y)).collect()).collect();
        if region_side(pt4, &quad) == Side::Inside {
            return true;
        }
    }
    false
}

fn polygon_interior_point_4x(s: &[P]) -> Option<P> {
    let mut ys: Vec<i128> = s.iter().map(|p| p.1).collect();
    ys.sort_unstable();
    ys.dedup();
    for w in ys.windows(2) {
        let y_mid2 = w[0] + w[1];
        let mut xs = Vec::new();
        for (a, b) in edges(s) {
            let (ay, by) = (2 * a.1, 2 * b.1);
            if (ay > y_mid2) != (by > y_mid2) {
                let x2 = 2 * a.0 + (y_mid2 - ay) * (b.0 - a.0) / (b.1 - a.1);
                xs.push(x2);
            }
        }
        xs.sort_unstable();
        if xs.len() >= 2 && xs[0] < xs[1] {
            return Some((xs[0] + xs[1], 2 * y_mid2));
        }
    }
    None
}

/// Every point of the closed chain `a` lies in the closed region bounded by `rings` (outer
/// first, then holes). Exact: a chain leaves the region only by crossing the outline properly
/// or by passing through the exterior between two points where it meets the outline, so each
/// piece between consecutive split points is tested at its midpoint.
fn ring_within(a: &[P], rings: &[Vec<P>]) -> bool {
    if a.is_empty() || rings.is_empty() {
        return false;
    }
    if !a.iter().all(|&p| region_side(p, rings) != Side::Outside) {
        return false;
    }
    // Doubled coordinates, so the midpoint of two points is an integer point.
    let doubled: Vec<Vec<P>> = rings.iter().map(|r| r.iter().map(|&(x, y)| (2 * x, 2 * y)).collect()).collect();
    for (s, e) in edges(a) {
        if rings.iter().any(|r| edges(r).any(|(c, d)| segments_cross(s, e, c, d))) {
            return false;
        }
        // Split points along the edge: its ends and every outline vertex lying on it. Sorting
        // by the projection onto the edge is exact for collinear points.
        let dir = (e.0 - s.0, e.1 - s.1);
        let mut ts = vec![s, e];
        for r in rings {
            ts.extend(r.iter().copied().filter(|&v| on_segment(v, s, e)));
        }
        ts.sort_by_key(|p| (p.0 - s.0) * dir.0 + (p.1 - s.1) * dir.1);
        for w in ts.windows(2) {
            if w[0] == w[1] {
                continue;
            }
            // Twice the midpoint, in doubled coordinates.
            let mid = (w[0].0 + w[1].0, w[0].1 + w[1].1);
            if region_side(mid, &doubled) == Side::Outside {
                return false;
            }
        }
    }
    true
}

/// A shape lies inside the region: its outline lies in the region, and no hole of the region
/// lies inside the shape (a shape around a hole would otherwise cover the hole's interior).
pub fn within(outline: &[Vec<Point>], shape: &[Point]) -> bool {
    let rings = to_rings(outline);
    let s: Vec<P> = shape.iter().map(|&p| q(p)).collect();
    if s.is_empty() || rings.is_empty() {
        return false;
    }
    if !ring_within(&s, &rings) {
        return false;
    }
    let shape_region = std::slice::from_ref(&s);
    rings[1..].iter().all(|h| !ring_within(h, shape_region))
}

/// The point lies in the closed region bounded by `outline` (its holes excluded); a point on
/// the outline counts as inside.
pub fn outline_contains(outline: &[Vec<Point>], p: Point) -> bool {
    region_side(q(p), &to_rings(outline)) != Side::Outside
}
