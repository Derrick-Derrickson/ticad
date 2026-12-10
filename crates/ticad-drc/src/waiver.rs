//! DRC waivers: individual, per-rule, persistent, and geometry-hashed (T2.525, ARCH_DRC_008).

use serde::{Deserialize, Serialize};
use ticad_model::{Board, GraphicGeom, LayerId, Nm, PadShape, Point, Shape, TrackGeom};

use crate::{Violation, ViolationKey, ViolationState};

/// Validity state of a stored [`Waiver`] against the current board geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaiverStatus {
    /// All involved items still exist with the same geometry hash.
    Active,
    /// At least one involved item was moved, reshaped, or deleted.
    Invalidated,
}

mod layer_opt_serde {
    use serde::{Deserialize, Deserializer, Serializer};
    use ticad_model::LayerId;

    pub fn serialize<S: Serializer>(v: &Option<LayerId>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(l) => s.serialize_some(&l.name()),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<LayerId>, D::Error> {
        let opt = Option::<String>::deserialize(d)?;
        Ok(opt.and_then(|name| LayerId::from_name(&name)))
    }
}

/// Persistent record of a waived DRC violation (REQ_RUL_158, REQ_RUL_159, REQ_RUL_160).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Waiver {
    /// Check / violation type identifier (matches [`ViolationKey::check`]).
    pub check: String,
    /// Sorted UUIDs of the involved items (matches [`ViolationKey::item_uuids`]).
    pub item_uuids: Vec<String>,
    /// Layer on which the violation occurred, if layer-specific.
    #[serde(default, with = "layer_opt_serde")]
    pub layer: Option<LayerId>,
    /// Representative violation position in nanometres.
    pub pos: [Nm; 2],
    /// First involved item's position in nanometres (used by KiCad `drc_exclusions`).
    #[serde(default)]
    pub kicad_pos: Option<[Nm; 2]>,
    /// Design rule name that produced the violation.
    #[serde(default)]
    pub rule: String,
    /// Deterministic FNV-1a 64-bit hash of the involved items' geometry at waiver creation.
    pub geometry_hash: u64,
    /// User comment explaining why the violation is waived.
    #[serde(default)]
    pub comment: String,
    /// Author from the user's profile (may be empty).
    #[serde(default)]
    pub author: String,
    /// Creation timestamp (milliseconds since Unix epoch, from injected clock).
    pub timestamp_ms: u64,
}

impl Waiver {
    /// Constructs a [`Waiver`] from a [`Violation`] on `b`.
    pub fn from_violation(
        b: &Board,
        v: &Violation,
        comment: String,
        author: String,
        timestamp_ms: u64,
    ) -> Self {
        let mut item_uuids = v.item_uuids.clone();
        item_uuids.sort();
        let geometry_hash = geometry_hash(b, &item_uuids);
        let kicad_pos = v
            .item_uuids
            .first()
            .and_then(|u| first_item_pos(b, u))
            .map(|p| [p.x, p.y]);
        Self {
            check: v.kind.to_owned(),
            item_uuids,
            layer: v.layer,
            pos: [v.pos.x, v.pos.y],
            kicad_pos,
            rule: v.rule.clone(),
            geometry_hash,
            comment,
            author,
            timestamp_ms,
        }
    }

    /// True when this waiver's identity matches `key`.
    pub fn matches_key(&self, key: &ViolationKey) -> bool {
        self.check == key.check && self.layer == key.layer && self.item_uuids == key.item_uuids
    }

    /// True when the involved items on `b` still have the same geometry hash.
    pub fn is_valid_for(&self, b: &Board) -> bool {
        self.geometry_hash == geometry_hash(b, &self.item_uuids)
    }

    /// Returns whether this waiver is active or invalidated on `b`.
    pub fn status(&self, b: &Board) -> WaiverStatus {
        if self.is_valid_for(b) {
            WaiverStatus::Active
        } else {
            WaiverStatus::Invalidated
        }
    }
}

/// Parse stored waivers from `board.waivers`.
pub fn parse_waivers(json: &str) -> Vec<Waiver> {
    let trimmed = json.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    serde_json::from_str(trimmed).unwrap_or_default()
}

/// Encode waivers into canonical JSON for `board.waivers` (empty string when empty).
pub fn encode_waivers(waivers: &[Waiver]) -> String {
    if waivers.is_empty() {
        return String::new();
    }
    serde_json::to_string(waivers).unwrap_or_default()
}

