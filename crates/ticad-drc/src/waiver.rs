//! DRC waivers: individual, per-rule, persistent, and geometry-hashed (T2.525, ARCH_DRC_008).

use serde::{Deserialize, Serialize};
use ticad_model::annot::DimKind;
use ticad_model::{Board, Graphic, GraphicGeom, LayerId, Nm, PadShape, Point, Shape, TrackGeom};

use crate::{Violation, ViolationKey, ViolationState};

/// Legacy v0.3.0 geometry hash version (absolute coordinates, pre-T2.556).
pub const HASH_VERSION_LEGACY: u8 = 0;
/// Current geometry hash version (relative to first item origin for multi-item waivers,
/// absolute for single-item waivers, full dimension & pad-layer coverage).
pub const CURRENT_HASH_VERSION: u8 = 1;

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
    /// Schema version of [`Self::geometry_hash`] (`0` = legacy v0.3.0 absolute hash, `1` = relative hash).
    #[serde(default)]
    pub hash_version: u8,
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
            hash_version: CURRENT_HASH_VERSION,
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
        if self.hash_version > CURRENT_HASH_VERSION {
            return false;
        }
        self.geometry_hash == geometry_hash_with_version(b, &self.item_uuids, self.hash_version)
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

/// Upgrade any active legacy (`hash_version == 0`) waivers to [`CURRENT_HASH_VERSION`].
pub fn upgrade_legacy_waivers(b: &Board, waivers: &mut [Waiver]) {
    for w in waivers {
        if w.hash_version == HASH_VERSION_LEGACY && w.is_valid_for(b) {
            w.geometry_hash = geometry_hash(b, &w.item_uuids);
            w.hash_version = CURRENT_HASH_VERSION;
        }
    }
}

/// Deterministic FNV-1a 64-bit hash of the geometry of all items named in `item_uuids`.
///
/// Material geometry comprises each item's shape and dimensions, its layer(s), its existence, and
/// item positions:
/// - For waivers naming two or more items, positions are hashed **relative to each other** (anchored
///   at the first present item's position in sorted UUID order), so a rigid translation of all
///   involved items together preserves the hash and keeps the waiver active.
/// - For single-item waivers (such as `copper_edge_clearance` or other checks measured against
///   external geometry), positions are hashed in absolute coordinates (`Point::ZERO` origin) so
///   moving the item changes the hash and invalidates the waiver.
///
/// Moving one item relative to another, moving a single-item waiver, reshaping, changing layers, or
/// deleting an item changes the hash and invalidates the waiver (REQ_RUL_163).
pub fn geometry_hash(b: &Board, item_uuids: &[String]) -> u64 {
    geometry_hash_with_version(b, item_uuids, CURRENT_HASH_VERSION)
}

fn geometry_hash_with_version(b: &Board, item_uuids: &[String], hash_version: u8) -> u64 {
    let legacy = hash_version == HASH_VERSION_LEGACY;
    let mut sorted: Vec<&str> = item_uuids.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    let origin = if legacy || sorted.len() < 2 {
        Point::ZERO
    } else {
        sorted
            .iter()
            .find_map(|uuid| first_item_pos(b, uuid))
            .unwrap_or(Point::ZERO)
    };
    let mut h = Fnv64::new();
    h.write_u64(sorted.len() as u64);
    for uuid in sorted {
        h.write_str(uuid);
        hash_item_by_uuid(b, uuid, origin, legacy, &mut h);
    }
    h.finish()
}

fn graphic_pos(g: &Graphic) -> Option<Point> {
    match &g.geom {
        GraphicGeom::Simple(shape) => match *shape {
            Shape::Segment { a, .. } | Shape::Rect { a, .. } => Some(a),
            Shape::Arc { start, .. } => Some(start),
            Shape::Circle { center, .. } => Some(center),
        },
        GraphicGeom::Poly(pts) => pts.first().copied(),
        GraphicGeom::Text { item, .. } => Some(item.at),
    }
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
        if let Some(g) = fp.graphics.iter().find(|g| g.uuid == uuid) {
            return graphic_pos(g).or(Some(fp.pos));
        }
    }
    if let Some(z) = b.zones.iter().find(|z| z.uuid == uuid) {
        return z.outline.iter().flatten().next().copied();
    }
    if let Some(g) = b.graphics.iter().find(|g| g.uuid == uuid) {
        return graphic_pos(g);
    }
    if let Some(d) = b.dimensions.iter().find(|d| d.uuid == uuid) {
        return Some(d.last[0]);
    }
    if let Some(t) = b.texts.iter().find(|t| t.uuid == uuid) {
        return Some(t.at);
    }
    None
}

