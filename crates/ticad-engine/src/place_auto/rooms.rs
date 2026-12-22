//! Rooms generated from schematic sheets or component classes (T3.027, REQ_BRD_143,
//! ARCH_MODEL_004, ARCH_PLACE_002).
//!
//! A generated room is an ordinary stage 1 room. It is told apart from a hand-made one by its
//! uuid, which is derived from its binding, so a rerun finds and updates it.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use ticad_core::lock::is_locked;
use ticad_core::{Op, Snapshot};
use ticad_model::area::RoomBinding;
use ticad_model::board::{Board, Keepout, NetId, Zone, ZoneConnection};
use ticad_model::footprint::Footprint;
use ticad_model::layer::{LayerId, LayerSet};
use ticad_model::units::{Nm, Point, Rect};
use ticad_model::Item;

use super::pack::footprint_extent;
use crate::EngineError;

/// Gap between components in a packed room: the default spacing of `place.arrange`, so that
/// arranging into the room places all of them.
const PACK_GAP: Nm = 1_000_000;
/// Gap between the board and the rooms beside it, and between those rooms.
const ROOM_GAP: Nm = 2_000_000;
/// Largest accepted margin (1 m), which also keeps the outline arithmetic from overflowing.
const MAX_MARGIN: Nm = 1_000_000_000;

/// What one room is generated for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoomsBy {
    Sheet,
    Class,
}

/// Parse a `by` string (`sheet` or `class`).
pub fn parse_rooms_by(raw: &str) -> Result<RoomsBy, EngineError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "sheet" => Ok(RoomsBy::Sheet),
        "class" => Ok(RoomsBy::Class),
        other => Err(EngineError(format!("by must be 'sheet' or 'class', not '{other}'"))),
    }
}

/// Result of [`generate_rooms`]. Rooms are listed by sheet path or class name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoomsOutcome {
    pub ops: Vec<Op>,
    pub created: Vec<String>,
    pub updated: Vec<String>,
    /// Left to the hand-made room with the same binding.
    pub hand_made: Vec<String>,
    /// Generated rooms that are locked and were not updated.
    pub locked: Vec<String>,
    /// Components with no sheet path (or no class), which get no room.
    pub unbound: usize,
}

impl RoomsOutcome {
    /// Human-readable summary.
    pub fn describe(&self) -> String {
        let mut parts = vec![format!(
            "created {} room(s), updated {}",
            self.created.len(),
            self.updated.len()
        )];
        if !self.hand_made.is_empty() {
            parts.push(format!("kept hand-made room(s) for {}", self.hand_made.join(", ")));
        }
        if !self.locked.is_empty() {
            parts.push(format!("locked room(s) unchanged: {}", self.locked.join(", ")));
        }
        if self.unbound > 0 {
            parts.push(format!("{} component(s) without a room", self.unbound));
        }
        parts.join("; ")
    }
}

/// The `n`th candidate uuid of the generated room for a binding: FNV-1a of the binding, written
/// as a version 8 uuid.
fn room_uuid(by: RoomsBy, key: &str, n: u32) -> String {
    let text = format!("ticad:generated_room\0{by:?}\0{key}\0{n}");
    let fnv = |seed: u64| {
        text.bytes().fold(seed, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3))
    };
    let (a, b) = (fnv(0xcbf2_9ce4_8422_2325), fnv(0x6c62_272e_07bb_0142));
    format!(
        "{:08x}-{:04x}-8{:03x}-{:04x}-{:012x}",
        a >> 32,
        (a >> 16) & 0xffff,
        a & 0xfff,
        0x8000 | ((b >> 48) & 0x3fff),
        b & 0xffff_ffff_ffff
    )
}

/// The generated room of a binding if there is one, and the uuid it has or a new one takes.
fn find_room<'a>(
    board: &'a Board,
    by: RoomsBy,
    key: &str,
    binding: &RoomBinding,
) -> (Option<&'a Zone>, String) {
    let mut free = None;
    let mut n = 0;
    // Look a few candidates past the first free one, in case an earlier room was deleted.
    while free.is_none() || n < 8 {
        let uuid = room_uuid(by, key, n);
        match board.zones.iter().find(|z| z.uuid == uuid) {
            Some(z) if board.rooms.get(&uuid) == Some(binding) => return (Some(z), uuid),
            // Rebound by the user: it is theirs now.
            Some(_) => {}
            None => {
                free.get_or_insert(uuid);
            }
        }
        n += 1;
    }
    (None, free.unwrap_or_default())
}