/// Insert or replace `new_waiver` by `(check, layer, item_uuids)` and keep deterministic order.
pub fn merge_waiver(waivers: &mut Vec<Waiver>, new_waiver: Waiver) {
    if let Some(slot) = waivers.iter_mut().find(|w| {
        w.check == new_waiver.check
            && w.layer == new_waiver.layer
            && w.item_uuids == new_waiver.item_uuids
    }) {
        *slot = new_waiver;
    } else {
        waivers.push(new_waiver);
    }
    waivers.sort_by(|a, b| {
        a.check
            .cmp(&b.check)
            .then_with(|| a.layer.cmp(&b.layer))
            .then_with(|| a.item_uuids.cmp(&b.item_uuids))
    });
}

/// Mark violations matched by an active waiver on `b` as [`ViolationState::Waived`].
pub fn apply_waivers(b: &Board, violations: &mut [Violation]) {
    if b.waivers.trim().is_empty() {
        return;
    }
    let waivers = parse_waivers(&b.waivers);
    if waivers.is_empty() {
        return;
    }
    let active: Vec<&Waiver> = waivers.iter().filter(|w| w.is_valid_for(b)).collect();
    if active.is_empty() {
        return;
    }
    for v in violations {
        let key = v.key();
        if active.iter().any(|w| w.matches_key(&key)) {
            v.state = ViolationState::Waived;
        }
    }
}

/// Deterministic FNV-1a 64-bit hash of the geometry of all items named in `item_uuids`.
///
/// Material geometry comprises each item's shape and dimensions, its layer(s), its existence, and
/// all item positions **relative to each other** (anchored at the first present item's position in
/// sorted UUID order). A rigid translation of all involved items together preserves the hash and
/// keeps the waiver active; moving one item relative to another, reshaping, changing layers, or
/// deleting an item changes the hash and invalidates the waiver (REQ_RUL_163).
pub fn geometry_hash(b: &Board, item_uuids: &[String]) -> u64 {
    let mut sorted: Vec<&str> = item_uuids.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    let origin = sorted
        .iter()
        .find_map(|uuid| first_item_pos(b, uuid))
        .unwrap_or(Point::ZERO);
    let mut h = Fnv64::new();
    h.write_u64(sorted.len() as u64);
    for uuid in sorted {
        h.write_str(uuid);
        hash_item_by_uuid(b, uuid, origin, &mut h);
    }
    h.finish()
}

fn first_item_pos(b: &Board, uuid: &str) -> Option<Point> {
    if let Some(t) = b.tracks.iter().find(|t| t.uuid == uuid) {
        return Some(t.endpoints().0);
    }
    if let Some(v) = b.vias.iter().find(|v| v.uuid == uuid) {
        return Some(v.pos);
    }
    for fp in b.footprints.iter() {
        if fp.uuid == uuid {
            return Some(fp.pos);
        }
        if let Some(pad) = fp.pads.iter().find(|p| p.uuid == uuid) {
            return Some(pad.pos);
        }
    }
    if let Some(t) = b.texts.iter().find(|t| t.uuid == uuid) {
        return Some(t.at);
    }
    None
}

fn hash_item_by_uuid(b: &Board, uuid: &str, origin: Point, h: &mut Fnv64) {
    if let Some(t) = b.tracks.iter().find(|t| t.uuid == uuid) {
        h.write_u8(1);
        match t.geom {
            TrackGeom::Segment { a, b } => {
                h.write_u8(1);
                h.write_rel_point(a, origin);
                h.write_rel_point(b, origin);
            }
            TrackGeom::Arc { start, mid, end } => {
                h.write_u8(2);
                h.write_rel_point(start, origin);
                h.write_rel_point(mid, origin);
                h.write_rel_point(end, origin);
            }
        }
        h.write_i64(t.width);
        h.write_u8(t.layer.0);
        return;
    }
    if let Some(v) = b.vias.iter().find(|v| v.uuid == uuid) {
        h.write_u8(2);
        h.write_rel_point(v.pos, origin);
        h.write_i64(v.size);
        h.write_i64(v.drill);
        h.write_u8(v.layers.0.0);
        h.write_u8(v.layers.1.0);
        return;
    }
    for fp in b.footprints.iter() {
        if fp.uuid == uuid {
            h.write_u8(3);
            h.write_rel_point(fp.pos, origin);
            h.write_f64(fp.angle);
            h.write_u8(fp.layer.0);
            return;
        }
        if let Some(pad) = fp.pads.iter().find(|p| p.uuid == uuid) {
            h.write_u8(4);
            h.write_rel_point(fp.pos, origin);
            h.write_f64(fp.angle);
            h.write_rel_point(pad.pos, origin);
            h.write_i64(pad.size.0);
            h.write_i64(pad.size.1);
            h.write_f64(pad.angle);
            h.write_u8(shape_tag(&pad.shape));
            h.write_bytes(&pad.layers.0.to_le_bytes());
            h.write_opt_i64(pad.drill.as_ref().map(|d| d.size.0));
            h.write_opt_i64(pad.drill.as_ref().map(|d| d.size.1));
            return;
        }
        if let Some(g) = fp.graphics.iter().find(|g| g.uuid == uuid) {
            h.write_u8(5);
            h.write_rel_point(fp.pos, origin);
            h.write_f64(fp.angle);
            hash_graphic(g, origin, h);
            return;
        }
    }
    if let Some(z) = b.zones.iter().find(|z| z.uuid == uuid) {
        h.write_u8(6);
        h.write_i64(z.clearance);
        h.write_i64(z.min_thickness);
        h.write_u64(z.outline.len() as u64);
        for ring in &z.outline {
            h.write_u64(ring.len() as u64);
            for &p in ring {
                h.write_rel_point(p, origin);
            }
        }
        return;
    }
    if let Some(g) = b.graphics.iter().find(|g| g.uuid == uuid) {
        h.write_u8(7);
        hash_graphic(g, origin, h);
        return;
    }
    if let Some(d) = b.dimensions.iter().find(|d| d.uuid == uuid) {
        h.write_u8(8);
        h.write_i64(d.height);
        h.write_u8(d.layer.0);
        return;
    }
    if let Some(t) = b.texts.iter().find(|t| t.uuid == uuid) {
        h.write_u8(9);
        h.write_rel_point(t.at, origin);
        h.write_f64(t.angle);
        h.write_u8(t.layer.0);
        return;
    }
    h.write_u8(0);
}

