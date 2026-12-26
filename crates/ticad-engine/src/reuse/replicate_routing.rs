//! Multi-channel routing replication (REQ_BRD_168, REQ_RTE_094, ARCH_PLACE_003): the tracks,
//! vias and copper zones of the reference channel are copied to every matching channel, moved
//! with the channel's anchor component and put on the channel's nets.
//!
//! A net whose pads are all in the source is *internal* and its copper is copied whole. A net
//! that also leaves the source is a *boundary* net and only the copper wholly inside the
//! channel's region is copied. The region is the outline of the source's room or placement rule
//! area; without one it is the box of the source components, [`REGION_MARGIN`] larger. A
//! target's region is the source's, moved as its copper is.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ticad_core::lock::{describe_item, is_locked};
use ticad_core::mech_owner::is_owned;
use ticad_core::ops::{BoardPart, ItemRef};
use ticad_core::{Op, Snapshot};
use ticad_model::area::{overlaps, within, RoomBinding};
use ticad_model::board::{Board, NetId, Track, TrackGeom, Via, Zone};
use ticad_model::footprint::Footprint;
use ticad_model::item::ItemKind;
use ticad_model::units::{Nm, Point, Rect};
use ticad_model::Item;

use super::replicate::{channels, incomplete, refuse_conflicts, sheet_key, Channels, Frame};
use super::replicate::{ReplicationRequest, ReplicationSource};
use super::{Mapping, PartialMapping};
use crate::transform::item_bbox;
use crate::{Engine, EngineError};

/// How far beyond its components a channel without a room or rule area reaches.
pub const REGION_MARGIN: Nm = 2_000_000;

/// How far a target component may be from its copied place and still match (rounding).
const PLACE_TOLERANCE: Nm = 1_000;

/// How far round the copied copper the DRC looks.
const DRC_MARGIN: Nm = 5_000_000;

/// The violations listed in a reply; the rest are counted and are in the markers.
const LISTED: usize = 10;

/// The parameters of `reuse.replicate_routing`.
#[derive(Clone, Copy, Debug)]
pub struct RoutingRequest<'a> {
    /// The reference channel, its anchor, the targets and the hand-made pairs.
    pub channels: ReplicationRequest<'a>,
    /// Remove the routing that the target channels have already.
    pub replace: bool,
}

/// What a routing replication does. With a partial mapping there are no operations.
#[derive(Clone, Debug, PartialEq)]
pub struct RoutingReplication {
    pub ops: Vec<Op>,
    pub text: String,
    /// One entry per target set when the mapping is incomplete, else empty.
    pub partial: Vec<PartialMapping>,
    /// The number of target channels.
    pub channels: usize,
    /// The uuids of the tracks, vias and zones that are added.
    pub added: Vec<String>,
    /// The box of the added copper.
    pub region: Rect,
}

/// One track, via or copper zone.
#[derive(Clone, Debug)]
enum Copper {
    Track(Track),
    Via(Via),
    Zone(Zone),
}

impl Copper {
    fn net(&self) -> NetId {
        match self {
            Copper::Track(t) => t.net,
            Copper::Via(v) => v.net,
            Copper::Zone(z) => z.net,
        }
    }

    fn uuid(&self) -> &str {
        match self {
            Copper::Track(t) => &t.uuid,
            Copper::Via(v) => &v.uuid,
            Copper::Zone(z) => &z.uuid,
        }
    }

    fn kind(&self) -> ItemKind {
        match self {
            Copper::Track(_) => ItemKind::Track,
            Copper::Via(_) => ItemKind::Via,
            Copper::Zone(_) => ItemKind::Zone,
        }
    }

    fn item(self) -> Item {
        match self {
            Copper::Track(t) => Item::Track(t),
            Copper::Via(v) => Item::Via(v),
            Copper::Zone(z) => Item::Zone(z),
        }
    }

    /// The points that say where the item is.
    fn points(&self) -> Vec<Point> {
        match self {
            Copper::Track(t) => match t.geom {
                TrackGeom::Segment { a, b } => vec![a, b],
                TrackGeom::Arc { start, mid, end } => vec![start, mid, end],
            },
            Copper::Via(v) => vec![v.pos],
            Copper::Zone(z) => z.outline.iter().flatten().copied().collect(),
        }
    }

