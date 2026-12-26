//! General board comparison (ARCH_IO_009, REQ_RUL_203). The [`compare`] function lists the
//! added, removed, and changed objects, nets, components, and design rules of two boards.
//!
//! The module is part of `ticad-model` because it needs [`Board`], and `ticad-project` cannot
//! depend on this crate without a dependency cycle.
//!
//! * The comparison matches objects by UUID, then by kind and geometry. A track that a user
//!   deleted and redrew identically therefore does not appear.
//! * It compares matched objects through the property tables ([`Reflect`]), then compares the
//!   data outside the tables.
//! * It compares values, never formatted text.
//! * It skips derived data: zone fills, text outline caches, cached anchor points, and
//!   generated table cells. [`BoardDiff::refill_needed`] reports that the fills need a refill.
//! * It also skips editor settings: grids, guides, origins, default sizes, and default styles.
//!
//! The two boards alone determine the entry order. The cost is linear in the number of
//! objects, apart from sorting.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use crate::annot::{Anchor, TextItem};
use crate::bundle::Bundle;
use crate::board::{Board, Footprint, Graphic, GraphicGeom, NetClass, NetId, Pad, PadShape, Shape, Track, TrackGeom, Via, Zone};
use crate::geom::{graphic_bbox, pad_bbox, track_bbox};
use crate::reflect::{Reflect, Value};
use crate::units::{fmt_mm, Point, Rect};

/// Each entry belongs to one section of the comparison.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Section {
    /// This section holds board objects and board-wide data such as the stackup and the title block.
    Object,
    Net,
    Component,
    /// This section holds design rules and constraints.
    Rule,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Change {
    Added,
    Removed,
    Changed,
}

/// A property difference holds the value on each side. A side without a value has `None`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PropDiff {
    pub name: String,
    pub a: Option<String>,
    pub b: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffEntry {
    pub section: Section,
    pub change: Change,
    /// Examples are "track", "footprint", "net", "component", "netclass", and "custom rule".
    pub kind: &'static str,
    /// The name is a reference, a net name, or a rule name. It is empty for an unnamed object.
    pub name: String,
    /// This is the object UUID on side `a`. Additions and non-object entries have `None`.
    pub uuid_a: Option<String>,
    /// This is the object UUID on side `b`. Removals and non-object entries have `None`.
    pub uuid_b: Option<String>,
    /// A changed entry lists the differing properties. The list is empty for other entries.
    pub props: Vec<PropDiff>,
    /// The location is the object centre on side `b`, or on side `a` for a removal. Design
    /// rules and board-wide data have no position, so the location is the board centre.
    pub location: Point,
}

/// [`compare`] returns this list of differences.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BoardDiff {
    /// The list is sorted by section, kind, name, and location.
    pub entries: Vec<DiffEntry>,
    /// This is true when the zone fills differ, or when copper, the board outline, the board
    /// setup, a net class, or a custom rule changed. A change of a lock, or of footprint data
    /// outside copper and the board outline, does not set it. The comparison never lists fills
    /// as entries.
    pub refill_needed: bool,
}

impl BoardDiff {
    /// This is true when no object, net, component, or rule differs. A stale zone fill does not count.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// This function compares board `a` (the older side) with board `b` (the newer side).
pub fn compare(a: &Board, b: &Board) -> BoardDiff {
    let mut cx = Cx::new(a, b);
    // The footprint, track, via, and graphic passes run first. They fill the UUID map that
    // later passes use for groups, anchors, and variants.
    cx.footprints();
    cx.tracks();
    cx.vias();
    cx.graphics();
    cx.zones();
    cx.other_objects();
    cx.bundles();
    cx.board_data();
    cx.nets();
    cx.components();
    cx.rules();
    let mut entries = cx.out;
    entries.sort_by(|x, y| {
        (x.section, x.kind, &x.name, x.location.x, x.location.y, x.change)
            .cmp(&(y.section, y.kind, &y.name, y.location.x, y.location.y, y.change))
            .then_with(|| (&x.uuid_a, &x.uuid_b).cmp(&(&y.uuid_a, &y.uuid_b)))
    });
    BoardDiff { entries, refill_needed: cx.refill }
}

/// This holds the matched pairs and the items found on one side only.
struct Matched<'a, T> {
    pairs: Vec<(&'a T, &'a T)>,
    removed: Vec<&'a T>,
    added: Vec<&'a T>,
}

/// This function matches items by UUID, then matches the rest in order by geometry key.
fn match_items<'a, T>(
    a: impl Iterator<Item = &'a T>,
    b: impl Iterator<Item = &'a T>,
    uuid: impl Fn(&T) -> &str,
    key_a: impl Fn(&T) -> String,
    key_b: impl Fn(&T) -> String,
) -> Matched<'a, T> {
    let a: Vec<&T> = a.collect();
    let b: Vec<&T> = b.collect();
    let mut by_uuid: HashMap<&str, usize> = HashMap::new();
    for (i, x) in a.iter().enumerate() {
        if !uuid(x).is_empty() {
            by_uuid.entry(uuid(x)).or_insert(i);
        }
    }
    let mut used = vec![false; a.len()];
    let mut pairs = Vec::new();
    let mut rest_b = Vec::new();
    for &y in &b {
        match by_uuid.get(uuid(y)) {
            Some(&i) if !used[i] => {
                used[i] = true;
                pairs.push((a[i], y));
            }
            _ => rest_b.push(y),
        }
    }
    let mut by_key: HashMap<String, VecDeque<usize>> = HashMap::new();
    if !rest_b.is_empty() {
        for (i, x) in a.iter().enumerate().filter(|(i, _)| !used[*i]) {
            by_key.entry(key_a(x)).or_default().push_back(i);
        }
    }
    let mut added = Vec::new();
    for y in rest_b {
        match by_key.get_mut(&key_b(y)).and_then(VecDeque::pop_front) {
            Some(i) => {
                used[i] = true;
                pairs.push((a[i], y));
            }
            None => added.push(y),
        }
    }
    let removed = a.iter().enumerate().filter(|(i, _)| !used[*i]).map(|(_, x)| *x).collect();
    Matched { pairs, removed, added }
}

/// This function reduces an angle to [0, 360) and rounds to a millionth of a degree.
/// The rounding removes arithmetic noise.
fn norm_angle(deg: f64) -> f64 {
    let v = (deg.rem_euclid(360.0) * 1e6).round() / 1e6;
    if v >= 360.0 { 0.0 } else { v }
}

fn same_float(x: f64, y: f64) -> bool {
    x == y || (x - y).abs() <= 1e-9 * x.abs().max(y.abs()).max(1.0)
}

fn same_value(x: &Value, y: &Value) -> bool {
    match (x, y) {
        (Value::Float(p), Value::Float(q)) | (Value::OptFloat(Some(p)), Value::OptFloat(Some(q))) => same_float(*p, *q),
        (Value::Angle(p), Value::Angle(q)) | (Value::OptAngle(Some(p)), Value::OptAngle(Some(q))) => norm_angle(*p) == norm_angle(*q),
        _ => x == y,
    }
}

fn point_text(p: Point) -> String {
    format!("{},{}", fmt_mm(p.x), fmt_mm(p.y))
}

fn prop(name: impl Into<String>, a: impl Into<Option<String>>, b: impl Into<Option<String>>) -> PropDiff {
    PropDiff { name: name.into(), a: a.into(), b: b.into() }
}

/// This records a difference in data that has no useful text form.
fn opaque(name: impl Into<String>) -> PropDiff {
    prop(name, None, None)
}

/// This function records a [`PropDiff`] when the two values differ.
fn field<T: PartialEq + ?Sized>(out: &mut Vec<PropDiff>, name: &str, a: &T, b: &T, show: impl Fn(&T) -> String) {
    if a != b {
        out.push(prop(name, show(a), show(b)));
    }
}

fn debug<T: std::fmt::Debug + ?Sized>(v: &T) -> String {
    format!("{v:?}")
}