fn union(footprints: &[&Footprint], board: &Board) -> Rect {
    footprints.iter().fold(Rect::EMPTY, |r, f| r.union(&footprint_extent(board, f)))
}

/// Width and height of the footprints packed in shelves, tallest first, as `place.arrange` does.
fn packed_size(board: &Board, footprints: &[&Footprint]) -> (Nm, Nm) {
    // (height, width, reference)
    let mut sizes: Vec<(Nm, Nm, &str)> = footprints
        .iter()
        .map(|f| {
            let r = footprint_extent(board, f);
            (r.max.y - r.min.y, r.max.x - r.min.x, f.reference.as_str())
        })
        .collect();
    sizes.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then(a.2.cmp(b.2)));
    let area: f64 = sizes.iter().map(|s| (s.0 + PACK_GAP) as f64 * (s.1 + PACK_GAP) as f64).sum();
    let widest = sizes.iter().map(|s| s.1).max().unwrap_or(0);
    let limit = ((area.sqrt() * 1.25).ceil() as Nm).max(widest);

    let (mut x, mut y, mut shelf, mut width) = (0, 0, 0, 0);
    for (h, w, _) in sizes {
        if x > 0 && x + w > limit {
            (x, y, shelf) = (0, y + shelf + PACK_GAP, 0);
        }
        width = width.max(x + w);
        x += w + PACK_GAP;
        shelf = shelf.max(h);
    }
    (width, y + shelf)
}

fn outline_bbox(z: &Zone) -> Rect {
    let mut r = Rect::EMPTY;
    z.outline.iter().flatten().for_each(|&p| r.add_point(p));
    r
}

fn overlap(a: Rect, b: Rect) -> bool {
    a.min.x < b.max.x && b.min.x < a.max.x && a.min.y < b.max.y && b.min.y < a.max.y
}

struct Plan<'a> {
    key: String,
    binding: RoomBinding,
    members: Vec<&'a Footprint>,
    old: Option<&'a Zone>,
    uuid: String,
    /// `None` until the room is put beside the board.
    rect: Option<Rect>,
}

