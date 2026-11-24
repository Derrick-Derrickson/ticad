//! Reversible edit operations.

use ticad_model::*;

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    AddTrack(Track),
    RemoveTrack { uuid: String },
    AddVia(Via),
    RemoveVia { uuid: String },
    /// Move/rotate a footprint to an absolute position and orientation.
    PlaceFootprint { reference: String, pos: Point, angle: f64 },
    /// Change a track's or via's net (by uuid).
    SetNet { uuid: String, net: String },
    /// Assign a pad's net ("U3", "7", net name).
    SetPadNet { reference: String, pad: String, net: String },
    /// Replace a zone's filled polygons (by zone uuid).
    SetZoneFills { uuid: String, fills: Vec<(LayerId, Vec<Point>)> },
    /// Add an item of any kind (appended to its kind's list). The uuid must be set by the caller
    /// (an empty one is rejected) so the op replays identically on every peer.
    /// Pads belong to a footprint: use `AddPad`. Graphics added this way are board-level.
    Add(Item),
    /// Insert an item into its list after the item with uuid `after` (`None` = from the front),
    /// then past `skip_unnamed` further items that have no uuid (footprint property texts), so the
    /// position needs no index. `parent` is the uuid of the owning footprint for pads and
    /// footprint graphics, else `None`. This is the inverse of `Remove`: it restores list order.
    /// `slot` is set for tracks and vias, which live in a persistent store: the item goes back into
    /// that store slot (its old id), which restores its order; `after` is then only informative.
    Insert { item: Item, parent: Option<String>, after: Option<String>, skip_unnamed: usize, slot: Option<u32> },
    /// Remove the item with this kind and uuid.
    Remove(ItemRef),
    /// Replace the item with the same kind and uuid by this value, in place.
    Replace(Item),
    /// Add a pad to the footprint with uuid `footprint`.
    AddPad { footprint: String, pad: Pad },
    /// Set a design setting by path ("rules.clearance", "board.thickness", ...).
    SetSetting { path: String, value: Value },
    /// Several ops applied in order as one step; the inverse is the same ops reversed. Used when
    /// one edit touches more than one item (a footprint and its variant overlay entries).
    Group(Vec<Op>),
}

/// Names one item by kind and uuid (never by index, so an op replays on any peer).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ItemRef {
    pub kind: ItemKind,
    pub uuid: String,
}

