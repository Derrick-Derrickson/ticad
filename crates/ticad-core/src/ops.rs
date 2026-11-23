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
    /// Add an item of any kind (appended to its kind's list; an empty uuid gets a fresh one).
    /// Pads belong to a footprint: use `AddPad`. Graphics added this way are board-level.
    Add(Item),
    /// Remove the item with this kind and uuid.
    Remove(ItemRef),
    /// Replace the item with the same kind and uuid by this value, in place.
    Replace(Item),
    /// Add a pad to the footprint with uuid `footprint`.
    AddPad { footprint: String, pad: Pad },
    /// Set a design setting by path ("rules.clearance", "board.thickness", ...).
    SetSetting { path: String, value: Value },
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
            let i = b.tracks.iter().position(|t| t.uuid == uuid).ok_or_else(|| OpError(format!("no track {uuid}")))?;
            Ok(Op::AddTrack(b.tracks.remove(i)))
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
            let i = b.vias.iter().position(|v| v.uuid == uuid).ok_or_else(|| OpError(format!("no via {uuid}")))?;
            Ok(Op::AddVia(b.vias.remove(i)))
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
        Op::Add(item) => add_item(b, item),
        Op::Remove(r) => remove_item(b, r),
        Op::Replace(item) => replace_item(b, item),
        Op::AddPad { footprint, mut pad } => {
            if pad.uuid.is_empty() {
                pad.uuid = new_uuid();
            }
            if b.footprints.iter().any(|f| f.pads.iter().any(|p| p.uuid == pad.uuid)) {
                return Err(OpError(format!("duplicate pad {}", pad.uuid)));
            }
            let f = b.footprints.iter_mut().find(|f| f.uuid == footprint).ok_or_else(|| OpError(format!("no footprint {footprint}")))?;
            let inv = Op::Remove(ItemRef::new(ItemKind::Pad, pad.uuid.clone()));
            f.pads.push(pad);
            Ok(inv)
        }
        Op::SetSetting { path, value } => set_setting(b, &path, value),
        Op::SetNet { uuid, net } => {
            let id = b.intern_net(&net);
            if let Some(t) = b.tracks.iter_mut().find(|t| t.uuid == uuid) {
                let old = std::mem::replace(&mut t.net, id);
                return Ok(Op::SetNet { uuid, net: b.net_name(old).to_owned() });
            }
            if let Some(v) = b.vias.iter_mut().find(|v| v.uuid == uuid) {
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

fn add_item(b: &mut Board, item: Item) -> Result<Op, OpError> {
    let kind = item.kind();
    let mut item = item;
    macro_rules! fresh {
        ($($v:ident $f:ident),*) => {
            match &mut item {
                $(Item::$v(x) => {
                    if x.uuid.is_empty() {
                        x.uuid = new_uuid();
                    }
                })*
                Item::Pad(_) => return Err(OpError("a pad belongs to a footprint: use AddPad".into())),
                Item::Graphic(x) => {
                    if x.uuid.is_empty() {
                        x.uuid = new_uuid();
                    }
                }
            }
        };
    }
    item_vecs!(fresh);
    let uuid = item.uuid().to_owned();
    if find_item(b, &ItemRef::new(kind, uuid.as_str())).is_some() {
        return Err(dup(kind, &uuid));
    }
    macro_rules! push {
        ($($v:ident $f:ident),*) => {
            match item {
                $(Item::$v(x) => b.$f.push(x),)*
                Item::Graphic(x) => b.graphics.push(x),
                Item::Pad(_) => unreachable!(),
            }
        };
    }
    item_vecs!(push);
    Ok(Op::Remove(ItemRef::new(kind, uuid)))
}

fn remove_item(b: &mut Board, r: ItemRef) -> Result<Op, OpError> {
    macro_rules! remove {
        ($($v:ident $f:ident),*) => {
            match r.kind {
                $(ItemKind::$v => {
                    let i = b.$f.iter().position(|x| x.uuid == r.uuid).ok_or_else(|| missing(r.kind, &r.uuid))?;
                    Ok(Op::Add(Item::$v(b.$f.remove(i))))
                })*
                ItemKind::Pad => {
                    let f = b.footprints.iter_mut().find(|f| f.pads.iter().any(|p| p.uuid == r.uuid)).ok_or_else(|| missing(r.kind, &r.uuid))?;
                    let old = f.clone();
                    f.pads.retain(|p| p.uuid != r.uuid);
                    Ok(Op::Replace(Item::Footprint(old)))
                }
                ItemKind::Graphic => {
                    if let Some(i) = b.graphics.iter().position(|g| g.uuid == r.uuid) {
                        return Ok(Op::Add(Item::Graphic(b.graphics.remove(i))));
                    }
                    let f = b.footprints.iter_mut().find(|f| f.graphics.iter().any(|g| g.uuid == r.uuid)).ok_or_else(|| missing(r.kind, &r.uuid))?;
                    let old = f.clone();
                    f.graphics.retain(|g| g.uuid != r.uuid);
                    Ok(Op::Replace(Item::Footprint(old)))
                }
            }
        };
    }
    item_vecs!(remove)
}

fn replace_item(b: &mut Board, item: Item) -> Result<Op, OpError> {
    let kind = item.kind();
    let uuid = item.uuid().to_owned();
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
        "board.thickness" => length!(b.thickness),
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
        GraphicGeom::Text { at, angle, .. } => {
            *at = xf(*at);
            *angle = norm_angle(*angle + delta);
        }
    }
}