/// One room per sheet path or component class, bound to it and sized to the courtyards of its
/// placed components plus `margin`. A component is unplaced when its origin is outside the board
/// outline, as in `place.unplaced`. The room of components that are all unplaced is sized to their
/// packed area and put beside the board, unless they already sit in it. No component moves.
pub fn generate_rooms(
    snapshot: &Snapshot,
    by: RoomsBy,
    margin: Nm,
) -> Result<RoomsOutcome, EngineError> {
    if !(0..=MAX_MARGIN).contains(&margin) {
        return Err(EngineError("margin must be between 0 and 1000 mm".into()));
    }
    let board = &snapshot.board;
    let mut out = RoomsOutcome::default();

    let mut groups: BTreeMap<String, Vec<&Footprint>> = BTreeMap::new();
    for f in board.footprints.iter() {
        let keys: BTreeSet<String> = match by {
            RoomsBy::Sheet => f.sheet_path().into_iter().collect(),
            RoomsBy::Class => f.component_class.iter().cloned().collect(),
        };
        if keys.is_empty() {
            out.unbound += 1;
        }
        for k in keys {
            groups.entry(k).or_default().push(f);
        }
    }
    if groups.is_empty() {
        return Err(EngineError(match by {
            RoomsBy::Sheet => "no component has a schematic sheet path".into(),
            RoomsBy::Class => "no component has a component class".into(),
        }));
    }

    let bodies = ticad_route::board_bodies(board);
    let off_board = |f: &Footprint| {
        !bodies.is_empty() && !ticad_geom::contour::pt_in_bodies(ticad_geom::P::from(f.pos), &bodies)
    };

    let mut plans = Vec::new();
    for (key, members) in groups {
        let binding = match by {
            RoomsBy::Sheet => RoomBinding::Sheet(key.clone()),
            RoomsBy::Class => RoomBinding::Class(key.clone()),
        };
        let (old, uuid) = find_room(board, by, &key, &binding);
        match old {
            Some(z) if is_locked(board, &z.uuid) => {
                out.locked.push(key);
                continue;
            }
            None if board.zones.iter().any(|z| board.rooms.get(&z.uuid) == Some(&binding)) => {
                out.hand_made.push(key);
                continue;
            }
            _ => {}
        }
        let placed: Vec<&Footprint> = members.iter().copied().filter(|f| !off_board(f)).collect();
        let rect = if !placed.is_empty() {
            Some(union(&placed, board).inflate(margin))
        } else {
            let all = union(&members, board);
            old.map(outline_bbox)
                .filter(|r| r.contains(all.min) && r.contains(all.max))
                .map(|_| all.inflate(margin))
        };
        plans.push(Plan { key, binding, members, old, uuid, rect });
    }

    // What the rooms beside the board must not cover: other areas, the rooms sized above and
    // loose parts that no packed room will take.
    let relaid: HashSet<&str> = plans.iter().map(|p| p.uuid.as_str()).collect();
    let packed: HashSet<&str> = plans
        .iter()
        .filter(|p| p.rect.is_none())
        .flat_map(|p| p.members.iter().map(|f| f.uuid.as_str()))
        .collect();
    let mut taken: Vec<Rect> = board
        .zones
        .iter()
        .filter(|z| z.keepout.is_some() && !relaid.contains(z.uuid.as_str()))
        .map(outline_bbox)
        .chain(plans.iter().filter_map(|p| p.rect))
        .chain(
            board
                .footprints
                .iter()
                .filter(|f| off_board(f) && !packed.contains(f.uuid.as_str()))
                .map(|f| footprint_extent(board, f)),
        )
        .collect();
    let edge = board.bbox();
    for plan in plans.iter_mut().filter(|p| p.rect.is_none()) {
        let (w, h) = packed_size(board, &plan.members);
        let mut min = Point::new(edge.max.x + ROOM_GAP, edge.min.y);
        let rect = loop {
            let max = Point::new(min.x + w + 2 * margin, min.y + h + 2 * margin);
            let r = Rect::from_points(min, max);
            match taken.iter().find(|t| overlap(r, **t)) {
                Some(t) => min.y = t.max.y + ROOM_GAP,
                None => break r,
            }
        };
        taken.push(rect);
        plan.rect = Some(rect);
    }

    let mut rooms = board.rooms.clone();
    for plan in plans {
        let Some(mut r) = plan.rect else { continue };
        // A part with no extent and no margin would give an empty outline.
        if r.min.x == r.max.x || r.min.y == r.max.y {
            r = r.inflate(PACK_GAP / 2);
        }
        let outline = vec![vec![
            r.min,
            Point::new(r.max.x, r.min.y),
            r.max,
            Point::new(r.min.x, r.max.y),
        ]];
        let mut layers = plan.old.map_or(LayerSet::EMPTY, |z| z.layers);
        for f in &plan.members {
            layers.insert(if f.layer == LayerId::B_CU { LayerId::B_CU } else { LayerId::F_CU });
        }
        match plan.old {
            Some(old) => {
                if old.outline != outline || old.layers != layers {
                    let zone = Zone { outline, layers, ..old.clone() };
                    out.ops.push(Op::Replace(Item::Zone(zone)));
                    out.updated.push(plan.key);
                }
            }
            None => {
                rooms.insert(plan.uuid.clone(), plan.binding);
                let zone = new_room_zone(plan.uuid, plan.key.clone(), layers, outline);
                out.ops.push(Op::Add(Item::Zone(zone)));
                out.created.push(plan.key);
            }
        }
    }
    if rooms != board.rooms {
        out.ops.push(Op::SetRooms(rooms));
    }
    Ok(out)
}

/// A rule area that forbids nothing, with the values `area.add kind=room` writes.
fn new_room_zone(uuid: String, name: String, layers: LayerSet, outline: Vec<Vec<Point>>) -> Zone {
    Zone {
        net: NetId::NONE,
        layers,
        name,
        priority: 0,
        outline,
        fills: Default::default(),
        clearance: 0,
        min_thickness: 250_000,
        thermal_gap: 0,
        thermal_bridge_width: 0,
        keepout: Some(Keepout::default()),
        pad_connection: ZoneConnection::Thermal,
        island_removal: 0,
        min_island_area: 10.0,
        filled: false,
        teardrop: false,
        smoothing: None,
        uuid,
    }
}
