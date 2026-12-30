//! Object locking and commit-path enforcement (T2.401, REQ_UI_169, REQ_BRD_110).

use crate::ops::{find_item, ItemRef, Op, OpError};
use ticad_model::item::{Item, ItemKind};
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

/// Whether `kind`'s lock state is persisted in the board file.
pub fn is_lock_persisted(kind: ItemKind) -> bool {
    matches!(
        kind,
        ItemKind::Track
            | ItemKind::Via
            | ItemKind::Footprint
            | ItemKind::Zone
            | ItemKind::Graphic
            | ItemKind::Text
            | ItemKind::Dimension
            | ItemKind::Leader
            | ItemKind::Table
            | ItemKind::Group
    )
}

/// Sets the lock state of the item `uuid` on `b`, returning `true` if its state changed.
pub fn set_locked(b: &mut Board, uuid: &str, locked: bool) -> Result<bool, OpError> {
    let found_kind = ItemKind::ALL
        .iter()
        .copied()
        .find(|&kind| find_item(b, &ItemRef::new(kind, uuid)).is_some());
    let Some(kind) = found_kind else {
        return Err(OpError(format!("no object {uuid}")));
    };
    if locked && !is_lock_persisted(kind) {
        return Err(OpError(format!(
            "cannot lock {}: lock state is not persisted for {} items",
            describe_item(b, Some(kind), uuid),
            kind.name()
        )));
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
    OpError(format!("{} is locked: unlock it first", describe_item(b, kind, uuid)))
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

fn is_move_or_reshape(old: &Item, new: &Item) -> bool {
    match (old, new) {
        (Item::Track(a), Item::Track(b)) => a.geom != b.geom || a.width != b.width || a.layer != b.layer,
        (Item::Via(a), Item::Via(b)) => {
            a.pos != b.pos || a.size != b.size || a.drill != b.drill || a.layers != b.layers || a.padstack != b.padstack
        }
        (Item::Footprint(a), Item::Footprint(b)) => {
            a.pos != b.pos
                || a.angle != b.angle
                || a.layer != b.layer
                || a.pads != b.pads
                || a.graphics != b.graphics
                || a.zones != b.zones
        }
        (Item::Zone(a), Item::Zone(b)) => a.outline != b.outline || a.layers != b.layers,
        (Item::Graphic(a), Item::Graphic(b)) => {
            a.geom != b.geom || a.layer != b.layer || a.width != b.width || a.filled != b.filled
        }
        (Item::Text(a), Item::Text(b)) => {
            a.at != b.at
                || a.angle != b.angle
                || a.layer != b.layer
                || a.size != b.size
                || a.thickness != b.thickness
                || a.frame != b.frame
        }
        (Item::Dimension(a), Item::Dimension(b)) => {
            a.kind != b.kind
                || a.layer != b.layer
                || a.a != b.a
                || a.b != b.b
                || a.c != b.c
                || a.height != b.height
                || a.last != b.last
                || a.last_c != b.last_c
        }
        (Item::Leader(a), Item::Leader(b)) => {
            a.target != b.target || a.callout.at != b.callout.at || a.callout.layer != b.callout.layer || a.last != b.last
        }
        (Item::Table(a), Item::Table(b)) => {
            a.at != b.at || a.layer != b.layer || a.column_widths != b.column_widths || a.row_heights != b.row_heights
        }
        (Item::Pad(a), Item::Pad(b)) => {
            a.pos != b.pos
                || a.angle != b.angle
                || a.size != b.size
                || a.shape != b.shape
                || a.drill != b.drill
                || a.layers != b.layers
        }
        _ => true,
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
            let locked = is_locked(b, uuid);
            let fp_locked = owning_footprint_locked(b, kind, uuid);
            if locked || fp_locked.is_some() {
                let changed_geom = find_item(b, &ItemRef::new(kind, uuid))
                    .is_none_or(|old| is_move_or_reshape(&old, item));
                if changed_geom {
                    if locked {
                        return Err(locked_err(b, Some(kind), uuid));
                    }
                    if let Some(fp_uuid) = fp_locked {
                        return Err(locked_err(b, Some(ItemKind::Footprint), fp_uuid));
                    }
                }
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
