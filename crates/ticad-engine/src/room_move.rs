//! Room move operation: moves a room, its bound components, and the tracks and vias wholly
//! inside it in one commit, reporting any tracks or vias partly outside (T2.444, REQ_BRD_141,
//! ARCH_PLACE_001, ARCH_MODEL_004).

use std::collections::HashSet;
use ticad_core::lock::{describe_item, is_locked};
use ticad_core::mech_owner::is_owned;
use ticad_core::ops::BoardPart;
use ticad_core::{Op, Snapshot};
use ticad_model::area::{overlaps, within, RuleArea};
use ticad_model::board::{Board, Track, TrackGeom, Via};
use ticad_model::item::ItemKind;
use ticad_model::units::Point;

use crate::transform::move_one;
use crate::EngineError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Containment {
    Inside,
    PartlyOutside,
    Outside,
}

/// Contents of a room collected for a move.
pub(crate) struct RoomContents {
    pub components: Vec<String>,
    pub tracks: Vec<String>,
    pub vias: Vec<String>,
    pub partly_outside: Vec<String>,
}

/// Result of moving a room and its contents.
#[derive(Clone, Debug, PartialEq)]
pub struct RoomMoveOutcome {
    pub ops: Vec<Op>,
    pub room_uuid: String,
    pub room_name: String,
    pub moved_components: usize,
    pub moved_tracks: usize,
    pub moved_vias: usize,
    pub partly_outside: Vec<String>,
    /// Mechanically owned contents of the room, which stay in place.
    pub owned: Vec<String>,
}

impl RoomMoveOutcome {
    /// Human-readable summary of the room move and any items partly outside that stayed.
    pub fn describe(&self) -> String {
        let label = if self.room_name.is_empty() {
            self.room_uuid.as_str()
        } else {
            self.room_name.as_str()
        };
        let mut msg = format!(
            "moved room '{label}' with {} component(s), {} track(s), {} via(s)",
            self.moved_components, self.moved_tracks, self.moved_vias
        );
        if !self.partly_outside.is_empty() {
            msg.push_str(&format!(
                "; {} item(s) partly outside stayed: {}",
                self.partly_outside.len(),
                self.partly_outside.join(", ")
            ));
        }
        if !self.owned.is_empty() {
            msg.push_str(&format!(
                "; {} mechanically owned stayed: {}",
                self.owned.len(),
                self.owned.join(", ")
            ));
        }
        msg
    }
}

/// Find a room on `b` by UUID or name.
pub fn find_room(b: &Board, key: &str) -> Result<RuleArea, EngineError> {
    let key = key.trim();
    if key.is_empty() {
        return Err(EngineError("room name or UUID is required".into()));
    }
    let areas = b.areas();
    if let Some(a) = areas.iter().find(|a| a.uuid == key) {
        if a.room.is_some() {
            return Ok(a.clone());
        }
        return Err(EngineError(format!("'{key}' is not a room")));
    }
    let mut named: Vec<RuleArea> = areas
        .into_iter()
        .filter(|a| a.room.is_some() && a.name == key)
        .collect();
    match named.len() {
        0 => Err(EngineError(format!(
            "no room '{key}' (give a room name or UUID)"
        ))),
        1 => Ok(named.remove(0)),
        _ => Err(EngineError(format!(
            "multiple rooms named '{key}'; pass a room UUID"
        ))),
    }
}

fn track_containment(outline: &[Vec<Point>], t: &Track) -> Containment {
    match t.geom {
        TrackGeom::Segment { a, b } => {
            if within(outline, &[a, b]) {
                Containment::Inside
            } else if overlaps(outline, &[a, b]) {
                Containment::PartlyOutside
            } else {
                Containment::Outside
            }
        }
        TrackGeom::Arc { start, mid, end } => {
            if within(outline, &[start, mid]) && within(outline, &[mid, end]) {
                Containment::Inside
            } else if overlaps(outline, &[start, mid]) || overlaps(outline, &[mid, end]) {
                Containment::PartlyOutside
            } else {
                Containment::Outside
            }
        }
    }
}