    fn inside(&self, region: &[Vec<Point>]) -> bool {
        match self {
            // Each half of an arc, so that a concave region does not pass on the chord.
            Copper::Track(_) => self.points().windows(2).all(|pair| within(region, pair)),
            Copper::Via(v) => within(region, &[v.pos]),
            Copper::Zone(z) => z.outline.first().is_some_and(|ring| within(region, ring)),
        }
    }

    fn touches(&self, region: &[Vec<Point>]) -> bool {
        match self {
            Copper::Track(_) => self.points().windows(2).any(|pair| overlaps(region, pair)),
            Copper::Via(v) => overlaps(region, &[v.pos]),
            Copper::Zone(z) => z.outline.first().is_some_and(|ring| overlaps(region, ring)),
        }
    }

    /// Equal for two items that are the same copper, whatever their uuids.
    fn key(&self) -> Vec<i64> {
        let net = i64::from(self.net().0);
        match self {
            Copper::Track(t) => {
                let (a, b, mid) = match t.geom {
                    TrackGeom::Segment { a, b } => (a, b, None),
                    TrackGeom::Arc { start, mid, end } => (start, end, Some(mid)),
                };
                let (a, b) = if (a.x, a.y) <= (b.x, b.y) { (a, b) } else { (b, a) };
                let mut key = vec![0, net, i64::from(t.layer.0), t.width, a.x, a.y, b.x, b.y];
                key.extend(mid.iter().flat_map(|m| [m.x, m.y]));
                key
            }
            Copper::Via(v) => {
                let layers = [i64::from(v.layers.0.0), i64::from(v.layers.1.0)];
                vec![1, net, layers[0], layers[1], v.pos.x, v.pos.y, v.size, v.drill]
            }
            Copper::Zone(z) => {
                let mut key = vec![2, net];
                key.extend(z.layers.iter().map(|l| i64::from(l.0)));
                for ring in &z.outline {
                    key.push(-1);
                    key.extend(ring.iter().flat_map(|p| [p.x, p.y]));
                }
                key
            }
        }
    }

    /// This item of the reference channel as it stands in the target channel of `frame`, on
    /// `net`. A zone's copy has no fill: the copper round it differs.
    fn copy(&self, b: &Board, frame: &Frame, net: NetId) -> Copper {
        let pairs = &b.layer_pairs;
        let mirrored = frame.mirrored();
        let layer = |l| if mirrored { pairs.partner(l) } else { l };
        let at = |p| frame.point(p);
        match self {
            Copper::Track(t) => {
                let geom = match t.geom {
                    TrackGeom::Segment { a, b } => TrackGeom::Segment { a: at(a), b: at(b) },
                    TrackGeom::Arc { start, mid, end } => {
                        TrackGeom::Arc { start: at(start), mid: at(mid), end: at(end) }
                    }
                };
                Copper::Track(Track { geom, layer: layer(t.layer), net, locked: false, ..t.clone() })
            }
            Copper::Via(v) => {
                let mut copy = v.clone();
                copy.pos = at(v.pos);
                copy.net = net;
                copy.locked = false;
                // The filler sets these from the zones round the via.
                copy.unused.zone_connections = Default::default();
                if mirrored {
                    // The span is (top, bottom), and mirroring swaps which is which.
                    copy.layers = (pairs.partner(v.layers.1), pairs.partner(v.layers.0));
                    for (l, _) in &mut copy.padstack.layers {
                        *l = pairs.partner(*l);
                    }
                    for (l, _) in &mut copy.padstack.extra {
                        *l = pairs.partner(*l);
                    }
                }
                Copper::Via(copy)
            }
            Copper::Zone(z) => {
                let mut copy = z.clone();
                copy.net = net;
                copy.layers = Default::default();
                for l in z.layers.iter() {
                    copy.layers.insert(layer(l));
                }
                for p in copy.outline.iter_mut().flatten() {
                    *p = at(*p);
                }
                copy.fills = Arc::new(Vec::new());
                Copper::Zone(copy)
            }
        }
    }
}

/// The tracks, vias and copper zones of the board that have a net.
fn copper_of(b: &Board) -> Vec<Copper> {
    let tracks = b.tracks.iter().cloned().map(Copper::Track);
    let vias = b.vias.iter().cloned().map(Copper::Via);
    let zones = b.zones.iter().filter(|z| z.keepout.is_none()).cloned().map(Copper::Zone);
    tracks.chain(vias).chain(zones).filter(|c| !c.net().is_none()).collect()
}

