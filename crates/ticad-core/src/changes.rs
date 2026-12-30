//! What one commit changed, published to every subscriber after it is applied (ARCH_CORE_003).
//!
//! A `ChangeSet` is computed from the ops of a commit and their inverses, so an undo or redo
//! publishes the inverse of the change it reverses. Subscribers receive every revision in order;
//! publishing never waits for a reader.

use crate::ops::{ItemRef, Op};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use ticad_model::{Board, Footprint, Item, ItemKind, LayerId, LayerSet, NetId, Point, Rect, Via};

/// A zone's fill polygons, shared: a refill and its undo hold the same `Arc`s.
pub type Fills = Arc<Vec<(LayerId, Vec<Point>)>>;

/// One step of a change, in the order the ops were applied. A consumer that replays the events
/// of a run of commits gets the same result however those commits are grouped into runs.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Copper or rules changed on `layer` within `area` (the bounds of one op on that layer).
    Area { layer: LayerId, area: Rect },
    /// The nets whose membership changed: items added or removed, or moved from one net to another.
    Members(BTreeSet<String>),
    /// A zone's fills were replaced, from `old` to `new` (the `Arc`s the zone held on each side),
    /// at commit revision `rev`.
    Refill { rev: u64, uuid: String, old: Fills, new: Fills },
    /// The whole board may have changed.
    Whole,
}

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
    /// Area touched by the commit (the union of `layer_areas`); `None` means the whole board (an
    /// explicit value, never an empty rectangle).
    pub area: Option<Rect>,
    /// Area touched on each layer a changed item sits on: the union of the bounds of the ops that
    /// touched that layer. `None` means every layer (the whole board). It is `None` exactly when
    /// `area` is.
    pub layer_areas: Option<BTreeMap<LayerId, Rect>>,
    /// Net names of every net a changed item or net assignment touched.
    pub nets: BTreeSet<String>,
    /// The changes in the order the ops were applied (see [`Event`]).
    pub events: Vec<Event>,
    /// Design setting paths changed (`rules.clearance`, ...).
    pub settings: BTreeSet<String>,
    /// Commit title (command name or operation summary).
    pub title: String,
    /// User who authored this commit.
    pub author: u32,
    /// Operations applied in this commit (for journal & replication).
    pub ops: Vec<Op>,
    /// Net names interned or re-interned by this commit (in intern order).
    pub added_nets: Vec<String>,
    /// Number of trailing net names removed from the net table by this commit (undo / scope abort).
    pub removed_nets: usize,
    /// Full `.kicad_pcb` snapshot when a commit replaces or reloads the whole board without ops.
    pub whole_board_kicad: Option<String>,
}

impl ChangeSet {
    /// An empty change set for revision `rev`: nothing touched yet.
    pub fn new(rev: u64) -> ChangeSet {
        ChangeSet {
            rev,
            added: Vec::new(),
            removed: Vec::new(),
            modified: Vec::new(),
            area: Some(Rect::EMPTY),
            layer_areas: Some(BTreeMap::new()),
            nets: BTreeSet::new(),
            events: Vec::new(),
            settings: BTreeSet::new(),
            title: String::new(),
            author: 0,
            ops: Vec::new(),
            added_nets: Vec::new(),
            removed_nets: 0,
            whole_board_kicad: None,
        }
    }

    /// A change set for revision `rev` that touches the whole board, on every layer.
    pub fn whole_board(rev: u64) -> ChangeSet {
        let mut c = ChangeSet::new(rev);
        c.set_whole_board();
        c
    }

    /// True when the change is not described per area (the whole board may have changed).
    pub fn is_whole_board(&self) -> bool {
        self.area.is_none()
    }

    fn set_whole_board(&mut self) {
        self.area = None;
        self.layer_areas = None;
    }

