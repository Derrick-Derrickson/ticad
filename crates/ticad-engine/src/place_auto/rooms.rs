//! Automatic room generation from schematic sheets or component classes
//! (T3.027, REQ_BRD_143, ARCH_MODEL_004, ARCH_PLACE_002).

use std::collections::BTreeMap;
use std::sync::Arc;
use ticad_core::lock::describe_item;
use ticad_core::mech_owner::is_owned;
use ticad_core::{Op, Snapshot};
use ticad_model::area::RoomBinding;
use ticad_model::board::{Board, Keepout, NetId, Zone, ZoneConnection};
use ticad_model::footprint::Footprint;
use ticad_model::item::ItemKind;
use ticad_model::layer::LayerSet;
use ticad_model::units::{Nm, Point, Rect};
use ticad_model::Item;

use crate::place_auto::unplaced::is_unplaced_on_board;
use crate::transform::item_bbox;
use crate::{courtyard, EngineError};

const PACK_SPACING: Nm = 1_000_000; // 1 mm between packed unplaced footprints
const BESIDE_BOARD_GAP: Nm = 2_000_000; // 2 mm minimum gap from board edge

/// Grouping mode for [`generate_rooms`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomGroupBy {
    /// One room per schematic sheet path (`Footprint::sheet_path`).
    Sheet,
    /// One room per component class (`Footprint::component_class`).
    Class,
}

/// Options for [`generate_rooms`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenerateRoomsOptions {
    pub by: RoomGroupBy,
    pub margin: Nm,
}

/// Result of [`generate_rooms`].
#[derive(Clone, Debug, PartialEq)]
pub struct GenerateRoomsOutcome {
    pub ops: Vec<Op>,
    pub created: Vec<String>,
    pub updated: Vec<String>,
    /// Rooms whose outline was left because the zone is mechanically owned.
    pub owned: Vec<String>,
}

impl GenerateRoomsOutcome {
    /// Human-readable summary of generated and updated rooms.
    pub fn describe(&self) -> String {
        let mut text = if self.created.is_empty() && self.updated.is_empty() {
            "no rooms changed".to_owned()
        } else {
            format!(
                "generated {} room(s) ({} created, {} updated)",
                self.created.len() + self.updated.len(),
                self.created.len(),
                self.updated.len()
            )
        };
        if !self.owned.is_empty() {
            text.push_str(&format!("; mechanically owned and left: {}", self.owned.join(", ")));
        }
        text
    }
}

/// Parse `by=sheet|class`.
pub fn parse_room_group_by(raw: &str) -> Result<RoomGroupBy, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "sheet" | "sheet_path" => Ok(RoomGroupBy::Sheet),
        "class" | "component_class" => Ok(RoomGroupBy::Class),
        other => Err(EngineError(format!(
            "by must be 'sheet' or 'class', not '{other}'"
        ))),
    }
}