impl ItemRef {
    pub fn new(kind: ItemKind, uuid: impl Into<String>) -> ItemRef {
        ItemRef { kind, uuid: uuid.into() }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpError(pub String);
impl std::fmt::Display for OpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for OpError {}

pub fn new_uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Apply one op, returning its inverse.
pub fn apply(b: &mut Board, op: Op) -> Result<Op, OpError> {
    match op {
        Op::AddTrack(mut t) => {
            if t.uuid.is_empty() {
                t.uuid = new_uuid();
            }
            let inv = Op::RemoveTrack { uuid: t.uuid.clone() };
            b.tracks.push(t);
            Ok(inv)
        }
        Op::RemoveTrack { uuid } => {
            // Malformed boards with two live items sharing a UUID: only the first is indexed, so
            // after it is removed the duplicate is not findable (the old Vec scan would find it).
            let i = b.tracks.by_uuid(&uuid).ok_or_else(|| OpError(format!("no track {uuid}")))?;
            Ok(Op::AddTrack(b.tracks.remove(i).expect("indexed track is live")))
        }
        Op::AddVia(mut v) => {
            if v.uuid.is_empty() {
                v.uuid = new_uuid();
            }
            let inv = Op::RemoveVia { uuid: v.uuid.clone() };
            b.vias.push(v);
            Ok(inv)
        }
        Op::RemoveVia { uuid } => {
            let i = b.vias.by_uuid(&uuid).ok_or_else(|| OpError(format!("no via {uuid}")))?;
            Ok(Op::AddVia(b.vias.remove(i).expect("indexed via is live")))
        }
        Op::PlaceFootprint { reference, pos, angle } => {
            let f = b.footprints.iter_mut().find(|f| f.reference == reference).ok_or_else(|| OpError(format!("no footprint {reference}")))?;
            if f.locked {
                return Err(OpError(format!("{reference} is locked")));
            }
            let inv = Op::PlaceFootprint { reference: reference.clone(), pos: f.pos, angle: f.angle };
            let (old_pos, old_angle) = (f.pos, f.angle);
            let delta = angle - old_angle;
            let xf = |p: Point| (p - old_pos).rotated(delta) + pos;
            for p in &mut f.pads {
                p.pos = xf(p.pos);
                p.angle = norm_angle(p.angle + delta);
                if let PadShape::Custom { prims, .. } = &mut p.shape {
                    for g in prims {
                        transform_graphic(g, &xf, delta);
                    }
                }
            }
            for g in &mut f.graphics {
                transform_graphic(g, &xf, delta);
            }
            f.pos = pos;
            f.angle = norm_angle(angle);
            Ok(inv)
        }
        Op::SetPadNet { reference, pad, net } => {
            let id = b.intern_net(&net);
            let f = b.footprints.iter_mut().find(|f| f.reference == reference).ok_or_else(|| OpError(format!("no footprint {reference}")))?;
            let mut old = None;
            for p in f.pads.iter_mut().filter(|p| p.number == pad) {
                old = Some(p.net);
                p.net = id;
            }
            let old = old.ok_or_else(|| OpError(format!("no pad {reference}.{pad}")))?;
            Ok(Op::SetPadNet { reference, pad, net: b.net_name(old).to_owned() })
        }
        Op::SetZoneFills { uuid, fills } => {
            let z = b.zones.iter_mut().find(|z| z.uuid == uuid).ok_or_else(|| OpError(format!("no zone {uuid}")))?;
            let old = std::mem::replace(&mut z.fills, fills);
            Ok(Op::SetZoneFills { uuid, fills: old })
        }
        Op::Add(item) => insert_item(b, item, None, Pos::End),
        Op::Insert { item, parent, after, skip_unnamed, slot: Some(slot) } => {
            let _ = (parent, after, skip_unnamed);
            restore_store_item(b, item, slot)
        }
        Op::Insert { item, parent, after, skip_unnamed, slot: None } => insert_item(b, item, parent, Pos::After(after, skip_unnamed)),
        Op::Remove(r) => remove_item(b, r),
        Op::Replace(item) => replace_item(b, item),
        Op::AddPad { footprint, pad } => {
            insert_item(b, Item::Pad(pad), Some(footprint), Pos::End)
        }
        Op::SetSetting { path, value } => set_setting(b, &path, value),
        Op::Group(ops) => {
            let mut inv = Vec::with_capacity(ops.len());
            for op in ops {
                match apply(b, op) {
                    Ok(i) => inv.push(i),
                    Err(e) => {
                        for i in inv.into_iter().rev() {
                            let r = apply(b, i);
                            debug_assert!(r.is_ok(), "group rollback failed: {r:?}");
                        }
                        return Err(e);
                    }
                }
            }
            inv.reverse();
            Ok(Op::Group(inv))
        }
        Op::SetNet { uuid, net } => {
            let id = b.intern_net(&net);
            if let Some(t) = b.tracks.by_uuid(&uuid).and_then(|i| b.tracks.get_mut(i)) {
                let old = std::mem::replace(&mut t.net, id);
                return Ok(Op::SetNet { uuid, net: b.net_name(old).to_owned() });
            }
            if let Some(v) = b.vias.by_uuid(&uuid).and_then(|i| b.vias.get_mut(i)) {
                let old = std::mem::replace(&mut v.net, id);
                return Ok(Op::SetNet { uuid, net: b.net_name(old).to_owned() });
            }
            Err(OpError(format!("no track/via {uuid}")))
        }
    }
}

macro_rules! item_vecs {
    ($m:ident) => {
        $m! {
            Track tracks, Via vias, Footprint footprints, Zone zones, Stackup stackups, Padstack padstacks,
            PadShape pad_shapes, Area areas, Variant variants, Group groups, FabNote fab_notes, Region regions,
            Text texts, Dimension dimensions, Table tables, Barcode barcodes
        }
    };
}

/// The kinds kept in plain `Vec`s (tracks and vias are in a persistent `Store`).
macro_rules! item_vec_only {
    ($m:ident) => {
        $m! {
            Footprint footprints, Zone zones, Stackup stackups, Padstack padstacks,
            PadShape pad_shapes, Area areas, Variant variants, Group groups, FabNote fab_notes, Region regions,
            Text texts, Dimension dimensions, Table tables, Barcode barcodes
        }
    };
}

fn dup(kind: ItemKind, uuid: &str) -> OpError {
    OpError(format!("duplicate {} {uuid}", kind.name()))
}

fn missing(kind: ItemKind, uuid: &str) -> OpError {
    OpError(format!("no {} {uuid}", kind.name()))
}

/// A copy of the item `r` names, if the board has it.
pub fn find_item(b: &Board, r: &ItemRef) -> Option<Item> {
    macro_rules! find {
        ($($v:ident $f:ident),*) => {
            match r.kind {
                $(ItemKind::$v => b.$f.iter().find(|x| x.uuid == r.uuid).cloned().map(Item::$v),)*
                ItemKind::Pad => b.footprints.iter().flat_map(|f| &f.pads).find(|p| p.uuid == r.uuid).cloned().map(Item::Pad),
                ItemKind::Graphic => b
                    .graphics
                    .iter()
                    .chain(b.footprints.iter().flat_map(|f| &f.graphics))
                    .find(|g| g.uuid == r.uuid)
                    .cloned()
                    .map(Item::Graphic),
            }
        };
    }
    item_vecs!(find)
}

/// Where `insert_item` puts the item in its list.
enum Pos {
    End,
    /// After the item with this uuid (`None` = at the front), then past this many unnamed items.
    After(Option<String>, usize),
}

fn place<T>(v: &mut Vec<T>, x: T, pos: &Pos, uuid_of: impl Fn(&T) -> &str, what: &str) -> Result<(), OpError> {
    let i = match pos {
        Pos::End => v.len(),
        Pos::After(after, skip) => {
            let mut i = match after {
                None => 0,
                Some(u) => v.iter().position(|y| uuid_of(y) == u).ok_or_else(|| OpError(format!("no {what} {u} to insert after")))? + 1,
            };
            for _ in 0..*skip {
                if v.get(i).is_some_and(|y| uuid_of(y).is_empty()) {
                    i += 1;
                }
            }
            i
        }
    };
    v.insert(i, x);
    Ok(())
}

/// Where `v[i]` sits, as `Insert` fields: the nearest preceding item with a uuid, and how many
/// unnamed items lie between that one and `v[i]`.
fn pred<T>(v: &[T], i: usize, uuid_of: impl Fn(&T) -> &str) -> (Option<String>, usize) {
    let mut skip = 0;
    for j in (0..i).rev() {
        let u = uuid_of(&v[j]);
        if !u.is_empty() {
            return (Some(u.to_owned()), skip);
        }
        skip += 1;
    }
    (None, skip)
}

/// Pad and graphic uuids inside `f` must be unique on the board (except the footprint `f` replaces).
fn check_footprint_children(b: &Board, f: &Footprint) -> Result<(), OpError> {
    use std::collections::HashSet;
    let others = || b.footprints.iter().filter(|o| o.uuid != f.uuid);
    let mut pads: HashSet<&str> = others().flat_map(|o| o.pads.iter().map(|p| p.uuid.as_str())).collect();
    let mut gfx: HashSet<&str> = b.graphics.iter().chain(others().flat_map(|o| &o.graphics)).map(|g| g.uuid.as_str()).collect();
    for p in &f.pads {
        if !p.uuid.is_empty() && !pads.insert(&p.uuid) {
            return Err(dup(ItemKind::Pad, &p.uuid));
        }
    }
    for g in &f.graphics {
        if !g.uuid.is_empty() && !gfx.insert(&g.uuid) {
            return Err(dup(ItemKind::Graphic, &g.uuid));
        }
    }
    Ok(())
}

fn insert_item(b: &mut Board, item: Item, parent: Option<String>, pos: Pos) -> Result<Op, OpError> {
    let kind = item.kind();
    let uuid = item.uuid().to_owned();
    if uuid.is_empty() {
        return Err(OpError(format!("a {} needs a uuid", kind.name())));
    }
    if find_item(b, &ItemRef::new(kind, uuid.as_str())).is_some() {
        return Err(dup(kind, &uuid));
    }
    if let Item::Footprint(f) = &item {
        check_footprint_children(b, f)?;
    }
    let owner = |b: &Board, parent: &Option<String>| -> Result<usize, OpError> {
        let p = parent.as_deref().ok_or_else(|| OpError(format!("a {} belongs to a footprint", kind.name())))?;
        b.footprints.iter().position(|f| f.uuid == p).ok_or_else(|| OpError(format!("no footprint {p}")))
    };
    macro_rules! push {
        ($($v:ident $f:ident),*) => {
            match item {
                $(Item::$v(x) => place(&mut b.$f, x, &pos, |y| y.uuid.as_str(), kind.name())?,)*
                // Appended; an exact position comes only from `Insert { slot }` (see restore_store_item).
                Item::Track(x) => {
                    b.tracks.push(x);
                }
                Item::Via(x) => {
                    b.vias.push(x);
                }
                Item::Graphic(x) => match &parent {
                    None => place(&mut b.graphics, x, &pos, |y| y.uuid.as_str(), kind.name())?,
                    Some(_) => {
                        let i = owner(b, &parent)?;
                        place(&mut b.footprints[i].graphics, x, &pos, |y| y.uuid.as_str(), kind.name())?
                    }
                },
                Item::Pad(x) => {
                    let i = owner(b, &parent)?;
                    place(&mut b.footprints[i].pads, x, &pos, |y| y.uuid.as_str(), kind.name())?
                }
            }
        };
    }
    item_vec_only!(push);
    Ok(Op::Remove(ItemRef::new(kind, uuid)))
}

/// Put a removed track or via back into its store slot (the inverse of `remove_item`).
fn restore_store_item(b: &mut Board, item: Item, slot: u32) -> Result<Op, OpError> {
    use ticad_model::store::ItemId as Slot;
    let kind = item.kind();
    let uuid = item.uuid().to_owned();
    if uuid.is_empty() {
        return Err(OpError(format!("a {} needs a uuid", kind.name())));
    }
    if find_item(b, &ItemRef::new(kind, uuid.as_str())).is_some() {
        return Err(dup(kind, &uuid));
    }
    let bad = || OpError(format!("store slot {slot} for {} {uuid} is not free", kind.name()));
    match item {
        Item::Track(t) => b.tracks.restore(Slot(slot), t).map_err(|_| bad())?,
        Item::Via(v) => b.vias.restore(Slot(slot), v).map_err(|_| bad())?,
        _ => return Err(OpError(format!("a {} is not kept in a store slot", kind.name()))),
    }
    Ok(Op::Remove(ItemRef::new(kind, uuid)))
}

/// Remove a footprint and its entry in every variant's overlay, as one step. The inverse puts
/// the footprint back in its place and restores each overlay entry it had.
fn remove_footprint(b: &mut Board, uuid: &str) -> Result<Op, OpError> {
    let i = b.footprints.iter().position(|f| f.uuid == uuid).ok_or_else(|| missing(ItemKind::Footprint, uuid))?;
    let mut inv = Vec::new();
    let touched: Vec<ticad_model::variant::Variant> = b.variants.iter().filter(|v| v.overlay.contains_key(uuid)).cloned().collect();
    for mut v in touched {
        v.overlay.remove(uuid);
        inv.push(apply(b, Op::Replace(Item::Variant(v)))?);
    }
    let (after, skip_unnamed) = pred(&b.footprints, i, |y| y.uuid.as_str());
    let f = b.footprints.remove(i);
    inv.push(Op::Insert { item: Item::Footprint(f), parent: None, after, skip_unnamed, slot: None });
    inv.reverse();
    Ok(Op::Group(inv))
}

fn remove_item(b: &mut Board, r: ItemRef) -> Result<Op, OpError> {
    if r.uuid.is_empty() {
        return Err(OpError(format!("a {} is addressed by uuid; an empty uuid is not allowed", r.kind.name())));
    }
    if r.kind == ItemKind::Footprint {
        return remove_footprint(b, &r.uuid);
    }
    macro_rules! remove {
        ($($v:ident $f:ident),*) => {
            match r.kind {
                $(ItemKind::$v => {
                    let i = b.$f.iter().position(|x| x.uuid == r.uuid).ok_or_else(|| missing(r.kind, &r.uuid))?;
                    let (after, skip_unnamed) = pred(&b.$f, i, |y| y.uuid.as_str());
                    Ok(Op::Insert { item: Item::$v(b.$f.remove(i)), parent: None, after, skip_unnamed, slot: None })
                })*
                ItemKind::Track => {
                    let id = b.tracks.by_uuid(&r.uuid).ok_or_else(|| missing(r.kind, &r.uuid))?;
                    let t = b.tracks.remove(id).expect("indexed track exists");
                    Ok(Op::Insert { item: Item::Track(t), parent: None, after: None, skip_unnamed: 0, slot: Some(id.0) })
                }
                ItemKind::Via => {
                    let id = b.vias.by_uuid(&r.uuid).ok_or_else(|| missing(r.kind, &r.uuid))?;
                    let v = b.vias.remove(id).expect("indexed via exists");
                    Ok(Op::Insert { item: Item::Via(v), parent: None, after: None, skip_unnamed: 0, slot: Some(id.0) })
                }
                ItemKind::Pad => {
                    let f = b.footprints.iter_mut().find(|f| f.pads.iter().any(|p| p.uuid == r.uuid)).ok_or_else(|| missing(r.kind, &r.uuid))?;
                    let i = f.pads.iter().position(|p| p.uuid == r.uuid).unwrap();
                    let (after, skip_unnamed) = pred(&f.pads, i, |y| y.uuid.as_str());
                    let parent = Some(f.uuid.clone());
                    Ok(Op::Insert { item: Item::Pad(f.pads.remove(i)), parent, after, skip_unnamed, slot: None })
                }
                ItemKind::Graphic => {
                    if let Some(i) = b.graphics.iter().position(|g| g.uuid == r.uuid) {
                        let (after, skip_unnamed) = pred(&b.graphics, i, |y| y.uuid.as_str());
                        return Ok(Op::Insert { item: Item::Graphic(b.graphics.remove(i)), parent: None, after, skip_unnamed, slot: None });
                    }
                    let f = b.footprints.iter_mut().find(|f| f.graphics.iter().any(|g| g.uuid == r.uuid)).ok_or_else(|| missing(r.kind, &r.uuid))?;
                    let i = f.graphics.iter().position(|g| g.uuid == r.uuid).unwrap();
                    let (after, skip_unnamed) = pred(&f.graphics, i, |y| y.uuid.as_str());
                    let parent = Some(f.uuid.clone());
                    Ok(Op::Insert { item: Item::Graphic(f.graphics.remove(i)), parent, after, skip_unnamed, slot: None })
                }
            }
        };
    }
    item_vec_only!(remove)
}

fn replace_item(b: &mut Board, item: Item) -> Result<Op, OpError> {
    let kind = item.kind();
    let uuid = item.uuid().to_owned();
    if uuid.is_empty() {
        return Err(OpError(format!("a {} needs a uuid", kind.name())));
    }
    if let Item::Footprint(f) = &item {
        check_footprint_children(b, f)?;
    }
    macro_rules! replace {
        ($($v:ident $f:ident),*) => {
            match item {
                $(Item::$v(x) => {
                    let s = b.$f.iter_mut().find(|y| y.uuid == uuid).ok_or_else(|| missing(kind, &uuid))?;
                    Ok(Op::Replace(Item::$v(std::mem::replace(s, x))))
                })*
                Item::Pad(x) => {
                    let s = b.footprints.iter_mut().flat_map(|f| f.pads.iter_mut()).find(|p| p.uuid == uuid).ok_or_else(|| missing(kind, &uuid))?;
                    Ok(Op::Replace(Item::Pad(std::mem::replace(s, x))))
                }
                Item::Graphic(x) => {
                    let s = b
                        .graphics
                        .iter_mut()
                        .chain(b.footprints.iter_mut().flat_map(|f| f.graphics.iter_mut()))
                        .find(|g| g.uuid == uuid)
                        .ok_or_else(|| missing(kind, &uuid))?;
                    Ok(Op::Replace(Item::Graphic(std::mem::replace(s, x))))
                }
            }
        };
    }
    item_vecs!(replace)
}

fn set_setting(b: &mut Board, path: &str, value: Value) -> Result<Op, OpError> {
    let bad = |what: &str| OpError(format!("setting {path}: {what}"));
    macro_rules! length {
        ($slot:expr) => {{
            let Value::Length(n) = value else { return Err(bad("expected a length")) };
            Value::Length(std::mem::replace(&mut $slot, n))
        }};
    }
    let old = match path {
        "rules.clearance" => length!(b.rules.clearance),
        "rules.track_width" => length!(b.rules.track_width),
        "rules.via_size" => length!(b.rules.via_size),
        "rules.via_drill" => length!(b.rules.via_drill),
        "rules.min_track_width" => length!(b.rules.min_track_width),
        "rules.min_clearance" => length!(b.rules.min_clearance),
        "rules.min_via_diameter" => length!(b.rules.min_via_diameter),
        "rules.min_through_hole" => length!(b.rules.min_through_hole),
        "rules.min_hole_clearance" => length!(b.rules.min_hole_clearance),
        "rules.min_copper_edge_clearance" => length!(b.rules.min_copper_edge_clearance),
        "rules.min_hole_to_hole" => length!(b.rules.min_hole_to_hole),
        "rules.min_annular_ring" => length!(b.rules.min_annular_ring),
        "rules.pad_to_mask" => length!(b.rules.pad_to_mask),
        "rules.min_silk_clearance" => length!(b.rules.min_silk_clearance),
        "board.thickness" => {
            let Value::Length(n) = value else { return Err(bad("expected a length")) };
            let old = b.stack.total_thickness();
            if !b.stack.set_total_thickness(n) {
                return Err(bad("the layer stack cannot be made that thick"));
            }
            Value::Length(old)
        }
        "rules.min_resolved_spokes" => {
            let Value::Int(n) = value else { return Err(bad("expected an integer")) };
            let n = u32::try_from(n).map_err(|_| bad("out of range"))?;
            Value::Int(std::mem::replace(&mut b.rules.min_resolved_spokes, n) as i64)
        }
        _ => return Err(bad("unknown setting")),
    };
    Ok(Op::SetSetting { path: path.to_owned(), value: old })
}

pub fn norm_angle(a: f64) -> f64 {
    let r = a.rem_euclid(360.0);
    let r = if r > 180.0 { r - 360.0 } else { r };
    // Clean float noise.
    (r * 1e6).round() / 1e6
}

fn transform_graphic(g: &mut Graphic, xf: &impl Fn(Point) -> Point, delta: f64) {
    match &mut g.geom {
        GraphicGeom::Simple(Shape::Segment { a, b }) => {
            *a = xf(*a);
            *b = xf(*b);
        }
        GraphicGeom::Simple(Shape::Rect { a, b }) => {
            if delta.rem_euclid(90.0) == 0.0 {
                *a = xf(*a);
                *b = xf(*b);
            } else {
                let c = [*a, Point::new(b.x, a.y), *b, Point::new(a.x, b.y)];
                g.geom = GraphicGeom::Poly(c.into_iter().map(xf).collect());
            }
        }
        GraphicGeom::Simple(Shape::Arc { start, mid, end }) => {
            *start = xf(*start);
            *mid = xf(*mid);
            *end = xf(*end);
        }
        GraphicGeom::Simple(Shape::Circle { center, .. }) => *center = xf(*center),
        GraphicGeom::Poly(pts) => {
            for p in pts {
                *p = xf(*p);
            }
        }
        GraphicGeom::Text { item, .. } => {
            item.at = xf(item.at);
            item.angle = norm_angle(item.angle + delta);
        }
    }
}
