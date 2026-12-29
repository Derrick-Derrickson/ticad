//! Locked track and via protection (T3.070, REQ_RTE_041, ARCH_ROUTE_002, ARCH_ROUTE_003,
//! ARCH_ROUTE_006).
//!
//! Shove, the autorouter's rip-up, cleanup, unroute, fillet, drag, optimise and teardrop update
//! ask [`is_protected`] before they change copper; none of them reads a lock flag itself.
//! Mechanically owned objects are protected in the same way as locked ones.

use ticad_core::lock::is_locked;
use ticad_core::mech_owner::is_owned;
use ticad_model::board::{Board, Track, Via};

/// What the predicate can be asked about: a track or via (also one of a working copy that the
/// board does not hold yet), or the uuid of any object of the board.
pub trait Protectable {
    fn uuid(&self) -> &str;
    /// Whether the user's lock is on it.
    fn user_locked(&self, b: &Board) -> bool;
}

impl Protectable for Track {
    fn uuid(&self) -> &str {
        &self.uuid
    }
    fn user_locked(&self, b: &Board) -> bool {
        self.locked || b.locks.contains(&self.uuid)
    }
}

impl Protectable for Via {
    fn uuid(&self) -> &str {
        &self.uuid
    }
    fn user_locked(&self, b: &Board) -> bool {
        self.locked || b.locks.contains(&self.uuid)
    }
}

impl Protectable for str {
    fn uuid(&self) -> &str {
        self
    }
    fn user_locked(&self, b: &Board) -> bool {
        is_locked(b, self)
    }
}

impl Protectable for String {
    fn uuid(&self) -> &str {
        self
    }
    fn user_locked(&self, b: &Board) -> bool {
        is_locked(b, self)
    }
}

/// Why an object is protected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protection {
    /// The user locked it (also when it is mechanically owned as well).
    Locked,
    /// It is mechanically owned and not locked.
    Owned,
}

/// Why `item` of `b` must not be moved, reshaped or removed, if it must not. For replies that say
/// why; use [`is_protected`] where only the answer matters.
pub fn protection<I: Protectable + ?Sized>(b: &Board, item: &I) -> Option<Protection> {
    if item.user_locked(b) {
        Some(Protection::Locked)
    } else if is_owned(b, item.uuid()) {
        Some(Protection::Owned)
    } else {
        None
    }
}

/// Whether `item` of `b` must not be moved, reshaped or removed.
pub fn is_protected<I: Protectable + ?Sized>(b: &Board, item: &I) -> bool {
    protection(b, item).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ticad_model::board::TrackGeom;
    use ticad_model::{LayerId, NetId, Point};

    fn track(uuid: &str, locked: bool) -> Track {
        let geom = TrackGeom::Segment { a: Point::mm(0.0, 0.0), b: Point::mm(1.0, 0.0) };
        Track { geom, width: 250_000, layer: LayerId::F_CU, net: NetId::NONE, locked, uuid: uuid.into() }
    }

    #[test]
    fn lock_and_mechanical_ownership_both_protect_and_the_lock_is_named_first() {
        let mut b = Board::new();
        for (uuid, locked) in [("free", false), ("locked", true), ("owned", false), ("both", true)] {
            b.tracks.push(track(uuid, locked));
        }
        b.mechanical_owner.insert("owned".into());
        b.mechanical_owner.insert("both".into());
        for (uuid, expected) in [("free", None), ("locked", Some(Protection::Locked)), ("owned", Some(Protection::Owned)), ("both", Some(Protection::Locked))] {
            assert_eq!(protection(&b, uuid), expected, "{uuid}");
            let t = &b.tracks[b.tracks.by_uuid(uuid).unwrap()];
            assert_eq!(protection(&b, t), expected, "{uuid}");
        }
        // A working copy the board does not hold keeps the flag it was copied with.
        assert!(is_protected(&b, &track("part", true)) && !is_protected(&b, &track("part", false)));
    }
}