fn hash_graphic(g: &ticad_model::Graphic, origin: Point, h: &mut Fnv64) {
    h.write_u8(g.layer.0);
    h.write_i64(g.width);
    match &g.geom {
        GraphicGeom::Simple(shape) => {
            h.write_u8(1);
            match *shape {
                Shape::Segment { a, b } => {
                    h.write_u8(1);
                    h.write_rel_point(a, origin);
                    h.write_rel_point(b, origin);
                }
                Shape::Arc { start, mid, end } => {
                    h.write_u8(2);
                    h.write_rel_point(start, origin);
                    h.write_rel_point(mid, origin);
                    h.write_rel_point(end, origin);
                }
                Shape::Circle { center, radius } => {
                    h.write_u8(3);
                    h.write_rel_point(center, origin);
                    h.write_i64(radius);
                }
                Shape::Rect { a, b } => {
                    h.write_u8(4);
                    h.write_rel_point(a, origin);
                    h.write_rel_point(b, origin);
                }
            }
        }
        GraphicGeom::Poly(pts) => {
            h.write_u8(2);
            h.write_u64(pts.len() as u64);
            for &p in pts {
                h.write_rel_point(p, origin);
            }
        }
        GraphicGeom::Text { item, .. } => {
            h.write_u8(3);
            h.write_rel_point(item.at, origin);
            h.write_f64(item.angle);
            h.write_u8(item.layer.0);
        }
    }
}

fn shape_tag(s: &PadShape) -> u8 {
    match s {
        PadShape::Circle => 1,
        PadShape::Rect => 2,
        PadShape::Oval => 3,
        PadShape::RoundRect { .. } => 4,
        PadShape::Trapezoid { .. } => 5,
        PadShape::ChamferedRect { .. } => 6,
        PadShape::Custom { .. } => 7,
        PadShape::RoundRectAbs { .. } => 8,
    }
}

struct Fnv64(u64);

impl Fnv64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;

    fn new() -> Self {
        Self(Self::OFFSET)
    }

    fn write_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(Self::PRIME);
        }
    }

    fn write_u8(&mut self, v: u8) {
        self.write_bytes(&[v]);
    }

    fn write_u64(&mut self, v: u64) {
        self.write_bytes(&v.to_le_bytes());
    }

    fn write_i64(&mut self, v: i64) {
        self.write_bytes(&v.to_le_bytes());
    }

    fn write_f64(&mut self, v: f64) {
        let norm = if v == 0.0 { 0.0 } else { v };
        self.write_bytes(&norm.to_bits().to_le_bytes());
    }

    fn write_str(&mut self, s: &str) {
        self.write_u64(s.len() as u64);
        self.write_bytes(s.as_bytes());
    }

    fn write_rel_point(&mut self, p: Point, origin: Point) {
        self.write_i64(p.x.wrapping_sub(origin.x));
        self.write_i64(p.y.wrapping_sub(origin.y));
    }

    fn write_opt_i64(&mut self, v: Option<i64>) {
        match v {
            Some(x) => {
                self.write_u8(1);
                self.write_i64(x);
            }
            None => self.write_u8(0),
        }
    }

    fn finish(self) -> u64 {
        self.0
    }
}
