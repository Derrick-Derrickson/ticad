//! What one commit changed, published to every subscriber after it is applied (ARCH_CORE_003).
//!
//! A `ChangeSet` is computed from the ops of a commit and their inverses, so an undo or redo
//! publishes the inverse of the change it reverses. Subscribers receive every revision in order;
//! publishing never waits for a reader.

use crate::ops::{ItemRef, Op};
use std::collections::BTreeSet;
use ticad_model::{Board, Item, ItemKind, NetId, Rect};

#[derive(Clone, Debug, PartialEq)]
pub struct ChangeSet {
    /// Revision this change produced.
    pub rev: u64,
    /// Items added, in op order (an item both added and removed in one commit appears in both).
    pub added: Vec<ItemRef>,
    /// Items removed, in op order.
    pub removed: Vec<ItemRef>,
    /// Items changed in place, in op order.
    pub modified: Vec<ItemRef>,
    /// Area touched by the commit; `None` means the whole board (an explicit value, never an
    /// empty rectangle).
    pub area: Option<Rect>,
    /// Net names of every net a changed item or net assignment touched.
    pub nets: BTreeSet<String>,
    /// Design setting paths changed (`rules.clearance`, ...).
    pub settings: BTreeSet<String>,
}

impl ChangeSet {
    /// An empty change set that touches `area` (`None` = the whole board) at revision `rev`.
    pub fn new(rev: u64, area: Option<Rect>) -> ChangeSet {
        ChangeSet { rev, added: Vec::new(), removed: Vec::new(), modified: Vec::new(), area, nets: BTreeSet::new(), settings: BTreeSet::new() }
    }

    /// True when the change is not described per area (the whole board may have changed).
    pub fn is_whole_board(&self) -> bool {
        self.area.is_none()
    }

    /// Record one applied op. `applied` is the op as it was given, `inv` the inverse that
    /// `ops::apply` returned, and `b` the board after the op.
    pub fn record(&mut self, b: &Board, applied: &Op, inv: &Op) {
        match applied {
            Op::AddTrack(_) | Op::AddVia(_) | Op::Add(_) | Op::Insert { .. } | Op::AddPad { .. } => {
                if let Some(r) = removal_ref(inv) {
                    self.added.push(r);
                }
            }
            Op::RemoveTrack { .. } | Op::RemoveVia { .. } | Op::Remove(_) => {
                if let Some(r) = removal_ref(applied) {
                    self.removed.push(r);
                }
            }
            Op::Replace(item) => self.modified.push(ItemRef::new(item.kind(), item.uuid())),
            Op::PlaceFootprint { reference, .. } | Op::SetPadNet { reference, .. } => {
                if let Some(uuid) = footprint_uuid(b, reference) {
                    self.modified.push(ItemRef::new(ItemKind::Footprint, uuid));
                }
            }
            Op::SetNet { uuid, .. } => {
                let kind = if b.tracks.by_uuid(uuid).is_some() { ItemKind::Track } else { ItemKind::Via };
                self.modified.push(ItemRef::new(kind, uuid.as_str()));
            }
            Op::SetZoneFills { uuid, .. } => {
                self.modified.push(ItemRef::new(ItemKind::Zone, uuid.as_str()));
                if let Some(z) = b.zones.iter().find(|z| z.uuid == *uuid) {
                    self.nets.insert(b.net_name(z.net).to_owned());
                }
            }
            Op::SetSetting { path, .. } => {
                self.settings.insert(path.clone());
            }
        }
        // Nets named by the op itself or by its inverse (both sides of an edit).
        op_nets(b, applied, &mut self.nets);
        op_nets(b, inv, &mut self.nets);
    }
}

/// The reference that removes what an add-type op created (the inverse of an add).
fn removal_ref(op: &Op) -> Option<ItemRef> {
    match op {
        Op::RemoveTrack { uuid } => Some(ItemRef::new(ItemKind::Track, uuid.as_str())),
        Op::RemoveVia { uuid } => Some(ItemRef::new(ItemKind::Via, uuid.as_str())),
        Op::Remove(r) => Some(r.clone()),
        _ => None,
    }
}

fn footprint_uuid(b: &Board, reference: &str) -> Option<String> {
    b.footprints.iter().find(|f| f.reference == reference).map(|f| f.uuid.clone())
}

/// Collect the names of the nets an op carries (items it adds, replaces or removes, and net
/// assignments).
fn op_nets(b: &Board, op: &Op, out: &mut BTreeSet<String>) {
    match op {
        Op::AddTrack(t) => insert_net(b, t.net, out),
        Op::AddVia(v) => insert_net(b, v.net, out),
        Op::AddPad { pad, .. } => insert_net(b, pad.net, out),
        Op::SetNet { net, .. } | Op::SetPadNet { net, .. } => {
            out.insert(net.clone());
        }
        Op::Add(item) | Op::Insert { item, .. } | Op::Replace(item) => item_nets(b, item, out),
        Op::RemoveTrack { .. }
        | Op::RemoveVia { .. }
        | Op::Remove(_)
        | Op::PlaceFootprint { .. }
        | Op::SetZoneFills { .. }
        | Op::SetSetting { .. } => {}
    }
}

fn item_nets(b: &Board, item: &Item, out: &mut BTreeSet<String>) {
    match item {
        Item::Track(t) => insert_net(b, t.net, out),
        Item::Via(v) => insert_net(b, v.net, out),
        Item::Pad(p) => insert_net(b, p.net, out),
        Item::Zone(z) => insert_net(b, z.net, out),
        Item::Footprint(f) => f.pads.iter().for_each(|p| insert_net(b, p.net, out)),
        // Other kinds carry no net.
        _ => {}
    }
}

fn insert_net(b: &Board, n: NetId, out: &mut BTreeSet<String>) {
    out.insert(b.net_name(n).to_owned());
}