    /// Record one applied op. `applied` is the op as it was given, `inv` the inverse that
    /// `ops::apply` returned, `b` the board after the op, and `bounds` the area the op touched
    /// before and after it (`None` = the whole board).
    pub fn record(&mut self, b: &Board, applied: &Op, inv: &Op, bounds: Option<Rect>) {
        if let (Op::Group(fwd), Op::Group(back)) = (applied, inv) {
            debug_assert_eq!(fwd.len(), back.len());
            // A group's inverse holds the inverses of its ops in reverse order.
            for (i, op) in fwd.iter().enumerate() {
                self.record(b, op, &back[back.len() - 1 - i], bounds);
            }
            return;
        }
        // Membership: the nets of the items added or removed, and the nets an item left or joined.
        let mut changed = BTreeSet::new();
        match applied {
            Op::AddTrack(_) | Op::AddVia(_) | Op::Add(_) | Op::Insert { .. } | Op::AddPad { .. } | Op::RemoveTrack { .. } | Op::RemoveVia { .. } | Op::Remove(_) => {
                // A removed item is named by the inverse, which re-inserts it.
                op_nets(b, applied, &mut changed);
                op_nets(b, inv, &mut changed);
            }
            Op::SetNet { .. } | Op::SetPadNet { .. } | Op::Replace(_) => {
                let (mut before, mut after) = (BTreeSet::new(), BTreeSet::new());
                op_nets(b, inv, &mut before);
                op_nets(b, applied, &mut after);
                changed = before.symmetric_difference(&after).cloned().collect();
            }
            _ => {}
        }
        if !changed.is_empty() {
            self.events.push(Event::Members(changed));
        }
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
            Op::PlaceFootprint { reference, .. } | Op::FlipFootprint { reference, .. } | Op::SetPadNet { reference, .. } | Op::SetPadPin { reference, .. } | Op::SetPadPinAt { reference, .. } => {
                if let Some(uuid) = footprint_uuid(b, reference) {
                    self.modified.push(ItemRef::new(ItemKind::Footprint, uuid));
                }
            }
            Op::SetNet { uuid, .. } => {
                let kind = if b.tracks.by_uuid(uuid).is_some() {
                    Some(ItemKind::Track)
                } else if b.vias.by_uuid(uuid).is_some() {
                    Some(ItemKind::Via)
                } else {
                    None
                };
                if let Some(kind) = kind {
                    self.modified.push(ItemRef::new(kind, uuid.as_str()));
                }
            }
            Op::SetZoneFills { uuid, fills } => {
                self.modified.push(ItemRef::new(ItemKind::Zone, uuid.as_str()));
                if let Op::SetZoneFills { fills: old, .. } = inv {
                    self.events.push(Event::Refill { rev: self.rev, uuid: uuid.clone(), old: old.clone(), new: fills.clone() });
                }
                if let Some(z) = b.zones.iter().find(|z| z.uuid == *uuid) {
                    insert_name(&mut self.nets, b.net_name(z.net));
                }
            }
            Op::SetSetting { path, .. } => {
                self.settings.insert(path.clone());
                // A board rule edit can change the Default net class too (its inverse says so).
                inverse_settings(inv, &mut self.settings);
            }
            Op::SetNetGroups(_) => {
                self.settings.insert("net_groups".to_owned());
            }
            Op::SetPairs { .. } => {
                self.settings.insert("pairs".to_owned());
            }
            Op::SetNetclasses { .. } => {
                self.settings.insert("netclasses".to_owned());
                // A Default class edit can change the board rules too (its inverse says so).
                inverse_settings(inv, &mut self.settings);
            }
            Op::SetBoardPart(part) => {
                self.settings.insert(part.name().to_owned());
            }
            Op::SetRooms(_) => {
                self.settings.insert("rooms".to_owned());
            }
            Op::SetLocked { items, .. } => {
                self.modified.extend(items.iter().cloned());
            }
            // Handled above when paired with its inverse group; the nets below still apply.
            Op::Group(_) => {}
        }
        // Nets named by the op itself or by its inverse (both sides of an edit).
        op_nets(b, applied, &mut self.nets);
        op_nets(b, inv, &mut self.nets);
        match bounds {
            Some(r) => self.add_bounds(b, applied, inv, r),
            None => {
                self.set_whole_board();
                self.events.push(Event::Whole);
            }
        }
    }

    /// Record that the change also covered `r` on `layer` without an op of its own: a generated
    /// table regenerated by the commit. Grows the overall and the per-layer areas.
    pub fn touch_area(&mut self, layer: LayerId, r: Rect) {
        if let Some(a) = self.area.as_mut() {
            *a = a.union(&r);
        }
        if let Some(map) = self.layer_areas.as_mut() {
            map.entry(layer).and_modify(|a| *a = a.union(&r)).or_insert(r);
        }
    }

    /// Grow the overall and the per-layer areas by the bounds of one op.
    fn add_bounds(&mut self, b: &Board, applied: &Op, inv: &Op, r: Rect) {
        if let Some(a) = self.area.as_mut() {
            *a = a.union(&r);
        }
        let mut layers = LayerSet::EMPTY;
        let known = op_layers(b, applied, &mut layers) && op_layers(b, inv, &mut layers);
        if !known {
            self.set_whole_board();
            self.events.push(Event::Whole);
            return;
        }
        // A refill's own area is not an event: the fills follow from the copper, and a refill marks
        // nothing by its own area (its dependants show in the copper the refill was made from).
        if !r.is_empty() && !matches!(applied, Op::SetZoneFills { .. }) {
            for l in layers.iter() {
                self.events.push(Event::Area { layer: l, area: r });
            }
        }
        if let Some(map) = self.layer_areas.as_mut() {
            for l in layers.iter() {
                map.entry(l).and_modify(|a| *a = a.union(&r)).or_insert(r);
            }
        }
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

fn footprint<'a>(b: &'a Board, reference: &str) -> Option<&'a Footprint> {
    b.footprint(reference)
}