fn order(a: &mut Point, b: &mut Point) {
    if (b.x, b.y) < (a.x, a.y) {
        std::mem::swap(a, b);
    }
}

/// This function starts a closed ring at the lowest point and fixes the winding direction.
/// Two drawings of one outline then compare equal.
fn canon_ring(ring: &mut [Point]) {
    let Some(start) = (0..ring.len()).min_by_key(|&i| (ring[i].x, ring[i].y)) else { return };
    ring.rotate_left(start);
    let n = ring.len();
    if n > 2 && (ring[n - 1].x, ring[n - 1].y) < (ring[1].x, ring[1].y) {
        ring[1..].reverse();
    }
}

fn canon_geom(g: &mut GraphicGeom) {
    match g {
        GraphicGeom::Simple(Shape::Segment { a, b }) => order(a, b),
        GraphicGeom::Simple(Shape::Arc { start, end, .. }) => order(start, end),
        GraphicGeom::Simple(Shape::Rect { a, b }) => {
            let (lo, hi) = (Point::new(a.x.min(b.x), a.y.min(b.y)), Point::new(a.x.max(b.x), a.y.max(b.y)));
            (*a, *b) = (lo, hi);
        }
        GraphicGeom::Simple(Shape::Circle { .. }) => {}
        GraphicGeom::Poly(ring) => canon_ring(ring),
        GraphicGeom::Text { item, .. } => normalize_text(item),
    }
}

fn normalize_text(t: &mut TextItem) {
    t.uuid.clear();
    t.outline = None;
    t.angle = norm_angle(t.angle);
}

fn normalize_track(t: &mut Track) {
    match &mut t.geom {
        TrackGeom::Segment { a, b } => order(a, b),
        TrackGeom::Arc { start, end, .. } => order(start, end),
    }
}

fn map_prims(shape: &mut PadShape, f: &mut impl FnMut(&mut Graphic)) {
    if let PadShape::Custom { prims, .. } = shape {
        prims.iter_mut().for_each(f);
    }
}

/// This function collects every point of a graphic.
fn graphic_points<'a>(g: &'a mut GraphicGeom, out: &mut Vec<&'a mut Point>) {
    match g {
        GraphicGeom::Simple(Shape::Segment { a, b } | Shape::Rect { a, b }) => out.extend([a, b]),
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => out.extend([start, mid, end]),
        GraphicGeom::Simple(Shape::Circle { center, .. }) => out.push(center),
        GraphicGeom::Poly(ring) => out.extend(ring.iter_mut()),
        GraphicGeom::Text { item, .. } => out.push(&mut item.at),
    }
}

/// This function moves the pads and graphics of a footprint from the current pose to the pose `to`.
fn move_to(f: &mut Footprint, to: (Point, f64)) {
    let (from, turn) = ((f.pos, f.angle), to.1 - f.angle);
    let xf = |p: Point| (p - from.0).rotated(-from.1).rotated(to.1) + to.0;
    let move_graphic = |g: &mut Graphic| {
        // Turning a rectangle off the right angles keeps the two corners only.
        let mut pts = Vec::new();
        graphic_points(&mut g.geom, &mut pts);
        for p in pts {
            *p = xf(*p);
        }
        if let GraphicGeom::Text { item, .. } = &mut g.geom {
            item.angle += turn;
        }
    };
    for p in &mut f.pads {
        p.pos = xf(p.pos);
        p.angle += turn;
        map_prims(&mut p.shape, &mut |g| move_graphic(g));
    }
    f.graphics.iter_mut().for_each(move_graphic);
    for field in &mut f.fields {
        field.style.angle += turn;
    }
    f.pos = to.0;
    f.angle = to.1;
}

/// These are the pad properties that a flip to the other side does not change.
const FLIP_KEEPS: [&str; 15] = [
    "Number", "Pad_Type", "Fab_Property", "Size", "Net", "Clearance", "Mask_Margin", "Paste_Margin", "Paste_Ratio",
    "Thermal_Gap", "Thermal_Bridge_Width", "Zone_Connection", "Drill_Size", "Drill_Tolerance", "Drill_Symbol",
];

/// This function writes a rectangle as the polygon of the same four corners, because a turn
/// off the right angles leaves only the polygon form.
fn rect_to_poly(g: &mut Graphic) {
    if let GraphicGeom::Simple(Shape::Rect { a, b }) = g.geom {
        g.geom = GraphicGeom::Poly(vec![a, Point::new(b.x, a.y), b, Point::new(a.x, b.y)]);
    }
}

/// This function compares two sets of graphics. Order and UUIDs are not differences, and nor
/// is a rounding distance between the points of two graphics with one UUID.
fn graphics_differ(a: &[Graphic], b: &[Graphic]) -> bool {
    let canon = |g: &Graphic| {
        let mut g = g.clone();
        g.uuid.clear();
        canon_geom(&mut g.geom);
        g
    };
    let key = |g: &Graphic| debug(&canon(g));
    let m = match_items(a.iter(), b.iter(), |g| &g.uuid, key, key);
    // Custom pad primitives have no UUID, so a rounding distance leaves them unmatched by the
    // exact key. The second pass pairs them by distance.
    let mut removed = m.removed;
    for y in m.added {
        match removed.iter().position(|x| close(x, y)) {
            Some(i) => {
                // `remove` keeps the order, so the next match is usually near the front.
                removed.remove(i);
            }
            None => return true,
        }
    }
    let close_pair = |(x, y): (&Graphic, &Graphic)| close(x, y);
    !removed.is_empty() || !m.pairs.into_iter().all(close_pair)
}

/// This function tells whether two graphics differ only by a rounding distance between points.
fn close(a: &Graphic, b: &Graphic) -> bool {
    let (mut x, mut y) = (a.clone(), b.clone());
    x.uuid.clear();
    y.uuid.clear();
    let (mut px, mut py) = (Vec::new(), Vec::new());
    graphic_points(&mut x.geom, &mut px);
    graphic_points(&mut y.geom, &mut py);
    if px.len() == py.len() {
        for (p, q) in px.into_iter().zip(py) {
            if (p.x - q.x).abs() <= 3 && (p.y - q.y).abs() <= 3 {
                *q = *p;
            }
        }
    }
    canon_geom(&mut x.geom);
    canon_geom(&mut y.geom);
    x == y
}

struct Cx<'a> {
    a: &'a Board,
    b: &'a Board,
    /// This maps each net id of `b` to the common numbering: the ids of `a`, then the nets new in `b`.
    net_map: Vec<NetId>,
    net_names: Vec<String>,
    same_nets: bool,
    /// This maps the UUID of a `b` object matched by geometry to the UUID in `a`.
    uuid_map: HashMap<String, String>,
    footprint_pairs: Vec<(&'a Footprint, &'a Footprint)>,
    footprints_removed: Vec<&'a Footprint>,
    footprints_added: Vec<&'a Footprint>,
    centre: Point,
    out: Vec<DiffEntry>,
    refill: bool,
}

fn centre_of(r: Rect) -> Point {
    if r.is_empty() { Point::ZERO } else { Point::new((r.min.x + r.max.x) / 2, (r.min.y + r.max.y) / 2) }
}

fn ring_bbox<'p>(points: impl Iterator<Item = &'p Point>) -> Rect {
    points.fold(Rect::EMPTY, |r, p| r.union(&Rect { min: *p, max: *p }))
}