fn deterministic_room_uuid(by: RoomGroupBy, key: &str) -> String {
    let tag = match by {
        RoomGroupBy::Sheet => "sheet",
        RoomGroupBy::Class => "class",
    };
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x8422_2325_cbf2_9ce4;
    for &b in b"ticad-auto-room:"
        .iter()
        .chain(tag.as_bytes())
        .chain(b":")
        .chain(key.as_bytes())
    {
        h1 ^= u64::from(b);
        h1 = h1.wrapping_mul(0x0100_0000_01b3);
        h2 = h2.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ u64::from(b);
    }
    let hi = h1.rotate_left(13) ^ h2;
    let lo = h2.rotate_left(29) ^ h1;
    let b = [
        (hi >> 56) as u8,
        (hi >> 48) as u8,
        (hi >> 40) as u8,
        (hi >> 32) as u8,
        (hi >> 24) as u8,
        (hi >> 16) as u8,
        ((hi >> 8) as u8 & 0x0f) | 0x40,
        hi as u8,
        ((lo >> 56) as u8 & 0x3f) | 0x80,
        (lo >> 48) as u8,
        (lo >> 40) as u8,
        (lo >> 32) as u8,
        (lo >> 24) as u8,
        (lo >> 16) as u8,
        (lo >> 8) as u8,
        lo as u8,
    ];
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

fn footprint_extent(board: &Board, f: &Footprint) -> Rect {
    let cy = courtyard(f);
    if !cy.is_empty() {
        return cy;
    }
    let bbox = item_bbox(board, ItemKind::Footprint, &f.uuid);
    if !bbox.is_empty() {
        return bbox;
    }
    Rect::from_points(f.pos, f.pos)
}

fn board_outline_bbox(board: &Board) -> Rect {
    let bodies = ticad_route::board_bodies(board);
    if !bodies.is_empty() {
        let mut r = Rect::EMPTY;
        for body in &bodies {
            for p in &body.outer {
                r.add_point(Point::new(p.x.round() as Nm, p.y.round() as Nm));
            }
        }
        if !r.is_empty() {
            return r;
        }
    }
    board.bbox()
}

fn packed_size(board: &Board, fps: &[&Footprint]) -> (Nm, Nm) {
    let mut items: Vec<(Nm, Nm, &str, &str)> = fps
        .iter()
        .map(|f| {
            let ext = footprint_extent(board, f);
            let w = ext.max.x.saturating_sub(ext.min.x).max(1);
            let h = ext.max.y.saturating_sub(ext.min.y).max(1);
            (w, h, f.reference.as_str(), f.uuid.as_str())
        })
        .collect();
    items.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| b.0.cmp(&a.0))
            .then_with(|| a.2.cmp(b.2))
            .then_with(|| a.3.cmp(b.3))
    });

    let total_area: f64 = items
        .iter()
        .map(|(w, h, _, _)| {
            (w.saturating_add(PACK_SPACING)) as f64 * (h.saturating_add(PACK_SPACING)) as f64
        })
        .sum();
    let max_w = items.iter().map(|(w, _, _, _)| *w).max().unwrap_or(1);
    let target_w = (total_area.sqrt() * 1.25).ceil() as Nm;
    let block_w = target_w.max(max_w).max(1);

    let mut cur_x: Nm = 0;
    let mut cur_y: Nm = 0;
    let mut shelf_h: Nm = 0;
    let mut used_w: Nm = 0;
    let mut used_h: Nm = 0;

    for (w, h, _, _) in items {
        if cur_x > 0 && cur_x.saturating_add(w) > block_w {
            cur_x = 0;
            cur_y = cur_y.saturating_add(shelf_h).saturating_add(PACK_SPACING);
            shelf_h = 0;
        }
        used_w = used_w.max(cur_x.saturating_add(w));
        used_h = used_h.max(cur_y.saturating_add(h));
        cur_x = cur_x.saturating_add(w).saturating_add(PACK_SPACING);
        shelf_h = shelf_h.max(h);
    }

    (used_w.max(1), used_h.max(1))
}

fn rect_outline(r: Rect) -> Vec<Vec<Point>> {
    vec![vec![
        Point::new(r.min.x, r.min.y),
        Point::new(r.max.x, r.min.y),
        Point::new(r.max.x, r.max.y),
        Point::new(r.min.x, r.max.y),
    ]]
}

fn room_layers(board: &Board) -> LayerSet {
    let copper = board.copper_stack();
    if copper.is_empty() {
        LayerSet::all_copper()
    } else {
        let mut s = LayerSet::EMPTY;
        for id in copper {
            s.insert(id);
        }
        s
    }
}