fn footprint_uuid(b: &Board, reference: &str) -> Option<String> {
    footprint(b, reference).map(|f| f.uuid.clone())
}

/// Collect the names of the nets an op carries (items it adds, replaces or removes, and net
/// assignments). Unconnected (empty-name) nets are not named.
fn op_nets(b: &Board, op: &Op, out: &mut BTreeSet<String>) {
    match op {
        Op::AddTrack(t) => insert_net(b, t.net, out),
        Op::AddVia(v) => insert_net(b, v.net, out),
        Op::AddPad { pad, .. } => insert_net(b, pad.net, out),
        Op::SetNet { net, .. } | Op::SetPadNet { net, .. } => insert_name(out, net),
        Op::PlaceFootprint { reference, .. } | Op::FlipFootprint { reference, .. } => {
            // Moving a footprint moves every pad, so the nets of all its pads change.
            if let Some(f) = footprint(b, reference) {
                f.pads.iter().for_each(|p| insert_net(b, p.net, out));
            }
        }
        Op::Add(item) | Op::Insert { item, .. } | Op::Replace(item) => item_nets(b, item, out),
        Op::Group(ops) => ops.iter().for_each(|o| op_nets(b, o, out)),
        Op::RemoveTrack { .. } | Op::RemoveVia { .. } | Op::Remove(_) | Op::SetZoneFills { .. } | Op::SetSetting { .. } | Op::SetNetGroups(_) | Op::SetPairs { .. } | Op::SetNetclasses { .. } | Op::SetBoardPart(_) | Op::SetRooms(_) | Op::SetPadPin { .. } | Op::SetPadPinAt { .. } | Op::SetLocked { .. } => {}
    }
}

fn item_nets(b: &Board, item: &Item, out: &mut BTreeSet<String>) {
    match item {
        Item::Track(t) => insert_net(b, t.net, out),
        Item::Via(v) => insert_net(b, v.net, out),
        Item::Pad(p) => insert_net(b, p.net, out),
        Item::Zone(z) => insert_net(b, z.net, out),
        Item::Graphic(g) => insert_net(b, g.net, out),
        Item::WireBond(w) => insert_net(b, w.net, out),
        Item::Footprint(f) => f.pads.iter().for_each(|p| insert_net(b, p.net, out)),
        // Other kinds carry no net.
        _ => {}
    }
}

fn insert_net(b: &Board, n: NetId, out: &mut BTreeSet<String>) {
    insert_name(out, b.net_name(n));
}

fn insert_name(out: &mut BTreeSet<String>, name: &str) {
    if !name.is_empty() {
        out.insert(name.to_owned());
    }
}