/// For each net, the footprints that have a pad on it.
struct PadNets<'a>(BTreeMap<NetId, BTreeSet<&'a str>>);

impl<'a> PadNets<'a> {
    fn of(b: &'a Board) -> PadNets<'a> {
        let mut nets: BTreeMap<NetId, BTreeSet<&str>> = BTreeMap::new();
        for f in b.footprints.iter() {
            for p in f.pads.iter().filter(|p| !p.net.is_none()) {
                nets.entry(p.net).or_default().insert(f.uuid.as_str());
            }
        }
        PadNets(nets)
    }

    /// Whether every pad of `net` is on a component of `set`.
    fn internal(&self, net: NetId, set: &BTreeSet<&str>) -> bool {
        self.0.get(&net).is_some_and(|on| on.iter().all(|u| set.contains(u)))
    }

    /// Whether a pad of `net` is on a component of `set`.
    fn reaches(&self, net: NetId, set: &BTreeSet<&str>) -> bool {
        self.0.get(&net).is_some_and(|on| on.iter().any(|u| set.contains(u)))
    }
}

/// The outline of the reference channel: see the module's text.
fn source_region(b: &Board, source: &[&Footprint], from: ReplicationSource) -> Vec<Vec<Point>> {
    let members: BTreeSet<&str> = source.iter().map(|f| f.uuid.as_str()).collect();
    let sheet = match from {
        ReplicationSource::Sheet(sheet) => Some(sheet_key(sheet)),
        ReplicationSource::Items(_) => None,
    };
    let areas = b.areas();
    let room = areas.iter().find(|a| match &a.room {
        Some(RoomBinding::Sheet(s)) if sheet.is_some() => Some(sheet_key(s)) == sheet,
        Some(_) => {
            let bound = a.components(b);
            bound.len() == members.len() && bound.iter().all(|u| members.contains(u.as_str()))
        }
        None => false,
    });
    // A placement rule area of a sheet channel is named after the sheet, as KiCad names it
    // ("auto-placement-area-/CH1/").
    let named = || {
        let key = sheet.as_deref().filter(|k| *k != "/")?;
        areas.iter().find(|a| a.name.ends_with(key) && source.iter().all(|f| within(&a.outline, &[f.pos])))
    };
    if let Some(area) = room.or_else(named) {
        return area.outline.clone();
    }
    let mut r = Rect::EMPTY;
    for f in source {
        r = r.union(&item_bbox(b, ItemKind::Footprint, &f.uuid));
    }
    let r = r.inflate(REGION_MARGIN);
    vec![vec![r.min, Point::new(r.max.x, r.min.y), r.max, Point::new(r.min.x, r.max.y)]]
}

/// One target channel.
struct Target<'a> {
    frame: Frame<'a>,
    members: BTreeSet<&'a str>,
    /// Each source net of the matched pads and the target nets it has there.
    nets: BTreeMap<NetId, BTreeSet<NetId>>,
}

/// The target channels, after checking that each is placed as the source is.
fn targets<'a>(b: &'a Board, anchor: &Footprint, sets: &[Mapping]) -> Result<Vec<Target<'a>>, EngineError> {
    let by_uuid: BTreeMap<&str, &Footprint> = b.footprints.iter().map(|f| (f.uuid.as_str(), f)).collect();
    let mut out = Vec::new();
    let mut misplaced = Vec::new();
    for set in sets {
        let pairs: Vec<(&Footprint, &Footprint)> =
            set.uuid_pairs().into_iter().map(|(s, t)| (by_uuid[s], by_uuid[t])).collect();
        // A complete mapping has a target for every source component, so for the anchor.
        let Some(&(from, to)) = pairs.iter().find(|(s, _)| s.uuid == anchor.uuid) else { continue };
        let frame = Frame { from, to };
        for (s, t) in &pairs {
            let want = frame.copy_of(s, &b.layer_pairs);
            let off = t.pos - want.pos;
            let turned = (t.angle - want.angle).rem_euclid(360.0);
            if off.x.abs() > PLACE_TOLERANCE
                || off.y.abs() > PLACE_TOLERANCE
                || turned.min(360.0 - turned) > 0.01
                || t.layer != want.layer
            {
                misplaced.push(t.reference.clone());
            }
        }
        let mut nets: BTreeMap<NetId, BTreeSet<NetId>> = BTreeMap::new();
        for pair in set.nets() {
            nets.entry(pair.source_id).or_default().insert(pair.target_id);
        }
        out.push(Target { frame, members: pairs.iter().map(|(_, t)| t.uuid.as_str()).collect(), nets });
    }
    if !misplaced.is_empty() {
        return Err(EngineError(format!(
            "not placed as the source is: {}; nothing changed. Run reuse.replicate_placement with the same \
             source, anchor and targets first",
            misplaced.join(", ")
        )));
    }
    Ok(out)
}