fn hash_item_by_uuid(b: &Board, uuid: &str, origin: Point, legacy: bool, h: &mut Fnv64) {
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
            if !legacy {
                h.write_bytes(&pad.layers.0.to_le_bytes());
            }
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
        if !legacy {
            h.write_u8(dim_kind_tag(d.kind));
            h.write_u8(u8::from(d.reflex));
            h.write_rel_point(d.last[0], origin);
            h.write_rel_point(d.last[1], origin);
            h.write_rel_point(d.last_c, origin);
        }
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

fn dim_kind_tag(k: DimKind) -> u8 {
    match k {
        DimKind::Aligned => 1,
        DimKind::Horizontal => 2,
        DimKind::Vertical => 3,
        DimKind::OrdinateX => 4,
        DimKind::OrdinateY => 5,
        DimKind::Angular => 6,
        DimKind::Radius => 7,
        DimKind::Diameter => 8,
        DimKind::CentreMark => 9,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Severity;
    use ticad_model::annot::Dimension;
    use ticad_model::{NetId, Track, Zone};

    fn two_track_board() -> Board {
        let mut b = Board::default();
        b.tracks.push(Track {
            geom: TrackGeom::Segment {
                a: Point::mm(10.0, 10.0),
                b: Point::mm(15.0, 10.0),
            },
            width: 250_000,
            layer: LayerId::F_CU,
            net: NetId(1),
            uuid: "00000000-0000-0000-0000-000000000010".into(),
            locked: false,
        });
        b.tracks.push(Track {
            geom: TrackGeom::Segment {
                a: Point::mm(10.0, 10.3),
                b: Point::mm(15.0, 10.3),
            },
            width: 250_000,
            layer: LayerId::F_CU,
            net: NetId(2),
            uuid: "00000000-0000-0000-0000-000000000011".into(),
            locked: false,
        });
        b
    }

    #[test]
    fn legacy_waiver_json_without_hash_version_is_active_on_unchanged_board() {
        let mut board = two_track_board();
        let uuids = vec![
            "00000000-0000-0000-0000-000000000010".to_owned(),
            "00000000-0000-0000-0000-000000000011".to_owned(),
        ];
        // Compute the exact v0.3.0 absolute hash (hash_version = 0).
        let legacy_hash = geometry_hash_with_version(&board, &uuids, HASH_VERSION_LEGACY);
        assert_ne!(legacy_hash, geometry_hash(&board, &uuids));

        // Simulate a v0.3.0 saved waiver JSON (no `hash_version` field).
        let legacy_json = format!(
            r#"[{{"check":"clearance","item_uuids":["00000000-0000-0000-0000-000000000010","00000000-0000-0000-0000-000000000011"],"layer":"F.Cu","pos":[10000000,10150000],"rule":"clearance","geometry_hash":{legacy_hash},"comment":"v0.3.0 waiver","author":"alice","timestamp_ms":1700000000000}}]"#
        );
        board.waivers = legacy_json;

        let mut parsed = parse_waivers(&board.waivers);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].hash_version, HASH_VERSION_LEGACY);
        assert_eq!(parsed[0].status(&board), WaiverStatus::Active);

        let mut violations = vec![Violation {
            kind: "clearance",
            rule: "clearance".into(),
            items: Vec::new(),
            item_uuids: uuids.clone(),
            pos: Point::mm(10.0, 10.15),
            layer: Some(LayerId::F_CU),
            required: None,
            actual: None,
            severity: Severity::Error,
            state: ViolationState::Open,
        }];
        apply_waivers(&board, &mut violations);
        assert_eq!(violations[0].state, ViolationState::Waived);

        // Upgrading active legacy waivers transitions them to CURRENT_HASH_VERSION.
        upgrade_legacy_waivers(&board, &mut parsed);
        assert_eq!(parsed[0].hash_version, CURRENT_HASH_VERSION);
        assert_eq!(parsed[0].geometry_hash, geometry_hash(&board, &uuids));
        assert_eq!(parsed[0].status(&board), WaiverStatus::Active);

        // Changing geometry invalidates the legacy waiver.
        if let TrackGeom::Segment { a, .. } = &mut board.tracks[1].geom {
            a.y += 100_000;
        }
        let legacy_again = parse_waivers(&board.waivers);
        assert_eq!(legacy_again[0].status(&board), WaiverStatus::Invalidated);
    }

    #[test]
    fn rigid_move_preserves_hash_for_zones_graphics_and_dimensions() {
        let mut board = Board::default();
        board.zones.push(Zone {
            net: NetId(1),
            layers: ticad_model::LayerSet::single(LayerId::F_CU),
            name: String::new(),
            priority: 0,
            outline: vec![vec![
                Point::mm(0.0, 0.0),
                Point::mm(10.0, 0.0),
                Point::mm(10.0, 10.0),
            ]],
            fills: std::sync::Arc::new(Vec::new()),
            clearance: 200_000,
            min_thickness: 100_000,
            thermal_gap: 200_000,
            thermal_bridge_width: 200_000,
            keepout: None,
            pad_connection: ticad_model::ZoneConnection::Thermal,
            island_removal: 0,
            min_island_area: 0.0,
            filled: false,
            teardrop: false,
            smoothing: None,
            uuid: "zone-1".into(),
        });
        board.graphics.push(Graphic {
            geom: GraphicGeom::Simple(Shape::Segment {
                a: Point::mm(1.0, 2.0),
                b: Point::mm(5.0, 2.0),
            }),
            layer: LayerId::DWGS_USER,
            width: 100_000,
            filled: false,
            net: NetId(0),
            uuid: "gfx-1".into(),
        });
        board.dimensions.push(Dimension {
            uuid: "dim-1".into(),
            layer: LayerId::DWGS_USER,
            height: 2_000_000,
            last: [Point::mm(1.0, 2.0), Point::mm(5.0, 2.0)],
            last_c: Point::ZERO,
            ..Dimension::default()
        });

        let z_uuids = vec!["zone-1".to_owned()];
        let g_uuids = vec!["gfx-1".to_owned()];
        let d_uuids = vec!["dim-1".to_owned()];
        let all_uuids = vec!["zone-1".to_owned(), "gfx-1".to_owned(), "dim-1".to_owned()];

        let h_z = geometry_hash(&board, &z_uuids);
        let h_g = geometry_hash(&board, &g_uuids);
        let h_d = geometry_hash(&board, &d_uuids);
        let h_all = geometry_hash(&board, &all_uuids);

        // Rigid translation by (3 mm, 4 mm): single-item hashes change (absolute coordinates),
        // while the multi-item hash is preserved (relative coordinates).
        let dx = 3_000_000;
        let dy = 4_000_000;
        for p in &mut board.zones[0].outline[0] {
            p.x += dx;
            p.y += dy;
        }
        if let GraphicGeom::Simple(Shape::Segment { a, b }) = &mut board.graphics[0].geom {
            a.x += dx;
            a.y += dy;
            b.x += dx;
            b.y += dy;
        }
        board.dimensions[0].last[0].x += dx;
        board.dimensions[0].last[0].y += dy;
        board.dimensions[0].last[1].x += dx;
        board.dimensions[0].last[1].y += dy;
        board.dimensions[0].last_c.x += dx;
        board.dimensions[0].last_c.y += dy;

        assert_ne!(geometry_hash(&board, &z_uuids), h_z);
        assert_ne!(geometry_hash(&board, &g_uuids), h_g);
        assert_ne!(geometry_hash(&board, &d_uuids), h_d);
        assert_eq!(geometry_hash(&board, &all_uuids), h_all);

        // Reshaping the dimension changes both its single-item hash and the multi-item hash.
        board.dimensions[0].last[1].x += 1_000_000;
        assert_ne!(geometry_hash(&board, &d_uuids), h_d);
        assert_ne!(geometry_hash(&board, &all_uuids), h_all);
    }

    #[test]
    fn single_item_waiver_invalidates_when_item_moves() {
        let mut board = two_track_board();
        let single = vec!["00000000-0000-0000-0000-000000000010".to_owned()];
        let h_initial = geometry_hash(&board, &single);
        assert_eq!(
            h_initial,
            geometry_hash_with_version(&board, &single, HASH_VERSION_LEGACY)
        );

        if let TrackGeom::Segment { a, b } = &mut board.tracks[0].geom {
            a.x += 500_000;
            b.x += 500_000;
        }
        assert_ne!(geometry_hash(&board, &single), h_initial);
    }
}
