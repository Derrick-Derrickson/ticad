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
/// Each uuid with a duplicate or a missing-layer finding is handled in one pass over its top-level
/// copies (tracks, vias, zones, graphics), in that order. A copy that goes (removed, or renamed to
/// a fresh uuid) is taken out of the uuid index, which then points at the next copy, so every op
/// on the uuid reaches the copy it is meant for. The last copy keeps the uuid. Footprints, pads and
/// footprint graphics are never renamed or moved here, so a uuid they hold beyond the copies is
/// reported as skipped. Items on a missing layer are moved or removed as `missing` says. Variant
/// entries for components that are not on the board are dropped from their variant. Net group
/// members that are not on the board (a net, a differential pair or a pin pair) are dropped from
/// their group, all in one `SetNetGroups` op.
pub fn repair(board: &Board, findings: &[Finding], missing: MissingLayer) -> Repair {
    let mut r = Repair::default();
    let mut groups_with_gaps: BTreeSet<&str> = BTreeSet::new();
    let mut variants: BTreeMap<String, Variant> = BTreeMap::new();
    let target_ok = match missing {
        MissingLayer::Move(l) => layer_defined(board, l),
        MissingLayer::Remove => true,
    };
    let uuid_findings = |k: Kind| findings.iter().filter(move |f| f.kind == k);
    let dup_uuids: BTreeSet<&str> = uuid_findings(Kind::DuplicateUuid).map(|f| f.object.as_str()).collect();
    let layer_uuids: BTreeSet<&str> = uuid_findings(Kind::ItemLayerMissing).map(|f| f.object.as_str()).collect();
    let mut done: BTreeSet<&str> = BTreeSet::new();

    for f in findings {
        match f.kind {
            Kind::DuplicateUuid | Kind::ItemLayerMissing => {
                // One pass fixes every finding on the uuid, so each copy is changed once.
                if !done.insert(&f.object) {
                    continue;
                }
                let uuid = f.object.as_str();
                let layer_bad = layer_uuids.contains(uuid) && !target_ok;
                if layer_bad || !repair_uuid(board, uuid, dup_uuids.contains(uuid), missing, &mut r) {
                    r.skipped.extend(findings.iter().filter(|g| g.object == f.object && matches!(g.kind, Kind::DuplicateUuid | Kind::ItemLayerMissing)).cloned());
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

/// Fix the duplicate and missing-layer findings of one uuid. Returns false, with no op pushed, if
/// the uuid cannot be repaired here (no top-level copy, or footprints hold too many of its copies).
fn repair_uuid(board: &Board, uuid: &str, dup: bool, missing: MissingLayer, r: &mut Repair) -> bool {
    let copies = top_level_copies(board, uuid);
    if copies.is_empty() {
        return false;
    }
    let pads = board.footprints.iter().flat_map(|f| f.pads.iter().map(|p| p.uuid.as_str()).chain(f.graphics.iter().map(|g| g.uuid.as_str())));
    let mut holders = pads.filter(|u| *u == uuid).count();
    holders += board.footprints.iter().filter(|f| f.uuid == uuid).count();
    holders += copies.len();
    if (dup || holders > 1) && copies.len() < holders - 1 {
        return false;
    }
    // Copies are handled in order; each one that goes leaves the next copy as the indexed one.
    for (kind, item) in copies {
        let bad = has_missing_layer(board, &item);
        if bad && missing == MissingLayer::Remove {
            r.ops.push(Op::Remove(ItemRef::new(kind, uuid)));
            r.actions.push(format!("deleted {} {uuid} on a layer the board does not define", kind.name()));
            holders -= 1;
            continue;
        }
        // The layer line names the copy's uuid after this step, so it is built once that is known.
        let before = item.clone();
        let item = match missing {
            MissingLayer::Move(to) if bad => move_layers(item, to, board),
            _ => item,
        };
        let moved = match missing {
            MissingLayer::Move(to) if bad => Some((before, to)),
            _ => None,
        };
        if holders > 1 {
            let fresh = new_uuid();
            r.ops.push(Op::Remove(ItemRef::new(kind, uuid)));
            r.ops.push(Op::Add(with_uuid(item.clone(), fresh.clone())));
            r.actions.push(format!("renamed duplicate {} {uuid} to {fresh}", kind.name()));
            if let Some((was, to)) = &moved {
                r.actions.push(layer_action(&fresh, was, &item, *to));
            }
            holders -= 1;
        } else {
            if let Some((was, to)) = &moved {
                r.actions.push(layer_action(uuid, was, &item, *to));
            }
            if bad {
                r.ops.push(Op::Replace(item));
            }
        }
    }
    true
}

/// The top-level copies of `uuid` (tracks, vias, zones, graphics), in the order of their lists.
fn top_level_copies(board: &Board, uuid: &str) -> Vec<(ItemKind, Item)> {
    let mut copies: Vec<(ItemKind, Item)> = Vec::new();
    copies.extend(board.tracks.iter().filter(|t| t.uuid == uuid).map(|t| (ItemKind::Track, Item::Track(t.clone()))));
    copies.extend(board.vias.iter().filter(|v| v.uuid == uuid).map(|v| (ItemKind::Via, Item::Via(v.clone()))));
    copies.extend(board.zones.iter().filter(|z| z.uuid == uuid).map(|z| (ItemKind::Zone, Item::Zone(z.clone()))));
    copies.extend(board.graphics.iter().filter(|g| g.uuid == uuid).map(|g| (ItemKind::Graphic, Item::Graphic(g.clone()))));
    copies
}

fn layer_defined(board: &Board, l: LayerId) -> bool {
    board.layers.iter().any(|d| d.id == l)
}

/// True if the item is on a layer the board does not define.
fn has_missing_layer(board: &Board, item: &Item) -> bool {
    match item {
        Item::Track(t) => !layer_defined(board, t.layer),
        Item::Via(v) => !layer_defined(board, v.layers.0) || !layer_defined(board, v.layers.1),
        Item::Zone(z) => z.layers.iter().any(|l| !layer_defined(board, l)),
        Item::Graphic(g) => !layer_defined(board, g.layer),
        _ => false,
    }
}

/// The item with each layer the board does not define replaced by `to`.
fn move_layers(item: Item, to: LayerId, board: &Board) -> Item {
    match item {
        Item::Track(mut t) => {
            t.layer = to;
            Item::Track(t)
        }
        Item::Via(mut v) => {
            let end = |l: LayerId| if layer_defined(board, l) { l } else { to };
            v.layers = (end(v.layers.0), end(v.layers.1));
            Item::Via(v)
        }
        Item::Zone(mut z) => {
            let mut layers = LayerSet::EMPTY;
            for l in z.layers.iter().map(|l| if layer_defined(board, l) { l } else { to }) {
                layers.insert(l);
            }
            z.layers = layers;
            Item::Zone(z)
        }
        Item::Graphic(mut g) => {
            g.layer = to;
            Item::Graphic(g)
        }
        other => other,
    }
}

/// The reply line for moving the missing layers of the copy `uuid`, `was` before and `now` after.
fn layer_action(uuid: &str, was: &Item, now: &Item, to: LayerId) -> String {
    let to = to.name();
    match (was, now) {
        (Item::Track(t), _) => format!("moved track {uuid} from {} to {to}", t.layer.name()),
        // Both ends on the same layer: the via spans no layer. Say so rather than hide it.
        (Item::Via(_), Item::Via(v)) if v.layers.0 == v.layers.1 => {
            format!("moved the missing layer ends of via {uuid} to {to}; both ends are now on {to}, so the via spans no layer")
        }
        (Item::Via(_), _) => format!("moved the missing layer ends of via {uuid} to {to}"),
        (Item::Zone(_), _) => format!("moved the missing layers of zone {uuid} to {to}"),
        _ => format!("moved graphic {uuid} to {to}"),
    }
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
