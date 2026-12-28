//! Mechanical ownership (T4.026, REQ_LIB_151, REQ_LIB_152, ARCH_MCAD_001).
//!
//! An object received from mechanical CAD is flagged as mechanically owned. The commit layer then
//! refuses every electrical edit that would move, rotate or delete it. Only a mechanical-exchange
//! commit ([`crate::Session::apply_mechanical_exchange`]) may, or an edit made after the flag was
//! cleared (`mech.release`). Property changes that leave the object where it is stay allowed.

use crate::lock::describe_item;
use crate::ops::{find_item, BoardPart, ItemRef, Op, OpError};
use ticad_model::board::GraphicGeom;
use ticad_model::item::{Item, ItemKind};
use ticad_model::{Board, Footprint, Graphic};

/// The property name the flag is read and set by (`object.set`, `edit.set`, Properties panel).
pub const PROPERTY: &str = "Mechanical_Owner";

/// Whether an object of `kind` can be flagged. A pad follows its footprint; so does a footprint's
/// graphic, which [`set_owned_op`] refuses.
pub fn can_be_owned(kind: ItemKind) -> bool {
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
            | ItemKind::Barcode
    )
}

/// Whether the object `uuid` is mechanically owned.
pub fn is_owned(b: &Board, uuid: &str) -> bool {
    b.mechanical_owner.contains(uuid)
}

/// The operation that flags (`owned`) or releases `items`; None when none of them would change.
pub fn set_owned_op(b: &Board, items: &[ItemRef], owned: bool) -> Result<Option<Op>, OpError> {
    let mut next = b.mechanical_owner.clone();
    for r in items {
        if find_item(b, r).is_none() {
            return Err(OpError(format!("no {} {}", r.kind.name(), r.uuid)));
        }
        if !owned {
            next.remove(&r.uuid);
        } else if can_be_owned(r.kind) && !(r.kind == ItemKind::Graphic && b.graphics.by_uuid(&r.uuid).is_none()) {
            next.insert(r.uuid.clone());
        } else {
            return Err(OpError(format!(
                "{} cannot be mechanically owned: flag the objects it belongs to or contains instead",
                describe_item(b, Some(r.kind), &r.uuid)
            )));
        }
    }
    let changed = next != b.mechanical_owner;
    Ok(changed.then_some(Op::SetBoardPart(BoardPart::MechanicalOwner(next))))
}

/// Takes the owned objects out of `items` (a group move or placement run) and returns their
/// descriptions, for the report. When every one of them is owned the list is left as it is, so
/// that the commit layer refuses the edit and says why.
pub fn skip_owned<T>(b: &Board, items: &mut Vec<T>, uuid: impl Fn(&T) -> &str) -> Vec<String> {
    if items.iter().all(|i| is_owned(b, uuid(i))) {
        return Vec::new();
    }
    let mut left = Vec::new();
    items.retain(|i| {
        let owned = is_owned(b, uuid(i));
        if owned {
            left.push(describe_item(b, None, uuid(i)));
        }
        !owned
    });
    left
}

fn refuse(b: &Board, action: &str, uuid: &str) -> OpError {
    OpError(format!(
        "cannot {action} {}: it is mechanically owned, so only a mechanical exchange may {action} it; \
         to change it here, release it with mech.release first",
        describe_item(b, None, uuid)
    ))
}

/// The owned footprint that holds pad `uuid`.
fn owned_pad_parent<'a>(b: &'a Board, uuid: &str) -> Option<&'a str> {
    b.footprints
        .iter()
        .find(|f| f.pads.iter().any(|p| p.uuid == uuid))
        .filter(|f| is_owned(b, &f.uuid))
        .map(|f| f.uuid.as_str())
}

/// A footprint moved if its placement changed or one of its pads (its holes and pins) went or
/// moved.
fn footprint_moved(old: &Footprint, new: &Footprint) -> bool {
    old.pos != new.pos
        || old.angle != new.angle
        || old.layer != new.layer
        || old.pads.iter().any(|p| !new.pads.iter().any(|q| q.number == p.number && q.pos == p.pos && q.angle == p.angle))
}