/// A uuid that depends only on the copied item, the target channel and `n` (FNV-1a, 128 bit), so
/// that the same replication of the same board gives the same file.
fn copy_uuid(source: &str, anchor: &str, n: u32) -> String {
    let mut h: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    for byte in format!("reuse.replicate_routing\0{source}\0{anchor}\0{n}").bytes() {
        h ^= u128::from(byte);
        h = h.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
    }
    let s = format!("{h:032x}");
    format!("{}-{}-{}-{}-{}", &s[0..8], &s[8..12], &s[12..16], &s[16..20], &s[20..32])
}

/// The zone names and priorities in use, from which each copy takes unused ones.
#[derive(Default)]
struct ZoneIds {
    names: BTreeSet<String>,
    priorities: BTreeSet<u32>,
}

impl ZoneIds {
    /// Gives `z` an unused name made from its own, and the lowest unused priority that is not
    /// below its own nor below `floor`. Teardrop zones share theirs by design and keep them.
    fn renumber(&mut self, z: &mut Zone, floor: &mut u32) {
        if z.teardrop {
            return;
        }
        if !z.name.is_empty() {
            let base = z.name.clone();
            let mut n = 1u32;
            while !self.names.insert(z.name.clone()) {
                n += 1;
                z.name = format!("{base}_{n}");
            }
        }
        let mut priority = z.priority.max(*floor);
        while !self.priorities.insert(priority) {
            priority = priority.saturating_add(1);
        }
        z.priority = priority;
        *floor = priority.saturating_add(1);
    }
}

/// The per-zone settings of the board, carried over to zone copies and dropped with removed
/// zones.
fn zone_settings(b: &Board, removed: &[&Copper], copies: &[(String, Zone, usize)], frames: &[Target]) -> Vec<Op> {
    let mut cutouts = b.zone_cutouts.clone();
    let mut styles = b.zone_fill_styles.clone();
    let mut degassing = b.zone_degassing.clone();
    for c in removed {
        cutouts.remove(c.uuid());
        styles.remove(c.uuid());
        degassing.remove(c.uuid());
    }
    for (source, copy, channel) in copies {
        let frame = &frames[*channel].frame;
        if let Some(list) = b.zone_cutouts.get(source) {
            let moved = list
                .iter()
                .map(|(l, ring)| {
                    let l = if frame.mirrored() { b.layer_pairs.partner(*l) } else { *l };
                    (l, ring.iter().map(|&p| frame.point(p)).collect())
                })
                .collect();
            cutouts.insert(copy.uuid.clone(), moved);
        }
        if let Some(style) = b.zone_fill_styles.get(source) {
            styles.insert(copy.uuid.clone(), *style);
        }
        if let Some(d) = b.zone_degassing.get(source) {
            degassing.insert(copy.uuid.clone(), *d);
        }
    }
    let mut ops = Vec::new();
    if cutouts != b.zone_cutouts {
        ops.push(Op::SetBoardPart(BoardPart::ZoneCutouts(cutouts)));
    }
    if styles != b.zone_fill_styles {
        ops.push(Op::SetBoardPart(BoardPart::ZoneFillStyles(styles)));
    }
    if degassing != b.zone_degassing {
        ops.push(Op::SetBoardPart(BoardPart::ZoneDegassing(degassing)));
    }
    ops
}