impl<'a> Cx<'a> {
    fn new(a: &'a Board, b: &'a Board) -> Cx<'a> {
        let mut net_names: Vec<String> = a.nets.as_ref().clone();
        let mut index: HashMap<&str, NetId> = a.nets.iter().enumerate().map(|(i, n)| (n.as_str(), NetId(i as u32))).collect();
        let net_map: Vec<NetId> = b
            .nets
            .iter()
            .map(|n| {
                *index.entry(n.as_str()).or_insert_with(|| {
                    net_names.push(n.clone());
                    NetId(net_names.len() as u32 - 1)
                })
            })
            .collect();
        let same_nets = net_map.iter().enumerate().all(|(i, n)| n.0 as usize == i);
        let mut outline = Rect::EMPTY;
        for g in b.graphics.iter().filter(|g| g.layer == crate::layer::LayerId::EDGE_CUTS) {
            outline = outline.union(&graphic_bbox(g));
        }
        Cx {
            a,
            b,
            net_map,
            net_names,
            same_nets,
            uuid_map: HashMap::new(),
            footprint_pairs: Vec::new(),
            footprints_removed: Vec::new(),
            footprints_added: Vec::new(),
            centre: centre_of(outline),
            out: Vec::new(),
            refill: false,
        }
    }

    fn net(&self, n: NetId) -> NetId {
        self.net_map.get(n.0 as usize).copied().unwrap_or(n)
    }

    fn net_name(&self, n: NetId) -> &str {
        self.net_names.get(n.0 as usize).map_or("", String::as_str)
    }

    fn uuid(&self, u: &str) -> String {
        self.uuid_map.get(u).cloned().unwrap_or_else(|| u.to_owned())
    }

    fn show(&self, v: &Value) -> String {
        let opt = |x: Option<String>| x.unwrap_or_else(|| "unset".to_owned());
        match v {
            Value::Bool(x) => x.to_string(),
            Value::Int(x) => x.to_string(),
            Value::Float(x) => x.to_string(),
            Value::Str(x) => x.clone(),
            Value::Length(x) => fmt_mm(*x),
            Value::OptLength(x) => opt(x.map(fmt_mm)),
            Value::Angle(x) => norm_angle(*x).to_string(),
            Value::OptAngle(x) => opt(x.map(|x| norm_angle(x).to_string())),
            Value::OptFloat(x) => opt(x.map(|x| x.to_string())),
            Value::Point(p) => point_text(*p),
            Value::Size(x, y) => format!("{}x{}", fmt_mm(*x), fmt_mm(*y)),
            Value::Net(n) => self.net_name(*n).to_owned(),
            Value::Layer(l) => l.name(),
            Value::Layers(s) => s.iter().map(|l| l.name()).collect::<Vec<_>>().join(","),
        }
    }

    /// This method lists the property-table differences. The caller renumbers the nets of `y` first.
    fn table<T: Reflect>(&self, x: &T, y: &T, prefix: &str, out: &mut Vec<PropDiff>) {
        for p in T::properties().iter().filter(|p| p.name != "UUID") {
            let (va, vb) = ((p.get)(x), (p.get)(y));
            if !same_value(&va, &vb) {
                out.push(prop(format!("{prefix}{}", p.name), self.show(&va), self.show(&vb)));
            }
        }
    }

    /// Some kinds have no lock field. The lock set of the board records their locks.
    fn lock(&self, ua: &str, ub: &str, props: &mut Vec<PropDiff>) {
        let (x, y) = (self.a.locks.contains(ua), self.b.locks.contains(ub));
        if x != y && !props.iter().any(|p| p.name == "Locked") {
            props.push(prop("Locked", x.to_string(), y.to_string()));
        }
    }

    fn push(&mut self, (section, change, kind): (Section, Change, &'static str), name: String, location: Point, uuids: (Option<&str>, Option<&str>), props: Vec<PropDiff>) {
        self.out.push(DiffEntry { section, change, kind, name, uuid_a: uuids.0.map(str::to_owned), uuid_b: uuids.1.map(str::to_owned), props, location });
    }

    fn changed(&mut self, kind: &'static str, name: String, location: Point, ua: &str, ub: &str, props: Vec<PropDiff>) {
        if !props.is_empty() {
            self.push((Section::Object, Change::Changed, kind), name, location, (Some(ua), Some(ub)), props);
        }
    }

    /// This method matches one kind, reports the objects on one side only, and returns the pairs.
    fn objects<T>(
        &mut self,
        kind: &'static str,
        items: (impl Iterator<Item = &'a T>, impl Iterator<Item = &'a T>),
        uuid: fn(&T) -> &str,
        keys: (impl Fn(&T) -> String, impl Fn(&T) -> String),
        // The flag is `true` for an object of side `b`.
        describe: impl Fn(&T, bool) -> (String, Point),
    ) -> Matched<'a, T>
    where
        T: 'a,
    {
        let m = match_items(items.0, items.1, uuid, keys.0, keys.1);
        for (x, y) in &m.pairs {
            if uuid(x) != uuid(y) && !uuid(y).is_empty() {
                self.uuid_map.insert(uuid(y).to_owned(), uuid(x).to_owned());
            }
        }
        for x in &m.removed {
            let (name, at) = describe(x, false);
            self.push((Section::Object, Change::Removed, kind), name, at, (Some(uuid(x)), None), Vec::new());
        }
        for y in &m.added {
            let (name, at) = describe(y, true);
            self.push((Section::Object, Change::Added, kind), name, at, (None, Some(uuid(y))), Vec::new());
        }
        m
    }

    fn footprints(&mut self) {
        let key = |f: &Footprint| format!("{} {:?} {:?}", f.lib_id, f.layer, f.pos);
        let m = self.objects(
            "footprint",
            (self.a.footprints.iter(), self.b.footprints.iter()),
            |f| &f.uuid,
            (key, key),
            |f, _| (f.reference.clone(), f.pos),
        );
        for &(x, y) in &m.pairs {
            // An unchanged footprint needs no copy.
            if self.same_nets && x == y {
                if self.a.locks.contains(&x.uuid) != self.b.locks.contains(&y.uuid) {
                    let mut props = Vec::new();
                    self.lock(&x.uuid, &y.uuid, &mut props);
                    self.changed("footprint", y.reference.clone(), y.pos, &x.uuid, &y.uuid, props);
                }
                continue;
            }
            let props = self.footprint_props(x, y);
            if !props.is_empty() {
                self.refill = self.refill || self.footprint_affects_fill(x, y);
            }
            self.changed("footprint", y.reference.clone(), y.pos, &x.uuid, &y.uuid, props);
        }
        if !m.added.is_empty() || !m.removed.is_empty() {
            self.refill = true;
        }
        self.footprint_pairs = m.pairs;
        self.footprints_removed = m.removed;
        self.footprints_added = m.added;
    }

    /// This method tells whether a changed footprint differs in data that a zone fill can use.
    /// It compares copies without the graphics, fields, and barcodes outside copper and the
    /// board outline, and without the text data and the assembly data.
    fn footprint_affects_fill(&mut self, x: &Footprint, y: &Footprint) -> bool {
        let (mut x, mut y) = (x.clone(), y.clone());
        for f in [&mut x, &mut y] {
            let private = &f.private_layers;
            f.graphics.retain(|g| affects_fill(g.layer) && !private.contains(&g.layer));
            f.fields.retain(|v| v.visible && affects_fill(v.layer));
            f.barcodes.retain(|c| affects_fill(c.layer));
        }
        // Copper text can show the reference or the value.
        let shows = |name: &str| {
            [&x, &y].iter().any(|f| {
                f.fields.iter().any(|v| v.name == name)
                    || f.graphics.iter().any(|g| matches!(&g.geom, GraphicGeom::Text { item, .. } if item.text.contains("${")))
            })
        };
        let (reference, value) = (shows("Reference"), shows("Value"));
        if !reference {
            y.reference.clone_from(&x.reference);
        }
        if !value {
            y.value.clone_from(&x.value);
        }
        y.locked = x.locked;
        y.lib_id.clone_from(&x.lib_id);
        y.attrs.clone_from(&x.attrs);
        y.heights.clone_from(&x.heights);
        y.mask_paste.clone_from(&x.mask_paste);
        y.private_layers.clone_from(&x.private_layers);
        y.description.clone_from(&x.description);
        y.keywords.clone_from(&x.keywords);
        y.datasheet.clone_from(&x.datasheet);
        y.sheet_path.clone_from(&x.sheet_path);
        y.symbol_path.clone_from(&x.symbol_path);
        // The lock set of the board can still report a lock.
        self.footprint_props(&x, &y).iter().any(|p| p.name != "Locked")
    }

    fn footprint_props(&mut self, x: &Footprint, y: &Footprint) -> Vec<PropDiff> {
        let mut x = x.clone();
        let mut y = y.clone();
        let (ua, ub) = (x.uuid.clone(), y.uuid.clone());
        for p in &mut y.pads {
            p.net = self.net(p.net);
            map_prims(&mut p.shape, &mut |g| g.net = self.net(g.net));
        }
        for g in &mut y.graphics {
            g.net = self.net(g.net);
        }
        for z in &mut y.zones {
            z.net = self.net(z.net);
        }
        let mut props = Vec::new();
        self.table(&x, &y, "", &mut props);
        self.lock(&ua, &ub, &mut props);
        for f in [&mut x, &mut y] {
            f.graphics.iter_mut().for_each(rect_to_poly);
            f.pads.iter_mut().for_each(|p| map_prims(&mut p.shape, &mut rect_to_poly));
        }
        // A flip mirrors pads and graphics. The layer change reports the flip, and the code below
        // compares only the data that a flip does not move.
        let flipped = x.layer != y.layer;
        if !flipped {
            let to = (x.pos, x.angle);
            if (y.pos, y.angle) != to {
                move_to(&mut y, to);
            }
        }
        y.pos = x.pos;
        y.angle = x.angle;
        y.layer = x.layer;

        // Pads match by UUID, then by number and place.
        let key = |p: &Pad| format!("{} {:?}", p.number, p.pos);
        let pads = match_items(x.pads.iter(), y.pads.iter(), |p| &p.uuid, key, key);
        for p in &pads.removed {
            props.push(prop(format!("Pad {}", p.number), "present".to_owned(), None));
        }
        for p in &pads.added {
            props.push(prop(format!("Pad {}", p.number), None, "present".to_owned()));
        }
        let mut pairs: Vec<(Pad, Pad)> = pads.pairs.iter().map(|(p, q)| ((*p).clone(), (*q).clone())).collect();
        pairs.sort_by(|p, q| (&p.0.number, p.0.pos.x, p.0.pos.y).cmp(&(&q.0.number, q.0.pos.x, q.0.pos.y)));
        for (mut p, mut q) in pairs {
            if q.uuid != p.uuid {
                self.uuid_map.insert(q.uuid.clone(), p.uuid.clone());
            }
            let prefix = format!("Pad {}: ", p.number);
            q.uuid = p.uuid.clone();
            if (p.pos.x - q.pos.x).abs() <= 3 && (p.pos.y - q.pos.y).abs() <= 3 {
                q.pos = p.pos;
            }
            for pad in [&mut p, &mut q] {
                pad.angle = norm_angle(pad.angle);
                pad.unused.zone_connections = Default::default();
            }
            if let (PadShape::Custom { prims: m, .. }, PadShape::Custom { prims: n, .. }) = (&mut p.shape, &mut q.shape)
                && !graphics_differ(m, n)
            {
                n.clone_from(m);
            }
            if flipped {
                let mut all = Vec::new();
                self.table(&p, &q, "", &mut all);
                for mut d in all.into_iter().filter(|d| FLIP_KEEPS.contains(&d.name.as_str())) {
                    d.name.insert_str(0, &prefix);
                    props.push(d);
                }
                continue;
            }
            if p == q {
                continue;
            }
            let before = props.len();
            self.table(&p, &q, &prefix, &mut props);
            field(&mut props, &format!("{prefix}Shape"), &p.shape, &q.shape, debug);
            if props.len() == before {
                props.push(opaque(format!("{prefix}Other")));
            }
        }

        // Fields match by name. The property table holds Reference and Value, and this loop compares the poses.
        let names: BTreeSet<&str> = x.fields.iter().chain(&y.fields).map(|f| f.name.as_str()).collect();
        for name in names {
            let find = |f: &Footprint| {
                f.fields.iter().find(|v| v.name == name).map(|v| {
                    let mut v = v.clone();
                    // A `ki_` library attribute has no pose in a board file, so a save drops
                    // the angle that a turn of the footprint gave it.
                    v.style.angle = if name.starts_with("ki_") { 0.0 } else { norm_angle(v.style.angle) };
                    if v.is_fixed() {
                        v.text.clear();
                    }
                    v
                })
            };
            let (m, mut n) = (find(&x), find(&y));
            if flipped {
                if m.as_ref().map(|f| &f.text) != n.as_ref().map(|f| &f.text) {
                    props.push(prop(format!("Field {name}"), m.map(|f| f.text), n.map(|f| f.text)));
                }
                continue;
            }
            if let (Some(m), Some(n)) = (&m, &mut n) {
                // Turning the field back leaves arithmetic noise only.
                if (norm_angle(m.style.angle - n.style.angle + 1e-3)) < 2e-3 {
                    n.style.angle = m.style.angle;
                }
            }
            if m != n {
                props.push(prop(format!("Field {name}"), m.map(|f| f.text), n.map(|f| f.text)));
            }
        }

        // The comparison treats graphics as a set and ignores order and UUIDs. A flip mirrors
        // them, so for a flipped footprint only their number is compared.
        let differ = if flipped { x.graphics.len() != y.graphics.len() } else { graphics_differ(&x.graphics, &y.graphics) };
        if differ {
            props.push(prop("Graphics", x.graphics.len().to_string(), y.graphics.len().to_string()));
        }

        field(&mut props, "Attributes", &x.attrs, &y.attrs, debug);
        field(&mut props, "Component_Class", &x.component_class, &y.component_class, |c| c.join(","));
        field(&mut props, "Description", &x.description, &y.description, String::clone);
        field(&mut props, "Keywords", &x.keywords, &y.keywords, String::clone);
        field(&mut props, "Datasheet", &x.datasheet, &y.datasheet, String::clone);
        field(&mut props, "Sheet_Path", &x.sheet_path, &y.sheet_path, String::clone);
        field(&mut props, "Symbol_Path", &x.symbol_path, &y.symbol_path, String::clone);
        field(&mut props, "Private_Layers", &x.private_layers, &y.private_layers, debug);

        // The last step catches every remaining field.
        if !flipped {
            y.uuid = x.uuid.clone();
            for f in [&mut x, &mut y] {
                f.pads.clear();
                f.graphics.clear();
                f.fields.clear();
                for z in &mut f.zones {
                    z.fills = Default::default();
                    z.uuid.clear();
                }
                for c in &mut f.barcodes {
                    c.uuid.clear();
                }
            }
            field(&mut props, "Zones", &x.zones, &y.zones, |z| z.len().to_string());
            field(&mut props, "Barcodes", &x.barcodes, &y.barcodes, |c| c.len().to_string());
            if props.is_empty() {
                x.zones.clear();
                y.zones.clear();
                if x != y {
                    props.push(opaque("Other"));
                }
            }
        }
        props
    }

    fn tracks(&mut self) {
        let key = |t: &Track, net: NetId| {
            let mut t = t.clone();
            normalize_track(&mut t);
            format!("{:?} {:?} {}", t.layer, t.geom, net.0)
        };
        let m = self.objects(
            "track",
            (self.a.tracks.iter(), self.b.tracks.iter()),
            |t| &t.uuid,
            (|t: &Track| key(t, t.net), {
                let map = self.net_map.clone();
                move |t: &Track| key(t, map.get(t.net.0 as usize).copied().unwrap_or(t.net))
            }),
            {
                let (a, b) = (self.a, self.b);
                move |t: &Track, b_side| ((if b_side { b } else { a }).net_name(t.net).to_owned(), centre_of(track_bbox(t)))
            },
        );
        self.refill |= !m.added.is_empty() || !m.removed.is_empty();
        for (x, y) in m.pairs {
            if self.same_nets && x == y && self.a.locks.contains(&x.uuid) == self.b.locks.contains(&y.uuid) {
                continue;
            }
            let (mut p, mut q) = (x.clone(), y.clone());
            q.net = self.net(q.net);
            q.uuid = p.uuid.clone();
            normalize_track(&mut p);
            normalize_track(&mut q);
            let mut props = Vec::new();
            self.table(&p, &q, "", &mut props);
            if let (TrackGeom::Arc { mid: m, .. }, TrackGeom::Arc { mid: n, .. }) = (&p.geom, &q.geom) {
                field(&mut props, "Mid", m, n, |p| point_text(*p));
            }
            self.lock(&x.uuid, &y.uuid, &mut props);
            if props.is_empty() && p != q {
                props.push(opaque("Geometry"));
            }
            self.refill |= more_than_lock(&props);
            let name = self.net_name(q.net).to_owned();
            self.changed("track", name, centre_of(track_bbox(y)), &x.uuid, &y.uuid, props);
        }
    }

    fn vias(&mut self) {
        let key = |v: &Via, net: NetId| format!("{:?} {:?} {}", v.pos, v.layers, net.0);
        let map = self.net_map.clone();
        let (a, b) = (self.a, self.b);
        let m = self.objects(
            "via",
            (self.a.vias.iter(), self.b.vias.iter()),
            |v| &v.uuid,
            (|v: &Via| key(v, v.net), move |v: &Via| key(v, map.get(v.net.0 as usize).copied().unwrap_or(v.net))),
            move |v: &Via, b_side| ((if b_side { b } else { a }).net_name(v.net).to_owned(), v.pos),
        );
        self.refill |= !m.added.is_empty() || !m.removed.is_empty();
        for (x, y) in m.pairs {
            if self.same_nets && x == y && self.a.locks.contains(&x.uuid) == self.b.locks.contains(&y.uuid) {
                continue;
            }
            let (mut p, mut q) = (x.clone(), y.clone());
            q.net = self.net(q.net);
            q.uuid = p.uuid.clone();
            p.unused.zone_connections = Default::default();
            q.unused.zone_connections = Default::default();
            let mut props = Vec::new();
            self.table(&p, &q, "", &mut props);
            self.lock(&x.uuid, &y.uuid, &mut props);
            if props.is_empty() && p != q {
                props.push(opaque("Other"));
            }
            self.refill |= more_than_lock(&props);
            let name = self.net_name(q.net).to_owned();
            self.changed("via", name, y.pos, &x.uuid, &y.uuid, props);
        }
    }

    fn graphics(&mut self) {
        let key = |g: &Graphic| {
            let mut geom = g.geom.clone();
            canon_geom(&mut geom);
            if let GraphicGeom::Text { item, .. } = &mut geom {
                item.uuid.clear();
            }
            format!("{:?} {geom:?}", g.layer)
        };
        let m = self.objects(
            "graphic",
            (self.a.graphics.iter(), self.b.graphics.iter()),
            |g| &g.uuid,
            (key, key),
            |g, _| (g.layer.name(), centre_of(graphic_bbox(g))),
        );
        self.refill |= m.added.iter().chain(&m.removed).any(|g| affects_fill(g.layer));
        for (x, y) in m.pairs {
            if self.same_nets && x == y && self.a.locks.contains(&x.uuid) == self.b.locks.contains(&y.uuid) {
                continue;
            }
            let (mut p, mut q) = (x.clone(), y.clone());
            q.net = self.net(q.net);
            q.uuid = p.uuid.clone();
            canon_geom(&mut p.geom);
            canon_geom(&mut q.geom);
            let mut props = Vec::new();
            self.table(&p, &q, "", &mut props);
            field(&mut props, "Geometry", &p.geom, &q.geom, debug);
            self.lock(&x.uuid, &y.uuid, &mut props);
            self.refill |= more_than_lock(&props) && (affects_fill(x.layer) || affects_fill(y.layer));
            self.changed("graphic", y.layer.name(), centre_of(graphic_bbox(y)), &x.uuid, &y.uuid, props);
        }
    }

    fn zones(&mut self) {
        let key = |z: &Zone| {
            let mut rings = z.outline.clone();
            rings.iter_mut().for_each(|r| canon_ring(r));
            format!("{:?} {rings:?}", z.layers)
        };
        let m = self.objects(
            "zone",
            (self.a.zones.iter(), self.b.zones.iter()),
            |z| &z.uuid,
            (key, key),
            |z, _| (z.name.clone(), centre_of(ring_bbox(z.outline.iter().flatten()))),
        );
        self.refill |= !m.added.is_empty() || !m.removed.is_empty();
        for (x, y) in m.pairs {
            let (mut p, mut q) = (x.clone(), y.clone());
            self.refill |= p.fills != q.fills;
            q.net = self.net(q.net);
            q.uuid = p.uuid.clone();
            for z in [&mut p, &mut q] {
                z.fills = Default::default();
                z.outline.iter_mut().for_each(|r| canon_ring(r));
            }
            let mut props = Vec::new();
            self.table(&p, &q, "", &mut props);
            field(&mut props, "Outline", &p.outline, &q.outline, |o| format!("{} points", o.iter().map(Vec::len).sum::<usize>()));
            field(&mut props, "Keepout", &p.keepout, &q.keepout, debug);
            field(&mut props, "Teardrop", &p.teardrop, &q.teardrop, bool::to_string);
            field(&mut props, "Smoothing", &p.smoothing, &q.smoothing, debug);
            let (ua, ub) = (x.uuid.as_str(), y.uuid.as_str());
            field(&mut props, "Room", &self.a.rooms.get(ua), &self.b.rooms.get(ub), debug);
            field(&mut props, "Cutouts", &self.a.zone_cutouts.get(ua), &self.b.zone_cutouts.get(ub), debug);
            field(&mut props, "Fill_Style", &self.a.zone_fill_styles.get(ua), &self.b.zone_fill_styles.get(ub), debug);
            field(&mut props, "Degassing", &self.a.zone_degassing.get(ua), &self.b.zone_degassing.get(ub), debug);
            self.lock(ua, ub, &mut props);
            if props.is_empty() && p != q {
                props.push(opaque("Other"));
            }
            self.refill |= more_than_lock(&props);
            self.changed("zone", y.name.clone(), centre_of(ring_bbox(y.outline.iter().flatten())), ua, ub, props);
        }
    }

    /// This method compares a kind with no special cases: normalise, read the property table, then compare the rest.
    fn simple<T>(
        &mut self,
        kind: &'static str,
        items: (impl Iterator<Item = &'a T>, impl Iterator<Item = &'a T>),
        uuid: fn(&T) -> &str,
        // `normal` copies an object and clears the UUID. It maps references into `a` and drops
        // derived data. The flag is `true` for side `b`.
        normal: impl Fn(&Self, &T, bool) -> T,
        describe: impl Fn(&T) -> (String, Point),
        // Tells whether a zone fill can depend on the object.
        affects: impl Fn(&T) -> bool,
    ) where
        T: 'a + Reflect + PartialEq + std::fmt::Debug,
    {
        let (keys_a, keys_b): (HashMap<*const T, String>, HashMap<*const T, String>);
        let (a_items, b_items): (Vec<&T>, Vec<&T>) = (items.0.collect(), items.1.collect());
        keys_a = a_items.iter().map(|x| (*x as *const T, debug(&normal(self, x, false)))).collect();
        keys_b = b_items.iter().map(|x| (*x as *const T, debug(&normal(self, x, true)))).collect();
        let m = self.objects(
            kind,
            (a_items.into_iter(), b_items.into_iter()),
            uuid,
            (move |x: &T| keys_a[&(x as *const T)].clone(), move |x: &T| keys_b[&(x as *const T)].clone()),
            |x, _| describe(x),
        );
        self.refill |= m.added.iter().chain(&m.removed).any(|x| affects(x));
        for (x, y) in m.pairs {
            let (p, q) = (normal(self, x, false), normal(self, y, true));
            let mut props = Vec::new();
            self.table(&p, &q, "", &mut props);
            if props.is_empty() && p != q {
                props.push(opaque("Other"));
            }
            self.lock(uuid(x), uuid(y), &mut props);
            self.refill |= more_than_lock(&props) && (affects(x) || affects(y));
            let (name, at) = describe(y);
            self.changed(kind, name, at, uuid(x), uuid(y), props);
        }
    }

    fn anchor(&self, anchor: &mut Option<Anchor>) {
        if let Some(Anchor::Pad { uuid } | Anchor::TrackEnd { uuid, .. } | Anchor::Vertex { uuid, .. }) = anchor {
            *uuid = self.uuid(uuid);
        }
    }

    fn members(&self, members: &mut [String], b_side: bool) {
        if b_side {
            members.iter_mut().for_each(|m| *m = self.uuid(m));
        }
        members.sort();
    }

    fn other_objects(&mut self) {
        let (a, b) = (self.a, self.b);
        let c = self.centre;

        macro_rules! named {
            ($kind:literal, $store:ident, $normal:expr, $describe:expr) => {
                named!($kind, $store, $normal, $describe, |_| false)
            };
            ($kind:literal, $store:ident, $normal:expr, $describe:expr, $affects:expr) => {
                self.simple($kind, (a.$store.iter(), b.$store.iter()), |x| &x.uuid, $normal, $describe, $affects)
            };
        }
        macro_rules! unuuid {
            ($x:expr) => {{
                let mut x = $x.clone();
                x.uuid.clear();
                x
            }};
        }

        named!("padstack", padstacks, |_, x, _| unuuid!(x), |_| (String::new(), c));
        named!("pad_shape", pad_shapes, |_, x, _| unuuid!(x), |_| (String::new(), c));
        named!("stackup", stackups, |_, x, _| unuuid!(x), |_| (String::new(), c));
        named!("area", areas, |_, x, _| unuuid!(x), |_| (String::new(), c));
        named!("fab_note", fab_notes, |_, x, _| unuuid!(x), |_| (String::new(), c));
        named!(
            "variant",
            variants,
            |cx, x, b_side| {
                let mut x = unuuid!(x);
                if b_side {
                    x.overlay = std::mem::take(&mut x.overlay).into_iter().map(|(k, v)| (cx.uuid(&k), v)).collect();
                }
                x
            },
            |x| (x.name.clone(), c)
        );
        named!(
            "group",
            groups,
            |cx, x, b_side| {
                let mut x = unuuid!(x);
                cx.members(&mut x.members, b_side);
                x
            },
            |x| (x.name.clone(), c)
        );
        named!(
            "generated",
            generated,
            |cx, x, b_side| {
                let mut x = unuuid!(x);
                cx.members(&mut x.members, b_side);
                x
            },
            |x| (x.name.clone(), c)
        );
        named!("region", regions, |_, x, _| unuuid!(x), |x| (x.name.clone(), centre_of(ring_bbox(x.outline.iter()))));
        named!(
            "text",
            texts,
            |_, x, _| {
                let mut x = unuuid!(x);
                normalize_text(&mut x);
                x
            },
            |x| (x.text.clone(), x.at),
            |x| affects_fill(x.layer)
        );
        named!(
            "dimension",
            dimensions,
            |cx, x, b_side| {
                let mut x = unuuid!(x);
                // The anchor determines an anchored point.
                if x.a.is_some() {
                    x.last[0] = Point::ZERO;
                }
                if x.b.is_some() {
                    x.last[1] = Point::ZERO;
                }
                if x.c.is_some() {
                    x.last_c = Point::ZERO;
                }
                if b_side {
                    for anchor in [&mut x.a, &mut x.b, &mut x.c] {
                        cx.anchor(anchor);
                    }
                }
                x
            },
            |x| (String::new(), x.last[0]),
            |x| affects_fill(x.layer)
        );
        named!(
            "table",
            tables,
            |_, x, _| {
                let mut x = unuuid!(x);
                if x.source.is_generated() {
                    x.cells.clear();
                    x.column_widths.clear();
                    x.row_heights.clear();
                }
                x
            },
            |x| (String::new(), x.at),
            |x| affects_fill(x.layer)
        );
        named!("barcode", barcodes, |_, x, _| unuuid!(x), |x| (x.content.clone(), x.at), |x| affects_fill(x.layer));
        named!(
            "leader",
            leaders,
            |cx, x, b_side| {
                let mut x = unuuid!(x);
                x.callout.uuid.clear();
                normalize_text(&mut x.callout);
                if x.target.is_some() {
                    x.last = Point::ZERO;
                }
                if b_side {
                    cx.anchor(&mut x.target);
                }
                x
            },
            |x| (x.callout.text.clone(), x.callout.at),
            |x| affects_fill(x.callout.layer)
        );
        named!(
            "wire_bond",
            wire_bonds,
            |cx, x, b_side| {
                let mut x = unuuid!(x);
                if b_side {
                    x.net = cx.net(x.net);
                }
                x
            },
            |x| (format!("{} - {}", x.die_pad, x.finger_pad), c)
        );
    }

    /// Routing bundles have no UUID, so they match by name, then by order.
    fn bundles(&mut self) {
        let by_name = |board: &'a Board| {
            let mut map: BTreeMap<&str, Vec<&Bundle>> = BTreeMap::new();
            for x in &board.bundles {
                map.entry(&x.name).or_default().push(x);
            }
            map
        };
        let (a, b) = (by_name(self.a), by_name(self.b));
        let at = |x: &Bundle| centre_of(ring_bbox(x.points.iter()));
        for name in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
            let (m, n) = (a.get(name).map_or(&[][..], Vec::as_slice), b.get(name).map_or(&[][..], Vec::as_slice));
            for i in 0..m.len().max(n.len()) {
                let (change, location, props) = match (m.get(i), n.get(i)) {
                    (Some(x), None) => (Change::Removed, at(x), Vec::new()),
                    (None, Some(y)) => (Change::Added, at(y), Vec::new()),
                    (Some(x), Some(y)) if x != y => {
                        let mut p = Vec::new();
                        field(&mut p, "Points", &x.points, &y.points, |v| v.iter().map(|q| point_text(*q)).collect::<Vec<_>>().join(" "));
                        field(&mut p, "Width", &x.width, &y.width, |v| fmt_mm(*v));
                        field(&mut p, "Layers", &x.layers, &y.layers, |v| v.iter().map(|l| l.name()).collect::<Vec<_>>().join(","));
                        field(&mut p, "Nets", &x.nets, &y.nets, |v| v.join(","));
                        (Change::Changed, at(y), p)
                    }
                    _ => continue,
                };
                self.push((Section::Object, change, "bundle"), (*name).to_owned(), location, (None, None), props);
            }
        }
    }

    /// This method compares the board-wide design data that is not stored as items.
    fn board_data(&mut self) {
        let (a, b) = (self.a, self.b);
        let mut one = |kind: &'static str, name: &str, props: Vec<PropDiff>| {
            if !props.is_empty() {
                self.out.push(DiffEntry { section: Section::Object, change: Change::Changed, kind, name: name.to_owned(), uuid_a: None, uuid_b: None, props, location: self.centre });
            }
        };
        let mut p = Vec::new();
        if a.stack != b.stack {
            field(&mut p, "Thickness", &a.thickness(), &b.thickness(), |t| fmt_mm(*t));
            field(&mut p, "Copper_Finish", &a.stack.copper_finish, &b.stack.copper_finish, String::clone);
            field(&mut p, "Layers", &a.stack.layers, &b.stack.layers, |l| format!("{} layers", l.len()));
            if p.is_empty() {
                p.push(opaque("Other"));
            }
            self.refill = true;
        }
        one("layer stack", "", p);
        let mut p = Vec::new();
        field(&mut p, "Layers", &a.layers, &b.layers, |l| l.iter().map(|l| l.name()).collect::<Vec<_>>().join(","));
        one("layers", "", p);
        let mut p = Vec::new();
        let (m, n) = (&a.vars, &b.vars);
        field(&mut p, "Title", &m.title, &n.title, String::clone);
        field(&mut p, "Revision", &m.revision, &n.revision, String::clone);
        field(&mut p, "Date", &m.date, &n.date, String::clone);
        field(&mut p, "Company", &m.company, &n.company, String::clone);
        field(&mut p, "Comments", &m.comments, &n.comments, |c| c.join("; "));
        field(&mut p, "Variables", &m.user, &n.user, debug);
        one("title block", "", p);
        let mut p = Vec::new();
        field(&mut p, "Sheet", &a.sheet, &b.sheet, debug);
        field(&mut p, "Extents", &a.extents, &b.extents, debug);
        field(&mut p, "Fabrication", &a.fab, &b.fab, debug);
        field(&mut p, "Bend_Lines", &a.bend_lines, &b.bend_lines, |l| format!("{} lines", l.len()));
        one("board settings", "", p);
    }

    /// This method returns the pins and the bounding box of every net in use on the board.
    fn net_uses(&self, board: &Board) -> BTreeMap<String, (BTreeSet<String>, Rect)> {
        let mut uses: Vec<Option<(BTreeSet<String>, Rect)>> = vec![None; board.nets.len()];
        let mut add = |net: NetId, pin: Option<String>, bbox: Rect| {
            if net.is_none() {
                return;
            }
            if let Some(slot) = uses.get_mut(net.0 as usize) {
                let u = slot.get_or_insert_with(|| (BTreeSet::new(), Rect::EMPTY));
                u.0.extend(pin);
                u.1 = u.1.union(&bbox);
            }
        };
        for f in board.footprints.iter() {
            for p in &f.pads {
                add(p.net, Some(format!("{}.{}", f.reference, p.number)), pad_bbox(p));
            }
        }
        for t in board.tracks.iter() {
            add(t.net, None, track_bbox(t));
        }
        for v in board.vias.iter() {
            add(v.net, None, ring_bbox(std::iter::once(&v.pos)));
        }
        for z in board.zones.iter() {
            add(z.net, None, ring_bbox(z.outline.iter().flatten()));
        }
        for g in board.graphics.iter() {
            add(g.net, None, graphic_bbox(g));
        }
        uses.into_iter().enumerate().filter_map(|(i, u)| Some((board.nets[i].clone(), u?))).collect()
    }

    fn nets(&mut self) {
        let (a, b) = (self.net_uses(self.a), self.net_uses(self.b));
        let classes = |board: &Board, net: &str| {
            let all = board.rules.netclasses();
            let mut v: Vec<&str> = board.rules.net_to_class().get(net).into_iter().flatten().filter_map(|&i| all.get(i)).map(|c| c.name.as_str()).collect();
            v.sort_unstable();
            v.join(",")
        };
        let names: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
        for name in names {
            match (a.get(name), b.get(name)) {
                (Some(x), None) => self.push((Section::Net, Change::Removed, "net"), name.clone(), centre_of(x.1), (None, None), Vec::new()),
                (None, Some(y)) => self.push((Section::Net, Change::Added, "net"), name.clone(), centre_of(y.1), (None, None), Vec::new()),
                (Some(x), Some(y)) => {
                    let mut props = Vec::new();
                    field(&mut props, "Pins", &x.0, &y.0, |p| p.iter().cloned().collect::<Vec<_>>().join(","));
                    field(&mut props, "Net_Class", &classes(self.a, name), &classes(self.b, name), String::clone);
                    if !props.is_empty() {
                        self.push((Section::Net, Change::Changed, "net"), name.clone(), centre_of(y.1), (None, None), props);
                    }
                }
                (None, None) => {}
            }
        }
    }

    /// A component is the netlist and parts-list view of a footprint, without the placement.
    fn components(&mut self) {
        let mut pairs = std::mem::take(&mut self.footprint_pairs);
        // A new footprint that replaces a part keeps the same reference. The component list shows
        // that as a change, not as a removal and an addition.
        let mut removed: BTreeMap<&str, VecDeque<&Footprint>> = BTreeMap::new();
        for f in std::mem::take(&mut self.footprints_removed) {
            removed.entry(&f.reference).or_default().push_back(f);
        }
        for y in std::mem::take(&mut self.footprints_added) {
            match removed.get_mut(y.reference.as_str()).and_then(VecDeque::pop_front) {
                Some(x) => pairs.push((x, y)),
                None => self.push((Section::Component, Change::Added, "component"), y.reference.clone(), y.pos, (None, Some(&y.uuid)), Vec::new()),
            }
        }
        for x in removed.into_values().flatten() {
            self.push((Section::Component, Change::Removed, "component"), x.reference.clone(), x.pos, (Some(&x.uuid), None), Vec::new());
        }
        for (x, y) in pairs {
            if self.same_nets && x == y {
                continue;
            }
            let mut props = Vec::new();
            field(&mut props, "Reference", &x.reference, &y.reference, String::clone);
            field(&mut props, "Value", &x.value, &y.value, String::clone);
            field(&mut props, "Library_Id", &x.lib_id, &y.lib_id, String::clone);
            field(&mut props, "Attributes", &x.attrs, &y.attrs, debug);
            field(&mut props, "Component_Class", &x.component_class, &y.component_class, |c| c.join(","));
            let fields = |f: &Footprint| f.fields.iter().filter(|v| !v.is_fixed()).map(|v| (v.name.clone(), v.text.clone())).collect::<BTreeMap<_, _>>();
            let (m, n) = (fields(x), fields(y));
            for name in m.keys().chain(n.keys()).collect::<BTreeSet<_>>() {
                if m.get(name) != n.get(name) {
                    props.push(prop(format!("Field {name}"), m.get(name).cloned(), n.get(name).cloned()));
                }
            }
            let pins = |board: &Board, f: &Footprint| {
                let mut v: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
                for p in &f.pads {
                    v.entry(p.number.clone()).or_default().insert(board.net_name(p.net).to_owned());
                }
                v.into_iter().map(|(pin, nets)| (pin, nets.into_iter().collect::<Vec<_>>().join(","))).collect::<BTreeMap<_, _>>()
            };
            let (m, n) = (pins(self.a, x), pins(self.b, y));
            for pin in m.keys().chain(n.keys()).collect::<BTreeSet<_>>() {
                if m.get(pin) != n.get(pin) {
                    props.push(prop(format!("Pin {pin}"), m.get(pin).cloned(), n.get(pin).cloned()));
                }
            }
            if !props.is_empty() {
                self.push((Section::Component, Change::Changed, "component"), y.reference.clone(), y.pos, (Some(&x.uuid), Some(&y.uuid)), props);
            }
        }
    }

    /// This method compares the rules of one kind, keyed by name.
    fn named_rules<T: PartialEq>(&mut self, kind: &'static str, a: BTreeMap<String, T>, b: BTreeMap<String, T>, diff: impl Fn(&T, &T) -> Vec<PropDiff>) {
        let c = self.centre;
        for name in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
            let (change, props) = match (a.get(name), b.get(name)) {
                (Some(_), None) => (Change::Removed, Vec::new()),
                (None, Some(_)) => (Change::Added, Vec::new()),
                (Some(x), Some(y)) if x != y => {
                    let mut props = diff(x, y);
                    if props.is_empty() {
                        props.push(opaque("Definition"));
                    }
                    (Change::Changed, props)
                }
                _ => continue,
            };
            self.push((Section::Rule, change, kind), name.clone(), c, (None, None), props);
        }
    }

    fn rules(&mut self) {
        let before = self.out.len();
        let (a, b) = (self.a, self.b);
        let (m, n) = (&a.rules, &b.rules);
        let mut p = Vec::new();
        macro_rules! lengths {
            ($($f:ident),*) => {$( field(&mut p, stringify!($f), &m.$f, &n.$f, |v| fmt_mm(*v)); )*};
        }
        lengths!(clearance, track_width, via_size, via_drill, min_track_width, min_clearance, min_via_diameter, min_through_hole, min_hole_clearance);
        lengths!(min_copper_edge_clearance, min_hole_to_hole, min_annular_ring, pad_to_mask, min_mask_web, mask_to_copper_clearance, pad_to_paste);
        lengths!(min_silk_clearance, min_connection, min_sliver);
        if !same_float(m.pad_to_paste_ratio, n.pad_to_paste_ratio) {
            p.push(prop("pad_to_paste_ratio", m.pad_to_paste_ratio.to_string(), n.pad_to_paste_ratio.to_string()));
        }
        field(&mut p, "tent_vias_front", &m.tent_vias_front, &n.tent_vias_front, bool::to_string);
        field(&mut p, "tent_vias_back", &m.tent_vias_back, &n.tent_vias_back, bool::to_string);
        field(&mut p, "min_resolved_spokes", &m.min_resolved_spokes, &n.min_resolved_spokes, u32::to_string);
        field(&mut p, "ignored", &m.ignored, &n.ignored, |v| v.join(","));
        field(&mut p, "rule_severities", &m.rule_severities, &n.rule_severities, debug);
        field(&mut p, "clearance_pairs", &m.clearance_pairs, &n.clearance_pairs, |v| v.iter().map(|(x, y, c)| format!("{x}/{y}={}", fmt_mm(*c))).collect::<Vec<_>>().join(","));
        if !p.is_empty() {
            let c = self.centre;
            self.push((Section::Rule, Change::Changed, "board rules"), "Board setup".to_owned(), c, (None, None), p);
        }

        let classes = |r: &crate::board::Rules| r.netclasses().iter().map(|c| (c.name.clone(), c.clone())).collect::<BTreeMap<_, _>>();
        self.named_rules("netclass", classes(m), classes(n), netclass_props);
        self.named_rules("custom rule", custom_rules(&a.custom_rules), custom_rules(&b.custom_rules), |_, _| Vec::new());
        macro_rules! by_name {
            ($kind:literal, $a:expr, $b:expr) => {
                self.named_rules($kind, $a.iter().map(|x| (x.name.clone(), x.clone())).collect(), $b.iter().map(|x| (x.name.clone(), x.clone())).collect(), |_, _| Vec::new())
            };
        }
        // These rules set the clearances and thermals that the zone fills follow.
        self.refill |= self.out.len() > before;
        by_name!("diff pair", a.diff_pairs, b.diff_pairs);
        by_name!("pin pair", a.pin_pairs, b.pin_pairs);
        by_name!("net group", a.net_groups.groups, b.net_groups.groups);
        let matched = |g: &crate::netgroup::NetGroups| g.matched.iter().map(|x| (format!("{} {:?}", x.group, x.measure), x.clone())).collect::<BTreeMap<_, _>>();
        self.named_rules("matched group", matched(&a.net_groups), matched(&b.net_groups), |_, _| Vec::new());
        // The board stores these as JSON text. Comparing parsed values ignores the layout.
        let json = |name: &str, text: &str| {
            let mut map = BTreeMap::new();
            if !text.trim().is_empty() {
                let value = serde_json::from_str(text).unwrap_or_else(|_| serde_json::Value::String(text.to_owned()));
                map.insert(name.to_owned(), value);
            }
            map
        };
        for (kind, x, y) in [("rule sets", &a.rule_sets, &b.rule_sets), ("drc settings", &a.drc_config, &b.drc_config), ("waivers", &a.waivers, &b.waivers)] {
            self.named_rules(kind, json(kind, x), json(kind, y), |_, _| Vec::new());
        }
    }
}