/// Generate or update one room per schematic sheet path or component class in a single commit.
///
/// Uses the stage 1 [`RoomBinding`] and `Zone` keepout model unchanged; hand-made rooms (which have
/// their own UUIDs) are never altered.
pub fn generate_rooms(
    snapshot: &Snapshot,
    options: GenerateRoomsOptions,
) -> Result<GenerateRoomsOutcome, EngineError> {
    if options.margin < 0 {
        return Err(EngineError("margin must not be negative".into()));
    }

    let board = &snapshot.board;
    let mut groups: BTreeMap<String, Vec<&Footprint>> = BTreeMap::new();
    for fp in &board.footprints {
        match options.by {
            RoomGroupBy::Sheet => {
                if let Some(path) = fp.sheet_path().filter(|s| !s.is_empty()) {
                    groups.entry(path).or_default().push(fp);
                }
            }
            RoomGroupBy::Class => {
                for cls in &fp.component_class {
                    if !cls.is_empty() {
                        groups.entry(cls.clone()).or_default().push(fp);
                    }
                }
            }
        }
    }

    let b_box = board_outline_bbox(board);
    let gap = options.margin.max(BESIDE_BOARD_GAP);
    let unplaced_x = if b_box.is_empty() {
        0
    } else {
        b_box.max.x.saturating_add(gap)
    };
    let mut unplaced_y = if b_box.is_empty() { 0 } else { b_box.min.y };

    let layers = room_layers(board);
    let allow_all = Keepout {
        tracks: false,
        vias: false,
        pads: false,
        copperpour: false,
        footprints: false,
        keep_in: None,
        height: None,
        stencil: None,
    };

    let mut ops = Vec::new();
    let mut created = Vec::new();
    let mut updated = Vec::new();
    let mut owned = Vec::new();
    let mut rooms = board.rooms.clone();
    let mut rooms_changed = false;

    for (key, fps) in groups {
        let placed: Vec<&Footprint> = fps
            .iter()
            .copied()
            .filter(|f| !is_unplaced_on_board(board, f))
            .collect();

        let room_rect = if !placed.is_empty() {
            let mut bbox = Rect::EMPTY;
            for fp in placed {
                bbox = bbox.union(&footprint_extent(board, fp));
            }
            bbox.inflate(options.margin)
        } else {
            let (pw, ph) = packed_size(board, &fps);
            let rw = pw.saturating_add(options.margin.saturating_mul(2)).max(1);
            let rh = ph.saturating_add(options.margin.saturating_mul(2)).max(1);
            let r = Rect::from_points(
                Point::new(unplaced_x, unplaced_y),
                Point::new(unplaced_x.saturating_add(rw), unplaced_y.saturating_add(rh)),
            );
            unplaced_y = unplaced_y.saturating_add(rh).saturating_add(gap);
            r
        };

        let outline = rect_outline(room_rect);
        let uuid = deterministic_room_uuid(options.by, &key);
        let binding = match options.by {
            RoomGroupBy::Sheet => RoomBinding::Sheet(key.clone()),
            RoomGroupBy::Class => RoomBinding::Class(key.clone()),
        };

        if let Some(existing) = board.zones.iter().find(|z| z.uuid == uuid) {
            let mut next = existing.clone();
            next.name = key.clone();
            if next.outline != outline && is_owned(board, &uuid) {
                owned.push(describe_item(board, Some(ItemKind::Zone), &uuid));
            } else {
                next.outline = outline;
            }
            if next.keepout.is_none() {
                next.keepout = Some(allow_all.clone());
            }
            if &next != existing {
                ops.push(Op::Replace(Item::Zone(next)));
                updated.push(key);
            }
        } else {
            let zone = Zone {
                net: NetId::NONE,
                layers,
                name: key.clone(),
                priority: 0,
                outline,
                fills: Arc::new(Vec::new()),
                clearance: 0,
                min_thickness: 250_000,
                thermal_gap: 0,
                thermal_bridge_width: 0,
                keepout: Some(allow_all.clone()),
                pad_connection: ZoneConnection::default(),
                island_removal: 0,
                min_island_area: 0.0,
                filled: false,
                teardrop: false,
                smoothing: None,
                uuid: uuid.clone(),
            };
            ops.push(Op::Add(Item::Zone(zone)));
            created.push(key);
        }

        if rooms.get(&uuid) != Some(&binding) {
            rooms.insert(uuid, binding);
            rooms_changed = true;
        }
    }

    if rooms_changed {
        ops.push(Op::SetRooms(rooms));
    }

    Ok(GenerateRoomsOutcome {
        ops,
        created,
        updated,
        owned,
    })
}