/// Add the layers the items of `op` sit on, from the board and from the op itself. Its inverse is
/// also checked by the caller, so an item removed by this op is found through the inverse.
/// Returns false when the layers are not known: the op touches the whole board.
fn op_layers(b: &Board, op: &Op, out: &mut LayerSet) -> bool {
    match op {
        Op::AddTrack(t) => out.insert(t.layer),
        Op::AddVia(v) => via_layers(b, v, out),
        Op::AddPad { pad, .. } => {
            *out = out.union(pad.layers);
            if pad.kind == ticad_model::PadKind::NpThruHole {
                *out = out.union(LayerSet::all_copper());
            }
        }
        Op::RemoveTrack { uuid } | Op::SetNet { uuid, .. } => {
            // The item is on the board now, unless this op removed it (then the inverse carries it).
            if let Some(t) = b.tracks.by_uuid(uuid).and_then(|i| b.tracks.get(i)) {
                out.insert(t.layer);
            } else if let Some(v) = b.vias.by_uuid(uuid).and_then(|i| b.vias.get(i)) {
                via_layers(b, v, out);
            }
        }
        Op::RemoveVia { .. } | Op::Remove(_) => {}
        Op::SetPadPinAt { reference, index, .. } => {
            if let Some(p) = footprint(b, reference).and_then(|f| f.pads.get(*index)) {
                *out = out.union(p.layers);
            }
        }
        Op::PlaceFootprint { reference, .. } => {
            if let Some(f) = footprint(b, reference) {
                footprint_layers(f, out);
            }
        }
        Op::FlipFootprint { reference, .. } => {
            // The footprint's layers before the flip, and the layers they are paired with.
            if let Some(f) = footprint(b, reference) {
                let mut before = LayerSet::EMPTY;
                footprint_layers(f, &mut before);
                for i in 0..=127u8 {
                    if before.contains(LayerId(i)) {
                        out.insert(LayerId(i));
                        out.insert(b.flipped(LayerId(i)));
                    }
                }
            }
        }
        Op::SetPadNet { reference, pad, .. } | Op::SetPadPin { reference, pad, .. } => {
            if let Some(f) = footprint(b, reference) {
                for p in f.pads.iter().filter(|p| p.number == *pad) {
                    *out = out.union(p.layers);
                }
            }
        }
        Op::Add(item) | Op::Insert { item, .. } | Op::Replace(item) => return item_layers(b, item, out),
        Op::Group(ops) => return ops.iter().all(|o| op_layers(b, o, out)),
        // A zone refill touches the layers its old and new fills are on.
        Op::SetZoneFills { fills, .. } => {
            for (l, _) in fills.iter() {
                out.insert(*l);
            }
        }
        // Non-copper set-up settings touch no board layers.
        Op::SetSetting { path, .. } if crate::ops::is_non_copper_setting(path) => {}
        Op::SetBoardPart(crate::ops::BoardPart::Origins(_))
        | Op::SetBoardPart(crate::ops::BoardPart::ZoneCutouts(_))
        | Op::SetBoardPart(crate::ops::BoardPart::LibTexts(_))
        | Op::SetBoardPart(crate::ops::BoardPart::NeverMoved(_))
        | Op::SetBoardPart(crate::ops::BoardPart::FootprintNodes(_))
        | Op::SetBoardPart(crate::ops::BoardPart::MechanicalOwner(_))
        | Op::SetBoardPart(crate::ops::BoardPart::Bundles(_))
        | Op::SetBoardPart(crate::ops::BoardPart::ModelPaths(_))
        | Op::SetBoardPart(crate::ops::BoardPart::ModelPoses(_))
        | Op::SetBoardPart(crate::ops::BoardPart::RouteLayerPairs(_))
        | Op::SetBoardPart(crate::ops::BoardPart::Waivers(_)) => {}
        // Settings are not described per layer.
        Op::SetSetting { .. } | Op::SetNetGroups(_) | Op::SetPairs { .. } | Op::SetNetclasses { .. } | Op::SetBoardPart(_) | Op::SetRooms(_) | Op::SetLocked { .. } => return false,
    }
    true
}

fn item_layers(b: &Board, item: &Item, out: &mut LayerSet) -> bool {
    match item {
        Item::Track(t) => out.insert(t.layer),
        Item::Via(v) => via_layers(b, v, out),
        Item::Pad(p) => {
            *out = out.union(p.layers);
            if p.kind == ticad_model::PadKind::NpThruHole {
                *out = out.union(LayerSet::all_copper());
            }
        }
        Item::Graphic(g) => out.insert(g.layer),
        Item::Footprint(f) => footprint_layers(f, out),
        Item::Zone(z) => {
            *out = out.union(z.layers);
            for (l, _) in z.fills.iter() {
                out.insert(*l);
            }
        }
        // Other kinds span no single layer: the whole board.
        _ => return false,
    }
    true
}

/// The layers of a footprint's pads and graphics.
fn footprint_layers(f: &Footprint, out: &mut LayerSet) {
    for p in &f.pads {
        *out = out.union(p.layers);
        if p.kind == ticad_model::PadKind::NpThruHole {
            *out = out.union(LayerSet::all_copper());
        }
    }
    for g in &f.graphics {
        out.insert(g.layer);
    }
}

/// A via occupies the copper layers from its top layer to its bottom layer, in stack order.
fn via_layers(b: &Board, v: &Via, out: &mut LayerSet) {
    let stack = b.copper_stack();
    let (top, bottom) = v.layers;
    let pos = |l: LayerId| stack.iter().position(|s| *s == l);
    match (pos(top), pos(bottom)) {
        (Some(i), Some(j)) => {
            for l in &stack[i.min(j)..=i.max(j)] {
                out.insert(*l);
            }
        }
        _ => {
            out.insert(top);
            out.insert(bottom);
        }
    }
}

/// The settings an inverse op restores: an edit that changes more than it names (a board rule
/// and the Default net class, which hold the same values) touches those as well.
fn inverse_settings(inv: &Op, out: &mut BTreeSet<String>) {
    match inv {
        Op::SetSetting { path, .. } => {
            out.insert(path.clone());
        }
        Op::SetNetclasses { .. } => {
            out.insert("netclasses".to_owned());
        }
        Op::Group(ops) => ops.iter().for_each(|o| inverse_settings(o, out)),
        _ => {}
    }
}