/// This function tells whether an object differs in more than its lock.
fn more_than_lock(props: &[PropDiff]) -> bool {
    props.iter().any(|p| p.name != "Locked")
}

/// This function tells whether a change on the layer can change a zone fill.
fn affects_fill(layer: crate::layer::LayerId) -> bool {
    layer.is_copper() || layer == crate::layer::LayerId::EDGE_CUTS
}

fn netclass_props(x: &NetClass, y: &NetClass) -> Vec<PropDiff> {
    // The pattern names every field, so the compiler rejects a new net class field until it is compared.
    let NetClass { name: _, clearance, track_width, via_diameter, via_drill, diff_pair_gap, microvia_diameter, microvia_drill, diff_pair_width, diff_pair_via_gap, priority, patterns } = x;
    let mut p = Vec::new();
    let length = |v: &Option<i64>| v.map_or_else(|| "unset".to_owned(), fmt_mm);
    field(&mut p, "Clearance", clearance, &y.clearance, length);
    field(&mut p, "TrackWidth", track_width, &y.track_width, length);
    field(&mut p, "ViaDiameter", via_diameter, &y.via_diameter, length);
    field(&mut p, "ViaDrill", via_drill, &y.via_drill, length);
    field(&mut p, "DiffPairGap", diff_pair_gap, &y.diff_pair_gap, length);
    field(&mut p, "MicroviaDiameter", microvia_diameter, &y.microvia_diameter, length);
    field(&mut p, "MicroviaDrill", microvia_drill, &y.microvia_drill, length);
    field(&mut p, "DiffPairWidth", diff_pair_width, &y.diff_pair_width, length);
    field(&mut p, "DiffPairViaGap", diff_pair_via_gap, &y.diff_pair_via_gap, length);
    field(&mut p, "Priority", priority, &y.priority, debug);
    field(&mut p, "Patterns", patterns, &y.patterns, |v| v.join(","));
    p
}