/// Copies the routing of the reference channel to every target channel (REQ_BRD_168,
/// REQ_RTE_094). A pure function of the snapshot; the operations form one commit. Copper that is
/// there already is not added again. Target channels that are not placed as the source is are
/// refused.
pub fn replicate_routing(snapshot: &Snapshot, request: &RoutingRequest) -> Result<RoutingReplication, EngineError> {
    let b = &snapshot.board;
    let Channels { source, anchor, sets } = channels(b, &request.channels)?;
    let count = sets.len();
    if let Some((text, partial)) = incomplete(&sets) {
        return Ok(RoutingReplication {
            ops: Vec::new(),
            text,
            partial,
            channels: count,
            added: Vec::new(),
            region: Rect::EMPTY,
        });
    }
    refuse_conflicts(&sets)?;
    let targets = targets(b, anchor, &sets)?;

    let pads = PadNets::of(b);
    let members: BTreeSet<&str> = source.iter().map(|f| f.uuid.as_str()).collect();
    let region = source_region(b, &source, request.channels.source);
    let all = copper_of(b);

    // What the reference channel is made of; the target channels never lose it.
    let mut reference: Vec<&Copper> = Vec::new();
    let mut outside = 0;
    for c in all.iter().filter(|c| pads.reaches(c.net(), &members)) {
        if pads.internal(c.net(), &members) || c.inside(&region) {
            reference.push(c);
        } else if c.touches(&region) {
            outside += 1;
        }
    }
    let protected: BTreeSet<&str> = reference.iter().map(|c| c.uuid()).collect();

    let existing: BTreeMap<Vec<i64>, &str> = all.iter().map(|c| (c.key(), c.uuid())).collect();
    let mut planned: BTreeSet<Vec<i64>> = BTreeSet::new();
    // The copies to add, each with its source's uuid and its channel.
    let mut copies: Vec<(String, Copper, usize)> = Vec::new();
    let mut matched: BTreeSet<&str> = BTreeSet::new();
    let mut in_scope: BTreeSet<&str> = BTreeSet::new();
    let mut split: BTreeSet<&str> = BTreeSet::new();
    for (channel, target) in targets.iter().enumerate() {
        for c in &reference {
            let Some(to) = target.nets.get(&c.net()) else { continue };
            let (Some(&net), 1) = (to.first(), to.len()) else {
                split.insert(b.net_name(c.net()));
                continue;
            };
            let copy = c.copy(b, &target.frame, net);
            let key = copy.key();
            if let Some(&there) = existing.get(&key) {
                matched.insert(there);
            } else if planned.insert(key) {
                copies.push((c.uuid().to_owned(), copy, channel));
            }
        }

        let target_region: Vec<Vec<Point>> =
            region.iter().map(|ring| ring.iter().map(|&p| target.frame.point(p)).collect()).collect();
        let nets: BTreeSet<NetId> = target.nets.values().flatten().copied().collect();
        for c in all.iter().filter(|c| nets.contains(&c.net()) && !protected.contains(c.uuid())) {
            if pads.internal(c.net(), &target.members) || c.inside(&target_region) {
                in_scope.insert(c.uuid());
            }
        }
    }

    let old: Vec<&Copper> =
        all.iter().filter(|c| in_scope.contains(c.uuid()) && !matched.contains(c.uuid())).collect();
    let (locked, unlocked): (Vec<&Copper>, Vec<&Copper>) = old.iter().copied().partition(|c| is_locked(b, c.uuid()));
    let (owned, unowned): (Vec<&Copper>, Vec<&Copper>) = unlocked.into_iter().partition(|c| is_owned(b, c.uuid()));
    let removed = if request.replace { unowned } else { Vec::new() };
    let gone: BTreeSet<&str> = removed.iter().map(|c| c.uuid()).collect();

    let mut taken: BTreeSet<String> = b
        .tracks
        .iter()
        .map(|t| t.uuid.clone())
        .chain(b.vias.iter().map(|v| v.uuid.clone()))
        .chain(b.zones.iter().map(|z| z.uuid.clone()))
        .chain(b.footprints.iter().map(|f| f.uuid.clone()))
        .filter(|u| !gone.contains(u.as_str()))
        .collect();
    let mut zone_ids = ZoneIds::default();
    for z in b.zones.iter().filter(|z| z.keepout.is_none() && !gone.contains(z.uuid.as_str())) {
        zone_ids.names.insert(z.name.clone());
        zone_ids.priorities.insert(z.priority);
    }
    // Zones take their priorities channel by channel, lowest first, so copies keep their order.
    copies.sort_by_key(|(_, c, channel)| match c {
        Copper::Zone(z) => (*channel, z.priority),
        _ => (*channel, 0),
    });

    let mut floors = vec![0; targets.len()];
    let mut ops: Vec<Op> =
        removed.iter().map(|c| Op::Remove(ItemRef::new(c.kind(), c.uuid()))).collect();
    let mut added = Vec::new();
    let mut zones: Vec<(String, Zone, usize)> = Vec::new();
    let mut bounds = Rect::EMPTY;
    let (mut tracks, mut vias) = (0, 0);
    for (source_uuid, mut copy, channel) in copies {
        let to = &targets[channel].frame.to.uuid;
        let uuid = (0..)
            .map(|n| copy_uuid(&source_uuid, to, n))
            .find(|u| !taken.contains(u))
            .unwrap_or_default();
        taken.insert(uuid.clone());
        match &mut copy {
            Copper::Track(t) => {
                tracks += 1;
                t.uuid.clone_from(&uuid);
            }
            Copper::Via(v) => {
                vias += 1;
                v.uuid.clone_from(&uuid);
            }
            Copper::Zone(z) => {
                z.uuid.clone_from(&uuid);
                zone_ids.renumber(z, &mut floors[channel]);
                zones.push((source_uuid, z.clone(), channel));
            }
        }
        for p in copy.points() {
            bounds.add_point(p);
        }
        added.push(uuid);
        ops.push(Op::Add(copy.item()));
    }
    ops.extend(zone_settings(b, &removed, &zones, &targets));

    let mut text = format!(
        "replicated routing about {} to {count} channel(s): {tracks} track(s), {vias} via(s), {} zone(s) added",
        anchor.reference,
        zones.len()
    );
    if !removed.is_empty() {
        text.push_str(&format!("; {} replaced", removed.len()));
    }
    if !request.replace && !old.is_empty() {
        text.push_str(&format!(
            "; {} other item(s) on the target nets kept (replace=true replaces them)",
            old.len()
        ));
    }
    if request.replace && !locked.is_empty() {
        text.push_str(&format!("; {} locked item(s) left", locked.len()));
    }
    if request.replace && !owned.is_empty() {
        let names: Vec<String> = owned.iter().map(|c| describe_item(b, Some(c.kind()), c.uuid())).collect();
        text.push_str(&format!("; mechanically owned and left: {}", names.join(", ")));
    }
    if outside > 0 {
        text.push_str(&format!("; {outside} item(s) of boundary nets partly outside the region not copied"));
    }
    if !split.is_empty() {
        let names: Vec<&str> = split.into_iter().collect();
        text.push_str(&format!("; not copied, their pads are on several target nets: {}", names.join(", ")));
    }
    if !zones.is_empty() {
        text.push_str("; the new zones are unfilled, run zone.fill_all");
    }
    Ok(RoutingReplication { ops, text, partial: Vec::new(), channels: count, added, region: bounds })
}

