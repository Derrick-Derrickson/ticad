//! Integrity repair (ARCH_CORE_007): the operations that fix findings from `check_integrity`.
//!
//! The operations are ordinary ops, so one repair is one commit and one undo. Findings that have
//! no automatic repair are returned in `Repair::skipped` and the board is not touched for them.

use crate::ops::{new_uuid, ItemRef, Op};
use std::collections::{BTreeMap, BTreeSet};
use ticad_model::integrity::{Finding, Kind};
use ticad_model::netgroup::{missing_group_members, NetGroups};
use ticad_model::variant::Variant;
use ticad_model::*;

/// What to do with an item on a layer the board does not define.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissingLayer {
    /// Move the item to this layer: a via's missing ends, a zone's missing layers, a track's layer.
    Move(LayerId),
    /// Delete the item. The user geometry is gone; the caller must say so.
    Remove,
}

/// The operations for a set of findings, and a line per action for the reply.
#[derive(Debug, Default)]
pub struct Repair {
    /// One commit's worth of operations, in order.
    pub ops: Vec<Op>,
    /// One line per fix, in the order the fixes were made.
    pub actions: Vec<String>,
    /// Findings with no automatic repair here (the board is not changed for them).
    pub skipped: Vec<Finding>,
}

/// Operations that fix `findings` on `board`. The board is not changed.
///
/// Duplicate uuids: the first top-level copy is removed and re-added under a new uuid, until one
/// copy is left (uuids inside footprints are not renamed, and footprints are skipped, because a
/// footprint's variant overlay is keyed by its uuid). Items on a missing layer are moved or
/// removed as `missing` says. Variant entries for components that are not on the board are
/// dropped from their variant. Net group members that are not on the board (a net, a differential
/// pair or a pin pair) are dropped from their group, all in one `SetNetGroups` op.
pub fn repair(board: &Board, findings: &[Finding], missing: MissingLayer) -> Repair {
    let mut r = Repair::default();
    let mut seen_dup: BTreeSet<&str> = BTreeSet::new();
    let mut groups_with_gaps: BTreeSet<&str> = BTreeSet::new();
    let mut variants: BTreeMap<String, Variant> = BTreeMap::new();
    let layer_ok = |l: LayerId| board.layers.iter().any(|d| d.id == l);
    let target_ok = match missing {
        MissingLayer::Move(l) => layer_ok(l),
        MissingLayer::Remove => true,
    };

    for f in findings {
        match f.kind {
            Kind::DuplicateUuid => {
                if seen_dup.insert(&f.object) {
                    rename_duplicates(board, f, &mut r);
                }
            }
            Kind::ItemLayerMissing => {
                if !(target_ok && fix_layer(board, &f.object, missing, &mut r)) {
                    r.skipped.push(f.clone());
                }
            }
            Kind::VariantOrphan => {
                for v in board.variants.iter().filter(|v| v.overlay.contains_key(&f.object)) {
                    let entry = variants.entry(v.uuid.clone()).or_insert_with(|| v.clone());
                    entry.overlay.remove(&f.object);
                    r.actions.push(format!("removed the entry for {} from variant {}", f.object, v.name));
                }
            }
            Kind::GroupMemberMissing => {
                groups_with_gaps.insert(&f.object);
            }
            _ => r.skipped.push(f.clone()),
        }
    }
    drop_missing_members(board, findings, &groups_with_gaps, &mut r);
    r.ops.extend(variants.into_values().map(|v| Op::Replace(Item::Variant(v))));
    r
}

/// Drop every member that is not on the board from the groups named by a `GroupMemberMissing`
/// finding. One `SetNetGroups` op replaces the definitions; each dropped member is one action.
/// A finding whose group has nothing left to drop is skipped.
fn drop_missing_members(board: &Board, findings: &[Finding], groups: &BTreeSet<&str>, r: &mut Repair) {
    // A finding names its group only by name, so a name that two groups share cannot say which
    // group to repair: those findings are skipped and the groups are left as they are.
    let named_once = |name: &str| board.net_groups.groups.iter().filter(|g| g.name == name).count() == 1;
    let groups: BTreeSet<&str> = groups.iter().copied().filter(|g| named_once(g)).collect();
    let missing: Vec<(String, usize, String)> = if groups.is_empty() {
        Vec::new()
    } else {
        missing_group_members(board).into_iter().filter(|(g, _, _)| groups.contains(g.as_str())).collect()
    };
    let mut next: NetGroups = board.net_groups.clone();
    for grp in next.groups.iter_mut().filter(|g| groups.contains(g.name.as_str())) {
        let drop: Vec<usize> = missing.iter().filter(|(g, _, _)| *g == grp.name).map(|(_, i, _)| *i).collect();
        let mut i = 0;
        grp.members.retain(|_| {
            i += 1;
            !drop.contains(&(i - 1))
        });
    }
    for (group, _, msg) in &missing {
        r.actions.push(format!("removed a missing member from group {group}: {msg}"));
    }
    if next != board.net_groups {
        r.ops.push(Op::SetNetGroups(next));
    }
    for f in findings.iter().filter(|f| f.kind == Kind::GroupMemberMissing) {
        if !missing.iter().any(|(g, _, _)| *g == f.object) {
            r.skipped.push(f.clone());
        }
    }
}