fn via_containment(outline: &[Vec<Point>], v: &Via) -> Containment {
    if v.size <= 0 {
        return if within(outline, &[v.pos]) {
            Containment::Inside
        } else {
            Containment::Outside
        };
    }
    let r = v.size / 2;
    let d = (r * 7071) / 10_000;
    let ring = [
        v.pos + Point::new(r, 0),
        v.pos + Point::new(d, d),
        v.pos + Point::new(0, r),
        v.pos + Point::new(-d, d),
        v.pos + Point::new(-r, 0),
        v.pos + Point::new(-d, -d),
        v.pos + Point::new(0, -r),
        v.pos + Point::new(d, -d),
    ];
    if within(outline, &ring) {
        Containment::Inside
    } else if overlaps(outline, &ring) {
        Containment::PartlyOutside
    } else {
        Containment::Outside
    }
}

/// Collect a room's bound components (from its stage 1 [`RoomBinding`]) and the tracks and vias
/// wholly inside its outline, plus any tracks and vias partly outside.
pub(crate) fn collect_room_contents(b: &Board, room: &RuleArea) -> RoomContents {
    let components = room.components(b);
    let mut tracks = Vec::new();
    let mut vias = Vec::new();
    let mut partly_outside = Vec::new();

    for t in &b.tracks {
        match track_containment(&room.outline, t) {
            Containment::Inside => tracks.push(t.uuid.clone()),
            Containment::PartlyOutside => partly_outside.push(t.uuid.clone()),
            Containment::Outside => {}
        }
    }
    for v in &b.vias {
        match via_containment(&room.outline, v) {
            Containment::Inside => vias.push(v.uuid.clone()),
            Containment::PartlyOutside => partly_outside.push(v.uuid.clone()),
            Containment::Outside => {}
        }
    }

    RoomContents {
        components,
        tracks,
        vias,
        partly_outside,
    }
}

/// Build operations for one commit to move `room_key` (UUID or name) by `delta`, together with its
/// bound components and the tracks and vias wholly inside it.
pub fn move_room(
    snapshot: &Snapshot,
    room_key: &str,
    delta: Point,
) -> Result<RoomMoveOutcome, EngineError> {
    let b = &snapshot.board;
    let room = find_room(b, room_key)?;
    let contents = collect_room_contents(b, &room);

    let mut seen = HashSet::new();
    let mut ops = Vec::new();
    let mut owned = Vec::new();

    let mut push_item = |kind: ItemKind, uuid: &str| -> Result<bool, EngineError> {
        if !seen.insert(uuid.to_owned()) {
            return Ok(false);
        }
        if is_locked(b, uuid) {
            return Err(EngineError(format!(
                "{} is locked",
                describe_item(b, Some(kind), uuid)
            )));
        }
        // An owned object stays (REQ_LIB_152). The room itself is not skipped: moving an owned
        // room is refused by the commit layer.
        if uuid != room.uuid && is_owned(b, uuid) {
            owned.push(describe_item(b, Some(kind), uuid));
            return Ok(false);
        }
        ops.push(move_one(b, kind, uuid, delta));
        Ok(true)
    };

    push_item(ItemKind::Zone, &room.uuid)?;
    let mut moved_components = 0;
    for u in &contents.components {
        if push_item(ItemKind::Footprint, u)? {
            moved_components += 1;
        }
    }
    let mut moved_tracks = 0;
    for u in &contents.tracks {
        if push_item(ItemKind::Track, u)? {
            moved_tracks += 1;
        }
    }
    let mut moved_vias = 0;
    for u in &contents.vias {
        if push_item(ItemKind::Via, u)? {
            moved_vias += 1;
        }
    }

    if b.zone_cutouts.contains_key(&room.uuid) {
        let mut cutouts = b.zone_cutouts.clone();
        if let Some(list) = cutouts.get_mut(&room.uuid) {
            for (_, pts) in list.iter_mut() {
                for p in pts.iter_mut() {
                    *p = *p + delta;
                }
            }
        }
        ops.push(Op::SetBoardPart(BoardPart::ZoneCutouts(cutouts)));
    }

    Ok(RoomMoveOutcome {
        ops,
        room_uuid: room.uuid,
        room_name: room.name,
        moved_components,
        moved_tracks,
        moved_vias,
        partly_outside: contents.partly_outside,
        owned,
    })
}