impl Engine {
    /// `reuse.replicate_routing`: [`replicate_routing`] as one commit, followed by a DRC of the
    /// region of the new copper. Copper that breaks rules stays; the reply names the violations
    /// and they are in the violation markers.
    pub fn replicate_routing(&mut self, request: &RoutingRequest) -> Result<RoutingReplication, EngineError> {
        let mut out = replicate_routing(&*self.snapshot()?, request)?;
        if out.ops.is_empty() {
            return Ok(out);
        }
        self.apply(out.ops.clone())?;
        if out.added.is_empty() {
            return Ok(out);
        }
        let added: BTreeSet<&str> = out.added.iter().map(String::as_str).collect();
        let found: Vec<String> = self
            .drc_violations(Some(out.region.inflate(DRC_MARGIN)))?
            .iter()
            .filter(|v| v.state == ticad_drc::ViolationState::Open && v.kind != "unconnected_items")
            .filter(|v| v.item_uuids.iter().any(|u| added.contains(u.as_str())))
            .map(|v| {
                let board = self.board().ok();
                let items = v.items.iter().filter_map(|&i| board.map(|b| ticad_drc::describe(b, i)));
                format!("{}: {}", v.describe(), items.collect::<Vec<_>>().join(" / "))
            })
            .collect();
        if found.is_empty() {
            out.text.push_str("\nregion DRC: no violations of the new copper");
        } else {
            out.text.push_str(&format!("\nregion DRC: {} violation(s) of the new copper", found.len()));
            for line in found.iter().take(LISTED) {
                out.text.push_str("\n  ");
                out.text.push_str(line);
            }
            if found.len() > LISTED {
                out.text.push_str(&format!("\n  and {} more (check.drc)", found.len() - LISTED));
            }
        }
        Ok(out)
    }
}