/// Every top-level copy of `uuid` (tracks, vias, zones, graphics) is renamed until only one
/// holder is left. Footprints, pads and footprint graphics are never renamed here, so when they
/// leave more than one holder the finding is skipped and the board is not changed for it.
fn rename_duplicates(board: &Board, f: &Finding, r: &mut Repair) {
    let uuid = f.object.as_str();
    let pads = board.footprints.iter().flat_map(|f| f.pads.iter().map(|p| p.uuid.as_str()).chain(f.graphics.iter().map(|g| g.uuid.as_str())));
    let mut holders = pads.filter(|u| *u == uuid).count();
    holders += board.footprints.iter().filter(|f| f.uuid == uuid).count();
    let mut copies: Vec<(ItemKind, Item)> = Vec::new();
    copies.extend(board.tracks.iter().filter(|t| t.uuid == uuid).map(|t| (ItemKind::Track, Item::Track(t.clone()))));
    copies.extend(board.vias.iter().filter(|v| v.uuid == uuid).map(|v| (ItemKind::Via, Item::Via(v.clone()))));
    copies.extend(board.zones.iter().filter(|z| z.uuid == uuid).map(|z| (ItemKind::Zone, Item::Zone(z.clone()))));
    copies.extend(board.graphics.iter().filter(|g| g.uuid == uuid).map(|g| (ItemKind::Graphic, Item::Graphic(g.clone()))));
    holders += copies.len();
    if holders > 1 && copies.len() < holders - 1 {
        r.skipped.push(f.clone());
        return;
    }
    for (kind, item) in copies {
        if holders <= 1 {
            break;
        }
        let fresh = new_uuid();
        let renamed = with_uuid(item, fresh.clone());
        r.ops.push(Op::Remove(ItemRef::new(kind, uuid)));
        r.ops.push(Op::Add(renamed));
        r.actions.push(format!("renamed duplicate {} {uuid} to {fresh}", kind.name()));
        holders -= 1;
    }
}

fn with_uuid(item: Item, uuid: String) -> Item {
    match item {
        Item::Track(mut t) => {
            t.uuid = uuid;
            Item::Track(t)
        }
        Item::Via(mut v) => {
            v.uuid = uuid;
            Item::Via(v)
        }
        Item::Zone(mut z) => {
            z.uuid = uuid;
            Item::Zone(z)
        }
        Item::Graphic(mut g) => {
            g.uuid = uuid;
            Item::Graphic(g)
        }
        other => other,
    }
}

/// Fix one item on a missing layer. Returns false if the object is not a top-level item this
/// repair can change (footprint parts are left to the caller).
fn fix_layer(board: &Board, uuid: &str, missing: MissingLayer, r: &mut Repair) -> bool {
    let layer_ok = |l: LayerId| board.layers.iter().any(|d| d.id == l);
    if let Some(t) = board.tracks.iter().find(|t| t.uuid == uuid) {
        match missing {
            MissingLayer::Move(to) => {
                let from = t.layer.name();
                let mut t = t.clone();
                t.layer = to;
                r.ops.push(Op::Replace(Item::Track(t)));
                r.actions.push(format!("moved track {uuid} from {from} to {}", to.name()));
            }
            MissingLayer::Remove => {
                r.ops.push(Op::Remove(ItemRef::new(ItemKind::Track, uuid)));
                r.actions.push(format!("deleted track {uuid} on a layer the board does not define"));
            }
        }
        return true;
    }
    if let Some(v) = board.vias.iter().find(|v| v.uuid == uuid) {
        match missing {
            MissingLayer::Move(to) => {
                let mut v = v.clone();
                let end = |l: LayerId| if layer_ok(l) { l } else { to };
                v.layers = (end(v.layers.0), end(v.layers.1));
                r.ops.push(Op::Replace(Item::Via(v)));
                r.actions.push(format!("moved the missing layer ends of via {uuid} to {}", to.name()));
            }
            MissingLayer::Remove => {
                r.ops.push(Op::Remove(ItemRef::new(ItemKind::Via, uuid)));
                r.actions.push(format!("deleted via {uuid} on a layer the board does not define"));
            }
        }
        return true;
    }
    if let Some(z) = board.zones.iter().find(|z| z.uuid == uuid) {
        match missing {
            MissingLayer::Move(to) => {
                let mut z = z.clone();
                let mut layers = LayerSet::EMPTY;
                for l in z.layers.iter().map(|l| if layer_ok(l) { l } else { to }) {
                    layers.insert(l);
                }
                z.layers = layers;
                r.ops.push(Op::Replace(Item::Zone(z)));
                r.actions.push(format!("moved the missing layers of zone {uuid} to {}", to.name()));
            }
            MissingLayer::Remove => {
                r.ops.push(Op::Remove(ItemRef::new(ItemKind::Zone, uuid)));
                r.actions.push(format!("deleted zone {uuid} on layers the board does not define"));
            }
        }
        return true;
    }
    if let Some(g) = board.graphics.iter().find(|g| g.uuid == uuid) {
        match missing {
            MissingLayer::Move(to) => {
                let mut g = g.clone();
                g.layer = to;
                r.ops.push(Op::Replace(Item::Graphic(g)));
                r.actions.push(format!("moved graphic {uuid} to {}", to.name()));
            }
            MissingLayer::Remove => {
                r.ops.push(Op::Remove(ItemRef::new(ItemKind::Graphic, uuid)));
                r.actions.push(format!("deleted graphic {uuid} on a layer the board does not define"));
            }
        }
        return true;
    }
    false
}
