//! Object locking and commit-path enforcement (T2.401, REQ_UI_169, REQ_BRD_110).

use crate::ops::{find_item, ItemRef, Op, OpError};
use ticad_model::item::ItemKind;
use ticad_model::Board;

/// Returns whether the item with `uuid` is currently locked on `b`.
///
/// Checks both `b.locks` (for any item kind) and the dedicated `locked` field on
/// `Track`, `Via`, and `Footprint` (so items loaded with `(locked yes)` are locked).
pub fn is_locked(b: &Board, uuid: &str) -> bool {
    if b.locks.contains(uuid) {
        return true;
    }
    if let Some(i) = b.tracks.by_uuid(uuid)
        && b.tracks.get(i).is_some_and(|t| t.locked)
    {
        return true;
    }
    if let Some(i) = b.vias.by_uuid(uuid)
        && b.vias.get(i).is_some_and(|v| v.locked)
    {
        return true;
    }
    if let Some(i) = b.footprints.by_uuid(uuid)
        && b.footprints.get(i).is_some_and(|f| f.locked)
    {
        return true;
    }
    false
}

/// Sets the lock state of the item `uuid` on `b`, returning `true` if its state changed.
pub fn set_locked(b: &mut Board, uuid: &str, locked: bool) -> Result<bool, OpError> {
    let exists = ItemKind::ALL
        .iter()
        .any(|&kind| find_item(b, &ItemRef::new(kind, uuid)).is_some());
    if !exists {
        return Err(OpError(format!("no object {uuid}")));
    }
    let was = is_locked(b, uuid);
    if locked {
        b.locks.insert(uuid.to_owned());
    } else {
        b.locks.remove(uuid);
    }
    if let Some(i) = b.tracks.by_uuid(uuid)
        && let Some(t) = b.tracks.get_mut(i)
    {
        t.locked = locked;
    }
    if let Some(i) = b.vias.by_uuid(uuid)
        && let Some(v) = b.vias.get_mut(i)
    {
        v.locked = locked;
    }
    if let Some(i) = b.footprints.by_uuid(uuid)
        && let Some(f) = b.footprints.get_mut(i)
    {
        f.locked = locked;
    }
    Ok(was != locked)
}

/// Human-readable description naming the locked item in rejection messages.
pub fn describe_item(b: &Board, kind: Option<ItemKind>, uuid: &str) -> String {
    if let Some(i) = b.footprints.by_uuid(uuid)
        && let Some(f) = b.footprints.get(i)
    {
        if !f.reference.is_empty() {
            return format!("footprint {} ({uuid})", f.reference);
        }
        return format!("footprint {uuid}");
    }
    if let Some(k) = kind {
        return format!("{} {uuid}", k.name());
    }
    for k in ItemKind::ALL {
        if find_item(b, &ItemRef::new(k, uuid)).is_some() {
            return format!("{} {uuid}", k.name());
        }
    }
    format!("object {uuid}")
}

fn locked_err(b: &Board, kind: Option<ItemKind>, uuid: &str) -> OpError {
    OpError(format!("{} is locked", describe_item(b, kind, uuid)))
}

fn owning_footprint_locked<'a>(b: &'a Board, kind: ItemKind, uuid: &str) -> Option<&'a str> {
    match kind {
        ItemKind::Pad => b
            .footprints
            .iter()
            .find(|f| f.pads.iter().any(|p| p.uuid == uuid))
            .filter(|f| is_locked(b, &f.uuid))
            .map(|f| f.uuid.as_str()),
        ItemKind::Graphic => b
            .footprints
            .iter()
            .find(|f| f.graphics.iter().any(|g| g.uuid == uuid))
            .filter(|f| is_locked(b, &f.uuid))
            .map(|f| f.uuid.as_str()),
        _ => None,
    }
}

/// Checks whether `op` would move, reshape, or delete a locked item on `b`.
pub fn check_op(b: &Board, op: &Op) -> Result<(), OpError> {
    match op {
        Op::Group(ops) => {
            for inner in ops {
                check_op(b, inner)?;
            }
            Ok(())
        }
        Op::RemoveTrack { uuid } => {
            if is_locked(b, uuid) {
                return Err(locked_err(b, Some(ItemKind::Track), uuid));
            }
            Ok(())
        }
        Op::RemoveVia { uuid } => {
            if is_locked(b, uuid) {
                return Err(locked_err(b, Some(ItemKind::Via), uuid));
            }
            Ok(())
        }
        Op::PlaceFootprint { reference, .. } | Op::FlipFootprint { reference, .. } => {
            if let Some(id) = b.footprints.by_key(reference) {
                let uuid = &b.footprints[id].uuid;
                if is_locked(b, uuid) {
                    return Err(locked_err(b, Some(ItemKind::Footprint), uuid));
                }
            }
            Ok(())
        }
        Op::Remove(r) => {
            if is_locked(b, &r.uuid) {
                return Err(locked_err(b, Some(r.kind), &r.uuid));
            }
            if let Some(fp_uuid) = owning_footprint_locked(b, r.kind, &r.uuid) {
                return Err(locked_err(b, Some(ItemKind::Footprint), fp_uuid));
            }
            Ok(())
        }
        Op::Replace(item) => {
            let uuid = item.uuid();
            let kind = item.kind();
            if is_locked(b, uuid) {
                return Err(locked_err(b, Some(kind), uuid));
            }
            if let Some(fp_uuid) = owning_footprint_locked(b, kind, uuid) {
                return Err(locked_err(b, Some(ItemKind::Footprint), fp_uuid));
            }
            Ok(())
        }
        Op::AddPad { footprint, .. } => {
            if is_locked(b, footprint) {
                return Err(locked_err(b, Some(ItemKind::Footprint), footprint));
            }
            Ok(())
        }
        Op::AddTrack(_)
        | Op::AddVia(_)
        | Op::SetNet { .. }
        | Op::SetPadNet { .. }
        | Op::SetPadPin { .. }
        | Op::SetPadPinAt { .. }
        | Op::SetZoneFills { .. }
        | Op::Add(_)
        | Op::Insert { .. }
        | Op::SetSetting { .. }
        | Op::SetNetGroups(_)
        | Op::SetPairs { .. }
        | Op::SetNetclasses { .. }
        | Op::SetBoardPart(_)
        | Op::SetRooms(_)
        | Op::SetLocked { .. } => Ok(()),
    }
}