fn graphic_moved(old: &Graphic, new: &Graphic) -> bool {
    old.layer != new.layer
        || match (&old.geom, &new.geom) {
            (GraphicGeom::Text { item: a, .. }, GraphicGeom::Text { item: b, .. }) => a.at != b.at || a.angle != b.angle,
            (a, b) => a != b,
        }
}

fn moved(old: &Item, new: &Item) -> bool {
    match (old, new) {
        (Item::Track(a), Item::Track(b)) => a.geom != b.geom || a.layer != b.layer,
        (Item::Via(a), Item::Via(b)) => a.pos != b.pos,
        (Item::Footprint(a), Item::Footprint(b)) => footprint_moved(a, b),
        (Item::Zone(a), Item::Zone(b)) => a.outline != b.outline || a.layers != b.layers,
        (Item::Graphic(a), Item::Graphic(b)) => graphic_moved(a, b),
        (Item::Text(a), Item::Text(b)) => a.at != b.at || a.angle != b.angle || a.layer != b.layer,
        (Item::Dimension(a), Item::Dimension(b)) => {
            a.layer != b.layer
                || a.a != b.a
                || a.b != b.b
                || a.c != b.c
                || a.height != b.height
                || a.last != b.last
                || a.last_c != b.last_c
        }
        (Item::Leader(a), Item::Leader(b)) => {
            a.target != b.target
                || a.callout.at != b.callout.at
                || a.callout.angle != b.callout.angle
                || a.callout.layer != b.callout.layer
                || a.last != b.last
        }
        (Item::Table(a), Item::Table(b)) => a.at != b.at || a.layer != b.layer,
        (Item::Barcode(a), Item::Barcode(b)) => a.at != b.at || a.angle != b.angle || a.layer != b.layer,
        _ => false,
    }
}

/// Refuses `op` if, as an electrical edit of `b`, it would move, rotate or delete an owned object.
pub fn check_op(b: &Board, op: &Op) -> Result<(), OpError> {
    if b.mechanical_owner.is_empty() {
        return Ok(());
    }
    match op {
        Op::Group(ops) => ops.iter().try_for_each(|o| check_op(b, o)),
        Op::RemoveTrack { uuid } | Op::RemoveVia { uuid } => {
            if is_owned(b, uuid) {
                return Err(refuse(b, "delete", uuid));
            }
            Ok(())
        }
        Op::Remove(r) => {
            if is_owned(b, &r.uuid) {
                return Err(refuse(b, "delete", &r.uuid));
            }
            if r.kind == ItemKind::Pad
                && let Some(fp) = owned_pad_parent(b, &r.uuid)
            {
                return Err(refuse(b, "delete a pad of", fp));
            }
            Ok(())
        }
        Op::PlaceFootprint { reference, pos, angle } => match b.footprint(reference) {
            Some(f) if is_owned(b, &f.uuid) && (f.pos != *pos || f.angle != *angle) => Err(refuse(b, "move", &f.uuid)),
            _ => Ok(()),
        },
        Op::FlipFootprint { reference, .. } => match b.footprint(reference) {
            Some(f) if is_owned(b, &f.uuid) => Err(refuse(b, "flip", &f.uuid)),
            _ => Ok(()),
        },
        Op::Replace(item) => {
            let (kind, uuid) = (item.kind(), item.uuid());
            if kind == ItemKind::Pad {
                if let Some(fp) = owned_pad_parent(b, uuid)
                    && let (Some(Item::Pad(old)), Item::Pad(new)) = (find_item(b, &ItemRef::new(kind, uuid)), item)
                    && (old.pos != new.pos || old.angle != new.angle)
                {
                    return Err(refuse(b, "move a pad of", fp));
                }
                return Ok(());
            }
            if is_owned(b, uuid) && find_item(b, &ItemRef::new(kind, uuid)).is_some_and(|old| moved(&old, item)) {
                return Err(refuse(b, "move", uuid));
            }
            Ok(())
        }
        Op::AddTrack(_)
        | Op::AddVia(_)
        | Op::AddPad { .. }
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