/// This function returns the blocks of a rules file by rule name. A rule may span several blocks.
/// The comparison uses the parsed form of a block, so it ignores layout and ordinary comments.
/// The flag says whether a `# ticad: disabled` comment disables the block.
fn custom_rules(text: &str) -> BTreeMap<String, Vec<(ticad_sexpr::Sexpr, bool)>> {
    // This loop blanks the comments outside strings and keeps every byte position.
    let mut blank = text.as_bytes().to_vec();
    let (mut quoted, mut comment, mut escaped) = (false, false, false);
    for c in &mut blank {
        match *c {
            b'\n' => comment = false,
            _ if comment => *c = b' ',
            _ if escaped => escaped = false,
            b'\\' if quoted => escaped = true,
            b'"' => quoted = !quoted,
            b'#' if !quoted => {
                comment = true;
                *c = b' ';
            }
            _ => {}
        }
    }
    const HEAD: &str = "(rules ";
    let wrapped = format!("{HEAD}{}\n)", String::from_utf8_lossy(&blank));
    let mut out: BTreeMap<String, Vec<(ticad_sexpr::Sexpr, bool)>> = BTreeMap::new();
    let Some(ranges) = ticad_sexpr::split_top(&wrapped) else {
        // The comparison falls back to the text of a file that does not parse.
        if !text.trim().is_empty() {
            out.insert("(unreadable rules file)".to_owned(), vec![(ticad_sexpr::Sexpr::string(text), false)]);
        }
        return out;
    };
    for r in ranges {
        let Ok(e) = ticad_sexpr::parse_range(&wrapped, r.clone()) else { continue };
        if !e.is("rule") {
            continue;
        }
        let name = e.arg(0).and_then(|a| a.as_str()).unwrap_or_default().to_owned();
        let source = text.get(r.start - HEAD.len()..r.end - HEAD.len()).unwrap_or_default();
        let disabled = source.lines().any(|l| l.trim_start().strip_prefix("# ticad:").is_some_and(|w| w.split_whitespace().any(|w| w == "disabled")));
        out.entry(name).or_default().push((e, disabled));
    }
    out
}
